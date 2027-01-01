//! CSS `backdrop-filter: blur()` for both renderers.
//!
//! Vello draws one flat scene and ignores backdrop filters. So the page is
//! recorded first, then split into passes at each glass element that covers
//! something already painted. Before a pass is drawn, the finished picture
//! behind its glass is blurred, and the result is added to the pass as an image
//! with the element's outline. Vello then does all clipping and blending.
//!
//! Only `blur()` is used. Glass inside an element with opacity, a mask or a
//! blend mode is painted without blur.
mod cpu;
mod gpu;
pub use cpu::render;
pub use gpu::Renderer;

use anyrender::{
    BoxShadowGeometry, Filter, Paint, Scene,
    filters::FilterEffect,
    recording::{ClipCommand, FillCommand, LayerCommand, RenderCommand},
};
use kurbo::{Affine, BezPath, Rect, Shape};
use peniko::{BlendMode, Color, Fill, ImageBrush, ImageData, ImageQuality, ImageSampler};

/// The blurred copy has one pixel for this many on each side, at most.
const MAX_REDUCTION: u32 = 8;
/// Sizes of blurred copies are multiples of this, to reuse textures while a
/// window is moved or resized.
const SIZE_STEP: u32 = 32;

/// Part of a page that can be drawn in one go.
struct Pass {
    scene: Scene,
    /// The whole pixels this pass can change.
    area: Rect,
    glass: Vec<Glass>,
}

/// A place in a pass that needs a blurred picture of everything before it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Glass {
    /// The command that draws the picture.
    command: usize,
    /// Page pixels for each pixel of the blurred copy.
    reduction: u32,
    /// Where the copy starts, in its own pixels. A copy of moving glass keeps
    /// to the same grid, so the picture behind it does not shimmer.
    origin: (i32, i32),
    size: (u32, u32),
    /// The standard deviation in pixels of the copy.
    deviation: f32,
}

impl Glass {
    fn new(command: usize, bounds: Rect, deviation: f64) -> Self {
        let mut reduction = 1;
        while reduction < MAX_REDUCTION && deviation >= f64::from(reduction) * 4. {
            reduction *= 2;
        }
        let pixel = f64::from(reduction);
        let deviation = deviation / pixel;
        // Blur needs pixels from outside the glass as well.
        let margin = (deviation * 3.).ceil() + 1.;
        let first = |v: f64| (v / pixel).floor() - margin;
        let last = |v: f64| (v / pixel).ceil() + margin;
        let origin = (first(bounds.x0), first(bounds.y0));
        let size = |from: f64, to: f64| ((to - from) as u32).next_multiple_of(SIZE_STEP);
        Self {
            command,
            reduction,
            origin: (origin.0 as i32, origin.1 as i32),
            size: (
                size(origin.0, last(bounds.x1)),
                size(origin.1, last(bounds.y1)),
            ),
            deviation: deviation as f32,
        }
    }

    /// From pixels of the copy to pixels of the page.
    fn transform(&self) -> Affine {
        Affine::scale(f64::from(self.reduction))
            * Affine::translate((f64::from(self.origin.0), f64::from(self.origin.1)))
    }
}

impl Pass {
    fn show(&mut self, glass: Glass, image: ImageData) {
        let RenderCommand::Fill(fill) = &mut self.scene.commands[glass.command] else {
            unreachable!("glass is drawn by a fill");
        };
        fill.brush = Paint::Image(ImageBrush {
            image,
            sampler: ImageSampler::new().with_quality(ImageQuality::Medium),
        });
    }

    /// The size and the transform to draw only this pass's area.
    fn window(&self) -> (u32, u32, Affine) {
        let (w, h) = (self.area.width() as u32, self.area.height() as u32);
        (w, h, Affine::translate(-self.area.origin().to_vec2()))
    }
}

/// An open layer of the page.
struct Layer {
    /// Starts the layer again in the next pass.
    command: RenderCommand,
    bounds: Rect,
    /// A plain clip, which can be closed and opened again without a visible change.
    splits: bool,
}

struct Splitter {
    page: Rect,
    passes: Vec<Pass>,
    layers: Vec<Layer>,
    commands: Vec<RenderCommand>,
    glass: Vec<Glass>,
    /// What this pass has painted, without shadows.
    painted: Vec<Rect>,
    area: Rect,
}

/// Split a page. `scale` turns the lengths of filters into pixels, since Blitz
/// scales everything but those.
fn split(scene: Scene, width: u32, height: u32, scale: f64) -> Vec<Pass> {
    let mut splitter = Splitter {
        page: Rect::new(0., 0., width.into(), height.into()),
        passes: Vec::new(),
        layers: Vec::new(),
        commands: Vec::with_capacity(scene.commands.len()),
        glass: Vec::new(),
        painted: Vec::new(),
        area: Rect::ZERO,
    };
    let mut commands = scene.commands.into_iter().peekable();
    while let Some(command) = commands.next() {
        splitter.add(command, commands.peek(), scale);
    }
    splitter.finish();
    splitter.passes
}

impl Splitter {
    fn clip(&self) -> Rect {
        self.layers.last().map_or(self.page, |l| l.bounds)
    }

    fn add(&mut self, command: RenderCommand, next: Option<&RenderCommand>, scale: f64) {
        match command {
            RenderCommand::PushLayer(mut layer) => {
                let backdrop = layer.backdrop_filter.take();
                let deviation = backdrop
                    .and_then(|f| deviation(&f))
                    .map(|d| d * scale * layer.transform.determinant().abs().sqrt());
                let splits = layer.blend == BlendMode::default() && layer.alpha == 1.;
                let outline = deviation.map(|d| (outline(&layer, next), d));
                let outside = self.layers.iter().all(|l| l.splits);
                let bounds = self.bounds(layer.transform, &layer.clip);
                if let Some((outline, deviation)) = outline
                    && outside
                    && !bounds.is_zero_area()
                {
                    self.cover(bounds);
                    self.open(RenderCommand::PushLayer(layer), bounds, splits);
                    self.glass(outline, bounds, deviation);
                } else {
                    self.open(RenderCommand::PushLayer(layer), bounds, splits);
                }
            }
            RenderCommand::PushClipLayer(ClipCommand {
                transform,
                ref clip,
                ..
            }) => {
                let bounds = self.bounds(transform, clip);
                self.open(command, bounds, true);
            }
            RenderCommand::PushMaskLayer(_) => {
                let bounds = self.clip();
                self.open(command, bounds, false);
            }
            RenderCommand::PopLayer => {
                self.layers.pop();
                self.commands.push(command);
            }
            RenderCommand::BoxShadow(ref shadow) => {
                let area = BoxShadowGeometry::new(
                    &shadow.box_shape,
                    shadow.offset,
                    shadow.spread,
                    shadow.std_dev,
                    shadow.kind,
                )
                .area;
                let bounds = self.bounds(shadow.transform, &area);
                self.grow(bounds);
                self.commands.push(command);
            }
            _ => {
                let bounds = self.ink(&command).intersect(self.clip());
                self.paint(bounds);
                self.commands.push(command);
            }
        }
    }

    fn bounds(&self, transform: Affine, shape: &impl Shape) -> Rect {
        clamp(
            transform.transform_rect_bbox(shape.bounding_box()),
            self.clip(),
        )
    }

    /// Where a drawing command can leave ink.
    fn ink(&self, command: &RenderCommand) -> Rect {
        let (bounds, transform) = match command {
            RenderCommand::Fill(c) => (c.shape.bounding_box(), c.transform),
            RenderCommand::Stroke(c) => {
                // Mitered corners reach further than half the width.
                let reach = c.style.width * c.style.miter_limit.max(1.);
                (c.shape.bounding_box().inflate(reach, reach), c.transform)
            }
            RenderCommand::GlyphRun(c) => {
                let reach = 2. * f64::from(c.font_size);
                let ink = c
                    .glyphs
                    .iter()
                    .map(|g| Rect::from_center_size((g.x, g.y), (0., 0.)))
                    .reduce(|a, b| a.union(b));
                let Some(ink) = ink else { return Rect::ZERO };
                (ink.inflate(reach, reach), c.transform)
            }
            _ => return self.clip(),
        };
        // Edges are smoothed over the next pixel.
        clamp(
            transform.transform_rect_bbox(bounds).inflate(1., 1.),
            self.clip(),
        )
    }

    fn open(&mut self, command: RenderCommand, bounds: Rect, splits: bool) {
        self.layers.push(Layer {
            command: command.clone(),
            bounds,
            splits,
        });
        self.commands.push(command);
    }

    fn grow(&mut self, bounds: Rect) {
        if !bounds.is_zero_area() {
            self.area = if self.area.is_zero_area() {
                bounds
            } else {
                self.area.union(bounds)
            };
        }
    }

    fn paint(&mut self, bounds: Rect) {
        self.grow(bounds);
        // Most ink falls in a window that is already listed.
        if !bounds.is_zero_area() && !self.painted.iter().any(|p| p.contains_rect(bounds)) {
            self.painted.push(bounds);
        }
    }

    /// Finish the pass if glass is about to cover part of it. Windows side by
    /// side share a pass. A neighbor's shadow alone does not split them: the
    /// glass shows it sharp, which is hard to tell from blurred.
    fn cover(&mut self, bounds: Rect) {
        if self.painted.iter().any(|p| p.overlaps(bounds)) {
            self.finish();
            self.commands
                .extend(self.layers.iter().map(|l| l.command.clone()));
        }
    }

    fn glass(&mut self, shape: BezPath, bounds: Rect, deviation: f64) {
        // Nothing is behind the first thing on the page.
        if self.passes.is_empty() {
            return;
        }
        let glass = Glass::new(self.commands.len(), bounds, deviation);
        self.glass.push(glass);
        self.paint(bounds);
        self.commands.push(RenderCommand::Fill(FillCommand {
            fill: Fill::NonZero,
            transform: Affine::IDENTITY,
            brush: Paint::Solid(Color::TRANSPARENT),
            brush_transform: Some(glass.transform()),
            shape,
            anti_aliasing: Default::default(),
        }));
    }

    fn finish(&mut self) {
        let mut scene = Scene::new();
        scene.commands = std::mem::take(&mut self.commands);
        scene
            .commands
            .extend(self.layers.iter().map(|_| RenderCommand::PopLayer));
        // The first pass also clears the page.
        let area = if self.passes.is_empty() {
            self.page
        } else {
            self.area.expand().intersect(self.page)
        };
        self.area = Rect::ZERO;
        self.painted.clear();
        let glass = std::mem::take(&mut self.glass);
        if !area.is_zero_area() {
            self.passes.push(Pass { scene, area, glass });
        }
    }
}

/// `intersect` gives an empty rectangle far away if there is no overlap.
fn clamp(bounds: Rect, clip: Rect) -> Rect {
    if bounds.overlaps(clip) {
        bounds.intersect(clip)
    } else {
        Rect::ZERO
    }
}

fn deviation(filter: &Filter) -> Option<f64> {
    let squares = filter.nodes().iter().filter_map(|n| match &n.effect {
        FilterEffect::GaussianBlur(blur) => Some(f64::from(blur.std_deviation_x).powi(2)),
        _ => None,
    });
    // Blurring twice adds up like this.
    let deviation = squares.sum::<f64>().sqrt();
    (deviation > 0.).then_some(deviation)
}

/// Blitz gives a layer the element's whole box. The rounded outline is that of
/// the background, which comes first inside the layer.
fn outline(layer: &LayerCommand, next: Option<&RenderCommand>) -> BezPath {
    let background = match next {
        Some(RenderCommand::Fill(c)) => Some((&c.shape, c.transform)),
        Some(RenderCommand::PushClipLayer(c)) => Some((&c.clip, c.transform)),
        _ => None,
    };
    let same =
        |a: Rect, b: Rect| a.inflate(1., 1.).contains_rect(b) && b.inflate(1., 1.).contains_rect(a);
    let shape = background
        .filter(|(shape, transform)| {
            *transform == layer.transform && same(shape.bounding_box(), layer.clip.bounding_box())
        })
        .map_or(&layer.clip, |(shape, _)| shape);
    layer.transform * shape
}

/// How much each of the next pixels on either side adds to a blurred one.
fn weights(deviation: f32) -> Vec<f32> {
    let weight = |i: i32| (-0.5 * (i as f32 / deviation).powi(2)).exp();
    let reach = (deviation * 3.).ceil() as i32;
    let total: f32 = (-reach..=reach).map(weight).sum();
    (0..=reach).map(|i| weight(i) / total).collect()
}

#[cfg(test)]
mod tests;

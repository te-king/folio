use super::{Color, Point, Rect};
use parley::{FontContext, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty};
use std::collections::HashMap;
use vello::{
    Glyph, Scene,
    kurbo::{Affine, BezPath, Circle, Stroke},
    peniko::{Fill, Gradient},
};

pub fn rgb(hex: u32) -> Color {
    rgba(hex, 255)
}
pub fn rgba(hex: u32, a: u8) -> Color {
    Color::from_rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, a)
}
pub fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect::new(x, y, x + width, y + height)
}

/// Split a box into fixed and growing children, optionally stacking on narrow screens.
/// None denotes a child that shares the remaining space.
pub fn split(area: Rect, vertical: bool, sizes: &[Option<f64>]) -> Vec<Rect> {
    use taffy::prelude::*;
    let mut tree = TaffyTree::<()>::new();
    let nodes: Vec<_> = sizes
        .iter()
        .map(|s| {
            tree.new_leaf(Style {
                flex_basis: length(s.unwrap_or(0.) as f32),
                flex_grow: if s.is_none() { 1. } else { 0. },
                ..Default::default()
            })
            .unwrap()
        })
        .collect();
    let root = tree
        .new_with_children(
            Style {
                flex_direction: if vertical {
                    FlexDirection::Column
                } else {
                    FlexDirection::Row
                },
                size: Size {
                    width: length(area.width() as f32),
                    height: length(area.height() as f32),
                },
                ..Default::default()
            },
            &nodes,
        )
        .unwrap();
    tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
    nodes
        .iter()
        .map(|&n| {
            let l = tree.layout(n).unwrap();
            rect(
                area.x0 + f64::from(l.location.x),
                area.y0 + f64::from(l.location.y),
                l.size.width.into(),
                l.size.height.into(),
            )
        })
        .collect()
}

#[derive(Default)]
pub struct Canvas {
    pub(crate) scene: Scene,
    fonts: FontContext,
    layout: LayoutContext<()>,
    cache: HashMap<(String, u16, bool), Layout<()>>,
}
impl Canvas {
    pub fn clear(&mut self) {
        self.scene.reset();
        if self.cache.len() > 512 {
            self.cache.clear()
        }
    }
    pub fn fill(&mut self, r: Rect, rad: f64, color: Color) {
        self.scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            color,
            None,
            &r.to_rounded_rect(rad),
        );
    }
    pub fn gradient(&mut self, r: Rect, rad: f64, from: Point, to: Point, colors: &[Color]) {
        let gradient = Gradient::new_linear(from, to).with_stops(colors);
        self.scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            &gradient,
            None,
            &r.to_rounded_rect(rad),
        );
    }
    pub fn shadow(&mut self, r: Rect, rad: f64, blur: f64, color: Color) {
        self.scene
            .draw_blurred_rounded_rect(Affine::IDENTITY, r, color, rad, blur)
    }
    pub fn border(&mut self, r: Rect, rad: f64, width: f64, color: Color) {
        self.scene.stroke(
            &Stroke::new(width),
            Affine::IDENTITY,
            color,
            None,
            &r.to_rounded_rect(rad),
        )
    }
    pub fn dot(&mut self, center: Point, r: f64, color: Color) {
        self.scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            color,
            None,
            &Circle::new(center, r),
        )
    }
    pub fn path(&mut self, p: &[(f64, f64)], thickness: f64, color: Color) {
        let mut path = BezPath::new();
        for (i, pt) in p.iter().enumerate() {
            if i == 0 {
                path.move_to(*pt)
            } else {
                path.line_to(*pt)
            }
        }
        if thickness == 0. {
            self.scene
                .fill(Fill::NonZero, Affine::IDENTITY, color, None, &path)
        } else {
            self.scene.stroke(
                &Stroke::new(thickness),
                Affine::IDENTITY,
                color,
                None,
                &path,
            )
        }
    }
    pub fn icon(&mut self, svg: &str, p: Point, size: f64, color: Color) {
        let transform = Affine::translate(p.to_vec2())
            * Affine::scale(size / 24.)
            * Affine::translate((-12., -12.));
        let path = BezPath::from_svg(svg).expect("bundled icon");
        self.scene.stroke(
            &Stroke::new(1.8)
                .with_caps(vello::kurbo::Cap::Round)
                .with_join(vello::kurbo::Join::Round),
            transform,
            color,
            None,
            &path,
        );
    }
    pub fn clip(&mut self, r: Rect, rad: f64) {
        self.scene
            .push_clip_layer(Fill::NonZero, Affine::IDENTITY, &r.to_rounded_rect(rad))
    }
    pub fn end_clip(&mut self) {
        self.scene.pop_layer()
    }
    fn shape(&mut self, s: &str, size: u16, bold: bool) -> &Layout<()> {
        self.cache.entry((s.into(), size, bold)).or_insert_with(|| {
            let mut b = self.layout.ranged_builder(&mut self.fonts, s, 1., true);
            b.push_default(StyleProperty::FontSize(size as f32));
            b.push_default(StyleProperty::FontWeight(FontWeight::new(if bold {
                650.
            } else {
                450.
            })));
            let mut l = b.build(s);
            l.break_all_lines(None);
            l
        })
    }
    // Measure shaped text, never cut through a grapheme. Input fields keep the
    // trailing end visible while ordinary labels keep their beginning.
    fn fitted(&mut self, s: &str, size: u16, bold: bool, width: f64, tail: bool) -> String {
        use unicode_segmentation::UnicodeSegmentation;
        let fits =
            |canvas: &mut Self, t: &str| f64::from(canvas.shape(t, size, bold).width()) <= width;
        if fits(self, s) {
            return s.into();
        }
        let boundaries: Vec<_> = s
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain([s.len()])
            .collect();
        let last = boundaries.len() - 1;
        let (mut lo, mut hi) = (0, last);
        let mut best = String::new();
        while lo < hi {
            let count = (lo + hi) / 2;
            let candidate = if tail {
                format!("…{}", &s[boundaries[last - count]..])
            } else {
                format!("{}…", &s[..boundaries[count]])
            };
            if fits(self, &candidate) {
                best = candidate;
                lo = count + 1;
            } else {
                hi = count
            }
        }
        best
    }
    pub fn input(&mut self, r: Rect, s: &str, color: Color) {
        let label = self.fitted(s, 14, false, r.width() - 5., true);
        let x = r.x0 + f64::from(self.shape(&label, 14, false).width()) + 2.;
        self.text(r, &label, 14, false, color, false);
        self.fill(rect(x, r.center().y - 8., 1., 16.), 0., color)
    }
    pub fn text(&mut self, r: Rect, s: &str, size: u16, bold: bool, color: Color, center: bool) {
        if s.is_empty() || r.width() <= 0. || r.height() <= 0. {
            return;
        }
        let label = self.fitted(s, size, bold, r.width(), false);
        if label.is_empty() {
            return;
        }
        let layout = &self.cache[&(label, size, bold)];
        let x = if center {
            (r.center().x - layout.width() as f64 / 2.).max(r.x0)
        } else {
            r.x0
        };
        let y = r.center().y - layout.height() as f64 / 2.;
        for line in layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(g) = item {
                    let run = g.run();
                    self.scene
                        .draw_glyphs(run.font())
                        .font_size(run.font_size())
                        .normalized_coords(run.normalized_coords())
                        .brush(color)
                        .transform(Affine::translate((x.round(), y.round())))
                        .draw(
                            Fill::NonZero,
                            g.positioned_glyphs().map(|p| Glyph {
                                id: p.id,
                                x: p.x,
                                y: p.y,
                            }),
                        );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_labels_keep_whole_graphemes() {
        let mut canvas = Canvas::default();
        let label = "e\u{301}cole de design";
        let short = canvas.fitted(label, 14, false, 52., false);
        assert!(short.starts_with("e\u{301}"));
        assert!(short.ends_with('…'));
        assert!(canvas.fitted(label, 14, false, 52., true).ends_with("gn"));
        assert_eq!(canvas.fitted("hi", 14, false, 1., false), "");
    }
}

/// A reusable RGBA image. The scene keeps the backing blob alive.
#[derive(Clone)]
pub struct Bitmap(vello::peniko::ImageData);
impl Bitmap {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        use vello::peniko::{ImageAlphaType, ImageData, ImageFormat};
        let format = ImageFormat::Rgba8;
        if width == 0 || height == 0 || format.size_in_bytes(width, height)? != rgba.len() {
            return None;
        }
        Some(Self(ImageData {
            data: rgba.into(),
            format,
            alpha_type: ImageAlphaType::Alpha,
            width,
            height,
        }))
    }
}
impl Canvas {
    pub fn image(&mut self, r: Rect, bitmap: &Bitmap, radius: f64, cover: bool) {
        let img = &bitmap.0;
        let (w, h) = (f64::from(img.width), f64::from(img.height));
        let (sx, sy) = (r.width() / w, r.height() / h);
        let scale = if cover { sx.max(sy) } else { sx.min(sy) };
        self.clip(r, radius);
        let pos = r.center().to_vec2() - vello::kurbo::Vec2::new(w, h) * scale * 0.5;
        self.scene
            .draw_image(img, Affine::translate(pos) * Affine::scale(scale));
        self.end_clip();
    }
}

use super::{Color, Point, Rect};
use parley::{
    Alignment, AlignmentOptions, FontContext, FontWeight, Layout, LayoutContext, OverflowWrap,
    PositionedLayoutItem, StyleProperty,
};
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

#[derive(PartialEq, Eq, Hash)]
struct TextKey {
    text: String,
    size: u16,
    bold: bool,
    // Whole logical pixels keep measurement and drawing on the same line
    // breaks even when two fractional panel edges are subtracted.
    wrap: Option<u32>,
}

impl TextKey {
    fn paragraph(text: &str, size: u16, bold: bool, width: f64) -> Self {
        Self {
            text: text.into(),
            size,
            bold,
            wrap: Some(width.floor().max(1.) as u32),
        }
    }
}

#[derive(Default)]
pub struct Canvas {
    pub access: crate::Accessibility,
    pub(crate) scene: Scene,
    pub(crate) ime: Option<(Rect, Rect)>,
    text: TextCache,
}
#[derive(Default)]
struct TextCache {
    fonts: FontContext,
    layout: LayoutContext<()>,
    cache: HashMap<TextKey, Layout<()>>,
}
impl Canvas {
    pub fn clear(&mut self) {
        self.scene.reset();
        self.ime = None;
        if self.text.cache.len() > 512 {
            self.text.cache.clear()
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
}

impl TextCache {
    fn shape(&mut self, key: TextKey) -> &mut Layout<()> {
        self.cache.entry(key).or_insert_with_key(|key| {
            let mut b = self
                .layout
                .ranged_builder(&mut self.fonts, &key.text, 1., true);
            b.push_default(StyleProperty::FontSize(key.size as f32));
            b.push_default(StyleProperty::FontWeight(FontWeight::new(if key.bold {
                650.
            } else {
                450.
            })));
            if key.wrap.is_some() {
                b.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
            }
            let mut l = b.build(&key.text);
            l.break_all_lines(key.wrap.map(|n| n as f32));
            l
        })
    }
}

impl Canvas {
    /// Intrinsic width for content that cannot wrap, e.g. a segmented control.
    pub fn line_width(&mut self, text: &str, size: u16, bold: bool) -> f64 {
        self.text
            .shape(TextKey {
                text: text.into(),
                size,
                bold,
                wrap: None,
            })
            .width()
            .into()
    }

    pub fn paragraph_height(&mut self, text: &str, size: u16, bold: bool, width: f64) -> f64 {
        self.text
            .shape(TextKey::paragraph(text, size, bold, width))
            .height()
            .ceil()
            .into()
    }

    /// Use the same shaped and broken lines as the layout measurement. The
    /// clip also contains a single cluster wider than the available box.
    pub fn paragraph(
        &mut self,
        r: Rect,
        text: &str,
        size: u16,
        bold: bool,
        color: Color,
        center: bool,
    ) {
        if r.width() <= 0. || r.height() <= 0. || text.is_empty() {
            return;
        }
        let key = TextKey::paragraph(text, size, bold, r.width());
        self.clip(r, 0.);
        let layout = self.text.shape(key);
        let (alignment, x) = if center && layout.len() == 1 {
            (
                Alignment::Left,
                (r.center().x - f64::from(layout.width()) / 2.).max(r.x0),
            )
        } else if center {
            (Alignment::Center, r.x0)
        } else {
            (Alignment::Start, r.x0)
        };
        layout.align(
            Some(r.width() as f32),
            alignment,
            AlignmentOptions::default(),
        );
        let y = r.center().y - f64::from(layout.height()) / 2.;
        Self::glyphs(&mut self.scene, layout, x, y, color);
        self.end_clip();
    }
    // Truncate labels at grapheme boundaries. Editors scroll their own layout.
    fn fitted(&mut self, s: &str, size: u16, bold: bool, width: f64) -> String {
        use unicode_segmentation::UnicodeSegmentation;
        let fits = |canvas: &mut Self, t: &str| canvas.line_width(t, size, bold) <= width;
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
            let candidate = format!("{}…", &s[..boundaries[count]]);
            if fits(self, &candidate) {
                best = candidate;
                lo = count + 1;
            } else {
                hi = count
            }
        }
        best
    }
    pub fn text(&mut self, r: Rect, s: &str, size: u16, bold: bool, color: Color, center: bool) {
        if s.is_empty() || r.width() <= 0. || r.height() <= 0. {
            return;
        }
        let label = self.fitted(s, size, bold, r.width());
        if label.is_empty() {
            return;
        }
        let layout = &self.text.cache[&TextKey {
            text: label,
            size,
            bold,
            wrap: None,
        }];
        let x = if center {
            (r.center().x - layout.width() as f64 / 2.).max(r.x0)
        } else {
            r.x0
        };
        let y = r.center().y - layout.height() as f64 / 2.;
        Self::glyphs(&mut self.scene, layout, x, y, color);
    }
    pub(crate) fn glyphs(scene: &mut Scene, layout: &Layout<()>, x: f64, y: f64, color: Color) {
        for line in layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(g) = item {
                    let run = g.run();
                    scene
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
    fn paragraphs_wrap_words_long_tokens_and_rtl_without_altering_labels() {
        let mut canvas = Canvas::default();
        for text in [
            "A translated label that needs extra space",
            "Donaudampfschifffahrtsgesellschaft",
            "مرحبا بالعالم مرحبا بالعالم",
        ] {
            let wide = canvas.paragraph_height(text, 14, true, 600.);
            let narrow = canvas.paragraph_height(text, 14, true, 86.);
            assert!(narrow > wide, "{text}");
            let block = rect(0., 0., 86., narrow);
            canvas.paragraph(block, text, 14, true, rgb(0), false);
            canvas.paragraph(block, text, 14, true, rgb(0), true);
            assert_eq!(narrow, canvas.paragraph_height(text, 14, true, 86.));
            assert!(canvas.fitted(text, 14, true, 86.).ends_with('…'));
        }
    }

    #[test]
    fn short_labels_keep_whole_graphemes() {
        let mut canvas = Canvas::default();
        let label = "e\u{301}cole de design";
        let short = canvas.fitted(label, 14, false, 52.);
        assert!(short.starts_with("e\u{301}"));
        assert!(short.ends_with('…'));
        assert_eq!(canvas.fitted("hi", 14, false, 1.), "");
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

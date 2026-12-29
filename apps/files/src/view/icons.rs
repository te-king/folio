use super::*;
fn file_icon(c: &mut Canvas, area: Rect, kind: Kind) {
    let p = area.center();
    let s = area.height().min(area.width() * 0.77);
    if kind == Kind::Folder {
        let w = s * 0.95;
        let b = rect(p.x - w / 2., p.y - s * 0.35, w, s * 0.74);
        c.shadow(
            b + Vec2::new(0., s * 0.025),
            s * 0.10,
            s * 0.04,
            rgba(0x6262b7, 35),
        );
        c.fill(
            rect(b.x0, b.y0, b.width() * 0.44, s * 0.38),
            s * 0.11,
            rgb(0xa5acf4),
        );
        c.path(
            &[
                (b.x0 + w * 0.29, b.y0),
                (b.x0 + w * 0.36, b.y0),
                (b.x0 + w * 0.55, b.y0 + s * 0.12),
                (b.x0 + w * 0.29, b.y0 + s * 0.12),
            ],
            0.,
            rgb(0xa5acf4),
        );
        c.fill(
            Rect::new(b.x0, b.y0 + s * 0.09, b.x1, b.y1),
            s * 0.10,
            rgb(0xa5acf4),
        );
        let front = Rect::new(b.x0, b.y0 + s * 0.19, b.x1, b.y1);
        c.gradient(
            front,
            s * 0.09,
            front.origin(),
            Point::new(front.x1, front.y1),
            &[rgb(0xc7ccff), rgb(0xb1b8fa)],
        );
        c.border(front, s * 0.09, s * 0.008, rgba(WHITE, 120));
    } else {
        let b = rect(p.x - s * 0.36, p.y - s * 0.45, s * 0.72, s * 0.90);
        let x = b.x0;
        let y = b.y0;
        c.shadow(
            b + Vec2::new(0., s * 0.014),
            s * 0.055,
            s * 0.018,
            rgba(0x615538, 54),
        );
        c.fill(b, s * 0.055, rgb(0xf8f4eb));
        c.path(
            &[
                (b.x1 - s * 0.175, y),
                (b.x1, y + s * 0.175),
                (b.x1 - s * 0.175, y + s * 0.175),
            ],
            0.,
            rgb(0xded9cb),
        );
        c.path(
            &[
                (b.x1 - s * 0.175, y),
                (b.x1 + s * 0.02, y - s * 0.02),
                (b.x1 + s * 0.02, y + s * 0.175),
            ],
            0.,
            rgb(WHITE),
        );
        if kind == Kind::Pdf {
            c.icon(
                "M12 14C7 1 17 1 12 10C2 31 1 18 16 16C25 15 20 25 12 14",
                Point::new(p.x, p.y - s * 0.13),
                s * 0.39,
                rgb(CORAL),
            );
            c.clip(b, s * 0.055);
            c.path(
                &[
                    (x, y + s * 0.62),
                    (x + s * 0.13, y + s * 0.59),
                    (x + s * 0.72, y + s * 0.75),
                    (b.x1, b.y1),
                    (x, b.y1),
                ],
                0.,
                rgb(0xd3d8c7),
            );
            c.path(
                &[
                    (x, y + s * 0.81),
                    (x + s * 0.5, y + s * 0.62),
                    (b.x1, y + s * 0.61),
                    (b.x1, b.y1),
                    (x, b.y1),
                ],
                0.,
                rgb(0xadbfa7),
            );
            c.end_clip();
        } else if kind == Kind::Image {
            c.icon(PHOTO, p, s * 0.44, rgb(MUTED));
        } else {
            for (i, w) in [0.25, 0.48, 0.48, 0.45, 0.32, 0.21].iter().enumerate() {
                c.fill(
                    rect(
                        x + s * 0.12,
                        y + s * (0.236 + 0.101 * i as f64),
                        s * w,
                        s * 0.035,
                    ),
                    s * 0.016,
                    rgb(0xbfc5b7),
                )
            }
        }
    }
}

pub(super) fn thumbnail(
    c: &mut Canvas,
    b: Rect,
    e: &Entry,
    source: &Source,
    previews: &mut Previews,
    cover: bool,
) {
    if e.kind == Kind::Image
        && let Some(image) = previews.get(source, &e.path)
    {
        c.image(b, image, (b.height() * 0.1).min(12.), cover)
    } else {
        file_icon(c, b, e.kind)
    }
}

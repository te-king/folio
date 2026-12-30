use super::*;
fn footer(u: &mut Ui, r: Rect, d: &Browser, count: usize, v: &Viewport) {
    u.c.fill(rect(r.x0 + 16., r.y0, r.width() - 32., 1.), 0., rgb(LINE));
    let pages = count.div_ceil(v.columns);
    let label = if pages > v.rows {
        format!(
            "{}–{} of {count}",
            1 + v.first * v.columns,
            ((v.first + v.rows) * v.columns).min(count)
        )
    } else {
        format!("{count} item{}", if count == 1 { "" } else { "s" })
    };
    let y = r.center().y;
    let mut right = r.x1 - 10.;
    if d.view == View::Grid {
        let track = if r.width() < 365. && pages > v.rows {
            48.
        } else if r.width() < 440. {
            72.
        } else {
            108.
        };
        let x = right - track - 37.;
        u.icon(
            "Zoom in",
            rect(right - 32., y - 16., 32., 32.),
            "M4 12H20M12 4V20",
            17.,
            SOFT,
            Action::Zoom(d.zoom + 1),
        );
        u.icon(
            "Zoom out",
            rect(x - 37., y - 16., 32., 32.),
            "M4 12H20",
            17.,
            SOFT,
            Action::Zoom(d.zoom.saturating_sub(1)),
        );
        u.c.fill(rect(x, y - 2., track, 4.), 2., rgb(0xddddef));
        u.c.fill(
            rect(x, y - 2., track * d.zoom as f64 / 4., 4.),
            2.,
            rgb(0xaaa7df),
        );
        for i in 0..5 {
            let px = x + track * i as f64 / 4.;
            if i == d.zoom {
                u.c.dot(Point::new(px, y), 9., rgb(0xbebfdc));
                u.c.dot(Point::new(px, y), 8., rgb(WHITE));
            }
            u.hit(
                rect(px - track / 8., y - 15., track / 4., 30.),
                Action::Zoom(i),
            )
        }
        right = x - 44.;
    }
    if pages > v.rows {
        right -= 70.;
        u.icon(
            "Previous page",
            rect(right, y - 15., 32., 30.),
            BACK,
            16.,
            SOFT,
            Action::Scroll(-(v.rows as isize)),
        );
        u.icon(
            "Next page",
            rect(right + 35., y - 15., 32., 30.),
            NEXT,
            16.,
            SOFT,
            Action::Scroll(v.rows as isize),
        );
    }
    u.text(
        rect(r.x0 + 18., r.y0, right - r.x0 - 18., r.height()),
        &label,
        13,
        false,
        SOFT,
    );
}

pub(super) fn collection(
    u: &mut Ui,
    mut r: Rect,
    d: &Browser,
    v: &mut Viewport,
    thumbs: &mut Previews,
    highlight: Option<Feed>,
    editor: Option<&mut TextEditor>,
) {
    u.hit(r, Action::ClearSelection);
    let ids = d.visible();
    let footer_h = if r.height() < 230. { 32. } else { 42. };
    let bottom = rect(r.x0, r.y1 - footer_h, r.width(), footer_h);
    r.y1 = bottom.y0;
    if editor.is_some() || !d.query().is_empty() {
        let b = rect(r.x0 + 10., r.y0 + 5., r.width() - 20., 32.);
        u.c.fill(b, 9., rgb(0xf3f4fa));
        u.c.icon(SEARCH, Point::new(b.x0 + 18., b.center().y), 17., rgb(SOFT));
        let field = rect(b.x0 + 35., b.y0, b.width() - 71., 32.);
        if let Some(editor) = editor {
            if d.query().is_empty() && !editor.composing() {
                u.text(field, "Filter this folder", 14, false, SOFT)
            }
            editor.native(u.c, field, "Search files", d.query(), rgb(INK))
        } else {
            u.text(field, d.query(), 14, false, INK)
        }
        u.hit(b, Action::Search);
        u.icon(
            "Clear search",
            rect(b.x1 - 35., b.y0, 35., 32.),
            CLOSE,
            15.,
            SOFT,
            Action::ClearSearch,
        );
        r.y0 += 40.;
    }
    let grid = d.view == View::Grid;
    let pad = if r.width() < 460. || r.height() < 160. {
        5.
    } else {
        14.
    };
    let mut area = inset(r, pad);
    let (cols, rows, line) = if grid {
        let goal =
            [114., 148., 185., 224., 280.][d.zoom] * if r.width() < 460. { 0.73 } else { 1. };
        let cols = ((area.width() / goal).floor() as usize).clamp(1, 12);
        let step = area.width() / cols as f64;
        // Leave room for one label and a legible thumbnail, then distribute
        // the available height equally. Narrow displays favor more rows.
        let row = (step * if r.width() < 460. { 0.66 } else { 0.76 }).clamp(95., 265.);
        let rows = ((area.height() / row).floor() as usize).max(1);
        (cols, rows, (area.height() / rows as f64).min(step * 1.12))
    } else {
        if area.height() > 102. {
            u.text(
                rect(area.x0 + 10., area.y0, 100., 30.),
                "Name",
                13,
                true,
                SOFT,
            );
            if area.width() > 460. {
                u.text(
                    rect(area.x1 - 245., area.y0, 120., 30.),
                    "Modified",
                    13,
                    true,
                    SOFT,
                )
            }
            u.text(
                rect(area.x1 - 86., area.y0, 75., 30.),
                "Size",
                13,
                true,
                SOFT,
            );
            u.c.fill(
                rect(area.x0, area.y0 + 31., area.width(), 1.),
                0.,
                rgb(LINE),
            );
            area.y0 += 34.;
        }
        (
            1,
            ((area.height() / 47.).floor() as usize).max(1),
            47_f64.min(area.height()),
        )
    };
    v.layout(cols, rows, ids, d.selection);
    let start = v.first * cols;
    let page = &ids[start..(start + cols * rows).min(ids.len())];
    let mut paths: Vec<_> = page
        .iter()
        .map(|&i| d.entries()[i].path.as_path())
        .collect();
    if let Some(id) = d.selection {
        paths.push(&d.entries()[id].path);
    }
    thumbs.begin(&paths);
    let step = area.width() / cols as f64;
    if ids.is_empty() {
        let msg = if !d.loaded() {
            "Waiting for folder"
        } else if !d.query().is_empty() {
            "No matching items"
        } else if d.location == Location::Recents {
            "Open a file to see it here"
        } else {
            "This folder is empty"
        };
        u.centered(area, msg, 15, false, SOFT);
    }
    for (i, &id) in page.iter().enumerate() {
        let e = &d.entries()[id];
        let b = rect(
            area.x0 + (i % cols) as f64 * step,
            area.y0 + (i / cols) as f64 * line,
            step,
            line,
        );
        let selected = d.selection == Some(id);
        let marked = highlight.is_some_and(|h| e.matches_feed(h));
        let inner = inset(b, if grid && line > 100. { 4. } else { 1. });
        let rad = if grid { 14. } else { 7. };
        if selected || marked {
            u.c.fill(inner, rad, rgb(if selected { SELECTED } else { 0xe6f6ef }));
            if selected && marked {
                u.c.border(inner, rad, 1.5, rgb(0x88bcae))
            }
        }
        if grid {
            let label = if line > 130. { 34. } else { 25. };
            let image_h = (inner.height() - label - 11.)
                .min(inner.width() * 0.69)
                .min(190.);
            let image_w = (image_h * 1.26).min(inner.width() - 14.);
            let p = inner.center();
            let top = p.y - (image_h + label) / 2. + 3.;
            if image_h > 10. {
                thumbnail(
                    u.c,
                    rect(p.x - image_w / 2., top, image_w, image_h),
                    e,
                    &d.source,
                    thumbs,
                    true,
                );
            }
            u.centered(
                rect(inner.x0 + 4., top + image_h, inner.width() - 8., label),
                &e.name,
                if step < 160. { 13 } else { 16 },
                false,
                INK,
            );
        } else {
            let y = b.center().y;
            thumbnail(
                u.c,
                rect(b.x0 + 10., y - 15., 36., 30.),
                e,
                &d.source,
                thumbs,
                true,
            );
            let extra = if b.width() > 460. {
                u.text(
                    rect(b.x1 - 245., b.y0, 147., line),
                    &e.date(),
                    13,
                    false,
                    SOFT,
                );
                256.
            } else {
                96.
            };
            u.text(
                rect(b.x0 + 58., b.y0, b.width() - 58. - extra, line),
                &e.name,
                14,
                selected,
                INK,
            );
            u.text(
                rect(b.x1 - 86., b.y0, 84., line),
                &e.size(),
                13,
                false,
                SOFT,
            );
        }
        u.button(
            b,
            &format!("{}, {}", e.name, e.size()),
            if selected || e.kind == Kind::Folder {
                Action::Open(d.id(id))
            } else {
                Action::Select(d.id(id))
            },
        );
    }
    footer(u, bottom, d, ids.len(), v);
}

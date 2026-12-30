use super::*;
pub(super) fn header(u: &mut Ui, f: &Frame, d: &Browser, layout: &Layout<FilesSchema>) {
    let r = f.toolbar;
    let y = r.center().y;
    let step = if f.compact { 32. } else { 40. };
    let mut x = r.x0;
    for (icon, a, enabled) in [
        (BACK, Action::Back, !d.back.is_empty()),
        (NEXT, Action::Forward, !d.forward.is_empty()),
    ] {
        let b = rect(x, y - 19., step, 38.);
        if enabled {
            u.icon(
                if matches!(a, Action::Back) {
                    "Back"
                } else {
                    "Forward"
                },
                b,
                icon,
                19.,
                WHITE,
                a,
            )
        } else {
            u.c.icon(icon, b.center(), 19., rgba(WHITE, 125))
        }
        x += step;
    }
    let mut right = r.x1;
    for t in layout.tools.iter().rev() {
        right -= step;
        let (icon, active, action) = match t {
            Tool::Search => (SEARCH, !d.query().is_empty(), Action::Search),
            Tool::View(v) => (
                if *v == View::Grid { GRID } else { LIST },
                *v == d.view,
                Action::View(*v),
            ),
        };
        let b = rect(right, y - 17., step - 3., 34.);
        if active {
            u.c.fill(b, 9., rgba(WHITE, 47));
            u.c.border(b, 9., 1., rgba(WHITE, 140))
        }
        u.icon(
            match t {
                Tool::Search => "Search files",
                Tool::View(View::Grid) => "Grid view",
                Tool::View(View::List) => "List view",
            },
            b,
            icon,
            if f.compact { 17. } else { 19. },
            WHITE,
            action,
        );
    }
    x += if f.compact { 1. } else { 14. };
    if let Some(parent) = d.location.parent() {
        if right - x > 260. {
            let name = parent.name();
            let width = (name.chars().count() as f64 * 11. + 8.).min((right - x) * 0.36);
            let b = rect(x, y - 19., width, 38.);
            u.text(b, &name, 18, false, WHITE);
            u.button(b, &name, Action::Up);
            x += width;
            u.centered(rect(x, y - 19., 26., 38.), "/", 19, false, WHITE);
            x += 30.;
        } else {
            u.icon(
                "Parent folder",
                rect(x, y - 19., 28., 38.),
                UP,
                16.,
                WHITE,
                Action::Up,
            );
            x += 31.;
        }
    }
    u.text(
        rect(x, y - 19., right - x - 6., 38.),
        &d.location.name(),
        if f.compact { 14 } else { 19 },
        true,
        WHITE,
    );
}

pub(super) fn sidebar(u: &mut Ui, frame: &Frame, d: &Browser, places: &[Place], active: bool) {
    let r = frame.sidebar;
    let mut items = vec![];
    for &p in places {
        if let Some(location) = d.place(p) {
            let icon = match p {
                Place::Home => HOME,
                Place::Documents => FILE,
                Place::Downloads => "M12 2V16M6 10L12 16L18 10M3 16V21H21V16",
                Place::Recents => "M22 12A10 10 0 1 0 2 12A10 10 0 1 0 22 12M12 6V12L17 14",
            };
            items.push((location, icon, Action::Place(p)));
        }
    }
    let boundary = items.len();
    for (i, pin) in d.pins.iter().enumerate() {
        let icon = match pin.name().as_str() {
            "Pictures" => PHOTO,
            "Archive" => "M2 4H22V9H2ZM4 9V21H20V9M9 13H15",
            _ => FOLDER,
        };
        items.push((pin.clone(), icon, Action::Pin(i)));
    }
    let compact = r.height() < 365.;
    let line = if compact { 30. } else { 37. };
    let width = (r.width() / (items.len() + 1) as f64).min(66.);
    let mut y = r.y0;
    for (i, (location, icon, a)) in items.into_iter().enumerate() {
        if !frame.compact && i == boundary {
            y += if compact { 4. } else { 20. };
            let h = if compact { 23. } else { 30. };
            u.text(
                rect(r.x0 + 10., y, r.width() - 24., h),
                "Pinned",
                14,
                true,
                WHITE,
            );
            y += h;
        }
        let b = if frame.compact {
            rect(r.x0 + i as f64 * width, y, width - 2., 36.)
        } else {
            rect(r.x0, y, r.width() - 14., line - 2.)
        };
        let selected = match (&d.location, &location) {
            (Location::Dir(path), Location::Dir(base)) if !base.as_os_str().is_empty() => {
                path.starts_with(base)
            }
            _ => location == d.location,
        };
        if selected {
            u.c.fill(b, 9., rgba(WHITE, 46))
        }
        if frame.compact {
            u.icon(&location.name(), b, icon, 19., WHITE, a);
        } else {
            u.c.icon(icon, Point::new(b.x0 + 20., b.center().y), 20., rgb(WHITE));
            u.text(
                rect(b.x0 + 42., y, b.width() - 46., b.height()),
                &location.name(),
                15,
                false,
                WHITE,
            );
            u.button(b, &location.name(), a);
            y += line;
        }
    }
    let b = if frame.compact {
        rect(r.x1 - width, r.y0, width, 36.)
    } else {
        rect(r.x0, r.y1 - 36., r.width() - 14., 36.)
    };
    if active {
        u.c.fill(b, 9., rgba(WHITE, 44))
    }
    if frame.compact {
        u.icon("Ask Folio about files", b, SPARK, 19., WHITE, Action::Ask)
    } else {
        u.c.icon(SPARK, Point::new(b.x0 + 20., b.center().y), 19., rgb(WHITE));
        u.text(
            rect(b.x0 + 42., b.y0, b.width() - 44., 36.),
            "Ask Folio",
            14,
            false,
            WHITE,
        );
        u.button(b, "Ask Folio about files", Action::Ask)
    }
}

use super::*;
use crate::Overlay;
pub(super) struct PanelState<'a> {
    pub page: &'a mut usize,
    pub compact: bool,
    pub data: &'a Calendar,
}
pub(super) fn panel(
    u: &mut Ui,
    r: Rect,
    panel: &Panel,
    gaps: &[Slot],
    stacked: bool,
    state: PanelState,
) {
    u.c.fill(r, 0., rgb(0xf8f9fd));
    u.c.border(r, 0., 1., rgb(LINE));
    let data = state.data;
    let days = data.days();
    let mut events: Vec<_> = data
        .events
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            data.visible[e.group as usize]
                && data.matches(e)
                && days.contains(&e.slot.date)
                && (data.view != View::Month || e.slot.date.month() == data.date.month())
        })
        .collect();
    events.sort_by_key(|(_, e)| (e.slot.date, e.slot.hour));
    let mut rows = vec![];
    if let Some((limit, feed)) = panel.list {
        match feed {
            Feed::Gaps => {
                for &s in gaps.iter().take(limit) {
                    rows.push((
                        s.date.format("%a, %b %-d").to_string(),
                        s.label(),
                        Action::New(s),
                    ));
                }
            }
            Feed::Events => {
                for &(id, e) in events.iter().take(limit) {
                    rows.push((
                        e.title.clone(),
                        format!(
                            "{} · {}",
                            e.slot.date.format("%a %-d"),
                            crate::model::hour(e.slot.hour)
                        ),
                        Action::Inspect(id),
                    ));
                }
            }
        }
    }
    let left = r.x0 + 12.;
    let hi = if stacked { 35. } else { 54. };
    u.text(
        rect(left, r.y0, r.width() - 85., hi),
        &panel.title,
        if stacked { 14 } else { 17 },
        true,
        INK,
    );
    if panel.owner == "focus" {
        u.icon(
            rect(r.x1 - 74., r.y0, 35., hi),
            if state.compact {
                "M9 3H4V8M15 3H20V8M9 21H4V16M15 21H20V16"
            } else {
                "M4 8H9V3M20 8H15V3M4 16H9V21M20 16H15V21"
            },
            17.,
            SOFT,
            Action::Compact,
        );
    }
    u.icon(
        rect(r.x1 - 38., r.y0, 34., hi),
        CLOSE,
        16.,
        SOFT,
        Action::Dismiss,
    );
    let mut y = r.y0 + hi;
    if let Some((label, feed)) = &panel.metric {
        let count = match feed {
            Feed::Events => events.len(),
            Feed::Gaps => gaps.len(),
        };
        let h = if stacked { 22. } else { 48. };
        u.c.fill(rect(left, y, r.width() - 24., h), 7., rgb(0xdff3ec));
        u.text(
            rect(left + 9., y, r.width() - 42., h),
            &format!("{}  {}", count, label),
            if stacked { 12 } else { 14 },
            true,
            0x245c51,
        );
        y += h + 4.;
    }
    let space = r.y1 - y;
    let line = if stacked { 30. } else { 55. };
    let paged = space < line * rows.len() as f64;
    let capacity = ((space - if paged { 23. } else { 0. }) / line)
        .floor()
        .max(1.) as usize;
    let last = rows.len().saturating_sub(1) / capacity;
    let page = (*state.page).min(last);
    *state.page = page;
    if paged {
        u.icon(
            rect(r.x1 - 70., y, 30., 21.),
            BACK,
            15.,
            INK,
            Action::Page(-1),
        );
        if page < last {
            u.icon(
                rect(r.x1 - 39., y, 30., 21.),
                NEXT,
                15.,
                INK,
                Action::Page(1),
            )
        }
        u.text(
            rect(left, y, 88., 21.),
            &format!("{} / {}", page + 1, last + 1),
            12,
            false,
            SOFT,
        );
        y += 22.;
    }
    if rows.is_empty() && panel.list.is_some() {
        u.text(
            rect(left, y, r.width() - 20., 30.),
            "No matches",
            13,
            false,
            SOFT,
        )
    }
    for (title, detail, action) in rows.iter().skip(page * capacity).take(capacity) {
        let b = rect(left, y, r.width() - 24., line.min(r.y1 - y));

        if stacked || b.height() < 40. {
            u.text(
                rect(left, y, b.width() - 24., b.height()),
                &format!("{title}    {detail}"),
                12,
                true,
                INK,
            )
        } else {
            u.text(
                rect(left, y + 5., b.width() - 18., 21.),
                title,
                13,
                true,
                INK,
            );
            u.text(
                rect(left, y + 26., b.width() - 18., 19.),
                detail,
                12,
                false,
                SOFT,
            )
        }
        u.c.icon(
            if matches!(action, Action::Inspect(_)) {
                NEXT
            } else {
                "M12 5V19M5 12H19"
            },
            Point::new(b.x1 - 9., b.center().y),
            17.,
            rgb(0x378976),
        );
        u.c.fill(rect(left, b.y1 - 1., b.width(), 1.), 0., rgb(LINE));
        u.hit(b, *action);
        y += line;
    }
}
pub(super) fn modal(u: &mut Ui, screen: Rect, overlay: &Overlay, data: &Calendar) {
    u.hits.clear();
    u.c.fill(screen, 0., rgba(0x202144, 75));
    let w = (screen.width() - 26.).min(400.);
    let h = match overlay {
        Overlay::Editor(_) => 316.,
        Overlay::Inspect(_) => 190.,
        _ => 174.,
    };
    let b = rect(screen.center().x - w / 2., screen.center().y - h / 2., w, h);
    u.c.shadow(b, 16., 22., rgba(0x171a3c, 48));
    u.c.fill(b, 16., rgb(WHITE));
    let x = b.x0 + 22.;
    let y = b.y0 + 16.;
    let width = w - 44.;
    let mut ok = "Done";
    let field = match overlay {
        Overlay::Editor(d) => {
            u.text(rect(x, y, width, 33.), "New event", 19, true, INK);
            u.centered(
                rect(x + 33., y + 105., width - 66., 32.),
                &format!("{}   {}", d.slot.date.format("%a, %b %-d"), d.slot.label()),
                13,
                true,
                INK,
            );
            u.icon(
                rect(x, y + 105., 32., 32.),
                BACK,
                16.,
                INK,
                Action::Hour(-1),
            );
            u.icon(
                rect(x + width - 32., y + 105., 32., 32.),
                NEXT,
                16.,
                INK,
                Action::Hour(1),
            );
            for (i, g) in Group::ALL.iter().copied().enumerate() {
                u.chip(
                    rect(x + width * i as f64 / 3., y + 157., width / 3. - 4., 35.),
                    g.name(),
                    g == d.group,
                    Action::Group(g),
                )
            }
            ok = "Save event";
            Some((&d.title, "Type a title"))
        }
        Overlay::Prompt(t) => {
            u.text(
                rect(x, y, width, 33.),
                "Ask your Ollama model",
                17,
                true,
                INK,
            );
            ok = "Ask Folio";
            Some((t, "Show three two-hour focus blocks"))
        }
        Overlay::Search => {
            u.text(rect(x, y, width, 33.), "Search events", 19, true, INK);
            Some((&data.query, "Type to filter the calendar"))
        }
        Overlay::Inspect(i) => {
            let e = &data.events[*i];
            u.text(rect(x, y, width, 33.), &e.title, 19, true, INK);
            u.text(
                rect(x, y + 40., width, 25.),
                &format!("{}   {}", e.slot.date.format("%a, %b %-d"), e.slot.label()),
                14,
                false,
                SOFT,
            );
            u.text(rect(x, y + 68., width, 25.), e.group.name(), 14, true, INK);
            u.chip(
                rect(x, b.y1 - 59., 110., 36.),
                "Delete",
                false,
                Action::Delete(*i),
            );
            None
        }
        _ => None,
    };
    if let Some((s, placeholder)) = field {
        let f = rect(x, y + 43., width, 40.);
        u.c.border(f, 8., 1.5, rgb(0xa7a6df));
        if s.is_empty() {
            u.text(inset(f, 8.), placeholder, 14, false, SOFT)
        } else {
            u.c.input(inset(f, 8.), s, rgb(INK))
        }
        u.chip(
            rect(x, b.y1 - 59., 98., 36.),
            "Cancel",
            false,
            Action::Cancel,
        )
    }
    u.chip(
        rect(x + width - 115., b.y1 - 59., 115., 36.),
        ok,
        true,
        Action::Save,
    );
}

pub(super) fn assistant(u: &mut Ui, screen: Rect, ui: &crate::sheet::Interface, model: bool) {
    u.hits.clear();
    let w = (screen.width() - 32.).min(430.);
    let x = (screen.center().x - 350.).max(16.);
    let extra = if model { 44. } else { 0. };
    let y = screen.y1 - 342. - extra;
    let b = rect(x, y, w, 258. + extra);
    u.hit(screen, Action::Cancel);
    u.c.shadow(b + Vec2::new(0., 8.), 18., 18., rgba(INK, 65));
    u.c.fill(b, 18., rgba(0xf9f9ff, 251));
    u.c.border(b, 18., 1., rgb(WHITE));
    u.c.icon(
        "M12 2Q13 11 22 12Q13 13 12 22Q11 13 2 12Q11 11 12 2Z",
        Point::new(x + 28., y + 28.),
        22.,
        rgb(CORAL),
    );
    u.text(
        rect(x + 51., y + 8., w - 110., 40.),
        "Ask Folio",
        18,
        true,
        INK,
    );
    u.icon(
        rect(b.x1 - 47., y + 9., 38., 38.),
        CLOSE,
        18.,
        SOFT,
        Action::Cancel,
    );
    u.text(
        rect(x + 20., y + 48., w - 40., 29.),
        "Local FIS actions",
        13,
        false,
        SOFT,
    );
    let mut options = vec![];
    if model {
        options.push(("Ask your Ollama model…", Action::Prompt));
    }
    if ui.has("focus") {
        options.push((
            if ui.has("compact") {
                "Restore the full list"
            } else {
                "Just show two suggestions"
            },
            Action::Compact,
        ));
        options.push(("Dismiss focus time", Action::Focus));
    } else {
        options.push(("Find two-hour focus blocks", Action::Focus));
        options.push((
            if ui.has("agenda") {
                "Dismiss agenda"
            } else {
                "Show my agenda"
            },
            Action::Agenda,
        ));
    }
    options.push(("Search events", Action::Search));
    for (i, (label, a)) in options.into_iter().enumerate() {
        let r = rect(x + 14., y + 81. + i as f64 * 44., w - 28., 38.);
        u.c.fill(r, 10., rgb(if i == 0 { 0xeae7fb } else { 0xffffff }));
        u.text(
            rect(r.x0 + 13., r.y0, r.width() - 40., 38.),
            label,
            14,
            true,
            INK,
        );
        u.icon(rect(r.x1 - 34., r.y0, 30., 38.), NEXT, 15., SOFT, a);
        u.hit(r, a)
    }
    u.text(
        rect(x + 19., y + 216. + extra, w - 38., 29.),
        &format!("Layers   {}", ui.layers()),
        12,
        false,
        SOFT,
    )
}

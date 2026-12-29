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

    chrome::panel(
        u,
        r,
        stacked,
        panel,
        PanelContent {
            metric: panel.metric.as_ref().map(|(_, feed)| match feed {
                Feed::Events => events.len(),
                Feed::Gaps => gaps.len(),
            }),
            rows,
            row_icon: if matches!(panel.list, Some((_, Feed::Gaps))) {
                "M12 5V19M5 12H19"
            } else {
                NEXT
            },
            compact: (panel.owner == "focus").then_some((state.compact, Action::Compact)),
            dismiss: Action::Dismiss,
            page: state.page,
            turn: Action::Page,
        },
    );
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

    chrome::assistant(u, screen, &ui.layers(), &options, Action::Cancel);
}

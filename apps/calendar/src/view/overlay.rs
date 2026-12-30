use super::*;
use crate::Overlay;
pub(super) struct PanelState<'a> {
    pub forms: &'a mut folio_components::FormState,
    pub layout: &'a mut PanelLayout,
    pub compact: bool,
    pub data: &'a Calendar,
}
pub(super) fn panel<'a>(
    u: &mut Ui,
    r: Rect,
    panel: &Panel,
    gaps: impl Fn() -> &'a [Slot],
    stacked: bool,
    state: PanelState,
) {
    let data = state.data;
    chrome::panel(
        u,
        r,
        stacked,
        panel,
        PanelControls {
            compact: (panel.owner == "focus").then_some((state.compact, Action::Compact)),
            dismiss: Action::Dismiss,
            forms: state.forms,
            layout: state.layout,
            target: Action::Control,
            turn: Action::Page,
        },
        |feed, limit| match feed {
            Feed::Gaps => FeedData::new(gaps().iter(), limit, "M12 5V19M5 12H19", |&s| {
                (
                    s.date.strftime("%a, %b %-d").to_string(),
                    s.label(),
                    Action::New(s),
                )
            }),
            Feed::Events => event_rows(data, limit),
        },
    );
}
fn event_rows(data: &Calendar, limit: usize) -> FeedData<Action> {
    let days = data.days();
    let events = data.events.iter().enumerate().filter(|(_, e)| {
        data.visible[e.group as usize]
            && data.matches(e)
            && days.contains(&e.slot.date)
            && (data.view != View::Month || e.slot.date.month() == data.date.month())
    });
    if limit == 0 {
        return FeedData::from_rows(events.count(), NEXT, std::iter::empty());
    }
    let mut events: Vec<_> = events.collect();
    events.sort_by_key(|(_, e)| (e.slot.date, e.slot.hour));

    FeedData::new(events.into_iter(), limit, NEXT, |(id, e)| {
        (
            e.title.clone(),
            format!(
                "{} · {}",
                e.slot.date.strftime("%a %-d"),
                crate::model::hour(e.slot.hour)
            ),
            Action::Inspect(id),
        )
    })
}

pub(super) fn modal(u: &mut Ui, screen: Rect, overlay: &mut Overlay, data: &Calendar) {
    u.c.fill(screen, 0., rgba(0x202144, 75));
    let w = (screen.width() - 26.).min(400.);
    let (name, h) = match &*overlay {
        Overlay::Editor(_) => ("New event", 316.),
        Overlay::Inspect(i) => (data.events[*i].title.as_str(), 190.),
        Overlay::Search(_) => ("Search events", 174.),
        Overlay::Prompt(..) => ("Ask your Ollama model", 174.),
        _ => return,
    };
    let b = rect(screen.center().x - w / 2., screen.center().y - h / 2., w, h);
    u.begin_dialog(name, b);
    u.c.shadow(b, 16., 22., rgba(0x171a3c, 48));
    u.c.fill(b, 16., rgb(WHITE));
    let x = b.x0 + 22.;
    let y = b.y0 + 16.;
    let width = w - 44.;
    let title_size = if matches!(overlay, Overlay::Prompt(..)) {
        17
    } else {
        19
    };
    u.text(rect(x, y, width, 33.), name, title_size, true, INK);
    let when = |slot: Slot| format!("{}   {}", slot.date.strftime("%a, %b %-d"), slot.label());
    let mut ok = "Done";
    let field = match overlay {
        Overlay::Editor(d) => {
            let time = rect(x + 33., y + 105., width - 66., 32.);
            let value = when(d.slot);
            u.c.access.label(&value, time);
            u.centered(time, &value, 13, true, INK);
            u.icon(
                "Earlier",
                rect(x, y + 105., 32., 32.),
                BACK,
                16.,
                INK,
                Action::Hour(-1),
            );
            u.icon(
                "Later",
                rect(x + width - 32., y + 105., 32., 32.),
                NEXT,
                16.,
                INK,
                Action::Hour(1),
            );
            u.choices(
                "Calendar",
                Group::ALL.map(|g| {
                    (
                        rect(
                            x + width * g as usize as f64 / 3.,
                            y + 157.,
                            width / 3. - 4.,
                            35.,
                        ),
                        g.name(),
                        g == d.group,
                        Action::Group(g),
                    )
                }),
            );
            ok = "Save event";
            d.pending_review = false;
            Some((&mut d.editor, &d.title, "Type a title", "Event name"))
        }
        Overlay::Prompt(t, editor) => {
            ok = "Ask Folio";
            Some((editor, &*t, "Show three two-hour focus blocks", "Ask Folio"))
        }
        Overlay::Search(editor) => Some((
            editor,
            &data.query,
            "Type to filter the calendar",
            "Search events",
        )),
        Overlay::Inspect(i) => {
            let e = &data.events[*i];
            let time = rect(x, y + 40., width, 25.);
            let value = when(e.slot);
            u.c.access.label(&value, time);
            u.text(time, &value, 14, false, SOFT);
            let group = rect(x, y + 68., width, 25.);
            u.c.access.label(e.group.name(), group);
            u.text(group, e.group.name(), 14, true, INK);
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
    if let Some((editor, s, placeholder, label)) = field {
        let f = rect(x, y + 43., width, 40.);
        u.c.border(f, 8., 1.5, rgb(0xa7a6df));
        if s.is_empty() && !editor.composing() {
            u.text(inset(f, 8.), placeholder, 14, false, SOFT)
        }
        editor.native(u.c, inset(f, 8.), label, s, rgb(INK));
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
    let mut options = vec![(
        if ui.has("plan") {
            "Dismiss planner"
        } else {
            "Plan an event"
        },
        Action::Form,
    )];
    if ui.has_offer() {
        options.push(("Review panel change", Action::Ask));
    } else if model {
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

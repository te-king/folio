use super::{Dialog, Layer, actions::CalendarAction as C};
use anyhow::{Context, Result, ensure};
use folio_calendar::{Calendar, Event, Group, Slot, View};
pub(super) fn dispatch(
    c: &mut Calendar,
    action: C,
    value: &str,
    dialog: &mut Option<Dialog>,
    layer: Option<&mut Layer>,
) -> Result<()> {
    match action {
        C::SetView(view) => c.view = view,
        C::Previous => c.navigate(-1),
        C::Next => c.navigate(1),
        C::Today => c.date = c.today,
        C::Group(index) => {
            let visible = c.visible.get_mut(index).context("Unknown calendar")?;
            *visible = !*visible;
        }
        C::Date(index) => {
            c.date = *c.days().get(index).context("Unknown day")?;
            c.view = View::Day;
        }
        C::New(_) | C::Review => {
            let title = if matches!(action, C::Review) {
                ensure!(
                    !value.trim().is_empty() && value.len() <= 256,
                    "Enter a short event title"
                );
                value.trim().to_owned()
            } else {
                String::new()
            };
            let slot = if let C::New(Some((d, h))) = action {
                ensure!(h < 24, "Unknown hour");
                Slot {
                    date: *c.days().get(d).context("Unknown day")?,
                    hour: h,
                    duration: 1,
                }
            } else {
                c.next_free_hour().context("No available times")?
            };
            *dialog = Some(Dialog::Draft(slot, title));
        }
        C::Gap(key) => {
            let slot = c
                .gaps()
                .into_iter()
                .find(|s| s.key() == key)
                .context("That time is no longer free")?;
            *dialog = Some(Dialog::Draft(slot, "Focus time".into()))
        }
        C::Event(id) => {
            c.event(id).context("Unknown event")?;
            *dialog = Some(Dialog::Event(id));
        }
        C::Save => {
            if let Some(Dialog::Draft(s, _)) = *dialog {
                ensure!(value.len() <= 256, "Event title is too long");
                c.add(Event::new(value.trim().into(), Group::Work, s))?;
                if let Some(layer) = layer
                    && layer.panel.field() == Some("title")
                {
                    layer.draft = None;
                }
                *dialog = None;
            }
        }
        C::Remove => {
            if let Some(Dialog::Event(id)) = *dialog {
                c.remove(id);
                *dialog = None;
            }
        }
    }

    Ok(())
}

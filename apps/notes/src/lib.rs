//! Example trusted session app. No access to desktop state, native clients or disk.
use anyhow::{Context, Result, ensure};
use folio_app::{AppId, Descriptor};
use folio_ui::{Editor, SessionApp, SessionView, ask, session_command};
use maud::html;

pub static DESCRIPTOR: Descriptor = Descriptor {
    id: AppId("notes"),
    title: "Notes",
    icon: "paper",
    slots: 1,
    presets: &[],
};
enum Command {
    New,
    Edit(usize),
}
impl std::fmt::Display for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::New => f.write_str("new"),
            Self::Edit(index) => write!(f, "edit-{index}"),
        }
    }
}
impl Command {
    fn decode(command: &str) -> Result<Self> {
        if command == "new" {
            return Ok(Self::New);
        }
        let index = command
            .strip_prefix("edit-")
            .context("Unknown Notes command")?;
        Ok(Self::Edit(index.parse()?))
    }
}
#[derive(Default)]
pub struct Notes {
    notes: Vec<String>,
}
impl SessionApp for Notes {
    fn view(&self) -> SessionView {
        SessionView {
            toolbar: html! {div.spacer{} button.add data-action=(session_command(Command::New)) aria-label="New note"{"+" span{" Note"}}},
            rail: html! {div.spacer{} (ask())},
            section: html! {section.notes{
                h2{"Notes"}
                p{"Saved for this session only."}
                @if self.notes.is_empty(){
                    button.primary data-action=(session_command(Command::New)){"Write your first note"}
                }
                @for (id,note) in self.notes.iter().enumerate().rev(){
                    button.note data-action=(session_command(Command::Edit(id))) title="Edit note"{(note)}
                }
            }},
        }
    }
    fn command(&mut self, command: &str) -> Result<Option<Editor>> {
        let (title, initial) = match Command::decode(command)? {
            Command::New => ("New note", String::new()),
            Command::Edit(index) => (
                "Edit note",
                self.notes.get(index).context("Unknown note")?.clone(),
            ),
        };
        Ok(Some(Editor {
            title,
            initial,
            placeholder: "Write a short note",
            submit: "Save note",
        }))
    }
    fn submit(&mut self, command: &str, value: &str) -> Result<()> {
        let value = value.trim();
        ensure!(
            !value.is_empty() && value.chars().count() <= 512,
            "Enter 1–512 characters"
        );
        match Command::decode(command)? {
            Command::New => self.notes.push(value.into()),
            Command::Edit(index) => {
                *self.notes.get_mut(index).context("Unknown note")? = value.into();
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_or_invalid_edits_leave_notes_intact() -> Result<()> {
        let mut notes = Notes::default();
        notes.submit("new", "First")?;
        assert!(notes.submit("edit-1", "Other").is_err());
        assert!(notes.submit("edit-0", " ").is_err());
        assert_eq!(notes.command("edit-0")?.unwrap().initial, "First");
        notes.submit("edit-0", "Changed")?;
        assert_eq!(notes.notes, ["Changed"]);
        Ok(())
    }
}

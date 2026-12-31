//! Example trusted session app. No access to desktop state, native clients or disk.
use anyhow::{Context, Result, ensure};
use folio_app::{AppId, Descriptor};
use folio_ui::{Editor, SessionApp, SessionView, nav};
use maud::html;

pub static DESCRIPTOR: Descriptor = Descriptor {
    id: AppId("notes"),
    title: "Notes",
    icon: "paper",
    slots: 1,
    presets: &[],
};
#[derive(Default)]
pub struct Notes {
    notes: Vec<String>,
}
impl SessionApp for Notes {
    fn view(&self) -> SessionView {
        SessionView {
            toolbar: html! {div.spacer{} button.add data-action="app:new" aria-label="New note"{"+" span{" Note"}}},
            rail: html! {div.spacer{} (nav("ask","Ask Folio","spark",false))},
            section: html! {section.notes{
                h2{"Notes"}
                p{"Saved for this session only."}
                @if self.notes.is_empty(){
                    button.primary data-action="app:new"{"Write your first note"}
                }
                @for (id,note) in self.notes.iter().enumerate().rev(){
                    button.note data-action=(format!("app:edit-{id}")) title="Edit note"{(note)}
                }
            }},
        }
    }
    fn command(&mut self, command: &str) -> Result<Option<Editor>> {
        let (title, initial) = if command == "new" {
            ("New note", String::new())
        } else {
            ("Edit note", self.notes[self.index(command)?].clone())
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
        if command == "new" {
            self.notes.push(value.into());
        } else {
            let index = self.index(command)?;
            self.notes[index] = value.into();
        }
        Ok(())
    }
}
impl Notes {
    fn index(&self, command: &str) -> Result<usize> {
        let index = command
            .strip_prefix("edit-")
            .context("Unknown Notes command")?
            .parse()?;
        ensure!(index < self.notes.len(), "Unknown note");
        Ok(index)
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

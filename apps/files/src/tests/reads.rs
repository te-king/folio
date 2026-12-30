use super::*;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver},
};

struct Root(PathBuf);
impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn live() -> Result<(Root, Files, Receiver<Message>)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "folio-live-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&path)?;
    let root = Root(path);
    for name in ["A", "B", "C"] {
        fs::create_dir(root.0.join(name))?;
        fs::write(root.0.join(name).join("plan.txt"), name)?;
    }
    let browser = Browser::empty(Source::disk(&root.0)?);
    let mut app = Files::with_browser(sheet::BASE, browser, true)?;
    let (tx, rx) = mpsc::channel();
    app.connect(Box::new(move |m| tx.send(m).is_ok()));
    Ok((root, app, rx))
}
fn next(rx: &Receiver<Message>) -> Message {
    rx.recv_timeout(Duration::from_secs(5))
        .expect("disk worker did not reply")
}

#[test]
fn only_the_latest_navigation_commits_and_folder_failures_are_atomic() -> Result<()> {
    let (root, mut a, rx) = live()?;
    assert!(!a.data.loaded());
    a.data.set_query("start".into());
    a.message(next(&rx));
    assert_eq!(a.data.query(), "start");
    assert_eq!(a.data.entries().len(), 3);
    a.data.set_query(String::new());
    let old = a.data.id(0);
    a.perform(Action::Open(old))?;
    let late = next(&rx);
    // The user selected two other destinations before the first result reached the UI.
    a.perform(Action::Pin(1))?;
    a.perform(Action::Pin(2))?;
    assert!(matches!(a.message(late), Command::Ignore));
    assert_eq!(a.data.location, Location::home());
    assert!(a.data.back.is_empty());
    a.perform(Action::Search)?;
    a.input(Input::Edit(Edit::Insert("plan".into())));
    a.message(next(&rx));
    assert_eq!(a.data.location.name(), "C");
    assert_eq!(a.data.query(), "plan");
    assert!(matches!(a.overlay, Overlay::Search(_)));
    assert_eq!(a.data.back, [Location::home()]);
    assert!(!a.reads.busy());
    assert!(matches!(a.perform(Action::Open(old))?, Command::Ignore));
    assert_eq!(a.data.visible(), [0]);
    let live_id = a.data.id(0);
    fs::rename(root.0.join("C"), root.0.join("renamed"))?;
    a.perform(Action::Refresh)?;
    a.message(next(&rx));
    assert!(!a.notice.is_empty());
    assert_eq!(a.data.id(0), live_id);
    assert_eq!(a.data.query(), "plan");
    assert_eq!(a.data.back, [Location::home()]);
    assert!(a.data.forward.is_empty());
    assert_eq!(a.data.location.name(), "C");
    Ok(())
}

#[test]
fn preview_cancellation_and_model_responses_have_independent_lifetimes() -> Result<()> {
    let (_root, mut a, rx) = live()?;
    a.message(next(&rx));
    a.perform(Action::Pin(1))?;
    a.message(next(&rx));
    let file = a.data.id(0);
    a.perform(Action::Open(file))?;
    let stale = next(&rx);
    a.perform(Action::Cancel)?;
    a.perform(Action::Open(file))?;
    assert!(matches!(a.message(stale), Command::Ignore));
    assert!(matches!(a.overlay, Overlay::Inspect { text: None, .. }));
    a.message(next(&rx));
    assert!(matches!(&a.overlay,Overlay::Inspect{text:Some(s),..} if s=="B"));
    a.perform(Action::Cancel)?;
    a.assistant.model = Some("test".into());
    let _ = a.assistant.request(&a.ui, sheet::GUIDE, "Search")?;
    let ticket = a.assistant.pending_id().unwrap();
    a.perform(Action::Back)?;
    a.message(next(&rx));
    assert_eq!(a.data.location, Location::home());
    assert_eq!(a.data.forward, [Location::Dir("B".into())]);
    assert_eq!(a.assistant.pending_id(), Some(ticket));
    model_reply(&mut a, Ok(SEARCH_TASK.into()));
    let _ = a.assistant.request(&a.ui, sheet::GUIDE, "Rename")?;
    assert!(matches!(
        a.message(Message::Model(Reply {
            id: ticket,
            result: Ok("@drop assistant;".into())
        })),
        Command::Ignore
    ));
    assert!(a.assistant.pending());
    model_reply(&mut a, Ok(SEARCH_TASK.replace("Search", "Find")));
    assert_eq!(a.ui.layout.panel.as_ref().unwrap().title, "Find");
    Ok(())
}

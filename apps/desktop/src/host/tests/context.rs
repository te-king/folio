//! Watch real programs over the accessibility bus.
use super::*;
use folio_context::{Kind, Seen, Snapshot, State};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

/// Answers at once, and reports each request.
struct Model(mpsc::Sender<String>);
impl folio_assistant::Provider for Model {
    fn answer(&self, r: &folio_assistant::Request, _: &dyn Fn() -> bool) -> Result<String> {
        self.0.send(r.prompt.clone())?;
        Ok(if r.prompt.contains("= \"Lunch\"") {
            include_str!("../../../../../examples/panel.html").into()
        } else {
            "<aside hidden></aside>".into()
        })
    }
}

fn look(c: &Client, id: WindowId) -> Option<&Snapshot> {
    match c.state.watching.seen(id)? {
        Seen::Window(window) => Some(window),
        _ => None,
    }
}
fn wait(c: &mut Client, what: &str, done: impl Fn(&Client) -> bool) {
    let start = Instant::now();
    while !done(c) {
        c.read_guest();
        if c.state.poll() {
            c.update();
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "{what}: {:?}",
            c.state.watching.seen(FIRST)
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    c.dom.resolve_at_time_origin();
}
fn labels(window: &Snapshot) -> Vec<&str> {
    window.elements.iter().map(|e| e.label.as_str()).collect()
}
fn start(script: &str) -> Result<Client> {
    let mut c = client(1280, 800);
    c.state.windows.launch(["Notes".into()], false);
    c.update();
    c.embed_ready(&[&["/usr/bin/python3".into(), "-c".into(), script.into()]])?;
    c.read_guest();
    c.dom.resolve_at_time_origin();
    Ok(c)
}

#[test]
#[ignore = "requires GTK3, PyGObject and an AT-SPI session bus"]
fn interaction_watch_follows_a_program_until_it_is_stopped() -> Result<()> {
    let mut c = start(
        r#"import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, GLib
def show(title, *children):
    window = Gtk.Window(title=title)
    window.set_default_size(400, 300)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    for child in children:
        box.add(child)
    window.add(box)
    window.show_all()
subject = Gtk.Entry(text="Lunch")
secret = Gtk.Entry(text="hunter2", visibility=False)
send = Gtk.Button(label="Send")
count = Gtk.Label(label="0")
def sent(button):
    count.set_text(subject.get_text())
    show("Second", Gtk.Label(label="Sent mail"))
send.connect("clicked", sent)
subject.connect("activate", sent)
show("Draft <b>", subject, secret, send, count)
Gtk.main()"#,
    )?;
    let second = WindowId {
        client: 0,
        number: 1,
    };
    assert!(c.state.watching.seen(FIRST).is_none() && !c.state.watching.watches(FIRST));
    c.click("#window-native-0-0 .watch");
    assert!(c.dom.get_element_by_id("seen").is_none());
    c.click("[data-action=watch]");
    wait(&mut c, "first look", |c| look(c, FIRST).is_some());
    let window = look(&c, FIRST).unwrap();
    assert_eq!(window.title, "Draft <b>");
    assert!(!format!("{window:?}").contains("hunter2"));
    let kinds: Vec<_> = window
        .elements
        .iter()
        .map(|e| (e.kind, e.value.as_deref()))
        .collect();
    assert!(kinds.contains(&(Kind::Field, Some("Lunch"))), "{kinds:?}");
    assert!(kinds.contains(&(Kind::Password, None)), "{kinds:?}");
    assert!(labels(window).contains(&"Send"));
    let list = c.dom.get_element_by_id("seen").unwrap();
    assert!(!c.dom.get_node(list).unwrap().children.is_empty());
    if let Ok(path) = std::env::var("FOLIO_CONTEXT_PREVIEW") {
        let pixels = render(&mut c.dom, 1280, 800);
        image::save_buffer(path, &pixels, 1280, 800, image::ColorType::Rgba8)?;
    }

    // The list stays in place while the program changes.
    c.click("[data-action=cancel]");
    assert!(c.dom.query_selector(".watch.watching").unwrap().is_some());
    c.click("#wayland-0-0");
    c.enter();
    wait(&mut c, "a new window", |c| {
        look(c, second).is_some_and(|w| labels(w).contains(&"Sent mail"))
            && look(c, FIRST).is_some_and(|w| labels(w).contains(&"Lunch"))
    });

    c.state.command(App::Guest(second), "context", "")?;
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("[data-action=unwatch]");
    assert!(c.dom.get_element_by_id("seen").is_none());
    assert!(c.dom.query_selector(".watch.watching").unwrap().is_none());
    for id in [FIRST, second] {
        assert!(c.state.watching.seen(id).is_none());
    }
    Ok(())
}

#[test]
#[ignore = "requires GTK3, PyGObject and an AT-SPI session bus"]
fn interaction_watch_offers_panels_that_fit_the_window() -> Result<()> {
    let mut c = start(
        r#"import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, GLib
window = Gtk.Window(title="Trip")
window.set_default_size(400, 300)
box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
plan = Gtk.Entry(text="Lunch")
clock = Gtk.Label(label="Ticks 0")
for child in [plan, Gtk.Entry(text="hunter2", visibility=False), clock]:
    box.add(child)
window.add(box)
window.show_all()
count = 0
def tick():
    global count
    count += 1
    clock.set_text("Ticks %d" % count)
    return True
GLib.timeout_add(100, tick)
plan.connect("activate", lambda entry: entry.set_text("Done"))
Gtk.main()"#,
    )?;
    let (tx, requests) = mpsc::channel();
    let pace = folio_assistant::Pace {
        settle: Duration::from_millis(50),
        patience: Duration::from_millis(200),
        rest: Duration::from_millis(50),
    };
    let app = App::Guest(FIRST);
    c.state.assistant = crate::assistant::Assistant::with(Model(tx), "small".into(), None, pace);
    c.state.command(app, "watch", "")?;
    wait(&mut c, "a suggestion", |c| {
        c.state.assistant.suggestion(app).is_some()
    });
    let sent: Vec<_> = requests.try_iter().collect();
    assert!(sent.iter().all(|r| !r.contains("hunter2")), "{sent:?}");
    assert!(sent.last().unwrap().contains(folio_html::SUGGEST));
    // The clock alone is no reason to ask again.
    let quiet = Instant::now();
    while quiet.elapsed() < Duration::from_secs(1) {
        c.state.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(requests.try_recv().is_err());

    c.update();
    c.dom.resolve_at_time_origin();
    assert!(c.state.panels.get(app).is_none());
    if let Ok(path) = std::env::var("FOLIO_CHIP_PREVIEW") {
        let pixels = render(&mut c.dom, 1280, 800);
        image::save_buffer(path, &pixels, 1280, 800, image::ColorType::Rgba8)?;
    }
    c.click("[data-action=open-suggestion]");
    assert!(c.state.panels.popup(app));
    assert!(c.dom.query_selector(".chip").unwrap().is_none());

    // The program moves on. The panel stays until the user closes it.
    c.click("#wayland-0-0");
    c.enter();
    wait(&mut c, "the next request", |c| {
        look(c, FIRST).is_some_and(|w| w.describe(1000).contains("Done"))
    });
    let next = requests.recv_timeout(Duration::from_secs(5))?;
    assert!(next.contains("= \"Done\"") && next.contains("<aside"));
    assert!(c.state.panels.get(app).is_some());

    c.state.command(app, "unwatch", "")?;
    assert!(c.state.assistant.suggestion(app).is_none());
    Ok(())
}

/// Older versions of GTK 4 give away what such a field hides.
#[test]
#[ignore = "requires GTK4, PyGObject and an AT-SPI session bus"]
fn interaction_watch_never_reads_hidden_fields_in_gtk4() -> Result<()> {
    let mut c = start(
        r#"import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk
def show(app):
    window = Gtk.ApplicationWindow(application=app, title="Sign in")
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    for widget in [Gtk.Label(label="Welcome"), Gtk.Entry(text="hunter2", visibility=False),
                   Gtk.PasswordEntry(text="hunter3"), Gtk.TextView()]:
        box.append(widget)
    widget.get_buffer().set_text("A letter")
    window.set_child(box)
    window.present()
app = Gtk.Application()
app.connect("activate", show)
app.run([])"#,
    )?;
    c.state.command(App::Guest(FIRST), "watch", "")?;
    wait(&mut c, "first look", |c| {
        look(c, FIRST).is_some_and(|w| labels(w).contains(&"Welcome"))
    });
    let window = look(&c, FIRST).unwrap();
    assert!(!format!("{window:?}").contains("hunter"), "{window:?}");
    let values: Vec<_> = window
        .elements
        .iter()
        .filter_map(|e| e.value.as_deref())
        .collect();
    assert_eq!(values, ["A letter"]);
    let withheld = window
        .elements
        .iter()
        .filter(|e| e.states.contains(&State::Withheld));
    assert_eq!(withheld.count(), 2);
    Ok(())
}

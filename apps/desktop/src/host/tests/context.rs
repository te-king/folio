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
        let id = |what: &str| {
            let line = r.prompt.lines().find(|line| line.contains(what))?;
            line.split_whitespace().next()
        };
        let (Some(plan), Some(ticks)) = (id("= \"Lunch\""), id("text \"Ticks")) else {
            return Ok("<aside hidden></aside>".into());
        };
        Ok(format!(
            r#"<aside aria-label="Trip plan">
  <label>Price<input type="number" name="price" min="0" max="100" step="1" value="2"></label>
  <output data-live="{plan}">Plan</output>
  <output data-calc="{ticks} * 1000 + price">Cost</output>
</aside>"#
        ))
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
status = Gtk.Label(label="Open")
for child in [plan, Gtk.Entry(text="hunter2", visibility=False), clock, status]:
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
def sent(entry):
    if entry.get_text() == "Lunch":
        entry.set_text("Dinner")
    else:
        status.set_text("Booked")
plan.connect("activate", sent)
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

    // What the panel shows is always current, without the model.
    let outputs = |c: &Client| -> Vec<String> {
        let found = c.dom.query_selector_all(".panel output strong").unwrap();
        let text = |&id| c.dom.get_node(id).unwrap().text_content();
        found.iter().map(text).collect()
    };
    let cost = |c: &Client| outputs(c)[1].parse::<i64>().unwrap();
    assert_eq!(outputs(&c)[0], "Lunch");
    c.click("[data-action='increase:price']");
    let before = cost(&c);
    assert_eq!(before % 1000, 3);
    wait(&mut c, "a later cost", |c| cost(c) >= before + 2000);
    if let Ok(path) = std::env::var("FOLIO_LIVE_PREVIEW") {
        let pixels = render(&mut c.dom, 1280, 800);
        image::save_buffer(path, &pixels, 1280, 800, image::ColorType::Rgba8)?;
    }
    c.click("#wayland-0-0");
    c.enter();
    wait(&mut c, "the new plan", |c| outputs(c)[0] == "Dinner");
    assert_eq!(cost(&c) % 1000, 3, "the user's own number stays");
    std::thread::sleep(Duration::from_millis(500));
    assert!(requests.try_recv().is_err());

    // Something else has changed, so the model may have a better idea.
    c.enter();
    wait(&mut c, "the next state", |c| {
        look(c, FIRST).is_some_and(|w| labels(w).contains(&"Booked"))
    });
    let next = requests.recv_timeout(Duration::from_secs(5))?;
    assert!(next.contains("= \"Dinner\"") && next.contains("<aside"));
    assert_eq!(outputs(&c)[0], "Dinner");

    // Folio keeps nothing of a window that it does not watch.
    c.state.command(app, "unwatch", "")?;
    c.update();
    c.dom.resolve_at_time_origin();
    assert!(c.state.assistant.suggestion(app).is_none());
    assert_eq!(outputs(&c), ["—", "—"]);
    Ok(())
}

/// Writes the same panel whenever it can find these elements.
struct Booking;
impl folio_assistant::Provider for Booking {
    fn answer(&self, r: &folio_assistant::Request, _: &dyn Fn() -> bool) -> Result<String> {
        let id = |what: &str| {
            let line = r.prompt.lines().find(|line| line.contains(what)).unwrap();
            line.split_whitespace().next().unwrap()
        };
        Ok(format!(
            r#"<aside aria-label="Booking help">
  <label>Guest<input type="text" name="guest" value="Anna &amp; Bo"></label>
  <button data-fill="{}" data-with="guest">Use this name</button>
  <button data-fill="{}" data-with="{} / 2">Two to a table</button>
  <button data-press="{}">Book now</button>
</aside>"#,
            id("field \"Name\""),
            id("number \"Tables\""),
            id("text \"Guests 8"),
            id("button \"Book\""),
        ))
    }
}

#[test]
#[ignore = "requires GTK3, PyGObject and an AT-SPI session bus"]
fn interaction_watch_acts_only_after_review() -> Result<()> {
    use crate::state::Dialog;
    let mut c = start(
        r#"import gi
gi.require_version("Gtk", "3.0")
from gi.repository import Gtk
window = Gtk.Window(title="Table")
window.set_default_size(400, 300)
box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
name = Gtk.Entry(text="Nobody")
name.get_accessible().set_name("Name")
tables = Gtk.SpinButton.new_with_range(0, 9, 1)
tables.get_accessible().set_name("Tables")
book = Gtk.Button(label="Book")
status = Gtk.Label(label="Open")
for child in [Gtk.Label(label="Guests 8"), name, tables, book, status]:
    box.add(child)
window.add(box)
window.show_all()
book.connect("clicked", lambda _: status.set_text("Booked %s %d" % (name.get_text(), tables.get_value())))
Gtk.main()"#,
    )?;
    let app = App::Guest(FIRST);
    let pace = folio_assistant::Pace {
        settle: Duration::from_millis(50),
        patience: Duration::from_millis(200),
        rest: Duration::from_millis(50),
    };
    c.state.assistant = crate::assistant::Assistant::with(Booking, "small".into(), None, pace);
    c.state.command(app, "watch", "")?;
    wait(&mut c, "a suggestion", |c| {
        c.state.assistant.suggestion(app).is_some()
    });
    c.update();
    c.dom.resolve_at_time_origin();
    c.click("[data-action=open-suggestion]");
    let value = |c: &Client, label: &str| {
        let element = look(c, FIRST)?.elements.iter().find(|e| e.label == label)?;
        element.value.clone()
    };
    let idle = |c: &Client| c.state.dialog.is_none();

    // Nothing happens before the user agrees, or if they do not.
    c.click("[data-action='act:1']");
    let text = |c: &Client| {
        let modal = c.dom.query_selector(".modal").unwrap().unwrap();
        c.dom.get_node(modal).unwrap().text_content()
    };
    for part in ["Fill in the field “Name”", "“Nobody”", "“Anna & Bo”"] {
        assert!(text(&c).contains(part), "{}", text(&c));
    }
    if let Ok(path) = std::env::var("FOLIO_ACT_PREVIEW") {
        let pixels = render(&mut c.dom, 1280, 800);
        image::save_buffer(path, &pixels, 1280, 800, image::ColorType::Rgba8)?;
    }
    c.click("[data-action=cancel]");
    assert!(c.state.command(app, "confirm-change", "").is_err());
    let quiet = Instant::now();
    wait(&mut c, "a pause", |_| {
        quiet.elapsed() > Duration::from_millis(500)
    });
    assert_eq!(value(&c, "Name").as_deref(), Some("Nobody"));

    // The program has to be as it was in the review.
    c.click("[data-action='act:1']");
    let Some(Dialog::Act(act)) = c.state.dialog.as_mut().map(|d| &mut d.kind) else {
        panic!("Expected a review")
    };
    act.element.value = Some("Someone".into());
    c.click("[data-action=confirm-change]");
    wait(&mut c, "a refusal", idle);
    let error = c.state.error.take().unwrap();
    assert!(error.contains("Nothing was done"), "{error}");

    c.click("[data-action='act:1']");
    c.click("[data-action=confirm-change]");
    wait(&mut c, "the name", |c| {
        idle(c) && value(c, "Name").as_deref() == Some("Anna & Bo")
    });
    c.click("[data-action='act:2']");
    c.click("[data-action=confirm-change]");
    wait(&mut c, "the tables", |c| {
        idle(c) && value(c, "Tables").as_deref() == Some("4")
    });
    c.click("[data-action='act:3']");
    assert!(text(&c).contains("Press the button “Book”"));
    c.click("[data-action=confirm-change]");
    wait(&mut c, "the booking", |c| {
        idle(c) && look(c, FIRST).is_some_and(|w| labels(w).contains(&"Booked Anna & Bo 4"))
    });
    assert!(c.state.error.is_none());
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

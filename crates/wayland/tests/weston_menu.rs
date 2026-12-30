//! Optional check against Weston 14's specific menu layout. Keep this separate
//! from CI checks that also run against other Weston versions.
use folio_wayland::{Compositor, Input, Launch, WindowId};
use std::time::{Duration, Instant};

#[test]
#[ignore = "requires the Weston Terminal 14 context menu"]
fn open_terminal_from_menu() -> anyhow::Result<()> {
    let display = Compositor::start(
        &[Launch {
            argv: &["weston-terminal".into(), "--shell=/bin/cat".into()],
            size: (700, 520),
        }],
        || {},
    )?;
    let id = WindowId::first(0);
    let target = display.control(id);
    let wait = Duration::from_secs(4);
    let first = display.wait_for_frame(id, wait)?;
    target.input(Input::Focus(true));
    target.input(Input::Motion(200., 170.));
    target.input(Input::Button {
        code: 0x111,
        down: true,
    });
    let start = Instant::now();
    let menu = loop {
        let menu = display.wait_for_frame(id, wait.saturating_sub(start.elapsed()))?;
        if menu.layers.len() > first.layers.len() {
            break menu;
        }
    };
    target.input(Input::Button {
        code: 0x111,
        down: false,
    });
    let layer = menu.layers.last().unwrap();
    let (x, y) = layer.origin;
    // Weston ignores a quick release following the initial menu grab. Move
    // into the first row (Open Terminal) after that grace period.
    std::thread::sleep(Duration::from_millis(550));
    target.input(Input::Motion(x as f64 + 90., y as f64 + 47.));
    std::thread::sleep(Duration::from_millis(100));
    for down in [true, false] {
        target.input(Input::Button { code: 0x110, down });
    }
    let sibling = WindowId {
        client: 0,
        number: 1,
    };
    let frame = display.wait_for_frame(sibling, wait)?;
    assert_eq!(frame.size, first.size);
    Ok(())
}

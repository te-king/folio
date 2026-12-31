//! Run the actual Winit + Vello host on a private outer Smithay display.
//! Use a software Vulkan driver that presents via Wayland SHM.
use anyhow::{Result, ensure};
use folio_wayland::{Compositor, Frame, Input, Launch, WindowId};
use std::time::{Duration, Instant};

const HOST: WindowId = WindowId::first(0);
const WAIT: Duration = Duration::from_secs(15);

// The wallpaper outside the guest changes only when the modal scrim appears.
// Synchronize on its presentation, independent of GTK and renderer timing.
fn corner(frame: &Frame) -> [u8; 4] {
    frame.layers[0].pixels[..4].try_into().unwrap()
}

fn wait_for_review(display: &Compositor, wallpaper: [u8; 4], visible: bool) -> Result<()> {
    let start = Instant::now();
    loop {
        ensure!(start.elapsed() < WAIT, "Host did not change modal state");
        let frame = display.wait_for_frame(HOST, WAIT.saturating_sub(start.elapsed()))?;
        if (corner(&frame) != wallpaper) == visible {
            return Ok(());
        }
    }
}

#[test]
#[ignore = "requires GTK3, PyGObject and software Vulkan with Wayland SHM"]
fn outer_close_can_be_cancelled_then_confirmed() -> Result<()> {
    let args = [
        env!("CARGO_BIN_EXE_folio").into(),
        "--no-layout".into(),
        "--size".into(),
        "800x600".into(),
        "--embed".into(),
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/print-studio").into(),
    ];
    let display = Compositor::start(
        &[Launch {
            argv: &args,
            size: (800, 600),
        }],
        || {},
    )?;
    let wallpaper = corner(&display.wait_for_frame(HOST, WAIT)?);
    let host = display.control(HOST);
    let key = |code| {
        for down in [true, false] {
            host.input(Input::Key { code, down });
        }
    };
    host.input(Input::Focus(true));
    host.close();
    wait_for_review(&display, wallpaper, true)?;
    key(1); // Escape
    wait_for_review(&display, wallpaper, false)?;
    host.close();
    wait_for_review(&display, wallpaper, true)?;
    key(15); // Tab to Keep working
    key(15); // Tab to Quit Folio
    key(28); // Enter
    let start = Instant::now();
    loop {
        ensure!(
            start.elapsed() < WAIT
                && display.wait_for_updates(WAIT.saturating_sub(start.elapsed())),
            "Folio did not quit"
        );
        if let Some(exit) = display.take().exits.remove(&HOST.client) {
            return exit.map_err(anyhow::Error::msg);
        }
    }
}

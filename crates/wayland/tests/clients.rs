//! Exercises independently packaged clients over the private WAYLAND_SOCKET.
use anyhow::Result;
use folio_wayland::{Guest, Input};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(5);

#[test]
#[ignore = "requires weston-simple-shm on PATH"]
fn independent_shm_client_keeps_drawing() -> Result<()> {
    let client = Guest::start(&["weston-simple-shm".into()], (640, 480), || {})?;
    let first = client.wait_for_frame(WAIT)?;
    let start = Instant::now();
    loop {
        let next = client.wait_for_frame(WAIT.saturating_sub(start.elapsed()))?;
        if next.layers[0].pixels != first.layers[0].pixels {
            break;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal on PATH"]
fn terminal_reconfigures_and_accepts_keyboard_input() -> Result<()> {
    let client = Guest::start(
        &["weston-terminal".into(), "--shell=/bin/cat".into()],
        (640, 480),
        || {},
    )?;
    let frame = client.wait_for_frame(WAIT)?;
    let control = client.control();
    eprintln!("First frame {}x{}", frame.size.0, frame.size.1);
    control.resize((870, 570));
    let start = Instant::now();
    let resized = loop {
        let next = client.wait_for_frame(WAIT.saturating_sub(start.elapsed()))?;
        if next.size.0 > frame.size.0 && next.size.1 > frame.size.1 {
            break next;
        }
    };
    eprintln!("Resized {}x{}", resized.size.0, resized.size.1);
    control.input(Input::Focus(true));
    for code in [30, 48, 46, 28] {
        for down in [true, false] {
            control.input(Input::Key { code, down });
        }
    }
    let start = Instant::now();
    loop {
        let next = client.wait_for_frame(WAIT.saturating_sub(start.elapsed()))?;
        if next.size.0 == resized.size.0
            && next.size.1 == resized.size.1
            && next.layers[0].pixels != resized.layers[0].pixels
        {
            break;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires weston-image on PATH"]
fn photo_subsurface_receives_scroll() -> Result<()> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/files/assets/Hills.jpg");
    let client = Guest::start(
        &["weston-image".into(), path.into_os_string()],
        (760, 560),
        || {},
    )?;
    let first = client.wait_for_frame(WAIT)?;
    assert_eq!(first.layers.len(), 2);
    let photo = &first.layers[1];
    assert!(photo.origin.1 > 0 && photo.height < first.layers[0].height);
    let control = client.control();
    // Weston Image zooms at the pointer with Ctrl+wheel.
    control.input(Input::Focus(true));
    control.input(Input::Key {
        code: 29,
        down: true,
    });
    control.input(Input::Motion(300., 240.));
    control.input(Input::Axis(0., -15.));
    control.input(Input::Key {
        code: 29,
        down: false,
    });
    let start = Instant::now();
    loop {
        let next = client.wait_for_frame(WAIT.saturating_sub(start.elapsed()))?;
        if next.layers[1].pixels != photo.pixels {
            break;
        }
    }
    Ok(())
}

#[test]
fn startup_rejects_missing_program_and_invalid_layout() {
    assert!(Guest::start(&[], (100, 100), || {}).is_err());
    assert!(Guest::start(&["unused".into()], (0, 100), || {}).is_err());
}

#[test]
#[ignore = "requires Unix socket pairs"]
fn early_exit_does_not_leave_the_host_waiting() -> Result<()> {
    let client = Guest::start(&["/bin/false".into()], (640, 480), || {})?;
    let reason = client
        .wait_for_frame(WAIT)
        .err()
        .expect("no Wayland client")
        .to_string();
    assert!(reason.contains("exited"), "{reason}");
    Ok(())
}

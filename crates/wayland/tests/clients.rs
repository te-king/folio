//! Exercises independently packaged clients over the private WAYLAND_SOCKET.
use anyhow::Result;
use folio_wayland::{Compositor, Cursor, Frame, Input, Launch, WindowId};
use std::ffi::OsString;
const FIRST: WindowId = WindowId {
    client: 0,
    number: 0,
};

fn start(argv: &[OsString], size: (i32, i32)) -> Result<Compositor> {
    Compositor::start(&[Launch::new(argv, size)], || {})
}
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(5);

#[test]
#[ignore = "requires weston-simple-shm on PATH"]
fn independent_shm_client_keeps_drawing() -> Result<()> {
    let client = start(&["weston-simple-shm".into()], (640, 480))?;
    let first = client.wait_for_frame(FIRST, WAIT)?;
    let start = Instant::now();
    loop {
        let next = client.wait_for_frame(FIRST, WAIT.saturating_sub(start.elapsed()))?;
        if next.layers[0].pixels != first.layers[0].pixels {
            break;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal on PATH"]
fn terminal_reconfigures_and_accepts_keyboard_input() -> Result<()> {
    let client = start(
        &["weston-terminal".into(), "--shell=/bin/cat".into()],
        (640, 480),
    )?;
    let frame = client.wait_for_frame(FIRST, WAIT)?;
    let control = client.control(FIRST);
    eprintln!("First frame {}x{}", frame.size.0, frame.size.1);
    control.resize((870, 570));
    let start = Instant::now();
    let resized = loop {
        let next = client.wait_for_frame(FIRST, WAIT.saturating_sub(start.elapsed()))?;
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
        let next = client.wait_for_frame(FIRST, WAIT.saturating_sub(start.elapsed()))?;
        if next.size.0 == resized.size.0
            && next.size.1 == resized.size.1
            && next.layers[0].pixels != resized.layers[0].pixels
        {
            break;
        }
    }
    Ok(())
}

// Weston 13 paints the photo into the toplevel. Weston 14 uses a child
// surface. Compare the centre of the image so focus changes to the frame
// or differences between window titles cannot satisfy either test.
fn photo_pixels(frame: &Frame) -> Vec<u8> {
    let layer = match frame.layers.as_slice() {
        [flat] => flat,
        [parent, photo] => {
            assert!(photo.origin.1 > 0 && photo.height < parent.height);
            photo
        }
        layers => panic!("Unexpected photo layer count {}", layers.len()),
    };
    let (w, h) = (layer.width as usize, layer.height as usize);
    assert!(w >= 128 && h >= 128);
    let x = (w / 2 - 64) * 4;
    layer
        .pixels
        .chunks_exact(w * 4)
        .skip(h / 2 - 64)
        .take(128)
        .flat_map(|row| &row[x..x + 128 * 4])
        .copied()
        .collect()
}

#[test]
#[ignore = "requires weston-image on PATH"]
fn photo_receives_scroll() -> Result<()> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/launch/Hills.jpg");
    let client = start(&["weston-image".into(), path.into_os_string()], (760, 560))?;
    let first = client.wait_for_frame(FIRST, WAIT)?;
    let photo = photo_pixels(&first);
    let control = client.control(FIRST);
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
        let next = client.wait_for_frame(FIRST, WAIT.saturating_sub(start.elapsed()))?;
        if photo_pixels(&next) != photo {
            break;
        }
    }
    Ok(())
}

#[test]
fn startup_rejects_missing_program_and_invalid_layout() {
    assert!(start(&[], (100, 100)).is_err());
    assert!(start(&["unused".into()], (0, 100)).is_err());
}

#[test]
#[ignore = "requires Unix socket pairs"]
fn early_exit_does_not_leave_the_host_waiting() -> Result<()> {
    let client = start(&["/bin/false".into()], (640, 480))?;
    let reason = client
        .wait_for_frame(FIRST, WAIT)
        .err()
        .expect("no Wayland client")
        .to_string();
    assert!(reason.contains("exited"), "{reason}");
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal and weston-simple-shm on PATH"]
fn popup_is_composited_then_dismissed_on_focus_transfer() -> Result<()> {
    let second = WindowId::first(1);
    let display = Compositor::start(
        &[
            Launch::new(
                &["weston-terminal".into(), "--shell=/bin/cat".into()],
                (640, 480),
            ),
            Launch::new(&["weston-simple-shm".into()], (400, 300)),
        ],
        || {},
    )?;
    let terminal = display.control(FIRST);
    let base = display.wait_for_frame(FIRST, WAIT)?;
    let other = display.wait_for_frame(second, WAIT)?;
    terminal.input(Input::Focus(true));
    for dismiss in ["escape", "outside", "pressed", "switch-held", "switch"] {
        terminal.input(Input::Motion(200., 170.));
        let open = terminal
            .input_with_token(Input::Button {
                code: 0x111,
                down: true,
            })
            .unwrap();
        let start = Instant::now();
        let center = loop {
            let menu = display.wait_for_frame(FIRST, WAIT.saturating_sub(start.elapsed()))?;
            if menu.layers.len() > base.layers.len() {
                let layer = menu.layers.last().unwrap();
                assert!(layer.origin.0 > 0 && layer.origin.1 > 0);
                break Input::Motion(
                    layer.origin.0 as f64 + layer.width as f64 / (2. * layer.scale as f64),
                    layer.origin.1 as f64 + layer.height as f64 / (2. * layer.scale as f64),
                );
            }
        };
        if dismiss != "switch-held" {
            terminal.input(Input::Button {
                code: 0x111,
                down: false,
            });
        }
        let press = |motion| {
            terminal.input(motion);
            terminal
                .input_with_token(Input::Button {
                    code: 0x110,
                    down: true,
                })
                .unwrap()
        };
        let mut cancelled = None;
        match dismiss {
            "escape" | "pressed" => {
                if dismiss == "pressed" {
                    cancelled = Some(press(center));
                }
                for down in [true, false] {
                    terminal.input(Input::Key { code: 1, down });
                }
            }
            "outside" => {
                cancelled = Some(press(Input::Motion(550., 410.)));
                terminal.input(Input::Button {
                    code: 0x110,
                    down: false,
                });
            }
            _ => {
                if dismiss == "switch-held" {
                    cancelled = Some(open);
                }
                display.control(second).input(Input::Focus(true));
            }
        }
        loop {
            let next = display.wait_for_frame(FIRST, WAIT.saturating_sub(start.elapsed()))?;
            if next.layers.len() == base.layers.len() {
                break;
            }
        }
        assert_eq!(
            display.take().cancelled_presses,
            cancelled.into_iter().collect(),
            "{dismiss}"
        );
        if dismiss == "pressed" {
            terminal.input(Input::Button {
                code: 0x110,
                down: false,
            });
        }
        if dismiss == "switch-held" {
            terminal.input(Input::Button {
                code: 0x111,
                down: false,
            });
            terminal.input(Input::Focus(true));
        }
    }
    let start = Instant::now();
    terminal.close();
    loop {
        let next = display.wait_for_frame(second, WAIT.saturating_sub(start.elapsed()))?;
        if next.layers[0].pixels != other.layers[0].pixels {
            break;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires weston-image on PATH"]
fn two_toplevels_from_one_process_close_independently() -> Result<()> {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/launch");
    let display = start(
        &[
            "weston-image".into(),
            assets.join("Hills.jpg").into(),
            assets.join("Coast.jpg").into(),
        ],
        (700, 540),
    )?;
    let sibling = WindowId {
        client: 0,
        number: 1,
    };
    let a = display.wait_for_frame(FIRST, WAIT)?;
    let b = display.wait_for_frame(sibling, WAIT)?;
    assert!(photo_pixels(&a) != photo_pixels(&b));
    display.control(FIRST).close();
    let control = display.control(sibling);
    control.resize((880, 660));
    let start = Instant::now();
    loop {
        let resized = display.wait_for_frame(sibling, WAIT.saturating_sub(start.elapsed()))?;
        if resized.size.0 > b.size.0 {
            break;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal on PATH"]
fn a_stale_sender_cannot_type_into_another_window() -> Result<()> {
    let argv = ["weston-terminal".into(), "--shell=/bin/cat".into()];
    let peer = WindowId::first(1);
    let display = Compositor::start(
        &[
            Launch::new(&argv, (680, 480)),
            Launch::new(&argv, (680, 480)),
            Launch::new(&["/nonexistent/folio-test".into()], (680, 480)),
        ],
        || {},
    )?;
    let first = display.control(FIRST);
    let second = display.control(peer);
    display.wait_for_frame(FIRST, WAIT)?;
    display.wait_for_frame(peer, WAIT)?;
    assert!(display.take().exits[&2].is_err());
    first.input(Input::Focus(true));
    first.input(Input::Key {
        code: 42,
        down: true,
    }); // Hold Shift during the transfer.
    second.input(Input::Focus(true));
    first.input(Input::Focus(false)); // Delayed blur belongs to the old target.
    for control in [&first, &second] {
        for _ in 0..14 {
            for down in [true, false] {
                control.input(Input::Key { code: 50, down });
            }
        }
    }
    // Only one run of letters should appear, in the second window. Ignore
    // decorations, the leftmost cursor and antialiasing differences.
    let start = Instant::now();
    for id in [peer, FIRST] {
        loop {
            let frame = display.wait_for_frame(id, WAIT.saturating_sub(start.elapsed()))?;
            let img = &frame.layers[0];
            let ink = |x: usize| {
                img.pixels
                    .chunks_exact(img.width as usize * 4)
                    .skip(29)
                    .take(40)
                    .map(|row| {
                        row[x * 4..(x + 88) * 4]
                            .chunks_exact(4)
                            .filter(|p| p[0] > 100)
                            .count()
                    })
                    .sum::<usize>()
            };
            if id == peer && ink(40) < 100 {
                continue;
            }
            assert_eq!(ink(185), 0, "keys delivered twice");
            if id == FIRST {
                assert_eq!(ink(40), 0, "unfocused window received input");
            }
            break;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal on PATH"]
fn a_program_chooses_its_pointer_image_on_every_entry() -> Result<()> {
    let argv = ["weston-terminal".into(), "--shell=/bin/cat".into()];
    let display = start(&argv, (680, 480))?;
    display.wait_for_frame(FIRST, WAIT)?;
    let control = display.control(FIRST);
    control.input(Input::Focus(true));
    for _ in 0..2 {
        control.input(Input::Motion(200., 200.));
        let start = Instant::now();
        loop {
            if let Some(Cursor::Image { image, hotspot }) = display.take().cursor {
                assert!(hotspot.0 > 0 && hotspot.0 < image.width as i32);
                break;
            }
            assert!(start.elapsed() < WAIT);
            display.wait_for_updates(WAIT);
        }
        control.input(Input::Leave);
    }
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal on PATH"]
fn programs_start_on_a_display_that_is_already_running() -> Result<()> {
    let argv = ["weston-terminal".into(), "--shell=/bin/cat".into()];
    let mut display = Compositor::start(&[], || {})?;
    assert!(!display.wait_for_updates(Duration::from_millis(50)));
    assert!(
        display
            .launch(Launch::new(&["/nonexistent/folio-test".into()], (1, 1)))
            .is_err()
    );
    // The failed launch used up an index.
    for index in 1..3 {
        assert_eq!(display.launch(Launch::new(&argv, (680, 480)))?, index);
        let id = WindowId::first(index);
        display.wait_for_frame(id, WAIT)?;
        display.control(id).close();
        assert!(display.take().exits.is_empty());
        let start = Instant::now();
        // The display outlives its last program.
        while !display.take().exits.contains_key(&index) {
            assert!(start.elapsed() < WAIT);
            display.wait_for_updates(WAIT);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires Unix socket pairs"]
fn a_program_can_finish_its_work_after_disconnecting() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("folio-detach-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let argv = ["sh", "-c", "exec 3>&-; sleep 1; echo done > saved"].map(OsString::from);
    let mut display = Compositor::start(&[], || {})?;
    display.launch(Launch {
        dir: Some(&dir),
        ..Launch::new(&argv, (100, 100))
    })?;
    let start = Instant::now();
    while !display.take().exits.contains_key(&0) {
        assert!(start.elapsed() < WAIT);
        display.wait_for_updates(WAIT);
    }
    assert!(!dir.join("saved").exists());
    while !dir.join("saved").exists() {
        assert!(start.elapsed() < WAIT, "The program was ended early");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
#[ignore = "requires weston-terminal and weston-simple-shm on PATH"]
fn a_program_can_open_another_one_and_connect_again() -> Result<()> {
    let argv = [
        "weston-terminal".into(),
        "--shell=/usr/bin/weston-simple-shm".into(),
    ];
    let display = start(&argv, (680, 480))?;
    display.wait_for_frame(FIRST, WAIT)?;
    let other = WindowId::first(1);
    let (mut opener, mut title, mut painted) = (None, None, false);
    let start = Instant::now();
    while !painted || title.is_none() {
        assert!(start.elapsed() < WAIT, "The second program did not appear");
        display.wait_for_updates(WAIT);
        let mut changes = display.take();
        opener = changes.connected.remove(&1).or(opener);
        title = changes.titles.remove(&other).or(title);
        painted |= matches!(
            changes.windows.get(&other),
            Some(folio_wayland::Update::Present(Some(_)))
        );
    }
    assert_eq!(opener, Some(Some(0)));
    assert_eq!(title.as_deref(), Some("simple-shm"));
    Ok(())
}

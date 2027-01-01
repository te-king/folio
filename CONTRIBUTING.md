# Contributing to Folio

Use Linux and the Rust toolchain specified in `rust-toolchain.toml`. Run these from the workspace root.

```sh
cargo fmt --all -- --check
sh scripts/check-boundaries.sh
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo test --locked -p folio-assistant loopback_protocol -- --ignored
cargo run --locked -p folio-eval -- replay tools/eval/reference.json
cargo build --locked --workspace
./scripts/check-render.sh
```

Run `cargo test --locked -p folio-shell` for window policy tests without a display or compositor. Keep the shell independent of app models, Blitz, Wayland and file I/O. Translate input and client IDs in the desktop adapter. Test focus and placement decisions in the shell, then compare rendered frames and input ownership in the desktop tests. Include 720/721, 1111/1112 and 1180/1181 logical pixels when changing the responsive layout.

Run `cargo test --locked -p folio-desktop --lib tests::rendering` for incremental rendering. These tests exercise real Blitz nodes, selection, scrolling, thumbnail updates and Vello CPU output. When changing a template, check both node identity for the parts that should survive and pixel equivalence with a fresh render.

Run `cargo test --locked -p folio-desktop --lib windows::layout` for the persistence tests. `examples/side-by-side.json` is the shared fixture. Use temporary files for writable tests. The native integration suite restarts two terminals and checks that they return to their places.

For the real client tests, install `weston`, `libxkbcommon-dev` and `xkb-data` on Ubuntu. With a private writable `XDG_RUNTIME_DIR`, run the following without starting an outer compositor.

```sh
cargo test --locked -p folio-wayland --test clients -- --ignored
cargo test --locked -p folio-desktop --lib embedded_ -- --ignored
```

These exercise multiple independent programs, two windows from one process, animated SHM buffers, image subsurfaces, Ctrl+wheel zoom, menu grabs and keyboard focus transfers. The desktop tests type through Blitz into a terminal running `/bin/cat` and inspect actual Vello pixels after window switches, resizing, overlap and popup creation.

The X11 tests need `xwayland` and GTK 3 with PyGObject. Run them with `dbus-run-session -- cargo test --locked -p folio-wayland --test x11 -- --ignored`.

With Weston 14, `cargo test --locked -p folio-wayland --test weston_menu -- --ignored` also selects **Open Terminal** in the real popup and waits for the new toplevel. Use `cargo test --locked -p folio-desktop --lib weston_title_bar -- --ignored` to check drag transfer from a client-side header. Both checks depend on that version’s decoration or menu layout.

The loopback test starts a temporary HTTP listener. It needs no installed model. The render checks write to `target/render-check`. Use `FOLIO_BIN=target/release/folio` for a release binary and `FOLIO_OUT` to change the output directory. Make previews with `--root examples/launch` so they show no personal files.

- Keep Files domain logic independent of the window and rendering stack.
- Put shared visual rules in `apps/desktop/ui/desktop.css`. Test a single window, paired windows, `--cascade`, the saved `examples/side-by-side.json` layout and a 390 × 844 viewport. Use `--no-layout` for isolated live tests, or point `--layout` at a temporary copy to test saving.
- Keep trusted raw HTML confined to built-in markup and CSS. Use escaped interpolation for labels, paths, user data and model text.
- For a new model feature, update the typed contract, guide, tests and examples together. Test a rejected fragment and a successful interaction.
- Retain the evaluator's independence from the native host. Record model and suite names with measurements.

Read [Architecture](docs/Architecture.md) and [HTML panels](docs/HTML.md) for the current boundaries.

## Native interactions

Run the normal workspace tests for framing, reply validation, window routing and model grants. For the [live integrations](docs/Interactions.md), install `libreoffice-calc libreoffice-gtk3 python3-uno python3-gi gir1.2-gtk-3.0 gir1.2-atspi-2.0 at-spi2-core dbus-daemon`. Use a private runtime directory and session bus.

```sh
export XDG_RUNTIME_DIR="$(mktemp -d)"
export GSETTINGS_BACKEND=memory
unset NO_AT_BRIDGE
/usr/bin/python3 tests/interaction/providers.py
dbus-run-session -- cargo test --locked -p folio-desktop --lib interaction_ -- --ignored --test-threads=1
```

These tests exercise real GTK and LibreOffice windows through the popup, reject an ambiguous accessibility target, verify stale proposals and read back the spreadsheet formula. They use disposable documents.

To run the real window without a screen, install a software Vulkan driver such as `mesa-vulkan-drivers`:

```sh
export XDG_RUNTIME_DIR="$(mktemp -d)"
WGPU_BACKEND=vulkan LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- \
    cargo test --locked -p folio-desktop --test live -- --ignored
```

`crates/interaction/tests/typed.rs` tests schema validation and matching receipts. The Print Studio test exercises typed drafts, selection, undo and action cancellation. Set `FOLIO_PROOF_PREVIEW` to an absolute PNG output path when running that integration test to export the review dialog.

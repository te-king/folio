# Contributing to Folio

## Set up a Linux checkout

Start from the repository root. On a fresh Ubuntu 24.04 runner with Git,
Bash and passwordless sudo, use the same setup as GitHub Actions.

```sh
./scripts/setup-linux.sh --system
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
```

`--system` installs the build tools, fonts, Weston clients, GTK, accessibility
and LibreOffice test dependencies through apt. On an existing machine or an
unprivileged runner, omit `--system` to leave system packages alone. With
curl, CA certificates and a C compiler, you can still test individual Rust
crates without a graphical session.

```sh
./scripts/setup-linux.sh
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
cargo test --locked -p folio-interaction --test typed
cargo test --locked -p folio-interaction --no-default-features
```

The script reuses rustup or installs a checksum-verified copy for GNU/Linux
x86-64 or arm64. It selects the compiler and components in
[`rust-toolchain.toml`](rust-toolchain.toml) and fetches the host dependencies
in `Cargo.lock`. It leaves shell profiles unchanged. If the home directory is
read-only, set `CARGO_HOME` and `RUSTUP_HOME` to writable directories outside the
checkout before setup and keep those variables in subsequent shells. With a
populated cache, `CARGO_NET_OFFLINE=true ./scripts/setup-linux.sh` works offline.

See [scheduled development](docs/Automation.md) for resuming work from GitHub.

## Check changes

Run these from the workspace root.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo test --locked -p folio-ollama loopback_protocol -- --ignored
cargo test --locked -p folio-desktop --lib interaction_model_ -- --ignored --test-threads=1
cargo run --locked -p folio-eval -- replay tools/eval/reference.json
cargo run --locked -p folio-eval -- replay tools/eval/native-reference.json
cargo build --locked --workspace
./scripts/check-render.sh
```

Run `cargo test --locked -p folio-shell` for window policy tests without a display or compositor. Keep the shell independent of app models, Blitz, Wayland and file I/O. Translate input and client IDs in the desktop adapter. Test focus and placement decisions in the shell, then compare rendered frames and input ownership in the desktop tests. Include 720/721, 1111/1112 and 1180/1181 logical pixels when changing the responsive layout.

Run `cargo test --locked -p folio-desktop --lib tests::rendering` for incremental rendering. These tests exercise real Blitz nodes, selection, scrolling, thumbnail updates and Vello CPU output. When changing a template, check both node identity for the parts that should survive and pixel equivalence with a fresh render.

Run `cargo test --locked -p folio-desktop --lib windows::layout` for the persistence tests. Keep `examples/side-by-side.json` as the version 1 fixture. Use temporary profiles for writable tests. The native integration suite includes two labeled terminals that restart in reverse launch order.

For the real client tests, install `weston`, `libxkbcommon-dev` and `xkb-data` on Ubuntu. With a private writable `XDG_RUNTIME_DIR`, run the following without starting an outer compositor.

```sh
cargo test --locked -p folio-wayland --test clients -- --ignored
cargo test --locked -p folio-desktop --lib embedded_ -- --ignored
```

These exercise multiple independent programs, two windows from one process, animated SHM buffers, image subsurfaces, Ctrl+wheel zoom, menu grabs and keyboard focus transfers. The desktop tests type through Blitz into a terminal running `/bin/cat` and inspect actual Vello pixels after window switches, resizing, overlap and popup creation.

The `embedded_modal_` tests run a small Rust Wayland client over the private application socket. They reuse a surface, change xdg-dialog hints without repainting and verify keyboard delivery during and after quit review. They also exercise the dock, phone menu, a pending Alt+Tab choice and fallback focus when Files is minimized or closed. Run both with `cargo test --locked -p folio-desktop --lib embedded_modal_ -- --ignored`. They need no toolkit support for xdg-dialog. The same client exercises a delayed first frame, unmapping and remapping an independent document in `cargo test --locked -p folio-desktop --lib embedded_fallback_ -- --ignored`. It advances on keyboard input so the test checks which document actually received Enter.

The `embedded_input_` test uses that private client to hold Ctrl and a pointer button through a rapid unmap and remap. It checks the actual sequence of keyboard and button events, a second touch, a queued move and a later press on the same button. The Weston Terminal menu test also covers dismissal during a press and a focus switch with the menu button held.

With Weston 14, `cargo test --locked -p folio-wayland --test weston_menu -- --ignored` also selects **Open Terminal** in the real popup and waits for the new toplevel. Use `cargo test --locked -p folio-desktop --lib weston_title_bar -- --ignored` to check drag transfer from a client-side header. Both checks depend on that version’s decoration or menu layout.

To exercise the actual Winit host close path, use a private runtime directory, GTK 3, PyGObject and a software Vulkan driver with Wayland SHM presentation. On a system with Mesa Lavapipe, select its installed ICD if necessary. This test runs Folio on a private Smithay display with Print Studio inside it. It cancels one close request and confirms the next using the keyboard.

```sh
export XDG_RUNTIME_DIR="$(mktemp -d)"
WGPU_BACKEND=vulkan LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- \
    cargo test --locked -p folio-desktop --test host_quit -- --ignored
```

Run `cargo test --locked -p folio-desktop --lib windows::native` to check different first-frame and close orderings without GTK.

The GTK tests exercise two documents with competing dialogs, nested prompts, parent changes and two clients that decline their first close request. The replacement test sends Enter to the new prompt and checks which document receives focus when it closes. Run the GTK tests with the same private runtime directory.

```sh
dbus-run-session -- cargo test --locked -p folio-desktop --lib interaction_quit_ -- --ignored --test-threads=1
dbus-run-session -- cargo test --locked -p folio-desktop --lib interaction_native_dialog_ -- --ignored --test-threads=1
```

The loopback and desktop generation tests start temporary HTTP listeners on ephemeral ports. They need no installed model. The desktop tests hold replies open to check socket closure, plugin invalidation and retries.

The render checks write to `target/render-check`. Use `FOLIO_BIN=target/release/folio` for a release binary and `FOLIO_OUT` to change the output directory. Keep previews based on demo data.

- Keep Calendar and Files domain logic independent of the window and rendering stack.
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

`crates/interaction/tests/typed.rs` tests schema validation and matching receipts. The Print Studio test exercises typed drafts, selection, undo and action cancellation. Set `FOLIO_PROOF_PREVIEW` to an absolute PNG output path when running that integration test to export the review dialog.

Run `cargo test --locked -p folio-desktop --lib html_press_` for mouse and touch activation across cancellation, dialog replacement and unrelated updates. The GTK `interaction_press_` tests hold a press through a new Print Studio proof proposal and a selection refresh that keeps the same control mounted.

The Print Studio test `interaction_model_refines_print_preview_before_applying` uses the desktop HTTP client with a scripted loopback server. It checks touch and keyboard input, the model request, unsaved edits and the difference between updating the preview and applying it. Run it with the GTK integration tests. This checks the workflow independently of local model quality.

The live-update tests in `apps/desktop/src/state/interaction/tests/subscriptions.rs` use real local streams. The GTK tests send Alt+C for the app API and Alt+O with arrow keys for live AT-SPI. They check that native keyboard focus survives updates. A separate GTK client disables and immediately restores a slider to test revocation. The provider tests cover partial registration, event ownership and rejected role or schema changes. The live Calc test confirms a change, selects another cell through Wayland and requires a fresh inspection. The Python suite checks real UNO range and sheet changes, silent permission changes, callback cleanup and revocation when an edit is reverted during a fragmented confirmation.

To check the model boundary, run `cargo test --locked -p folio-desktop --lib interaction::tests::subscriptions`. These tests hold back a worker notification while the desktop receives input and check that stale changes cannot be approved. The GTK integration `interaction_native_selection_invalidates_generation_and_allows_retry` changes the Print Studio selection with Alt+C, delivers a delayed model reply, then approves a fresh panel. It uses the production request and reply paths with scripted HTML and requires no Ollama server.

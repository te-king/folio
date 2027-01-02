# Contributing to Folio

Use Linux and the Rust version in `rust-toolchain.toml`. [Architecture](docs/Architecture.md) explains how the parts fit together.

## Checks

These need no display. CI runs them all.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
sh scripts/check-boundaries.sh
cargo test --locked --workspace
cargo build --locked --workspace
./scripts/check-render.sh
cargo run --locked -p folio-eval -- replay tools/eval/reference.json
cargo test --locked -p folio-assistant loopback_protocol -- --ignored
```

Tests that run real programs are ignored by default. Give them a private runtime directory first:

```sh
export XDG_RUNTIME_DIR="$(mktemp -d)" GSETTINGS_BACKEND=memory
```

| Tests | Needs on Ubuntu | Command |
| --- | --- | --- |
| Wayland programs | `weston` | `cargo test -p folio-wayland --test clients -- --ignored` |
| Programs in the desktop | `weston` | `cargo test -p folio-desktop --lib embedded_ -- --ignored` |
| X11 programs | `xwayland python3-gi gir1.2-gtk-3.0` | `dbus-run-session -- cargo test -p folio-wayland --test x11 -- --ignored` |
| Blur on the GPU | `mesa-vulkan-drivers` | `WGPU_BACKEND=vulkan LIBGL_ALWAYS_SOFTWARE=1 cargo test -p folio-desktop --lib gpu_ -- --ignored` |
| The real window | `mesa-vulkan-drivers python3-gi gir1.2-gtk-3.0` | `WGPU_BACKEND=vulkan LIBGL_ALWAYS_SOFTWARE=1 dbus-run-session -- cargo test -p folio-desktop --test live -- --ignored` |
| App controls | see [the CI file](.github/workflows/ci.yml) | `dbus-run-session -- cargo test -p folio-desktop --lib interaction_ -- --ignored --test-threads=1` |

`weston_menu` and `weston_title_bar` also need Weston 14, because they depend on its exact layout.

## Rules

- Keep `folio-shell` free of apps, rendering, Wayland and files. Translate input and window IDs in the desktop.
- Keep `folio-files` free of the display. Its templates live in `apps/desktop/src/files`.
- Escape labels, paths, user data and model text. Only built-in markup and CSS may be raw.
- After a template change, check that the parts which should survive keep their nodes, and that the pixels match a fresh render. The tests in `host/tests/rendering.rs` show how.
- After a layout change, test 720 and 721, 1111 and 1112, and 1180 and 1181 pixels, plus `--cascade` and a 390 × 844 window.
- Change the panel contract, its guide, tests and examples together. Cover a rejected fragment and a working one.
- Use `--no-layout` for live tests, and `--root examples/launch` for screenshots, so that neither touches your own files.

## Evaluating models

`folio-eval` sends a model the same requests as Ask Folio and scores its panels. It needs no display.

```sh
cargo run --locked -p folio-eval -- run MODEL_NAME --json target/run.json
cargo run --locked -p folio-eval -- replay target/run.json
```

Add `--url` and `--key-file` for a server other than Ollama. `tools/eval/reference.json` holds hand-written answers. It tests the scorer, not a model.

# Folio

A Rust desktop experiment for Linux. Calendar, Files, the floating dock and Ask Folio share one HTML document and a responsive stylesheet. [Blitz](https://github.com/DioxusLabs/blitz) handles HTML, CSS, input and layout. Vello paints the native window and headless snapshots.

![Two Folio windows with an inset white workspace and a floating dock](previews/desktop.png)

## Try it

The workspace pins Rust 1.96.0. On Linux, install a native build toolchain, pkg-config, Fontconfig, libxkbcommon development files, XKB data and a sans-serif font such as Noto Sans. On Ubuntu, the keyboard packages are `libxkbcommon-dev xkb-data`. A graphical session with a working wgpu backend is needed for live interaction. The headless commands use Vello CPU.

```sh
cargo run --locked -p folio-desktop
cargo run --locked -p folio-desktop -- --app calendar --panel examples/focus.html
cargo run --locked -p folio-desktop -- --app files --root "$HOME/Documents"
```

Use the dock to switch apps or show both windows. Narrow layouts show the active app. In Calendar, pick **Focus time**, choose an open block and review it before saving. In Files, use **Ask Folio** to try **Quick search**, **Images** or **Largest files**. Dismiss a panel with its × button. Calendar changes last for the session. Files defaults to sample content and browses an explicit root read-only. The demo date defaults to 13 May 2026 and accepts `--date YYYY-MM-DD`.

| Calendar | Files |
| --- | --- |
| ![Calendar](previews/calendar.png) | ![Files](previews/files.png) |
| ![Calendar with focus suggestions](previews/focus.png) | ![Files with image suggestions](previews/files-images.png) |

See the narrow [Calendar](previews/narrow.png) and [Files](previews/files-narrow.png) previews.

## Embed a Wayland app

Folio can run a separate Wayland application inside a `<folio-surface>`. Install the `weston` package for the first two examples. You do not need to start Weston. Smithay hosts the client on a private connection.

```sh
cargo run --locked -p folio-desktop -- --app files --embed weston-image apps/files/assets/Hills.jpg
cargo run --locked -p folio-desktop -- --app calendar --embed weston-terminal
cargo run --locked -p folio-desktop -- --embed mousepad --disable-server examples/focus.html
```

![Folio Files beside a separate Weston Image process showing Hills.jpg](previews/wayland.png)

Put `--embed` last. Its remaining arguments go directly to the program. Without `--app` or `--panel`, the guest gets its own window. Click the surface to type. Use the title bar to minimize, maximize or request close. Use the dock to return to the same running app or pair it with the active Folio app. To capture the first frame without a desktop session, add `--snapshot wayland.png` before `--embed`. Static `--html` export cannot include a live client.

**Run only trusted programs.** They retain your user permissions, including file access outside the Files root. A private Wayland connection provides display isolation only. Use a new application instance and save work before exiting Folio. The preview owns the launched process and shuts it down on exit. Assistant HTML cannot launch programs or grant access to a surface.

## Change an interface with HTML

Edit [examples/focus.html](examples/focus.html) and rerun the command above. For example, reduce the limit to show only two suggestions.

```html
<aside aria-label="Focus time" data-highlight="gaps">
  <output data-count="gaps">Open blocks</output>
  <ol data-feed="gaps" data-limit="2"></ol>
</aside>
```

With an installed local Ollama model, add `--model MODEL_NAME`. Ask Folio proposes a complete HTML fragment. The host validates the proposed elements and attributes, shows the source for review and applies it only after confirmation. The prompt, app instructions and previous panel definition go to loopback. File contents, calendar entries and live input values stay in the host. Data typed into a prompt is part of the prompt.

## Export or test

```sh
cargo build --locked --workspace
target/debug/folio --html desktop.html --snapshot desktop.png
target/debug/folio-calendar --size 390x844 --panel examples/focus.html --snapshot phone.png
target/debug/folio-files --panel examples/search.html --html search.html
target/debug/folio-eval replay tools/eval/reference.json
./scripts/check-render.sh
```

HTML exports are static, self-contained documents. Use the native binary for actions. Inspect exports before sharing them, especially when using `--root`. They include visible file names and previews. `folio-preview` also opens the paired view.

## Current boundary

Folio runs inside one native window. The nested compositor currently hosts one xdg-shell window and its shared-memory subsurfaces. Programs that draw their own title bar can show it inside the Folio frame. Additional windows, popups, GPU-only buffers, clipboard sharing and IME integration are unsupported. The status indicators and clock remain illustrative. A standalone desktop session, movable windows and mobile hardware support are future work.

The earlier FIS implementation and measurements are preserved in [the pre-pivot revision](https://github.com/te-king/folio/tree/215ecc2). This workspace uses HTML throughout.

[Architecture](docs/Architecture.md) · [Design](docs/Design.md) · [HTML contract](docs/HTML.md) · [Evaluation](docs/Evaluation.md) · [Contributing](CONTRIBUTING.md)

# Folio Calendar

A Linux desktop prototype written in Rust. Calendar renders a native Vello scene from Folio Interface Sheets (FIS). The same scene can be presented through winit or exported without a window.

![Focus time rendered by the Rust application](previews/focus.png)

[Week](previews/calendar.png) · [Agenda](previews/agenda.png) · [Compact](previews/compact.png) · [Narrow](previews/narrow.png)

## Run

The prebuilt archive targets x86-64 Linux with glibc 2.39 or newer. The executable uses system fonts and a Vulkan driver. Extract it, enter its directory and run `./folio-calendar`. The source workspace needs Rust 1.93 or later, Cargo, a C linker, system fonts, Fontconfig and a compute-capable Vulkan driver. Mesa lavapipe can render in software. A live window uses Wayland or X11. A snapshot needs a working graphics driver but no display server.

```sh
cargo build --locked --release
./target/release/folio-calendar --date 2026-05-13
./target/release/folio-calendar --window --focus
```

The default desktop study shows the floating dock and wallpaper inside one OS window. Use `--window` for a standalone client with its own title bar, edge resizing, dragging and window controls. The shell background is drawn with gradients. The clock, indicators and other app icons are illustrative. The actual window manager handles moves and resizes. Reduced-width layouts switch to a horizontal navigation row and move the panel below the calendar.

## Try the layer model

1. Press Space or click **Ask Folio**. Choose **Find two-hour focus blocks**. FIS highlights availability and adds a side panel.
2. Select a proposed block, then save it. This creates a two-hour session event. Checkboxes control which calendars are visible. Hidden meetings still block availability.
3. Press **C**. The compact layer masks the metric and overrides the list limit. Press **C** again to restore it.
4. Press **F** to dismiss the panel. The event stays in the calendar. Press **A** for an agenda of the filtered events.
5. Press **/**, type part of an event title and press Enter. Escape clears the active filter. Selecting an event opens its details.

| Key | Action |
| --- | --- |
| Space | Open local actions or the optional model prompt |
| F / C / A | Toggle focus, compact focus or agenda |
| D / W / M | Day, weekday grid or month |
| Left / Right / T | Previous period, next period or today |
| N / Enter | New event or accept the current form |
| Escape | Cancel, clear filter or dismiss the side panel |

Click a free hour to start a one-hour event. In the event form, type a title and use the arrows to adjust the time. The week runs Monday to Friday. The sample uses local dates and whole hours from 9 am to 5 pm. Focus blocks are nonoverlapping pairs of free hours over the displayed period, including earlier days. The calendar starts with three sample entries in the starting week. Edits are in memory only. No external calendars, disk storage, notifications or real accounts are connected.

## Send FIS

[The base document](apps/calendar/fis/calendar.fis) declares the frame, toolbar actions, navigation and calendar. The host parses the files into a component tree, checks the allowed structure and bindings, then draws typed components. The shell owns the dock and system controls.

Start the interactive client with `--stdin` and paste full declarations. For a timed replay with the source checkout, run the following command.

```sh
for file in apps/calendar/fis/0*.fis; do
    cat "$file"
    sleep 3
done | ./target/release/folio-calendar --stdin --date 2026-05-13
```

The reader accepts fragmented UTF-8, multiple directives and multiline layers. Each complete directive is one transaction. Closing stdin leaves the live window open. In snapshot or one-frame mode, stdin is consumed through EOF before rendering.

```css
@layer review {
  @create panel#review in #workspace { title: "My week"; }
  @create metric#total in #review {
    value: count($visibleEvents);
    label: "Events";
  }
  @create list#events in #review {
    items: $visibleEvents;
    limit: 3;
  }
}
@layer quiet {
  @remove #total;
  #events { limit: 1; }
}
@drop quiet;
@drop review;
```

The runtime keeps application state separate from layer definitions. A later rule wins for a property. Removing a component masks its subtree until the removing layer is dropped. Later references to missing IDs reject a drop. Failed transactions leave the prior tree intact. Structural validation and the Calendar schema run before publication.

FIS here is a deliberately small subset. IDs are unique across the layer stack. Only one auxiliary panel fits, with at most one metric and one list. The host binds the feeds `$gaps` and `$visibleEvents`. Limits range from 1 to 10. The parser supports quoted text without escapes, unsigned integers, named values and lists, bindings and count expressions. Patches are limited to 16 KiB, 32 layers including base and 256 visible nodes. No JavaScript, shell operations, arbitrary expressions or file access are exposed to FIS. Treat stdin and local files as trusted developer input.

## Optional local model

The default mode is fully offline. If you already run Ollama locally, choose an installed local model and start the application with `--ollama MODEL_NAME`. Press Space and choose **Ask your Ollama model**. Try “Show three two-hour focus blocks”, then “Hide the count”. Close any built-in panel first. No model is installed or downloaded automatically.

The app sends the prompt, a fixed FIS guide and the previous assistant definition to the local Ollama API at 127.0.0.1 port 11434. Proxy use and redirects are disabled. Verify the model runs locally in your Ollama configuration. Calendar event data is resolved in the app and is never added to the prompt automatically. The adapter waits for one completed response on a worker thread. It allows a single scoped assistant panel and an optional grid highlight. It rejects stale replies, invalid output and changes outside that scope. Event creation requires explicit user action. The adapter has a protocol test with a loopback stand-in. Actual model output quality remains unverified.

## Architecture and verification

- `crates/fis` owns parsing, stream framing, ordered layer resolution and immutable candidate snapshots.
- `crates/ui` owns the winit host, Vello/wgpu rendering, Parley text measurement and glyph shaping, Taffy box layout and PNG readback.
- `apps/calendar` owns calendar state, domain actions, schema, bindings, views and the optional Ollama adapter. Its bundled FIS files can be replaced with `--base FILE` or augmented with repeated `--patch FILE` arguments.
- The renderer redraws a scene on requests and caches shaped labels. Partial GPU updates and general-purpose widget reconciliation remain open. This milestone is a client prototype. Smithay integration, compositor blur, accessibility semantics, full text editing, mobile platform packaging and hardware performance testing remain future work.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo test --locked -p folio-components loopback_protocol -- --ignored
cargo build --release --locked
./scripts/check-render.sh
./target/release/folio-calendar --once --window --focus
```

The loopback test requires permission to bind a temporary local socket. The render script checks distinct layouts and compares the initial and restored PNGs byte for byte on the same machine. It writes to target/render-check. The last command presents one frame and exits. Use `--snapshot output.png --size 390x844 --focus` to inspect a narrow layout. Font selection and GPU output can vary between hosts.

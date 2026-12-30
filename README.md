# Folio

Calendar and Files are native Rust clients for Linux. Both render Folio Interface Sheets (FIS) with Vello and accept reversible UI layers while running.

![Calendar and Files in one interactive desktop preview](previews/desktop.png)

[Files](previews/files.png) · [Image highlights](previews/files-images.png) · [Largest files](previews/files-list.png) · [Narrow layout](previews/files-narrow.png) · [Calendar](previews/calendar.png)

[Design direction](docs/Design.md) · [Architecture](docs/Architecture.md) · [Contributing and licence status](CONTRIBUTING.md)

## Run

The prebuilt archive targets x86-64 Linux with glibc 2.39 or newer. Extract it, enter the directory and run `./folio-preview`, `./folio-files` or `./folio-calendar`. All three use system fonts, Fontconfig and a compute-capable Vulkan driver. Mesa lavapipe can render in software. A live window uses Wayland or X11. A snapshot only needs a graphics driver. To build both clients from source, use Rust 1.93 or later, Cargo and a C linker.

```sh
cargo build --locked --workspace --release
./target/release/folio-preview
./target/release/folio-files
./target/release/folio-files --window --root "$HOME/Pictures"
./target/release/folio-calendar --date 2026-05-13 --focus
```

For a development build, use `cargo run -p folio-calendar -- --form` or `cargo run -p folio-files -- --form`. A plain `cargo test --locked` at the workspace root covers all members.

Run either client with `--help` for its options and `--version` for its version. Both use [clap](https://docs.rs/clap/) with [shared launch options](crates/components/src/launch.rs). The clients apply built-in layers and each `--patch FILE` in command-line order, followed by directives from `--stdin`. For example, `folio-calendar --focus --patch apps/calendar/fis/02-compact.fis` first creates the focus panel, then edits it. Use either `--once` or `--snapshot FILE.png` for a single frame.

## Try the shared desktop

Run `cargo run -p folio-preview` for a live study with sample data. Select a window or its dock icon to give it focus. The coral dot marks the active app. Open **Ask Folio** to plan an event, switch to Files and open **Ask Folio** again to highlight images. Return to Calendar to resume the draft. Dismiss a modal before switching apps.

When two clients no longer fit, the dock switches between them. Minimize hides a client until you select it in the dock. Maximize toggles between the available desktop and the previous layout. Close removes a client for the rest of the session. The last close exits. The two clients share one native window, so dragging a title bar moves the study as a whole. Status icons and the clock are illustrative. This fixture runs offline with a fixed date and sample folder.

```sh
./target/release/folio-preview --active files --size 1280x800
./target/release/folio-preview --size 390x844 --snapshot narrow.png
./target/release/folio-calendar --window --date 2026-05-13
./target/release/folio-files --window --system-decorations
```

Running either client directly keeps the original single-app study, where the other dock icons are decorative. Use `--window` for a standalone client with a draggable title bar, edge resizing and window controls. Add `--system-decorations` to request those from the window system instead. **Space** opens local actions outside an editor. A narrow client uses horizontal navigation and stacks the auxiliary panel below its main content.

## Interactive FIS panels

Press **R** or use **Ask Folio** to open a form. The same Rust controls render both panels. The FIS sheets define their layout, fields and actions.

| [Refine files](apps/files/fis/refine.fis) | [Plan an event](apps/calendar/fis/plan.fis) |
| --- | --- |
| ![Name filter and grid or list choice](previews/files-refine.png) | ![Event draft with a calendar choice and duration toggle](previews/calendar-plan.png) |
| [Narrow Files layout](previews/files-refine-narrow.png) | [Narrow Calendar layout](previews/calendar-plan-narrow.png) |

```sh
./target/release/folio-files --form
./target/release/folio-calendar --date 2026-05-13 --form
```

In Files, try **jpg**, choose **List** and apply the filter. In Calendar, enter a title, select a calendar and choose **Review event**. The native editor lets you adjust the time before saving. You can cancel without creating an event.

Use **Tab** to move through controls. Press **Enter** in a text field to submit or **Escape** to leave the field. Scroll a long panel with the wheel, its arrow controls or Page Up and Page Down while focused. [Writing FIS](docs/FIS.md) shows how to define components, bind actions and change a form while someone is using it.

## Responsive panels

[Quick search](examples/responsive.fis) works in Calendar and Files. The form and results share a row when the panel has room. Narrow the window and the results move below the form. The buttons can stay together on their own row.

| App | Stacked at 360 × 844 | Side by side at 640 × 844 |
| --- | --- | --- |
| Files | [Preview](previews/files-responsive-narrow.png) | [Preview](previews/files-responsive-wide.png) |
| Calendar | [Preview](previews/calendar-responsive-narrow.png) | [Preview](previews/calendar-responsive-wide.png) |

```sh
./target/release/folio-files --size 640x844 --patch examples/responsive.fis --stdin
```

Type a query and try [changing the row widths live](docs/FIS.md#size-a-row). Taffy distributes the space, Parley measures the wrapped labels and the app keeps the draft. No screen-specific FIS rules are needed.

When a panel changes size or switches between pagination and scrolling, Folio uses the first visible result to keep your place. The collection and each panel list have independent accessible targets for the same item. See [input and reading position](docs/Layout.md#reading-position).

The [retained panel tree](docs/Layout.md#retained-panel-layout) keeps measurements across frames. In the same session, paste these directives one at a time. The longer button label wraps where needed, and dropping the layer restores its original size.

```css
@layer rename { #go { label: "Show all matching items in the current view"; } }
@drop rename;
```

## One sheet, two apps

[Quick look](examples/quick-look.fis) counts visible items and lists up to three of them. It uses the shared `$items` binding. Each app resolves its own data and handles clicks on the resulting rows.

| [Files](previews/files-quick.png) | [Calendar](previews/calendar-quick.png) |
| --- | --- |
| ![Quick look in Files](previews/files-quick.png) | ![Quick look in Calendar](previews/calendar-quick.png) |
| Browse a folder or preview a file | Inspect a scheduled event |

```sh
./target/release/folio-files --patch examples/quick-look.fis
./target/release/folio-calendar --patch examples/quick-look.fis
```

Close the panel to drop the layer. Your dates, filters, folder and selection belong to the application and survive layer changes.

## Shared editing and accessibility

The native fields and generated forms share a single-line Parley editor. Move with Left, Right, Home and End. Hold Shift to extend a selection or press Ctrl+A to select all. Backspace and Delete respect grapheme boundaries. Click or tap inside an active field to position the caret. Input method composition is kept separate from the committed value.

AccessKit exposes form controls, actions, focus, errors and text selections to Linux assistive technology over AT-SPI. Try `--form` in either app with a screen reader. Moving focus into a clipped control scrolls the panel to reveal it. The screen reader can invoke the same validated actions as the keyboard. Calendar shows the proposed date, time and selected calendar in a named review dialog. Wait for it to appear, then press Enter again or choose **Save event**. Holding Enter cannot approve the proposal. Files exposes the visible text excerpt and metadata in its preview dialog.

The [shared input router](crates/components/src/input.rs) handles clicks, accessibility requests, form input and native editing. Each native field owns its editing session. Closing the field retires its accessibility ID, so a delayed edit cannot overwrite the next field.

## Files

The [Files base sheet](apps/files/fis/files.fis) starts with an in-memory sample of the Spring launch project. Its four thumbnail assets come from the original Files design. The sample PDF is a placeholder. Use `--root DIR` to browse a real folder in **read-only mode**. Home stays at that folder. Documents and Downloads appear if present. Pinned shows up to three other top-level directories. Recents holds up to 50 inspected files for this session.

Click a folder to enter it. Select a file, then click again or press Enter for a preview. JPEG and PNG thumbnails load on a worker in the interactive client. Image input is capped at 16 MiB and 8192 pixels per dimension, with a decoder allocation budget. Small UTF-8 text files up to 256 KiB show an excerpt. Other formats show an icon and metadata. No file is launched, moved, edited or deleted. Search filters names in the current view, without scanning subfolders.

Disk browsing uses Linux `openat2` (kernel 5.6 or newer) relative to the selected directory. It skips hidden names, symlinks and special files, and blocks traversal outside the root and into nested mounts. In a live window, Files loads the initial listing, folder changes, refreshes and text previews on a bounded worker. You can keep working while it reads. The latest requested destination wins. A failed read keeps the previous directory, selection and history. F5 reloads the current directory and keeps its filter. Snapshots and `--once` read synchronously so the first frame has its data. See [background work](docs/Architecture.md#background-work).

| Key | Action |
| --- | --- |
| Space | Open Ask Folio |
| G / L | Grid or list view |
| / | Filter names, then press Enter to keep the filter |
| Arrows / Enter | Select and open an item |
| Backspace / [ / ] | Parent, back or forward |
| + / − | Change thumbnail size |
| Page Up / Page Down | Move one page. The wheel scrolls rows |
| I / C | Toggle [image highlights](apps/files/fis/01-images.fis) or compact the image list |
| B | Toggle [largest files](apps/files/fis/largest.fis) |
| Escape | Close the overlay, clear the filter or dismiss the panel |

Try `--list --largest`, `--images --compact` or `--query jpg`. The following replay adds an image panel, removes its metric, restores it and dismisses it.

```sh
for file in apps/files/fis/0*.fis; do
    cat "$file"
    sleep 3
done | ./target/release/folio-files --stdin
```

## Calendar

![Focus time rendered by the Rust application](previews/focus.png)

[Week](previews/calendar.png) · [Agenda](previews/agenda.png) · [Compact](previews/compact.png) · [Narrow](previews/narrow.png)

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

Click a free hour to start a one-hour event. In the event form, use Left and Right to edit the title, and Up and Down or the on-screen arrows to adjust the time. The week runs Monday to Friday. The sample uses local dates and whole hours from 9 am to 5 pm. Focus blocks are nonoverlapping pairs of free hours over the displayed period, including earlier days. The calendar starts with three sample entries in the starting week. Edits are in memory only. No external calendars, disk storage, notifications or real accounts are connected.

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

The runtime keeps application state separate from layer definitions. A later rule wins for a property. Removing a component masks its subtree until the removing layer is dropped. Later references to missing IDs reject a drop. Failed transactions leave the prior tree intact. Structural validation and the active app schema run before publication.

The workspace accepts one auxiliary panel. It can contain nested rows, columns, text, lists, metrics and forms. [Search](examples/search.fis) works in either app. [Compact search](examples/compact-search.fis) changes labels inside the instance, hides the count and reduces the results limit. Drop the compact layer before dismissing the panel.

```sh
./target/release/folio-files --patch examples/search.fis --patch examples/compact-search.fis --stdin
```

Enter `@drop concise;` to restore the full form, then `@drop find;` to dismiss it. The host keeps the applied filter. See [the FIS guide](docs/FIS.md) for syntax, field types, supported actions and limits. Treat stdin and local files as trusted developer input.

## Optional local model

The default mode is fully offline. If you already run Ollama locally, choose an installed local model and start the application with `--ollama MODEL_NAME`. Press Space and choose **Ask your Ollama model**. Try “Show the three largest files” in Files or “Show three two-hour focus blocks” in Calendar, then “Hide the count”. Close any built-in panel first. No model is installed or downloaded automatically.

A follow-up such as “rename Search to Find” keeps compatible drafts, selections and focus. If a reply would discard work or change what a field submits, use **Review proposed panel change** to keep editing or explicitly discard the draft. See [refining a task](docs/FIS.md#refining-a-task).

Use `--generation constrained` with `--ollama MODEL_NAME` to try a schema-constrained panel plan. Folio supplies the controls and compiles the plan to FIS. The default `fis` mode accepts richer layouts. The experimental `plan` mode uses the same JSON instructions without server constraints. Inspect the [app capabilities and examples](docs/Capabilities.md) offline.

The app sends the prompt, instructions derived from its capabilities and the previous accepted assistant definition to the local Ollama API at 127.0.0.1 port 11434. Proxy use and redirects are disabled. Verify the model runs locally in your Ollama configuration. The app resolves each data binding locally. It never automatically includes file contents, directory listings, paths, form drafts or calendar entries in the model prompt. The adapter waits for one completed response on a worker thread. It expands the response in isolation, then checks that every generated widget belongs to a single assistant panel. Only the grid highlight can change outside the panel. The app validates every binding and action before showing a change. It rejects stale replies, invalid output and changes outside that scope. Event creation requires explicit user action. The adapter has a protocol test with a loopback stand-in.

## Headless model evaluation

[Evaluate FIS generation](docs/Evaluation.md) across eight Calendar and Files conversations. The evaluator uses the production guides, local model transport and app validators. It checks follow-ups, draft retention and unsupported requests without a graphical session.

```sh
cargo run --locked -p folio-eval -- capabilities files --generation constrained
cargo run --locked -p folio-eval -- list
cargo run --locked -p folio-eval -- replay tools/eval/reference.json
cargo run --locked --release -p folio-eval -- run --ollama qwen2.5-coder:1.5b --generation constrained --json report.json
```

The first three commands work offline. The last one needs the named model installed in a running local Ollama instance. A report contains the prompts, replies, validation outcomes and timings. A failed task produces a nonzero exit code and still writes a report. Use `replay report.json` to rescore that model's replies offline.

## Architecture and verification

Test both real FIS profiles without compiling the GUI, model transport or CLI with `cargo test --locked -p folio-calendar-profile -p folio-files-profile`. The [document test host](crates/runtime/tests/document.rs) exercises a smaller profile with `cargo test --locked -p folio-runtime --test document`. See [using the headless runtime](docs/Architecture.md#using-the-headless-runtime).

- `crates/fis` frames complete directives and uses [Chumsky](https://docs.rs/chumsky/) for both [tokenisation](crates/fis/src/parse/lexer.rs) and [grammar](crates/fis/src/parse.rs). It also handles bounded component expansion, ordered layer resolution and immutable candidate snapshots. See [syntax diagnostics](docs/FIS.md#syntax-diagnostics) for error locations and recovery.
- `crates/ui` owns the winit host, Vello/wgpu rendering, Parley text editing and shaping, Taffy Flexbox layout, the AccessKit adapter and PNG readback.
- [`crates/model`](crates/model/src/lib.rs) generates instructions and schemas, exports static capabilities and translates panel plans into FIS without any GUI or HTTP dependency.
- [`crates/runtime`](crates/runtime/src/lib.rs) compiles typed layouts and validates transactions without a windowing, rendering, CLI or HTTP dependency.
- [`crates/components`](crates/components/src/interface.rs) publishes validated transactions and reconciles the live view. It shares the window frame, toolbar slot, responsive workspace, panel renderer, model adapter and launch options.
- [The desktop study](apps/preview/src/desktop.rs) composes the two client libraries with the [preview renderer](crates/components/src/preview.rs). Run `cargo test --locked -p folio-preview` to exercise focus, window actions and the shared dock.
- [Calendar](apps/calendar/profile/src/lib.rs) and [Files](apps/files/profile/src/lib.rs) implement `Schema`. A new desktop collection supplies its navigation binding, toolbar actions, sidebar, primary content, feed types and action signatures. The client converts each requested feed to `FeedData` with a typed row action. The shared renderer resolves each feed once per panel and counts before applying list limits. [Form state](crates/components/src/forms.rs) tracks drafts by layer and control ID. Both clients accept `--base FILE` and repeated `--patch FILE` arguments.
- The renderer reuses keyed panel nodes and cached text measurements. Files shares filtered results between the collection, keyboard navigation and panel feeds. See the [large folder experiment](docs/Layout.md#large-folder-experiment). It still rebuilds the Vello scene and accessibility tree on redraw. This milestone is a client prototype. See the [rendering and layout review](docs/Layout.md) for the next steps. Smithay integration, compositor blur, clipboard support, mobile packaging and hardware performance testing remain future work.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo test --locked -p folio-ollama loopback_protocol -- --ignored
cargo build --release --locked --workspace
./scripts/check-render.sh
./target/release/folio-preview --once
./target/release/folio-calendar --once --window --focus
./target/release/folio-files --once --window --images
```

The loopback test requires permission to bind a temporary local socket. The render script checks the shared desktop at both focus settings, standalone windows, desktop and narrow forms, replays the shared search and sizing layers and compares the initial and restored PNGs byte for byte on the same machine. It writes to `target/render-check` and defaults to one Mesa software rasterizer worker for repeatable comparisons. Set `LP_NUM_THREADS` to override that choice. Each `--once` command presents one frame and exits. GPU rasterisation can occasionally differ by one pixel, so the tests also compare the resolved layouts independently of the GPU. Use `--snapshot output.png --size 390x844 --focus` to inspect a narrow layout. Font selection and GPU output can vary between hosts.

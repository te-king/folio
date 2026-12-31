# Folio

A Rust desktop experiment for Linux. Calendar, Files, the floating dock and Ask Folio share one HTML document and a responsive stylesheet. [Blitz](https://github.com/DioxusLabs/blitz) handles HTML, CSS, input and layout. Vello paints the native window and headless snapshots.

![Calendar in front of Files with the floating dock below](previews/floating.png)

## Try it

The workspace pins Rust 1.96.0. On Linux, install a native build toolchain, pkg-config, Fontconfig, libxkbcommon development files, XKB data and a sans-serif font such as Noto Sans. On Ubuntu, the keyboard packages are `libxkbcommon-dev xkb-data`. A graphical session with a working wgpu backend is needed for live interaction. The headless commands use Vello CPU.

```sh
cargo run --locked -p folio-desktop
cargo run --locked -p folio-desktop -- --cascade
cargo run --locked -p folio-desktop -- --app calendar --panel examples/focus.html
cargo run --locked -p folio-desktop -- --app files --root "$HOME/Documents"
```

The first launch starts [tiled](previews/desktop.png). Drag a title or a blank part of a header to move a window. Drag an edge or corner to resize. The first drag detaches the windows at their current positions. Start with `--cascade` for a fresh overlapping arrangement.

- Click a window or its dock icon to bring it forward. Each window remembers its maximized state across switches. Restoring it brings back its previous placement.
- Drag to the left or right edge for a half, a corner for a quarter, or the top to maximize. Release when the outline appears. Hold **Shift** to bypass snapping. Drag away to restore the previous size.
- Press **Escape** during a drag to undo it. **Tile windows** resets the arrangement.
- On a phone, tap the overlapping squares beside **Ask Folio** in the dock to open **Windows**. Tap a name to switch or restore, **−** to minimize or **×** to close. The list includes detached panels and native apps. Use the arrows to see more windows or choose **Tile windows** to reset the layout. Escape or the top **×** cancels.
- At 720 logical pixels wide or less, only the active window is shown. Widening the desktop restores the floating arrangement. Two snapped built-ins fit side by side from 1112 pixels.

In Calendar, pick **Focus time**, choose an open block and review it before saving. In Files, use **+** to open another independent Files window. Use **Ask Folio** to try **Quick search**, **Images**, **Largest files** or **Number photos**. **Ticket forecast** demonstrates live local calculations. Dismiss a panel with its × button. Calendar changes last for the session. Files defaults to sample content and browses an explicit root read-only. The demo date defaults to 13 May 2026 and accepts `--date YYYY-MM-DD`.

| Calendar | Files |
| --- | --- |
| ![Calendar](previews/calendar.png) | ![Files](previews/files.png) |
| ![Calendar with focus suggestions](previews/focus.png) | ![Files with image suggestions](previews/files-images.png) |

See the narrow [Calendar](previews/narrow.png) and [Files](previews/files-narrow.png) previews.

## Try generated controls

These examples run locally with the same validator, renderer and actions used for model proposals. They work offline without Ollama.

~~~sh
target/debug/folio --app files --panel examples/rename.html --panel-placement popup
target/debug/folio --panel examples/tickets.html --panel-placement window --size 800x620
target/debug/folio --panel examples/print.html --panel-placement popup --anchor bottom-right --embed weston-image apps/files/assets/Hills.jpg
~~~

| [Review demo photo names](previews/rename-popup.png) | [Estimate print costs over a Wayland client](previews/print-popup.png) |
| --- | --- |
| ![Files with a rename preview](previews/rename-popup.png) | ![Weston Image and a local calculator](previews/print-popup.png) |

In Files, change the prefix, increment the starting number or toggle a row to exclude it. Review the full list before applying to the demo. Undo restores the demo names. Disk folders stay read-only.

Use the panel heading to float it over the content, change corners, detach it into a separate window or close it. A detached tool has its own dock icon and window controls. The split icon returns it to its owner. Press Escape while the popup has focus to dismiss it.

Closing a Files or Calendar window also closes its panel, even when detached. Try typing in **Quick search** without submitting, then close the Files window. Folio lists the edits you would lose. **Keep window** or Escape leaves the editor intact. **Close window** closes just that window and its panel. Closing a window with no pending losses is immediate.

When you close a native app from its frame or the **Windows** menu, Folio checks for edits or undo history in its panel. **Ask to close** sends just the Wayland close request. If the app stays open, you can keep editing. If it closes, Folio removes the panel and its controls.

Closing the outer Folio window starts a review if you have pending changes or native windows. Folio lists pending panel edits and undo across all windows, including minimized ones. Calendar event changes live only in memory and appear here even after you close Calendar. **Keep working** or Escape returns to the previous window. Finish or cancel any open dialog before quitting.

**Quit Folio** asks each native window to close in turn, starting with any open dialogs for that document. If the app identifies a save prompt’s parent, Folio keeps input with the prompt for the document being closed. Respond directly in the app. Each app decides whether to prompt, so save important documents first. Folio never applies panel edits when quitting.

If an app stays open, Folio waits. Choose **Cancel quit** in the dock, press Escape or close the outer window again to stop. Windows that already closed stay closed. An app can still finish a close you already requested.

By default, **Ask Folio** offers local calculators over a native window. Clicking the client returns keyboard control to it. These panels can calculate from entered values. They have no access to native document contents or editing commands. The print example estimates a price and never submits a print job.

See the [phone layout](previews/rename-mobile.png), [standalone forecast](previews/standalone.png) and [HTML contract](docs/HTML.md).

## Connect native app controls

An app can implement the [interaction API](docs/Interactions.md) directly or use an adapter. Each launch opts in separately. A popup can combine integer, boolean, text and choice fields with collections, selections and named actions. Folio reviews each write and supports undo for reversible settings edits. Only launch trusted plugins. They run with your user permissions.

```sh
# GTK app with its own integration
cargo run --locked -p folio-desktop -- --plugin 1=app --inspect 1 --embed ./examples/print-studio

# The same GTK app with live Linux accessibility events
cargo run --locked -p folio-desktop -- --plugin 1=./plugins/folio-atspi-live --inspect 1 --embed ./examples/print-studio

# Unsaved Calc example with live updates for the inspected range
cargo run --locked -p folio-desktop -- --plugin 1=app --inspect 1 --embed ./plugins/folio-calc --live
```

Try [live updates](docs/Interactions.md#live-updates) by clicking inside Print Studio. With the app API, press **Alt+C** to toggle Cover. With the accessibility adapter, press **Alt+O** to focus Copies and use the left and right arrows. The panel follows changes while Print Studio keeps keyboard focus. A native change closes stale reviews. If a live update clears edits or undo, the affected panel explains what changed.

Folio asks before closing a panel, switching presets or refreshing app controls if you would lose edits, photo exclusions or app undo. Choose **Keep panel** to preserve the draft and live subscription. Clean panels close immediately. Model suggestions still need approval.

In Print Studio, try **Create proof** after changing Copies to 13. Review the exact settings and choose **Run in app**. The app records an in-memory proof without sending a print job or updating its settings. [See the typed popup](previews/print-interaction.png) and [review dialog](previews/proof-review.png).

See [dependencies, protocol and examples](docs/Interactions.md). Omit `--inspect 1` to open the popup later from **Ask Folio → App controls**. In Calc, `--live` watches the inspected cells. Selecting another range closes the panel. Open **App controls** again to inspect it. For manual **Refresh**, use Calc without `--live` or select `./plugins/folio-atspi` for accessibility. **Apply in app** modifies the live application. Save spreadsheets in Calc before exiting Folio.

![Ticket forecast bound to the selected cells of LibreOffice Calc](previews/calc-interaction.png)

## Switch windows and keep your layout

![The window switcher above a snapped Calendar and Files](previews/switcher.png)

Hold **Alt** and press **Tab** to cycle through open windows in most-recently-used order. Add **Shift** to reverse. Release **Alt** to switch, or press **Escape** to cancel. If the host desktop takes Alt+Tab, use **Ctrl+Backquote** and release **Ctrl**. Minimized windows stay in the list. Ask Folio temporarily takes keyboard input. Cancel to return to the previous window, including a native client.

Live sessions automatically save window placement under `$XDG_STATE_HOME/folio` (normally `~/.local/state/folio`). The desktop, individual apps and embedded sessions use separate profiles. Use `--no-layout` to bypass loading and saving, or `--layout FILE` to keep a named workspace. The tile button clears manual positions in the current layout.

Folio remembers sizes, snap regions, stacking, focus, minimization and maximization. A built-in you close stays closed on the next default launch. Use its dock icon or `--app` to reopen it. To restore native windows, launch their programs again with `--embed`. Layout files never start programs.

Native windows that open later keep their saved places across restarts. Switching to another window while waiting keeps your newer focus choice. **Tile windows** and a fresh `--cascade` clear pending placements. Version 1 files still load. The first changed layout saves in version 2, which older builds cannot read.

By default, launches of the same executable use their order on the command line. Folio skips ambiguous matches if the number of unnamed instances changes. To reorder two instances reliably, give each a short, unique `--client-id`. Put all labels before the first `--embed` in the same order as the commands. Reuse the labels with their respective programs. Labels are stored in the layout, so keep them free of private information. Multiple windows created by one client still use creation order.

```sh
target/debug/folio --layout terminals.json --client-id work --client-id notes \
  --embed weston-terminal --embed weston-terminal
```

Exports ignore automatic profiles. To try the included layout without editing it, render it directly or copy it before launching interactively.

```sh
target/debug/folio --layout examples/side-by-side.json --snapshot split.png
cp examples/side-by-side.json my-workspace.json
target/debug/folio --layout my-workspace.json
```

## Run Wayland apps together

Each native window lives in its own `<folio-surface>` and shares the dock with Calendar and Files. Install the `weston` package for these examples. Smithay supplies the display, so you can leave Weston itself stopped.

```sh
cargo run --locked -p folio-desktop -- --embed weston-image apps/files/assets/Hills.jpg --embed weston-terminal
cargo run --locked -p folio-desktop -- --cascade --app files --embed weston-image apps/files/assets/Hills.jpg
cargo run --locked -p folio-desktop -- --embed weston-image apps/files/assets/Hills.jpg apps/files/assets/Coast.jpg
```

![Weston Image and Weston Terminal running together with the terminal context menu open](previews/windows.png)

Put all Folio options first. Each `--embed` starts a separate program and owns its arguments up to the next `--embed`. The launcher passes arguments directly without a shell. Use `--app calendar`, `--app files` or `--app both` to include built-in windows. An app can open more windows on its existing connection.

- Click a window to type there. Right-click in Weston Terminal to try its menu. Escape, an outside click or switching windows dismisses a grabbed menu.
- Use the title bar to minimize, maximize, restore or request close. In tiled mode, select an app in the dock to show it alone. The tile button restores the open windows and clears their manual placements. Up to four tiles fit on a page. Floating windows share a single stack.
- Add `--snapshot windows.png` before the first `--embed` to capture a headless render. Static `--html` export cannot include live clients.

**Run only trusted programs.** A private Wayland connection isolates display access. Programs retain your user permissions, including file access outside the Files root. Use fresh instances and save work before exiting Folio. Exiting the preview shuts down its children. Assistant HTML cannot launch programs or grant access to a surface.

## Change an interface with HTML

Edit [examples/focus.html](examples/focus.html) and rerun the command above. For example, reduce the limit to show only two suggestions.

```html
<aside aria-label="Focus time" data-highlight="gaps">
  <output data-count="gaps">Open blocks</output>
  <ol data-feed="gaps" data-limit="2"></ol>
</aside>
```

With an installed local Ollama model, add `--model MODEL_NAME`. Ask Folio proposes a complete HTML fragment. Folio validates the fragment and shows a read-only layout preview. The review lists any edits the new layout will keep, discard or reset. Choose **View HTML** to inspect the source. Only **Apply** replaces or dismisses the current panel. The prompt, app instructions and previous panel definition go to loopback. File contents, calendar entries and live input values stay in the host. Data typed into a prompt is part of the prompt.

Choose **Refine** to ask for changes before applying a layout. **Update preview** uses the suggestion you are looking at. Your installed panel, drafts and app access stay in place until you choose **Apply**. **Back** returns to the suggestion and **Stop and go back** interrupts a pending revision.

Choose **Cancel** to close the request and ask again. If the inspected app reports a change, Folio cancels the old request and refreshes its controls. A late reply cannot replace the new suggestion.

## Export or test

```sh
cargo build --locked --workspace
target/debug/folio --html desktop.html --snapshot desktop.png
target/debug/folio-calendar --size 390x844 --panel examples/focus.html --snapshot phone.png
target/debug/folio-files --panel examples/search.html --html search.html
target/debug/folio-eval replay tools/eval/reference.json
target/debug/folio-eval replay tools/eval/native-reference.json
./scripts/check-render.sh
```

Both [evaluation suites](docs/Evaluation.md) replay offline. The native suite exercises generated panels over synthetic Print Studio and Calc snapshots without opening either app.

HTML exports are static, self-contained documents. Use the native binary for actions. Inspect exports before sharing them, especially when using `--root`. They include visible file names and previews. `folio-preview` also opens the paired view.

## Current boundary

Folio runs inside one native window. Its nested compositor supports xdg-shell windows, subsurfaces and popups using shared-memory buffers. Menus stay inside their parent work area. Some toolkits draw their own title bars inside the Folio frame. GPU-only buffers, clipboard sharing, IME integration and a standalone desktop session remain future work. The status indicators and clock are illustrative.

The earlier FIS implementation and measurements are preserved in [the pre-pivot revision](https://github.com/te-king/folio/tree/215ecc2). This workspace uses HTML throughout.

[Architecture](docs/Architecture.md) · [Design](docs/Design.md) · [HTML contract](docs/HTML.md) · [Evaluation](docs/Evaluation.md) · [Contributing](CONTRIBUTING.md)

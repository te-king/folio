# Folio

A Rust desktop for running native Linux apps in one window. Wayland programs, a Files browser, the floating dock and Ask Folio share one HTML document and a responsive stylesheet. [Blitz](https://github.com/DioxusLabs/blitz) handles HTML, CSS, input and layout. Vello paints the native window and headless snapshots.

![Weston Terminal in front of Files with the floating dock below](previews/floating.png)

## Try it

The workspace pins Rust 1.96.0. On Linux, install a native build toolchain, pkg-config, Fontconfig, libxkbcommon development files, XKB data and a sans-serif font such as Noto Sans. On Ubuntu, the keyboard packages are `libxkbcommon-dev xkb-data`. A graphical session with a working wgpu backend is needed for live interaction. The headless commands use Vello CPU.

```sh
cargo run --locked -p folio-desktop
cargo run --locked -p folio-desktop -- --cascade
cargo run --locked -p folio-desktop -- --root "$HOME/Documents"
cargo run --locked -p folio-desktop -- --embed weston-terminal
```

Folio opens Files on your home folder. Choose **Programs** in the dock, or press **Ctrl+Alt+Space** anywhere, to start an installed program. Type to search, use the arrow keys and press **Enter**. Windows start [tiled](previews/desktop.png). Drag a title or a blank part of a header to move a window. Drag an edge or corner to resize. The first drag detaches the windows at their current positions. Start with `--cascade` for a fresh overlapping arrangement.

- Click a window or its dock icon to bring it forward. Each window remembers its maximized state across switches. Restoring it brings back its previous placement.
- Drag to the left or right edge for a half, a corner for a quarter, or the top to maximize. Release when the outline appears. Hold **Shift** to bypass snapping. Drag away to restore the previous size.
- Press **Escape** during a drag to undo it. **Tile windows** in the dock resets the arrangement.
- At 720 logical pixels wide or less, only the active window is shown. Widening the desktop restores the floating arrangement. Two snapped Files windows fit side by side from 1112 pixels.

In Files, use **+** to open another independent window. Use **Ask Folio** to try **Quick search**, **Images**, **Largest files** or **Number photos**. **Ticket forecast** demonstrates live local calculations. Dismiss a panel with its × button. Files is read-only and hides dotfiles. Use `--root` to start from another folder. [examples/launch](examples/launch) holds sample files for trying it out.

| Files | Image suggestions |
| --- | --- |
| ![Files](previews/files.png) | ![Files with image suggestions](previews/files-images.png) |

See the [narrow layout](previews/files-narrow.png).

## Try generated controls

These examples run locally with the same validator, renderer and actions used for model proposals. They work offline without Ollama.

~~~sh
target/debug/folio --root examples/launch --panel examples/rename.html --panel-placement popup
target/debug/folio --panel examples/tickets.html --panel-placement window --size 800x620
target/debug/folio --panel examples/print.html --panel-placement popup --anchor bottom-right --embed weston-image examples/launch/Hills.jpg
~~~

| [Preview photo names](previews/rename-popup.png) | [Estimate print costs over a Wayland client](previews/print-popup.png) |
| --- | --- |
| ![Files with a rename preview](previews/rename-popup.png) | ![Weston Image and a local calculator](previews/print-popup.png) |

In Files, change the prefix, increment the starting number or toggle a row to exclude it. This is a preview. Folio cannot rename files yet.

Use the panel heading to float it over the content, change corners, detach it into a separate window or close it. A detached tool has its own dock icon and window controls. The split icon returns it to its owner. Press Escape while the popup has focus to dismiss it.

By default, **Ask Folio** offers local calculators over a native window. Clicking the client returns keyboard control to it. These panels can calculate from entered values. They have no access to native document contents or editing commands. The print example estimates a price and never submits a print job.

See the [phone layout](previews/rename-mobile.png), [standalone forecast](previews/standalone.png) and [HTML contract](docs/HTML.md).

## Connect native app controls

An app can implement the [interaction API](docs/Interactions.md) directly or use an adapter. Each launch opts in separately. A popup can combine integer, boolean, text and choice fields with collections, selections and named actions. Folio reviews each write and supports undo for reversible settings edits. Only launch trusted plugins. They run with your user permissions.

```sh
# GTK app with its own integration
cargo run --locked -p folio-desktop -- --plugin 1=app --inspect 1 --embed ./examples/print-studio

# The same GTK app through Linux accessibility
cargo run --locked -p folio-desktop -- --plugin 1=./plugins/folio-atspi --inspect 1 --embed ./examples/print-studio

# Unsaved Calc example using LibreOffice UNO
cargo run --locked -p folio-desktop -- --plugin 1=app --inspect 1 --embed ./plugins/folio-calc
```

In Print Studio, try **Create proof** after changing Copies to 13. Review the exact settings and choose **Run in app**. The app records an in-memory proof without sending a print job or updating its settings. [See the typed popup](previews/print-interaction.png) and [review dialog](previews/proof-review.png).

See [dependencies, protocol and examples](docs/Interactions.md). Omit `--inspect 1` to open the popup later from **Ask Folio → App controls**. Use **Refresh** after changing the selection. **Apply in app** modifies the live application. Save spreadsheets in Calc before exiting Folio.

![Ticket forecast bound to the selected cells of LibreOffice Calc](previews/calc-interaction.png)

## Switch windows and keep your layout

Hold **Alt** and press **Tab** to cycle through open windows in most-recently-used order. Add **Shift** to reverse. Release **Alt** to switch, or press **Escape** to cancel. If the host desktop takes Alt+Tab, use **Ctrl+Backquote** and release **Ctrl**. Minimized windows stay in the list. Ask Folio temporarily takes keyboard input. Cancel to return to the previous window, including a native client.

Live sessions save window placement to `$XDG_STATE_HOME/folio/layout.json` (normally `~/.local/state/folio`). Use `--no-layout` to bypass loading and saving, or `--layout FILE` to keep a named workspace. The tile button clears manual positions in the current layout.

Folio remembers the size, snap region, stacking and maximization of each window, including ones you have closed. It starts the programs you ask for and puts them back where they were. Without programs it opens Files. Layout files never start programs.

Closing Folio asks each program to close in turn, so it can offer to save. Press **Escape** or **Keep working** to stop, or **Quit now** to end programs that do not respond.

Windows that open later also return to their saved places. A fresh `--cascade` forgets earlier positions.

Programs are matched by executable name. Several launches of the same executable use their order on the command line, and windows from one launch use their creation order.

Exports ignore the automatic layout. To try the included layout without editing it, render it directly or copy it before launching interactively.

```sh
target/debug/folio --layout examples/side-by-side.json --snapshot split.png
cp examples/side-by-side.json my-workspace.json
target/debug/folio --layout my-workspace.json
```

## Settings

Folio reads `~/.config/folio/config.toml`, or the file named with `--config`. It can choose the folder for Files, the model for Ask Folio, programs to start with Folio, the terminal and the keyboard layout. [examples/config.toml](examples/config.toml) lists every setting. Folio reports a mistake in the file and starts without it.

Set the layout there if your keyboard is not a US one. Native programs cannot learn it from the desktop outside.

```toml
startup = ["foot"]

[keyboard]
layout = "de"
```

## Run programs together

**Programs** lists the `.desktop` entries in `$XDG_DATA_HOME` and `$XDG_DATA_DIRS`. Programs that need a terminal appear if Folio finds `xdg-terminal-exec`, Foot, Kitty, Alacritty or WezTerm.

X11 programs need Xwayland, from the `xwayland` package on Ubuntu. Folio starts it by itself. Without it, X11 programs report an error and close.

Input methods for Japanese, Chinese and other languages work in Wayland programs, using the one from the desktop outside. They do not reach X11 programs yet.

Copy and paste works between programs, Folio and the desktop outside. Programs exchange every format with each other, and text with everything else.

To start programs together with Folio, name them on the command line.

Each native window lives in its own `<folio-surface>` and shares the dock with Files. Install the `weston` package for these examples. Smithay supplies the display, so you can leave Weston itself stopped.

```sh
cargo run --locked -p folio-desktop -- --embed weston-image examples/launch/Hills.jpg --embed weston-terminal
cargo run --locked -p folio-desktop -- --cascade --files --embed weston-image examples/launch/Hills.jpg
cargo run --locked -p folio-desktop -- --embed weston-image examples/launch/Hills.jpg examples/launch/Coast.jpg
```

![Weston Image and Weston Terminal running together](previews/windows.png)

Put all Folio options first. Each `--embed` starts a separate program and owns its arguments up to the next `--embed`. The launcher passes arguments directly without a shell. Use `--files` to open Files alongside them. When the last program exits, the desktop stays empty until you open something from the dock. A program can open more windows, and start other programs: run `gedit` in a terminal inside Folio and it opens there too.

- Click a window to type there. Right-click in Weston Terminal to try its menu. Escape, an outside click or switching windows dismisses a grabbed menu.
- Use the title bar to minimize, maximize, restore or request close. In tiled mode, select an app in the dock to show it alone. The tile button restores the open windows and clears their manual placements. Up to four tiles fit on a page. Floating windows share a single stack.
- Add `--snapshot windows.png` before the first `--embed` to capture a headless render. Static `--html` export cannot include live clients.

**Run only trusted programs.** Programs inside Folio have a display of their own, which any program of yours can join through a socket in `$XDG_RUNTIME_DIR`. Programs retain your user permissions, including file access outside the Files root. Use fresh instances and save work before exiting Folio. Exiting the preview shuts down its children. Assistant HTML cannot launch programs or grant access to a surface.

## Change an interface with HTML

Edit [examples/images.html](examples/images.html) and rerun Folio with it. For example, reduce the limit to show only two suggestions.

```sh
target/debug/folio --root examples/launch --panel examples/images.html
```

```html
<aside aria-label="Images" data-highlight="images">
  <output data-count="images">Images</output>
  <ol data-feed="images" data-limit="2"></ol>
</aside>
```

With an installed local Ollama model, add `--model MODEL_NAME`. Ask Folio proposes a complete HTML fragment. The host validates the proposed elements and attributes, shows the source for review and applies it only after confirmation. The prompt, app instructions and previous panel definition go to loopback. File names, file contents and live input values stay in the host. Data typed into a prompt is part of the prompt.

## Export or test

```sh
cargo build --locked --workspace
target/debug/folio --root examples/launch --html desktop.html --snapshot desktop.png
target/debug/folio --root examples/launch --size 390x844 --panel examples/search.html --snapshot phone.png
target/debug/folio-eval replay tools/eval/reference.json
./scripts/check-render.sh
```

HTML exports are static, self-contained documents. Use the native binary for actions. Inspect exports before sharing them. They include visible file names and image previews, and show your home folder unless you pass `--root`.

## Current boundary

Folio runs inside one native window. Its nested compositor supports xdg-shell windows, subsurfaces and popups using shared-memory buffers. Menus stay inside their parent work area. Some toolkits draw their own title bars inside the Folio frame. GPU-only buffers and a standalone desktop session remain future work.

The earlier FIS implementation and measurements are preserved in [the pre-pivot revision](https://github.com/te-king/folio/tree/215ecc2). This workspace uses HTML throughout.

[Architecture](docs/Architecture.md) · [Design](docs/Design.md) · [HTML contract](docs/HTML.md) · [Evaluation](docs/Evaluation.md) · [Contributing](CONTRIBUTING.md)

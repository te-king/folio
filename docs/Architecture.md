# Architecture

| Crate | What it owns |
| --- | --- |
| `apps/desktop` | The window, templates, launcher, settings, saved layouts and plugin connections |
| `crates/shell` | Where windows go, which is active and how drags snap |
| `crates/wayland` | The display that programs connect to, including X11 through Xwayland |
| `crates/files` | Safe read-only access to folders, previews and the browser's state |
| `crates/html` | The allowed HTML for panels, and its calculations |
| `crates/interaction` | The protocol for programs that offer their own controls |
| `crates/assistant` | Requests to a model, and when to make them |
| `crates/context` | What other programs show, through accessibility |
| `tools/eval` | Scoring of model answers |

`scripts/check-boundaries.sh` checks that only the first and third depend on any display or rendering code.

## Rendering

`apps/desktop` hosts one Blitz document. The live desktop and static export share a `view::Scene` with frame bounds, stacking order, window content and three shell regions for the dock, modal and notice. `files/browser.rs` holds the templates of Files, and `files/view.rs` fits them into a window. Shared controls and icons live in `widgets.rs`. The desktop still composes window frames, the dock and overlays. All screen sizes share `ui/desktop.css`.

`host/rendering.rs` matches visible windows by shell `WindowId`. It removes departed windows before inserting or reordering the remaining frames. Each continuously visible app window keeps its `folio-window` and `folio-surface` nodes. Activation and placement change attributes in place. Changing a header, sidebar, search label, app section or assistant panel leaves the other parts mounted. Drag motion updates one frame directly and records its bounds in the retained scene.

The host compares the resolved blocks of a panel and moves or replaces individual children. Each previous occurrence can be claimed once, even when multiple expressions yield identical results. An unchanged text field keeps the same Blitz editor and selection when other blocks change or move. An input event updates both the panel's value and the retained one. If the field itself changes, the new one receives the saved text. A window that leaves the presentation loses its DOM nodes, so scroll position and text selection are local to a continuous mount.

Before rendering, `Desktop::prepare_previews` collects completed thumbnail jobs and requests the visible Files page and any image open in Quick Look. Live browsing uses the bounded worker queue. Exports resolve images synchronously. The view shares cached image data across scenes. File rows carry snapshot and entry IDs, so a thumbnail can update an individual row while the scroll container stays in place. A different listing or page starts at the top.

Blitz uses Stylo for styles and Taffy for layout. The interactive client uses blitz-shell, winit, AccessKit and Vello on the GPU. The snapshot command resolves the same document and sends the same paint operations to Vello CPU. It uses an explicit viewport and needs no outer display server. Fonts and rasterization can vary between machines.

Neither Vello renderer supports `backdrop-filter`, so `glass.rs` adds blur for both. It records the page and splits it where a glass element covers something already painted. Each pass is drawn over the finished ones, after the picture behind its glass is reduced, blurred and added to the pass as an image. Windows side by side share a pass, and each overlapping window adds one that covers only its own area. `glass/gpu.rs` is the window's renderer, with its shaders in `blur.wgsl`. `glass/cpu.rs` does the same for snapshots, and a test compares the two. Only `blur()` works, and not inside an element with opacity, a mask or a blend mode.

The HTML export contains the complete stylesheet, inline SVG and data images. The Blitz host installs a data-URI-only resource provider. HTML exports have no scripts. Event handlers live in Rust.

`document.rs` loads data-only documents, installs the native mark, reconciles retained children and paints CPU snapshots. The live event loop, input routing, window reconciliation and Wayland widget binding stay in the host. `apps/desktop/src/panels.rs` owns the open panels, their placement, typed drafts and review state. The desktop state maps these to shell windows and app-specific effects.

## Native integration

- `folio-window` contains a client-specific header and sidebar on a common translucent frame. CSS sets the insets, proportions, active state and narrow layout.
- `folio-surface` hosts either built-in HTML or a native Wayland widget. CSS flex sizing determines the free space after adding an inline panel.
- `folio-mark` is a real Blitz custom widget. The host substitutes an AnyRender scene for its SVG fallback using `set_custom_widget`. CSS determines the widget bounds. The dock remains a standard button with an accessible label.

## Window management

`crates/shell` owns window lifetime, active selection, keyboard destination, stacking, visibility and frame geometry. Its only direct dependency is Serde for geometry values. The shell can run with no display, filesystem access, app model or client protocol. CI checks its dependency tree.

Each shell `WindowId` is unique for the lifetime of its workspace. Closing and reopening a window creates a new ID. `App` in `apps/desktop/src/app.rs` is the identity that stays the same. It is a numbered Files window, a native toplevel or the desktop itself, which has no window and no panel but can own a dialog. `WindowBindings` in `apps/desktop/src/windows.rs` maps shell IDs to an app's own window or its detached panel. Every window uses the same show, minimize, maximize and close commands, and closing a native window asks its program to close. Everything specific to Files lives in `apps/desktop/src/files.rs`. Folio has one built-in app, so there is no registry. Files has eight windows. Each opening also gets a serial number, so a reopened window ignores earlier disk reads. Native IDs pair a launch index with a monotonically increasing toplevel number on that connection. Neither ID is a disk identity.

The trusted template creates one `<folio-surface id="wayland-0-0" tabindex="0" role="application">` per native window, with a distinct ID for each. The assistant HTML contract rejects shell elements. The CLI supplies programs and argument lists. Nothing in the DOM grants process or socket access.

### Window placement

The shell returns the presented window IDs and a rectangle and stacking index for each frame in logical pixels. The host uses this result for both live and exported HTML. CSS styles the frame and lays out its contents. The native adapter uses the same presented set to pause hidden clients and the resolved inner surface to configure client size. A screen resize recomputes the presentation without modifying saved placements.

A most-recent-first stack determines switch order, stacking and fallback focus. The separate tile order records which windows are available. Minimized windows leave the tile order but stay in the switcher. Compact mode, tile pagination, a dock selection in tiled mode and maximization can temporarily show fewer windows. Maximization belongs to each window and survives a switch. Tile windows restores the full set and clears manual placements and maximization.

`crates/shell/src/geometry.rs` computes the dock metrics, tile bounds and available work area. Up to 720 logical pixels the shell shows only the active window. Responsive tiles use one window through 1180 pixels and up to four per page above that. Floating windows can overlap. Saved side snaps still show both halves wherever they fit. Two Files windows need 1112 pixels including gutters. If the active snap stops fitting, its window temporarily uses the work area. Widening restores the split. On a first drag, `gesture.rs` takes the initial bounds directly from the shell. A fresh cascade uses staggered positions.

`host/frames.rs` routes a press on a title or resize handle before ordinary HTML or Wayland input. Pointer identity and the initial rectangle stay fixed during the drag. Escape and pointer cancellation restore the starting layout. Motion updates the frame's inline CSS properties in place. Blitz uses the same stacking order for painting and hit testing. A separate stacking context keeps the dock and dialogs above the windows.

Each placement retains a free rectangle and an optional snap region. Snaps resolve against the current work area on each layout, including after a monitor resize. The shell shows a translucent target while dragging and commits the snap on release. A short work area falls back to halves when a quarter cannot meet the minimum height. A side target requires room for the minimum width. The top target uses the existing maximize action.

The shell switcher freezes its candidates and validates them again before commit. `host/switcher.rs` translates shortcuts and pointer choices. It releases the guest seat before presenting the chooser, commits focus on release and cancels on Escape, host blur or changes to the candidate list. Dialogs and pointer grabs keep priority. The alternate Ctrl+Backquote shortcut works when the outer desktop reserves Alt+Tab.

### Workspace files

Launch options decide which windows open. The layout file only remembers where each window goes. `windows/layout.rs` matches windows to records and `windows/store.rs` owns the file.

- A record is keyed by Files window number, or by executable name, launch order and window order for native programs. Launch arguments, directories and titles are never stored.
- Records hold placement, maximization and whether the window was open, minimized or closed. Open windows come first in focus order. Closed windows keep their records, up to 64 in total.
- At startup the shell applies the saved order and placement to the windows being opened. When Files is one of them, its other open windows return too. A native window that appears later gets its placement without taking focus.
- `windows/store/storage.rs` reads up to 1 MiB of versioned JSON. Invalid or unsupported files are preserved. An invalid automatic file disables saving for that run, and an invalid `--layout` file is an error.
- `windows/store/writer.rs` writes snapshots on a background thread after committed actions and native lifecycle changes, keeping at most one newer snapshot waiting. Drag motion and rendering do not write. Each write syncs a temporary file and renames it over the target.

Exports only read an explicitly supplied layout. Simultaneous sessions should use distinct `--layout` paths.

### Display, clients and lifetime

`crates/wayland` serves a single Smithay display and seat on a calloop thread. Each program inherits its own end of a fresh Unix socket pair via `WAYLAND_SOCKET`. The caller’s permissions apply to each child. Launch errors and disconnects are reported by launch index. Unrelated windows stay live. Closing a window sends `xdg_toplevel.close`. On shutdown Folio closes the display and reaps launched processes, forcibly if necessary.

The first window for each launch is reserved before the handshake. Additional xdg-toplevels receive their own frames on first presentation. A mailbox coalesces frames per window. It preserves lifecycle changes separately from other windows' frames and uses a wakeup to schedule a repaint. The session binds a Wayland widget when its surface enters the document. Minimizing the window removes the widget and keeps its connection and latest image. Restoring it binds the new node to the same connection.

### Geometry and rendering

Blitz resolves CSS rectangles in logical pixels. When a visible native surface changes size, the host sends the new dimensions to its xdg-toplevel. Smithay offers server decorations through xdg-decoration and an output at scale 1. Fixed-size surfaces are centered and scaled uniformly. Hidden windows pause their frame callbacks. Visible windows share a callback cadence of up to 60 Hz.

The buffer path validates XRGB8888 and ARGB8888 `wl_shm` buffers, copies cropped rows into owned premultiplied RGBA, then releases the buffer. Each committed window tree is limited to 128 layers and 64 MiB, with at most 8192 pixels per axis per buffer after cropping. Unchanged layers share pixel storage. Vello paints subsurfaces in stacking order, then popups, clipped to the rounded work area. Headless renders wait up to eight seconds for initial frames and up to half a second more for additional toplevels and resize replies.

### Focus and popups

The shell resolves one keyboard destination. Host blur suspends delivery. A modal takes priority over the switcher, followed by the active window or the desktop when none is active. `host/focus.rs` applies this decision to both Blitz and the Wayland seat. Editor restoration requires the same live shell ID and a field inside the matching frame. Tab traversal is scoped to the modal, focused popup, or active HTML window and dock. Wayland clients handle their own Tab events while the seat is focused.

Ask Folio targets the selected window. Opening or cancelling Ask preserves that window and its placement. A client exit invalidates its request, closes associated panels and replaces its open dialog with a window-closed message.

`crates/wayland` reports each toplevel's parent, modal hint and first frame apart from its images. `windows/native.rs` turns them into focus changes once per batch of updates:

- A new window comes forward only if its program was in front when it opened. Its own document's dialogs win over other windows of the same program.
- Closing a dialog returns to its nearest open parent, or to the prompt that replaced it.
- Choosing a document in the dock or switcher leads to the modal prompt that blocks it. A click still reaches the window under the pointer. Modal hints are advisory and grant nothing.
- A window without an image keeps its place but cannot take keys.

### Starting programs

`programs.rs` reads `.desktop` entries each time the list opens, and splits `Exec` lines without a shell. `host/launcher.rs` starts the chosen program and opens its window at once, before the first frame. The display starts with the first program and runs until Folio closes. Client indices are never reused, but the layout file lets a program take the place of an earlier one that has closed. A program that disconnects may keep running to finish its work.

Each launch inherits a connected socket, so its client index is known from the start. The display also listens on a named socket in `$XDG_RUNTIME_DIR` for programs started by those programs, and for programs that connect more than once. Such a client gets its name from its window title. Its first window comes forward only if the program in front started it, which the compositor learns from the parents of its process.

### X11 programs

`server/x11.rs` starts Xwayland with the display and acts as its window manager. Each X11 window becomes a window with the same controls, and its menus become layers of it. All windows sit at the origin of the X11 screen, so menus keep their offset, and the one under the pointer is raised within the X server. Xwayland is a single client, so the process of a window decides which program it belongs to. A program that Folio did not start ends for the host when its last window closes.

Smithay never releases the event loop of a window manager. `Process` therefore ends the X server and frees its display number explicitly.

### Clipboard and pointer image

Programs share one clipboard and one primary selection in `server/clipboard.rs`, in every format. Folio also keeps a copy of copied text, which outlives the program, and passes it to the outer desktop. When a program gets the keyboard from elsewhere, `host/application.rs` reads the outer clipboard and offers its text inside. It skips text that the two sides already share, so richer formats survive a visit to another window. Only the program with the keyboard can set or read the clipboard.

`server/cursor.rs` keeps the pointer image a program asks for, as a name or a surface. The window shows it while the pointer is over that program. Blitz chooses the cursor everywhere else.

### Settings

`config.rs` reads one TOML file at startup and rejects unknown names and keyboards. Command line options win over it. XKB compiles the keyboard for native programs, which receive physical key codes. Folio's own fields take text from the outer desktop instead.

### Input methods

`server/text_input.rs` offers text-input-v3 to programs and passes the focused field to the host: its purpose, the text around the cursor and the cursor's place. The host describes that field to the outer desktop as its own, so the outer input method draws its window in the right spot. Unfinished and finished text comes back the same way. Folio's own fields go through Blitz. Only one of the two has the input method at a time.

### Closing Folio

`state/quit.rs` closes Folio by asking its programs to close, one window at a time and dialogs first. The display stays up, and the window being closed takes input so that it can show a save prompt. New prompts are not asked to close. Escape, **Keep working** or a second close request cancels. **Quit now** ends the remaining programs without waiting. The layout file keeps the arrangement from before.

### Pointer input

`host/input.rs` runs a command only when the pointer is released over the same control and owner that it pressed. A control that appears under the pointer cannot be triggered by accident.

The host maps pointer input through the inverse paint transform. Smithay hit-tests front to back, including client input regions. Hover and keyboard focus are independent. Pointer drags retain the pressed target. A focus transfer or a disappearing surface releases held keys and buttons, clears grab serials and updates xdg activation. Key events tagged for a different owner are discarded. Folio dialogs take priority over client input.

A client can initiate a drag from its own decorations with `xdg_toplevel.move` or `resize`. Smithay checks the seat, target, focus and implicit grab serial for the held primary button. A press token lets the host reject a delayed request after release or a subsequent press. On transfer the host releases the client button and takes over the gesture with the original pointer coordinates.

`popup.rs` tracks parent chains and stacks up to 32 popups per window. The positioner uses the parent’s window geometry. Reposition tokens and reactive size changes are handled through xdg-shell. Hit testing and painting use the same committed offsets. A popup grab needs the focused client, the shared seat, a recent input serial and the current grab parent. The top grabbed menu takes keyboard focus. Dismissal proceeds from child to parent.

This is a nested compositor. Shared-memory copies, default XKB input and clipping to each work area are deliberate limits. DMA-BUF, damage-based uploads, rotated buffers, cross-window popup placement, guest accessibility trees and input methods for X11 programs remain open.

## State and trust

`clock.rs` formats local time and wakes the host on each minute. The files library owns listing snapshots, navigation, search and preview workers. Disk paths are relative to a directory descriptor and resolved with Linux openat2 beneath the root, excluding symlinks and other mounts. Text and image previews have byte limits. A failed directory load leaves the old listing in place. File commands carry a snapshot ID so an old click cannot address a different listing.

The desktop maps trusted controls to commands, reads text from the Blitz editor and drives the app libraries. Each target has one replaceable assistant panel. Entered values live with the target's panel and carry over to fields of the same name. An answer never replaces a panel by itself. It waits until the user opens it.

`crates/html` tokenizes model HTML with html5ever. It rejects malformed or unrecognized fragments before they reach the DOM. Typed blocks are rendered through the same escaped templates as native controls. No model source is interpolated as raw HTML. The desktop and the headless evaluator send the same requests through `folio_assistant::Model`.

See [the panel contract](HTML.md).

## Windows, commands and dialogs

The shell allocates a new window ID on every open. Each Files window has its own location, history, filter, page, selection, previews and worker queues. Saved layouts remember window numbers and geometry and omit paths, drafts and panel content.

`Desktop` in `apps/desktop/src/state.rs` holds one part for each concern: window bindings, Files windows, panels, plugins, the assistant and the open dialog. `state/dispatch.rs` carries out each action. Background workers reply through an `Outbox`, which also wakes the event loop.

The desktop decodes trusted controls into typed actions at the input boundary. Each action enum formats its own `data-action` text next to the decoder, so templates build commands from typed values. To add a command, add a variant, its text, its decoder arm and a case in that enum's round-trip test. Files handles browsing and is independent of HTML and the model transport. The host validates a generated fragment against the grants of its window. The same grants supply the model instructions. A window without a provider grants nothing, whether it is Files or a native program. A generated fragment cannot supply a window ID or a desktop command.

Panel values belong to their owner. A single shell modal owns the current review, with one outstanding request identified by owner and request number. The modal records the app that opened it and accepts commands from that app only. Cancelling it invalidates the request. With no modal open, dock commands act on the active window, and commands for a window fail when there is none. Disk completions must match the window's opening serial and the browser's current read serial. Thumbnail notifications only wake the presenter, which drains each window's own cache.

## Generated windows

The shell owns presentation. Only a host action or launch option chooses a placement or anchor. An inline panel is a child of the built-in content. A popup is an absolutely positioned sibling of the content inside the owning frame. Its coordinates follow the frame and CSS title height. This keeps the guest widget, Wayland buffer size and z-order relative to other windows intact. A generated window gets its own shell ID, participates in normal movement, snapping, minimization and switching, and is omitted from saved layouts.

A panel always retains its original target and grants. Detachment preserves entered values, and closing its source closes any detached panel. Without grants a panel has only its own fields and calculations, and no access to processes, files or the program.

Clicks over a guest reach Smithay only when Blitz hits the actual native surface or an existing guest pointer grab owns the sequence. A focused popup suspends the guest keyboard seat and scopes Tab traversal to its own controls. A click back in the client or popup dismissal restores the seat. Native xdg popups retain their own lifecycle.

## Watching programs

`crates/context` turns a program's window into a `Snapshot`: its visible elements in reading order, each with a kind, a label, a value and states. It uses the AT-SPI accessibility bus and has no part in drawing or input. A `Watch` has a thread of its own. It reads the tree one level at a time with many calls in flight, then waits for an event from the program before it reads again. It rests for at least three times as long as the reading took. Dropping the watch cancels a read that is under way.

- **Finding the window.** The compositor reports the process of every client and the title of every window. A program is matched by process, and a window by title. If a script started the program, the title has to match, so that another program from the same script is never read by mistake. Two windows with the same title are not guessed.
- **Secrets.** Password fields are listed without their contents, which are never requested. GTK 4 before 4.18 reports a hidden entry as an ordinary one with its real text, so single-line fields of those versions are not read at all.
- **Identity.** Each object gets a number the first time it is read. No other object gets the same one while Folio runs, so a panel cannot end up showing the wrong element. `Snapshot::mark` and `Snapshot::find` recover an element whose object was replaced.
- **Limits.** A snapshot has up to 300 elements and 16 KiB of text, and says so if there was more. Lists are read around the rows in view.

`apps/desktop/src/context.rs` holds the user's choice for each program and the latest snapshot of each window. Both go when the program ends. Programs get two environment variables that make Qt and Firefox describe their windows. Folio does not change the accessibility settings of the desktop outside. `cargo run -p folio-context --example look -- PID TITLE` prints what Folio would see of a program.

**Acting.** `Watch::act` does one thing with one element, on the same thread, while the reading goes on. It looks at the element again first, and refuses if its kind, label, value or switch differ from the `Element` that it was given. That is the one the user saw in the review, so a window that changed meanwhile is left alone. After writing it waits up to half a second for the new value. An error says whether nothing was done or the outcome is unknown. The panel only holds the number of an element; `panels.rs` turns that into an `Act`, the dialog shows it, and only `confirm` in `state.rs` passes it on. `cargo run -p folio-context --example act -- PID TITLE press LABEL` does the same without Folio.

## Optional native interactions

`crates/interaction` defines a versioned request/reply protocol. `plugins.rs` in the desktop runs a bounded worker per channel. `crates/wayland` transfers an optional file descriptor when spawning a client, reports its PID and handles Wayland independently of the interaction protocol. It reports client move and resize requests with the shell's `Drag` type. The host can alternatively start an adapter executable connected over stdin and stdout. A launch has at most one provider. Only the first native window receives its grant.

`apps/desktop/src/state/interaction.rs` binds the provider to that window. Its snapshot supplies data for validated `data-bind` fields. Opening a panel from a model never changes the app. That takes a separate review. Inspection and preparation are cancellable. Late responses are ignored. Once the user confirms, the host waits for readback or reports an uncertain outcome. The app must revalidate its private target identity and values before writing. Undo uses the same path with the prior values.

The protocol carries typed data and constrained arithmetic. The shell renders the diff, confirmation controls and errors. Optional adapters run with the user's privileges. See [Native interaction plugins](Interactions.md) for the trust model, GTK example and Calc integration.

A snapshot grants typed properties. It can also grant read-only or selectable collections and named actions. The desktop adapter maps these to `folio_html::Grant` descriptors. The parser validates references and input order before building typed blocks. The model receives names and widget kinds. The view resolves the private values and rows from the active binding. Review uses the snapshot's labels and exact arguments. A single-use action receipt carries the app's updated state. Ordinary writes additionally require matching values and stable selectable rows before undo becomes available.

Files uses the protocol's rule for unsafe characters in displayed names, and `folio-html` its rules for names and ranges. An optional sidecar that cannot start leaves the program available. An explicit `--inspect` reports the failure and ends Folio.

## Asking a model

`crates/assistant` has two parts. `Model` turns a request into an answer, with Ollama or a server that has `/chat/completions`. It follows no redirects, allows plain HTTP only on this computer, and reads the answer as it is written, so that it can hang up when the answer is no longer wanted. The server then stops too.

`Queue` decides when. It runs one request at a time and holds at most one suggestion per window.

| Request | Starts | If another request is running |
| --- | --- | --- |
| Ask Folio | At once | A suggestion gives way and starts again later. An earlier question finishes first |
| A suggestion | After 2 seconds without a change, or 10 seconds after the first one | It waits |

After a suggestion, its window rests for 15 seconds or three times as long as the answer took.

`apps/desktop/src/assistant.rs` keeps the state of each window. It asks for a suggestion only if `Snapshot::gist` changed, which leaves out numbers, the selection and the elements that the panel already follows. Every answer carries a serial, so one for a closed window or an earlier question is dropped. Suggestions are also dropped while a question or its answer waits, and their problems appear only in **What Folio sees**. The panel is parsed when it arrives and again when the user opens it, because the program may have changed its controls.

Each new snapshot updates the values of the open panel through `Layer::refresh`. The view then replaces only the lines that changed. The model has no part in this.

Text from a window is untrusted. Each element is quoted on its own line of the request, and the model is told to treat it as data. That does not stop every trick, so the real limit is the panel language, which has no links, scripts or actions beyond the granted ones.

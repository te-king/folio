# Architecture

## Rendering

`apps/desktop` hosts one Blitz document. Rust templates in `src/view` use Maud to produce escaped HTML. The stylesheet at `ui/desktop.css` is shared across all sizes. The document contains four independently updated regions for the workspace, dock, modal and notice. After a command, the host compares each region with the previous markup and replaces only the changed regions through Blitz's HTML parser. A workspace change currently rebuilds both app trees in paired mode. This can reset scroll position and caret selection. More granular reconciliation is a future optimization.

Blitz uses Stylo for styles and Taffy for layout. The interactive client uses blitz-shell, winit, AccessKit and AnyRender's GPU Vello renderer. The snapshot command resolves the same document and sends the same paint operations to Vello CPU. It uses an explicit viewport and needs no outer display server. Fonts and rasterization can vary between machines.

The HTML export contains the complete stylesheet, inline SVG and data images. The Blitz host installs a data-URI-only resource provider. HTML exports have no scripts. Event handlers live in Rust.

## Native integration

- `folio-window` contains a client-specific header and sidebar on a common translucent frame. CSS sets the insets, proportions, active state and narrow layout.
- `folio-surface` hosts either first-party HTML or a native Wayland widget. CSS flex sizing determines the free space after adding a panel.
- `folio-mark` is a real Blitz custom widget. The host substitutes an AnyRender scene for its SVG fallback using `set_custom_widget`. CSS determines the widget bounds. The dock remains a standard button with an accessible label.

## Window management

`apps/desktop/src/windows.rs` owns the active window, dock entries and placement. A window is a built-in app or a Wayland `WindowId`. Native IDs pair a launch index with a monotonically increasing toplevel number on that connection. A new application window can never inherit a closed window's controls. The last active built-in app supplies the context for Ask Folio.

The trusted template creates one `<folio-surface id="wayland-0-0" tabindex="0" role="application">` per native window, with a distinct ID for each. The assistant HTML contract rejects shell elements. The CLI supplies programs and argument lists. Nothing in the DOM grants process or socket access.

### Window placement

Responsive tiles supply the starting rectangles. On the first drag, the host measures the visible frames in CSS pixels. With `--cascade`, or for a new floating window, the workspace supplies a staggered position. A single most-recent-first list determines the stacking order, Alt+Tab candidates and fallback focus. The separate visible list preserves document order and tile pagination. Minimizing keeps the placement, closing a native window removes it, and maximizing temporarily displays one window. Tiling clears manual placements.

`windows/geometry.rs` constrains the moving edges against the opposite edges, the window minimum and the work area above the dock. A smaller viewport temporarily fits stored rectangles to the available space. Below 721 logical pixels CSS switches to the active window.

`host/frames.rs` routes a press on a title or resize handle before ordinary HTML or Wayland input. Pointer identity and the initial rectangle stay fixed during the drag. Escape and pointer cancellation restore the starting layout. Motion updates the frame's inline CSS properties in place. Blitz uses the same stacking order for painting and hit testing. A separate stacking context keeps the dock and dialogs above the windows.

Each placement retains a free rectangle and an optional snap region. Snaps resolve against the current work area on each layout, including after a monitor resize. The shell shows a translucent target while dragging and commits the snap on release. A short work area falls back to halves when a quarter cannot meet the minimum height. A side target requires room for the minimum width. The top target uses the existing maximize action.

`host/switcher.rs` freezes the candidate list while a modifier is held. It releases the guest seat before presenting the chooser, commits focus on release and cancels on Escape, host blur or changes to the candidate list. Dialogs and pointer grabs keep priority. The alternate Ctrl+Backquote shortcut works when the outer desktop reserves Alt+Tab.

### Workspace files

`windows/layout.rs` stores versioned JSON. The window array follows focus order and each entry has a visible slot or a minimized marker. Built-in apps have stable names. Native identities combine the executable basename, occurrence among matching launches and the per-connection toplevel number. Restore only matches programs launched by the current command. Additional windows can claim their saved geometry when the client maps them. Two instances of the same program are distinguishable only by order.

The host compares completed layout changes before writing. Drag motion and tentative switcher choices never reach disk. Updates replace the file atomically using a temporary file in the same directory. Invalid or unsupported automatic files are preserved and persistence is disabled for that run. Errors in explicitly selected files are reported at launch. Snapshots and HTML exports read only an explicit layout, keeping default render checks reproducible.

### Display, clients and lifetime

`crates/wayland` serves a single Smithay display and seat on a calloop thread. Each program inherits its own end of a fresh Unix socket pair via `WAYLAND_SOCKET`. No listening socket is created. The caller’s permissions apply to each child. Launch errors and disconnects are reported by launch index. Unrelated windows stay live. Closing a window sends `xdg_toplevel.close`. On shutdown Folio closes the display and reaps launched processes, forcibly if necessary.

The first window for each launch is reserved before the handshake. Additional xdg-toplevels receive their own frames on first presentation. A mailbox coalesces frames per window. It preserves lifecycle changes separately from other windows' frames and uses a wakeup to schedule a repaint. A session retains the connection and image slots independently of their Blitz nodes, so replacing the workspace or minimizing a window does not restart the process.

### Geometry and rendering

Blitz resolves CSS rectangles in logical pixels. When a visible native surface changes size, the host sends the new dimensions to its xdg-toplevel. Smithay offers server decorations through xdg-decoration and an output at scale 1. Fixed-size surfaces are centered and scaled uniformly. Hidden windows pause their frame callbacks. Visible windows share a callback cadence of up to 60 Hz.

The buffer path validates XRGB8888 and ARGB8888 `wl_shm` buffers, copies cropped rows into owned premultiplied RGBA, then releases the buffer. Each committed window tree is limited to 128 layers and 64 MiB, with at most 8192 pixels per axis per buffer after cropping. Unchanged layers share pixel storage. Vello paints subsurfaces in stacking order, then popups, clipped to the rounded work area. Headless renders wait up to eight seconds for initial frames and up to half a second more for additional toplevels and resize replies.

### Focus and popups

The host maps pointer input through the inverse paint transform. Smithay hit-tests front to back, including client input regions. Hover and keyboard focus are independent. Pointer drags retain the pressed target. A focus transfer releases held keys and buttons, clears grab serials and updates xdg activation. Key events tagged for a different owner are discarded. Folio dialogs take priority over client input.

A client can initiate a drag from its own decorations with `xdg_toplevel.move` or `resize`. Smithay checks the seat, target, focus and implicit grab serial for the held primary button. A press token lets the host reject a delayed request after release or a subsequent press. On transfer the host releases the client button and takes over the gesture with the original pointer coordinates.

`popup.rs` tracks parent chains and stacks up to 32 popups per window. The positioner uses the parent’s window geometry. Reposition tokens and reactive size changes are handled through xdg-shell. Hit testing and painting use the same committed offsets. A popup grab needs the focused client, the shared seat, a recent input serial and the current grab parent. The top grabbed menu takes keyboard focus. Dismissal proceeds from child to parent.

This is a nested compositor. Shared-memory copies, default XKB input and clipping to each work area are deliberate limits. DMA-BUF, damage-based uploads, rotated buffers, cross-window popup placement, guest accessibility trees, text input protocols and desktop clipboard bridging remain open.

## State and trust

The calendar library owns civil dates, event IDs, availability and conflict checks. Hidden events still block time. The files library owns listing snapshots, navigation, bounded feeds and preview workers. Disk paths are relative to a directory descriptor and resolved with Linux openat2 beneath the root, excluding symlinks and other mounts. Text and image previews have byte limits. A failed directory load leaves the old listing in place. File commands carry a snapshot ID so an old click cannot address a different listing.

The desktop maps trusted controls to commands, reads text from the Blitz editor and drives the app libraries. Each app has one replaceable assistant panel. Drafts live with the app's panel and survive same-field edits. A generation is scoped to its requesting app and revision. Cancelled or superseded responses cannot replace the user's current panel. Cancelling an in-flight HTTP request discards the response when it arrives.

`crates/html` tokenizes model HTML with html5ever. It rejects malformed or unrecognized fragments before they reach the DOM. Typed blocks are rendered through the same escaped templates as native controls. No model source is interpolated as raw HTML. `crates/ollama` supplies loopback transport, shared by the desktop and headless evaluator.

See [the panel contract](HTML.md) and [evaluation](Evaluation.md).

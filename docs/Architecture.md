# Architecture

## Rendering

`apps/desktop` hosts one Blitz document. Rust templates in `src/view` use Maud to produce escaped HTML. The stylesheet at `ui/desktop.css` is shared across all sizes. The document contains four independently updated regions for the workspace, dock, modal and notice. After a command, the host compares each region with the previous markup and replaces only the changed regions through Blitz's HTML parser. A workspace change currently rebuilds both app trees in paired mode. This can reset scroll position and caret selection. More granular reconciliation is a future optimization.

Blitz uses Stylo for styles and Taffy for layout. The interactive client uses blitz-shell, winit, AccessKit and AnyRender's GPU Vello renderer. The snapshot command resolves the same document and sends the same paint operations to Vello CPU. It uses an explicit viewport and needs no outer display server. Fonts and rasterization can vary between machines.

The HTML export contains the complete stylesheet, inline SVG and data images. The Blitz host installs a data-URI-only resource provider. HTML exports have no scripts. Event handlers live in Rust.

## Native integration

- `folio-window` contains a client-specific header and sidebar on a common translucent frame. CSS sets the insets, proportions, active state and narrow layout.
- `folio-surface` hosts either first-party HTML or a native Wayland widget. CSS flex sizing determines the free space after adding a panel.
- `folio-mark` is a real Blitz custom widget. The host substitutes an AnyRender scene for its SVG fallback using `set_custom_widget`. CSS determines the widget bounds. The dock remains a standard button with an accessible label.

## Nested Wayland window

The trusted desktop template creates `<folio-surface id="wayland" tabindex="0" role="application">`. Only `--embed` supplies program arguments. The HTML contract rejects shell elements, including `folio-surface`. No command, socket or client handle is read from the DOM.

1. `apps/desktop/src/host/embedded.rs` resolves the slot in Blitz before launch. `crates/wayland` spawns the requested program with one end of a Unix socket pair as `WAYLAND_SOCKET`. Smithay serves the other end on a calloop thread. There is no listening socket. This runs the application with the caller’s privileges.
2. Smithay configures one maximized xdg-toplevel at the logical CSS size and offers server decorations through xdg-decoration. The output is scale 1. Changes to the painted slot reconfigure the client. Clients can decline the size. Their content is centered and uniformly scaled to fit.
3. The compositor validates XRGB8888 and ARGB8888 `wl_shm` buffers, copies the relevant rows into owned premultiplied RGBA, then releases the buffer. The committed tree is limited to 128 layers and 64 MiB, with at most 8192 pixels per axis per buffer after cropping. The compositor publishes the latest frame in stacking order after dispatch, sharing unchanged layers. Frame callbacks are paced at up to 60 Hz and paused while the slot is hidden.
4. A wakeup schedules a repaint. The widget clips the layers to the rounded work area and paints them through Vello. A session owns the connection and last frame independently of the DOM. Replacing or hiding the element preserves the process. Headless snapshots wait up to eight seconds for a frame.
5. The inverse paint transform maps pointer coordinates to logical surface space. Hit testing respects stacking and input regions. Clicks grant keyboard focus. Smithay handles grabs and the default XKB keymap. Host controls and modal dialogs release input. Close requests use `xdg_toplevel.close`. Exiting the host closes the connection and reaps the launched child, forcibly if needed.

This is a nested compositor. It does not take over the user’s desktop. It copies complete committed images, without damage-based uploads or DMA-BUF import. Rotated buffers, popup composition, multiple toplevels, guest accessibility trees, text input protocols and desktop clipboard bridging remain out of scope. Use applications that can open a fresh instance on the inherited connection.

## State and trust

The calendar library owns civil dates, event IDs, availability and conflict checks. Hidden events still block time. The files library owns listing snapshots, navigation, bounded feeds and preview workers. Disk paths are relative to a directory descriptor and resolved with Linux openat2 beneath the root, excluding symlinks and other mounts. Text and image previews have byte limits. A failed directory load leaves the old listing in place. File commands carry a snapshot ID so an old click cannot address a different listing.

The desktop maps trusted controls to commands, reads text from the Blitz editor and drives the app libraries. Each app has one replaceable assistant panel. Drafts live with the app's panel and survive same-field edits. A generation is scoped to its requesting app and revision. Cancelled or superseded responses cannot replace the user's current panel. Cancelling an in-flight HTTP request discards the response when it arrives.

`crates/html` tokenizes model HTML with html5ever. It rejects malformed or unrecognized fragments before they reach the DOM. Typed blocks are rendered through the same escaped templates as native controls. No model source is interpolated as raw HTML. `crates/ollama` supplies loopback transport, shared by the desktop and headless evaluator.

See [the panel contract](HTML.md) and [evaluation](Evaluation.md).

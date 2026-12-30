# Architecture

## Rendering

`apps/desktop` hosts one Blitz document. Rust templates in `src/view` use Maud to produce escaped HTML. The stylesheet at `ui/desktop.css` is shared across all sizes. The document contains four independently updated regions for the workspace, dock, modal and notice. After a command, the host compares each region with the previous markup and replaces only the changed regions through Blitz's HTML parser. A workspace change currently rebuilds both app trees in paired mode. This can reset scroll position and caret selection. More granular reconciliation is a future optimization.

Blitz uses Stylo for styles and Taffy for layout. The interactive client uses blitz-shell, winit, AccessKit and AnyRender's GPU Vello renderer. The snapshot command resolves the same document and sends the same paint operations to Vello CPU. It uses an explicit viewport and no window system. Fonts and rasterization can vary between machines.

The HTML export contains the complete stylesheet, inline SVG and data images. The Blitz host installs a data-URI-only resource provider. HTML exports have no scripts. Event handlers live in Rust.

## Native integration

- `folio-window` contains a client-specific header and sidebar on a common translucent frame. CSS sets the insets, proportions, active state and narrow layout.
- `folio-surface` is the white work area containing first-party HTML. CSS flex sizing determines the free space after adding a panel.
- `folio-mark` is a real Blitz custom widget. The host substitutes an AnyRender scene for its SVG fallback using `set_custom_widget`. CSS determines the widget bounds. The dock remains a standard button with an accessible label.

A future compositor experiment can give a dedicated trusted element a surface owned by Smithay. Start with one nested xdg-toplevel and match its configured size, scale and input transform to its CSS box. Account for clipping, popups, damage, frame callbacks, keyboard focus, pointer grabs and buffer release before attempting a desktop shell. Only the compositor can grant a client surface. Models never supply client handles.

## State and trust

The calendar library owns civil dates, event IDs, availability and conflict checks. Hidden events still block time. The files library owns listing snapshots, navigation, bounded feeds and preview workers. Disk paths are relative to a directory descriptor and resolved with Linux openat2 beneath the root, excluding symlinks and other mounts. Text and image previews have byte limits. A failed directory load leaves the old listing in place. File commands carry a snapshot ID so an old click cannot address a different listing.

The desktop maps trusted controls to commands, reads text from the Blitz editor and drives the app libraries. Each app has one replaceable assistant panel. Drafts live with the app's panel and survive same-field edits. A generation is scoped to its requesting app and revision. Cancelled or superseded responses cannot replace the user's current panel. Cancelling an in-flight HTTP request discards the response when it arrives.

`crates/html` tokenizes model HTML with html5ever. It rejects malformed or unrecognized fragments before they reach the DOM. Typed blocks are rendered through the same escaped templates as native controls. No model source is interpolated as raw HTML. `crates/ollama` supplies loopback transport, shared by the desktop and headless evaluator.

See [the panel contract](HTML.md) and [evaluation](Evaluation.md).

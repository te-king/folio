# Rendering and layout review

Each FIS panel has one measured layout. Painting, hit testing, text input and accessibility use the same logical rectangles. Try the [responsive search example](FIS.md#size-a-row) in either app.

## How a frame works

1. [Interface transactions](../crates/components/src/schema.rs) validate each candidate sheet against the app schema. A successful commit reconciles control identities, draft values and focus. A failed transaction leaves the live view alone.
2. [Frame](../crates/components/src/chrome.rs) chooses where to put the auxiliary panel. It uses [Taffy Flexbox](../crates/ui/src/flex.rs) to split bounded regions into fixed and growing parts. The host still controls the dock, app chrome and native grid.
3. [Panel layout](../crates/components/src/chrome/layout.rs) gathers feed requests from the entire tree. It fetches each feed once at the largest requested limit. Counts describe the full feed. Repeated layout measurements read the same snapshot.
4. Each form, group or list becomes a flex container. The root has a definite width and content-driven height. Taffy wraps rows, distributes extra space on each line and asks the host to measure leaves at the resulting widths. Columns stretch their children horizontally. Choice controls reserve space for the widest option in both font weights. Nested groups propagate that minimum width.
5. [Canvas](../crates/ui/src/canvas.rs) uses Parley for measurement and painting. Its cache key includes the text, font size, weight and optional wrap width. Paragraphs use whole logical pixels for line breaks. Long unbroken words may split at cluster boundaries. The layout keeps fractional positions until painting.
6. [Panel presentation](../crates/components/src/chrome/flow.rs) uses the measured content height and rectangles. Simple summaries show a page of uniform list rows below an optional fixed metric. If a wrapped metric leaves too little room for a page, the panel scrolls. Other panels scroll to reveal the focused control. The viewport clips the visible hit targets and the Vello scene.
7. [ControlLayout](../crates/components/src/forms.rs) shares each field and option rectangle with the painter, pointer targets and [AccessKit nodes](../crates/components/src/forms/access.rs). Offscreen controls can request focus. An obscuring modal replaces the background tree.
8. [TextEditor](../crates/ui/src/editor.rs) keeps editing on one horizontally scrolling line. [The winit host](../crates/ui/src/platform.rs) passes the logical caret area to the input method and scales the tree at the window root. Vello renders at display scale. Snapshot rendering shares scene construction and reads back a PNG.

## Further work

| Finding | Next step | Acceptance check |
|---|---|---|
| FIS controls have layer-scoped identities. Native buttons currently use role, label and occurrence across consecutive frames. | Give dynamic native rows durable model identities before adding live directory watches or calendar synchronization. | Reordering same-named items preserves the intended target. A request for a removed row has no effect. |
| Each requested frame rebuilds the scene and semantic nodes. Label shaping is cached. The host sends a full tree when accessibility is active. | Measure layout, tree construction and GPU submission separately before adding caches. Include a large folder and repeated FIS edits. | Compare frame times and allocations on a hardware GPU with accessibility enabled and disabled. |

## Verification boundary

The Files tests compare focused accessibility bounds with the actual pointer rectangles at 360×480, 390×844, 700×480 and 1100×540 using a 1.5× root transform. Calendar tests exercise scrolling, required-field validation, choice and toggle actions, modal isolation and stale IDs after a layer is replaced. Both apps exercise width changes, including adjacent buttons at 360 logical pixels, nested groups and choice targets. Files checks translated labels, a right-to-left button, draft preservation and paged list actions. The [render suite](../scripts/check-render.sh) covers 37 snapshots. It compares the wide layout with a forced stack at the same size and checks that dropping the sizing layer restores the original pixels. Live IME behaviour and external decorations require a desktop session.

For live testing, launch either app with `--window --form` on a Wayland session with AT-SPI enabled. Focus the first field, enter text with an IME, move the selection and activate a button. Check that the panel follows focus. Dismiss the panel and check that its controls are gone. Repeat with Orca and a physical touch device before treating the mobile interaction as complete.

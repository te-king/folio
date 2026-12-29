# Rendering and layout review

Each interface retains one measured Taffy tree for its active FIS panel. Painting, hit testing, text input and accessibility use the same logical rectangles. Try the [responsive search example](FIS.md#size-a-row) in either app.

## How a frame works

1. [Interface transactions](../crates/components/src/schema.rs) validate each candidate sheet against the app schema. A successful commit reconciles control identities, draft values and focus. A failed transaction leaves the live view alone.
2. [Frame](../crates/components/src/chrome.rs) chooses where to put the auxiliary panel. It uses [Taffy Flexbox](../crates/ui/src/flex.rs) to split bounded regions into fixed and growing parts. The host still controls the dock, app chrome and native grid.
3. [Panel compilation](../crates/components/src/widgets.rs) collects feed requests once per validated sheet. At draw time the host fetches each feed once at the largest requested limit. Counts describe the full feed. Repeated layout measurements read the same snapshot.
4. Each form, group or list becomes a flex container. The root has a definite width and content-driven height. Taffy wraps rows, distributes extra space on each line and asks the host to measure leaves at the resulting widths. Columns stretch their children horizontally. Choice controls reserve space for the widest option in both font weights. Nested groups propagate that minimum width.
5. [Canvas](../crates/ui/src/canvas.rs) uses Parley for measurement and painting. Its cache key includes the text, font size, weight and optional wrap width. Paragraphs use whole logical pixels for line breaks. Long unbroken words may split at cluster boundaries. The layout keeps fractional positions until painting.
6. [Panel presentation](../crates/components/src/chrome/flow.rs) uses the measured content height and rectangles. Simple summaries show a page of uniform list rows below an optional fixed metric. If a wrapped metric leaves too little room for a page, the panel scrolls. Other panels scroll to reveal the focused control. The viewport clips the visible hit targets and the Vello scene.
7. [ControlLayout](../crates/components/src/forms.rs) shares each field and option rectangle with the painter, pointer targets and [AccessKit nodes](../crates/components/src/forms/access.rs). Offscreen controls can request focus. An obscuring modal replaces the background tree.
8. [TextEditor](../crates/ui/src/editor.rs) keeps editing on one horizontally scrolling line. [The winit host](../crates/ui/src/platform.rs) passes the logical caret area to the input method and scales the tree at the window root. Vello renders at display scale. Snapshot rendering shares scene construction and reads back a PNG.

## Retained panel layout

[PanelLayout](../crates/components/src/chrome/layout.rs) owns a [FlexTree](../crates/ui/src/flex/retained.rs) for each interface. The tree retains Taffy node IDs, measurement inputs and rectangles relative to the panel origin. A key combines the creating layer and the expanded FIS element ID. A list also has a key for each row position. A position identifies a layout slot only. Each frame binds the current title, detail, icon and host action to the slot.

| Change | Work on the next frame |
|---|---|
| Typing, focus, scrolling, pagination or movement at the same content width | Project cached rectangles into the viewport. Rebuild the visible targets with current state. |
| Button emphasis, placeholder, action or row detail | Paint the current values using the existing geometry. |
| Control label with the same structure and sizing rules | Queue the latest label per key. Update changed measurement inputs together and let Taffy recompute affected branches. An edit reverted before drawing can require zero measurements. |
| Width, presentation mode, row count, wrapped result title, sizing or structure | Compare keys, measurement inputs, styles and ordered child IDs. Apply only differences. Remove obsolete nodes and their contexts. |
| Layer removal and recreation | Retire keys owned by the old layer even when both operations occur in one transaction. Dismissing a panel releases its tree. |
| Invalid sheet | Keep the published layout, queued edits, focus and drafts intact. |

A flex line can ask for several widths before settling on its final positions. Each leaf remembers up to eight width and height pairs. Changing the measurement input replaces its cache. The host must include all height-affecting properties in that input. If Folio gains configurable fonts or text scaling, those settings will also need to invalidate measurements.

### Reproduce the measurements

Run this test from the workspace root. It draws the Files [Quick Search sheet](../examples/responsive.fis) at 640 × 844 and changes the submit caption to a longer label.

```sh
cargo test --locked -p folio-files retained_panel_updates_only_changed_layout_inputs -- --nocapture
```

The development run produced these values from `Interface::panel_layout.stats()`.

| Frame | Nodes created | Existing measurement inputs changed | Calls to measure height |
|---|---:|---:|---:|
| First draw | 12 | 0 | 19 |
| Repeated draw | 0 | 0 | 0 |
| One button label changed | 0 | 1 | 3 |

The first draw initializes six leaf inputs. The counters cover panel layout only. Font metrics and the widths Taffy probes can change the exact counts. The tests compare incremental placements with fresh layouts and check reuse after edits, movement, resizing and replacement. These numbers do not measure end-to-end frame time.

The sheet resolver still validates a complete candidate transaction. Each requested frame also resolves current feeds, computes shell regions, builds the Vello scene and emits accessibility nodes. Layout reuse does not assume the host model is unchanged.

## Further work

| Finding | Next step | Acceptance check |
|---|---|---|
| FIS controls have layer-scoped identities. Native buttons currently use role, label and occurrence across consecutive frames. | Give dynamic native rows durable model identities before adding live directory watches or calendar synchronization. | Reordering same-named items preserves the intended target. A request for a removed row has no effect. |
| Each requested frame rebuilds the scene and semantic nodes. Label shaping is cached. The host sends a full tree when accessibility is active. | Profile sheet resolution, layout, tree construction and GPU submission separately. Include a large folder and repeated FIS edits. | Compare frame times and allocations on a hardware GPU with accessibility enabled and disabled. |

## Verification boundary

The Files tests compare focused accessibility bounds with the actual pointer rectangles at 360×480, 390×844, 700×480 and 1100×540 using a 1.5× root transform. Calendar tests exercise scrolling, required-field validation, choice and toggle actions, modal isolation and stale IDs after a layer is replaced. Both apps exercise width changes, including adjacent buttons at 360 logical pixels, nested groups and choice targets. Files checks translated labels, a right-to-left button, draft preservation and paged list actions. The [render suite](../scripts/check-render.sh) covers 37 snapshots. It compares the wide layout with a forced stack at the same size and checks that dropping the sizing layer restores the original pixels. Live IME behaviour and external decorations require a desktop session.

For live testing, launch either app with `--window --form` on a Wayland session with AT-SPI enabled. Focus the first field, enter text with an IME, move the selection and activate a button. Check that the panel follows focus. Dismiss the panel and check that its controls are gone. Repeat with Orca and a physical touch device before treating the mobile interaction as complete.

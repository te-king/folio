# Rendering and layout review

Each interface retains one measured Taffy tree for its active FIS panel. Painting, hit testing, text input and accessibility use the same logical rectangles. Try the [responsive search example](FIS.md#size-a-row) in either app.

## How a frame works

1. [Interface transactions](../crates/runtime/src/lib.rs) validate each candidate sheet against the app schema. A successful commit reconciles control identities, draft values and focus. A failed transaction leaves the live view alone.
2. [Frame](../crates/components/src/chrome.rs) chooses where to put the auxiliary panel. It uses [Taffy Flexbox](../crates/ui/src/flex.rs) to split bounded regions into fixed and growing parts. The host still controls the dock, app chrome and native grid.
3. [Panel compilation](../crates/runtime/src/widgets.rs) collects feed requests once per validated sheet. At draw time the host fetches each feed once at the largest requested limit. Counts describe the full feed. Repeated layout measurements read the same snapshot.
4. Each form, group or list becomes a flex container. The root has a definite width and content-driven height. Taffy wraps rows, distributes extra space on each line and asks the host to measure leaves at the resulting widths. Columns stretch their children horizontally. Choice controls reserve space for the widest option in both font weights. Nested groups propagate that minimum width.
5. [Canvas](../crates/ui/src/canvas.rs) uses Parley for measurement and painting. Its cache key includes the text, font size, weight and optional wrap width. Paragraphs use whole logical pixels for line breaks. Long unbroken words may split at cluster boundaries. The layout keeps fractional positions until painting.
6. [Panel presentation](../crates/components/src/chrome/flow.rs) uses the measured content height and rectangles. Simple summaries show a page of uniform list rows below an optional fixed metric. If a wrapped metric leaves too little room for a page, the panel scrolls. Other panels scroll to reveal the focused control. The viewport clips the visible hit targets and the Vello scene.
7. [ControlLayout](../crates/components/src/forms.rs) shares each field and option rectangle with the painter, pointer targets and [AccessKit nodes](../crates/components/src/forms/access.rs). Offscreen controls can request focus. An obscuring modal replaces the background tree.
8. [TextEditor](../crates/ui/src/editor.rs) keeps editing on one horizontally scrolling line. [The winit host](../crates/ui/src/platform.rs) passes the logical caret area to the input method and scales the tree at the window root. Vello renders at display scale. Snapshot rendering shares scene construction and reads back a PNG.

## Input ownership

The [input router](../crates/components/src/input.rs) uses three scopes. In the workspace, focused form controls receive keys and text edits. Files search takes keyboard input inline while the visible form can still receive an accessibility focus request. A modal hides background controls and replaces the accessibility tree with a named dialog inside the window. Each native editor lives inside its owning view. Leaving the view drops the session, including any IME composition, selection and text node ID.

Pointer hits resolve in reverse paint order. Native AccessKit clicks use the node ID to select a typed action in the displayed frame. Two controls can have identical bounds. A dialog replaces both maps. File actions carry the directory snapshot and entry index. Calendar actions carry an event ID or a civil time slot. Removed or replaced items cannot redirect a queued action to a different item.

The last frame stays interactive during a window drag and during FIS changes proven to affect only button emphasis or input placeholder text. The proof compares resolved nodes, order, layer ownership, uninterrupted lifetimes and app-declared chrome switches. Structural updates and modal transitions clear the old targets immediately. Other changes conservatively wait for a fresh frame.

The window host filters Enter auto-repeat and preserves repeated typing, cursor motion and deletion. Calendar assigns a token to each form proposal. The active window acknowledges that token after submitting the frame for presentation. Offscreen rendering and a token from a different review cannot unlock Save. Saving then requires fresh input. The app still validates the title and checks for scheduling conflicts at confirmation.

## Reading position

The [panel presenter](../crates/components/src/chrome/flow.rs) remembers an item within a particular FIS list. A page turn or wheel gesture chooses a new anchor. Resizing a page recomputes the page containing that item. In scrolling mode the presenter applies the change in the row's position to the scroll offset. An unchanged row leaves the exact offset alone. A focused field can take precedence when it needs to be revealed.

Try the Files Images panel at 360 × 480. Go to the second image, expand the window until all images fit, then shrink it again. The second image stays visible. Adding a help line can change the panel to a scrolling layout. Removing that line restores pagination with the same item in view. Shorter lists clamp to the available range. Dropping the list's layer retires its anchor and accessible occurrences.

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

## Large folder experiment

The [Files browser](../apps/files/src/model.rs) computes matching entry IDs once per directory and query. The collection and keyboard navigation use this full list. Image and folder metrics retain the full counts and at most ten IDs each, the maximum FIS list length. A request for largest files builds a bounded heap only when rows are needed. Equal sizes preserve directory order. Count-only requests skip ranking. A successful folder load, refresh or changed search string invalidates the result. A failed load leaves it intact.

Calendar shares one lazy availability calculation between the highlighted grid and the gaps feed per frame. An events-only panel skips that work unless the grid also requests highlights. A count-only events metric skips sorting.

Run the [timing experiment](../apps/files/src/model/tests.rs) from the workspace root.

```sh
cargo test --release --locked --workspace large_folder_redraws -- --ignored --nocapture
```

The experiment draws 100,000 in-memory text files in a 1280 × 800 list with the Largest files panel open. It alternates between two queries that both match every file and measures the first draw after each change and the next unchanged draw. Results are medians of 21 samples after four warm-up cycles. Timings cover clearing the canvas and building the scene on the CPU. Disk reads, GPU submission and display latency are outside this measurement.

| Frame | Before caching | With shared results |
|---|---:|---:|
| Unchanged query | 6.14 ms | 0.11 ms |
| Changed query | 6.11 ms | 2.22 ms |

These figures come from paired optimized runs on one development machine. The cache trades memory for fewer scans. A changed query still checks each name. The correctness tests compare every feed against full filtering and stable sorting, including Unicode queries and equal-size files.

## Further work

| Finding | Next step | Acceptance check |
|---|---|---|
| A new directory snapshot retires all previous file targets. Calendar IDs last for one session. | Before adding filesystem watches or calendar sync, define when a provider can establish continuity across snapshots. | A verified move keeps its identity and an unrelated replacement cannot inherit it. |
| Each requested frame rebuilds the scene and semantic nodes. Label shaping is cached. The host sends a full tree when accessibility is active. | Profile sheet resolution, layout, tree construction and GPU submission separately. Include a large folder and repeated FIS edits. | Compare frame times and allocations on a hardware GPU with accessibility enabled and disabled. |

## Verification boundary

The Files tests compare focused accessibility bounds with the actual pointer rectangles at 360×480, 390×844, 700×480 and 1100×540 using a 1.5× root transform. Calendar tests exercise scrolling, required-field validation, choice and toggle actions, modal isolation and stale IDs after a layer is replaced. Both apps exercise width changes, including adjacent buttons at 360 logical pixels, nested groups and choice targets. Files checks translated labels, a right-to-left button, draft preservation and paged list actions. The [render suite](../scripts/check-render.sh) covers 37 snapshots. It compares the wide layout with a forced stack at the same size and checks that dropping the sizing layer restores the original pixels. Live IME behaviour and external decorations require a desktop session.

For live testing, launch either app with `--window --form` on a Wayland session with AT-SPI enabled. Focus the first field, enter text with an IME, move the selection and activate a button. Check that the panel follows focus. Dismiss the panel and check that its controls are gone. Repeat with Orca and a physical touch device before treating the mobile interaction as complete.

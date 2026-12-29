# Rendering and layout review

**Keep the current graphics stack.** Before adding more FIS widgets, make one measured layout the source of painting, hit testing, text input and accessibility. The first shared calculation is in place for form fields and choice buttons.

## How a frame works

1. [Interface transactions](../crates/components/src/schema.rs) resolve a candidate sheet and validate the app schema. A successful commit reconciles control identities, draft values and focus. A failed transaction leaves the live view alone.
2. [Frame](../crates/components/src/chrome.rs) lays out the dock, window and content area. [Canvas](../crates/ui/src/canvas.rs) uses Taffy Flexbox for fixed and growing regions. These regions use logical pixels.
3. [Panel flow](../crates/components/src/chrome/flow.rs) collects the requested data feeds and places controls. It stacks a row vertically when any child would be too narrow. It computes a scroll offset that reveals the focused control, then clips painting and pointer targets to the panel.
4. [ControlLayout](../crates/components/src/forms.rs) supplies each field and option rectangle to the painter, pointer targets and [AccessKit nodes](../crates/components/src/forms/access.rs). A clipped control stays in the accessibility tree and can request focus. Its visible bounds follow the viewport. An obscuring modal replaces the background tree.
5. [TextEditor](../crates/ui/src/editor.rs) uses one Parley line for glyphs, selection, caret, pointer placement and accessible text runs. It scrolls horizontally to keep the insertion point visible. IME preedit stays local to the active editor.
6. [The winit host](../crates/ui/src/platform.rs) passes the logical caret area to the input method and scales the tree at the window root. Vello renders the scene at the display scale. Snapshot rendering shares the scene construction and reads back a PNG.

## Priorities for the next layout change

| Finding | Next step | Acceptance check |
|---|---|---|
| Panel flow uses fixed control heights and width thresholds. Long labels can be elided even when wrapping would fit. | Supply Parley measurements for wrapping text and let Taffy size a nested panel in one pass. Start with the Files filter. | Long translated labels, right-to-left text and two adjacent buttons remain usable at 360 logical pixels. Short panels keep their current spacing. |
| Simple lists use pagination while form panels scroll. The two paths calculate row bounds independently. | Reuse one placement result for both paths and keep pagination as an explicit presentation choice. | A focus request, pointer activation and a screen reader action all select the same row after resizing. |
| FIS controls have layer-scoped identities. Native buttons currently use role, label and occurrence across consecutive frames. | Give dynamic native rows durable model identities before adding live directory watches or calendar synchronization. | Reordering same-named items preserves the intended target. A request for a removed row has no effect. |
| Each requested frame rebuilds the scene and semantic nodes. Label shaping is cached. The host sends a full tree when accessibility is active. | Measure layout, tree construction and GPU submission separately before adding caches. Include a large folder and repeated FIS edits. | Compare frame times and allocations on a hardware GPU with accessibility enabled and disabled. |

## Verification boundary

The Files tests compare focused accessibility bounds with the actual pointer rectangles at 360×480, 390×844, 700×480 and 1100×540 using a 1.5× root transform. Calendar tests exercise scrolling, required-field validation, choice and toggle actions, modal isolation and stale IDs after a layer is replaced. The render suite covers 29 desktop and narrow screenshots. It does not exercise a live IME or external decorations.

For live testing, launch either app with `--window --form` on a Wayland session with AT-SPI enabled. Focus the first field, enter text with an IME, move the selection and activate a button. Check that the panel follows focus. Dismiss the panel and check that its controls are gone. Repeat with Orca and a physical touch device before treating the mobile interaction as complete.

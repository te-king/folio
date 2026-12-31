# Native interaction plugins

Folio can ask a native application for a small set of controls over its current content. The application decides which inputs to offer, what a change means and whether it is safe to apply. Folio builds the popup, evaluates the preview locally and owns the final confirmation. The feature works offline without a model.

## Try the same app two ways

On Debian or Ubuntu, install `python3-gi gir1.2-gtk-3.0` for [Print Studio](../examples/print-studio). The accessibility adapter also needs `gir1.2-atspi-2.0 at-spi2-core` and an active accessibility bus. The Python examples use the system Python 3.10 or newer. Run these from the Linux package directory, or substitute `target/release/folio` after `cargo build --release --locked --workspace`.

```sh
./folio --plugin 1=app --inspect 1 --embed ./examples/print-studio
./folio --plugin 1=./plugins/folio-atspi-live --inspect 1 --embed ./examples/print-studio
```

| App-provided API | AT-SPI adapter |
| --- | --- |
| ![Typed Print Studio panel](../previews/print-interaction.png) | ![The same Copies slider through AT-SPI](../previews/atspi-interaction.png) |
| The app supplies typed settings, selectable sections, the latest proof and a proof action. | The adapter discovers a labelled slider and exposes it as `value1`. |

In the direct app example, click inside Print Studio and press **Alt+C** to toggle Cover. Watch the selected sections change in the **Live** panel. Press the shortcut again to restore the original selection. You can also change the paper size or move the native slider.

To try a conflicting edit, increase **Copies** in the Folio panel without applying it. Click inside Print Studio and press **Alt+C**. The panel returns to the app’s copy count and shows **App updated** with the field key `copies`. You can keep editing even while the notice is visible. A new edit still needs review before it can reach the app.

With the accessibility adapter, click inside Print Studio, press **Alt+O** to focus Copies and use the right arrow. Check that the **Live** panel shows 13 and the slider retains keyboard focus. Press the left arrow to return to 12. For manual **Refresh** only, use `--plugin 1=./plugins/folio-atspi`.

Increase Copies. The native slider stays at 12 until you select **Review changes** and then **Apply in app**. Try **Review undo** to put it back. This example never prints anything.

With the app API, change the project, paper, double-sided setting and sections. Try **Create proof** with a draft of 13 copies. Review the proposed 104 sheets and choose **Run in app** to make a local proof, or cancel to leave the app untouched. The latest proof appears as a read-only collection. This action leaves the print settings alone.

![Review of a proof with all five typed arguments](../previews/proof-review.png)

All Folio options precede the first `--embed`. Each `--plugin N=...` is a separate grant to the first toplevel of the Nth launch, counting from 1. Pair different programs with different providers in one session.

```sh
./folio --plugin 1=app --plugin 2=./plugins/folio-atspi \
  --embed ./plugins/folio-calc --embed ./examples/print-studio
```

Activate a window and open **Ask Folio → App controls**. The optional `--inspect N` opens that popup on startup. **Refresh** takes a fresh snapshot and rebuilds the panel from the app’s controls. Closing the parent drops its grant and any detached tool. Secondary windows have no grant. There is no automatic discovery, registration by title, implicit fallback or persistent authorization.

Both **Refresh** and **Ask Folio → App controls** ask before discarding edits or single-step undo. In Print Studio, increase **Copies** in the panel and choose **Refresh**. The review lists `copies` without the draft value. **Keep panel** or Escape preserves the draft and the live subscription. **Replace panel** starts a new inspection. This sends no settings to the app. With no edits or undo, inspection starts immediately.

Once an inspection is sent, the provider may retire the old subscription. Cancelling the pending read or receiving a failure closes superseded app controls. A live change during review cancels the review and follows the usual [live update rules](#live-updates).

## Real LibreOffice Calc

Install `libreoffice-calc libreoffice-gtk3 python3-uno`. The [launcher](../plugins/folio-calc) creates a separate LibreOffice profile and a randomly named local UNO pipe. Run the demo first.

```sh
./folio --plugin 1=app --inspect 1 --embed ./plugins/folio-calc --live
./folio --plugin 1=app --embed ./plugins/folio-calc ./budget.ods
```

![Live Calc and the projected revenue popup](../previews/calc-interaction.png)

The demo selects `Launch.B2:B3`. B4 contains the real spreadsheet formula `=B2*B3`. Change a number to see a local revenue projection. Confirm to write the reviewed rectangle to the open sheet and let Calc recalculate. **Save in Calc** if you want to keep changes. Save before exiting Folio, which closes the nested display.

Pass `--live` after `./plugins/folio-calc` to watch the explicitly inspected range. Calc uses manual **Refresh** by default. With live updates enabled, an edit that keeps the selection in place refreshes the values and clears pending drafts, reviews and undo. A confirmed Folio write keeps its own undo. Try clicking another cell in Calc. The panel closes and **Ask Folio → App controls** is required to inspect the new selection. Returning to the original cells does not restore the grant. If inspection fails, Folio removes the old controls and keeps the connection open for another attempt.

Calc can report a selection change even when reselecting the same cells. Folio treats every such signal, including a sheet switch, as a reason to inspect again. Changes to formatting, protection, sheet names or formulas outside the range may produce no range event. Use **Refresh** after those changes. The bridge rechecks the target and permissions before every write.

With your own file, choose a single rectangle of up to eight unprotected, unmerged whole-number inputs in number or currency format. Then open **App controls**. Unsupported selections are read-only or return a selection error. The launcher disables macro execution and external updates when opening a file. Use documents you trust. It never requests a save. The bridge checks the document, controller, selection, input formats and values again before one range write. Controller locking suppresses redraws and does not guarantee isolation from concurrent writers.

## Linux accessibility

The [AT-SPI adapter](../plugins/folio_atspi.py) targets the exact launched PID. Programs that fork into a separate GUI process, share an existing instance or expose several visible windows need a dedicated integration. It checks a bounded tree for enabled, visible, named integer sliders and spin buttons. Missing or ambiguous targets fail closed. Only one value can change per review. There is no reading of text fields, password values, clipboard or pixels, and no synthetic input. Applications can have side effects when a value changes. Restoring a value cannot undo those effects.

Choose [folio-atspi-live](../plugins/folio-atspi-live) for each launch where you want live updates. Inspection registers value, state and window events for the specific accessible application. If the bridge cannot register all of them for that app, the adapter removes partial registrations and offers manual controls. It never requests a desktop-wide subscription.

Only the inspected controls can trigger a value refresh. The adapter ignores event payloads and rechecks control identity and permissions. A reported loss of sensitivity or visibility, or a second window opening, invalidates the inspection even if the app immediately returns to its original state. Open **App controls** again. Toolkits can omit or delay events. Use **Refresh** to discover new controls or changes the panel missed. An app that echoes a write late can reset undo. Folio still checks the current state before writing.

## Implement a plugin

Use [Print Studio](../examples/print-studio) as the smallest working example. It has no Folio dependency when launched normally. The [Python helper](../plugins/folio_plugin.py) manages revisions, review tokens, range checks and readback. For settings edits implement three methods. For actions add the [two named action handlers](#named-actions).

1. `read(pid)` returns a `Reading`. Include stable private identity such as the document, selection and object references. Return fresh data each time. Keep identifiers short and independent of private content.
2. `preview(reading, values)` validates the complete proposal without making changes and returns a short user-facing note. Raise `Rejected` for an unsupported change.
3. `commit(reading, values)` checks the target again as close as possible to the write. Apply only the reviewed changes. Arrange atomicity at the app boundary. The helper reads again to verify the result.

Use `serve_glib(GLib, Session(provider))` on a GTK main loop or `serve(provider)` for a blocking adapter. For another language use the [Rust wire types](../crates/interaction/src/lib.rs) or implement the JSON contract below. No compositor changes are needed.

### Channel and trust

* `N=app` gives that process one full-duplex Unix stream. Read the descriptor number from `FOLIO_INTERACTION_FD`. Mark it close-on-exec and keep it separate from `WAYLAND_SOCKET`. Close it on shutdown. Continue running normally if the channel closes.
* `N=./path` launches the specified executable separately. Read requests on stdin and send replies on stdout. Reserve stderr for diagnostics. Folio never invokes a command shell. The process receives the selected launch PID on inspection.
* The executable runs with **your user permissions**. A plugin has to be trusted. The channel scopes Folio's requests and does not sandbox the code or restrict the accessibility bus. A dishonest plugin could ignore the protocol. Use explicit trusted paths. The model cannot launch plugins.

### Wire version 1

Use one UTF-8 JSON object per line, up to 32 KiB including the newline. Flush after each reply. There is one outstanding request per connection. Echo `version` and the nonzero unsigned request `id`. ID zero is reserved for a [live change notice](#live-updates). Unknown fields, invalid replies, an unexpected message or an eight-second timeout close the channel. Keep errors recoverable with `{"op":"error","message":"Choose a range and refresh."}` as the reply body.

This example uses the original integer controls. Each adjacent pair below is one host request followed by the provider's reply. Identifiers are abbreviated for readability.

```jsonl
{"version":1,"id":1,"body":{"op":"inspect","pid":4250}}
{"version":1,"id":1,"body":{"op":"snapshot","revision":"r1","title":"Booklet","context":"A5","controls":[{"name":"copies","label":"Copies","min":1,"max":100,"step":1,"value":12}],"facts":["8 sheets per copy"],"metrics":[{"label":"Sheets needed","expression":"copies * 8"}],"reversible":true}}
{"version":1,"id":2,"body":{"op":"prepare","revision":"r1","values":{"copies":13}}}
{"version":1,"id":2,"body":{"op":"prepared","revision":"r1","token":"t1","note":"104 sheets. No print job will be sent."}}
{"version":1,"id":3,"body":{"op":"apply","revision":"r1","token":"t1"}}
{"version":1,"id":3,"body":{"op":"snapshot","revision":"r2","title":"Booklet","context":"A5","controls":[{"name":"copies","label":"Copies","min":1,"max":100,"step":1,"value":13}],"facts":["8 sheets per copy"],"metrics":[{"label":"Sheets needed","expression":"copies * 8"}],"reversible":true}}
```

* A snapshot needs `title` (48 characters), `context` (128) and an opaque `revision` (128). Text is nonempty, with no control or bidirectional override characters. A read-only snapshot may omit controls.
* Supply up to eight controls. Unique names match `[a-z][a-z0-9_]{0,23}` and exclude `query`, `title` and `prefix`. Labels are at most 40 characters. Use integers from −1,000,000 to 1,000,000. Require `min < max` and positive `step`. Both current and maximum values must be reachable from `min` in whole steps.
* Optional `facts` holds up to eight strings of 120 characters. Optional `metrics` holds up to four labelled calculations with 96-character ASCII expressions in the [local arithmetic language](HTML.md). Metric labels have the same limit as control labels. Folio evaluates them only for the default panel. No provider markup runs.
* Recheck identity, revision, current values and restrictions during both preparation and application. `prepare` contains every writable input, including unchanged values. Issue a fresh opaque token of up to 128 characters, bound to those exact values and revision, with a note of up to 240 characters. Error messages have the same limit. Consume the token once and invalidate it on any intervening request. Cancellation in Folio drops the review and sends no apply request.
* After a successful write, return a fresh revision, the same target and control definitions, and the actual resulting values. Folio compares the result with the proposal. It never retries an uncertain write automatically. When `reversible` is true on both snapshots, undo uses a new prepare, confirmation and apply with the previous values.

### Live updates

A provider can opt in by setting `live: true` on the snapshot it returns to **App controls**. The default is off. Each live snapshot grants one change notice for its exact revision. Only the issuing window and channel can use it. A notice contains no values, row IDs, HTML, commands or new permissions.

In GTK, connect the callback returned by `serve_glib` to native signals for every change that affects the snapshot. Include changes to row membership and selection. Keep these signals on the GTK main thread.

```python
changed = serve_glib(GLib, Session(provider, live=True))
copies.connect("value-changed", changed)
for checkbox in checks.values():
    checkbox.connect("toggled", changed)
```

For a GLib sidecar, pass a live session and a main loop to `serve_glib_sidecar(GLib, session, loop)`. Connect the returned callback to the scoped listener and run the loop. The SDK checks the provider’s optional `subscribed` property before advertising live snapshots. A provider can implement `refresh(pid)` to reread just the existing grant. Keep full target checks in `read(pid)` for review and application.

For a blocking adapter with native callbacks, use `serve(provider, live=True)`. The [Calc launcher](../plugins/folio-calc) implements `inspect_live(pid)` to bind a fresh watch on explicit inspection. Expose `provider.changes` as `None` before inspection and a selectable object with `fileno()` and `drain()` afterward. Native callbacks wake the serving thread, which drains changes before queued requests. Keep `read(pid)` scoped to that inspection. Release the old watch on reinspection and disconnect.

For a provider in another language, the exchange after inspection looks like this. The host requests updated data only while it still has the matching panel.

```jsonl
{"version":1,"id":1,"body":{"op":"snapshot","revision":"r1","live":true,"title":"Booklet","context":"A5","properties":[{"type":"boolean","name":"cover","label":"Cover","value":true}]}}
{"version":1,"id":0,"body":{"op":"changed","revision":"r1"}}
{"version":1,"id":2,"body":{"op":"refresh","revision":"r1"}}
{"version":1,"id":2,"body":{"op":"snapshot","revision":"r2","live":true,"title":"Booklet","context":"A5","properties":[{"type":"boolean","name":"cover","label":"Cover","value":false}]}}
```

1. Immediately revoke any prepared token when the native state changes, even if it changes back. Send one `changed` notice. Coalesce further changes until the next snapshot. A notice can arrive during a request. The provider still owes the matching reply.
2. Reject writes based on the invalidated revision. On `refresh`, verify the revision, private target identity and current permissions, then read the latest state. Return a fresh revision with the same schema or an error. A change of target or grants requires explicit inspection. Successful writes include their own readback, so suppress signals caused by that write.
3. Folio cancels stale reviews and resets drafts and undo while retaining the validated layout and keyboard focus. A confirmed write still awaits its receipt and is never retried automatically. A changed selection or updated row membership is allowed within the same collection definitions.
4. Dismissing a panel stops further refreshes. One last revision-only notice may arrive and is ignored. A late refresh cannot reopen a panel. A disconnect, malformed frame, duplicate notice or wrong revision revokes the channel. The app keeps running. Reopen it to reconnect.

If the selection changes while you hold a panel button down, releasing it cannot apply that press to the refreshed selection. Check the new selection and press again. The same rule protects a replacement review that appears under the pointer.

After a successful live refresh, the panel lists the keys of edits whose values were lost, including any reset local calculator inputs. A draft that matches the incoming value needs no warning. The panel also reports expired undo. The notice contains no values, labels or row IDs. Dismissing it leaves the subscription and any newer edits intact.

Live updates require a host that understands this extension. Providers using the original request/reply protocol can omit `live` and continue using explicit inspection.

## Typed interaction API

The [example snapshot](../examples/interaction.json) is the data inside a `snapshot` reply, excluding the `op` tag. A provider grants a **schema** for one window and one revision. A property exposes one value, a collection supplies rows, and an action names a specific operation on zero or more declared inputs. [Rust types and validation](../crates/interaction/src/schema.rs) define the contract.

### Properties

```json
{"type":"choice","name":"paper","label":"Paper","value":"A5","options":[{"id":"A5","label":"A5"},{"id":"A4","label":"A4"}]}
```

| Type | JSON value | Constraints |
| --- | --- | --- |
| `integer` | integer | `min`, `max` and positive `step`. Both bounds within ±1,000,000. Maximum and current value must be reachable from the minimum. |
| `boolean` | `true` or `false` | Numeric 0 and 1 are rejected. |
| `text` | string | Single line, `max_length` from 1 to 160 characters. Empty text is allowed. Whitespace-only, control and bidirectional override characters are rejected. |
| `choice` | string ID | One of 1–8 `options` with unique IDs and labels. |

Every property may set `readonly: true`. Folio displays its value and excludes it from edits and action inputs. The app and plugin must still enforce their own permissions.

### Collections and selections

```json
{"name":"sections","label":"Sections","items":[{"id":"cover","label":"Cover"},{"id":"pages","label":"Pages"}],"selection":{"mode":"multiple","selected":["pages"]}}
```

Each collection contains up to 32 ordered items. Give each row a stable opaque `id` (up to 64 characters), `label` (60) and optional `detail` (100). IDs and labels must each be unique within a collection. Omit `selection` for a read-only list. `single` requires exactly one selected ID. `multiple` allows zero or more. Selections are arrays of distinct IDs in collection order. Unknown IDs and reordering are rejected. Row positions never travel back to the plugin.

A normal `prepare` carries a complete `values` object with **all writable properties and selectable collections**. Folio fills omitted fields with their snapshot values. A change to the app, selection or collection membership during review invalidates the review. A successful settings write must return the reviewed values, the original selectable rows, the same schema and a fresh revision. Read-only results may update.

### Named actions

```json
{"name":"proof","label":"Create proof","inputs":["copies","job","paper","duplex","sections"]}
```

An action takes exactly the referenced writable properties and selections. The provider can declare an empty input list. The action is independent of the settings write. For example, a draft for 13 copies can create a proof while Print Studio's Copies slider remains at 12.

1. The user clicks the trusted action button. Folio sends `prepare_action`. The provider validates identity, revision, action, arguments and current state. Its `preview_action(reading, action, arguments)` returns an effect summary without changing the app.
2. The provider sends `prepared` with a fresh single-use token scoped to that operation, revision and argument set. Folio shows the action label, every argument using its display label, and the summary. Closing this dialog sends no command.
3. **Run in app** sends `apply_action` with the same action, revision and token. The provider must reject stale, reused or mismatched tokens. `commit_action(reading, action, arguments)` receives the previously reviewed arguments.
4. Return `executed` with the action name, matching token and a nested snapshot with a fresh revision. That nested object has the [snapshot shape](../examples/interaction.json) without an `op`. Membership may change after an action. The target and schema must stay stable. Folio replaces the draft with the new snapshot. Refresh to discover a different schema.

The first three messages of a proof request look like this.

```jsonl
{"version":1,"id":4,"body":{"op":"prepare_action","revision":"r1","action":"proof","arguments":{"copies":13,"job":"Field notes","paper":"A5","duplex":true,"sections":["cover","pages"]}}}
{"version":1,"id":4,"body":{"op":"prepared","revision":"r1","token":"t2","note":"104 sheets. Creates a local proof."}}
{"version":1,"id":5,"body":{"op":"apply_action","revision":"r1","action":"proof","token":"t2"}}
```

A receipt confirms what the trusted provider reports. Folio cannot independently verify arbitrary side effects. Named actions have no automatic undo or retry. Offer an explicit compensating action when needed. A lost connection during a write requires checking the app.

### Compatibility and limits

Wire version 1 keeps the original integer-only `controls` array as an alias for `properties`. Existing providers can keep sending that shape, and receive the original `inspect`, `prepare` and `apply` requests. Use one array or the other. A provider opts into the new action operations by advertising `actions`. There is no automatic upgrade of an old host.

Names are unique across all grants and match `[a-z][a-z0-9_]{0,23}`, excluding `query`, `title` and `prefix`. Display labels are unique and at most 40 characters. Each snapshot allows up to eight properties, four collections, four actions and four metrics, with at most 16 total. The 32 KiB limit applies to the complete envelope. Page or filter larger datasets inside the app.

### Generated panels

A model can arrange the granted elements in a fragment like [proof.html](../examples/proof.html).

```html
<aside aria-label="Booklet proof">
  <input data-bind="job">
  <input data-bind="paper">
  <input data-bind="duplex">
  <input data-bind="copies">
  <ol data-bind="sections"></ol>
  <button data-invoke="proof"></button>
  <ol data-bind="proofs"></ol>
</aside>
```

With `--model` enabled, inspect Print Studio first. Ask for a panel that puts project and paper first, with the proof action after its inputs. Only keys, widget kinds, argument names, the previous panel definition and the user request go into the model prompt. Folio keeps actual values, options, row IDs, contents, provider labels, facts, review notes and tokens local. Information you put in your own prompt is part of the request.

Each grant may be referenced once. Declare every required input before the corresponding action button. The host supplies the widgets, button caption and argument values. Additional attributes, literal items, button contents, hidden arguments and arbitrary commands are rejected. Calculations can reference earlier writable integer inputs. Accepting a model panel never runs an action. An omitted field loses its draft.

**Review suggestion** shows app fields, lists and actions by binding key. For example, the Print Studio preview shows `sections` without listing selected pages and `proof` without a working button. **View HTML** displays the proposed source. Switching views preserves drafts and rechecks the inspection.

Try changing **Copies** and the selected sections in the popup, then ask for a panel containing only the sections. Folio shows **Discard edits to copies** and **Keep edits to sections**. The summary uses public keys and omits values and row IDs. Cancelling keeps both drafts. Applying keeps the section selection in Folio and leaves the app unchanged. Adding Copies back later starts from the inspected value.

To keep both edits, choose **Refine** before applying the sections-only suggestion. Enter “Add Copies after the sections” and choose **Update preview**. If the new layout contains both bindings, check that the review lists both edits under **Keep edits to**. Applying the layout still leaves Print Studio unchanged. Use the separate app review to send settings.

The notice above the preview explains whether applying the edit keeps access to the inspected controls. A panel with only local fields releases access, as does a dismissal. Cancelling the review leaves the current panel and access unchanged. Open **App controls** to inspect again after releasing access. See the [attendance example](HTML.md#mixing-app-and-local-numbers) for a panel with both kinds of input.

To inspect the model's starting view offline, run `cargo run --locked -p folio-eval -- capabilities print-studio` or substitute `calc`. The [native evaluation suite](Evaluation.md#native-apps) checks edited panels, refused actions and loss of access with synthetic snapshots.

### When an app changes during generation

Folio checks the inspected window and snapshot before generation, when the reply arrives and when you choose **Apply**. A live change retires pending suggestions and reviews for that window. A delayed reply cannot dismiss or replace a newer panel. Once a refresh finishes, ask again to use the latest selection. If the target changed, the connection failed or the app returned a replacement snapshot that Folio could not verify, the old controls disappear. Inspect the app again after checking its state. Reopen the app first if the plugin disconnected.

In Print Studio, change **Copies** and choose **Ask Folio → Print estimate**. The review lists `copies` as a discarded edit and explains that the preset will give up access to the inspected controls. **Keep panel** preserves the draft and subscription. **Replace panel** opens the local calculator with its own default of four copies. It sends no settings to Print Studio.

The panel’s close button and Escape in a focused popup check for the same losses. Escape again cancels the review. Closing a clean panel is immediate. A selection change invalidates an open review, even if its notification is still queued. When the window goes away or the provider disconnects, Folio withdraws its controls immediately.

To try closing the source window, change **Copies** in the Print Studio panel and press the window’s close button. You can also choose the window’s **×** in the compact dock’s **Windows** menu. **Keep window** or Escape returns to your draft. **Ask to close** sends a Wayland request without applying settings. If the app stays open, the edits and undo remain available while the inspection is valid. A new selection or a lost grant invalidates an outstanding close review.

To try closing **Folio itself**, leave a Print Studio edit pending and minimize the app. Close the outer Folio window. The review names the affected windows and field keys without draft values. Press Escape and restore Print Studio to keep editing. A live change to a background inspection also invalidates this review. Choose **Quit Folio** to ask native windows to close in order. Folio checks any remaining inspections again before each request.

If an app opens a save dialog, respond directly in that app. For multi-document apps, set the Wayland `xdg_toplevel` parent on dialogs and nested prompts. For example, in GTK set the Save dialog’s `transient_for` to its document window and the folder chooser’s `transient_for` to Save. Folio follows that chain even if another document opens a tool window later. Without parent information, Folio can only use the connection and arrival order when choosing new prompts.

A native window can take time to draw or withdraw its buffer without closing. Folio keeps the window in the dock and switcher. When you close or minimize another window, Folio prefers one that can already take input. If you select a waiting window yourself, you can still use Tab in the dock or a Folio popup. Switching away before the frame arrives keeps your new selection.

If the app withdraws its window while you hold a key or drag, Folio ends that input even if the app immediately redraws the window. Release and press again to start a new gesture. During a drag inside a native app, a second finger cannot move or release the first finger’s pointer.

During ordinary editing, closing the active folder chooser returns the keyboard to Save. If Save was minimized or closed at the same time, focus returns to the document. Switching to a different window first keeps the keyboard there. Explicitly clearing the parent before closing a dialog leaves focus to the usual recent-window order.

If your toolkit supports `xdg_wm_dialog_v1`, set the prompt’s `xdg_toplevel` parent, call `get_xdg_dialog` on the prompt and use `set_modal` while it blocks the document. For example, a modal Save prompt takes priority over a newer tool palette attached to the same document. Use `unset_modal` or destroy the dialog object when the prompt stops blocking. During quit, Folio updates the displayed prompt and keyboard target together even without a repaint. Your app must still filter input to the blocked parent. A hint grants no additional close or inspection permissions.

After **Cancel quit**, an app may keep its Save prompt open. Choosing its document in the dock or the phone’s **Windows** menu brings the blocking prompt forward. If you switch to Files and then minimize or close it, focus also returns to Save when the document is next in line. Alt+Tab and Ctrl+Backquote list that prompt once for the pair. Minimize the prompt to set it aside, then choose the document to return to it. Selecting the minimized prompt restores it. A separate document or a tool palette remains independently selectable. Close and minimize still apply to the row you choose.

If Save opens **Replace file?** as it closes, set the replacement’s parent to the same document. A ready replacement takes the keyboard directly. If it still needs to paint, the document receives focus in the meantime. A prompt for another document cannot take over this way, even when both documents share one Wayland connection.

If you decline its close request, choose **Cancel quit** in the dock or press Escape to return to Folio. The app keeps its draft while its window and grant remain live. Quitting again requires a new review. Windows already closed will stay closed.

Cancelling Ask, choosing a preset, closing the target or losing the current inspection retires the request. Folio drops queued work and closes the active connection to Ollama. You can ask again immediately. A reply already in the desktop queue must still match the request and inspection before review. The local server may continue computing after the connection closes.

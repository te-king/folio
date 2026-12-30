# Native interaction plugins

Folio can ask a native application for a small set of controls over its current content. The application decides which inputs to offer, what a change means and whether it is safe to apply. Folio builds the popup, evaluates the preview locally and owns the final confirmation. The feature works offline without a model.

## Try the same app two ways

On Debian or Ubuntu, install `python3-gi gir1.2-gtk-3.0` for [Print Studio](../examples/print-studio). The accessibility adapter also needs `gir1.2-atspi-2.0 at-spi2-core` and an active accessibility bus. The Python examples use the system Python 3.10 or newer. Run these from the Linux package directory, or substitute `target/release/folio` after `cargo build --release --locked --workspace`.

```sh
./folio --plugin 1=app --inspect 1 --embed ./examples/print-studio
./folio --plugin 1=./plugins/folio-atspi --inspect 1 --embed ./examples/print-studio
```

| App-provided API | AT-SPI adapter |
| --- | --- |
| ![Booklet estimate with an app-specific paper calculation](../previews/print-interaction.png) | ![The same Copies slider through AT-SPI](../previews/atspi-interaction.png) |
| The app supplies `copies` and the eight-sheets-per-copy calculation. | The adapter discovers a labelled slider and exposes it as `value1`. |

Increase Copies. The native slider stays at 12 until you select **Review changes** and then **Apply in app**. Try **Review undo** to put it back. This example never prints anything.

All Folio options precede the first `--embed`. Each `--plugin N=...` is a separate grant to the first toplevel of the Nth launch, counting from 1. Pair different programs with different providers in one session.

```sh
./folio --plugin 1=app --plugin 2=./plugins/folio-atspi \
  --embed ./plugins/folio-calc --embed ./examples/print-studio
```

Activate a window and open **Ask Folio → App controls**. The optional `--inspect N` opens that popup on startup. **Refresh** takes a fresh snapshot and resets the draft, layout of the controls and single-step undo. Closing the parent drops its grant and any detached tool. Secondary windows have no grant. There is no automatic discovery, registration by title, implicit fallback or persistent authorization.

## Real LibreOffice Calc

Install `libreoffice-calc libreoffice-gtk3 python3-uno`. The [launcher](../plugins/folio-calc) creates a separate LibreOffice profile and a randomly named local UNO pipe. Run the demo first.

```sh
./folio --plugin 1=app --inspect 1 --embed ./plugins/folio-calc
./folio --plugin 1=app --embed ./plugins/folio-calc ./budget.ods
```

![Live Calc and the projected revenue popup](../previews/calc-interaction.png)

The demo selects `Launch.B2:B3`. B4 contains the real spreadsheet formula `=B2*B3`. Change a number to see a local revenue projection. Confirm to write the reviewed rectangle to the open sheet and let Calc recalculate. **Save in Calc** if you want to keep changes. Save before exiting Folio, which closes the nested display.

With your own file, choose a single rectangle of up to eight unprotected, unmerged whole-number inputs in number or currency format. Then open **App controls**. Unsupported selections are read-only or return a selection error. The launcher disables macro execution and external updates when opening a file. Use documents you trust. It never requests a save. The bridge checks the document, controller, selection, input formats and values again before one range write. Controller locking suppresses redraws and does not guarantee isolation from concurrent writers.

The [AT-SPI adapter](../plugins/folio-atspi) targets the exact launched PID. Programs that fork into a separate GUI process, share an existing instance or expose several visible windows need a dedicated integration. It checks a bounded tree for enabled, visible, named integer sliders and spin buttons. Missing or ambiguous targets fail closed. Only one value can change per review. There is no reading of text fields, password values, clipboard or pixels, and no synthetic input. Applications can have side effects when a value changes. Restoring a value cannot undo those effects.

## Implement a plugin

Use [Print Studio](../examples/print-studio) as the smallest working example. It has no Folio dependency when launched normally. The [Python helper](../plugins/folio_plugin.py) manages revisions, review tokens, range checks and readback. Implement three methods.

1. `read(pid)` returns a `Reading`. Include stable private identity such as the document, selection and object references. Return fresh data each time. Keep identifiers short and independent of private content.
2. `preview(reading, values)` validates the complete proposal without making changes and returns a short user-facing note. Raise `Rejected` for an unsupported change.
3. `commit(reading, values)` checks the target again as close as possible to the write. Apply only the reviewed changes. Arrange atomicity at the app boundary. The helper reads again to verify the result.

Use `serve_glib(GLib, Session(provider))` on a GTK main loop or `serve(provider)` for a blocking adapter. For another language use the [Rust wire types](../crates/interaction/src/lib.rs) or implement the JSON contract below. No compositor changes are needed.

### Channel and trust

* `N=app` gives that process one full-duplex Unix stream. Read the descriptor number from `FOLIO_INTERACTION_FD`. Mark it close-on-exec and keep it separate from `WAYLAND_SOCKET`. Close it on shutdown. Continue running normally if the channel closes.
* `N=./path` launches the specified executable separately. Read requests on stdin and send replies on stdout. Reserve stderr for diagnostics. Folio never invokes a command shell. The process receives the selected launch PID on inspection.
* The executable runs with **your user permissions**. A plugin has to be trusted. The channel scopes Folio's requests and does not sandbox the code or restrict the accessibility bus. A dishonest plugin could ignore the protocol. Use explicit trusted paths. The model cannot launch plugins.

### Wire version 1

Use one UTF-8 JSON object per line, up to 32 KiB including the newline. Flush after each reply. There is one outstanding request per connection. Echo `version` and the unsigned request `id`. Unknown fields, invalid replies, an unexpected message or an eight-second timeout close the channel. Keep errors recoverable with `{"op":"error","message":"Choose a range and refresh."}` as the reply body.

Each adjacent pair below is one host request followed by the provider's reply. Identifiers are abbreviated for readability.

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
* Recheck identity, revision, current values and restrictions during both preparation and application. `prepare` contains every control, including unchanged values. Issue a fresh opaque token of up to 128 characters, bound to those exact values and revision, with a note of up to 240 characters. Error messages have the same limit. Consume the token once and invalidate it on any intervening request. Cancellation in Folio drops the review and sends no apply request.
* After a successful write, return a fresh revision, the same target and control definitions, and the actual resulting values. Folio compares the result with the proposal. It never retries an uncertain write automatically. When `reversible` is true on both snapshots, undo uses a new prepare, confirmation and apply with the previous values.

### Generated panels

With `--model` enabled, inspect a window first and then ask for a new layout, for example “Use the copies input to show how many pages I need at 32 pages per copy.” The model gets the validated binding names, the current panel definition and the user's request. The default definition contains names only. Provider values, labels, facts, metrics, review tokens and private identity are kept out of that definition. Content you type yourself is part of the request.

```html
<aside aria-label="Page estimate">
  <input data-bind="copies">
  <output data-calc="copies * 32">Pages</output>
</aside>
```

Folio validates this against the current window's grant. Accepting the layout changes only the popup. An app write still requires a separate host review showing the original and proposed values. Omitting all bindings removes the panel's app controls. Open **App controls** again to start over.

# HTML panels

A model sends a complete HTML fragment for the active app. The desktop owns the rest of the document. The same validator runs for `--panel`, Ask Folio and headless evaluation.

## Add, change and remove

Start with a Calendar panel.

```html
<aside aria-label="Focus time" data-highlight="gaps">
  <output data-count="gaps">Open blocks</output>
  <ol data-feed="gaps" data-limit="3"></ol>
</aside>
```

For a follow-up such as “Keep the highlights and hide the list”, return the replacement.

```html
<aside aria-label="Focus time" data-highlight="gaps">
  <output data-count="gaps">Open blocks</output>
</aside>
```

Return `<aside hidden></aside>` to dismiss the panel or `REFUSE` for an unsupported request. A refusal has no effect. Model proposals always need confirmation. A startup `--panel` opens directly. Switching built-in presets, dismissing a panel or closing its Files or Calendar window asks for confirmation when it would discard edits, reset a value, clear photo exclusions or remove app undo.

The panel close button leaves its owner open. The window close button also closes the panel in any placement. Choose **Keep window** to cancel. In the Files demo, undo for a photo rename belongs to the browser. You can dismiss the panel and reopen **Number photos** to undo a rename in the same listing. Closing that Files window also drops the undo option.

## Review a suggestion

For the first example, **Layout preview** shows the `gaps` highlight, the count labeled “Open blocks” and a list limited to three rows. The follow-up preview omits the list. Previewing either layout leaves the calendar and current panel untouched.

The preview shows the order of controls, declared defaults and formulas. It does not load live rows, fill in existing drafts or evaluate expressions. Use **View HTML** to check the exact fragment and **View layout** to return. **Page Up** and **Page Down** scroll long proposals. **Tab** moves between the dialog controls and **Enter** activates the focused button. Choose **Apply** to accept or **Esc** to cancel.

With local generation enabled, choose **Refine** on the first suggestion and enter “Keep the highlights and hide the list”. **Update preview** or **Enter** requests another complete fragment using the proposed HTML. **Back** returns to the previous suggestion. **Stop and go back** cancels a pending revision. A refusal or invalid reply leaves the suggestion available for another attempt. A successful update replaces that suggestion. **Esc** discards the whole review. A dismissal has no layout to refine.

### What happens to unsaved edits

The review lists affected field names in both views. A form keeps its draft when the same field returns. A compatible numeric value survives even if the fragment declares a different default. When a new range or step excludes an edited value, Folio shows **Reset to default**. Removing the field or dismissing the panel discards its draft. Replacing a photo naming plan clears its exclusions, even when the prefix survives.

For example, open the [ticket forecast](../examples/tickets.html) and increase attendance to 390. Ask for a step of 20 with the original default of 380. The review flags `guests` for reset because 390 is between steps. Cancelling keeps 390. Applying starts the new control at 380.

## Allowed HTML

The maximum size is 4,096 UTF-8 bytes. An aside needs a nonempty accessible name and one to sixteen children. A plain paragraph, count, list and form may each appear once. Labeled numbers, calculations and conditional paragraphs may repeat. Order is preserved. Text is plain and escaped when displayed. The host rejects unknown attributes, duplicate attributes, invalid nesting, additional roots, custom elements, styles, scripts and external resources. Only `input` is void.

| Element | Meaning |
| --- | --- |
| `<p>Short note</p>` | Plain description, up to 160 characters |
| `<output data-count="entries">Items</output>` | Full count for a collection and a short caption |
| `<ol data-feed="entries" data-limit="3"></ol>` | Up to 1–10 app-supplied rows with host-owned targets |
| `<form data-action="filter">…</form>` | Search both apps using a query field |
| `<form data-action="draft">…</form>` | Calendar only. Prepare an event for review |

Calendar exposes `gaps` for available two-hour blocks and `events` for matching events in the current view. Files exposes `entries`, `folders`, `images` and `largest` under the current filter. The optional `data-highlight` attribute on the aside accepts `gaps` for Calendar and `images` or `folders` for Files.

A form contains exactly one input followed by one button. A filter input has `name="query"` and a nonempty placeholder. A draft has `name="title"`, a placeholder and `required`. Button text is required. The only optional button attribute is `type="submit"`. The host owns each input value, identified by window and field name.

```html
<aside aria-label="Find a file">
  <form data-action="filter">
    <input name="query" placeholder="Name contains">
    <button>Search</button>
  </form>
  <ol data-feed="entries" data-limit="4"></ol>
</aside>
```

See [the example fragments](../examples) and [the validator](../crates/html/src/lib.rs).

## Local bindings

Declare numbers before using them. Folio renders a stepper for each labeled number. A name starts with a lowercase ASCII letter, followed by lowercase letters, digits or underscores, up to 24 characters. Field names are unique and cannot shadow feeds or form fields. The minimum and maximum are inclusive integers within ±1,000,000. The positive step must divide the range and the initial value must align. Compatible named values survive replacement of a panel within a window.

~~~html
<aside aria-label="Cost">
  <label>Seats<input type="number" name="seats" min="1" max="10" step="1" value="3"></label>
  <output data-calc="seats * 55">Total</output>
  <p data-if="seats > 6">Group rate available</p>
</aside>
~~~

Calculations accept integer literals, earlier numeric fields, granted collection counts, parentheses, unary minus, arithmetic with + - * / and comparisons with == != &lt; &gt; &lt;= &gt;=. Division truncates toward zero. Expressions use checked 64-bit arithmetic and at most 96 ASCII bytes with bounded nesting. Division by zero and overflow render a dash and suppress conditional text. A nonzero result displays the paragraph. A list limit can name a numeric field whose entire range fits 1–10. All updates run in the host without model calls.

[Ticket forecast](../examples/tickets.html) and [Image shortlist](../examples/collection.html) demonstrate calculations and collection bindings.

## Number photos

[The Files example](../examples/rename.html) uses a rename form with a prefix and a reference to a positive starting number. It previews the first ten filtered images in one folder. Toggle a photo to exclude it from numbering. Review checks names against the current listing. The only available apply operation changes display names in the current demo browser. Undo is available until the listing changes. The demo keeps the original paths as asset keys. A disk root offers a read-only plan and rejects apply even if invoked directly.

## Presentation

The host supplies the target and placement independently of the fragment.

| Launch | Target |
| --- | --- |
| A built-in with the default inline placement | The selected Calendar or Files window |
| An explicit built-in plus --panel-placement popup or window | Same grants, shown over the window or detached |
| --embed without --app and a popup or window panel | The first embedded client with local controls only |
| folio --panel FILE --panel-placement window without --app or --embed | A standalone local tool with workspace persistence disabled |

Choose a corner with --anchor top-left, top-right, bottom-left or bottom-right. Top right is the default. In a running session, invoke Ask Folio on the desired client. The local profile supports plain and conditional paragraphs, labeled numeric fields and calculated outputs. [Print estimate](../examples/print.html) works over an unmodified Wayland client. Its values are supplied directly in the panel.

## Inputs from native apps

After inspecting a [registered plugin](Interactions.md), a generated panel for that same window may reference its granted input names.

```html
<aside aria-label="Ticket estimate">
  <input data-bind="b2">
  <input data-bind="b3">
  <output data-calc="b2 * b3">Revenue</output>
</aside>
```

The host supplies the labels, bounds, steps and starting values. A binding takes no other attributes. Unknown names, duplicate inputs, local fields shadowing grants, forms and action attributes are rejected. Expressions can reference earlier fields. A local `--panel` file has no grants. The model only proposes the layout. Applying changes to the app uses a separate review.

### Mixing app and local numbers

The [attendance example](../examples/attendance.html) uses the [Calc snapshot](../examples/calc-interaction.json). Ask Folio to multiply attendance in B2 by a local number of shows. At the starting values, 380 people across two shows gives a total of 760. Increasing **Shows** to three changes the total to 1,140 without editing the spreadsheet.

The parser creates a `BoundNumber` for `data-bind="b2"` and a local `Number` for `name="shows"`. Both work in calculations. Only the bound input can propose an edit to the app. Approving a follow-up that keeps just **Shows** preserves its draft and ends access to Calc. To restore B2, inspect the app again.

### Typed bindings and actions

`<input data-bind="job">` can render a text, boolean, choice or integer property. The property schema decides which widget appears. `<ol data-bind="sections"></ol>` displays a collection and its optional selection. `<button data-invoke="proof"></button>` places the provider's reviewed action. Each referenced grant must belong to the current snapshot. Declare all the action's inputs earlier in the fragment. The host resolves opaque IDs, labels, values and constraints. Only writable integer inputs can feed arithmetic.

See the [typed interaction contract](Interactions.md#typed-interaction-api) and [complete proof panel](../examples/proof.html). Open **App controls** on Print Studio before asking for a bound panel. A standalone HTML file has no provider authorization.

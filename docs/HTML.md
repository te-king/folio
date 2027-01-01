# HTML panels

A model sends a complete HTML fragment for the active app. The desktop owns the rest of the document. The same validator runs for `--panel`, Ask Folio and headless evaluation.

## Try the examples

These work offline, from the repository.

```sh
folio --root examples/launch --panel examples/rename.html --panel-placement popup
folio --panel examples/tickets.html --panel-placement window --size 800x620
folio --panel examples/print.html --panel-placement popup --anchor bottom-right --embed weston-image examples/launch/Hills.jpg
```

| Preview photo names | Estimate print costs over a program |
| --- | --- |
| ![Files with a rename preview](../previews/rename-popup.png) | ![A picture viewer and a local calculator](../previews/print-popup.png) |

Drag the heading of a panel, move it to another corner, or open it as its own window. Press Escape to close it.

Edit `examples/images.html` and start Folio with it to see your own change.

## Add, change and remove

Start with a Files panel.

```html
<aside aria-label="Images" data-highlight="images">
  <output data-count="images">Images</output>
  <ol data-feed="images" data-limit="3"></ol>
</aside>
```

For a follow-up such as “Keep the highlights and hide the list”, return the replacement.

```html
<aside aria-label="Images" data-highlight="images">
  <output data-count="images">Images</output>
</aside>
```

Return `<aside hidden></aside>` to dismiss the panel or `REFUSE` for an unsupported request. A refusal has no effect. A proposed replacement or dismissal needs confirmation. The local built-in examples and `--panel` are applied directly.

## Allowed HTML

The maximum size is 4,096 UTF-8 bytes. An aside needs a nonempty accessible name and one to sixteen children. A plain paragraph, count, list and form may each appear once. Labeled numbers, calculations and conditional paragraphs may repeat. Order is preserved. Text is plain and escaped when displayed. The host rejects unknown attributes, duplicate attributes, invalid nesting, additional roots, custom elements, styles, scripts and external resources. Only `input` is void.

| Element | Meaning |
| --- | --- |
| `<p>Short note</p>` | Plain description, up to 160 characters |
| `<output data-count="entries">Items</output>` | Full count for a collection and a short caption |
| `<ol data-feed="entries" data-limit="3"></ol>` | Up to 1–10 app-supplied rows with host-owned targets |
| `<form data-action="filter">…</form>` | Files only. Filter the listing by name |

Files exposes `entries`, `folders`, `images` and `largest` under the current filter. The optional `data-highlight` attribute on the aside accepts `images` or `folders`.

A form contains exactly one input followed by one button. A filter input has `name="query"` and a nonempty placeholder. Button text is required. The only optional button attribute is `type="submit"`. The host owns each input value, identified by window and field name.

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

[The Files example](../examples/rename.html) uses a rename form with a prefix and a reference to a positive starting number. It previews the first ten filtered images in one folder. Toggle a photo to exclude it from numbering. Review checks names against the current listing. Files is read-only, so this is a preview with no apply step.

## Presentation

The host supplies the target and placement independently of the fragment.

| Launch | Target |
| --- | --- |
| Files with the default inline placement | The Files window |
| --files plus --panel-placement popup or window | Same grants, shown over the window or detached |
| --embed without --files and a popup or window panel | The first embedded client with local controls only |
| folio --panel FILE --panel-placement window without --files or --embed | A standalone local tool with workspace persistence disabled |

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

### Typed bindings and actions

`<input data-bind="job">` can render a text, boolean, choice or integer property. The property schema decides which widget appears. `<ol data-bind="sections"></ol>` displays a collection and its optional selection. `<button data-invoke="proof"></button>` places the provider's reviewed action. Each referenced grant must belong to the current snapshot. Declare all the action's inputs earlier in the fragment. The host resolves opaque IDs, labels, values and constraints. Only writable integer inputs can feed arithmetic.

See the [typed interaction contract](Interactions.md#typed-interaction-api) and [complete proof panel](../examples/proof.html). Open **App controls** on Print Studio before asking for a bound panel. A standalone HTML file has no provider authorization.

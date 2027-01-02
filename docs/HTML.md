# HTML panels

A model sends a complete HTML fragment for one window. The desktop owns the rest of the document. The same validator runs for `--panel`, Ask Folio and headless evaluation.

## Try it

These work offline, from the repository.

```sh
folio --root examples/launch --panel examples/panel.html --panel-placement popup
folio --panel examples/panel.html --panel-placement popup --anchor bottom-right --embed weston-image examples/launch/Hills.jpg
```

![A picture viewer with a panel over its corner](../previews/panel.png)

Move the panel to another corner, or open it as its own window. Press Escape to close it. Edit [the example](../examples/panel.html) and start Folio with it to see your own change.

## Add, change and remove

A follow-up request returns the whole replacement. Return `<aside hidden></aside>` to dismiss the panel or `REFUSE` for an unsupported request. A refusal has no effect. A replacement waits in the title bar until the user opens it. A dismissal that the user asked for takes effect at once, and a suggestion cannot dismiss a panel. A `--panel` file is applied directly.

## Allowed HTML

The maximum size is 4,096 UTF-8 bytes. An aside needs a nonempty accessible name in `aria-label` and one to sixteen children. Elements may repeat and keep their order. Text is plain and escaped when displayed. The host rejects unknown attributes, duplicate attributes, invalid nesting, additional roots, custom elements, styles, scripts and external resources. Only `input` is void.

| Element | Meaning |
| --- | --- |
| `<p>Short note</p>` | Plain text, up to 160 characters |
| `<label>Note<input type="text" name="note"></label>` | A field for the user's own words, with an optional starting `value` |
| `<label>Seats<input type="number" …></label>` | A whole number with a stepper |
| `<output data-calc="seats * 55">Total</output>` | A calculation and a short caption |
| `<p data-if="seats > 6">Group rate</p>` | Text that shows while the calculation is not zero |

A name starts with a lowercase ASCII letter, followed by lowercase letters, digits or underscores, up to 24 characters. Names are unique. What the user entered survives replacement of the panel when the new one has a field of the same name and the value still fits.

A number needs `min`, `max`, `step` and `value`. The minimum and maximum are inclusive integers within ±1,000,000. The positive step must divide the range and the initial value must align.

Calculations accept integer literals, numbers declared earlier, parentheses, unary minus, arithmetic with + - * / and comparisons with == != &lt; &gt; &lt;= &gt;=. They cannot read text fields. Division truncates toward zero. Expressions use checked 64-bit arithmetic and at most 96 ASCII bytes with bounded nesting. Division by zero and overflow render a dash and suppress conditional text. All updates run in the host without model calls.

The model may also see [what a watched window shows](Architecture.md#asking-a-model). A panel keeps the text it was written with when the window changes.

See [the validator](../crates/html/src/lib.rs).

## Presentation

The host supplies the target and placement independently of the fragment. Every panel belongs to a window and closes with it.

| Launch | Target |
| --- | --- |
| The default inline placement | The Files window |
| `--panel-placement popup` or `window` | Shown over the Files window or detached from it |
| `--embed` without `--files`, and a popup or window panel | The first embedded program |

Choose a corner with `--anchor` and `top-left`, `top-right`, `bottom-left` or `bottom-right`. Top right is the default. In a running session, select a window and open Ask Folio.

## Inputs from native apps

After inspecting a [registered plugin](Interactions.md), a generated panel for that same window may reference its granted input names.

```html
<aside aria-label="Ticket estimate">
  <input data-bind="b2">
  <input data-bind="b3">
  <output data-calc="b2 * b3">Revenue</output>
</aside>
```

The host supplies the labels, bounds, steps and starting values. A binding takes no other attributes. Unknown names, duplicate inputs, local fields shadowing grants and action attributes are rejected. Expressions can reference earlier fields. A local `--panel` file has no grants. The model only proposes the layout. Applying changes to the app uses a separate review.

### Typed bindings and actions

`<input data-bind="job">` can render a text, boolean, choice or integer property. The property schema decides which widget appears. `<ol data-bind="sections"></ol>` displays a collection and its optional selection. `<button data-invoke="proof"></button>` places the provider's reviewed action. Each referenced grant must belong to the current snapshot. Declare all the action's inputs earlier in the fragment. The host resolves opaque IDs, labels, values and constraints. Only writable integer inputs can feed arithmetic.

See the [typed interaction contract](Interactions.md#typed-interaction-api) and [complete proof panel](../examples/proof.html). Open **App controls** on Print Studio before asking for a bound panel. A `--panel` file has no provider authorization.

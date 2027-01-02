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
| `<output data-live="#12">Total</output>` | What an element of a watched window shows now, and a caption |

A name starts with a lowercase ASCII letter, followed by lowercase letters, digits or underscores, up to 24 characters. Names are unique. What the user entered survives replacement of the panel when the new one has a field of the same name and the value still fits.

A number needs `min`, `max`, `step` and `value`. The minimum and maximum are inclusive integers within ±1,000,000. The positive step must divide the range and the initial value must align.

Calculations accept numbers such as 12 or 2.5, number fields declared earlier, [elements of the window](#values-from-the-window), parentheses, unary minus, arithmetic with + - * / and comparisons with == != &lt; &gt; &lt;= &gt;=. They cannot read text fields. Results are exact to six decimals and show two, or up to four below one. Expressions use at most 96 ASCII bytes with bounded nesting. Division by zero and results beyond 10<sup>15</sup> render a dash and suppress conditional text. All updates run in the host without model calls.

See [the validator](../crates/html/src/lib.rs).

## Values from the window

When Folio watches a window, the model gets [a list of its elements](Architecture.md#watching-programs). Each starts with a number that it keeps.

```text
window "Order chairs"
  #12 text "34.50 each, free delivery from 500"
  #15 field "Number of chairs" = "12" (focused)
```

A panel refers to an element by that number. The host looks up the current value each time the window changes.

```html
<aside aria-label="Chairs">
  <output data-calc="#15 * #12">Price</output>
  <p data-if="#15 * #12 &lt; #12.2">Order more for free delivery</p>
</aside>
```

- `data-live` shows the value of a field or control, or the text of anything else, up to 200 characters.
- In a calculation, `#12` is the first number in that text and `#12.2` the second. A checkbox is 1 or 0. An element without that number renders a dash.
- Folio reads numbers as people write them, such as 1,200.50, 1.200,50 or −5. It skips dates, versions and codes such as A4. Where the text alone does not tell, as in 1,234, the language of the system decides.
- Only elements that the model was told about are accepted. A `--panel` file has none.

If the program replaces an element, Folio follows the new one only if a single element has the same kind and label. While an element is out of view or gone, its last value stays and the panel says so. When Folio stops watching, the values disappear.

## Actions in the window

A panel can offer to press something, or to fill something in.

```html
<aside aria-label="Reply">
  <label>Reply<input type="text" name="reply" value="Yes, see you at 12!"></label>
  <button data-fill="#35" data-with="reply">Put in the message</button>
  <button data-press="#36">Send</button>
</aside>
```

- `data-press` is for a button, link, checkbox, radio button, toggle or tab.
- `data-fill` replaces the text of a field, or sets a slider or number. `data-with` names an earlier text field of the panel or holds a calculation. It is never a text, so the user can see and change what the model wrote.
- Each button does one thing, and nothing happens until the user confirms it. The review names the element as the program does, and shows its old and new value. The caption from the model is not part of it.
- Folio acts only if the element is still as it was in the review. Afterwards it checks that the new value has arrived.
- Elements without a name, passwords, and texts that Folio can only see part of cannot be used. Nor can what the program lets nobody else change, which the list marks as `read-only`. The button is grey while the element is out of view or disabled.

Programs differ in what they allow. Buttons, checkboxes, fields and numbers all worked in GTK 3 and Qt 6. GTK 4 lets nobody else switch a checkbox, and Folio does not read the single-line fields of its versions before 4.18. Chromium lets nobody else fill in a text field on a page.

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

`<input data-bind="job">` can render a text, boolean, choice or integer property. The property schema decides which widget appears. `<ol data-bind="sections"></ol>` displays a collection and its optional selection. `<button data-invoke="proof"></button>` places the provider's reviewed action. Each referenced grant must belong to the current snapshot. Declare all the action's inputs earlier in the fragment. The host resolves opaque IDs, labels, values and constraints. Of these, only writable integer inputs can feed arithmetic.

See the [typed interaction contract](Interactions.md#typed-interaction-api) and [complete proof panel](../examples/proof.html). Open **App controls** on Print Studio before asking for a bound panel. A `--panel` file has no provider authorization.

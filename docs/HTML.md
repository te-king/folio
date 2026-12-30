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

Return `<aside hidden></aside>` to dismiss the panel or `REFUSE` for an unsupported request. A refusal has no effect. A proposed replacement or dismissal needs confirmation. The local built-in examples and `--panel` are applied directly.

## Allowed HTML

The maximum size is 4,096 UTF-8 bytes. An aside needs a nonempty accessible name and one to four children. Each child type may appear once. Order is preserved. Text is plain and escaped when displayed. The host rejects unknown attributes, duplicate attributes, invalid nesting, additional roots, custom elements, styles, scripts and external resources. Only `input` is void.

| Element | Meaning |
| --- | --- |
| `<p>Short note</p>` | Plain description, up to 160 characters |
| `<output data-count="entries">Items</output>` | Full count for a collection and a short caption |
| `<ol data-feed="entries" data-limit="3"></ol>` | Up to 1–10 app-supplied rows with host-owned targets |
| `<form data-action="filter">…</form>` | Search both apps using a query field |
| `<form data-action="draft">…</form>` | Calendar only. Prepare an event for review |

Calendar exposes `gaps` for available two-hour blocks and `events` for matching events in the current view. Files exposes `entries`, `folders`, `images` and `largest` under the current filter. The optional `data-highlight` attribute on the aside accepts `gaps` for Calendar and `images` or `folders` for Files.

A form contains exactly one input followed by one button. A filter input has `name="query"` and a nonempty placeholder. A draft has `name="title"`, a placeholder and `required`. Button text is required. The only optional button attribute is `type="submit"`. The host owns each input value, identified by app and field name.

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

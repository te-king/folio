# Writing Folio Interface Sheets

FIS describes a live interface in layers. Calendar and Files supply data, navigation and a small set of typed actions. The host controls layout, theme and input. A sheet can add a search panel, suggest relative widths, change one field label or hide a result count without rebuilding the app.

## Try a live edit

Run this from a source checkout after a release build. In the Linux archive, use `./folio-files` for the executable.

```sh
./target/release/folio-files --patch examples/search.fis --stdin
```

Click **Contains**, type **jpg** and leave it unsubmitted. Paste the following layer into the terminal.

```css
@layer concise {
  #lookup.term { label: "Find"; }
  #lookup.go { label: "Apply"; }
  @remove #total;
  #results { limit: 2; }
}
```

The label changes and the count disappears. The draft survives. Press **Enter** in the field to filter the folder. The list shows at most two results. Enter `@drop concise;` to restore the full form. Enter `@drop find;` to close the panel. The applied filter stays active. Repeat with `folio-calendar` and the word **Design** to search the displayed period.

| [Original search](../examples/search.fis) | [Compact layer](../examples/compact-search.fis) |
| --- | --- |
| ![Search in Files](../previews/files-search.png) | ![Search with a shorter list and no count](../previews/files-search-compact.png) |

## Define and instantiate a component

Here is the complete portable search sheet.

```css
@layer find {
  @component SearchBox(heading, hint) {
    form {
      submit: filter;
      input#term { name: query; label: %heading; placeholder: %hint; }
      row#actions {
        button#clear { label: "Clear filter"; action: clearFilter; }
        button#go { label: "Search"; action: submit; primary: true; }
      }
    }
  }
  @create panel#find in #workspace {
    title: "Search";
    SearchBox#lookup { heading: "Contains"; hint: "Type a few letters"; }
    metric#total { label: "Matches"; singular: "Match"; value: count($items); }
    list#results { items: $items; limit: 4; }
  }
}
```

- A definition lives inside a layer. Declare it before use. Later layers can use it while its layer remains active. Definitions cannot shadow other definitions or call themselves.
- Component names start with an uppercase letter. A definition has one root without an ID. Each instance supplies its root ID and exactly the declared arguments. Write `Name()` for a definition with no arguments.
- A parameter such as `%heading` stands for a whole value. Use it for a label, a number, a binding, a count or another supported value. FIS substitutes parsed values without interpreting their contents as more FIS.
- The instance above creates `#lookup`, `#lookup.term`, `#lookup.actions`, `#lookup.clear` and `#lookup.go`. Local IDs share the instance scope through ordinary rows and columns. A nested component instance adds another scope. A second instance such as `SearchBox#other` has its own `#other.term` and edits.
- Ordinary inline elements outside definitions use global IDs. Declare each ID once. Dots in a selector address a component's descendants. Both nested declarations and `@create kind#id in #parent` add children in source order.

## Compose the panel

The workspace accepts one dismissible `panel` with a quoted `title`. Children stack vertically. On a narrow screen the panel moves below the main view. Rows place children in order. When a child no longer fits, it starts a new line. Columns and forms stack their children vertically.

| Element | Required properties | Optional properties |
| --- | --- | --- |
| `column`, `row` | None | `gap` from 0 to 24, default 10 |
| `text` | `value` as quoted text | `heading` |
| `metric` | `label`, `value` as a count | `singular` for a count of one |
| `list` | `items` as a feed, `limit` from 1 to 10 | None |
| `form` | `submit` as an action name | `gap` |
| `input` | `name`, `label` | `placeholder`, `required` |
| `choice` | `name`, `label`, `options` as two to four distinct names | None |
| `toggle` | `name`, `label` | `checked` |
| `button` | `label`, `action` | `primary` |

Use bare `true` or `false` for flags. Flags default to false. Choices start at the first option. Text, titles, labels and hints accept up to 48 characters. Double-quoted strings support `\"` and `\\`. Other values include unsigned integers, identifiers, lists such as `[grid, list]`, feeds such as `$items` and counts such as `count($items)`.

## Size a row

A direct child of a panel row can set two optional integers. Both apply to the child as a whole, including a nested group or form.

| Property | Range | Effect |
| --- | --- | --- |
| `basis` | 80–640 | Preferred width in logical pixels. If omitted, Folio chooses a width from the widget type and its contents. |
| `grow` | 1–12 | Share of free space on that line. Defaults to 1. |

The [responsive search sheet](../examples/responsive.fis) gives the form a basis of 200 and the results a basis of 158. With a 14-pixel gap they fit together at 372 pixels of available **panel content** width. At 522 pixels there are 150 extra pixels. The form grows by 100 and the results grow by 50 because their weights are 2 and 1. Below 372 pixels each fills its own line. An oversized item shrinks to fit. Folio reserves room for choice labels and switches before breaking lines.

Try a layout change while editing the query in either app.

```sh
./target/release/folio-files --size 640x844 --patch examples/responsive.fis --stdin
```

Paste the first directive to move the results below the form. Paste the second to restore the previous widths. The same field keeps its draft and focus.

```css
@layer stacked { #results { basis: 500; } }
@drop stacked;
```

A component instance accepts its declared parameters. To size its root inside a row, set `basis` or `grow` on the root in its definition, pass a parameter through to that property, or target the expanded root ID in a later layer. The host rejects out-of-range values and sizing outside a row before publishing the edit.

Text, labels, counts, buttons and result titles in scrolling panels can wrap. Editors keep one horizontally scrolling line. A summary with only an optional metric and a list uses fixed-height, paged rows. More complex panels scroll and reveal focused controls.

## Bind actions to the host

An input, choice or toggle belongs to one form. Give each field a unique `name` within that form. The name defines the value sent to the app. The element ID is its address for layer edits. Forms may contain groups and must have a submit button. They cannot contain other forms.

| App | Feeds for lists and counts | Form submissions | Direct button actions |
| --- | --- | --- | --- |
| Both | `$items` for the current visible collection | `filter` requires a text field named `query` | `clearFilter` |
| Files | `$entries`, `$images`, `$folders`, `$largest` | `filter` also accepts a choice named `view` with `grid` and `list` | `grid`, `list` |
| Calendar | `$visibleEvents`, `$gaps` | `draft` requires text `title`. It accepts an optional choice `group` from `work`, `personal`, `studio` and an optional toggle `long` | `today` |

**Submit** sends only the enclosing form's fields. Required text cannot be blank. **Reset** restores that form's initial values. **Clear filter** removes the applied filter while retaining draft values. Direct buttons pass no fields. No action runs on layer creation. Lists use the app's own row actions.

[Refine files](../apps/files/fis/refine.fis) combines two counts, a filter and a view choice. Files stays read-only. [Plan an event](../apps/calendar/fis/plan.fis) opens the event editor on the selected date at 9 am. The default duration is one hour. The `long` toggle selects two hours. A title must be 1 to 48 characters. Adjust the hour with the up and down arrows. Saving is a separate native confirmation with conflict checks.

To extend the portable search form in Files, add this layer while `find` is active.

```css
@layer display {
  @create choice#mode in #lookup {
    name: view;
    label: "View";
    options: [list, grid];
  }
}
```

Dropping `display` removes the choice. The applied view remains. Calendar rejects the same layer because its filter accepts only `query`.

## Input and lifetime

Use Tab to cycle through controls. Arrow keys change a choice. Space or Enter activates a focused button or toggle. Enter in a text field submits the form. Text fields accept up to 120 grapheme clusters. Left and Right move the caret. Shift extends selections. Backspace and Delete remove a selection or a whole grapheme. IME composition is provisional until commit. Escape leaves the control. Use the wheel or the panel arrows for overflow. Page Up and Page Down work with a focused control.

The host derives accessible names, roles, required flags and actions from the validated controls. Use distinct labels, including in reusable components. A choice exposes a radio group, a toggle exposes a switch and an input exposes editable text. Offscreen controls remain discoverable. Dropping a layer retires its accessibility IDs and cancels any composition in its fields.

The host tracks draft values by the creating layer, scoped ID, form, submit action and field binding. Compatible fields keep their edits through property changes and temporary masks. A change that invalidates a selected option resets that choice. Dropping a layer clears its drafts, even if a replacement has the same name. Filters, saved session events and folder state belong to the host.

## Syntax diagnostics

`folio_fis::parse` accepts one complete directive and returns `Result<Patch, ParseError>`. Chumsky first splits the source into tokens with byte ranges, then parses those tokens. Valid input takes one pass through the lexer. If tokenisation fails, the same lexer runs again to collect detailed errors.

For example, both of these properties are missing values.

```css
@layer demo {
  #grid {
    highlight: ;
    events: ;
  }
}
```

The parser can resume at a semicolon within the same block and report both errors. It rejects the entire layer.

```text
FIS 3:16 (byte 39) — found ';' expected property value
FIS 4:13 (byte 53) — found ';' expected property value
```

Each error in `ParseError.diagnostics` includes a message, a zero-based byte range with an exclusive end, and a one-based line and column. Columns count Unicode scalar values. The `expected` and `found` fields describe tokens when available. A result contains up to eight diagnostics. For streamed input, locations are relative to the individual directive.

The app checks field signatures, actions and other schema constraints after parsing. For example, `limit: 42;` is a valid numeric property, but a list accepts only values from 1 through 10.

## Errors after parsing

A caller can inspect the error returned by a sheet or interface transaction with `downcast_ref`. Keep any source ranges from `ParseError` relative to the original directive. A definition, its invocation and an overriding property can belong to three different layers, so semantic errors use names from the resolved sheet.

| Error | What the caller can identify |
|---|---|
| `folio_fis::ExpansionError` | Component names, expected parameters, duplicate local IDs and exhausted budgets |
| `folio_fis::LayerError` | Duplicate layers, missing targets and parents, protected roots and limits |
| `folio_runtime::SchemaError` (also re-exported by `folio_components`) | Missing or invalid properties, field names, unsupported panel children and missing submit buttons |

Host-specific checks may also return application errors. Treat any error as a failed transaction. Preserve the last successful revision and send any corrected definition as a new transaction.

## Validation and model output

Each complete `@layer` or `@drop` from stdin is a separate transaction. A later property overrides an earlier one. A removal masks a subtree until that layer is dropped. Drop dependent layers first. A failed parse, lookup, structural check or action signature check leaves the published interface and edits intact.

The desktop profile reserves `row#workspace` as the panel parent and `#grid` as the primary calendar or collection. Both targets are checked when loading a custom base. The optional Ollama adapter accepts a complete `@layer assistant` containing `panel#info` under `#workspace`, or `@drop assistant;`. It expands components in isolation and checks every descendant. Only a supported `#grid` highlight can change outside that panel. The host validates all fields, feeds and actions.

### Refining a task

[Assistant search](../examples/assistant-search.fis) is a complete model response supported by both apps. Suppose the user asks for a shorter button label, then selects part of the query while waiting. The model sends the whole layer again with `label: "Find";` on `#go`. The host revises the existing layer in its original position. Later local edits keep their precedence. The selection, composition, focus, accessibility IDs and local values survive.

| Proposed change | Host behaviour |
| --- | --- |
| Update labels, placeholders, emphasis, spacing, counts or limits | Keep the same task when its controls and bindings are compatible. Reflow the panel and clamp the current page as needed. |
| Change control IDs, tab order, form membership, submit action, field name, type, required flag, options, toggle default or button action | Start a new task with fresh values. A local layer depending on the previous task can block its removal. |
| Dismiss the task | Drop its layer and retire its drafts, focus, composition and accessibility IDs. |
| Invalid output or a response for an older interface revision | Keep the current layout and editor intact. |

For example, a Calendar query named `query` submitted to `filter` cannot become an event `title` submitted to `draft`, even with the same `input#term`. A local mask cannot hide this change from validation.

The host records the interface revision and an edit counter at request time. A replacement or dismissal that would interrupt an active field, discard edits or follow an edit during the request is held for review. You can keep typing. Open **Review proposed panel change** or **Ask Folio** to decide. **Keep editing**, Escape and Enter keep the draft. Only the explicit discard button applies the offer. A new successful layer transaction retires an outstanding offer.

The [model adapter](Capabilities.md) accepts FIS or translates a strict panel plan into FIS before validation. It sends the prompt, generated guide and last accepted model definition, plus a static output schema in constrained mode. It never sends the draft, edit counter, resolved data or local overrides. A local layer named `assistant` cannot supply model history. Ordinary local directives still reject duplicate layer names. An explicit drop and recreation always start a new lifetime.

### Limits

A directive is limited to 16 KiB. The stack supports 32 layers including the base, 256 active nodes, 12 levels of nesting and a bounded expansion of 2,048 steps and 1 MiB of names and values. FIS cannot execute scripts, access paths or call arbitrary Rust functions. Local sheets and stdin are developer inputs with broader layout permissions than model output.

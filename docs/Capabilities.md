# App capabilities and model output

Calendar and Files each declare a static `Schema::CAPABILITIES`. The catalog describes what a model may put in a panel. It contains no resolved data. A client can inspect its own Rust declaration directly. For the two bundled apps, inspect the JSON catalog, exact system instructions and optional Ollama format offline.

```sh
cargo run --locked -p folio-eval -- capabilities files
cargo run --locked -p folio-eval -- capabilities calendar --generation constrained --json calendar.json
```

The desktop collection profile reserves `panel#info` under `#workspace` for one assistant panel. The only external change is `highlight` on `#grid`. The [runtime](../crates/runtime/src/assistant.rs) enforces this boundary after component expansion. An app can narrow the panel components. Its typed [catalog](../crates/runtime/src/capabilities.rs) supplies the rest of the vocabulary.

| Profile | List and count feeds | Highlight feeds | Direct buttons | Form submissions |
| --- | --- | --- | --- | --- |
| [Calendar](../apps/calendar/profile/src/lib.rs) | `visibleEvents` (also `items`), `gaps` | `gaps` | `today`, `clearFilter` | `filter`, `draft` |
| [Files](../apps/files/profile/src/lib.rs) | `entries` (also `items`), `images`, `folders`, `largest` | `images`, `folders` | `grid`, `list`, `clearFilter` | `filter` |

A form action declares controls by semantic name, type and allowed choices. The catalog distinguishes requiring the control from requiring a value in it. A search form must include a `query` input that can be empty. The Calendar draft template marks its `title` input required. Calendar validates submissions and requires native review before saving. An app button or form in a proposal never invokes itself.

## Pick an output format

The same `--generation` option works on `folio-calendar` and `folio-files` with `--ollama MODEL`, and on `folio-eval run` and `folio-eval capabilities`.

| Mode | What the model writes | How Folio uses it |
| --- | --- | --- |
| `fis` (default) | A complete FIS assistant layer, `@drop assistant;` or `UNSUPPORTED` | Supports the full [assistant vocabulary](FIS.md), including nested groups and optional form fields. Uses a short generated guide. |
| `plan` | One JSON panel plan | Uses the plan instructions and a strict local decoder. Useful as an experimental control. |
| `constrained` | The same JSON plan with an app-specific JSON Schema in Ollama's `format` field | Narrows generation to declared options. Requires a server that supports structured outputs. No fallback to free text. |

A plan has one operation. Use `{"op":"dismiss"}` for a dismissal or `{"op":"unsupported"}` to decline. For a new panel or a revision, provide its complete definition. For example, this Files search form will also show up to four items from the current folder.

```json
{
  "op": "show",
  "panel": {
    "title": "Search",
    "button": null,
    "count": null,
    "form": { "action": "filter", "caption": "Search" },
    "highlight": null,
    "list": { "feed": "entries", "limit": 4 }
  }
}
```

The constrained schema requires a title and an explicit decision for each supported panel element. Use `null` for unused elements. The local decoder also treats an omitted optional element as unused, so earlier plan captures can be replayed. A plan allows one form with its standard fields, one count, one list of 1–10 rows, one highlight and one direct button. Use canonical feed names without `$`. `count` and `highlight` take feed names directly. `button` takes a direct action name. The plan format leaves custom layouts and optional form fields to FIS.

The [decoder](../crates/model/src/plan.rs) checks names against the app catalog, quotes labels, generates stable IDs and emits FIS. Changing `caption` to `Find` and setting `list` to `null` keeps the same form and input identities. A revision can preserve a draft only after the runtime checks the controls and their meanings. Dismissing an edited form still requires review.

## Trust boundary

The model receives generated instructions, the user request and only the last accepted assistant definition in FIS. The constrained request also carries the static format schema. There is no resolved tree, app data, synthetic answer or local override in that context. The user can still include private information in their own prompt.

A server can ignore schema hints. Both JSON modes therefore reject malformed objects, extra keys, unknown feeds, invalid actions and out-of-range limits locally. Neither mode repairs bad output. All resulting FIS still goes through scope, app validation, revision and draft checks. Even a valid proposal can misunderstand a request. See [the evaluation](Evaluation.md) for how that is measured.

## Extending an app

1. Add the typed feed or intent to the app profile and its local implementation to the client.
2. Declare its public name, label and permitted uses in `CAPABILITIES`. Keep app data out of these constants. Optional fields belong to a specific form signature.
3. Exercise the new binding with a built-in layer and a rejection case. Run `cargo test --locked -p folio-model -p folio-calendar-profile -p folio-files-profile`. The [catalog tests](../crates/model/tests/catalog.rs) submit generated examples against the real base sheets.
4. Inspect the generated instructions for both modes and run the [offline replays](Evaluation.md). An app declaration cannot grant permission to change the shell or edit an unrelated layer.

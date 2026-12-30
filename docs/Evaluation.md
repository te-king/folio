# HTML model evaluation

## Calendar and Files

The default suite `folio-html-v1` keeps the eight conversations and 15 prompts from the earlier study. Seven turns are follow-ups. They cover largest files, image highlighting, search, free time, agenda, event drafts and two unsupported actions.

```sh
cargo run --locked -p folio-eval -- list
cargo run --locked -p folio-eval -- capabilities calendar
cargo run --locked -p folio-eval -- replay tools/eval/reference.json
cargo run --locked -p folio-eval -- run --ollama MODEL_NAME --json target/html-run.json
cargo run --locked -p folio-eval -- replay target/html-run.json
```

## Native apps

`folio-native-v1` uses the same inspection, instructions and HTML parser as the desktop. It starts from synthetic [Print Studio](../examples/interaction.json) and [Calc](../examples/calc-interaction.json) snapshots. No provider is contacted and no action is executed. The four conversations have 15 prompts, including 11 follow-ups and four expected refusals.

| Case | What a passing response must do |
| --- | --- |
| `native.proof` | Arrange the typed fields and selection before the proof button. Remove the result list, refuse to bypass review, then remove just the button. |
| `native.forecast` | Multiply the bound cells, hide and restore the second input, then refuse an ungranted cell. The scorer checks both operands, so a matching constant fails. |
| `native.release` | Replace the last binding with a short status paragraph and refuse to recover app access. |
| `native.dismiss` | Close the panel, build and edit a local calculator using the same field name, then refuse to reconnect it without a new inspection. |

```sh
cargo run --locked -p folio-eval -- list --suite native
cargo run --locked -p folio-eval -- capabilities print-studio
cargo run --locked -p folio-eval -- capabilities calc
cargo run --locked -p folio-eval -- replay tools/eval/native-reference.json
cargo run --locked -p folio-eval -- run --suite native --ollama MODEL_NAME --json target/native-run.json
cargo run --locked -p folio-eval -- replay target/native-run.json --case native.proof
```

The initial fragment and guide expose binding keys, widget kinds and action requirements. Labels, values, constraints, row IDs, options, metrics and revision tokens stay local. The evaluator assumes each correct edit is accepted. Keeping any binding retains the inspection, so an omitted control can return. Removing the last binding or dismissing the panel switches subsequent prompts to the local calculator profile. An expected `REFUSE` leaves the last accepted source and grants intact.

Both live runs and offline replay build each attempted request with the desktop's `PanelScope`. Requests must contain non-whitespace text and fit in 1,024 UTF-8 bytes. The same scope distinguishes `REFUSE` from dismissal and validates each proposed fragment. The scorer compares typed blocks against the expected result. A local number called `b2` cannot satisfy a request for the inspected cell, even when its value happens to match.

## Interpreting results

Use `--case ID` to select one conversation. Replay reads the suite version from the capture and rejects conflicting `--suite` arguments. Both reference files contain hand-authored HTML and refusal responses. Their pass rates measure fixture consistency. Use a live model run to measure generation.

The evaluator sends the same app instructions, previous accepted fragment and request as the desktop. It uses no display or real user data. It grades the returned collections, limits, counts, highlights, form fields and button captions. Invalid HTML, mismatches, unexpected refusal and transport failures block dependent turns. Captures contain the replies, timing and token information when available. Replay recalculates verdicts from the replies.

Model accuracy and desktop behavior are separate checks. The desktop tests exercise focus, input preservation, review, replacement and dismissal through Blitz. The new HTML scorer and historical FIS metrics have different acceptance criteria. Old reports are available in the [previous revision](https://github.com/te-king/folio/tree/215ecc2/tools/eval/baselines).

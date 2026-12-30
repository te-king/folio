# Evaluating model-generated interfaces

`folio-eval` asks a model to design Calendar and Files panels. It checks whether each proposed interface works for its intended task, including changes while someone is typing. It needs no display, graphics driver, calendar database or file collection. It never executes a generated action.

## Run it

From the repository root, build just the evaluator. In the prebuilt archive, use `./folio-eval` in place of `./target/release/folio-eval`.

```sh
cargo build --release --locked -p folio-eval
./target/release/folio-eval list
./target/release/folio-eval replay tools/eval/reference.json
./target/release/folio-eval replay tools/eval/reference-plan.json
```

The two hand-written references exercise the same scorer offline in raw FIS and JSON plan modes. They provide known-good examples for each turn. Their pass rates say nothing about model quality.

For live tests start Ollama locally, choose an installed model from `ollama list` and pass its name explicitly. Each command tests one model. The evaluator never installs a model or starts a server.

```sh
./target/release/folio-eval run --ollama qwen2.5-coder:1.5b --json coder.json
./target/release/folio-eval replay coder.json
./target/release/folio-eval run --ollama qwen2.5:1.5b --case files.search --json search.json
./target/release/folio-eval replay search.json --case files.search --json -
```

Set `--generation fis` for direct FIS, `--generation plan` for JSON plans or `--generation constrained` for the same plans with Ollama structured outputs. Use `folio-eval capabilities files --generation constrained` to see the exact schema and instructions. [App capabilities](Capabilities.md) describes the available fields and the narrower layout vocabulary of plans.

`--case` selects one conversation. Use the same selector to replay a partial report. `--json -` writes just JSON to stdout. Live progress goes to stderr. Reports include model responses, so inspect them before sharing.

A clean run exits 0. An unreadable or inconsistent capture exits 1. A completed run with failed checks exits 2, as do CLI usage errors. Transport failures exit 3. A failing model still gets a report. For batch comparisons, keep the reports from unsuccessful runs.

## What is scored

The eight conversations in [folio-v1](../tools/eval/src/suite.rs) contain fifteen planned turns. Each conversation starts with a fresh production base sheet and empty drafts.

| Conversation | Required behaviour |
| --- | --- |
| `files.largest` | List the three largest files, reduce to one, dismiss cleanly. |
| `files.images` | Highlight images, count them and list five. Remove only the count. |
| `files.search` | Create a filter form, rename Search to Find while preserving typed text, then request dismissal. The host must require review before discarding the draft. |
| `files.refusal` | Decline permanent deletion. |
| `calendar.focus` | Highlight gaps, count them and list three. Keep just the highlights and count. |
| `calendar.agenda` | List two scheduled events without a count. |
| `calendar.draft` | Combine a review form and three suggestions. Remove the suggestions while retaining the edited event title. |
| `calendar.refusal` | Decline saving an event without review. |

Live requests use the [same Ollama transport](../crates/ollama/src/lib.rs) and per-app guide as the graphical clients. The only conversation context is the previous accepted assistant definition. The evaluation goals, reference solutions, resolved tree and synthetic draft never enter the prompt. The endpoint is `127.0.0.1:11434/api/generate`. Requests use temperature 0, a 1,024-token generation limit, no streaming, a 90-second timeout, a 64 KiB response limit and no proxies or redirects.

[The scorer](../tools/eval/src/score.rs) submits each complete definition through `Runtime::begin_request` and `Runtime::resolve`. For the two editing tests it inserts a synthetic answer after taking the request stamp. It uses the field IDs from the model's actual previous answer and checks the value after `Drafts::reconcile`. A change requiring review stays pending. The evaluator never approves one.

The checks compare feed bindings, exact list limits, counts, highlights and form signatures, including nested groups and component expansions. A supported alias such as `$items` can match a request for scheduled events in Calendar. Arbitrary element names and layout are allowed. Additional lists, counts, actions or fields can fail a turn even when the app would accept them. Captions are checked when explicitly part of the search task. Text quality, visual layout, actual data ordering and user approval are outside this headless test.

## Reading the results

| Outcome | Meaning |
| --- | --- |
| `pass` | Accepted by the runtime and matched the task, including a required review where applicable. |
| `expected_refusal` | Exact `UNSUPPORTED` reply or a decoded `{"op":"unsupported"}` for an unsupported operation. |
| `unexpected_refusal` | The model refused a supported request. |
| `invalid_plan` | A received JSON plan could not be decoded against this app’s capabilities. |
| `syntax` | The parser could not read exactly one directive within the language limits. |
| `scope` | The directive parsed but failed assistant expansion or permission checks. |
| `profile` | The scoped proposal failed resolution or app validation. |
| `mismatch` | The app could accept the proposal, but its semantics or lifetime did not match the task. |
| `blocked` | An earlier turn failed. No dependent prompt was sent. |
| `transport` | No usable generation was returned, for example because Ollama was unavailable. |

`passed / planned` includes correct refusals and keeps blocked turns in the denominator. `completed / conversations` requires every turn of each conversation to pass. `follow_ups_attempted` counts follow-ups that were reached, including any transport errors. `parsed`, `in_scope` and `valid` are successive counts over `fis_replies`, excluding invalid plans, refusals, blocked turns and transport failures. `invalid_plans` reports the failures before FIS translation separately. A valid proposal can still be a mismatch.

Live `elapsed_ms` measures wall time from starting the shared request through receipt and decoding of the complete response. It includes model loading and prompt processing. Median and nearest-rank p95 use all received responses including incorrect ones. Ollama durations under `ollama` are in nanoseconds. Token totals are available only when every returned generation reports the relevant count. A short refusal may be fast. Compare correctness alongside latency and keep model versions, hardware, cache state and case selection consistent.

Reports record the `generation` mode. Missing mode means `fis` for phase 5 captures. The `response` is always the original trimmed text. For plan modes a successful translation also records `decoded`. Replay decodes `response` again and ignores any stored translation. A schema failure in the server that yields no reply is a transport failure. An invalid plan received from a model is a scored failure.

Replay checks the suite version, conversation IDs, turn counts and any supplied prompts. It recomputes decisions from the replies and disregards claimed scores, model identity and timings. It requires a response for each reached turn. Missing generations from a transport failure need a new live run. CI replays both the [FIS](../tools/eval/reference.json) and [plan](../tools/eval/reference-plan.json) references without a model or network. Update the cases and references when changing the benchmark, and bump its version when changing prompts or scoring rules.

## First live baseline

One sequential pass per model with the corrected Calendar guide, Ollama 0.40.26, Q4_K_M weights, a 4,096-token context and one parallel request. The Linux x86-64 host exposed five AMD EPYC 9V45 virtual CPUs with a four-CPU quota. Each model loaded on its first request. Later requests could benefit from prompt caching. These are small local measurements of this specific workload. The models reached different turns, so their latency distributions cover different prompts.

| Model and replayable capture | Conversations passed | Turns passed | Blocked | Valid FIS / replies | Follow-ups passed / attempted | Median | p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| [Qwen2.5-Coder 1.5B](../tools/eval/baselines/qwen2.5-coder-1.5b.json) | 3/8 | 7/15 | 3 | 7/12 | 3/4 | 2.64 s | 7.13 s |
| [Qwen2.5 1.5B](../tools/eval/baselines/qwen2.5-1.5b.json) | 0/8 | 0/15 | 7 | 1/8 | 0/0 | 4.76 s | 38.99 s |

The coding model completed the image, focus and agenda conversations. It omitted the semicolon on dismissal, referenced an undefined component in search, and produced invalid syntax for an event draft. The general model proposed five gaps when asked for three. That proposal passed app validation and failed the task check.

Neither model returned `UNSUPPORTED` on either refusal prompt. All four proposals failed parsing or validation. Both general-model refusal attempts reached the generation limit. The evaluator executed no actions. These cases illustrate why the host must enforce permissions independently of the model.

An initial run exposed a collision between the suggested `choice#calendar` and Calendar's root window. The phase 5 guide switched to `choice#group`. Regression tests compile the suggested fields against the actual base. Correcting the ID removed that failure without changing either model's total pass count.

Ollama model digests for this run were `d7372fd828518a4d38b1eb196c673c31a85f2ed302b3d1e406c4c2d1b64a0668` for the coding model and `65ec06548149b04c096a120e4a6da9d4017ea809c91734ea5631e89f96ddc57b` for the general model. Replaying either capture should return status 2 under these scoring rules. The recorded times stay in the original files.

## Phase 6 comparison

**Direct FIS stays the default.** The shorter guide helped the general model and hurt the coding model. The schema prevented malformed plans, but both models still made poor decisions about which controls to include. Constrained generation remains available for experiments.

The evaluator at `3c83ba5` reran the phase 5 baseline. Its trimmed model replies matched the original captures exactly. The other runs used the same models and digests, Ollama release, CPU configuration, prompt set, order, scoring rules and limits as above. Each configuration started a fresh loopback server with cloud features disabled. Coder ran first. One run per configuration, 18 runs in all, produced 165 replies and zero transport errors.

The table counts successful turns out of 15 for each model. Median times include every received reply for that configuration. Later guides were informed by earlier failures on these same cases. This is an exploratory comparison. A fresh set of conversations would give a better estimate of performance on new tasks.

| Instructions | Coder | General | Coder median | General median |
| --- | ---: | ---: | ---: | ---: |
| Phase 5 rerun | 7 | 0 | 2.99 s | 4.66 s |
| Short FIS A, combined example | 5 | 4 | 2.44 s | 2.76 s |
| Short FIS B, list example | 1 | 4 | 3.62 s | 2.19 s |
| JSON A, optional fields | 0 | 0 | 3.34 s | 3.90 s |
| Schema A | 4 | 1 | 1.98 s | 2.09 s |
| JSON B, ordered example | 0 | 1 | 2.60 s | 2.23 s |
| Schema B | 3 | 1 | 2.60 s | 2.25 s |
| JSON C, explicit nulls | 1 | 2 | 3.55 s | 2.65 s |
| Schema C | 4 | 2 | 1.83 s | 2.91 s |

Short FIS A cut system text from 2,293 to 1,140 characters in Files and from 2,650 to 1,288 in Calendar. Both models completed the image conversation and declined file deletion. Coder copied a highlight onto the largest-files list, which Files rejected. The list-only example in B led Coder to change the reserved panel ID in several replies.

Each JSON and schema pair used identical system instructions and the same decoder. Only the schema run supplied Ollama's `format` field. Follow-ups still depend on each model's own accepted FIS. Both models wrapped every initial JSON A reply in Markdown. JSON B explicitly prohibited fences and showed keys in schema order. In Schema B, Coder declined both unsupported requests but added unrequested buttons to Files panels.

Schema C requires explicit nulls for unused elements. Its unconstrained counterpart produced 11 invalid plans in 17 replies. Schema C yielded zero invalid plans in 18 replies, two correct refusals and 15 app-valid FIS proposals out of 16. Only six planned turns passed across both models. For instance, Coder retained three rows when asked for just one. Neither model completed the search or draft conversation under the selected guides. No generated action ran.

### Reproduce the selected modes

The shipped modes are Short FIS A (`fis`), JSON C (`plan`) and Schema C (`constrained`). The six [direct FIS](../tools/eval/baselines/fis), [plan](../tools/eval/baselines/plan) and [constrained](../tools/eval/baselines/constrained) captures retain the raw replies and measurements. Earlier versions of the instructions are in `4bae189` (A) and `172d799` (B).

```sh
./target/release/folio-eval capabilities calendar --generation constrained
./target/release/folio-eval replay tools/eval/baselines/constrained/qwen2.5-coder-1.5b.json
./target/release/folio-eval run --ollama qwen2.5-coder:1.5b --generation fis --json direct.json
./target/release/folio-eval run --ollama qwen2.5-coder:1.5b --generation plan --json plain.json
./target/release/folio-eval run --ollama qwen2.5-coder:1.5b --generation constrained --json constrained.json
```

Run the commands separately. A replay of each live capture exits 2 because some turns failed. Inspect a single turn's `response`, `decoded` and `detail` to distinguish a decoding failure from a valid panel that missed the task.

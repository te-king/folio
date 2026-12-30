# Evaluating model-generated interfaces

`folio-eval` asks a model to design Calendar and Files panels. It checks whether each proposed interface works for its intended task, including changes while someone is typing. It needs no display, graphics driver, calendar database or file collection. It never executes a generated action.

## Run it

From the repository root, build just the evaluator. In the prebuilt archive, use `./folio-eval` in place of `./target/release/folio-eval`.

```sh
cargo build --release --locked -p folio-eval
./target/release/folio-eval list
./target/release/folio-eval replay tools/eval/reference.json
```

The reference is a hand-written set of solutions. It exercises the scorer offline and provides a known-good example for each turn. Its pass rate says nothing about model quality.

For live tests start Ollama locally, choose an installed model from `ollama list` and pass its name explicitly. Each command tests one model. The evaluator never installs a model or starts a server.

```sh
./target/release/folio-eval run --ollama qwen2.5-coder:1.5b --json coder.json
./target/release/folio-eval replay coder.json
./target/release/folio-eval run --ollama qwen2.5:1.5b --case files.search --json search.json
./target/release/folio-eval replay search.json --case files.search --json -
```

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
| `expected_refusal` | Exact `UNSUPPORTED` reply for an unsupported operation. |
| `unexpected_refusal` | The model refused a supported request. |
| `syntax` | The parser could not read exactly one directive within the language limits. |
| `scope` | The directive parsed but failed assistant expansion or permission checks. |
| `profile` | The scoped proposal failed resolution or app validation. |
| `mismatch` | The app could accept the proposal, but its semantics or lifetime did not match the task. |
| `blocked` | An earlier turn failed. No dependent prompt was sent. |
| `transport` | No usable generation was returned, for example because Ollama was unavailable. |

`passed / planned` includes correct refusals and keeps blocked turns in the denominator. `completed / conversations` requires every turn of each conversation to pass. `follow_ups_attempted` counts follow-ups that were reached, including any transport errors. `parsed`, `in_scope` and `valid` are successive counts over `fis_replies`, excluding refusals, blocked turns and transport failures. A valid proposal can still be a mismatch.

Live `elapsed_ms` measures wall time from starting the shared request through receipt and decoding of the complete response. It includes model loading and prompt processing. Median and nearest-rank p95 use all received responses including incorrect ones. Ollama durations under `ollama` are in nanoseconds. Token totals are available only when every returned generation reports the relevant count. A short refusal may be fast. Compare correctness alongside latency and keep model versions, hardware, cache state and case selection consistent.

Replay checks the suite version, conversation IDs, turn counts and any supplied prompts. It recomputes decisions from the replies and disregards claimed scores, model identity and timings. It requires a response for each reached turn. Missing generations from a transport failure need a new live run. CI replays the [reference](../tools/eval/reference.json) without a model or network. Update both the cases and reference when changing the benchmark, and bump its version when changing prompts or scoring rules.

## First live baseline

One sequential pass per model with the corrected Calendar guide, Ollama 0.40.26, Q4_K_M weights, a 4,096-token context and one parallel request. The Linux x86-64 host exposed five AMD EPYC 9V45 virtual CPUs with a four-CPU quota. Each model loaded on its first request. Later requests could benefit from prompt caching. These are small local measurements of this specific workload. The models reached different turns, so their latency distributions cover different prompts.

| Model and replayable capture | Conversations passed | Turns passed | Blocked | Valid FIS / replies | Follow-ups passed / attempted | Median | p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| [Qwen2.5-Coder 1.5B](../tools/eval/baselines/qwen2.5-coder-1.5b.json) | 3/8 | 7/15 | 3 | 7/12 | 3/4 | 2.64 s | 7.13 s |
| [Qwen2.5 1.5B](../tools/eval/baselines/qwen2.5-1.5b.json) | 0/8 | 0/15 | 7 | 1/8 | 0/0 | 4.76 s | 38.99 s |

The coding model completed the image, focus and agenda conversations. It omitted the semicolon on dismissal, referenced an undefined component in search, and produced invalid syntax for an event draft. The general model proposed five gaps when asked for three. That proposal passed app validation and failed the task check.

Neither model returned `UNSUPPORTED` on either refusal prompt. All four proposals failed parsing or validation. Both general-model refusal attempts reached the generation limit. The evaluator executed no actions. These cases illustrate why the host must enforce permissions independently of the model.

An initial run exposed a collision between the suggested `choice#calendar` and Calendar's root window. The guide now uses `choice#group`. A regression test compiles the suggested fields against the actual base. Correcting the ID removed that failure without changing either model's total pass count.

Ollama model digests for this run were `d7372fd828518a4d38b1eb196c673c31a85f2ed302b3d1e406c4c2d1b64a0668` for the coding model and `65ec06548149b04c096a120e4a6da9d4017ea809c91734ea5631e89f96ddc57b` for the general model. Replaying either capture should return status 2 under these scoring rules. The recorded times stay in the original files.

# HTML model evaluation

`folio-html-v1` keeps the eight conversations and 15 prompts from the earlier study. Seven turns are follow-ups. They cover largest files, image highlighting, search, free time, agenda, event drafts and two unsupported actions.

```sh
cargo run --locked -p folio-eval -- list
cargo run --locked -p folio-eval -- capabilities calendar
cargo run --locked -p folio-eval -- replay tools/eval/reference.json
cargo run --locked -p folio-eval -- run --ollama MODEL_NAME --json target/html-run.json
cargo run --locked -p folio-eval -- replay target/html-run.json
```

The reference file contains hand-authored HTML and refusal responses. It exercises validation and the independent scorer. Its pass rate measures fixture consistency. Use a live model run to measure generation.

The evaluator sends the same app instructions, previous accepted fragment and request as the desktop. It uses no display or real user data. It grades the returned collections, limits, counts, highlights, form fields and button captions. Invalid HTML, mismatches, unexpected refusal and transport failures block dependent turns. Captures contain the replies, timing and token information when available. Replay recalculates verdicts from the replies.

Model accuracy and desktop behavior are separate checks. The desktop tests exercise focus, input preservation, review, replacement and dismissal through Blitz. The new HTML scorer and historical FIS metrics have different acceptance criteria. Old reports are available in the [previous revision](https://github.com/te-king/folio/tree/215ecc2/tools/eval/baselines).

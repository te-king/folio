# Contributing to Folio

Use Linux and the Rust toolchain specified in `rust-toolchain.toml`. Run these from the workspace root.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo test --locked -p folio-ollama loopback_protocol -- --ignored
cargo run --locked -p folio-eval -- replay tools/eval/reference.json
cargo build --locked --workspace
./scripts/check-render.sh
```

The loopback test starts a temporary HTTP listener. It needs no installed model. The render checks write to `target/render-check`. Use `FOLIO_BIN=target/release/folio` for a release binary and `FOLIO_OUT` to change the output directory. Keep previews based on demo data.

- Keep Calendar and Files domain logic independent of the window and rendering stack.
- Put shared visual rules in `apps/desktop/ui/desktop.css`. Test a single window, paired windows and a 390 × 844 viewport.
- Keep trusted raw HTML confined to built-in markup and CSS. Use escaped interpolation for labels, paths, user data and model text.
- For a new model feature, update the typed contract, guide, tests and examples together. Test a rejected fragment and a successful interaction.
- Retain the evaluator's independence from the native host. Record model and suite names with measurements.

Read [Architecture](docs/Architecture.md) and [HTML panels](docs/HTML.md) for the current boundaries.

# Working on Folio

Use Rust 1.93 or newer and the checked-in lockfile. Start with [the architecture](docs/Architecture.md) and [design direction](docs/Design.md). Keep app vocabulary in its host and exercise shared behaviour in both Calendar and Files.

From the workspace root, run the same basic checks as [CI](.github/workflows/ci.yml).

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --locked
```

Use `-p folio-calendar`, `-p folio-files` or `-p folio-preview` for a focused run. Include a regression test for changes in draft lifetime, input routing and validation. For visual changes check both a narrow and desktop layout. Describe the visible change and any assumptions about fonts or drivers.

## Environment-dependent checks

The [README](README.md#architecture-and-verification) lists the loopback, render and live window commands. The loopback test uses a temporary socket and a stand-in server. Render checks compare images produced on the same machine. CI runs both checks separately from the standard tests. A manual workflow run also reports large-folder timings. Reproduce those locally with `cargo test --locked --release -p folio-files large_folder_redraws -- --ignored --nocapture`. Timings depend on the host.

A root test run also exercises the [headless evaluation suite](docs/Evaluation.md) using reference replies. Run `cargo test --locked -p folio-model -p folio-eval` to check [generated guides](docs/Capabilities.md), plan translation and scoring without a model. Keep the offline fixtures illustrative and the expected semantics independent of those replies.

## Licence status

No project licence has been selected. Public visibility does not grant a general licence to reuse or redistribute Folio. Please discuss reuse and contribution terms with the maintainer before submitting work. Third-party dependencies retain their own licences.

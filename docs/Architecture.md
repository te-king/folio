# Folio architecture

Keep the language, shared controls and native apps in one Rust workspace. Changes to the FIS contract can be reviewed together with the two apps and examples that use it. The [design brief](Design.md) describes the intended shell.

## Who owns the window?

The desktop study draws a wallpaper, mock dock and client in a single OS window. It cannot manage other processes. In `--window` mode the client supplies its own decorations. Shared chrome reserves window controls and a drag region. Each app contributes navigation and actions. The existing Wayland compositor handles move and resize requests. A future shell would own real application switching, system status and desktop policy.

## Who owns interaction?

- `folio-ui` translates platform input, presents Vello scenes and publishes AccessKit updates. Parley edits and shapes text. Taffy arranges the shared panel tree.
- `folio-components` routes input to the active scope, handles panel editors and draws shared controls. A modal takes precedence over the panel. Pointer and accessible activation use the rendered targets. See [layout and invalidation](Layout.md).
- Calendar and Files own application data, command handling and review decisions. Closing a panel retires its draft. Applying a filter changes the host model and dismissing the panel leaves that filter in place.

## Who can change the interface?

The [FIS language](FIS.md) resolves ordered layers under fixed expansion limits. Every proposed layout must pass the host schema before publication. The current desktop profile uses a glass window with a header, sidebar and paper workspace, a primary view and at most one auxiliary panel. Both apps expose the visible collection as `$items`.

Local files and stdin are trusted development inputs. A model has a narrower scope. Only an explicit request uses the optional loopback adapter. It sends a guide, the request and the previous generated definition. Application data and draft values stay local. The model may describe controls and request allowed bindings. Only the host can resolve a feed or execute an action. Calendar requires native review before saving a generated event. Both clients and their local actions work offline.

## Using the headless runtime

`folio-fis` parses and resolves a bounded sheet. [`folio-runtime`](../crates/runtime/src/lib.rs) adds the desktop profile, typed controls, local draft values and the rules for resolving model replies. Each app owns a small profile crate containing its vocabulary and FIS sources. [Calendar](../apps/calendar/profile/src/lib.rs) and [Files](../apps/files/profile/src/lib.rs) use these same profiles in production and in headless tests.

A tool can check a complete model response against a real app without a window, HTTP client or running model. In a Rust crate depending on `folio-runtime`, `folio-files-profile` and `anyhow`, the following function returns the kind of change that a proposed definition would make to a fresh Files window.

```rust
use folio_files_profile::{BASE, FilesSchema};
use folio_runtime::{Runtime, assistant::Change};

fn check(source: &str) -> anyhow::Result<Change> {
    let current = Runtime::<FilesSchema>::new(BASE)?;
    Ok(current.propose(source)?.change)
}
```

For an ongoing session, keep the accepted snapshot and its local `Drafts`. `Runtime::with_patches` validates trusted transactions. `Runtime::propose` also enforces model scope. `Runtime::start_task` explicitly requests a fresh lifetime even for an identical definition. The caller decides when to publish a successful transition.

For asynchronous model requests, use `begin_request` and `resolve` with the current draft stamp. Both clients use [the same adapter](../crates/components/src/agent.rs). It holds a destructive offer for explicit review while the old snapshot stays live. Publishing a transition reconciles drafts, the active Parley editor, AccessKit IDs, scroll position and retained layout. A subsequent commit also retires any pending offer. See [task lifetime rules](FIS.md#refining-a-task).

```sh
cargo test --locked -p folio-calendar-profile -p folio-files-profile
cargo tree --locked -p folio-files-profile --edges normal
```

## Background work

The [window host](../crates/ui/src/platform.rs) routes application-defined messages separately from input. A one-shot task returns the app's message type. A long-lived worker can use the sender provided by `App::connect`. Calendar receives model replies. Files distinguishes model replies from disk results. Each model reply has a request ID, so a duplicate reply cannot consume a more recent request.

The [Files worker](../apps/files/src/reads.rs) handles live directory enumeration, metadata, sorting and small text reads. The app keeps one request in flight and one waiting slot. A newer request replaces the waiting one. It cannot interrupt an operating system read already in progress. Only the latest result can update the UI. The separate thumbnail queue still checks its own generation.

[Browser](../apps/files/src/model.rs) plans navigation from the displayed snapshot. A successful matching result commits the destination, entries and history together. A failure leaves the last successful listing in place. A query typed during the read survives. Each committed listing gets a fresh snapshot ID, including refreshes at the same path. A text preview also checks the open entry before displaying a result.

The demo and single-frame renders use the same publication logic with immediate reads. Live filtering of an already loaded folder still runs on the UI thread. [Worker tests](../apps/files/src/tests/reads.rs) hold real completions until the test chooses to deliver them, so they can cover stale results without timing assumptions.

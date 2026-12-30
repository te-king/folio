# Folio architecture

Keep the language, shared controls and native apps in one Rust workspace. Changes to the FIS contract can be reviewed together with the two apps and examples that use it. The [design brief](Design.md) describes the intended shell.

## Who owns the window?

[Calendar](../apps/calendar/src/lib.rs) and [Files](../apps/files/src/lib.rs) expose library entry points for startup and deterministic sample clients. The [client interface](../crates/components/src/client.rs) receives bounds in logical pixels and a region for transient overlays. [Shared chrome](../crates/components/src/chrome.rs) reserves the title, toolbar slot, window controls and drag region. App actions occupy the toolbar and take precedence over dragging. Each client selects its compact layout from the width of its own rectangle. Input events identify real touches independently of that width.

| Host | Decorations and placement |
| --- | --- |
| Standalone `--window` | Client controls and edge resize requests go to the native window. |
| Standalone `--window --system-decorations` | The system supplies the frame. The app keeps its toolbar and omits duplicate window buttons and drag targets. |
| Default single-app preview | The preview host paints the wallpaper, shadow, illustrative dock and clock in a system-decorated window. |
| [Shared desktop](../apps/preview/src/desktop.rs) | One host lays out both client views and paints a single dock from the running app IDs. |

The two-client study uses the real views, in-memory data and local FIS actions. The inactive client contributes pixels. Its accessibility nodes and input method state stay out of the active scene. A focus change retires the old targets before the next frame. The preview binds the dock's Ask control to the foreground client's own action. A modal suppresses all dock targets. Only the foreground client can receive a presentation acknowledgement for a submitted frame.

The study manages the two views inside one native window. It cannot move or switch external Wayland clients. A real shell would own global app switching, the Ask entry point and system status. The existing compositor still handles moving and resizing the native window.

## Who owns interaction?

- `folio-ui` translates platform input, presents Vello scenes and publishes AccessKit updates. Parley edits and shapes text. Taffy arranges the shared panel tree.
- `folio-components` routes input to the active scope, handles panel editors and draws shared controls. A modal takes precedence over the panel. Pointer and accessible activation use the rendered targets. See [layout and invalidation](Layout.md).
- Calendar and Files own application data, command handling and review decisions. Closing a panel retires its draft. Applying a filter changes the host model and dismissing the panel leaves that filter in place.

## Who can change the interface?

The [FIS language](FIS.md) resolves ordered layers under fixed expansion limits. Every proposed layout must pass the host schema before publication. The current desktop profile uses a glass window with a header, sidebar and paper workspace, a primary view and at most one auxiliary panel. Both apps expose the visible collection as `$items`.

Local files and stdin are trusted development inputs. A model has a narrower scope. Only an explicit request uses the optional loopback adapter. It sends a guide, the request and the previous generated definition. Application data and draft values stay local. The model may describe controls and request allowed bindings. Only the host can resolve a feed or execute an action. Calendar requires native review before saving a generated event. Both clients and their local actions work offline.

## Using the headless runtime

`folio-fis` parses and resolves a bounded sheet. [`folio-runtime`](../crates/runtime/src/lib.rs) checks the resolved tree with a host-defined `Profile` before publishing a revision. Implementing `Schema` selects the desktop collection profile. It adds typed controls, local draft values and the rules for resolving model replies.

The [document test host](../crates/runtime/tests/document.rs) implements `Profile` directly. Its base contains one editable document bound to a local draft. A layer can turn wrapping off and add a hint. Dropping it restores wrapping and removes the hint. Attempts to change the binding or add a button reject the whole transaction. No sidebar, collection, feeds or model permissions are required. This is a headless test, and the document vocabulary is local to that test. Both profiles use the same transaction code in the existing runtime crate.

Each app owns a small profile crate containing its vocabulary and FIS sources. [Calendar](../apps/calendar/profile/src/lib.rs) and [Files](../apps/files/profile/src/lib.rs) use these same profiles in production and in headless tests.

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
cargo test --locked -p folio-runtime --test document
cargo test --locked -p folio-calendar-profile -p folio-files-profile
cargo tree --locked -p folio-files-profile --edges normal
```

## Evaluating generated interfaces

[`folio-eval`](../tools/eval/src/main.rs) and the graphical clients use [`folio-ollama`](../crates/ollama/src/lib.rs) for the same local request and response limits. The transport has no window or app dependency. [`folio-model`](../crates/model/src/lib.rs) builds short FIS instructions or JSON plan instructions from [each app's capabilities](Capabilities.md). In constrained mode it also generates the Ollama output schema. Both clients and the evaluator use the same decoder, then check the resulting FIS with `Runtime` and `Drafts`. [Evaluation](Evaluation.md) describes the scenarios, scoring and offline replay. The profile crates and runtime remain independent of the HTTP client.

## Background work

The [window host](../crates/ui/src/platform.rs) routes application-defined messages separately from input. A one-shot task returns the app's message type. A long-lived worker can use the sender provided by `App::connect`. Calendar receives model replies. Files distinguishes model replies from disk results. Each model reply has a request ID, so a duplicate reply cannot consume a more recent request.

The [Files worker](../apps/files/src/reads.rs) handles live directory enumeration, metadata, sorting and small text reads. The app keeps one request in flight and one waiting slot. A newer request replaces the waiting one. It cannot interrupt an operating system read already in progress. Only the latest result can update the UI. The separate thumbnail queue still checks its own generation.

[Browser](../apps/files/src/model.rs) plans navigation from the displayed snapshot. A successful matching result commits the destination, entries and history together. A failure leaves the last successful listing in place. A query typed during the read survives. Each committed listing gets a fresh snapshot ID, including refreshes at the same path. A text preview also checks the open entry before displaying a result.

The demo and single-frame renders use the same publication logic with immediate reads. Live filtering of an already loaded folder still runs on the UI thread. [Worker tests](../apps/files/src/tests/reads.rs) hold real completions until the test chooses to deliver them, so they can cover stale results without timing assumptions.

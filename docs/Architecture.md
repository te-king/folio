# Architecture

## Rendering

`apps/desktop` hosts one Blitz document. The live desktop and static export share a `view::Scene` with frame bounds, stacking order, window content and three shell regions for the dock, modal and notice. Rust templates in `src/view` read the desktop state and use Maud to escape HTML. All screen sizes share `ui/desktop.css`.

`host/rendering.rs` matches visible windows by shell `WindowId`. It removes departed windows before inserting or reordering the remaining frames. Each continuously visible app window keeps its `folio-window` and `folio-surface` nodes. Activation and placement change attributes in place. Changing a header, sidebar, search label, app section or assistant panel leaves the other parts mounted. A changed Calendar grid is rendered as a unit. Drag motion updates one frame directly and records its bounds in the retained scene.

The host compares the resolved blocks of a panel and moves or replaces individual children. Each previous occurrence can be claimed once, even when multiple expressions yield identical results. An unchanged form keeps the same Blitz editor and selection across feed updates and block reordering. An input event updates both the app draft and the retained form value. If the form itself changes, the new control receives the saved draft under the same-field rule. A window that leaves the presentation loses its DOM nodes, so scroll position and text selection are local to a continuous mount.

Before rendering, `Desktop::prepare_previews` collects completed thumbnail jobs and requests the visible Files page and any image open in Quick Look. Live disk browsing uses the bounded worker queue. Demo data and exports resolve images synchronously. The view shares cached image data across scenes. File rows carry snapshot and entry IDs, so a thumbnail or highlight can update an individual row while the scroll container stays in place. A different listing or page starts at the top.

Blitz uses Stylo for styles and Taffy for layout. The interactive client uses blitz-shell, winit, AccessKit and AnyRender's GPU Vello renderer. The snapshot command resolves the same document and sends the same paint operations to Vello CPU. It uses an explicit viewport and needs no outer display server. Fonts and rasterization can vary between machines.

The HTML export contains the complete stylesheet, inline SVG and data images. The Blitz host installs a data-URI-only resource provider. HTML exports have no scripts. Event handlers live in Rust.

## Native integration

- `folio-window` contains a client-specific header and sidebar on a common translucent frame. CSS sets the insets, proportions, active state and narrow layout.
- `folio-surface` hosts either first-party HTML or a native Wayland widget. CSS flex sizing determines the free space after adding an inline panel.
- `folio-mark` is a real Blitz custom widget. The host substitutes an AnyRender scene for its SVG fallback using `set_custom_widget`. CSS determines the widget bounds. The dock remains a standard button with an accessible label.

## Window management

`crates/shell` owns window lifetime, active selection, keyboard destination, stacking, visibility and frame geometry. Its only direct dependency is Serde for geometry values. The shell can run with no display, filesystem access, app model or client protocol. CI checks its dependency tree.

Each shell `WindowId` is unique for the lifetime of its workspace. Closing and reopening an app creates a new ID. Desktop `WindowBindings` in `apps/desktop/src/windows.rs` maps those IDs to built-in content, detached panels or Wayland surfaces and supplies each window's minimum size. Calendar has one slot. Files windows have independent controllers and reusable slots. Native IDs pair a launch index with a monotonically increasing toplevel number on that connection. Neither ID is a disk identity.

The trusted template creates one `<folio-surface id="wayland-0-0" tabindex="0" role="application">` per native window, with a distinct ID for each. The assistant HTML contract rejects shell elements. The CLI supplies programs and argument lists. Nothing in the DOM grants process or socket access.

### Window placement

The shell returns the presented window IDs and a rectangle and stacking index for each frame in logical pixels. The host uses this result for both live and exported HTML. CSS styles the frame and lays out its contents. The native adapter uses the resolved inner surfaces to decide both visibility and client size. This also covers a temporary presentation during quit. A screen resize recomputes the presentation without modifying saved placements.

The compact dock opens a shell-wide Windows dialog. `state/window.rs` snapshots the recent shell IDs once per opening and presents four rows per page. The dialog resolves an action only against a live ID on the displayed page. A departed window leaves a placeholder until the menu reopens. This keeps other targets stationary during a tap, including when a provider disconnects or an app slot is reused. The keyboard switcher and the dialog share labels and icons.

Frame buttons, dock shortcuts and menu selections use the same typed window actions. Only launchers can open an absent window. The desktop checks the same draft and undo losses for built-in and native windows. Closing a detached panel reviews only the panel. Closing a background panel keeps the foreground window active.

A most-recent-first stack determines switch order, stacking and fallback focus. The separate tile order records which windows are available. Minimized windows leave the tile order but stay in the switcher. Compact mode, tile pagination, a dock selection in tiled mode and maximization can temporarily show fewer windows. Maximization belongs to each window and survives a switch. Tile windows restores the full set and clears manual placements and maximization.

`crates/shell/src/geometry.rs` computes the dock metrics, tile bounds and available work area. Up to 720 logical pixels the shell shows only the active window. Responsive tiles use one window through 1180 pixels and up to four per page above that. Floating windows can overlap. Saved side snaps still show both halves wherever they fit. Two built-ins need 1112 pixels including gutters. If the active snap stops fitting, its window temporarily uses the work area. Widening restores the split. On a first drag, `gesture.rs` takes the initial bounds directly from the shell. A fresh cascade uses staggered positions.

`host/frames.rs` routes a press on a title or resize handle before ordinary HTML or Wayland input. Pointer identity and the initial rectangle stay fixed during the drag. Escape and pointer cancellation restore the starting layout. Motion updates the frame's inline CSS properties in place. Blitz uses the same stacking order for painting and hit testing. A separate stacking context keeps the dock and dialogs above the windows.

Each placement retains a free rectangle and an optional snap region. Snaps resolve against the current work area on each layout, including after a monitor resize. The shell shows a translucent target while dragging and commits the snap on release. A short work area falls back to halves when a quarter cannot meet the minimum height. A side target requires room for the minimum width. The top target uses the existing maximize action.

The shell switcher freezes the recent order and each window’s effective destination. It presents each destination once, at its most recent position. It validates both the order and the destinations again before commit, including changes to owners hidden by a dialog. `host/switcher.rs` translates shortcuts and pointer choices. It releases the guest seat before presenting the chooser, commits focus on release and cancels on Escape, host blur or changes to the candidate list. Dialogs and pointer grabs keep priority. The alternate Ctrl+Backquote shortcut works when the outer desktop reserves Alt+Tab.

### Workspace files

`windows/layout.rs` coordinates a layout session. The shell knows runtime IDs and visible slots. File paths, executable names, client arguments and serialization versions stay outside the shell.

- `layout/identity.rs` matches built-ins by name. Native keys combine the executable basename, launch instance and per-connection toplevel number. A launch instance is an ordinal or a unique `--client-id` label. The order of distinct programs can change. When the number of anonymous duplicates changes, the old ordinal matching is skipped for that executable. A label disambiguates launches even when their order changes. Folio never executes a saved key or stores launch arguments, program directories or window titles.
- `layout/plan.rs` maps records to the windows already registered at startup. Unclaimed native records stay pending. Each arrival can claim one record once. The plan projects the full focus order and visible slots separately onto the mapped windows. Saves merge pending positions back into both orders. A provisional startup selection preserves the original ordering until a user activation, modal or switcher takes priority. A late arrival can then regain its geometry without taking focus. A confirmed close removes the corresponding record, including a toplevel destroyed before its first frame. The tile command and a fresh cascade discard pending records.
- `layout/storage.rs` reads up to 1 MiB of JSON. Version 1 reads translate `floating_from`, `solo` and `expanded` into the current state. Version 2 stores the workspace layout as `tiled`, `solo` or `floating`, separate per-window maximization, and deliberate built-in closes. Entries follow switch order. Each entry has a tile slot, or null if minimized. A pending window without a floating placement receives a cascade position when it appears. Migration happens on the next changed commit. Invalid or unsupported files are preserved. Explicit load errors are reported at startup. An invalid automatic profile disables persistence for that run.
- `layout/writer.rs` accepts immutable snapshots after committed actions, successful launch and native lifecycle changes. Rendering, viewport changes, tentative switcher choices and drag motion do not schedule writes. A native change during a drag is committed when the gesture finishes or is cancelled. One background worker writes a snapshot while retaining at most one newer waiting snapshot. Shutdown drains the queue and joins the worker. A temporary file in the same directory is synced, renamed over the target, then the parent directory is synced. A write error stops the writer and leaves the in-memory restore plan available.

Exports only read an explicitly supplied layout and have no writer. A profile is intended for one live session at a time. Separate simultaneous sessions can use distinct `--layout` paths.

### Display, clients and lifetime

`crates/wayland` serves a single Smithay display and seat on a calloop thread. Each program inherits its own end of a fresh Unix socket pair via `WAYLAND_SOCKET`. No listening socket is created. The caller’s permissions apply to each child. Launch errors and disconnects are reported by launch index. Unrelated windows stay live. Closing a window sends `xdg_toplevel.close`. On shutdown Folio closes the display and reaps launched processes, forcibly if necessary.

The first window for each launch is reserved before the handshake. Smithay announces each new toplevel as soon as it exists. A live surface may have no buffer during initial configuration or after an unmap. Each nonempty dispatch publishes its window changes, exits and requests together with one wakeup. The mailbox coalesces frames by window ID. This lets the host observe a replacement prompt alongside the old window’s destruction, even when the prompt has yet to paint. The session binds a Wayland widget when its surface enters the document. Minimizing the window removes the widget and keeps its connection and latest image. Restoring it binds the new node to that same slot.

### Native dialog ownership

Smithay’s xdg-toplevel role holds the live parent. The Wayland adapter accepts only mapped parents on the same connection. When a parent unmaps or closes, its children inherit its own parent or detach. The mailbox keeps the latest parent change per child separately from buffers. Explicit detachment drops the link. An unmap also drops the link but reports the last mapped parent to the host, even if the client destroys the role before the host reads the batch.

Folio advertises the optional Wayland `xdg_wm_dialog_v1` extension. The [dialog adapter](../crates/wayland/src/server/dialog.rs) checks that the toplevel role is live before Smithay stores a modal hint on the underlying surface. This keeps a retired dialog inert even if the client reuses the surface. On destruction the compositor transfers child links and removes the dead role before releasing seat focus, so deactivation cannot send a final configure for the destroyed role.

The mailbox tracks modality independently of parent and buffer updates. [Native focus](../apps/desktop/src/windows/native.rs) ranks eligible descendants by the number of modal links to the owner, then by depth. A nested chooser inherits its prompt’s priority. A detached window has no link on which to apply its own hint. Automatic selection breaks ties in favor of the newest window. Clients without hints keep the existing depth and arrival rules.

An unparented arrival on the same connection is a fallback for clients that omit the relationship. A dialog belonging to another existing document cannot take focus this way. Automatic activation waits for the first buffer and checks that the original foreground window is still active. A restored or minimized arrival keeps its placement. Changing a parent or hint alone leaves ordinary keyboard focus intact. Clients remain responsible for filtering input to their blocked windows.

The host resolves arrivals and departures together after applying buffer, parent and minimization changes and before removing shell windows. If the foreground dialog disappears, the desktop follows the final links through any other dialogs that disappeared in that batch and skips minimized or unmapped ancestors. A switch, a Folio modal, a remapped foreground surface or a client disconnect suppresses the return. A background close leaves the current selection alone.

The nearest eligible parent is the starting point for choosing a replacement. If a newly mapped prompt belongs to that parent, it receives focus directly. This keeps intermediate activations out of the shell’s recent-window order. Otherwise focus returns to the parent or another modal prompt still blocking it. If a window announced under the departing dialog is still waiting for its first buffer, Folio checks its live ancestry again when it paints. It can take focus only from that same parent. Neither the replacement nor its children can use the fallback for unparented arrivals. Each first frame consumes its chance to activate, including when a switch or modal prevents activation.

The desktop adapter translates mapped modal children and their same-client parents into pairs of shell IDs. It updates the links when a surface maps or unmaps, changes its hint or acquires a different parent. The live session owns buffer readiness. The shell removes links on close and checks its own tile order for minimization each time it chooses a destination. Layout files omit these temporary relationships.

[Shell navigation](../crates/shell/src/navigation.rs) resolves the dock, compact Windows menu, switcher and fallback focus through the same links. The deepest available prompt wins along an uninterrupted chain of modal children, with newer windows winning ties. A cycle has no winner. A palette’s own prompt can redirect the palette alone. Automatic arrival and quit still rank non-modal descendants of a prompt when selecting among eligible candidates.

When the active window closes or minimizes and the shell needs a fallback, it starts from the most recent window still in the tile order. It promotes only the final destination, preserving the relative order of the other windows. A batch of minimize requests removes all its tiles before focus moves. The host processes pending client changes before committing a switch or dispatching a window command.

A change to the projected destinations cancels an open switcher and returns the keyboard to the active window, even if the client sends no frame. A hint that leaves the projection intact keeps the pending choice. The compact menu keeps separate rows for managing each window. Only Show follows the projection. Direct pointer input, frame controls, close review and plugin targets retain their original owners.

Parent links and modal hints last only for the live session. They confer no access to plugin data, actions or model context.

### Quitting the desktop

The Winit adapter in [host/application.rs](../apps/desktop/src/host/application.rs) routes a user close request to the desktop before Blitz drops the outer window. An existing editor, proposal or pending write keeps its dialog. Dismissing a notice leaves that dialog alone. A clean workspace without native windows can quit immediately.

[The quit review](../apps/desktop/src/state/quit.rs) visits each owner once in stable shell ID order. This includes minimized windows and standalone tools. A detached tool counts with its owner. Individual close and quit share the calculation for panel edits, exclusions and undo. Calendar owns the comparison against its initial event IDs because events can outlive their window. All native windows count because only the app knows whether it has unsaved documents.

A review holds window and inspection identities and loss summaries. Before approval, guest arrivals, exits, disk updates and plugin replies can invalidate it. After approval, the desktop rechecks the remaining owners against current worker observations before each close request. A changed grant or an unrelated arrival stops the sequence. A window that has already closed drops out of the queue. Folio sends no plugin writes.

One reviewed native window at a time receives an advisory close request. For each document the desktop uses the same dialog priority among reviewed descendants, retaining review order for ties. It tracks additional windows on the connection while the app saves. They can receive input but never inherit permission to close. If only new windows belonging to a different document remain from that step, Folio stops and requires another review.

After processing a batch of lifecycle, parent or modal changes, the desktop selects one temporary surface for the keyboard and renderer. Setting, clearing or destroying a modal hint can switch that target without another buffer commit. A metadata update that leaves the target unchanged needs no redraw. A replacement waiting for its first buffer can stay mounted without receiving keyboard input. Only surface destruction or client exit releases a window. A refusal, unmap or delay leaves the dock’s cancellation action available.

The temporary view preserves the workspace’s placement and focus history. Native changes use the same deferred layout commit as a drag. Cancellation saves the surviving windows. A completed quit drains the writer with the pre-quit layout before asking Blitz to release the view. Cancelling stops further requests but cannot revoke a delivered close. Forced process termination bypasses the review.

### Geometry and rendering

Blitz resolves CSS rectangles in logical pixels. When a visible native surface changes size, the host sends the new dimensions to its xdg-toplevel. Smithay offers server decorations through xdg-decoration and an output at scale 1. Fixed-size surfaces are centered and scaled uniformly. Hidden windows pause their frame callbacks. Visible windows share a callback cadence of up to 60 Hz.

The buffer path validates XRGB8888 and ARGB8888 `wl_shm` buffers, copies cropped rows into owned premultiplied RGBA, then releases the buffer. Each committed window tree is limited to 128 layers and 64 MiB, with at most 8192 pixels per axis per buffer after cropping. Unchanged layers share pixel storage. Vello paints subsurfaces in stacking order, then popups, clipped to the rounded work area. Headless renders wait up to eight seconds for initial frames and up to half a second more for additional toplevels and resize replies.

### Focus and popups

The shell resolves one keyboard destination. Host blur suspends delivery. A modal takes priority over the switcher, followed by the active window or the desktop when none is active. `host/focus.rs` applies this decision to both Blitz and the Wayland seat. Editor restoration requires the same live shell ID and a field in the same keyboard scope. The host follows the pressed element’s ancestors to distinguish app content and popups from the dock and frame. The dock and title bar defer the focus decision to the command. A client action such as changing Files view focuses its owner. A dialog temporarily borrows focus. Cancelling returns to the previous editor, including a focused popup. Explicitly showing its owner returns input to that window. Tab traversal is scoped to the modal, focused popup, or active HTML window and dock. Wayland clients handle their own Tab events while the seat is focused. When a guest takes pointer motion, the embedding adapter clears Blitz’s hover position so a panel reflow cannot highlight a control at the previous pointer location.

Ask Folio targets the selected window. Opening or cancelling Ask preserves that window and its placement. A client exit invalidates its request, closes associated panels and leaves any open review with a window-closed message.

The host maps pointer input through the inverse paint transform. Smithay hit-tests front to back, including client input regions. Hover and keyboard focus are independent. Pointer drags retain the pressed target. A focus transfer releases held keys and buttons, clears grab serials and updates xdg activation. Key events tagged for a different owner are discarded. Folio dialogs take priority over client input.

A client can initiate a drag from its own decorations with `xdg_toplevel.move` or `resize`. Smithay checks the seat, target, focus and implicit grab serial for the held primary button. A press token lets the host reject a delayed request after release or a subsequent press. On transfer the host releases the client button and takes over the gesture with the original pointer coordinates.

`popup.rs` tracks parent chains and stacks up to 32 popups per window. The positioner uses the parent’s window geometry. Reposition tokens and reactive size changes are handled through xdg-shell. Hit testing and painting use the same committed offsets. A popup grab needs the focused client, the shared seat, a recent input serial and the current grab parent. The top grabbed menu takes keyboard focus. Dismissal proceeds from child to parent.

This is a nested compositor. Shared-memory copies, default XKB input and clipping to each work area are deliberate limits. DMA-BUF, damage-based uploads, rotated buffers, cross-window popup placement, guest accessibility trees, text input protocols and desktop clipboard bridging remain open.

## State and trust

The calendar library owns civil dates, event IDs, availability and conflict checks. Hidden events still block time. The files library owns listing snapshots, navigation, bounded feeds and preview workers. Disk paths are relative to a directory descriptor and resolved with Linux openat2 beneath the root, excluding symlinks and other mounts. Text and image previews have byte limits. A failed directory load leaves the old listing in place. File commands carry a snapshot ID so an old click cannot address a different listing.

The desktop maps trusted controls to commands, reads text from the Blitz editor and drives the app libraries. Each target has one replaceable assistant panel. Drafts live with the target's panel and survive same-field edits. A generation is scoped to its requesting app and revision. Cancelled or superseded responses cannot replace the user's current panel.

The desktop and evaluator use [`folio_html::PanelScope`](../crates/html/src/model.rs) for each turn. A scope holds either a built-in capability profile or the projected grants of one inspection. It supplies the instructions, validates the user request and parses the reply. Only `ModelRequest` (prompt, system instructions and optional format) goes to the model client. The desktop keeps the scope alongside the pending request ID. It rechecks the window and inspection before parsing with that scope and again before approval. A refusal leaves the panel untouched. A model dismissal needs approval like any other model edit.

A review owns a [replacement plan](../apps/desktop/src/state/replacement.rs) containing the validated panel, its source, the next numeric state and a summary of draft changes. The HTML crate applies the range and step rules once. The plan compares those results with edited numbers and records which form and app edits can move to the new layer. Approval consumes that plan. A new inspection starts from its snapshot and a local preset cannot inherit values from an inspected layer.

Model edits, manual inspections, preset switches, panel dismissal and user-initiated window close share `ReviewTarget` and `Desktop::draft_changes`. The installed layer determines what can be lost. Only a layer within the same authority supplies values for migration. The summary contains field keys and availability flags. It counts exclusions only for entries in the current Files listing. A model edit can keep undo only while retaining the binding.

For a host command, `Desktop::request_panel_change` applies a lossless change immediately. Otherwise `PanelReview` holds the typed command until approval. The desktop checks the app slot, shell window ID and any host-issued inspection ID again at approval. Reopening a slot cannot transfer a pending review to its new window. This confirmation cannot authorise an app write. Cancelling preserves the draft and subscription. Once a new read starts, cancellation still withdraws superseded controls.

Closing a built-in window also closes its panel, even when detached. Files also checks whether closing the browser would lose photo rename undo. Panel dismissal alone leaves that undo available. The command dispatcher uses `PanelOutcome` to keep focus unchanged during review or inspection, activate a panel after a user edit and commit an approved window close without bringing the closed window back. Only the committed layout is saved.

The desktop decides how to finish a close in `state/window.rs` after any necessary review. For a Wayland window, `PanelOutcome::CloseRequested` tells the host to send one `xdg_toplevel.close`. The client may decline or ask the user to save. The request leaves the layout, draft and inspection in place. A retry checks losses again. Only surface destruction or client exit retires the native window, while grant revocation can independently remove its panel.

A live change retires reviews for that inspection. Disconnects retire provider-dependent reviews while leaving purely local tools usable. Forced removal on revocation or owner exit bypasses consent. A noninteractive export cannot approve a replacement.

The [binding](../apps/desktop/src/state/interaction/binding.rs) stores only changed non-numeric properties and selections. Reverting an edit removes the override. Numeric edits live in the layer’s expression values. The settings review button checks for overrides and edited bound numbers without assembling the full set of app arguments during rendering. A prepare request still resolves and validates every required argument against the current snapshot.

Switching views and applying the edit both recheck the same target, including plugin changes queued before the next frame. The [layout preview](../apps/desktop/src/view/panels/preview.rs) maps typed blocks to passive, escaped markup. It has no desktop or layer handle, so it cannot query feeds, attach editors or run commands. Bound numbers can carry private provider data. The preview uses only their public keys and renders expressions symbolically. The HTML view escapes the original source. Neither view reparses or installs the proposal.

With `--model`, `apps/desktop/src/state/generation/worker.rs` runs one worker for the desktop's single Ask dialog. The worker takes one queued turn at a time. Cancellation removes a waiting turn or shuts down the running turn's HTTP client. A retry can take the slot immediately. Only the worker can mark a turn running, so finishing a cancelled turn leaves any retry untouched. HTTP and completion delivery run outside the queue lock. Desktop shutdown stops and joins the worker.

The desktop and evaluator each create a fresh `folio_ollama::Client` per turn. Clones share a shutdown boundary within a turn. Shutdown closes connected sockets and prevents new requests. Address resolution and TCP connection setup each have a two-second limit because shutdown cannot interrupt those steps. The whole request retains its 90-second deadline.

`crates/html` tokenizes model HTML with html5ever. It rejects malformed or unrecognized fragments before they reach the DOM. Typed blocks are rendered through the same escaped templates as native controls. No model source is interpolated as raw HTML. `crates/ollama` supplies loopback transport, shared by the desktop and headless evaluator.

See [the panel contract](HTML.md) and [evaluation](Evaluation.md).

## Window controllers and capabilities

The shell allocates a new window ID on every open. The desktop maps that ID to a native client, built-in slot or generated tool. Saved layouts remember slots and geometry and omit paths, drafts and panel content.

Files supports eight slots including the primary launcher. The desktop retains the configured read-only source independently of any open browser. After launch options and layout restoration establish the window set, the desktop attaches one controller to each open Files window. The dock, tile command and **New Files window** use the same path. Each controller owns its location, history, filter, page, selection, previews and worker queues. Closing a window drops its controller. Reopening starts a fresh listing. Minimizing keeps the existing controller.

The desktop decodes trusted controls into typed actions at the input boundary. Calendar handles event operations and Files handles browsing. Both app crates are independent of HTML and the model transport. The host selects a capability profile for each target and validates generated fragments against its collection and form grants. The same profile supplies model instructions. A generated fragment cannot supply a window ID or a desktop command.

Panel values belong to their owner. A single shell modal owns the current review. `apps/desktop/src/state/generation.rs` records the owner, request number and optional inspection ID when it builds a prompt. On completion it matches the request before consuming the pending slot. It checks the inspection again before parsing the response and when the user approves the suggestion. Canceled replies cannot disturb a retry and do not trigger a scene update. Disk reads and thumbnail notifications carry the originating shell window ID. The desktop drops callbacks for closed windows before requesting a scene update. The browser also checks the current read serial, and each controller drains its own preview cache.

## Generated windows

The shell owns presentation. Only a host action or launch option chooses a placement or anchor. An inline panel is a child of the built-in content. A popup is an absolutely positioned sibling of the content inside the owning frame. Its coordinates follow the frame and CSS title height. This keeps the guest widget, Wayland buffer size and z-order relative to other windows intact. A generated window gets its own shell ID, participates in normal movement, snapping, minimization and switching, and is omitted from saved layouts.

A panel stays with its original target. Detachment preserves numeric controls and text drafts, and closing its source closes any detached tool. A reviewed edit can keep drafts within the same inspection. A new inspection starts with provider defaults, and switching to a local preset drops provider drafts even if a field name matches. Standalone tools have a local profile and no parent. The local profile allows only bounded controls and calculations. It grants no feeds, forms, process, file or guest API access.

Clicks over a guest reach Smithay only when Blitz hits the actual native surface or an existing guest pointer grab owns the sequence. A focused popup suspends the guest keyboard seat and scopes Tab traversal to its own controls. A click back in the client or popup dismissal restores the seat. Native xdg popups retain their own lifecycle.

## Optional native interactions

`crates/interaction` defines the versioned request/reply protocol. Its default `transport` feature adds a bounded worker per channel. The desktop enables it explicitly. The headless evaluator and HTML parser use only the schema when built separately. `crates/wayland` transfers an optional file descriptor when spawning a client, reports its PID and handles Wayland independently of the interaction protocol. The host can alternatively start an adapter executable connected over stdin and stdout. A launch has at most one provider. Only the first native window receives its grant.

`apps/desktop/src/state/interaction.rs` binds the provider to that window. Its snapshot supplies data for validated `data-bind` fields. Model review and app review are separate. Inspection and preparation are cancellable. Late responses are ignored. Once the user confirms, the host waits for readback or reports an uncertain outcome. The app must revalidate its private target identity and values before writing. Undo uses the same path with the prior values.

The protocol carries typed data and constrained arithmetic. The shell renders the diff, confirmation controls and errors. Optional adapters run with the user's privileges. See [Native interaction plugins](Interactions.md) for the trust model, GTK example, Calc integration and AT-SPI limits.

The interaction schema normalizes legacy integer controls into typed properties at the protocol boundary. A snapshot can also grant read-only or selectable collections and named actions. The desktop and evaluator share `folio_html::Inspection`. It validates a snapshot, constructs a scope from `Grant` descriptors and builds the initial source fragment. The rendered panel receives the provider title and metrics locally. Only the source fragment and the instructions derived from the grants enter model requests alongside the user prompt. The parser validates references and input order before building typed blocks. The model receives names and widget kinds. The view resolves the private values and rows from the active binding. Review uses the snapshot's labels and exact arguments. A single-use action receipt carries the app's updated state. Ordinary writes additionally require matching values and stable selectable rows before undo becomes available.

The two AT-SPI executables share the same bounded inspector. The live adapter uses `register_with_app` and handles stdio and accessibility signals on one GLib loop. A notice triggers a read of the granted objects and their ancestry. Explicit inspection, review and application still recheck the accessible tree. Window changes and permission loss revoke the watch until a new inspection. A native event can arrive during a D-Bus read, so the SDK checks for invalidation again after reading.

The Calc launcher can subscribe to the inspected UNO range and its controller's selection. Callbacks only record local state and signal a Linux eventfd. The provider thread owns UNO reads and writes, review tokens and protocol output. Each wake disarms further wakeups until the next read. Selection loss stays latched until explicit inspection, including while a value update is pending. The listener ignores synchronous modification callbacks from the provider's own range write, which has a separate readback.

Live providers opt into a one-shot revision notice. The interaction worker waits on both the provider socket and a host wake socket using `rustix::event::poll`. Framing, revision checks and the original request deadline apply even when a notice arrives between a request and its reply. Idle EOF uses the same revocation path as a failed exchange. The worker forwards at most one notice per granted snapshot.

Each connection records the unique host request ID that supplied the current snapshot. The worker publishes this ID on a snapshot or action receipt and clears it on invalidation or transport failure **before** delivering the event. The desktop checks this ID on input as well as checking whether a refresh is in progress. This closes the interval between the worker reading a notice and the UI draining its queue, without polling a socket on the input thread. A replacement receipt that fails host verification withdraws the old controls. The provider still owns the final revision and target check when applying a change.

`apps/desktop/src/state/interaction/live.rs` invalidates the owner's pending review and serializes a background refresh behind any outstanding request. A dismissed binding cannot be recreated by a refresh. An unchanged schema lets the host retain the panel and its parsed calculations, replace numeric defaults and install a fresh private binding in place. This path leaves unrelated dialogs, window placement and seat focus alone. See [live provider requirements](Interactions.md#live-updates).

The binding distinguishes verified refreshes from write receipts when it installs a revision. A change signal alone cannot tell which will arrive. Before replacing defaults on refresh, the binding compares the layer’s edited numbers and its own sparse overrides with the incoming values. Only public keys for lost edits and a flag for expired undo survive in a panel status block. Clean refreshes carry the last notice forward without a timer. The host retires it on dismissal, layout replacement, a verified receipt or a new inspection. It stays out of the model-editable panel source and the prompt.

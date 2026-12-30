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

# Folio  /  Desktop shell

This is a design brief. See [Architecture](Architecture.md) for the responsibilities of the current preview and clients. Protocol negotiation, a real shell and mobile support are goals.

## Agreed direction

Use screen-aligned floating windows, a soft translucent frame and an opaque work surface. Keep line icons simple and use the coral bird to identify the combined Ask Folio control. Keep the assistant available on demand. The work surface should be readable over any wallpaper.

## Window placement

The [overlapping desktop](../previews/floating.png) keeps both titles visible at launch. Keep inactive frames quiet and make the foreground glass dense enough to read over another window. The title and empty header space are drag targets. Buttons and text fields retain their own actions. Use the perimeter for resizing and leave the dock accessible.

## Floating dock

[Calendar and floating dock](../previews/calendar.png) is the single-client baseline. The [two-client study](../previews/desktop.png) shows both apps and one active marker. Center one pale frosted capsule near the bottom edge with wallpaper visible on all sides. Use dark icons and two subtle dividers to separate these groups.

| Position | Contents |
| --- | --- |
| Left | Coral bird, Ask Folio and a chevron in one control |
| Middle | Running apps with a coral dot under the active app |
| Right | Wi-Fi, volume, battery and clock |

Proposed interaction — selecting Ask Folio opens one panel above the button with a focused prompt, app launcher and system menu. Keep app launching and system actions usable when the model is offline.

## Window anatomy

Proposed measurements are in logical pixels. They are starting values for a prototype.

- Draw the client-side title bar and sidebar on one continuous glass surface. Omit the title bar’s bottom border, shadow and tint change. Use a 48 high title bar and a 16 outer corner radius. Reserve a clear drag region, even when the app adds controls.
- Inset the white panel 12 from the right and bottom, with the same gap below the header and between the sidebar and panel. Round all four inner corners to 10. Use a quiet shadow to separate the panel from its frame.
- Use white labels and icons across the header and sidebar, including the window controls. Keep dark text on the white calendar grid. In the prototype, adjust the tint behind white controls to maintain contrast as the wallpaper changes. Test normal text at 4.5 to 1 contrast or better and use an opaque fallback when transparency is reduced.
- Use the title bar for app navigation and frequent actions. Keep minimize, maximize and close in stable positions. At narrow widths collapse secondary actions into a menu before hiding the sidebar. Keep Today in one place.
- On mobile, keep the same app actions in a touch header and move secondary controls to a sheet. Drop desktop window buttons.

| App | Navigation | Primary actions |
| --- | --- | --- |
| Calendar | Previous, month, next, Today | New event, search |
| Files | Back, forward, path | Search, view |
| Notes | Document title, save state | Format, share |

## Wayland and Rust

For first-party apps, start with a shared Rust client-side header component. Let each app fill navigation and action slots. The component supplies the window controls, focus order, accessible names, drag region and resize edges. Leave room for keyboard focus indicators and test touch targets at 44 logical pixels.

Use xdg-shell for the window. When the compositor advertises xdg-decoration, negotiate the decoration mode before the first buffer and follow the configured mode. In client-side mode draw the full header once. In server-side mode let the compositor draw the frame and keep app-specific controls in an ordinary toolbar. Without decoration negotiation, support client-side frames. Existing third-party apps retain their own toolkit behavior.

Use the input event serial for interactive move and resize requests. Exclude buttons and editable fields from the drag region. Handle maximized, tiled and fullscreen states explicitly. Avoid double borders and duplicate control buttons.

The standard decoration protocol selects who draws the frame. It has no slots for injecting app widgets into a compositor frame. If compositor-drawn extensions become essential, evaluate a small opt-in interface carrying action IDs, labels, icons and state. Keep application code in its own process. Test the shared client component before designing a custom protocol.

References

- [Wayland xdg-shell](https://wayland.app/protocols/xdg-shell)
- [Wayland xdg-decoration](https://wayland.app/protocols/xdg-decoration-unstable-v1)
- [Smithay compositor toolkit](https://docs.rs/smithay/)
- [Smithay client toolkit](https://docs.rs/smithay-client-toolkit/)

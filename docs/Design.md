# Design

Folio should stay readable over any wallpaper and keep out of the way of the programs in it. These rules apply to `apps/desktop/ui/desktop.css` and the templates.

## Windows

![Two overlapping windows and the dock](../previews/floating.png)

![Files in front of two other windows, whose photos show softly through its sidebar](../previews/glass.png)

- The title bar and sidebar are one continuous sheet of translucent glass, without a line or shadow between them. The work surface inside is opaque.
- Glass blurs what is behind it, so that shapes and color come through but text does not. Use `backdrop-filter:blur()` and keep the tint dense enough for a white window behind it.
- Labels and icons on the glass are white. Text on the work surface is dark. Aim for a contrast of at least 4.5 to 1.
- Minimize, maximize and close stay in the same place in every window.
- A title and the empty space beside it move the window. The edges resize it. Buttons and fields keep their own actions.
- A panel from a model waits in the title bar, next to the sign that Folio is watching. Nothing that a model does opens, moves or covers a window.
- Inactive frames are quiet. The active one is dense enough to read over another window.
- Narrow windows hide secondary actions before they hide navigation.

## Dock

One pale capsule floats near the bottom, with wallpaper on every side.

| Position | Contents |
| --- | --- |
| Left | Ask Folio, with the coral bird |
| Middle | Programs, and open windows with a coral dot under the active one |
| Right | Clock. Add Wi-Fi, volume and battery only once they show real state |

Starting programs and arranging windows must never depend on the assistant.

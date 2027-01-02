# Folio

Folio is a desktop in a window. It runs your Linux programs side by side in one place, with a dock, a program launcher, a read-only file browser and an optional assistant that can run on your own machine.

![A terminal in front of Files, with the dock below](previews/floating.png)

It is an early version. It works inside your existing desktop, on Wayland or X11, and does not replace it.

## Install

On Ubuntu 24.04 or later, install Rust with [rustup](https://rustup.rs) and these packages:

```sh
sudo apt install build-essential pkg-config libfontconfig1 libxkbcommon-dev libxkbcommon-x11-0 xkb-data fonts-noto-core xwayland
```

Then build Folio and install it for your user. It appears in your programs menu, and as `~/.local/bin/folio`.

```sh
./packaging/install.sh
```

To make a Debian package instead, run `cargo install cargo-deb`, then `cargo deb --locked -p folio-desktop`.

Folio needs a working graphics driver for Vulkan or OpenGL. `xwayland` is only needed for X11 programs.

## Use it

- **Start a program** from **Programs** in the dock, or press **Ctrl+Alt+Space** anywhere. Type to search and press **Enter**. Programs started inside Folio, such as from a terminal, open there too.
- **Arrange windows** by dragging a title to an edge, a corner or the top. Hold **Shift** to avoid snapping, or press **Escape** to undo the drag. **Tile windows** in the dock tidies up. Below 720 pixels wide, Folio shows one window at a time.
- **Switch windows** with **Alt+Tab**, or **Ctrl+Backquote** if your desktop takes Alt+Tab.
- **Copy and paste** works between programs, Folio and the desktop outside. Between Folio and the outside it carries text only.
- **Browse files** in Files. It never changes anything and hides dotfiles. **+** opens another window.
- **Close Folio** and it asks each program to close in turn, so that you can save.

Folio remembers where each window was and puts it back next time. It does not restart programs by itself.

## Settings

Folio reads `~/.config/folio/config.toml`. [examples/config.toml](examples/config.toml) lists every setting, including programs to start with Folio and the folder for Files.

Set the keyboard layout there if yours is not a US one. Programs inside Folio cannot learn it from the desktop outside.

```toml
startup = ["foot"]

[keyboard]
layout = "de"
```

`folio --help` lists the command line options. To start programs directly, put them last, each after its own `--embed`:

```sh
folio --files --embed foot --embed gedit notes.txt
```

## Let Folio watch a program

Folio can read what a program shows: its text, fields and buttons. Select the eye in the title bar of a window, then **Start watching**. The title bar says **Watching** until you stop. Select it to see what Folio sees, updated as the program changes.

![A list of everything that Folio sees in a small window](previews/watching.png)

- It is off for every program until you turn it on, and off again after the program closes.
- It covers all windows of that program. Folio only reads, and leaves out password fields.
- Nothing is saved. Without a model, nothing is sent anywhere either.

Programs describe themselves through the same service that screen readers use, which needs `at-spi2-core`. Most GTK and Qt programs work, but many terminals say nothing. Chrome and programs built on it share the contents of a window only when started with `--force-renderer-accessibility`. With GTK 4 before 4.18, as in Ubuntu 24.04, Folio skips all single-line fields, because these versions give away hidden passwords.

## Panels from a model

With a model, Folio can add small panels to a window, with notes, fields and calculations. They come in two ways:

- **Ask Folio** in the dock makes the panel that you describe for the window in front.
- **Suggestions** come by themselves for programs that Folio watches, when something in the window has changed and a panel would help.

Either way the panel waits as a button in the title bar. It opens when you select it, and never covers the program by itself.

![A suggestion waiting in the title bar, next to the sign that Folio is watching](previews/suggestion.png)

In a watched window, a panel can show what the program shows and calculate with it. The model designs the panel once. After that Folio keeps the values current by itself, without asking the model again.

![A panel whose values follow the window below it](previews/live.png)

A panel can also offer to fill in a field, set a number or press a button in that window. Folio first shows you exactly what would change, and does nothing until you confirm.

![A review that shows the field, what it says now and what it would say](previews/review.png)

The simplest way to get a model is [Ollama](https://ollama.com), which runs it on your own machine. Name one that you have installed in the settings, or with `--model NAME`:

```toml
[assistant]
model = "qwen3:4b"
```

To use another server with an OpenAI-compatible API, on your computer or elsewhere, set its address too. Put the key in a file that only you can read.

```toml
[assistant]
model = "some-model"
url = "https://models.example.com/v1"
key-file = "~/.config/folio/key"
```

**Folio sends the model** your request, the layout of the panel that is open, and, only for programs it watches, the text that it sees in the window. If the model is not on your computer, that text leaves it, and its owner may charge for each change. Folio names the server before you start watching. What you type into panels, your files and their names are not sent.

Folio checks each answer against [a short list of allowed HTML](docs/HTML.md). A panel cannot act on a program without your review, but a model can be wrong, so check what matters. For suggestions, Folio waits for a pause in the changes, ignores changes that are only in numbers or that the open panel already follows, and leaves at least 15 seconds between two suggestions for a window.

Programs can also [offer their own controls](docs/Interactions.md) to these panels.

## Limits

- Programs draw without the GPU, so games and video are slow.
- Input methods, for example for Japanese, do not reach X11 programs yet.
- Folio shows everything at a scale of 1.
- **Programs are not sandboxed.** They can do whatever you can, as anywhere else on your desktop.

## Develop

`cargo run -p folio-desktop` starts a debug build. See [Contributing](CONTRIBUTING.md) for the checks, [Architecture](docs/Architecture.md) for how it works and [Design](docs/Design.md) for how it should look.

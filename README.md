# waybar-audio-control

A GTK4 Wayland audio control popup for [waybar](https://github.com/Alexays/Waybar), built with [gtk4-layer-shell](https://github.com/wmww/gtk4-layer-shell) and [libpulse](https://www.freedesktop.org/wiki/Software/PulseAudio/).

Displays a popup in the top-right corner of the screen with per-application volume sliders, playback device selection, and input device selection. Dismisses when clicking outside the popup.

## Features

- **Per-application volume control** — streams are grouped by application name so each app gets one slider regardless of how many PulseAudio sink inputs it opens
- **Per-application output routing** — click the arrow next to an app’s slider to fade in its output choices inline. The app’s current output is marked when all its streams share one.
- **Playback device selection** — lists all sinks, marks the current default, click to switch
- **AirPlay groups** — send one app or the default output to multiple AirPlay speakers at once
- **Input device selection** — lists all sources (monitors excluded), marks the current default, click to switch
- **Persistent background process** — the process stays alive and `SIGUSR1` toggles the window, so subsequent clicks are instant
- **Dynamic theming** — reads accent, background, and surface colors from `~/.config/omarchy/current/theme/`
- **Positioned at top-right corner** via `gtk4-layer-shell`
- **Dismisses on click outside** the popup
- **Auto-refreshes** audio state every 2 seconds

## Requirements

- Wayland compositor with [wlr-layer-shell](https://wayland.app/protocols/wlr-layer-shell-unstable-v1) support (Hyprland, Sway, etc.)
- PulseAudio or PipeWire with PulseAudio compatibility layer
- GTK4
- gtk4-layer-shell
- A [Nerd Font](https://www.nerdfonts.com/) for application icons and media control glyphs

## Playing on multiple AirPlay speakers

Your audio server must already expose the speakers as AirPlay (RAOP) sinks and support `module-combine-sink`. When at least two are available:

1. Under **Playback Devices**, expand **Group AirPlay speakers**.
2. Check two or more speakers and click **Create AirPlay Group**.
3. After the next refresh, select **AirPlay Group** as the default output or choose it from an application's output list.

Creating a group doesn't reroute audio by itself. To change the speakers, remove the group and create a new one. The group lasts until you remove it or the audio server restarts. Synchronization depends on the audio server and receivers; speakers may play slightly out of sync.

## Building

```bash
cargo build --release
```

The binary will be at `target/release/audio-control`. Install `pavucontrol` on your `PATH` if you want to open it from the popup.

### Nix

From the repository root (with Nix flakes enabled):

```sh
nix run .              # Try the popup without installing it
nix profile install .  # Install it for your user
```

The package supports x86_64 and aarch64 Linux, installs `audio-control` and includes `pavucontrol`. It does not configure Waybar or an audio server.

For a flake-based NixOS system, add the flake input:

```nix
inputs.waybar-audio-control.url = "github:mattwend/waybar-audio-control";
```

Pass the `inputs` set to your NixOS modules via `specialArgs`, then add this to your configuration and rebuild:

```nix
{ inputs, pkgs, ... }: {
  environment.systemPackages = [
    inputs.waybar-audio-control.packages.${pkgs.stdenv.hostPlatform.system}.default
  ];
}
```

For Home Manager, use the same flake input and package in `home.packages` instead of `environment.systemPackages`. Pass `inputs` through `extraSpecialArgs` (standalone) or `home-manager.extraSpecialArgs` (embedded in NixOS).

Once installed, use `"on-click": "audio-control"` in the [Waybar module](#waybar-integration).

### Custom styling

Add GTK CSS overrides in `$XDG_CONFIG_HOME/waybar-audio-control/style.css` (default: `~/.config/waybar-audio-control/style.css`).

## Waybar Integration

The process persists in the background after first launch and uses a PID file at `/tmp/audio-control.pid` for IPC. Subsequent waybar clicks send `SIGUSR1` to the running process to toggle visibility instead of spawning a new instance.

Add a custom module to your waybar config (`~/.config/waybar/config`):

```json
"custom/audio": {
    "format": "󰕾",
    "on-click": "/path/to/audio-control",
    "tooltip": false
}
```

Add it to your bar's modules:

```json
"modules-right": ["custom/audio", "clock", ...]
```

## Dependencies

| Crate | Version | Purpose |
|---|---|---|
| `gtk4` | 0.9 | UI framework |
| `gtk4-layer-shell` | 0.4 | Wayland layer shell integration |
| `gdk4` | 0.9 | GDK bindings |
| `glib` | 0.20 | GLib utilities |
| `libpulse-binding` | 2.28 | PulseAudio interface |
| `libc` | 0.2 | POSIX signal handling |

## Architecture

```
main.rs   — Entry point; PID file IPC; SIGUSR1 toggle; backdrop + popup window setup
ui.rs     — GTK4 UI layout, layer shell config, CSS theming, all section renderers
audio.rs  — PulseAudio interface (sink inputs, sinks, sources, volume control)
```

**Dismissal mechanism:** A fullscreen transparent backdrop window sits at `Layer::Top`. The popup itself is at `Layer::Overlay` (above everything). Clicking outside the popup hits the backdrop, which hides both windows. `Alt+F4` / compositor close requests are intercepted and treated as hide instead of quit.

**Grouping:** Multiple PulseAudio sink inputs from the same application (e.g. a browser with several audio tabs) are collapsed into a single volume slider. Moving the slider sets volume on all of that app's underlying sink inputs simultaneously.

## License

MIT

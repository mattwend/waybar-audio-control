# waybar-audio-control

An [egui](https://www.egui.rs/) audio popup for [Waybar](https://github.com/Alexays/Waybar). Change application volumes, choose playback devices and select a microphone without leaving the bar.

## Playing on AirPlay speakers

Under **Playback devices**, click a speaker to play there. Click another to add it. Click a checked speaker to remove it, or select a local output to leave AirPlay. The last speaker stays selected until you choose a different output.

To change just one app, click the output beside its name. The same picker opens below its volume slider and stays open as you select rooms. Other apps can keep playing elsewhere. Changing the system default follows your audio server’s policy for existing streams.

One speaker uses a direct connection. For multiple speakers, the popup creates or reuses a combined output in the background. It removes unused combinations when they are no longer the default or used by an app. If adding a speaker fails, the popup shows the actual selection and offers to play on the new speaker alone. Synchronization depends on the server and receivers; speakers may play slightly out of sync.

## Features

- One volume slider per application, including apps with multiple audio streams
- Independent output selection for each app and the system default
- Input device selection without loopback monitors
- Instant reopening via a resident process and session-bus activation
- Top-right Wayland popup; click outside or press Escape to dismiss
- Omarchy theme colors and a shortcut to `pavucontrol`
- Immediate selection feedback and a refresh every two seconds while open

## Requirements

- Wayland compositor with [wlr-layer-shell](https://wayland.app/protocols/wlr-layer-shell-unstable-v1) support (Hyprland, Sway, etc.)
- PulseAudio or PipeWire with its PulseAudio compatibility layer
- For AirPlay, the server must already expose RAOP sinks. Playing on several speakers at once requires `module-combine-sink`.
- GTK4, gtk4-layer-shell, EGL/OpenGL and libpulse development libraries for building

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

The egui controls use `foreground` and `background` from `$XDG_CONFIG_HOME/omarchy/current/theme/waybar.css` and `accent` from `colors.toml` in that directory. The default configuration directory is `~/.config`. GTK CSS in `waybar-audio-control/style.css` applies only to the host window and backdrop, not to the egui controls.

## Waybar Integration

Run `audio-control` again to toggle the popup. GTK forwards subsequent invocations to the running instance over the session bus.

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

## Architecture

- `src/main.rs` — session-bus activation, toggling, backdrop and dismissal
- `src/host.rs` — GTK4 layer-shell placement, input events and the egui_glow renderer
- `src/ui.rs` — egui controls, theme, pending selections and inline feedback
- `src/routing.rs` — selection rules and mapping physical speakers to shared destinations
- `src/audio.rs` — libpulse worker, stream moves, volume, verification and cleanup

Run `cargo test` for routing and headless egui interaction tests. They do not need a compositor, audio server or speakers.

## License

MIT

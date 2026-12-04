# CLAUDE.md

Rust desktop app controlling Soundcore devices on Linux. Read README.md first.

## Layout

- `src/catalog.rs` — model ↔ Bluetooth name table. Must list every `openscq30_lib::DeviceModel` (test enforces).
- `src/daemon/` — tray service: `manager.rs` (scan, detect, connect, reconnect, commands), `bluez.rs` (connected
  devices over system D-Bus), `service.rs` (session D-Bus API), `tray.rs` (ksni), `notify.rs`.
- `src/gui/` — egui client of the daemon: `client.rs` (D-Bus), `header.rs`, `pages/` (tabs, curated Sound page),
  `settings.rs` (widget for every `Setting` variant), `devices.rs` (device switcher, model picker),
  `images.rs` (bundled photos in `assets/devices/`, user override in `~/.config/soundcore-control/devices/`).
  `widgets.rs` holds the shared components (label, caption, title, button, primary_button, segmented, input,
  dropdown, slider, toggle); use them instead of raw egui widgets so heights and styling stay consistent.
- `src/gui/hearing/` — hearing test wizard in the Equalizer tab: `audiogram.rs` (ascending-level test, gains, save
  changes), `tone.rs` (pulsed one-ear sine through `pw-cat`).
- `src/control.rs` — CLI setting commands: id aliases, text → `Value`, next value for `cycle`, listing.
- `src/config.rs` — user settings in `~/.config/soundcore-control/config.json`, owned by the daemon (`SetConfig`),
  published in `DaemonState.automation`. `daemon/meeting.rs` watches `pw-dump --monitor` for microphone recordings and
  switches the ambient mode during calls; `manager::publish` keeps `automation` intact.
- `src/daemon/translate/` — live translation: `audio.rs` routes apps through a `pw-loopback` virtual sink (default
  while translating, restored on drop), captures its monitor and plays the translation on the real output;
  `gemini.rs` is the Gemini Live Translate WebSocket (`gemini-4-live-translate`). Connects before rerouting audio.
  Key in `~/.config/soundcore-control/gemini-api-key` (`src/translation.rs`), never in D-Bus state. On/off is the
  `SetTranslating` D-Bus call; status in `DaemonState.translation`. Live test:
  `GEMINI_TEST_KEY=… GEMINI_TEST_AUDIO=… cargo test translates_speech -- --ignored`.
- `src/visibility.rs` — which sound-mode controls apply to the active ambient/noise canceling mode (GUI and tray).
- `src/state.rs` — `DaemonState`, serialized as JSON over D-Bus. `src/battery.rs` — battery parsing, labels and
  low-battery alerts. `src/history.rs` — battery log (`~/.local/share/soundcore-control/battery.jsonl`, 7 days),
  written by `daemon/battery_log.rs` (not in demo mode) and charted in the About tab (`gui/pages/battery.rs`).
- `src/window.rs` — single window instance, respawning self.
- `src/autostart.rs` — start at login: the package ships `/etc/xdg/autostart/soundcore-control-daemon.desktop`;
  turning it off writes a `Hidden=true` entry in `~/.config/autostart`.
- Packaging: `cargo deb` (`[package.metadata.deb]` in Cargo.toml) installs `/usr/bin/soundcore-control`, the
  launcher, the icon and the autostart entry from `packaging/`. Logo: `packaging/soundcore-control.svg`;
  `assets/icon.png` (window icon) is `rsvg-convert -w 256 -h 256` of it, re-render after editing the SVG.
- `src/update.rs` — latest GitHub release, SHA-256-verified `.deb` installed with `pkexec apt-get install`;
  `gui/update.rs` is the version card in About (check, update, restart, start at login).
- `vendor/ksni` — ksni 0.3.6 patched with `Tray::label()` → `XAyatanaLabel` + `XAyatanaNewLabel`. Do not format or
  refactor it.

## Rules

- Keep comments minimal; explain only non-obvious invariants.
- Never put real MAC addresses, serials or personal data in code, tests or docs. Screenshots of a real device must
  not show the About tab or the dual connection device list.
- openscq30-lib can panic on writes a model does not support; writes go through `manager::apply` (catch_unwind).
- UI must stay generic: render from the categories/settings the device reports; curated views fall back to the
  generic renderer.
- The daemon is the only process talking to the device. The GUI never connects over RFCOMM.

## Verify

```bash
cargo fmt --all -- --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --all-targets --locked
cargo run -- daemon --demo A3954   # any model code from `cargo run -- models`
cargo run
```

Visual checks: run a nested `gnome-shell --headless --wayland --virtual-monitor` inside `dbus-run-session` with
`ubuntu-appindicators@ubuntu.com` enabled, then screenshot via `org.gnome.Shell.Screenshot`.

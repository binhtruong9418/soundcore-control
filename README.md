
# Soundcore Control
<img src="packaging/soundcore-control.svg" alt="" width="96" align="right">


Linux desktop controller for Soundcore earbuds, headphones and speakers. It shows the battery of each earbud
(and the case, when the device reports it) next to the tray icon in the top bar, and gives you a full settings
window: ambient sound / noise canceling, equalizer with custom profiles, button gestures, and every other
setting the device exposes.

Built in Rust with [egui](https://github.com/emilk/egui) on top of
[openscq30-lib](https://github.com/Oppzippy/OpenSCQ30), which implements the Soundcore Bluetooth protocol.

Author: [binhtruong9418](https://github.com/binhtruong9418)

## Screenshots

Soundcore R50i NC, battery in the top bar:

![Top bar](docs/screenshots/r50i-nc-topbar.png)

| Sound | Equalizer | Controls |
| --- | --- | --- |
| ![Sound](docs/screenshots/r50i-nc-sound.png) | ![Equalizer](docs/screenshots/r50i-nc-equalizer.png) | ![Controls](docs/screenshots/r50i-nc-controls.png) |

## Features

- **Top bar battery**: `L70 R60` next to the tray icon, `⚡` while charging, `C80` for the case, `80%` for headphones.
- **Hearing test** (Equalizer tab): beeps in each ear at every equalizer band find the quietest level you hear.
  Compared with normal hearing (ISO 226), bands you hear less are raised and bands you hear better are lowered, by
  half the difference and at most 6 dB, and the result is applied as a new custom equalizer profile. Per-ear results
  stay on this computer (`~/.local/share/soundcore-control/hearing.jsonl`), with a note when the ears differ by 15 dB
  or more. A personalization, not a medical test. Plays through PipeWire (`pw-cat`).
- **Meeting mode** (opt-in, Settings → Automation): while an app records from a microphone, such as a video call,
  the earbuds switch to noise canceling (or the mode you pick) and switch back afterwards. Recording the sound you are
  playing, as screen recorders do, does not count. Needs PipeWire (`pw-dump`). Tools that keep the microphone open
  all the time, such as noise suppression filters, make every moment look like a call.
- **Live translation** (Settings → Live translation, or the tray): speech from apps playing on the computer, such
  as a YouTube video or a call, is translated by Google's Gemini Live Translate and read in your ear in Vietnamese or
  another language, while the original plays quieter (0–40 %). Needs a Gemini API key; the free key from
  [AI Studio](https://aistudio.google.com/apikey) works, but Google may then use the audio to improve its products.
  The key stays in `~/.config/soundcore-control/gemini-api-key`. Translation lags the speaker by a second or two.
- **Battery care**: a notification when an earbud drops to 20 % and again at 10 % (not while a bud rests in the
  case), a 24-hour battery chart and an estimate of the time left in the About tab. Readings stay on your computer
  (`~/.local/share/soundcore-control/battery.jsonl`, last 7 days).
- **Tray menu**: battery summary, quick switches for sound mode, noise canceling mode and level, equalizer preset and
  custom profile (only the ones that apply right now), reconnect, disconnect, open window, quit.
- **Notifications** when a device connects, with its battery levels.
- **Always-on tray service**: detects the device as soon as it connects in Bluetooth settings, reconnects with
  backoff after drops or timeouts, and can be started at login.
- **Settings window**
  - Header with a product photo (bundled for some models, or your own) or a drawn illustration per part
    (left/right bud, case, headphones), plus battery gauges.
  - Sound: ambient mode cards; only the controls for the active mode are shown (manual/adaptive/multi-scene noise
    canceling, transparency, wind noise, …).
  - Equalizer: presets, live curve, per-band sliders (sent when you release a slider), custom profiles
    (save/load/delete), import/export.
  - Controls: button gestures, ambient mode cycle, reset to defaults.
  - Settings: auto power off, touch tone, low battery prompt, gaming mode, surround, dual connections, alarms,
    lights, … whatever the model supports.
  - About: firmware, serial numbers, and a model picker to correct detection.
  - Several Soundcore devices connected at once: switch between them from the window.
- **CLI**: change any setting from the terminal or a keyboard shortcut (`set`, `cycle`, `get`, `settings`), plus
  `status`, `models`, `autostart` and a demo mode that simulates any supported model.

## Supported devices

Every model supported by openscq30-lib v2.13.0. Detection uses, in order: the model you picked before, the
Bluetooth name, then — for a device that advertises the Soundcore service under an unknown name — a model
picker in the window.

| Model | Names |
| --- | --- |
| A3004 | Q20i |
| A3005 | Q11i |
| A3027 | Life Q35 |
| A3028 | Life Q30 / Q30 |
| A3029 | Life Tune |
| A3030 | Life Tune Pro |
| A3031 | Vortex |
| A3033 | Life 2 Neo |
| A3035 | Space One |
| A3040 | Space Q45 |
| A3062 | Space One Pro |
| A3116 | Motion+ |
| A3330 | C30i |
| A3388 | AeroClip |
| A3876 | V20i |
| A3909 | Liberty 2 Pro |
| A3926 | Life Dot 2S |
| A3930 | Liberty 2 Pro+ |
| A3931 | Life Dot 2 NC |
| A3933 | Life Note 3 |
| A3935 | Life A2 NC |
| A3936 | Space A40 |
| A3939 | Life P3 |
| A3944 | Life P2 Mini |
| A3945 | Life Note 3S |
| A3947 | Liberty 4 NC |
| A3948 | A20i |
| A3949 | P20i / P25i / R50i |
| A3951 | Liberty Air 2 Pro |
| A3952 | Liberty 3 Pro |
| A3953 | Liberty 4 |
| A3954 | Liberty 4 Pro |
| A3955 | P40i |
| A3957 | Liberty 5 |
| A3959 | R50i NC / P30i |
| A3968 | Sport X20 |
| D1101 | C50i |
| D1202 | P31i |
| D1202C | R60i NC |
| D1301 | Sleep A30 |

Tested on hardware: Soundcore R50i NC (A3959). Other models use the same library code and are exercised against
openscq30's simulated devices in the test suite; please open an issue if yours misbehaves.

## Install

### Debian / Ubuntu package

Download `soundcore-control_<version>-1_amd64.deb` from the
[releases](https://github.com/binhtruong9418/soundcore-control/releases), then:

```bash
sudo apt install ./soundcore-control_*_amd64.deb
```

Open **Soundcore Control** from the applications menu. The tray service starts at every login; turn that off in
About → **Start at login** (or `soundcore-control autostart off`). Remove with `sudo apt remove soundcore-control`.

To update, open About → **Check for updates** → **Update** (asks for your password), then **Restart**. The package
is downloaded from GitHub and checked against its published SHA-256 before apt installs it.

### From source

Requirements: Rust 1.88+, `libdbus-1-dev`, `pkg-config`, BlueZ.

```bash
git clone https://github.com/binhtruong9418/soundcore-control.git
cd soundcore-control
./install.sh            # installs to ~/.local and enables the systemd --user tray service
./install.sh uninstall
```

The top bar text needs a StatusNotifierItem host with Ayatana label support, for example Ubuntu's AppIndicator
extension (enabled by default on Ubuntu) or `gnome-shell-extension-appindicator`.

## Usage

```text
soundcore-control                    open the window
soundcore-control daemon             run the tray service
soundcore-control daemon --demo A3954  simulate a model (no Bluetooth needed)
soundcore-control status [--json]    print connection and battery state
soundcore-control settings [--json]  list the device's settings, values and accepted input
soundcore-control get SETTING        print one setting
soundcore-control set SETTING VALUE  change a setting
soundcore-control cycle SETTING      switch a setting to its next option
soundcore-control models             list supported models
soundcore-control translate on|off|toggle  live translation of the computer's audio
soundcore-control autostart on|off   start the tray service at login (.deb install)
```

### Changing settings from the command line

Settings and values come from the connected device; `soundcore-control settings` shows what it accepts. Ids work in
any spelling (`touch-tone`, `TouchTone`), and these shortcuts are available:

| Shortcut | Setting | Example |
|---|---|---|
| `ambient` | Ambient sound mode | `set ambient transparency`, `cycle ambient` |
| `nc-mode` | Noise canceling mode | `set nc-mode adaptive` |
| `nc-level` | Manual noise canceling level | `set nc-level 3`, `cycle nc-level` |
| `eq` | Equalizer preset | `set eq "Soundcore Signature"`, `set eq custom` |
| `profile` | Custom equalizer profile | `set profile "My profile"` |

Toggles take `on`, `off` or `toggle`. The equalizer takes comma-separated gains in dB after switching to the custom
preset (`set eq custom`, then `set volume-adjustments 2,1.5,0,0,0,0,1,2`). `cycle` steps through the options of a
setting, wrapping around at the end; `cycle ambient` skips the sound modes the earbuds leave out of their button cycle.

To switch modes with a key, open Settings → Keyboard → Keyboard Shortcuts → Custom Shortcuts, add one with the
command `soundcore-control cycle ambient` and assign a key
such as Super+N.

`SOUNDCORE_CONTROL_MAC` picks the preferred device when several are connected. `RUST_LOG=soundcore_control=debug`
enables debug logs.

### Device photo

Images are bundled for R50i NC/P30i, Liberty 4 Pro, Life Q30, P20i/R50i, R60i NC and Space One Pro. For any other model, save a
transparent PNG as `~/.config/soundcore-control/devices/<MODEL>.png` (model code from `soundcore-control models`,
e.g. `A3959.png` for the R50i NC) and reopen the window.

## How it works

```text
 BlueZ ──► daemon (tray service) ──D-Bus──► settings window
           ├─ manager: scan, detect model, connect via openscq30-lib, reconnect
           ├─ tray (ksni + Ayatana label), notifications
           └─ io.github.binhtruong9418.SoundcoreControl1: State / SetSettings / SelectDevice / SetModel / …
```

The daemon owns the single RFCOMM connection; the window is a client, so closing it keeps the tray running.
Settings and custom equalizer profiles are stored by openscq30-lib in
`~/.local/share/soundcore-control/openscq30.sqlite`.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo run -- daemon --demo A3959 & cargo run
```

Adding a model after bumping openscq30-lib: add it to `src/catalog.rs`. The `covers_every_supported_model` test
fails until every `DeviceModel` is listed, and `connects_to_every_catalog_model` connects to each simulated device.

Releases: bump `version` in `Cargo.toml`, then push a tag `vX.Y.Z`; the workflow tests, builds the `.deb` with `cargo deb` and
publishes the release.

## Credits

- [OpenSCQ30](https://github.com/Oppzippy/OpenSCQ30) by Oppzippy (GPL-3.0) — device protocol and settings.
- [ksni](https://github.com/iovxw/ksni) (Unlicense) — vendored in `vendor/ksni` with Ayatana label support
  (`XAyatanaLabel`), used for the top bar text.
- Product photos in `assets/devices/` are Anker marketing images and remain the property of Anker Innovations,
  except `r50i-nc.png`, an original illustration drawn for this project (`assets/devices/src/r50i-nc.svg`).

Soundcore is a trademark of Anker Innovations. This project is not affiliated with Anker.

## License

GPL-3.0-or-later, see [LICENSE](LICENSE).

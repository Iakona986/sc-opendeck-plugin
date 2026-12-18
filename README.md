# SC OpenDeck (`sc-opendeck-plugin`)

> **This project is unofficial and independent. It is neither endorsed nor supported by Roberts Space Industries or Cloud Imperium Games.**

SC OpenDeck is a native Linux / [OpenDeck](https://github.com/nekename/OpenDeck) telemetry and control plugin for **Star Citizen**, forked from Cloud Imperium Games' [`cig-oss/sc-stardeck-plugin`](https://github.com/cig-oss/sc-stardeck-plugin) (see [CHANGES.md](CHANGES.md)).

Keys display live ship and character telemetry from the running game (speed, altitude, fuel, shields, CrimeStat, modes, missions, navigation, and annunciators), and button presses or Stream Deck + dial actions send allowlisted game commands directly to Star Citizen's local gRPC telemetry service — no keyboard-macro injection required.

## Artwork & Action Icons (Read First)

To comply with Section 3 of the [Star Citizen Developer Terms and Licence](LICENSE) and [TRADEMARKS.md](TRADEMARKS.md), **this repository contains no Cloud Imperium Games artwork, action icons, manufacturer logos, StarDeck brand art, or CIG proprietary fonts**.

Out of the box, SC OpenDeck renders clean text-labeled and original geometric fallback tiles. Locally supplied icons, if present, are loaded at runtime from untracked paths and are never redistributed by this repository.

## Requirements

- **Linux** with [OpenDeck](https://github.com/nekename/OpenDeck) (native package recommended over Flatpak)
- A **Star Citizen** build with the local Game Telemetry service enabled:
  - In-game: **Options → Comms, FOIP, VR & Head Tracking** → enable **Game Telemetry** and **Game Telemetry Actions**
  - Or add to `user.cfg` in your Star Citizen channel folder:
    ```ini
    server.game.telemetry.enabled = 1
    server.game.telemetry.trigger.actions.enabled = 1
    ```
  - Optional for FPS gauges: `server.game.telemetry.debug.displayinfo = 1`
- A **telemetry passphrase**, normally read automatically from a running Star Citizen process (including Wine/Proton/LUG Helper/Lutris prefixes) or the paths listed under [Linux & OpenDeck Notes](#linux--opendeck-notes). You can also copy it from **Options → Comms** in-game and paste it into **Global Plugin Settings** on any SC OpenDeck key in OpenDeck.

## Linux & OpenDeck Notes

- **Passphrase auto-discovery:** The plugin reads `GameTelemetryPassphrase` from the game's `USER/Client/*/Profiles/default/attributes.xml`. On Linux it checks, in order:
  1. `SC_INSTALL_ROOT` if set. It may point at a channel root (`.../StarCitizen/LIVE`), a `StarCitizen` directory containing `LIVE`/`PTU`/`EPTU`, or a Wine prefix root (which expands to `drive_c/Program Files/Roberts Space Industries/StarCitizen/{LIVE,PTU,EPTU}`).
  2. A running game process. It matches `StarCitizen.exe`, `StarCitizenDev.exe`, or Linux's 15-byte truncated `StarCitizenDev.` and resolves the channel root from the process command line (translating `C:\...` through `WINEPREFIX` or `STEAM_COMPAT_DATA_PATH/pfx`, and `Z:\...` to `/`) or its working directory. Candidate roots must contain `USER` or `Bin64`.
  3. Standard prefixes: `$WINEPREFIX` (if set), `~/Games/star-citizen` (LUG Helper/Lutris), and `~/.wine`, each at `drive_c/Program Files/Roberts Space Industries/StarCitizen/{LIVE,PTU,EPTU}`.
  - If none yields a profile, enter the passphrase manually under **Global Plugin Settings**.
- **Logging:** On Linux, plugin log lines are sent both to OpenDeck (`logMessage`) and to `stderr`, which OpenDeck captures in `~/.local/share/opendeck/logs/plugins/org.sc-opendeck.plugin.sdPlugin.log`. `SC_STREAMDECK_LOG` also configures `tracing` output (default `sc_telemetry_client=info,warn`, so telemetry connection/authentication diagnostics are kept and written to `stderr`). The passphrase is never logged.
- **OpenDeck image paths:** OpenDeck's `setImage` appends `.png`/`@2x.png` to non-`data:` image paths. In OpenDeck mode the plugin strips trailing `.png` from local bundle paths (for example `imgs/ann/pwr_off_steady.png` is sent as `imgs/ann/pwr_off_steady`) so OpenDeck resolves the file instead of looking for `foo.png.png`.
- **Automatic profile switching:** On Linux (or when `SC_OPENDECK_CLI` is set) the plugin switches pages through OpenDeck's CLI instead of Elgato's `switchToProfile` websocket event. It runs `opendeck --process-message` asynchronously with a JSON message of the form `{"event":"switchProfile","device":"<device id>","profile":"SC OpenDeck Plus/Flight"}`, logging failures without stopping. `SC_OPENDECK_CLI` may optionally name the CLI executable (default `opendeck`); a truthy marker (`1`, `true`, `yes`, `on`) selects the default binary. Set the device name and page profiles in OpenDeck to match the generated names (`SC OpenDeck <deck>/<page>`).

## Build From Source (Linux Native)

Requires **Rust 1.95+**, **`protoc`** (`protobuf-compiler`), and a C compiler (for FreeType key-art rendering in `xtask`):

```bash
cargo xtask generate || true            # writes manifest.json; expects art next
cargo xtask placeholder-art             # draws placeholder key tiles
cargo xtask brand-art                   # draws original SC OpenDeck brand/category/Game tiles
cargo xtask ann-art                     # draws annunciator frames
cargo xtask asset-art                   # draws clean text/fallback action & state tiles
cargo xtask generate                    # regenerates manifest.json, PI tables & icons
cargo build --release -p sc-streamdeck  # builds target/release/sc-streamdeck
```

To test the plugin in a browser without physical hardware:
```bash
./deckview.sh
```

## Privacy, Limitations & Support

- **Local-only data:** SC OpenDeck connects only to Star Citizen's local loopback telemetry service (`127.0.0.1:2942`). It uses no external server, collects no analytics, keeps no telemetry history on disk, and never logs your telemetry passphrase.
- **Player-initiated control:** Every gameplay action is initiated deliberately by a player pressing a key or turning/pushing a dial. Automatic display updates never trigger gameplay actions.
- **Settings storage:** OpenDeck stores your key and plugin settings (including your passphrase) locally in OpenDeck's configuration directory. Remove the plugin in OpenDeck to delete them.
- **Current limitations:**
  - Keyboard shortcut overrides (`enigo`) are Windows-only and disabled on Linux.
  - Bundled `.streamDeckProfile` imports are not natively supported by OpenDeck yet; create the matching `SC OpenDeck <deck>` profiles and pages in OpenDeck manually. Automatic page switching works through `opendeck --process-message` when the profiles/pages exist with those names (see [Linux & OpenDeck Notes](#linux--opendeck-notes)).
- **Support & privacy:** Open an issue in this project's issue tracker (never post your telemetry passphrase in an issue).

## License & Notices

- **Code:** Licensed under the **Star Citizen Developer Terms and Licence** — see [LICENSE](LICENSE) and [NOTICE](NOTICE). Free, non-commercial Star Citizen projects only.
- **Modifications:** Every change made relative to upstream `cig-oss/sc-stardeck-plugin` is documented in [CHANGES.md](CHANGES.md).
- **Trademarks:** Star Citizen, Roberts Space Industries, Cloud Imperium, and StarDeck are trademarks of Cloud Imperium Games — see [TRADEMARKS.md](TRADEMARKS.md).
- **Third-party fonts & crates:** See [NOTICE](NOTICE), [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md), and [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).

# Changes from Upstream (`cig-oss/sc-stardeck-plugin`)

This project (`sc-opendeck-plugin` / **SC OpenDeck**) is an unofficial, independent fork of Cloud Imperium Games' [`cig-oss/sc-stardeck-plugin`](https://github.com/cig-oss/sc-stardeck-plugin) (v1.0.1, commit `8e7c47f`), adapted for Linux and [OpenDeck](https://github.com/nekename/OpenDeck) and stripped of all CIG artwork and trademarked branding to comply with `LICENSE` Section 3 and `TRADEMARKS.md`.

## Summary of Modifications

1. **Removed all CIG artwork, brand assets, and proprietary font** (per `LICENSE` Section 3 and CIG's Asset License):
   - Removed `tools/sc-icons/**` (all Star Citizen UI action icons and ship manufacturers' logos).
   - Removed `tools/brand/stardeck_emblem.svg` and `com.cloudimperiumgames.stardeck.sdPlugin/imgs/*.png` (StarDeck brand art).
   - Removed `crates/sc-streamdeck/assets/fonts/CIGGEOCON.otf` (CIG HUD digit font); `Face::Geocon` in `crates/sc-streamdeck/src/render/font.rs` now maps to the bundled SIL OFL 1.1 `Orbitron-Medium.ttf`, and the `CIG HUD (GEOCON)` dropdown option was removed from `propertyinspector/pi.html`.
   - Removed `crates/sc-streamdeck/assets/fonts/AudimatMono-{Regular,Bold}.ttf` and `LICENSES/LicenseRef-AudimatMono.txt` (unconfirmed third-party font license); `Face::Mono` and `Face::MonoLight` map to the bundled SIL OFL 1.1 `Electrolize-Regular.ttf`, and the Audimat Mono dropdown options were removed from `propertyinspector/pi.html`.
   - Removed `crates/sc-streamdeck/tests/golden/**` (golden renders derived from CIG icons/font) and `LICENSES/LicenseRef-CIG-Assets.txt`.
   - Removed upstream `CLA.md` (not applicable to this independent fork).
   - Added `tools/sc-icons/` and `org.sc-opendeck.plugin.sdPlugin/imgs/` to `.gitignore` so locally restored icons cannot be committed accidentally.

2. **Replaced compile-time CIG art embeds with original geometric fallbacks and optional local icon loading:**
   - Added original open-source geometric brand emblem at `tools/brand/emblem.svg`.
   - Updated `crates/sc-streamdeck/src/keys/game/key.rs`, `ship.rs`, `pilot.rs`, and `render/meter/icon.rs` to use clean original geometric SVG fallbacks instead of `include_str!` into `tools/sc-icons/` or `stardeck_emblem.svg`.
   - Updated `crates/sc-streamdeck/src/keys/ship/maker.rs` to load ship manufacturer logos optionally at runtime from `<plugin_dir>/imgs/icons/11-makers/` (or `sc-icons/11-makers/`) if supplied locally by the user, falling back cleanly to text manufacturer codes when absent.
   - Updated `xtask` (`brand_art.rs`, `action_icons.rs`, `assets.rs`, `folder_art.rs`) to build cleanly without `tools/sc-icons/` while automatically incorporating icons if a user supplies them locally.

3. **Renamed plugin identity & added native Linux / OpenDeck manifest support** (per `TRADEMARKS.md`):
   - Renamed plugin bundle directory from `com.cloudimperiumgames.stardeck.sdPlugin` to `org.sc-opendeck.plugin.sdPlugin`.
   - Updated plugin UUID (`org.sc-opendeck.plugin`), display name (`SC OpenDeck`), category (`SC OpenDeck`), author (`SC OpenDeck Contributors`), profile names (`SC OpenDeck <model>`), Property Inspector title/action UUIDs, and `layouts/instruments.json`.
   - Added `"linux"` to manifest `OS`, `CodePathLin: "sc-streamdeck"`, and `ApplicationsToMonitor.linux: ["StarCitizen.exe"]` in `xtask/src/manifest.rs`.

4. **Documentation:**
   - Updated `README.md`, `NOTICE`, and `REUSE.toml` to identify this unofficial fork and reflect the removed assets.

5. **Linux & OpenDeck compatibility:**
   - Added Linux passphrase discovery in `crates/sc-streamdeck/src/game_install.rs`: `SC_INSTALL_ROOT` overrides (channel root, `StarCitizen` parent, or Wine prefix), Wine/Proton process discovery from `name`/`cmd`/`cwd`/`environ` (`WINEPREFIX`, `STEAM_COMPAT_DATA_PATH`) with `C:\`/`Z:\` path translation, validation against Wine loader directories, and default roots for `$WINEPREFIX`, `~/Games/star-citizen`, and `~/.wine`.
   - Updated `crates/sc-streamdeck/src/game_process.rs` so `is_game()` matches the Linux 15-byte truncated `StarCitizenDev.` process name.
   - Added `tracing-subscriber` initialization in `crates/sc-streamdeck/src/main.rs` filtered by `SC_STREAMDECK_LOG` (default `sc_telemetry_client=info,warn`) and mirrored `Logger` lines to `stderr` on non-Windows platforms in `crates/sc-streamdeck/src/log.rs`, so OpenDeck captures them in its plugin log file without logging passphrases.
   - Normalized `setImage` `ImageSource::Path` values for OpenDeck in `crates/sc-streamdeck/src/outbound.rs` and `deck.rs` by stripping trailing `.png`, avoiding OpenDeck's `convert_icon()` double-extension bug.
   - Added OpenDeck CLI profile switching in `crates/sc-streamdeck/src/profiles.rs` and `deck.rs`: on Linux or when `SC_OPENDECK_CLI` is set, profile/page pairs become `SC OpenDeck <deck>/<page>` and are sent asynchronously through `opendeck --process-message` with a `switchProfile` JSON message; Elgato builds keep using `Outbound::SwitchToProfile`.

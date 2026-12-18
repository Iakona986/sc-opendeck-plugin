<!--
SPDX-FileCopyrightText: Cloud Imperium Games

SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms
-->

# Importing `.streamDeckProfile` bundles into OpenDeck

`scripts/import-opendeck-profiles.py` converts the Elgato `.streamDeckProfile` bundles shipped by
SC OpenDeck into native OpenDeck profile JSON. It is a standalone Python 3 standard-library tool;
it does not modify the plugin manifest and does not require OpenDeck or Elgato software to run.

The converter is written against OpenDeck **v2.14.3** (`src-tauri/src/shared.rs`,
`src-tauri/src/store/simplified_profile.rs`, `src-tauri/src/store/profiles.rs`,
`src-tauri/src/store/mod.rs`, and `src-tauri/src/plugins/mod.rs`).

## Quick start

From the repository root, build the placeholder assets and generated bundles first:

```sh
cargo xtask placeholder-art
cargo xtask brand-art
cargo xtask ann-art
cargo xtask asset-art
cargo xtask generate
```

The generated `org.sc-opendeck.plugin.sdPlugin/` artifacts are gitignored, so each checkout builds
them locally. Then list the device IDs OpenDeck has created and import into one of them:

```sh
# Lists directories under <config>/profiles/ and how many profile pages each holds
python3 scripts/import-opendeck-profiles.py --list-devices

# Convert every profile bundle in the installed plugin directory
python3 scripts/import-opendeck-profiles.py --device sd-ABC123
```

`--device` is required: if it is omitted the converter prints the discovered device IDs and exits
with status `2`, so an import never guesses which deck should receive profiles.

### Sources

| Invocation | Source |
| --- | --- |
| neither `--profile` nor `--plugin-dir` | Auto-detects the installed `org.sc-opendeck.plugin.sdPlugin` under `<config>/plugins/`, then falls back to the repository checkout's `org.sc-opendeck.plugin.sdPlugin/`. Requires `manifest.json` and `profiles/*.streamDeckProfile`. |
| `--plugin-dir DIR` | Converts every `DIR/profiles/*.streamDeckProfile` bundle using `DIR/manifest.json`. |
| `--profile FILE` | Converts just that bundle. If `--plugin-dir` is omitted, the plugin directory is inferred from `FILE`'s parent (`profiles/..`), the bundle's `InstalledByPluginUUID`, or the standard installed locations. |

### OpenDeck config directory

`--opendeck-config DIR` overrides auto-detection. Without it the converter checks, in order:

1. The Flatpak config at `~/.var/app/me.amankhanna.opendeck/config/opendeck` when running inside
   Flatpak (`FLATPAK_ID` set or `container=flatpak`).
2. `$XDG_CONFIG_HOME/opendeck` (defaults to `~/.config/opendeck`).
3. The Flatpak config path as a fallback when it is the only one that exists.

The chosen config directory is always printed by `--list-devices` and by the missing-`--device`
listing.

### Flags

| Flag | Behavior |
| --- | --- |
| `--device DEVICE_ID` | Target OpenDeck device directory (`<config>/profiles/<DEVICE_ID>/`). |
| `--list-devices` | Print discovered device IDs and page counts, then exit `0`. |
| `--plugin-dir DIR` | Use an explicit plugin bundle directory. |
| `--profile FILE` | Convert a single `.streamDeckProfile`. |
| `--opendeck-config DIR` | Override the OpenDeck config directory. |
| `--dry-run` | Convert and schema-validate everything in memory; write no JSON and extract no images. |
| `--force` | Overwrite existing profile JSON and extracted images. Without it, existing pages are skipped and left byte-for-byte untouched. |
| `--rows`, `--columns`, `--encoders`, `--touchpoints`, `--infobars` | Override the inferred device geometry. Keys/dials that do not fit still fail with a clear error. |

Exit codes: `0` on success, `1` for conversion or schema errors, `2` for usage errors such as a
missing/invalid device ID. Warnings (for example an action missing from the plugin manifest) go to
stderr and do not fail the run.

## Output layout and OpenDeck schema alignment

For a bundle whose top-level manifest `Name` is `SC OpenDeck Plus` and whose main page names are
`Flight`, `On Foot`, …, the converter writes:

```text
<config>/profiles/<DEVICE_ID>/SC OpenDeck Plus/Flight.json
<config>/profiles/<DEVICE_ID>/SC OpenDeck Plus/On Foot.json
...
```

OpenDeck's `get_device_profiles` derives profile IDs from that two-level directory layout, so each
file's ID is `<profile>/<page>` — for example `SC OpenDeck Plus/Flight`. This is exactly the string
`crates/sc-streamdeck/src/profiles.rs::opendeck_profile_id` produces (it joins
`DECK_PROFILES[].name` and `DECK_PROFILES[].pages[page]` with `/`), so the automatic OpenDeck CLI
profile switcher selects the imported pages without renaming. Every plugin placement's `Settings`
is preserved verbatim, including SC OpenDeck's `sd_page` (zero-based page index) and `sd_profile`
(profile name).

### `DiskProfile` (on-disk format)

OpenDeck's on-disk profile is **not** the in-memory `Profile` type. `simplified_profile.rs` defines
the serialised `DiskProfile`:

```json
{
  "keys": [null | DiskActionInstance, ...],
  "sliders": [null | DiskActionInstance, ...],
  "infobars": [null | DiskActionInstance, ...]
}
```

The converter emits all three fields, in that order, with fixed-length slot arrays:

* `keys` has `rows * columns + touchpoints` slots; keypad position `"col,row"` maps to
  `row * columns + col`. Slots without an action are `null`.
* `sliders` has `encoders` slots; encoder position `"col,row"` maps to
  `row * dial_columns + col`, where `dial_columns` is the widest encoder column grid used by the
  profile. Galleon's 2×2 dials and Stream Deck +'s 4×1 row both follow this rule.
* `infobars` has `infobars` slots. Neo's two touchpoints occupy the two keypad slots after
  `rows * columns`; Neo's infobar and touchpoint slots are left `null` because `.streamDeckProfile`
  actions do not target them.

Each non-null slot is a `DiskActionInstance`:

```json
{
  "action": { "...full resolved Action snapshot..." },
  "context": "Keypad.0.0",
  "states": [ { "...full ActionState..." } ],
  "current_state": 0,
  "settings": { "sd_page": 0, "sd_profile": "SC OpenDeck Plus" },
  "children": null
}
```

The fields are ordered as OpenDeck serialises them. `context` is the three-part
`DiskActionContext` (`"<controller>.<position>.<index>"`); `index` is `0` for top-level slots.
On load, `into_action_instance` prefixes the device and profile name to obtain OpenDeck's internal
five-part `ActionContext`.

### Action and state snapshots

`action` is a complete `Action` snapshot, not just a UUID:

* `name`, `uuid`, `tooltip`, `icon`, `property_inspector`, `controllers`, and `states` come from the
  matching entry in the plugin's `manifest.json`; `States` in the bundle overlay the matching
  action-state indices (for example `Title`, `TitleOverride`, `ShowTitle`, `Image`). An entry
  `State` becomes `current_state` (clamped to `0` with a warning if out of range).
* `plugin` is the plugin **directory name** (`org.sc-opendeck.plugin.sdPlugin`, or
  `com.amansprojects.starterpack.sdPlugin` for rewritten folder keys), never the manifest UUID.
  OpenDeck's `keep_instance` checks `<config>/plugins/<action.plugin>` exists on load; plugin
  directory names are also what its profile-switch authorisation checks.
* `icon`, `states[].image`, and `property_inspector` use OpenDeck's `convert_icon` precedence:
  `<path>.svg`, then `<path>@2x.png`, then `<path>.png`.
* Manifest font families are normalised the same way as OpenDeck (`Arial` → `Liberation Sans`,
  `Times New Roman` → `Liberation Serif`, and the rest of the mapping from `plugins/mod.rs`).
  `FontSize`/`StrokeSize` accept integers or numeric strings and are written as integers.
* Encoder actions get OpenDeck's `Encoder` object: `icon`, `stack_color`, `trigger_description`
  (`long_touch`, `push`, `rotate`, `touch`), `background`, and `layout` (`$X1` when the manifest has
  no custom layout; SC OpenDeck's `layouts/instruments.json` is preserved).
* Every `ActionState` is written with the full set of 16 OpenDeck fields and defaults
  (`image_scale: 100`, `background_colour: "#000000"`, `colour: "#FFFFFF"`,
  `stroke_colour: "#000000"`, `alignment: "middle"`, `family: "Liberation Sans"`,
  `style: "Regular"`, `size: 16`, `stroke_size: 3`, `show: true`, `underline: false`,
  `image_override: null`, `text_override: null`).

### Image paths

Manifest image paths are resolved against the plugin directory at conversion time. They are then
written using the same rules as OpenDeck's `DiskActionInstance::from`:

* Paths inside the OpenDeck config directory (the normal installed case,
  `<config>/plugins/org.sc-opendeck.plugin.sdPlugin/imgs/...`) are stored **relative to the config
  directory**: `plugins/org.sc-opendeck.plugin.sdPlugin/imgs/key/annunciator-0.png`.
* Paths outside the config directory (for example converting straight from a repository checkout
  while the OpenDeck config lives elsewhere) stay absolute; OpenDeck's `reconstruct_path` accepts
  both.
* `DiskActionInstance::from` does not rewrite encoder `icon`/`background` paths, and the converter
  keeps those absolute too, matching OpenDeck.
* State images supplied by the bundle (including folder-button artwork) are extracted to:

  ```text
  <config>/images/<DEVICE_ID>/<PROFILE_NAME>/<PAGE_NAME>/<Controller>.<position>.0/<state>.<ext>
  ```

  and referenced in `states[].image` by the bare filename (`0.png`), which OpenDeck's
  `reconstruct_image` resolves back to that path. `data:` URI state images are decoded and stored
  the same way. Folder images are looked up relative to the page manifest that owns the action
  (the page with the Open Folder key), not the target folder page.

The converter validates every page against OpenDeck v2.14.3's exact `DiskProfile` field set, types,
context format, slot geometry, and `current_state` bounds before writing anything. Writes use a
temporary file plus atomic rename.

## Device geometry

OpenDeck's `elgato.rs` device registration supplies hints for models the converter recognises;
otherwise geometry is inferred from the highest keypad/encoder position in the bundle. Supported
models include:

| Model | Rows × columns | Encoders | Other |
| --- | --- | --- | --- |
| `20GBA9901` (MK.2) | 3 × 5 | 0 | |
| `20GAT9901`/`20GAT9902` (XL) | 4 × 8 | 0 | |
| `20GBD9901` (Stream Deck +) | 2 × 4 | 4 | |
| `20GBX9901` (Stream Deck + XL) | 4 × 9 | 6 | |
| `GRETSCH` (Galleon 100 SD) | 4 × 3 | 4 (2×2) | |
| `20GBJ9901` (Neo) | 2 × 4 | 0 | 2 touchpoints, 1 infobar |
| `20GAI9901` (Mini) | 2 × 3 | 0 | |
| `VSD/WIFI` (Mobile) | 3 × 5 | 0 | |
| `UI STREAM DECK` (Virtual) | 4 × 3 | 0 | |

Model matching is exact first, then by family prefix, so Elgato's default `20GAT9902` profile is
recognised as XL. If an unknown/edited profile places keys outside a known model's grid, the
converter expands the grid, records a warning, and continues; explicit `--rows`/`--columns` flags
are instead treated as hard constraints and out-of-range keys fail the conversion.

## Page and folder mapping

* The bundle's `Pages.Pages` order is preserved for main pages. Each becomes
  `<PROFILE_NAME>/<PAGE_NAME>.json` and keeps its original page name, including spaces.
* The `Pages.Default` page is skipped: Elgato uses it as the transient default, and importing it
  would add a `Default` profile page that SC OpenDeck never switches to.
* Elgato folder pages (extra page manifests not listed in `Pages.Pages` and not `Pages.Default`)
  become sibling OpenDeck profiles in the same profile folder: `SC OpenDeck XL/Signal`,
  `SC OpenDeck XL/Mood`, etc. They are sorted alphabetically after the main pages. OpenDeck has no
  transient folder overlay; its profile list naturally groups them under `SC OpenDeck XL`, and they
  can be selected or switched to like any other page.
* An Elgato **Open Folder** key (`com.elgato.streamdeck.profile.openchild`) is rewritten to OpenDeck
  Starter Pack's Switch Profile action (`com.amansprojects.starterpack.switchprofile`, plugin
  directory `com.amansprojects.starterpack.sdPlugin`) with:

  ```json
  { "ProfileUUID": "<original target UUID>", "profile": "SC OpenDeck XL/Signal" }
  ```

  All other original settings are preserved. When the Starter Pack plugin is installed under
  `<config>/plugins/com.amansprojects.starterpack.sdPlugin`, its real manifest action snapshot and
  icon are used; otherwise a schema-valid synthetic switch action is emitted so conversion still
  works offline.
* **Back to Parent** (`com.elgato.streamdeck.profile.backtoparent`) is rewritten the same way, with
  `profile` pointing at the page that owns the folder's Open Folder key (for SC OpenDeck XL and
  Plus XL that is `SC OpenDeck XL/Social` or `SC OpenDeck Plus XL/Social`), falling back to the
  first main page with a warning.
* Generic Elgato profile-switch actions (`com.elgato.streamdeck.profile.switch*`) are mapped to the
  Starter Pack action when their settings resolve to a page UUID or name in the bundle; unresolved
  targets are left intact with a warning.
* A bundle action whose UUID is missing from the plugin manifest is preserved as a best-effort
  action (original UUID/name/plugin/settings/states) with a warning. OpenDeck itself will drop such
  a slot on load unless a matching plugin is installed, because of `keep_instance`.

## Limitations

* **Starter Pack is required for folder and profile-switch keys.** The converter emits valid
  Starter Pack switch actions, but OpenDeck filters actions whose plugin directory is absent. On a
  fresh config that has never run OpenDeck, `com.amansprojects.starterpack.sdPlugin` may not be
  installed yet; launch OpenDeck once (or install its built-in resources) before relying on folder
  navigation.
* **Folder pages are ordinary profile pages in OpenDeck.** There is no Elgato-style temporary
  folder overlay or per-page folder state; switching out of a folder page uses the rewritten Back
  key or OpenDeck's own profile selector.
* **OpenDeck does not render touchpoint/infobar actions from this plugin.** Neo's extra slots exist
  with the correct lengths but stay `null`; `.streamDeckProfile` pages only carry Keypad and Encoder
  actions.
* **Only Keypad and Encoder controller blocks are converted.** Any other controller type in an
  Elgato page is skipped with a warning.
* **Unknown plugin actions become inert on load.** Their JSON is preserved, but OpenDeck will drop
  them unless the original plugin directory exists in `<config>/plugins`.
* **Images outside the config directory stay absolute.** Converting from a repository checkout
  while using a separate OpenDeck config produces absolute plugin image paths. They work on that
  machine, but moving the config or copying the profile to another system will not relocate them.
  Import through the installed `<config>/plugins/org.sc-opendeck.plugin.sdPlugin` for portable
  config-relative paths.
* **No automatic profile selection.** Importing adds pages; it does not edit OpenDeck's selected
  profile setting or the SC OpenDeck CLI switcher configuration.
* **Run against a stopped OpenDeck.** OpenDeck caches profile stores in memory and saves on change;
  converting while it is running may race with a save or be overwritten. Import while OpenDeck is
  closed, or restart it before testing.
* **Verified against OpenDeck v2.14.3 only.** A future OpenDeck release that changes
  `DiskProfile`/`ActionState` fields or the plugin directory-name convention may require updating
  the converter and its schema validator.

## Tests

The test suite covers the converter's helpers, synthetic bundles (folders, data-URI and zip
images, unknown actions, state overrides, schema rejection, shape overrides, dry-run/skip/force),
CLI flags and auto-detection, and — when `cargo xtask generate` has populated the gitignored
plugin directory — all real Plus, MK.2, XL, Plus XL, Mini, Mobile, Neo, Galleon, and Virtual
bundles. The real tests check every generated profile ID against the same `DECK_PROFILES` data
`profiles.rs` is built from and assert the Plus `Flight`/`On Foot` IDs match the Rust unit test
values.

```sh
python3 -m unittest discover -s scripts -v
```

During implementation the generated JSON was also deserialised with a Rust harness using the exact
`DiskProfile`, `DiskActionInstance`, `DiskActionContext`, `Action`, `ActionState`, `FontSize`,
`Encoder`, and `TriggerDescription` structs copied from OpenDeck v2.14.3, including its path
reconstruction rules: 73 profile files (1,240 action instances) deserialised with no errors and
all 7,325 image/action paths resolved to existing files.

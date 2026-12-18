#!/usr/bin/env python3

# SPDX-FileCopyrightText: Cloud Imperium Games
#
# SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

"""Tests for scripts/import-opendeck-profiles.py.

Run from the repository root:
    python3 -m unittest discover -s scripts -v

The real-bundle tests expect the gitignored output of `cargo xtask generate` in
`org.sc-opendeck.plugin.sdPlugin/` and skip if it has not been generated.
"""

from __future__ import annotations

import copy
import importlib.util
import json
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest
import zipfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
SCRIPT_PATH = REPO_ROOT / "scripts" / "import-opendeck-profiles.py"
PLUGIN_DIR = REPO_ROOT / "org.sc-opendeck.plugin.sdPlugin"

spec = importlib.util.spec_from_file_location("import_opendeck_profiles", SCRIPT_PATH)
assert spec is not None and spec.loader is not None
mod = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = mod
spec.loader.exec_module(mod)

# Known UUID -> Elgato page-directory pairs from xtask/src/profiles.rs tests. Hard-coded so
# bundle-building tests do not merely test page_directory against its own output.
PAGE1_UUID = "192bcafe-044c-4650-ba51-f346d132d7b1"
PAGE1_DIR = "34LSLWG49H351EIHVD3D2CMNM4Z"
FOLDER_UUID = "478ea26d-e256-4a38-8c9a-934f673255f0"
FOLDER_DIR = "8V7A4RF2AP53H34QID7MECILV0Z"
PAGE2_UUID = "4bef4244-4e25-4f4d-a587-bd6531fc6a72"
PAGE2_DIR = "9FNK4H2E4L7KR9C7NLIJ3W3AE8Z"
DEFAULT_UUID = "6018e3ce-8de9-4d37-afb7-581e12aefd53"
DEFAULT_DIR = "C0CE7JKDT56JFBTNB0F15BNTACZ"
BUNDLE_UUID = "6163c87d-6634-43ae-9ba3-5c979bc7efdc"

UNKNOWN_UUID = "com.other.plugin.mystery"
GENERIC_SWITCH_UUID = "com.elgato.streamdeck.profile.switch"


def write_json(path: Path, value: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2), encoding="utf-8")


def write_bytes(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def make_plugin(plugin_dir: Path) -> None:
    """Create a synthetic plugin manifest plus files exercising convert_icon()."""
    plugin_dir.mkdir(parents=True, exist_ok=True)
    write_bytes(plugin_dir / "imgs" / "key@2x.png", b"key-2x")
    write_bytes(plugin_dir / "imgs" / "key.png", b"key-1x")
    write_bytes(plugin_dir / "imgs" / "state0.png", b"state-0")
    write_bytes(plugin_dir / "imgs" / "state1.svg", b"<svg/>")
    write_bytes(plugin_dir / "imgs" / "dial.png", b"dial")
    write_bytes(plugin_dir / "imgs" / "enc-icon@2x.png", b"enc-icon")
    write_bytes(plugin_dir / "imgs" / "enc-bg.png", b"enc-bg")
    write_bytes(plugin_dir / "imgs" / "dial-state.png", b"dial-state")
    write_bytes(plugin_dir / "pi" / "default.html", b"<html>pi</html>")
    write_json(
        plugin_dir / "manifest.json",
        {
            "UUID": "org.test.plugin",
            "Name": "Test Plugin",
            "Version": "1.0.0.0",
            "PropertyInspectorPath": "pi/default.html",
            "Actions": [
                {
                    "UUID": "org.test.plugin.key",
                    "Name": "Test Key",
                    "Icon": "imgs/key",
                    "Tooltip": "A test key",
                    "Controllers": ["Keypad"],
                    "States": [
                        {
                            "Image": "imgs/state0",
                            "Title": "Zero",
                            "FontFamily": "Arial",
                            "FontSize": "22",
                        },
                        {"Image": "imgs/state1", "Title": "One"},
                    ],
                },
                {
                    "UUID": "org.test.plugin.dial",
                    "Name": "Test Dial",
                    "Icon": "imgs/dial",
                    "Controllers": ["Keypad", "Encoder"],
                    "Encoder": {
                        "Icon": "imgs/enc-icon",
                        "StackColor": "#123456",
                        "TriggerDescription": {"Rotate": "Turn"},
                        "Background": "imgs/enc-bg",
                        "layout": "layouts/custom.json",
                    },
                    "States": [{"Image": "imgs/dial-state"}],
                },
            ],
        },
    )


def make_starterpack(config_dir: Path) -> Path:
    plugin_dir = config_dir / "plugins" / "com.amansprojects.starterpack.sdPlugin"
    write_bytes(plugin_dir / "imgs" / "switch.png", b"switch")
    write_bytes(plugin_dir / "pi.html", b"<html>switch</html>")
    write_json(
        plugin_dir / "manifest.json",
        {
            "UUID": "com.amansprojects.starterpack",
            "Name": "Starter Pack",
            "PropertyInspectorPath": "pi.html",
            "Actions": [
                {
                    "UUID": "com.amansprojects.starterpack.switchprofile",
                    "Name": "Switch Profile",
                    "Icon": "imgs/switch",
                    "Tooltip": "Switch profile",
                    "Controllers": ["Keypad", "Encoder"],
                    "States": [{"Image": "imgs/switch"}],
                }
            ],
        },
    )
    return plugin_dir


def build_bundle(bundle_path: Path) -> None:
    """Write a synthetic .streamDeckProfile exercising pages, folders, images and actions."""
    prefix = f"{BUNDLE_UUID}.sdProfile/"
    top_manifest = {
        "Name": "Test Profile",
        "Version": "1.0.0.0",
        "SDKVersion": "3",
        "Device": {"Model": "UNKNOWN-MODEL"},
        "InstalledByPluginUUID": "org.test.plugin",
        "Pages": {
            "Pages": [PAGE1_UUID, PAGE2_UUID],
            "Default": DEFAULT_UUID,
            "Current": PAGE1_UUID,
        },
    }
    page1_manifest = {
        "Name": "First Page",
        "Icon": "",
        "Controllers": [
            {
                "Type": "Keypad",
                "Actions": {
                    "0,0": {
                        "UUID": "org.test.plugin.key",
                        "Name": "Test Key",
                        "States": [
                            {"Title": "Override Zero"},
                            {"TitleOverride": "Second override", "ShowTitle": False},
                        ],
                        "State": 1,
                        "Settings": {
                            "sd_page": 0,
                            "sd_profile": "Test Profile",
                            "nested": {"list": [1, 2, 3]},
                            "flag": False,
                            "nothing": None,
                        },
                    },
                    "1,0": {
                        "UUID": mod.OPEN_CHILD,
                        "Name": "Create Folder",
                        "States": [
                            {
                                "Title": "SIGNAL",
                                "ShowTitle": False,
                                "Image": "Images/folder-signal.png",
                            }
                        ],
                        "State": 0,
                        "Settings": {"ProfileUUID": FOLDER_UUID},
                    },
                    "0,1": {
                        "UUID": GENERIC_SWITCH_UUID,
                        "Name": "Switch Profile",
                        "States": [{}],
                        "State": 0,
                        "Settings": {"profile": PAGE2_UUID, "ProfileUUID": PAGE2_UUID},
                    },
                    "2,1": {
                        "UUID": "org.test.plugin.key",
                        "Name": "Test Key",
                        "States": [{}],
                        "State": 0,
                        "Settings": {"id": "last"},
                    },
                },
            },
            {
                "Type": "Encoder",
                "Actions": {
                    "0,0": {
                        "UUID": "org.test.plugin.dial",
                        "Name": "Test Dial",
                        "States": [{}],
                        "State": 0,
                        "Settings": {"dial_setting": 5},
                    },
                    "1,0": {
                        "UUID": "org.test.plugin.dial",
                        "Name": "Test Dial",
                        "States": [{}],
                        "State": 0,
                        "Settings": {"dial_setting": 6},
                    },
                },
            },
        ],
    }
    page2_manifest = {
        "Name": "Second Page",
        "Icon": "",
        "Controllers": [
            {
                "Type": "Keypad",
                "Actions": {
                    "0,0": {
                        "UUID": UNKNOWN_UUID,
                        "Name": "Mystery Action",
                        "Plugin": {"UUID": "com.other.plugin", "Version": "1.0"},
                        "States": [
                            {
                                "Title": "Mystery",
                                "Image": "data:image/png;base64,AAECAw==",
                            }
                        ],
                        "State": 0,
                        "Settings": {"keep": True, "nested": [1, "two"]},
                    }
                },
            }
        ],
    }
    folder_manifest = {
        "Name": "Signal",
        "Icon": "",
        "Controllers": [
            {
                "Type": "Keypad",
                "Actions": {
                    "0,0": {
                        "UUID": mod.BACK_TO_PARENT,
                        "Name": "Back",
                        "States": [{}],
                        "State": 0,
                        "Settings": {},
                    }
                },
            }
        ],
    }
    default_manifest = {
        "Name": "Default Should Skip",
        "Icon": "",
        "Controllers": [
            {
                "Type": "Keypad",
                "Actions": {
                    "9,9": {
                        "UUID": "org.test.plugin.key",
                        "Name": "Off grid default",
                        "States": [{}],
                        "State": 0,
                        "Settings": {},
                    }
                },
            }
        ],
    }
    bundle_path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(bundle_path, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr(prefix + "manifest.json", json.dumps(top_manifest))
        for dir_name, manifest in (
            (PAGE1_DIR, page1_manifest),
            (PAGE2_DIR, page2_manifest),
            (FOLDER_DIR, folder_manifest),
            (DEFAULT_DIR, default_manifest),
        ):
            archive.writestr(
                prefix + f"Profiles/{dir_name}/manifest.json", json.dumps(manifest)
            )
        archive.writestr(
            prefix + f"Profiles/{PAGE1_DIR}/Images/folder-signal.png",
            b"\x89PNG fake signal",
        )


def make_fixture(base: Path, *, plugin_under_config: bool = False, with_starterpack: bool = False):
    config_dir = base / "config"
    config_dir.mkdir(parents=True, exist_ok=True)
    if plugin_under_config:
        plugin_dir = config_dir / "plugins" / "org.test.plugin.sdPlugin"
    else:
        plugin_dir = base / "org.test.plugin.sdPlugin"
    make_plugin(plugin_dir)
    bundle_path = plugin_dir / "profiles" / "Test Profile.streamDeckProfile"
    build_bundle(bundle_path)
    if with_starterpack:
        make_starterpack(config_dir)
    return config_dir, plugin_dir, bundle_path


class HelperTests(unittest.TestCase):
    def test_script_is_executable(self):
        self.assertTrue(os.access(SCRIPT_PATH, os.X_OK), "converter script must be executable")

    def test_page_directory_matches_xtask_pairs(self):
        pairs = [
            (PAGE1_UUID, PAGE1_DIR),
            (FOLDER_UUID, FOLDER_DIR),
            (PAGE2_UUID, PAGE2_DIR),
            (DEFAULT_UUID, DEFAULT_DIR),
            ("73b70d38-6b1f-44e7-9e06-63376d6e9152", "EERGQE3B3T2EF7G6CCRMQRKHA8Z"),
            ("f75031d0-c296-4139-a8a3-38454f24c873", "VT833K62IP0JJA53712KV968ECZ"),
        ]
        for uuid, expected in pairs:
            self.assertEqual(mod.page_directory(uuid), expected)
            self.assertEqual(mod.page_directory(uuid.upper()), expected)

    def test_page_directory_rejects_invalid(self):
        for bad in ("", "not-a-uuid", "192bcafe-044c-4650-ba51-f346d132d7b", "zzzzzzzz-044c-4650-ba51-f346d132d7b1"):
            with self.subTest(bad=bad):
                with self.assertRaises(mod.ConversionError):
                    mod.page_directory(bad)

    def test_convert_icon_prefers_svg_then_2x_then_png(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write_bytes(root / "a.png", b"png")
            self.assertEqual(mod.convert_icon(str(root / "a")), f"{root / 'a'}.png")
            write_bytes(root / "a@2x.png", b"2x")
            self.assertEqual(mod.convert_icon(str(root / "a")), f"{root / 'a'}@2x.png")
            write_bytes(root / "a.svg", b"svg")
            self.assertEqual(mod.convert_icon(str(root / "a")), f"{root / 'a'}.svg")
            # Missing files still resolve to the .png spelling, exactly like OpenDeck.
            self.assertEqual(mod.convert_icon(str(root / "missing")), f"{root / 'missing'}.png")

    def test_safe_component_rejects_traversal(self):
        for bad in ("", ".", "..", "a/b", "a\\b", "a\x00b", "a\nb", 3):
            with self.subTest(bad=bad):
                with self.assertRaises(mod.ConversionError):
                    mod.safe_component(bad, "page")

    def test_model_shape_hints_and_prefixes(self):
        self.assertEqual(mod._shape_hint("20GAT9902")["columns"], 8)
        self.assertEqual(mod._shape_hint("UI Stream Deck")["rows"], 4)
        self.assertEqual(mod._shape_hint("GRETSCH")["encoders"], 4)
        self.assertEqual(mod._shape_hint("unknown-model"), None)

    def test_normalize_action_and_encoder(self):
        with tempfile.TemporaryDirectory() as tmp:
            plugin_dir = Path(tmp) / "org.test.plugin.sdPlugin"
            make_plugin(plugin_dir)
            manifest = mod.load_manifest(plugin_dir)
            raw_actions = mod._manifest_action_index(manifest)
            action = mod.normalize_manifest_action(
                raw_actions["org.test.plugin.key"],
                plugin_dir,
                plugin_dir.name,
                "pi/default.html",
            )
            self.assertEqual(
                list(action.keys()),
                list(mod.ACTION_KEYS),
            )
            self.assertEqual(action["plugin"], "org.test.plugin.sdPlugin")
            self.assertEqual(action["icon"], str(plugin_dir / "imgs" / "key@2x.png"))
            self.assertEqual(action["property_inspector"], str(plugin_dir / "pi" / "default.html"))
            self.assertEqual(action["states"][0]["family"], "Liberation Sans")
            self.assertEqual(action["states"][0]["size"], 22)
            self.assertEqual(action["states"][0]["text"], "Zero")
            self.assertEqual(action["states"][1]["image"], str(plugin_dir / "imgs" / "state1.svg"))
            self.assertIsNone(action["encoder"])
            self.assertEqual(action["controllers"], ["Keypad"])
            self.assertTrue(action["visible_in_action_list"])
            self.assertFalse(action["disable_automatic_states"])

            dial = mod.normalize_manifest_action(
                raw_actions["org.test.plugin.dial"],
                plugin_dir,
                plugin_dir.name,
                "pi/default.html",
            )
            encoder = dial["encoder"]
            self.assertIsNotNone(encoder)
            assert encoder is not None
            self.assertEqual(
                list(encoder.keys()),
                list(mod.ENCODER_KEYS),
            )
            self.assertEqual(encoder["icon"], str(plugin_dir / "imgs" / "enc-icon@2x.png"))
            self.assertEqual(encoder["background"], str(plugin_dir / "imgs" / "enc-bg.png"))
            self.assertEqual(encoder["stack_color"], "#123456")
            self.assertEqual(
                encoder["trigger_description"],
                {"long_touch": "", "push": "", "rotate": "Turn", "touch": ""},
            )
            self.assertEqual(encoder["layout"], "layouts/custom.json")

    def test_manifest_action_defaults_and_font_mapping(self):
        with tempfile.TemporaryDirectory() as tmp:
            plugin_dir = Path(tmp) / "org.test.plugin.sdPlugin"
            plugin_dir.mkdir()
            raw = {
                "UUID": "org.test.plugin.raw",
                "Name": "Raw",
                "States": [
                    {
                        "Image": "actionDefaultImage",
                        "Title": "Hello",
                        "FontFamily": "times new roman",
                        "FontSize": 30,
                    }
                ],
            }
            action = mod.normalize_manifest_action(raw, plugin_dir, plugin_dir.name, "")
            self.assertEqual(action["icon"], "")
            self.assertEqual(action["tooltip"], "")
            self.assertEqual(action["controllers"], ["Keypad"])
            self.assertEqual(action["property_inspector"], "")
            self.assertEqual(action["states"][0]["image"], "")
            self.assertEqual(action["states"][0]["family"], "Liberation Serif")
            self.assertEqual(action["states"][0]["size"], 30)

    def test_encoder_defaults_layout_x1(self):
        raw = {"Icon": "", "States": [{}]}
        encoder = mod.normalize_encoder(raw, Path("/nonexistent"), "encoder")
        self.assertEqual(encoder["layout"], "$X1")
        self.assertEqual(encoder["icon"], "")
        self.assertEqual(encoder["background"], "")
        self.assertEqual(
            encoder["trigger_description"],
            {"long_touch": "", "push": "", "rotate": "", "touch": ""},
        )


class SyntheticConversionTests(unittest.TestCase):
    def test_full_conversion_schema_and_mappings(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            config_dir, plugin_dir, bundle_path = make_fixture(base)
            result = mod.convert_profile_file(
                bundle_path,
                plugin_dir,
                config_dir,
                "sd-TEST",
                force=True,
            )
            self.assertEqual(result.profile_name, "Test Profile")
            self.assertEqual(result.shape.rows, 2)
            self.assertEqual(result.shape.columns, 3)
            self.assertEqual(result.shape.encoders, 2)
            self.assertEqual(result.shape.touchpoints, 0)
            self.assertEqual(result.shape.infobars, 0)
            self.assertEqual(result.shape.dial_columns, 2)
            self.assertEqual(result.shape.keys_count, 6)
            self.assertEqual([p.page_name for p in result.pages], ["First Page", "Second Page", "Signal"])
            self.assertEqual([p.is_folder for p in result.pages], [False, False, True])
            self.assertTrue(all(p.status == "written" for p in result.pages))
            self.assertEqual(len(result.warnings), 1)
            self.assertIn(UNKNOWN_UUID, result.warnings[0])

            for page in result.pages:
                self.assertTrue(page.target_path.is_file())
                on_disk = json.loads(page.target_path.read_text(encoding="utf-8"))
                self.assertEqual(on_disk, page.data)
                mod.validate_disk_profile(on_disk, shape=result.shape)

            first = result.pages[0].data
            self.assertEqual([len(first["keys"]), len(first["sliders"]), len(first["infobars"])], [6, 2, 0])
            self.assertIsNone(first["keys"][2])
            self.assertIsNone(first["keys"][4])
            self.assertEqual(
                [first["keys"][i]["context"] for i in (0, 1, 3, 5)],
                ["Keypad.0.0", "Keypad.1.0", "Keypad.3.0", "Keypad.5.0"],
            )

            key = first["keys"][0]
            self.assertEqual(list(key.keys()), list(mod.DISK_INSTANCE_KEYS))
            action = key["action"]
            self.assertEqual(list(action.keys()), list(mod.ACTION_KEYS))
            self.assertEqual(action["name"], "Test Key")
            self.assertEqual(action["uuid"], "org.test.plugin.key")
            self.assertEqual(action["plugin"], "org.test.plugin.sdPlugin")
            self.assertEqual(action["icon"], str(plugin_dir.resolve() / "imgs" / "key@2x.png"))
            self.assertEqual(action["property_inspector"], str(plugin_dir.resolve() / "pi" / "default.html"))
            self.assertEqual(len(action["states"]), 2)
            self.assertEqual(action["states"][0]["image"], str(plugin_dir.resolve() / "imgs" / "state0.png"))
            self.assertEqual(action["states"][1]["image"], str(plugin_dir.resolve() / "imgs" / "state1.svg"))
            self.assertEqual(len(key["states"]), 2)
            self.assertEqual(key["states"][0]["text"], "Override Zero")
            self.assertEqual(key["states"][1]["text_override"], "Second override")
            self.assertFalse(key["states"][1]["show"])
            self.assertEqual(key["current_state"], 1)
            self.assertEqual(
                key["settings"],
                {
                    "sd_page": 0,
                    "sd_profile": "Test Profile",
                    "nested": {"list": [1, 2, 3]},
                    "flag": False,
                    "nothing": None,
                },
            )
            self.assertIsNone(key["children"])

            # Open Folder gets rewritten to Starter Pack's Switch Profile action with settings.profile.
            folder_key = first["keys"][1]
            self.assertEqual(folder_key["action"]["uuid"], "com.amansprojects.starterpack.switchprofile")
            self.assertEqual(folder_key["action"]["plugin"], "com.amansprojects.starterpack.sdPlugin")
            self.assertEqual(folder_key["context"], "Keypad.1.0")
            self.assertEqual(
                folder_key["settings"],
                {"ProfileUUID": FOLDER_UUID, "profile": "Test Profile/Signal"},
            )
            self.assertEqual(folder_key["states"][0]["text"], "SIGNAL")
            self.assertFalse(folder_key["states"][0]["show"])
            self.assertEqual(folder_key["states"][0]["image"], "0.png")
            folder_image = (
                config_dir
                / "images"
                / "sd-TEST"
                / "Test Profile/First Page"
                / "Keypad.1.0"
                / "0.png"
            )
            self.assertTrue(folder_image.is_file())
            self.assertEqual(folder_image.read_bytes(), b"\x89PNG fake signal")

            switch_key = first["keys"][3]
            self.assertEqual(switch_key["action"]["uuid"], "com.amansprojects.starterpack.switchprofile")
            self.assertEqual(
                switch_key["settings"],
                {"profile": "Test Profile/Second Page", "ProfileUUID": PAGE2_UUID},
            )
            self.assertEqual(switch_key["context"], "Keypad.3.0")

            last = first["keys"][5]
            self.assertEqual(last["action"]["uuid"], "org.test.plugin.key")
            self.assertEqual(last["settings"], {"id": "last"})
            self.assertEqual(last["current_state"], 0)
            self.assertEqual(len(last["states"]), 2)
            self.assertEqual(last["states"][0]["text"], "Zero")

            # Encoder actions go into sliders, keyed by row * dial_columns + col.
            for slider_index, position in ((0, 0), (1, 1)):
                slider = first["sliders"][position]
                self.assertEqual(slider["context"], f"Encoder.{position}.0")
                self.assertEqual(slider["settings"], {"dial_setting": 5 + position})
                encoder = slider["action"]["encoder"]
                self.assertEqual(slider["action"]["uuid"], "org.test.plugin.dial")
                self.assertEqual(
                    encoder["icon"], str(plugin_dir.resolve() / "imgs" / "enc-icon@2x.png")
                )
                self.assertEqual(
                    encoder["background"], str(plugin_dir.resolve() / "imgs" / "enc-bg.png")
                )
                self.assertEqual(encoder["stack_color"], "#123456")
                self.assertEqual(encoder["layout"], "layouts/custom.json")
                self.assertEqual(slider["action"]["states"][0]["image"], str(plugin_dir.resolve() / "imgs" / "dial-state.png"))
                self.assertEqual(slider["states"][0]["image"], str(plugin_dir.resolve() / "imgs" / "dial-state.png"))
                self.assertEqual(slider["current_state"], 0)

            # Unknown action is preserved as a best-effort action with plugin from entry.
            second = result.pages[1].data
            mystery = second["keys"][0]
            self.assertEqual(mystery["action"]["uuid"], UNKNOWN_UUID)
            self.assertEqual(mystery["action"]["plugin"], "com.other.plugin")
            self.assertEqual(mystery["action"]["name"], "Mystery Action")
            self.assertEqual(mystery["settings"], {"keep": True, "nested": [1, "two"]})
            self.assertEqual(mystery["states"][0]["text"], "Mystery")
            self.assertEqual(mystery["states"][0]["image"], "0.png")
            data_uri_image = (
                config_dir
                / "images"
                / "sd-TEST"
                / "Test Profile/Second Page"
                / "Keypad.0.0"
                / "0.png"
            )
            self.assertTrue(data_uri_image.is_file())
            self.assertEqual(data_uri_image.read_bytes(), b"\x00\x01\x02\x03")

            # Folder page Back to Parent points at the page holding its Open Folder key.
            signal = result.pages[2].data
            back = signal["keys"][0]
            self.assertEqual(back["context"], "Keypad.0.0")
            self.assertEqual(back["action"]["uuid"], "com.amansprojects.starterpack.switchprofile")
            self.assertEqual(back["settings"], {"profile": "Test Profile/First Page"})
            self.assertEqual(result.pages[2].profile_id, "Test Profile/Signal")

    def test_installed_plugin_under_config_uses_config_relative_paths(self):
        with tempfile.TemporaryDirectory() as tmp:
            config_dir, plugin_dir, bundle_path = make_fixture(
                Path(tmp), plugin_under_config=True
            )
            result = mod.convert_profile_file(bundle_path, plugin_dir, config_dir, "sd-INSTALLED", force=True)
            first = result.pages[0].data
            key = first["keys"][0]
            self.assertEqual(
                key["action"]["icon"],
                "plugins/org.test.plugin.sdPlugin/imgs/key@2x.png",
            )
            self.assertEqual(
                key["action"]["property_inspector"],
                "plugins/org.test.plugin.sdPlugin/pi/default.html",
            )
            self.assertEqual(
                key["action"]["states"][0]["image"],
                "plugins/org.test.plugin.sdPlugin/imgs/state0.png",
            )
            self.assertEqual(
                key["states"][0]["image"],
                "plugins/org.test.plugin.sdPlugin/imgs/state0.png",
            )
            self.assertEqual(
                key["action"]["states"][1]["image"],
                "plugins/org.test.plugin.sdPlugin/imgs/state1.svg",
            )
            # Encoder fields are not normalised by OpenDeck's DiskActionInstance conversion.
            encoder = first["sliders"][0]["action"]["encoder"]
            self.assertTrue(os.path.isabs(encoder["icon"]))
            self.assertTrue(Path(encoder["icon"]).is_file())
            self.assertTrue((config_dir / key["action"]["icon"]).is_file())
            self.assertTrue((config_dir / key["action"]["property_inspector"]).is_file())
            self.assertTrue((config_dir / key["action"]["states"][0]["image"]).is_file())
            # Extracted folder image remains a bare filename relative to its context image dir.
            self.assertEqual(first["keys"][1]["states"][0]["image"], "0.png")
            self.assertFalse(
                any(
                    value.startswith("/")
                    for inst in first["keys"]
                    if inst
                    for value in [inst["action"]["icon"], inst["action"]["property_inspector"]]
                    + [state["image"] for state in inst["states"]]
                )
            )

    def test_starterpack_manifest_is_used_when_installed(self):
        with tempfile.TemporaryDirectory() as tmp:
            config_dir, plugin_dir, bundle_path = make_fixture(
                Path(tmp), with_starterpack=True
            )
            result = mod.convert_profile_file(bundle_path, plugin_dir, config_dir, "sd-SP", force=True)
            first = result.pages[0].data
            folder_key = first["keys"][1]
            self.assertEqual(folder_key["action"]["name"], "Switch Profile")
            self.assertEqual(folder_key["action"]["tooltip"], "Switch profile")
            self.assertEqual(
                folder_key["action"]["icon"],
                "plugins/com.amansprojects.starterpack.sdPlugin/imgs/switch.png",
            )
            self.assertEqual(
                folder_key["action"]["property_inspector"],
                "plugins/com.amansprojects.starterpack.sdPlugin/pi.html",
            )
            self.assertEqual(
                folder_key["action"]["states"][0]["image"],
                "plugins/com.amansprojects.starterpack.sdPlugin/imgs/switch.png",
            )
            self.assertEqual(folder_key["states"][0]["image"], "0.png")
            self.assertEqual(folder_key["states"][0]["text"], "SIGNAL")
            self.assertFalse(folder_key["states"][0]["show"])
            # Back to Parent keeps the Starter Pack icon/text defaults.
            back = result.pages[2].data["keys"][0]
            self.assertEqual(
                back["states"][0]["image"],
                "plugins/com.amansprojects.starterpack.sdPlugin/imgs/switch.png",
            )
            self.assertEqual(back["states"][0]["text"], "")

    def test_dry_run_writes_nothing_then_skip_and_force(self):
        with tempfile.TemporaryDirectory() as tmp:
            config_dir, plugin_dir, bundle_path = make_fixture(Path(tmp))
            dry = mod.convert_profile_file(
                bundle_path, plugin_dir, config_dir, "sd-DRY", dry_run=True
            )
            self.assertEqual([p.status for p in dry.pages], ["dry-run", "dry-run", "dry-run"])
            self.assertFalse((config_dir / "profiles").exists())
            self.assertFalse((config_dir / "images").exists())

            first = mod.convert_profile_file(bundle_path, plugin_dir, config_dir, "sd-DRY")
            self.assertEqual([p.status for p in first.pages], ["written"] * 3)
            target = first.pages[0].target_path
            self.assertTrue(target.is_file())
            original_bytes = target.read_bytes()
            original_image = (
                config_dir / "images" / "sd-DRY" / "Test Profile/First Page" / "Keypad.1.0" / "0.png"
            )
            self.assertTrue(original_image.is_file())
            original_image_bytes = original_image.read_bytes()

            # Mutate files, then convert again without --force: existing files must be untouched.
            target.write_text('{"marker": true}\n', encoding="utf-8")
            original_image.write_bytes(b"changed")
            skipped = mod.convert_profile_file(bundle_path, plugin_dir, config_dir, "sd-DRY")
            self.assertEqual([p.status for p in skipped.pages], ["skipped"] * 3)
            self.assertEqual(target.read_text(encoding="utf-8"), '{"marker": true}\n')
            self.assertEqual(original_image.read_bytes(), b"changed")

            forced = mod.convert_profile_file(bundle_path, plugin_dir, config_dir, "sd-DRY", force=True)
            self.assertEqual([p.status for p in forced.pages], ["written"] * 3)
            self.assertEqual(target.read_bytes(), original_bytes)
            self.assertEqual(original_image.read_bytes(), original_image_bytes)

    def test_shape_overrides_and_out_of_bounds(self):
        with tempfile.TemporaryDirectory() as tmp:
            config_dir, plugin_dir, bundle_path = make_fixture(Path(tmp))
            result = mod.convert_profile_file(
                bundle_path,
                plugin_dir,
                config_dir,
                "sd-OVR",
                dry_run=True,
                overrides={"rows": 3, "columns": 4},
            )
            self.assertEqual((result.shape.rows, result.shape.columns), (3, 4))
            self.assertEqual(result.shape.keys_count, 12)
            data = result.pages[0].data
            self.assertEqual(len(data["keys"]), 12)
            self.assertIsNotNone(data["keys"][6])  # "2,1" on a 4-column grid
            with self.assertRaises(mod.ConversionError) as caught:
                mod.convert_profile_file(
                    bundle_path,
                    plugin_dir,
                    config_dir,
                    "sd-OVR",
                    dry_run=True,
                    overrides={"encoders": 1},
                )
            self.assertIn("outside --encoders 1", str(caught.exception))

    def test_validator_rejects_schema_violations(self):
        with tempfile.TemporaryDirectory() as tmp:
            config_dir, plugin_dir, bundle_path = make_fixture(Path(tmp))
            result = mod.convert_profile_file(
                bundle_path, plugin_dir, config_dir, "sd-SCHEMA", dry_run=True
            )
            data = result.pages[0].data

            def mutate(change):
                candidate = copy.deepcopy(data)
                change(candidate)
                with self.assertRaises(mod.ConversionError):
                    mod.validate_disk_profile(candidate, shape=result.shape)

            mutate(lambda d: d.pop("infobars"))
            mutate(lambda d: d.__setitem__("extra", []))
            mutate(lambda d: d["keys"].pop())
            mutate(lambda d: d["keys"][0].__setitem__("context", "Keypad.0"))
            mutate(lambda d: d["keys"][0].__setitem__("context", "Encoder.0.0"))
            mutate(lambda d: d["keys"][0].__setitem__("context", "Keypad.1.0"))
            mutate(lambda d: d["keys"][0].__setitem__("current_state", 2))
            mutate(lambda d: d["keys"][0].__setitem__("current_state", -1))
            mutate(lambda d: d["keys"][0]["states"][0].__setitem__("image_scale", 300))
            mutate(lambda d: d["keys"][0]["action"].__setitem__("extra", True))
            mutate(lambda d: d["keys"][0]["action"]["states"][0].__setitem__("show", "yes"))
            mutate(lambda d: d["keys"][0]["action"]["states"][0].__setitem__("size", -1))
            mutate(lambda d: d["keys"][0]["action"].__setitem__("states", []))
            mutate(lambda d: d["keys"][0]["action"].__setitem__("plugin", ""))
            mutate(lambda d: d["sliders"][0].__setitem__("context", "Encoder.0.1"))

    def test_bad_bundle_and_missing_manifest_errors(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            config_dir, plugin_dir, bundle_path = make_fixture(base)
            not_a_zip = base / "bad.streamDeckProfile"
            not_a_zip.write_bytes(b"not a zip")
            with self.assertRaises(mod.ConversionError):
                mod.convert_profile_file(not_a_zip, plugin_dir, config_dir, "sd-ERR", dry_run=True)

            empty_zip = base / "empty.streamDeckProfile"
            with zipfile.ZipFile(empty_zip, "w") as archive:
                archive.writestr("readme.txt", "nothing here")
            with self.assertRaises(mod.ConversionError) as caught:
                mod.convert_profile_file(empty_zip, plugin_dir, config_dir, "sd-ERR", dry_run=True)
            self.assertIn("manifest.json", str(caught.exception))

            with self.assertRaises(mod.ConversionError):
                mod.load_manifest(base / "no-plugin")
            with self.assertRaises(mod.ConversionError):
                mod.safe_component("..", "device")


def deck_profiles_from_sources() -> list[tuple[str, str, list[str]]]:
    """Reproduce profiles.rs::DECK_PROFILES names/pages from profiles.toml (build.rs input)."""
    page_order = [
        "Flight",
        "Ship",
        "Ship Weapons",
        "Ship IFCS",
        "On Foot",
        "Social",
        "Mining",
        "Salvage",
        "Scanning",
    ]
    rows = tomllib.loads((REPO_ROOT / "profiles.toml").read_text(encoding="utf-8"))["device"]
    decks: dict[str, tuple[str, str, list[str]]] = {}
    for row in rows:
        if "twin_of" in row:
            continue
        file = tomllib.loads(
            (REPO_ROOT / "profiles" / f"{row['id']}.toml").read_text(encoding="utf-8")
        )
        pages = sorted(
            (page["name"] for page in file["page"]),
            key=lambda name: page_order.index(name),
        )
        decks[row["id"]] = (row["id"], file["name"], pages)
    for row in rows:
        if "twin_of" not in row:
            continue
        _, _, pages = decks[row["twin_of"]]
        decks[row["id"]] = (row["id"], row["twin_name"], list(pages))
    return [decks[row["id"]] for row in rows]


def opendeck_profile_id_reference(
    decks: list[tuple[str, str, list[str]]], profile: str, page: int
) -> str | None:
    """Python mirror of crates/sc-streamdeck/src/profiles.rs::opendeck_profile_id."""
    for _id, name, pages in decks:
        if name != profile:
            continue
        if not 0 <= page < len(pages):
            return None
        return f"{profile}/{pages[page]}"
    return None


REAL_READY = (
    (PLUGIN_DIR / "manifest.json").is_file()
    and bool(list((PLUGIN_DIR / "profiles").glob("*.streamDeckProfile")))
)


@unittest.skipUnless(
    REAL_READY,
    "run `cargo xtask placeholder-art brand-art ann-art asset-art generate` first",
)
class RealBundleTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls._tmp = tempfile.TemporaryDirectory()
        cls.base = Path(cls._tmp.name)
        cls.config_dir = cls.base / "config"
        cls.device_id = "sd-REAL"
        cls.results = mod.convert_plugin_dir(
            PLUGIN_DIR,
            cls.config_dir,
            cls.device_id,
            force=True,
        )
        cls.by_name = {result.profile_name: result for result in cls.results}
        cls.decks = deck_profiles_from_sources()

    @classmethod
    def tearDownClass(cls):
        cls._tmp.cleanup()

    def test_bundles_cover_every_deck_and_profile_ids_match_profiles_rs(self):
        self.assertEqual(len(self.results), 9)
        expected_names = {name for _id, name, _pages in self.decks}
        self.assertEqual(set(self.by_name), expected_names)
        self.assertTrue(all(not result.warnings for result in self.results), [r.warnings for r in self.results])

        all_ids: set[str] = set()
        for result in self.results:
            deck = next(deck for deck in self.decks if deck[1] == result.profile_name)
            pages = deck[2]
            expected_ids = [f"{result.profile_name}/{page}" for page in pages]
            main_ids = [page.profile_id for page in result.pages if not page.is_folder]
            self.assertEqual(main_ids, expected_ids)
            for index, actual in enumerate(main_ids):
                self.assertEqual(
                    actual,
                    opendeck_profile_id_reference(self.decks, result.profile_name, index),
                )
            self.assertIsNone(
                opendeck_profile_id_reference(self.decks, result.profile_name, len(pages))
            )
            for page in result.pages:
                self.assertTrue(page.target_path.is_file())
                self.assertEqual(json.loads(page.target_path.read_text(encoding="utf-8")), page.data)
                mod.validate_disk_profile(page.data, shape=result.shape)
                all_ids.add(page.profile_id)

        # Mirrors the explicit unit test values in crates/sc-streamdeck/src/profiles.rs.
        plus = next(deck for deck in self.decks if deck[0] == "plus")
        self.assertEqual(opendeck_profile_id_reference(self.decks, plus[1], 0), "SC OpenDeck Plus/Flight")
        on_foot = plus[2].index("On Foot")
        self.assertEqual(
            opendeck_profile_id_reference(self.decks, plus[1], on_foot),
            "SC OpenDeck Plus/On Foot",
        )
        self.assertEqual(
            opendeck_profile_id_reference(self.decks, "SC OpenDeck Plus", 255), None
        )
        self.assertEqual(opendeck_profile_id_reference(self.decks, "not a profile", 0), None)

        # 65 main pages from the deck files plus 8 folder pages in XL and Plus XL.
        folder_names = {"Happy", "Hostile", "Mood", "Signal"}
        expected_folder_ids = {
            f"{name}/{folder}"
            for name in ("SC OpenDeck XL", "SC OpenDeck Plus XL")
            for folder in folder_names
        }
        actual_folder_ids = {
            page.profile_id
            for result in self.results
            for page in result.pages
            if page.is_folder
        }
        self.assertEqual(actual_folder_ids, expected_folder_ids)
        self.assertEqual(len(all_ids), 65 + 8)

        on_disk_ids = {
            path.relative_to(self.config_dir / "profiles" / self.device_id)
            .with_suffix("")
            .as_posix()
            for path in (self.config_dir / "profiles" / self.device_id).rglob("*.json")
        }
        self.assertEqual(on_disk_ids, all_ids)

    def test_plus_mk2_and_xl_shapes_and_contents(self):
        plus = self.by_name["SC OpenDeck Plus"]
        self.assertEqual(
            (plus.shape.rows, plus.shape.columns, plus.shape.encoders, plus.shape.touchpoints),
            (2, 4, 4, 0),
        )
        self.assertEqual(plus.shape.dial_columns, 4)
        self.assertEqual([p.page_name for p in plus.pages], ["Flight", "On Foot", "Mining", "Salvage", "Scanning"])
        flight = plus.pages[0].data
        self.assertEqual(len(flight["keys"]), 8)
        self.assertEqual(len(flight["sliders"]), 4)
        self.assertTrue(all(slot is not None for slot in flight["keys"]))
        self.assertEqual([slot["context"] for slot in flight["sliders"]], ["Encoder.0.0", "Encoder.1.0", "Encoder.2.0", "Encoder.3.0"])
        self.assertEqual(flight["sliders"][0]["action"]["uuid"], "org.sc-opendeck.plugin.encoder-pilot")
        self.assertEqual(flight["sliders"][0]["action"]["encoder"]["layout"], "layouts/instruments.json")
        self.assertTrue(Path(flight["sliders"][0]["action"]["encoder"]["icon"]).is_file())
        self.assertEqual(flight["keys"][0]["action"]["uuid"], "org.sc-opendeck.plugin.annunciator")
        self.assertEqual(flight["keys"][0]["action"]["plugin"], "org.sc-opendeck.plugin.sdPlugin")
        self.assertEqual(flight["keys"][0]["settings"]["sd_page"], 0)
        self.assertEqual(flight["keys"][0]["settings"]["sd_profile"], "SC OpenDeck Plus")
        self.assertTrue(Path(flight["keys"][0]["action"]["icon"]).is_file())

        mk2 = self.by_name["SC OpenDeck MK2"]
        self.assertEqual((mk2.shape.rows, mk2.shape.columns, mk2.shape.encoders), (3, 5, 0))
        self.assertEqual(
            [p.page_name for p in mk2.pages],
            ["Flight", "Ship", "On Foot", "Social", "Mining", "Salvage", "Scanning"],
        )
        self.assertEqual(len(mk2.pages[0].data["keys"]), 15)
        self.assertEqual(len(mk2.pages[0].data["sliders"]), 0)
        self.assertTrue(all(slot is not None for slot in mk2.pages[0].data["keys"]))

        xl = self.by_name["SC OpenDeck XL"]
        self.assertEqual((xl.shape.rows, xl.shape.columns, xl.shape.encoders), (4, 8, 0))
        main_pages = [p for p in xl.pages if not p.is_folder]
        folder_pages = [p for p in xl.pages if p.is_folder]
        self.assertEqual(
            [p.page_name for p in main_pages],
            ["Flight", "Ship", "Ship Weapons", "Ship IFCS", "On Foot", "Social", "Mining", "Salvage", "Scanning"],
        )
        self.assertEqual([p.page_name for p in folder_pages], ["Happy", "Hostile", "Mood", "Signal"])
        for page in xl.pages:
            self.assertEqual(len(page.data["keys"]), 32)
            self.assertEqual(len(page.data["sliders"]), 0)

        social = next(p for p in xl.pages if p.page_name == "Social").data
        folder_buttons = {}
        for slot in social["keys"]:
            if slot and slot["action"]["uuid"] == "com.amansprojects.starterpack.switchprofile":
                folder_buttons[slot["context"]] = slot
        self.assertEqual(
            {context: slot["settings"]["profile"] for context, slot in folder_buttons.items()},
            {
                "Keypad.2.0": "SC OpenDeck XL/Signal",
                "Keypad.3.0": "SC OpenDeck XL/Happy",
                "Keypad.4.0": "SC OpenDeck XL/Hostile",
                "Keypad.5.0": "SC OpenDeck XL/Mood",
            },
        )
        for slot in folder_buttons.values():
            self.assertEqual(slot["states"][0]["image"], "0.png")
            self.assertEqual(slot["action"]["plugin"], "com.amansprojects.starterpack.sdPlugin")
            context = slot["context"]
            image_path = (
                self.config_dir
                / "images"
                / self.device_id
                / "SC OpenDeck XL/Social"
                / context
                / "0.png"
            )
            self.assertTrue(image_path.is_file())
        for folder in folder_pages:
            back = folder.data["keys"][0]
            self.assertEqual(back["action"]["uuid"], "com.amansprojects.starterpack.switchprofile")
            self.assertEqual(back["settings"]["profile"], "SC OpenDeck XL/Social")
            self.assertEqual(back["context"], "Keypad.0.0")

    def test_every_real_placement_preserves_settings_and_action_uuid(self):
        checked = 0
        for bundle_path in sorted((PLUGIN_DIR / "profiles").glob("*.streamDeckProfile")):
            bundle = mod.Bundle(bundle_path)
            try:
                result = self.by_name[bundle.profile_name]
                page_results = {(p.page_name, p.is_folder): p for p in result.pages}
                page_by_dir = {p.dir_name: p for p in bundle.all_pages()}
                for page in bundle.all_pages():
                    page_result = page_results[(page.name, page.is_folder)]
                    page_data = page_result.data
                    for controller_name, at, entry in mod._iter_controller_actions(page.manifest):
                        column, row = mod._parse_at(at, page.name)
                        uuid = entry["UUID"]
                        if controller_name == "Keypad":
                            if uuid in (mod.OPEN_CHILD, mod.BACK_TO_PARENT) or uuid in mod.PROFILE_SWITCH_UUIDS:
                                position = row * result.shape.columns + column
                                slot = page_data["keys"][position]
                                self.assertIsNotNone(slot, f"{page_result.profile_id} {at}")
                                self.assertEqual(slot["action"]["uuid"], "com.amansprojects.starterpack.switchprofile")
                                self.assertIn("profile", slot["settings"])
                                self.assertEqual(slot["context"], f"Keypad.{position}.0")
                                checked += 1
                                continue
                            position = row * result.shape.columns + column
                            slot = page_data["keys"][position]
                            expected_controller = "Keypad"
                        elif controller_name == "Encoder":
                            position = row * result.shape.dial_columns + column
                            slot = page_data["sliders"][position]
                            expected_controller = "Encoder"
                        else:
                            continue
                        self.assertIsNotNone(slot, f"{page_result.profile_id} {at}")
                        self.assertEqual(slot["context"], f"{expected_controller}.{position}.0")
                        self.assertEqual(slot["action"]["uuid"], uuid)
                        self.assertEqual(
                            slot["settings"], entry.get("Settings", {})
                        )
                        self.assertEqual(
                            slot["action"]["plugin"], "org.sc-opendeck.plugin.sdPlugin"
                        )
                        self.assertEqual(
                            len(slot["states"]), len(slot["action"]["states"])
                        )
                        self.assertTrue(slot["action"]["states"])
                        for state in slot["states"] + slot["action"]["states"]:
                            image = state["image"]
                            if image and not image.startswith(("data:", "opendeck/")):
                                resolved = Path(image) if os.path.isabs(image) else self.config_dir / image
                                self.assertTrue(resolved.is_file(), f"{page_result.profile_id}: {image}")
                        checked += 1
            finally:
                bundle.close()
        self.assertGreater(checked, 1200)
        # Every real main-page placement carries SC OpenDeck's sd_page/sd_profile settings.
        for result in self.results:
            for page in result.pages:
                for array in page.data.values():
                    for slot in array:
                        if slot and slot["action"]["uuid"].startswith("org.sc-opendeck.plugin."):
                            self.assertIn("sd_page", slot["settings"])
                            self.assertIn("sd_profile", slot["settings"])
                            self.assertEqual(slot["settings"]["sd_profile"], result.profile_name)

    def test_real_bundle_with_installed_path_uses_config_relative_images(self):
        # Symlink the real plugin into a fresh config/plugins to exercise DiskActionInstance's
        # config-relative normalisation without copying the tree.
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            config_dir = base / "config"
            plugins_dir = config_dir / "plugins"
            plugins_dir.mkdir(parents=True)
            installed = plugins_dir / PLUGIN_DIR.name
            installed.symlink_to(PLUGIN_DIR, target_is_directory=True)
            bundle = PLUGIN_DIR / "profiles" / "SC OpenDeck Plus.streamDeckProfile"
            result = mod.convert_profile_file(
                bundle, installed, config_dir, "sd-LINK", force=True
            )
            self.assertEqual([p.status for p in result.pages], ["written"] * 5)
            data = result.pages[0].data
            key = data["keys"][0]
            self.assertEqual(
                key["action"]["icon"],
                "plugins/org.sc-opendeck.plugin.sdPlugin/imgs/actions/annunciator@2x.png",
            )
            self.assertTrue(key["action"]["icon"].startswith("plugins/"))
            self.assertTrue(key["states"][0]["image"].startswith("plugins/"))
            self.assertTrue(key["action"]["property_inspector"].startswith("plugins/"))
            self.assertTrue((config_dir / key["action"]["icon"]).is_file())
            self.assertTrue((config_dir / key["action"]["property_inspector"]).is_file())
            self.assertTrue((config_dir / key["action"]["states"][0]["image"]).is_file())
            self.assertTrue(os.path.isabs(data["sliders"][0]["action"]["encoder"]["icon"]))
            self.assertTrue(Path(data["sliders"][0]["action"]["encoder"]["icon"]).is_file())


class CliTests(unittest.TestCase):
    def run_cli(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(SCRIPT_PATH), *args],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=60,
        )

    def test_list_devices_and_missing_device_exit_code(self):
        with tempfile.TemporaryDirectory() as tmp:
            config_dir = Path(tmp) / "config"
            write_json(config_dir / "profiles" / "sd-ONE" / "One Page.json", {})
            write_json(config_dir / "profiles" / "sd-TWO" / "Profile" / "Page A.json", {})
            write_json(config_dir / "profiles" / "sd-TWO" / "Profile" / "Page B.json", {})
            result = self.run_cli("--opendeck-config", str(config_dir), "--list-devices")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("OpenDeck config:", result.stdout)
            self.assertIn("sd-ONE (1 profile page)", result.stdout)
            self.assertIn("sd-TWO (2 profile pages)", result.stdout)

            missing = self.run_cli("--opendeck-config", str(config_dir))
            self.assertEqual(missing.returncode, 2)
            self.assertIn("sd-ONE", missing.stdout)
            self.assertIn("--device", missing.stderr)

            empty = self.run_cli("--opendeck-config", str(Path(tmp) / "empty"))
            self.assertEqual(empty.returncode, 2)
            self.assertIn("No device profile directories found", empty.stdout)

    def test_cli_dry_run_skip_force_and_inferred_plugin_dir(self):
        with tempfile.TemporaryDirectory() as tmp:
            config_dir, plugin_dir, bundle_path = make_fixture(Path(tmp))
            # --profile is inside plugin/profiles, so --plugin-dir is inferred.
            dry = self.run_cli(
                "--opendeck-config", str(config_dir),
                "--device", "sd-CLI",
                "--profile", str(bundle_path),
                "--dry-run",
            )
            self.assertEqual(dry.returncode, 0, dry.stderr)
            self.assertEqual(dry.stdout.count("would write "), 3)
            self.assertNotIn("wrote ", dry.stdout)
            self.assertFalse((config_dir / "profiles").exists())
            self.assertFalse((config_dir / "images").exists())

            wrote = self.run_cli(
                "--opendeck-config", str(config_dir),
                "--device", "sd-CLI",
                "--profile", str(bundle_path),
            )
            self.assertEqual(wrote.returncode, 0, wrote.stderr)
            self.assertEqual(wrote.stdout.count("wrote "), 3)
            self.assertIn("Test Profile:", wrote.stdout)
            target = config_dir / "profiles" / "sd-CLI" / "Test Profile" / "First Page.json"
            self.assertTrue(target.is_file())
            first_bytes = target.read_bytes()

            target.write_text('{"marker": true}\n', encoding="utf-8")
            skipped = self.run_cli(
                "--opendeck-config", str(config_dir),
                "--device", "sd-CLI",
                "--profile", str(bundle_path),
            )
            self.assertEqual(skipped.returncode, 0, skipped.stderr)
            self.assertEqual(skipped.stdout.count("skip "), 3)
            self.assertIn("use --force", skipped.stdout)
            self.assertEqual(target.read_text(encoding="utf-8"), '{"marker": true}\n')

            forced = self.run_cli(
                "--opendeck-config", str(config_dir),
                "--device", "sd-CLI",
                "--profile", str(bundle_path),
                "--force",
            )
            self.assertEqual(forced.returncode, 0, forced.stderr)
            self.assertEqual(forced.stdout.count("wrote "), 3)
            self.assertEqual(target.read_bytes(), first_bytes)

            listed = self.run_cli("--opendeck-config", str(config_dir), "--list-devices")
            self.assertEqual(listed.returncode, 0, listed.stderr)
            self.assertIn("sd-CLI (3 profile pages)", listed.stdout)

    def test_cli_shape_overrides_and_errors(self):
        with tempfile.TemporaryDirectory() as tmp:
            config_dir, plugin_dir, bundle_path = make_fixture(Path(tmp))
            overridden = self.run_cli(
                "--opendeck-config", str(config_dir),
                "--device", "sd-CLI2",
                "--profile", str(bundle_path),
                "--plugin-dir", str(plugin_dir),
                "--rows", "3", "--columns", "4",
                "--dry-run",
            )
            self.assertEqual(overridden.returncode, 0, overridden.stderr)
            self.assertIn("3x4 keys", overridden.stdout)
            bad_encoder = self.run_cli(
                "--opendeck-config", str(config_dir),
                "--device", "sd-CLI2",
                "--profile", str(bundle_path),
                "--plugin-dir", str(plugin_dir),
                "--encoders", "1",
                "--dry-run",
            )
            self.assertEqual(bad_encoder.returncode, 1)
            self.assertIn("outside --encoders 1", bad_encoder.stderr)
            bad_device = self.run_cli(
                "--opendeck-config", str(config_dir),
                "--device", "../escape",
                "--profile", str(bundle_path),
                "--dry-run",
            )
            self.assertEqual(bad_device.returncode, 2)
            self.assertIn("path separator", bad_device.stderr)
            missing = self.run_cli(
                "--opendeck-config", str(config_dir),
                "--device", "sd-CLI2",
                "--profile", str(Path(tmp) / "missing.streamDeckProfile"),
            )
            self.assertEqual(missing.returncode, 1)
            self.assertIn("does not exist", missing.stderr)

    def test_cli_plugin_dir_mode_and_installed_auto_detect(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            config_dir = base / "config"
            installed = config_dir / "plugins" / "org.sc-opendeck.plugin.sdPlugin"
            make_plugin(installed)
            build_bundle(installed / "profiles" / "Test Profile.streamDeckProfile")

            # Auto-detects <config>/plugins/org.sc-opendeck.plugin.sdPlugin when --plugin-dir
            # and --profile are both omitted.
            auto = self.run_cli(
                "--opendeck-config", str(config_dir),
                "--device", "sd-AUTO",
                "--dry-run",
            )
            self.assertEqual(auto.returncode, 0, auto.stderr)
            self.assertIn("Test Profile:", auto.stdout)
            self.assertEqual(auto.stdout.count("would write "), 3)
            self.assertTrue(auto.stdout.count("would write ") == 3)
            self.assertFalse((config_dir / "profiles").exists())

            explicit = self.run_cli(
                "--opendeck-config", str(config_dir),
                "--device", "sd-AUTO",
                "--plugin-dir", str(installed),
            )
            self.assertEqual(explicit.returncode, 0, explicit.stderr)
            self.assertEqual(explicit.stdout.count("wrote "), 3)

            empty_plugin = base / "empty-plugin"
            empty_plugin.mkdir()
            no_manifest = self.run_cli(
                "--opendeck-config", str(config_dir),
                "--device", "sd-AUTO",
                "--plugin-dir", str(empty_plugin),
            )
            self.assertEqual(no_manifest.returncode, 1)
            self.assertIn("does not exist", no_manifest.stderr)


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3

# SPDX-FileCopyrightText: Cloud Imperium Games
#
# SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

"""Convert Elgato ``.streamDeckProfile`` bundles into OpenDeck profile JSON.

OpenDeck (verified against OpenDeck v2.14.3 source) stores one JSON file per page at:

    <config>/profiles/<DEVICE_ID>/<PROFILE_NAME>/<PAGE_NAME>.json

The profile ID OpenDeck derives from that path is ``<PROFILE_NAME>/<PAGE_NAME>``, which is
exactly what :func:`sc_streamdeck::profiles::opendeck_profile_id` produces for the SC OpenDeck
bundles (for example ``SC OpenDeck Plus/Flight``).

The on-disk JSON is OpenDeck's ``DiskProfile`` (see ``src-tauri/src/store/simplified_profile.rs``
in OpenDeck v2.14.3):

    {
      "keys": [null | DiskActionInstance, ...],      # rows * columns + touchpoints
      "sliders": [null | DiskActionInstance, ...],   # encoders
      "infobars": [null | DiskActionInstance, ...]   # infobars
    }

Each ``DiskActionInstance`` has:
    action (full resolved Action snapshot), context ("Controller.position.index"),
    states (full ActionState list), current_state, settings, children (null or list).

Usage, from the repository root:
    python3 scripts/import-opendeck-profiles.py --list-devices
    python3 scripts/import-opendeck-profiles.py --device sd-ABC123
    python3 scripts/import-opendeck-profiles.py --device sd-ABC123 --dry-run
    python3 scripts/import-opendeck-profiles.py --device sd-ABC123 --profile \\
        org.sc-opendeck.plugin.sdPlugin/profiles/"SC OpenDeck Plus.streamDeckProfile"
"""

from __future__ import annotations

import argparse
import base64
import binascii
import copy
import json
import os
import re
import sys
import zipfile
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Iterable

ROOT = Path(__file__).resolve().parent.parent

PLUGIN_DIR_NAME = "org.sc-opendeck.plugin.sdPlugin"
PROFILES_SUBDIR = "profiles"
PROFILE_SUFFIX = ".streamDeckProfile"

# Page directory alphabet used by the Elgato profile bundle format (matches xtask/src/profiles.rs).
PAGE_DIGITS = b"0123456789ABCDEFGHIJKLMNOPQRSTVW"

# Elgato's built-in profile actions (not provided by a real plugin manifest).
OPEN_CHILD = "com.elgato.streamdeck.profile.openchild"
BACK_TO_PARENT = "com.elgato.streamdeck.profile.backtoparent"
ELGATO_PROFILE_PLUGIN = "com.elgato.streamdeck.profile"
PROFILE_SWITCH_UUIDS = {
    "com.elgato.streamdeck.profile.switch",
    "com.elgato.streamdeck.profile.switchto",
    "com.elgato.streamdeck.profile.switchtoprofile",
}

# OpenDeck ships this plugin as a built-in resource; its Switch Profile action is the only
# supported way for a profile key to send OpenDeck's "switchProfile" event (inbound/mod.rs
# only authorises the SwitchProfile event from this plugin UUID and the alternative Elgato
# backend).
STARTERPACK_PLUGIN_DIR = "com.amansprojects.starterpack.sdPlugin"
STARTERPACK_SWITCH_PROFILE = "com.amansprojects.starterpack.switchprofile"

# Device geometry hints. OpenDeck's elgato.rs registers:
#   type 0 MK.2 3x5; type 1 Mini 2x3; type 2 XL 4x8; type 7 Plus 2x4 + 4 encoders;
#   type 9 Neo 2x4 + 2 touchpoints + 1 infobar; type 13 Plus XL 4x9 + 6 encoders.
# Galleon 100 SD (GRETSCH) is 4x3 + 4 encoders (2x2 dial grid); Virtual is 4x3.
# Keys are the documented model strings from profiles.toml; prefixes cover Elgato's model
# families (e.g. 20GAT9902, the default XL profile's model).
MODEL_SHAPES: dict[str, dict[str, int]] = {
    "20GBA9901": {"rows": 3, "columns": 5, "encoders": 0, "touchpoints": 0, "infobars": 0},
    "20GAT9901": {"rows": 4, "columns": 8, "encoders": 0, "touchpoints": 0, "infobars": 0},
    "20GBD9901": {"rows": 2, "columns": 4, "encoders": 4, "touchpoints": 0, "infobars": 0},
    "20GBX9901": {"rows": 4, "columns": 9, "encoders": 6, "touchpoints": 0, "infobars": 0},
    "GRETSCH": {"rows": 4, "columns": 3, "encoders": 4, "touchpoints": 0, "infobars": 0},
    "UI STREAM DECK": {"rows": 4, "columns": 3, "encoders": 0, "touchpoints": 0, "infobars": 0},
    "20GAI9901": {"rows": 2, "columns": 3, "encoders": 0, "touchpoints": 0, "infobars": 0},
    "20GBJ9901": {"rows": 2, "columns": 4, "encoders": 0, "touchpoints": 2, "infobars": 1},
    "VSD/WIFI": {"rows": 3, "columns": 5, "encoders": 0, "touchpoints": 0, "infobars": 0},
}

MODEL_PREFIX_SHAPES: list[tuple[str, dict[str, int]]] = [
    ("20GBA", MODEL_SHAPES["20GBA9901"]),
    ("20GAB", MODEL_SHAPES["20GBA9901"]),
    ("20GAT", MODEL_SHAPES["20GAT9901"]),
    ("20GBD", MODEL_SHAPES["20GBD9901"]),
    ("20GBX", MODEL_SHAPES["20GBX9901"]),
    ("20GBJ", MODEL_SHAPES["20GBJ9901"]),
    ("20GAI", MODEL_SHAPES["20GAI9901"]),
    ("GRETSCH", MODEL_SHAPES["GRETSCH"]),
    ("UI STREAM DECK", MODEL_SHAPES["UI STREAM DECK"]),
    ("VSD", MODEL_SHAPES["VSD/WIFI"]),
]

# Manifest ActionState aliases, in the order OpenDeck's ActionState serialises its fields.
STATE_FIELD_KEYS: tuple[tuple[str, tuple[str, ...]], ...] = (
    ("image", ("Image", "image")),
    ("image_override", ("ImageOverride", "image_override")),
    ("image_scale", ("ImageScale", "image_scale")),
    ("background_colour", ("BackgroundColour", "background_colour")),
    ("name", ("Name", "name")),
    ("text", ("Title", "text")),
    ("text_override", ("TitleOverride", "text_override")),
    ("show", ("ShowTitle", "show")),
    ("colour", ("TitleColor", "colour")),
    ("stroke_colour", ("TitleStroke", "stroke_colour")),
    ("alignment", ("TitleAlignment", "alignment")),
    ("family", ("FontFamily", "family")),
    ("style", ("FontStyle", "style")),
    ("size", ("FontSize", "size")),
    ("stroke_size", ("StrokeSize", "stroke_size")),
    ("underline", ("FontUnderline", "underline")),
)

# OpenDeck's plugins/mod.rs rewrites these Windows font families to fonts it ships.
FONT_FAMILY_MAP = {
    "arial": "Liberation Sans",
    "arial black": "Archivo Black",
    "comic sans ms": "Comic Neue",
    "courier": "Courier Prime",
    "courier new": "Courier Prime",
    "georgia": "Tinos",
    "impact": "Anton",
    "microsoft sans serif": "Liberation Serif",
    "times new roman": "Liberation Serif",
    "tahoma": "Open Sans",
    "verdana": "Open Sans",
    "trebuchet ms": "Fira Sans",
}

ACTION_KEYS = (
    "name",
    "uuid",
    "plugin",
    "tooltip",
    "icon",
    "disable_automatic_states",
    "visible_in_action_list",
    "supported_in_multi_actions",
    "property_inspector",
    "controllers",
    "encoder",
    "states",
)

ENCODER_KEYS = ("icon", "stack_color", "trigger_description", "background", "layout")
TRIGGER_DESCRIPTION_KEYS = ("long_touch", "push", "rotate", "touch")

ACTION_STATE_KEYS = (
    "image",
    "image_override",
    "image_scale",
    "background_colour",
    "name",
    "text",
    "text_override",
    "show",
    "colour",
    "stroke_colour",
    "alignment",
    "family",
    "style",
    "size",
    "stroke_size",
    "underline",
)

DISK_PROFILE_KEYS = ("keys", "sliders", "infobars")
DISK_INSTANCE_KEYS = ("action", "context", "states", "current_state", "settings", "children")

CONTEXT_RE = re.compile(r"^(Keypad|Encoder|Infobar)\.(\d+)\.(\d+)$")


class ConversionError(Exception):
    """A malformed bundle, incompatible device, or failed schema validation."""


# ---------------------------------------------------------------------------
# Small schema-faithful helpers
# ---------------------------------------------------------------------------


def _require(condition: bool, message: str) -> None:
    if not condition:
        raise ConversionError(message)


def _as_int(value: Any, where: str, *, minimum: int = 0, maximum: int | None = None) -> int:
    if isinstance(value, bool) or not isinstance(value, int):
        raise ConversionError(f"{where}: expected an integer, got {type(value).__name__}")
    if value < minimum or (maximum is not None and value > maximum):
        bounds = f">= {minimum}" + (f" and <= {maximum}" if maximum is not None else "")
        raise ConversionError(f"{where}: {value} is outside {bounds}")
    return value


def _as_bool(value: Any, where: str) -> bool:
    if not isinstance(value, bool):
        raise ConversionError(f"{where}: expected a boolean, got {type(value).__name__}")
    return value


def _as_str(value: Any, where: str, *, allow_empty: bool = True) -> str:
    if not isinstance(value, str):
        raise ConversionError(f"{where}: expected a string, got {type(value).__name__}")
    if not allow_empty and not value:
        raise ConversionError(f"{where}: must not be empty")
    return value


def _font_size(value: Any, where: str) -> int:
    # OpenDeck's FontSize deserialiser accepts an integer or a string spelling an integer.
    if isinstance(value, bool):
        raise ConversionError(f"{where}: expected an integer or numeric string")
    if isinstance(value, int):
        parsed = value
    elif isinstance(value, str):
        try:
            parsed = int(value.strip())
        except ValueError as exc:
            raise ConversionError(f"{where}: cannot parse FontSize {value!r}") from exc
    else:
        raise ConversionError(f"{where}: expected an integer or numeric string")
    return _as_int(parsed, where, maximum=65535)


def safe_component(name: Any, kind: str) -> str:
    """Validate a profile/page/device name that becomes one path component."""
    if not isinstance(name, str) or not name:
        raise ConversionError(f"{kind}: name must be a non-empty string")
    if name in (".", "..") or "/" in name or "\\" in name or "\x00" in name:
        raise ConversionError(f"{kind} {name!r} contains a path separator or traversal")
    if any(ord(char) < 32 for char in name):
        raise ConversionError(f"{kind} {name!r} contains a control character")
    return name


def convert_icon(path: str) -> str:
    """Mirror OpenDeck's shared.rs::convert_icon exactly: .svg, then @2x.png, then .png."""
    if os.path.exists(path + ".svg"):
        return path + ".svg"
    if os.path.exists(path + "@2x.png"):
        return path + "@2x.png"
    return path + ".png"


def page_directory(uuid: str) -> str:
    """Elgato's base32 page-directory name for a page UUID (matches xtask/src/profiles.rs)."""
    if not isinstance(uuid, str):
        raise ConversionError(f"page UUID must be a string, got {type(uuid).__name__}")
    compact = uuid.strip().replace("-", "")
    if not re.fullmatch(r"[0-9a-fA-F]{32}", compact):
        raise ConversionError(f"invalid page UUID {uuid!r}")
    value = int(compact, 16)
    digits = [0] * 26
    digits[25] = PAGE_DIGITS[((value & 0b111) << 2)]
    value >>= 3
    for index in range(24, -1, -1):
        digits[index] = PAGE_DIGITS[value & 31]
        value >>= 5
    return bytes(digits).decode("ascii") + "Z"


def default_action_state() -> dict[str, Any]:
    """OpenDeck's shared.rs::ActionState::default(), in serialisation order."""
    return {
        "image": "actionDefaultImage",
        "image_override": None,
        "image_scale": 100,
        "background_colour": "#000000",
        "name": "",
        "text": "",
        "text_override": None,
        "show": True,
        "colour": "#FFFFFF",
        "stroke_colour": "#000000",
        "alignment": "middle",
        "family": "Liberation Sans",
        "style": "Regular",
        "size": 16,
        "stroke_size": 3,
        "underline": False,
    }


def _lookup(mapping: dict[str, Any], *keys: str) -> tuple[bool, Any]:
    for key in keys:
        if key in mapping:
            return True, mapping[key]
    return False, None


def _apply_state_fields(
    state: dict[str, Any],
    raw: dict[str, Any],
    where: str,
    *,
    image_handler: Any = None,
    map_fonts: bool = False,
) -> None:
    """Overlay Elgato manifest/profile state fields onto a full ActionState dict."""
    if not isinstance(raw, dict):
        raise ConversionError(f"{where}: state entry must be an object")
    for field_name, aliases in STATE_FIELD_KEYS:
        found, value = _lookup(raw, *aliases)
        if not found:
            continue
        if field_name == "image":
            if image_handler is not None:
                image_handler(state, value, where)
            else:
                state["image"] = _as_str(value, f"{where}.image")
        elif field_name == "image_override":
            if value is not None:
                value = _as_str(value, f"{where}.image_override")
            state["image_override"] = value
        elif field_name == "text_override":
            if value is not None:
                value = _as_str(value, f"{where}.text_override")
            state["text_override"] = value
        elif field_name in ("size", "stroke_size"):
            state[field_name] = _font_size(value, f"{where}.{field_name}")
        elif field_name in ("show", "underline"):
            state[field_name] = _as_bool(value, f"{where}.{field_name}")
        elif field_name == "image_scale":
            state[field_name] = _as_int(value, f"{where}.image_scale", maximum=255)
        else:
            text = _as_str(value, f"{where}.{field_name}")
            if field_name == "family" and map_fonts:
                text = FONT_FAMILY_MAP.get(text.lower().strip(), text)
            state[field_name] = text


def _resolve_manifest_state(
    raw_state: dict[str, Any], action_icon: str, plugin_dir: Path, where: str
) -> dict[str, Any]:
    state = default_action_state()

    def resolve_image(target: dict[str, Any], value: Any, location: str) -> None:
        image = _as_str(value, f"{location}.image")
        if image == "actionDefaultImage":
            target["image"] = action_icon
        elif image == "":
            target["image"] = ""
        else:
            target["image"] = convert_icon(os.path.join(str(plugin_dir), image))

    _apply_state_fields(
        state, raw_state, where, image_handler=resolve_image, map_fonts=True
    )
    if state["image"] == "actionDefaultImage":
        state["image"] = action_icon
    return state


def normalize_encoder(
    raw: dict[str, Any], plugin_dir: Path, where: str
) -> dict[str, Any]:
    _require(isinstance(raw, dict), f"{where}: Encoder must be an object")
    icon_found, icon_raw = _lookup(raw, "Icon", "icon")
    icon = ""
    if icon_found and icon_raw is not None:
        icon_text = _as_str(icon_raw, f"{where}.Icon")
        if icon_text:
            icon = convert_icon(os.path.join(str(plugin_dir), icon_text))

    stack_found, stack_raw = _lookup(raw, "StackColor", "stack_color")
    stack_color = ""
    if stack_found and stack_raw is not None:
        stack_color = _as_str(stack_raw, f"{where}.StackColor")

    trigger_found, trigger_raw = _lookup(raw, "TriggerDescription", "trigger_description")
    trigger = {key: "" for key in TRIGGER_DESCRIPTION_KEYS}
    if trigger_found and trigger_raw is not None:
        _require(isinstance(trigger_raw, dict), f"{where}.TriggerDescription must be an object")
        trigger_aliases = {
            "long_touch": ("LongTouch", "long_touch"),
            "push": ("Push", "push"),
            "rotate": ("Rotate", "rotate"),
            "touch": ("Touch", "touch"),
        }
        for field_name, aliases in trigger_aliases.items():
            present, value = _lookup(trigger_raw, *aliases)
            if present and value is not None:
                trigger[field_name] = _as_str(value, f"{where}.TriggerDescription.{field_name}")

    bg_found, bg_raw = _lookup(raw, "Background", "background")
    background = ""
    if bg_found and bg_raw is not None:
        bg_text = _as_str(bg_raw, f"{where}.Background")
        if bg_text:
            background = convert_icon(os.path.join(str(plugin_dir), bg_text))

    layout_found, layout_raw = _lookup(raw, "layout", "Layout")
    if layout_found and layout_raw is not None:
        layout = _as_str(layout_raw, f"{where}.layout")
        if not layout:
            layout = "$X1"
    else:
        layout = "$X1"

    return {
        "icon": icon,
        "stack_color": stack_color,
        "trigger_description": trigger,
        "background": background,
        "layout": layout,
    }


def normalize_manifest_action(
    raw: dict[str, Any],
    plugin_dir: Path,
    plugin_dir_name: str,
    default_property_inspector: str,
    *,
    uuid_fallback: str | None = None,
    name_fallback: str | None = None,
) -> dict[str, Any]:
    """Build OpenDeck's in-memory/serialised Action from a plugin manifest action."""
    _require(isinstance(raw, dict), "manifest action must be an object")
    uuid_found, uuid_raw = _lookup(raw, "UUID", "uuid")
    if not uuid_found:
        _require(uuid_fallback is not None, "manifest action is missing UUID")
        uuid_raw = uuid_fallback
    uuid = _as_str(uuid_raw, "action.UUID", allow_empty=False)
    where = f"action {uuid}"

    name_found, name_raw = _lookup(raw, "Name", "name")
    if not name_found:
        name_raw = name_fallback if name_fallback is not None else uuid
    name = _as_str(name_raw, f"{where}.Name")

    tooltip_found, tooltip_raw = _lookup(raw, "Tooltip", "tooltip")
    tooltip = _as_str(tooltip_raw, f"{where}.Tooltip") if tooltip_found and tooltip_raw is not None else ""

    icon_found, icon_raw = _lookup(raw, "Icon", "icon")
    icon_text = _as_str(icon_raw, f"{where}.Icon") if icon_found and icon_raw is not None else ""
    icon = convert_icon(os.path.join(str(plugin_dir), icon_text)) if icon_text else ""

    disable_found, disable_raw = _lookup(
        raw, "DisableAutomaticStates", "disable_automatic_states"
    )
    disable_automatic_states = (
        _as_bool(disable_raw, f"{where}.DisableAutomaticStates")
        if disable_found and disable_raw is not None
        else False
    )

    visible_found, visible_raw = _lookup(raw, "VisibleInActionsList", "visible_in_action_list")
    visible_in_action_list = (
        _as_bool(visible_raw, f"{where}.VisibleInActionsList")
        if visible_found and visible_raw is not None
        else True
    )

    supported_found, supported_raw = _lookup(
        raw, "SupportedInMultiActions", "supported_in_multi_actions"
    )
    supported_in_multi_actions = (
        _as_bool(supported_raw, f"{where}.SupportedInMultiActions")
        if supported_found and supported_raw is not None
        else True
    )

    pi_found, pi_raw = _lookup(raw, "PropertyInspectorPath", "property_inspector")
    own_pi = _as_str(pi_raw, f"{where}.PropertyInspectorPath") if pi_found and pi_raw is not None else ""
    if own_pi:
        property_inspector = os.path.join(str(plugin_dir), own_pi)
    elif default_property_inspector:
        property_inspector = os.path.join(str(plugin_dir), default_property_inspector)
    else:
        property_inspector = ""

    controllers_found, controllers_raw = _lookup(raw, "Controllers", "controllers")
    if controllers_found and controllers_raw is not None:
        _require(
            isinstance(controllers_raw, list),
            f"{where}.Controllers must be a list",
        )
        controllers = [
            _as_str(item, f"{where}.Controllers[]") for item in controllers_raw
        ]
    else:
        controllers = ["Keypad"]

    encoder_found, encoder_raw = _lookup(raw, "Encoder", "encoder")
    encoder = (
        normalize_encoder(encoder_raw, plugin_dir, f"{where}.Encoder")
        if encoder_found and encoder_raw is not None
        else None
    )

    states_found, states_raw = _lookup(raw, "States", "states")
    if not states_found or states_raw is None:
        raise ConversionError(f"{where}: manifest action is missing States")
    _require(isinstance(states_raw, list), f"{where}.States must be a list")
    if not states_raw:
        raise ConversionError(f"{where}.States must not be empty")
    states = [
        _resolve_manifest_state(state, icon, plugin_dir, f"{where}.States[{index}]")
        for index, state in enumerate(states_raw)
    ]

    return {
        "name": name,
        "uuid": uuid,
        "plugin": plugin_dir_name,
        "tooltip": tooltip,
        "icon": icon,
        "disable_automatic_states": disable_automatic_states,
        "visible_in_action_list": visible_in_action_list,
        "supported_in_multi_actions": supported_in_multi_actions,
        "property_inspector": property_inspector,
        "controllers": controllers,
        "encoder": encoder,
        "states": states,
    }


def synthetic_starterpack_action() -> dict[str, Any]:
    """Fallback Starter Pack Switch Profile action when its plugin manifest isn't installed."""
    state = default_action_state()
    state["image"] = ""
    return {
        "name": "Switch Profile",
        "uuid": STARTERPACK_SWITCH_PROFILE,
        "plugin": STARTERPACK_PLUGIN_DIR,
        "tooltip": "Switch the selected profile",
        "icon": "",
        "disable_automatic_states": False,
        "visible_in_action_list": True,
        "supported_in_multi_actions": True,
        "property_inspector": "",
        "controllers": ["Keypad", "Encoder"],
        "encoder": None,
        "states": [state],
    }


def load_manifest(plugin_dir: Path) -> dict[str, Any]:
    manifest_path = plugin_dir / "manifest.json"
    if not manifest_path.is_file():
        raise ConversionError(f"{manifest_path} does not exist (not an OpenDeck plugin dir)")
    try:
        text = manifest_path.read_text(encoding="utf-8-sig")
        data = json.loads(text)
    except (OSError, json.JSONDecodeError) as exc:
        raise ConversionError(f"cannot read {manifest_path}: {exc}") from exc
    if not isinstance(data, dict):
        raise ConversionError(f"{manifest_path}: manifest root must be an object")
    return data


def _manifest_action_index(manifest: dict[str, Any]) -> dict[str, dict[str, Any]]:
    actions_found, raw_actions = _lookup(manifest, "Actions", "actions")
    if not actions_found or raw_actions is None:
        return {}
    if not isinstance(raw_actions, list):
        raise ConversionError("manifest.json: Actions must be a list")
    index: dict[str, dict[str, Any]] = {}
    for raw in raw_actions:
        if not isinstance(raw, dict):
            raise ConversionError("manifest.json: every Actions entry must be an object")
        uuid_found, uuid_raw = _lookup(raw, "UUID", "uuid")
        if not uuid_found or not isinstance(uuid_raw, str) or not uuid_raw:
            raise ConversionError("manifest.json: an Actions entry has no UUID")
        if uuid_raw in index:
            raise ConversionError(f"manifest.json: duplicate action UUID {uuid_raw}")
        index[uuid_raw] = raw
    return index


# ---------------------------------------------------------------------------
# OpenDeck schema validation
# ---------------------------------------------------------------------------


def _validate_action_state(state: Any, where: str) -> None:
    _require(isinstance(state, dict), f"schema: {where} must be an object")
    _require(
        set(state.keys()) == set(ACTION_STATE_KEYS),
        f"schema: {where} fields are {sorted(state.keys())}, expected {sorted(ACTION_STATE_KEYS)}",
    )
    _as_str(state["image"], f"schema: {where}.image")
    for nullable in ("image_override", "text_override"):
        if state[nullable] is not None:
            _as_str(state[nullable], f"schema: {where}.{nullable}")
    _as_int(state["image_scale"], f"schema: {where}.image_scale", maximum=255)
    for field_name in (
        "background_colour",
        "name",
        "text",
        "colour",
        "stroke_colour",
        "alignment",
        "family",
        "style",
    ):
        _as_str(state[field_name], f"schema: {where}.{field_name}")
    for field_name in ("show", "underline"):
        _as_bool(state[field_name], f"schema: {where}.{field_name}")
    for field_name in ("size", "stroke_size"):
        _as_int(state[field_name], f"schema: {where}.{field_name}", maximum=65535)


def _validate_encoder(encoder: Any, where: str) -> None:
    _require(isinstance(encoder, dict), f"schema: {where} must be an object or null")
    _require(
        set(encoder.keys()) == set(ENCODER_KEYS),
        f"schema: {where} fields are {sorted(encoder.keys())}, expected {sorted(ENCODER_KEYS)}",
    )
    for field_name in ("icon", "stack_color", "background", "layout"):
        _as_str(encoder[field_name], f"schema: {where}.{field_name}")
    trigger = encoder["trigger_description"]
    _require(isinstance(trigger, dict), f"schema: {where}.trigger_description must be an object")
    _require(
        set(trigger.keys()) == set(TRIGGER_DESCRIPTION_KEYS),
        f"schema: {where}.trigger_description fields are {sorted(trigger.keys())}",
    )
    for field_name in TRIGGER_DESCRIPTION_KEYS:
        _as_str(trigger[field_name], f"schema: {where}.trigger_description.{field_name}")


def _validate_action(action: Any, where: str) -> None:
    _require(isinstance(action, dict), f"schema: {where} must be an object")
    _require(
        set(action.keys()) == set(ACTION_KEYS),
        f"schema: {where} fields are {sorted(action.keys())}, expected {sorted(ACTION_KEYS)}",
    )
    for field_name in ("name", "uuid", "plugin", "tooltip", "icon"):
        _as_str(action[field_name], f"schema: {where}.{field_name}")
    _require(action["uuid"] != "", f"schema: {where}.uuid must not be empty")
    _require(action["plugin"] != "", f"schema: {where}.plugin must not be empty")
    for field_name in (
        "disable_automatic_states",
        "visible_in_action_list",
        "supported_in_multi_actions",
    ):
        _as_bool(action[field_name], f"schema: {where}.{field_name}")
    _as_str(action["property_inspector"], f"schema: {where}.property_inspector")
    _require(isinstance(action["controllers"], list), f"schema: {where}.controllers must be a list")
    for controller in action["controllers"]:
        _as_str(controller, f"schema: {where}.controllers[]")
    if action["encoder"] is not None:
        _validate_encoder(action["encoder"], f"{where}.encoder")
    _require(isinstance(action["states"], list), f"schema: {where}.states must be a list")
    _require(len(action["states"]) > 0, f"schema: {where}.states must not be empty")
    for index, state in enumerate(action["states"]):
        _validate_action_state(state, f"{where}.states[{index}]")


def _validate_disk_instance(
    instance: Any,
    where: str,
    *,
    depth: int = 0,
    expected_controller: str | None = None,
    expected_position: int | None = None,
) -> None:
    _require(isinstance(instance, dict), f"schema: {where} must be an object or null")
    _require(
        set(instance.keys()) == set(DISK_INSTANCE_KEYS),
        f"schema: {where} fields are {sorted(instance.keys())}, expected {sorted(DISK_INSTANCE_KEYS)}",
    )
    _validate_action(instance["action"], f"{where}.action")

    context = instance["context"]
    _require(isinstance(context, str), f"schema: {where}.context must be a string")
    match = CONTEXT_RE.fullmatch(context)
    _require(
        match is not None,
        f"schema: {where}.context {context!r} is not 'Controller.position.index'",
    )
    assert match is not None
    controller, position_text, index_text = match.groups()
    position = int(position_text)
    index = int(index_text)
    _require(position <= 255, f"schema: {where}.context position {position} exceeds u8")
    _require(index <= 65535, f"schema: {where}.context index {index} exceeds u16")
    if expected_controller is not None:
        _require(
            controller == expected_controller,
            f"schema: {where}.context controller {controller!r} should be {expected_controller!r}",
        )
    if expected_position is not None:
        _require(
            position == expected_position,
            f"schema: {where}.context position {position} should be {expected_position}",
        )
    if depth == 0:
        _require(index == 0, f"schema: {where}.context index {index} should be 0 for a top-level slot")

    states = instance["states"]
    _require(isinstance(states, list), f"schema: {where}.states must be a list")
    _require(len(states) > 0, f"schema: {where}.states must not be empty")
    for state_index, state in enumerate(states):
        _validate_action_state(state, f"{where}.states[{state_index}]")
    current_state = _as_int(instance["current_state"], f"schema: {where}.current_state")
    _require(
        current_state < len(states),
        f"schema: {where}.current_state {current_state} exceeds states length {len(states)}",
    )
    try:
        json.dumps(instance["settings"], allow_nan=False)
    except (TypeError, ValueError) as exc:
        raise ConversionError(f"schema: {where}.settings is not valid JSON: {exc}") from exc

    children = instance["children"]
    if children is not None:
        _require(isinstance(children, list), f"schema: {where}.children must be null or a list")
        for child_index, child in enumerate(children):
            _validate_disk_instance(
                child,
                f"{where}.children[{child_index}]",
                depth=depth + 1,
                expected_controller=controller,
                expected_position=position,
            )


def validate_disk_profile(profile: Any, shape: "Shape | None" = None) -> None:
    """Validate a generated profile against OpenDeck v2.14.3's DiskProfile schema."""
    _require(isinstance(profile, dict), "schema: profile root must be an object")
    _require(
        set(profile.keys()) == set(DISK_PROFILE_KEYS),
        f"schema: profile fields are {sorted(profile.keys())}, expected {sorted(DISK_PROFILE_KEYS)}",
    )
    controllers = (("keys", "Keypad"), ("sliders", "Encoder"), ("infobars", "Infobar"))
    for field_name, controller in controllers:
        slots = profile[field_name]
        _require(isinstance(slots, list), f"schema: profile.{field_name} must be a list")
        for position, instance in enumerate(slots):
            if instance is None:
                continue
            _validate_disk_instance(
                instance,
                f"profile.{field_name}[{position}]",
                expected_controller=controller,
                expected_position=position,
            )
    if shape is not None:
        _require(
            len(profile["keys"]) == shape.keys_count,
            f"schema: keys length {len(profile['keys'])} != rows*columns+touchpoints ({shape.keys_count})",
        )
        _require(
            len(profile["sliders"]) == shape.encoders,
            f"schema: sliders length {len(profile['sliders'])} != encoders ({shape.encoders})",
        )
        _require(
            len(profile["infobars"]) == shape.infobars,
            f"schema: infobars length {len(profile['infobars'])} != infobars ({shape.infobars})",
        )


# ---------------------------------------------------------------------------
# Bundle inspection and conversion
# ---------------------------------------------------------------------------


@dataclass
class Shape:
    rows: int
    columns: int
    encoders: int
    touchpoints: int = 0
    infobars: int = 0
    dial_columns: int = 1

    @property
    def keys_count(self) -> int:
        return self.rows * self.columns + self.touchpoints


@dataclass
class PageRef:
    dir_name: str
    name: str
    manifest: dict[str, Any]
    uuid: str | None = None
    is_folder: bool = False


@dataclass
class PageResult:
    page_name: str
    profile_id: str
    target_path: Path
    data: dict[str, Any]
    is_folder: bool
    status: str  # "written", "dry-run", "skipped"
    images: list[Path] = field(default_factory=list)


@dataclass
class BundleResult:
    profile_name: str
    source: Path
    device_id: str
    shape: Shape
    pages: list[PageResult]
    warnings: list[str]

    @property
    def written(self) -> int:
        return sum(1 for page in self.pages if page.status == "written")

    @property
    def skipped(self) -> int:
        return sum(1 for page in self.pages if page.status == "skipped")


def _parse_at(at: Any, where: str) -> tuple[int, int]:
    """Parse an Elgato ``"column,row"`` key position."""
    if not isinstance(at, str) or "," not in at:
        raise ConversionError(f"{where}: position {at!r} is not 'column,row'")
    left, right = at.split(",", 1)
    try:
        column = int(left.strip())
        row = int(right.strip())
    except ValueError as exc:
        raise ConversionError(f"{where}: position {at!r} is not numeric") from exc
    _require(column >= 0 and row >= 0, f"{where}: position {at!r} is negative")
    _require(column <= 255 and row <= 255, f"{where}: position {at!r} is too large")
    return column, row


def _iter_controller_actions(manifest: dict[str, Any]) -> Iterable[tuple[str, str, dict[str, Any]]]:
    found, controllers = _lookup(manifest, "Controllers", "controllers")
    if not found or controllers is None:
        return
    if not isinstance(controllers, list):
        return
    for block in controllers:
        if not isinstance(block, dict):
            continue
        type_found, raw_type = _lookup(block, "Type", "type")
        if not type_found or not isinstance(raw_type, str):
            continue
        actions_found, actions = _lookup(block, "Actions", "actions")
        if not actions_found or actions is None:
            continue
        if not isinstance(actions, dict):
            continue
        for at, entry in actions.items():
            if isinstance(entry, dict):
                yield raw_type, at, entry


class Bundle:
    """Parsed .streamDeckProfile zip: top manifest, pages, folders and image lookup."""

    def __init__(self, path: Path):
        self.path = path
        if not path.is_file():
            raise ConversionError(f"{path}: profile file does not exist")
        try:
            self.zf = zipfile.ZipFile(path)
        except (OSError, zipfile.BadZipFile) as exc:
            raise ConversionError(f"{path}: not a valid .streamDeckProfile zip: {exc}") from exc
        self._names = self.zf.namelist()
        self._name_set = set(self._names)

        manifest_candidates = []
        if "manifest.json" in self._name_set:
            manifest_candidates.append(("", "manifest.json"))
        for name in self._names:
            parts = name.split("/")
            if len(parts) == 2 and parts[1] == "manifest.json":
                manifest_candidates.append((parts[0] + "/", name))
        if not manifest_candidates:
            raise ConversionError(f"{path}: no .sdProfile/manifest.json inside archive")
        # Prefer an inner `<uuid>.sdProfile/` bundle manifest.
        manifest_candidates.sort(
            key=lambda item: (not item[0].rstrip("/").endswith(".sdProfile"), item[1])
        )
        self.inner_prefix, manifest_name = manifest_candidates[0]
        try:
            self.manifest = json.loads(self.zf.read(manifest_name).decode("utf-8-sig"))
        except (KeyError, UnicodeDecodeError, json.JSONDecodeError, OSError) as exc:
            raise ConversionError(f"{path}: cannot read bundle manifest: {exc}") from exc
        if not isinstance(self.manifest, dict):
            raise ConversionError(f"{path}: bundle manifest must be an object")

        name_found, raw_name = _lookup(self.manifest, "Name", "name")
        if not name_found or not isinstance(raw_name, str) or not raw_name:
            fallback_found, fallback_name = _lookup(
                self.manifest, "PreconfiguredName", "preconfigured_name"
            )
            raw_name = fallback_name if fallback_found and fallback_name else path.stem
        self.profile_name = safe_component(raw_name, "profile")

        device_found, raw_device = _lookup(self.manifest, "Device", "device")
        self.model = ""
        if device_found and isinstance(raw_device, dict):
            model_found, raw_model = _lookup(raw_device, "Model", "model")
            if model_found and isinstance(raw_model, str):
                self.model = raw_model
        installed_found, raw_installed = _lookup(
            self.manifest, "InstalledByPluginUUID", "installed_by_plugin_uuid"
        )
        self.installed_by = (
            raw_installed if installed_found and isinstance(raw_installed, str) else ""
        )

        self.page_manifests: dict[str, dict[str, Any]] = {}
        page_manifest_re = re.compile(
            r"^" + re.escape(self.inner_prefix) + r"Profiles/([^/]+)/manifest\.json$"
        )
        for name in self._names:
            match = page_manifest_re.fullmatch(name)
            if not match:
                continue
            try:
                data = json.loads(self.zf.read(name).decode("utf-8-sig"))
            except (UnicodeDecodeError, json.JSONDecodeError, OSError) as exc:
                raise ConversionError(f"{path}: cannot read page manifest {name}: {exc}") from exc
            if not isinstance(data, dict):
                raise ConversionError(f"{path}: page manifest {name} must be an object")
            self.page_manifests[match.group(1)] = data

        pages_found, pages_obj = _lookup(self.manifest, "Pages", "pages")
        if not pages_found or not isinstance(pages_obj, dict):
            raise ConversionError(f"{path}: bundle manifest has no Pages object")
        list_found, raw_page_uuids = _lookup(pages_obj, "Pages", "pages")
        if not list_found or not isinstance(raw_page_uuids, list):
            raise ConversionError(f"{path}: bundle manifest Pages.Pages must be a list")
        default_found, default_uuid = _lookup(pages_obj, "Default", "default")

        self.main_pages: list[PageRef] = []
        seen_dirs: set[str] = set()
        for raw_uuid in raw_page_uuids:
            if not isinstance(raw_uuid, str):
                raise ConversionError(f"{path}: page UUID must be a string")
            dir_name = page_directory(raw_uuid)
            if dir_name not in self.page_manifests:
                raise ConversionError(
                    f"{path}: page {raw_uuid} ({dir_name}) has no manifest in the archive"
                )
            page_manifest = self.page_manifests[dir_name]
            name_found, raw_name = _lookup(page_manifest, "Name", "name")
            page_name = safe_component(
                raw_name if name_found else "", f"page {raw_uuid} in {path.name}"
            )
            self.main_pages.append(
                PageRef(dir_name=dir_name, name=page_name, manifest=page_manifest, uuid=raw_uuid)
            )
            seen_dirs.add(dir_name)
        if not self.main_pages:
            raise ConversionError(f"{path}: bundle has no pages")

        self.default_dir: str | None = None
        if default_found and isinstance(default_uuid, str) and default_uuid:
            try:
                self.default_dir = page_directory(default_uuid)
            except ConversionError:
                self.default_dir = None

        self.folder_pages: list[PageRef] = []
        for dir_name, page_manifest in sorted(self.page_manifests.items()):
            if dir_name in seen_dirs or dir_name == self.default_dir:
                continue
            name_found, raw_name = _lookup(page_manifest, "Name", "name")
            if not name_found or not isinstance(raw_name, str) or not raw_name.strip():
                continue
            page_name = safe_component(raw_name, f"folder page {dir_name} in {path.name}")
            self.folder_pages.append(
                PageRef(dir_name=dir_name, name=page_name, manifest=page_manifest, is_folder=True)
            )
        self.folder_pages.sort(key=lambda page: page.name)

        # Resolve folder target UUIDs from every openchild action in the archive.
        self.uuid_to_dir: dict[str, str] = {
            page.uuid: page.dir_name for page in self.main_pages if page.uuid is not None
        }
        for page in self.main_pages + self.folder_pages:
            for _controller, _at, entry in _iter_controller_actions(page.manifest):
                if entry.get("UUID") != OPEN_CHILD:
                    continue
                settings = entry.get("Settings")
                if not isinstance(settings, dict):
                    continue
                target_uuid = settings.get("ProfileUUID", settings.get("profile_uuid"))
                if not isinstance(target_uuid, str) or not target_uuid:
                    continue
                try:
                    target_dir = page_directory(target_uuid)
                except ConversionError:
                    continue
                self.uuid_to_dir[target_uuid] = target_dir
        self.page_by_dir: dict[str, PageRef] = {
            page.dir_name: page for page in self.main_pages + self.folder_pages
        }
        # Attach folder page UUIDs where an openchild action named them.
        for uuid, target_dir in self.uuid_to_dir.items():
            page = self.page_by_dir.get(target_dir)
            if page is not None and page.uuid is None:
                page.uuid = uuid
        self.page_by_uuid: dict[str, PageRef] = {
            page.uuid: page
            for page in self.main_pages + self.folder_pages
            if page.uuid is not None
        }
        self.folder_by_dir: dict[str, PageRef] = {
            page.dir_name: page for page in self.folder_pages
        }
        # Parent of each folder page: the page holding its openchild key.
        self.parent_of_folder_dir: dict[str, str] = {}
        for page in self.main_pages + self.folder_pages:
            for _controller, _at, entry in _iter_controller_actions(page.manifest):
                if entry.get("UUID") != OPEN_CHILD:
                    continue
                settings = entry.get("Settings")
                if not isinstance(settings, dict):
                    continue
                target_uuid = settings.get("ProfileUUID", settings.get("profile_uuid"))
                if not isinstance(target_uuid, str):
                    continue
                try:
                    target_dir = page_directory(target_uuid)
                except ConversionError:
                    continue
                if target_dir in self.folder_by_dir:
                    self.parent_of_folder_dir.setdefault(target_dir, page.name)

    def close(self) -> None:
        self.zf.close()

    def read_image(self, page_dir: str, relative: str) -> bytes | None:
        """Read an image belonging to a page manifest from the archive."""
        cleaned = relative.replace("\\", "/").lstrip("/")
        if any(part == ".." for part in cleaned.split("/")):
            return None
        candidate = f"{self.inner_prefix}Profiles/{page_dir}/{cleaned}"
        if candidate in self._name_set:
            try:
                return self.zf.read(candidate)
            except OSError:
                return None
        return None

    def all_pages(self) -> list[PageRef]:
        return self.main_pages + self.folder_pages


def _shape_hint(model: str) -> dict[str, int] | None:
    normalized = model.strip().upper()
    if normalized in MODEL_SHAPES:
        return MODEL_SHAPES[normalized]
    for prefix, shape in MODEL_PREFIX_SHAPES:
        if normalized.startswith(prefix):
            return shape
    return None


def determine_shape(
    bundle: Bundle, overrides: dict[str, int | None] | None = None
) -> tuple[Shape, list[str]]:
    """Infer rows/columns/dials from the bundle, using OpenDeck device hints where known."""
    overrides = overrides or {}
    warnings: list[str] = []
    max_col = -1
    max_row = -1
    encoder_positions: list[tuple[int, int]] = []

    for page in bundle.all_pages():
        for controller, at, _entry in _iter_controller_actions(page.manifest):
            if controller == "Keypad":
                column, row = _parse_at(at, f"{bundle.path.name}:{page.name}")
                max_col = max(max_col, column)
                max_row = max(max_row, row)
            elif controller == "Encoder":
                column, row = _parse_at(at, f"{bundle.path.name}:{page.name}")
                encoder_positions.append((column, row))

    inferred_columns = max_col + 1 if max_col >= 0 else None
    inferred_rows = max_row + 1 if max_row >= 0 else None
    hint = _shape_hint(bundle.model) if bundle.model else None

    def choose(name: str, inferred: int | None, hint_value: int | None) -> int:
        override = overrides.get(name)
        if override is not None:
            _as_int(override, f"--{name}", minimum=1 if name in ("rows", "columns") else 0)
            return int(override)
        if hint_value is not None:
            value = hint_value
            if inferred is not None and inferred > value:
                warnings.append(
                    f"{bundle.profile_name}: profile places keys outside the known "
                    f"{bundle.model} grid; expanding {name} from {value} to {inferred}"
                )
                value = inferred
            return value
        if inferred is not None:
            return inferred
        return 1 if name in ("rows", "columns") else 0

    columns = choose("columns", inferred_columns, hint["columns"] if hint else None)
    rows = choose("rows", inferred_rows, hint["rows"] if hint else None)

    if overrides.get("touchpoints") is not None:
        touchpoints = _as_int(overrides["touchpoints"], "--touchpoints", minimum=0)
    else:
        touchpoints = int(hint["touchpoints"]) if hint else 0

    if overrides.get("infobars") is not None:
        infobars = _as_int(overrides["infobars"], "--infobars", minimum=0)
    else:
        infobars = int(hint["infobars"]) if hint else 0

    if encoder_positions:
        dial_columns = max(column for column, _row in encoder_positions) + 1
        dial_rows = max(row for _column, row in encoder_positions) + 1
        inferred_encoders = dial_columns * dial_rows
    else:
        dial_columns = 1
        inferred_encoders = 0

    if overrides.get("encoders") is not None:
        encoders = _as_int(overrides["encoders"], "--encoders", minimum=0)
    else:
        hint_encoders = int(hint["encoders"]) if hint else 0
        encoders = hint_encoders
        if inferred_encoders > encoders:
            if hint_encoders:
                warnings.append(
                    f"{bundle.profile_name}: profile uses {inferred_encoders} dial positions, "
                    f"more than the known {bundle.model} count {hint_encoders}; expanding sliders"
                )
            encoders = inferred_encoders

    if encoder_positions:
        highest_encoder_index = max(
            row * dial_columns + column for column, row in encoder_positions
        )
        if overrides.get("encoders") is not None:
            if highest_encoder_index >= encoders:
                raise ConversionError(
                    f"{bundle.profile_name}: encoder position maps to slider {highest_encoder_index}, "
                    f"outside --encoders {encoders}"
                )
        elif highest_encoder_index >= encoders:
            encoders = highest_encoder_index + 1

    shape = Shape(
        rows=rows,
        columns=columns,
        encoders=encoders,
        touchpoints=touchpoints,
        infobars=infobars,
        dial_columns=dial_columns,
    )
    return shape, warnings


class BundleConverter:
    """Converts one .streamDeckProfile bundle page by page."""

    def __init__(
        self,
        bundle: Bundle,
        plugin_dir: Path,
        plugin_manifest: dict[str, Any],
        config_dir: Path,
        device_id: str,
        shape: Shape,
    ):
        self.bundle = bundle
        self.plugin_dir = plugin_dir
        self.plugin_dir_name = plugin_dir.name
        self.plugin_manifest = plugin_manifest
        self.config_dir = config_dir
        self.device_id = device_id
        self.shape = shape
        self.warnings: list[str] = []

        self.actions_index = _manifest_action_index(plugin_manifest)
        pi_found, raw_pi = _lookup(
            plugin_manifest, "PropertyInspectorPath", "property_inspector_path"
        )
        self.default_pi = raw_pi if pi_found and isinstance(raw_pi, str) else ""
        self._normalized_actions: dict[str, dict[str, Any]] = {}
        self._unknown_warned: set[str] = set()
        self._starterpack_action: dict[str, Any] | None = None

    def warn(self, message: str) -> None:
        self.warnings.append(message)

    def _normalized_manifest_action(self, uuid: str) -> dict[str, Any] | None:
        if uuid not in self.actions_index:
            return None
        if uuid not in self._normalized_actions:
            self._normalized_actions[uuid] = normalize_manifest_action(
                self.actions_index[uuid],
                self.plugin_dir,
                self.plugin_dir_name,
                self.default_pi,
                uuid_fallback=uuid,
            )
        return copy.deepcopy(self._normalized_actions[uuid])

    def _fallback_action(self, entry: dict[str, Any], controller: str) -> dict[str, Any]:
        uuid = entry.get("UUID")
        if not isinstance(uuid, str) or not uuid:
            raise ConversionError("action entry has no UUID")
        if uuid not in self._unknown_warned:
            self._unknown_warned.add(uuid)
            self.warn(
                f"{self.bundle.profile_name}: action {uuid} is not in "
                f"{self.plugin_dir.name}/manifest.json; preserved as a best-effort action"
            )
        name_found, raw_name = _lookup(entry, "Name", "name")
        name = raw_name if name_found and isinstance(raw_name, str) and raw_name else uuid
        plugin = "unknown"
        plugin_found, raw_plugin = _lookup(entry, "Plugin", "plugin")
        if plugin_found and isinstance(raw_plugin, dict):
            plugin_uuid_found, plugin_uuid = _lookup(raw_plugin, "UUID", "uuid")
            if plugin_uuid_found and isinstance(plugin_uuid, str) and plugin_uuid:
                plugin = plugin_uuid
        states_found, raw_states = _lookup(entry, "States", "states")
        state_count = len(raw_states) if states_found and isinstance(raw_states, list) else 0
        states = []
        for _index in range(max(1, state_count)):
            state = default_action_state()
            state["image"] = ""
            states.append(state)
        return {
            "name": name,
            "uuid": uuid,
            "plugin": plugin,
            "tooltip": "",
            "icon": "",
            "disable_automatic_states": False,
            "visible_in_action_list": True,
            "supported_in_multi_actions": True,
            "property_inspector": "",
            "controllers": [controller],
            "encoder": None,
            "states": states,
        }

    def _starterpack_switch_action(self) -> dict[str, Any]:
        if self._starterpack_action is not None:
            return copy.deepcopy(self._starterpack_action)
        starterpack_dir = self.config_dir / "plugins" / STARTERPACK_PLUGIN_DIR
        action = None
        if (starterpack_dir / "manifest.json").is_file():
            try:
                manifest = load_manifest(starterpack_dir)
                raw = _manifest_action_index(manifest).get(STARTERPACK_SWITCH_PROFILE)
                if raw is not None:
                    pi_found, raw_pi = _lookup(
                        manifest, "PropertyInspectorPath", "property_inspector_path"
                    )
                    action = normalize_manifest_action(
                        raw,
                        starterpack_dir,
                        starterpack_dir.name,
                        raw_pi if pi_found and isinstance(raw_pi, str) else "",
                    )
            except ConversionError as exc:
                self.warn(
                    f"{self.bundle.profile_name}: could not read Starter Pack manifest "
                    f"({exc}); using a synthetic Switch Profile action"
                )
        if action is None:
            action = synthetic_starterpack_action()
        self._starterpack_action = action
        return copy.deepcopy(action)

    def _resolve_bundle_image(
        self,
        page: PageRef,
        image_value: Any,
        controller: str,
        position: int,
        state_index: int,
        context_index: int,
        profile_id: str,
        images_out: list[tuple[Path, bytes]],
        where: str,
    ) -> str | None:
        """Resolve a state Image override; return the value to store in the state."""
        image = _as_str(image_value, f"{where}.image")
        if image in ("", "actionDefaultImage"):
            return None
        if image.startswith("data:"):
            # Mirror OpenDeck's DiskActionInstance::from data-URI handling.
            if "," not in image:
                self.warn(f"{where}: malformed data URI image; keeping inherited image")
                return None
            header, payload = image.split(",", 1)
            ext = header.split("/")[1].split(";")[0].split("+")[0] if "/" in header else "png"
            try:
                if ";base64," in image:
                    data = base64.b64decode(payload)
                else:
                    data = payload.encode("utf-8")
            except (ValueError, binascii.Error):
                self.warn(f"{where}: undecodable data URI image; keeping inherited image")
                return None
        else:
            cleaned = image.replace("\\", "/").lstrip("/")
            data = self.bundle.read_image(page.dir_name, cleaned)
            if data is None:
                absolute = Path(image)
                if absolute.is_absolute() and absolute.is_file():
                    return str(absolute)
                self.warn(f"{where}: image {image!r} is not in the bundle; keeping inherited image")
                return None
            ext = Path(cleaned).suffix.lstrip(".") or "png"

        filename = f"{state_index}.{ext.lower()}"
        context_key = f"{controller}.{position}.{context_index}"
        target = (
            self.config_dir
            / "images"
            / self.device_id
            / profile_id
            / context_key
            / filename
        )
        images_out.append((target, data))
        return filename

    def _convert_plain_entry(
        self,
        page: PageRef,
        controller: str,
        position: int,
        entry: dict[str, Any],
        images_out: list[tuple[Path, bytes]],
        *,
        action_override: dict[str, Any] | None = None,
        settings_override: Any = None,
        use_settings_override: bool = False,
    ) -> dict[str, Any]:
        uuid = entry.get("UUID")
        if not isinstance(uuid, str) or not uuid:
            raise ConversionError(f"{self.bundle.path.name}:{page.name}: action entry has no UUID")

        if action_override is not None:
            action = copy.deepcopy(action_override)
        else:
            known = self._normalized_manifest_action(uuid)
            action = known if known is not None else self._fallback_action(entry, controller)

        where_base = f"{self.bundle.profile_name}/{page.name} slot {controller}.{position}"
        profile_id = f"{self.bundle.profile_name}/{page.name}"

        instance_states = [copy.deepcopy(state) for state in action["states"]]
        if not instance_states:
            state = default_action_state()
            state["image"] = action.get("icon", "")
            instance_states = [state]

        states_found, raw_entry_states = _lookup(entry, "States", "states")
        if not states_found or raw_entry_states is None:
            raw_entry_states = []
        if not isinstance(raw_entry_states, list):
            raise ConversionError(f"{where_base}: States must be a list")

        for index, raw_state in enumerate(raw_entry_states):
            if not isinstance(raw_state, dict):
                self.warn(f"{where_base}: state {index} is not an object; ignoring it")
                continue
            if index >= len(instance_states):
                state = default_action_state()
                state["image"] = action.get("icon", "")
                instance_states.append(state)

            def image_handler(
                target: dict[str, Any],
                value: Any,
                location: str,
                *,
                state_index: int = index,
            ) -> None:
                resolved = self._resolve_bundle_image(
                    page,
                    value,
                    controller,
                    position,
                    state_index,
                    0,
                    profile_id,
                    images_out,
                    location,
                )
                if resolved is not None:
                    target["image"] = resolved

            _apply_state_fields(
                instance_states[index],
                raw_state,
                f"{where_base}.States[{index}]",
                image_handler=image_handler,
            )

        while len(action["states"]) < len(instance_states):
            action["states"].append(copy.deepcopy(instance_states[len(action["states"])]))

        if use_settings_override:
            settings = copy.deepcopy(settings_override)
        else:
            settings_found, raw_settings = _lookup(entry, "Settings", "settings")
            settings = copy.deepcopy(raw_settings) if settings_found else {}

        state_found, raw_current_state = _lookup(entry, "State", "state", "current_state")
        current_state = 0
        if state_found and raw_current_state is not None:
            if isinstance(raw_current_state, bool) or not isinstance(raw_current_state, int):
                self.warn(
                    f"{where_base}: State {raw_current_state!r} is not an integer; using 0"
                )
            elif raw_current_state < 0 or raw_current_state >= len(instance_states):
                self.warn(
                    f"{where_base}: State {raw_current_state} is out of range "
                    f"(0..{len(instance_states) - 1}); using 0"
                )
            else:
                current_state = raw_current_state

        # Serialise paths the way DiskActionInstance::from does: plugin images under the
        # OpenDeck config directory become config-relative; images extracted into
        # config/images/<device>/<profile>/<context>/ become bare filenames.
        context = f"{controller}.{position}.0"
        image_dir = (
            self.config_dir / "images" / self.device_id / profile_id / context
        )
        for state in instance_states:
            state["image"] = _normalize_disk_image(
                state["image"], self.config_dir, image_dir
            )
            if state["image_override"] is not None:
                state["image_override"] = _normalize_disk_image(
                    state["image_override"], self.config_dir, image_dir
                )
        action["icon"] = _normalize_disk_path(action["icon"], self.config_dir)
        action["property_inspector"] = _normalize_disk_path(
            action["property_inspector"], self.config_dir
        )
        for state in action["states"]:
            state["image"] = _normalize_disk_path(state["image"], self.config_dir)

        return {
            "action": action,
            "context": context,
            "states": instance_states,
            "current_state": current_state,
            "settings": settings,
            "children": None,
        }

    def _page_name_for_target_uuid(self, target_uuid: Any) -> str | None:
        if not isinstance(target_uuid, str) or not target_uuid:
            return None
        try:
            target_dir = page_directory(target_uuid)
        except ConversionError:
            return None
        page = self.bundle.page_by_dir.get(target_dir)
        return page.name if page is not None else None

    def _switch_profile_entry(
        self,
        page: PageRef,
        controller: str,
        position: int,
        entry: dict[str, Any],
        images_out: list[tuple[Path, bytes]],
        target_profile: str,
        *,
        original_settings: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        settings = (
            copy.deepcopy(original_settings)
            if isinstance(original_settings, dict)
            else {}
        )
        settings["profile"] = target_profile
        return self._convert_plain_entry(
            page,
            controller,
            position,
            entry,
            images_out,
            action_override=self._starterpack_switch_action(),
            settings_override=settings,
            use_settings_override=True,
        )

    def _convert_action_entry(
        self,
        page: PageRef,
        controller: str,
        position: int,
        at: str,
        entry: dict[str, Any],
        images_out: list[tuple[Path, bytes]],
    ) -> dict[str, Any]:
        uuid = entry.get("UUID")
        if not isinstance(uuid, str) or not uuid:
            raise ConversionError(
                f"{self.bundle.path.name}:{page.name} slot {at}: action entry has no UUID"
            )
        settings_found, raw_settings = _lookup(entry, "Settings", "settings")
        settings = raw_settings if settings_found and isinstance(raw_settings, dict) else {}

        if uuid == OPEN_CHILD:
            target_uuid = settings.get("ProfileUUID", settings.get("profile_uuid"))
            folder_name = self._page_name_for_target_uuid(target_uuid)
            if folder_name is not None:
                return self._switch_profile_entry(
                    page,
                    controller,
                    position,
                    entry,
                    images_out,
                    f"{self.bundle.profile_name}/{folder_name}",
                    original_settings=settings,
                )
            self.warn(
                f"{self.bundle.profile_name}/{page.name} slot {at}: Create Folder target "
                f"{target_uuid!r} does not match a page in this bundle; left untouched"
            )

        elif uuid == BACK_TO_PARENT:
            parent_name = self.bundle.parent_of_folder_dir.get(page.dir_name)
            if parent_name is None and self.bundle.main_pages:
                parent_name = self.bundle.main_pages[0].name
                self.warn(
                    f"{self.bundle.profile_name}/{page.name} slot {at}: no parent page found "
                    f"for folder; pointing Back at {parent_name!r}"
                )
            if parent_name is not None:
                return self._switch_profile_entry(
                    page,
                    controller,
                    position,
                    entry,
                    images_out,
                    f"{self.bundle.profile_name}/{parent_name}",
                    original_settings=settings,
                )
            self.warn(
                f"{self.bundle.profile_name}/{page.name} slot {at}: no parent page "
                f"available; left Open Parent Folder untouched"
            )

        elif uuid in PROFILE_SWITCH_UUIDS or (
            uuid.startswith("com.elgato.streamdeck.profile.switch")
        ):
            target: str | None = None
            for key in ("profile", "Profile"):
                value = settings.get(key)
                if isinstance(value, str) and value.strip():
                    mapped = self._page_name_for_target_uuid(value)
                    target = (
                        f"{self.bundle.profile_name}/{mapped}"
                        if mapped is not None
                        else value
                    )
                    break
            if target is None:
                for key in ("ProfileUUID", "profile_uuid", "profileId"):
                    value = settings.get(key)
                    mapped = self._page_name_for_target_uuid(value)
                    if mapped is not None:
                        target = f"{self.bundle.profile_name}/{mapped}"
                        break
            if target is not None:
                return self._switch_profile_entry(
                    page,
                    controller,
                    position,
                    entry,
                    images_out,
                    target,
                    original_settings=settings,
                )
            self.warn(
                f"{self.bundle.profile_name}/{page.name} slot {at}: could not resolve "
                f"profile switch target from {settings!r}; left untouched"
            )

        return self._convert_plain_entry(page, controller, position, entry, images_out)

    def convert_page(self, page: PageRef) -> tuple[dict[str, Any], list[tuple[Path, bytes]]]:
        keys: list[dict[str, Any] | None] = [None] * self.shape.keys_count
        sliders: list[dict[str, Any] | None] = [None] * self.shape.encoders
        infobars: list[dict[str, Any] | None] = [None] * self.shape.infobars
        images_out: list[tuple[Path, bytes]] = []

        controllers_found, raw_controllers = _lookup(page.manifest, "Controllers", "controllers")
        if controllers_found and raw_controllers is not None:
            if not isinstance(raw_controllers, list):
                raise ConversionError(
                    f"{self.bundle.path.name}: page {page.name} Controllers must be a list"
                )
            for block in raw_controllers:
                if not isinstance(block, dict):
                    continue
                type_found, raw_type = _lookup(block, "Type", "type")
                if not type_found or not isinstance(raw_type, str):
                    continue
                actions_found, actions = _lookup(block, "Actions", "actions")
                if not actions_found or actions is None:
                    continue
                if not isinstance(actions, dict):
                    raise ConversionError(
                        f"{self.bundle.path.name}: page {page.name} {raw_type} Actions "
                        f"must be an object"
                    )
                for at, entry in actions.items():
                    if not isinstance(entry, dict):
                        raise ConversionError(
                            f"{self.bundle.path.name}: page {page.name} slot {at} must be an object"
                        )
                    if raw_type == "Keypad":
                        column, row = _parse_at(at, f"{page.name} keypad")
                        if column >= self.shape.columns or row >= self.shape.rows:
                            raise ConversionError(
                                f"{self.bundle.profile_name}/{page.name}: key at {at} is outside "
                                f"the {self.shape.columns}x{self.shape.rows} grid (columns x rows)"
                            )
                        position = row * self.shape.columns + column
                        instance = self._convert_action_entry(
                            page, raw_type, position, at, entry, images_out
                        )
                        if keys[position] is not None:
                            raise ConversionError(
                                f"{self.bundle.profile_name}/{page.name}: two keys map to "
                                f"position {position} ({at})"
                            )
                        keys[position] = instance
                    elif raw_type == "Encoder":
                        column, row = _parse_at(at, f"{page.name} encoder")
                        position = row * self.shape.dial_columns + column
                        if position >= self.shape.encoders:
                            raise ConversionError(
                                f"{self.bundle.profile_name}/{page.name}: encoder at {at} maps to "
                                f"slider {position}, outside {self.shape.encoders} sliders"
                            )
                        instance = self._convert_action_entry(
                            page, raw_type, position, at, entry, images_out
                        )
                        if sliders[position] is not None:
                            raise ConversionError(
                                f"{self.bundle.profile_name}/{page.name}: two encoders map to "
                                f"slider {position} ({at})"
                            )
                        sliders[position] = instance
                    else:
                        self.warn(
                            f"{self.bundle.profile_name}/{page.name}: unsupported controller "
                            f"type {raw_type!r} at {at}; skipped"
                        )

        profile = {"keys": keys, "sliders": sliders, "infobars": infobars}
        return profile, images_out


def _atomic_write(path: Path, contents: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(path.name + ".temp")
    try:
        with open(temporary, "wb") as handle:
            handle.write(contents)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temporary, path)
    except OSError:
        try:
            temporary.unlink()
        except OSError:
            pass
        raise


def _json_bytes(profile: dict[str, Any]) -> bytes:
    return (json.dumps(profile, indent=2, ensure_ascii=False) + "\n").encode("utf-8")


def _normalize_disk_path(value: str, config_dir: Path) -> str:
    """Mirror DiskActionInstance::from's normalise_path (config-relative if under config)."""
    if not value or value.startswith(("data:", "opendeck/")):
        return value
    path = Path(value.replace("\\", "/"))
    if path.is_absolute():
        try:
            return path.relative_to(config_dir).as_posix()
        except ValueError:
            return path.as_posix()
    return path.as_posix()


def _normalize_disk_image(value: str, config_dir: Path, image_dir: Path) -> str:
    """Mirror DiskActionInstance::from's normalise_image for saved state images."""
    if not value or value.startswith(("data:", "opendeck/")):
        return value
    path = Path(value.replace("\\", "/"))
    if path.is_absolute():
        try:
            return path.relative_to(image_dir).as_posix()
        except ValueError:
            pass
    return _normalize_disk_path(value, config_dir)


def convert_profile_file(
    profile_path: Path,
    plugin_dir: Path,
    config_dir: Path,
    device_id: str,
    *,
    force: bool = False,
    dry_run: bool = False,
    overrides: dict[str, int | None] | None = None,
) -> BundleResult:
    """Convert one .streamDeckProfile file into OpenDeck profile JSON files."""
    safe_component(device_id, "device")
    profile_path = Path(profile_path).expanduser()
    plugin_dir = Path(os.path.abspath(os.path.expanduser(str(plugin_dir))))
    config_dir = Path(os.path.abspath(os.path.expanduser(str(config_dir))))

    plugin_manifest = load_manifest(plugin_dir)
    bundle = Bundle(profile_path)
    try:
        shape, shape_warnings = determine_shape(bundle, overrides)
        converter = BundleConverter(
            bundle,
            plugin_dir,
            plugin_manifest,
            config_dir,
            device_id,
            shape,
        )
        converter.warnings.extend(shape_warnings)

        converted: list[tuple[PageRef, dict[str, Any], list[tuple[Path, bytes]]]] = []
        # Main pages first (in bundle manifest order), then folder pages sorted by name.
        for page in bundle.all_pages():
            data, images = converter.convert_page(page)
            validate_disk_profile(data, shape=shape)
            converted.append((page, data, images))

        results: list[PageResult] = []
        for page, data, images in converted:
            profile_id = f"{bundle.profile_name}/{page.name}"
            safe_component(bundle.profile_name, "profile")
            safe_component(page.name, "page")
            target = (
                config_dir
                / PROFILES_SUBDIR
                / device_id
                / bundle.profile_name
                / f"{page.name}.json"
            )
            image_paths = [path for path, _bytes in images]
            if target.exists() and not force:
                status = "skipped"
            elif dry_run:
                status = "dry-run"
            else:
                for image_path, image_bytes in images:
                    if image_path.exists() and not force:
                        continue
                    _atomic_write(image_path, image_bytes)
                _atomic_write(target, _json_bytes(data))
                status = "written"
            results.append(
                PageResult(
                    page_name=page.name,
                    profile_id=profile_id,
                    target_path=target,
                    data=data,
                    is_folder=page.is_folder,
                    status=status,
                    images=image_paths,
                )
            )

        return BundleResult(
            profile_name=bundle.profile_name,
            source=profile_path,
            device_id=device_id,
            shape=shape,
            pages=results,
            warnings=list(converter.warnings),
        )
    finally:
        bundle.close()


def convert_plugin_dir(
    plugin_dir: Path,
    config_dir: Path,
    device_id: str,
    *,
    force: bool = False,
    dry_run: bool = False,
    overrides: dict[str, int | None] | None = None,
) -> list[BundleResult]:
    """Convert every profiles/*.streamDeckProfile bundle inside a plugin directory."""
    plugin_dir = Path(os.path.abspath(os.path.expanduser(str(plugin_dir))))
    if not plugin_dir.is_dir():
        raise ConversionError(f"{plugin_dir}: plugin directory does not exist")
    load_manifest(plugin_dir)  # fail early with a clear message
    profiles_dir = plugin_dir / PROFILES_SUBDIR
    bundles = sorted(profiles_dir.glob(f"*{PROFILE_SUFFIX}"))
    if not bundles:
        raise ConversionError(
            f"{profiles_dir}: no *{PROFILE_SUFFIX} bundles found; run `cargo xtask generate` "
            f"or pass --profile"
        )
    return [
        convert_profile_file(
            bundle,
            plugin_dir,
            config_dir,
            device_id,
            force=force,
            dry_run=dry_run,
            overrides=overrides,
        )
        for bundle in bundles
    ]


# ---------------------------------------------------------------------------
# Config/plugin discovery
# ---------------------------------------------------------------------------


def detect_config_dir(explicit: str | None) -> Path:
    if explicit:
        return Path(os.path.abspath(os.path.expanduser(explicit)))
    home = Path.home()
    xdg_config = Path(os.environ.get("XDG_CONFIG_HOME", str(home / ".config")))
    native = xdg_config / "opendeck"
    flatpak = home / ".var/app/me.amankhanna.opendeck/config/opendeck"
    in_flatpak = bool(os.environ.get("FLATPAK_ID")) or (
        os.environ.get("container", "").lower() == "flatpak"
    )
    if in_flatpak and flatpak.exists():
        return flatpak
    if native.exists():
        return native
    if flatpak.exists():
        return flatpak
    return native


def discover_devices(config_dir: Path) -> list[tuple[str, int]]:
    """List directories under <config>/profiles; each is an OpenDeck device ID."""
    profiles_dir = config_dir / PROFILES_SUBDIR
    if not profiles_dir.is_dir():
        return []
    devices: list[tuple[str, int]] = []
    for entry in sorted(profiles_dir.iterdir(), key=lambda item: item.name):
        if not entry.is_dir():
            continue
        count = sum(1 for child in entry.rglob("*.json") if child.is_file())
        devices.append((entry.name, count))
    return devices


def _read_installed_by(profile_path: Path) -> str | None:
    try:
        with zipfile.ZipFile(profile_path) as archive:
            names = archive.namelist()
            candidate = next(
                (
                    name
                    for name in names
                    if name == "manifest.json"
                    or (name.count("/") == 1 and name.endswith("/manifest.json"))
                ),
                None,
            )
            if candidate is None:
                return None
            manifest = json.loads(archive.read(candidate).decode("utf-8-sig"))
            found, value = _lookup(manifest, "InstalledByPluginUUID", "installed_by_plugin_uuid")
            return value if found and isinstance(value, str) and value else None
    except (OSError, zipfile.BadZipFile, UnicodeDecodeError, json.JSONDecodeError):
        return None


def infer_plugin_dir(profile_path: Path, config_dir: Path) -> Path:
    """Find the plugin dir whose manifest describes a standalone --profile bundle."""
    profile_path = Path(os.path.abspath(os.path.expanduser(str(profile_path))))
    parent = profile_path.parent
    if (parent / "manifest.json").is_file():
        return parent
    if parent.name == PROFILES_SUBDIR and (parent.parent / "manifest.json").is_file():
        return parent.parent
    installed_by = _read_installed_by(profile_path) or "org.sc-opendeck.plugin"
    candidates = [
        config_dir / "plugins" / f"{installed_by}.sdPlugin",
        config_dir / "plugins" / PLUGIN_DIR_NAME,
        ROOT / f"{installed_by}.sdPlugin",
        ROOT / PLUGIN_DIR_NAME,
        Path.cwd() / f"{installed_by}.sdPlugin",
        Path.cwd() / PLUGIN_DIR_NAME,
    ]
    for candidate in candidates:
        if (candidate / "manifest.json").is_file():
            return Path(os.path.abspath(candidate))
    raise ConversionError(
        f"cannot find {installed_by}.sdPlugin/manifest.json for {profile_path}; "
        f"pass --plugin-dir"
    )


def auto_detect_plugin_dir(config_dir: Path) -> Path:
    candidates = [
        config_dir / "plugins" / PLUGIN_DIR_NAME,
        ROOT / PLUGIN_DIR_NAME,
        Path.cwd() / PLUGIN_DIR_NAME,
    ]
    for candidate in candidates:
        if (candidate / "manifest.json").is_file() and any(
            (candidate / PROFILES_SUBDIR).glob(f"*{PROFILE_SUFFIX}")
        ):
            return candidate
    raise ConversionError(
        "cannot auto-detect the SC OpenDeck plugin directory; pass --plugin-dir DIR or "
        "--profile FILE (looked for manifest.json and profiles/*.streamDeckProfile in: "
        + ", ".join(str(candidate) for candidate in candidates)
        + ")"
    )


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description=(
            "Convert Elgato .streamDeckProfile bundles into OpenDeck profile JSON "
            "(profiles/DEVICE_ID/PROFILE_NAME/PAGE_NAME.json)."
        )
    )
    parser.add_argument(
        "--profile",
        metavar="FILE",
        help="convert a single .streamDeckProfile file",
    )
    parser.add_argument(
        "--plugin-dir",
        metavar="DIR",
        help=(
            "plugin bundle directory containing manifest.json and profiles/*.streamDeckProfile "
            "(default: auto-detected installed org.sc-opendeck.plugin.sdPlugin)"
        ),
    )
    parser.add_argument(
        "--opendeck-config",
        metavar="DIR",
        help=(
            "OpenDeck config directory (default: ~/.config/opendeck, or Flatpak "
            "~/.var/app/me.amankhanna.opendeck/config/opendeck)"
        ),
    )
    parser.add_argument(
        "--device",
        metavar="DEVICE_ID",
        help="target OpenDeck device ID (listed under <config>/profiles/)",
    )
    parser.add_argument(
        "--list-devices",
        action="store_true",
        help="list discovered OpenDeck device IDs and exit",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="convert and validate in memory, but do not write files or images",
    )
    parser.add_argument(
        "--force",
        action="store_true",
        help="overwrite existing profile JSON and images",
    )
    parser.add_argument("--rows", type=int, help="override device keypad rows")
    parser.add_argument("--columns", type=int, help="override device keypad columns")
    parser.add_argument("--encoders", type=int, help="override device encoder count")
    parser.add_argument("--touchpoints", type=int, help="override device touchpoint count")
    parser.add_argument("--infobars", type=int, help="override device infobar count")
    return parser


def _print_devices(config_dir: Path) -> list[tuple[str, int]]:
    devices = discover_devices(config_dir)
    print(f"OpenDeck config: {config_dir}")
    if devices:
        print("Discovered devices:")
        for device_id, count in devices:
            noun = "profile page" if count == 1 else "profile pages"
            print(f"  {device_id} ({count} {noun})")
    else:
        print(f"No device profile directories found under {config_dir / PROFILES_SUBDIR}")
    return devices


def main(argv: list[str] | None = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(argv)
    config_dir = detect_config_dir(args.opendeck_config)

    if args.list_devices:
        _print_devices(config_dir)
        return 0

    if not args.device:
        devices = _print_devices(config_dir)
        if devices:
            print(
                "Pass --device DEVICE_ID to choose a device (one of the IDs above).",
                file=sys.stderr,
            )
        else:
            print(
                "Connect/open the device in OpenDeck once, or pass --device with an "
                "explicit --opendeck-config.",
                file=sys.stderr,
            )
        return 2

    try:
        safe_component(args.device, "device")
    except ConversionError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    overrides = {
        "rows": args.rows,
        "columns": args.columns,
        "encoders": args.encoders,
        "touchpoints": args.touchpoints,
        "infobars": args.infobars,
    }
    for key, value in list(overrides.items()):
        if value is not None and value < 0:
            print(f"error: --{key} must not be negative", file=sys.stderr)
            return 2
    for key in ("rows", "columns"):
        if overrides[key] == 0:
            print(f"error: --{key} must be at least 1", file=sys.stderr)
            return 2

    try:
        if args.profile:
            profile_path = Path(args.profile).expanduser()
            if not profile_path.is_file():
                raise ConversionError(f"{profile_path}: profile file does not exist")
            plugin_dir = (
                Path(os.path.abspath(os.path.expanduser(args.plugin_dir)))
                if args.plugin_dir
                else infer_plugin_dir(profile_path, config_dir)
            )
            if not plugin_dir.is_dir():
                raise ConversionError(f"{plugin_dir}: plugin directory does not exist")
            results = [
                convert_profile_file(
                    profile_path,
                    plugin_dir,
                    config_dir,
                    args.device,
                    force=args.force,
                    dry_run=args.dry_run,
                    overrides=overrides,
                )
            ]
        else:
            plugin_dir = (
                Path(os.path.abspath(os.path.expanduser(args.plugin_dir)))
                if args.plugin_dir
                else auto_detect_plugin_dir(config_dir)
            )
            if not plugin_dir.is_dir():
                raise ConversionError(f"{plugin_dir}: plugin directory does not exist")
            results = convert_plugin_dir(
                plugin_dir,
                config_dir,
                args.device,
                force=args.force,
                dry_run=args.dry_run,
                overrides=overrides,
            )
    except (ConversionError, OSError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    for result in results:
        print(
            f"{result.profile_name}: {len(result.pages)} page(s), "
            f"{result.shape.rows}x{result.shape.columns} keys, "
            f"{result.shape.encoders} slider(s), {result.shape.touchpoints} touchpoint(s), "
            f"{result.shape.infobars} infobar(s) -> device {result.device_id}"
        )
        for page in result.pages:
            if page.status == "written":
                print(f"  wrote {page.target_path}")
            elif page.status == "dry-run":
                print(f"  would write {page.target_path}")
            else:
                print(f"  skip {page.target_path} (exists; use --force to overwrite)")
        for warning in result.warnings:
            print(f"warning: {warning}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())

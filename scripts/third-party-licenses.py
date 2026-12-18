#!/usr/bin/env python3

# SPDX-FileCopyrightText: Cloud Imperium Games
#
# SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

"""Writes THIRD_PARTY_LICENSES.md and THIRD_PARTY_NOTICES.txt for the StarDeck plugin binary.

Adapted from the same script in the Star Citizen SDK.

THIRD_PARTY_LICENSES.md is the summary table. THIRD_PARTY_NOTICES.txt has the full license
and notice text of each third-party component, as MIT, BSD, OFL and Apache-2.0 require for a
binary distribution.

Rust: the crates that the plugin (crates/sc-streamdeck) links for x86_64-pc-windows-msvc, from
`cargo metadata`. Build and dev dependencies are not in the executable and are left out.
The plugin has no frontend packages.

Usage, from the repository root:
    python3 scripts/third-party-licenses.py
"""

import hashlib
import json
import re
import subprocess
import sys
import textwrap
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PLUGIN = ROOT / "crates" / "sc-streamdeck"
TARGET = "x86_64-pc-windows-msvc"

LICENSE_FILE = re.compile(
    r"^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE|AUTHORS)([-._].*)?$", re.IGNORECASE
)
# Crates with MPL-2.0 code. MPL-2.0 requires that recipients learn where to get the source.
MPL = "MPL-2.0"
# Packages in `dependencies` that run only at build time and aren't in the executable.
BUILD_ONLY_NPM = {"@tailwindcss/vite"}


def license_files(directory: Path) -> list[Path]:
    """The license and notice files at the top of a package, sorted by name."""
    return sorted(
        (p for p in directory.iterdir() if p.is_file() and LICENSE_FILE.match(p.name)),
        key=lambda p: p.name.lower(),
    )


def rust_packages() -> list[dict]:
    metadata = json.loads(
        subprocess.run(
            [
                "cargo", "metadata", "--format-version", "1", "--locked",
                "--filter-platform", TARGET,
                "--manifest-path", str(PLUGIN / "Cargo.toml"),
            ],
            check=True, capture_output=True, text=True,
        ).stdout
    )
    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}

    # Walk the normal dependencies from the plugin package.
    root = next(p["id"] for p in metadata["packages"] if p["name"] == "sc-streamdeck")
    seen = set()
    stack = [root]
    while stack:
        node_id = stack.pop()
        if node_id in seen:
            continue
        seen.add(node_id)
        for dep in nodes[node_id]["deps"]:
            if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                stack.append(dep["pkg"])

    # Path packages (source is None) are this repository's own code.
    result = [packages[i] for i in seen if packages[i]["source"] is not None]
    return sorted(result, key=lambda p: (p["name"], version_key(p["version"])))


def version_key(version: str) -> list:
    return [int(part) if part.isdigit() else part for part in re.split(r"[.+-]", version)]


def npm_packages() -> list[dict]:
    return []


def main() -> None:
    rust = rust_packages()
    npm = npm_packages()

    components = []  # (title, license expression, directory, url)
    for p in npm:
        components.append(
            (f"{p['name']} {p['version']}", p["license"], p["dir"],
             f"https://www.npmjs.com/package/{p['name']}/v/{p['version']}")
        )
    for p in rust:
        components.append(
            (f"{p['name']} {p['version']}", p["license"] or "", Path(p["manifest_path"]).parent,
             f"https://crates.io/crates/{p['name']}/{p['version']}")
        )

    # Group components that ship the same license text, so each text is written once.
    texts: dict[str, tuple[str, list[str]]] = {}
    missing = []
    for title, _expr, directory, _url in components:
        files = license_files(directory)
        if not files:
            missing.append(title)
        for file in files:
            text = file.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            digest = hashlib.sha256(text.encode()).hexdigest()
            texts.setdefault(digest, (text, []))[1].append(f"{title} ({file.name})")

    # Packages without a license file get the standard text of their declared license.
    by_title = {f"{p['name']} {p['version']}": p for p in rust}
    unresolved = []
    for title in missing:
        package = by_title.get(title)
        text = fallback_text(package, rust) if package else None
        if text is None:
            unresolved.append(title)
            continue
        digest = hashlib.sha256(text.encode()).hexdigest()
        texts.setdefault(digest, (text, []))[1].append(f"{title} (standard text, no license file)")

    if unresolved:
        sys.exit(
            "These components have no license file and no standard text in this script. "
            "Add the text by hand or extend fallback_text():\n  " + "\n  ".join(unresolved)
        )

    write_notices(texts)
    write_table(rust, npm)
    print(f"{len(rust)} crates, {len(npm)} frontend packages, {len(texts)} distinct texts")


MIT_TEXT = """MIT License

Copyright (c) {holders}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""

BSD_3_CLAUSE_TEXT = """BSD 3-Clause License

Copyright (c) {holders}

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE."""


def holders(package: dict) -> str:
    """The declared authors without email addresses, or the repository's authors."""
    names = [re.sub(r"\s*<[^>]*>", "", a).strip() for a in package["authors"]]
    names = [n for n in names if n]
    if names:
        return ", ".join(names)
    repo = (package.get("repository") or "").rstrip("/").removesuffix(".git")
    return f"the {repo.rsplit('/', 1)[-1] or package['name']} authors"


def fallback_text(package: dict, rust: list[dict]) -> str | None:
    """The standard text of one license that the package's expression allows."""
    expression = (package["license"] or "").replace("/", " OR ")
    choices = [c.strip() for c in expression.split(" OR ")]
    for choice in ("MIT", "BSD-3-Clause", "Apache-2.0", MPL):
        if choice not in choices:
            continue
        if choice == "MIT":
            return MIT_TEXT.format(holders=holders(package))
        if choice == "BSD-3-Clause":
            return BSD_3_CLAUSE_TEXT.format(holders=holders(package))
        # Apache-2.0 and MPL-2.0 have no copyright line: take the text from a crate that ships it.
        for donor in rust:
            if choice == "Apache-2.0":
                path = Path(donor["manifest_path"]).parent / "LICENSE-APACHE"
                if path.is_file():
                    return path.read_text(encoding="utf-8").replace("\r\n", "\n").strip()
            elif donor["license"] == MPL:
                files = license_files(Path(donor["manifest_path"]).parent)
                if len(files) == 1:
                    return files[0].read_text(encoding="utf-8").replace("\r\n", "\n").strip()
    return None


def write_notices(texts: dict[str, tuple[str, list[str]]]) -> None:
    rule = "=" * 78
    out = [
        "THIRD-PARTY NOTICES FOR THE STARDECK PLUGIN (sc-streamdeck.exe)",
        "",
        "The plugin binary contains the third-party components below.",
        "Each block lists the components, then the license or notice text that they ship.",
        "THIRD_PARTY_LICENSES.md lists the components with their versions and licenses.",
        "Generated by scripts/third-party-licenses.py. Don't edit this file.",
        "",
    ]
    for text, users in sorted(texts.values(), key=lambda t: sorted(t[1])[0].lower()):
        out += [rule, *sorted(users, key=str.lower), rule, "", text, ""]
    (ROOT / "THIRD_PARTY_NOTICES.txt").write_text("\n".join(out), encoding="utf-8", newline="\n")


def write_table(rust: list[dict], npm: list[dict]) -> None:
    mpl = sorted({p["name"] for p in rust if MPL in (p["license"] or "")})
    out = [
        "# Third-party licenses",
        "",
        "The StarDeck plugin binary, `sc-streamdeck.exe`, contains the",
        "third-party Rust crates in this file. The list comes from `Cargo.lock`.",
        "Build and test dependencies are not in the executable and are not in",
        "this list.",
        "",
        "The full license and notice texts are in",
        "[THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).",
        "",
    ]
    if mpl:
        names = [f"`{n}`" for n in mpl]
        listed = names[0] if len(names) == 1 else ", ".join(names[:-1]) + " and " + names[-1]
        paragraph = (
            f"Several Rust crates are licensed under MPL-2.0: {listed}. The executable uses "
            "these crates without changes. Their source code is available on crates.io."
        )
        out += [*textwrap.wrap(paragraph, 72, break_on_hyphens=False), ""]
    out += ["## Rust crates", "", "| Crate | Version | License |", "|---|---|---|"]
    out += [f"| `{p['name']}` | {p['version']} | {p['license']} |" for p in rust]
    out.append("")
    (ROOT / "THIRD_PARTY_LICENSES.md").write_text("\n".join(out), encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()

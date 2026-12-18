#!/usr/bin/env bash
# Build the static Linux x86_64 musl plugin and package it for OpenDeck / Stream Deck.
#
# Runs the full xtask art and manifest pipeline, builds `sc-streamdeck` with
# `--remap-path-prefix`, writes `dist/SC-OpenDeck-linux-x86_64.streamDeckPlugin`
# and `dist/SHA256SUMS`. Extra arguments are passed to `cargo xtask package`.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

if command -v rustup >/dev/null 2>&1; then
    if ! rustup target list --installed | grep -qx 'x86_64-unknown-linux-musl'; then
        echo "error: the Rust musl target is not installed." >&2
        echo "       Run: rustup target add x86_64-unknown-linux-musl" >&2
        exit 1
    fi
fi

exec cargo xtask package --linux "$@"

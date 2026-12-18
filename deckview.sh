#!/usr/bin/env bash
# See your keys and dials with no Stream Deck attached: builds the plugin and deckview, then serves
# a live deck at http://127.0.0.1:8642/ driven by the real plugin binary (demo telemetry by default).
#
#   ./deckview.sh                              # the StarDeck Plus profile, or the last one viewed
#   ./deckview.sh --profile "StarDeck Galleon"
#   ./deckview.sh --port 9000 --log debug
#
# The plugin is the release build: a debug build cannot draw a 75 ms tick in time, so animations
# play slower than on a real deck. Leave it running: `cargo build --release -p sc-streamdeck` in
# another terminal and it restarts the plugin.
set -euo pipefail
cd "$(dirname "$0")"
[[ -f org.sc-opendeck.plugin.sdPlugin/manifest.json ]] || cargo xtask generate
cargo build --release -p sc-streamdeck
cargo build --manifest-path deckview/Cargo.toml
exec deckview/target/debug/deckview --plugin "$PWD/target/release/sc-streamdeck" "$@"

//! `cargo xtask <command>`: codegen and build tasks.

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "xtask",
    about = "Build tasks for StarDeck, the Star Citizen Stream Deck plugin"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Emit manifest.json, the Property Inspector's tables and the device profiles.
    Generate {
        /// Where to write. Defaults to the plugin bundle.
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,

        /// Leave the profiles and icon copies out; a snapshot re-bless holds them to tests instead.
        #[arg(long)]
        skip_profiles: bool,
    },

    /// Draw the key tiles named in `manifest.json` into `imgs/key/`. Run `generate` first.
    PlaceholderArt,

    /// Redraw the pre-rendered annunciator frames into `imgs/ann/`.
    AnnArt,

    /// Redraw the fallback icons into `imgs/fallback/` and the state variants into `imgs/derived/`.
    AssetArt,

    /// Draw the plugin icon, category icon and Game key from the badge in `tools/brand/`.
    BrandArt,

    /// Draw every generated asset and regenerate `manifest.json` (the full art pipeline).
    Prepare,

    /// Generate, build the plugin binary, and pack a `.streamDeckPlugin` that updates in place.
    Package {
        /// Where to write. Defaults to `dist/SC OpenDeck.streamDeckPlugin` on Windows and
        /// `dist/SC-OpenDeck-linux-x86_64.streamDeckPlugin` on Linux.
        #[arg(long, value_name = "FILE")]
        out: Option<PathBuf>,

        /// Pack the binary already in the bundle instead of building one.
        #[arg(long, conflicts_with = "build_only")]
        skip_build: bool,

        /// Build the binary into the bundle and stop, so that it can be signed before packing.
        #[arg(long)]
        build_only: bool,

        /// Package for Linux (x86_64-unknown-linux-musl) instead of Windows.
        #[arg(long, conflicts_with = "target")]
        linux: bool,

        /// Platform to package for: windows (default) or linux.
        #[arg(long, value_enum, value_name = "TARGET")]
        target: Option<xtask::package::Target>,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Generate { out, skip_profiles } => {
            xtask::generate::run_selected(&out.unwrap_or_else(xtask::plugin_dir), !skip_profiles)
        }
        Command::PlaceholderArt => {
            xtask::art::placeholder::run(&xtask::root(), &xtask::plugin_dir())
        }
        Command::AnnArt => xtask::art::annunciator::run(&xtask::root(), &xtask::plugin_dir()),
        Command::AssetArt => xtask::art::asset_art(),
        Command::Prepare => xtask::package::prepare_art(),
        Command::Package {
            out,
            skip_build,
            build_only,
            linux,
            target,
        } => {
            let target = if linux {
                xtask::package::Target::Linux
            } else {
                target.unwrap_or(xtask::package::Target::Windows)
            };
            xtask::package::run(out, skip_build, build_only, target)
        }
        Command::BrandArt => xtask::brand_art::run(),
    }
}

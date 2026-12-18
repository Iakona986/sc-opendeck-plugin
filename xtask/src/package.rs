//! `cargo xtask package`: a `.streamDeckPlugin` with a fresh build number, so it updates in place.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context as _, Result};
use clap::ValueEnum;
use sha2::{Digest as _, Sha256};
use zip::write::{SimpleFileOptions, ZipWriter};

use crate::manifest::{PLUGIN_NAME, PLUGIN_UUID};

// 2026-01-01T00:00:00Z; seconds from here fit a 32-bit version component for decades.
const EPOCH: Duration = Duration::from_secs(1_767_225_600);

const LINUX_PACKAGE_NAME: &str = "SC-OpenDeck-linux-x86_64.streamDeckPlugin";

/// Required by `LICENSE` Section 1: include the licence and notices with every copy.
const NOTICE_FILES: [&str; 6] = [
    "LICENSE",
    "NOTICE",
    "THIRD_PARTY_LICENSES.md",
    "THIRD_PARTY_NOTICES.txt",
    "TRADEMARKS.md",
    "CHANGES.md",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Target {
    /// Windows x86_64 MSVC plugin (default).
    #[value(alias = "x86_64-pc-windows-msvc")]
    Windows,
    /// Static Linux x86_64 musl plugin for OpenDeck / Stream Deck.
    #[value(alias = "x86_64-unknown-linux-musl")]
    Linux,
}

impl Target {
    fn triple(self) -> &'static str {
        match self {
            Target::Windows => "x86_64-pc-windows-msvc",
            Target::Linux => "x86_64-unknown-linux-musl",
        }
    }

    fn binary(self) -> &'static str {
        match self {
            Target::Windows => "sc-streamdeck.exe",
            Target::Linux => "sc-streamdeck",
        }
    }

    /// The other platform's binary, which must never leak into this package from a stale bundle.
    fn other_binary(self) -> &'static str {
        match self {
            Target::Windows => "sc-streamdeck",
            Target::Linux => "sc-streamdeck.exe",
        }
    }

    fn default_output(self) -> PathBuf {
        let dist = crate::root().join("dist");
        match self {
            Target::Windows => dist.join(format!("{PLUGIN_NAME}.streamDeckPlugin")),
            Target::Linux => dist.join(LINUX_PACKAGE_NAME),
        }
    }
}

pub fn run(out: Option<PathBuf>, skip_build: bool, build_only: bool, target: Target) -> Result<()> {
    let bundle = crate::plugin_dir();
    match target {
        Target::Windows => crate::generate::run_selected(&bundle, true)?,
        // The Linux package is self-contained, so draw every asset rather than trusting the
        // checkout to have already run the art pipeline.
        Target::Linux => prepare_art()?,
    }

    if !skip_build {
        build_binary(target)?;
        let built = crate::root()
            .join("target")
            .join(target.triple())
            .join("release")
            .join(target.binary());
        let staged = bundle.join(target.binary());
        std::fs::copy(&built, &staged)
            .with_context(|| format!("staging {} into the bundle", built.display()))?;
        if target == Target::Linux {
            set_executable(&staged)?;
        }
    }
    if build_only {
        println!("built {}", bundle.join(target.binary()).display());
        return Ok(());
    }
    if !bundle.join(target.binary()).is_file() {
        bail!(
            "the bundle has no {}; run without --skip-build",
            target.binary()
        );
    }

    let version = format!("{}.{}", env!("CARGO_PKG_VERSION"), build_number()?);
    let out = out.unwrap_or_else(|| target.default_output());

    match target {
        Target::Windows => {
            write_package(&bundle, &out, &version)?;
            println!("wrote {} — {PLUGIN_NAME} {version}", out.display());
            println!("open it to install, or to update an installed {PLUGIN_NAME} in place");
        }
        Target::Linux => {
            let extra = notice_entries()?;
            let options = PackageOptions {
                executable: Some(target.binary()),
                extra: &extra,
                exclude: &[target.other_binary()],
            };
            write_package_with(&bundle, &out, &version, &options)?;
            let (checksums, digest) = write_checksum(&out)?;
            println!(
                "wrote {} — {PLUGIN_NAME} {version} (Linux x86_64, static musl)",
                out.display()
            );
            println!("wrote {} — sha256 {digest}", checksums.display());
        }
    }
    Ok(())
}

/// Draw every generated asset and regenerate the manifest, in the order the pipeline requires.
///
/// `placeholder-art` reads `manifest.json` and `generate` checks that the art exists, so the
/// first write pass emits files without the checks and the final pass validates them.
pub fn prepare_art() -> Result<()> {
    let bundle = crate::plugin_dir();
    crate::generate::write_selected(&bundle, true)?;
    crate::art::placeholder::run(&crate::root(), &bundle)?;
    crate::brand_art::run()?;
    crate::art::annunciator::run(&crate::root(), &bundle)?;
    crate::art::asset_art()?;
    crate::generate::run_selected(&bundle, true)?;
    Ok(())
}

fn build_binary(target: Target) -> Result<()> {
    // The `x86_64-unknown-linux-musl` target ships its own self-contained musl libc and links
    // statically with rustc's defaults: no musl-gcc, glibc or `CARGO_TARGET_*_LINKER` override
    // is required. Only the `rustup target add x86_64-unknown-linux-musl` target needs installing.
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    if target == Target::Windows && !cfg!(windows) {
        command.arg("xwin");
    }
    let triple = target.triple();
    command
        .args([
            "build",
            "--release",
            "--target",
            triple,
            "-p",
            "sc-streamdeck",
        ])
        .current_dir(crate::root());
    for flag in remapped_paths() {
        command
            .arg("--config")
            .arg(format!("target.{triple}.rustflags=[{flag:?}]"));
    }
    let status = command.status().with_context(|| match target {
        Target::Windows => {
            "running cargo to build the plugin binary (cargo-xwin is needed outside Windows)"
                .to_owned()
        }
        Target::Linux => format!(
            "running cargo to build the static musl plugin binary (install the target with \
             `rustup target add {triple}`)"
        ),
    })?;
    if !status.success() {
        bail!("building the plugin binary failed ({status})");
    }
    Ok(())
}

/// `--remap-path-prefix` flags that keep build-machine paths (the home folder with its user name,
/// the checkout) out of the shipped binary. `publish/check-export.sh` fails a binary that has them.
fn remapped_paths() -> Vec<String> {
    let mut flags = Vec::new();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        flags.push(format!(
            "--remap-path-prefix={}=/build",
            home.to_string_lossy()
        ));
    }
    flags.push(format!(
        "--remap-path-prefix={}=/stardeck",
        crate::root().display()
    ));
    flags
}

fn build_number() -> Result<u64> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("the system clock is before 1970")?;
    Ok(now.saturating_sub(EPOCH).as_secs())
}

/// Additional entries and zip options for one `.streamDeckPlugin`.
struct PackageOptions<'a> {
    /// Bundle-relative binary that receives mode 0755. Any `Some` also turns on explicit Unix
    /// modes for every entry so the plugin is runnable regardless of the host umask.
    executable: Option<&'a str>,
    /// Files placed at the plugin root, such as the licence and notices.
    extra: &'a [(String, Vec<u8>)],
    /// Root bundle files belonging to another platform, left out of this archive.
    exclude: &'a [&'a str],
}

fn write_package(bundle: &Path, out: &Path, version: &str) -> Result<()> {
    let options = PackageOptions {
        executable: None,
        extra: &[],
        exclude: &[],
    };
    write_package_with(bundle, out, version, &options)
}

fn write_package_with(
    bundle: &Path,
    out: &Path,
    version: &str,
    options: &PackageOptions<'_>,
) -> Result<()> {
    let mut files = Vec::new();
    collect(bundle, &mut files)?;
    files.retain(|path| {
        let Ok(relative) = path.strip_prefix(bundle) else {
            return true;
        };
        !options
            .exclude
            .iter()
            .any(|excluded| relative == Path::new(excluded))
    });
    files.sort();

    let mut entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(files.len() + options.extra.len());
    for path in files {
        let relative = path
            .strip_prefix(bundle)
            .expect("collected from under the bundle")
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let contents = if relative == "manifest.json" {
            stamp(&path, version)?
        } else {
            std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?
        };
        entries.push((relative, contents));
    }
    for (name, contents) in options.extra {
        entries.push((name.clone(), contents.clone()));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));

    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let file = std::fs::File::create(out).with_context(|| format!("creating {}", out.display()))?;
    let mut zip = ZipWriter::new(std::io::BufWriter::new(file));
    // Stored: the workspace builds `zip` without compressors, and the art is PNG already.
    let root = format!("{PLUGIN_UUID}.sdPlugin");

    for (relative, contents) in entries {
        let mut file_options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        if let Some(executable) = options.executable {
            let mode = if relative == executable { 0o755 } else { 0o644 };
            file_options = file_options.unix_permissions(mode);
        }
        zip.start_file(format!("{root}/{relative}"), file_options)?;
        std::io::Write::write_all(&mut zip, &contents)?;
    }
    zip.finish()?;
    Ok(())
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

fn stamp(manifest: &Path, version: &str) -> Result<Vec<u8>> {
    let text = std::fs::read_to_string(manifest)
        .with_context(|| format!("reading {}", manifest.display()))?;
    let mut json: serde_json::Value =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", manifest.display()))?;
    json["Version"] = serde_json::Value::String(version.to_owned());
    Ok(serde_json::to_vec_pretty(&json)?)
}

fn notice_entries() -> Result<Vec<(String, Vec<u8>)>> {
    NOTICE_FILES
        .iter()
        .map(|name| {
            let path = crate::root().join(name);
            let contents = std::fs::read(&path)
                .with_context(|| format!("reading required notice {}", path.display()))?;
            Ok(((*name).to_owned(), contents))
        })
        .collect()
}

/// Write `SHA256SUMS` next to the package, in the format `sha256sum -c` reads.
fn write_checksum(package: &Path) -> Result<(PathBuf, String)> {
    let bytes = std::fs::read(package).with_context(|| format!("reading {}", package.display()))?;
    let digest = Sha256::digest(&bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        write!(&mut hex, "{byte:02x}").expect("writing to a String cannot fail");
    }
    let name = package
        .file_name()
        .and_then(|name| name.to_str())
        .context("the package path has no UTF-8 file name")?;
    let directory = package.parent().unwrap_or_else(|| Path::new("."));
    let checksums = directory.join("SHA256SUMS");
    std::fs::write(&checksums, format!("{hex}  {name}\n"))
        .with_context(|| format!("writing {}", checksums.display()))?;
    Ok((checksums, hex))
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let mut permissions = std::fs::metadata(path)
        .with_context(|| format!("reading permissions of {}", path.display()))?
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions)
        .with_context(|| format!("marking {} executable", path.display()))
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_numbers_count_up_and_fit_a_version_component() {
        let number = build_number().expect("a sane clock");
        assert!(number > 0, "the epoch is in the past");
        assert!(number < u64::from(i32::MAX as u32), "{number}");
    }

    #[test]
    fn a_package_holds_the_bundle_under_its_directory_with_the_version_stamped() {
        let temp = tempfile::tempdir().expect("a temp dir");
        let bundle = temp.path().join("bundle");
        std::fs::create_dir_all(bundle.join("imgs")).expect("dirs");
        std::fs::write(
            bundle.join("manifest.json"),
            r#"{"Name":"X","Version":"0.1.0.0"}"#,
        )
        .expect("manifest");
        std::fs::write(bundle.join("imgs/a.png"), b"png").expect("art");
        let out = temp.path().join("X.streamDeckPlugin");

        write_package(&bundle, &out, "0.1.0.42").expect("packs");

        let mut archive =
            zip::ZipArchive::new(std::fs::File::open(&out).expect("opens")).expect("a zip");
        let root = format!("{PLUGIN_UUID}.sdPlugin");
        let mut names: Vec<String> = archive.file_names().map(str::to_owned).collect();
        names.sort();
        assert_eq!(
            names,
            [
                format!("{root}/imgs/a.png"),
                format!("{root}/manifest.json")
            ]
        );

        let mut manifest = String::new();
        std::io::Read::read_to_string(
            &mut archive
                .by_name(&format!("{root}/manifest.json"))
                .expect("present"),
            &mut manifest,
        )
        .expect("utf-8");
        let json: serde_json::Value = serde_json::from_str(&manifest).expect("json");
        assert_eq!(json["Version"], "0.1.0.42");
        assert_eq!(json["Name"], "X");
    }

    #[test]
    fn a_linux_package_marks_the_binary_executable_and_skips_the_windows_binary() {
        let temp = tempfile::tempdir().expect("a temp dir");
        let bundle = temp.path().join("bundle");
        std::fs::create_dir_all(bundle.join("imgs")).expect("dirs");
        std::fs::write(
            bundle.join("manifest.json"),
            r#"{"Name":"X","Version":"0.1.0.0"}"#,
        )
        .expect("manifest");
        std::fs::write(bundle.join("sc-streamdeck"), b"elf").expect("binary");
        std::fs::write(bundle.join("sc-streamdeck.exe"), b"pe").expect("stale windows binary");
        std::fs::write(bundle.join("imgs/a.png"), b"png").expect("art");
        let extra = vec![
            ("LICENSE".to_string(), b"licence".to_vec()),
            ("NOTICE".to_string(), b"notice".to_vec()),
        ];
        let out = temp.path().join("X.streamDeckPlugin");
        let options = PackageOptions {
            executable: Some("sc-streamdeck"),
            extra: &extra,
            exclude: &["sc-streamdeck.exe"],
        };

        write_package_with(&bundle, &out, "0.1.0.42", &options).expect("packs");

        let mut archive =
            zip::ZipArchive::new(std::fs::File::open(&out).expect("opens")).expect("a zip");
        let root = format!("{PLUGIN_UUID}.sdPlugin");
        let mut names: Vec<String> = archive.file_names().map(str::to_owned).collect();
        names.sort();
        assert_eq!(
            names,
            [
                format!("{root}/LICENSE"),
                format!("{root}/NOTICE"),
                format!("{root}/imgs/a.png"),
                format!("{root}/manifest.json"),
                format!("{root}/sc-streamdeck"),
            ]
        );

        let mode = |archive: &mut zip::ZipArchive<std::fs::File>, name: &str| {
            archive
                .by_name(name)
                .expect("entry present")
                .unix_mode()
                .map(|mode| mode & 0o777)
        };
        assert_eq!(
            mode(&mut archive, &format!("{root}/sc-streamdeck")),
            Some(0o755)
        );
        assert_eq!(
            mode(&mut archive, &format!("{root}/manifest.json")),
            Some(0o644)
        );

        let mut licence = String::new();
        std::io::Read::read_to_string(
            &mut archive
                .by_name(&format!("{root}/LICENSE"))
                .expect("licence present"),
            &mut licence,
        )
        .expect("utf-8");
        assert_eq!(licence, "licence");
    }

    #[test]
    fn the_linux_package_ships_every_required_notice_file() {
        for name in NOTICE_FILES {
            let path = crate::root().join(name);
            let metadata = std::fs::metadata(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            assert!(metadata.len() > 0, "{} is empty", path.display());
        }
    }

    #[test]
    fn the_checksum_file_names_the_package_and_matches_its_bytes() {
        let temp = tempfile::tempdir().expect("a temp dir");
        let package = temp.path().join(LINUX_PACKAGE_NAME);
        std::fs::write(&package, b"package bytes").expect("package");

        let (checksums, digest) = write_checksum(&package).expect("checksum");

        assert_eq!(checksums, temp.path().join("SHA256SUMS"));
        let expected: String = Sha256::digest(b"package bytes")
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(digest, expected);
        assert_eq!(
            std::fs::read_to_string(&checksums).expect("read"),
            format!("{expected}  {LINUX_PACKAGE_NAME}\n")
        );
    }

    #[test]
    fn the_linux_target_names_its_triple_binary_and_default_package() {
        assert_eq!(Target::Linux.triple(), "x86_64-unknown-linux-musl");
        assert_eq!(Target::Linux.binary(), "sc-streamdeck");
        assert_eq!(Target::Linux.other_binary(), "sc-streamdeck.exe");
        assert!(Target::Linux
            .default_output()
            .ends_with(format!("dist/{LINUX_PACKAGE_NAME}")));
    }
}

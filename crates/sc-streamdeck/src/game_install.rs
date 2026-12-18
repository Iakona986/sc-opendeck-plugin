//! Finds the telemetry passphrase the game saved in its player profile.

use std::env;
#[cfg(unix)]
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use sc_telemetry_client::Passphrase;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[cfg(unix)]
use crate::game_process::is_game;
#[cfg(not(unix))]
use crate::game_process::GAME_EXES;

/// Channel roots of a default release install, tried when no game is running.
#[cfg(windows)]
pub const DEFAULT_ROOTS: &[&str] = &[
    r"C:\Program Files\Roberts Space Industries\StarCitizen\LIVE",
    r"C:\Program Files\Roberts Space Industries\StarCitizen\PTU",
    r"C:\Program Files\Roberts Space Industries\StarCitizen\EPTU",
];

/// Overrides discovery with a channel root, a `StarCitizen` parent, or a Wine prefix.
pub const INSTALL_ROOT_ENV: &str = "SC_INSTALL_ROOT";

const CHANNELS: [&str; 3] = ["LIVE", "PTU", "EPTU"];

const WINE_RSI_PATH: [&str; 4] = [
    "drive_c",
    "Program Files",
    "Roberts Space Industries",
    "StarCitizen",
];

const PASSPHRASE_ATTRIBUTE: &str = "GameTelemetryPassphrase";

/// What one profile file says about the passphrase.
#[derive(Debug, PartialEq, Eq)]
pub enum Lookup {
    Found(Passphrase),
    Missing,
    Invalid,
}

/// A passphrase read from a profile, and where it came from.
#[derive(Debug, Clone)]
pub struct Found {
    pub passphrase: Passphrase,
    pub channel: String,
    pub file: PathBuf,
    pub modified: Option<SystemTime>,
}

/// Why no passphrase was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Miss {
    NoGame,
    NoProfile,
    NoPassphrase,
    Invalid,
}

/// The channel folder (`LIVE`, `PTU`) that holds the exe's `Bin64` folder.
#[must_use]
pub fn channel_root(exe: &Path) -> Option<PathBuf> {
    exe.parent()?.parent().map(Path::to_path_buf)
}

/// The root's folder name, such as `LIVE`.
#[must_use]
pub fn channel_name(root: &Path) -> String {
    root.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Every client's default profile under the root, newest modified first.
#[must_use]
pub fn profile_files(root: &Path) -> Vec<PathBuf> {
    let Some(clients) = child(root, "USER").and_then(|user| child(&user, "Client")) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(clients) else {
        return Vec::new();
    };
    let mut files: Vec<(Option<SystemTime>, PathBuf)> = entries
        .flatten()
        .filter_map(|client| {
            let profile = child(&client.path(), "Profiles")?;
            let file = child(&child(&profile, "default")?, "attributes.xml")?;
            file.is_file().then(|| (modified(&file), file))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    files.into_iter().map(|(_, file)| file).collect()
}

fn child(dir: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(name)
        })
        .map(|entry| entry.path())
}

/// Reads the passphrase row out of a profile's XML; malformed XML reads as missing.
#[must_use]
pub fn passphrase_in(xml: &str) -> Lookup {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag) | Event::Empty(tag)) if tag.name().as_ref() == "Attr" => {
                if let Some(lookup) = passphrase_row(&tag) {
                    return lookup;
                }
            }
            Ok(Event::Eof) | Err(_) => return Lookup::Missing,
            Ok(_) => {}
        }
    }
}

fn passphrase_row(tag: &BytesStart<'_>) -> Option<Lookup> {
    let name = tag.try_get_attribute("name").ok()??;
    if name.value.as_ref() != PASSPHRASE_ATTRIBUTE {
        return None;
    }
    let Ok(Some(value)) = tag.try_get_attribute("value") else {
        return Some(Lookup::Missing);
    };
    let Ok(value) = value.normalized_value(XmlVersion::Implicit1_0) else {
        return Some(Lookup::Invalid);
    };
    Some(match Passphrase::parse(&value) {
        Ok(Some(passphrase)) => Lookup::Found(passphrase),
        Ok(None) => Lookup::Missing,
        Err(_) => Lookup::Invalid,
    })
}

/// When the file was last modified, if the system says.
#[must_use]
pub fn modified(file: &Path) -> Option<SystemTime> {
    fs::metadata(file).and_then(|meta| meta.modified()).ok()
}

fn is_channel_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            CHANNELS
                .iter()
                .any(|channel| name.eq_ignore_ascii_case(channel))
        })
}

fn existing_child(dir: &Path, name: &str) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.exists() {
        return Some(direct);
    }
    child(dir, name)
}

fn resolve_parts(base: &Path, parts: &[&str]) -> Option<PathBuf> {
    let mut current = base.to_path_buf();
    for part in parts {
        current = existing_child(&current, part)?;
    }
    Some(current)
}

fn channel_roots_under(dir: &Path) -> Vec<PathBuf> {
    CHANNELS
        .iter()
        .filter_map(|channel| existing_child(dir, channel))
        .filter(|path| path.is_dir())
        .collect()
}

fn looks_like_channel_root(path: &Path) -> bool {
    path.is_dir()
        && (is_channel_name(path)
            || child(path, "USER").is_some_and(|child| child.is_dir())
            || child(path, "Bin64").is_some_and(|child| child.is_dir()))
}

#[cfg(unix)]
fn valid_channel_root(path: &Path) -> bool {
    path.is_dir()
        && (child(path, "USER").is_some_and(|child| child.is_dir())
            || child(path, "Bin64").is_some_and(|child| child.is_dir()))
}

/// The channel roots `SC_INSTALL_ROOT` points at, whether it names a channel, `StarCitizen`, or a prefix.
fn roots_from_install_root(base: &Path) -> Vec<PathBuf> {
    if !base.is_dir() {
        return Vec::new();
    }
    if looks_like_channel_root(base) {
        return vec![base.to_path_buf()];
    }
    let direct = channel_roots_under(base);
    if !direct.is_empty() {
        return direct;
    }
    resolve_parts(base, &WINE_RSI_PATH).map_or_else(Vec::new, |dir| channel_roots_under(&dir))
}

fn install_root_from_env() -> Vec<PathBuf> {
    env::var_os(INSTALL_ROOT_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .map(|base| roots_from_install_root(&base))
        .unwrap_or_default()
}

/// The exe of the most recently started game process, if one runs and its path is readable.
#[cfg(not(unix))]
#[must_use]
pub fn running_exe() -> Option<PathBuf> {
    let mut system = System::new().ok()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    system
        .processes()
        .values()
        .filter(|process| {
            let name = process.name().to_string_lossy();
            GAME_EXES.iter().any(|exe| exe.eq_ignore_ascii_case(&name))
        })
        .max_by_key(|process| process.start_time())
        .and_then(|process| process.exe())
        .map(Path::to_path_buf)
}

#[cfg(unix)]
fn game_exe_arg(cmd: &[OsString]) -> Option<String> {
    cmd.iter().find_map(|arg| {
        let text = arg.to_string_lossy();
        let trimmed = text.trim().trim_matches('"');
        let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
        is_game(base).then(|| trimmed.to_owned())
    })
}

#[cfg(unix)]
fn environment_value(environ: &[OsString], key: &str) -> Option<String> {
    environ.iter().find_map(|entry| {
        let text = entry.to_string_lossy();
        let (name, value) = text.split_once('=')?;
        name.eq_ignore_ascii_case(key).then(|| value.to_owned())
    })
}

#[cfg(unix)]
fn environment_path(environ: &[OsString], key: &str) -> Option<PathBuf> {
    environment_value(environ, key)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg(unix)]
fn wine_prefix_from_environ(environ: &[OsString]) -> Option<PathBuf> {
    if let Some(prefix) = environment_path(environ, "WINEPREFIX") {
        return Some(prefix);
    }
    let compat = environment_path(environ, "STEAM_COMPAT_DATA_PATH")?;
    if compat
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("pfx"))
    {
        Some(compat)
    } else {
        Some(compat.join("pfx"))
    }
}

/// Maps a Windows path a Wine process reports: `C:\` through the prefix and `Z:\` through `/`.
#[cfg(unix)]
fn translate_windows_path(path: &str, prefix: Option<&Path>) -> Option<PathBuf> {
    let normalized = path.trim().trim_matches('"').replace('\\', "/");
    let bytes = normalized.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/' {
        let drive = bytes[0].to_ascii_lowercase();
        let rest = normalized.get(3..)?;
        return match drive {
            b'z' => Some(Path::new("/").join(rest)),
            b'c' => prefix.map(|prefix| prefix.join("drive_c").join(rest)),
            _ => None,
        };
    }
    normalized
        .starts_with('/')
        .then(|| PathBuf::from(normalized))
}

#[cfg(unix)]
fn channel_root_above(path: &Path) -> Option<PathBuf> {
    let mut current = if path.is_dir() {
        Some(path)
    } else {
        path.parent()
    };
    while let Some(dir) = current {
        if valid_channel_root(dir) {
            return Some(dir.to_path_buf());
        }
        current = dir.parent();
    }
    None
}

#[cfg(unix)]
fn root_from_process_details(
    name: &str,
    cmd: &[OsString],
    cwd: Option<&Path>,
    environ: &[OsString],
) -> Option<PathBuf> {
    let exe = game_exe_arg(cmd);
    if !is_game(name.trim()) && exe.is_none() {
        return None;
    }
    let prefix = wine_prefix_from_environ(environ)
        .or_else(|| environment_path(environ, "HOME").map(|home| home.join(".wine")));
    if let Some(exe) = exe {
        if let Some(path) = translate_windows_path(&exe, prefix.as_deref()) {
            if let Some(root) = channel_root_above(&path) {
                return Some(root);
            }
        }
    }
    cwd.and_then(channel_root_above)
}

#[cfg(unix)]
fn running_root() -> Option<PathBuf> {
    let mut system = System::new().ok()?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_cmd(UpdateKind::OnlyIfNotSet)
            .with_cwd(UpdateKind::OnlyIfNotSet)
            .with_environ(UpdateKind::OnlyIfNotSet),
    );
    let mut processes: Vec<_> = system
        .processes()
        .values()
        .filter(|process| {
            let name = process.name().to_string_lossy();
            is_game(name.trim()) || game_exe_arg(process.cmd()).is_some()
        })
        .collect();
    processes.sort_by_key(|process| std::cmp::Reverse(process.start_time()));
    processes.into_iter().find_map(|process| {
        let name = process.name().to_string_lossy();
        root_from_process_details(&name, process.cmd(), process.cwd(), process.environ())
    })
}

#[cfg(unix)]
fn default_roots_from(wineprefix: Option<&Path>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut prefixes = Vec::new();
    if let Some(prefix) = wineprefix.filter(|prefix| !prefix.as_os_str().is_empty()) {
        prefixes.push(prefix.to_path_buf());
    }
    if let Some(home) = home {
        prefixes.push(home.join("Games").join("star-citizen"));
        prefixes.push(home.join(".wine"));
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    for prefix in prefixes {
        let Some(star_citizen) = resolve_parts(&prefix, &WINE_RSI_PATH) else {
            continue;
        };
        for root in channel_roots_under(&star_citizen) {
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    roots
}

#[cfg(unix)]
fn default_roots() -> Vec<PathBuf> {
    let wineprefix = env::var_os("WINEPREFIX").map(PathBuf::from);
    let home = env::var_os("HOME").map(PathBuf::from);
    default_roots_from(
        wineprefix
            .as_deref()
            .filter(|prefix| !prefix.as_os_str().is_empty()),
        home.as_deref(),
    )
}

#[cfg(windows)]
fn default_roots() -> Vec<PathBuf> {
    DEFAULT_ROOTS
        .iter()
        .map(PathBuf::from)
        .filter(|root| root.is_dir())
        .collect()
}

#[cfg(all(not(unix), not(windows)))]
fn default_roots() -> Vec<PathBuf> {
    Vec::new()
}

/// Searches each root's profiles in turn; the first valid passphrase wins.
pub fn lookup_in(roots: &[PathBuf]) -> Result<Found, Miss> {
    let mut saw_profile = false;
    let mut saw_invalid = false;
    for root in roots {
        for file in profile_files(root) {
            let Ok(xml) = fs::read_to_string(&file) else {
                continue;
            };
            saw_profile = true;
            match passphrase_in(&xml) {
                Lookup::Found(passphrase) => {
                    return Ok(Found {
                        passphrase,
                        channel: channel_name(root),
                        modified: modified(&file),
                        file,
                    });
                }
                Lookup::Invalid => saw_invalid = true,
                Lookup::Missing => {}
            }
        }
    }
    Err(match (saw_profile, saw_invalid) {
        (false, _) => Miss::NoProfile,
        (true, true) => Miss::Invalid,
        (true, false) => Miss::NoPassphrase,
    })
}

/// The configured install root, else the running game's channel root, else the default installs that exist.
#[must_use]
pub fn roots() -> Vec<PathBuf> {
    let configured = install_root_from_env();
    if !configured.is_empty() {
        return configured;
    }
    #[cfg(unix)]
    if let Some(root) = running_root() {
        return vec![root];
    }
    #[cfg(not(unix))]
    if let Some(root) = running_exe().as_deref().and_then(channel_root) {
        return vec![root];
    }
    default_roots()
}

/// The newest profile file under any of the roots.
#[must_use]
pub fn newest_profile(roots: &[PathBuf]) -> Option<PathBuf> {
    roots
        .iter()
        .flat_map(|root| profile_files(root))
        .max_by_key(|file| modified(file))
}

/// Searches the running game's profiles, else those of a default install.
pub fn lookup() -> Result<Found, Miss> {
    let roots = roots();
    if roots.is_empty() {
        return Err(Miss::NoGame);
    }
    lookup_in(&roots)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const FAKE: &str = "pilot-vanguard-missile";

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "sc-streamdeck-game-install-{name}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("temp dir is writable");
            Self(dir)
        }

        fn profile(&self, client_parts: &[&str], xml: &str, age_secs: u64) -> PathBuf {
            let dir = client_parts
                .iter()
                .fold(self.0.clone(), |dir, part| dir.join(part));
            fs::create_dir_all(&dir).expect("profile dir is writable");
            let file = dir.join("attributes.xml");
            fs::write(&file, xml).expect("profile is writable");
            let when = SystemTime::now() - Duration::from_secs(age_secs);
            fs::File::options()
                .write(true)
                .open(&file)
                .and_then(|handle| handle.set_modified(when))
                .expect("mtime is settable");
            file
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn attributes(rows: &str) -> String {
        format!("<Attributes Version=\"35\">\n {rows}\n</Attributes>\n")
    }

    fn fake() -> Passphrase {
        Passphrase::parse(FAKE)
            .expect("fake is valid")
            .expect("fake is not empty")
    }

    #[test]
    fn the_root_is_two_levels_above_the_exe() {
        let install = Path::new("Program Files")
            .join("Roberts Space Industries")
            .join("StarCitizen");
        for channel in ["LIVE", "PTU"] {
            let exe = install.join(channel).join("Bin64").join("StarCitizen.exe");
            assert_eq!(channel_root(&exe), Some(install.join(channel)));
        }
        let tree = Path::new("dev").join("Game");
        let dev = tree.join("Bin64").join("StarCitizenDev.exe");
        assert_eq!(channel_root(&dev), Some(tree));
    }

    #[test]
    fn the_channel_is_the_root_folder_name() {
        let root = Path::new("StarCitizen").join("LIVE");
        assert_eq!(channel_name(&root), "LIVE");
    }

    #[test]
    fn profile_files_match_any_case_and_put_the_newest_first() {
        let scratch = Scratch::new("case");
        let row = attributes("<Attr name=\"Other\" value=\"1\"/>");
        let old = scratch.profile(&["USER", "Client", "0", "Profiles", "default"], &row, 600);
        let new = scratch.profile(&["USER", "Client", "1", "profiles", "Default"], &row, 10);
        scratch.profile(&["USER", "Client", "2", "Profiles", "other"], &row, 0);
        assert_eq!(profile_files(&scratch.0), vec![new, old]);

        let dev = Scratch::new("dev-case");
        let only = dev.profile(&["user", "client", "0", "Profiles", "default"], &row, 0);
        assert_eq!(profile_files(&dev.0), vec![only]);
    }

    #[test]
    fn the_attribute_is_read_and_unescaped() {
        let xml = attributes(
            "<Attr name=\"Other\" value=\"x\"/>\n <Attr name=\"GameTelemetryPassphrase\" value=\"pilot&amp;vanguard\"/>",
        );
        let expected = Passphrase::parse("pilot&vanguard")
            .expect("valid")
            .expect("not empty");
        assert_eq!(passphrase_in(&xml), Lookup::Found(expected));
    }

    #[test]
    fn a_missing_attribute_is_missing() {
        let xml = attributes("<Attr name=\"Other\" value=\"x\"/>");
        assert_eq!(passphrase_in(&xml), Lookup::Missing);
    }

    #[test]
    fn an_empty_value_is_missing() {
        let xml = attributes("<Attr name=\"GameTelemetryPassphrase\" value=\"  \"/>");
        assert_eq!(passphrase_in(&xml), Lookup::Missing);
    }

    #[test]
    fn a_non_ascii_value_is_invalid() {
        let xml = attributes("<Attr name=\"GameTelemetryPassphrase\" value=\"pilot-é\"/>");
        assert_eq!(passphrase_in(&xml), Lookup::Invalid);
    }

    #[test]
    fn malformed_xml_is_missing() {
        assert_eq!(
            passphrase_in("<Attributes><Attr name=\"Game"),
            Lookup::Missing
        );
        assert_eq!(passphrase_in("</Attr><<"), Lookup::Missing);
    }

    #[test]
    fn a_profile_without_the_row_falls_through_to_the_next() {
        let scratch = Scratch::new("fall-through");
        let root = scratch.0.join("LIVE");
        let without = attributes("<Attr name=\"Other\" value=\"x\"/>");
        let with = attributes(&format!(
            "<Attr name=\"GameTelemetryPassphrase\" value=\"{FAKE}\"/>"
        ));
        let older = scratch.profile(
            &["LIVE", "USER", "Client", "0", "Profiles", "default"],
            &with,
            600,
        );
        scratch.profile(
            &["LIVE", "USER", "Client", "1", "Profiles", "default"],
            &without,
            10,
        );

        let found = lookup_in(&[scratch.0.join("missing"), root]).expect("a passphrase is found");
        assert!(found.passphrase == fake());
        assert_eq!(found.channel, "LIVE");
        assert_eq!(found.file, older);
        assert!(found.modified.is_some());
    }

    #[test]
    fn only_rows_without_a_value_is_no_passphrase() {
        let scratch = Scratch::new("no-passphrase");
        let without = attributes("<Attr name=\"Other\" value=\"x\"/>");
        scratch.profile(&["USER", "Client", "0", "Profiles", "default"], &without, 0);
        assert_eq!(
            lookup_in(std::slice::from_ref(&scratch.0)).map(|found| found.file),
            Err(Miss::NoPassphrase)
        );
    }

    #[test]
    fn only_invalid_values_is_invalid() {
        let scratch = Scratch::new("invalid");
        let bad = attributes("<Attr name=\"GameTelemetryPassphrase\" value=\"pilot-é\"/>");
        scratch.profile(&["USER", "Client", "0", "Profiles", "default"], &bad, 0);
        assert_eq!(
            lookup_in(std::slice::from_ref(&scratch.0)).map(|found| found.file),
            Err(Miss::Invalid)
        );
    }

    #[test]
    fn no_profile_files_is_no_profile() {
        let scratch = Scratch::new("no-profile");
        fs::create_dir_all(scratch.0.join("USER").join("Client").join("0"))
            .expect("dir is writable");
        assert_eq!(
            lookup_in(&[scratch.0.clone(), scratch.0.join("missing")]).map(|found| found.file),
            Err(Miss::NoProfile)
        );
    }

    #[test]
    fn the_passphrase_never_appears_in_debug_output() {
        let found = Found {
            passphrase: fake(),
            channel: "LIVE".to_owned(),
            file: PathBuf::from("attributes.xml"),
            modified: None,
        };
        let shown = format!("{found:?} {:?}", Lookup::Found(fake()));
        assert!(!shown.contains(FAKE), "Debug output leaks the passphrase");
    }

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct EnvGuard {
        key: &'static str,
        previous: Option<std::ffi::OsString>,
    }

    impl EnvGuard {
        fn set(key: &'static str, value: impl AsRef<std::ffi::OsStr>) -> Self {
            let previous = std::env::var_os(key);
            std::env::set_var(key, value);
            Self { key, previous }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match &self.previous {
                Some(value) => std::env::set_var(self.key, value),
                None => std::env::remove_var(self.key),
            }
        }
    }

    #[test]
    fn install_root_accepts_a_channel_a_parent_and_a_wine_prefix() {
        let scratch = Scratch::new("install-root");
        let live = scratch.0.join("LIVE");
        fs::create_dir_all(live.join("USER")).expect("channel dir is writable");
        assert_eq!(roots_from_install_root(&live), vec![live.clone()]);

        let parent = scratch.0.join("StarCitizen");
        fs::create_dir_all(parent.join("LIVE")).expect("LIVE is writable");
        fs::create_dir_all(parent.join("EPTU")).expect("EPTU is writable");
        assert_eq!(
            roots_from_install_root(&parent),
            vec![parent.join("LIVE"), parent.join("EPTU")]
        );

        let prefix = scratch.0.join("prefix");
        let prefix_live =
            prefix.join("drive_c/Program Files/Roberts Space Industries/StarCitizen/LIVE");
        fs::create_dir_all(&prefix_live).expect("prefix channel is writable");
        assert_eq!(roots_from_install_root(&prefix), vec![prefix_live]);
    }

    #[test]
    fn sc_install_root_env_overrides_the_roots() {
        let _lock = ENV_LOCK.lock().expect("env lock");
        let scratch = Scratch::new("env");
        let live = scratch.0.join("Custom").join("LIVE");
        fs::create_dir_all(live.join("USER")).expect("channel dir is writable");
        let _guard = EnvGuard::set(INSTALL_ROOT_ENV, &live);
        assert_eq!(roots(), vec![live]);
    }

    #[cfg(unix)]
    #[test]
    fn wine_paths_translate_c_drive_and_z_drive() {
        let prefix = Path::new("/home/player/.wine");
        assert_eq!(
            translate_windows_path(
                r"C:\Program Files\Roberts Space Industries\StarCitizen\LIVE\Bin64\StarCitizen.exe",
                Some(prefix),
            ),
            Some(prefix.join(
                "drive_c/Program Files/Roberts Space Industries/StarCitizen/LIVE/Bin64/StarCitizen.exe"
            ))
        );
        assert_eq!(
            translate_windows_path(
                r"Z:\home\player\Games\star-citizen\drive_c\Program Files\Roberts Space Industries\StarCitizen\LIVE\Bin64\StarCitizen.exe",
                Some(prefix),
            ),
            Some(PathBuf::from(
                "/home/player/Games/star-citizen/drive_c/Program Files/Roberts Space Industries/StarCitizen/LIVE/Bin64/StarCitizen.exe"
            ))
        );
        assert_eq!(
            translate_windows_path(r"C:\StarCitizen\LIVE\Bin64\StarCitizen.exe", None),
            None
        );
        assert_eq!(
            translate_windows_path("/already/linux/path", None),
            Some(PathBuf::from("/already/linux/path"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn running_processes_resolve_wine_prefixes_compat_prefixes_and_cwd() {
        use std::ffi::OsString;
        let scratch = Scratch::new("process");
        let prefix = scratch.0.join("compat/prefix");
        let live = prefix.join("drive_c/Program Files/Roberts Space Industries/StarCitizen/LIVE");
        fs::create_dir_all(live.join("Bin64")).expect("channel dir is writable");
        let exe = OsString::from(
            r"C:\Program Files\Roberts Space Industries\StarCitizen\LIVE\Bin64\StarCitizen.exe",
        );
        let env = vec![OsString::from(format!("WINEPREFIX={}", prefix.display()))];
        assert_eq!(
            root_from_process_details("StarCitizen.exe", &[exe], None, &env),
            Some(live.clone())
        );

        let cwd = live.join("Bin64");
        assert_eq!(
            root_from_process_details("StarCitizenDev.", &[], Some(&cwd), &[]),
            Some(live)
        );

        let compat = scratch.0.join("steam/steamapps/compatdata/12345");
        let ptu = compat.join("pfx/drive_c/Program Files/Roberts Space Industries/StarCitizen/PTU");
        fs::create_dir_all(ptu.join("USER")).expect("channel dir is writable");
        let compat_env = vec![OsString::from(format!(
            "STEAM_COMPAT_DATA_PATH={}",
            compat.display()
        ))];
        assert_eq!(
            wine_prefix_from_environ(&compat_env),
            Some(compat.join("pfx"))
        );
        let z_path = format!("Z:{}", ptu.join("Bin64/StarCitizen.exe").display());
        assert_eq!(
            root_from_process_details(
                "wine64-preloader",
                &[OsString::from(z_path)],
                None,
                &compat_env
            ),
            Some(ptu)
        );

        let bogus = scratch.0.join("usr/lib/wine");
        fs::create_dir_all(&bogus).expect("bogus dir is writable");
        assert_eq!(
            root_from_process_details(
                "StarCitizen.exe",
                &[OsString::from("/usr/lib/wine/wine64-preloader")],
                Some(&bogus),
                &[]
            ),
            None,
            "a Wine loader directory must not be returned as a channel root"
        );
    }

    #[cfg(unix)]
    #[test]
    fn linux_default_roots_expand_wineprefix_home_games_and_dot_wine() {
        let scratch = Scratch::new("defaults");
        let home = scratch.0.join("home");
        let custom = scratch.0.join("custom-prefix");
        let make = |prefix: &Path, channel: &str| {
            let root = prefix
                .join("drive_c/Program Files/Roberts Space Industries/StarCitizen")
                .join(channel);
            fs::create_dir_all(root.join("USER")).expect("channel dir is writable");
            root
        };
        let custom_live = make(&custom, "LIVE");
        let games_ptu = make(&home.join("Games/star-citizen"), "PTU");
        let dot_wine_live = make(&home.join(".wine"), "LIVE");

        assert_eq!(
            default_roots_from(Some(&custom), Some(&home)),
            vec![custom_live, games_ptu.clone(), dot_wine_live.clone()]
        );
        assert_eq!(
            default_roots_from(None, Some(&home)),
            vec![games_ptu.clone(), dot_wine_live.clone()]
        );
        assert_eq!(
            default_roots_from(Some(&home.join(".wine")), Some(&home)),
            vec![dot_wine_live, games_ptu],
            "WINEPREFIX matching ~/.wine is listed once"
        );
        assert!(default_roots_from(None, None).is_empty());
    }
}

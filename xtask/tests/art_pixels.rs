//! The drawn key art holds its pixels: one SHA-256 of decoded RGBA per file, in `art_pixels.txt`.

use std::collections::BTreeMap;
use std::path::Path;

use sha2::{Digest, Sha256};
use xtask::art::image::Rgba;

const DRAWN: &[&str] = &["imgs/ann", "imgs/derived", "imgs/fallback", "imgs/key"];

fn listing(bundle: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut pending: Vec<_> = DRAWN.iter().map(|dir| bundle.join(dir)).collect();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("a drawn directory") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let image = Rgba::load(&path).expect("a drawn PNG");
            let digest = Sha256::digest(image.pixels.as_flattened());
            let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            let relative = path.strip_prefix(bundle).expect("under the bundle");
            found.insert(
                relative.to_string_lossy().replace('\\', "/"),
                format!("{}x{} {hex}", image.width, image.height),
            );
        }
    }
    found
}

#[test]
fn the_drawn_art_matches_its_pixel_hashes() {
    let root = xtask::root();
    let bundle = tempfile::tempdir().expect("a scratch bundle");
    let manifest = xtask::generate::render()
        .expect("rendering the generated files")
        .into_iter()
        .find(|output| output.relative_path == "manifest.json")
        .expect("a manifest");
    std::fs::write(bundle.path().join("manifest.json"), manifest.contents)
        .expect("writing the manifest");

    xtask::art::placeholder::run(&root, bundle.path()).expect("placeholder art");
    xtask::art::annunciator::run(&root, bundle.path()).expect("annunciator art");
    xtask::assets::render_glyphs(&root, bundle.path()).expect("glyphs");
    let plan = xtask::assets::plan(&root, bundle.path()).expect("the drawing plan");
    xtask::art::action::run(&root, &plan).expect("action art");

    let drawn = listing(bundle.path());
    let expected_path = root.join("xtask/tests/art_pixels.txt");
    if std::env::var_os("UPDATE_GOLDENS").is_some() {
        let text: String = drawn
            .iter()
            .map(|(path, hash)| format!("{path} {hash}\n"))
            .collect();
        std::fs::write(&expected_path, text).expect("writing the hashes");
        return;
    }
    let expected: BTreeMap<String, String> = std::fs::read_to_string(&expected_path)
        .expect("reading the hashes")
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(path, hash)| (path.to_string(), hash.trim_end().to_string()))
        .collect();

    let changed: Vec<&str> = expected
        .keys()
        .chain(drawn.keys())
        .filter(|path| expected.get(*path) != drawn.get(*path))
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert!(
        changed.is_empty(),
        "{} drawn images differ from art_pixels.txt (re-bless with UPDATE_GOLDENS=1 if intended):\n{}",
        changed.len(),
        changed.join("\n")
    );
}

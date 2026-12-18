//! The Profile Navigation key: moves its deck between the pages of a StarDeck profile.

use serde_json::Value as Json;

use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate, COMPOSITED};
use crate::profiles::{NavTarget, PageView};
use crate::render::art;
use crate::render::fit::{fit, Fitted, Slot};
use crate::render::gauge::TextSize;
use crate::render::label;
use crate::render::stale::Veil;
use crate::render::svg::{n, Anchor, Svg};
use crate::render::Layer;
use crate::style::{self, Face, FaceKind, Rgb, Role, Shade, Theme};
use crate::tick::RenderContext;

pub mod keys {
    pub const KIND: &str = "nav_kind";
    pub const PAGE: &str = "nav_page";
    pub const ALSO: &str = "nav_also";
    pub const LABEL: &str = "nav_label";
    pub const ICON: &str = "nav_icon";
    pub const IMAGE: &str = "nav_image";
    pub const COLOR: &str = "nav_color";
    pub const ARROW: &str = "nav_arrow";
}

/// A press held at least this long on a cycling key goes home instead of forward.
pub const HOLD_FOR_HOME_MS: u128 = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NavKind {
    /// Opens one page; zero-based.
    #[default]
    Tab,
    Home,
    Previous,
    Next,
    /// Press for the next page, hold for the first.
    Cycle,
    /// Shows the page the deck is on; press for the first.
    Current,
}

impl NavKind {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        match style::text(settings, keys::KIND) {
            Some("home") => NavKind::Home,
            Some("prev") => NavKind::Previous,
            Some("next") => NavKind::Next,
            Some("cycle") => NavKind::Cycle,
            Some("current") => NavKind::Current,
            _ => NavKind::Tab,
        }
    }

    /// Whether the key decides on release, once it knows how long it was held.
    #[must_use]
    pub fn waits_for_release(self) -> bool {
        self == NavKind::Cycle
    }

    /// Where a press sends the deck; `held` only matters to a cycling key.
    #[must_use]
    pub fn target(self, settings: &Json, held: bool) -> NavTarget {
        match self {
            NavKind::Tab => NavTarget::Page(page_of(settings)),
            NavKind::Home | NavKind::Current => NavTarget::Home,
            NavKind::Previous => NavTarget::Previous,
            NavKind::Next => NavTarget::Next,
            NavKind::Cycle if held => NavTarget::Home,
            NavKind::Cycle => NavTarget::Next,
        }
    }
}

/// The tab's page, zero-based; the setting counts from one.
fn page_of(settings: &Json) -> u8 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
    style::number(settings, keys::PAGE).map_or(0, |page| (page.clamp(1.0, 64.0) - 1.0) as u8)
}

// Whether the tab also stands for `page`, zero-based; the setting lists pages from one.
fn also_lights(settings: &Json, page: u8) -> bool {
    style::text(settings, keys::ALSO).is_some_and(|list| {
        list.split(',')
            .filter_map(|item| item.trim().parse::<u8>().ok())
            .any(|listed| listed.checked_sub(1) == Some(page))
    })
}

/// The section icons a page key can show, with the label each suggests.
pub const ICONS: &[(&str, &str, &str)] = &[
    (
        "flight",
        "imgs/sc/5-modes/v_set_flight_mode__flight.png",
        "PILOT",
    ),
    (
        "combat",
        "imgs/sc/5-modes/v_set_guns_mode__guns.png",
        "COMBAT",
    ),
    (
        "missiles",
        "imgs/sc/5-modes/missiles_mode__missile_bomb.png",
        "MSL",
    ),
    (
        "weapons",
        "imgs/sc/7-power/v_power_toggle_weapons__MFD-Icon-Weapons.png",
        "WPN",
    ),
    (
        "mining",
        "imgs/sc/5-modes/v_set_mining_mode__mining.png",
        "MINE",
    ),
    (
        "salvage",
        "imgs/sc/5-modes/v_set_salvage_mode__salvage.png",
        "SALVAGE",
    ),
    (
        "scan",
        "imgs/sc/5-modes/v_set_scan_mode__scanning.png",
        "SCAN",
    ),
    (
        "quantum",
        "imgs/sc/5-modes/v_set_quantum_mode__quantum_travel.png",
        "QT",
    ),
    (
        "power",
        "imgs/sc/7-power/v_power_toggle__Engineering_Icon_ItemPowerPlant.png",
        "POWER",
    ),
    (
        "shields",
        "imgs/sc/7-power/v_power_toggle_shields__icon-shield.png",
        "SHIELDS",
    ),
    (
        "lights",
        "imgs/sc/3-ship/v_lights__icon_common_ship_headlight.png",
        "LIGHTS",
    ),
    (
        "doors",
        "imgs/sc/3-ship/v_toggle_all_doors__icon_common_Doors.png",
        "DOORS",
    ),
    (
        "landing",
        "imgs/sc/6-flight/v_toggle_landing_system__icon_common_landing_gear.png",
        "LAND",
    ),
    (
        "comms",
        "imgs/sc/3-ship/v_target_hail__icon_common_comms_audio_call.png",
        "COMMS",
    ),
    (
        "radar",
        "imgs/sc/3-ship/v_invoke_ping__icon_common_radar.png",
        "RADAR",
    ),
    (
        "starmap",
        "imgs/sc/2-player/v_starmap__icon_common_starmap_navigate.png",
        "NAV",
    ),
    (
        "on_foot",
        "imgs/sc/2-player/visor_wipe__icon_common_helmet.png",
        "ON FOOT",
    ),
    (
        "systems",
        "imgs/sc/7-power/v_power_toggle__icon_common_power_status.png",
        "SYSTEMS",
    ),
    ("home", "imgs/sc/2-player/mobiglas__home.png", "HOME"),
    (
        "turret",
        "imgs/sc/4-seat/v_enter_remote_turret__icon_common_turret.png",
        "TURRET",
    ),
];

fn icon_path(id: &str) -> Option<&'static str> {
    ICONS
        .iter()
        .find(|(name, _, _)| *name == id)
        .map(|(_, path, _)| *path)
}

/// The text a key shows when no label is set.
fn default_label(kind: NavKind, settings: &Json, view: Option<&PageView>) -> String {
    let page_name = |page: u8| {
        view.and_then(|view| view.names.get(usize::from(page)))
            .map_or_else(|| format!("PAGE {}", page + 1), |name| name.to_uppercase())
    };
    let step = |back: bool, fallback: &str| {
        view.filter(|view| !view.names.is_empty()).map_or_else(
            || fallback.to_owned(),
            |view| {
                #[allow(clippy::cast_possible_truncation)] // a profile has few pages
                let count = view.names.len() as u8;
                let offset = if back { count - 1 } else { 1 };
                page_name((view.current + offset) % count)
            },
        )
    };
    match kind {
        NavKind::Tab => page_name(page_of(settings)),
        NavKind::Home => "HOME".to_owned(),
        NavKind::Previous => step(true, "PREV"),
        NavKind::Next => step(false, "NEXT"),
        NavKind::Cycle | NavKind::Current => page_name(view.map_or(0, |view| view.current)),
    }
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    view: Option<&PageView>,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let settings = &key.settings;
    let kind = NavKind::from_settings(settings);
    let label = style::text(settings, keys::LABEL)
        .map_or_else(|| default_label(kind, settings, view), str::to_owned);
    let icon = style::text(settings, keys::IMAGE)
        .map(|path| (path, true))
        .or_else(|| {
            style::text(settings, keys::ICON)
                .and_then(icon_path)
                .map(|path| (path, false))
        })
        .or_else(|| {
            (kind == NavKind::Home).then(|| (icon_path("home").unwrap_or_default(), false))
        });
    let active = kind == NavKind::Tab
        && view.is_some_and(|view| {
            view.current == page_of(settings) || also_lights(settings, view.current)
        });
    let accent = style::color(settings, keys::COLOR, Shade::Role(Role::Accent));
    let face = Face::from_settings(settings, ctx.dead, FaceKind::Drawn);
    let size = label::setting(settings);
    let arrow = style::flag(settings, keys::ARROW, false);
    let veil = ctx.veil();

    let digest = format!(
        "{COMPOSITED}nav\u{1f}{label}\u{1f}{icon:?}\u{1f}{active}\u{1f}{:?}\u{1f}{}\u{1f}{accent:?}{}{}",
        view.map(|view| (view.current, view.names.len())),
        face.digest(),
        if size == TextSize::Auto {
            String::new()
        } else {
            format!("\u{1f}{size:?}")
        },
        if arrow { "\u{1f}arrow" } else { "" }
    ) + Veil::digest(veil);
    if already_showing(&digest) {
        return None;
    }

    let picture = Picture {
        kind,
        label: &label,
        active,
        accent,
        view,
        has_icon: icon.is_some(),
        size,
        arrow,
    };
    let image = draw(&picture, &face, icon, veil).ok()?;
    Some(KeyUpdate::new(
        DrainClass::Gauge,
        digest,
        vec![sd_protocol::Outbound::set_image(context, image)],
    ))
}

struct Picture<'a> {
    kind: NavKind,
    label: &'a str,
    active: bool,
    accent: Rgb,
    view: Option<&'a PageView>,
    has_icon: bool,
    size: TextSize,
    arrow: bool,
}

const ICON_SIZE: f32 = 46.0;

fn draw(
    picture: &Picture<'_>,
    face: &Face,
    icon: Option<(&str, bool)>,
    veil: Option<Veil>,
) -> Result<sd_protocol::ImageSource, crate::render::RenderError> {
    let theme = Theme::current();
    let background = face.background.as_deref().and_then(art::load_background);
    let (ink, fill) = if picture.active {
        (
            theme.get(Role::Face),
            Some(picture.accent.mix(Rgb(0xff, 0xff, 0xff), 0.55)),
        )
    } else {
        (theme.get(Role::Value), None)
    };
    let dim = picture.view.is_none();
    let label_color = if dim { theme.get(Role::Absent) } else { ink };

    let mut base = Svg::new();
    match fill {
        Some(fill) => base.raw(&format!(
            r#"<rect x="4" y="4" width="136" height="136" rx="16" fill="{fill}"/>"#
        )),
        None => base.face(face, face.color),
    }
    let beneath: Vec<Layer<'_>> = background
        .as_deref()
        .map(Layer::opaque)
        .into_iter()
        .collect();
    let base = base.finish().rasterise_layers(&beneath)?;

    let glyph = icon.and_then(|(path, own)| {
        let art = if own {
            art::load_background(path)
        } else {
            art::load(path)
        }?;
        crate::render::trigger_face::place_glyph(
            &art,
            label_color,
            72.0 - ICON_SIZE / 2.0,
            28.0,
            ICON_SIZE,
        )
        .ok()
    });

    let mut svg = Svg::new();
    if picture.active {
        pin(&mut svg, 18.0, 16.0, ink);
    }
    if let Some(view) = picture.view {
        if !matches!(picture.kind, NavKind::Current | NavKind::Cycle) {
            let name = view
                .names
                .get(usize::from(view.current))
                .map_or_else(String::new, |name| name.to_uppercase());
            let fitted = fit(&name, Slot::new(80.0, 13.0, 9.0));
            let width = crate::render::font::width(&fitted.text, fitted.size);
            svg.raw(&format!(
                r#"<circle cx="{}" cy="16" r="4" fill="none" stroke="{ink}" stroke-width="1.5"/>"#,
                n(128.0 - width - 8.0)
            ));
            svg.text(
                128.0,
                21.0,
                fitted.size,
                ink,
                Anchor::End,
                &fitted.text,
                None,
            );
        }
    }
    let (label_x, label_y, fitted) = label_line(picture);
    svg.text(
        label_x,
        label_y,
        fitted.size,
        label_color,
        Anchor::Middle,
        &fitted.text,
        None,
    );
    dots(&mut svg, picture, label_color);
    chevron(
        &mut svg,
        direction(picture),
        if picture.has_icon {
            28.0 + ICON_SIZE / 2.0
        } else {
            72.0
        },
        label_color,
    );
    let mut layers = vec![Layer::opaque(&base)];
    if let Some(glyph) = glyph.as_ref() {
        layers.push(Layer::opaque(glyph));
    }
    svg.finish().png_image_marked(&layers, veil, face.tinted)
}

/// Where the label sits; beside a chevron on its line, it moves aside to clear it.
fn label_line(picture: &Picture<'_>) -> (f32, f32, Fitted) {
    let (baseline, nominal) = if picture.has_icon {
        (108.0, 30.0)
    } else {
        (86.0, 38.0)
    };
    let (x, width) = match direction(picture) {
        Some(side) if !picture.has_icon => (72.0 - 9.0 * side, 100.0),
        _ => (72.0, 122.0),
    };
    let slot = label::slot(picture.size, Slot::new(width, nominal, 13.0), width);
    (x, baseline, fit(picture.label, slot))
}

/// Which way the key's chevron points, 1 right and -1 left, if it draws one.
fn direction(picture: &Picture<'_>) -> Option<f32> {
    match picture.kind {
        NavKind::Next | NavKind::Cycle => Some(1.0),
        NavKind::Previous => Some(-1.0),
        NavKind::Tab if picture.arrow => Some(1.0),
        _ => None,
    }
}

fn pin(svg: &mut Svg, x: f32, y: f32, color: Rgb) {
    let theme = Theme::current();
    svg.raw(&format!(
        r#"<path d="M{} {} c-4 0 -7 3 -7 7 c0 5 7 11 7 11 c0 0 7 -6 7 -11 c0 -4 -3 -7 -7 -7z" fill="{color}"/><circle cx="{}" cy="{}" r="2.5" fill="{}"/>"#,
        n(x),
        n(y - 7.0),
        n(x),
        n(y),
        theme.get(Role::Face).mix(color, 0.3)
    ));
}

/// The page dots along the bottom, the current page drawn long.
fn dots(svg: &mut Svg, picture: &Picture<'_>, color: Rgb) {
    let Some(view) = picture.view else {
        return;
    };
    let count = view.names.len().min(10);
    if count < 2 {
        return;
    }
    #[allow(clippy::cast_precision_loss)] // ten at most
    let width = 9.0 * (count - 1) as f32 + 10.0;
    let mut x = 72.0 - width / 2.0;
    let y = 127.0;
    for page in 0..count {
        if page == usize::from(view.current) {
            svg.rect(x - 2.0, y - 2.5, 14.0, 5.0, 2.5, &color.to_string(), 1.0);
            x += 19.0;
        } else {
            svg.raw(&format!(
                r#"<circle cx="{}" cy="{}" r="2" fill="{color}" opacity="0.7"/>"#,
                n(x),
                n(y)
            ));
            x += 9.0;
        }
    }
}

/// A large chevron at the key's side, level with the icon, pointing where a press goes.
fn chevron(svg: &mut Svg, direction: Option<f32>, y: f32, color: Rgb) {
    let Some(direction) = direction else {
        return;
    };
    let tip = if direction > 0.0 { 130.0 } else { 14.0 };
    let back = tip - 9.0 * direction;
    svg.raw(&format!(
        r#"<path d="M{} {} L{} {} L{} {}" fill="none" stroke="{color}" stroke-width="3.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
        n(back),
        n(y - 12.0),
        n(tip),
        n(y),
        n(back),
        n(y + 12.0)
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const VIEW: PageView = PageView {
        profile: "StarDeck Plus",
        current: 1,
        names: &["Flight", "Combat", "On Foot"],
    };

    fn ctx() -> RenderContext<'static> {
        RenderContext {
            frame: None,
            phase: crate::tick::FlashPhase::at(0),
            stale: false,
            live: false,
            dead: false,
            tick: 0,
            must_draw: false,
        }
    }

    fn digest(settings: serde_json::Value, view: Option<&PageView>) -> String {
        let key = KeyInstance::new(crate::keys::PAGE_NAV, "D", settings);
        render("c", &key, &ctx(), view, |_| false)
            .expect("a page key always draws")
            .digest
    }

    #[test]
    fn each_kind_sends_the_deck_where_its_name_says() {
        let tab = json!({ "nav_page": 3 });
        assert_eq!(
            NavKind::from_settings(&tab).target(&tab, false),
            NavTarget::Page(2)
        );
        let cycle = json!({ "nav_kind": "cycle" });
        let kind = NavKind::from_settings(&cycle);
        assert!(kind.waits_for_release());
        assert_eq!(kind.target(&cycle, false), NavTarget::Next);
        assert_eq!(kind.target(&cycle, true), NavTarget::Home);
        for (name, target) in [
            ("home", NavTarget::Home),
            ("prev", NavTarget::Previous),
            ("next", NavTarget::Next),
            ("current", NavTarget::Home),
        ] {
            let settings = json!({ "nav_kind": name });
            assert_eq!(
                NavKind::from_settings(&settings).target(&settings, false),
                target
            );
        }
    }

    #[test]
    fn a_tab_lights_only_on_its_own_page() {
        let on = digest(json!({ "nav_page": 2 }), Some(&VIEW));
        let off = digest(json!({ "nav_page": 1 }), Some(&VIEW));
        assert!(on.contains("\u{1f}true\u{1f}"), "{on}");
        assert!(off.contains("\u{1f}false\u{1f}"), "{off}");
    }

    #[test]
    fn a_tab_also_lights_on_its_extra_pages() {
        let lit = digest(json!({ "nav_page": 1, "nav_also": "2, 3" }), Some(&VIEW));
        assert!(lit.contains("\u{1f}true\u{1f}"), "{lit}");
        let unlisted = digest(json!({ "nav_page": 1, "nav_also": "3" }), Some(&VIEW));
        assert!(unlisted.contains("\u{1f}false\u{1f}"), "{unlisted}");
    }

    #[test]
    fn a_tab_is_named_after_its_page_unless_labelled() {
        assert!(digest(json!({ "nav_page": 3 }), Some(&VIEW)).contains("ON FOOT"));
        assert!(digest(json!({ "nav_page": 3 }), None).contains("PAGE 3"));
        assert!(digest(json!({ "nav_page": 3, "nav_label": "EVA" }), Some(&VIEW)).contains("EVA"));
    }

    #[test]
    fn every_icon_names_a_rendered_game_icon() {
        for (id, path, label) in ICONS {
            assert!(
                path.starts_with("imgs/sc/") && path.ends_with(".png"),
                "{id}"
            );
            assert!(!label.is_empty() && label.len() <= 8, "{id}");
        }
    }

    fn tab(size: TextSize, has_icon: bool) -> Picture<'static> {
        Picture {
            kind: NavKind::Tab,
            label: "SHIP",
            active: false,
            accent: Rgb(0, 0, 0),
            view: Some(&VIEW),
            has_icon,
            size,
            arrow: false,
        }
    }

    #[test]
    fn page_nav_label_obeys_an_explicit_size() {
        for (size, nominal) in [
            (TextSize::Small, 16.0),
            (TextSize::Medium, 20.0),
            (TextSize::Large, 26.0),
            (TextSize::Huge, 32.0),
        ] {
            for has_icon in [false, true] {
                assert_eq!(label_line(&tab(size, has_icon)).2.size, nominal, "{size:?}");
            }
        }
    }

    #[test]
    fn page_nav_auto_label_is_unchanged() {
        assert_eq!(
            label_line(&tab(TextSize::Auto, false)),
            (72.0, 86.0, fit("SHIP", Slot::new(122.0, 38.0, 13.0)))
        );
        assert_eq!(
            label_line(&tab(TextSize::Auto, true)),
            (72.0, 108.0, fit("SHIP", Slot::new(122.0, 30.0, 13.0)))
        );
        assert_eq!(
            digest(json!({ "nav_page": 2 }), Some(&VIEW)),
            digest(json!({ "nav_page": 2, "label_size": "" }), Some(&VIEW))
        );
        assert_ne!(
            digest(json!({ "nav_page": 2 }), Some(&VIEW)),
            digest(json!({ "nav_page": 2, "label_size": "xl" }), Some(&VIEW))
        );
    }

    #[test]
    fn an_arrowed_tab_draws_a_chevron_and_moves_its_label_clear() {
        let arrowed = Picture {
            arrow: true,
            ..tab(TextSize::Auto, false)
        };
        assert_eq!(direction(&tab(TextSize::Auto, false)), None);
        assert_eq!(direction(&arrowed), Some(1.0));
        let (x, _, fitted) = label_line(&arrowed);
        let right = x + crate::render::font::width(&fitted.text, fitted.size) / 2.0;
        assert!(
            right < 130.0 - 9.0,
            "the label ends at {right}, the chevron starts at 121"
        );
        assert_ne!(
            digest(json!({ "nav_page": 2 }), Some(&VIEW)),
            digest(json!({ "nav_page": 2, "nav_arrow": true }), Some(&VIEW))
        );
    }

    #[test]
    fn page_nav_xl_label_clears_the_body() {
        let (_, baseline, fitted) = label_line(&tab(TextSize::Huge, true));
        let (top, bottom) = label::cap_box(baseline, fitted.size);
        assert!(
            top >= 28.0 + ICON_SIZE,
            "the icon ends at {}, the label starts at {top}",
            28.0 + ICON_SIZE
        );
        assert!(bottom < 127.0 - 2.5, "the page dots start at 124.5");
        let (_, baseline, fitted) = label_line(&tab(TextSize::Huge, false));
        let (top, bottom) = label::cap_box(baseline, fitted.size);
        assert!(top > 21.0 && bottom < 124.5, "{top} {bottom}");
    }
}

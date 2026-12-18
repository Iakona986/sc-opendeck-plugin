//! Per-key visual settings shared by every keypad key type; a malformed value reads as the default.

use std::sync::PoisonError;

use serde_json::Value;

pub const BACKGROUND: &str = "background";
/// 0–100: how opaque the key's own face, or its art, is over [`BACKGROUND`].
pub const BG_OPACITY: &str = "bg_opacity";
pub const DEFAULT_OPACITY: u8 = 90;
pub const BG_COLOR: &str = "bg_color";
pub const DEAD_TINT: &str = "dead_tint";
pub const ART_BLEND: &str = "art_blend";
pub const SEE_THROUGH: &str = "see_through";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceKind {
    Drawn,
    Art,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// This colour blended toward `to` by `amount` (0–1).
    #[must_use]
    pub fn mix(self, to: Rgb, amount: f32) -> Rgb {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // between two u8s
        let channel = |a: u8, b: u8| {
            (f32::from(a) + (f32::from(b) - f32::from(a)) * amount.clamp(0.0, 1.0)).round() as u8
        };
        Rgb(
            channel(self.0, to.0),
            channel(self.1, to.1),
            channel(self.2, to.2),
        )
    }

    /// `#rrggbb` or `#rgb`, case-insensitive; anything else is `None`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.trim().strip_prefix('#')?;
        let channel = |at: usize, len: usize| u8::from_str_radix(hex.get(at..at + len)?, 16).ok();
        match hex.len() {
            6 => Some(Self(channel(0, 2)?, channel(2, 2)?, channel(4, 2)?)),
            3 => {
                let short = |at| channel(at, 1).map(|v| v * 17);
                Some(Self(short(0)?, short(1)?, short(2)?))
            }
            _ => None,
        }
    }
}

impl std::fmt::Display for Rgb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

pub mod palette {
    use super::Rgb;

    pub const OFF: Rgb = Rgb(0x2c, 0x3e, 0x55);
    pub const WARN: Rgb = Rgb(0xf0, 0xa0, 0x20);
    pub const DEAD: Rgb = Rgb(0xb0, 0x14, 0x1c);
    pub const DROOP: Rgb = Rgb(0xe8, 0x58, 0x4a);
    pub const BLOOD: Rgb = Rgb(0xc8, 0x12, 0x1c);
    pub const DEAD_FRAME: Rgb = Rgb(0x9c, 0x1a, 0x20);
}

/// The role defaults; reachable only through `Role::default_rgb`, so a renderer reads the theme.
mod defaults {
    use super::Rgb;

    pub const FACE: Rgb = Rgb(0x0a, 0x12, 0x20);
    pub const LABEL: Rgb = Rgb(0x8f, 0xb3, 0xd9);
    pub const VALUE: Rgb = Rgb(0xea, 0xf4, 0xff);
    pub const ACCENT: Rgb = Rgb(0x3d, 0x9d, 0xf2);
    pub const TRACK: Rgb = Rgb(0x16, 0x26, 0x3a);
    pub const GOLD: Rgb = Rgb(0xd9, 0xa4, 0x41);
    pub const CRIT: Rgb = Rgb(0xff, 0x41, 0x36);
    pub const ABSENT: Rgb = Rgb(0x4f, 0x63, 0x78);
    pub const CHARGE: Rgb = Rgb(0x2f, 0xc4, 0xa8);
    pub const LAMP: Rgb = Rgb(0x4c, 0xd9, 0x6a);
    pub const STEALTH: Rgb = Rgb(0x9b, 0x7c, 0xf2);
    pub const ACTIVE: Rgb = Rgb(0xff, 0xd0, 0x1c);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum Role {
    Accent,
    Mode,
    Danger,
    Caution,
    /// Something in progress: spooling, calibrating, a toggle changing.
    Active,
    /// A lit indicator lamp on a switch.
    Ready,
    Charge,
    Label,
    Value,
    Track,
    Face,
    Absent,
}

impl Role {
    pub const ALL: [Role; 12] = [
        Role::Accent,
        Role::Mode,
        Role::Danger,
        Role::Caution,
        Role::Active,
        Role::Ready,
        Role::Charge,
        Role::Label,
        Role::Value,
        Role::Track,
        Role::Face,
        Role::Absent,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Role::Accent => "accent",
            Role::Mode => "mode",
            Role::Danger => "danger",
            Role::Caution => "caution",
            Role::Active => "active",
            Role::Ready => "ready",
            Role::Charge => "charge",
            Role::Label => "label",
            Role::Value => "value",
            Role::Track => "track",
            Role::Face => "face",
            Role::Absent => "absent",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|role| role.name() == name)
    }

    #[must_use]
    const fn default_rgb(self) -> Rgb {
        match self {
            Role::Accent => defaults::ACCENT,
            Role::Mode => defaults::STEALTH,
            Role::Danger => defaults::CRIT,
            Role::Caution => defaults::GOLD,
            Role::Active => defaults::ACTIVE,
            Role::Ready => defaults::LAMP,
            Role::Charge => defaults::CHARGE,
            Role::Label => defaults::LABEL,
            Role::Value => defaults::VALUE,
            Role::Track => defaults::TRACK,
            Role::Face => defaults::FACE,
            Role::Absent => defaults::ABSENT,
        }
    }

    #[must_use]
    pub fn setting(self) -> &'static str {
        match self {
            Role::Accent => "theme_accent",
            Role::Mode => "theme_mode",
            Role::Danger => "theme_danger",
            Role::Caution => "theme_caution",
            Role::Active => "theme_active",
            Role::Ready => "theme_ready",
            Role::Charge => "theme_charge",
            Role::Label => "theme_label",
            Role::Value => "theme_value",
            Role::Track => "theme_track",
            Role::Face => "theme_face",
            Role::Absent => "theme_absent",
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// A colour default: a theme role or a fixed value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shade {
    Role(Role),
    Fixed(Rgb),
}

impl Shade {
    /// `role:<name>` or `#rrggbb`; anything else is `None`.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.strip_prefix("role:") {
            Some(name) => Role::from_name(name).map(Self::Role),
            None => Rgb::parse(value).map(Self::Fixed),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    colors: [Rgb; Role::ALL.len()],
}

impl Theme {
    const DEFAULT: Theme = {
        let mut colors = [defaults::FACE; Role::ALL.len()];
        let mut i = 0;
        while i < colors.len() {
            colors[i] = Role::ALL[i].default_rgb();
            i += 1;
        }
        Theme { colors }
    };
}

impl Default for Theme {
    fn default() -> Self {
        Self::DEFAULT
    }
}

static CURRENT: std::sync::RwLock<Theme> = std::sync::RwLock::new(Theme::DEFAULT);

impl Theme {
    #[must_use]
    pub fn get(&self, role: Role) -> Rgb {
        self.colors[role.index()]
    }

    #[must_use]
    pub fn with(mut self, role: Role, color: Rgb) -> Self {
        self.colors[role.index()] = color;
        self
    }

    #[must_use]
    pub fn resolve(&self, shade: Shade) -> Rgb {
        match shade {
            Shade::Role(role) => self.get(role),
            Shade::Fixed(color) => color,
        }
    }

    /// A setting's colour: `role:<name>` through this theme, `#rrggbb` as is, else `default`.
    #[must_use]
    pub fn color(&self, settings: &Value, key: &str, default: Shade) -> Rgb {
        let own = text(settings, key).and_then(Shade::parse);
        self.resolve(own.unwrap_or(default))
    }

    #[must_use]
    pub fn current() -> Theme {
        *CURRENT.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes `theme` the process-wide theme; true when it differs from the one before.
    pub fn install(theme: Theme) -> bool {
        let mut current = CURRENT.write().unwrap_or_else(PoisonError::into_inner);
        let changed = *current != theme;
        *current = theme;
        changed
    }
}

/// [`Theme::color`] on the process-wide theme.
#[must_use]
pub fn color(settings: &Value, key: &str, default: Shade) -> Rgb {
    Theme::current().color(settings, key, default)
}

#[must_use]
pub fn flag(settings: &Value, key: &str, default: bool) -> bool {
    settings
        .get(key)
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

#[must_use]
pub fn number(settings: &Value, key: &str) -> Option<f64> {
    let value = settings.get(key)?;
    let number = value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())?;
    number.is_finite().then_some(number)
}

#[must_use]
pub fn percent(settings: &Value, key: &str) -> Option<u8> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
    number(settings, key).map(|value| value.clamp(0.0, 100.0).round() as u8)
}

#[must_use]
pub fn text<'a>(settings: &'a Value, key: &str) -> Option<&'a str> {
    settings
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Face {
    pub background: Option<String>,
    pub opacity: u8,
    pub color: Rgb,
    pub screen: bool,
    pub dead_tint: bool,
    pub tinted: bool,
    pub see_through: bool,
    pub default_opacity: u8,
}

impl Face {
    #[must_use]
    pub fn from_settings(settings: &Value, dead: bool, kind: FaceKind) -> Self {
        let background = text(settings, BACKGROUND).map(str::to_owned);
        let over_background = background.is_some();
        let default_opacity = match (kind, over_background) {
            (FaceKind::Drawn, true) => 0,
            (FaceKind::Drawn, false) => DEFAULT_OPACITY,
            (FaceKind::Art, _) => 100,
        };
        let opacity = percent(settings, BG_OPACITY).unwrap_or(default_opacity);
        let screen = match text(settings, ART_BLEND) {
            Some("screen") => true,
            Some("normal") => false,
            _ => over_background && kind == FaceKind::Art,
        };
        let dead_tint = flag(settings, DEAD_TINT, true);
        Self {
            background,
            opacity,
            color: color(settings, BG_COLOR, Shade::Role(Role::Face)),
            screen,
            dead_tint,
            tinted: dead_tint && dead,
            see_through: flag(settings, SEE_THROUGH, false),
            default_opacity,
        }
    }

    #[must_use]
    pub fn plain() -> Self {
        Self::from_settings(&Value::Null, false, FaceKind::Drawn)
    }

    #[must_use]
    pub fn needs_compositing(&self) -> bool {
        self.background.is_some() || self.tinted || self.opacity < 100 || self.see_through
    }

    #[must_use]
    pub fn is_transparent(&self) -> bool {
        self.see_through && self.background.is_none()
    }

    #[must_use]
    pub fn alpha(&self) -> f32 {
        f32::from(self.opacity) / 100.0
    }

    #[must_use]
    pub fn digest(&self) -> String {
        let mut out = String::new();
        if let Some(background) = &self.background {
            out.push('@');
            out.push_str(background);
        }
        if self.opacity != self.default_opacity {
            out.push_str(&format!("%{}", self.opacity));
        }
        if self.color != defaults::FACE {
            out.push_str(&self.color.to_string());
        }
        if self.screen {
            out.push('s');
        }
        if self.tinted {
            out.push('\u{2020}');
        }
        if self.see_through {
            out.push('k');
        }
        out
    }
}

#[must_use]
pub fn hash_of(value: &impl std::hash::Hash) -> u64 {
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
    BuildHasherDefault::<DefaultHasher>::default().hash_one(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn role_resolves_through_the_theme() {
        let theme = Theme::default().with(Role::Mode, Rgb(0xff, 0, 0));
        let settings = json!({ "c": "role:mode" });
        assert_eq!(
            theme.color(&settings, "c", Shade::Fixed(palette::OFF)),
            Rgb(0xff, 0, 0)
        );
    }

    #[test]
    fn hex_is_used_as_is() {
        let theme = Theme::default().with(Role::Accent, Rgb(1, 2, 3));
        let settings = json!({ "c": "#123456" });
        assert_eq!(
            theme.color(&settings, "c", Shade::Role(Role::Accent)),
            Rgb(0x12, 0x34, 0x56)
        );
    }

    #[test]
    fn unknown_role_uses_the_default() {
        let theme = Theme::default().with(Role::Accent, Rgb(1, 2, 3));
        let settings = json!({ "c": "role:nope" });
        assert_eq!(
            theme.color(&settings, "c", Shade::Role(Role::Accent)),
            Rgb(1, 2, 3)
        );
    }

    #[test]
    fn a_setting_beats_a_different_default_role() {
        let theme = Theme::default()
            .with(Role::Mode, Rgb(9, 9, 9))
            .with(Role::Danger, Rgb(8, 8, 8));
        let settings = json!({ "c": "role:mode" });
        assert_eq!(
            theme.color(&settings, "c", Shade::Role(Role::Danger)),
            Rgb(9, 9, 9)
        );
    }

    #[test]
    fn role_indices_follow_all() {
        for (i, role) in Role::ALL.iter().enumerate() {
            assert_eq!(role.index(), i);
        }
    }

    #[test]
    fn unset_uses_the_default_shade() {
        let theme = Theme::default().with(Role::Label, Rgb(0, 0xff, 0));
        assert_eq!(
            theme.color(&json!({}), "c", Shade::Role(Role::Label)),
            Rgb(0, 0xff, 0)
        );
    }

    #[test]
    fn role_names_round_trip() {
        for role in Role::ALL {
            assert_eq!(Role::from_name(role.name()), Some(role));
            assert_eq!(role.setting(), format!("theme_{}", role.name()));
        }
    }

    #[test]
    fn default_theme_matches_the_palette() {
        let theme = Theme::default();
        assert_eq!(theme.get(Role::Accent), defaults::ACCENT);
        assert_eq!(theme.get(Role::Mode), defaults::STEALTH);
        assert_eq!(theme.get(Role::Danger), defaults::CRIT);
        assert_eq!(theme.get(Role::Caution), defaults::GOLD);
        assert_eq!(theme.get(Role::Active), defaults::ACTIVE);
        assert_eq!(theme.get(Role::Ready), defaults::LAMP);
        assert_eq!(theme.get(Role::Charge), defaults::CHARGE);
        assert_eq!(theme.get(Role::Label), defaults::LABEL);
        assert_eq!(theme.get(Role::Value), defaults::VALUE);
        assert_eq!(theme.get(Role::Track), defaults::TRACK);
        assert_eq!(theme.get(Role::Face), defaults::FACE);
        assert_eq!(theme.get(Role::Absent), defaults::ABSENT);
    }

    #[test]
    fn colours_parse_in_both_lengths_and_reject_the_rest() {
        assert_eq!(Rgb::parse("#3d9df2"), Some(Rgb(0x3d, 0x9d, 0xf2)));
        assert_eq!(Rgb::parse("#3D9DF2"), Some(Rgb(0x3d, 0x9d, 0xf2)));
        assert_eq!(Rgb::parse("#fff"), Some(Rgb(255, 255, 255)));
        for bad in ["3d9df2", "#3d9df", "#zzzzzz", "", "#"] {
            assert_eq!(Rgb::parse(bad), None, "{bad}");
        }
        assert_eq!(Rgb(0x3d, 0x9d, 0xf2).to_string(), "#3d9df2");
    }

    #[test]
    fn numbers_come_from_numbers_or_strings() {
        let settings = json!({ "a": 40, "b": "62.5", "c": "nope", "d": 250 });
        assert_eq!(number(&settings, "a"), Some(40.0));
        assert_eq!(number(&settings, "b"), Some(62.5));
        assert_eq!(number(&settings, "c"), None);
        assert_eq!(percent(&settings, "d"), Some(100));
    }

    #[test]
    fn opacity_defaults_by_whether_there_is_a_background() {
        assert_eq!(Face::plain().opacity, DEFAULT_OPACITY);
        assert_eq!(
            Face::from_settings(&json!({}), false, FaceKind::Art).opacity,
            100
        );
        assert!(!Face::from_settings(&json!({}), false, FaceKind::Art).needs_compositing());
        let over_art = Face::from_settings(
            &json!({ "background": "imgs/bg/x.png" }),
            false,
            FaceKind::Drawn,
        );
        assert_eq!(over_art.opacity, 0);
        let chosen = Face::from_settings(
            &json!({ "background": "imgs/bg/x.png", "bg_opacity": 60 }),
            false,
            FaceKind::Drawn,
        );
        assert_eq!(chosen.opacity, 60);

        let icon = Face::from_settings(
            &json!({ "background": "imgs/bg/x.png" }),
            false,
            FaceKind::Art,
        );
        assert_eq!(icon.opacity, 100, "art is screened rather than faded");
        assert!(icon.screen);
        assert!(!Face::plain().screen);
    }

    #[test]
    fn the_tint_shows_only_when_dead_and_wanted() {
        assert!(!Face::from_settings(&json!({}), false, FaceKind::Drawn).tinted);
        assert!(
            Face::from_settings(&json!({}), true, FaceKind::Drawn).tinted,
            "on by default"
        );
        assert!(!Face::from_settings(&json!({ "dead_tint": false }), true, FaceKind::Art).tinted);
    }

    #[test]
    fn a_plain_face_adds_nothing_to_a_digest() {
        assert_eq!(Face::plain().digest(), "");
        assert_ne!(
            Face::from_settings(&json!({}), true, FaceKind::Drawn).digest(),
            ""
        );
        assert_ne!(
            Face::from_settings(&json!({ "bg_opacity": 50 }), false, FaceKind::Drawn).digest(),
            ""
        );
    }
}

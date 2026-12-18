//! Auto-switches each deck's page from the published game context.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use sd_protocol::DeviceType;
use tokio::time::{Duration, Instant};

use crate::context::GameContext;
use crate::switching::{ManualMode, Resolution, SwitchRules};

include!(concat!(env!("OUT_DIR"), "/profiles.rs"));

/// How long an install switch waits for its deck's keys before the next deck goes anyway.
pub const INSTALL_SETTLE: Duration = Duration::from_secs(15);

pub const PROFILES_DIR: &str = "profiles";

/// Names an explicit OpenDeck CLI executable; its presence also enables CLI profile switching.
pub const OPENDECK_CLI_ENV: &str = "SC_OPENDECK_CLI";

#[must_use]
pub fn manifest_name(profile: &str) -> String {
    format!("{PROFILES_DIR}/{profile}")
}

fn opendeck_cli_override() -> Option<String> {
    std::env::var(OPENDECK_CLI_ENV)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// Whether to switch profiles through OpenDeck's CLI instead of Elgato's websocket event.
#[must_use]
pub fn uses_opendeck_cli(platform: &str) -> bool {
    platform.eq_ignore_ascii_case("linux") || opendeck_cli_override().is_some()
}

/// The OpenDeck CLI executable; `SC_OPENDECK_CLI` may name a path or boolean marker.
#[must_use]
pub fn opendeck_cli() -> String {
    match opendeck_cli_override() {
        Some(value)
            if !matches!(
                value.to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            ) =>
        {
            value
        }
        _ => "opendeck".to_owned(),
    }
}

/// OpenDeck names a profile page `ProfileFolder/PageName`, e.g. `SC OpenDeck Plus/Flight`.
#[must_use]
pub fn opendeck_profile_id(profile: &str, page: u8) -> Option<String> {
    let deck = DECK_PROFILES.iter().find(|deck| deck.name == profile)?;
    let page_name = deck.pages.get(usize::from(page))?;
    Some(format!("{profile}/{page_name}"))
}

/// The JSON message `opendeck --process-message` expects for a profile switch.
#[must_use]
pub fn opendeck_switch_message(device: &str, profile: &str) -> String {
    serde_json::json!({
        "event": "switchProfile",
        "device": device,
        "profile": profile,
    })
    .to_string()
}

/// Every plugin placement in a generated profile carries its page here, zero-based.
pub const SD_PAGE: &str = "sd_page";

/// Every plugin placement in a generated profile carries its profile's name here.
pub const SD_PROFILE: &str = "sd_profile";

/// The generated profile and page a placement sits on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedPage {
    pub profile: String,
    /// Zero-based.
    pub page: u8,
}

#[must_use]
pub fn placed_page(settings: &serde_json::Value) -> Option<PlacedPage> {
    let page = settings
        .get(SD_PAGE)?
        .as_u64()
        .and_then(|page| u8::try_from(page).ok())?;
    let profile = settings.get(SD_PROFILE)?.as_str()?.to_owned();
    Some(PlacedPage { profile, page })
}

/// The profile, and zero-based page in it, that a deck of `device_type` shows for `page`.
#[must_use]
pub fn page_target(device_type: DeviceType, page: &str) -> Option<(&'static str, u8)> {
    let profile = profile_of(DECK_PROFILES, device_type)?;
    index_of(profile, page).map(|index| (profile.name, index))
}

fn profile_of(
    profiles: &'static [DeckProfile],
    device_type: DeviceType,
) -> Option<&'static DeckProfile> {
    profiles
        .iter()
        .find(|profile| profile.device_type == device_type.0)
}

/// Page names match without regard to case or surrounding space.
fn index_of(profile: &DeckProfile, page: &str) -> Option<u8> {
    let wanted = page.trim();
    profile
        .pages
        .iter()
        .position(|name| name.trim().eq_ignore_ascii_case(wanted))
        .and_then(|index| u8::try_from(index).ok())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub device: String,
    pub profile: &'static str,
    /// Zero-based page in the deck's profile.
    pub page: u8,
}

type Target = (&'static str, u8);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decision {
    pub switches: Vec<Switch>,
    pub warnings: Vec<String>,
    /// Pages a deck's profile lacks; the status key shows them as well as the log.
    pub missing_pages: Vec<String>,
}

impl Decision {
    fn is_empty(&self) -> bool {
        self.switches.is_empty() && self.warnings.is_empty() && self.missing_pages.is_empty()
    }
}

#[derive(Debug)]
struct Deck {
    device_type: DeviceType,
    shown: Option<Target>,
    /// The rules' last answer; `Some(None)` means stay where it is.
    resolved: Option<Option<Target>>,
    /// When the player last opened a page the rules did not pick.
    manual: Option<Instant>,
    /// Goes to its resolved page on the next pass that may move it.
    force: bool,
    /// Whether the missing profile has been warned about.
    warned: bool,
    /// Live placements from the deck's profile; zero means the deck shows another profile.
    placements: usize,
}

#[derive(Debug)]
pub struct ProfileSupervisor {
    enabled: bool,
    decks: BTreeMap<String, Deck>,
    rules: SwitchRules,
    manual: ManualMode,
    manual_return: Duration,
    /// Device ids that never auto-switch, connected or not.
    decks_off: BTreeSet<String>,
    profiles: &'static [DeckProfile],
    /// The last unfrozen context, so a deck attached later starts from it.
    seen: Option<GameContext>,
    /// Pages each deck's profile lacks that have been warned about.
    warned_pages: BTreeMap<String, BTreeSet<String>>,
    /// Device ids whose profile the app is known to hold.
    installed: BTreeSet<String>,
    installed_changed: bool,
    on_launch: bool,
}

impl Default for ProfileSupervisor {
    fn default() -> Self {
        Self {
            enabled: false,
            decks: BTreeMap::new(),
            rules: SwitchRules::default(),
            manual: ManualMode::default(),
            manual_return: crate::switching::DEFAULT_MANUAL_RETURN,
            decks_off: BTreeSet::new(),
            profiles: DECK_PROFILES,
            seen: None,
            warned_pages: BTreeMap::new(),
            installed: BTreeSet::new(),
            installed_changed: false,
            on_launch: true,
        }
    }
}

/// One deck's answer to a resolution, and the pages its profile lacks; a seat page with a fallback there is not missing.
fn resolve_on<'a>(
    profile: &DeckProfile,
    resolution: Resolution<'a>,
) -> (Option<Option<Target>>, [Option<&'a str>; 3]) {
    let Resolution::Pages {
        sub_mode,
        seat,
        seat_fallback,
    } = resolution
    else {
        return (None, [None; 3]);
    };
    let mut missing = [None; 3];
    let mut target = None;
    for (page, slot) in [sub_mode, seat, seat_fallback]
        .into_iter()
        .zip(&mut missing)
    {
        let Some(page) = page else {
            continue;
        };
        match index_of(profile, page) {
            Some(index) => {
                target = Some((profile.name, index));
                break;
            }
            None => *slot = Some(page),
        }
    }
    if target.is_some() {
        missing[1..].fill(None);
    }
    (Some(target), missing)
}

impl ProfileSupervisor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Applies `auto_profile_switch`; returns whether it changed. Turning it on moves every deck and ends every hold.
    pub fn set_enabled(&mut self, enabled: bool) -> bool {
        if self.enabled == enabled {
            return false;
        }
        self.enabled = enabled;
        if enabled {
            for deck in self.decks.values_mut() {
                deck.force = true;
                deck.manual = None;
            }
        }
        true
    }

    /// How a page the player opens is treated; a change restarts every return timer, so it moves no deck.
    pub fn set_manual(&mut self, mode: ManualMode, return_after: Duration, now: Instant) {
        if (self.manual, self.manual_return) == (mode, return_after) {
            return;
        }
        self.manual = mode;
        self.manual_return = return_after;
        for deck in self.decks.values_mut() {
            if deck.manual.is_some() {
                deck.manual = Some(now);
            }
        }
    }

    /// Applies the decks that never auto-switch; returns whether that changed. A deck ticked back on moves on the next pass that may move it.
    pub fn set_decks_off(&mut self, off: BTreeSet<String>) -> bool {
        if self.decks_off == off {
            return false;
        }
        for (device, deck) in &mut self.decks {
            if self.decks_off.contains(device) && !off.contains(device) {
                deck.force = true;
                deck.manual = None;
            }
        }
        self.decks_off = off;
        true
    }

    /// Applies the page rows; returns whether they changed. A page renamed away may warn again later.
    pub fn set_rules(&mut self, rules: SwitchRules) -> bool {
        if self.rules == rules {
            return false;
        }
        let named: BTreeSet<&str> = rules.named_pages().into_iter().collect();
        for pages in self.warned_pages.values_mut() {
            pages.retain(|page| named.contains(page.as_str()));
        }
        self.rules = rules;
        true
    }

    /// Records an attached deck without switching it; returns whether it is new.
    pub fn attach(&mut self, device: &str, device_type: DeviceType) -> bool {
        if self.decks.contains_key(device) {
            return false;
        }
        let resolved = match (self.seen, profile_of(self.profiles, device_type)) {
            (Some(context), Some(profile)) => resolve_on(profile, self.rules.resolve(&context)).0,
            _ => None,
        };
        self.decks.insert(
            device.to_owned(),
            Deck {
                device_type,
                shown: None,
                resolved,
                manual: None,
                force: false,
                warned: false,
                placements: 0,
            },
        );
        true
    }

    /// Forgets a deck without switching; returns whether it was known.
    pub fn detach(&mut self, device: &str) -> bool {
        self.decks.remove(device).is_some()
    }

    pub fn attached(&self) -> usize {
        self.decks.len()
    }

    pub fn switchable(&self) -> usize {
        self.decks
            .values()
            .filter(|deck| self.can_switch(deck.device_type))
            .count()
    }

    pub fn can_switch(&self, device_type: DeviceType) -> bool {
        profile_of(self.profiles, device_type).is_some()
    }

    pub fn set_installed(&mut self, ids: BTreeSet<String>) {
        self.installed = ids;
    }

    pub fn installed(&self) -> &BTreeSet<String> {
        &self.installed
    }

    /// Whether a deck joined [`Self::installed`] since the last call.
    pub fn take_installed_change(&mut self) -> bool {
        std::mem::take(&mut self.installed_changed)
    }

    /// Applies `profile_on_launch`.
    pub fn set_on_launch(&mut self, on: bool) {
        self.on_launch = on;
    }

    fn record_installed(&mut self, device: &str) -> bool {
        let added = self.installed.insert(device.to_owned());
        self.installed_changed |= added;
        added
    }

    /// Every deck with a profile, to its resolved page or else its on-foot page.
    pub fn install_switches(&mut self) -> Vec<Switch> {
        let mut switches = Vec::new();
        for (device, deck) in &mut self.decks {
            let Some(profile) = profile_of(self.profiles, deck.device_type) else {
                continue;
            };
            let target = entry_page(&self.rules, profile, deck);
            mark_switched(deck, target);
            switches.push(Switch {
                device: device.clone(),
                profile: target.0,
                page: target.1,
            });
        }
        switches
    }

    /// Moves each enabled, installed deck that shows another profile onto its StarDeck profile.
    pub fn launch_switches(&mut self) -> LaunchPlan {
        let mut plan = LaunchPlan::default();
        if !(self.enabled && self.on_launch) {
            return plan;
        }
        for (device, deck) in &mut self.decks {
            let Some(profile) = profile_of(self.profiles, deck.device_type) else {
                continue;
            };
            if self.decks_off.contains(device) {
                continue;
            }
            if !self.installed.contains(device) {
                plan.not_installed.push(device.clone());
                continue;
            }
            if deck.placements > 0 {
                continue;
            }
            let target = on_foot_page(&self.rules, profile);
            mark_switched(deck, target);
            deck.resolved = None;
            plan.switches.push(Switch {
                device: device.clone(),
                profile: target.0,
                page: target.1,
            });
        }
        plan
    }

    /// One pass over the published context; `Some` when a deck moves or a warning is due.
    pub fn observe(&mut self, context: &GameContext, now: Instant) -> Option<Decision> {
        if context.flags.freezes() {
            return None;
        }
        self.seen = Some(*context);
        let resolution = self.rules.resolve(context);
        let mut decision = Decision::default();

        for (device, deck) in &mut self.decks {
            let switching = self.enabled && !self.decks_off.contains(device);
            let Some(profile) = profile_of(self.profiles, deck.device_type) else {
                if switching && !deck.warned {
                    deck.warned = true;
                    decision.warnings.push(format!(
                        "this build ships no profiles for {}, so deck {device} is left on the \
                         profile it is showing",
                        deck.device_type
                    ));
                }
                continue;
            };

            let (resolved, missing) = resolve_on(profile, resolution);
            if switching {
                for page in missing.into_iter().flatten() {
                    let warned = self
                        .warned_pages
                        .get(device)
                        .is_some_and(|pages| pages.contains(page));
                    if !warned {
                        self.warned_pages
                            .entry(device.clone())
                            .or_default()
                            .insert(page.to_owned());
                        decision.missing_pages.push(format!(
                            "the `{}` profile has no page called `{page}` (its pages: {}), so \
                             deck {device} does not go to it",
                            profile.name,
                            profile.pages.join(", ")
                        ));
                    }
                }
            }

            let Some(resolved) = resolved else {
                continue;
            };
            let changed = deck.resolved != Some(resolved);
            deck.resolved = Some(resolved);
            let returning = self.manual == ManualMode::Return
                && deck.manual.is_some_and(|since| {
                    now.saturating_duration_since(since) >= self.manual_return
                });
            let held = self.manual == ManualMode::Hold && deck.manual.is_some();
            if !(switching && (deck.force || returning || (changed && !held))) {
                continue;
            }
            deck.force = false;
            deck.manual = None;
            if let Some(target) = resolved {
                if deck.shown != Some(target) {
                    deck.shown = Some(target);
                    decision.switches.push(Switch {
                        device: device.clone(),
                        profile: target.0,
                        page: target.1,
                    });
                }
            }
        }

        (!decision.is_empty()).then_some(decision)
    }
}

fn entry_page(rules: &SwitchRules, profile: &DeckProfile, deck: &Deck) -> Target {
    match deck.resolved {
        Some(Some((name, page))) if name == profile.name => (name, page),
        _ => on_foot_page(rules, profile),
    }
}

fn on_foot_page(rules: &SwitchRules, profile: &DeckProfile) -> Target {
    let page = rules
        .on_foot
        .name()
        .and_then(|name| index_of(profile, name))
        .unwrap_or(0);
    (profile.name, page)
}

fn mark_switched(deck: &mut Deck, target: Target) {
    deck.shown = Some(target);
    deck.manual = None;
}

/// The decks a game launch moves, and the decks skipped because their profile may be missing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchPlan {
    pub switches: Vec<Switch>,
    pub not_installed: Vec<String>,
}

/// What a placement's appearance told the supervisor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PageNote {
    pub page_changed: bool,
    pub newly_installed: bool,
}

/// Where a Profile Navigation key sends its deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavTarget {
    /// Zero-based.
    Page(u8),
    Home,
    Previous,
    Next,
}

/// The page a deck shows within its StarDeck profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageView {
    pub profile: &'static str,
    /// Zero-based.
    pub current: u8,
    pub names: &'static [&'static str],
}

impl ProfileSupervisor {
    /// What each attached deck shows; a deck not yet switched is taken to be on its first page.
    #[must_use]
    pub fn page_views(&self) -> BTreeMap<String, PageView> {
        self.decks
            .iter()
            .filter_map(|(device, deck)| {
                let profile = profile_of(self.profiles, deck.device_type)?;
                let current = match deck.shown {
                    Some((name, page)) if name == profile.name => page,
                    _ => 0,
                };
                Some((
                    device.clone(),
                    PageView {
                        profile: profile.name,
                        current,
                        names: profile.pages,
                    },
                ))
            })
            .collect()
    }

    /// Counts a placement from the deck's profile and takes its page as the deck's.
    pub fn note_page(&mut self, device: &str, placed: &PlacedPage, now: Instant) -> PageNote {
        let profiles = self.profiles;
        let Some(deck) = self.decks.get_mut(device) else {
            return PageNote::default();
        };
        let Some(profile) = profile_of(profiles, deck.device_type) else {
            return PageNote::default();
        };
        if placed.profile != profile.name {
            return PageNote::default();
        }
        deck.placements += 1;
        let page_changed = note_shown(deck, profile, placed.page, now);
        PageNote {
            page_changed,
            newly_installed: self.record_installed(device),
        }
    }

    /// Uncounts a placement from the deck's profile.
    pub fn note_gone(&mut self, device: &str, placed: &PlacedPage) {
        let Some(deck) = self.decks.get_mut(device) else {
            return;
        };
        if profile_of(self.profiles, deck.device_type)
            .is_some_and(|profile| placed.profile == profile.name)
        {
            deck.placements = deck.placements.saturating_sub(1);
        }
    }

    /// Moves `device` within its StarDeck profile, even to the page it shows; `None` when it has none.
    pub fn navigate(&mut self, device: &str, to: NavTarget, now: Instant) -> Option<Switch> {
        let view = *self.page_views().get(device)?;
        let count = u8::try_from(view.names.len())
            .ok()
            .filter(|count| *count > 0)?;
        let page = match to {
            NavTarget::Page(page) => page.min(count - 1),
            NavTarget::Home => 0,
            NavTarget::Previous => (view.current + count - 1) % count,
            NavTarget::Next => (view.current + 1) % count,
        };
        let deck = self.decks.get_mut(device)?;
        // TODO(verify): switchToProfile to the current page leaves an open folder.
        let shown = (view.profile, page);
        deck.shown = Some(shown);
        note_manual(deck, shown, now);
        Some(Switch {
            device: device.to_owned(),
            profile: view.profile,
            page,
        })
    }
}

fn note_shown(deck: &mut Deck, profile: &DeckProfile, page: u8, now: Instant) -> bool {
    if usize::from(page) >= profile.pages.len() {
        return false;
    }
    let shown = (profile.name, page);
    let previous = deck.shown.replace(shown);
    if previous == Some(shown) {
        return false;
    }
    if previous.is_some() {
        note_manual(deck, shown, now);
    }
    true
}

/// A page the rules did not pick starts a manual hold; the resolved page ends one.
fn note_manual(deck: &mut Deck, shown: Target, now: Instant) {
    deck.manual = (deck.resolved != Some(Some(shown))).then_some(now);
}

/// Install switches, sent one deck at a time: the app refuses an import while another runs.
#[derive(Debug, Default)]
pub struct InstallQueue {
    pending: VecDeque<Switch>,
    waiting: Option<(String, Instant)>,
}

impl InstallQueue {
    /// Replaces any queue in progress; returns the first switch to send.
    pub fn start(&mut self, switches: Vec<Switch>, now: Instant) -> Option<Switch> {
        self.pending = switches.into();
        self.waiting = None;
        self.next(now)
    }

    /// A key appeared on `device`; returns the next switch once the awaited deck has landed.
    pub fn appeared(&mut self, device: &str, now: Instant) -> Option<Switch> {
        match &self.waiting {
            Some((awaited, _)) if awaited == device => self.next(now),
            _ => None,
        }
    }

    /// Returns the next switch once the awaited deck has had [`INSTALL_SETTLE`] to land.
    pub fn tick(&mut self, now: Instant) -> Option<Switch> {
        match &self.waiting {
            Some((_, since)) if now.duration_since(*since) >= INSTALL_SETTLE => self.next(now),
            _ => None,
        }
    }

    fn next(&mut self, now: Instant) -> Option<Switch> {
        let switch = self.pending.pop_front();
        self.waiting = switch.as_ref().map(|switch| (switch.device.clone(), now));
        switch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{Flags, OperatorMode, Regime, Role, Seat};
    use crate::switching::{ManualMode, PageChoice};

    const DECK_A: &str = "DEVICE0000000000000000000000000";
    const DECK_B: &str = "DEVICE1111111111111111111111111";

    const UNKNOWN: DeviceType = DeviceType(200);
    const FULL: DeviceType = DeviceType(12);
    const SMALL: DeviceType = DeviceType(7);
    const MID: DeviceType = DeviceType(0);

    static TEST_PROFILES: &[DeckProfile] = &[
        DeckProfile {
            id: "full",
            name: "StarDeck Full",
            device_type: 12,
            pages: &[
                "Flight",
                "Ship",
                "Ship Weapons",
                "Ship IFCS",
                "On Foot",
                "Social",
                "Mining",
                "Salvage",
                "Scanning",
            ],
            labels: &[
                "PILOT", "SHIP", "WPN", "IFCS", "SELF", "SOCIAL", "MINE", "SALV", "SCAN",
            ],
        },
        DeckProfile {
            id: "small",
            name: "StarDeck Small",
            device_type: 7,
            pages: &["Flight", "On Foot", "Mining"],
            labels: &["PILOT", "SELF", "MINE"],
        },
        DeckProfile {
            id: "mid",
            name: "StarDeck Mid",
            device_type: 0,
            pages: &["Flight", "Ship", "On Foot"],
            labels: &["PILOT", "SHIP", "SELF"],
        },
    ];

    const FLIGHT: Target = ("StarDeck Full", 0);
    const SHIP: Target = ("StarDeck Full", 1);
    const ON_FOOT: Target = ("StarDeck Full", 4);
    const MINING: Target = ("StarDeck Full", 6);
    const SALVAGE: Target = ("StarDeck Full", 7);
    const SCANNING: Target = ("StarDeck Full", 8);

    fn supervisor_with(decks: &[(&str, DeviceType)]) -> ProfileSupervisor {
        let mut supervisor = ProfileSupervisor {
            profiles: TEST_PROFILES,
            ..ProfileSupervisor::default()
        };
        supervisor.set_enabled(true);
        for (device, device_type) in decks {
            supervisor.attach(device, *device_type);
        }
        supervisor
    }

    fn armed() -> ProfileSupervisor {
        supervisor_with(&[(DECK_A, FULL)])
    }

    fn context(regime: Regime, seat: Option<Seat>) -> GameContext {
        GameContext {
            regime,
            seat,
            flags: Flags::default(),
        }
    }

    fn pilot(mode: OperatorMode) -> GameContext {
        context(
            Regime::VehicleAtmo,
            Some(Seat {
                role: Role::Pilot,
                operator: Some(mode),
            }),
        )
    }

    fn crew(mode: OperatorMode) -> GameContext {
        context(
            Regime::VehicleAtmo,
            Some(Seat {
                role: Role::Crew,
                operator: Some(mode),
            }),
        )
    }

    fn gunner() -> GameContext {
        context(
            Regime::VehicleSpace,
            Some(Seat {
                role: Role::Gunner,
                operator: None,
            }),
        )
    }

    fn flying() -> GameContext {
        pilot(OperatorMode::Flight)
    }

    fn in_space() -> GameContext {
        GameContext {
            regime: Regime::VehicleSpace,
            ..flying()
        }
    }

    fn walking() -> GameContext {
        context(Regime::OnFoot, None)
    }

    fn floating() -> GameContext {
        context(Regime::Eva, None)
    }

    fn unknown() -> GameContext {
        context(Regime::Unknown, None)
    }

    fn observe_all(supervisor: &mut ProfileSupervisor, contexts: &[GameContext]) -> Vec<Decision> {
        let now = Instant::now();
        contexts
            .iter()
            .filter_map(|context| supervisor.observe(context, now))
            .collect()
    }

    fn targets(decisions: &[Decision]) -> Vec<Target> {
        decisions
            .iter()
            .flat_map(|decision| &decision.switches)
            .map(|switch| (switch.profile, switch.page))
            .collect()
    }

    fn devices(decisions: &[Decision]) -> Vec<&str> {
        decisions
            .iter()
            .flat_map(|decision| &decision.switches)
            .map(|switch| switch.device.as_str())
            .collect()
    }

    fn walk(supervisor: &mut ProfileSupervisor, contexts: &[GameContext]) -> Vec<Target> {
        targets(&observe_all(supervisor, contexts))
    }

    fn turn(supervisor: &mut ProfileSupervisor, device: &str, to: NavTarget) -> Option<Switch> {
        supervisor.navigate(device, to, Instant::now())
    }

    fn report(supervisor: &mut ProfileSupervisor, device: &str, placed: &PlacedPage) -> bool {
        supervisor
            .note_page(device, placed, Instant::now())
            .page_changed
    }

    fn on_full(page: u8) -> PlacedPage {
        PlacedPage {
            profile: "StarDeck Full".to_owned(),
            page,
        }
    }

    fn switch_for(device: &str) -> Switch {
        Switch {
            device: device.to_owned(),
            profile: "StarDeck Galleon",
            page: 0,
        }
    }

    #[test]
    fn install_queue_sends_the_next_deck_only_after_the_last_one_shows_keys() {
        let now = Instant::now();
        let mut queue = InstallQueue::default();
        assert_eq!(
            queue.start(vec![switch_for(DECK_A), switch_for(DECK_B)], now),
            Some(switch_for(DECK_A))
        );
        assert_eq!(queue.appeared(DECK_B, now), None);
        assert_eq!(queue.tick(now + INSTALL_SETTLE / 2), None);
        assert_eq!(queue.appeared(DECK_A, now), Some(switch_for(DECK_B)));
        assert_eq!(queue.appeared(DECK_B, now), None);
        assert_eq!(queue.tick(now + INSTALL_SETTLE * 2), None);
    }

    #[test]
    fn install_queue_moves_on_when_a_deck_never_shows_keys() {
        let now = Instant::now();
        let mut queue = InstallQueue::default();
        let _ = queue.start(vec![switch_for(DECK_A), switch_for(DECK_B)], now);
        assert_eq!(queue.tick(now + INSTALL_SETTLE), Some(switch_for(DECK_B)));
    }

    #[test]
    fn the_first_context_moves_the_deck_to_its_page() {
        assert_eq!(walk(&mut armed(), &[walking()]), vec![ON_FOOT]);
        assert_eq!(walk(&mut armed(), &[flying()]), vec![FLIGHT]);
    }

    #[test]
    fn moving_between_atmosphere_and_space_moves_no_deck() {
        assert_eq!(
            walk(&mut armed(), &[flying(), in_space(), flying(), in_space()]),
            vec![FLIGHT]
        );
    }

    #[test]
    fn an_airlock_and_a_brief_unknown_move_no_deck() {
        assert_eq!(
            walk(
                &mut armed(),
                &[walking(), floating(), unknown(), walking(), floating()]
            ),
            vec![ON_FOOT]
        );
    }

    #[test]
    fn a_sub_mode_replaces_the_seat_page_and_leaving_it_returns() {
        use OperatorMode as Mode;
        let contexts = [
            flying(),
            pilot(Mode::Mining),
            pilot(Mode::Flight),
            pilot(Mode::Salvage),
            pilot(Mode::Scanning),
            pilot(Mode::Combat),
        ];
        assert_eq!(
            walk(&mut armed(), &contexts),
            vec![FLIGHT, MINING, FLIGHT, SALVAGE, SCANNING, FLIGHT]
        );
    }

    #[test]
    fn operator_changes_between_other_modes_never_switch() {
        use OperatorMode as Mode;
        let contexts: Vec<GameContext> = [
            Mode::Inactive,
            Mode::Flight,
            Mode::Combat,
            Mode::Turret,
            Mode::Missile,
            Mode::QuantumNavigation,
            Mode::Refuel,
        ]
        .into_iter()
        .map(pilot)
        .collect();
        assert_eq!(walk(&mut armed(), &contexts), vec![FLIGHT]);
    }

    #[test]
    fn a_crew_seat_takes_sub_modes_only_while_the_option_is_on() {
        use OperatorMode as Mode;
        let contexts = [crew(Mode::Turret), crew(Mode::Mining), crew(Mode::Turret)];
        assert_eq!(walk(&mut armed(), &contexts), vec![SHIP, MINING, SHIP]);

        let mut supervisor = armed();
        supervisor.set_rules(SwitchRules {
            submodes_from_crew: false,
            ..SwitchRules::default()
        });
        assert_eq!(walk(&mut supervisor, &contexts), vec![SHIP]);
    }

    #[test]
    fn dont_switch_leaves_the_deck_on_a_seat_row_and_keeps_the_seat_page_on_a_sub_mode_row() {
        let mut supervisor = armed();
        supervisor.set_rules(SwitchRules {
            on_foot: PageChoice::DontSwitch,
            mining: PageChoice::DontSwitch,
            ..SwitchRules::default()
        });
        assert_eq!(
            walk(
                &mut supervisor,
                &[flying(), walking(), pilot(OperatorMode::Mining)]
            ),
            vec![FLIGHT]
        );
    }

    #[test]
    fn a_missing_sub_mode_page_keeps_the_seat_page_and_warns_once() {
        let mut supervisor = supervisor_with(&[(DECK_A, SMALL)]);
        let decisions = observe_all(
            &mut supervisor,
            &[
                flying(),
                pilot(OperatorMode::Salvage),
                flying(),
                pilot(OperatorMode::Salvage),
            ],
        );
        assert_eq!(targets(&decisions), vec![("StarDeck Small", 0)]);
        let missing: Vec<&String> = decisions
            .iter()
            .flat_map(|decision| &decision.missing_pages)
            .collect();
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert!(
            missing[0].contains("no page called `Salvage`"),
            "{}",
            missing[0]
        );
    }

    #[test]
    fn a_missing_seat_page_stays_put_and_warns_again_only_after_its_setting_changes() {
        let cockpit = || SwitchRules {
            pilot: PageChoice::Page("Cockpit".to_owned()),
            ..SwitchRules::default()
        };
        let warnings = |decisions: &[Decision]| -> usize {
            decisions
                .iter()
                .map(|decision| decision.missing_pages.len())
                .sum()
        };

        let mut supervisor = supervisor_with(&[(DECK_A, SMALL)]);
        supervisor.set_rules(cockpit());
        let decisions = observe_all(&mut supervisor, &[walking(), flying(), walking(), flying()]);
        assert_eq!(targets(&decisions), vec![("StarDeck Small", 1)]);
        assert_eq!(warnings(&decisions), 1);

        supervisor.set_rules(SwitchRules::default());
        supervisor.set_rules(cockpit());
        assert_eq!(warnings(&observe_all(&mut supervisor, &[flying()])), 1);
    }

    fn missing(decisions: &[Decision]) -> Vec<&str> {
        decisions
            .iter()
            .flat_map(|decision| &decision.missing_pages)
            .map(String::as_str)
            .collect()
    }

    #[test]
    fn gunner_on_a_deck_without_ship_weapons_takes_the_crew_page() {
        let mut supervisor = supervisor_with(&[(DECK_A, MID), (DECK_B, FULL)]);
        let decisions = observe_all(&mut supervisor, &[walking(), gunner()]);
        assert_eq!(
            targets(&decisions),
            vec![
                ("StarDeck Mid", 2),
                ON_FOOT,
                ("StarDeck Mid", 1),
                ("StarDeck Full", 2)
            ]
        );
        assert!(missing(&decisions).is_empty(), "{:?}", missing(&decisions));
    }

    #[test]
    fn gunner_on_a_deck_without_either_page_stays_put() {
        let mut supervisor = supervisor_with(&[(DECK_A, SMALL)]);
        let decisions = observe_all(&mut supervisor, &[walking(), gunner(), walking(), gunner()]);
        assert_eq!(targets(&decisions), vec![("StarDeck Small", 1)]);
        let warned = missing(&decisions);
        assert_eq!(warned.len(), 2, "{warned:?}");
        assert!(
            warned[0].contains("no page called `Ship Weapons`"),
            "{}",
            warned[0]
        );
        assert!(warned[1].contains("no page called `Ship`"), "{}", warned[1]);
    }

    #[test]
    fn a_freezing_flag_moves_no_deck_and_paused_or_stale_do_not_freeze() {
        let none = Flags::default();
        for flags in [
            Flags { dead: true, ..none },
            Flags {
                loading: true,
                ..none
            },
            Flags { menu: true, ..none },
            Flags {
                offline: true,
                ..none
            },
        ] {
            let mut supervisor = armed();
            assert_eq!(
                walk(
                    &mut supervisor,
                    &[walking(), GameContext { flags, ..flying() }]
                ),
                vec![ON_FOOT],
                "{flags:?}"
            );
            assert_eq!(
                walk(&mut supervisor, &[flying()]),
                vec![FLIGHT],
                "{flags:?} lifted"
            );
        }
        for flags in [
            Flags {
                paused: true,
                ..none
            },
            Flags {
                stale: true,
                ..none
            },
        ] {
            assert_eq!(
                walk(
                    &mut armed(),
                    &[walking(), GameContext { flags, ..flying() }]
                ),
                vec![ON_FOOT, FLIGHT],
                "{flags:?}"
            );
        }
    }

    #[test]
    fn a_page_row_change_moves_only_decks_whose_resolved_page_changed() {
        let mut supervisor = supervisor_with(&[(DECK_A, FULL), (DECK_B, SMALL)]);
        let _ = walk(&mut supervisor, &[walking()]);

        assert!(supervisor.set_rules(SwitchRules {
            mining: PageChoice::Page("Salvage".to_owned()),
            ..SwitchRules::default()
        }));
        assert!(supervisor.observe(&walking(), Instant::now()).is_none());

        assert!(supervisor.set_rules(SwitchRules {
            on_foot: PageChoice::Page("Social".to_owned()),
            ..SwitchRules::default()
        }));
        let decision = supervisor
            .observe(&walking(), Instant::now())
            .expect("deck A moves");
        assert_eq!(devices(std::slice::from_ref(&decision)), vec![DECK_A]);
        assert_eq!(decision.missing_pages.len(), 1, "deck B has no Social page");
    }

    #[test]
    fn auto_switch_off_moves_nothing_and_back_on_moves_every_deck() {
        let mut supervisor = armed();
        let _ = walk(&mut supervisor, &[flying()]);
        assert!(turn(&mut supervisor, DECK_A, NavTarget::Page(1)).is_some());

        assert!(supervisor.set_enabled(false));
        assert!(walk(&mut supervisor, &[walking(), in_space()]).is_empty());

        assert!(supervisor.set_enabled(true));
        assert!(!supervisor.set_enabled(true), "the change is edge-reported");
        assert_eq!(walk(&mut supervisor, &[in_space()]), vec![FLIGHT]);
    }

    #[test]
    fn auto_switch_turned_on_during_a_freeze_or_no_opinion_moves_on_the_first_resolved_pass() {
        let frozen = |context: GameContext| GameContext {
            flags: Flags {
                loading: true,
                ..Flags::default()
            },
            ..context
        };
        let mut supervisor = armed();
        let _ = walk(&mut supervisor, &[flying()]);
        assert!(supervisor.set_enabled(false));
        assert!(walk(&mut supervisor, &[walking()]).is_empty());
        assert!(supervisor.set_enabled(true));
        assert!(walk(&mut supervisor, &[frozen(walking()), unknown()]).is_empty());
        assert_eq!(walk(&mut supervisor, &[walking()]), vec![ON_FOOT]);
        assert!(walk(&mut supervisor, &[walking()]).is_empty(), "once");
    }

    #[test]
    fn a_rules_change_during_a_freeze_applies_after_it_ends() {
        let frozen = GameContext {
            flags: Flags {
                dead: true,
                ..Flags::default()
            },
            ..walking()
        };
        let mut supervisor = armed();
        let _ = walk(&mut supervisor, &[walking(), frozen]);
        assert!(supervisor.set_rules(SwitchRules {
            on_foot: PageChoice::Page("Social".to_owned()),
            ..SwitchRules::default()
        }));
        assert!(walk(&mut supervisor, &[frozen]).is_empty());
        assert_eq!(
            walk(&mut supervisor, &[walking()]),
            vec![("StarDeck Full", 5)]
        );
    }

    #[test]
    fn no_page_is_reported_missing_while_auto_switch_is_off() {
        let mut supervisor = supervisor_with(&[(DECK_A, SMALL), (DECK_B, UNKNOWN)]);
        supervisor.set_rules(SwitchRules {
            pilot: PageChoice::Page("Ship".to_owned()),
            ..SwitchRules::default()
        });
        supervisor.set_enabled(false);
        assert!(observe_all(&mut supervisor, &[flying(), walking(), flying()]).is_empty());

        supervisor.set_enabled(true);
        let decisions = observe_all(&mut supervisor, &[flying()]);
        let missing: usize = decisions.iter().map(|d| d.missing_pages.len()).sum();
        let warnings: usize = decisions.iter().map(|d| d.warnings.len()).sum();
        assert_eq!((missing, warnings), (1, 1), "{decisions:?}");
    }

    #[test]
    fn a_page_opened_by_hand_stays_until_the_resolved_page_changes() {
        let mut supervisor = armed();
        let _ = walk(&mut supervisor, &[flying()]);
        assert!(turn(&mut supervisor, DECK_A, NavTarget::Page(1)).is_some());
        assert!(walk(&mut supervisor, &[in_space(), flying()]).is_empty());
        assert_eq!(walk(&mut supervisor, &[walking()]), vec![ON_FOOT]);
    }

    #[test]
    fn a_deck_attached_mid_session_waits_for_the_next_change() {
        let mut supervisor = armed();
        let _ = walk(&mut supervisor, &[flying()]);
        assert!(supervisor.attach(DECK_B, FULL));
        assert!(walk(&mut supervisor, &[flying()]).is_empty());
        assert_eq!(
            devices(&observe_all(&mut supervisor, &[walking()])),
            vec![DECK_A, DECK_B]
        );
    }

    #[test]
    fn each_deck_switches_to_its_own_profile_independently() {
        let mut supervisor = supervisor_with(&[(DECK_A, FULL), (DECK_B, SMALL)]);
        assert_eq!(
            walk(&mut supervisor, &[walking()]),
            vec![ON_FOOT, ("StarDeck Small", 1)]
        );
    }

    #[test]
    fn an_unrecognised_deck_is_left_alone_and_warned_about_once() {
        let mut supervisor = supervisor_with(&[(DECK_A, UNKNOWN), (DECK_B, FULL)]);
        let decisions = observe_all(&mut supervisor, &[walking(), flying(), walking(), flying()]);
        let warnings: Vec<&String> = decisions
            .iter()
            .flat_map(|decision| &decision.warnings)
            .collect();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].contains("ships no profiles for"),
            "{}",
            warnings[0]
        );
        assert_eq!(devices(&decisions), vec![DECK_B; 4]);
    }

    #[test]
    fn opting_out_is_the_default_and_switches_nothing() {
        let mut supervisor = ProfileSupervisor {
            profiles: TEST_PROFILES,
            ..ProfileSupervisor::default()
        };
        supervisor.attach(DECK_A, FULL);
        assert!(!supervisor.is_enabled());
        assert!(walk(
            &mut supervisor,
            &[walking(), flying(), crew(OperatorMode::Turret)]
        )
        .is_empty());
    }

    #[test]
    fn install_works_with_auto_switching_off() {
        let mut supervisor = armed();
        supervisor.set_enabled(false);
        assert_eq!(supervisor.install_switches().len(), 1);
    }

    #[test]
    fn install_sends_each_deck_with_a_profile_to_its_resolved_or_on_foot_page() {
        let mut supervisor = supervisor_with(&[(DECK_A, FULL), (DECK_B, UNKNOWN)]);
        assert_eq!(
            supervisor.install_switches(),
            vec![Switch {
                device: DECK_A.to_owned(),
                profile: "StarDeck Full",
                page: 4,
            }],
            "on foot before any context; the deck with no profile is left"
        );
        let _ = walk(&mut supervisor, &[flying()]);
        assert_eq!(
            supervisor.install_switches()[0].page,
            0,
            "the resolved page"
        );
    }

    #[test]
    fn page_names_match_without_regard_to_case_or_space() {
        assert_eq!(index_of(&TEST_PROFILES[0], "  on foot "), Some(4));
        assert_eq!(index_of(&TEST_PROFILES[0], "Cockpit"), None);
    }

    #[test]
    fn every_deck_profile_has_its_own_name_device_type_and_pages() {
        let names: BTreeSet<&str> = DECK_PROFILES.iter().map(|p| p.name).collect();
        let types: BTreeSet<u32> = DECK_PROFILES.iter().map(|p| p.device_type).collect();
        assert_eq!(names.len(), DECK_PROFILES.len());
        assert_eq!(types.len(), DECK_PROFILES.len());
        assert!(DECK_PROFILES
            .iter()
            .all(|profile| !profile.pages.is_empty()));
    }

    #[test]
    fn every_deck_has_an_id_and_one_label_per_page() {
        let ids: BTreeSet<&str> = DECK_PROFILES.iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), DECK_PROFILES.len());
        for profile in DECK_PROFILES {
            assert!(!profile.id.is_empty());
            assert_eq!(profile.labels.len(), profile.pages.len(), "{}", profile.id);
            assert!(profile.labels.iter().all(|label| !label.is_empty()));
        }
    }

    #[test]
    fn the_virtual_deck_is_the_galleon_s_twin_by_id() {
        let find = |id: &str| {
            DECK_PROFILES
                .iter()
                .find(|p| p.id == id)
                .expect("deck exists")
        };
        let (twin, galleon) = (find("virtual"), find("galleon"));
        assert_eq!(twin.pages, galleon.pages);
        assert_eq!(twin.labels, galleon.labels);
    }

    #[test]
    fn the_plus_xl_labels_its_pages() {
        let plus_xl = DECK_PROFILES
            .iter()
            .find(|p| p.id == "plus-xl")
            .expect("deck exists");
        assert_eq!(plus_xl.labels[0], "PILOT");
        let on_foot = plus_xl
            .pages
            .iter()
            .position(|page| *page == "On Foot")
            .expect("page exists");
        assert_eq!(plus_xl.labels[on_foot], "SELF");
    }

    #[test]
    fn only_a_device_type_with_a_profile_resolves() {
        assert!(page_target(DeviceType::STREAM_DECK_PLUS, "Flight").is_some());
        assert!(page_target(DeviceType::STREAM_DECK_PLUS, "On Foot").is_some());
        assert_eq!(page_target(UNKNOWN, "Flight"), None);
    }

    #[test]
    fn a_deck_reported_twice_is_one_deck() {
        let mut supervisor = ProfileSupervisor::default();
        assert!(supervisor.attach(DECK_A, DeviceType::STREAM_DECK_PLUS));
        assert!(!supervisor.attach(DECK_A, DeviceType::STREAM_DECK_PLUS));
        assert_eq!(supervisor.attached(), 1);

        assert!(supervisor.detach(DECK_A));
        assert!(!supervisor.detach(DECK_A));
        assert_eq!(supervisor.attached(), 0);
    }

    #[test]
    fn only_decks_with_profiles_count_as_switchable() {
        let mut supervisor = ProfileSupervisor::default();
        assert_eq!(supervisor.switchable(), 0);
        supervisor.attach(DECK_A, UNKNOWN);
        assert_eq!(supervisor.attached(), 1);
        assert_eq!(supervisor.switchable(), 0);
        supervisor.attach(DECK_B, DeviceType::STREAM_DECK_PLUS);
        assert_eq!(supervisor.switchable(), 1);
    }

    #[test]
    fn a_detached_deck_is_forgotten() {
        let mut supervisor = supervisor_with(&[(DECK_A, FULL), (DECK_B, FULL)]);
        assert_eq!(walk(&mut supervisor, &[flying()]).len(), 2);
        assert!(supervisor.detach(DECK_B));
        assert_eq!(supervisor.attached(), 1);
        assert_eq!(
            devices(&observe_all(&mut supervisor, &[walking()])),
            vec![DECK_A]
        );
    }

    #[test]
    fn page_keys_move_a_deck_round_its_profile() {
        let mut supervisor = ProfileSupervisor::new();
        let profile = DECK_PROFILES
            .iter()
            .find(|profile| profile.pages.len() > 1)
            .expect("a deck profile with pages");
        supervisor.attach("deck", DeviceType(profile.device_type));
        let count = u8::try_from(profile.pages.len()).expect("few pages");

        assert_eq!(
            supervisor.page_views()["deck"].current,
            0,
            "a fresh deck is on its first page"
        );
        let previous = turn(&mut supervisor, "deck", NavTarget::Previous).expect("moves");
        assert_eq!(
            previous.page,
            count - 1,
            "back from the first wraps to the last"
        );
        assert_eq!(supervisor.page_views()["deck"].current, count - 1);
        assert_eq!(
            turn(&mut supervisor, "deck", NavTarget::Next)
                .expect("moves")
                .page,
            0
        );
        assert_eq!(
            turn(&mut supervisor, "deck", NavTarget::Home)
                .expect("home switches even when already there")
                .page,
            0
        );
        assert_eq!(
            turn(&mut supervisor, "deck", NavTarget::Page(200))
                .expect("moves")
                .page,
            count - 1,
            "a tab past the end opens the last page"
        );
        assert!(turn(&mut supervisor, "other", NavTarget::Next).is_none());
    }

    #[test]
    fn a_page_a_placement_reports_becomes_the_deck_s_page() {
        let mut supervisor = armed();
        assert!(report(&mut supervisor, DECK_A, &on_full(1)));
        assert_eq!(supervisor.page_views()[DECK_A].current, 1);
        assert!(
            !report(&mut supervisor, DECK_A, &on_full(1)),
            "the same page is no change"
        );
        assert!(
            !report(&mut supervisor, DECK_A, &on_full(9)),
            "a page the profile lacks"
        );
        assert!(
            !report(&mut supervisor, "other", &on_full(0)),
            "a deck nobody attached"
        );
    }

    #[test]
    fn a_placement_from_another_profile_is_ignored() {
        let mut supervisor = armed();
        let copied = PlacedPage {
            profile: "My Own Profile".to_owned(),
            page: 1,
        };
        assert!(!report(&mut supervisor, DECK_A, &copied));
        assert_eq!(supervisor.page_views()[DECK_A].current, 0);
    }

    #[test]
    fn a_reported_page_that_matches_the_context_is_not_switched_to_again() {
        let mut supervisor = armed();
        assert!(
            report(&mut supervisor, DECK_A, &on_full(0)),
            "page 0 is Flight"
        );
        assert!(walk(&mut supervisor, &[flying()]).is_empty());
    }

    #[test]
    fn a_placement_s_page_is_read_from_sd_profile_and_sd_page() {
        let galleon = |page| PlacedPage {
            profile: "StarDeck Galleon".to_owned(),
            page,
        };
        assert_eq!(
            placed_page(&serde_json::json!({ "sd_profile": "StarDeck Galleon", "sd_page": 3 })),
            Some(galleon(3))
        );
        assert_eq!(
            placed_page(&serde_json::json!({ "sd_profile": "StarDeck Galleon", "sd_page": 900 })),
            None
        );
        assert_eq!(placed_page(&serde_json::json!({ "sd_page": 3 })), None);
        assert_eq!(placed_page(&serde_json::json!({})), None);
    }

    fn after(
        supervisor: &mut ProfileSupervisor,
        context: &GameContext,
        start: Instant,
        seconds: u64,
    ) -> Vec<Target> {
        let decision = supervisor.observe(context, start + Duration::from_secs(seconds));
        targets(&decision.into_iter().collect::<Vec<_>>())
    }

    fn opened_ship(mode: ManualMode) -> (ProfileSupervisor, Instant) {
        let mut supervisor = armed();
        let start = Instant::now();
        supervisor.set_manual(mode, Duration::from_secs(30), start);
        assert_eq!(after(&mut supervisor, &flying(), start, 0), vec![FLIGHT]);
        assert!(supervisor
            .navigate(DECK_A, NavTarget::Page(1), start)
            .is_some());
        (supervisor, start)
    }

    #[test]
    fn return_after_goes_back_once_the_time_is_up() {
        let (mut supervisor, start) = opened_ship(ManualMode::Return);
        assert!(after(&mut supervisor, &flying(), start, 29).is_empty());
        assert_eq!(after(&mut supervisor, &flying(), start, 30), vec![FLIGHT]);
        assert!(after(&mut supervisor, &flying(), start, 31).is_empty());
    }

    #[test]
    fn a_return_due_during_a_freeze_waits_for_the_freeze_to_end() {
        let (mut supervisor, start) = opened_ship(ManualMode::Return);
        let dead = GameContext {
            flags: Flags {
                dead: true,
                ..Flags::default()
            },
            ..flying()
        };
        assert!(after(&mut supervisor, &dead, start, 30).is_empty());
        assert!(after(&mut supervisor, &dead, start, 60).is_empty());
        assert_eq!(after(&mut supervisor, &flying(), start, 61), vec![FLIGHT]);
    }

    #[test]
    fn a_resolved_page_change_moves_at_once_and_cancels_the_return() {
        let (mut supervisor, start) = opened_ship(ManualMode::Return);
        assert_eq!(after(&mut supervisor, &walking(), start, 5), vec![ON_FOOT]);
        assert!(after(&mut supervisor, &walking(), start, 30).is_empty());
    }

    #[test]
    fn hold_keeps_the_page_until_auto_switch_is_turned_back_on() {
        let (mut supervisor, start) = opened_ship(ManualMode::Hold);
        assert!(after(&mut supervisor, &walking(), start, 1).is_empty());
        assert!(after(&mut supervisor, &flying(), start, 2).is_empty());
        assert!(after(&mut supervisor, &pilot(OperatorMode::Mining), start, 3).is_empty());

        supervisor.set_enabled(false);
        supervisor.set_enabled(true);
        assert_eq!(
            after(&mut supervisor, &pilot(OperatorMode::Mining), start, 4),
            vec![MINING]
        );
    }

    #[test]
    fn a_page_the_app_reports_counts_as_opened_by_hand() {
        let mut supervisor = armed();
        let start = Instant::now();
        supervisor.set_manual(ManualMode::Hold, Duration::from_secs(30), start);
        let _ = after(&mut supervisor, &flying(), start, 0);
        assert!(
            supervisor
                .note_page(DECK_A, &on_full(1), start)
                .page_changed
        );
        assert!(after(&mut supervisor, &walking(), start, 1).is_empty());
    }

    #[test]
    fn a_first_page_report_is_not_a_page_opened_by_hand() {
        let mut supervisor = armed();
        let start = Instant::now();
        supervisor.set_manual(ManualMode::Hold, Duration::from_secs(30), start);
        assert!(
            supervisor
                .note_page(DECK_A, &on_full(1), start)
                .page_changed
        );
        assert_eq!(after(&mut supervisor, &walking(), start, 1), vec![ON_FOOT]);
    }

    #[test]
    fn opening_the_resolved_page_by_hand_ends_a_hold() {
        let (mut supervisor, start) = opened_ship(ManualMode::Hold);
        assert!(supervisor
            .navigate(DECK_A, NavTarget::Page(0), start)
            .is_some());
        assert_eq!(after(&mut supervisor, &walking(), start, 1), vec![ON_FOOT]);
    }

    #[test]
    fn pressing_the_current_page_tab_still_switches() {
        let mut supervisor = armed();
        let start = Instant::now();
        supervisor.set_manual(ManualMode::Hold, Duration::from_secs(30), start);
        assert_eq!(after(&mut supervisor, &flying(), start, 0), vec![FLIGHT]);
        assert!(
            supervisor
                .note_page(DECK_A, &on_full(5), start)
                .page_changed
        );

        let switch = supervisor
            .navigate(DECK_A, NavTarget::Page(5), start)
            .expect("a press on the current page's tab still switches");
        assert_eq!((switch.profile, switch.page), ("StarDeck Full", 5));
        assert!(
            !supervisor
                .note_page(DECK_A, &on_full(5), start)
                .page_changed,
            "the page reappearing is no change"
        );
        assert!(
            after(&mut supervisor, &walking(), start, 1).is_empty(),
            "the press keeps the page held"
        );
        assert!(turn(&mut supervisor, DECK_A, NavTarget::Home).is_some());
    }

    #[test]
    fn changing_how_manual_pages_work_moves_no_deck() {
        let (mut supervisor, start) = opened_ship(ManualMode::Stay);
        let at = |seconds| start + Duration::from_secs(seconds);
        supervisor.set_manual(ManualMode::Hold, Duration::from_secs(5), at(10));
        assert!(after(&mut supervisor, &flying(), start, 10).is_empty());
        supervisor.set_manual(ManualMode::Stay, Duration::from_secs(5), at(20));
        assert!(after(&mut supervisor, &flying(), start, 20).is_empty());
        supervisor.set_manual(ManualMode::Return, Duration::from_secs(5), at(40));
        assert!(
            after(&mut supervisor, &flying(), start, 41).is_empty(),
            "the return counts from the change"
        );
        assert_eq!(after(&mut supervisor, &flying(), start, 45), vec![FLIGHT]);
    }

    #[test]
    fn a_page_the_app_reports_in_return_mode_starts_a_return_timer() {
        let mut supervisor = armed();
        let start = Instant::now();
        supervisor.set_manual(ManualMode::Return, Duration::from_secs(30), start);
        let _ = after(&mut supervisor, &flying(), start, 0);
        assert!(
            supervisor
                .note_page(DECK_A, &on_full(1), start)
                .page_changed
        );
        assert!(after(&mut supervisor, &flying(), start, 29).is_empty());
        assert_eq!(after(&mut supervisor, &flying(), start, 30), vec![FLIGHT]);
    }

    #[test]
    fn a_return_due_while_auto_switch_is_off_waits_and_turning_it_on_clears_it() {
        let (mut supervisor, start) = opened_ship(ManualMode::Return);
        supervisor.set_enabled(false);
        assert!(after(&mut supervisor, &flying(), start, 30).is_empty());
        assert!(after(&mut supervisor, &flying(), start, 60).is_empty());
        supervisor.set_enabled(true);
        assert_eq!(after(&mut supervisor, &flying(), start, 61), vec![FLIGHT]);
        assert!(supervisor
            .navigate(DECK_A, NavTarget::Page(0), start + Duration::from_secs(62))
            .is_some());
        assert!(after(&mut supervisor, &flying(), start, 100).is_empty());
    }

    #[test]
    fn install_ends_a_hold() {
        let (mut supervisor, start) = opened_ship(ManualMode::Hold);
        assert_eq!(
            supervisor.install_switches()[0].page,
            0,
            "the resolved page"
        );
        assert_eq!(after(&mut supervisor, &walking(), start, 1), vec![ON_FOOT]);
    }

    fn decks(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn an_opted_out_deck_never_switches_and_the_others_still_do() {
        let mut supervisor = supervisor_with(&[(DECK_A, FULL), (DECK_B, FULL)]);
        assert!(supervisor.set_decks_off(decks(&[DECK_B])));
        assert!(!supervisor.set_decks_off(decks(&[DECK_B])), "edge-reported");
        let decisions = observe_all(
            &mut supervisor,
            &[walking(), flying(), pilot(OperatorMode::Mining)],
        );
        assert_eq!(devices(&decisions), vec![DECK_A; 3]);
    }

    #[test]
    fn an_opted_out_deck_still_answers_install_and_its_page_keys() {
        let mut supervisor = armed();
        supervisor.set_decks_off(decks(&[DECK_A]));
        assert_eq!(supervisor.install_switches().len(), 1);
        assert!(turn(&mut supervisor, DECK_A, NavTarget::Page(1)).is_some());
    }

    #[test]
    fn a_deck_ticked_back_on_moves_at_once_and_one_ticked_off_stays() {
        let mut supervisor = supervisor_with(&[(DECK_A, FULL), (DECK_B, FULL)]);
        supervisor.set_decks_off(decks(&[DECK_B]));
        assert_eq!(
            devices(&observe_all(&mut supervisor, &[flying()])),
            vec![DECK_A]
        );

        supervisor.set_decks_off(decks(&[DECK_A]));
        assert_eq!(
            devices(&observe_all(&mut supervisor, &[flying()])),
            vec![DECK_B]
        );
        assert_eq!(
            devices(&observe_all(&mut supervisor, &[walking()])),
            vec![DECK_B]
        );
    }

    #[test]
    fn a_deck_ticked_back_on_during_a_freeze_moves_on_the_first_resolved_pass() {
        let frozen = GameContext {
            flags: Flags {
                menu: true,
                ..Flags::default()
            },
            ..flying()
        };
        let mut supervisor = supervisor_with(&[(DECK_A, FULL)]);
        supervisor.set_decks_off(decks(&[DECK_A]));
        assert!(observe_all(&mut supervisor, &[flying()]).is_empty());
        supervisor.set_decks_off(BTreeSet::new());
        assert!(observe_all(&mut supervisor, &[frozen, unknown()]).is_empty());
        assert_eq!(walk(&mut supervisor, &[flying()]), vec![FLIGHT]);
    }

    #[test]
    fn a_deck_that_is_not_connected_keeps_its_setting() {
        let mut supervisor = armed();
        supervisor.set_decks_off(decks(&[DECK_B]));
        supervisor.attach(DECK_B, FULL);
        assert_eq!(
            devices(&observe_all(&mut supervisor, &[walking()])),
            vec![DECK_A]
        );
    }

    #[test]
    fn an_opted_out_deck_is_not_warned_about() {
        let mut supervisor = supervisor_with(&[(DECK_A, SMALL), (DECK_B, UNKNOWN)]);
        supervisor.set_decks_off(decks(&[DECK_A, DECK_B]));
        let decisions = observe_all(&mut supervisor, &[pilot(OperatorMode::Salvage)]);
        assert!(decisions.is_empty(), "{decisions:?}");
    }

    fn launched(decks: &[(&str, DeviceType)]) -> ProfileSupervisor {
        let mut supervisor = supervisor_with(decks);
        supervisor.set_installed(decks.iter().map(|(id, _)| (*id).to_owned()).collect());
        supervisor
    }

    fn launch_targets(plan: &LaunchPlan) -> Vec<(&str, Target)> {
        plan.switches
            .iter()
            .map(|switch| (switch.device.as_str(), (switch.profile, switch.page)))
            .collect()
    }

    #[test]
    fn a_launch_moves_an_installed_deck_that_is_elsewhere() {
        let mut supervisor = launched(&[(DECK_A, FULL)]);
        let plan = supervisor.launch_switches();
        assert_eq!(launch_targets(&plan), vec![(DECK_A, ON_FOOT)]);
        assert!(plan.not_installed.is_empty());
    }

    #[test]
    fn a_launch_leaves_a_deck_already_on_stardeck() {
        let mut supervisor = launched(&[(DECK_A, FULL), (DECK_B, FULL)]);
        let _ = report(&mut supervisor, DECK_B, &on_full(1));
        let plan = supervisor.launch_switches();
        assert_eq!(launch_targets(&plan), vec![(DECK_A, ON_FOOT)]);
        supervisor.note_gone(DECK_B, &on_full(1));
        assert_eq!(
            launch_targets(&supervisor.launch_switches()),
            vec![(DECK_A, ON_FOOT), (DECK_B, ON_FOOT)]
        );
    }

    #[test]
    fn a_launch_skips_an_opted_out_deck_and_one_with_auto_switch_off() {
        let mut supervisor = launched(&[(DECK_A, FULL), (DECK_B, FULL)]);
        supervisor.set_decks_off(decks(&[DECK_B]));
        let plan = supervisor.launch_switches();
        assert_eq!(launch_targets(&plan), vec![(DECK_A, ON_FOOT)]);
        assert!(plan.not_installed.is_empty());

        supervisor.set_enabled(false);
        let plan = supervisor.launch_switches();
        assert!(plan.switches.is_empty());
        assert!(plan.not_installed.is_empty());
    }

    #[test]
    fn a_launch_with_on_launch_off_moves_nothing() {
        let mut supervisor = launched(&[(DECK_A, FULL), (DECK_B, FULL)]);
        supervisor.set_installed(decks(&[DECK_A]));
        supervisor.set_on_launch(false);
        let plan = supervisor.launch_switches();
        assert!(plan.switches.is_empty());
        assert!(plan.not_installed.is_empty());
    }

    #[test]
    fn a_launch_skips_and_reports_a_deck_not_known_to_be_installed() {
        let mut supervisor = supervisor_with(&[(DECK_A, FULL), (DECK_B, FULL), ("odd", UNKNOWN)]);
        supervisor.set_installed(decks(&[DECK_A]));
        let plan = supervisor.launch_switches();
        assert_eq!(launch_targets(&plan), vec![(DECK_A, ON_FOOT)]);
        assert_eq!(plan.not_installed, vec![DECK_B.to_owned()]);
    }

    #[test]
    fn a_launch_lands_on_the_on_foot_page() {
        let mut supervisor = launched(&[(DECK_A, SMALL), (DECK_B, MID)]);
        let plan = supervisor.launch_switches();
        assert_eq!(
            launch_targets(&plan),
            vec![
                (DECK_A, ("StarDeck Small", 1)),
                (DECK_B, ("StarDeck Mid", 2))
            ]
        );
        supervisor.set_rules(SwitchRules {
            on_foot: PageChoice::DontSwitch,
            ..SwitchRules::default()
        });
        let plan = supervisor.launch_switches();
        assert_eq!(plan.switches[0].page, 0, "page 0 without an on-foot page");
    }

    #[test]
    fn after_a_launch_the_first_frame_moves_the_deck_to_its_seat_page() {
        let mut supervisor = launched(&[(DECK_A, FULL)]);
        let _ = supervisor.launch_switches();
        assert_eq!(supervisor.page_views()[DECK_A].current, ON_FOOT.1);
        assert_eq!(walk(&mut supervisor, &[flying()]), vec![FLIGHT]);
    }

    #[test]
    fn the_launch_page_appearing_is_not_a_page_opened_by_hand() {
        let mut supervisor = launched(&[(DECK_A, FULL)]);
        let start = Instant::now();
        supervisor.set_manual(ManualMode::Hold, Duration::from_secs(30), start);
        let _ = after(&mut supervisor, &walking(), start, 0);
        let plan = supervisor.launch_switches();
        let landed = on_full(plan.switches[0].page);
        assert!(!supervisor.note_page(DECK_A, &landed, start).page_changed);
        assert_eq!(after(&mut supervisor, &flying(), start, 1), vec![FLIGHT]);
    }

    #[test]
    fn placements_count_up_and_down_per_deck() {
        let mut supervisor = launched(&[(DECK_A, FULL), (DECK_B, FULL)]);
        let foreign = PlacedPage {
            profile: "My Own Profile".to_owned(),
            page: 0,
        };
        let _ = report(&mut supervisor, DECK_A, &on_full(1));
        let _ = report(&mut supervisor, DECK_A, &on_full(1));
        let _ = report(&mut supervisor, DECK_B, &foreign);
        assert_eq!(supervisor.decks[DECK_A].placements, 2);
        assert_eq!(supervisor.decks[DECK_B].placements, 0);

        supervisor.note_gone(DECK_A, &on_full(1));
        supervisor.note_gone(DECK_B, &foreign);
        assert_eq!(supervisor.decks[DECK_A].placements, 1);
        supervisor.note_gone(DECK_A, &on_full(1));
        supervisor.note_gone(DECK_A, &on_full(1));
        assert_eq!(supervisor.decks[DECK_A].placements, 0, "never below zero");
        supervisor.note_gone("other", &on_full(1));
    }

    #[test]
    fn seeing_a_profile_placement_records_the_deck_as_installed() {
        let mut supervisor = armed();
        assert!(!supervisor.take_installed_change());
        let foreign = PlacedPage {
            profile: "My Own Profile".to_owned(),
            page: 0,
        };
        assert!(
            !supervisor
                .note_page(DECK_A, &foreign, Instant::now())
                .newly_installed
        );
        assert!(supervisor.installed().is_empty());

        let note = supervisor.note_page(DECK_A, &on_full(1), Instant::now());
        assert_eq!(
            note,
            PageNote {
                page_changed: true,
                newly_installed: true
            }
        );
        assert_eq!(supervisor.installed(), &decks(&[DECK_A]));
        assert!(supervisor.take_installed_change());
        assert!(!supervisor.take_installed_change());

        let note = supervisor.note_page(DECK_A, &on_full(2), Instant::now());
        assert!(!note.newly_installed);
        assert!(!supervisor.take_installed_change());
    }

    #[test]
    fn an_install_switch_alone_does_not_mark_the_deck_installed() {
        let mut supervisor = armed();
        let switches = supervisor.install_switches();
        assert!(supervisor.installed().is_empty());
        assert!(!supervisor.take_installed_change());

        let landed = on_full(switches[0].page);
        assert!(
            supervisor
                .note_page(DECK_A, &landed, Instant::now())
                .newly_installed
        );
        assert!(supervisor.take_installed_change());
    }

    #[test]
    fn a_launch_ignores_a_page_resolved_in_an_earlier_session() {
        let mut supervisor = launched(&[(DECK_A, FULL)]);
        let _ = walk(&mut supervisor, &[flying()]);
        assert_eq!(
            launch_targets(&supervisor.launch_switches()),
            vec![(DECK_A, ON_FOOT)]
        );
        assert_eq!(walk(&mut supervisor, &[flying()]), vec![FLIGHT]);
    }

    #[test]
    fn opendeck_profile_ids_join_the_profile_and_page_names() {
        let profile = DECK_PROFILES
            .iter()
            .find(|profile| profile.id == "plus")
            .expect("the plus profile");
        assert_eq!(
            opendeck_profile_id(profile.name, 0).as_deref(),
            Some("SC OpenDeck Plus/Flight")
        );
        let on_foot = profile
            .pages
            .iter()
            .position(|page| *page == "On Foot")
            .expect("On Foot page");
        let on_foot = u8::try_from(on_foot).expect("few pages");
        assert_eq!(
            opendeck_profile_id(profile.name, on_foot).as_deref(),
            Some("SC OpenDeck Plus/On Foot")
        );
        assert_eq!(opendeck_profile_id(profile.name, u8::MAX), None);
        assert_eq!(opendeck_profile_id("not a profile", 0), None);
    }

    #[test]
    fn opendeck_switch_message_matches_the_cli_event() {
        let message = opendeck_switch_message("DEVICE000", "SC OpenDeck Plus/Flight");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&message).expect("JSON"),
            serde_json::json!({
                "event": "switchProfile",
                "device": "DEVICE000",
                "profile": "SC OpenDeck Plus/Flight",
            })
        );
        assert!(uses_opendeck_cli("linux"));
        assert!(uses_opendeck_cli("LINUX"));
    }
}

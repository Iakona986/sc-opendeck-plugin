//! The auto-switch rules: the page each game context asks a deck to show.

use std::fmt;

use tokio::time::Duration;

use crate::context::{GameContext, OperatorMode, Regime, Role, Seat};

pub const DEFAULT_MANUAL_RETURN: Duration = Duration::from_secs(30);

/// One row of the auto-switch table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageChoice {
    Page(String),
    /// The row's fallback row decides.
    Same,
    DontSwitch,
}

impl PageChoice {
    /// Reads a stored row: `none`, `same` where the row has a fallback, or a page name; empty is `None`.
    #[must_use]
    pub fn parse(text: &str, has_fallback: bool) -> Option<Self> {
        match text.trim() {
            "" => None,
            "none" => Some(PageChoice::DontSwitch),
            "same" if has_fallback => Some(PageChoice::Same),
            "same" => None,
            name => Some(PageChoice::Page(name.to_owned())),
        }
    }

    /// The page this row names itself, if any.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            PageChoice::Page(name) => Some(name.as_str()),
            PageChoice::Same | PageChoice::DontSwitch => None,
        }
    }

    fn or_fallback<'a>(&'a self, fallback: Option<&'a str>) -> Option<&'a str> {
        match self {
            PageChoice::Page(name) => Some(name.as_str()),
            PageChoice::Same => fallback,
            PageChoice::DontSwitch => None,
        }
    }

    fn describe(&self, fallback: &str) -> String {
        match self {
            PageChoice::Page(name) => format!("`{name}`"),
            PageChoice::Same => format!("same as {fallback}"),
            PageChoice::DontSwitch => "don't switch".to_owned(),
        }
    }
}

/// How a page the player opens is treated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ManualMode {
    /// Until the deck's resolved page changes.
    #[default]
    Stay,
    /// Back to the resolved page after a set time.
    Return,
    /// Until auto switch is turned off and on again.
    Hold,
}

impl ManualMode {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "stay" => Some(ManualMode::Stay),
            "return" => Some(ManualMode::Return),
            "hold" => Some(ManualMode::Hold),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchRules {
    pub pilot: PageChoice,
    /// Falls back to `pilot`.
    pub space: PageChoice,
    /// Falls back to `pilot`.
    pub crew: PageChoice,
    /// Falls back to `crew`.
    pub gunner: PageChoice,
    pub on_foot: PageChoice,
    /// Falls back to `on_foot`.
    pub eva: PageChoice,
    pub mining: PageChoice,
    pub salvage: PageChoice,
    pub scanning: PageChoice,
    pub submodes_from_crew: bool,
}

impl Default for SwitchRules {
    fn default() -> Self {
        Self {
            pilot: PageChoice::Page("Flight".to_owned()),
            space: PageChoice::Same,
            crew: PageChoice::Page("Ship".to_owned()),
            gunner: PageChoice::Page("Ship Weapons".to_owned()),
            on_foot: PageChoice::Page("On Foot".to_owned()),
            eva: PageChoice::Same,
            mining: PageChoice::Page("Mining".to_owned()),
            salvage: PageChoice::Page("Salvage".to_owned()),
            scanning: PageChoice::Page("Scanning".to_owned()),
            submodes_from_crew: true,
        }
    }
}

/// The pages the rules pick for one context, before any deck's own pages are consulted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution<'a> {
    /// The context names no page: the regime is unknown, or a vehicle seat has no role.
    NoOpinion,
    /// A sub mode's page goes first, then the seat page, then its fallback; `None` for all means stay.
    Pages {
        sub_mode: Option<&'a str>,
        seat: Option<&'a str>,
        /// The seat page for a deck that lacks `seat`.
        seat_fallback: Option<&'a str>,
    },
}

impl SwitchRules {
    #[must_use]
    pub fn resolve(&self, context: &GameContext) -> Resolution<'_> {
        let (seat, seat_fallback) = match (context.regime, context.seat.map(|seat| seat.role)) {
            (Regime::VehicleAtmo, Some(Role::Pilot)) => (self.pilot.name(), None),
            (Regime::VehicleSpace, Some(Role::Pilot)) => {
                (self.space.or_fallback(self.pilot.name()), None)
            }
            (Regime::VehicleAtmo | Regime::VehicleSpace, Some(Role::Crew)) => {
                (self.crew_page(), None)
            }
            (Regime::VehicleAtmo | Regime::VehicleSpace, Some(Role::Gunner)) => {
                match &self.gunner {
                    PageChoice::Page(name) => (Some(name.as_str()), self.crew_page()),
                    PageChoice::Same => (self.crew_page(), None),
                    PageChoice::DontSwitch => (None, None),
                }
            }
            (Regime::OnFoot, _) => (self.on_foot.name(), None),
            (Regime::Eva, _) => (self.eva.or_fallback(self.on_foot.name()), None),
            (Regime::Unknown, _) | (Regime::VehicleAtmo | Regime::VehicleSpace, None) => {
                return Resolution::NoOpinion;
            }
        };
        Resolution::Pages {
            sub_mode: context.seat.and_then(|seat| self.sub_mode_page(seat)),
            seat,
            seat_fallback,
        }
    }

    fn crew_page(&self) -> Option<&str> {
        self.crew.or_fallback(self.pilot.name())
    }

    fn sub_mode_page(&self, seat: Seat) -> Option<&str> {
        if seat.role != Role::Pilot && !self.submodes_from_crew {
            return None;
        }
        match seat.operator? {
            OperatorMode::Mining => self.mining.name(),
            OperatorMode::Salvage => self.salvage.name(),
            OperatorMode::Scanning => self.scanning.name(),
            _ => None,
        }
    }

    /// Every page a row names itself, in row order.
    #[must_use]
    pub fn named_pages(&self) -> Vec<&str> {
        [
            &self.pilot,
            &self.space,
            &self.crew,
            &self.gunner,
            &self.on_foot,
            &self.eva,
            &self.mining,
            &self.salvage,
            &self.scanning,
        ]
        .into_iter()
        .filter_map(PageChoice::name)
        .collect()
    }
}

impl fmt::Display for SwitchRules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "pilot seat {}, in space {}, crew seat {}, gunner seat {}, on foot {}, EVA {}; \
             mining {}, salvage {}, scanning {}, {}",
            self.pilot.describe("nothing"),
            self.space.describe("pilot seat"),
            self.crew.describe("pilot seat"),
            self.gunner.describe("crew seat"),
            self.on_foot.describe("nothing"),
            self.eva.describe("on foot"),
            self.mining.describe("nothing"),
            self.salvage.describe("nothing"),
            self.scanning.describe("nothing"),
            if self.submodes_from_crew {
                "also from a crew or gunner seat"
            } else {
                "pilot seat only"
            }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Flags;

    use crate::context::OperatorMode as Mode;
    use crate::context::Regime::{Eva, OnFoot, Unknown, VehicleAtmo, VehicleSpace};
    use crate::context::Role::{Crew, Gunner, Pilot};

    fn at(regime: Regime, role: Option<Role>, operator: Option<OperatorMode>) -> GameContext {
        GameContext {
            regime,
            seat: role.map(|role| Seat { role, operator }),
            flags: Flags::default(),
        }
    }

    fn pages(sub_mode: Option<&'static str>, seat: Option<&'static str>) -> Resolution<'static> {
        Resolution::Pages {
            sub_mode,
            seat,
            seat_fallback: None,
        }
    }

    fn gunner_pages(
        sub_mode: Option<&'static str>,
        seat: &'static str,
        crew: &'static str,
    ) -> Resolution<'static> {
        Resolution::Pages {
            sub_mode,
            seat: Some(seat),
            seat_fallback: Some(crew),
        }
    }

    fn page(name: &str) -> PageChoice {
        PageChoice::Page(name.to_owned())
    }

    #[test]
    fn each_seat_row_resolves_to_its_default() {
        let rules = SwitchRules::default();
        let cases = [
            (
                at(VehicleAtmo, Some(Pilot), None),
                pages(None, Some("Flight")),
            ),
            (
                at(VehicleSpace, Some(Pilot), None),
                pages(None, Some("Flight")),
            ),
            (at(VehicleAtmo, Some(Crew), None), pages(None, Some("Ship"))),
            (
                at(VehicleSpace, Some(Crew), None),
                pages(None, Some("Ship")),
            ),
            (
                at(VehicleAtmo, Some(Gunner), None),
                gunner_pages(None, "Ship Weapons", "Ship"),
            ),
            (at(OnFoot, None, None), pages(None, Some("On Foot"))),
            (at(Eva, None, None), pages(None, Some("On Foot"))),
            (at(Unknown, None, None), Resolution::NoOpinion),
            (at(VehicleAtmo, None, None), Resolution::NoOpinion),
            (at(VehicleSpace, None, None), Resolution::NoOpinion),
        ];
        for (context, expected) in cases {
            assert_eq!(rules.resolve(&context), expected, "{context:?}");
        }
    }

    #[test]
    fn crew_seat_defaults_to_ship() {
        let rules = SwitchRules::default();
        for regime in [VehicleAtmo, VehicleSpace] {
            assert_eq!(
                rules.resolve(&at(regime, Some(Crew), None)),
                pages(None, Some("Ship")),
                "{regime:?}"
            );
        }
    }

    #[test]
    fn gunner_seat_resolves_to_ship_weapons() {
        let rules = SwitchRules::default();
        for regime in [VehicleAtmo, VehicleSpace] {
            assert_eq!(
                rules.resolve(&at(regime, Some(Gunner), None)),
                gunner_pages(None, "Ship Weapons", "Ship"),
                "{regime:?}"
            );
        }
    }

    #[test]
    fn gunner_row_same_uses_crew_row() {
        let rules = SwitchRules {
            gunner: PageChoice::Same,
            crew: page("Social"),
            ..SwitchRules::default()
        };
        assert_eq!(
            rules.resolve(&at(VehicleSpace, Some(Gunner), None)),
            pages(None, Some("Social"))
        );

        let rules = SwitchRules {
            pilot: page("Flight"),
            gunner: PageChoice::Same,
            crew: PageChoice::Same,
            ..SwitchRules::default()
        };
        assert_eq!(
            rules.resolve(&at(VehicleAtmo, Some(Gunner), None)),
            pages(None, Some("Flight")),
            "a crew row that is same as the pilot seat carries the gunner with it"
        );

        let rules = SwitchRules {
            gunner: PageChoice::Same,
            crew: PageChoice::DontSwitch,
            ..SwitchRules::default()
        };
        assert_eq!(
            rules.resolve(&at(VehicleAtmo, Some(Gunner), None)),
            pages(None, None)
        );
    }

    #[test]
    fn same_as_follows_its_fallback_row_and_a_page_overrides_it() {
        let rules = SwitchRules {
            pilot: page("Ship"),
            crew: PageChoice::Same,
            on_foot: page("Social"),
            ..SwitchRules::default()
        };
        assert_eq!(
            rules.resolve(&at(VehicleSpace, Some(Pilot), None)),
            pages(None, Some("Ship"))
        );
        assert_eq!(
            rules.resolve(&at(VehicleSpace, Some(Crew), None)),
            pages(None, Some("Ship"))
        );
        assert_eq!(
            rules.resolve(&at(Eva, None, None)),
            pages(None, Some("Social"))
        );

        let rules = SwitchRules {
            space: page("Scanning"),
            eva: page("Flight"),
            ..SwitchRules::default()
        };
        assert_eq!(
            rules.resolve(&at(VehicleSpace, Some(Pilot), None)),
            pages(None, Some("Scanning"))
        );
        assert_eq!(
            rules.resolve(&at(Eva, None, None)),
            pages(None, Some("Flight"))
        );
    }

    #[test]
    fn dont_switch_stays_on_a_seat_row_and_keeps_the_seat_page_on_a_sub_mode_row() {
        let rules = SwitchRules {
            pilot: PageChoice::DontSwitch,
            mining: PageChoice::DontSwitch,
            ..SwitchRules::default()
        };
        assert_eq!(
            rules.resolve(&at(VehicleAtmo, Some(Pilot), None)),
            pages(None, None)
        );
        assert_eq!(
            rules.resolve(&at(VehicleSpace, Some(Pilot), None)),
            pages(None, None),
            "space falls back to a pilot row that does not switch"
        );
        assert_eq!(
            rules.resolve(&at(VehicleAtmo, Some(Pilot), Some(Mode::Mining))),
            pages(None, None)
        );
        assert_eq!(
            rules.resolve(&at(VehicleAtmo, Some(Crew), Some(Mode::Mining))),
            pages(None, Some("Ship"))
        );

        let rules = SwitchRules {
            pilot: PageChoice::DontSwitch,
            ..SwitchRules::default()
        };
        assert_eq!(
            rules.resolve(&at(VehicleAtmo, Some(Pilot), Some(Mode::Mining))),
            pages(Some("Mining"), None),
            "a sub mode still switches from a pilot row that does not"
        );
    }

    #[test]
    fn each_sub_mode_names_its_page_ahead_of_the_seat_page() {
        let rules = SwitchRules::default();
        for (mode, name) in [
            (Mode::Mining, "Mining"),
            (Mode::Salvage, "Salvage"),
            (Mode::Scanning, "Scanning"),
        ] {
            assert_eq!(
                rules.resolve(&at(VehicleAtmo, Some(Pilot), Some(mode))),
                pages(Some(name), Some("Flight"))
            );
            assert_eq!(
                rules.resolve(&at(VehicleSpace, Some(Crew), Some(mode))),
                pages(Some(name), Some("Ship"))
            );
        }
        for mode in [
            Mode::Inactive,
            Mode::Flight,
            Mode::Combat,
            Mode::Turret,
            Mode::Missile,
            Mode::QuantumNavigation,
            Mode::Refuel,
        ] {
            assert_eq!(
                rules.resolve(&at(VehicleAtmo, Some(Pilot), Some(mode))),
                pages(None, Some("Flight")),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn a_crew_seat_takes_sub_modes_only_with_the_option_on() {
        let off = SwitchRules {
            submodes_from_crew: false,
            ..SwitchRules::default()
        };
        assert_eq!(
            off.resolve(&at(VehicleAtmo, Some(Crew), Some(Mode::Mining))),
            pages(None, Some("Ship"))
        );
        assert_eq!(
            off.resolve(&at(VehicleAtmo, Some(Pilot), Some(Mode::Mining))),
            pages(Some("Mining"), Some("Flight")),
            "the pilot seat is not affected"
        );
    }

    #[test]
    fn gunner_follows_submodes_like_crew() {
        assert_eq!(
            SwitchRules::default().resolve(&at(VehicleAtmo, Some(Gunner), Some(Mode::Mining))),
            gunner_pages(Some("Mining"), "Ship Weapons", "Ship")
        );
        let off = SwitchRules {
            submodes_from_crew: false,
            ..SwitchRules::default()
        };
        assert_eq!(
            off.resolve(&at(VehicleAtmo, Some(Gunner), Some(Mode::Mining))),
            gunner_pages(None, "Ship Weapons", "Ship")
        );
    }

    #[test]
    fn the_rules_name_every_page_they_switch_to() {
        assert_eq!(
            SwitchRules::default().named_pages(),
            vec![
                "Flight",
                "Ship",
                "Ship Weapons",
                "On Foot",
                "Mining",
                "Salvage",
                "Scanning"
            ]
        );
    }

    #[test]
    fn the_log_line_names_every_row() {
        assert_eq!(
            SwitchRules::default().to_string(),
            "pilot seat `Flight`, in space same as pilot seat, crew seat `Ship`, gunner seat \
             `Ship Weapons`, on foot `On Foot`, EVA same as on foot; mining `Mining`, salvage \
             `Salvage`, scanning `Scanning`, also from a crew or gunner seat"
        );
    }

    #[test]
    fn a_stored_row_reads_none_same_and_page_names() {
        assert_eq!(
            PageChoice::parse("none", true),
            Some(PageChoice::DontSwitch)
        );
        assert_eq!(
            PageChoice::parse("none", false),
            Some(PageChoice::DontSwitch)
        );
        assert_eq!(PageChoice::parse("same", true), Some(PageChoice::Same));
        assert_eq!(
            PageChoice::parse("same", false),
            None,
            "this row has no fallback"
        );
        assert_eq!(PageChoice::parse(" Ship ", false), Some(page("Ship")));
        assert_eq!(PageChoice::parse("  ", true), None);
    }

    #[test]
    fn manual_mode_reads_its_three_choices() {
        assert_eq!(ManualMode::default(), ManualMode::Stay);
        assert_eq!(ManualMode::parse("stay"), Some(ManualMode::Stay));
        assert_eq!(ManualMode::parse("return"), Some(ManualMode::Return));
        assert_eq!(ManualMode::parse("hold"), Some(ManualMode::Hold));
        assert_eq!(ManualMode::parse("later"), None);
        assert_eq!(DEFAULT_MANUAL_RETURN, Duration::from_secs(30));
    }
}

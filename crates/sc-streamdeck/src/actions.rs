//! The compiled-in action allowlist and its drift against the game's live one.

use std::collections::BTreeSet;

use sc_telemetry_proto::v1::TriggerableAction;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnownAction {
    pub name: &'static str,
    pub category: &'static str,
    pub holdable: bool,
}

include!(concat!(env!("OUT_DIR"), "/actions.rs"));

#[must_use]
pub fn is_holdable(action: &str) -> bool {
    KNOWN_ACTIONS
        .iter()
        .any(|known| known.holdable && known.name == action)
}

pub fn known() -> &'static [KnownAction] {
    KNOWN_ACTIONS
}

/// What the live allowlist and the compiled-in one disagree about; sorted and deduplicated.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drift {
    pub unknown_to_plugin: Vec<String>,
    pub missing_from_game: Vec<String>,
}

impl Drift {
    pub fn is_empty(&self) -> bool {
        self.unknown_to_plugin.is_empty() && self.missing_from_game.is_empty()
    }
}

pub fn drift(live: &[TriggerableAction]) -> Drift {
    let live: BTreeSet<&str> = live
        .iter()
        .map(|action| action.action_name.as_str())
        .collect();
    let known: BTreeSet<&str> = known().iter().map(|action| action.name).collect();

    Drift {
        unknown_to_plugin: live
            .difference(&known)
            .map(|name| (*name).to_owned())
            .collect(),
        missing_from_game: known
            .difference(&live)
            .map(|name| (*name).to_owned())
            .collect(),
    }
}

pub fn sample(names: &[String]) -> String {
    let shown = names.len().min(SAMPLE);
    let mut out = names[..shown].join(", ");
    if names.len() > shown {
        out.push_str(&format!(" (+{} more)", names.len() - shown));
    }
    out
}

pub const SAMPLE: usize = 8;

#[cfg(test)]
mod tests {
    use super::*;

    fn live(names: &[&str]) -> Vec<TriggerableAction> {
        names
            .iter()
            .map(|name| TriggerableAction {
                action_name: (*name).to_owned(),
                category: "spaceship_general".to_owned(),
                holdable: false,
            })
            .collect()
    }

    #[test]
    fn the_compiled_in_list_is_the_checked_in_one() {
        assert!(!known().is_empty(), "actions.toml produced no entries");
        assert!(
            known().iter().any(|action| action.name == "v_eject"),
            "the seed allowlist should still name v_eject"
        );
        assert!(
            known()
                .iter()
                .all(|action| !action.name.is_empty() && !action.category.is_empty()),
            "every entry carries a name and a category"
        );
    }

    #[test]
    fn an_exact_match_reports_no_drift() {
        let names: Vec<&str> = known().iter().map(|action| action.name).collect();
        let drift = drift(&live(&names));
        assert!(drift.is_empty(), "{drift:?}");
    }

    #[test]
    fn both_directions_are_reported_separately() {
        let drift = drift(&live(&["v_eject", "v_wheels", "v_toggle_qdrive"]));
        assert_eq!(
            drift.unknown_to_plugin,
            vec!["v_toggle_qdrive".to_owned(), "v_wheels".to_owned()],
            "sorted, and only the names the game added"
        );
        assert!(
            drift.missing_from_game.contains(&"mobiglas".to_owned()),
            "every seed entry the game did not answer with is missing: {:?}",
            drift.missing_from_game
        );
        assert!(
            !drift.missing_from_game.contains(&"v_eject".to_owned()),
            "v_eject is on both sides and is not drift"
        );
    }

    #[test]
    fn an_empty_live_list_makes_everything_missing() {
        let drift = drift(&[]);
        assert_eq!(drift.missing_from_game.len(), known().len());
        assert!(drift.unknown_to_plugin.is_empty());
    }

    #[test]
    fn a_duplicate_on_the_wire_is_reported_once() {
        let drift = drift(&live(&["v_wheels", "v_wheels"]));
        assert_eq!(drift.unknown_to_plugin, vec!["v_wheels".to_owned()]);
    }

    #[test]
    fn the_sample_names_a_few_and_counts_the_rest() {
        let many: Vec<String> = (0..12).map(|index| format!("a{index}")).collect();
        let line = sample(&many);
        assert!(line.starts_with("a0, a1, a2"), "{line}");
        assert!(line.ends_with("(+4 more)"), "{line}");

        assert_eq!(sample(&[]), "");
        assert_eq!(sample(&["only".to_owned()]), "only");
    }
}

//! Where the player is, as the Navigation dial shows it: a debounced chain of places, and what changed.

use sc_telemetry_proto::v1::TelemetryStreamResponse;

use crate::keys::quantum_travel::Phase;

/// Ticks at the render rate (13.3 Hz).
const DEBOUNCE_TICKS: u64 = 7;
const ENTERED_TICKS: u64 = 27;
/// The ENTERED banner blinks this long, in steps of `BLINK_TICKS`.
const BLINKING_TICKS: u64 = 18;
const BLINK_TICKS: u64 = 3;
const LEFT_TICKS: u64 = 40;
const ARRIVED_TICKS: u64 = 40;
const HOLD_TICKS: u64 = 133;
const TICKS_PER_SECOND: u64 = 13;
/// A chain deeper than this is taken as names still loading.
const MAX_DEPTH: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Node {
    id: String,
    name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Fix {
    NoData,
    Fixed,
    /// The game sends no usable chain; the last one holds, this many seconds old.
    Holding(u32),
    Acquiring,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Notice {
    Entered {
        name: String,
        was: Option<String>,
        /// Whole seconds the banner has left.
        seconds: u32,
        /// Off during the dark beats of the opening blink.
        lit: bool,
    },
    Left {
        name: String,
    },
    Arrived,
}

/// What the dial draws for the location, outermost first, upper case.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PlaceView {
    pub chain: Vec<String>,
    pub fix: Option<Fix>,
    pub notice: Option<Notice>,
    /// The law jurisdiction, upper case; `None` outside any.
    pub jurisdiction: Option<String>,
    pub armistice: bool,
}

impl PlaceView {
    #[must_use]
    pub fn fix(&self) -> Fix {
        self.fix.clone().unwrap_or(Fix::NoData)
    }
}

/// The last change of place: the chain shown before it, upper case, and the tick it changed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Move {
    pub from: Vec<String>,
    pub at: u64,
}

#[derive(Debug, Default)]
pub struct Places {
    moved: Option<Move>,
    shown: Vec<Node>,
    pending: Option<(Vec<Node>, u64)>,
    last_fix: Option<u64>,
    entered: Option<(String, Option<String>, u64)>,
    left: Option<(String, u64)>,
    arrived_until: Option<u64>,
    was_travelling: bool,
}

/// The jurisdiction's name and whether the player is in an armistice zone.
pub(crate) fn law(frame: &TelemetryStreamResponse) -> (Option<String>, bool) {
    let Some(location) = frame
        .actor
        .as_ref()
        .and_then(|actor| actor.state.as_ref())
        .and_then(|state| state.location.as_ref())
    else {
        return (None, false);
    };
    let jurisdiction = location
        .jurisdiction
        .as_ref()
        .map(|place| place.display_name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_uppercase);
    (jurisdiction, location.armistice_zone)
}

fn chain(frame: &TelemetryStreamResponse) -> Option<Vec<Node>> {
    let hierarchy = &frame
        .actor
        .as_ref()?
        .state
        .as_ref()?
        .location
        .as_ref()?
        .hierarchy;
    if hierarchy.is_empty() || hierarchy.len() > MAX_DEPTH {
        return None;
    }
    hierarchy
        .iter()
        .map(|place| {
            let name = place.display_name.trim();
            (!name.is_empty()).then(|| Node {
                id: place.id.clone(),
                name: name.to_uppercase(),
            })
        })
        .collect()
}

fn same_ids(a: &[Node], b: &[Node]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.id == y.id)
}

impl Places {
    #[must_use]
    pub fn last_move(&self) -> Option<&Move> {
        self.moved.as_ref()
    }

    /// Call once per render tick, after the quantum phase for the same frame.
    pub fn observe(
        &mut self,
        frame: Option<&TelemetryStreamResponse>,
        phase: &Phase,
        tick: u64,
    ) -> PlaceView {
        self.follow_travel(phase, tick);
        let Some(frame) = frame else {
            return PlaceView::default();
        };
        let fix = match chain(frame) {
            Some(next) => {
                self.take(next, tick);
                Fix::Fixed
            }
            None => self.hold(tick),
        };
        let (jurisdiction, armistice) = law(frame);
        PlaceView {
            jurisdiction,
            armistice,
            ..self.view(fix, tick)
        }
    }

    fn follow_travel(&mut self, phase: &Phase, tick: u64) {
        let travelling = matches!(
            phase,
            Phase::RampUp { .. } | Phase::InFlight(_) | Phase::Arriving { .. }
        );
        let landed = matches!(
            phase,
            Phase::Standby { .. }
                | Phase::Spooling { .. }
                | Phase::Charged { .. }
                | Phase::Cooldown { .. }
        );
        if self.was_travelling && landed {
            self.arrived_until = Some(tick + ARRIVED_TICKS);
        }
        self.was_travelling = travelling;
    }

    fn take(&mut self, next: Vec<Node>, tick: u64) {
        self.last_fix = Some(tick);
        if same_ids(&next, &self.shown) {
            self.shown = next;
            self.pending = None;
            return;
        }
        if self.shown.is_empty() {
            self.shown = next;
            self.pending = None;
            return;
        }
        let since = match &self.pending {
            Some((candidate, since)) if same_ids(candidate, &next) => *since,
            _ => tick,
        };
        if tick.saturating_sub(since) < DEBOUNCE_TICKS {
            self.pending = Some((next, since));
            return;
        }
        self.moved = Some(Move {
            from: self.shown.iter().map(|node| node.name.clone()).collect(),
            at: tick,
        });
        let shorter = next.len() < self.shown.len() && same_ids(&next, &self.shown[..next.len()]);
        let old_deepest = self.shown.last().map(|node| node.name.clone());
        if shorter {
            if let Some(name) = old_deepest {
                self.left = Some((name, tick + LEFT_TICKS));
            }
            self.entered = None;
        } else if let Some(deepest) = next.last() {
            self.entered = Some((deepest.name.clone(), old_deepest, tick + ENTERED_TICKS));
            self.left = None;
        }
        self.shown = next;
        self.pending = None;
    }

    fn hold(&mut self, tick: u64) -> Fix {
        self.pending = None;
        match self.last_fix {
            Some(at) if !self.shown.is_empty() && tick.saturating_sub(at) < HOLD_TICKS => {
                #[allow(clippy::cast_possible_truncation)] // under HOLD_TICKS
                let seconds = (tick.saturating_sub(at) / TICKS_PER_SECOND) as u32;
                Fix::Holding(seconds)
            }
            _ => {
                self.shown.clear();
                Fix::Acquiring
            }
        }
    }

    fn view(&mut self, fix: Fix, tick: u64) -> PlaceView {
        if self
            .entered
            .as_ref()
            .is_some_and(|(_, _, until)| tick >= *until)
        {
            self.entered = None;
        }
        if self.left.as_ref().is_some_and(|(_, until)| tick >= *until) {
            self.left = None;
        }
        let arrived = self.arrived_until.is_some_and(|until| tick < until);
        #[allow(clippy::cast_possible_truncation)] // under ENTERED_TICKS
        let notice = if let Some((name, was, until)) = &self.entered {
            let shown_for = ENTERED_TICKS.saturating_sub(until - tick);
            Some(Notice::Entered {
                name: name.clone(),
                was: was.clone(),
                seconds: ((until - tick).div_ceil(TICKS_PER_SECOND)) as u32,
                lit: shown_for >= BLINKING_TICKS || (shown_for / BLINK_TICKS).is_multiple_of(2),
            })
        } else if let Some((name, _)) = &self.left {
            Some(Notice::Left { name: name.clone() })
        } else {
            arrived.then_some(Notice::Arrived)
        };
        PlaceView {
            chain: self.shown.iter().map(|node| node.name.clone()).collect(),
            fix: Some(fix),
            notice,
            ..PlaceView::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{ActorFrame, ActorLocation, ActorState, LocationName};

    fn at(places: &[(&str, &str)]) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            actor: Some(ActorFrame {
                state: Some(ActorState {
                    location: Some(ActorLocation {
                        hierarchy: places
                            .iter()
                            .map(|(id, name)| LocationName {
                                id: (*id).to_owned(),
                                display_name: (*name).to_owned(),
                            })
                            .collect(),
                        jurisdiction: Some(LocationName {
                            id: "law".to_owned(),
                            display_name: "Hurston Dynamics".to_owned(),
                        }),
                        armistice_zone: true,
                    }),
                    ..ActorState::default()
                }),
                ..ActorFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    const IDLE: Phase = Phase::Off;

    #[test]
    fn a_new_place_waits_out_the_debounce_then_announces_itself() {
        let mut places = Places::default();
        let hurston = at(&[("s", "Stanton"), ("h", "Hurston")]);
        let lorville = at(&[("s", "Stanton"), ("h", "Hurston"), ("l", "Lorville")]);
        assert_eq!(
            places.observe(Some(&hurston), &IDLE, 0).chain,
            ["STANTON", "HURSTON"]
        );
        let early = places.observe(Some(&lorville), &IDLE, 1);
        assert_eq!(early.chain.len(), 2, "not yet past the debounce");
        let view = places.observe(Some(&lorville), &IDLE, 1 + DEBOUNCE_TICKS);
        assert_eq!(view.chain.last().map(String::as_str), Some("LORVILLE"));
        assert!(matches!(
            view.notice,
            Some(Notice::Entered { ref name, ref was, lit: true, .. }) if name == "LORVILLE" && was.as_deref() == Some("HURSTON")
        ));
        let blink = places.observe(Some(&lorville), &IDLE, 1 + DEBOUNCE_TICKS + BLINK_TICKS);
        assert!(matches!(
            blink.notice,
            Some(Notice::Entered { lit: false, .. })
        ));
        let steady = places.observe(
            Some(&lorville),
            &IDLE,
            1 + DEBOUNCE_TICKS + BLINKING_TICKS + 1,
        );
        assert!(matches!(
            steady.notice,
            Some(Notice::Entered { lit: true, .. })
        ));
    }

    #[test]
    fn a_shorter_chain_is_a_quiet_left_and_a_rename_is_silent() {
        let mut places = Places::default();
        let lorville = at(&[("s", "Stanton"), ("h", "Hurston"), ("l", "Lorville")]);
        places.observe(Some(&lorville), &IDLE, 0);
        let hurston = at(&[("s", "Stanton"), ("h", "Hurston")]);
        places.observe(Some(&hurston), &IDLE, 1);
        let view = places.observe(Some(&hurston), &IDLE, 1 + DEBOUNCE_TICKS);
        assert_eq!(
            view.notice,
            Some(Notice::Left {
                name: "LORVILLE".to_owned()
            })
        );
        let renamed = at(&[("s", "Stanton"), ("h", "Hurstón")]);
        let view = places.observe(Some(&renamed), &IDLE, 2 + DEBOUNCE_TICKS);
        assert_eq!(view.chain.last().map(String::as_str), Some("HURSTÓN"));
        assert!(!matches!(view.notice, Some(Notice::Entered { .. })));
    }

    #[test]
    fn a_move_keeps_the_chain_before_it_and_a_rename_is_no_move() {
        let mut places = Places::default();
        let hurston = at(&[("s", "Stanton"), ("h", "Hurston")]);
        let lorville = at(&[("s", "Stanton"), ("h", "Hurston"), ("l", "Lorville")]);
        places.observe(Some(&hurston), &IDLE, 0);
        assert_eq!(places.last_move(), None, "the first fix is no move");
        places.observe(Some(&lorville), &IDLE, 1);
        places.observe(Some(&lorville), &IDLE, 1 + DEBOUNCE_TICKS);
        let moved = Move {
            from: vec!["STANTON".to_owned(), "HURSTON".to_owned()],
            at: 1 + DEBOUNCE_TICKS,
        };
        assert_eq!(places.last_move(), Some(&moved));
        let renamed = at(&[("s", "Stanton"), ("h", "Hurston"), ("l", "Lorvílle")]);
        places.observe(Some(&renamed), &IDLE, 20);
        assert_eq!(places.last_move(), Some(&moved));
    }

    #[test]
    fn the_jurisdiction_and_armistice_zone_come_through() {
        let mut places = Places::default();
        let view = places.observe(Some(&at(&[("s", "Stanton")])), &IDLE, 0);
        assert_eq!(view.jurisdiction.as_deref(), Some("HURSTON DYNAMICS"));
        assert!(view.armistice);
    }

    #[test]
    fn a_lost_fix_holds_dimmed_then_acquires() {
        let mut places = Places::default();
        places.observe(Some(&at(&[("s", "Stanton")])), &IDLE, 0);
        let lost = at(&[]);
        assert_eq!(
            places.observe(Some(&lost), &IDLE, 26).fix(),
            Fix::Holding(2)
        );
        let view = places.observe(Some(&lost), &IDLE, HOLD_TICKS);
        assert_eq!(view.fix(), Fix::Acquiring);
        assert!(view.chain.is_empty());
    }
}

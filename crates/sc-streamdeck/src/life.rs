//! Whether the player is dead, from latched life events, health-at-zero edges and a timeout.

use std::time::Duration;

use sc_telemetry_client::{LifeEvent, LifeEvents};
use sc_telemetry_proto::v1::TelemetryStreamResponse;
use tokio::time::Instant;

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub struct LifeTracker {
    seen: u64,
    dead_since: Option<Instant>,
    health_was_zero: bool,
    timeout: Option<Duration>,
}

impl Default for LifeTracker {
    fn default() -> Self {
        Self {
            seen: 0,
            dead_since: None,
            health_was_zero: false,
            timeout: Some(DEFAULT_TIMEOUT),
        }
    }
}

impl LifeTracker {
    /// `None` keeps the tint until something says the player is alive again.
    pub fn set_timeout(&mut self, timeout: Option<Duration>) {
        self.timeout = timeout;
    }

    #[must_use]
    pub fn is_dead(&self) -> bool {
        self.dead_since.is_some()
    }

    /// Forgets any death, taking `events` as already seen; returns `Some(false)` if this cleared one.
    pub fn reset(&mut self, events: LifeEvents) -> Option<bool> {
        let was_dead = self.is_dead();
        self.seen = events.seq;
        self.dead_since = None;
        self.health_was_zero = false;
        was_dead.then_some(false)
    }

    /// Folds in one tick's inputs; returns `Some(dead)` only on a transition.
    pub fn observe(
        &mut self,
        frame: Option<&TelemetryStreamResponse>,
        events: LifeEvents,
        live: bool,
        now: Instant,
    ) -> Option<bool> {
        let was_dead = self.is_dead();

        if events.seq != self.seen {
            self.seen = events.seq;
            match events.last {
                Some(LifeEvent::Died) => self.dead_since = Some(now),
                Some(LifeEvent::Revived) => self.dead_since = None,
                None => {}
            }
        }

        if !live {
            self.dead_since = None;
            self.health_was_zero = false;
        } else if let Some(zero) = frame.and_then(health_is_zero) {
            if zero && !self.health_was_zero {
                self.dead_since.get_or_insert(now);
            } else if !zero && self.health_was_zero {
                self.dead_since = None;
            }
            self.health_was_zero = zero;
        }

        if let (Some(since), Some(timeout)) = (self.dead_since, self.timeout) {
            if now.saturating_duration_since(since) >= timeout {
                self.dead_since = None;
            }
        }

        let dead = self.is_dead();
        (dead != was_dead).then_some(dead)
    }
}

fn health_is_zero(frame: &TelemetryStreamResponse) -> Option<bool> {
    let health = frame.actor.as_ref()?.vitals.as_ref()?.health.as_ref()?;
    (health.max > 0.0).then_some(health.current <= 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{ActorFrame, ActorVitals, Gauge};

    fn health(current: f32) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            actor: Some(ActorFrame {
                vitals: Some(ActorVitals {
                    health: Some(Gauge {
                        current,
                        max: 100.0,
                    }),
                    ..ActorVitals::default()
                }),
                ..ActorFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    fn event(seq: u64, last: LifeEvent) -> LifeEvents {
        LifeEvents {
            seq,
            last: Some(last),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_death_event_tints_and_a_respawn_event_clears() {
        let mut life = LifeTracker::default();
        let now = Instant::now();
        assert_eq!(life.observe(None, LifeEvents::default(), true, now), None);

        assert_eq!(
            life.observe(None, event(1, LifeEvent::Died), true, now),
            Some(true)
        );
        assert_eq!(
            life.observe(None, event(1, LifeEvent::Died), true, now),
            None,
            "the same event is acted on once"
        );
        assert_eq!(
            life.observe(None, event(2, LifeEvent::Revived), true, now),
            Some(false)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn health_is_read_on_its_edges() {
        let mut life = LifeTracker::default();
        let now = Instant::now();
        let none = LifeEvents::default();
        assert_eq!(life.observe(Some(&health(80.0)), none, true, now), None);
        assert_eq!(
            life.observe(Some(&health(0.0)), none, true, now),
            Some(true)
        );
        assert_eq!(
            life.observe(Some(&health(100.0)), none, true, now),
            Some(false)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_timeout_clears_a_death_nothing_else_resolves_and_health_does_not_retrigger() {
        let mut life = LifeTracker::default();
        let start = Instant::now();
        let none = LifeEvents::default();
        life.observe(Some(&health(0.0)), none, true, start);
        assert!(life.is_dead());

        let later = start + DEFAULT_TIMEOUT;
        assert_eq!(
            life.observe(Some(&health(0.0)), none, true, later),
            Some(false)
        );
        assert_eq!(
            life.observe(Some(&health(0.0)), none, true, later + DEFAULT_TIMEOUT),
            None,
            "still at zero is not a second death"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn without_a_timeout_the_tint_waits_for_a_respawn() {
        let mut life = LifeTracker::default();
        life.set_timeout(None);
        let start = Instant::now();
        life.observe(None, event(1, LifeEvent::Died), true, start);
        life.observe(
            None,
            event(1, LifeEvent::Died),
            true,
            start + DEFAULT_TIMEOUT * 10,
        );
        assert!(life.is_dead());
    }

    #[tokio::test(start_paused = true)]
    async fn a_reset_clears_a_death_and_takes_the_new_source_s_last_event_as_seen() {
        let mut life = LifeTracker::default();
        life.set_timeout(None);
        let now = Instant::now();
        life.observe(None, event(7, LifeEvent::Died), true, now);
        assert_eq!(life.reset(event(3, LifeEvent::Died)), Some(false));
        assert_eq!(life.reset(event(3, LifeEvent::Died)), None, "already clear");
        assert_eq!(
            life.observe(None, event(3, LifeEvent::Died), true, now),
            None,
            "an old death from the new source is not a new one"
        );
        assert_eq!(
            life.observe(None, event(4, LifeEvent::Died), true, now),
            Some(true)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn losing_the_session_clears_it() {
        let mut life = LifeTracker::default();
        let now = Instant::now();
        life.observe(None, event(1, LifeEvent::Died), true, now);
        assert_eq!(
            life.observe(None, event(1, LifeEvent::Died), false, now),
            Some(false)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_gauge_the_game_has_not_filled_in_says_nothing() {
        let mut life = LifeTracker::default();
        let blank = TelemetryStreamResponse {
            actor: Some(ActorFrame {
                vitals: Some(ActorVitals {
                    health: Some(Gauge::default()),
                    ..ActorVitals::default()
                }),
                ..ActorFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        };
        assert_eq!(
            life.observe(Some(&blank), LifeEvents::default(), true, Instant::now()),
            None
        );
        assert!(!life.is_dead());
    }
}

use std::time::{Duration, Instant};

const DURATION: Duration = Duration::from_millis(240);

#[derive(Clone, Copy)]
pub(super) struct FillTransition {
    from: f32,
    pub(super) to: u8,
    started: Instant,
}

impl FillTransition {
    pub(super) fn new(from: f32, to: u8, now: Instant) -> Self {
        Self {
            from,
            to,
            started: now,
        }
    }

    pub(super) fn value(self, now: Instant) -> f32 {
        let t = (now.saturating_duration_since(self.started).as_secs_f32()
            / DURATION.as_secs_f32())
        .min(1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        self.from + (f32::from(self.to) - self.from) * eased
    }

    pub(super) fn finished(self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) >= DURATION
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_transition_finishes_and_retargets_without_jumping() {
        let start = Instant::now();
        let first = FillTransition::new(20.0, 80, start);
        let midway = start + Duration::from_millis(120);
        let current = first.value(midway);
        assert_eq!(first.value(start), 20.0);
        assert!(current > 20.0 && current < 80.0);
        let next = FillTransition::new(current, 10, midway);
        assert_eq!(next.value(midway), current);
        assert!(!next.finished(midway));
        assert_eq!(next.value(midway + DURATION), 10.0);
        assert!(next.finished(midway + DURATION));
    }
}

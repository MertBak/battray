use super::{HoverTarget, ThemeColors, blend_color};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub(super) const SLIDE_DURATION: Duration = Duration::from_millis(180);
pub(super) const CARD_DURATION: Duration = Duration::from_millis(240);
pub(super) const HOVER_DURATION: Duration = Duration::from_millis(150);
pub(super) const THEME_DURATION: Duration = Duration::from_millis(240);
pub(super) const SLIDE_DISTANCE: f32 = 40.0;

pub(super) fn progress(start: Instant, now: Instant, duration: Duration) -> f32 {
    (now.saturating_duration_since(start).as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0)
}

pub(super) fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

#[derive(Clone, Copy)]
pub(super) struct Slide {
    pub from: f32,
    pub to: f32,
    pub start: Instant,
    pub closing: bool,
}

impl Slide {
    pub fn offset(self, now: Instant) -> f32 {
        self.from + (self.to - self.from) * ease(progress(self.start, now, SLIDE_DURATION))
    }
}

pub(super) struct CardTransition {
    pub from: HashMap<String, f32>,
    pub start: Instant,
}

impl CardTransition {
    pub fn level(&self, id: &str, expanded: bool, now: Instant) -> f32 {
        let from = self.from.get(id).copied().unwrap_or(0.0);
        let to = if expanded { 1.0 } else { 0.0 };
        from + (to - from) * ease(progress(self.start, now, CARD_DURATION))
    }
}

#[derive(Clone, Copy)]
pub(super) struct HoverBlend {
    pub current: HoverTarget,
    pub previous: HoverTarget,
    pub progress: f32,
}

impl HoverBlend {
    pub fn amount(self, target: HoverTarget) -> f32 {
        self.amount_for(|candidate| candidate == target)
    }

    pub fn amount_for(self, matches: impl Fn(HoverTarget) -> bool) -> f32 {
        match (matches(self.previous), matches(self.current)) {
            (true, true) => 1.0,
            (false, true) => self.progress,
            (true, false) => 1.0 - self.progress,
            _ => 0.0,
        }
    }
}

pub(super) struct ThemeTransition {
    pub from: ThemeColors,
    pub to: ThemeColors,
    pub start: Instant,
}

impl ThemeTransition {
    pub fn colors(&self, now: Instant) -> ThemeColors {
        let t = ease(progress(self.start, now, THEME_DURATION));
        let mix = |a, b| blend_color(a, b, t);
        let light = if t < 0.5 {
            self.from.light
        } else {
            self.to.light
        };
        let text = if t < 0.5 { self.from } else { self.to };
        ThemeColors {
            light,
            bg: mix(self.from.bg, self.to.bg),
            card_bg: mix(self.from.card_bg, self.to.card_bg),
            card_hover: mix(self.from.card_hover, self.to.card_hover),
            card_pinned_border: mix(self.from.card_pinned_border, self.to.card_pinned_border),
            card_border: mix(self.from.card_border, self.to.card_border),
            text_primary: text.text_primary,
            text_secondary: text.text_secondary,
            text_muted: text.text_muted,
            track_bg: mix(self.from.track_bg, self.to.track_bg),
            divider: mix(self.from.divider, self.to.divider),
            btn_hover: mix(self.from.btn_hover, self.to.btn_hover),
            pill_bg: mix(self.from.pill_bg, self.to.pill_bg),
            pill_active_bg: mix(self.from.pill_active_bg, self.to.pill_active_bg),
            pill_active_fg: text.pill_active_fg,
            accent: mix(self.from.accent, self.to.accent),
            eta_fg: mix(self.from.eta_fg, self.to.eta_fg),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn geometry_moves_and_reaches_exact_endpoints() {
        let start = Instant::now();
        let slide = Slide {
            from: SLIDE_DISTANCE,
            to: 0.0,
            start,
            closing: false,
        };
        assert_eq!(slide.offset(start), SLIDE_DISTANCE);
        let middle = slide.offset(start + SLIDE_DURATION / 2);
        assert!(middle > 0.0 && middle < SLIDE_DISTANCE);
        assert_eq!(slide.offset(start + SLIDE_DURATION), 0.0);
        let cards = CardTransition {
            from: [("a".to_owned(), 1.0), ("b".to_owned(), 0.0)].into(),
            start,
        };
        assert!(cards.level("a", false, start + CARD_DURATION / 2) < 1.0);
        assert!(cards.level("b", true, start + CARD_DURATION / 2) > 0.0);
        assert_eq!(cards.level("a", false, start + CARD_DURATION), 0.0);
        assert_eq!(cards.level("b", true, start + CARD_DURATION), 1.0);
    }
}

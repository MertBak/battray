use super::{HoverTarget, ThemeColors, blend_color};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub(super) const SLIDE_DURATION: Duration = Duration::from_millis(180);
pub(super) const SLIDE_CLOSE_DURATION: Duration = Duration::from_millis(150);
pub(super) const CARD_DURATION: Duration = Duration::from_millis(240);
pub(super) const HOVER_DURATION: Duration = Duration::from_millis(150);
pub(super) const THEME_DURATION: Duration = Duration::from_millis(240);
pub(super) const SLIDE_DISTANCE: f32 = 24.0;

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
    pub fn duration(self) -> Duration {
        if self.closing {
            SLIDE_CLOSE_DURATION
        } else {
            SLIDE_DURATION
        }
    }

    pub fn offset(self, now: Instant) -> f32 {
        let t = progress(self.start, now, self.duration());
        let curved = if self.closing { t * t } else { ease(t) };
        self.from + (self.to - self.from) * curved
    }

    pub fn opacity(self, now: Instant) -> f32 {
        let t = progress(self.start, now, self.duration());
        if self.closing {
            (1.0 - t).powi(2)
        } else {
            ease(t)
        }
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

pub(super) struct HoverBlend {
    levels: Vec<(HoverTarget, f32)>,
}

pub(super) struct HoverTransition {
    from: HoverBlend,
    pub start: Instant,
}

pub(super) fn visual_hover(target: HoverTarget) -> HoverTarget {
    match target {
        HoverTarget::ChartSample(_) => HoverTarget::None,
        _ => target,
    }
}

impl HoverBlend {
    pub fn immediate(target: HoverTarget) -> Self {
        let mut blend = Self { levels: Vec::new() };
        blend.add(visual_hover(target), 1.0);
        blend
    }

    fn add(&mut self, target: HoverTarget, amount: f32) {
        if target == HoverTarget::None || amount < 0.001 {
            return;
        }
        if let Some((_, level)) = self.levels.iter_mut().find(|(key, _)| *key == target) {
            *level = (*level + amount).min(1.0);
        } else {
            self.levels.push((target, amount));
        }
    }

    pub fn amount(&self, target: HoverTarget) -> f32 {
        self.amount_for(|candidate| candidate == target)
    }

    pub fn amount_for(&self, matches: impl Fn(HoverTarget) -> bool) -> f32 {
        self.levels
            .iter()
            .filter(|(target, _)| matches(*target))
            .map(|(_, amount)| *amount)
            .sum::<f32>()
            .min(1.0)
    }

    pub fn retarget(self, start: Instant) -> HoverTransition {
        HoverTransition { from: self, start }
    }
}

impl HoverTransition {
    pub fn blend(&self, target: HoverTarget, now: Instant) -> HoverBlend {
        let t = ease(progress(self.start, now, HOVER_DURATION));
        let mut blend = HoverBlend {
            levels: Vec::with_capacity(self.from.levels.len() + 1),
        };
        for &(key, amount) in &self.from.levels {
            blend.add(key, amount * (1.0 - t));
        }
        blend.add(visual_hover(target), t);
        blend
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
            accent_text: text.accent_text,
            eta_fg: mix(self.from.eta_fg, self.to.eta_fg),
            selection: mix(self.from.selection, self.to.selection),
            pressed: mix(self.from.pressed, self.to.pressed),
            danger: mix(self.from.danger, self.to.danger),
            addon: text.addon,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hover_retarget_preserves_the_current_opacity() {
        let start = Instant::now();
        let button = HoverTarget::SettingsBtn;
        let first = HoverBlend::immediate(HoverTarget::None).retarget(start);
        let midway = start + HOVER_DURATION / 4;
        let before = first.blend(button, midway);
        let opacity = before.amount(button);
        assert!(opacity > 0.0 && opacity < 1.0);
        let reverse = before.retarget(midway);
        assert_eq!(
            reverse.blend(HoverTarget::None, midway).amount(button),
            opacity
        );
        let third = midway + HOVER_DURATION / 4;
        let partial = reverse.blend(HoverTarget::RefreshBtn, third);
        let old = partial.amount(button);
        let new = partial.amount(HoverTarget::RefreshBtn);
        let next = partial.retarget(third);
        let blend = next.blend(button, third);
        assert_eq!(blend.amount(button), old);
        assert_eq!(blend.amount(HoverTarget::RefreshBtn), new);
        assert_eq!(
            next.blend(button, third + HOVER_DURATION).amount(button),
            1.0
        );
    }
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
        assert_eq!(slide.opacity(start), 0.0);
        assert!(slide.opacity(start + SLIDE_DURATION / 2) > 0.5);
        assert_eq!(slide.opacity(start + SLIDE_DURATION), 1.0);

        let close_slide = Slide {
            from: 0.0,
            to: SLIDE_DISTANCE,
            start,
            closing: true,
        };
        assert_eq!(close_slide.duration(), SLIDE_CLOSE_DURATION);
        assert_eq!(close_slide.offset(start), 0.0);
        assert_eq!(
            close_slide.offset(start + SLIDE_CLOSE_DURATION / 2),
            SLIDE_DISTANCE * 0.25
        );
        assert_eq!(
            close_slide.offset(start + SLIDE_CLOSE_DURATION),
            SLIDE_DISTANCE
        );
        assert_eq!(close_slide.opacity(start), 1.0);
        assert_eq!(close_slide.opacity(start + SLIDE_CLOSE_DURATION / 2), 0.25);
        assert_eq!(close_slide.opacity(start + SLIDE_CLOSE_DURATION), 0.0);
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

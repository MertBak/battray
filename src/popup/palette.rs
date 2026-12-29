//! RustyFiles palette mapping for add-on mode.
//!
//! The existing views draw with [`ThemeColors`], which holds opaque colours.
//! In add-on mode the look's translucent washes are composited over either a
//! known ground (solid/black pass) or, for translucent materials, over a black
//! and a white ground in two paint passes. Those two images let the present
//! stage recover the exact per-pixel alpha and premultiplied colour, so the
//! views keep drawing with opaque colours and the legacy path stays untouched.

use super::ThemeColors;
use crate::addon_look::{Look, Material, Rgba};
use crate::config::ThemePref;
use crate::model::ChargeStatus;

/// What the palette is composited over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PaletteBase {
    /// The ground the window really sits on (Solid material or fallback).
    Solid,
    /// A translucent pass over this opaque ground (`(0, 0, 0)` or `(255, 255, 255)`).
    Over(u8, u8, u8),
}

fn rgb24(rgb: (u8, u8, u8)) -> windows_sys::Win32::Foundation::COLORREF {
    super::rgb(rgb.0, rgb.1, rgb.2)
}

fn solid_ground(look: &Look) -> (u8, u8, u8) {
    if look.is_black() {
        (0, 0, 0)
    } else if look.dark() {
        (0x20, 0x20, 0x20)
    } else {
        (0xF3, 0xF3, 0xF3)
    }
}

fn with_alpha(color: Rgba, alpha: f32) -> Rgba {
    Rgba {
        a: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
        ..color
    }
}

impl ThemeColors {
    /// Palette for the add-on flyout. `glass_shown` switches `window`/`content`
    /// to RustyFiles' glass washes while HyperGlass is running.
    pub(super) fn for_addon_look(look: &Look, base: PaletteBase, glass_shown: bool) -> Self {
        let effective = if glass_shown && look.material == Material::Glass && !look.is_black() {
            look.over_glass()
        } else {
            look.clone()
        };
        let ground = match base {
            PaletteBase::Solid => solid_ground(look),
            PaletteBase::Over(r, g, b) => (r, g, b),
        };
        let window = effective.colors.window.over(ground);
        let content = effective.colors.content.over(window);
        let accent = effective.colors.accent.over(content);
        let text = effective.colors.text.over(content);
        let text_secondary = effective.colors.text_secondary.over(content);
        let text_tertiary = effective.colors.text_tertiary.over(content);
        let border = effective.colors.border.over(content);
        let divider = effective.colors.divider.over(content);
        let hover = effective.colors.hover.over(content);
        let pressed = effective.colors.pressed.over(content);
        let selection = effective.colors.selection.over(content);
        let danger = effective.colors.danger.over(content);
        let accent_text = effective.colors.accent_text.over(accent);
        let track_rgb = if look.dark() {
            Rgba::new(0xFF, 0xFF, 0xFF, 0x29)
        } else {
            Rgba::new(0x00, 0x00, 0x00, 0x29)
        };
        let track = track_rgb.over(content);
        let accent_soft = with_alpha(effective.colors.accent, 0.14).over(content);
        let pill_bg = hover;
        Self {
            light: !look.dark(),
            addon: true,
            bg: rgb24(window),
            card_bg: rgb24(content),
            card_hover: rgb24(hover),
            card_pinned_border: rgb24(accent),
            card_border: rgb24(border),
            text_primary: rgb24(text),
            text_secondary: rgb24(text_secondary),
            text_muted: rgb24(text_tertiary),
            track_bg: rgb24(track),
            divider: rgb24(divider),
            btn_hover: rgb24(pressed),
            pill_bg: rgb24(pill_bg),
            pill_active_bg: rgb24(accent_soft),
            pill_active_fg: rgb24(accent),
            accent: rgb24(accent),
            accent_text: rgb24(accent_text),
            eta_fg: rgb24(accent),
            selection: rgb24(selection),
            pressed: rgb24(pressed),
            danger: rgb24(danger),
        }
    }

    /// Opaque RustyFiles card palette for menus and dialogs: `card` over the
    /// solid window ground, like RustyFiles' own popups.
    pub(super) fn for_addon_card(look: &Look) -> Self {
        let solid = solid_ground(look);
        let card = look.colors.card.over(solid);
        let accent = look.colors.accent.over(card);
        let text = look.colors.text.over(card);
        let text_secondary = look.colors.text_secondary.over(card);
        let text_tertiary = look.colors.text_tertiary.over(card);
        let border = look.colors.border.over(card);
        let divider = look.colors.divider.over(card);
        let hover = look.colors.hover.over(card);
        let pressed = look.colors.pressed.over(card);
        let selection = look.colors.selection.over(card);
        let danger = look.colors.danger.over(card);
        let accent_text = look.colors.accent_text.over(accent);
        let track_rgb = if look.dark() {
            Rgba::new(0xFF, 0xFF, 0xFF, 0x29)
        } else {
            Rgba::new(0x00, 0x00, 0x00, 0x29)
        };
        let track = track_rgb.over(card);
        let accent_soft = with_alpha(look.colors.accent, 0.14).over(card);
        Self {
            light: !look.dark(),
            addon: true,
            bg: rgb24(card),
            card_bg: rgb24(card),
            card_hover: rgb24(hover),
            card_pinned_border: rgb24(accent),
            card_border: rgb24(border),
            text_primary: rgb24(text),
            text_secondary: rgb24(text_secondary),
            text_muted: rgb24(text_tertiary),
            track_bg: rgb24(track),
            divider: rgb24(divider),
            btn_hover: rgb24(pressed),
            pill_bg: rgb24(hover),
            pill_active_bg: rgb24(accent_soft),
            pill_active_fg: rgb24(accent),
            accent: rgb24(accent),
            accent_text: rgb24(accent_text),
            eta_fg: rgb24(accent),
            selection: rgb24(selection),
            pressed: rgb24(pressed),
            danger: rgb24(danger),
        }
    }
}

fn over_transparent(top: Rgba, bottom: Rgba) -> (u8, u8, u8, u8) {
    let ta = f32::from(top.a) / 255.0;
    let ba = f32::from(bottom.a) / 255.0;
    let out_a = (ta + ba * (1.0 - ta)).clamp(0.0, 1.0);
    if out_a <= 0.0 {
        return (0, 0, 0, 0);
    }
    let mix = |t: u8, b: u8| {
        ((f32::from(t) * ta + f32::from(b) * ba * (1.0 - ta)) / out_a)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (
        mix(top.r, bottom.r),
        mix(top.g, bottom.g),
        mix(top.b, bottom.b),
        (out_a * 255.0).round() as u8,
    )
}

/// Palette used by the taskbar widget and its hover tooltip in add-on mode.
#[derive(Clone, Copy)]
pub(crate) struct TaskbarTheme {
    pub light: bool,
    pub capsule: (u8, u8, u8, u8),
    pub capsule_hover: (u8, u8, u8, u8),
    pub border: (u8, u8, u8, u8),
    pub border_hover: (u8, u8, u8, u8),
    pub text: (u8, u8, u8),
    pub text_muted: (u8, u8, u8),
    pub danger: (u8, u8, u8),
    pub track: (u8, u8, u8, u8),
    pub tooltip_bg: (u8, u8, u8, u8),
    pub tooltip_border: (u8, u8, u8, u8),
    pub tooltip_text: (u8, u8, u8),
    pub tooltip_secondary: (u8, u8, u8),
    meter: ThemeColors,
    tooltip_meter: ThemeColors,
}

impl TaskbarTheme {
    pub(crate) fn for_look(look: &Look) -> Self {
        let glass = look.material == Material::Glass && !look.is_black();
        let effective = if glass {
            look.over_glass()
        } else {
            look.clone()
        };
        let ground = solid_ground(look);
        let bare_ground = if look.is_black() {
            (0, 0, 0)
        } else if look.dark() {
            (0x20, 0x20, 0x20)
        } else {
            (0xF3, 0xF3, 0xF3)
        };
        let text = effective.colors.text.over(ground);
        let text_muted = effective.colors.text_tertiary.over(ground);
        let danger = effective.colors.danger.over(ground);
        let card = look.colors.card.over(bare_ground);
        let tooltip_text = look.colors.text.over(card);
        let tooltip_secondary = look.colors.text_secondary.over(card);
        let tooltip_border = look.colors.border.over(card);
        let capsule = over_transparent(effective.colors.content, effective.colors.window);
        let capsule_rgba = Rgba::new(capsule.0, capsule.1, capsule.2, capsule.3);
        let capsule_hover = over_transparent(look.colors.hover, capsule_rgba);
        let border = look.colors.border;
        let track = if look.dark() {
            Rgba::new(0xFF, 0xFF, 0xFF, 0x29)
        } else {
            Rgba::new(0x00, 0x00, 0x00, 0x29)
        };
        Self {
            light: !look.dark(),
            capsule,
            capsule_hover,
            border: (border.r, border.g, border.b, border.a.max(28)),
            border_hover: (border.r, border.g, border.b, border.a.max(52)),
            text,
            text_muted,
            danger,
            track: (track.r, track.g, track.b, track.a),
            tooltip_bg: (card.0, card.1, card.2, 252),
            tooltip_border: (tooltip_border.0, tooltip_border.1, tooltip_border.2, 240),
            tooltip_text,
            tooltip_secondary,
            meter: ThemeColors::for_addon_look(look, PaletteBase::Solid, glass),
            tooltip_meter: ThemeColors::for_addon_card(look),
        }
    }

    pub(crate) fn meter_rgb(
        &self,
        percent: Option<u8>,
        status: ChargeStatus,
        red_pct: u8,
        yellow_pct: u8,
    ) -> (u8, u8, u8) {
        channels(self.meter.meter_color(percent, status, red_pct, yellow_pct))
    }

    pub(crate) fn tooltip_meter_rgb(
        &self,
        percent: Option<u8>,
        status: ChargeStatus,
        red_pct: u8,
        yellow_pct: u8,
    ) -> (u8, u8, u8) {
        channels(
            self.tooltip_meter
                .meter_color(percent, status, red_pct, yellow_pct),
        )
    }
}

/// Theme palette for menus and dialogs: follows `look.json` in add-on mode,
/// otherwise the user's BatTray theme.
pub(crate) fn for_surface(pref: ThemePref, accent: crate::config::AccentPref) -> ThemeColors {
    if crate::addon_look::follows_look() {
        let (look, _) = crate::addon_look::current();
        ThemeColors::for_addon_card(&look)
    } else {
        ThemeColors::for_pref(pref, accent)
    }
}

fn channels(color: windows_sys::Win32::Foundation::COLORREF) -> (u8, u8, u8) {
    (
        (color & 0xFF) as u8,
        ((color >> 8) & 0xFF) as u8,
        ((color >> 16) & 0xFF) as u8,
    )
}

fn is_dark_ink(color: windows_sys::Win32::Foundation::COLORREF) -> bool {
    let (r, g, b) = channels(color);
    (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)) <= 128.0
}

impl ThemeColors {
    fn primary_tint(&self, amount: f32) -> windows_sys::Win32::Foundation::COLORREF {
        let target = if is_dark_ink(self.accent_text) {
            super::rgb(255, 255, 255)
        } else {
            super::rgb(0, 0, 0)
        };
        super::blend_color(self.accent, target, amount)
    }

    /// Hover fill of a primary (accent) button, as RustyFiles'
    /// `dialog_colored_button`: 28 % toward white over a dark ink, else black.
    pub(crate) fn primary_hover(&self) -> windows_sys::Win32::Foundation::COLORREF {
        self.primary_tint(0.28)
    }

    /// Warning ink for caution-level battery readings.
    pub(crate) fn caution(&self) -> windows_sys::Win32::Foundation::COLORREF {
        if self.light {
            super::rgb(0xB4, 0x53, 0x09)
        } else {
            super::rgb(0xF5, 0x9E, 0x0B)
        }
    }

    /// Whether the resolved accent is a warm (red/orange/amber) hue.
    pub(crate) fn accent_is_warm(&self) -> bool {
        let (r, g, b) = channels(self.accent);
        let max = f32::from(r.max(g).max(b));
        let min = f32::from(r.min(g).min(b));
        let delta = max - min;
        if max <= 0.0 || delta <= 0.0 {
            return false;
        }
        let saturation = delta / max;
        if saturation < 0.28 {
            return false;
        }
        let hue = if (max - f32::from(r)).abs() < f32::EPSILON {
            60.0 * ((f32::from(g) - f32::from(b)) / delta).rem_euclid(6.0)
        } else if (max - f32::from(g)).abs() < f32::EPSILON {
            60.0 * ((f32::from(b) - f32::from(r)) / delta + 2.0)
        } else {
            60.0 * ((f32::from(r) - f32::from(g)) / delta + 4.0)
        };
        hue < 56.0 || hue >= 335.0
    }

    /// Healthy battery ink: the look accent unless it is warm (a red/orange
    /// accent must not make a healthy battery look like an alarm).
    pub(crate) fn healthy(&self) -> windows_sys::Win32::Foundation::COLORREF {
        if self.accent_is_warm() {
            if self.light {
                super::rgb(0x15, 0x80, 0x3D)
            } else {
                super::rgb(0x4A, 0xDE, 0x80)
            }
        } else {
            self.accent
        }
    }

    /// Battery meter / sparkline / chart colour for an add-on reading.
    pub(crate) fn meter_color(
        &self,
        percent: Option<u8>,
        status: ChargeStatus,
        red_pct: u8,
        yellow_pct: u8,
    ) -> windows_sys::Win32::Foundation::COLORREF {
        match status {
            ChargeStatus::Charging | ChargeStatus::Full => self.healthy(),
            ChargeStatus::Sleeping | ChargeStatus::Disconnected | ChargeStatus::Paused => {
                self.text_muted
            }
            _ => match percent {
                Some(p) if p <= red_pct => self.danger,
                Some(p) if p < yellow_pct => self.caution(),
                Some(_) => self.healthy(),
                None => self.text_muted,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addon_look::ThemeKind;

    fn rgb_tuple(color: windows_sys::Win32::Foundation::COLORREF) -> (u8, u8, u8) {
        channels(color)
    }

    #[test]
    fn solid_palettes_match_rustyfiles_values() {
        let look = Look::builtin(ThemeKind::Dark);
        let p = ThemeColors::for_addon_look(&look, PaletteBase::Solid, false);
        assert_eq!(rgb_tuple(p.bg), (0x20, 0x20, 0x20));
        assert_eq!(rgb_tuple(p.card_bg), (0x1B, 0x1B, 0x1B));
        assert_eq!(rgb_tuple(p.card_hover), (0x28, 0x28, 0x28));
        assert_eq!(rgb_tuple(p.btn_hover), (0x32, 0x32, 0x32));
        assert_eq!(rgb_tuple(p.card_border), (0x2D, 0x2D, 0x2D));
        assert_eq!(rgb_tuple(p.text_primary), (0xF2, 0xF2, 0xF2));
        assert_eq!(rgb_tuple(p.text_secondary), (0xBB, 0xBB, 0xBB));
        assert_eq!(rgb_tuple(p.text_muted), (0x84, 0x84, 0x84));
        assert_eq!(rgb_tuple(p.track_bg), (0x40, 0x40, 0x40));
        assert_eq!(rgb_tuple(p.danger), (0xFF, 0x99, 0xA4));

        let light = ThemeColors::for_addon_look(
            &Look::builtin(ThemeKind::Light),
            PaletteBase::Solid,
            false,
        );
        assert_eq!(rgb_tuple(light.bg), (0xF3, 0xF3, 0xF3));
        assert_eq!(rgb_tuple(light.card_bg), (0xF9, 0xF9, 0xF9));
        assert_eq!(rgb_tuple(light.card_hover), (0xEF, 0xEF, 0xEF));
        // 7 % black over the content wash rounds to 231 (design table says ~232).
        assert_eq!(rgb_tuple(light.card_border), (0xE7, 0xE7, 0xE7));
        assert_eq!(rgb_tuple(light.danger), (0xC4, 0x2B, 0x1C));

        let black = ThemeColors::for_addon_look(
            &Look::builtin(ThemeKind::Black),
            PaletteBase::Solid,
            false,
        );
        assert_eq!(rgb_tuple(black.bg), (0, 0, 0));
        assert_eq!(rgb_tuple(black.card_bg), (0, 0, 0));
        assert_eq!(rgb_tuple(black.card_hover), (0x14, 0x14, 0x14));
        assert_eq!(rgb_tuple(black.card_border), (0x24, 0x24, 0x24));
    }

    #[test]
    fn dual_pass_values_bracket_between_black_and_white_grounds() {
        let look = Look::builtin(ThemeKind::Dark);
        let black = ThemeColors::for_addon_look(&look, PaletteBase::Over(0, 0, 0), false);
        let white = ThemeColors::for_addon_look(&look, PaletteBase::Over(255, 255, 255), false);
        // Content wash over window wash: alpha 1-(1-.4)(1-.45)=.67 dark; the
        // white-ground pass holds the remaining (1-alpha) share of white.
        let (br, _, _) = rgb_tuple(black.card_bg);
        let (wr, _, _) = rgb_tuple(white.card_bg);
        assert!(br < 30, "black ground content should be dark, got {br}");
        assert!(wr > br, "white ground must be lighter than black ground");
        let alpha = 1.0 - f32::from(wr.saturating_sub(br)) / 255.0;
        assert!((alpha - 0.66).abs() < 0.02, "alpha {alpha}");
    }

    #[test]
    fn card_palette_uses_opaque_card_ground() {
        let dark = ThemeColors::for_addon_card(&Look::builtin(ThemeKind::Dark));
        assert_eq!(rgb_tuple(dark.bg), (0x2C, 0x2C, 0x2C));
        assert_eq!(rgb_tuple(dark.card_hover), (0x38, 0x38, 0x38));
        assert_eq!(rgb_tuple(dark.btn_hover), (0x42, 0x42, 0x42));
        let light = ThemeColors::for_addon_card(&Look::builtin(ThemeKind::Light));
        assert_eq!(rgb_tuple(light.bg), (0xF9, 0xF9, 0xF9));
        let black = ThemeColors::for_addon_card(&Look::builtin(ThemeKind::Black));
        assert_eq!(rgb_tuple(black.bg), (0x0A, 0x0A, 0x0A));
    }

    #[test]
    fn meter_colors_follow_state_thresholds_and_warm_accent_guard() {
        let p =
            ThemeColors::for_addon_look(&Look::builtin(ThemeKind::Dark), PaletteBase::Solid, false);
        assert_eq!(
            p.meter_color(Some(80), ChargeStatus::Discharging, 20, 50),
            p.accent
        );
        assert_eq!(
            p.meter_color(Some(50), ChargeStatus::Discharging, 20, 50),
            p.accent
        );
        assert_eq!(
            p.meter_color(Some(40), ChargeStatus::Discharging, 20, 50),
            p.caution()
        );
        assert_eq!(
            p.meter_color(Some(20), ChargeStatus::Discharging, 20, 50),
            p.danger
        );
        assert_eq!(
            p.meter_color(None, ChargeStatus::Unknown, 20, 50),
            p.text_muted
        );
        assert_eq!(
            p.meter_color(Some(80), ChargeStatus::Charging, 20, 50),
            p.accent
        );
        assert_eq!(
            p.meter_color(Some(80), ChargeStatus::Sleeping, 20, 50),
            p.text_muted
        );

        let mut warm = Look::builtin(ThemeKind::Dark);
        warm.colors.accent = Rgba::new(0xFF, 0x6B, 0x00, 0xFF);
        let wp = ThemeColors::for_addon_look(&warm, PaletteBase::Solid, false);
        assert!(wp.accent_is_warm());
        assert_eq!(rgb_tuple(wp.healthy()), (0x4A, 0xDE, 0x80));
        assert_eq!(
            wp.meter_color(Some(80), ChargeStatus::Discharging, 20, 50),
            wp.healthy()
        );

        let mut cool = Look::builtin(ThemeKind::Dark);
        cool.colors.accent = Rgba::new(0x5C, 0xA9, 0xE3, 0xFF);
        let cp = ThemeColors::for_addon_look(&cool, PaletteBase::Solid, false);
        assert!(!cp.accent_is_warm());
        assert_eq!(cp.healthy(), cp.accent);
    }

    #[test]
    fn primary_button_hover_uses_dark_or_light_ink_direction() {
        let p = ThemeColors::for_addon_card(&Look::builtin(ThemeKind::Dark));
        // Dark accent_text (black 90 % over the light blue accent) -> hover toward white.
        assert!(is_dark_ink(p.accent_text));
        let hover = p.primary_hover();
        let (hr, hg, _) = rgb_tuple(hover);
        let (ar, ag, _) = rgb_tuple(p.accent);
        assert!(hr >= ar && hg >= ag);
        assert_ne!(hover, p.accent);
    }
}

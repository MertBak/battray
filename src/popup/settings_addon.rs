//! RustyFiles-native Settings view for add-on mode.
//!
//! The legacy Settings view in `settings_view.rs` stays untouched. This module
//! draws the same commands and preferences with RustyFiles surfaces: segmented
//! tabs, rounded group cards, 40x20 switches, accent-tinted selected chips and
//! info cards explaining which options follow RustyFiles (`look.json`).
//! Look-controlled rows (theme, accent, font, language, glass toggle, update
//! checks/install) are neither drawn nor registered as hit targets.

use super::icons::ChromeIcon;
use super::*;
use windows_sys::Win32::Graphics::Gdi::HFONT;

const HEADER_H: i32 = 46;
const TABS_H: i32 = 44;
const FOOTER_H: i32 = 48;
const BODY_PAD: i32 = 10;
const CARD_GAP: i32 = 8;
const ROW_TOGGLE: i32 = 36;
const ROW_PILL: i32 = 40;
const ROW_ACTION: i32 = 40;
const ROW_EXPANDER: i32 = 36;
const ROW_INFO: i32 = 68;
const ROW_MATERIAL: i32 = 36;
const ROW_CAPTION: i32 = 36;
const ROW_STYLE: i32 = 76;
const BLOCK_PROVIDERS: i32 = 102;

struct AddonCtx<'a, S: Fn(i32) -> i32> {
    w: i32,
    pad_x: i32,
    font_title: HFONT,
    font_row: HFONT,
    font_pill: HFONT,
    font_caption: HFONT,
    s_tr: &'static crate::i18n::Strings,
    hover_blend: &'a HoverBlend,
    theme: &'a ThemeColors,
    s: &'a S,
}

fn push_addon_hit(hits: &mut Vec<HitBox>, rect: RECT, cmd_id: u32, hides_popup: bool) -> usize {
    let idx = hits.len();
    hits.push(HitBox {
        rect,
        cmd_id,
        hides_popup,
    });
    idx
}

fn monitor_rows(state: &PopupState) -> i32 {
    let mcount = state
        .monitor_count
        .min((CMD_MONITOR_MAX - CMD_MONITOR_BASE + 1) as usize);
    ((mcount + 1) as i32 + 3) / 4
}

fn monitor_row_logical(state: &PopupState) -> i32 {
    8 + 34 * monitor_rows(state)
}

fn material_value_key(effective: crate::addon_look::Material) -> &'static str {
    use crate::addon_look::Material;
    match effective {
        Material::Solid => "solid",
        Material::Acrylic => "acrylic",
        Material::Mica => "mica",
        Material::MicaAlt => "mica_alt",
        Material::Glass => "glass",
    }
}

/// Height of the taskbar-widget card. Each row is scaled separately, exactly
/// as the painting code advances `y`, so fractional effective DPIs (87/93/112%
/// text sizes) cannot make a card shorter than its rows.
fn widget_card_height(state: &PopupState, s: &impl Fn(i32) -> i32) -> i32 {
    let mut h = s(ROW_TOGGLE) + s(ROW_STYLE);
    if state.config.taskbar_style == TaskbarStyle::Ring {
        h += s(ROW_TOGGLE);
    }
    h += s(ROW_PILL) * 3;
    let floating = state.config.taskbar_floating.is_some();
    if state.monitor_count > 1 && !floating {
        h += s(monitor_row_logical(state));
        if state.config.taskbar_monitor == crate::config::TASKBAR_MONITOR_ALL {
            h += s(ROW_TOGGLE);
        }
    }
    h + s(ROW_TOGGLE) * 2
}

fn appearance_advanced_height(state: &PopupState, s: &impl Fn(i32) -> i32) -> i32 {
    let mut h = s(ROW_EXPANDER);
    if state.appearance_advanced {
        h += s(ROW_PILL) * 2 // taskbar tone, animations
            + s(ROW_TOGGLE) // bar pill
            + s(ROW_PILL) // bar opacity
            + s(ROW_MATERIAL)
            + s(ROW_TOGGLE) // monochrome
            + s(ROW_TOGGLE) // brand colours
            + s(ROW_PILL) // colour levels
            + s(ROW_TOGGLE) * 4; // hide tray, sleeping, disconnected, only low
        if state.config.taskbar_floating.is_none() {
            h += s(ROW_PILL); // offset
        }
    }
    h
}

fn notifications_alerts_height(s: &impl Fn(i32) -> i32) -> i32 {
    s(ROW_ACTION) * 2 + s(ROW_TOGGLE) * 4
}

fn notifications_actions_height(s: &impl Fn(i32) -> i32) -> i32 {
    s(ROW_ACTION) * 2
}

fn system_general_height(state: &PopupState, s: &impl Fn(i32) -> i32) -> i32 {
    let mut h = s(ROW_PILL) + s(ROW_TOGGLE) * 2 + s(ROW_CAPTION);
    if !state.config.hidden_devices.is_empty() {
        h += s(ROW_ACTION);
    }
    h
}

fn system_advanced_height(state: &PopupState, s: &impl Fn(i32) -> i32) -> i32 {
    let mut h = s(ROW_EXPANDER);
    if state.system_advanced {
        h += s(ROW_TOGGLE) * 2 // sys battery, export json
            + s(ROW_ACTION) * 2 // backup, history export
            + s(ROW_TOGGLE) // probe unknown
            + s(ROW_PILL) // bt idle
            + s(BLOCK_PROVIDERS);
    }
    h
}

/// Height of the add-on Settings content including header, tabs and footer.
pub(super) fn settings_content_height_addon(state: &PopupState, s: &impl Fn(i32) -> i32) -> i32 {
    let (cards, count): ([i32; 3], i32) = match state.settings_tab {
        SettingsTab::Appearance => (
            [
                s(ROW_INFO),
                widget_card_height(state, s),
                appearance_advanced_height(state, s),
            ],
            3,
        ),
        SettingsTab::Notifications => (
            [
                notifications_alerts_height(s),
                notifications_actions_height(s),
                0,
            ],
            2,
        ),
        SettingsTab::System => (
            [
                s(ROW_INFO),
                system_general_height(state, s),
                system_advanced_height(state, s),
            ],
            3,
        ),
    };
    let mut total = s(HEADER_H) + s(TABS_H) + s(FOOTER_H) + s(BODY_PAD) + s(BODY_PAD);
    for h in cards {
        total += h;
    }
    total += s(CARD_GAP) * (count - 1);
    total
}

impl<S: Fn(i32) -> i32> AddonCtx<'_, S> {
    fn card(&self, canvas: &mut PopupCanvas<'_>, top: i32, bottom: i32) {
        canvas.draw_round_box(
            &RECT {
                left: (self.s)(8),
                top,
                right: self.w - (self.s)(8),
                bottom,
            },
            (self.s)(8) as f32,
            self.theme.card_hover,
            Some(self.theme.card_border),
        );
    }

    fn short_file_name(path: &str, fallback: &str) -> String {
        let trimmed = path.trim();
        std::path::Path::new(trimmed)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(fallback)
            .to_owned()
    }

    fn divider(&self, canvas: &mut PopupCanvas<'_>, y: i32) {
        canvas.fill_rect(
            &RECT {
                left: self.pad_x,
                top: y,
                right: self.w - self.pad_x,
                bottom: y + 1,
            },
            self.theme.divider,
        );
    }

    unsafe fn text_width(
        &self,
        canvas: &mut PopupCanvas<'_>,
        font: HFONT,
        text: &str,
    ) -> Option<i32> {
        let wide = to_wide(text);
        unsafe {
            let old = SelectObject(canvas.hdc(), font);
            let mut size: SIZE = zeroed();
            let ok = GetTextExtentPoint32W(
                canvas.hdc(),
                wide.as_ptr(),
                (wide.len() - 1) as i32,
                &mut size,
            ) != 0;
            SelectObject(canvas.hdc(), old);
            ok.then_some(size.cx)
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn toggle_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        label: &str,
        is_on: bool,
        cmd: u32,
        divider: bool,
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(ROW_TOGGLE);
        if divider {
            self.divider(canvas, y);
        }
        let row_rc = RECT {
            left: 0,
            top: y,
            right: self.w,
            bottom: y + h,
        };
        let enabled = cmd != 0;
        let hov = if enabled {
            self.hover_blend
                .amount(HoverTarget::SettingItem(push_addon_hit(
                    hits, row_rc, cmd, false,
                )))
        } else {
            0.0
        };
        if enabled && hov > 0.004 {
            canvas.draw_round_box(
                &RECT {
                    left: s(11),
                    top: y + s(1),
                    right: self.w - s(11),
                    bottom: y + h - s(1),
                },
                s(6) as f32,
                blend_color(theme.card_hover, theme.btn_hover, hov),
                None,
            );
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y,
                right: self.w - s(56) - s(8),
                bottom: y + h,
            };
            draw_text(
                canvas.hdc(),
                label,
                &mut l_rc,
                if enabled {
                    theme.text_primary
                } else {
                    theme.text_muted
                },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        let sw_rc = RECT {
            left: self.w - s(56),
            top: y + s(8),
            right: self.w - s(16),
            bottom: y + s(28),
        };
        if enabled {
            draw_fluent_toggle(canvas, &sw_rc, is_on, hov, theme, s);
        } else {
            canvas.draw_round_box(&sw_rc, s(10) as f32, theme.pill_bg, Some(theme.card_border));
            let cx = if is_on {
                (sw_rc.right - s(10)) as f32
            } else {
                (sw_rc.left + s(10)) as f32
            };
            canvas.fill_circle(
                cx,
                (sw_rc.top + sw_rc.bottom) as f32 * 0.5,
                s(6) as f32,
                theme.text_muted,
            );
        }
        y + h
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn pill_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        label: &str,
        divider: bool,
        pills: &[(u32, bool, &str, i32)],
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(ROW_PILL);
        if divider {
            self.divider(canvas, y);
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_pill);
            let mut rx = self.w - self.pad_x;
            let mut first_left = rx;
            for &(cmd, active, lbl, legacy_w) in pills {
                let width = self
                    .text_width(canvas, self.font_pill, lbl)
                    .map_or(s(legacy_w), |tw| s(legacy_w).max(tw + s(16)));
                let pr = RECT {
                    left: rx - width,
                    top: y + s(7),
                    right: rx,
                    bottom: y + s(33),
                };
                let idx = push_addon_hit(hits, pr, cmd, false);
                draw_pill_btn(
                    canvas,
                    &pr,
                    lbl,
                    active,
                    self.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
                first_left = pr.left;
                rx = pr.left - s(4);
            }
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y,
                right: (first_left - s(8)).max(self.pad_x + s(24)),
                bottom: y + h,
            };
            draw_text(
                canvas.hdc(),
                label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        y + h
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn toggle_pct_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        label: &str,
        is_on: bool,
        toggle_cmd: u32,
        selected: u8,
        divider: bool,
        pills: &[(u32, u8, i32)],
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(ROW_ACTION);
        if divider {
            self.divider(canvas, y);
        }
        let sw_rc = RECT {
            left: self.w - s(56),
            top: y + s(10),
            right: self.w - s(16),
            bottom: y + s(30),
        };
        let sw_idx = push_addon_hit(hits, sw_rc, toggle_cmd, false);
        let sw_hov = self.hover_blend.amount(HoverTarget::SettingItem(sw_idx));
        draw_fluent_toggle(canvas, &sw_rc, is_on, sw_hov, theme, s);
        unsafe {
            SelectObject(canvas.hdc(), self.font_pill);
            let mut rx = sw_rc.left - s(8);
            let mut first_left = rx;
            for &(cmd, val, width) in pills {
                let pr = RECT {
                    left: rx - s(width),
                    top: y + s(8),
                    right: rx,
                    bottom: y + s(32),
                };
                let idx = push_addon_hit(hits, pr, cmd, false);
                draw_pill_btn(
                    canvas,
                    &pr,
                    &format_percent(val),
                    selected == val,
                    self.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
                first_left = pr.left;
                rx = pr.left - s(4);
            }
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y,
                right: (first_left - s(8)).max(self.pad_x + s(24)),
                bottom: y + h,
            };
            draw_text(
                canvas.hdc(),
                label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        y + h
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn action_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        label: &str,
        divider: bool,
        buttons: &[(u32, &str, i32, bool)],
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(ROW_ACTION);
        if divider {
            self.divider(canvas, y);
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_pill);
            let mut rx = self.w - self.pad_x;
            let mut leftmost = rx;
            for &(cmd, lbl, legacy_w, hides_popup) in buttons {
                let width = self
                    .text_width(canvas, self.font_pill, lbl)
                    .map_or(s(legacy_w), |tw| s(legacy_w).max(tw + s(24)));
                let br = RECT {
                    left: rx - width,
                    top: y + s(6),
                    right: rx,
                    bottom: y + s(34),
                };
                let idx = push_addon_hit(hits, br, cmd, hides_popup);
                draw_pill_btn(
                    canvas,
                    &br,
                    lbl,
                    false,
                    self.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
                leftmost = br.left;
                rx = br.left - s(6);
            }
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y,
                right: (leftmost - s(8)).max(self.pad_x),
                bottom: y + h,
            };
            draw_text(
                canvas.hdc(),
                label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        y + h
    }

    unsafe fn expander_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        expanded: bool,
        cmd: u32,
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(ROW_EXPANDER);
        let row_rc = RECT {
            left: 0,
            top: y,
            right: self.w,
            bottom: y + h,
        };
        let idx = push_addon_hit(hits, row_rc, cmd, false);
        let hov = self.hover_blend.amount(HoverTarget::SettingItem(idx));
        if hov > 0.004 {
            canvas.draw_round_box(
                &RECT {
                    left: s(11),
                    top: y + s(1),
                    right: self.w - s(11),
                    bottom: y + h - s(1),
                },
                s(6) as f32,
                blend_color(theme.card_hover, theme.btn_hover, hov),
                None,
            );
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_title);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y,
                right: self.w - self.pad_x - s(28),
                bottom: y + h,
            };
            draw_text(
                canvas.hdc(),
                self.s_tr.advanced_label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        draw_chrome_icon(
            canvas,
            (self.w - s(24)) as f32,
            (y + h / 2) as f32,
            s(120) as f32 / 100.0,
            if expanded {
                ChromeIcon::ChevronUp
            } else {
                ChromeIcon::ChevronDown
            },
            blend_color(theme.text_secondary, theme.text_primary, hov),
        );
        y + h
    }

    unsafe fn info_card(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        title: &str,
        body: &str,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(ROW_INFO);
        self.card(canvas, y, y + h);
        draw_chrome_icon(
            canvas,
            (s(16) + s(8)) as f32,
            (y + s(12) + s(8)) as f32,
            s(135) as f32 / 100.0,
            ChromeIcon::Info,
            theme.text_secondary,
        );
        unsafe {
            SelectObject(canvas.hdc(), self.font_pill);
            let mut t_rc = RECT {
                left: s(38),
                top: y + s(10),
                right: self.w - s(16),
                bottom: y + s(26),
            };
            draw_text(
                canvas.hdc(),
                title,
                &mut t_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(canvas.hdc(), self.font_caption);
            let mut b_rc = RECT {
                left: s(38),
                top: y + s(28),
                right: self.w - s(16),
                bottom: y + s(62),
            };
            draw_text(
                canvas.hdc(),
                body,
                &mut b_rc,
                theme.text_secondary,
                DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
            );
        }
        y + h
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn info_card_toggle(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        title: &str,
        body: &str,
        is_on: bool,
        cmd: u32,
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(ROW_INFO);
        self.card(canvas, y, y + h);
        let hit_rc = RECT {
            left: s(8),
            top: y,
            right: self.w - s(8),
            bottom: y + h,
        };
        let idx = push_addon_hit(hits, hit_rc, cmd, false);
        let hov = self.hover_blend.amount(HoverTarget::SettingItem(idx));
        let sw_rc = RECT {
            left: self.w - s(56),
            top: y + s(9),
            right: self.w - s(16),
            bottom: y + s(29),
        };
        draw_fluent_toggle(canvas, &sw_rc, is_on, hov, theme, s);
        draw_chrome_icon(
            canvas,
            (s(16) + s(8)) as f32,
            (y + s(12) + s(8)) as f32,
            s(135) as f32 / 100.0,
            ChromeIcon::Info,
            theme.text_secondary,
        );
        unsafe {
            SelectObject(canvas.hdc(), self.font_pill);
            let mut t_rc = RECT {
                left: s(38),
                top: y + s(10),
                right: self.w - s(64),
                bottom: y + s(26),
            };
            draw_text(
                canvas.hdc(),
                title,
                &mut t_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(canvas.hdc(), self.font_caption);
            let mut b_rc = RECT {
                left: s(38),
                top: y + s(28),
                right: self.w - s(16),
                bottom: y + s(62),
            };
            draw_text(
                canvas.hdc(),
                body,
                &mut b_rc,
                theme.text_secondary,
                DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
            );
        }
        y + h
    }

    unsafe fn caption_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        text: &str,
        divider: bool,
    ) -> i32 {
        let s = self.s;
        if divider {
            self.divider(canvas, y);
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_caption);
            let mut rc = RECT {
                left: self.pad_x,
                top: y,
                right: self.w - self.pad_x,
                bottom: y + s(ROW_CAPTION),
            };
            draw_text(
                canvas.hdc(),
                text,
                &mut rc,
                self.theme.text_muted,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        y + s(ROW_CAPTION)
    }

    unsafe fn material_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        effective: crate::addon_look::Material,
        divider: bool,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        if divider {
            self.divider(canvas, y);
        }
        let value = match material_value_key(effective) {
            "glass" => self.s_tr.addon_material_glass,
            "acrylic" => self.s_tr.addon_material_acrylic,
            "mica" => self.s_tr.addon_material_mica,
            "mica_alt" => self.s_tr.addon_material_mica_alt,
            _ => self.s_tr.addon_material_solid,
        };
        unsafe {
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y,
                right: self.w - self.pad_x - s(110),
                bottom: y + s(ROW_MATERIAL),
            };
            draw_text(
                canvas.hdc(),
                self.s_tr.addon_material_label,
                &mut l_rc,
                theme.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(canvas.hdc(), self.font_pill);
            let mut v_rc = RECT {
                left: self.w - self.pad_x - s(110),
                top: y,
                right: self.w - self.pad_x,
                bottom: y + s(ROW_MATERIAL),
            };
            draw_text(
                canvas.hdc(),
                value,
                &mut v_rc,
                theme.text_primary,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        y + s(ROW_MATERIAL)
    }

    unsafe fn style_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        state: &mut PopupState,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(ROW_STYLE);
        unsafe {
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y + s(8),
                right: s(96),
                bottom: y + s(34),
            };
            draw_text(
                canvas.hdc(),
                self.s_tr.style_label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(canvas.hdc(), self.font_pill);
            let gap = s(6);
            let grid_left = s(104);
            let grid_right = self.w - self.pad_x;
            let bw = ((grid_right - grid_left - 2 * gap) / 3).max(s(24));
            let items = [
                (CMD_STYLE_FULL, TaskbarStyle::Full, self.s_tr.style_full),
                (
                    CMD_STYLE_COMPACT,
                    TaskbarStyle::Compact,
                    self.s_tr.style_compact,
                ),
                (
                    CMD_STYLE_PERCENT,
                    TaskbarStyle::PercentOnly,
                    self.s_tr.style_percent,
                ),
                (CMD_STYLE_RING, TaskbarStyle::Ring, self.s_tr.style_ring),
                (
                    CMD_STYLE_STACKED,
                    TaskbarStyle::Stacked,
                    self.s_tr.style_stacked,
                ),
                (CMD_STYLE_BAR, TaskbarStyle::Bar, self.s_tr.style_bar),
            ];
            for (slot, (cmd, style, lbl)) in items.into_iter().enumerate() {
                let col = (slot % 3) as i32;
                let row = (slot / 3) as i32;
                let left = grid_left + col * (bw + gap);
                let top = y + s(8) + row * s(32);
                let pr = RECT {
                    left,
                    top,
                    right: left + bw,
                    bottom: top + s(26),
                };
                let idx = push_addon_hit(&mut state.setting_hits, pr, cmd, false);
                draw_pill_btn(
                    canvas,
                    &pr,
                    lbl,
                    state.config.taskbar_style == style,
                    self.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
            }
        }
        y + h
    }

    unsafe fn monitor_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        state: &mut PopupState,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let rows = monitor_rows(state);
        let h = s(8 + 34 * rows);
        let mcount = state
            .monitor_count
            .min((CMD_MONITOR_MAX - CMD_MONITOR_BASE + 1) as usize);
        unsafe {
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y + s(8),
                right: s(96),
                bottom: y + s(36),
            };
            draw_text(
                canvas.hdc(),
                self.s_tr.monitor_label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(canvas.hdc(), self.font_pill);
            let gap = s(6);
            let grid_left = s(104);
            let grid_right = self.w - self.pad_x;
            let bw = ((grid_right - grid_left - 3 * gap) / 4).max(s(20));
            let total = mcount + 1;
            for slot in 0..total {
                let col = (slot % 4) as i32;
                let row = (slot / 4) as i32;
                let left = grid_left + col * (bw + gap);
                let top = y + s(8) + row * s(34);
                let pr = RECT {
                    left,
                    top,
                    right: left + bw,
                    bottom: top + s(28),
                };
                let (cmd, lbl, active) = if slot == 0 {
                    (
                        CMD_MONITOR_ALL,
                        self.s_tr.monitor_all.to_owned(),
                        state.config.taskbar_monitor == crate::config::TASKBAR_MONITOR_ALL,
                    )
                } else {
                    let m = slot - 1;
                    let lbl = if m == 0 && bw >= s(52) {
                        self.s_tr.monitor_primary.to_owned()
                    } else {
                        (m + 1).to_string()
                    };
                    (
                        CMD_MONITOR_BASE + m as u32,
                        lbl,
                        state.config.taskbar_monitor as usize == m,
                    )
                };
                let idx = push_addon_hit(&mut state.setting_hits, pr, cmd, false);
                draw_pill_btn(
                    canvas,
                    &pr,
                    &lbl,
                    active,
                    self.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
            }
        }
        y + h
    }

    unsafe fn providers_block(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y: i32,
        state: &mut PopupState,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        self.divider(canvas, y);
        unsafe {
            SelectObject(canvas.hdc(), self.font_pill);
            let mut p_lbl = RECT {
                left: self.pad_x,
                top: y + s(10),
                right: self.w - self.pad_x,
                bottom: y + s(26),
            };
            draw_text(
                canvas.hdc(),
                self.s_tr.providers_label,
                &mut p_lbl,
                theme.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let cols = 4i32;
            let gap = s(6);
            let grid_left = self.pad_x;
            let grid_right = self.w - self.pad_x;
            let bw = ((grid_right - grid_left - gap * (cols - 1)) / cols).max(s(24));
            for (i, (key, label)) in crate::config::PROVIDER_GROUPS.iter().enumerate() {
                let col = i as i32 % cols;
                let row = i as i32 / cols;
                let left = grid_left + col * (bw + gap);
                let top = y + s(32) + row * s(34);
                let pr = RECT {
                    left,
                    top,
                    right: left + bw,
                    bottom: top + s(28),
                };
                let cmd = CMD_TOGGLE_PROVIDER_BASE + i as u32;
                let idx = push_addon_hit(&mut state.setting_hits, pr, cmd, false);
                let enabled = !state.config.disabled_providers.contains(*key);
                let chip_label = if *key == "controllers" {
                    device_kind_label(DeviceKind::Gamepad)
                } else {
                    *label
                };
                draw_pill_btn(
                    canvas,
                    &pr,
                    chip_label,
                    enabled,
                    self.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
            }
        }
        y + s(BLOCK_PROVIDERS)
    }
}

pub(super) unsafe fn paint_settings_view_addon(
    canvas: &mut PopupCanvas<'_>,
    w: i32,
    h: i32,
    s: &impl Fn(i32) -> i32,
    theme: &ThemeColors,
    state: &mut PopupState,
) -> i32 {
    unsafe {
        let ui_font = ui_font_face(theme, &state.config.ui_font);
        let font_title = create_ui_font(&ui_font, s(14), FW_SEMIBOLD as i32);
        let font_row = create_ui_font(&ui_font, s(14), FW_NORMAL as i32);
        let font_pill = create_ui_font(&ui_font, s(12), FW_SEMIBOLD as i32);
        let font_caption = create_ui_font(&ui_font, s(12), FW_NORMAL as i32);

        let s_tr = tr();
        let hover_blend = state.hover_blend();
        let pad_x = s(16);
        let header_h = s(HEADER_H);

        // Header: 32x32 rounded back button, title, muted version.
        let bbtn = RECT {
            left: s(12),
            top: s(7),
            right: s(44),
            bottom: s(39),
        };
        state.back_rect = bbtn;
        let b_hov = hover_blend.amount(HoverTarget::BackBtn);
        canvas.draw_round_box(
            &bbtn,
            s(6) as f32,
            blend_color(theme.card_hover, theme.btn_hover, b_hov),
            Some(theme.card_border),
        );
        draw_chrome_icon(
            canvas,
            (bbtn.left + bbtn.right) as f32 * 0.5,
            (bbtn.top + bbtn.bottom) as f32 * 0.5,
            s(135) as f32 / 100.0,
            ChromeIcon::Back,
            blend_color(theme.text_secondary, theme.text_primary, b_hov),
        );
        let old_font = SelectObject(canvas.hdc(), font_title);
        let mut t_rc = RECT {
            left: s(50),
            top: s(9),
            right: w - s(70),
            bottom: s(37),
        };
        draw_text(
            canvas.hdc(),
            s_tr.settings_title,
            &mut t_rc,
            theme.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        SelectObject(canvas.hdc(), font_caption);
        let mut v_rc = RECT {
            left: w - s(84),
            top: s(9),
            right: w - s(16),
            bottom: s(37),
        };
        draw_text(
            canvas.hdc(),
            concat!("v", env!("CARGO_PKG_VERSION")),
            &mut v_rc,
            theme.text_muted,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );

        // Segmented tab control (strip y 46..90).
        state.setting_hits.clear();
        let strip_top = header_h;
        let strip_bottom = strip_top + s(TABS_H);
        let track = RECT {
            left: pad_x,
            top: strip_top + s(6),
            right: w - pad_x,
            bottom: strip_bottom - s(6),
        };
        canvas.draw_round_box(
            &track,
            s(8) as f32,
            theme.card_hover,
            Some(theme.card_border),
        );
        let inner_pad = s(3);
        let gap = s(2);
        let seg_w = (track.right - track.left - inner_pad * 2 - gap * 2) / 3;
        for (i, (tab, lbl)) in [
            (SettingsTab::Appearance, s_tr.tab_appearance),
            (SettingsTab::Notifications, s_tr.tab_notifications),
            (SettingsTab::System, s_tr.tab_system),
        ]
        .into_iter()
        .enumerate()
        {
            let column_left = (i as i32) * w / 3;
            let column_right = if i == 2 { w } else { (i as i32 + 1) * w / 3 };
            state.tab_rects[i] = RECT {
                left: column_left,
                top: strip_top,
                right: column_right,
                bottom: strip_bottom,
            };
            let seg = RECT {
                left: track.left + inner_pad + i as i32 * (seg_w + gap),
                top: track.top + inner_pad,
                right: track.left + inner_pad + i as i32 * (seg_w + gap) + seg_w,
                bottom: track.bottom - inner_pad,
            };
            let active = state.settings_tab == tab;
            let hov = hover_blend.amount(HoverTarget::SettingsTab(tab));
            if active {
                canvas.draw_round_box(&seg, s(6) as f32, theme.pill_active_bg, Some(theme.accent));
            } else if hov > 0.004 {
                canvas.draw_round_box(
                    &seg,
                    s(6) as f32,
                    blend_color(theme.card_hover, theme.btn_hover, hov),
                    None,
                );
            }
            SelectObject(canvas.hdc(), font_pill);
            let mut txt_rc = seg;
            draw_text(
                canvas.hdc(),
                lbl,
                &mut txt_rc,
                if active {
                    theme.pill_active_fg
                } else {
                    blend_color(theme.text_secondary, theme.text_primary, hov)
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }

        // Body wash + clipping. `strip_bottom` is the sum of the separately
        // scaled header and tab heights, matching what was painted above.
        let body_top = strip_bottom;
        let body_bottom = (h - s(FOOTER_H)).max(body_top);
        canvas.fill_rect(
            &RECT {
                left: 0,
                top: body_top,
                right: w,
                bottom: body_bottom,
            },
            theme.card_bg,
        );
        state.max_scroll_y = (settings_content_height_addon(state, s) - h).max(0);
        state.scroll_y = state.scroll_y.clamp(0, state.max_scroll_y);
        let saved_dc = SaveDC(canvas.hdc());
        IntersectClipRect(canvas.hdc(), 0, body_top, w, body_bottom);
        let prev_clip = canvas.clip_rect();
        canvas.set_clip(RECT {
            left: 0,
            top: body_top,
            right: w,
            bottom: body_bottom,
        });

        let ctx = AddonCtx {
            w,
            pad_x,
            font_title,
            font_row,
            font_pill,
            font_caption,
            s_tr,
            hover_blend: &hover_blend,
            theme,
            s,
        };
        let mut y = body_top + s(BODY_PAD) - state.scroll_y;
        let content_bottom = match state.settings_tab {
            SettingsTab::Appearance => paint_appearance_addon(&ctx, canvas, state, y),
            SettingsTab::Notifications => paint_notifications_addon(&ctx, canvas, state, y),
            SettingsTab::System => paint_system_addon(&ctx, canvas, state, y),
        };
        y = content_bottom;

        let total_content_h = (y + state.scroll_y - body_top).max(1);
        if state.max_scroll_y > 0 {
            let track_top = body_top + s(6);
            let track_bot = (body_bottom - s(6)).max(track_top + s(24));
            let track_h = (track_bot - track_top).max(s(24));
            let viewport_h = (body_bottom - body_top).max(1);
            let thumb_h = ((viewport_h as f32 / total_content_h as f32) * track_h as f32)
                .round()
                .clamp(s(20) as f32, track_h as f32) as i32;
            let travel = (track_h - thumb_h).max(1);
            let thumb_y = track_top
                + ((state.scroll_y as f32 / state.max_scroll_y as f32) * travel as f32).round()
                    as i32;
            canvas.draw_round_box(
                &RECT {
                    left: w - s(7),
                    top: thumb_y,
                    right: w - s(2),
                    bottom: thumb_y + thumb_h,
                },
                (s(5) as f32) * 0.5,
                theme.text_muted,
                None,
            );
        }
        canvas.restore_clip(prev_clip);
        RestoreDC(canvas.hdc(), saved_dc);
        for hit in &mut state.setting_hits {
            hit.rect.top = hit.rect.top.max(body_top);
            hit.rect.bottom = hit.rect.bottom.min(body_bottom);
        }

        // Footer: divider + Report Device only (updates follow RustyFiles).
        canvas.fill_rect(
            &RECT {
                left: 0,
                top: h - s(FOOTER_H),
                right: w,
                bottom: h - s(FOOTER_H) + 1,
            },
            theme.divider,
        );
        SelectObject(canvas.hdc(), font_row);
        let rep_label = s_tr.btn_report_device;
        let text_w = ctx
            .text_width(canvas, font_row, rep_label)
            .unwrap_or(s(112));
        let bw = s(112).max(text_w + s(28)).min(w - pad_x * 2);
        let rep_btn = RECT {
            left: pad_x,
            top: h - s(40),
            right: pad_x + bw,
            bottom: h - s(8),
        };
        let idx = push_addon_hit(&mut state.setting_hits, rep_btn, CMD_REPORT_DEVICE, true);
        let hov = hover_blend.amount(HoverTarget::SettingItem(idx));
        canvas.draw_round_box(
            &rep_btn,
            s(6) as f32,
            blend_color(theme.pill_bg, theme.btn_hover, hov),
            Some(theme.card_border),
        );
        let mut rep_rc = rep_btn;
        draw_text(
            canvas.hdc(),
            rep_label,
            &mut rep_rc,
            theme.text_primary,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        SelectObject(canvas.hdc(), old_font);
        DeleteObject(font_title);
        DeleteObject(font_row);
        DeleteObject(font_pill);
        DeleteObject(font_caption);
        content_bottom + state.scroll_y
    }
}

unsafe fn paint_appearance_addon<S: Fn(i32) -> i32>(
    ctx: &AddonCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let s_tr = ctx.s_tr;
    let theme = ctx.theme;

    // Card 1: follows RustyFiles note + one-click opt-out switch.
    let follow_on = state.config.follow_rustyfiles_look;
    y = unsafe {
        ctx.info_card_toggle(
            canvas,
            y,
            s_tr.addon_follows_rustyfiles,
            s_tr.addon_follows_rustyfiles_body,
            follow_on,
            CMD_TOGGLE_ADDON_LOOK,
            &mut state.setting_hits,
        )
    };
    y += (ctx.s)(CARD_GAP);

    // Card 2: taskbar widget.
    let widget_h = widget_card_height(state, ctx.s);
    let card_top = y;
    ctx.card(canvas, card_top, card_top + widget_h);
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.menu_taskbar_bar,
            state.config.show_taskbar_bar,
            CMD_TOGGLE_BAR,
            false,
            &mut state.setting_hits,
        )
    };
    y = unsafe { ctx.style_row(canvas, y, state) };
    if state.config.taskbar_style == TaskbarStyle::Ring {
        y = unsafe {
            ctx.toggle_row(
                canvas,
                y,
                s_tr.thin_ring_label,
                state.config.thin_ring_bar,
                CMD_TOGGLE_THIN_RING,
                true,
                &mut state.setting_hits,
            )
        };
    }
    y = unsafe {
        ctx.pill_row(
            canvas,
            y,
            s_tr.scale_label,
            true,
            &[
                (
                    CMD_SCALE_LARGE,
                    state.config.taskbar_scale == TaskbarScale::Large,
                    s_tr.scale_large,
                    56,
                ),
                (
                    CMD_SCALE_NORMAL,
                    state.config.taskbar_scale == TaskbarScale::Normal,
                    s_tr.scale_normal,
                    56,
                ),
                (
                    CMD_SCALE_SMALL,
                    state.config.taskbar_scale == TaskbarScale::Small,
                    s_tr.scale_small,
                    56,
                ),
            ],
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.pill_row(
            canvas,
            y,
            s_tr.spacing_label,
            true,
            &[
                (
                    CMD_SPACING_WIDE,
                    state.config.taskbar_spacing == TaskbarSpacing::Wide,
                    s_tr.spacing_wide,
                    56,
                ),
                (
                    CMD_SPACING_NORMAL,
                    state.config.taskbar_spacing == TaskbarSpacing::Normal,
                    s_tr.spacing_normal,
                    56,
                ),
                (
                    CMD_SPACING_TIGHT,
                    state.config.taskbar_spacing == TaskbarSpacing::Tight,
                    s_tr.spacing_tight,
                    56,
                ),
            ],
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.pill_row(
            canvas,
            y,
            s_tr.pos_label,
            true,
            &[
                (
                    CMD_POS_RIGHT,
                    state.config.taskbar_floating.is_none()
                        && state.config.taskbar_position == TaskbarPosition::Right,
                    s_tr.pos_right,
                    62,
                ),
                (
                    CMD_POS_LEFT,
                    state.config.taskbar_floating.is_none()
                        && state.config.taskbar_position == TaskbarPosition::Left,
                    s_tr.pos_left,
                    62,
                ),
            ],
            &mut state.setting_hits,
        )
    };
    if state.monitor_count > 1 && state.config.taskbar_floating.is_none() {
        ctx.divider(canvas, y);
        y = unsafe { ctx.monitor_row(canvas, y, state) };
        if state.config.taskbar_monitor == crate::config::TASKBAR_MONITOR_ALL {
            y = unsafe {
                ctx.toggle_row(
                    canvas,
                    y,
                    s_tr.match_primary_size,
                    state.config.match_primary_size,
                    crate::tray::CMD_TOGGLE_MATCH_PRIMARY_SIZE,
                    true,
                    &mut state.setting_hits,
                )
            };
        }
    }
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.allow_dragging_label,
            state.config.taskbar_draggable,
            crate::tray::CMD_TOGGLE_TASKBAR_DRAGGABLE,
            true,
            &mut state.setting_hits,
        )
    };
    let _ = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.show_floating_over_fullscreen_label,
            state.config.taskbar_show_over_fullscreen,
            crate::tray::CMD_TOGGLE_TASKBAR_SHOW_OVER_FULLSCREEN,
            true,
            &mut state.setting_hits,
        )
    };
    let _ = y;
    y = card_top + widget_h + (ctx.s)(CARD_GAP);

    // Card 3: advanced.
    let adv_h = appearance_advanced_height(state, ctx.s);
    let adv_top = y;
    ctx.card(canvas, adv_top, adv_top + adv_h);
    y = unsafe {
        ctx.expander_row(
            canvas,
            y,
            state.appearance_advanced,
            CMD_LOCAL_TOGGLE_APPEARANCE_ADV,
            &mut state.setting_hits,
        )
    };
    if !state.appearance_advanced {
        return adv_top + adv_h + (ctx.s)(BODY_PAD);
    }
    y = unsafe {
        ctx.pill_row(
            canvas,
            y,
            s_tr.taskbar_tone_label,
            true,
            &[
                (
                    CMD_TONE_BLACK,
                    state.config.taskbar_tone == TaskbarTone::Black,
                    s_tr.tone_black,
                    64,
                ),
                (
                    CMD_TONE_WHITE,
                    state.config.taskbar_tone == TaskbarTone::White,
                    s_tr.tone_white,
                    64,
                ),
                (
                    CMD_TONE_AUTO,
                    state.config.taskbar_tone == TaskbarTone::Auto,
                    s_tr.theme_auto,
                    64,
                ),
            ],
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.pill_row(
            canvas,
            y,
            s_tr.animations_label,
            true,
            &[
                (
                    crate::tray::CMD_ANIM_OFF,
                    state.config.animations == AnimationPref::Off,
                    s_tr.animations_off,
                    53,
                ),
                (
                    crate::tray::CMD_ANIM_ON,
                    state.config.animations == AnimationPref::On,
                    s_tr.animations_on,
                    53,
                ),
                (
                    crate::tray::CMD_ANIM_SYSTEM,
                    state.config.animations == AnimationPref::System,
                    s_tr.animations_system,
                    53,
                ),
            ],
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.bar_pill_label,
            state.config.taskbar_pill_bg,
            CMD_TOGGLE_BAR_PILL,
            true,
            &mut state.setting_hits,
        )
    };
    let op_pct = crate::config::normalize_taskbar_opacity(state.config.taskbar_opacity_pct);
    let op50 = format_percent(50);
    let op75 = format_percent(75);
    let op100 = format_percent(100);
    y = unsafe {
        ctx.pill_row(
            canvas,
            y,
            s_tr.bar_opacity_label,
            true,
            &[
                (crate::tray::CMD_OPACITY_100, op_pct == 100, &op100, 50),
                (crate::tray::CMD_OPACITY_75, op_pct == 75, &op75, 50),
                (crate::tray::CMD_OPACITY_50, op_pct == 50, &op50, 50),
            ],
            &mut state.setting_hits,
        )
    };
    let effective = state
        .addon
        .as_ref()
        .map_or(crate::addon_look::Material::Solid, |a| a.effective);
    y = unsafe { ctx.material_row(canvas, y, effective, true) };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.monochrome_bar_label,
            state.config.monochrome_bar,
            CMD_TOGGLE_MONOCHROME,
            true,
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.brand_colors_label,
            state.config.brand_colors_bar,
            CMD_TOGGLE_BRAND_COLORS,
            true,
            &mut state.setting_hits,
        )
    };
    let (cy, cr) = (state.config.color_yellow_pct, state.config.color_red_pct);
    y = unsafe {
        ctx.pill_row(
            canvas,
            y,
            s_tr.color_levels_label,
            true,
            &[
                (
                    crate::tray::CMD_COLOR_LEVELS_60_30,
                    cy == 60 && cr == 30,
                    "60/30",
                    50,
                ),
                (
                    crate::tray::CMD_COLOR_LEVELS_50_20,
                    cy == 50 && cr == 20,
                    "50/20",
                    50,
                ),
                (
                    crate::tray::CMD_COLOR_LEVELS_40_15,
                    cy == 40 && cr == 15,
                    "40/15",
                    50,
                ),
            ],
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.menu_hide_tray_icons,
            state.config.hide_tray_icons,
            CMD_TOGGLE_HIDE_TRAY,
            true,
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.hide_sleeping_label,
            state.config.hide_sleeping_bar,
            CMD_TOGGLE_HIDE_SLEEPING,
            true,
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.hide_disconnected_label,
            state.config.hide_disconnected_bar,
            CMD_TOGGLE_HIDE_DISCONNECTED,
            true,
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.only_low_charging_bar_label,
            state.config.only_low_or_charging_bar,
            CMD_TOGGLE_ONLY_LOW_CHARGING_BAR,
            true,
            &mut state.setting_hits,
        )
    };
    if state.config.taskbar_floating.is_none() {
        let off = state.config.taskbar_offset_px;
        let cur_lbl = if off > 0 {
            format!("+{off}")
        } else {
            off.to_string()
        };
        y = unsafe {
            ctx.pill_row(
                canvas,
                y,
                s_tr.offset_label,
                true,
                &[
                    (CMD_OFFSET_P50, false, "+50", 34),
                    (CMD_OFFSET_P10, false, "+10", 34),
                    (CMD_OFFSET_0, off != 0, cur_lbl.as_str(), 44),
                    (CMD_OFFSET_M10, false, "-10", 34),
                    (CMD_OFFSET_M50, false, "-50", 34),
                ],
                &mut state.setting_hits,
            )
        };
    }
    let _ = theme;
    let _ = y;
    adv_top + adv_h + (ctx.s)(BODY_PAD)
}

unsafe fn paint_notifications_addon<S: Fn(i32) -> i32>(
    ctx: &AddonCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let s_tr = ctx.s_tr;

    // Card 1: alerts.
    let alerts_h = notifications_alerts_height(ctx.s);
    let alerts_top = y;
    ctx.card(canvas, alerts_top, alerts_top + alerts_h);
    y = unsafe {
        ctx.toggle_pct_row(
            canvas,
            y,
            s_tr.menu_low_notify_root,
            state.config.low_battery_notify,
            CMD_TOGGLE_NOTIFY,
            state.config.low_battery_threshold,
            false,
            &[
                (CMD_LOW_THRESH_30, 30, 32),
                (CMD_LOW_THRESH_20, 20, 32),
                (CMD_LOW_THRESH_15, 15, 32),
                (CMD_LOW_THRESH_10, 10, 32),
            ],
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_pct_row(
            canvas,
            y,
            s_tr.full_notify_label,
            state.config.full_battery_notify,
            CMD_TOGGLE_FULL_NOTIFY,
            state.config.full_battery_target,
            true,
            &[
                (CMD_FULL_TARGET_100, 100, 38),
                (CMD_FULL_TARGET_90, 90, 32),
                (CMD_FULL_TARGET_80, 80, 32),
            ],
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.quiet_games_label,
            state.config.quiet_in_games,
            CMD_TOGGLE_QUIET_GAMES,
            true,
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.low_sound_label,
            state.config.low_battery_sound,
            CMD_TOGGLE_SOUND,
            true,
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.repeat_critical_label,
            state.config.repeat_critical_notify,
            CMD_TOGGLE_REPEAT_CRITICAL,
            true,
            &mut state.setting_hits,
        )
    };
    let _ = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.connect_notify_label,
            state.config.connect_notify,
            CMD_TOGGLE_CONNECT_NOTIFY,
            true,
            &mut state.setting_hits,
        )
    };
    y = alerts_top + alerts_h + (ctx.s)(CARD_GAP);

    // Card 2: sound and low-battery action.
    let actions_h = notifications_actions_height(ctx.s);
    let actions_top = y;
    ctx.card(canvas, actions_top, actions_top + actions_h);
    let has_custom = !state.config.custom_sound_path.trim().is_empty();
    let sound_lbl = if has_custom {
        let fname = AddonCtx::<S>::short_file_name(&state.config.custom_sound_path, "custom.wav");
        format!("{}: {}", s_tr.custom_sound_label, fname)
    } else {
        format!("{}: {}", s_tr.custom_sound_label, s_tr.sound_default)
    };
    let sound_btns: &[(u32, &str, i32, bool)] = if has_custom {
        &[
            (CMD_CLEAR_SOUND, s_tr.btn_reset, 52, false),
            (CMD_PICK_SOUND, s_tr.btn_browse, 58, true),
            (CMD_TEST_NOTIFY, s_tr.btn_test, 56, false),
        ]
    } else {
        &[
            (CMD_PICK_SOUND, s_tr.btn_browse, 58, true),
            (CMD_TEST_NOTIFY, s_tr.btn_test, 56, false),
        ]
    };
    y = unsafe {
        ctx.action_row(
            canvas,
            y,
            &sound_lbl,
            false,
            sound_btns,
            &mut state.setting_hits,
        )
    };
    let has_cmd = !state.config.low_battery_command.trim().is_empty();
    let cmd_lbl = if has_cmd {
        let short = AddonCtx::<S>::short_file_name(&state.config.low_battery_command, "command");
        format!("{}: {}", s_tr.low_action_label, short)
    } else {
        format!("{}: {}", s_tr.low_action_label, s_tr.low_action_none)
    };
    let cmd_btns: &[(u32, &str, i32, bool)] = if has_cmd {
        &[
            (CMD_CLEAR_LOW_CMD, s_tr.btn_reset, 52, false),
            (CMD_PICK_LOW_CMD, s_tr.btn_browse, 58, true),
        ]
    } else {
        &[(CMD_PICK_LOW_CMD, s_tr.btn_browse, 58, true)]
    };
    y = unsafe { ctx.action_row(canvas, y, &cmd_lbl, true, cmd_btns, &mut state.setting_hits) };
    let _ = y;
    actions_top + actions_h + (ctx.s)(BODY_PAD)
}

unsafe fn paint_system_addon<S: Fn(i32) -> i32>(
    ctx: &AddonCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let s_tr = ctx.s_tr;

    // Card 1: language follows RustyFiles.
    y = unsafe {
        ctx.info_card(
            canvas,
            y,
            s_tr.addon_language_title,
            s_tr.addon_language_body,
        )
    };
    y += (ctx.s)(CARD_GAP);

    // Card 2: general.
    let general_h = system_general_height(state, ctx.s);
    let general_top = y;
    ctx.card(canvas, general_top, general_top + general_h);
    y = unsafe {
        ctx.pill_row(
            canvas,
            y,
            s_tr.menu_interval,
            false,
            &[
                (
                    CMD_INTERVAL_300,
                    state.config.poll_interval_secs == 300,
                    s_tr.interval_short_300,
                    INTERVAL_PILL_W,
                ),
                (
                    CMD_INTERVAL_180,
                    state.config.poll_interval_secs == 180,
                    s_tr.interval_short_180,
                    INTERVAL_PILL_W,
                ),
                (
                    CMD_INTERVAL_60,
                    state.config.poll_interval_secs == 60,
                    s_tr.interval_short_60,
                    INTERVAL_PILL_W,
                ),
                (
                    CMD_INTERVAL_30,
                    state.config.poll_interval_secs == 30,
                    s_tr.interval_short_30,
                    INTERVAL_PILL_W,
                ),
            ],
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.hotkey_label,
            state.hotkey_active,
            CMD_TOGGLE_HOTKEY,
            true,
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.menu_autostart,
            state.autostart_on,
            CMD_TOGGLE_AUTOSTART,
            true,
            &mut state.setting_hits,
        )
    };
    y = unsafe { ctx.caption_row(canvas, y, s_tr.addon_updates_by_rustyfiles, true) };
    if !state.config.hidden_devices.is_empty() {
        let hid_lbl = format!(
            "{}: {}",
            s_tr.hidden_devices_label,
            state.config.hidden_devices.len()
        );
        let _ = unsafe {
            ctx.action_row(
                canvas,
                y,
                &hid_lbl,
                true,
                &[(CMD_UNHIDE_ALL_DEVICES, s_tr.btn_show_all, 106, false)],
                &mut state.setting_hits,
            )
        };
    }
    y = general_top + general_h + (ctx.s)(CARD_GAP);

    // Card 3: advanced.
    let adv_h = system_advanced_height(state, ctx.s);
    let adv_top = y;
    ctx.card(canvas, adv_top, adv_top + adv_h);
    y = unsafe {
        ctx.expander_row(
            canvas,
            y,
            state.system_advanced,
            CMD_LOCAL_TOGGLE_SYSTEM_ADV,
            &mut state.setting_hits,
        )
    };
    if !state.system_advanced {
        return adv_top + adv_h + (ctx.s)(BODY_PAD);
    }
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.sys_battery_label,
            state.config.show_system_battery,
            CMD_TOGGLE_SYS_BATTERY,
            true,
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.export_json_label,
            state.config.export_status_json,
            CMD_TOGGLE_EXPORT_JSON,
            true,
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.action_row(
            canvas,
            y,
            s_tr.backup_label,
            true,
            &[
                (CMD_IMPORT_CONFIG, s_tr.btn_import, 68, true),
                (CMD_EXPORT_CONFIG, s_tr.btn_export, 68, true),
            ],
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.action_row(
            canvas,
            y,
            s_tr.history_export_label,
            true,
            &[(
                crate::tray::CMD_EXPORT_HISTORY_CSV,
                s_tr.btn_export,
                72,
                true,
            )],
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.toggle_row(
            canvas,
            y,
            s_tr.probe_unknown_label,
            state.config.probe_unknown_devices,
            CMD_TOGGLE_PROBE_UNKNOWN,
            true,
            &mut state.setting_hits,
        )
    };
    y = unsafe {
        ctx.pill_row(
            canvas,
            y,
            s_tr.bt_idle_label,
            true,
            &[
                (
                    CMD_BT_IDLE_60,
                    state.config.bt_idle_disconnect_mins == 60,
                    "60m",
                    36,
                ),
                (
                    CMD_BT_IDLE_30,
                    state.config.bt_idle_disconnect_mins == 30,
                    "30m",
                    36,
                ),
                (
                    CMD_BT_IDLE_15,
                    state.config.bt_idle_disconnect_mins == 15,
                    "15m",
                    36,
                ),
                (
                    CMD_BT_IDLE_0,
                    state.config.bt_idle_disconnect_mins == 0,
                    s_tr.bt_idle_off,
                    44,
                ),
            ],
            &mut state.setting_hits,
        )
    };
    y = unsafe { ctx.providers_block(canvas, y, state) };
    let _ = y;
    adv_top + adv_h + (ctx.s)(BODY_PAD)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addon_look::{Look, Material, ThemeKind};
    use crate::popup::palette::PaletteBase;
    use crate::popup::tests::state_fixture;
    use crate::tray::{
        CMD_COLOR_LEVELS_50_20, CMD_OPACITY_100, CMD_TOGGLE_TASKBAR_DRAGGABLE,
        CMD_TOGGLE_TASKBAR_SHOW_OVER_FULLSCREEN,
    };
    use std::ptr::null_mut;
    use windows_sys::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC};

    fn addon_state() -> super::super::AddonState {
        super::super::AddonState {
            look_generation: 1,
            requested: Material::Glass,
            effective: Material::Glass,
            dark: true,
            glass_attached: false,
            glass_shown: true,
            glass_failed: false,
            glass_timer_ms: 0,
            glass_look: None,
            dcomp_mode: false,
            presenter_retry_at: None,
        }
    }

    /// Paints at an effective DPI (96 = 100%, 84 = 87%, 89 = 93%, 108 = 112%,
    /// 120 = 125%, 144 = 150%, 168 = 175% at 96 DPI).
    fn paint_at_dpi(state: &mut PopupState, tab: SettingsTab, dpi: i32) -> (i32, i32) {
        state.settings_tab = tab;
        state.addon = Some(addon_state());
        let s = move |v: i32| ((v as f32) * dpi as f32 / 96.0).round() as i32;
        let height = settings_content_height_addon(state, &s);
        let width = s(368);
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            assert!(!dc.is_null());
            let theme = ThemeColors::for_addon_look(
                &Look::builtin(ThemeKind::Dark),
                PaletteBase::Solid,
                true,
            );
            let mut canvas = PopupCanvas::headless(dc);
            let bottom = paint_settings_view_addon(&mut canvas, width, height, &s, &theme, state);
            DeleteDC(dc);
            (bottom, height - s(FOOTER_H))
        }
    }

    #[test]
    fn addon_settings_heights_match_design_baselines() {
        let s = |v: i32| v;
        let mut state = state_fixture();
        state.settings_tab = SettingsTab::Appearance;
        assert_eq!(settings_content_height_addon(&state, &s), 582);

        state.settings_tab = SettingsTab::Notifications;
        assert_eq!(settings_content_height_addon(&state, &s), 470);

        state.settings_tab = SettingsTab::System;
        assert_eq!(settings_content_height_addon(&state, &s), 426);
        state.system_advanced = true;
        assert_eq!(settings_content_height_addon(&state, &s), 756);
        state.config.hidden_devices.insert("hid:1".into());
        assert_eq!(settings_content_height_addon(&state, &s), 796);
        state.system_advanced = false;
        assert_eq!(settings_content_height_addon(&state, &s), 466);

        let mut state = state_fixture();
        state.settings_tab = SettingsTab::Appearance;
        state.appearance_advanced = true;
        assert_eq!(settings_content_height_addon(&state, &s), 1070);

        let mut state = state_fixture();
        state.config.taskbar_style = TaskbarStyle::Ring;
        state.monitor_count = 2;
        state.config.taskbar_monitor = crate::config::TASKBAR_MONITOR_ALL;
        assert_eq!(settings_content_height_addon(&state, &s), 696);
        state.monitor_count = 4;
        assert_eq!(settings_content_height_addon(&state, &s), 730);

        let mut state = state_fixture();
        state.config.taskbar_floating = Some((0, 0));
        state.monitor_count = 4;
        assert_eq!(settings_content_height_addon(&state, &s), 582);
    }

    const EFFECTIVE_DPIS: [i32; 7] = [84, 89, 96, 108, 120, 144, 168];

    type Mutation = Box<dyn Fn(&mut PopupState)>;

    fn variants() -> Vec<Mutation> {
        let mut variants: Vec<Mutation> = Vec::new();
        variants.push(Box::new(|st| {
            st.settings_tab = SettingsTab::Appearance;
            st.appearance_advanced = true;
        }));
        variants.push(Box::new(|st| {
            st.settings_tab = SettingsTab::Appearance;
            st.config.taskbar_style = TaskbarStyle::Ring;
            st.monitor_count = 4;
            st.config.taskbar_monitor = crate::config::TASKBAR_MONITOR_ALL;
        }));
        variants.push(Box::new(|st| {
            st.settings_tab = SettingsTab::System;
            st.system_advanced = true;
            st.config.hidden_devices.insert("hid:1".into());
        }));
        variants.push(Box::new(|st| {
            st.settings_tab = SettingsTab::Appearance;
            st.config.taskbar_floating = Some((10, 20));
        }));
        variants
    }

    #[test]
    fn painted_bottom_matches_computed_height_at_all_tabs_and_scales() {
        for dpi in EFFECTIVE_DPIS {
            for tab in [
                SettingsTab::Appearance,
                SettingsTab::Notifications,
                SettingsTab::System,
            ] {
                let mut state = state_fixture();
                let (bottom, floor) = paint_at_dpi(&mut state, tab, dpi);
                assert_eq!(bottom, floor, "tab {tab:?} dpi {dpi}");
            }
        }
        // Advanced / ring / multi-monitor / hidden devices variants.
        for mutate in &variants() {
            for dpi in EFFECTIVE_DPIS {
                let mut state = state_fixture();
                mutate(&mut state);
                let tab = state.settings_tab;
                let (bottom, floor) = paint_at_dpi(&mut state, tab, dpi);
                assert_eq!(bottom, floor, "variant tab {tab:?} dpi {dpi}");
            }
        }
    }

    #[test]
    fn addon_card_heights_and_hits_fit_at_fractional_effective_dpis() {
        for dpi in EFFECTIVE_DPIS {
            let s = move |v: i32| ((v as f32) * dpi as f32 / 96.0).round() as i32;
            let ui = |v: i32| s(v);
            let mut states: Vec<(PopupState, SettingsTab)> = Vec::new();
            for tab in [
                SettingsTab::Appearance,
                SettingsTab::Notifications,
                SettingsTab::System,
            ] {
                let state = state_fixture();
                states.push((state, tab));
            }
            for mutate in &variants() {
                let mut state = state_fixture();
                mutate(&mut state);
                let tab = state.settings_tab;
                states.push((state, tab));
            }
            for (state, tab) in states {
                let heights: Vec<i32> = match tab {
                    SettingsTab::Appearance => vec![
                        s(ROW_INFO),
                        widget_card_height(&state, &s),
                        appearance_advanced_height(&state, &s),
                    ],
                    SettingsTab::Notifications => vec![
                        notifications_alerts_height(&s),
                        notifications_actions_height(&s),
                    ],
                    SettingsTab::System => vec![
                        s(ROW_INFO),
                        system_general_height(&state, &s),
                        system_advanced_height(&state, &s),
                    ],
                };
                let mut painted = state;
                let _ = paint_at_dpi(&mut painted, tab, dpi);
                // Card bounds use the same scaled heights the layout reserves.
                let mut top = ui(HEADER_H) + ui(TABS_H) + ui(BODY_PAD);
                let mut cards = Vec::new();
                for h in heights {
                    cards.push((top, top + h));
                    top += h + ui(CARD_GAP);
                }
                let w = ui(368);
                for hit in painted
                    .setting_hits
                    .iter()
                    .filter(|h| h.cmd_id != crate::tray::CMD_REPORT_DEVICE)
                {
                    let in_v = cards
                        .iter()
                        .any(|&(ct, cb)| hit.rect.top >= ct && hit.rect.bottom <= cb);
                    assert!(
                        in_v,
                        "hit ({},{},{},{}) cmd {} escapes its card at dpi {dpi} tab {tab:?} cards {cards:?}",
                        hit.rect.left, hit.rect.top, hit.rect.right, hit.rect.bottom, hit.cmd_id
                    );
                    assert!(hit.rect.left >= 0 && hit.rect.right <= w);
                }
            }
        }
    }

    #[test]
    fn addon_settings_hide_look_and_update_controls() {
        for tab in [
            SettingsTab::Appearance,
            SettingsTab::Notifications,
            SettingsTab::System,
        ] {
            let mut state = state_fixture();
            state.appearance_advanced = true;
            state.system_advanced = true;
            let _ = paint_at_dpi(&mut state, tab, 96);
            let cmds: Vec<u32> = state.setting_hits.iter().map(|h| h.cmd_id).collect();
            assert!(cmds.contains(&crate::tray::CMD_REPORT_DEVICE));
            assert!(
                state
                    .setting_hits
                    .iter()
                    .any(|h| { h.cmd_id == crate::tray::CMD_REPORT_DEVICE && h.hides_popup })
            );
            for forbidden in [
                crate::tray::CMD_THEME_AUTO,
                crate::tray::CMD_THEME_DARK,
                crate::tray::CMD_THEME_LIGHT,
                crate::tray::CMD_THEME_OLED,
                crate::tray::CMD_ACCENT_AUTO,
                crate::tray::CMD_ACCENT_CYAN,
                crate::tray::CMD_ACCENT_PURPLE,
                crate::tray::CMD_ACCENT_GREEN,
                crate::tray::CMD_ACCENT_ORANGE,
                crate::tray::CMD_ACCENT_ROSE,
                crate::tray::CMD_FONT_CHOOSE,
                crate::tray::CMD_LANG_AUTO,
                crate::tray::CMD_LANG_EN,
                crate::tray::CMD_LANG_RU,
                crate::tray::CMD_TOGGLE_GLASS,
                crate::tray::CMD_TOGGLE_AUTO_UPDATE,
                crate::tray::CMD_TOGGLE_AUTO_INSTALL,
                crate::tray::CMD_CHECK_UPDATES,
                crate::tray::CMD_OPEN_UPDATE,
            ] {
                assert!(
                    !cmds.contains(&forbidden),
                    "command {forbidden} must not be reachable in add-on tab {tab:?}"
                );
            }
            assert!(!cmds.iter().any(|&c| {
                (crate::tray::CMD_FONT_PRESET_BASE..=crate::tray::CMD_FONT_PRESET_MAX).contains(&c)
            }));
        }
    }

    #[test]
    fn addon_settings_keep_all_functional_controls() {
        let mut state = state_fixture();
        state.appearance_advanced = true;
        state.config.taskbar_style = TaskbarStyle::Ring;
        state.system_advanced = true;

        let _ = paint_at_dpi(&mut state, SettingsTab::Appearance, 96);
        let cmds: Vec<u32> = state.setting_hits.iter().map(|h| h.cmd_id).collect();
        for expected in [
            CMD_TOGGLE_BAR,
            CMD_TOGGLE_ADDON_LOOK,
            CMD_STYLE_FULL,
            CMD_TOGGLE_THIN_RING,
            CMD_SCALE_NORMAL,
            CMD_SPACING_NORMAL,
            CMD_POS_RIGHT,
            CMD_TOGGLE_TASKBAR_DRAGGABLE,
            CMD_TOGGLE_TASKBAR_SHOW_OVER_FULLSCREEN,
            CMD_LOCAL_TOGGLE_APPEARANCE_ADV,
            CMD_TOGGLE_BAR_PILL,
            CMD_OPACITY_100,
            CMD_TOGGLE_MONOCHROME,
            CMD_TOGGLE_BRAND_COLORS,
            CMD_COLOR_LEVELS_50_20,
            CMD_TOGGLE_HIDE_TRAY,
            CMD_TOGGLE_HIDE_SLEEPING,
            CMD_TOGGLE_HIDE_DISCONNECTED,
            CMD_TOGGLE_ONLY_LOW_CHARGING_BAR,
            CMD_OFFSET_0,
        ] {
            assert!(cmds.contains(&expected), "appearance misses {expected}");
        }

        let mut state = state_fixture();
        let _ = paint_at_dpi(&mut state, SettingsTab::Notifications, 96);
        let cmds: Vec<u32> = state.setting_hits.iter().map(|h| h.cmd_id).collect();
        for expected in [
            CMD_TOGGLE_NOTIFY,
            CMD_LOW_THRESH_20,
            CMD_TOGGLE_FULL_NOTIFY,
            CMD_FULL_TARGET_100,
            CMD_TOGGLE_QUIET_GAMES,
            CMD_TOGGLE_SOUND,
            CMD_TOGGLE_REPEAT_CRITICAL,
            CMD_TOGGLE_CONNECT_NOTIFY,
            CMD_PICK_SOUND,
            CMD_TEST_NOTIFY,
            CMD_PICK_LOW_CMD,
        ] {
            assert!(cmds.contains(&expected), "notifications misses {expected}");
        }

        let mut state = state_fixture();
        state.system_advanced = true;
        let _ = paint_at_dpi(&mut state, SettingsTab::System, 96);
        let cmds: Vec<u32> = state.setting_hits.iter().map(|h| h.cmd_id).collect();
        for expected in [
            CMD_INTERVAL_180,
            CMD_TOGGLE_HOTKEY,
            CMD_TOGGLE_AUTOSTART,
            CMD_LOCAL_TOGGLE_SYSTEM_ADV,
            CMD_TOGGLE_SYS_BATTERY,
            CMD_TOGGLE_EXPORT_JSON,
            CMD_IMPORT_CONFIG,
            CMD_EXPORT_CONFIG,
            crate::tray::CMD_EXPORT_HISTORY_CSV,
            CMD_TOGGLE_PROBE_UNKNOWN,
            CMD_BT_IDLE_15,
            CMD_TOGGLE_PROVIDER_BASE,
        ] {
            assert!(cmds.contains(&expected), "system misses {expected}");
        }
    }
}

use super::*;
use windows_sys::Win32::Graphics::Gdi::HFONT;

fn push_hit(hits: &mut Vec<HitBox>, rect: RECT, cmd_id: u32, hides_popup: bool) -> usize {
    let idx = hits.len();
    hits.push(HitBox {
        rect,
        cmd_id,
        hides_popup,
    });
    idx
}

struct SettingsTabCtx<'a, S: Fn(i32) -> i32> {
    mem_dc: HDC,
    w: i32,
    pad_x: i32,
    font_row: HFONT,
    font_pill: HFONT,
    s_tr: &'static crate::i18n::Strings,
    hover_blend: HoverBlend,
    theme: &'a ThemeColors,
    s: &'a S,
}

impl<S: Fn(i32) -> i32> SettingsTabCtx<'_, S> {
    unsafe fn draw_section_header(&self, y_pos: i32, title: &str) -> i32 {
        let s = self.s;
        let theme = self.theme;
        unsafe {
            let div_brush = CreateSolidBrush(theme.divider);
            let div_rc = RECT {
                left: self.pad_x,
                top: y_pos + s(3),
                right: self.w - self.pad_x,
                bottom: y_pos + s(4),
            };
            FillRect(self.mem_dc, &div_rc, div_brush);
            DeleteObject(div_brush);

            SelectObject(self.mem_dc, self.font_pill);
            let mut lbl_rc = RECT {
                left: self.pad_x + s(2),
                top: y_pos + s(6),
                right: self.w - self.pad_x,
                bottom: y_pos + s(22),
            };
            draw_text(
                self.mem_dc,
                title,
                &mut lbl_rc,
                theme.text_muted,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        y_pos + s(24)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_toggle_row(
        &self,
        hdc: HDC,
        y_pos: i32,
        label: &str,
        is_on: bool,
        cmd_id: u32,
        hover: &HoverBlend,
        hits: &mut Vec<HitBox>,
    ) {
        let s = self.s;
        let theme = self.theme;
        unsafe {
            let row_rc = RECT {
                left: self.pad_x,
                top: y_pos,
                right: self.w - self.pad_x,
                bottom: y_pos + s(28),
            };
            draw_round_box(hdc, &row_rc, s(8), theme.card_bg, Some(theme.card_border));
            SelectObject(hdc, self.font_row);
            let mut l_rc = RECT {
                left: row_rc.left + s(10),
                top: row_rc.top,
                right: row_rc.right - s(56),
                bottom: row_rc.bottom,
            };
            let enabled = cmd_id != 0;
            draw_text(
                hdc,
                label,
                &mut l_rc,
                if enabled {
                    theme.text_primary
                } else {
                    theme.text_muted
                },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let sw_rc = RECT {
                left: row_rc.right - s(48),
                top: row_rc.top + s(4),
                right: row_rc.right - s(8),
                bottom: row_rc.bottom - s(4),
            };
            let hov = if enabled {
                hover.amount(HoverTarget::SettingItem(push_hit(
                    hits, row_rc, cmd_id, false,
                )))
            } else {
                0.0
            };
            if enabled {
                draw_fluent_toggle(hdc, &sw_rc, is_on, hov, theme, s);
            } else {
                draw_round_box(hdc, &sw_rc, s(18), theme.pill_bg, Some(theme.card_border));
                let knob_d = s(12);
                let kx = if is_on {
                    sw_rc.right - s(4) - knob_d
                } else {
                    sw_rc.left + s(4)
                };
                let ky = sw_rc.top + (sw_rc.bottom - sw_rc.top - knob_d) / 2;
                let knob_rc = RECT {
                    left: kx,
                    top: ky,
                    right: kx + knob_d,
                    bottom: ky + knob_d,
                };
                draw_round_box(hdc, &knob_rc, knob_d, theme.text_muted, None);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_pill_row(
        &self,
        y_pos: i32,
        row_h: i32,
        label: &str,
        label_right_inset: i32,
        pills: &[(u32, bool, &str, i32)],
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        unsafe {
            let row_rc = RECT {
                left: self.pad_x,
                top: y_pos,
                right: self.w - self.pad_x,
                bottom: y_pos + s(row_h),
            };
            draw_round_box(
                self.mem_dc,
                &row_rc,
                s(8),
                theme.card_bg,
                Some(theme.card_border),
            );
            SelectObject(self.mem_dc, self.font_row);
            let mut l_rc = RECT {
                left: row_rc.left + s(10),
                top: row_rc.top,
                right: row_rc.right - s(label_right_inset),
                bottom: row_rc.bottom,
            };
            draw_text(
                self.mem_dc,
                label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(self.mem_dc, self.font_pill);
            let mut rx = row_rc.right - s(8);
            for &(cmd, active, lbl, width) in pills {
                let pr = RECT {
                    left: rx - s(width),
                    top: row_rc.top + s(4),
                    right: rx,
                    bottom: row_rc.bottom - s(4),
                };
                let idx = push_hit(hits, pr, cmd, false);
                draw_pill_btn(
                    self.mem_dc,
                    &pr,
                    lbl,
                    active,
                    self.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
                rx = pr.left - s(4);
            }
        }
        y_pos + s(row_h + 4)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_action_row(
        &self,
        y_pos: i32,
        row_h: i32,
        label: &str,
        buttons: &[(u32, &str, i32, bool)],
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        unsafe {
            let row_rc = RECT {
                left: self.pad_x,
                top: y_pos,
                right: self.w - self.pad_x,
                bottom: y_pos + s(row_h),
            };
            draw_round_box(
                self.mem_dc,
                &row_rc,
                s(8),
                theme.card_bg,
                Some(theme.card_border),
            );
            SelectObject(self.mem_dc, self.font_pill);
            let mut rx = row_rc.right - s(8);
            for &(cmd, lbl, width, hides_popup) in buttons {
                let br = RECT {
                    left: rx - s(width),
                    top: row_rc.top + s(4),
                    right: rx,
                    bottom: row_rc.bottom - s(4),
                };
                let idx = push_hit(hits, br, cmd, hides_popup);
                draw_pill_btn(
                    self.mem_dc,
                    &br,
                    lbl,
                    false,
                    self.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
                rx = br.left - s(4);
            }
            SelectObject(self.mem_dc, self.font_row);
            let mut l_rc = RECT {
                left: row_rc.left + s(10),
                top: row_rc.top,
                right: (rx - s(2)).max(row_rc.left + s(10)),
                bottom: row_rc.bottom,
            };
            draw_text(
                self.mem_dc,
                label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            row_rc.bottom
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_toggle_pct_row(
        &self,
        y_pos: i32,
        label: &str,
        is_on: bool,
        toggle_cmd: u32,
        selected: u8,
        pills: &[(u32, u8, i32)],
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        unsafe {
            let row_rc = RECT {
                left: self.pad_x,
                top: y_pos,
                right: self.w - self.pad_x,
                bottom: y_pos + s(32),
            };
            draw_round_box(
                self.mem_dc,
                &row_rc,
                s(8),
                theme.card_bg,
                Some(theme.card_border),
            );
            let sw_rc = RECT {
                left: row_rc.right - s(46),
                top: row_rc.top + s(6),
                right: row_rc.right - s(8),
                bottom: row_rc.bottom - s(6),
            };
            let sw_idx = push_hit(hits, sw_rc, toggle_cmd, false);
            draw_fluent_toggle(
                self.mem_dc,
                &sw_rc,
                is_on,
                self.hover_blend.amount(HoverTarget::SettingItem(sw_idx)),
                theme,
                s,
            );
            SelectObject(self.mem_dc, self.font_pill);
            let mut rx = sw_rc.left - s(8);
            for &(cmd, val, width) in pills {
                let pr = RECT {
                    left: rx - s(width),
                    top: row_rc.top + s(5),
                    right: rx,
                    bottom: row_rc.bottom - s(5),
                };
                let idx = push_hit(hits, pr, cmd, false);
                draw_pill_btn(
                    self.mem_dc,
                    &pr,
                    &format_percent(val),
                    selected == val,
                    self.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
                rx = pr.left - s(3);
            }
            SelectObject(self.mem_dc, self.font_row);
            let mut l_rc = RECT {
                left: row_rc.left + s(10),
                top: row_rc.top,
                right: rx - s(4),
                bottom: row_rc.bottom,
            };
            draw_text(
                self.mem_dc,
                label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            y_pos + s(36)
        }
    }
}

pub(super) unsafe fn paint_settings_view(
    mem_dc: HDC,
    w: i32,
    h: i32,
    s: &impl Fn(i32) -> i32,
    theme: &ThemeColors,
    state: &mut PopupState,
) -> i32 {
    unsafe {
        let ui_font =
            crate::rustyfiles_sync::effective_ui_font(&state.config.ui_font, !theme.light);
        let font_title = create_ui_font(&ui_font, s(15), FW_SEMIBOLD as i32);
        let font_row = create_ui_font(&ui_font, s(13), FW_NORMAL as i32);
        let font_pill = create_ui_font(&ui_font, s(11), FW_SEMIBOLD as i32);
        let font_sym = create_ui_font(crate::font::DEFAULT_FACE, s(15), FW_SEMIBOLD as i32);

        let s_tr = tr();
        let hover_blend = state.hover_blend();
        let pad_x = s(14);
        let header_h = s(48);

        // Header: Back arrow + "Settings" + version tag
        let bbtn = RECT {
            left: pad_x,
            top: s(10),
            right: pad_x + s(28),
            bottom: s(38),
        };
        state.back_rect = bbtn;
        draw_hover_box(
            mem_dc,
            &bbtn,
            s(8),
            theme.bg,
            theme.btn_hover,
            hover_blend.amount(HoverTarget::BackBtn),
        );
        let old_font = SelectObject(mem_dc, font_sym);
        let mut b_txt = bbtn;
        draw_text(
            mem_dc,
            "←",
            &mut b_txt,
            theme.text_primary,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        SelectObject(mem_dc, font_title);
        let mut t_rc = RECT {
            left: bbtn.right + s(8),
            top: s(10),
            right: w - s(70),
            bottom: s(38),
        };
        draw_text(
            mem_dc,
            s_tr.settings_title,
            &mut t_rc,
            theme.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        SelectObject(mem_dc, font_pill);
        let mut v_rc = RECT {
            left: w - s(84),
            top: s(10),
            right: w - pad_x - s(2),
            bottom: s(38),
        };
        draw_text(
            mem_dc,
            concat!("v", env!("CARGO_PKG_VERSION")),
            &mut v_rc,
            theme.text_muted,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );

        let div_brush = CreateSolidBrush(theme.divider);
        let div_rc = RECT {
            left: pad_x,
            top: header_h - 1,
            right: w - pad_x,
            bottom: header_h,
        };
        FillRect(mem_dc, &div_rc, div_brush);
        DeleteObject(div_brush);

        state.setting_hits.clear();
        let mut y = header_h + s(8);

        // 3-tab segmented strip (Appearance / Notifications / System)
        {
            let tab_gap = s(6);
            let inner_w = w - pad_x * 2;
            let tab_w = (inner_w - tab_gap * 2) / 3;
            let tab_h = s(26);
            SelectObject(mem_dc, font_pill);
            for (i, (tab, lbl)) in [
                (SettingsTab::Appearance, s_tr.tab_appearance),
                (SettingsTab::Notifications, s_tr.tab_notifications),
                (SettingsTab::System, s_tr.tab_system),
            ]
            .into_iter()
            .enumerate()
            {
                let left = pad_x + (i as i32) * (tab_w + tab_gap);
                let tr = RECT {
                    left,
                    top: y,
                    right: if i == 2 { w - pad_x } else { left + tab_w },
                    bottom: y + tab_h,
                };
                state.tab_rects[i] = tr;
                draw_pill_btn(
                    mem_dc,
                    &tr,
                    lbl,
                    state.settings_tab == tab,
                    hover_blend.amount(HoverTarget::SettingsTab(tab)),
                    theme,
                    s,
                );
            }
            y += s(34);
        }

        let body_top = y;
        let body_bottom = (h - s(44)).max(body_top);
        state.max_scroll_y = (settings_content_height(state, s) - h).max(0);
        state.scroll_y = state.scroll_y.clamp(0, state.max_scroll_y);
        y -= state.scroll_y;
        let saved_dc = SaveDC(mem_dc);
        IntersectClipRect(mem_dc, 0, body_top, w, body_bottom);

        let ctx = SettingsTabCtx {
            mem_dc,
            w,
            pad_x,
            font_row,
            font_pill,
            s_tr,
            hover_blend,
            theme,
            s,
        };
        let content_bottom = match state.settings_tab {
            SettingsTab::Appearance => paint_appearance_tab(&ctx, state, y),
            SettingsTab::Notifications => paint_notifications_tab(&ctx, state, y),
            SettingsTab::System => paint_system_tab(&ctx, state, y),
        };

        let total_content_h = (content_bottom + state.scroll_y - body_top).max(1);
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
            let sb_rc = RECT {
                left: w - s(6),
                top: thumb_y,
                right: w - s(3),
                bottom: thumb_y + thumb_h,
            };
            draw_round_box(mem_dc, &sb_rc, s(3), theme.text_muted, None);
        }
        RestoreDC(mem_dc, saved_dc);
        // Keep hit boxes in the visible portion of the scrollable settings.
        for hit in &mut state.setting_hits {
            hit.rect.top = hit.rect.top.max(body_top);
            hit.rect.bottom = hit.rect.bottom.min(body_bottom);
        }

        paint_settings_footer(&ctx, h, state);

        SelectObject(mem_dc, old_font);
        DeleteObject(font_title);
        DeleteObject(font_row);
        DeleteObject(font_pill);
        DeleteObject(font_sym);
        content_bottom + state.scroll_y
    }
}

unsafe fn paint_appearance_tab<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    state: &mut PopupState,
    y: i32,
) -> i32 {
    unsafe {
        let y = paint_font_and_bar_toggles(ctx, state, y);
        let y = paint_taskbar_style_and_theme(ctx, state, y);
        paint_position_and_monitor(ctx, state, y)
    }
}

unsafe fn paint_font_and_bar_toggles<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let &SettingsTabCtx {
        mem_dc,
        w,
        pad_x,
        font_row,
        font_pill: _,
        s_tr,
        ref hover_blend,
        theme,
        s,
    } = ctx;
    let draw_toggle_row = |hdc, y_pos, label, is_on, cmd_id, hover, hits: &mut Vec<HitBox>| unsafe {
        ctx.draw_toggle_row(hdc, y_pos, label, is_on, cmd_id, hover, hits);
    };
    unsafe {
        // Keep the family names readable even if the selected font is decorative.
        let preview_font = create_ui_font(crate::font::DEFAULT_FACE, s(12), FW_NORMAL as i32);
        SelectObject(mem_dc, preview_font);
        let mut label = RECT {
            left: pad_x,
            top: y,
            right: w - pad_x - s(66),
            bottom: y + s(26),
        };
        let choice = format!("{} · {}", s_tr.font_label, state.config.ui_font);
        draw_text(
            mem_dc,
            &choice,
            &mut label,
            theme.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        let more = RECT {
            left: label.right + s(4),
            right: w - pad_x,
            ..label
        };
        let more_idx = push_hit(&mut state.setting_hits, more, CMD_FONT_CHOOSE, true);
        draw_pill_btn(
            mem_dc,
            &more,
            s_tr.font_choose,
            false,
            hover_blend.amount(HoverTarget::SettingItem(more_idx)),
            theme,
            s,
        );
        y += s(30);
        for (index, face) in crate::font::PRESETS.iter().enumerate() {
            let gap = s(5);
            let col = (index % 3) as i32;
            let available = w - 2 * pad_x - 2 * gap;
            let left = pad_x + col * (available / 3 + gap);
            let top = y + (index / 3) as i32 * s(30);
            let rect = RECT {
                left,
                right: left + available / 3,
                top,
                bottom: top + s(26),
            };
            let cmd = CMD_FONT_PRESET_BASE + index as u32;
            let idx = push_hit(&mut state.setting_hits, rect, cmd, false);
            draw_pill_btn(
                mem_dc,
                &rect,
                face,
                state.config.ui_font.eq_ignore_ascii_case(face),
                hover_blend.amount(HoverTarget::SettingItem(idx)),
                theme,
                s,
            );
        }
        y += s(100);
        SelectObject(mem_dc, font_row);
        DeleteObject(preview_font);
        y = ctx.draw_section_header(y, s_tr.menu_taskbar_bar);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.menu_taskbar_bar,
            state.config.show_taskbar_bar,
            if state.config.hide_tray_icons {
                0
            } else {
                CMD_TOGGLE_BAR
            },
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(34);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.menu_hide_tray_icons,
            state.config.hide_tray_icons,
            CMD_TOGGLE_HIDE_TRAY,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(34);
        y
    }
}

unsafe fn paint_taskbar_style_and_theme<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let &SettingsTabCtx {
        mem_dc,
        w,
        pad_x,
        font_row,
        font_pill: _,
        s_tr,
        ref hover_blend,
        theme,
        s,
    } = ctx;
    let draw_toggle_row = |hdc, y_pos, label, is_on, cmd_id, hover, hits: &mut Vec<HitBox>| unsafe {
        ctx.draw_toggle_row(hdc, y_pos, label, is_on, cmd_id, hover, hits);
    };
    unsafe {
        // Style row (Full / Compact / % / Ring)
        y = ctx.draw_pill_row(
            y,
            30,
            s_tr.style_label,
            242,
            &[
                (
                    CMD_STYLE_RING,
                    state.config.taskbar_style == TaskbarStyle::Ring,
                    s_tr.style_ring,
                    50,
                ),
                (
                    CMD_STYLE_PERCENT,
                    state.config.taskbar_style == TaskbarStyle::PercentOnly,
                    s_tr.style_percent,
                    44,
                ),
                (
                    CMD_STYLE_COMPACT,
                    state.config.taskbar_style == TaskbarStyle::Compact,
                    s_tr.style_compact,
                    64,
                ),
                (
                    CMD_STYLE_FULL,
                    state.config.taskbar_style == TaskbarStyle::Full,
                    s_tr.style_full,
                    60,
                ),
            ],
            &mut state.setting_hits,
        );
        // Bar Scale row (Small / Normal / Large)
        y = ctx.draw_pill_row(
            y,
            28,
            s_tr.scale_label,
            192,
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
        );
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.bar_pill_label,
            state.config.taskbar_pill_bg,
            CMD_TOGGLE_BAR_PILL,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(32);
        // Bar Opacity row (50% / 75% / 100%)
        let op_pct = crate::config::normalize_taskbar_opacity(state.config.taskbar_opacity_pct);
        let op50 = format_percent(50);
        let op75 = format_percent(75);
        let op100 = format_percent(100);
        y = ctx.draw_pill_row(
            y,
            28,
            s_tr.bar_opacity_label,
            174,
            &[
                (crate::tray::CMD_OPACITY_100, op_pct == 100, &op100, 50),
                (crate::tray::CMD_OPACITY_75, op_pct == 75, &op75, 50),
                (crate::tray::CMD_OPACITY_50, op_pct == 50, &op50, 50),
            ],
            &mut state.setting_hits,
        );
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.thin_ring_label,
            state.config.thin_ring_bar,
            CMD_TOGGLE_THIN_RING,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(34);
        // Battery Color Thresholds row (40/15, 50/20, 60/30)
        let (cy, cr) = (state.config.color_yellow_pct, state.config.color_red_pct);
        y = ctx.draw_pill_row(
            y,
            28,
            s_tr.color_levels_label,
            174,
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
        );
        y = ctx.draw_section_header(y, s_tr.theme_label);
        // Theme row (Auto / Dark / Light / OLED)
        y = ctx.draw_pill_row(
            y,
            30,
            s_tr.theme_label,
            224,
            &[
                (
                    CMD_THEME_OLED,
                    state.config.theme == ThemePref::Oled,
                    s_tr.theme_oled,
                    50,
                ),
                (
                    CMD_THEME_LIGHT,
                    state.config.theme == ThemePref::Light,
                    s_tr.theme_light,
                    50,
                ),
                (
                    CMD_THEME_DARK,
                    state.config.theme == ThemePref::Dark,
                    s_tr.theme_dark,
                    50,
                ),
                (
                    CMD_THEME_AUTO,
                    state.config.theme == ThemePref::Auto,
                    s_tr.theme_auto,
                    50,
                ),
            ],
            &mut state.setting_hits,
        );
        // Taskbar Icon Color row (Auto / White / Black)
        y = ctx.draw_pill_row(
            y,
            28,
            s_tr.taskbar_tone_label,
            212,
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
        );
        // Animation preference (system / on / off).
        y = ctx.draw_pill_row(
            y,
            30,
            s_tr.animations_label,
            180,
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
        );
        // Accent row (Auto / Cyan / Purple / Green / Orange / Rose)
        {
            let row_rc = RECT {
                left: pad_x,
                top: y,
                right: w - pad_x,
                bottom: y + s(30),
            };
            draw_round_box(
                mem_dc,
                &row_rc,
                s(8),
                theme.card_bg,
                Some(theme.card_border),
            );
            SelectObject(mem_dc, font_row);
            let mut l_rc = RECT {
                left: row_rc.left + s(10),
                top: row_rc.top,
                right: row_rc.left + s(112),
                bottom: row_rc.bottom,
            };
            draw_text(
                mem_dc,
                s_tr.accent_label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let d = s(18);
            let mut rx = row_rc.right - s(8);
            for (cmd, apref) in [
                (CMD_ACCENT_ROSE, AccentPref::Rose),
                (CMD_ACCENT_ORANGE, AccentPref::Orange),
                (CMD_ACCENT_GREEN, AccentPref::Green),
                (CMD_ACCENT_PURPLE, AccentPref::Purple),
                (CMD_ACCENT_CYAN, AccentPref::Cyan),
                (CMD_ACCENT_AUTO, AccentPref::Auto),
            ] {
                let (sr, sg, sb) = resolve_accent_rgb(apref, theme.light);
                let pr = RECT {
                    left: rx - d,
                    top: row_rc.top + (row_rc.bottom - row_rc.top - d) / 2,
                    right: rx,
                    bottom: row_rc.top + (row_rc.bottom - row_rc.top - d) / 2 + d,
                };
                let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                let active = state.config.accent == apref;
                let hovered = hover_blend.amount(HoverTarget::SettingItem(idx));
                let border_col = if active {
                    theme.text_primary
                } else {
                    blend_color(theme.card_border, theme.text_secondary, hovered)
                };
                let pen = CreatePen(
                    PS_SOLID,
                    if active || hovered > 0.5 {
                        s(2).max(2)
                    } else {
                        1
                    },
                    border_col,
                );
                let brush = CreateSolidBrush(rgb(sr, sg, sb));
                let old_pen = SelectObject(mem_dc, pen);
                let old_brush = SelectObject(mem_dc, brush);
                Ellipse(mem_dc, pr.left, pr.top, pr.right, pr.bottom);
                SelectObject(mem_dc, old_brush);
                SelectObject(mem_dc, old_pen);
                DeleteObject(brush);
                DeleteObject(pen);
                rx = pr.left - s(6);
            }
            y += s(34);
        }
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.glass_effect_label,
            state.config.glass_effect,
            CMD_TOGGLE_GLASS,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(34);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.monochrome_bar_label,
            state.config.monochrome_bar,
            CMD_TOGGLE_MONOCHROME,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(34);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.brand_colors_label,
            state.config.brand_colors_bar,
            CMD_TOGGLE_BRAND_COLORS,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(34);
        y = ctx.draw_section_header(y, s_tr.menu_devices);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.hide_sleeping_label,
            state.config.hide_sleeping_bar,
            CMD_TOGGLE_HIDE_SLEEPING,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(34);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.hide_disconnected_label,
            state.config.hide_disconnected_bar,
            CMD_TOGGLE_HIDE_DISCONNECTED,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(34);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.only_low_charging_bar_label,
            state.config.only_low_or_charging_bar,
            CMD_TOGGLE_ONLY_LOW_CHARGING_BAR,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(32);
        y = ctx.draw_section_header(y, s_tr.pos_label);
        y
    }
}

unsafe fn paint_position_and_monitor<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let &SettingsTabCtx {
        mem_dc,
        w,
        pad_x,
        font_row,
        font_pill,
        s_tr,
        ref hover_blend,
        theme,
        s,
    } = ctx;
    unsafe {
        // Position row (Right / Left)
        y = ctx.draw_pill_row(
            y,
            30,
            s_tr.pos_label,
            140,
            &[
                (
                    CMD_POS_RIGHT,
                    state.config.taskbar_position == TaskbarPosition::Right,
                    s_tr.pos_right,
                    62,
                ),
                (
                    CMD_POS_LEFT,
                    state.config.taskbar_position == TaskbarPosition::Left,
                    s_tr.pos_left,
                    62,
                ),
            ],
            &mut state.setting_hits,
        );

        // Position Offset row (-50 / -10 / value [reset 0] / +10 / +50)
        let off = state.config.taskbar_offset_px;
        let cur_lbl = if off > 0 {
            format!("+{off}")
        } else {
            off.to_string()
        };
        y = ctx.draw_pill_row(
            y,
            30,
            s_tr.offset_label,
            212,
            &[
                (CMD_OFFSET_P50, false, "+50", 34),
                (CMD_OFFSET_P10, false, "+10", 34),
                (CMD_OFFSET_0, off != 0, cur_lbl.as_str(), 44),
                (CMD_OFFSET_M10, false, "-10", 34),
                (CMD_OFFSET_M50, false, "-50", 34),
            ],
            &mut state.setting_hits,
        );

        // Monitor row (only when multi-monitor)
        if state.monitor_count > 1 {
            let mcount = state
                .monitor_count
                .min((CMD_MONITOR_MAX - CMD_MONITOR_BASE + 1) as usize);
            let total_pills = mcount + 1;
            let row_h = if total_pills > 8 {
                86
            } else if total_pills > 4 {
                58
            } else {
                30
            };
            let row_rc = RECT {
                left: pad_x,
                top: y,
                right: w - pad_x,
                bottom: y + s(row_h),
            };
            draw_round_box(
                mem_dc,
                &row_rc,
                s(8),
                theme.card_bg,
                Some(theme.card_border),
            );
            let gap = s(4);
            let right = row_rc.right - s(8);
            let left = (row_rc.left + s(110)).min(right - s(96));
            let bw = (right - left - 3 * gap) / 4;
            SelectObject(mem_dc, font_row);
            let mut l_rc = RECT {
                left: row_rc.left + s(10),
                top: row_rc.top,
                right: (left - s(6)).max(row_rc.left + s(10)),
                bottom: row_rc.top + s(30),
            };
            draw_text(
                mem_dc,
                s_tr.monitor_label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(mem_dc, font_pill);
            // Pill 0: "All" monitors
            {
                let pr = RECT {
                    left,
                    right: left + bw,
                    top: row_rc.top + s(4),
                    bottom: row_rc.top + s(26),
                };
                let idx = push_hit(&mut state.setting_hits, pr, CMD_MONITOR_ALL, false);
                draw_pill_btn(
                    mem_dc,
                    &pr,
                    s_tr.monitor_all,
                    state.config.taskbar_monitor == crate::config::TASKBAR_MONITOR_ALL,
                    hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
            }
            for m in 0..mcount {
                let slot = m + 1;
                let bx = left + (slot % 4) as i32 * (bw + gap);
                let by = row_rc.top + s(4) + (slot / 4) as i32 * s(28);
                let pr = RECT {
                    left: bx,
                    right: bx + bw,
                    top: by,
                    bottom: by + s(22),
                };
                let lbl = if m == 0 && bw >= s(52) {
                    s_tr.monitor_primary.to_owned()
                } else {
                    (m + 1).to_string()
                };
                let idx = push_hit(
                    &mut state.setting_hits,
                    pr,
                    CMD_MONITOR_BASE + m as u32,
                    false,
                );
                draw_pill_btn(
                    mem_dc,
                    &pr,
                    &lbl,
                    state.config.taskbar_monitor as usize == m,
                    hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
            }
            row_rc.bottom
        } else {
            y - s(4)
        }
    }
}

unsafe fn paint_notifications_tab<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let &SettingsTabCtx {
        mem_dc,
        w: _,
        pad_x: _,
        font_row: _,
        font_pill: _,
        s_tr,
        ref hover_blend,
        theme: _,
        s,
    } = ctx;
    let draw_toggle_row = |hdc, y_pos, label, is_on, cmd_id, hover, hits: &mut Vec<HitBox>| unsafe {
        ctx.draw_toggle_row(hdc, y_pos, label, is_on, cmd_id, hover, hits);
    };
    unsafe {
        // Low battery toggle + threshold pills
        y = ctx.draw_toggle_pct_row(
            y,
            s_tr.menu_low_notify_root,
            state.config.low_battery_notify,
            CMD_TOGGLE_NOTIFY,
            state.config.low_battery_threshold,
            &[
                (CMD_LOW_THRESH_30, 30, 32),
                (CMD_LOW_THRESH_20, 20, 32),
                (CMD_LOW_THRESH_15, 15, 32),
                (CMD_LOW_THRESH_10, 10, 32),
            ],
            &mut state.setting_hits,
        );

        // Charge target toggle + 80% / 90% / 100% pills
        y = ctx.draw_toggle_pct_row(
            y,
            s_tr.full_notify_label,
            state.config.full_battery_notify,
            CMD_TOGGLE_FULL_NOTIFY,
            state.config.full_battery_target,
            &[
                (CMD_FULL_TARGET_100, 100, 38),
                (CMD_FULL_TARGET_90, 90, 32),
                (CMD_FULL_TARGET_80, 80, 32),
            ],
            &mut state.setting_hits,
        );
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.quiet_games_label,
            state.config.quiet_in_games,
            CMD_TOGGLE_QUIET_GAMES,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(34);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.low_sound_label,
            state.config.low_battery_sound,
            CMD_TOGGLE_SOUND,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(32);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.repeat_critical_label,
            state.config.repeat_critical_notify,
            CMD_TOGGLE_REPEAT_CRITICAL,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(32);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.connect_notify_label,
            state.config.connect_notify,
            CMD_TOGGLE_CONNECT_NOTIFY,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(32);
        // Subtle hairline divider before sound & action overrides
        let div_brush = CreateSolidBrush(ctx.theme.divider);
        let div_rc = RECT {
            left: ctx.pad_x,
            top: y + s(4),
            right: ctx.w - ctx.pad_x,
            bottom: y + s(5),
        };
        FillRect(mem_dc, &div_rc, div_brush);
        DeleteObject(div_brush);
        y += s(10);
        // Custom Sound row (.wav picker + reset)
        let has_custom = !state.config.custom_sound_path.trim().is_empty();
        let sound_lbl = if has_custom {
            let fname = Path::new(state.config.custom_sound_path.trim())
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("custom.wav");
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
        ctx.draw_action_row(y, 28, &sound_lbl, sound_btns, &mut state.setting_hits);
        y += s(32);
        // Low Battery Action row (script/exe picker + reset)
        let has_cmd = !state.config.low_battery_command.trim().is_empty();
        let cmd_lbl = if has_cmd {
            let trimmed = state.config.low_battery_command.trim();
            let short = Path::new(trimmed)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(trimmed);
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
        ctx.draw_action_row(y, 28, &cmd_lbl, cmd_btns, &mut state.setting_hits)
    }
}

unsafe fn paint_system_tab<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    state: &mut PopupState,
    y: i32,
) -> i32 {
    unsafe {
        let y = paint_system_core_rows(ctx, state, y);
        paint_system_extra_rows(ctx, state, y)
    }
}

unsafe fn paint_system_core_rows<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let &SettingsTabCtx {
        mem_dc,
        w,
        pad_x,
        font_row: _,
        font_pill,
        s_tr,
        ref hover_blend,
        theme,
        s,
    } = ctx;
    let draw_toggle_row = |hdc, y_pos, label, is_on, cmd_id, hover, hits: &mut Vec<HitBox>| unsafe {
        ctx.draw_toggle_row(hdc, y_pos, label, is_on, cmd_id, hover, hits);
    };
    unsafe {
        // Refresh interval pills
        y = ctx.draw_pill_row(
            y,
            30,
            s_tr.menu_interval,
            202,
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
        );

        // Language pills (2x6 grid: Auto + 11 languages)
        {
            let row_rc = RECT {
                left: pad_x,
                top: y,
                right: w - pad_x,
                bottom: y + s(56),
            };
            draw_round_box(
                mem_dc,
                &row_rc,
                s(8),
                theme.card_bg,
                Some(theme.card_border),
            );
            SelectObject(mem_dc, font_pill);
            let langs = [
                (CMD_LANG_AUTO, LangPref::Auto, s_tr.lang_auto_short),
                (CMD_LANG_TR, LangPref::Tr, "TR"),
                (CMD_LANG_EN, LangPref::En, "EN"),
                (CMD_LANG_DE, LangPref::De, "DE"),
                (CMD_LANG_ES, LangPref::Es, "ES"),
                (CMD_LANG_FR, LangPref::Fr, "FR"),
                (CMD_LANG_PT, LangPref::Pt, "PT"),
                (CMD_LANG_PL, LangPref::Pl, "PL"),
                (CMD_LANG_RU, LangPref::Ru, "RU"),
                (CMD_LANG_JA, LangPref::Ja, "JA"),
                (CMD_LANG_KO, LangPref::Ko, "KO"),
                (CMD_LANG_ZH, LangPref::Zh, "ZH"),
            ];
            let cols = 6i32;
            let inner_w = (row_rc.right - row_rc.left - s(12)).max(100);
            let gap = s(4);
            let pill_w = (inner_w - gap * (cols - 1)) / cols;
            let pill_h = s(22);
            for (slot, (cmd, pref, lbl)) in langs.into_iter().enumerate() {
                let col = slot as i32 % cols;
                let row = slot as i32 / cols;
                let lx = row_rc.left + s(6) + col * (pill_w + gap);
                let ly = row_rc.top + s(4) + row * s(26);
                let pr = RECT {
                    left: lx,
                    top: ly,
                    right: lx + pill_w,
                    bottom: ly + pill_h,
                };
                let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                draw_pill_btn(
                    mem_dc,
                    &pr,
                    lbl,
                    state.config.language == pref,
                    hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
            }
            y += s(60);
        }

        draw_toggle_row(
            mem_dc,
            y,
            s_tr.hotkey_label,
            state.hotkey_active,
            CMD_TOGGLE_HOTKEY,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(34);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.menu_autostart,
            state.autostart_on,
            CMD_TOGGLE_AUTOSTART,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(32);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.sys_battery_label,
            state.config.show_system_battery,
            CMD_TOGGLE_SYS_BATTERY,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(32);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.auto_update_label,
            state.config.auto_check_updates,
            CMD_TOGGLE_AUTO_UPDATE,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(32);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.auto_install_update_label,
            state.config.auto_check_updates && state.config.auto_install_updates,
            if state.config.auto_check_updates {
                CMD_TOGGLE_AUTO_INSTALL
            } else {
                0
            },
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(32);
        y
    }
}

unsafe fn paint_system_extra_rows<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let &SettingsTabCtx {
        mem_dc,
        w,
        pad_x,
        font_row: _,
        font_pill,
        s_tr,
        ref hover_blend,
        theme,
        s,
    } = ctx;
    let draw_toggle_row = |hdc, y_pos, label, is_on, cmd_id, hover, hits: &mut Vec<HitBox>| unsafe {
        ctx.draw_toggle_row(hdc, y_pos, label, is_on, cmd_id, hover, hits);
    };
    unsafe {
        y = ctx.draw_section_header(y, s_tr.backup_label);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.export_json_label,
            state.config.export_status_json,
            CMD_TOGGLE_EXPORT_JSON,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(34);
        // Backup Export / Import row
        y = ctx.draw_action_row(
            y,
            28,
            s_tr.backup_label,
            &[
                (CMD_IMPORT_CONFIG, s_tr.btn_import, 68, true),
                (CMD_EXPORT_CONFIG, s_tr.btn_export, 68, true),
            ],
            &mut state.setting_hits,
        ) + s(4);
        // Battery History CSV Export row
        y = ctx.draw_action_row(
            y,
            30,
            s_tr.history_export_label,
            &[(
                crate::tray::CMD_EXPORT_HISTORY_CSV,
                s_tr.btn_export,
                72,
                true,
            )],
            &mut state.setting_hits,
        ) + s(4);
        y = ctx.draw_section_header(y, s_tr.providers_label);
        draw_toggle_row(
            mem_dc,
            y,
            s_tr.probe_unknown_label,
            state.config.probe_unknown_devices,
            CMD_TOGGLE_PROBE_UNKNOWN,
            hover_blend,
            &mut state.setting_hits,
        );
        y += s(32);
        // BT Gamepad idle auto-disconnect pills
        ctx.draw_pill_row(
            y,
            28,
            s_tr.bt_idle_label,
            198,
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
        );
        // Provider toggle chips (2x4 grid)
        y += s(32);
        let prov_bottom = {
            let row_rc = RECT {
                left: pad_x,
                top: y,
                right: w - pad_x,
                bottom: y + s(58),
            };
            draw_round_box(
                mem_dc,
                &row_rc,
                s(8),
                theme.card_bg,
                Some(theme.card_border),
            );
            SelectObject(mem_dc, font_pill);
            let cols = 4i32;
            let inner_w = (row_rc.right - row_rc.left - s(12)).max(100);
            let gap = s(4);
            let pill_w = (inner_w - gap * (cols - 1)) / cols;
            let pill_h = s(22);
            for (i, (key, label)) in crate::config::PROVIDER_GROUPS.iter().enumerate() {
                let col = i as i32 % cols;
                let row = i as i32 / cols;
                let lx = row_rc.left + s(6) + col * (pill_w + gap);
                let ly = row_rc.top + s(5) + row * s(26);
                let pr = RECT {
                    left: lx,
                    top: ly,
                    right: lx + pill_w,
                    bottom: ly + pill_h,
                };
                let cmd = CMD_TOGGLE_PROVIDER_BASE + i as u32;
                let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                let enabled = !state.config.disabled_providers.contains(*key);
                let chip_label = if *key == "controllers" {
                    device_kind_label(DeviceKind::Gamepad)
                } else {
                    *label
                };
                draw_pill_btn(
                    mem_dc,
                    &pr,
                    chip_label,
                    enabled,
                    hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
            }
            row_rc.bottom
        };
        if !state.config.hidden_devices.is_empty() {
            y = prov_bottom + s(4);
            let hid_lbl = format!(
                "{}: {}",
                s_tr.hidden_devices_label,
                state.config.hidden_devices.len()
            );
            ctx.draw_action_row(
                y,
                28,
                &hid_lbl,
                &[(CMD_UNHIDE_ALL_DEVICES, s_tr.btn_show_all, 106, false)],
                &mut state.setting_hits,
            )
        } else {
            prov_bottom
        }
    }
}

unsafe fn paint_settings_footer<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    h: i32,
    state: &mut PopupState,
) {
    let &SettingsTabCtx {
        mem_dc,
        w,
        pad_x,
        font_pill,
        s_tr,
        ref hover_blend,
        theme,
        s,
        ..
    } = ctx;
    unsafe {
        // Footer: Left = Report Device, Right = Update / Check for Updates
        let footer_gap = s(8);
        let rep_w = s(112);
        let rep_btn = RECT {
            left: pad_x,
            top: h - s(40),
            right: pad_x + rep_w,
            bottom: h - s(10),
        };
        let upd_btn = RECT {
            left: rep_btn.right + footer_gap,
            top: h - s(40),
            right: w - pad_x,
            bottom: h - s(10),
        };
        SelectObject(mem_dc, font_pill);
        let rep_idx = push_hit(&mut state.setting_hits, rep_btn, CMD_REPORT_DEVICE, true);
        draw_pill_btn(
            mem_dc,
            &rep_btn,
            s_tr.btn_report_device,
            false,
            hover_blend.amount(HoverTarget::SettingItem(rep_idx)),
            theme,
            s,
        );
        if state.installing_update || state.checking_updates {
            let label = if state.installing_update {
                s_tr.menu_installing_update
            } else {
                s_tr.menu_checking_updates
            };
            draw_pill_btn(mem_dc, &upd_btn, label, false, 0.0, theme, s);
        } else if let Some(ref info) = state.available_update {
            let lbl = format!("{} ({})", s_tr.menu_update_available, info.tag);
            let idx = push_hit(&mut state.setting_hits, upd_btn, CMD_OPEN_UPDATE, false);
            draw_pill_btn(
                mem_dc,
                &upd_btn,
                &lbl,
                true,
                hover_blend.amount(HoverTarget::SettingItem(idx)),
                theme,
                s,
            );
        } else {
            let lbl = s_tr.menu_check_updates;
            let idx = push_hit(&mut state.setting_hits, upd_btn, CMD_CHECK_UPDATES, false);
            draw_pill_btn(
                mem_dc,
                &upd_btn,
                lbl,
                false,
                hover_blend.amount(HoverTarget::SettingItem(idx)),
                theme,
                s,
            );
        }
    }
}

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
    unsafe fn draw_advanced_toggle_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y_pos: i32,
        expanded: bool,
        cmd_id: u32,
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(34);
        canvas.fill_rect(
            &RECT {
                left: 0,
                top: y_pos,
                right: self.w,
                bottom: y_pos + 1,
            },
            theme.card_border,
        );
        let row_rc = RECT {
            left: 0,
            top: y_pos + 1,
            right: self.w,
            bottom: y_pos + h,
        };
        let hov = self.hover_blend.amount(HoverTarget::SettingItem(push_hit(
            hits, row_rc, cmd_id, false,
        )));
        if hov > 0.004 {
            canvas.fill_rect(&row_rc, blend_color(theme.bg, theme.card_hover, hov));
        }
        let fg = blend_color(theme.text_secondary, theme.text_primary, hov);
        unsafe {
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: row_rc.top,
                right: self.w - self.pad_x - s(24),
                bottom: row_rc.bottom,
            };
            draw_text(
                canvas.hdc(),
                self.s_tr.advanced_label,
                &mut l_rc,
                fg,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        let icon = if expanded {
            ChromeIcon::ChevronUp
        } else {
            ChromeIcon::ChevronDown
        };
        draw_chrome_icon(
            canvas,
            (self.w - self.pad_x - s(8)) as f32,
            (row_rc.top + row_rc.bottom) as f32 * 0.5,
            s(100) as f32 / 100.0,
            icon,
            fg,
        );
        if expanded {
            canvas.fill_rect(
                &RECT {
                    left: 0,
                    top: y_pos + h - 1,
                    right: self.w,
                    bottom: y_pos + h,
                },
                theme.divider,
            );
        }
        y_pos + h
    }

    fn draw_row_divider(&self, canvas: &mut PopupCanvas<'_>, y_pos: i32) {
        canvas.fill_rect(
            &RECT {
                left: self.pad_x,
                top: y_pos,
                right: self.w - self.pad_x,
                bottom: y_pos + 1,
            },
            self.theme.divider,
        );
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_toggle_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y_pos: i32,
        row_h: i32,
        label: &str,
        is_on: bool,
        cmd_id: u32,
        divider: bool,
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(row_h);
        if divider {
            self.draw_row_divider(canvas, y_pos);
        }
        let row_rc = RECT {
            left: 0,
            top: y_pos,
            right: self.w,
            bottom: y_pos + h,
        };
        let enabled = cmd_id != 0;
        let hov = if enabled {
            self.hover_blend.amount(HoverTarget::SettingItem(push_hit(
                hits, row_rc, cmd_id, false,
            )))
        } else {
            0.0
        };
        if enabled && hov > 0.004 {
            canvas.fill_rect(
                &RECT {
                    top: row_rc.top + 1,
                    ..row_rc
                },
                blend_color(theme.bg, theme.card_hover, hov),
            );
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: row_rc.top,
                right: self.w - self.pad_x - s(48),
                bottom: row_rc.bottom,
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
        let sw_h = s(18);
        let sw_top = row_rc.top + (h - sw_h) / 2;
        let sw_rc = RECT {
            left: self.w - self.pad_x - s(36),
            top: sw_top,
            right: self.w - self.pad_x,
            bottom: sw_top + sw_h,
        };
        if enabled {
            draw_fluent_toggle(canvas, &sw_rc, is_on, hov, theme, s);
        } else {
            draw_round_box(
                canvas,
                &sw_rc,
                s(3) as f32,
                theme.pill_bg,
                Some(theme.card_border),
            );
            let pad = s(3);
            let th = (sw_h - pad * 2).max(s(8));
            let tx = if is_on {
                sw_rc.right - pad - th
            } else {
                sw_rc.left + pad
            };
            canvas.fill_round_rect(
                &RECT {
                    left: tx,
                    top: sw_rc.top + pad,
                    right: tx + th,
                    bottom: sw_rc.top + pad + th,
                },
                s(2) as f32,
                theme.text_muted,
            );
        }
        y_pos + h
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_pill_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y_pos: i32,
        row_h: i32,
        label: &str,
        label_right_inset: i32,
        divider: bool,
        pills: &[(u32, bool, &str, i32)],
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(row_h);
        if divider {
            self.draw_row_divider(canvas, y_pos);
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y_pos,
                right: self.w - self.pad_x - s(label_right_inset),
                bottom: y_pos + h,
            };
            draw_text(
                canvas.hdc(),
                label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(canvas.hdc(), self.font_pill);
            let mut rx = self.w - self.pad_x;
            for &(cmd, active, lbl, width) in pills {
                let pr = RECT {
                    left: rx - s(width),
                    top: y_pos + s(4),
                    right: rx,
                    bottom: y_pos + h - s(4),
                };
                let idx = push_hit(hits, pr, cmd, false);
                draw_pill_btn(
                    canvas,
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
        y_pos + h
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_action_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y_pos: i32,
        row_h: i32,
        label: &str,
        divider: bool,
        buttons: &[(u32, &str, i32, bool)],
        hits: &mut Vec<HitBox>,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(row_h);
        if divider {
            self.draw_row_divider(canvas, y_pos);
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_pill);
            let mut rx = self.w - self.pad_x;
            for &(cmd, lbl, width, hides_popup) in buttons {
                let br = RECT {
                    left: rx - s(width),
                    top: y_pos + s(4),
                    right: rx,
                    bottom: y_pos + h - s(4),
                };
                let idx = push_hit(hits, br, cmd, hides_popup);
                draw_pill_btn(
                    canvas,
                    &br,
                    lbl,
                    false,
                    self.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
                rx = br.left - s(4);
            }
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y_pos,
                right: (rx - s(2)).max(self.pad_x),
                bottom: y_pos + h,
            };
            draw_text(
                canvas.hdc(),
                label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        y_pos + h
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_toggle_pct_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y_pos: i32,
        row_h: i32,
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
        let h = s(row_h);
        if divider {
            self.draw_row_divider(canvas, y_pos);
        }
        let sw_h = s(18);
        let sw_top = y_pos + (h - sw_h) / 2;
        let sw_rc = RECT {
            left: self.w - self.pad_x - s(36),
            top: sw_top,
            right: self.w - self.pad_x,
            bottom: sw_top + sw_h,
        };
        let sw_idx = push_hit(hits, sw_rc, toggle_cmd, false);
        draw_fluent_toggle(
            canvas,
            &sw_rc,
            is_on,
            self.hover_blend.amount(HoverTarget::SettingItem(sw_idx)),
            theme,
            s,
        );
        unsafe {
            SelectObject(canvas.hdc(), self.font_pill);
            let mut rx = sw_rc.left - s(8);
            for &(cmd, val, width) in pills {
                let pr = RECT {
                    left: rx - s(width),
                    top: y_pos + s(6),
                    right: rx,
                    bottom: y_pos + h - s(6),
                };
                let idx = push_hit(hits, pr, cmd, false);
                draw_pill_btn(
                    canvas,
                    &pr,
                    &format_percent(val),
                    selected == val,
                    self.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    theme,
                    s,
                );
                rx = pr.left - s(3);
            }
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y_pos,
                right: rx - s(4),
                bottom: y_pos + h,
            };
            draw_text(
                canvas.hdc(),
                label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        y_pos + h
    }

    unsafe fn draw_body_text(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y_pos: i32,
        row_h: i32,
        text: &str,
        divider: bool,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(row_h);
        if divider {
            self.draw_row_divider(canvas, y_pos);
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_row);
            let mut rc = RECT {
                left: self.pad_x,
                top: y_pos + s(3),
                right: self.w - self.pad_x,
                bottom: y_pos + h - s(2),
            };
            draw_text(
                canvas.hdc(),
                text,
                &mut rc,
                theme.text_secondary,
                DT_LEFT | DT_TOP | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
            );
        }
        y_pos + h
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_info_block(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y_pos: i32,
        row_h: i32,
        title: &str,
        body: &str,
        divider: bool,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(row_h);
        if divider {
            self.draw_row_divider(canvas, y_pos);
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_pill);
            let mut t_rc = RECT {
                left: self.pad_x,
                top: y_pos + s(4),
                right: self.w - self.pad_x,
                bottom: y_pos + s(20),
            };
            draw_text(
                canvas.hdc(),
                title,
                &mut t_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(canvas.hdc(), self.font_row);
            let mut b_rc = RECT {
                left: self.pad_x,
                top: y_pos + s(21),
                right: self.w - self.pad_x,
                bottom: y_pos + h - s(2),
            };
            draw_text(
                canvas.hdc(),
                body,
                &mut b_rc,
                theme.text_secondary,
                DT_LEFT | DT_TOP | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
            );
        }
        y_pos + h
    }

    unsafe fn draw_info_line(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y_pos: i32,
        row_h: i32,
        text: &str,
        divider: bool,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(row_h);
        if divider {
            self.draw_row_divider(canvas, y_pos);
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_row);
            let mut rc = RECT {
                left: self.pad_x,
                top: y_pos,
                right: self.w - self.pad_x,
                bottom: y_pos + h,
            };
            draw_text(
                canvas.hdc(),
                text,
                &mut rc,
                theme.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        y_pos + h
    }

    unsafe fn draw_info_value_row(
        &self,
        canvas: &mut PopupCanvas<'_>,
        y_pos: i32,
        row_h: i32,
        label: &str,
        value: &str,
        divider: bool,
    ) -> i32 {
        let s = self.s;
        let theme = self.theme;
        let h = s(row_h);
        if divider {
            self.draw_row_divider(canvas, y_pos);
        }
        unsafe {
            SelectObject(canvas.hdc(), self.font_row);
            let mut l_rc = RECT {
                left: self.pad_x,
                top: y_pos,
                right: self.w - self.pad_x - s(120),
                bottom: y_pos + h,
            };
            draw_text(
                canvas.hdc(),
                label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(canvas.hdc(), self.font_pill);
            let mut v_rc = RECT {
                left: self.w - self.pad_x - s(150),
                top: y_pos,
                right: self.w - self.pad_x,
                bottom: y_pos + h,
            };
            draw_text(
                canvas.hdc(),
                value,
                &mut v_rc,
                theme.accent,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        y_pos + h
    }
}

pub(super) unsafe fn paint_settings_view(
    canvas: &mut PopupCanvas<'_>,
    w: i32,
    h: i32,
    s: &impl Fn(i32) -> i32,
    theme: &ThemeColors,
    state: &mut PopupState,
) -> i32 {
    let icon_scale = s(100) as f32 / 100.0;
    unsafe {
        let ui_font =
            crate::rustyfiles_sync::effective_ui_font(&state.config.ui_font, !theme.light);
        let font_title = create_ui_font(&ui_font, s(14), FW_SEMIBOLD as i32);
        let font_row = create_ui_font(&ui_font, s(13), FW_NORMAL as i32);
        let font_pill = create_ui_font(&ui_font, s(11), FW_SEMIBOLD as i32);

        let s_tr = tr();
        let hover_blend = state.hover_blend();
        let pad_x = s(16);
        let header_h = s(46);

        // Header: bare vector back arrow + title + version
        let bbtn = RECT {
            left: pad_x - s(4),
            top: s(9),
            right: pad_x + s(24),
            bottom: s(37),
        };
        state.back_rect = bbtn;
        let b_hov = hover_blend.amount(HoverTarget::BackBtn);
        draw_hover_box(
            canvas,
            &bbtn,
            s(3) as f32,
            theme.bg,
            theme.card_hover,
            b_hov,
        );
        draw_chrome_icon(
            canvas,
            (bbtn.left + bbtn.right) as f32 * 0.5,
            (bbtn.top + bbtn.bottom) as f32 * 0.5,
            icon_scale,
            ChromeIcon::Back,
            blend_color(theme.text_secondary, theme.text_primary, b_hov),
        );

        let old_font = SelectObject(canvas.hdc(), font_title);
        let mut t_rc = RECT {
            left: bbtn.right + s(6),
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

        SelectObject(canvas.hdc(), font_pill);
        let mut v_rc = RECT {
            left: w - s(84),
            top: s(9),
            right: w - pad_x,
            bottom: s(37),
        };
        draw_text(
            canvas.hdc(),
            concat!("v", env!("CARGO_PKG_VERSION")),
            &mut v_rc,
            theme.text_muted,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );

        canvas.fill_rect(
            &RECT {
                left: 0,
                top: header_h - 1,
                right: w,
                bottom: header_h,
            },
            theme.divider,
        );

        state.setting_hits.clear();
        let mut y = header_h;

        // Flat Swiss underline tab bar, or RustyFiles segmented tabs in add-on mode.
        {
            let tab_h = s(32);
            let tab_w = w / 3;
            let track = RECT {
                left: pad_x,
                top: y + s(3),
                right: w - pad_x,
                bottom: y + tab_h - s(3),
            };
            if theme.addon {
                draw_round_box(
                    canvas,
                    &track,
                    s(8) as f32,
                    theme.card_hover,
                    Some(theme.card_border),
                );
            }
            SelectObject(canvas.hdc(), font_pill);
            let seam = s(2);
            let seg_inset = s(4);
            for (i, (tab, lbl)) in [
                (SettingsTab::Appearance, s_tr.tab_appearance),
                (SettingsTab::Notifications, s_tr.tab_notifications),
                (SettingsTab::System, s_tr.tab_system),
            ]
            .into_iter()
            .enumerate()
            {
                let left = (i as i32) * tab_w;
                let right = if i == 2 { w } else { left + tab_w };
                let tr = RECT {
                    left,
                    top: y,
                    right,
                    bottom: y + tab_h,
                };
                state.tab_rects[i] = tr;
                let active = state.settings_tab == tab;
                let hov = hover_blend.amount(HoverTarget::SettingsTab(tab));
                if theme.addon {
                    let seg_w = (track.right - track.left - seg_inset * 2 - seam * 2) / 3;
                    let seg = RECT {
                        left: track.left + seg_inset + i as i32 * (seg_w + seam),
                        top: track.top + s(2),
                        right: track.left + seg_inset + i as i32 * (seg_w + seam) + seg_w,
                        bottom: track.bottom - s(2),
                    };
                    if active {
                        draw_round_box(
                            canvas,
                            &seg,
                            s(6) as f32,
                            theme.pill_active_bg,
                            Some(theme.accent),
                        );
                    } else if hov > 0.004 {
                        draw_round_box(
                            canvas,
                            &seg,
                            s(6) as f32,
                            blend_color(theme.card_hover, theme.btn_hover, hov),
                            None,
                        );
                    }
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
                    continue;
                }
                if !active && hov > 0.004 {
                    canvas.fill_rect(&tr, blend_color(theme.bg, theme.card_hover, hov));
                }
                let mut txt_rc = tr;
                draw_text(
                    canvas.hdc(),
                    lbl,
                    &mut txt_rc,
                    if active {
                        theme.text_primary
                    } else {
                        blend_color(theme.text_muted, theme.text_primary, hov)
                    },
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                if active {
                    canvas.fill_rect(
                        &RECT {
                            left: tr.left + s(12),
                            top: tr.bottom - s(2),
                            right: tr.right - s(12),
                            bottom: tr.bottom,
                        },
                        theme.accent,
                    );
                }
            }
            y += tab_h;
            if !theme.addon {
                canvas.fill_rect(
                    &RECT {
                        left: 0,
                        top: y - 1,
                        right: w,
                        bottom: y,
                    },
                    theme.card_border,
                );
            }
        }

        let body_top = y;
        let body_bottom = (h - s(44)).max(body_top);
        state.max_scroll_y = (settings_content_height(state, s) - h).max(0);
        state.scroll_y = state.scroll_y.clamp(0, state.max_scroll_y);
        y -= state.scroll_y;
        let saved_dc = SaveDC(canvas.hdc());
        IntersectClipRect(canvas.hdc(), 0, body_top, w, body_bottom);
        let prev_clip = canvas.clip_rect();
        canvas.set_clip(RECT {
            left: 0,
            top: body_top,
            right: w,
            bottom: body_bottom,
        });

        let ctx = SettingsTabCtx {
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
            SettingsTab::Appearance => paint_appearance_tab(&ctx, canvas, state, y),
            SettingsTab::Notifications => paint_notifications_tab(&ctx, canvas, state, y),
            SettingsTab::System => paint_system_tab(&ctx, canvas, state, y),
        };

        let total_content_h = (content_bottom + state.scroll_y - body_top).max(1);
        if state.max_scroll_y > 0 {
            let track_top = body_top + s(4);
            let track_bot = (body_bottom - s(4)).max(track_top + s(24));
            let track_h = (track_bot - track_top).max(s(24));
            let viewport_h = (body_bottom - body_top).max(1);
            let thumb_h = ((viewport_h as f32 / total_content_h as f32) * track_h as f32)
                .round()
                .clamp(s(20) as f32, track_h as f32) as i32;
            let travel = (track_h - thumb_h).max(1);
            let thumb_y = track_top
                + ((state.scroll_y as f32 / state.max_scroll_y as f32) * travel as f32).round()
                    as i32;
            canvas.fill_rect(
                &RECT {
                    left: w - s(3),
                    top: thumb_y,
                    right: w - s(1),
                    bottom: thumb_y + thumb_h,
                },
                theme.text_muted,
            );
        }
        canvas.restore_clip(prev_clip);
        RestoreDC(canvas.hdc(), saved_dc);

        for hit in &mut state.setting_hits {
            hit.rect.top = hit.rect.top.max(body_top);
            hit.rect.bottom = hit.rect.bottom.min(body_bottom);
        }

        paint_settings_footer(&ctx, canvas, h, state);

        SelectObject(canvas.hdc(), old_font);
        DeleteObject(font_title);
        DeleteObject(font_row);
        DeleteObject(font_pill);
        content_bottom + state.scroll_y
    }
}

unsafe fn paint_appearance_tab<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let s = ctx.s;
    let s_tr = ctx.s_tr;
    let theme = ctx.theme;
    unsafe {
        if crate::addon_look::is_addon() {
            y = ctx.draw_toggle_row(
                canvas,
                y,
                30,
                s_tr.addon_follows_rustyfiles,
                state.config.follow_rustyfiles_look,
                crate::tray::CMD_TOGGLE_ADDON_LOOK,
                false,
                &mut state.setting_hits,
            );
        }
        if theme.addon {
            y = ctx.draw_body_text(canvas, y, 46, s_tr.addon_follows_rustyfiles_body, false);
            let material = state
                .addon
                .as_ref()
                .map_or(crate::addon_look::Material::Solid, |a| a.effective);
            let material_lbl = match material {
                crate::addon_look::Material::Solid => s_tr.addon_material_solid,
                crate::addon_look::Material::Acrylic => s_tr.addon_material_acrylic,
                crate::addon_look::Material::Mica => s_tr.addon_material_mica,
                crate::addon_look::Material::MicaAlt => s_tr.addon_material_mica_alt,
                crate::addon_look::Material::Glass => s_tr.addon_material_glass,
            };
            y = ctx.draw_info_value_row(
                canvas,
                y,
                30,
                s_tr.addon_material_label,
                material_lbl,
                true,
            );
        }
        if !theme.addon {
            // Core appearance rows (compact, zero scroll)
            y = ctx.draw_pill_row(
                canvas,
                y,
                32,
                s_tr.theme_label,
                216,
                false,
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

            // Accent swatches (crisp monochrome/signal dots)
            ctx.draw_row_divider(canvas, y);
            let row_h = s(32);
            SelectObject(canvas.hdc(), ctx.font_row);
            let mut l_rc = RECT {
                left: ctx.pad_x,
                top: y,
                right: ctx.pad_x + s(120),
                bottom: y + row_h,
            };
            draw_text(
                canvas.hdc(),
                s_tr.accent_label,
                &mut l_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let d = s(18);
            let mut rx = ctx.w - ctx.pad_x;
            let cy = (y + row_h / 2) as f32;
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
                    top: y + (row_h - d) / 2,
                    right: rx,
                    bottom: y + (row_h - d) / 2 + d,
                };
                let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                let active = state.config.accent == apref;
                let hovered = ctx.hover_blend.amount(HoverTarget::SettingItem(idx));
                let cx = (pr.left + pr.right) as f32 * 0.5;
                let r = (d as f32) * 0.5 - 2.0;
                if active {
                    canvas.stroke_circle(cx, cy, r + 2.2, 1.5, theme.text_primary);
                } else if hovered > 0.05 {
                    canvas.stroke_circle(
                        cx,
                        cy,
                        r + 1.8,
                        1.2,
                        blend_color(theme.card_border, theme.text_secondary, hovered),
                    );
                }
                canvas.fill_circle(cx, cy, r, rgb(sr, sg, sb));
                rx = pr.left - s(7);
            }
            y += row_h;
        }

        // Taskbar core controls
        canvas.fill_rect(
            &RECT {
                left: 0,
                top: y,
                right: ctx.w,
                bottom: y + 1,
            },
            theme.card_border,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.menu_taskbar_bar,
            state.config.show_taskbar_bar,
            if state.config.hide_tray_icons {
                0
            } else {
                CMD_TOGGLE_BAR
            },
            false,
            &mut state.setting_hits,
        );
        ctx.draw_row_divider(canvas, y);
        y = paint_style_row(ctx, canvas, state, y);
        if state.config.taskbar_style == TaskbarStyle::Ring {
            y = ctx.draw_toggle_row(
                canvas,
                y,
                30,
                s_tr.thin_ring_label,
                state.config.thin_ring_bar,
                CMD_TOGGLE_THIN_RING,
                true,
                &mut state.setting_hits,
            );
        }
        y = ctx.draw_pill_row(
            canvas,
            y,
            30,
            s_tr.scale_label,
            184,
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
        );
        y = ctx.draw_pill_row(
            canvas,
            y,
            30,
            s_tr.spacing_label,
            184,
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
        );
        y = ctx.draw_pill_row(
            canvas,
            y,
            32,
            s_tr.pos_label,
            132,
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
        );
        if state.monitor_count > 1 && state.config.taskbar_floating.is_none() {
            ctx.draw_row_divider(canvas, y);
            y = paint_monitor_row(ctx, canvas, state, y);
            if state.config.taskbar_monitor == crate::config::TASKBAR_MONITOR_ALL {
                y = ctx.draw_toggle_row(
                    canvas,
                    y,
                    30,
                    s_tr.match_primary_size,
                    state.config.match_primary_size,
                    crate::tray::CMD_TOGGLE_MATCH_PRIMARY_SIZE,
                    true,
                    &mut state.setting_hits,
                );
            }
        }

        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.allow_dragging_label,
            state.config.taskbar_draggable,
            crate::tray::CMD_TOGGLE_TASKBAR_DRAGGABLE,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.show_floating_over_fullscreen_label,
            state.config.taskbar_show_over_fullscreen,
            crate::tray::CMD_TOGGLE_TASKBAR_SHOW_OVER_FULLSCREEN,
            true,
            &mut state.setting_hits,
        );

        // Progressive disclosure: Advanced Appearance
        y = ctx.draw_advanced_toggle_row(
            canvas,
            y,
            state.appearance_advanced,
            CMD_LOCAL_TOGGLE_APPEARANCE_ADV,
            &mut state.setting_hits,
        );
        if !state.appearance_advanced {
            return y;
        }

        if !theme.addon {
            y = paint_font_panel(ctx, canvas, state, y);
            ctx.draw_row_divider(canvas, y);
        }
        y = ctx.draw_pill_row(
            canvas,
            y,
            30,
            s_tr.taskbar_tone_label,
            204,
            false,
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
        y = ctx.draw_pill_row(
            canvas,
            y,
            32,
            s_tr.animations_label,
            172,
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
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.bar_pill_label,
            state.config.taskbar_pill_bg,
            CMD_TOGGLE_BAR_PILL,
            true,
            &mut state.setting_hits,
        );
        let op_pct = crate::config::normalize_taskbar_opacity(state.config.taskbar_opacity_pct);
        let op50 = format_percent(50);
        let op75 = format_percent(75);
        let op100 = format_percent(100);
        y = ctx.draw_pill_row(
            canvas,
            y,
            30,
            s_tr.bar_opacity_label,
            166,
            true,
            &[
                (crate::tray::CMD_OPACITY_100, op_pct == 100, &op100, 50),
                (crate::tray::CMD_OPACITY_75, op_pct == 75, &op75, 50),
                (crate::tray::CMD_OPACITY_50, op_pct == 50, &op50, 50),
            ],
            &mut state.setting_hits,
        );
        if !theme.addon {
            y = ctx.draw_toggle_row(
                canvas,
                y,
                30,
                s_tr.glass_effect_label,
                state.config.glass_effect,
                CMD_TOGGLE_GLASS,
                true,
                &mut state.setting_hits,
            );
        }
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.monochrome_bar_label,
            state.config.monochrome_bar,
            CMD_TOGGLE_MONOCHROME,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.brand_colors_label,
            state.config.brand_colors_bar,
            CMD_TOGGLE_BRAND_COLORS,
            true,
            &mut state.setting_hits,
        );
        let (cy, cr) = (state.config.color_yellow_pct, state.config.color_red_pct);
        y = ctx.draw_pill_row(
            canvas,
            y,
            30,
            s_tr.color_levels_label,
            166,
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
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.menu_multi_tray_icons,
            state.config.multi_icon_mode && !state.config.hide_tray_icons,
            CMD_TOGGLE_MULTI,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.menu_hide_tray_icons,
            state.config.hide_tray_icons,
            CMD_TOGGLE_HIDE_TRAY,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.hide_sleeping_label,
            state.config.hide_sleeping_bar,
            CMD_TOGGLE_HIDE_SLEEPING,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.hide_disconnected_label,
            state.config.hide_disconnected_bar,
            CMD_TOGGLE_HIDE_DISCONNECTED,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.only_low_charging_bar_label,
            state.config.only_low_or_charging_bar,
            CMD_TOGGLE_ONLY_LOW_CHARGING_BAR,
            true,
            &mut state.setting_hits,
        );
        if state.config.taskbar_floating.is_none() {
            let off = state.config.taskbar_offset_px;
            let cur_lbl = if off > 0 {
                format!("+{off}")
            } else {
                off.to_string()
            };
            ctx.draw_pill_row(
                canvas,
                y,
                32,
                s_tr.offset_label,
                204,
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
        } else {
            y
        }
    }
}

unsafe fn paint_style_row<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    y: i32,
) -> i32 {
    let s = ctx.s;
    let s_tr = ctx.s_tr;
    let gap = s(4);
    let right = ctx.w - ctx.pad_x;
    let left = (ctx.pad_x + s(100)).min(right - s(120));
    let bw = (right - left - 2 * gap) / 3;
    unsafe {
        SelectObject(canvas.hdc(), ctx.font_row);
        let mut l_rc = RECT {
            left: ctx.pad_x,
            top: y,
            right: (left - s(6)).max(ctx.pad_x),
            bottom: y + s(32),
        };
        draw_text(
            canvas.hdc(),
            s_tr.style_label,
            &mut l_rc,
            ctx.theme.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        SelectObject(canvas.hdc(), ctx.font_pill);
        let items = [
            (CMD_STYLE_FULL, TaskbarStyle::Full, s_tr.style_full),
            (CMD_STYLE_COMPACT, TaskbarStyle::Compact, s_tr.style_compact),
            (
                CMD_STYLE_PERCENT,
                TaskbarStyle::PercentOnly,
                s_tr.style_percent,
            ),
            (CMD_STYLE_RING, TaskbarStyle::Ring, s_tr.style_ring),
            (CMD_STYLE_STACKED, TaskbarStyle::Stacked, s_tr.style_stacked),
            (CMD_STYLE_BAR, TaskbarStyle::Bar, s_tr.style_bar),
        ];
        for (slot, (cmd, style, lbl)) in items.into_iter().enumerate() {
            let bx = left + (slot % 3) as i32 * (bw + gap);
            let by = y + s(5) + (slot / 3) as i32 * s(27);
            let pr = RECT {
                left: bx,
                right: bx + bw,
                top: by,
                bottom: by + s(23),
            };
            let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
            draw_pill_btn(
                canvas,
                &pr,
                lbl,
                state.config.taskbar_style == style,
                ctx.hover_blend.amount(HoverTarget::SettingItem(idx)),
                ctx.theme,
                s,
            );
        }
    }
    y + s(60)
}

unsafe fn paint_monitor_row<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    y: i32,
) -> i32 {
    let s = ctx.s;
    let s_tr = ctx.s_tr;
    let mcount = state
        .monitor_count
        .min((CMD_MONITOR_MAX - CMD_MONITOR_BASE + 1) as usize);
    let total_pills = mcount + 1;
    let mon_row_h = if total_pills > 8 {
        88
    } else if total_pills > 4 {
        60
    } else {
        32
    };
    let gap = s(4);
    let right = ctx.w - ctx.pad_x;
    let left = (ctx.pad_x + s(100)).min(right - s(96));
    let bw = (right - left - 3 * gap) / 4;
    unsafe {
        SelectObject(canvas.hdc(), ctx.font_row);
        let mut l_rc = RECT {
            left: ctx.pad_x,
            top: y,
            right: (left - s(6)).max(ctx.pad_x),
            bottom: y + s(32),
        };
        draw_text(
            canvas.hdc(),
            s_tr.monitor_label,
            &mut l_rc,
            ctx.theme.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        SelectObject(canvas.hdc(), ctx.font_pill);
        let pr = RECT {
            left,
            right: left + bw,
            top: y + s(5),
            bottom: y + s(27),
        };
        let idx = push_hit(&mut state.setting_hits, pr, CMD_MONITOR_ALL, false);
        draw_pill_btn(
            canvas,
            &pr,
            s_tr.monitor_all,
            state.config.taskbar_monitor == crate::config::TASKBAR_MONITOR_ALL,
            ctx.hover_blend.amount(HoverTarget::SettingItem(idx)),
            ctx.theme,
            s,
        );
        for m in 0..mcount {
            let slot = m + 1;
            let bx = left + (slot % 4) as i32 * (bw + gap);
            let by = y + s(5) + (slot / 4) as i32 * s(28);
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
                canvas,
                &pr,
                &lbl,
                state.config.taskbar_monitor as usize == m,
                ctx.hover_blend.amount(HoverTarget::SettingItem(idx)),
                ctx.theme,
                s,
            );
        }
    }
    y + s(mon_row_h)
}

unsafe fn paint_font_panel<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    y: i32,
) -> i32 {
    let s = ctx.s;
    let theme = ctx.theme;
    let rows = (crate::font::PRESETS.len() as i32 + 2) / 3;
    unsafe {
        let preview_font = create_ui_font(crate::font::DEFAULT_FACE, s(12), FW_NORMAL as i32);
        SelectObject(canvas.hdc(), preview_font);
        let mut label = RECT {
            left: ctx.pad_x,
            top: y + s(4),
            right: ctx.w - ctx.pad_x - s(76),
            bottom: y + s(30),
        };
        let choice = format!("{} · {}", ctx.s_tr.font_label, state.config.ui_font);
        draw_text(
            canvas.hdc(),
            &choice,
            &mut label,
            theme.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        let more = RECT {
            left: ctx.w - ctx.pad_x - s(64),
            top: y + s(6),
            right: ctx.w - ctx.pad_x,
            bottom: y + s(28),
        };
        let more_idx = push_hit(&mut state.setting_hits, more, CMD_FONT_CHOOSE, true);
        SelectObject(canvas.hdc(), ctx.font_pill);
        draw_pill_btn(
            canvas,
            &more,
            ctx.s_tr.font_choose,
            false,
            ctx.hover_blend.amount(HoverTarget::SettingItem(more_idx)),
            theme,
            s,
        );
        SelectObject(canvas.hdc(), preview_font);
        let grid_y = y + s(34);
        let gap = s(4);
        let available = ctx.w - 2 * ctx.pad_x - 2 * gap;
        let cell_w = available / 3;
        for (index, face) in crate::font::PRESETS.iter().enumerate() {
            let col = (index % 3) as i32;
            let row = (index / 3) as i32;
            let left = ctx.pad_x + col * (cell_w + gap);
            let top = grid_y + row * s(29);
            let rect = RECT {
                left,
                right: left + cell_w,
                top,
                bottom: top + s(25),
            };
            let cmd = CMD_FONT_PRESET_BASE + index as u32;
            let idx = push_hit(&mut state.setting_hits, rect, cmd, false);
            draw_pill_btn(
                canvas,
                &rect,
                face,
                state.config.ui_font.eq_ignore_ascii_case(face),
                ctx.hover_blend.amount(HoverTarget::SettingItem(idx)),
                theme,
                s,
            );
        }
        SelectObject(canvas.hdc(), ctx.font_row);
        DeleteObject(preview_font);
    }
    y + s(34 + rows * 29 + 8)
}

unsafe fn paint_notifications_tab<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let s = ctx.s;
    let s_tr = ctx.s_tr;
    unsafe {
        y = ctx.draw_toggle_pct_row(
            canvas,
            y,
            34,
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
        );
        y = ctx.draw_toggle_pct_row(
            canvas,
            y,
            34,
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
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.quiet_games_label,
            state.config.quiet_in_games,
            CMD_TOGGLE_QUIET_GAMES,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.low_sound_label,
            state.config.low_battery_sound,
            CMD_TOGGLE_SOUND,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.repeat_critical_label,
            state.config.repeat_critical_notify,
            CMD_TOGGLE_REPEAT_CRITICAL,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.connect_notify_label,
            state.config.connect_notify,
            CMD_TOGGLE_CONNECT_NOTIFY,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.abnormal_drain_label,
            state.config.abnormal_drain_notify,
            crate::tray::CMD_TOGGLE_ABNORMAL_DRAIN,
            true,
            &mut state.setting_hits,
        );
    }

    canvas.fill_rect(
        &RECT {
            left: 0,
            top: y + s(6),
            right: ctx.w,
            bottom: y + s(7),
        },
        ctx.theme.card_border,
    );
    y += s(14);
    unsafe {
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
        y = ctx.draw_action_row(
            canvas,
            y,
            32,
            &sound_lbl,
            false,
            sound_btns,
            &mut state.setting_hits,
        );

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
        ctx.draw_action_row(
            canvas,
            y,
            32,
            &cmd_lbl,
            true,
            cmd_btns,
            &mut state.setting_hits,
        )
    }
}

unsafe fn paint_system_tab<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    y: i32,
) -> i32 {
    unsafe {
        let y = paint_system_general_group(ctx, canvas, state, y);
        let y = ctx.draw_advanced_toggle_row(
            canvas,
            y,
            state.system_advanced,
            CMD_LOCAL_TOGGLE_SYSTEM_ADV,
            &mut state.setting_hits,
        );
        if !state.system_advanced {
            return y;
        }
        let y = paint_system_backup_group(ctx, canvas, state, y);
        paint_system_providers_group(ctx, canvas, state, y)
    }
}

unsafe fn paint_system_general_group<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let s = ctx.s;
    let s_tr = ctx.s_tr;
    unsafe {
        y = ctx.draw_pill_row(
            canvas,
            y,
            32,
            s_tr.menu_interval,
            194,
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
        );
        ctx.draw_row_divider(canvas, y);
        if ctx.theme.addon {
            y = ctx.draw_info_block(
                canvas,
                y,
                58,
                s_tr.addon_language_title,
                s_tr.addon_language_body,
                false,
            );
        } else {
            SelectObject(canvas.hdc(), ctx.font_pill);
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
            let inner_w = (ctx.w - 2 * ctx.pad_x).max(100);
            let gap = s(4);
            let pill_w = (inner_w - gap * (cols - 1)) / cols;
            let pill_h = s(22);
            for (slot, (cmd, pref, lbl)) in langs.into_iter().enumerate() {
                let col = slot as i32 % cols;
                let row = slot as i32 / cols;
                let lx = ctx.pad_x + col * (pill_w + gap);
                let ly = y + s(5) + row * s(26);
                let pr = RECT {
                    left: lx,
                    top: ly,
                    right: lx + pill_w,
                    bottom: ly + pill_h,
                };
                let idx = push_hit(&mut state.setting_hits, pr, cmd, false);
                draw_pill_btn(
                    canvas,
                    &pr,
                    lbl,
                    state.config.language == pref,
                    ctx.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    ctx.theme,
                    s,
                );
            }
            y += s(58);
        }
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.hotkey_label,
            state.hotkey_active,
            CMD_TOGGLE_HOTKEY,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.menu_autostart,
            state.autostart_on,
            CMD_TOGGLE_AUTOSTART,
            true,
            &mut state.setting_hits,
        );
        if crate::addon_look::is_addon() {
            y = ctx.draw_info_line(canvas, y, 30, s_tr.addon_updates_by_rustyfiles, true);
        } else {
            y = ctx.draw_toggle_row(
                canvas,
                y,
                30,
                s_tr.auto_update_label,
                state.config.auto_check_updates,
                CMD_TOGGLE_AUTO_UPDATE,
                true,
                &mut state.setting_hits,
            );
            if state.config.auto_check_updates {
                y = ctx.draw_toggle_row(
                    canvas,
                    y,
                    30,
                    s_tr.auto_install_update_label,
                    state.config.auto_install_updates,
                    CMD_TOGGLE_AUTO_INSTALL,
                    true,
                    &mut state.setting_hits,
                );
            }
        }
        if !state.config.hidden_devices.is_empty() {
            ctx.draw_row_divider(canvas, y);
            let hid_lbl = format!(
                "{}: {}",
                s_tr.hidden_devices_label,
                state.config.hidden_devices.len()
            );
            y = ctx.draw_action_row(
                canvas,
                y + s(2),
                32,
                &hid_lbl,
                false,
                &[(CMD_UNHIDE_ALL_DEVICES, s_tr.btn_show_all, 106, false)],
                &mut state.setting_hits,
            );
        }
    }
    y
}

unsafe fn paint_system_backup_group<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let s_tr = ctx.s_tr;
    unsafe {
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.sys_battery_label,
            state.config.show_system_battery,
            CMD_TOGGLE_SYS_BATTERY,
            false,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.export_json_label,
            state.config.export_status_json,
            CMD_TOGGLE_EXPORT_JSON,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.rtss_osd_label,
            state.config.rtss_osd,
            crate::tray::CMD_TOGGLE_RTSS_OSD,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.hwinfo_sensors_label,
            state.config.hwinfo_sensors,
            crate::tray::CMD_TOGGLE_HWINFO_SENSORS,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_action_row(
            canvas,
            y,
            32,
            s_tr.backup_label,
            true,
            &[
                (CMD_IMPORT_CONFIG, s_tr.btn_import, 68, true),
                (CMD_EXPORT_CONFIG, s_tr.btn_export, 68, true),
            ],
            &mut state.setting_hits,
        );
        y = ctx.draw_action_row(
            canvas,
            y,
            32,
            s_tr.history_export_label,
            true,
            &[(
                crate::tray::CMD_EXPORT_HISTORY_CSV,
                s_tr.btn_export,
                72,
                true,
            )],
            &mut state.setting_hits,
        );
        y = ctx.draw_action_row(
            canvas,
            y,
            32,
            s_tr.custom_devices_label,
            true,
            &[(
                crate::tray::CMD_OPEN_CUSTOM_DEVICES,
                s_tr.btn_open,
                72,
                true,
            )],
            &mut state.setting_hits,
        );
    }
    y
}

unsafe fn paint_system_providers_group<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    state: &mut PopupState,
    mut y: i32,
) -> i32 {
    let s = ctx.s;
    let s_tr = ctx.s_tr;
    unsafe {
        y = ctx.draw_toggle_row(
            canvas,
            y,
            30,
            s_tr.probe_unknown_label,
            state.config.probe_unknown_devices,
            CMD_TOGGLE_PROBE_UNKNOWN,
            true,
            &mut state.setting_hits,
        );
        y = ctx.draw_pill_row(
            canvas,
            y,
            32,
            s_tr.bt_idle_label,
            190,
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
        );
        ctx.draw_row_divider(canvas, y);
        SelectObject(canvas.hdc(), ctx.font_pill);
        let mut p_lbl = RECT {
            left: ctx.pad_x,
            top: y + s(4),
            right: ctx.w - ctx.pad_x,
            bottom: y + s(20),
        };
        draw_text(
            canvas.hdc(),
            s_tr.providers_label,
            &mut p_lbl,
            ctx.theme.text_muted,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        y += s(20);
        let cols = 4i32;
        let inner_w = (ctx.w - 2 * ctx.pad_x).max(100);
        let gap = s(4);
        let pill_w = (inner_w - gap * (cols - 1)) / cols;
        let pill_h = s(22);
        for (i, (key, label)) in crate::config::PROVIDER_GROUPS.iter().enumerate() {
            let col = i as i32 % cols;
            let row = i as i32 / cols;
            let lx = ctx.pad_x + col * (pill_w + gap);
            let ly = y + s(6) + row * s(26);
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
                canvas,
                &pr,
                chip_label,
                enabled,
                ctx.hover_blend.amount(HoverTarget::SettingItem(idx)),
                ctx.theme,
                s,
            );
        }
        y += s(60);
    }
    y
}

unsafe fn paint_settings_footer<S: Fn(i32) -> i32>(
    ctx: &SettingsTabCtx<'_, S>,
    canvas: &mut PopupCanvas<'_>,
    h: i32,
    state: &mut PopupState,
) {
    let s = ctx.s;
    canvas.fill_rect(
        &RECT {
            left: 0,
            top: h - s(44),
            right: ctx.w,
            bottom: h - s(43),
        },
        ctx.theme.card_border,
    );
    let footer_gap = s(8);
    let rep_w = s(112);
    let rep_btn = RECT {
        left: ctx.pad_x,
        top: h - s(35),
        right: ctx.pad_x + rep_w,
        bottom: h - s(9),
    };
    let upd_btn = RECT {
        left: rep_btn.right + footer_gap,
        top: h - s(35),
        right: ctx.w - ctx.pad_x,
        bottom: h - s(9),
    };
    unsafe {
        SelectObject(canvas.hdc(), ctx.font_pill);
        let rep_idx = push_hit(&mut state.setting_hits, rep_btn, CMD_REPORT_DEVICE, true);
        draw_pill_btn(
            canvas,
            &rep_btn,
            ctx.s_tr.btn_report_device,
            false,
            ctx.hover_blend.amount(HoverTarget::SettingItem(rep_idx)),
            ctx.theme,
            s,
        );
        if !crate::addon_look::is_addon() {
            if state.installing_update || state.checking_updates {
                let label = if state.installing_update {
                    ctx.s_tr.menu_installing_update
                } else {
                    ctx.s_tr.menu_checking_updates
                };
                draw_pill_btn(canvas, &upd_btn, label, false, 0.0, ctx.theme, s);
            } else if let Some(ref info) = state.available_update {
                let lbl = format!("{} ({})", ctx.s_tr.menu_update_available, info.tag);
                let idx = push_hit(&mut state.setting_hits, upd_btn, CMD_OPEN_UPDATE, false);
                draw_pill_btn(
                    canvas,
                    &upd_btn,
                    &lbl,
                    true,
                    ctx.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    ctx.theme,
                    s,
                );
            } else {
                let lbl = ctx.s_tr.menu_check_updates;
                let idx = push_hit(&mut state.setting_hits, upd_btn, CMD_CHECK_UPDATES, false);
                draw_pill_btn(
                    canvas,
                    &upd_btn,
                    lbl,
                    false,
                    ctx.hover_blend.amount(HoverTarget::SettingItem(idx)),
                    ctx.theme,
                    s,
                );
            }
        }
    }
}

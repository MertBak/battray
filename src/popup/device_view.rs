use super::*;

pub(super) unsafe fn paint_devices_view(
    mem_dc: HDC,
    w: i32,
    h: i32,
    s: &impl Fn(i32) -> i32,
    theme: &ThemeColors,
    state: &mut PopupState,
) {
    unsafe {
        let font_title = create_ui_font(&state.config.ui_font, s(15), FW_SEMIBOLD as i32);
        let font_name = create_ui_font(&state.config.ui_font, s(14), FW_SEMIBOLD as i32);
        let font_pct = create_ui_font(&state.config.ui_font, s(18), FW_BOLD as i32);
        let font_sub = create_ui_font(&state.config.ui_font, s(12), FW_NORMAL as i32);
        let font_small = create_ui_font(&state.config.ui_font, s(11), FW_NORMAL as i32);
        let font_sym = create_ui_font(crate::font::DEFAULT_FACE, s(15), FW_SEMIBOLD as i32);

        let pad_x = s(14);
        let header_h = s(48);

        let old_font = SelectObject(mem_dc, font_title);
        let mut title_rc = RECT {
            left: pad_x,
            top: s(10),
            right: w - s(84),
            bottom: s(38),
        };
        let s_tr = tr();
        let hover = state.hover_blend();
        let header_title = if state.devices.is_empty() {
            s_tr.title.to_string()
        } else {
            let unit = if state.devices.len() == 1 {
                s_tr.device_singular
            } else {
                s_tr.device_plural
            };
            format!("{}  ·  {} {}", s_tr.title, state.devices.len(), unit)
        };
        draw_text(
            mem_dc,
            &header_title,
            &mut title_rc,
            theme.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        // Settings gear button
        let sbtn = RECT {
            left: w - pad_x - s(28),
            top: s(10),
            right: w - pad_x,
            bottom: s(38),
        };
        state.settings_rect = sbtn;
        draw_hover_box(
            mem_dc,
            &sbtn,
            s(8),
            theme.bg,
            theme.btn_hover,
            hover.amount(HoverTarget::SettingsBtn),
        );
        SelectObject(mem_dc, font_sym);
        let mut sbtn_txt = sbtn;
        draw_text(
            mem_dc,
            "⚙",
            &mut sbtn_txt,
            theme.text_primary,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        // Refresh button
        let rbtn = RECT {
            left: sbtn.left - s(32),
            top: s(10),
            right: sbtn.left - s(4),
            bottom: s(38),
        };
        state.refresh_rect = rbtn;
        draw_hover_box(
            mem_dc,
            &rbtn,
            s(8),
            theme.bg,
            theme.btn_hover,
            hover.amount(HoverTarget::RefreshBtn),
        );
        let mut rbtn_txt = rbtn;
        draw_text(
            mem_dc,
            "↻",
            &mut rbtn_txt,
            theme.text_primary,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        // Divider
        let div_brush = CreateSolidBrush(theme.divider);
        let div_rc = RECT {
            left: pad_x,
            top: header_h - 1,
            right: w - pad_x,
            bottom: header_h,
        };
        FillRect(mem_dc, &div_rc, div_brush);

        // Device cards (clipped & scrollable between header and footer)
        let footer_top = h - s(42);
        state.cards_clip_top = header_h;
        state.cards_clip_bottom = footer_top;
        state.card_pin_rects.clear();
        state.painted_device_ids.clear();
        state.detail_hits.clear();
        state.chart_range_rect = None;
        state.chart_rect = None;
        state.card_icon_rects.clear();
        state.card_up_rects.clear();
        state.card_down_rects.clear();
        state.card_rename_rects.clear();
        state.card_thresh_rects.clear();
        state.card_expand_rects.clear();
        state.card_hide_rects.clear();
        let card_h = s(92);
        let gap = s(8);
        let dev_count = state.devices.len();
        let frame_time = Instant::now();
        let total_cards_h = if dev_count == 0 {
            s(78)
        } else {
            let sum_h: i32 = state
                .devices
                .iter()
                .map(|d| {
                    card_h
                        + (s(expanded_extra(d)) as f32 * state.card_level(&d.id, frame_time))
                            .round() as i32
                })
                .sum();
            sum_h + ((dev_count as i32 - 1).max(0)) * gap
        };
        let viewport_h = (footer_top - header_h - s(24)).max(s(40));
        state.max_scroll_y = (total_cards_h - viewport_h).max(0);
        state.scroll_y = state.scroll_y.clamp(0, state.max_scroll_y);

        let saved_dc = SaveDC(mem_dc);
        IntersectClipRect(mem_dc, 0, header_h, w, footer_top);
        let mut y = header_h + s(12) - state.scroll_y;

        if state.devices.is_empty() {
            let empty_rc = RECT {
                left: pad_x,
                top: y,
                right: w - pad_x,
                bottom: y + s(78),
            };
            draw_round_box(
                mem_dc,
                &empty_rc,
                s(10),
                theme.card_bg,
                Some(theme.card_border),
            );
            SelectObject(mem_dc, font_sub);
            let mut msg_rc = empty_rc;
            draw_text(
                mem_dc,
                s_tr.no_devices,
                &mut msg_rc,
                theme.text_secondary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        } else {
            let pinned_id = state.config.pinned_device_id.as_deref();
            for (idx, dev) in state.devices.iter().enumerate() {
                let is_expanded = state.expanded_device_id.as_deref() == Some(dev.id.as_str());
                let level = state.card_level(&dev.id, frame_time);
                let this_card_h = card_h + (s(expanded_extra(dev)) as f32 * level).round() as i32;
                let card_rc = RECT {
                    left: pad_x,
                    top: y,
                    right: w - pad_x,
                    bottom: y + this_card_h,
                };
                // Only the fixed portion of the card selects/pins the device.
                // Animated details must not fall through to the pin action.
                state.card_pin_rects.push(RECT {
                    bottom: card_rc.top + card_h,
                    ..card_rc
                });
                state.painted_device_ids.push(dev.id.clone());

                let is_pinned = pinned_id == Some(dev.id.as_str());
                let hover_amount = hover.amount_for(|target| {
                    matches!(
                        target,
                        HoverTarget::Card(i)
                            | HoverTarget::CardIcon(i)
                            | HoverTarget::CardUp(i)
                            | HoverTarget::CardDown(i)
                            | HoverTarget::CardRename(i)
                            | HoverTarget::CardThresh(i)
                            | HoverTarget::CardExpand(i)
                            | HoverTarget::CardHide(i) if i == idx
                    )
                });
                let fill = blend_color(theme.card_bg, theme.card_hover, hover_amount);
                let border = if is_pinned {
                    theme.card_pinned_border
                } else {
                    theme.card_border
                };
                draw_round_box(mem_dc, &card_rc, s(10), fill, Some(border));

                let icon_box = RECT {
                    left: card_rc.left + s(10),
                    top: card_rc.top + s(11),
                    right: card_rc.left + s(46),
                    bottom: card_rc.top + s(47),
                };
                let (kr, kg, kb) = kind_accent_rgb(dev.kind);
                let badge_bg = if theme.light {
                    rgb(
                        ((kr as u16 + 255 * 4) / 5) as u8,
                        ((kg as u16 + 255 * 4) / 5) as u8,
                        ((kb as u16 + 255 * 4) / 5) as u8,
                    )
                } else {
                    rgb(
                        ((kr as u16 + 38 * 4) / 5) as u8,
                        ((kg as u16 + 38 * 4) / 5) as u8,
                        ((kb as u16 + 38 * 4) / 5) as u8,
                    )
                };
                let icon_border = if state.hover == HoverTarget::CardIcon(idx) {
                    Some(rgb(kr, kg, kb))
                } else {
                    None
                };
                draw_round_box(mem_dc, &icon_box, s(8), badge_bg, icon_border);
                state
                    .card_icon_rects
                    .push(dev.has_stable_identity().then_some(icon_box));
                draw_device_glyph(
                    mem_dc,
                    (icon_box.left + icon_box.right) / 2,
                    (icon_box.top + icon_box.bottom) / 2,
                    s,
                    dev.kind,
                    rgb(kr, kg, kb),
                );

                let (br, bg_c, bb) = battery_bar_rgb(dev.percent, dev.status);
                let bar_color = rgb(br, bg_c, bb);

                // Device name
                SelectObject(mem_dc, font_name);
                let mut name_rc = RECT {
                    left: icon_box.right + s(10),
                    top: card_rc.top + s(8),
                    right: card_rc.right - s(66),
                    bottom: card_rc.top + s(28),
                };
                draw_text(
                    mem_dc,
                    &dev.name,
                    &mut name_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                // Subtitle with prominent ETA / status
                let mut sub = format!(
                    "{} · {}",
                    connection_label(dev.connection),
                    device_kind_label(dev.kind)
                );
                let sub_col = match dev.status {
                    ChargeStatus::Charging => {
                        sub.push_str(" · ⚡ ");
                        if let Some(eta) = dev.eta_minutes {
                            sub.push_str(&format_charge_eta(eta));
                        } else {
                            sub.push_str(s_tr.charging);
                        }
                        theme.accent
                    }
                    ChargeStatus::Full => {
                        sub.push_str(" · ✓ ");
                        sub.push_str(s_tr.full);
                        theme.eta_fg
                    }
                    ChargeStatus::Sleeping => {
                        sub.push_str(" · ");
                        sub.push_str(s_tr.sleeping);
                        theme.text_secondary
                    }
                    ChargeStatus::Discharging => {
                        if let Some(eta) = dev.eta_minutes {
                            sub.push_str(" · ");
                            sub.push_str(&format_eta(eta));
                            match eta {
                                BatteryEta::Measured(_) => theme.eta_fg,
                                BatteryEta::Estimated(_) => theme.text_secondary,
                            }
                        } else {
                            sub.push_str(" · ");
                            sub.push_str(s_tr.eta_measuring);
                            theme.text_secondary
                        }
                    }
                    ChargeStatus::Disconnected | ChargeStatus::Paused => {
                        sub.push_str(" · ");
                        sub.push_str(if dev.status == ChargeStatus::Paused {
                            s_tr.polling_paused
                        } else {
                            s_tr.device_disconnected
                        });
                        theme.text_secondary
                    }
                    ChargeStatus::Unknown => theme.text_secondary,
                };
                if is_pinned {
                    sub.push_str(" · ★");
                }
                SelectObject(mem_dc, font_sub);
                let mut sub_rc = RECT {
                    left: icon_box.right + s(10),
                    top: card_rc.top + s(28),
                    right: card_rc.right - s(66),
                    bottom: card_rc.top + s(46),
                };
                draw_text(
                    mem_dc,
                    &sub,
                    &mut sub_rc,
                    sub_col,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                // Percentage
                SelectObject(mem_dc, font_pct);
                let pct_str = match dev.percent {
                    Some(p) => format_percent(p),
                    None => "—".to_string(),
                };
                let mut pct_rc = RECT {
                    left: card_rc.right - s(66),
                    top: card_rc.top + s(10),
                    right: card_rc.right - s(12),
                    bottom: card_rc.top + s(40),
                };
                draw_text(
                    mem_dc,
                    &pct_str,
                    &mut pct_rc,
                    bar_color,
                    DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                );

                // Progress bar + optional mini sparkline
                let has_spark = dev.history_points.len() >= 2;
                let spark_w = if has_spark { s(72) } else { 0 };
                let bar_right = if has_spark {
                    card_rc.right - s(12) - spark_w - s(8)
                } else {
                    card_rc.right - s(12)
                };
                let bar_rc = RECT {
                    left: card_rc.left + s(12),
                    top: card_rc.top + s(55),
                    right: bar_right,
                    bottom: card_rc.top + s(61),
                };
                draw_round_box(mem_dc, &bar_rc, s(6), theme.track_bg, None);
                if let Some(p) = dev.percent {
                    let full_w = bar_rc.right - bar_rc.left;
                    let fill_w = (((p as f32) / 100.0) * (full_w as f32)).round() as i32;
                    let fill_w = fill_w.clamp(s(6), full_w);
                    let fill_rc = RECT {
                        left: bar_rc.left,
                        top: bar_rc.top,
                        right: bar_rc.left + fill_w,
                        bottom: bar_rc.bottom,
                    };
                    draw_round_box(mem_dc, &fill_rc, s(6), bar_color, None);
                    if dev.is_charging()
                        && let Some(progress) = charge_progress(state.motion_started)
                    {
                        let band = s(34).max(6);
                        let start = fill_rc.left - band
                            + ((fill_w + band) as f32 * progress).round() as i32;
                        for (segment, brightness) in
                            [0.22, 0.52, 0.85, 0.52, 0.22].into_iter().enumerate()
                        {
                            let left = (start + band * segment as i32 / 5).max(fill_rc.left);
                            let right =
                                (start + band * (segment as i32 + 1) / 5).min(fill_rc.right);
                            if right > left {
                                let shine = RECT {
                                    left,
                                    right,
                                    top: fill_rc.top,
                                    bottom: fill_rc.bottom,
                                };
                                draw_round_box(
                                    mem_dc,
                                    &shine,
                                    s(3),
                                    blend_color(bar_color, rgb(255, 255, 255), brightness),
                                    None,
                                );
                            }
                        }
                    }
                }

                if has_spark {
                    let spark_rc = RECT {
                        left: card_rc.right - s(12) - spark_w,
                        top: card_rc.top + s(50),
                        right: card_rc.right - s(12),
                        bottom: card_rc.top + s(66),
                    };
                    draw_sparkline(mem_dc, &spark_rc, &dev.history_points, bar_color, theme, s);
                }

                // Bottom micro-meta row: "Since charge: X · ~1.3%/h" + quick actions (thresh, ↑, ↓, ✎)
                SelectObject(mem_dc, font_small);
                let rate_stats = if dev.status == ChargeStatus::Discharging
                    && let Some(pct) = dev.percent
                    && let Some(eta) = dev.eta_minutes
                    && pct > 0
                {
                    let eta_mins = match eta {
                        BatteryEta::Measured(m) | BatteryEta::Estimated(m) => m,
                    };
                    if eta_mins > 0 {
                        let drain_hr = (pct as f64) / (eta_mins as f64 / 60.0);
                        let full_hrs = (100.0 / drain_hr).round() as u32;
                        Some((drain_hr, full_hrs))
                    } else {
                        None
                    }
                } else {
                    None
                };
                let meta_text = match (dev.since_charge_mins, rate_stats) {
                    (Some(since_m), Some((drain_hr, _))) => Some(format!(
                        "{}: {} · ~{:.1}{}",
                        s_tr.since_charge_prefix,
                        format_duration_short(since_m),
                        drain_hr,
                        s_tr.rate_per_hour_suffix
                    )),
                    (Some(since_m), None) => Some(format!(
                        "{}: {}",
                        s_tr.since_charge_prefix,
                        format_duration_short(since_m)
                    )),
                    (None, Some((drain_hr, full_hrs))) => Some(format!(
                        "~{:.1}{} · ~{} {}",
                        drain_hr, s_tr.rate_per_hour_suffix, full_hrs, s_tr.life_suffix
                    )),
                    (None, None) => None,
                };
                // Quick actions (Rename, Down, Up)
                let btn_sz = s(20);
                let ren_rc = RECT {
                    left: card_rc.right - s(12) - btn_sz,
                    top: card_rc.top + s(68),
                    right: card_rc.right - s(12),
                    bottom: card_rc.top + s(68) + btn_sz,
                };
                draw_hover_box(
                    mem_dc,
                    &ren_rc,
                    s(4),
                    fill,
                    theme.btn_hover,
                    hover.amount(HoverTarget::CardRename(idx)),
                );
                let mut r_txt = ren_rc;
                draw_text(
                    mem_dc,
                    "✎",
                    &mut r_txt,
                    theme.text_muted,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                state
                    .card_rename_rects
                    .push(dev.has_stable_identity().then_some(ren_rc));

                if dev.has_stable_identity() && idx + 1 < dev_count {
                    let dn_rc = RECT {
                        left: ren_rc.left - s(2) - btn_sz,
                        top: ren_rc.top,
                        right: ren_rc.left - s(2),
                        bottom: ren_rc.bottom,
                    };
                    draw_hover_box(
                        mem_dc,
                        &dn_rc,
                        s(4),
                        fill,
                        theme.btn_hover,
                        hover.amount(HoverTarget::CardDown(idx)),
                    );
                    let mut d_txt = dn_rc;
                    draw_text(
                        mem_dc,
                        "↓",
                        &mut d_txt,
                        theme.text_muted,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    state.card_down_rects.push(Some(dn_rc));
                } else {
                    state.card_down_rects.push(None);
                }

                if idx > 0 {
                    let prev_left = state
                        .card_down_rects
                        .last()
                        .and_then(|o| o.map(|r| r.left))
                        .unwrap_or(ren_rc.left);
                    let up_rc = RECT {
                        left: prev_left - s(2) - btn_sz,
                        top: ren_rc.top,
                        right: prev_left - s(2),
                        bottom: ren_rc.bottom,
                    };
                    draw_hover_box(
                        mem_dc,
                        &up_rc,
                        s(4),
                        fill,
                        theme.btn_hover,
                        hover.amount(HoverTarget::CardUp(idx)),
                    );
                    let mut u_txt = up_rc;
                    draw_text(
                        mem_dc,
                        "↑",
                        &mut u_txt,
                        theme.text_muted,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    state.card_up_rects.push(Some(up_rc));
                } else {
                    state.card_up_rects.push(None);
                }

                // Per-device alert threshold pill (left of Up/Down/Rename)
                let leftmost = state
                    .card_up_rects
                    .last()
                    .and_then(|o| o.map(|r| r.left))
                    .or_else(|| state.card_down_rects.last().and_then(|o| o.map(|r| r.left)))
                    .unwrap_or(ren_rc.left);
                let th_w = s(32);
                let th_rc = RECT {
                    left: leftmost - s(4) - th_w,
                    top: ren_rc.top + s(1),
                    right: leftmost - s(4),
                    bottom: ren_rc.bottom - s(1),
                };
                let is_custom_th = state.config.device_thresholds.contains_key(&dev.id);
                let th_val = state.config.low_threshold_for(&dev.id);
                let th_bg = if is_custom_th {
                    theme.pill_active_bg
                } else {
                    blend_color(
                        theme.pill_bg,
                        theme.btn_hover,
                        hover.amount(HoverTarget::CardThresh(idx)),
                    )
                };
                let th_fg = if is_custom_th {
                    theme.pill_active_fg
                } else {
                    theme.text_muted
                };
                draw_round_box(mem_dc, &th_rc, s(5), th_bg, None);
                let mut th_txt = th_rc;
                draw_text(
                    mem_dc,
                    &format_percent(th_val),
                    &mut th_txt,
                    th_fg,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                state
                    .card_thresh_rects
                    .push(dev.has_stable_identity().then_some(th_rc));

                let exp_rc = RECT {
                    left: th_rc.left - s(4) - btn_sz,
                    top: ren_rc.top,
                    right: th_rc.left - s(4),
                    bottom: ren_rc.bottom,
                };
                draw_hover_box(
                    mem_dc,
                    &exp_rc,
                    s(4),
                    fill,
                    theme.btn_hover,
                    hover.amount(HoverTarget::CardExpand(idx)),
                );
                let mut e_txt = exp_rc;
                draw_text(
                    mem_dc,
                    if is_expanded { "▴" } else { "▾" },
                    &mut e_txt,
                    if is_expanded {
                        theme.accent
                    } else {
                        theme.text_muted
                    },
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                state.card_expand_rects.push(Some(exp_rc));

                let hide_rc = RECT {
                    left: exp_rc.left - s(2) - btn_sz,
                    top: ren_rc.top,
                    right: exp_rc.left - s(2),
                    bottom: ren_rc.bottom,
                };
                draw_hover_box(
                    mem_dc,
                    &hide_rc,
                    s(4),
                    fill,
                    theme.btn_hover,
                    hover.amount(HoverTarget::CardHide(idx)),
                );
                let mut h_txt = hide_rc;
                draw_text(
                    mem_dc,
                    "✕",
                    &mut h_txt,
                    if state.hover == HoverTarget::CardHide(idx) {
                        rgb(248, 113, 113)
                    } else {
                        theme.text_muted
                    },
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                state
                    .card_hide_rects
                    .push(dev.has_stable_identity().then_some(hide_rc));

                // Meta row spans up to the leftmost quick action so long localized
                // strings get the whole remaining width instead of a fixed guess.
                if let Some(meta) = meta_text {
                    let mut meta_rc = RECT {
                        left: card_rc.left + s(12),
                        top: card_rc.top + s(68),
                        right: hide_rc.left - s(6),
                        bottom: card_rc.top + s(88),
                    };
                    draw_text_fitted(
                        mem_dc,
                        &state.config.ui_font,
                        s(11),
                        FW_NORMAL as i32,
                        &meta,
                        &mut meta_rc,
                        theme.text_muted,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                }

                if this_card_h > card_h {
                    let detail_dc = SaveDC(mem_dc);
                    IntersectClipRect(
                        mem_dc,
                        card_rc.left,
                        card_rc.top + card_h,
                        card_rc.right,
                        card_rc.bottom,
                    );
                    let detail_begin = state.detail_hits.len();
                    let ready = level >= 1.0 && is_expanded;
                    let sep_rc = RECT {
                        left: card_rc.left + s(12),
                        top: card_rc.top + s(94),
                        right: card_rc.right - s(12),
                        bottom: card_rc.top + s(95),
                    };
                    FillRect(mem_dc, &sep_rc, div_brush);

                    let stats = state.device_stats.get(&dev.id);
                    let span = if state.show_week {
                        SEVEN_DAYS_SECS
                    } else {
                        ONE_DAY_SECS
                    };
                    let (pts, now) = stats.map_or((&[][..], 0), |st| {
                        let points = if state.show_week {
                            &st.samples_7d
                        } else {
                            &st.samples_24h
                        };
                        (points.as_slice(), st.sampled_at_unix)
                    });
                    let chart_rc = RECT {
                        left: card_rc.left + s(12),
                        top: card_rc.top + s(100),
                        right: card_rc.right - s(12),
                        bottom: card_rc.top + s(166),
                    };
                    if ready {
                        state.chart_rect = Some(chart_rc);
                    }
                    let hovered_x = match state.hover {
                        HoverTarget::ChartSample(x) => Some(x),
                        _ => None,
                    };
                    let chart_color = bar_color;
                    let selected = draw_detail_chart(
                        mem_dc,
                        &chart_rc,
                        pts,
                        (now, span),
                        (chart_color, hovered_x),
                        theme,
                        s,
                    );
                    let range_rc = RECT {
                        left: chart_rc.left + s(4),
                        top: chart_rc.top + s(3),
                        right: chart_rc.left + s(CHART_RANGE_PILL_W + 4),
                        bottom: chart_rc.top + s(23),
                    };
                    if ready {
                        state.chart_range_rect = Some(range_rc);
                    }
                    let period = if state.show_week {
                        s_tr.chart_range_7d_24h
                    } else {
                        s_tr.chart_range_24h_7d
                    };
                    draw_pill_btn(
                        mem_dc,
                        &range_rc,
                        period,
                        false,
                        hover.amount(HoverTarget::ChartRange),
                        theme,
                        s,
                    );
                    if let Some((at, percent)) = selected {
                        let mut sample_rc = RECT {
                            left: range_rc.right + s(3),
                            right: chart_rc.right - s(4),
                            top: range_rc.top,
                            bottom: range_rc.bottom,
                        };
                        draw_text_fitted(
                            mem_dc,
                            &state.config.ui_font,
                            s(11),
                            FW_NORMAL as i32,
                            &chart_sample_label(at, percent, now),
                            &mut sample_rc,
                            theme.text_primary,
                            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                        );
                    }

                    let daily_str = match (
                        stats.and_then(|st| st.daily_drain_pct),
                        stats.and_then(|st| st.full_charge_hours),
                    ) {
                        (Some(d), Some(full_h)) => format!(
                            "~{:.0}%{} · ~{:.0}{}",
                            d.min(999.0),
                            s_tr.daily_avg_suffix,
                            full_h.round().clamp(1.0, 999.0),
                            s_tr.full_charge_life_unit
                        ),
                        (Some(d), None) => {
                            format!("~{:.0}%{}", d.min(999.0), s_tr.daily_avg_suffix)
                        }
                        _ => "—".to_string(),
                    };
                    let mut left_stat = RECT {
                        left: card_rc.left + s(12),
                        top: card_rc.top + s(170),
                        right: card_rc.left + s(164),
                        bottom: card_rc.top + s(188),
                    };
                    draw_text(
                        mem_dc,
                        &daily_str,
                        &mut left_stat,
                        theme.text_secondary,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );

                    let chg_count = stats.map(|st| st.weekly_charges).unwrap_or(0);
                    let chg_str = if let Some(days) = stats.and_then(|st| st.avg_charge_days) {
                        format!(
                            "{}: {} · {}{:.1}{}",
                            s_tr.charges_7d_label,
                            chg_count,
                            s_tr.avg_charge_prefix,
                            days,
                            s_tr.avg_charge_suffix
                        )
                    } else {
                        format!("{}: {}", s_tr.charges_7d_label, chg_count)
                    };
                    let mut right_stat = RECT {
                        left: card_rc.left + s(166),
                        top: card_rc.top + s(170),
                        right: card_rc.right - s(12),
                        bottom: card_rc.top + s(188),
                    };
                    draw_text(
                        mem_dc,
                        &chg_str,
                        &mut right_stat,
                        theme.text_secondary,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );

                    let trend = stats
                        .and_then(|st| st.health_trend)
                        .unwrap_or(BatteryHealthTrend::Calibrating);
                    let (trend_txt, trend_col) = match trend {
                        BatteryHealthTrend::Calibrating => (
                            format!("○ {}: {}", s_tr.health_label, s_tr.health_calibrating),
                            theme.text_muted,
                        ),
                        BatteryHealthTrend::Healthy(d) => (
                            if d > 0 {
                                format!("● {}: {} (+{}%)", s_tr.health_label, s_tr.health_good, d)
                            } else {
                                format!("● {}: {}", s_tr.health_label, s_tr.health_good)
                            },
                            if theme.light {
                                rgb(22, 163, 74)
                            } else {
                                rgb(74, 222, 128)
                            },
                        ),
                        BatteryHealthTrend::ModerateWear(d) => (
                            format!(
                                "▲ {}: {} (+{}%)",
                                s_tr.health_label, s_tr.health_moderate, d
                            ),
                            if theme.light {
                                rgb(180, 120, 4)
                            } else {
                                rgb(250, 204, 21)
                            },
                        ),
                        BatteryHealthTrend::HighWear(d) => (
                            format!("▲ {}: {} (+{}%)", s_tr.health_label, s_tr.health_wear, d),
                            if theme.light {
                                rgb(220, 38, 38)
                            } else {
                                rgb(248, 113, 113)
                            },
                        ),
                    };
                    let mut trend_rc = RECT {
                        left: card_rc.left + s(12),
                        top: card_rc.top + s(190),
                        right: card_rc.right - s(112),
                        bottom: card_rc.top + s(210),
                    };
                    draw_text(
                        mem_dc,
                        &trend_txt,
                        &mut trend_rc,
                        trend_col,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    if trend != BatteryHealthTrend::Calibrating
                        && let Some(init_r) = stats.and_then(|st| st.initial_drain_pct_per_hour)
                        && let Some(cur_r) = stats.and_then(|st| st.current_drain_pct_per_hour)
                    {
                        let mut rate_cmp_rc = RECT {
                            left: card_rc.right - s(110),
                            top: card_rc.top + s(190),
                            right: card_rc.right - s(12),
                            bottom: card_rc.top + s(210),
                        };
                        let cmp_str =
                            format!("{:.1}→{:.1}{}", init_r, cur_r, s_tr.rate_per_hour_suffix);
                        draw_text(
                            mem_dc,
                            &cmp_str,
                            &mut rate_cmp_rc,
                            theme.text_muted,
                            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                    if let Some(parts) = dev.battery_parts {
                        let values: Vec<_> = [
                            (s_tr.left_earbud, parts.left),
                            (s_tr.right_earbud, parts.right),
                            (s_tr.earbud_case, parts.case),
                        ]
                        .into_iter()
                        .map(|(label, reading)| {
                            let value = reading.map_or_else(
                                || "—".into(),
                                |(percent, charging)| {
                                    format!(
                                        "{}{}",
                                        if charging { "⚡ " } else { "" },
                                        format_percent(percent)
                                    )
                                },
                            );
                            format!("{label} {value}")
                        })
                        .collect();
                        let mut rect = RECT {
                            left: card_rc.left + s(12),
                            top: card_rc.top + s(212),
                            right: card_rc.right - s(12),
                            bottom: card_rc.top + s(232),
                        };
                        draw_text(
                            mem_dc,
                            &values.join("   ·   "),
                            &mut rect,
                            theme.text_primary,
                            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
                        );
                    }
                    let button_top = card_rc.top
                        + s(if dev.battery_parts.is_some() {
                            236
                        } else {
                            216
                        });
                    let middle = (card_rc.left + card_rc.right) / 2;
                    let pause_label = if dev.status == ChargeStatus::Paused {
                        s_tr.resume_polling
                    } else {
                        s_tr.pause_polling
                    };
                    for (left, right, text, command) in [
                        (
                            card_rc.left + s(12),
                            middle - s(4),
                            pause_label,
                            CMD_PAUSE_DEVICE_POLL,
                        ),
                        (
                            middle + s(4),
                            card_rc.right - s(12),
                            s_tr.device_report,
                            CMD_REPORT_SELECTED_DEVICE,
                        ),
                    ] {
                        let rect = RECT {
                            left,
                            right,
                            top: button_top,
                            bottom: button_top + s(22),
                        };
                        if command == CMD_PAUSE_DEVICE_POLL && !dev.has_stable_identity() {
                            continue;
                        }
                        state.detail_hits.push((rect, idx, command));
                        draw_pill_btn(
                            mem_dc,
                            &rect,
                            text,
                            false,
                            hover.amount(HoverTarget::CardDetail(idx, command)),
                            theme,
                            s,
                        );
                    }
                    if !ready {
                        state.detail_hits.truncate(detail_begin);
                    }
                    RestoreDC(mem_dc, detail_dc);
                }

                y += this_card_h + gap;
            }
        }

        if state.max_scroll_y > 0 {
            let track_top = header_h + s(6);
            let track_bot = footer_top - s(6);
            let track_h = (track_bot - track_top).max(s(24));
            let thumb_h = ((viewport_h as f32 / (total_cards_h.max(1) as f32)) * track_h as f32)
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

        // Footer
        let fdiv = RECT {
            left: pad_x,
            top: footer_top,
            right: w - pad_x,
            bottom: footer_top + 1,
        };
        FillRect(mem_dc, &fdiv, div_brush);
        DeleteObject(div_brush);

        SelectObject(mem_dc, font_small);
        let mut upd_rc = RECT {
            left: pad_x,
            top: footer_top + s(8),
            right: w / 2 + s(16),
            bottom: h - s(8),
        };
        let upd_txt = format!("{}: {}", s_tr.updated, state.last_updated);
        draw_text(
            mem_dc,
            &upd_txt,
            &mut upd_rc,
            theme.text_muted,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        let mbtn = RECT {
            left: w - pad_x - s(142),
            top: footer_top + s(7),
            right: w - pad_x,
            bottom: h - s(7),
        };
        state.bar_toggle_rect = mbtn;
        if !state.config.hide_tray_icons {
            draw_hover_box(
                mem_dc,
                &mbtn,
                s(6),
                theme.bg,
                theme.btn_hover,
                hover.amount(HoverTarget::MultiToggle),
            );
        }
        let toggle_txt = if state.config.show_taskbar_bar {
            s_tr.taskbar_bar_on
        } else {
            s_tr.taskbar_bar_off
        };
        let mut mtxt_rc = mbtn;
        draw_text(
            mem_dc,
            toggle_txt,
            &mut mtxt_rc,
            if state.config.hide_tray_icons {
                theme.text_muted
            } else if state.config.show_taskbar_bar {
                theme.accent
            } else {
                theme.text_secondary
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        SelectObject(mem_dc, old_font);
        DeleteObject(font_title);
        DeleteObject(font_name);
        DeleteObject(font_pct);
        DeleteObject(font_sub);
        DeleteObject(font_small);
        DeleteObject(font_sym);
    }
}

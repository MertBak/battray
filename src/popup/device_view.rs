use super::*;
use windows_sys::Win32::Graphics::Gdi::HFONT;

/// Signature Swiss hardware instrument meter: 20 discrete cells with crisp gaps.
#[allow(clippy::too_many_arguments)]
fn draw_segmented_meter(
    canvas: &mut PopupCanvas<'_>,
    r: &RECT,
    percent: Option<u8>,
    bar_color: COLORREF,
    charging_progress: Option<f32>,
    track_color: COLORREF,
    segment_radius: f32,
    lift_color: COLORREF,
    s: &impl Fn(i32) -> i32,
) {
    const SEGMENTS: i32 = 20;
    let gap = s(2).max(1);
    let total_w = (r.right - r.left).max(SEGMENTS);
    let seg_w = ((total_w - gap * (SEGMENTS - 1)) as f32 / SEGMENTS as f32).max(1.5);
    let filled = percent
        .map(|p| (((p.min(100) as f32) / 100.0) * SEGMENTS as f32).round() as i32)
        .unwrap_or(0)
        .clamp(if percent.unwrap_or(0) > 0 { 1 } else { 0 }, SEGMENTS);

    for i in 0..SEGMENTS {
        let x0 = r.left as f32 + i as f32 * (seg_w + gap as f32);
        let x1 = (x0 + seg_w).min(r.right as f32);
        let col = if i < filled {
            if let Some(prog) = charging_progress {
                let sweep = prog * (filled as f32 + 4.0) - 2.0;
                let dist = (i as f32 - sweep).abs();
                let lift = (1.0 - dist / 2.6).clamp(0.0, 1.0) * 0.55;
                blend_color(bar_color, lift_color, lift)
            } else {
                bar_color
            }
        } else {
            track_color
        };
        canvas.draw_round_box_f(
            x0,
            r.top as f32,
            x1,
            r.bottom as f32,
            segment_radius,
            col,
            None,
        );
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn paint_devices_header(
    canvas: &mut PopupCanvas<'_>,
    w: i32,
    pad_x: i32,
    header_h: i32,
    font_sub: HFONT,
    s_tr: &crate::i18n::Strings,
    hover: &HoverBlend,
    s: &impl Fn(i32) -> i32,
    theme: &ThemeColors,
    state: &mut PopupState,
) {
    let icon_scale = s(100) as f32 / 100.0;
    let header_scale = if theme.addon {
        s(135) as f32 / 100.0
    } else {
        icon_scale
    };
    unsafe {
        let mut title_rc = RECT {
            left: pad_x,
            top: s(9),
            right: w - s(84),
            bottom: s(37),
        };
        if theme.addon {
            let unit = if state.devices.len() == 1 {
                s_tr.device_singular
            } else {
                s_tr.device_plural
            };
            let title_wide = to_wide(s_tr.title);
            let mut measured: SIZE = zeroed();
            let measured_ok = GetTextExtentPoint32W(
                canvas.hdc(),
                title_wide.as_ptr(),
                (title_wide.len() - 1) as i32,
                &mut measured,
            ) != 0;
            let count_txt =
                (!state.devices.is_empty()).then(|| format!("· {} {}", state.devices.len(), unit));
            let mut count_fits = false;
            if let (Some(txt), true) = (count_txt.as_ref(), measured_ok) {
                let prev = SelectObject(canvas.hdc(), font_sub);
                let wide = to_wide(txt);
                let mut cm: SIZE = zeroed();
                let ok = GetTextExtentPoint32W(
                    canvas.hdc(),
                    wide.as_ptr(),
                    (wide.len() - 1) as i32,
                    &mut cm,
                ) != 0;
                SelectObject(canvas.hdc(), prev);
                count_fits = ok && measured.cx + s(8) + cm.cx <= title_rc.right - title_rc.left;
            }
            if count_fits {
                let mut t_rc = title_rc;
                draw_text(
                    canvas.hdc(),
                    s_tr.title,
                    &mut t_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );
                if let Some(txt) = count_txt {
                    let prev = SelectObject(canvas.hdc(), font_sub);
                    let mut c_rc = RECT {
                        left: pad_x + measured.cx + s(8),
                        right: title_rc.right,
                        ..title_rc
                    };
                    draw_text(
                        canvas.hdc(),
                        &txt,
                        &mut c_rc,
                        theme.text_muted,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                    SelectObject(canvas.hdc(), prev);
                }
            } else {
                let header_title = if state.devices.is_empty() {
                    s_tr.title.to_string()
                } else {
                    format!("{}  ·  {} {}", s_tr.title, state.devices.len(), unit)
                };
                draw_text(
                    canvas.hdc(),
                    &header_title,
                    &mut title_rc,
                    theme.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
        } else {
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
                canvas.hdc(),
                &header_title,
                &mut title_rc,
                theme.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }

    // Settings sliders button
    let sbtn = if theme.addon {
        RECT {
            left: w - s(48),
            top: s(7),
            right: w - s(16),
            bottom: s(39),
        }
    } else {
        RECT {
            left: w - pad_x - s(28),
            top: s(9),
            right: w - pad_x,
            bottom: s(37),
        }
    };
    state.settings_rect = sbtn;
    let s_hov = hover.amount(HoverTarget::SettingsBtn);
    if theme.addon {
        canvas.draw_round_box(
            &sbtn,
            s(6) as f32,
            blend_color(theme.card_hover, theme.btn_hover, s_hov),
            Some(theme.card_border),
        );
    } else {
        draw_hover_box(
            canvas,
            &sbtn,
            s(3) as f32,
            theme.bg,
            theme.card_hover,
            s_hov,
        );
    }
    draw_chrome_icon(
        canvas,
        (sbtn.left + sbtn.right) as f32 * 0.5,
        (sbtn.top + sbtn.bottom) as f32 * 0.5,
        header_scale,
        ChromeIcon::Settings,
        blend_color(theme.text_secondary, theme.text_primary, s_hov),
    );

    // Refresh button
    let rbtn = if theme.addon {
        RECT {
            left: w - s(84),
            top: s(7),
            right: w - s(52),
            bottom: s(39),
        }
    } else {
        RECT {
            left: sbtn.left - s(30),
            top: s(9),
            right: sbtn.left - s(2),
            bottom: s(37),
        }
    };
    state.refresh_rect = rbtn;
    let r_hov = hover.amount(HoverTarget::RefreshBtn);
    if theme.addon {
        canvas.draw_round_box(
            &rbtn,
            s(6) as f32,
            blend_color(theme.card_hover, theme.btn_hover, r_hov),
            Some(theme.card_border),
        );
    } else {
        draw_hover_box(
            canvas,
            &rbtn,
            s(3) as f32,
            theme.bg,
            theme.card_hover,
            r_hov,
        );
    }
    let cx = (rbtn.left + rbtn.right) as f32 * 0.5;
    let cy = (rbtn.top + rbtn.bottom) as f32 * 0.5;
    if let Some(start) = state.refresh_started {
        let phase = if state.refresh_animating() {
            (paint_now().saturating_duration_since(start).as_secs_f32() / 0.9).fract()
        } else {
            0.0
        };
        let radius = 5.5 * header_scale;
        let stroke = 1.8 * header_scale;
        let accent = blend_color(theme.accent, theme.text_primary, 0.25);
        canvas.stroke_circle(cx, cy, radius, stroke, blend_color(theme.bg, accent, 0.25));
        canvas.draw_arc(
            cx,
            cy,
            radius,
            (phase - 0.25) * std::f32::consts::TAU,
            std::f32::consts::TAU * 0.36,
            stroke,
            accent,
        );
    } else {
        draw_chrome_icon(
            canvas,
            cx,
            cy,
            header_scale,
            ChromeIcon::Refresh,
            blend_color(theme.text_secondary, theme.text_primary, r_hov),
        );
    }

    // Full-bleed crisp 1px bottom rule (add-on mode: no header rule; the
    // content wash starts directly below the header).
    if !theme.addon {
        canvas.fill_rect(
            &RECT {
                left: 0,
                top: header_h - 1,
                right: w,
                bottom: header_h,
            },
            theme.card_border,
        );
    }
}

pub(super) unsafe fn paint_devices_view(
    canvas: &mut PopupCanvas<'_>,
    w: i32,
    h: i32,
    s: &impl Fn(i32) -> i32,
    theme: &ThemeColors,
    state: &mut PopupState,
) {
    let icon_scale = s(100) as f32 / 100.0;
    unsafe {
        let ui_font = ui_font_face(theme, &state.config.ui_font);
        let font_title = create_ui_font(&ui_font, s(14), FW_SEMIBOLD as i32);
        let font_name = create_ui_font(&ui_font, s(14), FW_SEMIBOLD as i32);
        let font_pct = if theme.addon {
            create_ui_font(&ui_font, s(20), FW_SEMIBOLD as i32)
        } else {
            create_ui_font(&ui_font, s(19), FW_BOLD as i32)
        };
        let font_sub = create_ui_font(
            &ui_font,
            s(if theme.addon { 12 } else { 11 }),
            FW_NORMAL as i32,
        );
        let font_small = create_ui_font(
            &ui_font,
            s(if theme.addon { 12 } else { 11 }),
            FW_NORMAL as i32,
        );
        let font_chip = theme
            .addon
            .then(|| create_ui_font(&ui_font, s(11), FW_SEMIBOLD as i32));

        let pad_x = s(16);
        let header_h = s(46);
        let footer_top = h - s(42);

        let old_font = SelectObject(canvas.hdc(), font_title);
        let s_tr = tr();
        let hover = state.hover_blend();
        if theme.addon {
            canvas.fill_rect(
                &RECT {
                    left: 0,
                    top: header_h,
                    right: w,
                    bottom: footer_top,
                },
                theme.card_bg,
            );
        }
        paint_devices_header(
            canvas, w, pad_x, header_h, font_sub, s_tr, &hover, s, theme, state,
        );

        // Full-bleed hairline-divided device rows (zero nested rounded cards).
        state.cards_clip_top = header_h;
        state.cards_clip_bottom = footer_top;
        state.card_hits.clear();
        state.detail_hits.clear();
        state.chart_range_rect = None;
        state.chart_rect = None;
        let dev_count = state.devices.len();
        let frame_time = paint_now();
        let addon_sizing = state.addon.is_some();
        let total_cards_h = if dev_count == 0 {
            s(84)
        } else {
            state
                .devices
                .iter()
                .map(|d| {
                    collapsed_card_height(d, s)
                        + (s(expanded_extra(d, addon_sizing)) as f32
                            * state.card_level(&d.id, frame_time))
                        .round() as i32
                })
                .sum()
        };
        let viewport_h = (footer_top - header_h).max(s(40));
        state.max_scroll_y = (total_cards_h - viewport_h).max(0);
        state.scroll_y = state.scroll_y.clamp(0, state.max_scroll_y);

        let saved_dc = SaveDC(canvas.hdc());
        IntersectClipRect(canvas.hdc(), 0, header_h, w, footer_top);
        let prev_clip = canvas.clip_rect();
        canvas.set_clip(RECT {
            left: 0,
            top: header_h,
            right: w,
            bottom: footer_top,
        });
        let mut y = header_h - state.scroll_y;

        if state.devices.is_empty() {
            SelectObject(canvas.hdc(), font_sub);
            let mut msg_rc = RECT {
                left: pad_x,
                top: y,
                right: w - pad_x,
                bottom: y + s(84),
            };
            draw_text(
                canvas.hdc(),
                s_tr.no_devices,
                &mut msg_rc,
                if theme.addon {
                    theme.text_secondary
                } else {
                    theme.text_muted
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        } else {
            let pinned_id = state.config.pinned_device_id.as_deref();
            for (idx, dev) in state.devices.iter().enumerate() {
                let is_inactive = dev.is_inactive();
                let card_h = collapsed_card_height(dev, s);
                let is_expanded = state.expanded_device_id.as_deref() == Some(dev.id.as_str());
                let level = state.card_level(&dev.id, frame_time);
                let this_card_h =
                    card_h + (s(expanded_extra(dev, addon_sizing)) as f32 * level).round() as i32;
                let row_rc = RECT {
                    left: 0,
                    top: y,
                    right: w,
                    bottom: y + this_card_h,
                };
                // Only the collapsed portion of the row pins the device.
                let mut hit = CardHitRects {
                    device_id: dev.id.clone(),
                    pin: RECT {
                        bottom: row_rc.top + card_h,
                        ..row_rc
                    },
                    ..Default::default()
                };

                let is_pinned = pinned_id == Some(dev.id.as_str());
                let hover_amount = hover.amount_for(|target| {
                    matches!(
                        target,
                        HoverTarget::Card(i)
                            | HoverTarget::CardIcon(i)
                            | HoverTarget::CardUp(i)
                            | HoverTarget::CardDown(i)
                            | HoverTarget::CardRename(i)
                            | HoverTarget::CardColor(i)
                            | HoverTarget::CardThresh(i)
                            | HoverTarget::CardExpand(i)
                            | HoverTarget::CardHide(i) if i == idx
                    )
                });
                let action_vis = if is_expanded { 1.0 } else { hover_amount };
                let fill = if theme.addon {
                    blend_color(theme.card_bg, theme.card_hover, hover_amount)
                } else {
                    blend_color(theme.bg, theme.card_hover, hover_amount * 0.85)
                };
                if hover_amount > 0.004 {
                    if theme.addon {
                        canvas.draw_round_box(
                            &RECT {
                                left: s(8),
                                top: row_rc.top + s(2),
                                right: w - s(8),
                                bottom: row_rc.top + card_h - s(2),
                            },
                            s(6) as f32,
                            fill,
                            None,
                        );
                    } else {
                        canvas.fill_rect(
                            &RECT {
                                bottom: row_rc.top + card_h,
                                ..row_rc
                            },
                            fill,
                        );
                    }
                }

                // Flush 3px signal-accent stripe on pinned rows.
                if is_pinned {
                    let pill = RECT {
                        left: 0,
                        top: row_rc.top + s(8),
                        right: s(3),
                        bottom: row_rc.top + card_h - s(8),
                    };
                    if theme.addon {
                        canvas.draw_round_box(&pill, s(2) as f32, theme.accent, None);
                    } else {
                        canvas.fill_rect(&pill, theme.accent);
                    }
                }

                // Bare vector device silhouette directly on canvas (no icon box).
                let icon_box = if is_inactive {
                    RECT {
                        left: pad_x - s(2),
                        top: row_rc.top + s(16),
                        right: pad_x + s(22),
                        bottom: row_rc.top + s(40),
                    }
                } else {
                    RECT {
                        left: pad_x - s(2),
                        top: row_rc.top + s(14),
                        right: pad_x + s(26),
                        bottom: row_rc.top + s(42),
                    }
                };
                if state.hover == HoverTarget::CardIcon(idx) {
                    if theme.addon {
                        let cx = (icon_box.left + icon_box.right) as f32 * 0.5;
                        let cy = (icon_box.top + icon_box.bottom) as f32 * 0.5;
                        let hover_box = RECT {
                            left: cx.round() as i32 - s(16),
                            top: cy.round() as i32 - s(16),
                            right: cx.round() as i32 + s(16),
                            bottom: cy.round() as i32 + s(16),
                        };
                        canvas.draw_round_box(&hover_box, s(6) as f32, theme.btn_hover, None);
                    } else {
                        canvas.draw_round_box(&icon_box, s(3) as f32, fill, Some(theme.accent));
                    }
                }
                let glyph_col = if state.config.brand_colors_bar {
                    if let Some((kr, kg, kb)) = crate::taskbar_bar::brand_color_rgb_with_override(
                        &dev.name,
                        &dev.id,
                        state.config.device_colors.get(&dev.id).copied(),
                        theme.light,
                    ) {
                        let raw = rgb(kr, kg, kb);
                        if is_inactive {
                            blend_color(theme.text_muted, raw, 0.5)
                        } else {
                            raw
                        }
                    } else if is_inactive {
                        theme.text_muted
                    } else if theme.addon {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    }
                } else if is_inactive {
                    theme.text_muted
                } else {
                    theme.text_primary
                };
                hit.icon = dev.has_stable_identity().then_some(icon_box);
                draw_device_icon(
                    canvas,
                    (icon_box.left + icon_box.right) as f32 * 0.5,
                    (icon_box.top + icon_box.bottom) as f32 * 0.5,
                    if is_inactive {
                        icon_scale * 0.85
                    } else {
                        icon_scale * 0.96
                    },
                    dev.kind,
                    &dev.name,
                    glyph_col,
                );

                let (br, bg_c, bb) = battery_bar_rgb(dev.percent, dev.status);
                let bar_color = if theme.addon {
                    theme.meter_color(
                        dev.percent,
                        dev.status,
                        state.config.color_red_pct,
                        state.config.color_yellow_pct,
                    )
                } else {
                    rgb(br, bg_c, bb)
                };

                // Device name
                SelectObject(canvas.hdc(), font_name);
                let text_left = icon_box.right + s(10);
                let mut name_rc = RECT {
                    left: text_left,
                    top: row_rc.top + s(10),
                    right: w - if theme.addon {
                        if is_inactive { s(72) } else { s(76) }
                    } else {
                        pad_x + s(66)
                    },
                    bottom: row_rc.top + if is_inactive { s(28) } else { s(30) },
                };
                let name_col = if is_inactive {
                    blend_color(theme.text_secondary, theme.text_primary, action_vis)
                } else {
                    theme.text_primary
                };
                draw_text(
                    canvas.hdc(),
                    &dev.name,
                    &mut name_rc,
                    name_col,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                // Quiet mono-styled subtitle (color only when charging).
                let mut sub = format!(
                    "{} · {}",
                    connection_label(dev.connection),
                    device_kind_label(dev.kind)
                );
                let sub_col = match dev.status {
                    ChargeStatus::Charging => {
                        sub.push_str(" · ");
                        if let Some(eta) = dev.eta_minutes {
                            sub.push_str(&format_charge_eta(eta));
                        } else {
                            sub.push_str(s_tr.charging);
                        }
                        theme.accent
                    }
                    ChargeStatus::Full => {
                        sub.push_str(" · ");
                        sub.push_str(s_tr.full);
                        theme.text_secondary
                    }
                    ChargeStatus::Sleeping => {
                        sub.push_str(" · ");
                        sub.push_str(s_tr.sleeping);
                        theme.text_muted
                    }
                    ChargeStatus::Discharging => {
                        if let Some(eta) = dev.eta_minutes {
                            sub.push_str(" · ");
                            sub.push_str(&format_eta(eta));
                        } else {
                            sub.push_str(" · ");
                            sub.push_str(s_tr.eta_measuring);
                        }
                        theme.text_secondary
                    }
                    ChargeStatus::Disconnected | ChargeStatus::Paused => {
                        sub.push_str(" · ");
                        sub.push_str(if dev.status == ChargeStatus::Paused {
                            s_tr.polling_paused
                        } else {
                            s_tr.device_disconnected
                        });
                        theme.text_muted
                    }
                    ChargeStatus::Unknown => theme.text_secondary,
                };

                // Percentage readout (right-aligned tabular)
                let pct_str = match dev.percent {
                    Some(p) => format_percent(p),
                    None => "—".to_string(),
                };
                if is_inactive {
                    SelectObject(canvas.hdc(), font_name);
                    let pct_left = if theme.addon {
                        w - s(80)
                    } else {
                        w - pad_x - s(64)
                    };
                    let mut pct_rc = RECT {
                        left: pct_left,
                        top: row_rc.top + s(10),
                        right: w - if theme.addon { s(16) } else { pad_x },
                        bottom: row_rc.top + s(28),
                    };
                    draw_text(
                        canvas.hdc(),
                        &pct_str,
                        &mut pct_rc,
                        theme.text_muted,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                    );
                } else {
                    let pct_col = if dev.status == ChargeStatus::Charging {
                        theme.accent
                    } else if matches!(
                        dev.percent,
                        Some(p) if p < state.config.color_yellow_pct
                    ) && dev.status != ChargeStatus::Full
                    {
                        if theme.addon {
                            theme.meter_color(
                                dev.percent,
                                dev.status,
                                state.config.color_red_pct,
                                state.config.color_yellow_pct,
                            )
                        } else {
                            bar_color
                        }
                    } else {
                        theme.text_primary
                    };
                    SelectObject(canvas.hdc(), font_pct);
                    let mut pct_rc = if theme.addon {
                        RECT {
                            left: w - s(84),
                            top: row_rc.top + s(10),
                            right: w - s(16),
                            bottom: row_rc.top + s(40),
                        }
                    } else {
                        RECT {
                            left: w - pad_x - s(66),
                            top: row_rc.top + s(11),
                            right: w - pad_x,
                            bottom: row_rc.top + s(40),
                        }
                    };
                    draw_text(
                        canvas.hdc(),
                        &pct_str,
                        &mut pct_rc,
                        pct_col,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
                    );
                    if dev.status == ChargeStatus::Charging {
                        draw_chrome_icon(
                            canvas,
                            if theme.addon {
                                (w - s(16) - s(55)) as f32
                            } else {
                                (w - pad_x - s(55)) as f32
                            },
                            (row_rc.top + s(25)) as f32,
                            if theme.addon {
                                s(120) as f32 / 100.0
                            } else {
                                icon_scale * 0.88
                            },
                            ChromeIcon::Bolt,
                            theme.accent,
                        );
                    }
                }

                let meta_text = if is_inactive {
                    None
                } else {
                    // Signature 20-segment discrete hardware meter + borderless sparkline.
                    let has_spark = dev.history_points.len() >= 2;
                    let spark_w = if has_spark { s(64) } else { 0 };
                    let bar_right = if has_spark {
                        w - pad_x - spark_w - s(12)
                    } else {
                        w - pad_x
                    };
                    let meter_rc = if theme.addon {
                        RECT {
                            left: pad_x,
                            top: row_rc.top + s(52),
                            right: bar_right,
                            bottom: row_rc.top + s(60),
                        }
                    } else {
                        RECT {
                            left: pad_x,
                            top: row_rc.top + s(53),
                            right: bar_right,
                            bottom: row_rc.top + s(60),
                        }
                    };
                    let chg_prog = dev
                        .is_charging()
                        .then(|| charge_progress(state.motion_started))
                        .flatten();
                    let segment_radius = if theme.addon { s(2) } else { s(1) } as f32;
                    let lift_color = if theme.addon && theme.light {
                        theme.text_primary
                    } else {
                        rgb(255, 255, 255)
                    };
                    draw_segmented_meter(
                        canvas,
                        &meter_rc,
                        dev.percent,
                        bar_color,
                        chg_prog,
                        theme.track_bg,
                        segment_radius,
                        lift_color,
                        s,
                    );

                    if has_spark {
                        let spark_rc = RECT {
                            left: w - pad_x - spark_w,
                            top: row_rc.top + s(48),
                            right: w - pad_x,
                            bottom: row_rc.top + s(64),
                        };
                        draw_sparkline(canvas, &spark_rc, &dev.history_points, bar_color, theme, s);
                    }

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
                    match (dev.since_charge_mins, rate_stats) {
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
                    }
                };

                // Quick actions (always registered; secondary icons reveal on hover/expand)
                SelectObject(canvas.hdc(), font_small);
                let btn_sz = s(if theme.addon { 24 } else { 20 });
                let btn_top = row_rc.top
                    + if is_inactive {
                        s(28)
                    } else if theme.addon {
                        s(64)
                    } else {
                        s(66)
                    };
                let btn_bottom = btn_top + btn_sz;
                let mut cursor_right = w - pad_x;
                let mut visible_leftmost = cursor_right;
                let show_secondary = action_vis > 0.05;
                let secondary_fg = if theme.addon {
                    blend_color(theme.card_bg, theme.text_muted, action_vis)
                } else {
                    blend_color(fill, theme.text_muted, action_vis)
                };
                let act_scale = if theme.addon {
                    s(120) as f32 / 100.0
                } else {
                    icon_scale * 0.9
                };
                let action_radius = if theme.addon { s(6) } else { s(3) } as f32;
                let stable = dev.has_stable_identity();

                if stable {
                    let ren_rc = RECT {
                        left: cursor_right - btn_sz,
                        top: btn_top,
                        right: cursor_right,
                        bottom: btn_bottom,
                    };
                    if show_secondary {
                        let hov = hover.amount(HoverTarget::CardRename(idx));
                        draw_hover_box(canvas, &ren_rc, action_radius, fill, theme.btn_hover, hov);
                        draw_chrome_icon(
                            canvas,
                            (ren_rc.left + ren_rc.right) as f32 * 0.5,
                            (ren_rc.top + ren_rc.bottom) as f32 * 0.5,
                            act_scale,
                            ChromeIcon::Edit,
                            blend_color(secondary_fg, theme.text_primary, hov),
                        );
                        visible_leftmost = ren_rc.left;
                    }
                    hit.rename = Some(ren_rc);
                    cursor_right = ren_rc.left - s(2);

                    let color_rc = RECT {
                        left: cursor_right - btn_sz,
                        top: btn_top,
                        right: cursor_right,
                        bottom: btn_bottom,
                    };
                    if show_secondary {
                        let hov = hover.amount(HoverTarget::CardColor(idx));
                        draw_hover_box(
                            canvas,
                            &color_rc,
                            action_radius,
                            fill,
                            theme.btn_hover,
                            hov,
                        );
                        let cx = (color_rc.left + color_rc.right) as f32 * 0.5;
                        let cy = (color_rc.top + color_rc.bottom) as f32 * 0.5;
                        let r = s(4) as f32;
                        if let Some(custom) = state.config.device_colors.get(&dev.id).copied() {
                            let (cr, cg, cb) = custom.rgb(theme.light);
                            canvas.stroke_circle(
                                cx,
                                cy,
                                r + 1.5,
                                1.1,
                                blend_color(theme.card_border, theme.text_primary, hov),
                            );
                            canvas.fill_circle(cx, cy, r, rgb(cr, cg, cb));
                        } else if state.config.brand_colors_bar
                            && let Some((cr, cg, cb)) =
                                crate::taskbar_bar::brand_color_rgb_for_device(
                                    &dev.name,
                                    &dev.id,
                                    theme.light,
                                )
                        {
                            canvas.stroke_circle(cx, cy, r + 1.2, 1.0, secondary_fg);
                            canvas.fill_circle(cx, cy, r * 0.85, rgb(cr, cg, cb));
                        } else {
                            canvas.stroke_circle(
                                cx,
                                cy,
                                r,
                                1.3,
                                blend_color(secondary_fg, theme.text_primary, hov),
                            );
                        }
                        visible_leftmost = color_rc.left;
                    }
                    hit.color = Some(color_rc);
                    cursor_right = color_rc.left - s(2);

                    if idx + 1 < dev_count {
                        let dn_rc = RECT {
                            left: cursor_right - btn_sz,
                            top: btn_top,
                            right: cursor_right,
                            bottom: btn_bottom,
                        };
                        if show_secondary {
                            let hov = hover.amount(HoverTarget::CardDown(idx));
                            draw_hover_box(
                                canvas,
                                &dn_rc,
                                action_radius,
                                fill,
                                theme.btn_hover,
                                hov,
                            );
                            draw_chrome_icon(
                                canvas,
                                (dn_rc.left + dn_rc.right) as f32 * 0.5,
                                (dn_rc.top + dn_rc.bottom) as f32 * 0.5,
                                act_scale,
                                ChromeIcon::ArrowDown,
                                blend_color(secondary_fg, theme.text_primary, hov),
                            );
                            visible_leftmost = dn_rc.left;
                        }
                        hit.down = Some(dn_rc);
                        cursor_right = dn_rc.left - s(2);
                    }

                    if idx > 0 {
                        let up_rc = RECT {
                            left: cursor_right - btn_sz,
                            top: btn_top,
                            right: cursor_right,
                            bottom: btn_bottom,
                        };
                        if show_secondary {
                            let hov = hover.amount(HoverTarget::CardUp(idx));
                            draw_hover_box(
                                canvas,
                                &up_rc,
                                action_radius,
                                fill,
                                theme.btn_hover,
                                hov,
                            );
                            draw_chrome_icon(
                                canvas,
                                (up_rc.left + up_rc.right) as f32 * 0.5,
                                (up_rc.top + up_rc.bottom) as f32 * 0.5,
                                act_scale,
                                ChromeIcon::ArrowUp,
                                blend_color(secondary_fg, theme.text_primary, hov),
                            );
                            visible_leftmost = up_rc.left;
                        }
                        hit.up = Some(up_rc);
                        cursor_right = up_rc.left - s(2);
                    }

                    let th_w = s(32);
                    let th_rc = RECT {
                        left: cursor_right - s(2) - th_w,
                        top: btn_top + s(1),
                        right: cursor_right - s(2),
                        bottom: btn_bottom - s(1),
                    };
                    let is_custom_th = state.config.device_thresholds.contains_key(&dev.id);
                    if is_custom_th || show_secondary {
                        let th_val = state.config.low_threshold_for(&dev.id);
                        let th_hov = hover.amount(HoverTarget::CardThresh(idx));
                        let (th_bg, th_border, th_fg) = if theme.addon {
                            if is_custom_th {
                                (
                                    theme.pill_active_bg,
                                    Some(theme.accent),
                                    theme.pill_active_fg,
                                )
                            } else {
                                (
                                    blend_color(theme.pill_bg, theme.btn_hover, th_hov),
                                    Some(theme.card_border),
                                    blend_color(theme.text_secondary, theme.text_primary, th_hov),
                                )
                            }
                        } else {
                            let bg = if is_custom_th {
                                theme.pill_active_bg
                            } else {
                                blend_color(
                                    fill,
                                    blend_color(theme.pill_bg, theme.btn_hover, th_hov),
                                    action_vis,
                                )
                            };
                            let fg = if is_custom_th {
                                theme.pill_active_fg
                            } else {
                                secondary_fg
                            };
                            (bg, None, fg)
                        };
                        draw_round_box(
                            canvas,
                            &th_rc,
                            if theme.addon { s(6) } else { s(3) } as f32,
                            th_bg,
                            th_border,
                        );
                        let mut th_txt = th_rc;
                        if theme.addon
                            && let Some(font_chip) = font_chip
                        {
                            SelectObject(canvas.hdc(), font_chip);
                        }
                        draw_text(
                            canvas.hdc(),
                            &format_percent(th_val),
                            &mut th_txt,
                            th_fg,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                        if theme.addon {
                            SelectObject(canvas.hdc(), font_small);
                        }
                        visible_leftmost = th_rc.left;
                    }
                    hit.thresh = Some(th_rc);
                    cursor_right = th_rc.left - s(4);
                }

                let exp_rc = RECT {
                    left: cursor_right - btn_sz,
                    top: btn_top,
                    right: cursor_right,
                    bottom: btn_bottom,
                };
                let exp_hov = hover.amount(HoverTarget::CardExpand(idx));
                draw_hover_box(
                    canvas,
                    &exp_rc,
                    action_radius,
                    fill,
                    theme.btn_hover,
                    exp_hov,
                );
                draw_chrome_icon(
                    canvas,
                    (exp_rc.left + exp_rc.right) as f32 * 0.5,
                    (exp_rc.top + exp_rc.bottom) as f32 * 0.5,
                    act_scale,
                    if is_expanded {
                        ChromeIcon::ChevronUp
                    } else {
                        ChromeIcon::ChevronDown
                    },
                    if is_expanded {
                        theme.accent
                    } else {
                        blend_color(theme.text_muted, theme.text_primary, exp_hov)
                    },
                );
                hit.expand = Some(exp_rc);
                visible_leftmost = visible_leftmost.min(exp_rc.left);

                if stable {
                    let hide_rc = RECT {
                        left: exp_rc.left - s(2) - btn_sz,
                        top: btn_top,
                        right: exp_rc.left - s(2),
                        bottom: btn_bottom,
                    };
                    if show_secondary {
                        let hov = hover.amount(HoverTarget::CardHide(idx));
                        draw_hover_box(canvas, &hide_rc, action_radius, fill, theme.btn_hover, hov);
                        let hide_fg = if state.hover == HoverTarget::CardHide(idx) {
                            if theme.addon {
                                theme.danger
                            } else {
                                rgb(239, 68, 68)
                            }
                        } else {
                            secondary_fg
                        };
                        draw_chrome_icon(
                            canvas,
                            (hide_rc.left + hide_rc.right) as f32 * 0.5,
                            (hide_rc.top + hide_rc.bottom) as f32 * 0.5,
                            act_scale,
                            ChromeIcon::Close,
                            hide_fg,
                        );
                        visible_leftmost = visible_leftmost.min(hide_rc.left);
                    }
                    hit.hide = Some(hide_rc);
                }
                state.card_hits.push(hit);

                // Subtitle
                SelectObject(canvas.hdc(), font_sub);
                let mut sub_rc = RECT {
                    left: text_left,
                    top: row_rc.top + if is_inactive { s(28) } else { s(29) },
                    right: if is_inactive {
                        (visible_leftmost - s(6)).max(text_left + s(40))
                    } else if theme.addon {
                        w - s(76)
                    } else {
                        w - pad_x - s(66)
                    },
                    bottom: row_rc.top + if is_inactive { s(46) } else { s(47) },
                };
                draw_text(
                    canvas.hdc(),
                    &sub,
                    &mut sub_rc,
                    sub_col,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );

                // Meta row
                if let Some(meta) = meta_text {
                    let mut meta_rc = RECT {
                        left: pad_x,
                        top: row_rc.top + s(if theme.addon { 65 } else { 66 }),
                        right: (visible_leftmost - s(6)).max(pad_x + s(60)),
                        bottom: row_rc.top + s(if theme.addon { 84 } else { 86 }),
                    };
                    draw_text_fitted(
                        canvas.hdc(),
                        &ui_font,
                        s(if theme.addon { 12 } else { 11 }),
                        FW_NORMAL as i32,
                        s(META_SHRINK_FLOOR_PX),
                        &meta,
                        &mut meta_rc,
                        theme.text_muted,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                    );
                }

                if this_card_h > card_h {
                    let ready = level >= 1.0 && is_expanded;
                    let stats = state.device_stats.get(&dev.id);
                    paint_expanded_card_details(
                        canvas,
                        &CardDetailPaint {
                            idx,
                            dev,
                            row_rc,
                            card_h,
                            pad_x,
                            ready,
                            show_week: state.show_week,
                            bar_hidden: state.config.bar_hidden_devices.contains(&dev.id),
                            ui_font: &ui_font,
                            hover_target: state.hover,
                            bar_color,
                            stats,
                            s_tr,
                            hover: &hover,
                            theme,
                        },
                        s,
                        &mut state.chart_rect,
                        &mut state.chart_range_rect,
                        &mut state.detail_hits,
                    );
                }

                // Bottom hairline divider between full-bleed rows
                if idx + 1 < dev_count {
                    let line_y = row_rc.bottom - 1;
                    canvas.fill_rect(
                        &RECT {
                            left: pad_x,
                            top: line_y,
                            right: w - pad_x,
                            bottom: line_y + 1,
                        },
                        theme.divider,
                    );
                }

                y += this_card_h;
            }
        }

        if state.max_scroll_y > 0 {
            let track_top = header_h + s(if theme.addon { 6 } else { 4 });
            let track_bot = footer_top - s(if theme.addon { 6 } else { 4 });
            let track_h = (track_bot - track_top).max(s(24));
            let thumb_h = ((viewport_h as f32 / (total_cards_h.max(1) as f32)) * track_h as f32)
                .round()
                .clamp(s(20) as f32, track_h as f32) as i32;
            let travel = (track_h - thumb_h).max(1);
            let thumb_y = track_top
                + ((state.scroll_y as f32 / state.max_scroll_y as f32) * travel as f32).round()
                    as i32;
            let thumb_rc = RECT {
                left: if theme.addon { w - s(7) } else { w - s(3) },
                top: thumb_y,
                right: if theme.addon { w - s(2) } else { w - s(1) },
                bottom: thumb_y + thumb_h,
            };
            if theme.addon {
                canvas.draw_round_box(&thumb_rc, (s(5) as f32) * 0.5, theme.text_muted, None);
            } else {
                canvas.fill_rect(&thumb_rc, theme.text_muted);
            }
        }
        canvas.restore_clip(prev_clip);
        RestoreDC(canvas.hdc(), saved_dc);

        paint_devices_footer(
            canvas, w, h, pad_x, footer_top, font_small, s_tr, &hover, s, theme, state,
        );

        SelectObject(canvas.hdc(), old_font);
        DeleteObject(font_title);
        DeleteObject(font_name);
        DeleteObject(font_pct);
        DeleteObject(font_sub);
        DeleteObject(font_small);
        if let Some(font_chip) = font_chip {
            DeleteObject(font_chip);
        }
    }
}

struct CardDetailPaint<'a> {
    idx: usize,
    dev: &'a DeviceBattery,
    row_rc: RECT,
    card_h: i32,
    pad_x: i32,
    ready: bool,
    show_week: bool,
    bar_hidden: bool,
    ui_font: &'a str,
    hover_target: HoverTarget,
    bar_color: COLORREF,
    stats: Option<&'a DeviceStats>,
    s_tr: &'static crate::i18n::Strings,
    hover: &'a HoverBlend,
    theme: &'a ThemeColors,
}

unsafe fn paint_expanded_card_details<S: Fn(i32) -> i32>(
    canvas: &mut PopupCanvas<'_>,
    p: &CardDetailPaint<'_>,
    s: &S,
    chart_rect_out: &mut Option<RECT>,
    chart_range_rect_out: &mut Option<RECT>,
    detail_hits: &mut Vec<(RECT, usize, u32)>,
) {
    let &CardDetailPaint {
        idx,
        dev,
        row_rc,
        card_h,
        pad_x,
        ready,
        show_week,
        bar_hidden,
        ui_font,
        hover_target,
        bar_color,
        stats,
        s_tr,
        hover,
        theme,
    } = p;
    unsafe {
        let detail_dc = SaveDC(canvas.hdc());
        IntersectClipRect(
            canvas.hdc(),
            row_rc.left,
            row_rc.top + card_h,
            row_rc.right,
            row_rc.bottom,
        );
        let prev_clip = canvas.clip_rect();
        let detail_top = prev_clip.map_or(row_rc.top + card_h, |c| c.top.max(row_rc.top + card_h));
        let detail_bot = prev_clip.map_or(row_rc.bottom, |c| c.bottom.min(row_rc.bottom));
        canvas.set_clip(RECT {
            left: row_rc.left,
            top: detail_top,
            right: row_rc.right,
            bottom: detail_bot,
        });
        let detail_begin = detail_hits.len();
        let detail_base = row_rc.top + card_h;
        let font_detail_pill = if theme.addon {
            create_ui_font(ui_font, s(12), FW_SEMIBOLD as i32)
        } else {
            null_mut()
        };
        let font_detail_sub = if theme.addon {
            create_ui_font(ui_font, s(12), FW_NORMAL as i32)
        } else {
            null_mut()
        };
        let old_detail_font = if theme.addon {
            SelectObject(canvas.hdc(), font_detail_sub)
        } else {
            null_mut()
        };

        if theme.addon {
            // Rounded detail card on the body wash.
            canvas.draw_round_box(
                &RECT {
                    left: s(8),
                    top: detail_base + s(2),
                    right: row_rc.right - s(8),
                    bottom: row_rc.bottom - s(8),
                },
                s(8) as f32,
                theme.card_hover,
                Some(theme.card_border),
            );
        } else {
            // Flat full-bleed tonal band behind expanded telemetry (zero nested boxes).
            canvas.fill_rect(
                &RECT {
                    left: row_rc.left,
                    top: detail_base,
                    right: row_rc.right,
                    bottom: row_rc.bottom,
                },
                theme.card_bg,
            );
            canvas.fill_rect(
                &RECT {
                    left: row_rc.left,
                    top: detail_base,
                    right: row_rc.right,
                    bottom: detail_base + 1,
                },
                theme.divider,
            );
        }

        let span = if show_week {
            SEVEN_DAYS_SECS
        } else {
            ONE_DAY_SECS
        };
        let (pts, now) = stats.map_or((&[][..], 0), |st| {
            let points = if show_week {
                &st.samples_7d
            } else {
                &st.samples_24h
            };
            (points.as_slice(), st.sampled_at_unix)
        });
        let (chart_rc, range_rc) = if theme.addon {
            (
                RECT {
                    left: pad_x,
                    top: detail_base + s(38),
                    right: row_rc.right - pad_x,
                    bottom: detail_base + s(84),
                },
                RECT {
                    left: pad_x,
                    top: detail_base + s(10),
                    right: pad_x + s(CHART_RANGE_PILL_W),
                    bottom: detail_base + s(34),
                },
            )
        } else {
            let chart = RECT {
                left: pad_x,
                top: detail_base + s(8),
                right: row_rc.right - pad_x,
                bottom: detail_base + s(74),
            };
            let range = RECT {
                left: chart.left,
                top: chart.top + s(2),
                right: chart.left + s(CHART_RANGE_PILL_W),
                bottom: chart.top + s(22),
            };
            (chart, range)
        };
        if ready {
            *chart_rect_out = Some(chart_rc);
            *chart_range_rect_out = Some(range_rc);
        }
        let hovered_x = match hover_target {
            HoverTarget::ChartSample(x) => Some(x),
            _ => None,
        };
        let selected = draw_detail_chart(
            canvas,
            &chart_rc,
            pts,
            (now, span),
            (bar_color, hovered_x),
            theme,
            s,
        );
        let period = if show_week {
            s_tr.chart_range_7d_24h
        } else {
            s_tr.chart_range_24h_7d
        };
        if theme.addon {
            SelectObject(canvas.hdc(), font_detail_pill);
        }
        draw_pill_btn(
            canvas,
            &range_rc,
            period,
            false,
            hover.amount(HoverTarget::ChartRange),
            theme,
            s,
        );
        let chart_btn_rc = RECT {
            left: range_rc.right + s(4),
            top: range_rc.top,
            right: range_rc.right + s(62),
            bottom: range_rc.bottom,
        };
        if ready {
            detail_hits.push((chart_btn_rc, idx, crate::tray::CMD_OPEN_DEVICE_CHART));
        }
        draw_pill_btn(
            canvas,
            &chart_btn_rc,
            s_tr.btn_chart,
            false,
            hover.amount(HoverTarget::CardDetail(
                idx,
                crate::tray::CMD_OPEN_DEVICE_CHART,
            )),
            theme,
            s,
        );
        if theme.addon {
            SelectObject(canvas.hdc(), font_detail_sub);
        }
        if let Some((at, percent)) = selected {
            let mut sample_rc = RECT {
                left: chart_btn_rc.right + s(4),
                right: chart_rc.right,
                top: range_rc.top,
                bottom: range_rc.bottom,
            };
            draw_text_fitted(
                canvas.hdc(),
                ui_font,
                s(if theme.addon { 12 } else { 11 }),
                FW_NORMAL as i32,
                s(META_SHRINK_FLOOR_PX),
                &chart_sample_label(at, percent, now),
                &mut sample_rc,
                theme.text_primary,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // Hairline-separated stats rows (no nested box)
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
            (Some(d), None) => format!("~{:.0}%{}", d.min(999.0), s_tr.daily_avg_suffix),
            _ => "—".to_string(),
        };
        let stat_top = if theme.addon { 88 } else { 78 };
        let stat_bottom = if theme.addon { 104 } else { 96 };
        let mut left_stat = RECT {
            left: pad_x,
            top: detail_base + s(stat_top),
            right: row_rc.right / 2 + s(6),
            bottom: detail_base + s(stat_bottom),
        };
        draw_text(
            canvas.hdc(),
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
            left: row_rc.right / 2 + s(8),
            top: detail_base + s(stat_top),
            right: row_rc.right - pad_x,
            bottom: detail_base + s(stat_bottom),
        };
        draw_text(
            canvas.hdc(),
            &chg_str,
            &mut right_stat,
            theme.text_secondary,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        let trend = stats
            .and_then(|st| st.health_trend)
            .unwrap_or(BatteryHealthTrend::Calibrating);
        let (trend_txt, trend_dot, trend_col) = match trend {
            BatteryHealthTrend::Calibrating => (
                format!("{}: {}", s_tr.health_label, s_tr.health_calibrating),
                theme.text_muted,
                theme.text_muted,
            ),
            BatteryHealthTrend::Healthy(d) => {
                let col = if theme.addon {
                    theme.healthy()
                } else if theme.light {
                    rgb(22, 163, 74)
                } else {
                    rgb(34, 197, 94)
                };
                (
                    if d > 0 {
                        format!("{}: {} (+{}%)", s_tr.health_label, s_tr.health_good, d)
                    } else {
                        format!("{}: {}", s_tr.health_label, s_tr.health_good)
                    },
                    col,
                    theme.text_secondary,
                )
            }
            BatteryHealthTrend::ModerateWear(d) => {
                let col = if theme.addon {
                    theme.caution()
                } else if theme.light {
                    rgb(202, 138, 4)
                } else {
                    rgb(234, 179, 8)
                };
                (
                    format!("{}: {} (+{}%)", s_tr.health_label, s_tr.health_moderate, d),
                    col,
                    col,
                )
            }
            BatteryHealthTrend::HighWear(d) => {
                let col = if theme.addon {
                    theme.danger
                } else if theme.light {
                    rgb(220, 38, 38)
                } else {
                    rgb(239, 68, 68)
                };
                (
                    format!("{}: {} (+{}%)", s_tr.health_label, s_tr.health_wear, d),
                    col,
                    col,
                )
            }
        };
        let trend_y = if theme.addon { 115 } else { 107 };
        canvas.fill_circle(
            (pad_x + s(3)) as f32,
            (detail_base + s(trend_y)) as f32,
            (s(3) as f32).max(2.3),
            trend_dot,
        );
        let mut trend_rc = RECT {
            left: pad_x + s(11),
            top: detail_base + s(if theme.addon { 106 } else { 97 }),
            right: row_rc.right - if theme.addon { pad_x + s(96) } else { s(110) },
            bottom: detail_base + s(if theme.addon { 124 } else { 117 }),
        };
        draw_text(
            canvas.hdc(),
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
                left: row_rc.right - s(if theme.addon { 96 } else { 108 }),
                top: detail_base + s(if theme.addon { 106 } else { 97 }),
                right: row_rc.right - pad_x,
                bottom: detail_base + s(if theme.addon { 124 } else { 117 }),
            };
            let cmp_str = format!("{:.1}→{:.1}{}", init_r, cur_r, s_tr.rate_per_hour_suffix);
            draw_text(
                canvas.hdc(),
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
                let value =
                    reading.map_or_else(|| "—".into(), |(percent, _)| format_percent(percent));
                format!("{label} {value}")
            })
            .collect();
            let mut rect = RECT {
                left: pad_x,
                top: detail_base + s(if theme.addon { 126 } else { 119 }),
                right: row_rc.right - pad_x,
                bottom: detail_base + s(if theme.addon { 144 } else { 139 }),
            };
            draw_text(
                canvas.hdc(),
                &values.join("   ·   "),
                &mut rect,
                theme.text_primary,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
        }

        let button_top = detail_base
            + s(if theme.addon {
                130 + if dev.battery_parts.is_some() { 20 } else { 0 }
            } else if dev.battery_parts.is_some() {
                143
            } else {
                123
            });
        let button_h = if theme.addon { 28 } else { 23 };
        let button_row_gap = if theme.addon { 32 } else { 27 };
        let middle = row_rc.right / 2;
        let pause_label = if dev.status == ChargeStatus::Paused {
            s_tr.resume_polling
        } else {
            s_tr.pause_polling
        };
        for (left, right, text, command) in [
            (pad_x, middle - s(3), pause_label, CMD_PAUSE_DEVICE_POLL),
            (
                middle + s(3),
                row_rc.right - pad_x,
                s_tr.device_report,
                CMD_REPORT_SELECTED_DEVICE,
            ),
        ] {
            let rect = RECT {
                left,
                right,
                top: button_top,
                bottom: button_top + s(button_h),
            };
            if command == CMD_PAUSE_DEVICE_POLL && !dev.has_stable_identity() {
                continue;
            }
            detail_hits.push((rect, idx, command));
            if theme.addon {
                SelectObject(canvas.hdc(), font_detail_pill);
            }
            draw_pill_btn(
                canvas,
                &rect,
                text,
                false,
                hover.amount(HoverTarget::CardDetail(idx, command)),
                theme,
                s,
            );
            if theme.addon {
                SelectObject(canvas.hdc(), font_detail_sub);
            }
        }
        let show_reset = can_reset_history(dev);
        let show_disc = can_disconnect_bt(dev);
        let row2_top = button_top + s(button_row_gap);
        if show_reset {
            let row2_bottom = if theme.addon {
                row2_top + s(button_h)
            } else {
                button_top + s(50)
            };
            let bar_active = !bar_hidden;
            let bar_label = if bar_active {
                s_tr.dev_bar_shown
            } else {
                s_tr.dev_bar_hidden
            };
            for (left, right, text, command, active) in [
                (
                    pad_x,
                    middle - s(3),
                    bar_label,
                    crate::tray::CMD_TOGGLE_DEVICE_BAR,
                    bar_active,
                ),
                (
                    middle + s(3),
                    row_rc.right - pad_x,
                    s_tr.btn_reset_history,
                    crate::tray::CMD_RESET_DEVICE_HISTORY,
                    false,
                ),
            ] {
                let rect = RECT {
                    left,
                    right,
                    top: row2_top,
                    bottom: row2_bottom,
                };
                detail_hits.push((rect, idx, command));
                if theme.addon {
                    SelectObject(canvas.hdc(), font_detail_pill);
                }
                draw_pill_btn(
                    canvas,
                    &rect,
                    text,
                    active,
                    hover.amount(HoverTarget::CardDetail(idx, command)),
                    theme,
                    s,
                );
                if theme.addon {
                    SelectObject(canvas.hdc(), font_detail_sub);
                }
            }
        }
        if show_disc {
            let row3_top = if show_reset {
                row2_top + s(button_row_gap)
            } else {
                row2_top
            };
            let row3_bottom = row3_top + s(button_h);
            let rect = RECT {
                left: pad_x,
                right: row_rc.right - pad_x,
                top: row3_top,
                bottom: row3_bottom,
            };
            detail_hits.push((rect, idx, crate::tray::CMD_DISCONNECT_BT_DEVICE));
            if theme.addon {
                SelectObject(canvas.hdc(), font_detail_pill);
            }
            draw_pill_btn(
                canvas,
                &rect,
                s_tr.btn_disconnect,
                false,
                hover.amount(HoverTarget::CardDetail(
                    idx,
                    crate::tray::CMD_DISCONNECT_BT_DEVICE,
                )),
                theme,
                s,
            );
            if theme.addon {
                SelectObject(canvas.hdc(), font_detail_sub);
            }
        }
        if theme.addon {
            if !old_detail_font.is_null() {
                SelectObject(canvas.hdc(), old_detail_font);
            }
            DeleteObject(font_detail_pill);
            DeleteObject(font_detail_sub);
        }
        if !ready {
            detail_hits.truncate(detail_begin);
        }
        canvas.restore_clip(prev_clip);
        RestoreDC(canvas.hdc(), detail_dc);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn paint_devices_footer(
    canvas: &mut PopupCanvas<'_>,
    w: i32,
    h: i32,
    pad_x: i32,
    footer_top: i32,
    font_small: HFONT,
    s_tr: &crate::i18n::Strings,
    hover: &HoverBlend,
    s: &impl Fn(i32) -> i32,
    theme: &ThemeColors,
    state: &mut PopupState,
) {
    canvas.fill_rect(
        &RECT {
            left: 0,
            top: footer_top,
            right: w,
            bottom: footer_top + 1,
        },
        if theme.addon {
            theme.divider
        } else {
            theme.card_border
        },
    );

    unsafe {
        SelectObject(canvas.hdc(), font_small);
        let mut upd_rc = RECT {
            left: pad_x,
            top: footer_top + s(6),
            right: w / 2 + s(16),
            bottom: h - s(6),
        };
        let upd_txt = format!("{}: {}", s_tr.updated, state.last_updated);
        draw_text(
            canvas.hdc(),
            &upd_txt,
            &mut upd_rc,
            theme.text_muted,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
    }

    let mbtn = if theme.addon {
        RECT {
            left: w - s(162),
            top: footer_top + s(6),
            right: w - s(16),
            bottom: h - s(6),
        }
    } else {
        RECT {
            left: w - pad_x - s(142),
            top: footer_top + s(7),
            right: w - pad_x,
            bottom: h - s(7),
        }
    };
    state.bar_toggle_rect = mbtn;
    if !state.config.hide_tray_icons {
        draw_hover_box(
            canvas,
            &mbtn,
            if theme.addon { s(6) } else { s(3) } as f32,
            theme.bg,
            theme.card_hover,
            hover.amount(HoverTarget::MultiToggle),
        );
    }
    let dot_col = if state.config.hide_tray_icons {
        theme.text_muted
    } else if state.config.show_taskbar_bar {
        theme.accent
    } else {
        theme.text_muted
    };
    canvas.fill_circle(
        if theme.addon {
            (mbtn.left + s(11)) as f32
        } else {
            (mbtn.left + s(10)) as f32
        },
        (mbtn.top + mbtn.bottom) as f32 * 0.5,
        (s(3) as f32).max(2.4),
        dot_col,
    );
    let toggle_txt = if state.config.show_taskbar_bar {
        s_tr.taskbar_bar_on
    } else {
        s_tr.taskbar_bar_off
    };
    let mut mtxt_rc = RECT {
        left: mbtn.left + s(if theme.addon { 22 } else { 18 }),
        top: mbtn.top,
        right: mbtn.right - s(4),
        bottom: mbtn.bottom,
    };
    unsafe {
        draw_text(
            canvas.hdc(),
            toggle_txt,
            &mut mtxt_rc,
            if state.config.hide_tray_icons {
                theme.text_muted
            } else if theme.addon {
                if state.config.show_taskbar_bar {
                    theme.text_secondary
                } else {
                    theme.text_muted
                }
            } else if state.config.show_taskbar_bar {
                theme.text_primary
            } else {
                theme.text_secondary
            },
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

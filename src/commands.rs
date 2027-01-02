use super::*;

impl AppState {
    pub(super) fn handle_command(&mut self, hwnd: HWND, cmd: u32, device_id: Option<&str>) {
        if self.handle_appearance_command(hwnd, cmd)
            || self.handle_notification_command(hwnd, cmd)
            || self.handle_device_command(hwnd, cmd, device_id)
        {
            return;
        }
        self.handle_system_command(hwnd, cmd);
    }

    fn handle_appearance_command(&mut self, hwnd: HWND, cmd: u32) -> bool {
        match cmd {
            CMD_STYLE_FULL
            | CMD_STYLE_COMPACT
            | CMD_STYLE_PERCENT
            | CMD_STYLE_RING
            | tray::CMD_STYLE_STACKED
            | tray::CMD_STYLE_BAR => {
                self.config.taskbar_style = match cmd {
                    CMD_STYLE_COMPACT => TaskbarStyle::Compact,
                    CMD_STYLE_PERCENT => TaskbarStyle::PercentOnly,
                    CMD_STYLE_RING => TaskbarStyle::Ring,
                    tray::CMD_STYLE_STACKED => TaskbarStyle::Stacked,
                    tray::CMD_STYLE_BAR => TaskbarStyle::Bar,
                    _ => TaskbarStyle::Full,
                };
                self.config.compact_bar = cmd == CMD_STYLE_COMPACT;
            }
            CMD_TOGGLE_BRAND_COLORS => {
                self.config.brand_colors_bar = !self.config.brand_colors_bar;
                if self.config.brand_colors_bar {
                    self.config.monochrome_bar = false;
                }
            }
            CMD_TOGGLE_THIN_RING => {
                self.config.thin_ring_bar = !self.config.thin_ring_bar;
            }
            tray::CMD_OPACITY_50 | tray::CMD_OPACITY_75 | tray::CMD_OPACITY_100 => {
                self.config.taskbar_opacity_pct = match cmd {
                    tray::CMD_OPACITY_50 => 50,
                    tray::CMD_OPACITY_75 => 75,
                    _ => 100,
                };
            }
            tray::CMD_COLOR_LEVELS_40_15
            | tray::CMD_COLOR_LEVELS_50_20
            | tray::CMD_COLOR_LEVELS_60_30 => {
                let (yellow, red) = match cmd {
                    tray::CMD_COLOR_LEVELS_40_15 => (40, 15),
                    tray::CMD_COLOR_LEVELS_60_30 => (60, 30),
                    _ => (50, 20),
                };
                self.config.color_yellow_pct = yellow;
                self.config.color_red_pct = red;
                icon::set_battery_color_thresholds(red, yellow);
            }
            CMD_TOGGLE_MONOCHROME => {
                self.config.monochrome_bar = !self.config.monochrome_bar;
                if self.config.monochrome_bar {
                    self.config.brand_colors_bar = false;
                }
            }
            CMD_THEME_AUTO | CMD_THEME_DARK | CMD_THEME_LIGHT | CMD_THEME_OLED => {
                self.config.theme = match cmd {
                    CMD_THEME_DARK => ThemePref::Dark,
                    CMD_THEME_LIGHT => ThemePref::Light,
                    CMD_THEME_OLED => ThemePref::Oled,
                    _ => ThemePref::Auto,
                };
            }
            CMD_TONE_AUTO | CMD_TONE_WHITE | CMD_TONE_BLACK => {
                self.config.taskbar_tone = match cmd {
                    CMD_TONE_WHITE => TaskbarTone::White,
                    CMD_TONE_BLACK => TaskbarTone::Black,
                    _ => TaskbarTone::Auto,
                };
            }
            crate::tray::CMD_ANIM_SYSTEM | crate::tray::CMD_ANIM_ON | crate::tray::CMD_ANIM_OFF => {
                self.config.animations = match cmd {
                    crate::tray::CMD_ANIM_ON => crate::config::AnimationPref::On,
                    crate::tray::CMD_ANIM_OFF => crate::config::AnimationPref::Off,
                    _ => crate::config::AnimationPref::System,
                };
            }
            CMD_ACCENT_AUTO | CMD_ACCENT_CYAN | CMD_ACCENT_PURPLE | CMD_ACCENT_GREEN
            | CMD_ACCENT_ORANGE | CMD_ACCENT_ROSE => {
                self.config.accent = match cmd {
                    CMD_ACCENT_CYAN => AccentPref::Cyan,
                    CMD_ACCENT_PURPLE => AccentPref::Purple,
                    CMD_ACCENT_GREEN => AccentPref::Green,
                    CMD_ACCENT_ORANGE => AccentPref::Orange,
                    CMD_ACCENT_ROSE => AccentPref::Rose,
                    _ => AccentPref::Auto,
                };
            }
            CMD_TOGGLE_GLASS => self.config.glass_effect = !self.config.glass_effect,
            CMD_TOGGLE_BAR_PILL => self.config.taskbar_pill_bg = !self.config.taskbar_pill_bg,
            CMD_TOGGLE_BAR => {
                if self.config.hide_tray_icons {
                    return true;
                }
                self.config.show_taskbar_bar = !self.config.show_taskbar_bar;
            }
            CMD_TOGGLE_HIDE_SLEEPING => {
                self.config.hide_sleeping_bar = !self.config.hide_sleeping_bar;
            }
            CMD_TOGGLE_HIDE_DISCONNECTED => {
                self.config.hide_disconnected_bar = !self.config.hide_disconnected_bar;
            }
            CMD_TOGGLE_ONLY_LOW_CHARGING_BAR => {
                self.config.only_low_or_charging_bar = !self.config.only_low_or_charging_bar;
            }
            CMD_TOGGLE_HIDE_TRAY => {
                self.config.hide_tray_icons = !self.config.hide_tray_icons;
                if self.config.hide_tray_icons {
                    self.config.show_taskbar_bar = true;
                }
            }
            CMD_FONT_PRESET_BASE..=CMD_FONT_PRESET_MAX => {
                let face = font::PRESETS[(cmd - CMD_FONT_PRESET_BASE) as usize];
                self.set_ui_font(face);
                return true;
            }
            CMD_FONT_CHOOSE => {
                if let Some(face) = font::choose_family(hwnd, &self.config.ui_font) {
                    self.set_ui_font(&face);
                }
                if let Some(popup) = &mut self.popup {
                    popup.show_settings();
                }
                return true;
            }
            CMD_SCALE_SMALL | CMD_SCALE_NORMAL | CMD_SCALE_LARGE => {
                self.config.taskbar_scale = match cmd {
                    CMD_SCALE_SMALL => TaskbarScale::Small,
                    CMD_SCALE_LARGE => TaskbarScale::Large,
                    _ => TaskbarScale::Normal,
                };
            }
            tray::CMD_SPACING_TIGHT | tray::CMD_SPACING_NORMAL | tray::CMD_SPACING_WIDE => {
                self.config.taskbar_spacing = match cmd {
                    tray::CMD_SPACING_TIGHT => crate::config::TaskbarSpacing::Tight,
                    tray::CMD_SPACING_WIDE => crate::config::TaskbarSpacing::Wide,
                    _ => crate::config::TaskbarSpacing::Normal,
                };
            }
            CMD_POS_RIGHT | CMD_POS_LEFT => {
                self.config.taskbar_position = if cmd == CMD_POS_LEFT {
                    TaskbarPosition::Left
                } else {
                    TaskbarPosition::Right
                };
                self.config.taskbar_floating = None;
            }
            tray::CMD_TOGGLE_TASKBAR_DRAGGABLE => {
                self.config.taskbar_draggable = !self.config.taskbar_draggable;
            }
            tray::CMD_TOGGLE_TASKBAR_SHOW_OVER_FULLSCREEN => {
                self.config.taskbar_show_over_fullscreen =
                    !self.config.taskbar_show_over_fullscreen;
            }
            CMD_OFFSET_M50 | CMD_OFFSET_M10 | CMD_OFFSET_0 | CMD_OFFSET_P10 | CMD_OFFSET_P50 => {
                let next = match cmd {
                    CMD_OFFSET_M50 => self.config.taskbar_offset_px.saturating_sub(50),
                    CMD_OFFSET_M10 => self.config.taskbar_offset_px.saturating_sub(10),
                    CMD_OFFSET_P10 => self.config.taskbar_offset_px.saturating_add(10),
                    CMD_OFFSET_P50 => self.config.taskbar_offset_px.saturating_add(50),
                    _ => 0,
                };
                self.config.taskbar_offset_px = next.clamp(
                    -crate::config::TASKBAR_OFFSET_MAX_PX,
                    crate::config::TASKBAR_OFFSET_MAX_PX,
                );
            }
            CMD_MONITOR_ALL => self.config.taskbar_monitor = crate::config::TASKBAR_MONITOR_ALL,
            tray::CMD_TOGGLE_MATCH_PRIMARY_SIZE => {
                self.config.match_primary_size = !self.config.match_primary_size;
            }
            CMD_MONITOR_BASE..=CMD_MONITOR_MAX => {
                self.config.taskbar_monitor = (cmd - CMD_MONITOR_BASE) as u8;
            }
            _ => return false,
        }
        self.save_and_refresh();
        true
    }

    fn handle_notification_command(&mut self, hwnd: HWND, cmd: u32) -> bool {
        match cmd {
            CMD_TOGGLE_NOTIFY => self.config.low_battery_notify = !self.config.low_battery_notify,
            CMD_TOGGLE_FULL_NOTIFY => {
                self.config.full_battery_notify = !self.config.full_battery_notify;
            }
            CMD_FULL_TARGET_80 | CMD_FULL_TARGET_90 | CMD_FULL_TARGET_100 => {
                self.config.full_battery_target = match cmd {
                    CMD_FULL_TARGET_80 => 80,
                    CMD_FULL_TARGET_90 => 90,
                    _ => 100,
                };
                self.config.full_battery_notify = true;
            }
            CMD_TOGGLE_QUIET_GAMES => {
                self.config.quiet_in_games = !self.config.quiet_in_games;
                self.sync_poll_control(false);
            }
            CMD_TOGGLE_CONNECT_NOTIFY => self.config.connect_notify = !self.config.connect_notify,
            tray::CMD_TOGGLE_ABNORMAL_DRAIN => {
                self.config.abnormal_drain_notify = !self.config.abnormal_drain_notify;
            }
            CMD_TOGGLE_REPEAT_CRITICAL => {
                self.config.repeat_critical_notify = !self.config.repeat_critical_notify;
            }
            CMD_TOGGLE_SOUND => self.config.low_battery_sound = !self.config.low_battery_sound,
            CMD_LOW_THRESH_10 | CMD_LOW_THRESH_15 | CMD_LOW_THRESH_20 | CMD_LOW_THRESH_30 => {
                self.config.low_battery_threshold = match cmd {
                    CMD_LOW_THRESH_10 => 10,
                    CMD_LOW_THRESH_15 => 15,
                    CMD_LOW_THRESH_30 => 30,
                    _ => 20,
                };
            }
            CMD_PICK_SOUND => {
                let s = tr();
                if let Some(path) = file_dialog::pick_open_file(
                    hwnd,
                    s.custom_sound_label,
                    &[(s.filter_wav, "*.wav"), (s.filter_all, "*.*")],
                ) {
                    self.config.custom_sound_path = path.to_string_lossy().to_string();
                    self.config.low_battery_sound = true;
                    self.save_config();
                    tray::play_alert_sound(&self.config.custom_sound_path);
                    self.apply_latest_to_ui();
                }
                return true;
            }
            CMD_CLEAR_SOUND => self.config.custom_sound_path.clear(),
            CMD_PICK_LOW_CMD => {
                let s = tr();
                if let Some(path) = file_dialog::pick_open_file(
                    hwnd,
                    s.low_action_label,
                    &[
                        (s.filter_scripts, "*.ps1;*.bat;*.cmd;*.exe"),
                        (s.filter_all, "*.*"),
                    ],
                ) {
                    self.config.low_battery_command = path.to_string_lossy().to_string();
                    self.save_and_refresh();
                }
                return true;
            }
            CMD_CLEAR_LOW_CMD => self.config.low_battery_command.clear(),
            CMD_TEST_NOTIFY => {
                tray::play_alert_sound(&self.config.custom_sound_path);
                let s = tr();
                self.last_balloon_release_url = None;
                self.tray
                    .show_info_balloon(s.test_notify_title, s.test_notify_body);
                return true;
            }
            _ => return false,
        }
        self.save_and_refresh();
        true
    }

    fn target_visible_device(&self, idx: usize, device_id: Option<&str>) -> Option<DeviceBattery> {
        let (all_devs, _) = self.latest_all_devices();
        let visible: Vec<&DeviceBattery> = all_devs
            .iter()
            .filter(|d| !self.config.hidden_devices.contains(&d.id))
            .collect();
        let device = match device_id {
            Some(id) => visible.iter().find(|dev| dev.id == id),
            None => visible.get(idx),
        };
        device
            .filter(|dev| dev.has_stable_identity())
            .copied()
            .cloned()
    }

    fn handle_device_command(&mut self, hwnd: HWND, cmd: u32, device_id: Option<&str>) -> bool {
        match cmd {
            CMD_REPORT_SELECTED_DEVICE => {
                let (lock, _) = &*self.shared;
                let device = device_id.and_then(|id| {
                    let ctrl = lock.lock().ok()?;
                    ctrl.latest_devices.iter().find(|dev| dev.id == id).cloned()
                });
                if let Some(device) = device {
                    self.request_report(ReportTarget::Device(Box::new(device)));
                }
            }
            CMD_PAUSE_DEVICE_POLL => {
                if let Some(id) = device_id {
                    self.toggle_device_polling(id);
                }
            }
            tray::CMD_TOGGLE_DEVICE_BAR => {
                if let Some(id) = device_id {
                    if !self.config.bar_hidden_devices.remove(id) {
                        self.config.bar_hidden_devices.insert(id.to_owned());
                    }
                    self.save_and_refresh();
                }
            }
            tray::CMD_RESET_DEVICE_HISTORY => {
                if let Some(id) = device_id {
                    polling::reset_device_history(&self.shared, id);
                    self.apply_latest_to_ui();
                }
            }
            tray::CMD_OPEN_DEVICE_CHART => {
                if let Some(id) = device_id {
                    if let Some(popup) = &mut self.popup {
                        popup.hide();
                    }
                    let (devices, stats) = {
                        let (devices, _) = self.latest_all_devices();
                        let stats = self
                            .shared
                            .0
                            .lock()
                            .ok()
                            .map(|ctrl| ctrl.latest_stats.clone())
                            .unwrap_or_default();
                        (devices, stats)
                    };
                    if let Some(dev) = devices.iter().find(|d| d.id == id) {
                        self.chart_window
                            .open_for(dev, stats.get(&dev.id), &self.config);
                    }
                }
            }
            tray::CMD_DISCONNECT_BT_DEVICE => {
                use std::sync::atomic::{AtomicBool, Ordering};
                static BT_DISC_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
                if let Some(id) = device_id
                    && !BT_DISC_IN_FLIGHT.swap(true, Ordering::AcqRel)
                {
                    let target_dev = self.shared.0.lock().ok().and_then(|ctrl| {
                        ctrl.latest_devices
                            .iter()
                            .find(|d| {
                                d.id == id
                                    && d.connection == crate::model::ConnectionType::Bluetooth
                                    && !d.is_inactive()
                            })
                            .map(|d| (d.container_id.clone(), d.id.clone(), d.name.clone()))
                    });
                    if let Some((container_id, dev_id, raw_name)) = target_dev {
                        let hwnd_raw = hwnd as usize;
                        let spawned = std::thread::Builder::new()
                            .name("battray-bt-disc".to_owned())
                            .spawn(move || {
                                if crate::providers::bluetooth::disconnect_bt_by_id_or_name(
                                    container_id.as_deref(),
                                    &dev_id,
                                    &raw_name,
                                ) {
                                    std::thread::sleep(std::time::Duration::from_millis(300));
                                }
                                BT_DISC_IN_FLIGHT.store(false, Ordering::Release);
                                let target = hwnd_raw as HWND;
                                if unsafe { IsWindow(target) != 0 } {
                                    unsafe {
                                        PostMessageW(
                                            target,
                                            WM_APP_POPUP_COMMAND,
                                            CMD_REFRESH as usize,
                                            0,
                                        );
                                    }
                                }
                            });
                        if spawned.is_err() {
                            BT_DISC_IN_FLIGHT.store(false, Ordering::Release);
                        }
                    } else {
                        BT_DISC_IN_FLIGHT.store(false, Ordering::Release);
                    }
                }
            }
            CMD_UNPIN => {
                self.config.pinned_device_id = None;
                self.save_and_refresh();
            }
            CMD_UNHIDE_ALL_DEVICES => {
                self.config.hidden_devices.clear();
                self.save_and_refresh();
            }
            CMD_TOGGLE_DEVICE_BASE..=CMD_TOGGLE_DEVICE_MAX => {
                let idx = (cmd - CMD_TOGGLE_DEVICE_BASE) as usize;
                let (all_devs, _) = self.latest_all_devices();
                let dev = match device_id {
                    Some(id) => all_devs.iter().find(|dev| dev.id == id),
                    None => all_devs.get(idx),
                };
                if let Some(dev) = dev.filter(|dev| dev.has_stable_identity()) {
                    if !self.config.hidden_devices.remove(&dev.id) {
                        self.config.hidden_devices.insert(dev.id.clone());
                    }
                    self.save_and_refresh();
                }
            }
            CMD_DEV_UP_BASE..=CMD_DEV_UP_MAX | CMD_DEV_DOWN_BASE..=CMD_DEV_DOWN_MAX => {
                let down = cmd >= CMD_DEV_DOWN_BASE;
                let base = if down {
                    CMD_DEV_DOWN_BASE
                } else {
                    CMD_DEV_UP_BASE
                };
                self.reorder_device((cmd - base) as usize, down, device_id);
            }
            CMD_DEV_RENAME_BASE..=CMD_DEV_RENAME_MAX => {
                let idx = (cmd - CMD_DEV_RENAME_BASE) as usize;
                if let Some(dev) = self.target_visible_device(idx, device_id) {
                    let s = tr();
                    if let Some(new_name) = rename_dialog::prompt_device_rename(
                        hwnd,
                        &dev.name,
                        &self.config.ui_font,
                        s.rename_title,
                        s.btn_ok,
                        s.btn_cancel,
                        self.config.theme,
                        self.config.accent,
                    ) {
                        let clean = config::sanitize_alias(&new_name);
                        if clean.is_empty() {
                            self.config.device_aliases.remove(&dev.id);
                        } else {
                            self.config.device_aliases.insert(dev.id, clean);
                        }
                        self.save_and_refresh();
                    }
                }
            }
            CMD_DEV_COLOR_BASE..=CMD_DEV_COLOR_MAX => {
                let idx = (cmd - CMD_DEV_COLOR_BASE) as usize;
                if let Some(dev) = self.target_visible_device(idx, device_id) {
                    let cur = self.config.device_colors.get(&dev.id).copied();
                    match config::DeviceBrandColor::cycle(cur) {
                        Some(next) => {
                            self.config.device_colors.insert(dev.id, next);
                            self.config.brand_colors_bar = true;
                            self.config.monochrome_bar = false;
                        }
                        None => {
                            self.config.device_colors.remove(&dev.id);
                        }
                    }
                    self.save_and_refresh();
                }
            }
            CMD_DEV_COLOR_PICK_BASE..=CMD_DEV_COLOR_PICK_MAX => {
                let idx = (cmd - CMD_DEV_COLOR_PICK_BASE) as usize;
                if let Some(dev) = self.target_visible_device(idx, device_id) {
                    let initial = taskbar_bar::brand_color_rgb_with_override(
                        &dev.name,
                        &dev.id,
                        self.config.device_colors.get(&dev.id).copied(),
                        false,
                    )
                    .unwrap_or((0, 184, 252));
                    if let Some((r, g, b)) = choose_device_color(hwnd, initial) {
                        self.config
                            .device_colors
                            .insert(dev.id, config::DeviceBrandColor::Custom(r, g, b));
                        self.config.brand_colors_bar = true;
                        self.config.monochrome_bar = false;
                        self.save_and_refresh();
                    }
                }
            }
            CMD_DEV_THRESH_BASE..=CMD_DEV_THRESH_MAX => {
                let idx = (cmd - CMD_DEV_THRESH_BASE) as usize;
                if let Some(dev) = self.target_visible_device(idx, device_id) {
                    let next = match self.config.device_thresholds.get(&dev.id).copied() {
                        None => Some(10),
                        Some(10) => Some(15),
                        Some(15) => Some(20),
                        Some(20) => Some(30),
                        Some(_) => None,
                    };
                    match next {
                        Some(v) => {
                            self.config.device_thresholds.insert(dev.id, v);
                        }
                        None => {
                            self.config.device_thresholds.remove(&dev.id);
                        }
                    }
                    self.save_and_refresh();
                }
            }
            CMD_DEV_ICON_BASE..=CMD_DEV_ICON_MAX => {
                let idx = (cmd - CMD_DEV_ICON_BASE) as usize;
                if let Some(dev) = self.target_visible_device(idx, device_id) {
                    let next_kind = dev.kind.cycle_user_kind();
                    self.config.device_icons.insert(dev.id, next_kind);
                    self.save_and_refresh();
                }
            }
            CMD_DEV_HIDE_BASE..=CMD_DEV_HIDE_MAX => {
                let idx = (cmd - CMD_DEV_HIDE_BASE) as usize;
                if let Some(dev) = self.target_visible_device(idx, device_id) {
                    self.config.hidden_devices.insert(dev.id);
                    self.save_and_refresh();
                }
            }
            _ => return false,
        }
        true
    }

    fn reorder_device(&mut self, fallback_idx: usize, down: bool, device_id: Option<&str>) {
        let (all_devs, _) = self.latest_all_devices();
        let visible: Vec<&DeviceBattery> = all_devs
            .iter()
            .filter(|d| !self.config.hidden_devices.contains(&d.id))
            .collect();
        let index = if let Some(id) = device_id {
            visible.iter().position(|d| d.id == id)
        } else {
            Some(fallback_idx)
        };
        let Some(idx) = index.filter(|idx| *idx < visible.len()) else {
            return;
        };
        let target = if down {
            idx.checked_add(1)
        } else {
            idx.checked_sub(1)
        };
        let Some(other) = target.and_then(|i| visible.get(i)) else {
            return;
        };
        if !visible[idx].has_stable_identity() || !other.has_stable_identity() {
            return;
        }
        let mut order: Vec<String> = all_devs
            .iter()
            .filter(|d| d.has_stable_identity())
            .map(|d| d.id.clone())
            .collect();
        for id in &self.config.device_order {
            if !order.contains(id) {
                order.push(id.clone());
            }
        }
        if let (Some(a), Some(b)) = (
            order.iter().position(|id| id == &visible[idx].id),
            order.iter().position(|id| id == &other.id),
        ) {
            order.swap(a, b);
            self.config.device_order = order;
            self.save_and_refresh();
        }
    }

    fn handle_system_command(&mut self, hwnd: HWND, cmd: u32) {
        match cmd {
            CMD_REFRESH => self.trigger_refresh(),
            CMD_OPEN_SETTINGS => {
                if let Some(ref mut popup) = self.popup {
                    popup.show_settings();
                }
            }
            CMD_OPEN_UPDATE => {
                self.auto_install_failed_tag = None;
                self.start_install_update(hwnd);
            }
            CMD_REPORT_DEVICE => self.request_report(ReportTarget::All),
            CMD_TOGGLE_PROBE_UNKNOWN => {
                self.config.probe_unknown_devices = !self.config.probe_unknown_devices;
                self.save_config();
                self.sync_poll_control(true);
                self.apply_latest_to_ui();
            }
            CMD_BT_IDLE_0 | CMD_BT_IDLE_15 | CMD_BT_IDLE_30 | CMD_BT_IDLE_60 => {
                self.config.bt_idle_disconnect_mins = match cmd {
                    CMD_BT_IDLE_15 => 15,
                    CMD_BT_IDLE_30 => 30,
                    CMD_BT_IDLE_60 => 60,
                    _ => 0,
                };
                self.save_and_refresh();
            }
            CMD_TOGGLE_HOTKEY => {
                self.set_hotkey_registration(hwnd, !self.hotkey_registered);
                self.config.global_hotkey_enabled = self.hotkey_registered;
                self.save_and_refresh();
            }
            CMD_TOGGLE_EXPORT_JSON => {
                self.config.export_status_json = !self.config.export_status_json;
                self.save_and_refresh();
            }
            tray::CMD_TOGGLE_RTSS_OSD => {
                self.config.rtss_osd = !self.config.rtss_osd;
                if !self.config.rtss_osd {
                    self.rtss_osd.clear();
                }
                self.save_and_refresh();
            }
            tray::CMD_TOGGLE_HWINFO_SENSORS => {
                self.config.hwinfo_sensors = !self.config.hwinfo_sensors;
                if !self.config.hwinfo_sensors {
                    self.sensor_export.clear();
                }
                self.save_and_refresh();
            }
            CMD_EXPORT_CONFIG => self.export_config_dialog(hwnd),
            CMD_IMPORT_CONFIG => self.import_config_dialog(hwnd),
            tray::CMD_EXPORT_HISTORY_CSV => self.export_history_csv_dialog(hwnd),
            tray::CMD_OPEN_CUSTOM_DEVICES => open_custom_devices_file(),
            CMD_TOGGLE_SYS_BATTERY => {
                self.config.show_system_battery = !self.config.show_system_battery;
                self.save_config();
                self.sync_poll_control(true);
                self.apply_latest_to_ui();
            }
            CMD_TOGGLE_AUTO_UPDATE => {
                self.config.auto_check_updates = !self.config.auto_check_updates;
                self.save_and_refresh();
            }
            CMD_TOGGLE_AUTO_INSTALL => {
                if self.config.auto_check_updates {
                    self.config.auto_install_updates = !self.config.auto_install_updates;
                    self.auto_install_failed_tag = None;
                    self.save_and_refresh();
                }
            }
            CMD_TOGGLE_PROVIDER_BASE..=CMD_TOGGLE_PROVIDER_MAX => {
                let idx = (cmd - CMD_TOGGLE_PROVIDER_BASE) as usize;
                if let Some(&(key, _)) = crate::config::PROVIDER_GROUPS.get(idx) {
                    if !self.config.disabled_providers.remove(key) {
                        self.config.disabled_providers.insert(key.to_owned());
                    }
                    self.save_config();
                    self.sync_poll_control(true);
                    self.apply_latest_to_ui();
                }
            }
            CMD_CHECK_UPDATES => {
                self.start_update_check(hwnd, true, 0);
            }
            CMD_TOGGLE_MULTI => {
                if self.config.hide_tray_icons {
                    self.config.hide_tray_icons = false;
                    self.config.multi_icon_mode = true;
                } else {
                    self.config.multi_icon_mode = !self.config.multi_icon_mode;
                }
                self.save_and_refresh();
            }
            CMD_INTERVAL_30 | CMD_INTERVAL_60 | CMD_INTERVAL_180 | CMD_INTERVAL_300 => {
                let secs = match cmd {
                    CMD_INTERVAL_30 => 30,
                    CMD_INTERVAL_60 => 60,
                    CMD_INTERVAL_300 => 300,
                    _ => 180,
                };
                self.update_poll_interval(secs);
                self.apply_latest_to_ui();
            }
            CMD_LANG_AUTO => self.set_language(LangPref::Auto),
            CMD_LANG_TR => self.set_language(LangPref::Tr),
            CMD_LANG_EN => self.set_language(LangPref::En),
            CMD_LANG_DE => self.set_language(LangPref::De),
            CMD_LANG_ES => self.set_language(LangPref::Es),
            CMD_LANG_FR => self.set_language(LangPref::Fr),
            CMD_LANG_RU => self.set_language(LangPref::Ru),
            CMD_LANG_JA => self.set_language(LangPref::Ja),
            CMD_LANG_KO => self.set_language(LangPref::Ko),
            CMD_LANG_PT => self.set_language(LangPref::Pt),
            CMD_LANG_PL => self.set_language(LangPref::Pl),
            CMD_LANG_ZH => self.set_language(LangPref::Zh),
            CMD_TOGGLE_AUTOSTART => {
                let next = !is_autostart_enabled();
                set_autostart_enabled(next);
                if !self.config.autostart_initialized {
                    self.config.autostart_initialized = true;
                    self.save_config();
                }
                self.apply_latest_to_ui();
            }
            tray::CMD_TOGGLE_ADDON_LOOK => {
                let next = !self.config.follow_rustyfiles_look;
                let Ok(exe) = std::env::current_exe() else {
                    return;
                };
                self.config.follow_rustyfiles_look = next;
                if self.config.try_save().is_err() {
                    self.config.follow_rustyfiles_look = !next;
                    return;
                }
                if std::process::Command::new(exe)
                    .arg("--wait-restart")
                    .spawn()
                    .is_err()
                {
                    self.config.follow_rustyfiles_look = !next;
                    let _ = self.config.try_save();
                    return;
                }
                addon_look::set_follow_look(next);
                self.begin_shutdown();
            }
            CMD_EXIT => {
                self.begin_shutdown();
            }
            _ => {}
        }
    }

    fn export_file_dialog(
        &mut self,
        hwnd: HWND,
        title: &str,
        default_name: &str,
        filters: &[(&str, &str)],
        build_bytes: impl FnOnce(&Self) -> Vec<u8>,
    ) {
        let s = tr();
        if let Some(path) = file_dialog::pick_save_file(hwnd, title, default_name, filters) {
            self.last_balloon_release_url = None;
            let data = build_bytes(self);
            let result = config::write_atomic(&path, &data);
            let message = if result.is_ok() {
                s.export_done
            } else {
                s.backup_io_failed
            };
            self.tray.show_info_balloon(title, message);
        }
    }

    fn export_config_dialog(&mut self, hwnd: HWND) {
        let s = tr();
        self.export_file_dialog(
            hwnd,
            s.backup_label,
            "battray-config.ini",
            &[(s.filter_ini, "*.ini"), (s.filter_all, "*.*")],
            |this| this.config.to_ini().into_bytes(),
        );
    }

    fn export_history_csv_dialog(&mut self, hwnd: HWND) {
        let s = tr();
        self.export_file_dialog(
            hwnd,
            s.history_export_label,
            "battray-history.csv",
            &[(s.filter_csv, "*.csv"), (s.filter_all, "*.*")],
            |this| {
                let (all_devs, _) = this.latest_all_devices();
                polling::export_history_csv(&this.shared, &all_devs)
                    .unwrap_or_else(|| {
                        "device_id,device_name,unix_timestamp,percent\r\n".to_owned()
                    })
                    .into_bytes()
            },
        );
    }

    fn import_config_dialog(&mut self, hwnd: HWND) {
        let s = tr();
        let Some(path) = file_dialog::pick_open_file(
            hwnd,
            s.backup_label,
            &[(s.filter_ini, "*.ini"), (s.filter_all, "*.*")],
        ) else {
            return;
        };
        self.last_balloon_release_url = None;
        const MAX_BACKUP_BYTES: u64 = 256 * 1024;
        let Ok(meta) = std::fs::metadata(&path) else {
            self.tray
                .show_info_balloon(s.backup_label, s.backup_io_failed);
            return;
        };
        if !meta.is_file() || meta.len() > MAX_BACKUP_BYTES {
            self.tray
                .show_info_balloon(s.backup_label, s.backup_invalid);
            return;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            self.tray
                .show_info_balloon(s.backup_label, s.backup_io_failed);
            return;
        };
        let Some(imported) = self.config.import_backup(&text) else {
            self.tray
                .show_info_balloon(s.backup_label, s.backup_invalid);
            return;
        };
        if imported.try_save().is_err() {
            self.tray
                .show_info_balloon(s.backup_label, s.backup_io_failed);
            return;
        }
        self.config = imported;
        addon_look::set_follow_look(self.config.follow_rustyfiles_look);
        if !addon_look::follows_look() {
            set_lang_pref(self.config.language);
        } else {
            set_lang_pref(addon_look::addon_language());
        }
        icon::set_battery_color_thresholds(self.config.color_red_pct, self.config.color_yellow_pct);
        self.set_hotkey_registration(hwnd, self.config.global_hotkey_enabled);
        self.sync_poll_control(true);
        self.apply_latest_to_ui();
        let s = tr();
        self.tray.show_info_balloon(s.backup_label, s.import_done);
    }
}

fn choose_device_color(owner: HWND, initial: (u8, u8, u8)) -> Option<(u8, u8, u8)> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW,
    };

    let to_colorref = |(r, g, b): (u8, u8, u8)| -> u32 {
        u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16)
    };
    let mut custom_colors = [0x00FF_FFFFu32; 16];
    let presets = [
        config::DeviceBrandColor::Green,
        config::DeviceBrandColor::Blue,
        config::DeviceBrandColor::Orange,
        config::DeviceBrandColor::Yellow,
        config::DeviceBrandColor::Red,
        config::DeviceBrandColor::Purple,
        config::DeviceBrandColor::Teal,
        config::DeviceBrandColor::Pink,
        config::DeviceBrandColor::Indigo,
        config::DeviceBrandColor::Silver,
    ];
    for (slot, preset) in custom_colors.iter_mut().zip(presets) {
        *slot = to_colorref(preset.rgb(false));
    }

    let mut cc: CHOOSECOLORW = unsafe { std::mem::zeroed() };
    cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
    cc.hwndOwner = owner;
    cc.rgbResult = to_colorref(initial);
    cc.lpCustColors = custom_colors.as_mut_ptr();
    cc.Flags = CC_ANYCOLOR | CC_FULLOPEN | CC_RGBINIT;

    if unsafe { ChooseColorW(&mut cc) } == 0 {
        return None;
    }
    let c = cc.rgbResult;
    Some((
        (c & 0xFF) as u8,
        ((c >> 8) & 0xFF) as u8,
        ((c >> 16) & 0xFF) as u8,
    ))
}

fn open_custom_devices_file() {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let Some(path) = crate::providers::custom_profiles::custom_profiles_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if !path.exists() {
        let template = "\
# BatTray custom HID device profiles\n\
# Uncomment and edit a section below to add your own wireless device.\n\
# Documentation: https://github.com/MertBak/battray#custom-devices\n\
#\n\
# [My Wireless Device]\n\
# vid=0x1234\n\
# pid=0x5678\n\
# usage_page=0xFF00\n\
# kind=mouse\n\
# connection=2.4g\n\
# mode=feature\n\
# request=0x01 0x02\n\
# battery_offset=2\n\
# battery_max=100\n";
        let _ = std::fs::write(&path, template);
    }
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

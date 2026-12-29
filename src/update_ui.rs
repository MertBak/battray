use super::*;

fn should_auto_install_update(
    auto_check: bool,
    auto_install: bool,
    settings_open: bool,
    game_active: bool,
    busy: bool,
    available_tag: Option<&str>,
    failed_tag: Option<&str>,
) -> bool {
    let Some(tag) = available_tag else {
        return false;
    };
    auto_check && auto_install && !settings_open && !game_active && !busy && failed_tag != Some(tag)
}

impl AppState {
    pub(super) fn start_update_check(&mut self, hwnd: HWND, manual: bool, delay_secs: u64) {
        // RustyFiles updates its add-ons itself (docs/addons.md rule 4): no
        // update network calls or self-install while running as an add-on.
        if crate::addon_look::is_addon() {
            self.manual_update_requested = false;
            self.update_checking = false;
            return;
        }
        if self.update_installing {
            return;
        }
        if self.update_checking {
            if manual {
                self.manual_update_requested = true;
            }
            return;
        }
        self.update_checking = true;
        self.manual_update_requested = manual;
        self.apply_latest_to_ui();
        let slot = Arc::clone(&self.update_slot);
        let hwnd_raw = hwnd as usize;
        thread::spawn(move || {
            if delay_secs > 0 {
                thread::sleep(Duration::from_secs(delay_secs));
            }
            let result = check_for_update();
            if let Ok(mut guard) = slot.lock() {
                *guard = Some((manual, result));
            }
            unsafe {
                PostMessageW(hwnd_raw as HWND, WM_APP_UPDATE_RESULT, 0, 0);
            }
        });
    }

    pub(super) fn handle_update_result(&mut self, hwnd: HWND) {
        self.update_checking = false;
        let payload = self
            .update_slot
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        let Some((check_manual, result)) = payload else {
            self.manual_update_requested = false;
            return;
        };
        let manual = check_manual || std::mem::take(&mut self.manual_update_requested);

        let s = tr();
        match result {
            UpdateCheckResult::UpdateAvailable(info) => {
                self.config.last_update_check_unix = unix_now_secs();
                self.save_config();
                let tag = info.tag.clone();
                let release_url = info.release_url.clone();
                let title = format!("{} ({})", s.update_avail_title, tag);
                self.update_retry_at = None;
                let will_auto_install = !manual && self.can_auto_install_tag(&tag);
                self.available_update = Some(info);
                if manual {
                    if let Some(popup) = &mut self.popup {
                        popup.show_settings();
                    }
                } else if !will_auto_install
                    && !(self.config.quiet_in_games && taskbar_bar::is_fullscreen_game_active())
                {
                    self.last_balloon_release_url = Some(release_url);
                    self.tray.show_info_balloon(&title, s.update_avail_body);
                }
            }
            UpdateCheckResult::UpToDate { current, .. } => {
                self.config.last_update_check_unix = unix_now_secs();
                self.save_config();
                self.update_retry_at = None;
                self.available_update = None;
                if manual {
                    self.last_balloon_release_url = None;
                    let body = format!("{} (v{}).", s.update_uptodate_body, current);
                    self.tray.show_info_balloon(s.update_uptodate_title, &body);
                }
            }
            UpdateCheckResult::Failed => {
                self.update_retry_at = Some(Instant::now() + Duration::from_secs(900));
                if manual {
                    self.last_balloon_release_url = None;
                    self.tray
                        .show_info_balloon(s.update_failed_title, s.update_failed_body);
                }
            }
        }
        self.apply_latest_to_ui();
        if !manual {
            self.maybe_auto_install_update(hwnd);
        }
    }

    fn can_auto_install_tag(&self, tag: &str) -> bool {
        if crate::addon_look::is_addon() {
            return false;
        }
        let popup_open = self
            .popup
            .as_ref()
            .is_some_and(PopupWindow::is_open_or_animating);
        should_auto_install_update(
            self.config.auto_check_updates,
            self.config.auto_install_updates,
            popup_open,
            false,
            self.update_checking || self.update_installing,
            Some(tag),
            self.auto_install_failed_tag.as_deref(),
        ) && !taskbar_bar::is_fullscreen_game_active()
    }

    pub(super) fn maybe_auto_install_update(&mut self, hwnd: HWND) {
        let Some(tag) = self.available_update.as_ref().map(|u| u.tag.clone()) else {
            return;
        };
        if self.can_auto_install_tag(&tag) {
            self.start_install_update(hwnd);
        }
    }
    pub(super) fn start_install_update(&mut self, hwnd: HWND) {
        if crate::addon_look::is_addon() {
            return;
        }
        if self.update_checking || self.update_installing {
            return;
        }
        let Some(info) = self.available_update.clone() else {
            return;
        };
        self.update_installing = true;
        self.apply_latest_to_ui();
        let slot = Arc::clone(&self.install_slot);
        let hwnd_raw = hwnd as usize;
        thread::spawn(move || {
            let result = install_update(&info);
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(result);
            }
            unsafe { PostMessageW(hwnd_raw as HWND, WM_APP_SELF_UPDATE_DONE, 0, 0) };
        });
    }

    pub(super) fn finish_install_update(&mut self, hwnd: HWND) {
        self.update_installing = false;
        let result = self
            .install_slot
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(InstallResult::Restarting(handoff)) = result
            && handoff.commit()
        {
            self.handle_command(hwnd, CMD_EXIT, None);
        } else {
            self.auto_install_failed_tag = self.available_update.as_ref().map(|u| u.tag.clone());
            let s = tr();
            self.last_balloon_release_url = None;
            self.tray
                .show_info_balloon(s.update_install_failed_title, s.update_install_failed_body);
            self.apply_latest_to_ui();
        }
    }

    pub(super) fn acknowledge_update_ready(&mut self) {
        let has_entry_point = self.tray.has_visible_icons()
            || self.hotkey_registered
            || self.bar.as_ref().is_some_and(TaskbarWidget::is_visible);
        if self.popup.is_some()
            && has_entry_point
            && let Some(token) = self.update_ready_token.take()
        {
            signal_update_ready(&token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_install_update_respects_opt_in_guards_and_failed_tag() {
        assert!(should_auto_install_update(
            true,
            true,
            false,
            false,
            false,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            false,
            true,
            false,
            false,
            false,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            true,
            false,
            false,
            false,
            false,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            true,
            true,
            true,
            false,
            false,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            true,
            true,
            false,
            true,
            false,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            true,
            true,
            false,
            false,
            true,
            Some("v2.21.0"),
            None
        ));
        assert!(!should_auto_install_update(
            true,
            true,
            false,
            false,
            false,
            Some("v2.21.0"),
            Some("v2.21.0")
        ));
        assert!(should_auto_install_update(
            true,
            true,
            false,
            false,
            false,
            Some("v2.21.1"),
            Some("v2.21.0")
        ));
    }
}

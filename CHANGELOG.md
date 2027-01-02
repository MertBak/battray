# Changelog

All notable changes to BatTray are documented in this file.
For earlier releases, see [GitHub Releases](https://github.com/MertBak/battray/releases).

## [2.35.2] - 2027-01-02

### Fixed
- **Logitech HID++ `0x1001` Charging Voltage & Wired/Receiver Duplicates (`#105`, `#106`):** Fixed voltage-only Logitech mice (e.g. G502 LIGHTSPEED) jumping to inflated percentages and reporting "Full" minutes after plugging in — charging now uses a charging voltage/plateau time estimate capped at 99% until the mouse reports full (`flags & 0x07 == 1`), holds the displayed level for 3 minutes after mid-charge unplug while voltage settles without double-counting charge cycles, and deduplicates wired USB (`0xC000..=0xC4FF`) and receiver slots by HID++ unit ID (shown as a single card labelled USB while plugged in) — thanks `@MikeFox303`.

## [2.35.1] - 2027-01-02

### Fixed
- LAMZU Maya X 8K (`373E:001E`) now waits 100 ms before reading the first `0x83` battery reply and skips responses to a different command. This addresses a possible stale reading near full charge (#103). Report Device includes the receiver's raw percentage and power state for comparison with LAMZU Aurora.

## [2.35.0] - 2027-01-02

### Added
- **HWiNFO64 & AIDA64 Custom Sensors:** Added an optional **HWiNFO / AIDA64 Sensors** toggle under **Settings → System → Advanced** that exports battery levels to `HKCU\Software\HWiNFO64\Sensors\Custom\BatTray` (`Usage0..N`) and AIDA64 `ImportValues` (`DW1..10` / `Str1..10`, only when AIDA64 is installed and without touching foreign slots) for sensor panels, mini case LCDs, and Rainmeter.
- **7-Day Detailed Battery Chart Window:** Added a standalone DPI-aware battery history chart window opened from the expanded device card's **`Chart ↗`** button or by clicking the inline chart, featuring 7d/24h range switching, 0–100% gridlines, vertical charge-event markers, interactive hover crosshair with local time, and a 4-column telemetry summary strip.
- **Fast CLI Status Query (`--status`):** Added `battray.exe --status [--json] [--percent] [--device <name>] [--fresh]` for scripts, Rainmeter, and Stream Deck, reading fresh `status.json` when available to avoid HID contention and falling back to a live poll.
- **Abnormal Battery Drain Alert:** Added an optional **Abnormal Drain Alert** toggle under **Settings → Notifications** that alerts once per discharge cycle when a calibrated device drains at least 2× faster than its normal baseline (≥ +2.0 %/h over ≥ 30 min and ≥ 6% drop).

## [2.34.0] - 2027-01-02

### Added
- **RTSS In-Game Overlay (`#100`):** Added an optional **Show in RTSS Overlay** toggle under **Settings → System → Advanced** that writes visible device battery levels directly to RivaTuner Statistics Server's `RTSSSharedMemoryV2` using BatTray's own `"BatTray"` OSD slot (one line per device, sky-blue `+` charging indicator, red low-battery alert, updates only on existing polls, no-op when RTSS isn't running, cleanly releases its slot on toggle-off or exit) — thanks `@riyaddl`.

### Fixed
- **Customizable & Monochrome Bar/Ring Colors (`#101`):** Honored per-device custom colors and Brand Colors on RustyFiles add-on taskbar bars/rings (previously ignored in add-on mode), and ensured low-battery mode always renders the bar/ring in red even when `low_battery_threshold` is higher than `color_red_pct` — thanks `@riyaddl`.

## [2.33.4] - 2027-01-01

### Fixed
- **Audit P1 bug & reliability fixes:**
  - **Laptop Measured ETA (`src/providers/mod.rs`):** Stopped history estimation from overwriting Windows' hardware-measured `sys:laptop` remaining-time ETA.
  - **USB UPS 1-bit status flags (`src/providers/power.rs`):** Added `HIDP_BUTTON_CAPS` / `HidP_GetUsages` support for 1-bit `Charging`/`Discharging`/`ACPresent` flags and reused the open feature handle instead of opening a duplicate metadata handle.
  - **Ninjutso Ten / Ten Air USB (`src/providers/oem.rs`):** Excluded wired `093A:E020` from the wireless link (`0x13`) check.
  - **Razer headsets (`src/providers/razer/`):** Deferred `Disconnected` specialized-headset results so remaining HID collections are still probed, rejected non-boolean charging sentinels in the PA bridge parser, removed swapped dead Nari rows from `RAZER_HEADSET_PIDS`, and added automatic restart + diagnostics logging for stopped BlackShark V3 listeners.
  - **SteelSeries Nova & Glorious (`src/providers/steelseries.rs`, `src/providers/compx.rs`):** Matched 64-byte Nova output report lengths (instead of forcing 65 bytes), required `output_len >= 64` for unlisted fallbacks, and rejected invalid Glorious `> 100` battery values instead of clamping `0xFF` to `100%`.
  - **HID overlapped I/O & crash logger (`src/hid_util.rs`, `src/crash_log.rs`):** Wrapped `PendingIo::buffer` in `UnsafeCell<Vec<u8>>` to avoid aliasing UB; made the Windows unhandled-exception filter heap-free (`CreateFileW`/`WriteFile` on a stack buffer), scrubbed `C:\Users\<user>\` paths and control chars from panic messages, and bounded `last-crash.txt` reads.
  - **RustyFiles Add-on UI & Popup (`src/popup.rs`, `src/popup/canvas.rs`, `src/addon_look.rs`, `src/rustyfiles_sync.rs`):** Added `GdiFlush()` before DirectComposition DIB reads, killed the 500 ms HyperGlass timer while hidden, called `glass::shown()` after `ShowWindow`/reposition, moved `addon_mode` onto `PopupInner` outside `RefCell`, gated update UI and `effective_dpi()` properly on `is_addon()` / `follows_look()`, and resolved standalone RustyFiles font availability.
  - **Taskbar & multi-monitor (`src/taskbar_bar.rs`, `src/taskbar_bar/anchor.rs`):** Cached `monitor_name()` (invalidated on `WM_DISPLAYCHANGE`) to stop twice-per-second `QueryDisplayConfig` calls on the UI thread, switched non-Explorer fullscreen guards to `fullscreen_on_monitor`, cleared hover state on hide, prevented hidden RustyFiles backdrops from blocking Explorer fallback, and narrowed `has_island_band()` to real side islands.
  - **Core, autostart & CI (`src/main.rs`, `src/commands.rs`, `src/config.rs`, `.github/workflows/ci.yml`):** Unified `AppState::begin_shutdown()`, saved `follow_rustyfiles_look` before spawning `--wait-restart`, synced add-on look/language after backup import, canonicalized junction targets and protected foreign `Run\BatTray` entries during autostart refresh, pinned `winget-release` to `BatTray-Setup\.exe$` with a `!prerelease` guard, and removed stale `v2.23.0` root `SHA256SUMS.txt` / `.sig` files.

## [2.33.3] - 2027-01-01

### Added
- **Ninjutso Sora V2, Ten / Ten Air, Sora V3 & Sprime PM1 (`#98`):** Added native NinjaForce HID feature-report battery & charging support for **Ninjutso Sora V2** (`1915:AE1C` 2.4 GHz receiver, `1915:AE11` USB cable, and 8K variants `AE8A`/`AE8C`/`AE12`/`AE14`/`AE16`), **Sprime PM1** (`1915:AC1C`/`AC11`/`AD8C`), **Ninjutso Ten / Ten Air** (`093A:EB01`/`E020`), and **Ninjutso Sora V3** (`093A:EB02`/`E010`) — thanks `@DrenovD`.

## [2.33.2] - 2027-01-01

### Fixed
- **RustyFiles maximized backdrop pill shape (#97):** Kept BatTray's full rounded pill capsule and island-matched height on RustyFiles docks when a solid or blur maximized backdrop appears behind the islands, instead of collapsing into a 4 px rectangle — thanks `@riyaddl`.

## [2.33.1] - 2027-01-01

### Added
- **Razer BlackShark V3 Pro (`1532:0577`):** Added receiver-only battery, charging, and link listener support using the V3 Pro's 1-byte zero-padded battery query (`f[6] = 5`).
- **Razer Avnera Feature `0xFF` Headsets:** Added native Avnera battery and charging protocol support for **BlackShark V2 Pro (2020)** (`1532:0528`), **Barracuda X (2021)** (`1532:0536`), **Nari** (`1532:051C`), **Nari Ultimate** (`1532:051A`), and **Nari Essential** (`1532:051E`).
- **Razer Airoha PA Bridge Headsets:** Added native `PA` bridge protocol (with guaranteed local-mode restore) for **BlackShark V2 Pro (2023)** (`1532:0555`) and **Barracuda Pro** (`1532:053A`).

### Changed
- **Modularized Razer Provider (`src/providers/razer/`):** Split the 2,600-line `src/providers/razer.rs` into focused submodules (`mod.rs`, `blackshark_v3.rs`, `barracuda_x.rs`, `headsets.rs`).

## [2.33.0] - 2027-01-01

### Added
- **Universal USB UPS HID Descriptor Support & Laptop Battery ETA (`src/providers/power.rs`):** Added HID Power Device Class descriptor parsing (`UP=0x0084` / `0x0085:0x0066`, charging/discharging/AC flags) so CyberPower, APC, Eaton, and Tripp Lite USB UPS units work automatically alongside the existing fixed-report fallback. System laptop batteries now also report Windows' real remaining time ETA (`battery_life_time`).
- **Per-Device Taskbar Visibility Toggle (`bar_hidden_devices`):** Added a **Taskbar: On / Off** button on expanded device cards so you can keep a device visible in the flyout while hiding it from the taskbar widget. Persists in `config.ini` and backups, migrates with device IDs, and is localized across all 11 languages.
- **Custom HID Profiles Shortcut (`custom-devices.ini`):** Added a **Custom HID Profiles → Open** button under **Settings → System → Advanced** that creates a commented starter template if missing and opens it directly.
- **Local Crash & Panic Logger (`src/crash_log.rs`):** Captures Rust panics and unhandled Windows exceptions to `last-crash.txt` (sanitized relative source paths / module offsets only — no host user paths) and appends it to `--diagnostics`.

## [2.32.12] - 2027-01-01

### Fixed
- **RustyFiles Add-on HyperGlass & DWM Materials in Release Zip (#96):** Built the RustyFiles add-on release artifact (`battray-<ver>-x64.zip`) in CI with `--features rustyfiles-glass` (while keeping standalone `battray.exe` and `BatTray-Setup.exe` zero-bloat on `windows-sys` only). Previously CI zipped the default non-glass binary into `battray-<ver>-x64.zip`, compiling in `presenter_stub.rs` and forcing `Material: Solid` instead of HyperGlass / Mica / Acrylic. Thanks to `@thebefast6239`.

## [2.32.11] - 2027-01-01

### Added
- **Razer `FF14` Report 02 Headset Family (`1532:0565`/`056E`, `0574`, `056C`, `0568`/`0567`, `0588`/`0587`):** Added 64-byte Report ID `0x02` (`UP=0xFF14` / `0xFF00`) battery and charging telemetry for the Razer BlackShark V2 HyperSpeed (2.4 GHz & USB), Barracuda X Chroma, Kraken V4, Kraken V4 Pro (hub & USB), and Kraken Kitty V3 Pro (2.4 GHz & USB), with raw hex diagnostics for unrecognized replies.

## [2.32.10] - 2027-01-01

### Added
- **Razer Barracuda V2 Pro Support (`1532:0592`, `1532:0593`) (#95):** Added battery and charging support for the Razer Barracuda V2 Pro 2.4 GHz receiver (`1532:0592`) and USB cable (`1532:0593`) over Razer's 64-byte Protocol 40 interrupt channel (`UP=0xFF14 U=0x0001`, Report ID `0x02`), with raw hex diagnostics for unrecognized replies. Thanks to `@ThalionD`.

## [2.32.9] - 2027-01-01

### Added
- **MCHOSE V3 Series Support (`3837:1018`, `1014`, `1016`, `4026–4038`) (#94):** Added MCHOSE V3 M-frame (`0x4D` / `0x0900`) battery and charging support for the A7 V3, K7 V2, A5 V3, K5, R7 Ultra, V7, and G3 V3 (`UP=0xFF01 U=0x0001`, 64-byte interrupt reports). Thanks to `@Ghan1r`.
- **Custom RGB / HEX Device Color Picker (#92):** Right-clicking the color swatch button next to Rename now opens the native Windows Color Picker (zero extra dependencies) and persists arbitrary `#RRGGBB` device colors in `config.ini` and backups (`device_colors=`). Left-clicking continues to cycle the 10 curated presets and Auto. Thanks to `@MrCjxer`.

### Changed
- **CI Maintenance (#93):** Updated GitHub Actions to `actions/checkout@v7`, `actions/upload-artifact@v7`, and `actions/github-script@v9`. Thanks to `@Augus1217`.

## [2.32.8] - 2027-01-01

### Added
- **Per-Device Custom Brand Color (#92):** Added a color swatch button right next to Rename on each device card that cycles through 10 curated dark/light-tuned colors (`green`, `blue`, `orange`, `yellow`, `red`, `purple`, `teal`, `pink`, `indigo`, `silver`) and back to Auto. Picking a custom color automatically enables **Brand Colors**, persists in `config.ini` & backups (`device_colors=`), migrates with device IDs, and applies across the flyout icon, taskbar widget, and hover tooltips. Thanks to `@MrCjxer`.

## [2.32.7] - 2026-12-31

### Added
- **Separate Tray Icon per Device Toggle (#91):** Exposed the existing multi-icon tray mode in **Settings → Appearance → Advanced** across all 11 languages, raised the per-device tray icon limit from 6 to 8, and automatically unhides tray icons when enabled from widget-only mode. Thanks to `@jeremyfrankly`.

## [2.32.6] - 2026-12-31

### Fixed
- **SteelSeries Arctis 7P+ / 7X+ / 7+ Destiny 2 Battery Scale (#88):** Mapped `1038:2212` (`Arctis 7P+`), `1038:2216` (`Arctis 7X+`), and `1038:2236` (`Arctis 7+ Destiny 2`) to `SsProtocol::NovaDiscrete` (0–4 steps × 25%). Previously they fell back to `NovaPercentage` and displayed discrete bar levels (`4`, `1`) literally as `4%` and `1%`. Thanks to `@czmenz`.

## [2.32.5] - 2026-12-31

### Fixed
- **Logi Bolt Multi-Device Discovery & Missing Devices (#87):**
  - **Upfront Bolt `0xB5` paired-slot discovery:** Reads Bolt (`046D:C548`) pairing registers (`0x50 + slot` / `0x60 + slot`) upfront so paired devices stay visible as `Sleeping` instead of disappearing when a live query times out, and skips empty/`0xFF` slots.
  - **Windows `0x10` short-report error routing:** Flushes and drains the sibling short HID++ collection (`U=0x0001`, 7-byte `0x10`) when a 20-byte (`0x11`) request times out so HID++ 1.0 errors (`ERR_RESOURCE_ERROR = 0x09`, `ERR_INVALID_PARAM_VALUE = 0x08`) are handled properly instead of turning into `Absent`.
  - **Transient timeout retries & wider packet caps:** Raised HID++ read caps (`8 -> 24`, register `8 -> 16`) and timeouts (`200 ms -> 250/300 ms`, register `60 ms -> 100 ms`), with one `350 ms` retry on transient battery query timeouts (e.g. concurrent Logi Options+ or BLE wake traffic).
  - **Cached identity preservation:** Keeps the paired/cached device name and kind when HID++ feature `0x0005` times out instead of overwriting it with `"USB Receiver #N"`.
  - **Diagnostics:** Added Bolt `0xB5` slot states and per-slot probe outcomes (`live`/`sleeping`/`absent`) to `--diagnostics`. Thanks to `@christiang-arch`.

## [2.32.4] - 2026-12-31

### Fixed
- **SteelSeries Arctis Nova 5 USB Charging Duplicate & Wrong Reading (#85):** Added the Arctis Nova 5 wired USB PID (`1038:2230`, `mi_00`) with the `Nova5Layout` parser (previously fell back to `NovaPercentage` and misread `32% | Charging` as `3% | Discharging`) and deduplicated wired + 2.4 GHz receiver pairs for the same headset so plugging in the USB cable keeps a single card and preserves battery history. Thanks to `@araspinarbasi8-cmd`.
- **Instant Explorer Notification Area Tracking (#86):** Installed a lightweight `EVENT_OBJECT_LOCATIONCHANGE` WinEvent hook scoped to Explorer's `TrayNotifyWnd` thread to coalesce tray reflows immediately without faster polling, and preferred live tray edge measurements over cached coordinator offsets. Thanks to `@jeremygold02`.

## [2.32.3] - 2026-12-29

### Added
- **HyperX Cloud III Wireless Alternate Receivers (`03F0:0FCC`, `03F0:0C9D`) (#82):** Added `03F0:0FCC` (hardware-reported `UP=0xFF13 U=0x0001`, 62-byte HID) and `03F0:0C9D` alongside `03F0:05B7` for the HyperX Cloud III Wireless, added charging-state parsing for both `0x8A` payload layouts (`body[2]` and `body[4]`), and added raw hex protocol diagnostics for `0x89`/`0x8A`. Thanks to `@thredd0r`.

## [2.32.2] - 2026-12-29

### Fixed
- **Floating Widget Fullscreen/Focus Crash (#81):** Fixed a `RefCell` double-borrow abort in `TaskbarWidget::reassert_zorder` (regression from `v2.31.1`) where the temporary `Ref<BarState>` in `if let` stayed alive across the inner `borrow_mut()`, crashing BatTray as soon as a fullscreen app or foreground window change fired `WM_APP_BAR_ZORDER` while floating. Also re-asserts `HWND_TOPMOST` when **Show floating widget over fullscreen apps** is enabled and guards against destroyed windows. Thanks to `@RadChild`.

## [2.32.1] - 2026-12-29

### Fixed
- **Korean Localization & Context Menu Window Title (#79):** Clarified Korean charging ETA (`완충까지`), critical battery (`배터리 매우 부족`), battery trend wear (`경미한 열화` / `심한 열화`), and taskbar pill background (`작업 표시줄 둥근 배경`) labels, and localized the native context menu window/accessibility title (`context_menu_title`) across all 11 languages. Thanks to `@scarlel96-design`.

## [2.32.0] - 2026-12-29

Thanks to `@thebefast6239` (#78).

### Added
- **RustyFiles Add-on Mode (`src/addon_look.rs`):** BatTray now follows RustyFiles when installed from the RustyFiles Add-on store. Detection uses the real RustyFiles install layout - `<add-ons folder>\battray\<version|current>\battray.exe` with `<add-ons folder>\battray\installed.json` (`rustyfiles-addons` or portable `addons` root), or `RUSTYFILES_LOOK` pointing at `<add-ons folder>\look.json` in that layout. An explicit `RUSTYFILES_LOOK` naming any parseable v1 `look.json` is a separate opt-in fallback for testing outside the layout (it never enables autostart re-pointing). A parseable receipt naming another exe or an invalid version is rejected; a missing/corrupt receipt is tolerated only while `look.json` exists. RustyFiles has no `lock.json`; `installed.json` and `look.json` are the markers. Add-on mode follows `look.json` v1 live (~500 ms timer, 400 ms minimum poll interval): theme (`light` / `dark` / `black`), 15 semantic colors with alpha, accent, font, `text_percent` (75-125%, scales the flyout, context menu, and rename dialog; the taskbar widget keeps its size and only its font face follows the look), language (English fallback), material (`solid`, `mica`, `mica_alt`, `acrylic`, `glass`), and HyperGlass values (`frost`, `tint`, `refraction`, `saturation`, `surface`). A missing, corrupt, or future-version file keeps the last valid look; an absent `theme` follows Windows light/dark changes and transient read failures retry. `--theme` and `--lang` are accepted as startup fallbacks and unknown arguments are ignored. Standalone, installer, Scoop, and portable copies outside the layout need the explicit env opt-in and otherwise keep the original interface.
- **Real HyperGlass via optional `rustyfiles-glass` feature (`src/popup/presenter.rs`):** Added a feature-gated DirectComposition window host (pinned `rf-glass` from RustyFiles rev `8bc78bd15ad0e361ee26287e703d2df8078db5aa` plus `windows` 0.62 only with `--features rustyfiles-glass`; default builds compile `presenter_stub.rs` and stay on `windows-sys` only) and dual-pass black/white ground rendering (`combine_ground_passes`) that recovers exact per-pixel alpha over DWM Mica/Acrylic and HyperGlass; text keeps ClearType smoothing (look fonts not installed fall back to `Segoe UI`), while `Solid`/Black stay a single opaque pass and translucent passes combine premultiplied alpha from both grounds. `Mica`/`Mica Alt`/`Acrylic` require Windows 11 22H2 (build 22621+) and otherwise use `Solid`; `Glass` shows a Mica base while starting, switches to transparent + `rf_glass::shown` when running, and falls back to `Acrylic`/`Solid` on failure; the `black` theme is always opaque `Solid`. If DirectComposition initialization fails, the flyout uses a layered window with the opaque `Solid` RustyFiles palette painted into the window's own DC. Device loss drops the old presenter before rebuilding with rate-limited retries and never switches a non-layered window to the layered fallback. Glass values from the look are passed to `rf_glass::set_look`.
- **Taskbar widget, hover tooltip and opt-out (`src/popup/palette.rs`, `taskbar_bar.rs`, `taskbar_bar/render.rs`, `settings_view.rs`):** The taskbar widget pill, battery meter and hover tooltip now use the `look.json` palette (window/content washes, border, text, accent and meter colors) instead of legacy BatTray colors, and the tooltip uses the RustyFiles card palette (no more charcoal card). The Appearance info card has a one-click “Following RustyFiles look” switch that disables look inheritance (`follow_rustyfiles_look=0`) and restarts BatTray into the classic interface; the same switch in classic Appearance opts back in.
- **RustyFiles-native flyout, Settings, context menu and Rename dialog (`src/popup/palette.rs`, `device_view.rs`, `settings_view.rs`, `context_menu.rs`, `rename_dialog.rs`):** Add-on mode restyles BatTray's windows with RustyFiles tokens - translucent window/content washes, rounded 8 px cards, 6 px controls, segmented tabs, 40x20 switches, accent-tinted selected chips, an accent battery meter with a warm-accent guard (healthy = accent, or green when the accent is warm; caution amber; low = look `danger`), pinned selection pill, rounded detail card/chart, opaque card context menu with accent checkboxes, and the card-style rename dialog. Look-controlled settings (theme, accent, font, glass toggle, language, auto update/install, Check for Updates) are hidden and replaced by info rows ("Following RustyFiles look", "Following RustyFiles language", "Updates are delivered by RustyFiles") and a **Material** row showing the effective material. Context-menu geometry and painting share one stored effective DPI; Settings uses the single shared `settings_view.rs` with add-on palette/tokens and conditional info rows.
- **`--uninstall` CLI and manifest fields:** New headless, idempotent `--uninstall` command (handled before the single-instance mutex) removes `HKCU\Software\TaskbarWidgets\v1\Widgets\mertbak.battray` and removes the `HKCU\...\Run\BatTray` value and its `StartupApproved\Run` entry only when the Run value points at this BatTray copy (or, for an installed add-on, into its own add-on folder). An entry belonging to another BatTray copy is kept and reported. It keeps `%APPDATA%\BatTray` settings/history, leaves shared `TaskbarWidgets\v1\Monitors\*` measurements untouched, and exits non-zero if a matching registration cannot be removed. `packaging/rustyfiles-addon.json` now carries `"uninstall": "--uninstall"`, `summary`, `description`, and `usage`.
- **11-language add-on strings (`src/i18n.rs`):** Added the add-on info-card, caption, and material strings to all 11 language tables.

### Changed
- **Add-on compliance:** In add-on mode BatTray no longer enables Start with Windows on first run; an already enabled Run entry is re-pointed to the installed `current\battray.exe` junction only when it belongs to this add-on's folder (portable add-ons without `current` use their versioned exe, documented for users), and an entry pointing at a standalone BatTray copy is never rewritten. Tray-icon promotion (`NotifyIconSettings` `IsPromoted`) is skipped, and in-app update checks, downloads, self-install, startup `cleanup_old_binary`, and add-on folder maintenance (`installed.json`, `current` junction, pruning) are disabled. `--check-update` in add-on mode prints that updates are managed by RustyFiles and makes no network call. Updates are delivered by RustyFiles (Settings > Add-ons).
- **Legacy mode preserved:** Standalone, installer, Scoop, and portable copies keep the original BatTray flyout, Settings, palette, and update flow; existing tests pass and the legacy expanded row-2 geometry is restored to the exact baseline (`s(50)`) with no extra legacy fonts. Tray icon and notifications are unchanged in both modes; in add-on mode the taskbar widget and hover tooltip follow `look.json` (legacy visuals outside add-on mode).
- **Build and feature gating:** Default standalone builds depend only on `windows-sys` and keep MSRV 1.88 (local release 1,354,240 bytes). The DirectComposition host and `rf-glass`/`windows` 0.62 are optional behind the `rustyfiles-glass` Cargo feature (Rust 1.100, local release 1,684,480 bytes); default builds compile `presenter_stub.rs` and use the Solid add-on material while still following look colors/fonts/language/taskbar theming. Settings uses the single shared `settings_view.rs` in both modes (add-on palette/tokens and conditional info rows). Contributor checks include the feature build/tests plus `cargo check --all-targets --locked` and `cargo audit`.
- **Verification:** 413 automated tests pass; `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --locked`, `cargo build --release --locked` (1,354,240 bytes default; 1,684,480 bytes with `--features rustyfiles-glass`), and `cargo audit` (0 vulnerabilities) are clean. Real Windows 11 (build 26300) final-source checks: add-on dark/light/black `Solid`, dark `Mica`, dark `Acrylic` (blurred backdrop), `HyperGlass` dark/light over a colourful window, live look reload (dark→light, en→ru, text 125%), Russian 87% and 125% settings, context menu at 125%, rename dialog, and legacy UI; installed-layout launch from a temporary `addons\battray\<version>` folder without `RUSTYFILES_LOOK`; `--uninstall` ownership cases (keep another copy's entry, remove own/add-on folder entry) and `--check-update` managed message; the DirectComposition-unavailable layered fallback was forced with a temporary test switch (reverted) and painted the opaque `Solid` flyout correctly. Not verified: clean-profile first run, Windows 10/11 21H2, runtime HyperGlass failure fallback, live device-loss recovery, 93/112% visuals, the full RustyFiles store Install/Open/Update/Remove cycle for the new build, and multi-monitor dock widget behaviour.

### Fixed
- **Review fixes:** layered fallback painted to the screen DC instead of the window DC; presenter recreation kept the old composition target alive and could blank the flyout on device loss; context-menu text ignored `text_percent`; shared Run entries could be hijacked/removed across standalone and add-on copies; ClearType broke exact dual-pass alpha; poll committed stamps before reads and ignored Windows theme changes when `look.json` omitted `theme`; `installed.json` receipt/version validation differed from RustyFiles; hex colors accepted `+`; slide completion could leave partial opacity in DirectComposition mode; mouse-wheel scroll used raw DPI; settings cards rounded as a whole and overhung at fractional scales; legacy expanded row-2 geometry drifted by 1 px at 150%/175% DPI.
- **Add-on Store self-update and folder writes removed:** While running as a RustyFiles add-on, BatTray no longer rewrites `installed.json`, moves the `current` junction, or prunes old version folders from inside the app; RustyFiles owns that folder lifecycle. `--uninstall` undoes the registrations BatTray creates outside its own folder.

## [2.31.3] - 2026-12-29

### Added
- **Razer BlackShark V3 Wireless Headset (`1532:057A`) (#77):** Added receiver-only battery, charging, and connection telemetry on `FF14:0001` (bounded initialization followed by event listening, released when removed or when the Razer provider is disabled, and using cancellable `sleep_for_poll`). Verified on hardware without Synapse. Thanks to `@iGeTT`.

### Fixed
- **Logitech G733 Variant `046D:0AFE` (#75, #76):** Added `0x0AFE` to the legacy HID++ direct-voltage headset query table (`0x08` / `0x0A`) and extracted unit-tested helpers for PID mapping and voltage reply decoding. Verified on hardware (`0x0EF0` = 3824 mV, ~52%, Discharging). Thanks to `@roninwuajkja`.

## [2.31.2] - 2026-12-28

### Added
- **AJAZZ 2.4G 8K (`3151:402D`) & EPOMAKER RT80 (`3151:5009`) Support (#74):** Routed `3151:402D` (`AJAZZ 2.4G 8K`, `UP=0xFFFF`, `usage=2`, 65-byte feature report) to the AJAZZ 8K receiver reader (with a Royuan `0xF7` fallback), and added `3151:5009` (`RT80`) to the Royuan keyboard profile. Both readers now log the first 10 bytes of unrecognized replies in Diagnostics. Thanks to `@exopken`.

### Fixed
- **rustyfiles Add-on Self-Update Cleanup & `current` Junction (#73):** `apply_store_update` and startup `cleanup_update_artifacts` now update the `current` NTFS directory junction to point to the active installed version and prune old semver version folders (only after verifying `installed.json` matches the running executable, skipping reparse points, and preserving any folder containing non-BatTray files). Thanks to `@KeremKuyucu`.

## [2.31.1] - 2026-12-28

### Fixed
- **Context Menu Soundness & Exit Hygiene:** Boxed `MenuState` instead of storing a stack pointer in `GWLP_USERDATA`, narrowed `&mut MenuState` borrows so Win32 callbacks never alias `BeginPaint`/`DefWindowProcW`, preserved `WM_QUIT` across modal loops, and added `WM_CLOSE`/`WM_DESTROY`/`WM_MOUSELEAVE` handling.
- **AirPods BLE Alignment & Matching:** Aligned `HSTRING_HEADER` buffer to 8 bytes (`[u64; 3]`), removed the cross-model fallback that could hijack a Beats headset card with a nearby AirPods broadcast, and retained cached readings for up to 10 minutes when in-ear AirPods stop advertising.
- **Barracuda X 2022, `RapooStream`, `wake_events` & `unknown_probe`:** Stopped busy-spinning at 100% CPU on fast HID read errors in Barracuda X 2022, prevented `RapooStream` cached reads from polluting battery history, added a 60 s open-failure retry backoff for streaming readers (removing the dead `0x24AE` `status_event` branch), and aligned `unknown_probe` BLK states (`3` Charging, `0x1A` Sleeping).
- **Taskbar Widget & Floating Edge Cases:** Fixed swapped-button dragging (`SM_SWAPBUTTON`), scaled `Stacked`/`Bar` caption columns by `effective_scale` (`sf`), fixed pre-threshold `draggable=false` double-click/capture leak, added lightweight `recheck_floating()` on focus changes (skipping redundant `AnchorSnapshot::capture()` and pulse flips), skipped 0×0 windows in `fullscreen_window`, supported initial drop-band hits for auto-hidden docks, and guarded null `HFONT` in `render_text_mask`.
- **Settings DPI Height Drift & Core Lifecycle Races:** Computed `settings_content_height` per exact scaled row (tested at 96 / 120 / 144 DPI with zero scroll void or rounding skew), prevented post-`CMD_EXIT` replay of queued messages, fixed `reset_device_history` racing with in-flight polls via a generation counter, upgraded silent startup update checks when manually triggered, refreshed UI after BT idle auto-disconnect, scoped root TOML reads in `rustyfiles_sync`, and deduplicated `device_order` after legacy ID migration.

## [2.31.0] - 2026-12-28

### Added
- **Adjustable Taskbar Device Spacing (#72):** Added **Settings → Appearance → Spacing** (`Tight` / `Normal` / `Wide`, persisted as `taskbar_spacing` in `config.ini`) in all 11 languages to control both horizontal/vertical gaps between chips and chip padding across all taskbar styles. Thanks to `@MrCjxer`.
- **New `Stacked` and `Bar` Taskbar Layouts (#72):** Added two new styles in a compact 2×3 **Style** grid (`Full`, `Compact`, `Text`, `Ring`, `Stacked`, `Bar`):
  - **Stacked (`stacked`):** Compact device icon with the bare percentage number centered underneath.
  - **Bar (`bar`):** Device icon paired with a crisp battery-cell gauge (vertical on horizontal taskbars, horizontal on vertical taskbars) with smooth fill transitions. Thanks to `@MrCjxer`.

## [2.30.5] - 2026-12-28

### Added
- **Rapoo VT7 (`24AE:1413`) & Passive Report Cache (#70):** Added the Rapoo VT7 2.4 GHz receiver (`24AE:1413`, `0xFF00:0x0002`, 19-byte report `0x07`) and cached passive battery reports in a `RapooStream` background listener (up to 15 minutes) so ~10 s idle broadcasts are no longer missed by short active read windows. Thanks to `@AKIRACW`.
- **MCHOSE G98 V2 (`41E4:2004`) Keyboard Support (#71):** Added dedicated `0x13` 20-byte keyboard protocol handling (`0x05` wake + `0x4A` retry query) so the receiver is routed as **MCHOSE G98 V2** (Keyboard) instead of falling through to the generic CompX mouse path and showing `Sleeping —`. Also tightened `parse_aula_f75_packet` to reject `percent > 100` and check the charging bit (`resp[6] & 0x10 != 0`). Thanks to `@AKIRACW`.

## [2.30.4] - 2026-12-28

### Fixed
- **UI Automation Null-Pointer Crash (`0xc0000005`) (#69):** Replaced eager `bool::then_some(Com(p))` with lazy `.then(|| Com(p))` in `uia::com()` (`src/taskbar_bar/widgets_protocol.rs`) so failed or null UI Automation calls no longer construct and immediately drop a null `Com` wrapper (which dereferenced its vtable to call `Release`). Also fixed the sibling eager `then_some(Key(key))` in `Key::open()` and added defensive null checks in `Drop` guards plus regression tests. Thanks to `@Fuzen777`.

## [2.30.3] - 2026-12-28

### Added
- **Show Floating Widget Over Fullscreen Apps (#68):** Added opt-in **Settings → Appearance → Show floating widget over fullscreen apps** (`taskbar_show_over_fullscreen`, off by default) in all 11 languages; affects only the floating widget while docked widgets remain under taskbar control. Thanks to `@jeremygold02`.

### Fixed
- **Native Taskbar Re-Docking & Multi-Monitor Fullscreen Visibility (#68):** Cleared `WS_EX_TOPMOST` via `SetWindowPos(HWND_NOTOPMOST)` before re-attaching to Explorer, verified actual parent attachment via `GetAncestor`, remembered initial taskbar drop bands when Start closes mid-drag, and checked per-monitor fullscreen coverage so a fullscreen app hides a floating widget on its display even when another display has focus. Thanks to `@jeremygold02`.

## [2.30.2] - 2026-12-28

### Added
- **Cooler Master MM731 / MM712 Support & Brand Color (#67):** Added 2.4 GHz receiver (`2516:01B7`, `mi_03`, `0xFF0A:0x0001`, 33-byte reports) and wired USB (`2516:0167` / `0169`, 65-byte reports) battery and charging support (`46 81 00` → `47 81`), plus Cooler Master purple brand colors on dark and light taskbars. Thanks to `@MrCjxer`.

## [2.30.1] - 2026-12-28

### Added
- **Optional Draggable Floating Battery Widget (#66):** Added opt-in **Settings → Appearance → Allow dragging** (`taskbar_draggable`, off by default). Pull the widget off the taskbar to float it above normal windows across mixed-DPI displays, press **Esc** to cancel a move, or drop it onto a taskbar (or select **Left** / **Right**) to re-dock. Persists position in `config.ini` (`taskbar_floating`), clamps to work area on display changes, opens the battery popup anchored to the floating widget, hides automatically during fullscreen games, and includes translations in all 11 languages. Thanks to `@jeremygold02`.

### Changed
- **Website & README Badges:** Redesigned the landing page (`docs/index.html`) with the Hallmark Vantage layout, interactive `SplashCursor`, `LogoLoop`, `Magnet`, `GlareHover`, and `ClickSpark` animations, and replaced external README shields with self-hosted SVGs (`docs/badges/`).

## [2.30.0] - 2026-12-27

### Added
- **AirPods & Beats BLE Battery Telemetry:** Added native passive WinRT BLE Continuity Proximity Pairing (`0x004C` type `0x07`) reader (`src/providers/airpods.rs`) loaded dynamically via `combase.dll` (zero extra crates). Reads Left, Right, and Case percentages (10% steps) plus charging flags when connected, handles flipped L/R nibbles, and supports AirPods 1–4 / Pro / Max, Powerbeats, and Beats headphones/earbuds.
- **Smart Wake-from-Sleep Dual Refresh:** `WM_POWERBROADCAST` now handles both `PBT_APMRESUMEAUTOMATIC` and `PBT_APMRESUMESUSPEND`, re-asserts taskbar Z-order after 1.5 s, and runs two staggered refreshes (2.5 s + 7 s) so slow-reconnecting 2.4 GHz dongles and Bluetooth headsets recover cleanly.
- **Custom Device Recipe Gallery:** Added [`CUSTOM_DEVICES.md`](CUSTOM_DEVICES.md) with the complete `custom-devices.ini` key reference and ready-to-paste recipes, linked from `README.md`, and added an interactive **Recipes** section with one-click Copy buttons to the website.

### Changed
- **Website Live Workbench:** Updated `docs/index.html` to showcase 8×/4× supersampled rendering, **Match primary size**, **AirPods Pro** L/R/Case readings, and an interactive **Refresh** button matching the new popup progress ring.

## [2.29.0] - 2026-12-27

### Added
- **Match Primary Widget Size Across Monitors (#64):** Added an opt-in **Settings → Appearance → Monitor → All → Match primary size** toggle (`match_primary_size`, off by default) that scales secondary monitor widgets using `GetDpiForMonitor(MDT_RAW_DPI)` clamped to Small–Large so widgets keep a consistent physical size across mixed-DPI displays, plus per-monitor DPI in fallback anchors and translations in all 11 languages. Thanks to `@jeremygold02`.

### Fixed
- **Supersampled Taskbar Icon & Text Rendering (#63):** Rendered taskbar device icons on an 8×8 grid and text on a 4×4 grid via `render_gdi_mask<N>` / `downsample_mask<N>` with single-pass half-up rounding, bold weight for small percentage labels, 4× tooltip measurement, and vertical alignment polish. Thanks to `@jeremygold02`.
- **Popup Refresh Arrow & Pending Progress Ring (#65):** Redrew the Refresh icon with a tangent-aligned arrowhead, displayed an accent-colored progress ring (animated when animations are enabled, static when disabled) until the exact manual poll completes via `POPUP_REFRESH_DONE` in `WM_APP_POLL_DONE`, and debounced repeat clicks while busy. Thanks to `@jeremygold02`.

## [2.28.0] - 2026-12-27

### Added
- **ZhuAudio ZG4 Support (#61):** Added built-in 2.4 GHz headset battery and charging support for **ZhuAudio ZG4** (`3654:5055`, `mi_04&col03`, `0xFF05:0x0001`, 64-byte output/input reports). Queries field `0x07`, skips the `0xFC` ACK frame, and decodes the 7-bit battery percentage plus bit-7 charging flag verified against Z HUB. Thanks to `@Yeshuuuye0415`.
- **Custom Profile Frame Filtering (#61):** Added optional `match_offset`, `match_mask` (default `0xFF`), and `match_value` keys to `custom-devices.ini` (`src/providers/custom_profiles.rs`) so user profiles can skip ACK or unrelated frames before decoding battery values. Thanks to `@Yeshuuuye0415`.

## [2.27.5] - 2026-12-27

### Fixed
- **Razer Barracuda X (2022) `1532:0552` Passive-First Telemetry:** Live hardware traces confirmed the `1532:0552` Macronix dongle reliably emits unsolicited `PI` family-08 notifications (`2A 02` charging cable, `21 02` battery %, `20 02` link) even when active `01 80` queries time out or return `01 FE`. Removed the 30 s / 300 s passive TTL expiry, preserved live `Charging`/connected state when `2A 02` arrives before `21 02` or when active polls time out, retained battery percentage across disconnects, stopped flushing the queue on Macronix `0x0552`, extended `ReadFile` chunk waits from 250 ms to 1000 ms, added handshake and `01 FE` `E1 01` retries, and accepted unsolicited `op == 0x02` frames during active reads (`src/providers/wake_events.rs`, `src/providers/razer.rs`).

## [2.27.4] - 2026-12-27

### Fixed
- **Razer Barracuda X (2022) `1532:0552` Passive Listener & Active Poll Fix:** Added a background `BarracudaStream` listener (`src/providers/wake_events.rs`) that tracks live link (`0x20`), battery (`0x21`), and charging cable (`0x2A`) notifications without colliding with active polls, removed the blocking `E3` gate introduced in `v2.27.3`, added early bailout on `01 FE` bridge errors, and integrated passive cache fallback on active poll timeouts (`src/providers/razer.rs`).

## [2.27.3] - 2026-12-27

### Fixed
- **Razer Barracuda X (2022) `1532:0552` Route State Machine & Recovery:** Replaced blind `E1 01` polling with the validated `E3` (link) → `E6` (headset transport `0x08`) → `E0` (route) → `E1 01` → query → `2× E1 00` (+ `E0` verify) flow, skipped `0x01` ACK frames when parsing `0x0E` data replies (`E3`/`E6`/`E0`), added automatic `E1 00` recovery if the dongle was left in remote mode, and added `>= 4180 mV` charging fallback (`src/providers/razer.rs`).

## [2.27.2] - 2026-12-27

### Fixed
- **Razer Barracuda X (2022) `1532:0552` Protocol Cleanup:** Removed the experimental CRC-framed `E1_crc` write on Macronix (`0x0552`) dongles (keeping CRC-16/XMODEM strictly on YS-Tech `0x0550`), increased the `[01 40]` handshake read window to `500 ms`, attempted direct `08 21` / `06 31` reads after `50 ms` even when `E1 01` does not emit a separate ACK (unless `E3` explicitly reports unlinked), and added `batt_rx`/`volt_rx` diagnostics logging (`src/providers/razer.rs`).

## [2.27.1] - 2026-12-27

### Fixed
- **Razer Barracuda X (2022) `1532:0552` Reliability & Diagnostics:** Added a 20 ms post-handshake settle delay, local `E3` link probe with `E1 01` retry, CRC-16/XMODEM framing fallback on report ID `0x01`, `06 31` (`GET_BATTERY` voltage mV) fallback when `08 21` percentage is unavailable, and sanitized `Barracuda` protocol summaries in `--diagnostics` (`src/providers/razer.rs`).

## [2.27.0] - 2026-12-27

### Added
- **Razer Barracuda X (2022) Support:** Added 2.4 GHz wireless headset battery and charging telemetry for both bridge chip revisions (`1532:0550` YS-Tech with CRC-16/XMODEM & `GetInputReport` ack, and `1532:0552` Macronix with `[01 40]` app-mode handshake) via Airoha RACE over HID in `src/providers/razer.rs`.

### Fixed
- **Taskbar Charging Icon & Text Color:** Fixed the color clash in `src/taskbar_bar/render.rs` where charging icons and labels rendered in orange against the sky-blue ring; `resolve_chip_palette` now uses sky blue matching the ring arc and popup on both dark and light taskbars.

## [2.26.0] - 2026-12-27

### Added
- **Logitech G735 LIGHTSPEED Support (#59):** Added native battery support for the Logitech G735 wireless headset (`046D:0AD8`, `FF03:0001`) via a standalone read-only provider (`src/providers/g735.rs`). Thanks to `@iGeTT`.

### Changed
- **Retain Last Known Battery for Disconnected Devices (#60):** `apply_sleep_cache` now retains the last known battery percentage from in-memory cache or persistent history for disconnected devices without polluting `last_known` or recording new history samples, and taskbar tooltips display `~XX% · Disconnected`. Thanks to `@iGeTT`.

## [2.25.5] - 2026-12-26

### Added
- **GameSir G7 Pro (`3537:100A`) Support (#57):** Added GameSir G7 Pro (`3537:100A`) on `FFF0:0040` (`mi_01&col04`) with `0F 0B` primary query, `0F F2` heartbeat fallback, XInput suppression, and zero-overhead `--diagnostics` protocol summaries.

### Fixed
- **SONiX `0C45:FDFD` Poll Cleanup (#57):** Removed the unused `mi_04` `0xAA 0x10` probe after hardware diagnostics confirmed stock AJAZZ AK820 Pro `0C45:FDFD` 2.4 GHz firmware returns zero (`00 20 01 00 00`) on `mi_03` and NAK (`0F 01`) on `mi_04` (documented Bluetooth mode for native battery telemetry).

## [2.25.4] - 2026-12-26

### Fixed
- **AJAZZ AK820 Pro / SONiX `0C45:FDFD` False 100% Fix (#57):** Removed the `0x02` fallback added in `v2.25.2` (which read a constant `0x40` device-info byte as `100%` even when battery was low), added a read-only `0xAA 0x10` (`GET_DEVICE_INFO`) battery query on the 65-byte `mi_04` (`0xFF60:0x0061`) interface, and added sanitized `SONiX 20 01` / `SONiX AA 10` protocol byte summaries to `--diagnostics`.

## [2.25.3] - 2026-12-26

### Fixed
- **SteelSeries Arctis Nova 4 / 4P / 4X Support (#58):** Added explicit support for Arctis Nova 4 (`1038:12F2`), Nova 4P (`1038:12F4`), and Nova 4X (`1038:12F6`) on `mi_03` (`0xFFC0:0x0001`) with adaptive `0xB0` decoding (fixing the `3%` misread caused by falling back to raw percentage parsing), plus zero-overhead `Nova B0` byte summaries in `--diagnostics`.

## [2.25.2] - 2026-12-26

### Fixed
- **AJAZZ AK820 Pro / SONiX `0C45:FDFD` 2.4 GHz Fallback (#57):** Added an automatic `0x02` status/bar fallback (`25% / 50% / 75% / 100%` with additive checksum verification) on SONiX `0C45:FDFD` / `0C45:FEFE` (`mi_03`, `0xFF60:0x0061`) receivers when the primary `0x20 0x01` query returns `0`, and eliminated the 500 ms wait on zero-filled `0x20 0x01` echoes.

## [2.25.1] - 2026-12-26

### Changed
- **Minimalized Settings with Progressive Disclosure:** Compacted **Settings → Appearance** (`978px → 358px`) and **Settings → System** (`646px → 340px`) by keeping core controls visible with zero scroll and moving fine-grained options under collapsible **Advanced** (`Gelişmiş ▾`) sections across all 11 languages. No features were removed.
- **Contextual Settings Controls:** **Thin Ring** now appears only when the `Ring` taskbar style is active, and **Auto-Install Updates** appears only when automatic update checks are enabled. Removed redundant section headers in Appearance.
- **Crisper Active Toggle Contrast:** Added a subtle `1px` border on active toggle switch tracks so they stay legible against OLED and Matte Carbon backgrounds even with dark Windows accent colors.

## [2.25.0] - 2026-12-26

### Changed
- **Complete Swiss / Hardware Instrument Redesign:** Unified the visual language across every native Win32 surface, logo, website, and documentation around Matte Carbon (`#0F0F11`), Warm Alabaster Paper (`#F4F3EF`), True OLED (`#050506`), and International Signal Orange (`#E8501A` / `#D4400E`).
- **Anti-Aliased Native Popup Renderer & Vector Icons:** Added `src/popup/canvas.rs` (`PopupSurface` / `PopupCanvas` 32-bit DIB SDF renderer) and `src/popup/icons.rs` (`ChromeIcon` / `draw_device_icon`), eliminating aliased GDI chrome and mismatched Unicode icons across the UI.
- **Devices Flyout & Settings:** Replaced nested rounded card boxes with full-bleed edge-to-edge `1px` hairline rows, bare vector device icons, a signature **20-segment discrete hardware battery meter**, inverted monochrome active keycaps, and flat underline-tab Settings (`2px` signal accent indicator).
- **Custom Swiss Right-Click Context Menu:** Replaced legacy cascading Win32 submenus with a custom modal Swiss menu (`src/popup/context_menu.rs`) featuring inline monochrome device visibility checkboxes (`■`/`□`), vector chrome icons, and full keyboard navigation.
- **Themed Borderless Rename Device Dialog:** Replaced the legacy grey Win32 dialog with a DWM-attributed Swiss dialog matching Dark / Light / OLED themes, featuring a `1px` focus-accented input frame, inverted monochrome OK keycap, and Enter/Escape support.
- **Taskbar Widget & Hover Tooltip:** Switched `paint_battery_bar` to an 8-segment hardware meter, tightened architectural chip radii (`4px` outside `rustyfiles` floating islands), removed the Unicode lightning prefix in favor of clean Signal Orange charging indicators, and upgraded the hover tooltip to a Matte Carbon / Warm Alabaster card with a **12-segment discrete battery meter**.
- **Logo, Website & Documentation:** Regenerated the multi-resolution Matte Carbon + Warm Bone + Signal Orange logo (`docs/icon.png`, `assets/battray.ico`), refreshed `docs/preview.png` from real rendered native pixels, upgraded `docs/index.html` with architectural radii, section index eyebrows, a release LED dot, and a live **12-segment hardware meter** demo workbench, and aligned `README.md` and `DESIGN.md`.

## [2.24.1] - 2026-12-26

### Added
- **Keychron G6 HE / TurboLink 8K Support (#56):** Added support for the Keychron TurboLink 8K 2.4 GHz receiver (`3434:D05A`, `0xFFC1:0x0001` on `mi_01`) and wired Keychron G6 HE 8K (`3434:D09D`), plus bit-7 charging/full and sleeping (`0x00`) decoding on the `0xB4 0x06` 8K status report.

## [2.24.0] - 2026-12-26

### Added
- **Design Specification (`DESIGN.md`):** Documented BatTray's intentional visual identity, Light/Dark color tokens, `Segoe UI` + `tabular-nums` typography, and `anti-slop` design ruleset covering both the web page and the native Win32 UI.
- **Full Light & Dark Mode on Website (`docs/index.html`):** Added `prefers-color-scheme` support with a persisted Light/Dark toggle button, asymmetric split hero, horizontal build-spec strip, numbered capability list, neutral interactive widget workbench, and refined device compatibility directory.

### Changed
- **Compact Inactive Device Cards:** Sleeping, disconnected, and paused devices now render as compact `56px` single-row cards instead of `92px`, keeping active devices visible without scrolling. Expanding an inactive card opens its chart and controls cleanly with zero gap.
- **Quieter Native Card Chrome:** Secondary quick-action icons (`✕`, `↑`, `↓`, `✎`, and default threshold pill) now reveal smoothly on card hover or expansion while keeping click targets registered. Pinned cards display a crisp `3px` vertical left accent stripe.
- **Sectioned Settings & Expanded Telemetry Strip:** Added hairline-separated localized section headers across **Appearance**, **Notifications**, and **System** (reusing existing strings across all 11 languages) and grouped expanded card stats inside a subtle recessed strip.

## [2.23.0] - 2026-12-26

### Added
- **One-click Bluetooth Disconnect:** Expanded cards for active Bluetooth Classic devices now include a **Disconnect** button (matches by `container_id`, MAC suffix, or raw hardware name on a background thread, then refreshes automatically; guarded against rapid duplicate clicks).
- **Breathing Ring Charging Animation:** `Ring` / `Thin Ring` taskbar chips display a smooth 2.8 s halo/pulse while charging (12.5 Hz; automatically stops when hidden, animations are disabled, or no visible chip is charging).
- **Taskbar Bar Opacity:** Added `50% / 75% / 100%` opacity control in **Settings → Appearance** (`taskbar_opacity_pct`). Low/critical red alerts remain unattenuated for visibility.
- **Custom Battery Color Thresholds:** Added `40/15`, `50/20`, and `60/30` presets in **Settings → Appearance** (plus `color_yellow_pct` / `color_red_pct` in `config.ini`), synchronized across tray icons (bar & digit), popup bars, and taskbar chips/rings.
- **Battery History CSV Export & Per-Device Reset:** Added **Battery History (CSV)** export in **Settings → System** (RFC 4180 + spreadsheet formula-injection neutralization) and a per-device **Reset history** button on expanded device cards.
- **Live Device Compatibility Search:** Added an interactive **"Is My Device Supported?"** search box with category filters on the project website (`docs/index.html`) and refreshed `preview.png` / `motion-preview.gif`.

### Fixed & Hardened
- **Taskbar Widgets Protocol:** Eliminated `wake_event` use-after-close on shutdown, fixed external registry-key deletion recovery (`ERROR_KEY_DELETED`), and added deterministic `uia::shutdown()` COM cleanup.
- **HID I/O & Providers:** Returned `IoOutcome::Error` when overlapped IRPs are handed to the reaper thread (preventing `MAX_HID_REQUESTS` exhaustion in `wake_events`), and converted raw `std::thread::sleep` calls in HID providers to cancellable `sleep_for_poll`.
- **History & Disconnect Key Matching:** Fixed `reset_device` and `export_csv` to match `"device:{id}"`-prefixed history entries, and updated Bluetooth Disconnect to match via `DeviceBattery::container_id` and raw unaliased names.
- **Security & CI:** Resolved `%SystemRoot%\System32` full paths for low-battery scripts, hardened PowerShell metacharacter sanitization, tightened CI top-level/winget permissions, pinned `winget-releaser` to a commit SHA, and unified CI version verification through `bump-version.ps1 -Check` (including `Cargo.lock`).
- **UI & Reliability:** Fixed `rename_dialog` re-entrant `&mut DialogState` aliasing, multi-monitor `rustyfiles` dock off-edge detection, `FramePacer` spawn fallback, stale popup hit clearing on tab/view switch, truncated Style/Position pills across all 11 languages, 80%/90% charge-target notification body text, `TR/DE/ES/RU/JA` `connection_label` localizations, duplicate context-menu status while installing updates, `config::write_atomic` sharing-violation retries, `has_charging_ring` scoping to `layout_count`, and history sample cap / charge-event flap cooldown.

## [2.22.2] - 2026-12-26

### Added
- **Smooth `rustyfiles` dock auto-hide slide tracking (#55):** Event-driven `SetWinEventHook` tracking in `src/taskbar_bar/follow.rs` (scoped to the dock process) moves, shows, and hides the widget in lockstep with the sliding `rustyfiles` island instead of waiting on the 500 ms timer. Thanks to `@tarikyzco` for the PR and side-by-side measurements!

### Fixed
- Clear the dock `WinEvent` hook when the widget is disabled or hidden and dismiss any visible hover tooltip while the dock slides.
- Made `charge_target_80_notifies_when_charging_reaches_target_and_rearms_below_75` locale-safe using `format_percent(80)` (fixes failure on Turkish Windows where it formats as `%80`).

## [2.22.1] - 2026-12-25

### Fixed
- **Taskbar Widgets Protocol secondary-monitor alignment (#53):** When BatTray is not the leader on a secondary taskbar without `TrayNotifyWnd`, it now resolves the leftmost `SystemTrayIcon` via UI Automation (caching the element and refreshing every 5 s, per SPEC 7.1 / 5.4) instead of falling back to the taskbar's right edge minus 8 px.

## [2.22.0] - 2026-12-25

### Added
- **Taskbar Widgets Protocol v1 (`mertbak.battray`):** Cooperates with other compatible Windows 11 taskbar widgets (such as Barograph) via `HKCU\Software\TaskbarWidgets\v1` when placed on an Explorer taskbar, aligned right, with zero offset (#53). Implemented directly on `windows-sys 0.59` with zero extra crates, a dedicated background thread for registry watching and leader UI Automation measurement, and a `taskbar-widget.json` manifest. Everything else (including `rustyfiles`, left placement, vertical docks, and manual offsets) remains unchanged.

## [2.21.10] - 2026-12-25

### Fixed
- SteelSeries Arctis Nova Pro Wireless and Wireless X base stations (`1038:12E0/12E5/225D`) now use a 64-byte status request on interface 4. BatTray reads the headset battery in eighths and ignores the spare battery in the dock. The previous request could fail and leave the headset missing (#52).

## [2.21.9] - 2026-12-25

### Fixed
- SteelSeries Arctis Nova 3X Wireless (`1038:226D`) now reads battery percentage and charging state from the correct fields on the 2.4 GHz receiver. A full battery could previously appear as 3% (#50).

## [2.21.8] - 2026-12-24

### Added
- HyperX Cloud Stinger 2 Wireless (`03F0:0D93`) battery percentage over its 2.4 GHz USB receiver, using the 20-byte `FF90:0303` HID collection. Queries are limited to once a minute in the running app. Charging status remains unknown pending protocol confirmation (#49).

## [2.21.7] - 2026-12-24

### Fixed
- AULA SC900 Pro on the 2.4 GHz receiver now listens between scans. A silent scan no longer drops the last reading or repeats a connection notification. The reading expires after 15 minutes without a valid report (#47).
- One-shot probes request input report `09`, then wait up to five seconds for an unsolicited report if needed. A recent saved percentage for the same receiver can appear as `Sleeping` when no live reading arrives.

## [2.21.6] - 2026-12-23

### Added
- Waizowl OGM Pro V2 battery readings over the 8K receiver (`1915:0728`) and USB cable (`1915:07A0`). Device reports now include the response status, power flag and battery level for these interfaces. Hardware confirmation is pending (#48).

## [2.21.5] - 2026-12-23

### Added
- AULA SC900 Pro battery and charging readings from the 2.4 GHz receiver and matching USB interfaces. BatTray listens for status reports without sending configuration commands. Hardware confirmation is pending (#47).

### Fixed
- Bluetooth names containing SC900PRO or SC900 Pro now identify a mouse when Windows omits the device class (#47).
- Generic Corsair VOID ELITE and CompX FA09 receiver names now identify the headset or keyboard. Device reports include the Corsair battery state byte and ask which device and symptom to investigate (#46).

## [2.21.4] - 2026-12-23

### Fixed
- Razer BlackShark V3 X over 2.4 GHz now retries transient HID failures and unrelated replies when reading battery level or charging status. This reduces missed readings when multiple apps query the receiver (#45).

## [2.21.3] - 2026-12-22

### Fixed
- JSON export cleanup now checks the last status.json written by the running instance. It preserves unrelated files and retries after temporary file locks.
- Disabling Gamepad keeps the 8BitDo Retro 87 keyboard and Sony PULSE Explore headset available. Flydigi and MOJHON controllers are filtered before generic HID polling, and Bluetooth gamepads before GATT polling.
- Bluetooth gamepad idle tracking starts a fresh interval after re-enabling the feature.
- A five-point reset margin prevents repeated charge alerts when readings fluctuate around 80%, 90% or 100%.

### Changed
- Split the polling worker, JSON export, update UI and battery notifications into dedicated modules.

## [2.21.2] - 2026-12-22

### Added
- **Razer BlackShark V3 X** (`1532:057D` receiver and `1532:057C` USB): 64-byte HID feature report battery and charging support (#45).

## [2.21.1] - 2026-12-22

### Fixed
- **Double-click rename:** Deferred single-click card pin using `GetDoubleClickTime()` and cancelled it on `WM_LBUTTONDBLCLK` so double-clicking a card to rename no longer toggles pin state first.
- **Fullscreen game check & auto-install:** Short-circuited `is_fullscreen_game_active()` when disabled or no update is queued, guarded auto-install while the popup is open or animating, and suppressed redundant `"Update Available"` balloons when auto-install starts immediately.
- **Logitech HID++ / Bolt:** Added 7-byte (`0x10`) sibling handle support with 60 ms deadline for `0x83` long register reads, multi-chunk Bolt device name assembly (`>13` bytes), sleeping-slot caching with `saw_receiver_reply`, and broader Easy-Switch BT deduplication.
- **Provider isolation:** Filtered `hid_devices` before `wake_inventory` and all providers, cleared `LogitechCache` when `"logitech"` is disabled, skipped BT gamepads when `"controllers"` is disabled, and guarded BT idle disconnect when `"bluetooth"` is disabled.
- **Portable mode & Report Device:** Skipped `ensure_default_autostart` in portable mode, added an `AtomicU32` nonce to `dir_is_writable`, fixed Report Device title/error handling when clipboard copy or fallback save fails, and removed hardcoded `%APPDATA%\BatTray` wording.
- **DPI & UI polish:** Scaled thin ring thickness by monitor DPI in both `TaskbarStyle::Ring` paths, shortened overflowing pill labels across PT/ES/FR/RU/PL, fixed `taskbar_tone_label` right bound, and localized the Gamepad provider chip.

### Added
- `AppState::sync_poll_control(&self, refresh_now: bool)` helper to unify worker state syncing.
- GDI pill width tests across all 11 languages, `dir_is_writable` repeatability test, `hid_entry_disabled` test, Bolt multi-chunk name tests, and `CMD_*` disjointness test.

## [2.21.0] - 2026-12-22

### Added
- **Provider toggles:** Disable unused brand groups (Razer, Logitech, ASUS, SteelSeries, Corsair, HyperX, Bluetooth, Gamepad) in **Settings → System**.
- **Opt-in auto-install updates:** Automatically install verified RSA-signed updates when Settings is closed and no fullscreen game is active.
- **Thin Ring style:** Optional thinner ring thickness for the `Ring` taskbar style.
- **Double-click to rename:** Double-click any device card in the flyout to rename it quickly.
- **Languages:** Added Portuguese (`PT`) and Polish (`PL`), bringing total UI languages to 11 (2×6 picker grid).

## [2.20.0] - 2026-12-22

### Added
- **Portable mode:** Place an empty `portable.txt` next to `battray.exe` to store `config.ini` and history locally in the app folder.
- **Taskbar Icon Color:** Added `Auto`, `White`, and `Black` tone overrides for taskbar chips.
- **Smart fullscreen polling:** Stretches periodic polling interval to 300 s while a fullscreen game is active and `quiet_in_games` is enabled.

## [2.19.6] - 2026-12-22

### Fixed
- **Logitech ghost slots:** Filtered unpaired receiver slots via HID++ 1.0 `0xB5` pairing info and hid asleep 2.4 GHz duplicates when the same multi-host device is active over Bluetooth.

### Added
- **JBL Quantum 800 Wireless** (`0ECB:203E`) battery support (#42).

## [2.19.5] - 2026-12-22

### Fixed
- **Report Device UX:** Always saves `battray-diagnostics.txt`, copies the report to clipboard, shows a clear confirmation dialog before opening GitHub, and improves the prefilled issue template comment.

## [2.19.1] - 2026-12-21

### Fixed
- **Logitech G915 X sleep/wake:** Added `LogitechCache`, `HIDPP_ERR_RESOURCE_ERROR` (`0x09`) sleeping detection, `0x1004` bitmask fallback, 200 ms HID++ timeout, and wake event listener.

## [2.19.0] - 2026-12-21

### Added
- **Languages:** Added French (`FR`) and Korean (`KO`) support (9 languages total) with GDI text-width checks.

## [2.18.3] - 2026-12-21

### Changed
- **Smooth flyout motion (#38):** `DwmFlush`-paced VSync `FramePacer` (~120 Hz fallback + idle `Condvar`), zero GDI repaints on scroll-only frames, and persistent `WS_EX_LAYERED` DWM fade-in/out.

## [2.18.2] - 2026-12-21

### Fixed
- Audit bug fixes and cleanups including `BtGamepadIdleTracker` 5 s throttle, All-Monitors fullscreen flicker fix, `unknown_probe.rs` fixes, and module cleanup.

## [2.18.0 - 2.18.1] - 2026-12-20

### Added
- **All Monitors** taskbar mode (`taskbar_monitor=all`), **Ring** taskbar style, brand colors bar, read-only experimental `unknown_probe.rs`, and BT Gamepad idle auto-disconnect.
- Added device support for Nova Pro, JBL Quantum, VGN Turbo, ASTRO A50 X/Gen 5, Jabra Link 380/390, and Alienware AW920H.

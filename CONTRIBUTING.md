# Contributing to BatTray

Thank you for your interest in contributing to **BatTray**!

## Architecture Overview

BatTray is intentionally built as a **compact native executable** (the default local release build measures ≈1.35 MB / 1,354,240 bytes and depends only on `windows-sys`; MSRV 1.88) with no runtime services, Electron, or WebView2. Core features use only `windows-sys` (Win32, GDI, DWM). The optional `rustyfiles-glass` feature links the pinned `rf-glass` crate (`https://github.com/gelenmedya/rustyfiles`, rev `8bc78bd15ad0e361ee26287e703d2df8078db5aa`) and `windows` 0.62 for the add-on HyperGlass / DirectComposition flyout host (`src/popup/presenter.rs`, ≈1.68 MB / 1,684,480 bytes locally; its workspace declares Rust 1.100). Default builds compile `src/popup/presenter_stub.rs` and never create a DirectComposition device or attach HyperGlass.

```
src/
├── main.rs            # Single-instance host window, CLI flags (incl. --uninstall, --check-update), PnP/Power watchers, add-on look poll timer
├── addon_look.rs      # RustyFiles add-on detection (installed.json + look.json / RUSTYFILES_LOOK), look.json v1 parser & ~500 ms live poll (400 ms minimum), material/HyperGlass decisions, add-on language & autostart path
├── polling.rs         # Polling worker, refresh deadlines, wake events & shutdown
├── status_export.rs   # CLI JSON and session-owned status.json export
├── update_ui.rs       # Update checks, user prompts & install handoff (disabled in add-on mode)
├── commands.rs        # Tray & flyout command dispatch, config export/import, poll-control sync
├── config.rs          # Zero-dependency INI persistence, portable mode (portable.txt), HKCU autostart & theme detection, --uninstall registry cleanup helpers
├── diagnostics.rs     # Sanitized --diagnostics / --dump-hid report builder & GitHub issue URL generator
├── file_dialog.rs     # Thin comdlg32 native Open/Save dialog wrappers (for .wav sound, scripts & config backup)
├── font.rs            # Installed Windows font family presets & ChooseFontW picker
├── hid_util.rs        # Win32 SetupAPI + hid.dll + Overlapped async HID I/O helpers
├── history.rs         # Persistent EMA drain-rate ETA, 24h/7d history, weekly charge count & wear trend (history.ini)
├── i18n.rs            # Auto / EN / TR / DE / ES / FR / PT / PL / RU / JA / KO / ZH localization (11 languages)
├── icon.rs            # Pixel-perfect 32-bit ARGB dynamic tray icon renderer
├── model.rs           # Shared DeviceBattery, DeviceKind, ChargeStatus & BatteryParts types
├── rename_dialog.rs   # Native Win32 modal dialog for custom device aliases (RustyFiles card style in add-on mode)
├── rustyfiles_sync.rs # Legacy RustyFiles theme/font sync from %APPDATA%\rustyfiles (add-on mode uses addon_look.rs) & earbud name matching
├── tray.rs            # Shell_NotifyIconW manager, context menu & command IDs
│   └── notifications.rs # Connection, low battery and charge target alerts
├── updater.rs         # Native WinHTTP GitHub Releases check + SHA-256 & Windows CNG RSA self-updater (standalone only; never runs in add-on mode)
├── popup.rs           # Native Windows 11 Fluent flyout window, DwmFlush VSync FramePacer, add-on dual-pass paint/present pipeline (combine_ground_passes)
│   ├── canvas.rs      # 32-bit DIB PopupSurface, anti-aliased SDF drawing & ClearType text helpers
│   ├── context_menu.rs # Custom right-click menu (RustyFiles card palette & checkboxes in add-on mode)
│   ├── device_view.rs # Device cards, sparklines, expandable 24h/7d charts & quick actions (RustyFiles layout in add-on mode)
│   ├── icons.rs       # Vector chrome & device glyphs
│   ├── motion.rs      # Slide, hover, theme & card expand transitions
│   ├── palette.rs     # Add-on palette mapping from look.json (RustyFiles roles, glass washes, meter/healthy/caution colors, warm-accent guard)
│   ├── glass.rs       # Optional rf-glass wrapper (no-op stubs without the rustyfiles-glass feature)
│   ├── presenter.rs   # Feature-gated DirectComposition + D3D11 premultiplied swap-chain host; DWM backdrop helper
│   ├── presenter_stub.rs # No-op presenter backend used by default standalone builds
│   └── settings_view.rs # One tabbed Settings UI for both modes (RustyFiles palette/tokens + conditional info rows in add-on mode)
├── taskbar_bar.rs     # Multi-monitor / All-Monitors Shell_TrayWnd docked taskbar widget & fullscreen game detection
│   ├── anchor.rs      # Explorer & rustyfiles 4-edge dock placement math
│   ├── animation.rs   # Smooth battery fill & critical pulse transitions
│   ├── follow.rs      # Event-driven tracking of the sliding rustyfiles dock island
│   ├── render.rs      # Full, Compact, Percent, and Ring / Thin Ring layered compositing
│   └── widgets_protocol.rs # Taskbar Widgets Protocol v1 layout, registry watch & leader UIA measurement
└── providers/
    ├── mod.rs             # Provider orchestration, disabled-provider isolation, dedup & sleep caching
    ├── asus.rs            # ASUS ROG / TUF wireless mice, keyboards & Omni Receiver (0x12 0x07 / 0x01)
    ├── bluetooth.rs       # Windows PnP DEVPKEY_Bluetooth_Battery + BLE GATT (0x180F/0x2A19) & BT gamepad idle disconnect
    ├── compx.rs           # CompX (0xFF02), Aurora (0xFFFF), Glorious (0x258A) mice & Aula F75 / CDev3632 keyboards
    ├── controllers.rs     # Xbox 2.4 GHz Wireless Adapter (XInput) & Nintendo Switch Pro Controller
    ├── corsair.rs         # Corsair Void/HS70 headsets & Bragi/Slipstream wireless mice
    ├── custom_profiles.rs # User-defined custom-devices.ini HID profiles
    ├── galaxy_buds.rs     # Samsung Galaxy Buds RFCOMM battery & earbud/case telemetry
    ├── hyperx.rs          # HyperX Cloud II / III S / Alpha / Alpha 2 / Flight wireless headsets
    ├── logitech.rs        # Logitech HID++ 1.0/2.0 (0xB5 pairing, Bolt multi-chunk names, sleep cache) & legacy headsets
    ├── meetion.rs         # Meetion wireless HID peripherals
    ├── nothing_ear.rs     # Nothing Ear / CMF Buds RFCOMM telemetry
    ├── oem.rs             # Shared OEM wireless dongle HID protocols
    ├── phone_link.rs      # Phone Link connected device battery bridge
    ├── power.rs           # Optional Windows GetSystemPowerStatus (laptop) & USB HID Power (0x0084) UPS provider
    ├── razer.rs           # Razer 64-byte and 90-byte HID protocols (25+ wireless mice & wireless headsets)
    ├── rfcomm.rs          # Shared Bluetooth Classic RFCOMM helpers
    ├── sonix.rs           # SONiX wireless HID keyboards/mice
    ├── sony.rs            # DualSense / DualSense Edge / DualShock 4 (USB & Bluetooth HID)
    ├── sony_headphones.rs # Sony WH/WF headphones RFCOMM telemetry
    ├── standard_hid.rs    # Generic HID battery usage fallback
    ├── steelseries.rs     # SteelSeries headsets (Nova Pro / 7 / 5 / Arctis) & wireless mice
    ├── unknown_probe.rs   # Optional read-only experimental HID probe for unknown devices
    ├── vendor_gamepads.rs # GameSir, 8BitDo & third-party wireless gamepads
    ├── wake_events.rs     # HID++ / Fantech / Rapoo passive wake notification listener
    └── community/
        ├── mod.rs         # Community vendor dispatch (JBL, Jabra, ASTRO, Alienware, Endgame Gear, Finalmouse, Keychron, etc.)
        ├── headsets.rs    # Community wireless headset protocols
        ├── keyboards.rs   # Community wireless keyboard protocols
        └── mice.rs        # Community wireless mouse protocols
```

## Adding a New Wireless Device Provider

1. Create `src/providers/<vendor>.rs` exposing `pub fn poll_<vendor>(hid_devices: &[HidDeviceEntry]) -> Vec<DeviceBattery>`.
2. Use `HidHandle::open_feature` (for `HidD_SetFeature`/`GetFeature`) or `HidHandle::open_rw_overlapped` (with short timeouts so polling never blocks).
3. Include unit tests for raw report parsing so `cargo test` validates the protocol offline.
4. Register your provider inside `src/providers/mod.rs`.
5. Run checks before opening a PR:
   ```powershell
   cargo fmt --all
   cargo check --all-targets --locked
   cargo clippy --all-targets --locked -- -D warnings
   cargo test --locked
   cargo clippy --all-targets --locked --features rustyfiles-glass -- -D warnings
   cargo test --locked --features rustyfiles-glass
   cargo build --release --locked
   cargo build --release --locked --features rustyfiles-glass
   cargo audit
   ```

## Windows & rustyfiles Compatibility Checklist

Every release must remain compatible with both standard Windows Explorer and [rustyfiles](https://github.com/gelenmedya/rustyfiles):

- **Taskbar Docking (`src/taskbar_bar.rs`)**: Only `SetParent` into a visible `Shell_TrayWnd` owned by `explorer.exe`. When `rustyfiles` is active (One Bar or 3-Island Dock), anchor **inside** its taskbar band next to the Right/Left islands using `GetWindowRgnBox` glass bounds while staying above `rustyfiles.DockBackdrop*` in Z-order.
- **Fullscreen Detection (`src/taskbar_bar.rs`)**: Keep `rustyfiles.exe` and `rustyfiles-shellguard.exe` in `is_shell_exe_name` so dock islands, panels, and the switcher never hide BatTray.
- **`trayhost` Callbacks (`src/main.rs`)**: Keep `NIN_SELECT`, `NIN_KEYSELECT`, and `WM_CONTEXTMENU` handled on `WM_APP_TRAY_CALLBACK`.
- **Add-on Store detection (`src/addon_look.rs`)**: Enter add-on mode for a RustyFiles Add-on store install — runs from `<add-ons folder>\battray\<version|current>\battray.exe` with a matching `<add-ons folder>\battray\installed.json` (add-ons folder `rustyfiles-addons` or `addons`), or launched with `RUSTYFILES_LOOK` pointing at `<add-ons folder>\look.json` in that layout. An explicit `RUSTYFILES_LOOK` naming any parseable v1 `look.json` is a separate opt-in fallback for testing outside the layout (it never enables autostart re-pointing). A parseable receipt naming another exe or an invalid version is rejected; a missing/corrupt receipt is tolerated only while `look.json` exists. RustyFiles has no `lock.json`; `installed.json` and `look.json` are the real markers. Standalone, installer, Scoop, and portable copies must stay out of add-on mode unless explicitly opted in by `RUSTYFILES_LOOK`.
- **Look following (`src/addon_look.rs`, `src/popup/palette.rs`)**: Follow `look.json` v1 live (theme `light`/`dark`/`black`, semantic colors with alpha, accent, font, `text_percent` 75–125% scaling the flyout, context menu, and rename dialog — the taskbar widget keeps its size and only its font face follows the look — language with English fallback, `material` `solid`/`mica`/`mica_alt`/`acrylic`/`glass`, and `glass` values passed to `rf_glass::set_look`). Keep the last valid look when the file is missing, corrupt, or a newer version; re-evaluate the Windows light/dark fallback when `theme` is absent; retry a transient read failure. `--theme`/`--lang` are startup fallbacks only; unknown arguments are ignored.
- **HyperGlass and material fallbacks (`src/popup.rs`, `src/popup/presenter.rs`)**: Keep `rf-glass` pinned to RustyFiles rev `8bc78bd15ad0e361ee26287e703d2df8078db5aa` and `windows` 0.62 optional behind the `rustyfiles-glass` Cargo feature so default standalone builds stay on `windows-sys` only (MSRV 1.88); default builds use `presenter_stub.rs` and Solid material, feature builds enable the DirectComposition host. `Mica`/`Mica Alt`/`Acrylic` require Windows 11 22H2+ (build 22621+), else `Solid`; the `black` theme is always opaque `Solid`; `Glass` shows a Mica base while `rf_glass` state is `Starting`, turns transparent and calls `rf_glass::shown` when `Running`, and falls back to `Acrylic`/`Solid` on failure; if DirectComposition initialization fails, the flyout uses a layered window with the opaque `Solid` RustyFiles palette and paints into its own BeginPaint DC. Text keeps ClearType smoothing (look fonts that GDI cannot select fall back to `Segoe UI`); translucent dual-pass views approximate ClearType edge alpha in `combine_ground_passes`. If the graphics device is lost, the presenter is dropped before rebuilding with rate-limited retries, without switching a non-layered window to the layered fallback. Standalone builds must never create a DirectComposition device or call `rf_glass::attach`.
- **Add-on compliance (RustyFiles `docs/addons.md`)**: In add-on mode do not auto-enable Start with Windows on first run; if an already enabled Run entry belongs to this add-on's folder, point it at the installed `current\battray.exe` junction (portable add-ons without a junction use their versioned exe), and never rewrite an entry that points at a standalone BatTray copy. Skip tray-icon promotion (`NotifyIconSettings` `IsPromoted`), and disable all in-app update checks, downloads, self-install, startup `cleanup_old_binary`, and add-on folder maintenance (`installed.json`, `current` junction, pruning). `--check-update` in add-on mode prints that updates are managed by RustyFiles and makes no network call. `--uninstall` (headless, handled before the single-instance mutex, idempotent) removes the shared `HKCU\Software\TaskbarWidgets\v1\Widgets\mertbak.battray` registration and removes the `Run\BatTray` and `StartupApproved\Run\BatTray` values only when the Run value belongs to this copy (or its add-on folder); an entry belonging to another BatTray copy is kept. It keeps `%APPDATA%\BatTray` settings/history and leaves shared `TaskbarWidgets\v1\Monitors\*` measurements untouched, and exits non-zero if a matching registration could not be removed. `packaging/rustyfiles-addon.json` must keep `"uninstall": "--uninstall"`.
- **Legacy UI unchanged**: Outside an add-on store install, the original flyout, Settings, context menu, Rename dialog, update flow, and widget visuals must stay pixel- and behaviour-identical. Add-on styling sits behind `follows_look()` / `theme.addon`; in add-on mode the taskbar widget and hover tooltip use `TaskbarTheme` from `look.json`, the tray icon and notifications stay unchanged, and the Appearance info-card switch (`follow_rustyfiles_look`) opts out and restarts into the classic interface (with the same switch in classic Appearance to opt back in).
- **Checks before every release:**
   ```powershell
   cargo fmt --all -- --check
   cargo check --all-targets --locked
   cargo clippy --all-targets --locked -- -D warnings
   cargo test --locked
   cargo clippy --all-targets --locked --features rustyfiles-glass -- -D warnings
   cargo test --locked --features rustyfiles-glass
   cargo build --release --locked
   cargo build --release --locked --features rustyfiles-glass
   cargo audit
   ```
- **Release packaging.** The tagged workflow creates a draft containing the EXE, setup, rustyfiles ZIP, and checksums. Follow the [release signing policy](CODE_SIGNING_POLICY.md) to verify and sign the draft before publishing. The manifest job downloads the published files, verifies SHA-256 and size, and commits both manifest updates together on `main`. For a manual retry, run `.\scripts\sync-manifests.ps1 -Tag v<ver>` from the release branch and commit the resulting manifests.

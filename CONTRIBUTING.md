# Contributing to BatTray

Thank you for your interest in contributing to **BatTray**!

## Architecture Overview

BatTray is intentionally built with **zero runtime dependencies** beyond `windows-sys` to keep memory usage around ~2 MB and binary size around ~1 MB.

```
src/
├── main.rs            # Single-instance host window, CLI flags, PnP/Power watchers
├── polling.rs         # Polling worker, refresh deadlines, wake events & shutdown
├── status_export.rs   # CLI JSON and session-owned status.json export
├── update_ui.rs       # Update checks, user prompts & install handoff
├── commands.rs        # Tray & flyout command dispatch, config export/import, poll-control sync
├── config.rs          # Zero-dependency INI persistence, portable mode (portable.txt), HKCU autostart & theme detection
├── diagnostics.rs     # Sanitized --diagnostics / --dump-hid report builder & GitHub issue URL generator
├── file_dialog.rs     # Thin comdlg32 native Open/Save dialog wrappers (for .wav sound, scripts & config backup)
├── font.rs            # Installed Windows font family presets & ChooseFontW picker
├── hid_util.rs        # Win32 SetupAPI + hid.dll + Overlapped async HID I/O helpers
├── history.rs         # Persistent EMA drain-rate ETA, 24h/7d history, weekly charge count & wear trend (history.ini)
├── i18n.rs            # Auto / EN / TR / DE / ES / FR / PT / PL / RU / JA / KO / ZH localization (11 languages)
├── icon.rs            # Pixel-perfect 32-bit ARGB dynamic tray icon renderer
├── model.rs           # Shared DeviceBattery, DeviceKind, ChargeStatus & BatteryParts types
├── rename_dialog.rs   # Native Win32 modal dialog for custom device aliases
├── rustyfiles_sync.rs # Optional rustyfiles dock & add-on metadata sync
├── tray.rs            # Shell_NotifyIconW manager, context menu & command IDs
│   └── notifications.rs # Connection, low battery and charge target alerts
├── updater.rs         # Native WinHTTP GitHub Releases check + SHA-256 & Windows CNG RSA self-updater (opt-in auto-install)
├── popup.rs           # Native Windows 11 Fluent flyout window & DwmFlush VSync FramePacer
│   ├── device_view.rs # Device cards, sparklines, expandable 24h/7d charts & quick actions
│   ├── motion.rs      # Slide, hover, theme & card expand transitions
│   └── settings_view.rs # Tabbed Appearance / Notifications / System settings UI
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
   cargo clippy --all-targets -- -D warnings
   cargo test
   cargo build --release
   ```

## Windows & rustyfiles Compatibility Checklist

Every release must remain compatible with both standard Windows Explorer and [rustyfiles](https://github.com/gelenmedya/rustyfiles):

- **Taskbar Docking (`src/taskbar_bar.rs`)**: Only `SetParent` into a visible `Shell_TrayWnd` owned by `explorer.exe`. When `rustyfiles` is active (One Bar or 3-Island Dock), anchor **inside** its taskbar band next to the Right/Left islands using `GetWindowRgnBox` glass bounds while staying above `rustyfiles.DockBackdrop*` in Z-order.
- **Fullscreen Detection (`src/taskbar_bar.rs`)**: Keep `rustyfiles.exe` and `rustyfiles-shellguard.exe` in `is_shell_exe_name` so dock islands, panels, and the switcher never hide BatTray.
- **`trayhost` Callbacks (`src/main.rs`)**: Keep `NIN_SELECT`, `NIN_KEYSELECT`, and `WM_CONTEXTMENU` handled on `WM_APP_TRAY_CALLBACK`.
- **Release packaging.** The tagged workflow creates a draft containing the EXE, setup, rustyfiles ZIP, and checksums. Follow the [release signing policy](CODE_SIGNING_POLICY.md) to verify and sign the draft before publishing. The manifest job downloads the published files, verifies SHA-256 and size, and commits both manifest updates together on `main`. For a manual retry, run `.\scripts\sync-manifests.ps1 -Tag v<ver>` from the release branch and commit the resulting manifests.

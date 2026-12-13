# Contributing to BatTray

Thank you for your interest in contributing to **BatTray**!

## Architecture Overview

BatTray is intentionally built with **zero runtime dependencies** beyond `windows-sys` to keep memory usage under 2 MB and binary size around ~340 KB.

```
src/
├── main.rs            # Single-instance host window, CLI flags, PnP/Power watchers, polling worker
├── config.rs          # Zero-dependency INI persistence + HKCU autostart + Windows theme detection
├── i18n.rs            # Auto / English / Turkish localization
├── hid_util.rs        # Win32 SetupAPI + hid.dll + Overlapped async HID I/O helpers
├── icon.rs            # Pixel-perfect 32-bit ARGB dynamic tray icon renderer
├── taskbar_bar.rs     # Native Shell_TrayWnd docked WS_CHILD | WS_EX_LAYERED taskbar widget (Standard & Compact)
├── popup.rs           # Native Windows 11 DWM rounded flyout card with remaining-time ETA
├── rename_dialog.rs   # Native Win32 modal dialog for custom device aliases
├── tray.rs            # Shell_NotifyIconW manager, context menu, low-battery alerts
├── updater.rs         # Native WinHTTP GitHub Releases version check (zero extra crates)
└── providers/
    ├── mod.rs         # Provider orchestration, physical device deduplication, sleep caching & ETA tracking
    ├── razer.rs       # Razer 90-byte HID feature report protocol (25+ wireless mice)
    ├── asus.rs        # ASUS ROG / TUF wireless mice, ROG keyboards & ROG Omni Receiver (0x12 0x07 / 0x01)
    ├── compx.rs       # CompX (0xFF02), Aurora (0xFFFF) & Glorious (0x258A) wireless mice
    ├── steelseries.rs # SteelSeries headsets (Nova/Arctis) & wireless mice (Aerox 3/5/9, Prime, Rival 3/650)
    ├── corsair.rs     # Corsair Void/HS70 headsets & Bragi/Slipstream wireless mice
    ├── hyperx.rs      # HyperX Cloud II / III S / Alpha / Alpha 2 / Flight wireless headsets
    ├── sony.rs        # DualSense / DualSense Edge / DualShock 4 (USB & Bluetooth HID)
    ├── controllers.rs # Xbox 2.4 GHz Wireless Adapter (XInput) & Nintendo Switch Pro Controller
    ├── logitech.rs    # Logitech HID++ 2.0 (Unified Battery / Status / Voltage)
    └── bluetooth.rs   # Windows PnP DEVPKEY_Bluetooth_Battery + BLE GATT (0x180F/0x2A19)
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

# Contributing to BatTray

Thank you for your interest in contributing to **BatTray**!

## Architecture Overview

BatTray is intentionally built with **zero runtime dependencies** beyond `windows-sys` to keep memory usage under 2 MB and binary size around ~664.0 KB.

```
src/
├── main.rs            # Single-instance host window, CLI flags, PnP/Power watchers, polling worker
├── config.rs          # Zero-dependency INI persistence + HKCU autostart + Windows theme & accent detection
├── file_dialog.rs     # Thin comdlg32 native Open/Save dialog wrappers (for .wav sound & config backup)
├── history.rs         # Persistent EMA drain-rate ETA, 24h/7d history, weekly charge count & sparklines (%APPDATA%\BatTray\history.ini)
├── i18n.rs            # Auto / EN / TR / DE / ES / RU / JA / ZH localization
├── hid_util.rs        # Win32 SetupAPI + hid.dll + Overlapped async HID I/O helpers
├── icon.rs            # Pixel-perfect 32-bit ARGB dynamic tray icon renderer
├── taskbar_bar.rs     # Multi-monitor Shell_TrayWnd docked taskbar widget (Left/Right, Scale, Pill Bg & Compact, game detection)
├── popup.rs           # Native Windows 11 Fluent flyout card (Expandable 24h/7d stats + Tabbed Settings view)
├── rename_dialog.rs   # Native Win32 modal dialog for custom device aliases
├── tray.rs            # Shell_NotifyIconW manager, clean context menu, low/full-battery alerts & game quiet mode
├── updater.rs         # Native WinHTTP GitHub Releases check + pure-Rust SHA-256 self-updater (zero extra crates)
└── providers/
    ├── mod.rs         # Provider orchestration, physical device deduplication, sleep caching & persistent ETA
    ├── razer.rs       # Razer 90-byte HID feature report protocol (25+ wireless mice & wireless headsets)
    ├── asus.rs        # ASUS ROG / TUF wireless mice, ROG keyboards & ROG Omni Receiver (0x12 0x07 / 0x01)
    ├── compx.rs       # CompX (0xFF02), Aurora (0xFFFF), Glorious (0x258A) mice & Aula F75 / CDev3632 2.4 GHz keyboards
    ├── steelseries.rs # SteelSeries headsets (Nova/Arctis) & wireless mice (Aerox 3/5/9, Prime, Rival 3/650)
    ├── corsair.rs     # Corsair Void/HS70 headsets & Bragi/Slipstream wireless mice
    ├── hyperx.rs      # HyperX Cloud II / III S / Alpha / Alpha 2 / Flight wireless headsets
    ├── sony.rs        # DualSense / DualSense Edge / DualShock 4 (USB & Bluetooth HID)
    ├── controllers.rs # Xbox 2.4 GHz Wireless Adapter (XInput) & Nintendo Switch Pro Controller
    ├── logitech.rs    # Logitech HID++ 2.0 + legacy headset HID (mice, keyboards, G535/G733/G435/PRO X 2)
    ├── community.rs   # Endgame Gear, Finalmouse, Apple Magic, NuPhy, Akko/MonsGeek & Keychron mice/keyboards
    ├── power.rs       # Optional Windows GetSystemPowerStatus (laptop) & USB HID Power (0x0084) UPS provider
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

## Windows & rustyfiles Compatibility Checklist

Every release must remain compatible with both standard Windows Explorer and [rustyfiles](https://github.com/gelenmedya/rustyfiles):

- **Taskbar Docking (`src/taskbar_bar.rs`)**: Only `SetParent` into a visible `Shell_TrayWnd` owned by `explorer.exe`. When `rustyfiles` is active (One Bar or 3-Island Dock), anchor **inside** its taskbar band next to the Right/Left islands using `GetWindowRgnBox` glass bounds while staying above `rustyfiles.DockBackdrop*` in Z-order.
- **Fullscreen Detection (`src/taskbar_bar.rs`)**: Keep `rustyfiles.exe` and `rustyfiles-shellguard.exe` in `is_shell_exe_name` so dock islands, panels, and the switcher never hide BatTray.
- **`trayhost` Callbacks (`src/main.rs`)**: Keep `NIN_SELECT`, `NIN_KEYSELECT`, and `WM_CONTEXTMENU` handled on `WM_APP_TRAY_CALLBACK`.
- **Release packaging.** The tagged workflow creates a draft containing the EXE, setup, rustyfiles ZIP, and checksums. Follow the [release signing policy](CODE_SIGNING_POLICY.md) to verify and sign the draft before publishing. The manifest job downloads the published files, verifies SHA-256 and size, and commits both manifest updates together on `main`. For a manual retry, run `.\scripts\sync-manifests.ps1 -Tag v<ver>` from the release branch and commit the resulting manifests.

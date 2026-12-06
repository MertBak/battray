<div align="center">

<img src="docs/icon.png" alt="BatTray Icon" width="84" height="84" />

# BatTray

**Ultra-lightweight native Rust + Win32 Windows taskbar battery widget for wireless mice, headsets, controllers, and Bluetooth devices.**

[![CI & Release](https://github.com/MertBak/battray/actions/workflows/ci.yml/badge.svg)](https://github.com/MertBak/battray/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-Pure%20Win32-orange?logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011-0078D6?logo=windows)](https://github.com/MertBak/battray/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-22C55E.svg)](LICENSE)

<br />

<img src="docs/preview.png" alt="BatTray Taskbar Widget and Windows 11 Flyout Preview" width="860" />

</div>

---

## Why BatTray?

Vendor suites like Armoury Crate, Synapse, G HUB, GG, and iCUE frequently consume hundreds of megabytes of RAM and background CPU just to display battery percentages. **BatTray** communicates directly with your wireless hardware via native Win32 HID, SetupAPI, and BLE GATT APIs in a single standalone executable — **zero Electron, zero WebView2, zero runtime bloat**.

| Metric | BatTray v1.2.1 (Release) |
| :--- | :--- |
| **Executable Size** | **~362 KB** (single standalone `.exe` with embedded multi-res icon) |
| **Private RAM** | **~1.8 – 2.2 MB** (~7 GDI / ~8 USER handles) |
| **Idle CPU** | **0.0%** (event-driven `Condvar` + Win32 message loop) |
| **GPU / VRAM** | **0%** (pure CPU per-pixel layered GDI, zero D3D/WebView) |
| **External Crates** | Only `windows-sys` |

---

## Features

- **Native Expanded Taskbar Widget**: Docked directly inside `Shell_TrayWnd` (`WS_CHILD | WS_EX_LAYERED` + `UpdateLayeredWindow`) with per-pixel transparency — shows each wireless device side-by-side with a crisp vector icon, live percentage, charging bolt, and color-coded battery bar. Stays visible when opening Volume, Network, Notification Center, or Start Menu, and hides automatically with fullscreen games and auto-hidden taskbars.
- **Windows 11 Rounded Flyout Card**: Left-click the taskbar widget to view full device names, connection types (`2.4 GHz`, `Bluetooth`, `USB`), progress bars, and quick toggles — automatically adapting to Windows Light/Dark mode and high-DPI scaling.
- **Smart Hybrid Polling**: Defaults to a battery-friendly **180-second** quiet interval (`30s / 60s / 180s / 300s`) paired with **instant event-driven refreshes** on USB/Bluetooth connect/disconnect (`WM_DEVICECHANGE`), sleep wake (`WM_POWERBROADCAST`), popup open, and middle-click.
- **Seamless Wired/Wireless Deduplication & Sleep Caching**: Plugging a wireless mouse into USB to charge automatically merges the sleeping `2.4 GHz` dongle and active `USB · Charging` interface into a single entry, and preserves the last known percentage while a mouse sleeps instead of flashing `0%`.
- **Per-Device Visibility & Language Switcher**: Right-click to show/hide individual devices, switch language (`Auto / English / Türkçe`) live, toggle low-battery alerts (≤ 20%), or toggle **Start with Windows** (`HKCU\...\Run`, enabled automatically on first launch with no admin rights required).
- **Lightweight Update Notifications**: Built on Windows' native `winhttp.dll` (zero extra crates) — silently checks GitHub Releases at most once every 24 hours on startup (or on demand via **Check for Updates**) and lets you open new releases in one click.

---

## Supported Hardware

| Vendor / Protocol | Supported Devices | Interface |
| :--- | :--- | :--- |
| **Razer Mice** | Viper V3 Pro (`00C1`/`00C0`), Viper V2 Pro, DeathAdder V3 Pro / HyperSpeed, Basilisk V3 Pro, Cobra Pro, Naga V2 Pro, Viper Ultimate, Orochi V2, and 25+ models | Direct 90-byte USB HID Feature Report (`0x07/0x80`, `0x84`) — no Synapse required |
| **ASUS ROG / TUF Mice** | Gladius III Wireless / AimPoint, Keris Wireless / AimPoint / II Ace / Origin, Harpe Ace Aim Lab / Mini / II Ace, Chakram / X, Spatha X, Pugio II, Strix Impact II / III Wireless, Strix Carry, TUF M4 / Mini Wireless, ROG Omni Receiver (`1ACE`) | Direct HID (`0x12 0x07`) — no Armoury Crate required |
| **SteelSeries Headsets** | Arctis Nova 7 Gen 2 (`227E`), Arctis Nova 7 / 7X / 7P (Gen 1 & Gen 2), Arctis Nova 5 series, Legacy Arctis 7 / 9 / 1 Wireless | Direct HID `MI_03` (`0xB0`) status query |
| **Corsair Headsets** | Void / Void Pro / Void Elite / HS70 / HS70 Pro Wireless (18 PIDs) | Direct HID `0xFFC5` (`0xC9 0x64`) status report |
| **HyperX Headsets** | Cloud II Wireless (HP & Kingston revisions), Cloud Alpha Wireless | Direct HID (`0x06/0xFF/0xBB` & `0x21/0xBB`) |
| **Logitech Wireless** | G Pro X Superlight / 2, G502 Lightspeed, G305, MX Master, MX Keys, G733 / G435 (Lightspeed / Bolt / Unifying) | HID++ 2.0 (`0x1004`, `0x1000`, `0x1001`) |
| **Sony Controllers** | DualSense (`0CE6`), DualSense Edge (`0DF2`), DualShock 4 (`05C4`/`09CC`) — USB & Bluetooth | Overlapped Interrupt-IN (`0x01`/`0x31`) + BT Feature `0x05` unlock |
| **Bluetooth Classic (HFP)** | AirPods, Galaxy Buds, Sony WH/WF series, JBL, Bose, Sennheiser, and any HFP battery-reporting audio device | Windows PnP `DEVPKEY_Bluetooth_Battery` |
| **Bluetooth LE (GATT)** | Xbox Wireless Controllers, BLE mice, Keychron & BLE keyboards, BLE earbuds | Native `bluetoothapis.dll` GATT Battery Service (`0x180F` / `0x2A19`) |

---

## Architecture & Engineering Highlights

- **Windows 11 DWM Z-Order Integration**: On Windows 11, shell flyouts (Volume, Network, Notification Center) elevate `Shell_TrayWnd` into a privileged DWM Z-order band (`ZBID`), pushing normal `HWND_TOPMOST` popups behind the taskbar. BatTray embeds its layered surface directly inside `Shell_TrayWnd` as a `WS_CHILD | WS_EX_LAYERED` window (with automatic `TaskbarCreated` recovery and graceful `WS_POPUP` fallback), eliminating Z-order flicker and global hooks.
- **Per-Pixel Alpha Software Compositing**: GDI text and 2×-supersampled vector device glyphs are rendered into grayscale alpha masks and composited onto a premultiplied 32-bit BGRA canvas pushed via `UpdateLayeredWindow`, achieving crisp anti-aliased visuals over any translucent/Mica taskbar with 0% GPU usage.
- **Non-Blocking Hardware Telemetry**: All HID/SetupAPI/BLE GATT queries execute on a dedicated background worker using overlapped async I/O (`CreateFileW` with `FILE_FLAG_OVERLAPPED`) and `HidD_FlushQueue` so the UI message loop never stalls.

---

## Quick Start

### Download & Run
1. Download `battray.exe` from the [GitHub Releases](https://github.com/MertBak/battray/releases) page (or build from source below).
2. Double-click `battray.exe` — connected wireless devices appear directly on your taskbar and **Start with Windows** is enabled automatically on first launch.
3. Right-click the widget to adjust refresh interval (`180s` default), show/hide devices, switch language (`Auto / English / Türkçe`), toggle **Start with Windows**, or check for updates.

### Controls
- **Left-click**: Open / close detailed battery flyout card (click any card to pin it to the tray icon)
- **Middle-click**: Trigger immediate battery refresh
- **Right-click**: Open settings menu

### CLI Commands
```powershell
.\battray.exe --probe          # Scan connected devices and print live battery & timing
.\battray.exe --check-update   # Check GitHub Releases for a newer BatTray version
.\battray.exe --version        # Print BatTray version
.\battray.exe --reset-config   # Reset %APPDATA%\BatTray\config.ini to defaults
.\battray.exe --help           # Show CLI usage
```

---

## Building from Source

Requires **Rust 1.85+** (`x86_64-pc-windows-msvc` target) and Windows 10/11 SDK (`rc.exe` is auto-detected by `build.rs`):

```powershell
git clone https://github.com/MertBak/battray.git
cd battray
cargo test
cargo build --release
```

The size-optimized binary is written to `target\release\battray.exe`.

---

## Troubleshooting

### DualSense / DualShock 4 not detected when using HidHide (DS4Windows / DSX)
If you use **Nefarius HidHide** to hide PlayStation controllers from games, HidHide blocks HID access (`ERROR_ACCESS_DENIED`) for non-whitelisted applications. To allow BatTray to read your controller's live battery and charging status:
1. Open **HidHide Configuration Client**.
2. Go to the **Applications** tab and click **`+`** to add `BatTray.exe`.
3. Reconnect your controller or middle-click the BatTray widget to refresh.

---

## Contributing

Contributions — especially new wireless HID battery protocols (Pulsar, Lamzu, Wooting, Glorious, etc.) — are very welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines.

## License

Released under the [MIT License](LICENSE) © 2026 [MertBak](https://github.com/MertBak).

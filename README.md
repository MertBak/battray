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

| Metric | BatTray v1.5.0 (Release) |
| :--- | :--- |
| **Executable Size** | **~496 KB** (single standalone `.exe` with embedded multi-res icon) |
| **Private RAM** | **~1.8 – 2.2 MB** (~7 GDI / ~8 USER handles) |
| **Idle CPU** | **0.0%** (event-driven `Condvar` + Win32 message loop) |
| **GPU / VRAM** | **0%** (pure CPU per-pixel layered GDI, zero D3D/WebView) |
| **External Crates** | Only `windows-sys` |

---

## Features

- **Native Expanded & Compact Taskbar Widget (Multi-Monitor + Left/Right Placement)**: Docked directly inside `Shell_TrayWnd` (`WS_CHILD | WS_EX_LAYERED` + `UpdateLayeredWindow`) with per-pixel transparency — shows each wireless device side-by-side with a crisp vector icon, live percentage, charging bolt, and optional progress bar (switchable to **Compact Taskbar Mode**). Choose **Left** or **Right** taskbar placement and pick which monitor displays the widget on multi-monitor setups. Stays visible when opening Volume, Network, Notification Center, or Start Menu, and hides automatically with fullscreen games and auto-hidden taskbars.
- **Redesigned Windows 11 Fluent Flyout, In-App Settings (`⚙`), Persistent ETA & Sparkline**: Left-click the taskbar widget to view full device names, connection types (`2.4 GHz`, `Bluetooth`, `USB`), progress bars, **persistent estimated remaining battery time** (`~12h left` or `Measuring...` until the first discharge drop, with EMA drain rates saved across restarts in `%APPDATA%\BatTray\history.ini`), **Since Last Charge** duration, a **mini battery discharge sparkline**, and quick per-card actions (`↑` `↓` `✎`). Click `⚙` in the flyout header to configure appearance, monitor/position, notifications, polling interval, language, and autostart in a modern Fluent Settings panel without cluttering the right-click menu.
- **Smart Hybrid Polling**: Defaults to a battery-friendly **180-second** quiet interval (`30s / 60s / 180s / 300s`) paired with **instant event-driven refreshes** on USB/Bluetooth connect/disconnect (`WM_DEVICECHANGE`), sleep wake (`WM_POWERBROADCAST`), popup open, and middle-click.
- **Seamless Wired/Wireless Deduplication & Sleep Caching**: Plugging a wireless mouse into USB to charge automatically merges the sleeping `2.4 GHz` dongle and active `USB · Charging` interface into a single entry, and preserves the last known percentage while a mouse sleeps instead of flashing `0%`.
- **Smart Notifications, Game Quiet Mode & 7 Languages**: Get low-battery alerts (`10% / 15% / 20% / 30%`), optional **Full-Charge (100%) alerts**, and **Quiet Mode in Fullscreen Games** to suppress non-critical alerts while gaming. Switch language live (**Auto / English / Türkçe / Deutsch / Español / Русский / 日本語**) or toggle **Start with Windows** (`HKCU\...\Run`, enabled automatically on first launch with no admin rights required).
- **Lightweight Update Notifications**: Built on Windows' native `winhttp.dll` (zero extra crates) — silently checks GitHub Releases at most once every 24 hours on startup (or on demand via **Check for Updates**) and lets you open new releases in one click.

---

## Supported Hardware

| Vendor / Protocol | Supported Devices | Interface |
| :--- | :--- | :--- |
| **Razer Mice & Headsets** | **Mice:** Viper V3 Pro (`00C1`/`00C0`), Viper V2 Pro, DeathAdder V3 Pro / HyperSpeed, Basilisk V3 Pro, Cobra Pro, Naga V2 Pro, Viper Ultimate, Orochi V2, and 25+ models · **Headsets:** Nari / Ultimate, BlackShark V2 Pro, Kraken V3 Pro, Kaira Pro, Barracuda Pro / X | Direct 90-byte USB HID Feature Report (`0x07/0x80`, `0x84`) — no Synapse required |
| **ASUS ROG / TUF Mice & Keyboards** | **Mice:** Gladius III Wireless / AimPoint, Keris Wireless / AimPoint / II Ace / Origin, Harpe Ace / Mini / II Ace, Chakram / X, Spatha X, Pugio II, Strix Impact II / III Wireless, Strix Carry, TUF M4 / Mini Wireless · **Keyboards:** ROG Azoth / Extreme / X, Strix Scope II 96 / RX TKL, Falchion / RX, Claymore II, ROG Omni Receiver (`1ACE`) | Direct HID (`0x12 0x07` / `0x12 0x01`) — no Armoury Crate required |
| **Lamzu / Pulsar / VXE / ATK / Glorious / Aula** | Lamzu (Atlantis, Thorn, Maya, Maya X), Pulsar (X2, X2H, Xlite V3, X3), VXE / VGN (R1, Mad R, Dragonfly F1), ATK (F1, X1, A9), Attack Shark (X3, X6, R1–R3, X11), Glorious (Model O / O- / D / D- Wireless), **Aula F75 / CompX `CDev3632` 2.4 GHz keyboards**, Darmoshark, Zaopin, Scyrox, Ninjutso, Incott, Hitscan | Direct CompX (`0xFF02`, `0x13 0x4A`), Aurora (`0xFFFF`), & Glorious (`0x258A`) HID |
| **SteelSeries Mice & Headsets** | **Mice:** Aerox 3 / 5 / 9 Wireless, Prime / Prime Mini Wireless, Rival 3 Wireless / Gen 2, Rival 650 Wireless · **Headsets:** Arctis Nova 7 / Gen 2 (`227E`), Nova 5, Legacy Arctis 7 / 9 / 1 | Direct HID `MI_03` (`0xD2`/`0x92`, `0xAA 0x01`, `0xB0`) — no GG required |
| **Corsair Mice & Headsets** | **Mice:** Dark Core RGB Pro / SE, Ironclaw, Harpoon, Katar Pro, Sabre RGB Pro, M65 Ultra, Nightsabre, Darkstar, Scimitar Elite, M75 Air / Wireless & Slipstream Receiver (`1BA6`) · **Headsets:** Void / Void Pro / Void Elite / HS70 (18 PIDs) | Direct Corsair Bragi (`0xFF42`, `0x08 0x02 0x0F/0x10`) & Void (`0xFFC5`) HID — no iCUE required |
| **HyperX Headsets** | Cloud II Wireless (HP & Kingston), Cloud III S Wireless, Cloud Alpha Wireless, Cloud Alpha 2 Wireless, Cloud Flight Wireless | Direct HID (`0x06/0xFF/0xBB`, `0x0C`, `0x50`, `0x21`) |
| **Logitech Wireless** | **Mice & Keyboards:** G Pro X Superlight / 2, G502 Lightspeed, G305, MX Master, MX Keys · **Headsets:** G535 (`0AC4`), G733, G435, PRO X 2 Lightspeed (Lightspeed / Bolt / Unifying) | HID++ 2.0 (`0x1004`, `0x1000`, `0x1001`) & Legacy Headset HID |
| **Controllers (PlayStation / Xbox / Switch)** | Sony DualSense (`0CE6`), DualSense Edge (`0DF2`), DualShock 4 (`05C4`/`09CC`), Xbox Wireless Controller (2.4 GHz XInput & BLE GATT), Nintendo Switch Pro Controller (`057E:2009`) | Overlapped HID + XInput + BLE GATT |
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
   - **Winget** (submitted in [microsoft/winget-pkgs#498176](https://github.com/microsoft/winget-pkgs/pull/498176)): `winget install MertBak.BatTray`
2. Double-click `battray.exe` — connected wireless devices appear directly on your taskbar and **Start with Windows** is enabled automatically on first launch.
3. Left-click the widget and press **`⚙`** (or right-click → **Settings...**) to configure taskbar position/monitor, notifications, refresh interval (`180s` default), language (`Auto / English / Türkçe / ...`), **Start with Windows**, or check for updates.

### Controls
- **Left-click**: Open / close detailed battery flyout card (click any card to pin it to the tray icon; use `↑` `↓` `✎` for quick reorder/rename; click `⚙` for in-app Settings)
- **Middle-click**: Trigger immediate battery refresh
- **Right-click**: Open quick context menu (`Refresh`, `Settings...`, `Visible Devices`, `Check for Updates`, `Exit`)

### CLI Commands
```powershell
.\battray.exe --probe          # Scan connected devices and print live battery & timing
.\battray.exe --dump-hid       # List connected HID interfaces (VID:PID, UsagePage) for bug reports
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

## Security & Windows SmartScreen

Because BatTray is a free, open-source project without a commercial code-signing certificate, Windows SmartScreen may display **"Windows protected your PC"** the first time you run a freshly downloaded `battray.exe` (click **More info → Run anyway**).

- **100% Open Source & Reproducible:** Every GitHub Release binary is compiled directly from this repository on GitHub Actions (`windows-latest`), and you can always inspect or build the code yourself with `cargo build --release`.
- **SHA-256 Verification:** Every release includes an automatically generated `SHA256SUMS.txt`. You can verify your downloaded binary in PowerShell:
  ```powershell
  Get-FileHash .\battray.exe -Algorithm SHA256
  ```

---

## Troubleshooting

### DualSense / DualShock 4 not detected when using HidHide (DS4Windows / DSX)
If you use **Nefarius HidHide** to hide PlayStation controllers from games, HidHide blocks HID access (`ERROR_ACCESS_DENIED`) for non-whitelisted applications. To allow BatTray to read your controller's live battery and charging status:
1. Open **HidHide Configuration Client**.
2. Go to the **Applications** tab and click **`+`** to add `BatTray.exe`.
3. Reconnect your controller or middle-click the BatTray widget to refresh.

---

## Contributing

Contributions — especially new wireless HID battery protocols (Glorious, Wooting, Endgame Gear, Finalmouse, etc.) — are very welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines.

## License

Released under the [MIT License](LICENSE) © 2026 [MertBak](https://github.com/MertBak).

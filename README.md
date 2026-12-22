<div align="center">

<img src="docs/icon.png" alt="BatTray Icon" width="84" height="84" />

# BatTray

**Ultra-lightweight native Rust + Win32 Windows taskbar battery widget for wireless mice, headsets, controllers, and Bluetooth devices.**

[![CI & Release](https://github.com/MertBak/battray/actions/workflows/ci.yml/badge.svg)](https://github.com/MertBak/battray/actions/workflows/ci.yml)
[![Website](https://img.shields.io/badge/Website-mertbak.github.io%2Fbattray-38BDF8?logo=githubpages)](https://mertbak.github.io/battray/)
[![Rust](https://img.shields.io/badge/Rust-Pure%20Win32-orange?logo=rust)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011-0078D6?logo=windows)](https://github.com/MertBak/battray/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-22C55E.svg)](LICENSE)

<br />

<img src="docs/motion-preview.gif" alt="BatTray live taskbar widget opens the flyout, expands battery history, previews themes and closes with smooth animations (simulated device readings)" width="860" />

</div>

---

## Why BatTray?

Vendor suites like Armoury Crate, Synapse, G HUB, GG, and iCUE frequently consume hundreds of megabytes of RAM and background CPU just to display battery percentages. **BatTray** communicates directly with your wireless hardware via native Win32 HID, SetupAPI, and BLE GATT APIs in a single standalone executable — **zero Electron, zero WebView2, zero runtime bloat**.

BatTray ships as a standalone native executable (~1 MB) with one dependency, `windows-sys`. Battery polling runs in the background and responds to eligible device events. The [CI build log](https://github.com/MertBak/battray/actions/workflows/ci.yml) reports the exact executable size for each release.

| | Vendor Suites (Synapse / G HUB / Armoury Crate / iCUE / GG) | **BatTray** |
| :--- | :--- | :--- |
| **Install / Binary Size** | `500 MB – 2 GB+` per vendor | **`~1 MB`** single `.exe` |
| **Background RAM** | `250 – 800+ MB` combined | **`~2 MB`** private RAM |
| **Idle CPU / GPU** | Background web views & updaters | **`0%`** idle CPU · **`0%`** GPU |
| **Dependencies** | Electron / WebView2 / background services | **Pure Rust + `windows-sys`** (zero extra crates) |
| **Device Coverage** | One vendor per app | **11+ vendors, Bluetooth HFP/BLE, controllers & custom HID** |

---

## Features

- **Native Full, Compact, Text-Only & Monochrome Taskbar Widget (Hover Tooltip + Scale + Pill Bg + Multi-Monitor + Left/Right + Critical Pulse + Hide Sleeping + Widget-Only Tray Mode)**: Docked directly inside `Shell_TrayWnd` (`WS_CHILD | WS_EX_LAYERED` + `UpdateLayeredWindow`) with per-pixel transparency — hover any chip for an instant non-activating **device & ETA tooltip**, switch between **Full**, **Compact**, and **Text-Only** (`%`) styles, adjust **Widget Scale** (**Small / Normal / Large**), toggle **Taskbar Pill Background**, enable **Monochrome** mode, **hide sleeping devices from the taskbar**, **hide the notification-area icons entirely** (Settings → Widget-Only; balloons still arrive, and the taskbar widget, its right-click menu and the hotkey stay available), pick **Left/Right** placement & monitor, and get a **pulsing critical alert** for active devices at `<= 10%`. On narrow docks, the widget displays as many complete entries as fit.
- **Redesigned Tabbed Windows 11 Fluent Flyout, Expandable History Stats, Charging & Discharge ETA**: Press **`Ctrl + Alt + B`** (or left-click the widget) to view **discharge ETA**, **charging ETA**, **Since Last Charge**, **drain rate** (`~1.3%/h`), **mini sparklines**, and click **`▾`** on any card to expand a larger **24h / 7d battery chart**, **daily average drain** (`%/day`), and **weekly charge count** (`7d charges`). Switch to **`⚙`** for clean **Appearance / Notifications / System** tabs.
- **Update checks, settings backup and diagnostics.** The optional background check notifies you when an update is available. Install it from BatTray settings. Export or import `config.ini` from Settings → System, or run `--diagnostics` for troubleshooting.
- **Settings recovery.** If BatTray cannot read `%APPDATA%\BatTray\config.ini`, it stops before changing your preferences or Windows startup entry. Close any app locking the file, check permissions and UTF-8 encoding, then reopen BatTray. To start fresh, rename the file first so you keep a backup.
- **Optional Laptop & USB UPS Support**: Enable **Laptop / UPS Battery** in **Settings → System** (off by default) to monitor built-in laptop batteries (`GetSystemPowerStatus`) and USB HID Power (`0x84`) UPS units alongside your wireless gear.
- **OBS / Stream Deck / Rainmeter JSON Export & Hybrid Polling**: Run `battray.exe --probe --json` or enable live `%APPDATA%\BatTray\status.json` export in Settings for overlays and automation. Defaults to a battery-friendly **180-second** interval paired with instant PnP/wake refreshes.
- **Smart Notifications, Charge Target (`80%`/`90%`/`100%`), Low-Battery Action, Custom `.wav` Sound, Themes, Accent Colors & 11 Languages**: Customize thresholds per device, get **Device Connected / Charging Started** toasts, **charge target alerts (`80%` / `90%` / `100%`)**, **repeating critical alerts (`<= 10%`, every 5m)**, trigger an optional **low-battery script/command** (`{device}`, `{percent}`, `{id}`), pick a **custom `.wav` alert sound**, switch flyout theme (**Auto / Dark / Light / OLED**), pick an **Accent Color** (**Auto / Cyan / Purple / Green / Orange / Rose**), toggle **Acrylic Glass Effect**, toggle **Quiet Mode in Fullscreen Games**, switch language live (**Auto / English / Türkçe / Deutsch / Español / Français / Português / Polski / Русский / 日本語 / 한국어 / 简体中文**), or toggle **Start with Windows**.
- **Provider Toggles, Thin Ring, Double-Click Rename & Opt-In Auto-Install**: Disable unused brand groups (**Razer, Logitech, ASUS, SteelSeries, Corsair, HyperX, Bluetooth, Gamepad**) in **Settings → System** to skip their HID/BT handles and avoid conflicts with vendor suites, enable **Thin Ring** for the `Ring` taskbar style, double-click any device card in the flyout to rename it quickly, and optionally enable **Auto-Install Updates** (runs verified RSA-signed updates when Settings is closed and no fullscreen game is active).
- **Custom font families & taskbar icon color.** Under **Settings → Appearance**, choose a preset or pick an installed Windows font. The flyout, taskbar text, and widget hover tooltip use the selected family. Set **Icon Color** to **Auto / White / Black** for crisp contrast on translucent taskbars (e.g. TranslucentTB).
- **Portable mode (`portable.txt`).** Create an empty `portable.txt` next to `battray.exe` in a writable folder to keep `config.ini`, `history.ini`, `status.json`, `custom-devices.ini`, and `battray-diagnostics.txt` beside the executable instead of `%APPDATA%\BatTray`.
- **Smart fullscreen polling.** When **Quiet Mode in Fullscreen Games** is enabled, alerts are silenced and periodic HID polling automatically stretches to 5 minutes while a fullscreen game is active (PnP/wake events and manual refreshes remain instant).

When several visible devices share an icon type, the taskbar adds short labels based on their display names or a number for matching names. **Settings → Appearance → Hide Disconnected on Bar** hides confirmed disconnections from the widget while keeping them in the flyout.

Open a device card's details to pause or resume its battery queries, or open a GitHub draft with the device name and connection filled in. The full diagnostic report stays on the clipboard or in a local file until you review and share it. Supported Bluetooth earbuds show separate left, right, and case readings when available. Explicit receiver link loss is shown as disconnected, while missed reports can retain a sleeping device's last reading. Supported Fantech and Rapoo receivers can also trigger a refresh from their own HID status events.

---

## Supported Hardware

| Vendor / Protocol | Supported Devices | Interface |
| :--- | :--- | :--- |
| **Razer Mice & Headsets** | **Mice:** Viper V3 Pro (`00C1`/`00C0`), Viper V2 Pro, DeathAdder V3 Pro / HyperSpeed, Basilisk V3 Pro, Cobra Pro, Naga V2 Pro, Viper Ultimate, Orochi V2, and 25+ models · **Headsets:** Nari / Ultimate, BlackShark V2 Pro, Kraken V3 Pro, Kaira Pro, Barracuda Pro / X | Direct 90-byte USB HID Feature Report (`0x07/0x80`, `0x84`) — no Synapse required |
| **ASUS ROG / TUF Mice & Keyboards** | **Mice:** Gladius III Wireless / AimPoint, Keris Wireless / AimPoint / II Ace / Origin, Harpe Ace / Mini / II Ace, Chakram / X, Spatha X, Pugio II, Strix Impact II / III Wireless, Strix Carry, TUF M4 / Mini Wireless · **Keyboards:** ROG Azoth / Extreme / X, Strix Scope II 96 / RX TKL, Falchion / RX, Claymore II, ROG Omni Receiver (`1ACE`) | Direct HID (`0x12 0x07` / `0x12 0x01`) — no Armoury Crate required |
| **Lamzu / Pulsar / VXE / ATK / Glorious / Aula** | Lamzu (Atlantis, Thorn, Maya, Maya X), WLMouse (Beast X / Beast Max 8K), Pulsar (X2, X2H, Xlite V3, X3), VXE / VGN (R1, Mad R, Dragonfly F1), ATK (F1, X1, A9), Attack Shark (X3, X6, R1–R3, X11), Glorious (Model O / O- / D / D- Wireless), **Aula F75 / CompX `CDev3632` 2.4 GHz keyboards**, Darmoshark, Zaopin, Scyrox, Ninjutso, Incott, Hitscan | Direct CompX (`0xFF02`, `0x13 0x4A`), Aurora (`0xFFFF`), & Glorious (`0x258A`) HID |
| **SteelSeries Mice & Headsets** | **Mice:** Aerox 3 / 5 / 9 Wireless, Prime / Prime Mini Wireless, Rival 3 Wireless / Gen 2, Rival 650 Wireless · **Headsets:** Arctis Nova 7 / Gen 2 (`227E`), Nova 5, Legacy Arctis 7 / 9 / 1 | Direct HID `MI_03` (`0xD2`/`0x92`, `0xAA 0x01`, `0xB0`) — no GG required |
| **Corsair Mice & Headsets** | **Mice:** Dark Core RGB Pro / SE, Ironclaw, Harpoon, Katar Pro, Sabre RGB Pro, M65 Ultra, Nightsabre, Darkstar, Scimitar Elite, M75 Air / Wireless & Slipstream Receiver (`1BA6`) · **Headsets:** Void / Void Pro / Void Elite / HS70 (18 PIDs) | Direct Corsair Bragi (`0xFF42`, `0x08 0x02 0x0F/0x10`) & Void (`0xFFC5`) HID — no iCUE required |
| **HyperX Headsets** | Cloud II Wireless (HP & Kingston), Cloud III S Wireless, Cloud Alpha Wireless, Cloud Alpha 2 Wireless, Cloud Flight Wireless | Direct HID (`0x06/0xFF/0xBB`, `0x0C`, `0x50`, `0x21`) |
| **Logitech Wireless** | **Mice & Keyboards:** G Pro X Superlight / 2, G502 Lightspeed, G305, MX Master, MX Keys · **Headsets:** G535 (`0AC4`), G733, G435, PRO X 2 Lightspeed (Lightspeed / Bolt / Unifying) | HID++ 2.0 (`0x1004`, `0x1000`, `0x1001`) & Legacy Headset HID |
| **Endgame Gear / Finalmouse / Apple / NuPhy / Akko / Keychron / JBL / Jabra / ASTRO / Alienware** | **Mice:** Endgame Gear (`OP1w 4k`, `XM2w 4k`, `XM2we`), Finalmouse (`UltralightX` & `StarlightX` 2.4 GHz), VGN Dragonfly Turbo (`391D`), MCHOSE AX5 V2 / L7 Ultra (`5253:1020`), AJAZZ AJ-series 2.4G 8K (`AJ179APEX` on `3151:5007`), Keychron (`M2`/`M3`/`M4`/`M6`/`M7` 2.4 GHz), Apple Magic Mouse / Trackpad · **Headsets:** JBL Quantum (`350`/`360`/`610`/`800`/`810`/`910`), ASTRO A50 X / Gen 5, Jabra Link 380/390 & Evolve3 75, Alienware AW920H · **Keyboards:** Apple Magic Keyboard, NuPhy (`0x19F5`), Keychron 2.4 GHz keyboards, Akko / MonsGeek / EPOMAKER (`VID 3151` 2.4 GHz) | Direct Vendor HID (`0x3367`, `0x361D`, `0x0ECB`, `0x391D`, `0x5253`, `0x046D`, `0x0B0E`, `0x413C`, `0x05AC`/`0x004C`, `0x19F5`, `0x3151`, `0x3434`) |
| **Controllers (PlayStation / Xbox / Switch)** | Sony DualSense (`0CE6`), DualSense Edge (`0DF2`), DualShock 4 (`05C4`/`09CC`), Xbox Wireless Controller (2.4 GHz XInput & BLE GATT), Nintendo Switch Pro Controller (`057E:2009`), GameSir G7 Pro 8K / Cyclone 2 (`3537` GameSir Connect), MOJHON / BIGBIG WON (`E2B7:122C`) | Overlapped HID + XInput + BLE GATT |
| **Bluetooth Classic (HFP)** | AirPods, Galaxy Buds, Sony WH/WF series, JBL, Bose, Sennheiser, and any HFP battery-reporting audio device | Windows PnP `DEVPKEY_Bluetooth_Battery` |
| **Bluetooth LE (GATT)** | Xbox Wireless Controllers, BLE mice, Keychron & BLE keyboards, BLE earbuds | Native `bluetoothapis.dll` GATT Battery Service (`0x180F` / `0x2A19`) |

---

## Architecture & Engineering Highlights

- **Windows 11 DWM Z-Order & rustyfiles Shell/Dock Compatibility**: On Windows 11, shell flyouts (Volume, Network, Notification Center) elevate `Shell_TrayWnd` into a privileged DWM Z-order band (`ZBID`), pushing normal `HWND_TOPMOST` popups behind the taskbar. BatTray embeds its layered surface directly inside Explorer's `Shell_TrayWnd` as a `WS_CHILD | WS_EX_LAYERED` window (with automatic `TaskbarCreated` recovery), and automatically detects **[rustyfiles](https://github.com/gelenmedya/rustyfiles)** — anchoring **directly inside rustyfiles's One Bar / 3-Island Dock** (vertically centered with the side islands, next to the Right/Left island via `GetWindowRgnBox`), hiding/showing with dock auto-hide, recognizing `rustyfiles.exe` / `rustyfiles-shellguard.exe` in fullscreen checks, handling `trayhost` (`NIN_SELECT` / `WM_CONTEXTMENU`) callbacks, and shipping a `battray-x.y.z-x64.zip` package + [packaging/rustyfiles-addon.json](packaging/rustyfiles-addon.json) manifest.
- **Per-Pixel Alpha Software Compositing**: GDI text and 2×-supersampled vector device glyphs are rendered into grayscale alpha masks and composited onto a premultiplied 32-bit BGRA canvas pushed via `UpdateLayeredWindow`, achieving anti-aliased visuals on translucent taskbars.
- **Smooth Battery Fill**: Full-style widget bars ease toward new battery readings in 240 ms while percentages update immediately. Animations honor the Windows accessibility setting by default and the short-lived timer stops after the transition. Try the simulated dock and battery controls on the [website](https://mertbak.github.io/battray/#demo).
- **Interactive Flyout & Motion**: Hover over expanded battery history to inspect a real recorded sample with its percentage, UTC time and age. The flyout slides in and out over 180 ms, cards expand and collapse over 240 ms, buttons fade on hover, theme colors transition, and charging bars show a moving highlight while the device flyout is visible. Settings → Appearance → Animations offers System, On, and Off, so you can opt in even when Windows animations are disabled.
- **Non-Blocking Hardware Telemetry**: All HID/SetupAPI/BLE GATT queries execute on a dedicated background worker using overlapped async I/O (`CreateFileW` with `FILE_FLAG_OVERLAPPED`) and `HidD_FlushQueue` so the UI message loop never stalls.

---

## Quick Start

> [!TIP]
> Check **[SUPPORTED_DEVICES.md](SUPPORTED_DEVICES.md)** for the full brand & protocol matrix or open **Settings (`⚙`) → Report Device** in BatTray to prepare a support request.

### Download & Run
1. Download **`BatTray-Setup.exe`** (Windows Installer), portable **`battray.exe`**, or the **`battray-2.21.1-x64.zip`** rustyfiles add-on package from the [GitHub Releases](https://github.com/MertBak/battray/releases) page (or install via Scoop / Winget below):
   - **Scoop:** `scoop bucket add battray https://github.com/MertBak/battray` then `scoop install battray`
   - **Winget** (submitted in [microsoft/winget-pkgs#498176](https://github.com/microsoft/winget-pkgs/pull/498176)): `winget install MertBak.BatTray`
2. Double-click `battray.exe` — connected wireless devices appear directly on your taskbar and **Start with Windows** is enabled automatically on first launch.
3. Left-click the widget and press **`⚙`** (or right-click → **Settings...**) to configure taskbar position/monitor, notifications, refresh interval (`180s` default), language (`Auto / English / Türkçe / Deutsch / Español / Français / Русский / 日本語 / 한국어 / 简体中文`), **Start with Windows**, or check for updates.

### Updating BatTray

Open **Settings → System → Check for Updates**, then click **Download Update**. BatTray downloads and verifies the update, installs it and restarts. Background checks only notify you.

- **rustyfiles Add-on Store** — BatTray installs the new version alongside the existing copy, then switches the add-on’s installed version after the new copy starts.
- **Scoop** — BatTray hands the update to Scoop and relaunches from Scoop’s current installation.
- **Windows installer** — BatTray runs the verified installer silently into the existing folder.
- **Portable** — BatTray replaces the executable in place and restores the old copy if the new version fails to initialize.

If you’re running v2.11.1 or an earlier build without this button behavior, install the latest release once using your existing channel.

### Controls

Xbox readings from XInput are tied to a temporary controller slot. They display the current level. Per-device settings and history require a stable device identity.
- **Left-click** or **`Ctrl + Alt + B`**: Open / close detailed battery flyout card (click any card to pin it to the tray icon; click the device icon badge to cycle its icon type; use `↑` `↓` `✎` `✕` for quick reorder/rename/hide; click `▾` for 24h/7d charts, average charge cycle, and battery wear trend; click `⚙` for in-app Settings)
- **Middle-click**: Trigger immediate battery refresh
- **Right-click**: Open quick context menu (`Refresh`, `Settings...`, `Visible Devices`, `Check for Updates`, `Exit`)

### CLI Commands
```powershell
.\battray.exe --probe          # Scan connected devices and print live battery & timing
.\battray.exe --probe --json   # Output live device telemetry as JSON (for scripts / OBS / Stream Deck)
.\battray.exe --dump-hid       # List connected HID interfaces (VID:PID, UsagePage) for bug reports
.\battray.exe --diagnostics    # Print version, config summary, and HID collection probe results
.\battray.exe --check-update   # Check GitHub Releases for a newer BatTray version
.\battray.exe --version        # Print BatTray version
.\battray.exe --reset-config   # Reset %APPDATA%\BatTray\config.ini to defaults
.\battray.exe --help           # Show CLI usage
```

### Custom Device Profiles (`custom-devices.ini`)
Have a 2.4 GHz mouse, keyboard, or headset that isn't built in yet? Run `.\battray.exe --dump-hid` and add a profile in `%APPDATA%\BatTray\custom-devices.ini` without waiting for a new release:

```ini
[My Wireless Mouse]
vid=0x1234
pid=0x5678
usage_page=0xFF02
kind=mouse
connection=2.4g
mode=output_input       ; feature | output_input | input_report
request=00 07 00
battery_offset=5
battery_mask=0x7F
battery_max=100
charging_offset=4
charging_mask=0x01
```

---

## Building from Source

Requires **Rust 1.88+** (`x86_64-pc-windows-msvc` target) and Windows 10/11 SDK (`rc.exe` is auto-detected by `build.rs`):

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
- **SHA-256 & Signed Manifest Verification:** Every release includes `SHA256SUMS.txt` and a maintainer RSA-signed `SHA256SUMS.txt.sig` (verified automatically by the in-app updater). You can verify your downloaded binary in PowerShell:
  ```powershell
  Get-FileHash .\battray.exe -Algorithm SHA256
  ```
- **GitHub Build Provenance Attestations:** Starting with releases built after `v2.21.1`, tagged artifacts include cryptographic build provenance attestations generated on GitHub Actions. Verify with the GitHub CLI:
  ```powershell
  gh attestation verify .\battray.exe --owner MertBak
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

## Code Signing

Authenticode code signing via SignPath Foundation is planned once the project meets its community visibility requirements (the CI integration is already prepared). Until then, releases are verified via **GitHub Build Provenance Attestations**, `SHA256SUMS.txt`, and RSA-signed `SHA256SUMS.txt.sig`. See [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md), [SECURITY.md](SECURITY.md), and [CHANGELOG.md](CHANGELOG.md) for signing roles, build provenance, vulnerability reporting, release history, and privacy guarantees.

## License

Released under the [MIT License](LICENSE) © 2026 [MertBak](https://github.com/MertBak).

*BatTray is an independent open-source project and is not affiliated with, sponsored by, or endorsed by Razer, Logitech, ASUS, SteelSeries, Corsair, HyperX, WLMouse, Sony, Microsoft, or any other hardware vendor. All product and brand names are trademarks of their respective owners.*

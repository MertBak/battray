<div align="center">

<img src="docs/icon.png" alt="BatTray Icon" width="84" height="84" />

# BatTray

**Ultra-lightweight native Rust + Win32 Windows taskbar battery widget for wireless mice, keyboards, headsets, controllers, and Bluetooth devices.**

[![Release](docs/badges/release.svg)](https://github.com/MertBak/battray/releases/latest)
[![Downloads](docs/badges/downloads.svg)](https://github.com/MertBak/battray/releases)
[![CI & Release](https://github.com/MertBak/battray/actions/workflows/ci.yml/badge.svg)](https://github.com/MertBak/battray/actions/workflows/ci.yml)
[![Website](docs/badges/website.svg)](https://mertbak.github.io/battray/)
[![Rust](docs/badges/rust.svg)](https://www.rust-lang.org/)
[![Platform](docs/badges/platform.svg)](https://github.com/MertBak/battray/releases)
[![License: MIT](docs/badges/license.svg)](LICENSE)

<br />

<img src="docs/preview.png" alt="BatTray Swiss hardware instrument dark flyout, settings, light context menu, and segmented taskbar widget" width="900" />

</div>

---

## Why BatTray?

Vendor suites like Armoury Crate, Synapse, G HUB, GG, and iCUE frequently consume hundreds of megabytes of RAM and background CPU just to display battery percentages. **BatTray** communicates directly with your wireless hardware via native Win32 HID, SetupAPI, and BLE GATT APIs in a single standalone executable — **zero Electron, zero WebView2, zero runtime bloat**.

BatTray ships as a single native executable built on `windows-sys` (zero extra crates by default, MSRV 1.88). Battery polling runs in the background and responds to eligible device events. RustyFiles add-on mode supports two build flavors: the default release build measures about 1.35 MB (1,354,240 bytes locally) and follows `look.json` colors/fonts/language/taskbar theming with the Solid material; building with the optional `--features rustyfiles-glass` links the pinned RustyFiles `rf-glass` crate and `windows` 0.62 for the HyperGlass / DirectComposition window host and measures about 1.68 MB (1,684,480 bytes locally). The [CI build log](https://github.com/MertBak/battray/actions/workflows/ci.yml) reports the exact executable size for each release.

| | Vendor Suites (Synapse / G HUB / Armoury Crate / iCUE / GG) | **BatTray** |
| :--- | :--- | :--- |
| **Install / Binary Size** | `500 MB - 2 GB+` per vendor | **Single native `.exe`** (~1.35 MB default local release; ~1.68 MB with optional `rustyfiles-glass` feature; no runtime or background services) |
| **Background RAM** | `250 - 800+ MB` combined | **`~2 MB`** private RAM |
| **Idle CPU / GPU** | Background web views & updaters | **`0%`** idle CPU · **`0%`** GPU (optional add-on HyperGlass uses the GPU only while its flyout is open) |
| **Dependencies** | Electron / WebView2 / background services | **Pure Rust + `windows-sys`** by default; optional `rustyfiles-glass` feature adds pinned `rf-glass` + `windows` 0.62 (zero Electron / WebView2 / services) |
| **Device Coverage** | One vendor per app | **11+ vendors, Bluetooth HFP/BLE, controllers & custom HID** |

---

## Features

- **Taskbar Widget & Multi-Monitor:** Docked natively inside `Shell_TrayWnd` (`WS_CHILD | WS_EX_LAYERED` + `UpdateLayeredWindow`) with **Full**, **Compact**, **Percent-Only**, and **Ring / Thin Ring** styles, **Auto / White / Black** icon color tones, **Brand Colors** or **Monochrome** mode, **All Monitors** or single-monitor placement, Left/Right + fine pixel offset, **Small / Normal / Large** scale, optional pill background, hover ETA tooltips, hide sleeping/disconnected options, **Widget-Only** tray mode, pulsing critical alert (`<= 10%`), and full **[rustyfiles](https://github.com/gelenmedya/rustyfiles)** 4-edge dock compatibility.
- **Swiss Hardware Instrument Flyout & Menus:** Open with left-click or **`Ctrl + Alt + B`**. Custom anti-aliased native Win32 renderer ([DESIGN.md](DESIGN.md)) with full-bleed hairline device rows, bare vector device icons, a **20-segment discrete hardware battery meter**, underline-tab Settings, a custom right-click context menu (no legacy cascading Win32 submenus), and a themed borderless **Rename Device** dialog. Features DWM VSync-paced animations (**System / On / Off**), discharge & charging ETA, **Since Last Charge** & drain rate, and expandable **24h / 7d charts** with daily average drain, weekly charge count, and battery wear trend.
- **Smart Notifications, Game Mode & Automation:** Per-device low-battery thresholds, charge target alerts (`80%` / `90%` / `100%`), connect & charging toasts, repeating critical alerts (`<= 10%`, every 5m), custom `.wav` alert sounds, optional low-battery script/command (`{device}`, `{percent}`, `{id}`), **Quiet Mode in Fullscreen Games** (silences alerts and stretches periodic polling to 5 minutes while PnP/wake refreshes stay instant), and Bluetooth gamepad idle auto-disconnect.
- **Provider Toggles, Portable Mode & Customization:** Disable unused brand groups (**Razer, Logitech, ASUS, SteelSeries, Corsair, HyperX, Bluetooth, Gamepad**) in **Settings → System** to skip their HID/BT handles and avoid vendor-suite conflicts. Drop an empty **`portable.txt`** next to `battray.exe` to keep `config.ini`, `history.ini`, `status.json`, `custom-devices.ini`, and `battray-diagnostics.txt` in the app folder instead of `%APPDATA%\BatTray`. In standalone copies, customize Windows font families, **Auto / Dark / Light / OLED** themes, 6 accent colors, acrylic glass, and **11 UI languages** (Auto / English / Türkçe / Deutsch / Español / Français / Português / Polski / Русский / 日本語 / 한국어 / 简体中文); add-on installs follow `look.json` instead (see [RustyFiles Add-on Mode](#rustyfiles-add-on-mode)).
- **Laptop / UPS, OBS / Stream Deck JSON & Backup:** Optional built-in laptop battery (`GetSystemPowerStatus`) and USB HID Power (`0x84`) UPS support, `--probe --json` and live `status.json` export for overlays/automation, `config.ini` export/import, and safe recovery if `config.ini` cannot be read.
- **Verified Updates & Zero Telemetry:** In standalone copies, optional background update checks verify `SHA256SUMS.txt` and maintainer RSA signatures (`SHA256SUMS.txt.sig`). Opt-in **Auto-Install Updates** (off by default) installs verified updates only when the popup is closed and no fullscreen game is active.
- **RustyFiles Add-on Mode:** When installed from the [rustyfiles](https://github.com/gelenmedya/rustyfiles) Add-on store, BatTray follows RustyFiles' `look.json` live (theme, colors, accent, font, text size, language, and material including real HyperGlass via `rf-glass`) and switches to a RustyFiles-native flyout, Settings, context menu, and Rename dialog. Settings that follow RustyFiles are replaced by info rows, updates come from RustyFiles, and `--uninstall` removes BatTray's own Start-with-Windows entry and taskbar-widget registration while keeping your settings. Standalone, installer, Scoop, and portable copies keep the original BatTray interface. See [RustyFiles Add-on Mode](#rustyfiles-add-on-mode).

Turn on **Settings → Appearance → Allow dragging** to pull the widget off the taskbar and move it between displays. The floating widget stays above ordinary windows and remembers its position after a restart. Drop it on a taskbar to snap it back, or press **Esc** during a drag to cancel. Turn dragging off to lock the widget in place, or choose **Left** or **Right** to dock it again. Dragging is off by default.

By default, a fullscreen game or video hides the floating widget on that display, even when you switch focus to another monitor. Turn on **Show floating widget over fullscreen apps** in Appearance to keep it visible. This preference only applies while floating. A docked widget follows the taskbar.

With **Settings → Appearance → Monitor → All**, turn on **Match primary size** to keep the widget close to the same physical size on each display. BatTray uses the pixel density reported by each monitor and keeps the adjustment within the Small to Large range. The option is off by default. If density information is unavailable, the widget follows Windows scaling. Dragging any copy off the taskbar leaves one floating widget. Dock it again to restore the widget on all displays.

When several visible devices share an icon type, the taskbar adds short labels based on their display names or a number for matching names. Supported Bluetooth earbuds show separate left, right, and case readings when available, explicit receiver link loss shows as disconnected, and sleeping devices retain their last known reading. Supported Fantech and Rapoo receivers can also trigger refreshes from their own HID status events.

---

## RustyFiles Add-on Mode

BatTray can be installed from **[rustyfiles](https://github.com/gelenmedya/rustyfiles)**' Add-on store. Only such installs use the RustyFiles-native interface; standalone, installer, Scoop, and portable copies keep the original BatTray flyout, Settings, context menu, and Rename dialog untouched.

- **Detection:** add-on mode is enabled when BatTray runs from `<add-ons folder>\battray\<version|current>\battray.exe` with `<add-ons folder>\battray\installed.json` (the add-ons folder is named `rustyfiles-addons` or `addons`; RustyFiles also launches it with `RUSTYFILES_LOOK` pointing at `<add-ons folder>\look.json`). An explicit `RUSTYFILES_LOOK` pointing at any parseable v1 `look.json` also opts in, which is useful for testing without installing. RustyFiles has no `lock.json`; `installed.json` and `look.json` are the real markers. Standalone, installer, Scoop, and portable copies outside these layouts keep the original interface.
- **Live look following:** theme (`light` / `dark` / `black`), semantic colors with alpha, accent, font, `text_percent` (75–125%, scales the flyout, context menu, and rename dialog), language (English fallback for unsupported languages), material (`solid`, `mica`, `mica_alt`, `acrylic`, `glass`), and HyperGlass values (`frost`, `tint`, `refraction`, `saturation`, `surface`) come from `look.json` and reload while BatTray runs (checked on a 500 ms timer; minimum poll interval 400 ms). A missing, corrupt, or newer-version file keeps the last valid look; if `look.json` has no `theme`, Windows light/dark mode is followed. `--theme` and `--lang` are accepted as a startup fallback, and unknown arguments are ignored. The taskbar widget keeps its normal size (its colors, hover tooltip and font follow the look), and the tray icon and notifications do not scale.
- **Materials and HyperGlass:** `Solid` stays opaque; `Mica`, `Mica Alt`, and `Acrylic` use DWM system backdrops on Windows 11 22H2 (build 22621) or later and fall back to `Solid` on older builds; `HyperGlass` runs through RustyFiles' `rf-glass` library on a DirectComposition window while the flyout is open. While HyperGlass is starting BatTray shows a Mica base; if it fails, BatTray falls back to Acrylic or Solid; if DirectComposition is unavailable, the flyout uses a layered window with the opaque `Solid` RustyFiles palette. The `black` theme is always opaque `Solid`. Text keeps ClearType smoothing (fonts that are not installed fall back to Segoe UI); translucent views recover premultiplied alpha from the two ground passes. If the graphics device is lost, the presenter is rebuilt with rate-limited retries. `Mica`, `Mica Alt`, `Acrylic` and `Glass` require a build with `--features rustyfiles-glass`; the default build keeps the RustyFiles look colors/fonts/taskbar in the opaque Solid material.
- **RustyFiles-native surfaces:** the flyout, Settings, right-click menu, Rename Device dialog, taskbar widget, and its hover tooltip follow RustyFiles' palette, translucent washes, rounded cards, segmented tabs, switches, and accent-tinted chips (details in [DESIGN.md](DESIGN.md)). The tray icon and notifications are unchanged. A switch in Appearance → “Following RustyFiles look” turns look/style inheritance off in one click and restarts BatTray into its classic interface; the same switch appears in the classic Appearance tab to turn it back on.
- **Settings:** theme, accent, font, glass toggle, language, automatic update check/install, and the Check for Updates button are hidden in add-on mode because they follow RustyFiles. Info rows replace them ("Following RustyFiles look", "Following RustyFiles language", "Updates are delivered by RustyFiles"), and a **Material** row shows the material actually in effect. Every other setting works as usual.
- **Add-on etiquette:** on first run in add-on mode BatTray does **not** turn on Start with Windows by itself. If you already enabled it and the entry belongs to this add-on's folder, it is pointed at the installed `current\battray.exe` junction; an entry pointing at a standalone BatTray copy is left untouched. Portable add-ons without a `current` junction use their versioned executable, so re-check Start with Windows after a portable add-on update. BatTray does not promote its tray icon, makes no update network calls in add-on mode, does not self-update, and does not maintain RustyFiles' add-on folder (`installed.json`, `current` junction, old versions); updates are installed from **RustyFiles → Settings → Add-ons**.

---

## Supported Hardware

| Vendor / Protocol | Supported Devices | Interface |
| :--- | :--- | :--- |
| **Razer Mice & Headsets** | **Mice:** Viper V3 Pro (`00C1`/`00C0`), Viper V2 Pro, DeathAdder V3 Pro / HyperSpeed, Basilisk V3 Pro, Cobra Pro, Naga V2 Pro, Viper Ultimate, Orochi V2, and 25+ models · **Headsets:** Nari / Ultimate, BlackShark V2 Pro, Kraken V3 Pro, Kaira Pro, Barracuda Pro / X (incl. 2022 `0550`/`0552`) | Direct 90-byte USB HID Feature Report (`0x07/0x80`, `0x84`) & Airoha RACE bridge — no Synapse required |
| **ASUS ROG / TUF Mice & Keyboards** | **Mice:** Gladius III Wireless / AimPoint, Keris Wireless / AimPoint / II Ace / Origin, Harpe Ace / Mini / II Ace, Chakram / X, Spatha X, Pugio II, Strix Impact II / III Wireless, Strix Carry, TUF M4 / Mini Wireless · **Keyboards:** ROG Azoth / Extreme / X, Strix Scope II 96 / RX TKL, Falchion / RX, Claymore II, ROG Omni Receiver (`1ACE`) | Direct HID (`0x12 0x07` / `0x12 0x01`) — no Armoury Crate required |
| **Lamzu / Pulsar / VXE / ATK / Glorious / Aula** | Lamzu (Atlantis, Thorn, Maya, Maya X), WLMouse (Beast X / Beast Max 8K), Pulsar (X2, X2H, Xlite V3, X3), VXE / VGN (R1, Mad R, Dragonfly F1), ATK (F1, X1, A9), Attack Shark (X3, X6, R1–R3, X11), Glorious (Model O / O- / D / D- Wireless), **Aula F75 / CompX `CDev3632` 2.4 GHz keyboards**, Darmoshark, Zaopin, Scyrox, Ninjutso, Incott, Hitscan | Direct CompX (`0xFF02`, `0x13 0x4A`), Aurora (`0xFFFF`), & Glorious (`0x258A`) HID |
| **SteelSeries Mice & Headsets** | **Mice:** Aerox 3 / 5 / 9 Wireless, Prime / Prime Mini Wireless, Rival 3 Wireless / Gen 2, Rival 650 Wireless · **Headsets:** Arctis Nova Pro, Nova 7 / Gen 2 (`227E`), Nova 5, Legacy Arctis 7 / 9 / 1 | Direct HID `MI_03` (`0xD2`/`0x92`, `0xAA 0x01`, `0xB0`) — no GG required |
| **Corsair Mice & Headsets** | **Mice:** Dark Core RGB Pro / SE, Ironclaw, Harpoon, Katar Pro, Sabre RGB Pro, M65 Ultra, Nightsabre, Darkstar, Scimitar Elite, M75 Air / Wireless & Slipstream Receiver (`1BA6`) · **Headsets:** Void / Void Pro / Void Elite / HS70 (18 PIDs) | Direct Corsair Bragi (`0xFF42`, `0x08 0x02 0x0F/0x10`) & Void (`0xFFC5`) HID — no iCUE required |
| **HyperX Headsets** | Cloud II Wireless (HP & Kingston), Cloud III Wireless (`05B7`/`0FCC`/`0C9D`), Cloud III S Wireless (`02CC`/`06BE`), Cloud Alpha Wireless, Cloud Alpha 2 Wireless, Cloud Flight Wireless, Cloud Stinger 2 Wireless (`0D93`) | Direct HID (`0x06/0xFF/0xBB`, `0x66`, `0x0C`, `0x50`, `0x21`) |
| **Logitech Wireless** | **Mice & Keyboards:** G Pro X Superlight / 2, G915 X, G502 Lightspeed, G305, MX Master, MX Keys (Lightspeed / Bolt / Unifying with sleep/wake caching & `0xB5` pairing filtering) · **Headsets:** G535 (`0AC4`), G733, G735, G435, PRO X 2 Lightspeed | HID++ 1.0/2.0 (`0x1004`, `0x1000`, `0x1001`, `0xB5`) & Legacy Headset HID |
| **Endgame Gear / Finalmouse / Apple / NuPhy / Akko / Keychron / JBL / Jabra / ASTRO / Alienware** | **Mice:** Endgame Gear (`OP1w 4k`, `XM2w 4k`, `XM2we`), Finalmouse (`UltralightX` & `StarlightX` 2.4 GHz), VGN Dragonfly Turbo (`391D`), MCHOSE AX5 V2 / L7 Ultra (`5253:1020`), AJAZZ AJ-series 2.4G 8K (`AJ179APEX` on `3151:5007`), Keychron (`M2`/`M3`/`M4`/`M6`/`M7` 2.4 GHz), Apple Magic Mouse / Trackpad · **Headsets:** JBL Quantum (`350`/`360`/`610`/`800`/`810`/`910`), ASTRO A50 X / Gen 5, Jabra Link 380/390 & Evolve3 75, Alienware AW920H · **Keyboards:** Apple Magic Keyboard, NuPhy (`0x19F5`), Keychron 2.4 GHz keyboards, Akko / MonsGeek / EPOMAKER (`VID 3151` 2.4 GHz) | Direct Vendor HID (`0x3367`, `0x361D`, `0x0ECB`, `0x391D`, `0x5253`, `0x046D`, `0x0B0E`, `0x413C`, `0x05AC`/`0x004C`, `0x19F5`, `0x3151`, `0x3434`) |
| **Controllers (PlayStation / Xbox / Switch)** | Sony DualSense (`0CE6`), DualSense Edge (`0DF2`), DualShock 4 (`05C4`/`09CC`), Xbox Wireless Controller (2.4 GHz XInput & BLE GATT), Nintendo Switch Pro Controller (`057E:2009`), GameSir G7 Pro 8K / Cyclone 2 (`3537` GameSir Connect), MOJHON / BIGBIG WON (`E2B7:122C`) | Overlapped HID + XInput + BLE GATT |
| **Bluetooth Classic (HFP)** | AirPods, Galaxy Buds, Sony WH/WF series, JBL, Bose, Sennheiser, and any HFP battery-reporting audio device | Windows PnP `DEVPKEY_Bluetooth_Battery` |
| **Bluetooth LE (GATT)** | Xbox Wireless Controllers, BLE mice, Keychron & BLE keyboards, BLE earbuds | Native `bluetoothapis.dll` GATT Battery Service (`0x180F` / `0x2A19`) |

---

## Architecture & Engineering Highlights

- **Windows 11 DWM Z-Order & rustyfiles Shell/Dock Compatibility**: On Windows 11, shell flyouts (Volume, Network, Notification Center) elevate `Shell_TrayWnd` into a privileged DWM Z-order band (`ZBID`), pushing normal `HWND_TOPMOST` popups behind the taskbar. BatTray embeds its layered surface directly inside Explorer's `Shell_TrayWnd` as a `WS_CHILD | WS_EX_LAYERED` window (with automatic `TaskbarCreated` recovery), and automatically detects **[rustyfiles](https://github.com/gelenmedya/rustyfiles)** — anchoring **directly inside rustyfiles's One Bar / 3-Island Dock** (vertically centered with the side islands, next to the Right/Left island via `GetWindowRgnBox`), hiding/showing with dock auto-hide, recognizing `rustyfiles.exe` / `rustyfiles-shellguard.exe` in fullscreen checks, handling `trayhost` (`NIN_SELECT` / `WM_CONTEXTMENU`) callbacks, and shipping a `battray-x.y.z-x64.zip` package + [packaging/rustyfiles-addon.json](packaging/rustyfiles-addon.json) manifest (including `"uninstall": "--uninstall"`). When installed from the RustyFiles Add-on store, the flyout additionally follows `look.json` and RustyFiles' materials — see [RustyFiles Add-on Mode](#rustyfiles-add-on-mode).
- **Per-Pixel Alpha Software Compositing**: BatTray draws taskbar icons at 8× and text at 4× resolution, then averages the coverage of each output pixel. The resulting grayscale masks blend into the transparent taskbar without colored text fringes.
- **Smooth Battery Fill**: Full-style widget bars ease toward new battery readings in 240 ms while percentages update immediately. Animations honor the Windows accessibility setting by default and the short-lived timer stops after the transition. Try the simulated dock and battery controls on the [website](https://mertbak.github.io/battray/#demo).
- **Interactive Flyout & Motion**: Hover over expanded battery history to inspect a real recorded sample with its percentage, UTC time and age. The flyout slides in and out over 180 ms, cards expand and collapse over 240 ms, buttons fade on hover, theme colors transition, and charging bars show a moving highlight while the device flyout is visible. Settings → Appearance → Animations offers System, On, and Off, so you can opt in even when Windows animations are disabled.
- **Non-Blocking Hardware Telemetry**: All HID/SetupAPI/BLE GATT queries execute on a dedicated background worker using overlapped async I/O (`CreateFileW` with `FILE_FLAG_OVERLAPPED`) and `HidD_FlushQueue` so the UI message loop never stalls.

---

## Quick Start

> [!TIP]
> Check **[SUPPORTED_DEVICES.md](SUPPORTED_DEVICES.md)** for the full brand & protocol matrix or open **Settings → Report Device** in BatTray to prepare a support request.

### Download & Run
1. Download **`BatTray-Setup.exe`** (Windows Installer), portable **`battray.exe`**, or the **`battray-2.32.11-x64.zip`** rustyfiles add-on package from the [GitHub Releases](https://github.com/MertBak/battray/releases) page (or install via Scoop / Winget below):
   - **Scoop:** `scoop bucket add battray https://github.com/MertBak/battray` then `scoop install battray`
   - **Winget** (submitted in [microsoft/winget-pkgs#498176](https://github.com/microsoft/winget-pkgs/pull/498176)): `winget install MertBak.BatTray`
2. Double-click `battray.exe` — connected wireless devices appear directly on your taskbar and **Start with Windows** is enabled automatically on first launch (standalone copies only; add-on store installs follow RustyFiles — see [RustyFiles Add-on Mode](#rustyfiles-add-on-mode)).
3. Left-click the widget and open **Settings** (or right-click → **Settings...**) to configure taskbar position/monitor, notifications, refresh interval (`180s` default), language (`Auto / English / Türkçe / Deutsch / Español / Français / Português / Polski / Русский / 日本語 / 한국어 / 简体中文`), **Start with Windows**, or check for updates.

### Updating BatTray

**Standalone copies** (Scoop, Windows installer, portable): open **Settings → System → Check for Updates**, then click **Download Update**. BatTray downloads and verifies the update (SHA-256 + RSA manifest signature), installs it, and restarts. Background checks only notify you unless you opt into **Auto-Install Updates** in **Settings → System** (runs only when the popup is closed and no fullscreen game is active).

- **Scoop** — BatTray hands the update to Scoop and relaunches from Scoop’s current installation.
- **Windows installer** — BatTray runs the verified installer silently into the existing folder.
- **Portable** — BatTray replaces the executable in place and restores the old copy if the new version fails to initialize.

**rustyfiles Add-on Store:** add-on installs are updated by RustyFiles itself from **Settings → Add-ons** in RustyFiles. In add-on mode BatTray disables its own update checks, downloads, self-install, and add-on folder maintenance; the update controls are replaced by an info row, and `--check-update` only prints a notice.

If you’re running v2.11.1 or an earlier build without this button behavior, install the latest release once using your existing channel.

### Controls

Xbox readings from XInput are tied to a temporary controller slot. They display the current level. Per-device settings and history require a stable device identity.
- **Left-click** or **`Ctrl + Alt + B`**: Open / close detailed battery flyout card (click any card to pin it to the tray icon; **double-click a card** to rename it; click the device icon to cycle its icon type; use quick-action buttons to reorder, rename, or hide; click **Expand** for 24h/7d charts, average charge cycle, and battery wear trend; click **Settings** for in-app preferences)
- **Middle-click**: Trigger immediate battery refresh
- **Right-click**: Open the custom Swiss context menu (`Refresh`, `Settings...`, inline `Visible Devices` toggles, `Check for Updates`, `Exit`). In add-on mode the menu uses the RustyFiles card style and has no update item.

### CLI Commands
```powershell
.\battray.exe --probe          # Scan connected devices and print live battery & timing
.\battray.exe --probe --json   # Output live device telemetry as JSON (for scripts / OBS / Stream Deck)
.\battray.exe --dump-hid       # List connected HID interfaces (VID:PID, UsagePage) for bug reports
.\battray.exe --diagnostics    # Print version, config summary, and HID collection probe results
.\battray.exe --check-update   # Check GitHub Releases for a newer BatTray version (add-on mode: prints that RustyFiles manages updates, no network call)
.\battray.exe --uninstall      # Remove BatTray's Start-with-Windows and taskbar-widget registrations (keeps settings)
.\battray.exe --version        # Print BatTray version
.\battray.exe --reset-config   # Reset config.ini to defaults (portable or %APPDATA%\BatTray)
.\battray.exe --help           # Show CLI usage
```

`--uninstall` runs headless before the single-instance check, is safe to run more than once, and removes `HKCU\Software\TaskbarWidgets\v1\Widgets\mertbak.battray`. It removes `HKCU\...\Run\BatTray` and its `StartupApproved\Run` entry only when the Run value points at this BatTray copy (or, for an installed add-on, into this add-on's own folder); an entry belonging to another BatTray copy is kept. The `TaskbarWidgets\v1\Widgets\mertbak.battray` registration is shared by BatTray copies, so it is removed even when the Run entry is kept for another copy. It keeps `%APPDATA%\BatTray` settings and history and leaves the shared `HKCU\Software\TaskbarWidgets\v1\Monitors\*` measurements untouched. It exits non-zero if a matching registration could not be removed.

### Custom Device Profiles (`custom-devices.ini`)
Have a 2.4 GHz mouse, keyboard, or headset that isn't built in yet? Run `.\battray.exe --dump-hid` and add a profile in `%APPDATA%\BatTray\custom-devices.ini` without waiting for a new release. See **[CUSTOM_DEVICES.md](CUSTOM_DEVICES.md)** for the full key reference and ready-to-paste recipes.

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
; Optional frame filter (skips ACK/unrelated frames before decoding):
; match_offset=9
; match_mask=0xFF
; match_value=0x07
```

---

## Building from Source

Requires **Rust 1.88+** for default builds (`x86_64-pc-windows-msvc` target) and Windows 10/11 SDK (`rc.exe` is auto-detected by `build.rs`):

```powershell
git clone https://github.com/MertBak/battray.git
cd battray
cargo test
cargo build --release
```

The size-optimized binary is written to `target\release\battray.exe` with `windows-sys` as its only dependency. The optional RustyFiles HyperGlass/DirectComposition host is built with `cargo build --release --features rustyfiles-glass`; the pinned `rf-glass` workspace declares Rust 1.100, and the first build with that feature fetches its git dependency.

---

## Security & Windows SmartScreen

Because BatTray is a free, open-source project without a commercial code-signing certificate, Windows SmartScreen may display **"Windows protected your PC"** the first time you run a freshly downloaded `battray.exe` (click **More info → Run anyway**).

- **100% Open Source & Reproducible:** Every GitHub Release binary is compiled directly from this repository on GitHub Actions (`windows-latest`), and you can always inspect or build the code yourself with `cargo build --release`.
- **SHA-256 & Signed Manifest Verification:** Every release includes `SHA256SUMS.txt` and a maintainer RSA-signed `SHA256SUMS.txt.sig` (verified automatically by the in-app updater in standalone copies). You can verify your downloaded binary in PowerShell:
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

Contributions — especially new wireless HID battery protocols (Wooting, Turtle Beach, NZXT, and newer 2.4 GHz peripherals) — are very welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines.

## Code Signing

Authenticode code signing via SignPath Foundation is planned once the project meets its community visibility requirements (the CI integration is already prepared). Until then, releases are verified via **GitHub Build Provenance Attestations**, `SHA256SUMS.txt`, and RSA-signed `SHA256SUMS.txt.sig`. See [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md), [SECURITY.md](SECURITY.md), and [CHANGELOG.md](CHANGELOG.md) for signing roles, build provenance, vulnerability reporting, release history, and privacy guarantees.

## License

Released under the [MIT License](LICENSE) © 2026 [MertBak](https://github.com/MertBak).

*BatTray is an independent open-source project and is not affiliated with, sponsored by, or endorsed by Razer, Logitech, ASUS, SteelSeries, Corsair, HyperX, WLMouse, Sony, Microsoft, or any other hardware vendor. All product and brand names are trademarks of their respective owners.*

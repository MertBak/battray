# Supported Devices & Protocols

BatTray reads live battery percentage and charging status directly from Windows HID, SetupAPI, XInput, and Bluetooth LE GATT interfaces — **without installing vendor background suites**.

> [!NOTE]
> Many wireless brands share underlying **CompX / Telink / Yichip / HID++** chipsets, so unlisted models from supported brands often work automatically out of the box!

## 2.4 GHz Dongle & Wired USB Support

| Brand / Ecosystem | Examples & Coverage | Telemetry Method |
| :--- | :--- | :--- |
| **Razer** | Viper V2/V3 Pro, DeathAdder V3 Pro, Basilisk V3 Pro, Naga, Cobra Pro, BlackShark / Barracuda | Native Razer USB HID Feature Reports (`0x1532`) |
| **ASUS ROG** | Harpe Ace, Keris II Ace, Gladius III Wireless, Chakram, Azoth, Delta / Cetra | ASUS ROG USB HID (`0x0B05`) |
| **Logitech** | G Pro X Superlight / 2, G305, G502 X, G915, G733 / G Pro X 2, MX Master / MX Keys (Bolt/Unifying/Lightspeed) | Logitech HID++ 2.0 (`0x046D`) |
| **SteelSeries** | Aerox 3/5/9 Wireless, Rival Wireless, Arctis Nova 7 / Nova 7 Gen 2 / Pro Wireless | SteelSeries HID (`0x1038`) |
| **Corsair** | Void Pro/Elite, HS70/HS80, Virtuoso, Dark Core / Sabre / Katar / M75 Wireless | Corsair Bragi & Void HID (`0x1B1C`) |
| **HyperX** | Cloud II Wireless, Cloud III / III S, Cloud Alpha 2, Cloud Flight, Pulsefire Haste Wireless | HyperX HID (`0x03F0` / `0x0951`) |
| **Sony PlayStation** | DualSense, DualSense Edge, DualShock 4 (USB & Bluetooth) | Sony HID Input/Feature (`0x054C`) |
| **Microsoft & Nintendo** | Xbox Series / One Wireless Controllers, Nintendo Switch Pro Controller | XInput & Switch HID (`0x057E`) |
| **CompX / Nordic / Telink OEM** | Lamzu, Pulsar (X2/X3/Xlite), WLMouse (`0x36A7`), MCHOSE (`0x352D`), ATK / VXE / VGN, Ajazz, AULA (F75/F87), Attack Shark, Darmoshark, Zaopin, Scyrox, Ninjutso, Incott, Hitscan, Glorious Model O/D Wireless | CompX (`0xFF02`), Aurora (`0xFFFF`), Glorious & Telink (`0x248A`) |
| **Enthusiast Keyboards & Mice** | Keychron (Q/K Max, HE, M1–M7 mice), NuPhy (`0x19F5`), Akko / MonsGeek / EPOMAKER (`0x3151`), Endgame Gear (`0x3367`), Finalmouse ULX (`0x361D`), Apple Magic Mouse / Keyboard / Trackpad | Native Vendor HID Feature Reports |
| **System & Power** | Laptop internal batteries & USB HID UPS units (optional in Settings → System) | Win32 Power Status & HID UPS (`0x84`/`0x85`) |

---

## Bluetooth & BLE GATT Support

Any Bluetooth Classic / LE device exposing the standard **BLE Battery Service (`0x180F` / `0x2A19`)** or Windows PnP Battery property is supported automatically — including:
- **Headsets & Earbuds:** AirPods, Beats, Sony WH/WF/LinkBuds/INZONE, JBL Tune/Live/Tour/Quantum, Bose QuietComfort, Nothing Ear, Galaxy Buds, Huawei FreeBuds
- **Speakers:** JBL Flip/Charge/Go/Clip/Boombox, Marshall, Bose SoundLink, Soundcore
- **Mice, Keyboards & Gamepads:** Bluetooth mice, Keychron/NuPhy/AULA/MX Keys keyboards, Xbox/DualSense controllers

---

## My Device Isn't Showing Up — How to Request Support

You can help add support for a new device in under 30 seconds:

1. In BatTray, open **Settings (`⚙`) → Report Device** (or run `battray.exe --dump-hid` in PowerShell).
2. BatTray automatically copies a **privacy-safe HID dump** (VID, PID, UsagePage, Usage, report lengths — **zero serial numbers**) to your clipboard and opens the issue form.
3. Paste the dump into the **[New Device Support Request](https://github.com/MertBak/battray/issues/new?template=device_request.yml)** form and tell us whether the official vendor app shows the battery percentage in that connection mode.

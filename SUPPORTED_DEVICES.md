# Supported Devices & Protocols

BatTray reads live battery percentage and charging status directly from Windows HID, SetupAPI, XInput, and Bluetooth LE GATT interfaces — **without installing vendor background suites**.

> [!NOTE]
> Support can vary by receiver revision and connection mode. The ecosystem tables describe the available readers. The verification table records evidence for particular devices and modes.

## Device Verification

**BatTray hardware** means someone reported a successful read from BatTray on that model and connection. **External hardware** identifies a successful read using another implementation. **Protocol / fixture** means a reader exists and its protocol or report is covered without a successful BatTray test on that hardware. **Pending** marks a device awaiting a new result after a fix.

| Model | Connection | VID:PID or transport | Evidence |
| :--- | :--- | :--- | :--- |
| HyperX Cloud III S Wireless | 2.4 GHz dongle | `03F0:06BE` | **External hardware.** Battery read on the same receiver in [HeadsetControl #666](https://github.com/Sapd/HeadsetControl/issues/666). BatTray tests cover the reported HID collections and battery-first query. **BatTray hardware pending** after the [v2.7.5 fix](https://github.com/MertBak/battray/issues/2#issuecomment-7775959426). |
| HyperX Cloud III S Wireless | 2.4 GHz dongle | `03F0:02CC` | **External hardware.** The battery exchange was replayed on Windows in the [HeadsetControl protocol report](https://github.com/Sapd/HeadsetControl/issues/486). BatTray uses the same battery reader for both receiver revisions. |
| HyperX Cloud III Wireless | 2.4 GHz dongle | `03F0:05B7` | **Protocol / pending.** BatTray has a reader for this revision. [BatTray #1](https://github.com/MertBak/battray/issues/1) identifies the receiver and reports the original missing reading. |
| Meetion BTM010R | 2.4 GHz dongle | `05AC:024F`, `FFB5:0001` | **Protocol / pending.** [BatTray #3](https://github.com/MertBak/battray/issues/3) identifies the collection. BatTray tries a [documented status query for the same HID collection layout](https://github.com/ksanjeev284/acer-popgo-companion/blob/main/docs/PROTOCOL_MAP.md). Percentage accuracy and updates still need confirmation on Meetion hardware. |
| Nintendo Switch Pro Controller | USB HID | `057E:2009` | **Protocol / fixture.** BatTray tests the battery decoder used for USB input reports. |
| Nintendo Switch Pro Controller | Bluetooth HID | `057E:2009` | **Protocol / fixture.** BatTray uses the same battery decoder for Bluetooth input reports. |
| Sony DualSense | USB HID | `054C:0CE6` | **Protocol / fixture.** BatTray reads battery state from the DualSense USB input report. |
| Sony DualSense | Bluetooth HID | `054C:0CE6` | **Protocol / fixture.** BatTray has a separate Bluetooth input report path and a shared battery state decoder. |
| Xbox wireless controllers | Xbox Wireless / XInput | XInput battery levels | **Protocol / fixture.** BatTray exercises empty, low, medium, and full XInput level mapping. |
| Devices with BLE Battery Service | Bluetooth LE | GATT `0x180F` / `0x2A19` | **Protocol.** Coverage depends on the device exposing battery data to Windows in this connection mode. |

For a confirmation, include the BatTray version, connection mode, VID:PID if applicable, and whether the battery percentage appeared and updated. Report Bluetooth and receiver results individually when the device supports both.


## USB and 2.4 GHz Reader Coverage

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

1. In BatTray, open **Settings (⚙) → Report Device** or run `battray.exe --diagnostics` in PowerShell.
2. Report Device runs a fresh scan, copies the diagnostics, and opens the issue form. The report includes HID collection metadata, open/read/write results, and timeouts. It omits device paths, instance identifiers, and serial numbers.
3. Paste the report into the **[New Device Support Request](https://github.com/MertBak/battray/issues/new?template=device_request.yml)** form and tell us whether the official vendor app shows the battery percentage in that connection mode.

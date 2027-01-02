# Supported Devices & Protocols

BatTray reads live battery percentage and charging status directly from Windows HID, SetupAPI, XInput, and Bluetooth LE GATT interfaces — **without installing vendor background suites**.

> [!NOTE]
> Support can vary by receiver revision and connection mode. The ecosystem tables describe the available readers. The verification table records evidence for particular devices and modes.

## Device Verification

**BatTray hardware** means someone reported a successful read from BatTray on that model and connection. **External hardware** identifies a successful read using another implementation. **Protocol / fixture** means a reader exists and its protocol or report is covered without a successful BatTray test on that hardware. **Pending** marks a device awaiting a new result after a fix.

| Model | Connection | VID:PID or transport | Evidence |
| :--- | :--- | :--- | :--- |
| Logitech G733 (variant 2) | LIGHTSPEED / USB receiver | `046D:0AFE` | **BatTray hardware ([#75](https://github.com/MertBak/battray/issues/75)).** `mi_03&col02` (`0xFF43:0x0202`, 20-byte reports). Legacy HID++ feature `0x08` replies `0x0EF0` = 3824 mV (~52%), state `0x01` discharging. Shares the G633/G635/G733/G933/G935 family query with `0x0AB5` and `0x0B1F`. |
| ZhuAudio ZG4 | 2.4 GHz dongle | `3654:5055` | **BatTray hardware (#61).** `mi_04&col03` (`0xFF05:0x0001`, 64-byte output/input). Queries field `0x07`, skips ACK frame (`0xFC`), and decodes 7-bit percentage + bit-7 charging flag verified against Z HUB (`70%`, `80%`, `90%`, `100%`). |
| SteelSeries Arctis Nova Pro Wireless / Wireless X | 2.4 GHz base station | `1038:12E0/12E5/225D` | **Protocol / pending.** [#52](https://github.com/MertBak/battray/issues/52) identifies the 64-byte `FFC0:0001` collection on `MI_04`. [Status report](https://github.com/TimP4w/HaloDaemon-plugins/blob/main/steelseries_arctis/docs/protocol.md) · [Base station variants](https://github.com/elegos/Linux-Arctis-Manager/blob/develop/docs/DEVICE_DSL.md). The headset reports levels 0–8 in 12.5-point increments, displayed as whole percentages. |
| SteelSeries Arctis Nova 3X Wireless | 2.4 GHz receiver | `1038:226D` | **Protocol / pending.** [#50](https://github.com/MertBak/battray/issues/50) identifies the `MI_03` status collection. [Windows hardware observations](https://github.com/Sapd/HeadsetControl/pull/556) confirm the shared Nova 5 status layout. |
| SteelSeries Arctis Nova 4 / 4P / 4X | 2.4 GHz receiver | `1038:12F2/12F4/12F6` | **Protocol / pending.** [#58](https://github.com/MertBak/battray/issues/58) identifies the `MI_03` (`0xFFC0:0x0001`) status collection. Uses adaptive `0xB0` decoding supporting Gen-1 discrete 0–4 steps (`25/50/75/100%`), Nova 5 layout, and direct percentage firmware. |
| HyperX Cloud III S Wireless | 2.4 GHz dongle | `03F0:06BE` | **BatTray hardware (v2.12.13 and v2.12.15).** [#21](https://github.com/MertBak/battray/issues/21) confirms battery readings and headset off/on recovery without unplugging the receiver. The reporter also confirmed immediate battery detection in v2.12.15 after a Windows restart with autostart disabled, the receiver left plugged in, and the headset already powered on. **Confirmed receiver limitation (REV_4124):** [#25](https://github.com/MertBak/battray/issues/25#issuecomment-7868396072) reproduces a telemetry stall in v2.15.3 and an independent WebHID tool. The receiver still answers the link query (connected), but battery and other headset state queries time out. Restarting only the MI_03 HID interface did not recover telemetry; physically reconnecting the receiver restored it. **Reported workaround:** [#25](https://github.com/MertBak/battray/issues/25#issuecomment-8257859379) reports that enabling BIOS USB Charging / Sleep-and-Charge (keeping standby USB power on across shutdowns) prevented telemetry stalls and audio endpoint GUID resets for a full week on an HP Victus 16; the issue has also been escalated to HyperX. BatTray preserves audio endpoints and reports missing telemetry as Unknown. [Independent receiver investigation](https://github.com/Sapd/HeadsetControl/issues/486). |
| NK mouse NANO dongle | 2.4 GHz dongle | VID:PID unreported | **BatTray hardware (v2.12.13 and v2.12.15).** [#21](https://github.com/MertBak/battray/issues/21) confirms the mouse battery reading recovered after the collection-selection fix and continues to work in v2.12.15. |
| HyperX Cloud III S Wireless | 2.4 GHz dongle | `03F0:02CC` | **External hardware.** The battery exchange was replayed on Windows in the [HeadsetControl protocol report](https://github.com/Sapd/HeadsetControl/issues/486). BatTray uses the same battery reader for both receiver revisions. |
| HyperX Cloud III Wireless | 2.4 GHz dongle | `03F0:05B7` | **Protocol / pending.** BatTray has a reader for this revision. [BatTray #1](https://github.com/MertBak/battray/issues/1) identifies the receiver and reports the original missing reading. |
| Meetion BTM010R | 2.4 GHz dongle | `05AC:024F`, `FFB5:0001` | **Protocol / pending.** [BatTray #3](https://github.com/MertBak/battray/issues/3) identifies the collection. BatTray tries a [documented status query for the same HID collection layout](https://github.com/ksanjeev284/acer-popgo-companion/blob/main/docs/PROTOCOL_MAP.md). Percentage accuracy and updates still need confirmation on Meetion hardware. |
| Nintendo Switch Pro Controller | USB HID | `057E:2009` | **Protocol / fixture.** BatTray tests the battery decoder used for USB input reports. |
| Nintendo Switch Pro Controller | Bluetooth HID | `057E:2009` | **Protocol / fixture.** BatTray uses the same battery decoder for Bluetooth input reports. |
| Sony DualSense | USB HID | `054C:0CE6` | **Protocol / fixture.** BatTray reads battery state from the DualSense USB input report. |
| Sony DualSense | Bluetooth HID | `054C:0CE6` | **Protocol / fixture.** BatTray has a separate Bluetooth input report path and a shared battery state decoder. |
| Xbox wireless controllers | Xbox Wireless / XInput | XInput battery levels | **Protocol / fixture.** BatTray exercises empty, low, medium, and full XInput level mapping. |
| Devices with BLE Battery Service | Bluetooth LE | GATT `0x180F` / `0x2A19` | **Protocol.** Coverage depends on the device exposing battery data to Windows in this connection mode. |
| Apple AirPods & Beats | Bluetooth / BLE Continuity | Apple `0x004C` type `0x07` | **Protocol / fixture.** Reads left, right, and case percentages (10% steps) plus charging flags via passive WinRT BLE advertisements when connected (no pairing changes, no extra crates). |

For a confirmation, include the BatTray version, connection mode, VID:PID if applicable, and whether the battery percentage appeared and updated. Report Bluetooth and receiver results individually when the device supports both.


## USB and 2.4 GHz Reader Coverage

| Brand / Ecosystem | Examples & Coverage | Telemetry Method |
| :--- | :--- | :--- |
| **Razer** | Viper V2/V3 Pro, DeathAdder V2 X / V3 / V4 Pro, Basilisk V3 Pro / V3 X HyperSpeed, Naga, Cobra Pro, BlackWidow V3 Pro / Mini, DeathStalker V2 Pro / TKL, BlackShark (including V3 X and V3 via 2.4 GHz receiver `057A`) / Barracuda (including X 2022 `0550`/`0552`) | Native Razer USB HID Feature Reports (`0x1532`), Airoha RACE bridge & BlackShark V3 HID event reports |
| **ASUS ROG** | Harpe Ace, Keris II Ace, Gladius III Wireless, Chakram, Azoth, Delta / Cetra | ASUS ROG USB HID (`0x0B05`) |
| **Logitech** | G Pro X Superlight / 2, G305, G502 X, G915 / G915 X (sleep/wake & `0xB5` paired-slot check), G733 / G Pro X 2 / G735 (LIGHTSPEED receiver), MX Master / MX Keys (Bolt/Unifying/Lightspeed) | Logitech HID++ 2.0 (`0x046D`) |
| **SteelSeries** | Aerox 3/5/9 Wireless, Rival Wireless, Arctis Nova 3X / Nova 4 / Nova 5 / Nova 7 / Nova 7 Gen 2 / Pro Wireless | SteelSeries HID (`0x1038`) |
| **Corsair** | Void Pro/Elite, HS70/HS80, Virtuoso, Dark Core / Sabre / Katar / M75 Wireless | Corsair Bragi & Void HID (`0x1B1C`) |
| **HyperX** | Cloud II Wireless, Cloud III / III S, Cloud Alpha 2, Cloud Flight, Cloud Stinger 2 Wireless, Pulsefire Haste Wireless | HyperX HID (`0x03F0` / `0x0951`) |
| **Sony PlayStation** | DualSense, DualSense Edge, DualShock 4 (USB & Bluetooth) | Sony HID Input/Feature (`0x054C`) |
| **Microsoft & Nintendo** | Xbox Series / One Wireless Controllers, Nintendo Switch Pro Controller | XInput & Switch HID (`0x057E`) |
| **CompX / Nordic / Telink OEM** | Lamzu, Pulsar (X2/X3/Xlite), WLMouse (`0x36A7`), MCHOSE (`0x352D`), ATK / VXE / VGN, Ajazz, AULA (F75/F87), Attack Shark, Darmoshark, Zaopin, Scyrox, Ninjutso, Incott, Hitscan, Glorious Model O/D Wireless | CompX (`0xFF02`), Aurora (`0xFFFF`), Glorious & Telink (`0x248A`) |
| **Enthusiast Keyboards & Mice** | Keychron (Q/K Max, HE, M1–M7, G6 HE / TurboLink 8K mice), NuPhy (`0x19F5`), Akko / MonsGeek / EPOMAKER (`0x3151`), Endgame Gear (`0x3367`), Finalmouse ULX (`0x361D`), Apple Magic Mouse / Keyboard / Trackpad | Native Vendor HID Feature Reports |
| **System & Power** | Laptop internal batteries & USB HID UPS units (optional in Settings → System) | Win32 Power Status & HID UPS (`0x84`/`0x85`) |

---

## Bluetooth & BLE GATT Support

Any Bluetooth Classic / LE device exposing the standard **BLE Battery Service (`0x180F` / `0x2A19`)** or Windows PnP Battery property is supported automatically — including:
- **Headsets & Earbuds:** AirPods, Beats, Sony WH/WF/LinkBuds/INZONE, JBL Tune/Live/Tour/Quantum, Bose QuietComfort, Nothing Ear, Galaxy Buds, Huawei FreeBuds
- **Speakers:** JBL Flip/Charge/Go/Clip/Boombox, Marshall, Bose SoundLink, Soundcore
- **Mice, Keyboards & Gamepads:** Bluetooth mice, Keychron/NuPhy/AULA/MX Keys keyboards, Xbox/DualSense controllers

---

## Additional Device Readers

The BatTray test suite uses protocol examples to exercise report decoding and device matching. A listed adapter or cable ID identifies a supported report layout. It may be shared by several retail models. BatTray hardware verification is pending unless a separate report says otherwise. Percentages are withheld when the receiver reports an unsupported status or the report fails validation.

| Device or family | USB receiver, cable or protocol |
| :--- | :--- |
| LAMZU Maya X 8K | `373E:001E` receiver, `mi_02`, `FFFF:0000`, 65-byte feature report. The first `0x83` read waits 100 ms. BatTray uses the reported percentage directly. [Device report](https://github.com/MertBak/battray/issues/103) · [Maya X timing and fields](https://github.com/Sheroune/lamzu-battery-monitory/blob/5c6c9db98037207c89ea6bf613ff51e5e1905102/src/device.rs) |
| HyperX Cloud Stinger 2 Wireless | `03F0:0D93` receiver, `FF90:0303` collection with 20-byte reports. Battery-only query. [Device report](https://github.com/MertBak/battray/issues/49) · [Protocol reference](https://github.com/auto94/HyperX-Cloud-2-Battery-Monitor/blob/main/Cloud2BatteryMonitorUI/MainForm.cpp) |
| ZhuAudio ZG4 | `3654:5055` receiver, `mi_04&col03` (`FF05:0001`, 64-byte output/input). Field `0x07` query skipping ACK frame (`0xFC`) with 7-bit percent and bit-7 charging flag. Verified against Z HUB in [#61](https://github.com/MertBak/battray/issues/61). |
| Cooler Master MM731 / MM712 | `2516:01B7` 2.4 GHz receiver (`mi_03`, `FF0A:0001`, 33-byte reports), plus `2516:0167` (MM731) and `2516:0169` (MM712) USB cables (65-byte reports). Status query `46 81 00` → `47 81` with model byte, percent, and charging flag. Added for [#67](https://github.com/MertBak/battray/issues/67). |
| Waizowl OGM Pro V2 | `OGM 8K` receiver `1915:0728` and `OGM V2` USB cable `1915:07A0`. Checksummed status query on `mi_03`, `FF0A:0001`, 65-byte Windows reports. Charging below 100% needs confirmation. [Device report](https://github.com/MertBak/battray/issues/48) · [Owlnest](https://owlnest.waizowl.com/) · [Hardware observations](https://github.com/ferloom/Wireless-Device-Battery-Monitor/pull/1092) |
| AULA SC900 Pro | `SC900PRO` on the `093A:522C` receiver or matching `093A:622C` USB interface. Read-only `FF05:0001` input report `09` (33 bytes). The tray listens continuously on 2.4 GHz and retains the latest sample for up to 15 minutes. Bluetooth uses the level reported by Windows. [Verified reports](https://github.com/MertBak/battray/issues/47#issuecomment-7995937080) · [Report layout](https://github.com/wushuai0802/myfinder-device-battery/blob/main/docs/compatibility.md) · [Connection modes](https://github.com/livvaa/AulaToolkit) |
| Audeze Maxwell and Maxwell 2 | `3329:4B18/4B19/4B28/4B29` receivers and `4B1A/4B1E` cables. [RACE frames][maxwell] |
| AKG N9 Hybrid | `0ECB:20D9` receiver, shared RACE battery query. [Receiver coverage][batteryhub] |
| MCHOSE V9 Turbo, first-generation V9/S9/G9/X9, XIBERIA K03S, AULA A7Pro, Dark Project HS5 V2 | `3837:6009/600A/600D`, `291D:385D`, product-gated `36F9:C001`, `38A6:0001`, and `10D6:B011`. Each reply uses that model's state mapping. [Model table][batteryhub] · [K03S captures][xiberia] |
| VAXEE / ZYGEN | `3057:1002/2001/2002` receivers, `1011/1013/1014/1015` cables. [VAXEE protocol][vaxee] |
| EWEADN S7/S9 and Royal Kludge M3 | `372E:1026/1033/103D/1055/1027/1029/105E/108D/1019/102A`, with receiver link check. [MousePix protocol][mousepix] |
| Attack Shark X11 | `1D57:FA60` (2.4 GHz), `1D57:FA55` (USB). Passive 5-byte battery reports on `MI_02&COL03`; confirmed by two matching readings. Added for [#23](https://github.com/MertBak/battray/issues/23), awaiting BatTray hardware confirmation. [Protocol captures](https://github.com/daeoxide/attackshark-battery-windows/blob/main/docs/PROTOCOL.md) |
| DARKRIM SHADOW, Inphic IN10 and Machenike L7 Mix | `3654:6901`, `1D57:FA65`, `248A:FF4C/FF4E`. [DARKRIM][darkrim] · [Inphic][inphic] · [Machenike][machenike] |
| Rapoo VT7, VT3 Max Gen 2, VT9 Gen 2, Redragon M915, MonsGeek ROYUAN and EPOMAKER RT80 | `24AE:1413/1414/1417/4614/4617` (2.4 GHz receivers cache passive report `0x07` for up to 15 minutes; VT7 `1413` added for [#70](https://github.com/MertBak/battray/issues/70)), `25A7:FA07/FA08`, `3151:4011` (MonsGeek), `3151:5009` (EPOMAKER RT80, added for [#74](https://github.com/MertBak/battray/issues/74)). [Rapoo][rapoo] · [Areson][areson] · [ROYUAN][royuan] |
| MCHOSE G98 V2 | `41E4:2004` 2.4 GHz receiver (`mi_01&col01`, `FF02:0002`, 20-byte report `0x13` keyboard protocol with `0x05` wake and `0x4A` query). Added for [#71](https://github.com/MertBak/battray/issues/71), awaiting hardware confirmation. |
| NZXT Lift Elite, Pulsar PRO Dongle / ZYWOO / Feinmann | `1E71:2101/2129`, `3710:5404/5405/7401`. [Model table][batteryhub] |
| ATK Zero, VXE NearLink and ATK 8K Nano | `373B:1154/1155/1178/1216/124C/124F` on their BITMOUSE or Holtek collections. [Model table][batteryhub] |
| Wobkey Rainy75, XIBERIA K05S, MCHOSE AX5 V2 / L7 Ultra | 2.4 GHz receivers: `320F:5088`, `36F9:C001`, `5253:1020`. Added for [#22](https://github.com/MertBak/battray/issues/22) and [#41](https://github.com/MertBak/battray/issues/41), awaiting hardware confirmation. [Rainy75 capture](https://github.com/battery-hub/battery-hub/issues/407) · [MCHOSE protocol](https://github.com/OpenMouse-Project/mouse-protocol/blob/main/docs/mchose-protocol.md) |
| JBL Quantum (`350`/`360`/`610`/`800`/`810`/`910`) | 2.4 GHz receivers (`0ECB:206B/2115/205C/203E/2069/2088`). Quantum 800 (`0ECB:203E`, `mi_05&col02` `0xFF00:0x0001`) added for [#42](https://github.com/MertBak/battray/issues/42), awaiting hardware confirmation. |
| ASTRO A50 X / Gen 5, Jabra Link 380/390 & Evolve3 75, Alienware AW920H, VGN Dragonfly Turbo | `046D:0B0B/0B1C`, `0B0E` (Jabra GN), `413C:A515`, `391D`. |
| Fractal Scape, CHERRY MX 3.0S / MX-LP 2.1 and ROCCAT Kone Pro Air / Syn Max Air | `36BC:0001/2001`, `046A:00E3/00EA/01B2/01B7`, `1E7D:2C8E/2C92/3A3F`. [Model table][batteryhub] |
| HyperX Pulsefire Haste, Haste 2 / Core and Dart | `03F0:028E/048E/0AB5/0D97/0F98`, Dart receiver `0951:16E1`. [Original Haste][haste] · [Haste 2][haste2] · [Dart][dart] |
| GameSir G7 Pro / G7 Pro 8K family, Cyclone 2 and Super Nova / Tarantula Pro | GameSir Connect `FFF0:0040` status reports on the G7 Pro (`3537:100A`, `0F 0B` with `0F F2` fallback), the G7 Pro 8K editions `3537:1035/10B7/10B9/10C5-10CE/10FD/10FE` (cable and receiver), and the Cyclone 2 dongle `3537:100B`, SAPJoy `3537:100E/103E/1050` status reports, and Flydigi `37D7:2401/2501/2502` status reports. [G7 Pro 8K][halobattery-g7pro] · [GameSir SAPJoy][sapjoy] · [Flydigi][batteryhub] |
| Selected 8BitDo Ultimate / Pro / SN30 / SF30 controllers and Retro 87 | D-input reports on supported firmware, the Ultimate 2 vendor receiver (`2DC8:310B`), and Retro 87 USB/receiver (`2DC8:2028/202E`). The first-gen Ultimate 2.4G dongle (`2DC8:3106`, Model 80NA) has **no safe read-only battery path in XInput mode** — its config channel only opens after a rumble-knock mode switch. Use Bluetooth or D-input mode for a level. [Controller table][batteryhub] · [Retro 87][retro87] |
| AJAZZ AJ-series 2.4G 8K mice | The `3151:5007` and `3151:402D` receivers (AJAZZ 2.4G 8K, e.g. AJ179APEX / AM Infinity 8K; `402D` added for [#74](https://github.com/MertBak/battray/issues/74)): `FFFF:0002` feature exchange — `F7` wake poll then status report `05` (with Royuan `0xF7` fallback). [AJ-series exchange][infinity8k] |
| SONiX keyboards | Compatible `FF60:0061`, 33-byte receivers from the known AJAZZ, AULA, EPOMAKER, Royal Kludge, NuPhy, Lemokey and other VID/PID groups. Note (#57): stock AJAZZ AK820 Pro `0C45:FDFD` 2.4 GHz receivers return `00 20 01 00 00` on `MI_03` and NAK (`0F 01`) on `MI_04`, exposing no battery telemetry over 2.4 GHz — use Bluetooth mode for native Windows BLE battery reporting. Lofree Flow2 `388D:0002` requires the LF2-v1 response signature. [SONiX framing and receiver inventory][sonix] |
| Sony PULSE Explore | `054C:0ECC` PlayStation Link HID collection. BatTray displays a single level derived from the receiver's two earbud fields. [Adapter coverage][batteryhub] |
| Standard HID battery fields | Generic Device Controls Battery Strength (`06:20`) and Battery System Relative State of Charge (`85:64`), only when declared in the HID report descriptor. [HID Usage Tables][hid-spec] |
| Fantech Raigor | `1EA7:0064/0066` and matching `32C2:0064/0066` mouse receivers. A receiver can repeat its last known level. [Receiver protocol][raigor] |
| Samsung Galaxy Buds | Passive status frames over the paired earbuds' RFCOMM service. BatTray shows the lower available earbud percentage. [Device support][batteryhub] |
| Apple AirPods & Beats | Passive WinRT BLE Continuity Proximity Pairing (`0x004C` type `0x07`) advertisements showing left, right, and case percentages plus charging flags when connected. |
| Sony Headphones Connect models | Connected WH, WF, WI, MDR and LinkBuds models exposing a compatible MDR v1/v2 RFCOMM service. BatteryHub documents the protocol for this family. [Device support][batteryhub] |
| Nothing Ear / CMF Buds | NT Link RFCOMM battery command on connected earbuds. The lower available earbud is displayed. [Device support][batteryhub] |
| Android via Phone Link | Reads a recent, connected Start menu card locally. English and Japanese card formats are recognized. [Phone Link coverage][batteryhub] |

For the Keychron M5/M6 8K wired interfaces (`3434:D048/D049`), the Ultra-Link 8K receiver (`3434:D028`), the TurboLink 8K receiver (`3434:D05A`), and the wired G6 HE 8K (`3434:D09D`), BatTray validates the battery percentage, bit-7 charging flag, and sleeping state (`0x00`) in the `0xB4 0x06` 8K status report. The SteelSeries Arctis Nova 5 and 5X receivers (`1038:2232/2253`) use a separate status layout.

### BatteryHub coverage still pending

Dedicated Bluetooth protocols for Soundcore remain separate from BatTray's standard Windows Bluetooth battery support. Other outstanding examples include Sony INZONE over USB serial, GameSir Cyclone Pro over its vendor BLE service, Turtle Beach Stealth 700 Gen 3, additional Logitech and SteelSeries receiver revisions, and other model-specific keyboard and mouse protocols in BatteryHub's table. [Reference device list][batteryhub]

[batteryhub]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/README.md#supported-devices
[maxwell]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/audeze_maxwell.md
[xiberia]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/xiberia-k03s.md
[vaxee]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/vaxee.md
[mousepix]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/eweadn.md
[darkrim]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/darkrim.md
[inphic]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/inphic.md
[machenike]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/machenike.md
[rapoo]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/rapoo.md
[areson]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/areson.md
[royuan]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/royuan_2.4g_keyboard.md
[haste]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/hyperx_pulsefire_haste.md
[haste2]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/hyperx_haste_2.md
[dart]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/hyperx_pulsefire_dart.md
[halobattery-g7pro]: https://github.com/HeyOkay/HaloBattery/blob/main/docs/protocols.md#gamesir-g7-pro-8k
[sapjoy]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/gamesir_sapjoy.md
[retro87]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/docs/8bitdo_retro87.md
[infinity8k]: https://github.com/wushuai0802/myfinder-device-battery/blob/main/engine/upstream-protocols.md#am-infinity-8k-angry-miao
[sonix]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/src/drivers/sonix.cpp
[raigor]: https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/blob/2c90c5c0b35dce82df7c3b0258453d1f63767e13/src/drivers/raigor.cpp
[hid-spec]: https://usb.org/sites/default/files/hut1_2.pdf

## My Device Isn't Showing Up — How to Request Support

You can help add support for a new device in under 30 seconds:

1. In BatTray, open **Settings (⚙) → Report Device** or run `battray.exe --diagnostics` in PowerShell.
2. Report Device runs a fresh scan and opens a GitHub issue draft. For a selected device, it fills the name and connection type. The full report is copied locally or can be saved to a file. Review it before sharing. Reports omit device paths, instance identifiers, and serial numbers.
3. Review the draft before submitting it. For a report generated from the command line, paste the output into the **[New Device Support Request](https://github.com/MertBak/battray/issues/new?template=device_request.yml)** form and tell us whether the official vendor app shows the battery percentage in that connection mode.

# Custom Device Profiles (`custom-devices.ini`)

BatTray supports user-defined HID battery profiles so you can add a 2.4 GHz mouse, keyboard, or headset **without recompiling or waiting for a new release**.

## File Location

| Mode | Path |
| :--- | :--- |
| Standard (installed or standalone) | `%APPDATA%\BatTray\custom-devices.ini` |
| Portable (`portable.txt` next to `battray.exe`) | `.\custom-devices.ini` |

Built-in providers always take precedence. If BatTray later adds native support for a device you configured here, your custom entry is automatically skipped (no duplicates).

## Quick Workflow

1. Run `.\battray.exe --dump-hid` in PowerShell to find your device's `VID:PID`, `usage_page`, `usage`, and report lengths.
2. Add a `[Device Name]` section to `custom-devices.ini` using one of the recipes below.
3. Click **Refresh** in BatTray (or run `.\battray.exe --probe --json` to verify).

---

## Key Reference

| Key | Required | Description |
| :--- | :---: | :--- |
| `vid` / `pid` | Yes | USB vendor and product ID (hex `0x1234` or decimal). |
| `battery_offset` | Yes | Zero-based byte index of the battery value in the reply report. |
| `usage_page` / `usage` | Recommended | Matches a specific HID collection (e.g. `0xFF05` / `0x0001`). |
| `kind` | No | `mouse`, `keyboard`, `headset`, `gamepad`, `speaker`, `phone`, `laptop`, `ups`. |
| `connection` | No | `2.4g` (default), `usb`, or `bluetooth`. |
| `mode` | No | `output_input` (default), `feature`, or `input_report`. |
| `request` | No | Space-separated hex bytes written to request a reading (padded to `report_len`). |
| `report_len` | No | Report byte length (`2..=1024`). Defaults to the collection's descriptor length. |
| `reply_report_id` | No | Requires `reply[0]` to equal this report ID before decoding. |
| `match_offset` | No | Byte index to check before decoding (useful for skipping ACK frames). |
| `match_mask` | No | Bitmask applied at `match_offset` (default `0xFF`). |
| `match_value` | No | Expected value after masking at `match_offset`. |
| `battery_mask` | No | Bitmask applied at `battery_offset` (default `0xFF`). |
| `battery_max` | No | Full-scale raw value (default `100`; e.g. `10` scales `0..10` to `0..100%`). |
| `charging_offset` | No | Byte index holding the charging flag. |
| `charging_mask` | No | Bitmask applied at `charging_offset` (default `0x01`). |

---

## Ready-to-Paste Recipes

### 1. Multi-Frame Headset (Skip ACK Frame + Bit-7 Charging Flag)

Example pattern for receivers that send an ACK packet before the battery packet (already built in for ZhuAudio ZG4 `3654:5055` since `v2.28.0`):

```ini
[ZhuAudio ZG4 Example]
vid=0x3654
pid=0x5055
usage_page=0xFF05
usage=0x0001
kind=headset
connection=2.4g
mode=output_input
report_len=64
request=cd ee 80 00 06 00 ff 08 02 fe 07 aa
match_offset=9
match_mask=0xFF
match_value=0x07
battery_offset=10
battery_mask=0x7F
battery_max=100
charging_offset=10
charging_mask=0x80
```

### 2. Feature-Report 2.4 GHz Mouse

Typical vendor-defined `0xFF02` feature report where bit 7 of the battery byte is the charging flag:

```ini
[My Wireless Mouse]
vid=0x1234
pid=0x5678
usage_page=0xFF02
usage=0x0002
kind=mouse
connection=2.4g
mode=feature
report_len=64
request=00 07 00 00
reply_report_id=0x00
battery_offset=5
battery_mask=0x7F
battery_max=100
charging_offset=5
charging_mask=0x80
```

### 3. Keyboard Reporting 0–10 Steps

When a receiver reports levels `0..10` instead of `0..100`, set `battery_max=10` and BatTray automatically scales the percentage:

```ini
[My Wireless Keyboard]
vid=0x1234
pid=0xABCD
usage_page=0xFF00
kind=keyboard
connection=2.4g
mode=output_input
request=06 04
battery_offset=3
battery_max=10
```

### 4. Read-Only Input Report Receiver

For dongles that expose the battery level via `HidD_GetInputReport` without requiring an output command:

```ini
[My Passive Receiver]
vid=0x1234
pid=0x9001
usage_page=0xFF05
kind=mouse
connection=2.4g
mode=input_report
reply_report_id=0x09
battery_offset=1
battery_mask=0x7F
battery_max=100
charging_offset=1
charging_mask=0x80
```

---

## Share Your Working Recipe

Got a new device working? Open a **[Device Request issue](https://github.com/MertBak/battray/issues/new?template=device_request.yml)** with your working `.ini` snippet and `--dump-hid` output so it can be added as a built-in provider.

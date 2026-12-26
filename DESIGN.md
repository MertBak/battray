# BatTray Design Specification

## Design Read
BatTray is a **Swiss / Hardware Instrument** (Braun / Teenage Engineering discipline) written in pure Rust + `windows-sys` (Win32, GDI, DWM). Zero nested rounded card soup, zero cyan pill walls, zero decorative glow. Every pixel serves hardware telemetry.

## Dials
- **`ENERGY: 2`** — Calm, matte, industrial precision. High contrast typography and crisp 1px hairlines.
- **`RHYTHM: 3`** — Strict structural contrast: full-bleed `92px` active telemetry rows with a 20-segment discrete meter vs. quiet `56px` inactive rows.
- **`MOTION: 2`** — Purposeful motion only: DWM VSync flyout slide, expand/collapse, hover wash, charging sweep, and ring breath.

## Palette (95% Monochrome + 1 Signal Accent)
Both themes are first-class citizens. Active controls use **inverted monochrome ink**, never saturated pill floods.

| Token | Dark (Matte Carbon) | Light (Warm Alabaster) | OLED |
| --- | --- | --- | --- |
| Canvas (`bg`) | `#0F0F11` | `#F4F3EF` | `#050506` |
| Surface / Detail Band (`card_bg`) | `#151518` | `#ECEAE3` | `#0D0D10` |
| Hover Wash (`card_hover`) | `#1D1D21` | `#E5E3DB` | `#16161A` |
| Hairline (`divider`) | `#26262B` | `#D6D3C9` | `#1E1E24` |
| Strong Rule (`card_border`) | `#323238` | `#C7C3B7` | `#282830` |
| Primary Ink | `#F3F2EE` | `#141413` | `#F3F2EE` |
| Secondary Ink | `#9A9891` | `#595750` | `#9A9891` |
| Muted Ink | `#63625D` | `#858278` | `#63625D` |
| Meter Track (`track_bg`) | `#242429` | `#DDDAD0` | `#1E1E24` |
| Active Keycap (`pill_active_bg/fg`) | `#F3F2EE` / `#0F0F11` | `#141413` / `#F4F3EF` | `#F3F2EE` / `#050506` |
| Signal Accent (`accent`) | `#E8501A` | `#D4400E` | `#E8501A` |

Semantic battery colors are **data-only** (segments, rings, status dots — never chrome fills):
- Healthy / Full: `#22C55E` (dark) / `#16A34A` (light)
- Caution: `#EAB308` (dark) / `#CA8A04` (light)
- Low / Critical: `#EF4444` (dark) / `#DC2626` (light)

## Structural Rules
1. **No nested rounded card boxes:** Full-bleed edge-to-edge rows separated by crisp `1px` hairlines.
2. **Bare vector icons directly on canvas:** No square icon containers or pastel badge fills.
3. **20-segment discrete hardware meter:** Signature telemetry motif across popup, taskbar bar, and web demo.
4. **3px architectural keycap radius:** Option buttons, tabs, and tactile slide switches use sharp industrial geometry.
5. **Underline tabs in Settings:** Full-width 3-column tab bar with a `2px` signal accent underline beneath the active tab.
6. **Custom hardware right-click menu:** Replaces legacy Win32 cascading submenus with inline monochrome checkboxes and vector chrome icons.
7. **Monochrome active controls:** Active pills, language chips, and provider chips invert ink (`bg`/`text_primary`) — reserve International Signal Orange (`#E8501A` / `#D4400E`) for active tab underline, pinned stripe, active switch track, LED dot, and update indicator.

## Native Surfaces
- **Devices Flyout & Settings:** Full-bleed hairline rows, bare vector icons, 20-segment discrete hardware meter, underline-tab Settings.
- **Custom Right-Click Context Menu:** Modal Swiss popup with inline monochrome checkboxes (`■`/`□`) and vector chrome icons.
- **Themed Rename Device Dialog:** Borderless DWM-attributed dialog matching Matte Carbon / Warm Alabaster / OLED with `1px` input frame, inverted monochrome OK keycap, and Enter/Escape support.
- **Taskbar Widget & Hover Tooltip:** 8-segment hardware meter on the taskbar (`4px` architectural chip radius outside `rustyfiles` floating islands) and a 12-segment hover tooltip with sharp `2px` accent stripe.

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

---

## RustyFiles Add-on Mode

Everything above describes BatTray's own **Swiss Hardware Instrument** interface, which remains the interface for standalone, installer, Scoop, and portable copies. When BatTray runs as an installed RustyFiles add-on (`state.addon.is_some()` / `theme.addon`), its windows, taskbar widget and hover tooltip switch to RustyFiles' visual language; only the tray icon and notifications keep their legacy visuals. The Appearance info card carries a one-click switch (`follow_rustyfiles_look`) that opts out of look following and restarts into the classic interface. Every add-on rule sits behind `state.addon.is_some()` / `theme.addon`: `popup/palette.rs::for_addon_look` resolves an opaque `ThemeColors` from `look.json`, `for_surface` returns the legacy `for_pref` palette unless add-on mode is active, and Settings uses the separate `settings_addon.rs` view.

### Palette mapping (`src/popup/palette.rs`)

- **Ground stacking:** base ground is `#202020` dark, `#F3F3F3` light, `#000000` black. Tokens composite in order: `window.over(ground)`, `content.over(window)`, then inks/washes `.over(content)`. Text and borders are resolved over the content wash so GDI draws opaque, readable inks. Translucent materials (`Mica`, `Mica Alt`, `Acrylic`, `Glass`) are painted twice — once over black and once over white — and `combine_ground_passes` recovers per-pixel premultiplied alpha for the DirectComposition presenter. Text keeps ClearType smoothing for readability (ClearType subpixel edges are approximated in the alpha combine); look fonts that are not installed fall back to `Segoe UI` instead of an arbitrary GDI substitute. `Solid`, Black, and the layered fallback run a single opaque pass.
- **Token roles:** `bg` = `window`; `card_bg` = `content`; `card_hover` and `pill_bg` = `hover` over content; `btn_hover` and `pressed` = `pressed` over content; `card_border` = `border` over content; `divider` = `divider` over content; `text_primary/secondary/muted` = `text` / `text_secondary` / `text_tertiary` over content; `track_bg` = white 16% (dark/black) or black 16% (light) over content; `pill_active_bg` = accent 14% over content; `pill_active_fg` and `accent` = accent over content; `accent_text` = `accent_text.over(accent)`; `danger` = look `danger` over content; `card_pinned_border` and `eta_fg` = accent.
- **Opaque card palette:** context menu and rename dialog use `for_addon_card` — the same roles composited over the `card` ground (`#2C2C2C` dark, `#F9F9F9` light, `#0A0A0A` black), matching RustyFiles' own popups.
- **HyperGlass washes:** while `rf_glass` reports `Running` and the material is `glass` (not the black theme), `window`/`content` alpha are replaced by `Look::over_glass()` values derived from `glass.surface` (built-in default surface 50 → dark window alpha 0.18, content alpha 0.22; the owner's sample look uses surface 49 → 0.176 / 0.216). While HyperGlass is starting or after a failure the normal Mica/Solid washes stay (no white flash).
- **Derived helpers:** `primary_hover()` tints `accent` 28% toward white when `accent_text` is dark (toward black otherwise), `caution()`, `healthy()`, `accent_is_warm()`, and `meter_color(...)` follow the tables below.

Resolved solid values (built-in look, ±1 rounding):

| Token | Light solid | Dark solid | Black | Popup card (dark / light / black) |
| --- | --- | --- | --- | --- |
| Window (`bg`) | `#F3F3F3` | `#202020` | `#000000` | `#2C2C2C` / `#F9F9F9` / `#0A0A0A` |
| Content (`card_bg`) | `#F9F9F9` | `#1B1B1B` | `#000000` | — |
| `text_primary` | `#191919` | `#F2F2F2` | `#FFFFFF` | `#F2F2F2` over card |
| `text_secondary` | `#5F5F5F` | `#BBBBBB` | `#B8B8B8` | — |
| `text_muted` | `#898989` | `#848484` | `#808080` | — |
| `card_hover` (`pill_bg`) | `#EFEFEF` | `#282828` | `#141414` | `#383838` / `#EFEFEF` / `#1E1E1E` |
| `btn_hover` (`pressed`) | `#E8E8E8` | `#323232` | `#1F1F1F` | `#424242` / `#E8E8E8` / `#262626` |
| `card_border` | `#E8E8E8` | `#2D2D2D` | `#242424` | `#3D3D3D` / `#E6E6E6` / `#2D2D2D` |
| `divider` | `#E8E8E8` | `#2B2B2B` | `#1F1F1F` | `#3D3D3D` / `#E6E6E6` / `#2A2A2A` |
| `track_bg` | `#D1D1D1` | `#404040` | `#292929` | — |

### Battery and status colors (data, never chrome)

`battery_bar_rgb()` (legacy) is untouched. Add-on mode uses `ThemeColors::meter_color` for the meter fill, sparkline, chart line/area, and low-percentage text:

| State | Light | Dark / Black |
| --- | --- | --- |
| Healthy / Charging / Full | `accent`; warm accent → `#15803D` | `accent`; warm accent → `#4ADE80` |
| Caution (`red_pct < p < yellow_pct`) | `#B45309` | `#F59E0B` |
| Low (`p <= red_pct`) | look `danger` (`#C42B1C` stock) | look `danger` (`#FF99A4` stock) |
| Unknown percent | `text_muted` (no filled segments) | `text_muted` |

- **Warm-accent guard:** `healthy()` returns `accent` unless the accent is warm (hue < 56° or ≥ 335°, saturation ≥ 0.28); then it falls back to a fixed green so a red/orange user accent never makes a healthy battery read as a warning. Low always uses the look's own `danger` ink.
- **Interaction accent:** pinned pill, expanded chevron, switch ON, selected chip/tab borders, primary buttons, focus border, refresh arc, and the footer "bar on" dot use `accent`.
- Inactive (sleeping / disconnected / paused) rows draw no meter and use `text_muted` / `text_secondary` text.

### Shape, type, and motion

- **Radii (logical px):** cards, tab track, inputs, expanded detail card, context-menu highlight, and dialog panel `8` (window corner via DWM `DWMWCP_ROUND`); icon buttons, chips, buttons, row hover, and device-row hover `6` (checkbox `4`); meter segments `2`; pinned pill `2` (`s(2)`); scrollbar thumb `2.5`.
- **Type:** look font (validated, fallback `Segoe UI`); caption `12` normal, body/label `14` normal, label strong `14` semibold, title `20` semibold, buttons/chips `12` semibold. `text_percent` folds into the effective DPI, so the flyout, context menu, and rename dialog scale together (the component heights sum per-row scaled values, so fractional effective DPIs such as 87/93/112% stay inside their cards). The taskbar widget keeps its normal size; only its font face follows the look.
- **Motion:** unchanged timings — slide 180/150 ms, card expand 240 ms, hover fade 150 ms, charging sweep — honoring **Animations**. There is no theme cross-fade: the palette is recomputed from `look.json` on every paint while view, tab, expanded-device, and scroll state stay intact.

### Components

- **Devices flyout (`device_view.rs`):** window wash `bg`, content-wash body (`card_bg`) between a 46 px header and 42 px footer (1 px `divider` rule). Header icon buttons are 32×32 r 6 (`card_hover` fill, `card_border` border, 16 px icon; hover `btn_hover`). Rows stay 92 px active / 56 px inactive with full-bleed labels, a 20-segment meter (r 2, `track_bg` track, `meter_color` fill), sparkline, meta line, and quick-action boxes r 6 (hover `btn_hover`, Hide hover `danger`). Row hover is an r 6 box inset 8 px; the pinned marker is a 3 px `accent` pill (r 2 via `s(2)`, y ±8 px); the threshold chip uses the selected recipe when custom. The expanded **detail card** is an r 8 card (`card_hover` fill, `card_border` border) holding the 24 h/7 d range pill, a chart with 3 `divider` grid lines, 2 px `meter_color` line, 10% area fill, 1 px `text_muted` crosshair, sample dot r 3, stats row, trend dot/text, and 28 px r 6 detail buttons. The footer has updated time and a 30 px bar toggle with an `accent` / `text_muted` status dot.
- **Settings (`settings_addon.rs`):** header with a 32×32 r 6 back button, title, and version label; **segmented tabs** in an r 8 track (`card_hover` fill, `card_border` border): the active segment is filled `pill_active_bg` (accent 14%), outlined `accent`, and labelled `pill_active_fg`; idle segments are transparent and hover to `btn_hover`. Bodies use `card_bg` with r 8 group cards at x 8..w−8 (`card_hover` fill, `card_border` border; rows inset 16 px, 1 px `divider` rules). Row recipes: toggle row 36 px with a **40×20 switch** (r 10, 12 px knob; ON `accent` + `accent_text`, OFF `track_bg` + `text_secondary`, disabled `pill_bg` / `card_border` / `text_muted`), pill row 40 px, toggle+pct row 40 px, action row 40 px, expander row 36 px, style grid 76 px, monitor grid 42/76/110 px, providers block 102 px. Selected chips, tiles, and buttons use `pill_active_bg` + 1 px `accent` + `pill_active_fg`; idle controls use `pill_bg` + `card_border` + `text_primary` and hover to `btn_hover`. The 48 px footer keeps only **Report Device**.
- **Hidden rows and info rows:** theme pills, accent dots, font panel, glass toggle, language grid, auto-update / auto-install toggles, and the footer Check for Updates button are neither drawn nor registered as hit targets in add-on mode. In their place: a 68 px **info card** (16 px Info icon, 12 semibold title, 12 normal two-line body) — "Following RustyFiles look" and "Following RustyFiles language"; a 36 px **caption** "Updates are delivered by RustyFiles."; and a 36 px **Material row** showing the material actually in effect (`HyperGlass`, `Acrylic`, `Mica`, `Mica Alt`, or `Solid`, including fallbacks).
- **Context menu (`context_menu.rs`):** 256 px-wide opaque card window (`for_addon_card`, DWM rounded corner, `card_border` border, 6 px vertical padding); rows 34 px action / 32 px device / 24 px header / 11 px separator; highlight r 6 inset 4×2 px in `card_hover`; 16 px icons; 14 px labels; `Exit` always in `danger`; separators 1 px `divider` inset 16 px. Device rows carry a **12×12 r 4 checkbox**: checked = `accent` fill + `accent_text` tick, unchecked = 1 px `text_muted` border, disabled = 1 px `divider` border. Update rows are never present in add-on mode.
- **Rename dialog (`rename_dialog.rs`):** 372×142 opaque card panel (DWM `DWMWCP_ROUND` 8, `card_border` border) with no header hairline; 16 px semibold title; 32×32 r 6 close button (hover `btn_hover`); 34 px r 6 input (`pill_bg` fill, `accent` border when focused, `card_border` otherwise); 32 px r 6 buttons right-aligned: **OK** = `accent` fill with `accent_text` text and `primary_hover()` (28% tint), **Cancel** = `pill_bg` + `card_border` with `btn_hover` hover.
- **Taskbar widget and hover tooltip (`taskbar_bar.rs`, `taskbar_bar/render.rs`):** in add-on mode the pill/capsule uses the look's window+content washes, border, hover fill, text colors and accent/meter colors (with the warm-accent guard); the hover tooltip uses the look's opaque card palette, card border, text colors, accent meter and radius 8 instead of the legacy charcoal card. The opt-out switch in Settings → Appearance returns to the classic interface (`follow_rustyfiles_look=0`).
- **Unchanged in add-on mode:** tray icon, notifications, Win32 file dialogs for sound/script/backup, and `--uninstall` (no window).

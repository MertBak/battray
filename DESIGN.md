# BatTray Design Specification

## Design Read
BatTray is a **Windows-native hardware telemetry instrument** written in pure Rust + `windows-sys` (Win32, GDI, DWM). Both its website (`docs/index.html`) and its native desktop UI (popup flyout and Settings) should feel like a calm, precise system utility — quiet at rest, dense when inspecting a device, and never styled like a generic SaaS landing page.

## Dials
- **`ENERGY: 2`** — Composed utility. Low visual noise, crisp 1px structural borders, restrained contrast.
- **`RHYTHM: 3`** — Deliberate density variation. Active devices get full telemetry cards (`92px`); inactive devices (`Sleeping`, `Disconnected`, `Paused`) collapse to compact rows (`56px`). The website alternates between asymmetric split hero, hairline spec strip, split capabilities, interactive workbench, searchable directory, and flat install panels.
- **`MOTION: 2`** — Purposeful motion only. DWM VSync flyout slide, smooth card expand/collapse, hover blend, and charging progress shimmer. Respects reduced-motion / Windows animation preferences. Zero decorative floating or idle pulse loops.

## Palette (Light & Dark Parity)
Both themes are first-class citizens. Dark mode must never be forced without a full light mode equivalent.

| Token | Dark | Light | Usage |
| --- | --- | --- | --- |
| Canvas (`--bg`) | `#111318` | `#f6f7fa` | Page background / flyout backdrop |
| Surface (`--surface`) | `#191c24` | `#ffffff` | Cards, panels, recessed blocks |
| Elevated (`--elevated`) | `#212530` | `#edf0f6` | Hover state, controls, inactive chip fill |
| Border (`--border`) | `rgba(255, 255, 255, 0.09)` | `#d9dee8` | Hairlines, structural 1px outlines |
| Text Primary | `#eef1f6` | `#14171f` | Headings, device names, primary values |
| Text Secondary | `#a3acb9` | `#4b5565` | Body copy, subtitles, descriptions |
| Text Muted | `#788296` | `#6b7280` | Metadata, inactive labels, section headers |
| Accent | `#38bdf8` | `#0284c7` | Active controls, pinned stripe, charging state |

Semantic battery colors are **data-only** (never decorative):
- Healthy / Full: `#22c55e` (dark) / `#16a34a` (light)
- Caution / Moderate: `#eab308` (dark) / `#ca8a04` (light)
- Low / Critical: `#f87171` (dark) / `#dc2626` (light)

## Typography
- **UI & Prose**: `"Segoe UI Variable Text", "Segoe UI", system-ui, -apple-system, sans-serif`
- **Technical / Monospace**: `"Cascadia Code", "Consolas", ui-monospace, monospace` for USB `VID:PID` identifiers, CLI flags, release tags, and checksums.
- **Numerals**: `font-variant-numeric: tabular-nums` on all battery percentages, drain rates, and durations so values never jitter as numbers update.

## Identity Motif
A **horizontal telemetry bar** paired with a **right-aligned tabular readout** and a crisp **`3px` vertical left accent stripe** on pinned/focused items. Used consistently across the taskbar bar, native device cards, and interactive web workbench.

## Anti-Slop Ruleset
1. **No decorative radial orbs or glowing blobs (`R-01`)** — Flat tonal surfaces with clean 1px hairlines.
2. **No marketing pill badge parked above `<h1>` (`R-09`)** — Release version belongs in plain release metadata alongside download links.
3. **No uniform 6-card feature grid (`R-14`)** — Use asymmetric architectural blocks and numbered hairline-divided rows.
4. **No pill-everything chrome (`R-11`)** — Use `4px`–`10px` structural radii for cards, tags, buttons, and inputs; reserve full rounding for toggles and battery bars.
5. **No generic AI buzzwords or fabricated metrics (`R-16`, `C-5`)** — Report only verifiable measurements (`~1.16 MiB` binary, `11` languages, `0` extra crates).
6. **Full Light & Dark theme parity (`R-21`)** — Website follows `prefers-color-scheme` with a persisted manual toggle; native popup honors Windows theme, Light, Dark, OLED, and rustyfiles theme sync.
7. **Quiet native cards at rest** — Inactive devices collapse to `56px` with muted styling; secondary quick-action icons (`✕`, `↑`, `↓`, `✎`) reveal on card hover or expansion while preserving full click targets.
8. **Sectioned Settings rhythm** — Group Appearance, Notifications, and System controls under hairline-separated localized section headers instead of one flat uniform stack.

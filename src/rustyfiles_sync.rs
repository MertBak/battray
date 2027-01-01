use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::model::DeviceKind;

/// Parsed RustyFiles theme palette used to optionally align BatTray's colors and
/// font when RustyFiles is installed on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustyFilesTheme {
    pub dark: bool,
    pub font: Option<String>,
    pub window_bg: Option<(u8, u8, u8)>,
    pub surface_bg: Option<(u8, u8, u8)>,
    pub hover_bg: Option<(u8, u8, u8)>,
    pub border: Option<(u8, u8, u8)>,
    pub text_primary: Option<(u8, u8, u8)>,
    pub text_secondary: Option<(u8, u8, u8)>,
    pub text_muted: Option<(u8, u8, u8)>,
    pub accent: Option<(u8, u8, u8)>,
}

const CACHE_TTL: Duration = Duration::from_secs(3);

struct CachedTheme {
    checked_at: Instant,
    theme: Option<RustyFilesTheme>,
}

static THEME_CACHE: OnceLock<Mutex<[Option<CachedTheme>; 2]>> = OnceLock::new();

/// Load the active RustyFiles theme from `%APPDATA%\rustyfiles`, cached per light/dark
/// slot for a short TTL so 60 FPS paint and animation frames perform zero filesystem I/O.
///
/// Add-on mode never reads RustyFiles' private `settings.toml`: its appearance
/// comes from `look.json` (`addon_look`).
pub fn load_rustyfiles_theme(system_dark: bool) -> Option<RustyFilesTheme> {
    if crate::addon_look::is_addon() {
        return None;
    }
    let slot = usize::from(system_dark);
    let lock = THEME_CACHE.get_or_init(|| Mutex::new([None, None]));
    if let Ok(guard) = lock.lock()
        && let Some(entry) = guard[slot].as_ref()
        && entry.checked_at.elapsed() < CACHE_TTL
    {
        return entry.theme.clone();
    }

    let fresh = load_rustyfiles_theme_uncached(system_dark);
    if let Ok(mut guard) = lock.lock() {
        guard[slot] = Some(CachedTheme {
            checked_at: Instant::now(),
            theme: fresh.clone(),
        });
    }
    fresh
}

/// Resolve the effective UI font family. In RustyFiles add-on mode the look's
/// interface font is used (with RustyFiles' fallback family); otherwise, if the
/// user kept BatTray's default face, adopt the active RustyFiles UI font when
/// valid, or respect the user's own choice.
pub fn effective_ui_font(configured_face: &str, system_dark: bool) -> String {
    if crate::addon_look::follows_look() {
        let (look, _) = crate::addon_look::current();
        if let Some(face) = look.font.as_deref().and_then(crate::font::family_name) {
            return crate::font::resolve_available(face);
        }
        return crate::font::DEFAULT_FACE.to_owned();
    }
    let trimmed = configured_face.trim();
    if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case(crate::font::DEFAULT_FACE) {
        return trimmed.to_owned();
    }
    if let Some(rf) = load_rustyfiles_theme(system_dark)
        && let Some(face) = rf.font.as_deref().and_then(crate::font::family_name)
    {
        return crate::font::resolve_available(face);
    }
    if trimmed.is_empty() {
        crate::font::DEFAULT_FACE.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Detect earbuds / TWS / in-ear devices from their friendly name so they render
/// with a dedicated dual-earbud silhouette instead of over-ear headphones.
pub fn is_earbuds_name(name: &str, kind: DeviceKind) -> bool {
    if !matches!(kind, DeviceKind::Headset | DeviceKind::Bluetooth) {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "earbud",
        "earphone",
        "airpod",
        "buds",
        "tws",
        "wf-",
        "nothing ear",
        "freebuds",
        "in-ear",
        "open-ear",
        "soundcore liberty",
        "soundcore life p",
        "soundcore life a",
        "soundcore space a",
        "soundcore p20",
        "soundcore p30",
        "soundcore p40",
        "soundcore a20",
        "soundcore a30",
        "soundcore a40",
        "soundcore r50",
        "soundcore sport x",
        "soundcore aero",
        "soundcore vr p",
        "qcy",
        "tozo",
        "maxstar",
        "mqt",
    ];
    PATTERNS.iter().any(|p| lower.contains(p))
}

fn load_rustyfiles_theme_uncached(system_dark: bool) -> Option<RustyFilesTheme> {
    let appdata = env::var_os("APPDATA")?;
    let dir = PathBuf::from(appdata).join("rustyfiles");
    load_from_dir(&dir, system_dark)
}

fn load_from_dir(dir: &Path, system_dark: bool) -> Option<RustyFilesTheme> {
    let settings_path = dir.join("settings.toml");
    let settings = fs::read_to_string(&settings_path).ok()?;

    let theme_mode = extract_toml_root_string(&settings, "theme").unwrap_or_default();
    let dark = match theme_mode.to_ascii_lowercase().as_str() {
        "light" => false,
        "dark" => true,
        _ => system_dark,
    };

    let folder_key = if dark {
        "dark_theme_folder"
    } else {
        "light_theme_folder"
    };
    let theme_folder = extract_toml_root_string(&settings, folder_key)
        .or_else(|| extract_toml_root_string(&settings, "theme_folder"));

    let font = extract_toml_root_string(&settings, "font_family")
        .or_else(|| extract_toml_root_string(&settings, "ui_font"));

    let theme_toml = theme_folder
        .as_deref()
        .filter(|folder| is_safe_theme_folder(folder))
        .and_then(|folder| {
            let path = dir.join("themes").join(folder).join("theme.toml");
            fs::read_to_string(path).ok()
        });

    parse_theme_palette(dark, font, theme_toml.as_deref())
}

/// Validate that a theme folder name is a single normal path segment with no
/// traversal (`..`), path separators, drive prefixes, or root components.
fn is_safe_theme_folder(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('\\') {
        return false;
    }
    let mut comps = Path::new(trimmed).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

fn parse_theme_palette(
    dark: bool,
    settings_font: Option<String>,
    theme_toml: Option<&str>,
) -> Option<RustyFilesTheme> {
    let content = match theme_toml {
        Some(c) => c,
        None => {
            // Even without a custom theme.toml, honor the configured font if present.
            return settings_font.map(|f| RustyFilesTheme {
                dark,
                font: Some(f),
                window_bg: None,
                surface_bg: None,
                hover_bg: None,
                border: None,
                text_primary: None,
                text_secondary: None,
                text_muted: None,
                accent: None,
            });
        }
    };

    let colors = extract_section(content, "colors").unwrap_or(content);
    let font = extract_toml_root_string(content, "font_family")
        .or_else(|| extract_toml_root_string(content, "font"))
        .or(settings_font);

    let window_bg = first_hex(colors, &["window_bg", "background", "bg_primary", "bg"]);
    let surface_bg = first_hex(
        colors,
        &["surface_bg", "card_bg", "panel_bg", "bg_secondary"],
    );
    let hover_bg = first_hex(colors, &["hover_bg", "item_hover", "bg_hover"]);
    let border = first_hex(colors, &["border", "border_color", "divider"]);
    let text_primary = first_hex(colors, &["text_primary", "foreground", "text"]);
    let text_secondary = first_hex(colors, &["text_secondary", "text_dim"]);
    let text_muted = first_hex(colors, &["text_muted", "muted"]);
    let accent = first_hex(colors, &["accent", "accent_color", "primary"]);

    Some(RustyFilesTheme {
        dark,
        font,
        window_bg,
        surface_bg,
        hover_bg,
        border,
        text_primary,
        text_secondary,
        text_muted,
        accent,
    })
}

fn extract_section<'a>(toml: &'a str, section: &str) -> Option<&'a str> {
    let header = format!("[{section}]");
    let mut start = None;
    let mut offset = 0usize;
    for line in toml.split_inclusive('\n') {
        let trimmed = line.trim();
        if let Some(s) = start {
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                return Some(&toml[s..offset]);
            }
        } else if trimmed.eq_ignore_ascii_case(&header) {
            start = Some(offset + line.len());
        }
        offset += line.len();
    }
    start.map(|s| &toml[s..])
}

fn extract_toml_root_string(toml: &str, key: &str) -> Option<String> {
    for line in toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            break;
        }
        if let Some(value) = parse_toml_kv_string(trimmed, key) {
            return Some(value);
        }
    }
    None
}

fn extract_toml_string(toml: &str, key: &str) -> Option<String> {
    for line in toml.lines() {
        if let Some(value) = parse_toml_kv_string(line.trim(), key) {
            return Some(value);
        }
    }
    None
}

fn parse_toml_kv_string(trimmed: &str, key: &str) -> Option<String> {
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    let (k, rest) = trimmed.split_once('=')?;
    if !k.trim().eq_ignore_ascii_case(key) {
        return None;
    }
    let val = rest.trim();
    let unquoted = if let Some(inner) = val.strip_prefix('"') {
        inner.split('"').next()?
    } else if let Some(inner) = val.strip_prefix('\'') {
        inner.split('\'').next()?
    } else {
        val.split('#').next()?.trim()
    };
    let cleaned = unquoted.trim();
    (!cleaned.is_empty()).then(|| cleaned.to_owned())
}

fn first_hex(toml: &str, keys: &[&str]) -> Option<(u8, u8, u8)> {
    keys.iter()
        .find_map(|k| extract_toml_string(toml, k).and_then(|v| parse_hex_rgb(&v)))
}

fn parse_hex_rgb(s: &str) -> Option<(u8, u8, u8)> {
    let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if !hex.is_ascii() {
        return None;
    }
    let bytes = hex.as_bytes();
    if bytes.len() == 6 || bytes.len() == 8 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some((r, g, b))
    } else if bytes.len() == 3 {
        let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
        Some((r, g, b))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_theme_folder_segments() {
        assert!(is_safe_theme_folder("hyperglass"));
        assert!(is_safe_theme_folder("Catppuccin-Mocha"));
        assert!(!is_safe_theme_folder(""));
        assert!(!is_safe_theme_folder("   "));
        assert!(!is_safe_theme_folder("."));
        assert!(!is_safe_theme_folder(".."));
        assert!(!is_safe_theme_folder("../evil"));
        assert!(!is_safe_theme_folder("..\\evil"));
        assert!(!is_safe_theme_folder("a/b"));
        assert!(!is_safe_theme_folder("a\\b"));
        assert!(!is_safe_theme_folder("C:\\Windows"));
        assert!(!is_safe_theme_folder("/etc/passwd"));
    }

    #[test]
    fn parses_hex_colors_and_sections() {
        assert_eq!(parse_hex_rgb("#1e1f26"), Some((0x1e, 0x1f, 0x26)));
        assert_eq!(parse_hex_rgb("#1e1f26cc"), Some((0x1e, 0x1f, 0x26)));
        assert_eq!(parse_hex_rgb("#0f8"), Some((0x00, 0xff, 0x88)));
        assert_eq!(parse_hex_rgb("not-hex"), None);
        assert_eq!(parse_hex_rgb("#aééa"), None);

        let toml = r##"
font_family = "Inter"

[colors]
window_bg = "#12141a"
surface_bg = "#1c1f29"
accent = "#38bdf8"
text_primary = "#f4f4f7"

[other]
accent = "#ff0000"
"##;
        let parsed = parse_theme_palette(true, None, Some(toml)).unwrap();
        assert_eq!(parsed.font.as_deref(), Some("Inter"));
        assert_eq!(parsed.window_bg, Some((0x12, 0x14, 0x1a)));
        assert_eq!(parsed.surface_bg, Some((0x1c, 0x1f, 0x29)));
        assert_eq!(parsed.accent, Some((0x38, 0xbd, 0xf8)));
        assert_eq!(parsed.text_primary, Some((0xf4, 0xf4, 0xf7)));
    }

    #[test]
    fn root_toml_keys_ignore_nested_sections() {
        let settings =
            "theme = \"dark\"\n\n[terminal]\ntheme = \"light\"\nfont_family = \"Consolas\"\n";
        assert_eq!(
            extract_toml_root_string(settings, "theme").as_deref(),
            Some("dark")
        );
        assert_eq!(extract_toml_root_string(settings, "font_family"), None);
    }

    #[test]
    fn detects_earbuds_names_only_for_audio_kinds() {
        assert!(is_earbuds_name("AirPods Pro", DeviceKind::Headset));
        assert!(is_earbuds_name("Galaxy Buds2 Pro", DeviceKind::Bluetooth));
        assert!(is_earbuds_name("Sony WF-1000XM5", DeviceKind::Headset));
        assert!(is_earbuds_name(
            "Monster Maxstar MQT52",
            DeviceKind::Headset
        ));
        assert!(!is_earbuds_name("HyperX Cloud III", DeviceKind::Headset));
        assert!(!is_earbuds_name("ROG Gladius III", DeviceKind::Mouse));
        assert!(!is_earbuds_name("Earbuds Mouse", DeviceKind::Mouse));
        assert!(!is_earbuds_name("soundcore Boom 2", DeviceKind::Speaker));
        assert!(!is_earbuds_name("soundcore Boom 2", DeviceKind::Bluetooth));
        assert!(!is_earbuds_name("soundcore Space Q45", DeviceKind::Headset));
        assert!(is_earbuds_name(
            "soundcore Liberty 4 NC",
            DeviceKind::Headset
        ));
        assert!(!is_earbuds_name("AirPods Pro", DeviceKind::Speaker));
    }
}

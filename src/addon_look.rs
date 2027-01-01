//! RustyFiles add-on mode: installation detection and live `look.json` following.
//!
//! BatTray can be installed by RustyFiles from its Add-on store. In that case
//! RustyFiles unpacks the program into `<add-ons folder>\battray\<version>\`
//! with an `installed.json` beside the version folder and writes its look to
//! `<add-ons folder>\look.json` (or passes its path in `RUSTYFILES_LOOK`).
//! Only such an installation uses the RustyFiles-native look; portable,
//! installer and Scoop copies keep BatTray's own interface untouched.
//!
//! The look file format follows `docs/addons.md` in the RustyFiles repository
//! (`version` 1). The parser is a small, dependency-free JSON reader because
//! BatTray ships without a JSON or serialization crate.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};

use crate::i18n::LangPref;

/// How often the look file is checked for changes while BatTray runs.
const LOOK_POLL_INTERVAL: Duration = Duration::from_millis(400);
/// Larger look files are ignored (a normal `look.json` is under 2 KB).
const LOOK_MAX_BYTES: usize = 256 * 1024;
/// Deepest JSON nesting the parser accepts.
const JSON_MAX_DEPTH: usize = 24;

/// First Windows 11 build (22H2) with `DWMWA_SYSTEMBACKDROP_TYPE`.
pub const SYSTEM_BACKDROP_BUILD: u32 = 22621;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeKind {
    Light,
    Dark,
    Black,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Mica,
    MicaAlt,
    Acrylic,
    Solid,
    Glass,
}

impl Material {
    pub fn from_str(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "mica" => Some(Material::Mica),
            "mica_alt" => Some(Material::MicaAlt),
            "acrylic" => Some(Material::Acrylic),
            "solid" => Some(Material::Solid),
            "glass" => Some(Material::Glass),
            _ => None,
        }
    }
}

/// Straight (not premultiplied) RGBA colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn hex(s: &str) -> Option<Self> {
        let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
        match hex.len() {
            6 => Some(Self::new(byte(0)?, byte(2)?, byte(4)?, 255)),
            8 => Some(Self::new(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
            3 => {
                let nib = |at: usize| u8::from_str_radix(&hex[at..at + 1], 16).ok();
                Some(Self::new(nib(0)? * 17, nib(1)? * 17, nib(2)? * 17, 255))
            }
            _ => None,
        }
    }

    /// Source-over compositing onto an opaque background colour.
    pub fn over(self, bg: (u8, u8, u8)) -> (u8, u8, u8) {
        let a = f32::from(self.a) / 255.0;
        let mix = |c: u8, b: u8| (f32::from(c) * a + f32::from(b) * (1.0 - a)).round() as u8;
        (mix(self.r, bg.0), mix(self.g, bg.1), mix(self.b, bg.2))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookColors {
    pub window: Rgba,
    pub sidebar: Rgba,
    pub content: Rgba,
    pub card: Rgba,
    pub text: Rgba,
    pub text_secondary: Rgba,
    pub text_tertiary: Rgba,
    pub border: Rgba,
    pub divider: Rgba,
    pub accent: Rgba,
    pub accent_text: Rgba,
    pub hover: Rgba,
    pub pressed: Rgba,
    pub selection: Rgba,
    pub danger: Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlassLook {
    pub frost: u8,
    pub tint: u8,
    pub refraction: u8,
    pub saturation: u8,
    pub surface: u8,
}

impl Default for GlassLook {
    fn default() -> Self {
        // Matches rf-glass's shipped look and RustyFiles' default surface wash.
        Self {
            frost: 52,
            tint: 50,
            refraction: 67,
            saturation: 62,
            surface: 50,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub theme: ThemeKind,
    pub language: Option<String>,
    pub font: Option<String>,
    pub text_percent: u32,
    pub material: Material,
    pub glass: GlassLook,
    pub colors: LookColors,
}

impl Look {
    pub fn dark(&self) -> bool {
        !matches!(self.theme, ThemeKind::Light)
    }

    pub fn is_black(&self) -> bool {
        matches!(self.theme, ThemeKind::Black)
    }

    /// Built-in RustyFiles palette for a theme (used for missing or invalid
    /// individual fields of `look.json`, and when there is no look file).
    pub fn builtin(theme: ThemeKind) -> Self {
        let colors = match theme {
            ThemeKind::Light => LookColors {
                window: Rgba::new(0xF3, 0xF3, 0xF3, 0x4D),
                sidebar: Rgba::new(0xFF, 0xFF, 0xFF, 0x00),
                content: Rgba::new(0xFF, 0xFF, 0xFF, 0x80),
                card: Rgba::new(0xF9, 0xF9, 0xF9, 0xFF),
                text: Rgba::new(0x00, 0x00, 0x00, 0xE6),
                text_secondary: Rgba::new(0x00, 0x00, 0x00, 0x9E),
                text_tertiary: Rgba::new(0x00, 0x00, 0x00, 0x73),
                border: Rgba::new(0x00, 0x00, 0x00, 0x12),
                divider: Rgba::new(0x00, 0x00, 0x00, 0x12),
                accent: Rgba::new(0x00, 0x5F, 0xB8, 0xFF),
                accent_text: Rgba::new(0xFF, 0xFF, 0xFF, 0xFF),
                hover: Rgba::new(0x00, 0x00, 0x00, 0x0A),
                pressed: Rgba::new(0x00, 0x00, 0x00, 0x12),
                selection: Rgba::new(0x00, 0x00, 0x00, 0x0F),
                danger: Rgba::new(0xC4, 0x2B, 0x1C, 0xFF),
            },
            ThemeKind::Dark => LookColors {
                window: Rgba::new(0x20, 0x20, 0x20, 0x66),
                sidebar: Rgba::new(0x00, 0x00, 0x00, 0x00),
                content: Rgba::new(0x14, 0x14, 0x14, 0x73),
                card: Rgba::new(0x2C, 0x2C, 0x2C, 0xFF),
                text: Rgba::new(0xFF, 0xFF, 0xFF, 0xF0),
                text_secondary: Rgba::new(0xFF, 0xFF, 0xFF, 0xB3),
                text_tertiary: Rgba::new(0xFF, 0xFF, 0xFF, 0x75),
                border: Rgba::new(0xFF, 0xFF, 0xFF, 0x14),
                divider: Rgba::new(0xFF, 0xFF, 0xFF, 0x12),
                accent: Rgba::new(0x60, 0xCD, 0xFF, 0xFF),
                accent_text: Rgba::new(0x00, 0x00, 0x00, 0xE6),
                hover: Rgba::new(0xFF, 0xFF, 0xFF, 0x0F),
                pressed: Rgba::new(0xFF, 0xFF, 0xFF, 0x1A),
                selection: Rgba::new(0xFF, 0xFF, 0xFF, 0x16),
                danger: Rgba::new(0xFF, 0x99, 0xA4, 0xFF),
            },
            ThemeKind::Black => LookColors {
                window: Rgba::new(0x00, 0x00, 0x00, 0xFF),
                sidebar: Rgba::new(0x00, 0x00, 0x00, 0x00),
                content: Rgba::new(0x00, 0x00, 0x00, 0xFF),
                card: Rgba::new(0x0A, 0x0A, 0x0A, 0xFF),
                text: Rgba::new(0xFF, 0xFF, 0xFF, 0xFF),
                text_secondary: Rgba::new(0xFF, 0xFF, 0xFF, 0xB8),
                text_tertiary: Rgba::new(0xFF, 0xFF, 0xFF, 0x80),
                border: Rgba::new(0xFF, 0xFF, 0xFF, 0x24),
                divider: Rgba::new(0xFF, 0xFF, 0xFF, 0x1F),
                accent: Rgba::new(0x60, 0xCD, 0xFF, 0xFF),
                accent_text: Rgba::new(0x00, 0x00, 0x00, 0xE6),
                hover: Rgba::new(0xFF, 0xFF, 0xFF, 0x14),
                pressed: Rgba::new(0xFF, 0xFF, 0xFF, 0x1F),
                selection: Rgba::new(0xFF, 0xFF, 0xFF, 0x1C),
                danger: Rgba::new(0xFF, 0x99, 0xA4, 0xFF),
            },
        };
        Self {
            theme,
            language: None,
            font: None,
            text_percent: 100,
            material: Material::Solid,
            glass: GlassLook::default(),
            colors,
        }
    }

    /// Look with HyperGlass washes applied for a running glass engine:
    /// `window` and `content` keep their RGB but take RustyFiles' surface
    /// strength, and the sidebar wash becomes clear. Pure.
    pub fn over_glass(&self) -> Self {
        let mut out = self.clone();
        let (window_a, content_a) = glass_washes(out.dark(), out.glass.surface);
        out.colors.window.a = (window_a * 255.0).round().clamp(0.0, 255.0) as u8;
        out.colors.content.a = (content_a * 255.0).round().clamp(0.0, 255.0) as u8;
        out.colors.sidebar.a = 0;
        out
    }

    /// Parses a `look.json` document. Returns `None` for a non-object, a
    /// different `version`, or malformed JSON; unknown fields are ignored and
    /// invalid individual values fall back to the built-in palette.
    pub fn parse(text: &str, system_dark: bool) -> Option<Self> {
        if text.len() > LOOK_MAX_BYTES {
            return None;
        }
        let json = parse_json(text)?;
        let Json::Obj(fields) = &json else {
            return None;
        };
        let version = field(fields, "version").and_then(Json::as_number)?;
        if version != 1.0 {
            return None;
        }
        let theme = match field(fields, "theme").and_then(Json::as_str) {
            Some("light") => ThemeKind::Light,
            Some("dark") => ThemeKind::Dark,
            Some("black") => ThemeKind::Black,
            _ if system_dark => ThemeKind::Dark,
            _ => ThemeKind::Light,
        };
        let mut look = Self::builtin(theme);

        if let Some(Json::Obj(colors)) = field(fields, "colors") {
            let set = |name: &str, slot: &mut Rgba| {
                if let Some(value) = field(colors, name).and_then(Json::as_str)
                    && let Some(color) = Rgba::hex(value)
                {
                    *slot = color;
                }
            };
            set("window", &mut look.colors.window);
            set("sidebar", &mut look.colors.sidebar);
            set("content", &mut look.colors.content);
            set("card", &mut look.colors.card);
            set("text", &mut look.colors.text);
            set("text_secondary", &mut look.colors.text_secondary);
            set("text_tertiary", &mut look.colors.text_tertiary);
            set("border", &mut look.colors.border);
            set("divider", &mut look.colors.divider);
            set("accent", &mut look.colors.accent);
            set("accent_text", &mut look.colors.accent_text);
            set("hover", &mut look.colors.hover);
            set("pressed", &mut look.colors.pressed);
            set("selection", &mut look.colors.selection);
            set("danger", &mut look.colors.danger);
        }
        if let Some(accent) = field(fields, "accent")
            .and_then(Json::as_str)
            .and_then(Rgba::hex)
        {
            look.colors.accent = accent;
        }

        look.language = field(fields, "language")
            .and_then(Json::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());

        look.font = field(fields, "font")
            .and_then(Json::as_str)
            .and_then(crate::font::family_name)
            .map(str::to_owned);

        if let Some(percent) = field(fields, "text_percent").and_then(Json::as_number) {
            look.text_percent = percent.round().clamp(75.0, 125.0) as u32;
        }

        if let Some(material) = field(fields, "material")
            .and_then(Json::as_str)
            .and_then(Material::from_str)
        {
            look.material = material;
        }

        if let Some(Json::Obj(glass)) = field(fields, "glass") {
            let pct = |name: &str, default: u8| {
                field(glass, name)
                    .and_then(Json::as_number)
                    .map(|v| v.round().clamp(0.0, 100.0) as u8)
                    .unwrap_or(default)
            };
            look.glass = GlassLook {
                frost: pct("frost", look.glass.frost),
                tint: pct("tint", look.glass.tint),
                refraction: pct("refraction", look.glass.refraction),
                saturation: pct("saturation", look.glass.saturation),
                surface: pct("surface", look.glass.surface),
            };
        }

        if look.is_black() {
            // The Black theme is opaque black whatever the material.
            look.material = Material::Solid;
        }

        Some(look)
    }
}

/// RustyFiles' glass washes for the surface strength (0..=100): `window` and
/// `content` alpha, dark and light. Mirrors `theme::glass_washes`.
pub fn glass_washes(dark: bool, surface: u8) -> (f32, f32) {
    let ((w50, c50), (w100, c100)) = if dark {
        ((0.18, 0.22), (0.40, 0.45))
    } else {
        ((0.20, 0.35), (0.30, 0.50))
    };
    let v = f32::from(surface.min(100));
    let lerp = |a: f32, b: f32, t: f32| a * (1.0 - t) + b * t;
    if v <= 50.0 {
        let t = v / 50.0;
        (lerp(0.0, w50, t), lerp(0.0, c50, t))
    } else {
        let t = (v - 50.0) / 50.0;
        (lerp(w50, w100, t), lerp(c50, c100, t))
    }
}

/// Whether this Windows build exposes DWM system backdrops. An unknown build
/// (0) counts as capable and lets the DWM call decide.
pub fn materials_supported(build: u32) -> bool {
    build == 0 || build >= SYSTEM_BACKDROP_BUILD
}

/// Pure material decision with RustyFiles-compatible fallbacks.
pub fn effective_material(
    requested: Material,
    black_theme: bool,
    build: u32,
    glass_failed: bool,
) -> Material {
    if black_theme {
        return Material::Solid;
    }
    let supported = materials_supported(build);
    match requested {
        Material::Solid => Material::Solid,
        Material::Mica | Material::MicaAlt | Material::Acrylic => {
            if supported {
                requested
            } else {
                Material::Solid
            }
        }
        Material::Glass => {
            if !glass_failed {
                Material::Glass
            } else if supported {
                Material::Acrylic
            } else {
                Material::Solid
            }
        }
    }
}

pub fn glass_fallback(build: u32) -> Material {
    if materials_supported(build) {
        Material::Acrylic
    } else {
        Material::Solid
    }
}

/// Windows build number from the registry, read once. `0` when unavailable
/// (treated as capable; the DWM call itself decides).
pub fn windows_build() -> u32 {
    static BUILD: Mutex<Option<u32>> = Mutex::new(None);
    if let Ok(guard) = BUILD.lock()
        && let Some(build) = *guard
    {
        return build;
    }
    let build = read_windows_build().unwrap_or(0);
    if let Ok(mut guard) = BUILD.lock() {
        *guard = Some(build);
    }
    build
}

fn read_windows_build() -> Option<u32> {
    let key: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0"
        .encode_utf16()
        .collect();
    for name in ["CurrentBuildNumber", "CurrentBuild"] {
        let value: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut buf = [0u16; 32];
        let mut size = (buf.len() * 2) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status == 0 {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            if let Ok(text) = String::from_utf16(&buf[..len])
                && let Ok(build) = text.trim().parse::<u32>()
            {
                return Some(build);
            }
        }
    }
    None
}

/// An add-on installation: where `look.json` lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonLocation {
    pub look_path: PathBuf,
    pub via_env: bool,
    /// True when the executable is inside a real RustyFiles add-on layout
    /// (`<addons>\battray\<version|current>\battray.exe`), not a fallback
    /// opt-in through `RUSTYFILES_LOOK` alone.
    pub in_layout: bool,
}

fn path_file_name_eq(path: &Path, expected: &str) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(expected))
}

/// RustyFiles' `valid_version` rule: a version from the catalog may become a
/// folder name (letters, digits, `.`, `_`, `-`, at most 64 chars, no empty
/// dot-separated part).
fn is_version_dir_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && name.split('.').all(|part| !part.is_empty())
}

fn is_addons_root(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
        n.eq_ignore_ascii_case("rustyfiles-addons") || n.eq_ignore_ascii_case("addons")
    })
}

fn lexical_key(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    text.trim_end_matches('\\').to_ascii_lowercase()
}

fn same_path_lexical(a: &Path, b: &Path) -> bool {
    lexical_key(a) == lexical_key(b)
}

fn look_file(env: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let value = env?;
    if value.is_empty() {
        return None;
    }
    let path = PathBuf::from(value);
    path_file_name_eq(&path, "look.json").then_some(path)
}

/// What an `installed.json` receipt says about this add-on. A receipt that
/// parses with string `version` and `exe` but names another program or has an
/// invalid version is a valid receipt for something else (never fall through
/// to a stray `look.json`); a missing, truncated or non-object receipt is
/// tolerated only while `look.json` exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReceiptState {
    MissingOrCorrupt,
    Match,
    Mismatch,
}

fn installed_json_state(text: &str, exe_name: &str) -> ReceiptState {
    let Some(Json::Obj(fields)) = parse_json(text) else {
        return ReceiptState::MissingOrCorrupt;
    };
    let (Some(version), Some(exe)) = (
        field(&fields, "version").and_then(Json::as_str),
        field(&fields, "exe").and_then(Json::as_str),
    ) else {
        return ReceiptState::MissingOrCorrupt;
    };
    if is_version_dir_name(version) && exe.eq_ignore_ascii_case(exe_name) {
        ReceiptState::Match
    } else {
        ReceiptState::Mismatch
    }
}

/// Detects whether the running executable was installed by RustyFiles.
///
/// `look_env` is the `RUSTYFILES_LOOK` value (if any) and `exe` the running
/// executable path. RustyFiles launches an add-on with `RUSTYFILES_LOOK`
/// pointing at `<add-ons folder>\look.json`; a Start-menu, shortcut or
/// Windows-start launch has no environment and is recognized from the
/// installed layout instead: `<add-ons folder>\battray\<version|current>\battray.exe`
/// with `<add-ons folder>\battray\installed.json`. The add-ons folder itself
/// is `rustyfiles-addons` (installed RustyFiles) or `addons` (portable copy or
/// `RUSTYFILES_CONFIG_DIR`). A copy anywhere else never matches.
pub fn detect_addon(look_env: Option<&std::ffi::OsStr>, exe: &Path) -> Option<AddonLocation> {
    let env_look = look_file(look_env);
    let exe_name_ok = path_file_name_eq(exe, "battray.exe");
    let version_dir = exe.parent();
    let addon_dir = version_dir.and_then(Path::parent);
    let root = addon_dir.and_then(Path::parent);
    let folder = version_dir
        .and_then(|dir| dir.file_name())
        .and_then(|n| n.to_str());
    let version_ok = folder
        .is_some_and(|name| name.eq_ignore_ascii_case("current") || is_version_dir_name(name));
    let layout_ok = exe_name_ok
        && version_ok
        && addon_dir.is_some_and(|dir| path_file_name_eq(dir, "battray"))
        && root.is_some_and(is_addons_root);

    // 1. RustyFiles launched this process: env path and layout agree.
    if let (Some(env_path), Some(root), true) = (env_look.as_ref(), root, layout_ok)
        && env_path
            .parent()
            .is_some_and(|parent| same_path_lexical(parent, root))
    {
        return Some(AddonLocation {
            look_path: env_path.clone(),
            via_env: true,
            in_layout: true,
        });
    }

    // 2. Start-menu shortcut, autostart or the `current` junction: require
    //    the real receipt RustyFiles writes beside the version folder.
    if let (Some(addon_dir), Some(root), true) = (addon_dir, root, layout_ok) {
        let receipt = addon_dir.join("installed.json");
        let look_path = env_look
            .clone()
            .filter(|p| {
                p.parent()
                    .is_some_and(|parent| same_path_lexical(parent, root))
            })
            .unwrap_or_else(|| root.join("look.json"));
        let receipt_state = fs::read_to_string(&receipt)
            .map(|text| installed_json_state(&text, "battray.exe"))
            .unwrap_or(ReceiptState::MissingOrCorrupt);
        match receipt_state {
            ReceiptState::Match => {
                return Some(AddonLocation {
                    look_path,
                    via_env: false,
                    in_layout: true,
                });
            }
            // A transiently missing or half-written receipt is tolerated only
            // when RustyFiles' look file is already there.
            ReceiptState::MissingOrCorrupt if look_path.is_file() => {
                return Some(AddonLocation {
                    look_path,
                    via_env: false,
                    in_layout: true,
                });
            }
            // A valid receipt naming another program or an invalid version:
            // this folder is not our add-on install.
            ReceiptState::Mismatch | ReceiptState::MissingOrCorrupt => {}
        }
    }

    // 3. Future layouts: an explicit RUSTYFILES_LOOK naming a parseable v1
    //    look file is still an unambiguous opt-in.
    if let Some(env_path) = env_look
        && let Ok(text) = fs::read_to_string(&env_path)
        && Look::parse(&text, true).is_some()
    {
        return Some(AddonLocation {
            look_path: env_path,
            via_env: true,
            in_layout: false,
        });
    }

    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    Some(FileStamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

impl FileStamp {
    fn same(&self, other: &FileStamp) -> bool {
        self.modified == other.modified && self.len == other.len
    }
}

struct Live {
    addon: AddonLocation,
    look: Look,
    generation: u64,
    stamp: Option<FileStamp>,
    last_check: Instant,
    system_dark: bool,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == flag {
            return iter.next().cloned();
        }
        if let Some(rest) = arg.strip_prefix(&format!("{flag}=")) {
            return Some(rest.to_owned());
        }
    }
    None
}

/// Language preference carried by a look or a `--lang` argument. Unsupported
/// languages fall back to English, as `docs/addons.md` requires.
pub fn language_from_code(code: &str) -> LangPref {
    match LangPref::from_str(code) {
        LangPref::Auto => LangPref::En,
        pref => pref,
    }
}

/// Effective language preference for add-on mode.
pub fn addon_language() -> LangPref {
    let guard = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
        Some(live) => match live.look.language.as_deref() {
            Some(code) => language_from_code(code),
            None => LangPref::En,
        },
        None => LangPref::En,
    }
}

fn fallback_look(args: &[String], system_dark: bool) -> Look {
    let theme = match arg_value(args, "--theme").as_deref() {
        Some("light") => ThemeKind::Light,
        Some("dark") => ThemeKind::Dark,
        Some("black") => ThemeKind::Black,
        _ if system_dark => ThemeKind::Dark,
        _ => ThemeKind::Light,
    };
    let mut look = Look::builtin(theme);
    look.language = arg_value(args, "--lang").map(|v| v.trim().to_ascii_lowercase());
    look
}

/// Initializes add-on detection once at startup. Returns `true` when BatTray
/// runs as a RustyFiles add-on (look-following mode), `false` for standalone
/// installations (the original BatTray interface).
pub fn init(args: &[String]) -> bool {
    let system_dark = !crate::config::is_apps_light_theme();
    let detected = detect_addon(
        env::var_os("RUSTYFILES_LOOK").as_deref(),
        &env::current_exe().unwrap_or_default(),
    );
    let mut guard = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(addon) = detected else {
        *guard = None;
        return false;
    };
    let (look, stamp) = match fs::read_to_string(&addon.look_path) {
        Ok(text) => match Look::parse(&text, system_dark) {
            Some(parsed) => (parsed, file_stamp(&addon.look_path)),
            None => (
                fallback_look(args, system_dark),
                file_stamp(&addon.look_path),
            ),
        },
        Err(_) => (fallback_look(args, system_dark), None),
    };
    *guard = Some(Live {
        addon,
        look,
        generation: 1,
        stamp,
        last_check: Instant::now(),
        system_dark,
    });
    true
}

/// Whether BatTray is running as an installed RustyFiles add-on.
pub fn is_addon() -> bool {
    LIVE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some()
}

static FOLLOW_LOOK: AtomicBool = AtomicBool::new(true);

/// Lets the user opt out of following RustyFiles' look while keeping the
/// add-on installation and its compliance rules.
pub fn set_follow_look(follow: bool) {
    FOLLOW_LOOK.store(follow, Ordering::Relaxed);
}

/// Whether BatTray is an add-on **and** is currently following its look/style.
/// Visual code checks this; compliance code keeps checking `is_addon()`.
pub fn follows_look() -> bool {
    FOLLOW_LOOK.load(Ordering::Relaxed) && is_addon()
}

/// The active look and its generation counter. In standalone mode this is a
/// built-in default that no UI path uses.
pub fn current() -> (Look, u64) {
    let guard = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
        Some(live) => (live.look.clone(), live.generation),
        None => (Look::builtin(ThemeKind::Dark), 0),
    }
}

/// Whether the running executable is inside a real RustyFiles add-on layout
/// (installed or portable add-ons folder), as opposed to an opt-in through
/// `RUSTYFILES_LOOK` alone.
pub fn installed_layout() -> bool {
    LIVE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|live| live.addon.in_layout)
}

/// Strips a Windows verbatim prefix (`\\?\C:\...` -> `C:\...`,
/// `\\?\UNC\server\share` -> `\\server\share`) so paths written to the Run
/// key and shown in messages are ordinary Win32 paths.
pub fn plain_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// The installed add-on's own folder (`...\<add-ons root>\battray`) for the
/// running executable, with any verbatim prefix removed. `None` for standalone
/// copies and for `RUSTYFILES_LOOK`-only fallbacks outside the layout.
pub fn installed_addon_dir() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let canonical = fs::canonicalize(&exe).unwrap_or(exe);
    let addon_dir = canonical.parent()?.parent()?;
    if path_file_name_eq(addon_dir, "battray") && addon_dir.parent().is_some_and(is_addons_root) {
        Some(plain_path(addon_dir))
    } else {
        None
    }
}

/// Where a "Start with Windows" entry should point: the `current` junction of
/// an installed add-on when it exists (RustyFiles moves that junction to each
/// new version), otherwise the running executable. Portable add-ons without a
/// `current` junction therefore point at their versioned executable, which
/// RustyFiles moves on an update; this is documented in README/DESIGN.
pub fn autostart_path() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    if installed_layout()
        && let Ok(canonical) = fs::canonicalize(&exe)
        && let Some(version_dir) = canonical.parent()
        && let Some(addon_dir) = version_dir.parent()
    {
        let current = addon_dir.join("current").join("battray.exe");
        if current.is_file() {
            return Some(plain_path(&current));
        }
    }
    Some(plain_path(&exe))
}

/// Applies a successful file read to `live`: commits the stamp and system
/// theme, then parses; an invalid document keeps the previous look while the
/// new stamp is remembered so a corrupt file is not re-read every tick.
fn apply_look_text(live: &mut Live, stamp: FileStamp, text: &str, system_dark: bool) -> bool {
    live.stamp = Some(stamp);
    live.system_dark = system_dark;
    let Some(parsed) = Look::parse(text, system_dark) else {
        return false;
    };
    if parsed == live.look {
        return false;
    }
    live.look = parsed;
    live.generation = live.generation.wrapping_add(1);
    true
}

/// One unthrottled poll of `path`. The system-theme fallback is re-evaluated
/// even when the file stamp is unchanged (a look without `theme` follows the
/// Windows light/dark setting). A read failure does not commit the new stamp,
/// so the next tick retries; a valid parse failure does commit it.
fn poll_once(live: &mut Live, path: &Path, force: bool, system_dark: bool) -> bool {
    let stamp = file_stamp(path);
    let theme_changed = live.system_dark != system_dark;
    if !force && !theme_changed {
        match (&live.stamp, &stamp) {
            (Some(old), Some(new)) if old.same(new) => return false,
            (None, None) => return false,
            _ => {}
        }
    }
    let Some(stamp) = stamp else {
        // Missing file: keep the last valid look and its old stamp.
        return false;
    };
    let Ok(text) = fs::read_to_string(path) else {
        // Keep the old stamp so a transient sharing/AV error is retried.
        return false;
    };
    apply_look_text(live, stamp, &text, system_dark)
}

/// Checks the look file for changes. Cheap enough to call every frame: it only
/// touches the disk when `LOOK_POLL_INTERVAL` elapsed. Returns `true` when the
/// look changed and the UI should refresh. A missing, empty, corrupt or
/// future-version file keeps the last valid look.
pub fn poll(force: bool) -> bool {
    let mut guard = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(live) = guard.as_mut() else {
        return false;
    };
    let now = Instant::now();
    if !force && now.saturating_duration_since(live.last_check) < LOOK_POLL_INTERVAL {
        return false;
    }
    live.last_check = now;
    let system_dark = !crate::config::is_apps_light_theme();
    let path = live.addon.look_path.clone();
    poll_once(live, &path, force, system_dark)
}

/// Pure effective-DPI calculation including `text_percent` (add-on mode only).
pub fn effective_dpi_for(dpi: u32, text_percent: u32) -> u32 {
    let scale = text_percent.clamp(75, 125) as f32 / 100.0;
    ((dpi as f32) * scale).round().max(1.0) as u32
}

/// Effective UI DPI including `text_percent` (add-on mode only).
pub fn effective_dpi(dpi: u32) -> u32 {
    if !follows_look() {
        return dpi;
    }
    let guard = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
        Some(live) => effective_dpi_for(dpi, live.look.text_percent),
        None => dpi,
    }
}

/// Zero-dependency JSON reader (objects, arrays, strings, numbers, booleans,
/// null); enough for `look.json` and `installed.json`.
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    fn as_number(&self) -> Option<f64> {
        match self {
            Json::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }
}

fn field<'a>(fields: &'a [(String, Json)], name: &str) -> Option<&'a Json> {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

struct JsonReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

fn parse_json(text: &str) -> Option<Json> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = JsonReader {
        bytes: text.as_bytes(),
        at: 0,
    };
    let value = reader.value(0)?;
    reader.skip_ws();
    (reader.at == reader.bytes.len()).then_some(value)
}

impl JsonReader<'_> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.at)
            && matches!(b, b' ' | b'\t' | b'\r' | b'\n')
        {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > JSON_MAX_DEPTH {
            return None;
        }
        self.skip_ws();
        match self.peek()? {
            b'{' => self.object(depth + 1),
            b'[' => self.array(depth + 1),
            b'"' => self.string().map(Json::Str),
            b't' => self.literal("true", Json::Bool(true)),
            b'f' => self.literal("false", Json::Bool(false)),
            b'n' => self.literal("null", Json::Null),
            b'-' | b'0'..=b'9' => self.number(),
            _ => None,
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Option<Json> {
        if self.bytes.get(self.at..self.at + word.len())? == word.as_bytes() {
            self.at += word.len();
            Some(value)
        } else {
            None
        }
    }

    fn object(&mut self, depth: usize) -> Option<Json> {
        self.at += 1; // {
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Some(Json::Obj(fields));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return None;
            }
            let key = self.string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return None;
            }
            self.at += 1;
            let value = self.value(depth)?;
            fields.push((key, value));
            self.skip_ws();
            match self.peek()? {
                b',' => self.at += 1,
                b'}' => {
                    self.at += 1;
                    return Some(Json::Obj(fields));
                }
                _ => return None,
            }
        }
    }

    fn array(&mut self, depth: usize) -> Option<Json> {
        self.at += 1; // [
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Some(Json::Arr(items));
        }
        loop {
            items.push(self.value(depth)?);
            self.skip_ws();
            match self.peek()? {
                b',' => self.at += 1,
                b']' => {
                    self.at += 1;
                    return Some(Json::Arr(items));
                }
                _ => return None,
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        self.at += 1; // opening quote
        let mut out = String::new();
        loop {
            let b = self.peek()?;
            self.at += 1;
            match b {
                b'"' => return Some(out),
                b'\\' => {
                    let esc = self.peek()?;
                    self.at += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                // Surrogate pair.
                                if self.bytes.get(self.at..self.at + 2) != Some(b"\\u") {
                                    return None;
                                }
                                self.at += 2;
                                let low = self.hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return None;
                                }
                                let scalar = 0x10000
                                    + ((u32::from(code) - 0xD800) << 10)
                                    + (u32::from(low) - 0xDC00);
                                out.push(char::from_u32(scalar)?);
                            } else {
                                out.push(char::from_u32(u32::from(code))?);
                            }
                        }
                        _ => return None,
                    }
                }
                0x00..=0x1F => return None,
                _ => {
                    // Copy one UTF-8 sequence from the original bytes.
                    let start = self.at - 1;
                    let width = match b {
                        0x00..=0x7F => 1,
                        0xC0..=0xDF => 2,
                        0xE0..=0xEF => 3,
                        0xF0..=0xF7 => 4,
                        _ => return None,
                    };
                    if self.at + width - 1 > self.bytes.len() {
                        return None;
                    }
                    let end = start + width;
                    self.at = end;
                    out.push_str(std::str::from_utf8(&self.bytes[start..end]).ok()?);
                }
            }
        }
    }

    fn hex4(&mut self) -> Option<u16> {
        let mut value = 0u16;
        for _ in 0..4 {
            let b = self.peek()?;
            self.at += 1;
            let digit = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a') + 10,
                b'A'..=b'F' => u16::from(b - b'A') + 10,
                _ => return None,
            };
            value = (value << 4) | digit;
        }
        Some(value)
    }

    fn number(&mut self) -> Option<Json> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        let int_start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        if self.at == int_start {
            return None;
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            let frac_start = self.at;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.at += 1;
            }
            if self.at == frac_start {
                return None;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            let exp_start = self.at;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.at += 1;
            }
            if self.at == exp_start {
                return None;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).ok()?;
        text.parse::<f64>().ok().map(Json::Number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"{
      "version": 1,
      "theme": "dark",
      "theme_setting": "system",
      "language": "en",
      "accent": "#29F7FF",
      "font": "Segoe UI Variable Text",
      "text_percent": 100,
      "material": "glass",
      "glass": { "frost": 50, "tint": 50, "refraction": 50, "saturation": 50, "surface": 50 },
      "colors": {
        "window": "#20202066",
        "sidebar": "#00000000",
        "content": "#14141473",
        "card": "#2C2C2C",
        "text": "#FFFFFFF0",
        "text_secondary": "#FFFFFFB3",
        "text_tertiary": "#FFFFFF75",
        "border": "#FFFFFF14",
        "divider": "#FFFFFF12",
        "accent": "#5CA9E3",
        "accent_text": "#000000E6",
        "hover": "#FFFFFF0F",
        "pressed": "#FFFFFF1A",
        "selection": "#FFFFFF16",
        "danger": "#FF99A4"
      }
    }"##;

    #[test]
    fn parses_the_documented_look_file() {
        let look = Look::parse(SAMPLE, false).expect("valid look");
        assert_eq!(look.theme, ThemeKind::Dark);
        assert_eq!(look.language.as_deref(), Some("en"));
        assert_eq!(look.font.as_deref(), Some("Segoe UI Variable Text"));
        assert_eq!(look.text_percent, 100);
        assert_eq!(look.material, Material::Glass);
        assert_eq!(
            look.glass,
            GlassLook {
                frost: 50,
                tint: 50,
                refraction: 50,
                saturation: 50,
                surface: 50
            }
        );
        // Top-level accent overrides colors.accent.
        assert_eq!(look.colors.accent, Rgba::new(0x29, 0xF7, 0xFF, 0xFF));
        assert_eq!(look.colors.window, Rgba::new(0x20, 0x20, 0x20, 0x66));
        assert_eq!(look.colors.content, Rgba::new(0x14, 0x14, 0x14, 0x73));
        assert_eq!(look.colors.card, Rgba::new(0x2C, 0x2C, 0x2C, 0xFF));
        assert_eq!(look.colors.danger, Rgba::new(0xFF, 0x99, 0xA4, 0xFF));
    }

    #[test]
    fn rejects_future_versions_and_broken_json() {
        assert!(Look::parse(r##"{"version":2,"theme":"dark"}"##, true).is_none());
        assert!(Look::parse(r##"{"theme":"dark"}"##, true).is_none());
        assert!(Look::parse("", true).is_none());
        assert!(Look::parse("{", true).is_none());
        assert!(Look::parse("[]", true).is_none());
        assert!(Look::parse(r##"{"version":1,"theme":"dark"}"##, true).is_some());
    }

    #[test]
    fn glass_null_keeps_defaults_and_partial_glass_overrides_clamp() {
        let null =
            Look::parse(r##"{"version":1,"material":"glass","glass":null}"##, false).unwrap();
        assert_eq!(null.material, Material::Glass);
        assert_eq!(null.glass, GlassLook::default());
        let partial = Look::parse(
            r##"{"version":1,"material":"glass","glass":{"frost":150,"tint":-20,"refraction":54}}"##,
            false,
        )
        .unwrap();
        assert_eq!(partial.glass.frost, 100);
        assert_eq!(partial.glass.tint, 0);
        assert_eq!(partial.glass.refraction, 54);
        assert_eq!(partial.glass.saturation, GlassLook::default().saturation);
        assert_eq!(partial.glass.surface, GlassLook::default().surface);
    }

    #[test]
    fn invalid_fields_fall_back_to_builtin_palette_values() {
        let look = Look::parse(
            r##"{"version":1,"theme":"light","accent":"not-a-colour","font":"","text_percent":500,"material":"sparkle","colors":{"window":"#112233","text":"zzz"}}"##,
            true,
        )
        .expect("partial look still parses");
        assert_eq!(look.theme, ThemeKind::Light);
        assert_eq!(look.material, Material::Solid);
        assert_eq!(look.text_percent, 125);
        assert_eq!(look.font, None);
        let default = Look::builtin(ThemeKind::Light);
        assert_eq!(look.colors.window, Rgba::new(0x11, 0x22, 0x33, 0xFF));
        assert_eq!(look.colors.accent, default.colors.accent);
        assert_eq!(look.colors.text, default.colors.text);
        assert_eq!(look.colors.card, default.colors.card);
    }

    #[test]
    fn black_theme_forces_solid_material() {
        let look = Look::parse(
            r##"{"version":1,"theme":"black","material":"glass","colors":{"window":"#000000"}}"##,
            false,
        )
        .unwrap();
        assert_eq!(look.theme, ThemeKind::Black);
        assert_eq!(look.material, Material::Solid);
        assert!(look.is_black());
        assert!(look.dark());
    }

    #[test]
    fn missing_theme_uses_system_theme() {
        let dark = Look::parse(r##"{"version":1}"##, true).unwrap();
        let light = Look::parse(r##"{"version":1}"##, false).unwrap();
        assert_eq!(dark.theme, ThemeKind::Dark);
        assert_eq!(light.theme, ThemeKind::Light);
        assert_eq!(dark.material, Material::Solid);
        assert_eq!(light.text_percent, 100);
    }

    #[test]
    fn hex_colours_parse_all_documented_forms() {
        assert_eq!(
            Rgba::hex("#1e1f26"),
            Some(Rgba::new(0x1E, 0x1F, 0x26, 0xFF))
        );
        assert_eq!(
            Rgba::hex("#1e1f26cc"),
            Some(Rgba::new(0x1E, 0x1F, 0x26, 0xCC))
        );
        assert_eq!(Rgba::hex("#0f8"), Some(Rgba::new(0x00, 0xFF, 0x88, 0xFF)));
        assert_eq!(Rgba::hex("not-hex"), None);
        assert_eq!(Rgba::hex("#aééa"), None);
    }

    #[test]
    fn glass_washes_match_rustyfiles_numbers() {
        assert_eq!(glass_washes(true, 0), (0.0, 0.0));
        let (w, c) = glass_washes(true, 50);
        assert!((w - 0.18).abs() < 1e-6 && (c - 0.22).abs() < 1e-6);
        let (w, c) = glass_washes(true, 100);
        assert!((w - 0.40).abs() < 1e-6 && (c - 0.45).abs() < 1e-6);
        let (w, c) = glass_washes(false, 50);
        assert!((w - 0.20).abs() < 1e-6 && (c - 0.35).abs() < 1e-6);
        let (w, c) = glass_washes(false, 100);
        assert!((w - 0.30).abs() < 1e-6 && (c - 0.50).abs() < 1e-6);
        let look = Look::parse(SAMPLE, true).unwrap();
        let glass = look.over_glass();
        assert_eq!(glass.colors.window.r, 0x20);
        assert_eq!(glass.colors.window.a, (0.18_f32 * 255.0).round() as u8);
        assert_eq!(glass.colors.sidebar.a, 0);
    }

    #[test]
    fn material_fallbacks_follow_rustyfiles() {
        assert!(materials_supported(0));
        assert!(!materials_supported(19045));
        assert!(!materials_supported(22000));
        assert!(!materials_supported(22620));
        assert!(materials_supported(22621));
        assert_eq!(
            effective_material(Material::Glass, true, 26300, false),
            Material::Solid
        );
        assert_eq!(
            effective_material(Material::Mica, false, 19045, false),
            Material::Solid
        );
        assert_eq!(
            effective_material(Material::Acrylic, false, 22621, false),
            Material::Acrylic
        );
        assert_eq!(
            effective_material(Material::Glass, false, 19045, false),
            Material::Glass
        );
        assert_eq!(
            effective_material(Material::Glass, false, 26300, true),
            Material::Acrylic
        );
        assert_eq!(
            effective_material(Material::Glass, false, 19045, true),
            Material::Solid
        );
        assert_eq!(glass_fallback(22621), Material::Acrylic);
        assert_eq!(glass_fallback(19045), Material::Solid);
    }

    #[test]
    fn version_folders_and_installed_json_are_validated() {
        assert!(is_version_dir_name("2.7.0"));
        assert!(is_version_dir_name("2.31.12"));
        assert!(is_version_dir_name("2.7.0-beta.1"));
        assert!(is_version_dir_name("nightly"));
        assert!(!is_version_dir_name(""));
        assert!(!is_version_dir_name(".."));
        assert!(!is_version_dir_name("2..0"));
        assert!(!is_version_dir_name("2."));
        assert!(!is_version_dir_name(&"a".repeat(65)));

        let installed = r#"{"version":"2.31.2","exe":"battray.exe"}"#;
        assert_eq!(
            installed_json_state(installed, "battray.exe"),
            ReceiptState::Match
        );
        assert_eq!(
            installed_json_state(
                r#"{"exe":"BatTray.exe","version":"2.31.2","name":"BatTray"}"#,
                "battray.exe"
            ),
            ReceiptState::Match
        );
        assert_eq!(
            installed_json_state(installed, "other.exe"),
            ReceiptState::Mismatch
        );
        assert_eq!(
            installed_json_state(r#"{"version":"","exe":"battray.exe"}"#, "battray.exe"),
            ReceiptState::Mismatch
        );
        assert_eq!(
            installed_json_state("not json", "battray.exe"),
            ReceiptState::MissingOrCorrupt
        );
        assert_eq!(
            installed_json_state(r#"{"name":"x"}"#, "battray.exe"),
            ReceiptState::MissingOrCorrupt
        );
    }

    #[test]
    fn detection_rejects_a_valid_receipt_for_another_program() {
        let base =
            std::env::temp_dir().join(format!("battray-addon-mismatch-{}", std::process::id()));
        let addon_dir = base.join("addons").join("battray");
        let version_dir = addon_dir.join("nightly");
        std::fs::create_dir_all(&version_dir).unwrap();
        let exe = version_dir.join("battray.exe");
        let look = base.join("addons").join("look.json");
        std::fs::write(&look, r##"{"version":1,"theme":"dark"}"##).unwrap();
        // A valid receipt for another program is never overridden by look.json.
        std::fs::write(
            addon_dir.join("installed.json"),
            r#"{"version":"2.31.2","exe":"other.exe"}"#,
        )
        .unwrap();
        assert!(detect_addon(None, &exe).is_none());
        // A corrupt receipt is tolerated while look.json exists.
        std::fs::write(addon_dir.join("installed.json"), b"{").unwrap();
        assert!(detect_addon(None, &exe).is_some());
        // An alpha-only version folder is valid when the receipt matches.
        std::fs::write(
            addon_dir.join("installed.json"),
            r#"{"version":"nightly","exe":"battray.exe"}"#,
        )
        .unwrap();
        let detected = detect_addon(None, &exe).expect("alpha version accepted");
        assert!(detected.in_layout);
        // Without look.json a corrupt receipt no longer opts in.
        let _ = std::fs::remove_file(&look);
        std::fs::write(addon_dir.join("installed.json"), b"{").unwrap();
        assert!(detect_addon(None, &exe).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn plain_path_strips_the_verbatim_prefix() {
        assert_eq!(
            plain_path(Path::new(r"\\?\C:\X\battray\battray.exe")),
            PathBuf::from(r"C:\X\battray\battray.exe")
        );
        assert_eq!(
            plain_path(Path::new(r"\\?\UNC\server\share\battray.exe")),
            PathBuf::from(r"\\server\share\battray.exe")
        );
        assert_eq!(
            plain_path(Path::new(r"C:\X\battray.exe")),
            PathBuf::from(r"C:\X\battray.exe")
        );
    }

    #[test]
    fn effective_dpi_rounds_text_percent_at_common_scales() {
        for (dpi, pct, want) in [
            (96, 87, 84),
            (96, 93, 89),
            (96, 100, 96),
            (96, 112, 108),
            (96, 125, 120),
            (120, 87, 104),
            (120, 93, 112),
            (120, 112, 134),
            (120, 125, 150),
            (144, 87, 125),
            (144, 93, 134),
            (144, 112, 161),
            (144, 125, 180),
        ] {
            assert_eq!(effective_dpi_for(dpi, pct), want, "dpi {dpi} pct {pct}");
        }
    }

    fn poll_live(path: &Path) -> Live {
        Live {
            addon: AddonLocation {
                look_path: path.to_path_buf(),
                via_env: true,
                in_layout: false,
            },
            look: Look::builtin(ThemeKind::Light),
            generation: 1,
            stamp: None,
            last_check: Instant::now(),
            system_dark: false,
        }
    }

    #[test]
    fn poll_follows_valid_looks_and_keeps_last_valid_on_bad_files() {
        let dir = std::env::temp_dir().join(format!("battray-poll-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("look.json");
        std::fs::write(&path, r#"{"version":1,"theme":"dark","text_percent":125}"#).unwrap();
        let mut live = poll_live(&path);
        assert!(poll_once(&mut live, &path, false, false));
        assert_eq!(live.generation, 2);
        assert_eq!(live.look.theme, ThemeKind::Dark);
        assert_eq!(live.look.text_percent, 125);
        let valid_stamp = live.stamp.clone().unwrap();
        // Same stamp is skipped without reading.
        assert!(!poll_once(&mut live, &path, false, false));
        assert_eq!(live.generation, 2);
        // Corrupt and future-version files keep the last valid look and commit
        // their new stamp so they are not re-read every tick.
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(!poll_once(&mut live, &path, false, false));
        assert_eq!(live.look.theme, ThemeKind::Dark);
        assert_eq!(live.look.text_percent, 125);
        assert_eq!(live.generation, 2);
        let corrupt_stamp = live.stamp.clone().unwrap();
        assert!(!corrupt_stamp.same(&valid_stamp));
        assert!(!poll_once(&mut live, &path, false, false));
        std::fs::write(&path, r#"{"version":99,"theme":"light"}"#).unwrap();
        assert!(!poll_once(&mut live, &path, false, false));
        assert_eq!(live.look.theme, ThemeKind::Dark);
        assert_eq!(live.generation, 2);
        // A missing file leaves the last valid look and old stamp intact.
        let _ = std::fs::remove_file(&path);
        let before = live.stamp.clone();
        assert!(!poll_once(&mut live, &path, false, false));
        assert_eq!(live.stamp, before);
        // A path that cannot be read does not commit the directory's stamp.
        std::fs::create_dir(&path).unwrap();
        assert!(!poll_once(&mut live, &path, false, false));
        assert_eq!(live.stamp, before);
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, r#"{"version":1,"theme":"light","text_percent":100}"#).unwrap();
        assert!(poll_once(&mut live, &path, false, false));
        assert_eq!(live.generation, 3);
        assert_eq!(live.look.theme, ThemeKind::Light);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn poll_reparses_the_theme_fallback_when_the_system_theme_changes() {
        let dir = std::env::temp_dir().join(format!("battray-poll-sys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("look.json");
        std::fs::write(&path, r#"{"version":1}"#).unwrap();
        let mut live = poll_live(&path);
        // First read at light system theme matches the built-in light look.
        assert!(!poll_once(&mut live, &path, false, false));
        assert!(live.stamp.is_some());
        assert_eq!(live.look.theme, ThemeKind::Light);
        // Same file stamp, Windows switched to dark: the fallback follows.
        assert!(poll_once(&mut live, &path, false, true));
        assert_eq!(live.look.theme, ThemeKind::Dark);
        assert_eq!(live.generation, 2);
        assert!(!poll_once(&mut live, &path, false, true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detection_prefers_the_look_environment_variable() {
        let env_path = std::ffi::OsString::from(r"C:\X\rustyfiles-addons\look.json");
        let exe = Path::new(r"C:\X\rustyfiles-addons\battray\2.31.2\battray.exe");
        let detected = detect_addon(Some(&env_path), exe).unwrap();
        assert!(detected.via_env);
        assert_eq!(
            detected.look_path,
            PathBuf::from(r"C:\X\rustyfiles-addons\look.json")
        );
        // A standalone executable anywhere else never enters add-on mode.
        assert!(detect_addon(None, Path::new(r"C:\tools\battray.exe")).is_none());
        assert!(detect_addon(None, Path::new(r"C:\Program Files\BatTray\BatTray.exe")).is_none());
        // Scoop's current junction has the right folder names but no addons root.
        assert!(
            detect_addon(
                None,
                Path::new(r"C:\Users\me\scoop\apps\battray\current\battray.exe")
            )
            .is_none()
        );
        // An environment variable alone without a valid look file does not opt in.
        assert!(detect_addon(Some(&env_path), Path::new(r"C:\tools\battray.exe")).is_none());
    }

    #[test]
    fn env_fallback_requires_a_parseable_look_file_named_look_json() {
        let dir =
            std::env::temp_dir().join(format!("battray-look-fallback-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let look = dir.join("look.json");
        std::fs::write(&look, r##"{"version":1,"theme":"dark"}"##).unwrap();
        let detected = detect_addon(Some(look.as_os_str()), Path::new(r"C:\tools\battray.exe"))
            .expect("env fallback");
        assert!(detected.via_env);
        assert!(!detected.in_layout);
        assert_eq!(detected.look_path, look);

        let other = dir.join("other.json");
        std::fs::copy(&look, &other).unwrap();
        assert!(
            detect_addon(Some(other.as_os_str()), Path::new(r"C:\tools\battray.exe")).is_none()
        );
        std::fs::write(&look, r##"{"version":99}"##).unwrap();
        assert!(detect_addon(Some(look.as_os_str()), Path::new(r"C:\tools\battray.exe")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detection_requires_the_store_receipt_for_shortcut_launches() {
        let base = std::env::temp_dir().join(format!("battray-addon-test-{}", std::process::id()));
        let addon_dir = base.join("addons").join("battray");
        let version_dir = addon_dir.join("2.31.2");
        std::fs::create_dir_all(&version_dir).unwrap();
        let exe = version_dir.join("battray.exe");
        // Without installed.json and without look.json: standalone.
        assert!(detect_addon(None, &exe).is_none());
        // Installed copy: installed.json is the receipt.
        std::fs::write(
            addon_dir.join("installed.json"),
            r#"{"version":"2.31.2","exe":"battray.exe","name":"BatTray"}"#,
        )
        .unwrap();
        let detected = detect_addon(None, &exe).expect("receipt matches");
        assert!(!detected.via_env);
        assert_eq!(detected.look_path, base.join("addons").join("look.json"));
        // The `current` alias and a stale sibling version are accepted too.
        let alias = addon_dir.join("current").join("battray.exe");
        assert!(detect_addon(None, &alias).is_some());
        let stale = addon_dir.join("2.30.0").join("battray.exe");
        assert!(detect_addon(None, &stale).is_some());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn language_codes_fall_back_to_english() {
        assert_eq!(language_from_code("ru"), LangPref::Ru);
        assert_eq!(language_from_code("de-DE"), LangPref::De);
        assert_eq!(language_from_code("system"), LangPref::En);
        assert_eq!(language_from_code("klingon"), LangPref::En);
    }

    #[test]
    fn json_parser_handles_escapes_and_unicode() {
        let value = parse_json(r#"{"a":"x\"y\\z\/\n\u0041\ud83d\ude00","b":[1,true,null,-2.5e1]}"#)
            .expect("parses");
        let Json::Obj(fields) = value else {
            panic!("object expected");
        };
        assert_eq!(
            field(&fields, "a").and_then(Json::as_str),
            Some("x\"y\\z/\nA😀")
        );
        assert!(field(&fields, "b").is_some());
    }

    #[test]
    fn rgb_over_composites_with_straight_alpha() {
        assert_eq!(
            Rgba::new(0x20, 0x20, 0x20, 0x66).over((0, 0, 0)),
            (13, 13, 13)
        );
        assert_eq!(Rgba::new(0, 0, 0, 0).over((255, 255, 255)), (255, 255, 255));
        assert_eq!(Rgba::new(1, 2, 3, 255).over((9, 9, 9)), (1, 2, 3));
    }

    #[test]
    fn hex_colors_reject_non_hex_characters() {
        assert_eq!(Rgba::hex("#+1+2+3"), None);
        assert_eq!(Rgba::hex("#GGGGGG"), None);
        assert_eq!(Rgba::hex("#abc"), Some(Rgba::new(0xAA, 0xBB, 0xCC, 0xFF)));
        assert_eq!(
            Rgba::hex("11223344"),
            Some(Rgba::new(0x11, 0x22, 0x33, 0x44))
        );
    }
}

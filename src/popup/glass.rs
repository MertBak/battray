//! Thin wrapper around the optional `rf-glass` HyperGlass engine.
//!
//! Default standalone builds do not compile `rf-glass` or `windows` 0.62; the
//! stubs here make add-on mode fall back to the opaque Solid RustyFiles UI
//! while look.json colors, fonts, taskbar theming and compliance still work.

use crate::addon_look::GlassLook;

#[cfg(not(feature = "rustyfiles-glass"))]
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GlassState {
    Off,
    Starting,
    Running,
    Failed(String),
}

#[cfg(feature = "rustyfiles-glass")]
pub use rf_glass::GlassState;

pub fn attach(hwnd: isize, dark: bool) -> bool {
    #[cfg(feature = "rustyfiles-glass")]
    {
        rf_glass::attach(hwnd, dark)
    }
    #[cfg(not(feature = "rustyfiles-glass"))]
    {
        let _ = (hwnd, dark);
        false
    }
}

pub fn detach(hwnd: isize) {
    #[cfg(feature = "rustyfiles-glass")]
    rf_glass::detach(hwnd);
    #[cfg(not(feature = "rustyfiles-glass"))]
    let _ = hwnd;
}

pub fn shown(hwnd: isize) {
    #[cfg(feature = "rustyfiles-glass")]
    rf_glass::shown(hwnd);
    #[cfg(not(feature = "rustyfiles-glass"))]
    let _ = hwnd;
}

pub fn set_look(look: GlassLook) {
    #[cfg(feature = "rustyfiles-glass")]
    rf_glass::set_look(rf_glass::LookParams {
        frost: f32::from(look.frost),
        tint: f32::from(look.tint),
        refraction: f32::from(look.refraction),
        saturation: f32::from(look.saturation),
    });
    #[cfg(not(feature = "rustyfiles-glass"))]
    let _ = look;
}

pub fn set_dark(hwnd: isize, dark: bool) {
    #[cfg(feature = "rustyfiles-glass")]
    rf_glass::set_dark(hwnd, dark);
    #[cfg(not(feature = "rustyfiles-glass"))]
    let _ = (hwnd, dark);
}

pub fn set_freezable(hwnd: isize, freezable: bool) {
    #[cfg(feature = "rustyfiles-glass")]
    rf_glass::set_freezable(hwnd, freezable);
    #[cfg(not(feature = "rustyfiles-glass"))]
    let _ = (hwnd, freezable);
}

pub fn set_flat_maximized(flat: bool) {
    #[cfg(feature = "rustyfiles-glass")]
    rf_glass::set_flat_maximized(flat);
    #[cfg(not(feature = "rustyfiles-glass"))]
    let _ = flat;
}

pub fn set_freeze_when_behind(freeze: bool) {
    #[cfg(feature = "rustyfiles-glass")]
    rf_glass::set_freeze_when_behind(freeze);
    #[cfg(not(feature = "rustyfiles-glass"))]
    let _ = freeze;
}

pub fn pointer_over(hwnd: isize) {
    #[cfg(feature = "rustyfiles-glass")]
    rf_glass::pointer_over(hwnd);
    #[cfg(not(feature = "rustyfiles-glass"))]
    let _ = hwnd;
}

pub fn exclude_from_capture(hwnd: isize, exclude: bool) {
    #[cfg(feature = "rustyfiles-glass")]
    rf_glass::exclude_from_capture(hwnd, exclude);
    #[cfg(not(feature = "rustyfiles-glass"))]
    let _ = (hwnd, exclude);
}

pub fn state(hwnd: isize) -> GlassState {
    #[cfg(feature = "rustyfiles-glass")]
    {
        rf_glass::state(hwnd)
    }
    #[cfg(not(feature = "rustyfiles-glass"))]
    {
        let _ = hwnd;
        GlassState::Off
    }
}

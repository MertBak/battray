//! Stubs for builds without the optional `rustyfiles-glass` feature.
//!
//! They keep the DirectComposition types used by add-on mode compilable while
//! always reporting unavailability, so the popup takes its opaque Solid
//! layered-window fallback.

use super::HWND;

pub(super) const BACKDROP_NONE: u32 = 1;
pub(super) const BACKDROP_MICA: u32 = 2;
pub(super) const BACKDROP_ACRYLIC: u32 = 3;
pub(super) const BACKDROP_MICA_ALT: u32 = 4;

pub(super) fn set_dwm_backdrop(_hwnd: HWND, _kind: u32) -> bool {
    false
}

pub(super) struct DcompPresenter;

impl DcompPresenter {
    pub(super) fn new(_hwnd: HWND) -> Option<Self> {
        None
    }

    pub(super) fn present(
        &mut self,
        _pixels: &[u8],
        _width: u32,
        _height: u32,
        _opacity: f32,
    ) -> bool {
        false
    }

    pub(super) fn is_alive(&self) -> bool {
        false
    }
}

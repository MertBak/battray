//! Minimal DirectComposition window host for the RustyFiles add-on mode.
//!
//! The legacy BatTray flyout is a layered GDI window. RustyFiles' visual
//! language needs real translucency over DWM materials and HyperGlass, which
//! a layered window cannot show (RustyFiles' `rf-glass` creates a second,
//! non-topmost composition target behind the window content and expects the
//! application to compose its own content with premultiplied alpha). This
//! module owns one D3D11 device, one composition swap chain and the topmost
//! composition target on the popup window; the popup paints its 32-bit
//! surface on the CPU and hands the premultiplied pixels to [`Self::present`].

use windows::Win32::Foundation::HWND as WinHwnd;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_11_0,
    D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_WRITE_DISCARD,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DYNAMIC, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dwm::{DWMWA_SYSTEMBACKDROP_TYPE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::core::Interface;

use super::HWND;

/// DWM system backdrop values (`DWMWA_SYSTEMBACKDROP_TYPE`).
pub(super) const BACKDROP_NONE: u32 = 1;
pub(super) const BACKDROP_MICA: u32 = 2;
pub(super) const BACKDROP_ACRYLIC: u32 = 3;
pub(super) const BACKDROP_MICA_ALT: u32 = 4;

fn win_hwnd(hwnd: HWND) -> WinHwnd {
    WinHwnd(hwnd)
}

/// Sets the DWM system backdrop (`None`, Mica, Acrylic, Mica Alt). Returns
/// `false` when the call fails (for example on Windows 10).
pub(super) fn set_dwm_backdrop(hwnd: HWND, kind: u32) -> bool {
    let value = kind;
    let result = unsafe {
        DwmSetWindowAttribute(
            win_hwnd(hwnd),
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&raw const value).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    };
    result.is_ok()
}

pub(super) struct DcompPresenter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swapchain: IDXGISwapChain1,
    /// Kept alive for the swap chain's lifetime; the target refers to this visual.
    _visual: IDCompositionVisual,
    target: IDCompositionTarget,
    composition: IDCompositionDevice,
    upload: Option<(u32, u32, ID3D11Texture2D)>,
    width: u32,
    height: u32,
}

impl DcompPresenter {
    /// Builds the device, composition swap chain and topmost target for
    /// `hwnd` (a window created with `WS_EX_NOREDIRECTIONBITMAP`). Returns
    /// `None` when Direct3D 11 or DirectComposition is unavailable so the
    /// caller can fall back to the legacy layered window.
    pub(super) fn new(hwnd: HWND) -> Option<Self> {
        if hwnd.is_null() {
            return None;
        }
        let (device, context) = create_device().ok()?;
        let dxgi_device: IDXGIDevice = device.cast().ok()?;
        let factory: IDXGIFactory2 =
            unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }.ok()?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: 1,
            Height: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let swapchain =
            unsafe { factory.CreateSwapChainForComposition(&device, &desc, None) }.ok()?;
        let composition: IDCompositionDevice =
            unsafe { DCompositionCreateDevice(&dxgi_device) }.ok()?;
        let target = unsafe { composition.CreateTargetForHwnd(win_hwnd(hwnd), true) }.ok()?;
        let visual = unsafe { composition.CreateVisual() }.ok()?;
        unsafe {
            visual.SetContent(&swapchain).ok()?;
            target.SetRoot(&visual).ok()?;
            composition.Commit().ok()?;
        }
        Some(Self {
            device,
            context,
            swapchain,
            _visual: visual,
            target,
            composition,
            upload: None,
            width: 0,
            height: 0,
        })
    }

    /// Whether the device and swap chain are still usable.
    pub(super) fn is_alive(&self) -> bool {
        unsafe { self.device.GetDeviceRemovedReason() }.is_ok()
    }

    /// Uploads premultiplied BGRA pixels (`width * height * 4` bytes, tightly
    /// packed) and presents them. Returns `false` when the frame could not be
    /// shown (a lost device or a failed swap chain call).
    pub(super) fn present(
        &mut self,
        premultiplied_bgra: &[u8],
        width: u32,
        height: u32,
        opacity: f32,
    ) -> bool {
        if width == 0 || height == 0 {
            return false;
        }
        let needed = width as usize * height as usize * 4;
        if premultiplied_bgra.len() < needed {
            return false;
        }
        if !self.ensure_size(width, height) {
            return false;
        }
        let Some((_, _, upload)) = self.upload.as_ref() else {
            return false;
        };
        unsafe {
            let mut mapped =
                windows::Win32::Graphics::Direct3D11::D3D11_MAPPED_SUBRESOURCE::default();
            if self
                .context
                .Map(upload, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
                .is_err()
            {
                return false;
            }
            let dst = mapped.pData.cast::<u8>();
            let src = premultiplied_bgra;
            let row_bytes = width as usize * 4;
            let opacity = opacity.clamp(0.0, 1.0);
            if opacity >= 0.999 {
                for y in 0..height as usize {
                    std::ptr::copy_nonoverlapping(
                        src.as_ptr().add(y * row_bytes),
                        dst.add(y * mapped.RowPitch as usize),
                        row_bytes,
                    );
                }
            } else {
                for y in 0..height as usize {
                    let src_row = src.as_ptr().add(y * row_bytes);
                    let dst_row = dst.add(y * mapped.RowPitch as usize);
                    for x in 0..width as usize {
                        let p = src_row.add(x * 4);
                        let q = dst_row.add(x * 4);
                        for c in 0..4 {
                            *q.add(c) = (*p.add(c) as f32 * opacity).round() as u8;
                        }
                    }
                }
            }
            self.context.Unmap(upload, 0);
            let Ok(backbuffer) = self.swapchain.GetBuffer::<ID3D11Texture2D>(0) else {
                return false;
            };
            self.context.CopyResource(&backbuffer, upload);
            let result = self.swapchain.Present(0, DXGI_PRESENT(0));
            result.ok().is_ok()
        }
    }

    fn ensure_size(&mut self, width: u32, height: u32) -> bool {
        if self.width == width
            && self.height == height
            && self
                .upload
                .as_ref()
                .is_some_and(|(w, h, _)| *w == width && *h == height)
        {
            return true;
        }
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            if self
                .swapchain
                .ResizeBuffers(
                    0,
                    width,
                    height,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
                .is_err()
            {
                return false;
            }
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DYNAMIC,
                // Dynamic textures need a bind flag; a plain copy source is fine.
                BindFlags: 0x8, // D3D11_BIND_SHADER_RESOURCE
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: 0,
            };
            let mut texture: Option<ID3D11Texture2D> = None;
            if self
                .device
                .CreateTexture2D(&desc, None, Some(&mut texture))
                .is_err()
            {
                return false;
            }
            let Some(texture) = texture else {
                return false;
            };
            self.upload = Some((width, height, texture));
            self.width = width;
            self.height = height;
        }
        true
    }
}

impl Drop for DcompPresenter {
    fn drop(&mut self) {
        unsafe {
            let _ = self.target.SetRoot(None::<&IDCompositionVisual>);
            let _ = self.composition.Commit();
        }
    }
}

fn create_device() -> windows::core::Result<(ID3D11Device, ID3D11DeviceContext)> {
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let mut level = D3D_FEATURE_LEVEL::default();
        let result = unsafe {
            D3D11CreateDevice(
                None::<&windows::Win32::Graphics::Dxgi::IDXGIAdapter>,
                driver,
                windows::Win32::Foundation::HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut level),
                Some(&mut context),
            )
        };
        if result.is_ok()
            && let (Some(device), Some(context)) = (device, context)
        {
            return Ok((device, context));
        }
    }
    Err(windows::core::Error::from(
        windows::Win32::Foundation::E_FAIL,
    ))
}

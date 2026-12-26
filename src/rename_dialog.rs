use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, DeleteObject, FW_NORMAL, GetMonitorInfoW, HFONT, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, ES_AUTOHSCROLL, GWLP_USERDATA, GetCursorPos, GetMessageW, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowTextW, IDC_ARROW, IsDialogMessageW, LoadCursorW,
    PostQuitMessage, RegisterClassW, SPI_GETWORKAREA, SW_SHOW, SetWindowLongPtrW, ShowWindow,
    SystemParametersInfoW, TranslateMessage, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_SETFONT,
    WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_DLGMODALFRAME, WS_EX_TOPMOST, WS_POPUP,
    WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

use crate::config::sanitize_alias;

const DIALOG_CLASS: &str = "BatTrayRenameDialogClass";
const ID_EDIT: i32 = 101;
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;
const EM_SETSEL: u32 = 0x00B1;

use crate::to_wide;

struct DialogState {
    edit_hwnd: HWND,
    done: bool,
    accepted: bool,
    result_text: String,
}

unsafe fn read_edit_text(edit_hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(edit_hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(edit_hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

unsafe extern "system" fn dialog_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DialogState };
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    match msg {
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            match id {
                ID_OK => {
                    let state = unsafe { &mut *ptr };
                    state.result_text = unsafe { read_edit_text(state.edit_hwnd) };
                    state.accepted = true;
                    state.done = true;
                    0
                }
                ID_CANCEL => {
                    let state = unsafe { &mut *ptr };
                    state.accepted = false;
                    state.done = true;
                    0
                }
                _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        WM_CLOSE => {
            let state = unsafe { &mut *ptr };
            state.accepted = false;
            state.done = true;
            0
        }
        WM_DESTROY => {
            let state = unsafe { &mut *ptr };
            state.done = true;
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn compute_dialog_pos(wa: RECT, pt: POINT, dlg_w: i32, dlg_h: i32, margin: i32) -> (i32, i32) {
    let min_x = wa.left + margin;
    let max_x = (wa.right - dlg_w - margin).max(min_x);
    let min_y = wa.top + margin;
    let max_y = (wa.bottom - dlg_h - margin).max(min_y);
    let x = (pt.x - dlg_w / 2).clamp(min_x, max_x);
    let y = (pt.y - dlg_h / 2).clamp(min_y, max_y);
    (x, y)
}

pub fn prompt_device_rename(
    owner: HWND,
    current_name: &str,
    font_face: &str,
    title: &str,
    ok_label: &str,
    cancel_label: &str,
) -> Option<String> {
    unsafe {
        let hinst = GetModuleHandleW(null());
        let class_w = to_wide(DIALOG_CLASS);
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(dialog_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (16usize) as *mut _, // COLOR_BTNFACE + 1
            lpszMenuName: null(),
            lpszClassName: class_w.as_ptr(),
        };
        RegisterClassW(&wc);

        let dpi = if !owner.is_null() {
            GetDpiForWindow(owner).max(96)
        } else {
            96
        };
        let s = |v: i32| ((v as f32) * (dpi as f32) / 96.0).round() as i32;

        let dlg_w = s(340);
        let dlg_h = s(134);

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let wa: RECT = if GetMonitorInfoW(hmon, &mut mi) != 0 {
            mi.rcWork
        } else {
            let mut work: RECT = zeroed();
            if SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0) != 0 {
                work
            } else {
                RECT {
                    left: 0,
                    top: 0,
                    right: dlg_w + s(48),
                    bottom: dlg_h + s(48),
                }
            }
        };
        let (x, y) = compute_dialog_pos(wa, pt, dlg_w, dlg_h, s(12));

        let title_w = to_wide(title);
        let dlg_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_DLGMODALFRAME,
            class_w.as_ptr(),
            title_w.as_ptr(),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            x,
            y,
            dlg_w,
            dlg_h,
            owner,
            null_mut(),
            hinst,
            null_mut(),
        );
        if dlg_hwnd.is_null() {
            return None;
        }

        let hfont: HFONT =
            crate::font::create(font_face, s(13), FW_NORMAL as i32, CLEARTYPE_QUALITY as u32);

        let edit_cls = to_wide("EDIT");
        let cur_w = to_wide(current_name);
        let edit_hwnd = CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            cur_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            s(14),
            s(16),
            dlg_w - s(44),
            s(26),
            dlg_hwnd,
            ID_EDIT as usize as *mut _,
            hinst,
            null_mut(),
        );

        let btn_cls = to_wide("BUTTON");
        let ok_w = to_wide(ok_label);
        let ok_hwnd = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            ok_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            dlg_w - s(196),
            s(56),
            s(82),
            s(28),
            dlg_hwnd,
            ID_OK as usize as *mut _,
            hinst,
            null_mut(),
        );

        let cancel_w = to_wide(cancel_label);
        let cancel_hwnd = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            cancel_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            dlg_w - s(106),
            s(56),
            s(82),
            s(28),
            dlg_hwnd,
            ID_CANCEL as usize as *mut _,
            hinst,
            null_mut(),
        );

        if !hfont.is_null() {
            windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(
                edit_hwnd,
                WM_SETFONT,
                hfont as usize,
                1,
            );
            windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(
                ok_hwnd,
                WM_SETFONT,
                hfont as usize,
                1,
            );
            windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(
                cancel_hwnd,
                WM_SETFONT,
                hfont as usize,
                1,
            );
        }

        let state_ptr = Box::into_raw(Box::new(DialogState {
            edit_hwnd,
            done: false,
            accepted: false,
            result_text: String::new(),
        }));
        SetWindowLongPtrW(dlg_hwnd, GWLP_USERDATA, state_ptr as isize);

        if !owner.is_null() {
            EnableWindow(owner, 0);
        }
        ShowWindow(dlg_hwnd, SW_SHOW);
        SetFocus(edit_hwnd);
        windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(
            edit_hwnd,
            EM_SETSEL,
            0,
            isize::MAX,
        );

        let mut msg = zeroed();
        let mut quit_code: Option<i32> = None;
        loop {
            if (*state_ptr).done {
                break;
            }
            let gm = GetMessageW(&mut msg, null_mut(), 0, 0);
            if gm == 0 {
                quit_code = Some(msg.wParam as i32);
                break;
            }
            if gm < 0 {
                break;
            }
            if IsDialogMessageW(dlg_hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        if !owner.is_null() {
            EnableWindow(owner, 1);
        }
        SetWindowLongPtrW(dlg_hwnd, GWLP_USERDATA, 0);
        DestroyWindow(dlg_hwnd);
        let state = Box::from_raw(state_ptr);
        if !hfont.is_null() {
            DeleteObject(hfont);
        }
        if let Some(code) = quit_code {
            PostQuitMessage(code);
        }

        if state.accepted {
            Some(sanitize_alias(&state.result_text))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_pos_clamps_safely_on_narrow_monitor() {
        let narrow = RECT {
            left: 0,
            top: 0,
            right: 300,
            bottom: 200,
        };
        let (x, y) = compute_dialog_pos(narrow, POINT { x: 150, y: 100 }, 340, 134, 12);
        assert_eq!(x, 12);
        assert_eq!(y, 33);
    }
}

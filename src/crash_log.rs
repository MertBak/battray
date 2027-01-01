use std::fs;
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
const MAX_CRASH_BYTES: usize = 2048;
const MAX_MESSAGE_BYTES: usize = 1024;

static CRASH_PATH: OnceLock<PathBuf> = OnceLock::new();

pub fn crash_log_path() -> Option<PathBuf> {
    crate::config::config_path().map(|p| p.with_file_name("last-crash.txt"))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn sanitize_source_file(file: &str) -> &str {
    if let Some(idx) = file.rfind("src\\") {
        return &file[idx..];
    }
    if let Some(idx) = file.rfind("src/") {
        return &file[idx..];
    }
    if let Some(idx) = file.rfind(['\\', '/']) {
        return &file[idx + 1..];
    }
    file
}

fn format_panic_record(
    version: &str,
    unix_secs: u64,
    thread: &str,
    location: Option<(&str, u32)>,
    message: &str,
) -> String {
    let loc = match location {
        Some((file, line)) => format!("{}:{line}", sanitize_source_file(file)),
        None => "unknown".to_string(),
    };
    let clean_msg = message
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let clean_msg = truncate_utf8(&clean_msg, MAX_MESSAGE_BYTES);
    format!(
        "kind=panic\nversion={version}\nunix={unix_secs}\nthread={thread}\nlocation={loc}\nmessage={clean_msg}\n"
    )
}

fn format_exception_record(
    version: &str,
    unix_secs: u64,
    code: u32,
    addr: usize,
    module_base: usize,
) -> String {
    let offset = if module_base != 0 && addr >= module_base && addr - module_base < 0x1000_0000 {
        format!("battray.exe+0x{:X}", addr - module_base)
    } else {
        "external".to_string()
    };
    format!(
        "kind=exception\nversion={version}\nunix={unix_secs}\ncode=0x{code:08X}\noffset={offset}\n"
    )
}

fn write_crash_record(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let clipped = truncate_utf8(text, MAX_CRASH_BYTES);
    let _ = fs::write(path, clipped.as_bytes());
}

unsafe extern "system" fn unhandled_exception_filter(info: *const EXCEPTION_POINTERS) -> i32 {
    if let Some(path) = CRASH_PATH.get()
        && !info.is_null()
    {
        let rec = unsafe { (*info).ExceptionRecord };
        if !rec.is_null() {
            let code = unsafe { (*rec).ExceptionCode } as u32;
            let addr = unsafe { (*rec).ExceptionAddress } as usize;
            let base = unsafe { GetModuleHandleW(null()) } as usize;
            let text =
                format_exception_record(env!("CARGO_PKG_VERSION"), unix_now(), code, addr, base);
            write_crash_record(path, &text);
        }
    }
    EXCEPTION_CONTINUE_SEARCH
}

pub fn install() {
    if let Some(path) = crash_log_path() {
        let _ = CRASH_PATH.set(path);
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(path) = CRASH_PATH.get() {
            let thread = std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_string();
            let loc = info.location().map(|l| (l.file(), l.line()));
            let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "panic".to_string()
            };
            let text =
                format_panic_record(env!("CARGO_PKG_VERSION"), unix_now(), &thread, loc, &msg);
            write_crash_record(path, &text);
        }
        previous(info);
    }));
    unsafe {
        SetUnhandledExceptionFilter(Some(unhandled_exception_filter));
    }
}

pub fn read_last_crash_summary() -> Option<String> {
    let path = crash_log_path()?;
    let content = fs::read_to_string(path).ok()?;
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(truncate_utf8(trimmed, MAX_CRASH_BYTES).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_source_file_strips_host_paths() {
        assert_eq!(
            sanitize_source_file(r"C:\Users\alice\repo\src\popup\device_view.rs"),
            r"src\popup\device_view.rs"
        );
        assert_eq!(
            sanitize_source_file("/home/alice/battray/src/main.rs"),
            "src/main.rs"
        );
        assert_eq!(
            sanitize_source_file(r"C:\Users\alice\weird\file.rs"),
            "file.rs"
        );
        assert_eq!(sanitize_source_file("main.rs"), "main.rs");
    }

    #[test]
    fn format_panic_and_exception_records() {
        let panic = format_panic_record(
            "2.33.0",
            1_700_000_000,
            "main",
            Some((r"C:\Users\secret\src\popup.rs", 42)),
            "boom\nline2",
        );
        assert!(panic.contains("kind=panic"));
        assert!(panic.contains("version=2.33.0"));
        assert!(panic.contains("thread=main"));
        assert!(panic.contains(r"location=src\popup.rs:42"));
        assert!(panic.contains("message=boom line2"));
        assert!(!panic.contains("secret"));

        let exc = format_exception_record(
            "2.33.0",
            1_700_000_001,
            0xC000_0005,
            0x1004_1234,
            0x1000_0000,
        );
        assert!(exc.contains("kind=exception"));
        assert!(exc.contains("code=0xC0000005"));
        assert!(exc.contains("offset=battray.exe+0x41234"));

        let ext = format_exception_record(
            "2.33.0",
            1_700_000_001,
            0xC000_0005,
            0x7FFF_0000,
            0x1000_0000,
        );
        assert!(ext.contains("offset=external"));
    }

    #[test]
    fn write_and_read_crash_record_roundtrips_and_caps_size() {
        let dir = std::env::temp_dir().join(format!("battray-crash-test-{}", std::process::id()));
        let path = dir.join("last-crash.txt");
        let long = "x".repeat(MAX_CRASH_BYTES + 200);
        write_crash_record(&path, &long);
        let saved = fs::read_to_string(&path).unwrap();
        assert_eq!(saved.len(), MAX_CRASH_BYTES);
        let _ = fs::remove_dir_all(&dir);
    }
}

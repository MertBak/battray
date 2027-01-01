use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, WriteFile,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
const MAX_CRASH_BYTES: usize = 2048;
const MAX_MESSAGE_BYTES: usize = 1024;

static CRASH_PATH: OnceLock<PathBuf> = OnceLock::new();
static CRASH_PATH_WIDE: OnceLock<Vec<u16>> = OnceLock::new();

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

fn scrub_user_paths(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        let rest = &input[i..];
        let lower_match = rest.len() >= 9
            && (rest[..9].eq_ignore_ascii_case(r"c:\users\")
                || rest[..9].eq_ignore_ascii_case("c:/users/"));
        if lower_match {
            let sep = rest.as_bytes()[8] as char;
            out.push_str(&rest[..9]);
            let after = &rest[9..];
            let end = after
                .find(['\\', '/', ' ', '"', '\'', ':', ')'])
                .unwrap_or(after.len());
            out.push_str("<user>");
            i += 9 + end;
            let _ = sep;
            continue;
        }
        let ch = rest.chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn sanitize_panic_message(message: &str) -> String {
    let scrubbed = scrub_user_paths(message);
    let collapsed = scrubbed
        .lines()
        .map(|l| {
            l.chars()
                .filter(|c| !c.is_control() || *c == ' ' || *c == '\t')
                .collect::<String>()
        })
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    truncate_utf8(&collapsed, MAX_MESSAGE_BYTES).to_string()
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
    let clean_msg = sanitize_panic_message(message);
    format!(
        "kind=panic\nversion={version}\nunix={unix_secs}\nthread={thread}\nlocation={loc}\nmessage={clean_msg}\n"
    )
}

struct StackBuf<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl<'a> StackBuf<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, len: 0 }
    }

    fn push_bytes(&mut self, data: &[u8]) {
        let avail = self.buf.len().saturating_sub(self.len);
        let take = data.len().min(avail);
        self.buf[self.len..self.len + take].copy_from_slice(&data[..take]);
        self.len += take;
    }

    fn push_u64_dec(&mut self, mut val: u64) {
        let mut tmp = [0u8; 20];
        let mut idx = tmp.len();
        if val == 0 {
            self.push_bytes(b"0");
            return;
        }
        while val > 0 {
            idx -= 1;
            tmp[idx] = b'0' + (val % 10) as u8;
            val /= 10;
        }
        self.push_bytes(&tmp[idx..]);
    }

    fn push_hex(&mut self, val: u64, min_digits: usize) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut tmp = [0u8; 16];
        let mut count = 0usize;
        let mut v = val;
        while v > 0 || count < min_digits {
            tmp[tmp.len() - 1 - count] = HEX[(v & 0xF) as usize];
            v >>= 4;
            count += 1;
        }
        self.push_bytes(&tmp[tmp.len() - count..]);
    }
}

fn format_exception_into<'a>(
    buf: &'a mut [u8; 256],
    version: &str,
    unix_secs: u64,
    code: u32,
    addr: usize,
    module_base: usize,
) -> &'a [u8] {
    let mut w = StackBuf::new(buf);
    w.push_bytes(b"kind=exception\nversion=");
    w.push_bytes(version.as_bytes());
    w.push_bytes(b"\nunix=");
    w.push_u64_dec(unix_secs);
    w.push_bytes(b"\ncode=0x");
    w.push_hex(u64::from(code), 8);
    w.push_bytes(b"\noffset=");
    if module_base != 0 && addr >= module_base && addr - module_base < 0x1000_0000 {
        w.push_bytes(b"battray.exe+0x");
        w.push_hex((addr - module_base) as u64, 1);
    } else {
        w.push_bytes(b"external");
    }
    w.push_bytes(b"\n");
    let end = w.len;
    &buf[..end]
}

#[cfg(test)]
fn format_exception_record(
    version: &str,
    unix_secs: u64,
    code: u32,
    addr: usize,
    module_base: usize,
) -> String {
    let mut buf = [0u8; 256];
    let bytes = format_exception_into(&mut buf, version, unix_secs, code, addr, module_base);
    String::from_utf8_lossy(bytes).into_owned()
}

fn write_crash_record(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let clipped = truncate_utf8(text, MAX_CRASH_BYTES);
    let _ = fs::write(path, clipped.as_bytes());
}

unsafe extern "system" fn unhandled_exception_filter(info: *const EXCEPTION_POINTERS) -> i32 {
    if let Some(path_w) = CRASH_PATH_WIDE.get()
        && !info.is_null()
    {
        let rec = unsafe { (*info).ExceptionRecord };
        if !rec.is_null() {
            let code = unsafe { (*rec).ExceptionCode } as u32;
            let addr = unsafe { (*rec).ExceptionAddress } as usize;
            let base = unsafe { GetModuleHandleW(null()) } as usize;
            let mut buf = [0u8; 256];
            let bytes = format_exception_into(
                &mut buf,
                env!("CARGO_PKG_VERSION"),
                unix_now(),
                code,
                addr,
                base,
            );
            let h = unsafe {
                CreateFileW(
                    path_w.as_ptr(),
                    windows_sys::Win32::Foundation::GENERIC_WRITE,
                    FILE_SHARE_READ,
                    null(),
                    CREATE_ALWAYS,
                    FILE_ATTRIBUTE_NORMAL,
                    null_mut(),
                )
            };
            if h != INVALID_HANDLE_VALUE && !h.is_null() {
                let mut written = 0u32;
                unsafe {
                    WriteFile(
                        h,
                        bytes.as_ptr(),
                        bytes.len() as u32,
                        &mut written,
                        null_mut(),
                    );
                    CloseHandle(h);
                }
            }
        }
    }
    EXCEPTION_CONTINUE_SEARCH
}

pub fn install() {
    if let Some(path) = crash_log_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let wide = crate::to_wide(&path.to_string_lossy());
        let _ = CRASH_PATH_WIDE.set(wide);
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
    let file = fs::File::open(path).ok()?;
    let mut raw = Vec::new();
    file.take((MAX_CRASH_BYTES + 1) as u64)
        .read_to_end(&mut raw)
        .ok()?;
    let content = String::from_utf8_lossy(&raw);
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
    fn sanitize_panic_message_scrubs_user_paths_and_control_chars() {
        let msg = "failed opening C:\\Users\\alice\\AppData\\Roaming\\BatTray\\cfg.ini\0\nline2";
        let clean = sanitize_panic_message(msg);
        assert!(!clean.contains("alice"));
        assert!(!clean.contains('\0'));
        assert!(clean.contains(r"C:\Users\<user>\AppData\Roaming\BatTray\cfg.ini"));
        assert!(clean.contains("line2"));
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

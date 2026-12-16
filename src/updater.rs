use std::ffi::{OsString, c_void};
use std::fs;
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_REDIRECTS,
    WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, OpenProcess, PROCESS_SYNCHRONIZE,
    SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const REPO_OWNER: &str = "MertBak";
const REPO_NAME: &str = "battray";
const LATEST_RELEASE_PATH: &str = "/MertBak/battray/releases/latest";
const API_LATEST_PATH: &str = "/repos/MertBak/battray/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub release_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckResult {
    UpdateAvailable(UpdateInfo),
    UpToDate { current: String, latest: String },
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelfUpdateResult {
    Restarting,
    Failed,
}

struct WinHttpHandle(*mut c_void);

impl WinHttpHandle {
    fn new(raw: *mut c_void) -> Option<Self> {
        if raw.is_null() { None } else { Some(Self(raw)) }
    }

    fn as_raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Parse a semantic version string such as "v1.2.0" or "1.2.0-beta.1" into `(major, minor, patch)`.
pub fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let trimmed = s.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

/// Returns true only when `candidate` is strictly newer than `current` (e.g. `1.1.0` -> `v1.2.0`).
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

fn is_safe_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 32
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
}

/// Extract release tag from a GitHub redirect Location URL like
/// `https://github.com/MertBak/battray/releases/tag/v1.2.0`.
pub fn extract_tag_from_redirect_url(location: &str) -> Option<String> {
    let marker = "/releases/tag/";
    let idx = location.find(marker)?;
    let tail = &location[idx + marker.len()..];
    let tag = tail.split(['?', '#', '/']).next()?.trim();
    if is_safe_tag(tag) && parse_semver(tag).is_some() {
        Some(tag.to_string())
    } else {
        None
    }
}

/// Extract `"tag_name":"vX.Y.Z"` from GitHub REST API JSON without requiring a JSON crate.
pub fn extract_tag_from_github_json(body: &str) -> Option<String> {
    let key = "\"tag_name\"";
    let key_idx = body.find(key)?;
    let after_key = &body[key_idx + key.len()..];
    let colon_idx = after_key.find(':')?;
    let after_colon = after_key[colon_idx + 1..].trim_start();
    let rest = after_colon.strip_prefix('"')?;
    let end_quote = rest.find('"')?;
    let tag = rest[..end_quote].trim();
    if is_safe_tag(tag) && parse_semver(tag).is_some() {
        Some(tag.to_string())
    } else {
        None
    }
}

fn fetch_latest_tag_via_redirect(session: &WinHttpHandle) -> Option<String> {
    let host_w = to_wide("github.com");
    let method_w = to_wide("HEAD");
    let path_w = to_wide(LATEST_RELEASE_PATH);

    let connect = WinHttpHandle::new(unsafe {
        WinHttpConnect(
            session.as_raw(),
            host_w.as_ptr(),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        )
    })?;
    let request = WinHttpHandle::new(unsafe {
        WinHttpOpenRequest(
            connect.as_raw(),
            method_w.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        )
    })?;

    let disable_redirects: u32 = WINHTTP_DISABLE_REDIRECTS;
    unsafe {
        WinHttpSetOption(
            request.as_raw(),
            WINHTTP_OPTION_DISABLE_FEATURE,
            &disable_redirects as *const u32 as *const c_void,
            size_of::<u32>() as u32,
        );
    }

    if unsafe { WinHttpSendRequest(request.as_raw(), null(), 0, null(), 0, 0, 0) } == 0 {
        return None;
    }
    if unsafe { WinHttpReceiveResponse(request.as_raw(), null_mut()) } == 0 {
        return None;
    }

    let mut status: u32 = 0;
    let mut status_len = size_of::<u32>() as u32;
    let status_ok = unsafe {
        WinHttpQueryHeaders(
            request.as_raw(),
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as *mut c_void,
            &mut status_len,
            null_mut(),
        )
    } != 0;
    if !status_ok || !(300..400).contains(&status) {
        return None;
    }

    let mut buf = [0u16; 512];
    let mut buf_bytes = (buf.len() * size_of::<u16>()) as u32;
    let loc_ok = unsafe {
        WinHttpQueryHeaders(
            request.as_raw(),
            WINHTTP_QUERY_LOCATION,
            null(),
            buf.as_mut_ptr() as *mut c_void,
            &mut buf_bytes,
            null_mut(),
        )
    } != 0;
    if !loc_ok || buf_bytes == 0 {
        return None;
    }

    let u16_len = (buf_bytes as usize / size_of::<u16>()).min(buf.len());
    let location = String::from_utf16_lossy(&buf[..u16_len])
        .trim_end_matches('\0')
        .to_string();
    extract_tag_from_redirect_url(&location)
}

fn fetch_latest_tag_via_api(session: &WinHttpHandle) -> Option<String> {
    let host_w = to_wide("api.github.com");
    let method_w = to_wide("GET");
    let path_w = to_wide(API_LATEST_PATH);
    let headers_w = to_wide("Accept: application/vnd.github+json\r\n");

    let connect = WinHttpHandle::new(unsafe {
        WinHttpConnect(
            session.as_raw(),
            host_w.as_ptr(),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        )
    })?;
    let request = WinHttpHandle::new(unsafe {
        WinHttpOpenRequest(
            connect.as_raw(),
            method_w.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        )
    })?;

    if unsafe {
        WinHttpSendRequest(
            request.as_raw(),
            headers_w.as_ptr(),
            u32::MAX,
            null(),
            0,
            0,
            0,
        )
    } == 0
    {
        return None;
    }
    if unsafe { WinHttpReceiveResponse(request.as_raw(), null_mut()) } == 0 {
        return None;
    }

    let mut status: u32 = 0;
    let mut status_len = size_of::<u32>() as u32;
    let status_ok = unsafe {
        WinHttpQueryHeaders(
            request.as_raw(),
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as *mut c_void,
            &mut status_len,
            null_mut(),
        )
    } != 0;
    if !status_ok || status != 200 {
        return None;
    }

    // Read at most 32 KB (GitHub latest release JSON header/tag_name is within the first ~1 KB)
    let mut body = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    while body.len() < 32 * 1024 {
        let mut read_bytes = 0u32;
        let ok = unsafe {
            WinHttpReadData(
                request.as_raw(),
                chunk.as_mut_ptr() as *mut c_void,
                chunk.len() as u32,
                &mut read_bytes,
            )
        } != 0;
        if !ok || read_bytes == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read_bytes as usize]);
        if let Ok(s) = std::str::from_utf8(&body)
            && let Some(tag) = extract_tag_from_github_json(s)
        {
            return Some(tag);
        }
    }

    let text = String::from_utf8_lossy(&body);
    extract_tag_from_github_json(&text)
}

/// Check GitHub Releases for a newer BatTray version using Windows' native WinHTTP stack.
/// Uses the rate-limit-free `/releases/latest` redirect first, with a REST API fallback.
pub fn check_for_update() -> UpdateCheckResult {
    let ua = to_wide(&format!("BatTray/{}", current_version()));
    let Some(session) = WinHttpHandle::new(unsafe {
        WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        )
    }) else {
        return UpdateCheckResult::Failed;
    };

    unsafe {
        WinHttpSetTimeouts(session.as_raw(), 5_000, 5_000, 5_000, 5_000);
    }

    let tag =
        fetch_latest_tag_via_redirect(&session).or_else(|| fetch_latest_tag_via_api(&session));
    let Some(tag) = tag else {
        return UpdateCheckResult::Failed;
    };

    let current = current_version().to_string();
    let normalized_latest = tag.trim_start_matches(['v', 'V']).to_string();

    if is_newer_version(&current, &tag) {
        let release_url = format!(
            "https://github.com/{}/{}/releases/tag/{}",
            REPO_OWNER, REPO_NAME, tag
        );
        UpdateCheckResult::UpdateAvailable(UpdateInfo {
            version: normalized_latest,
            tag,
            release_url,
        })
    } else {
        UpdateCheckResult::UpToDate {
            current,
            latest: normalized_latest,
        }
    }
}

/// Open a trusted HTTPS URL in the user's default browser via `ShellExecuteW`.
pub fn open_url_in_browser(url: &str) -> bool {
    if !url.starts_with("https://github.com/MertBak/battray/") {
        return false;
    }
    let verb = to_wide("open");
    let target = to_wide(url);
    unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        ) as isize
            > 32
    }
}

/// Pure-Rust FIPS 180-4 SHA-256 hex digest (zero external dependencies).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{:08x}", word));
    }
    out
}

/// Extract the lowercase 64-char SHA-256 hex digest for `battray.exe` from `SHA256SUMS.txt`.
pub fn parse_sha256sums_for_exe(text: &str) -> Option<String> {
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(file) = parts.next() else {
            continue;
        };
        if file.eq_ignore_ascii_case("battray.exe")
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn parse_https_url(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if host.is_empty() || host.contains(char::is_whitespace) {
        return None;
    }
    Some((host, path))
}

fn download_https_bytes(session: &WinHttpHandle, url: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let mut current_url = url.to_string();
    for _ in 0..5 {
        let (host, path) = parse_https_url(&current_url)?;
        let host_w = to_wide(host);
        let method_w = to_wide("GET");
        let path_w = to_wide(path);

        let connect = WinHttpHandle::new(unsafe {
            WinHttpConnect(
                session.as_raw(),
                host_w.as_ptr(),
                INTERNET_DEFAULT_HTTPS_PORT,
                0,
            )
        })?;
        let request = WinHttpHandle::new(unsafe {
            WinHttpOpenRequest(
                connect.as_raw(),
                method_w.as_ptr(),
                path_w.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            )
        })?;

        let disable_redirects: u32 = WINHTTP_DISABLE_REDIRECTS;
        unsafe {
            WinHttpSetOption(
                request.as_raw(),
                WINHTTP_OPTION_DISABLE_FEATURE,
                &disable_redirects as *const u32 as *const c_void,
                size_of::<u32>() as u32,
            );
        }

        if unsafe { WinHttpSendRequest(request.as_raw(), null(), 0, null(), 0, 0, 0) } == 0 {
            return None;
        }
        if unsafe { WinHttpReceiveResponse(request.as_raw(), null_mut()) } == 0 {
            return None;
        }

        let mut status: u32 = 0;
        let mut status_len = size_of::<u32>() as u32;
        let status_ok = unsafe {
            WinHttpQueryHeaders(
                request.as_raw(),
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                &mut status as *mut u32 as *mut c_void,
                &mut status_len,
                null_mut(),
            )
        } != 0;
        if !status_ok {
            return None;
        }

        if (300..400).contains(&status) {
            let mut buf = [0u16; 4096];
            let mut buf_bytes = (buf.len() * size_of::<u16>()) as u32;
            let loc_ok = unsafe {
                WinHttpQueryHeaders(
                    request.as_raw(),
                    WINHTTP_QUERY_LOCATION,
                    null(),
                    buf.as_mut_ptr() as *mut c_void,
                    &mut buf_bytes,
                    null_mut(),
                )
            } != 0;
            if !loc_ok || buf_bytes == 0 {
                return None;
            }
            let u16_len = (buf_bytes as usize / size_of::<u16>()).min(buf.len());
            let next_url = String::from_utf16_lossy(&buf[..u16_len])
                .trim_end_matches('\0')
                .to_string();
            current_url = next_url;
            continue;
        }

        if status != 200 {
            return None;
        }

        let mut body = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let mut read_bytes = 0u32;
            let ok = unsafe {
                WinHttpReadData(
                    request.as_raw(),
                    chunk.as_mut_ptr() as *mut c_void,
                    chunk.len() as u32,
                    &mut read_bytes,
                )
            } != 0;
            if !ok {
                return None;
            }
            if read_bytes == 0 {
                break;
            }
            if body.len().saturating_add(read_bytes as usize) > max_bytes {
                return None;
            }
            body.extend_from_slice(&chunk[..read_bytes as usize]);
        }
        return Some(body);
    }
    None
}

/// Remove leftover `<exe>.old` binary from a previous self-update.
pub fn cleanup_old_binary() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    cleanup_update_stages(&exe);
    let mut old_os = exe.into_os_string();
    old_os.push(".old");
    let old_path = std::path::PathBuf::from(old_os);
    for i in 0..5 {
        if !old_path.exists() || std::fs::remove_file(&old_path).is_ok() {
            break;
        }
        if i < 4 {
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    }
}

/// Returns `true` when the running binary looks like a local `cargo` build (`target\debug` or `target\release`).
pub fn is_current_exe_dev_build() -> bool {
    std::env::current_exe()
        .map(|p| crate::config::is_dev_build_path(&p.to_string_lossy()))
        .unwrap_or(true)
}

/// Returns `true` when enough time has elapsed (or clock jumped backward) to run a background update check.
pub fn is_update_check_due(now: u64, last: u64, interval_secs: u64) -> bool {
    now == 0
        || last == 0
        || now.saturating_sub(last) >= interval_secs
        || last > now.saturating_add(interval_secs)
}

const STAGE_SUFFIX: &str = "stage.exe";

fn update_event_name(token: &str, phase: &str) -> Vec<u16> {
    to_wide(&format!("Local\\BatTray.Update.{token}.{phase}"))
}

struct UpdateHandle(HANDLE);

impl UpdateHandle {
    fn new(handle: HANDLE) -> Option<Self> {
        (!handle.is_null()).then_some(Self(handle))
    }

    fn event(token: &str, phase: &str) -> Option<Self> {
        let name = update_event_name(token, phase);
        Self::new(unsafe { CreateEventW(null(), 1, 0, name.as_ptr()) })
    }

    fn wait_for_child(&self, child: &Child, timeout: u32) -> bool {
        let handles = [self.0, child.as_raw_handle().cast()];
        unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout) == WAIT_OBJECT_0 }
    }
}

impl Drop for UpdateHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn update_path(exe: &Path, token: &str, role: &str) -> PathBuf {
    let mut path = exe.as_os_str().to_os_string();
    path.push(format!(".update-{token}.{role}"));
    PathBuf::from(path)
}

fn update_target(stage: &Path, token: &str) -> Option<PathBuf> {
    let (pid, nonce) = token.split_once('-')?;
    pid.parse::<u32>().ok()?;
    nonce.parse::<u128>().ok()?;
    let path: Vec<u16> = stage.as_os_str().encode_wide().collect();
    let suffix: Vec<u16> = format!(".update-{token}.{STAGE_SUFFIX}")
        .encode_utf16()
        .collect();
    let name = path.strip_suffix(suffix.as_slice())?;
    if name.is_empty() {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(name)))
}

fn move_over(from: &Path, to: &Path) -> bool {
    let from: Vec<u16> = from.as_os_str().encode_wide().chain([0]).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        ) != 0
    }
}

fn signal_update_event(token: &str, phase: &str) -> bool {
    let name = update_event_name(token, phase);
    UpdateHandle::new(unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) })
        .is_some_and(|event| unsafe { SetEvent(event.0) != 0 })
}

pub fn signal_update_ready(token: &str) {
    let _ = signal_update_event(token, "installed");
}

fn restart_installed(exe: &Path) {
    let _ = Command::new(exe).arg("--wait-update").spawn();
}

/// The staged copy waits for the old image to close, replaces it, and verifies
/// that the new process has initialized the UI before discarding the backup.
pub fn apply_staged_update(token: &str) -> bool {
    let Ok(stage) = std::env::current_exe() else {
        return false;
    };
    let Some(exe) = update_target(&stage, token) else {
        return false;
    };
    let Some(parent_pid) = token
        .split_once('-')
        .and_then(|(pid, _)| pid.parse::<u32>().ok())
    else {
        return false;
    };
    let Some(parent) =
        UpdateHandle::new(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, parent_pid) })
    else {
        return false;
    };
    let Some(ready) = UpdateHandle::event(token, "installed") else {
        return false;
    };
    let backup = update_path(&exe, token, "backup");
    let replacement = update_path(&exe, token, "replacement");
    // Prepare both complete files before letting the running instance exit.
    if fs::copy(&exe, &backup).is_err()
        || fs::copy(&stage, &replacement).is_err()
        || !signal_update_event(token, "staged")
    {
        let _ = fs::remove_file(&backup);
        let _ = fs::remove_file(&replacement);
        return false;
    }
    if unsafe { WaitForSingleObject(parent.0, INFINITE) } != WAIT_OBJECT_0 {
        return false;
    }

    if !move_over(&replacement, &exe) {
        let _ = fs::remove_file(&replacement);
        let _ = fs::remove_file(&backup);
        restart_installed(&exe);
        return false;
    }

    if let Ok(mut child) = Command::new(&exe)
        .args(["--wait-update", "--update-ready", token])
        .spawn()
    {
        if ready.wait_for_child(&child, 45_000) {
            let _ = fs::remove_file(&backup);
            return true;
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    for _ in 0..10 {
        if move_over(&backup, &exe) {
            restart_installed(&exe);
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    // Preserve the complete backup when an external file lock prevents rollback.
    false
}

fn cleanup_update_stages(exe: &Path) {
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name().and_then(|name| name.to_str()))
    else {
        return;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let prefix = format!("{name}.update-");
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let token = file_name
            .to_str()
            .and_then(|file| file.strip_prefix(&prefix))
            .and_then(|rest| rest.strip_suffix(".stage.exe"));
        if token.is_some_and(|token| update_target(&entry.path(), token).is_some()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Download and verify a release before transferring control to the staged executable.
pub fn download_and_install_update(info: &UpdateInfo) -> SelfUpdateResult {
    let Ok(current_exe) = std::env::current_exe() else {
        return SelfUpdateResult::Failed;
    };
    if crate::config::is_dev_build_path(&current_exe.to_string_lossy()) {
        return SelfUpdateResult::Failed;
    }

    let ua = to_wide(&format!("BatTray/{}", current_version()));
    let Some(session) = WinHttpHandle::new(unsafe {
        WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        )
    }) else {
        return SelfUpdateResult::Failed;
    };

    unsafe {
        WinHttpSetTimeouts(session.as_raw(), 5_000, 10_000, 10_000, 30_000);
    }

    let sums_url = format!(
        "https://github.com/{}/{}/releases/download/{}/SHA256SUMS.txt",
        REPO_OWNER, REPO_NAME, info.tag
    );
    let exe_url = format!(
        "https://github.com/{}/{}/releases/download/{}/battray.exe",
        REPO_OWNER, REPO_NAME, info.tag
    );

    let Some(sums_bytes) = download_https_bytes(&session, &sums_url, 16 * 1024) else {
        return SelfUpdateResult::Failed;
    };
    let Some(expected_hex) = parse_sha256sums_for_exe(&String::from_utf8_lossy(&sums_bytes)) else {
        return SelfUpdateResult::Failed;
    };

    let Some(exe_bytes) = download_https_bytes(&session, &exe_url, 16 * 1024 * 1024) else {
        return SelfUpdateResult::Failed;
    };
    if exe_bytes.len() < 100_000
        || !exe_bytes.starts_with(b"MZ")
        || sha256_hex(&exe_bytes) != expected_hex
    {
        return SelfUpdateResult::Failed;
    }

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let token = format!("{}-{nonce}", std::process::id());
    let stage = update_path(&current_exe, &token, STAGE_SUFFIX);
    let Some(staged) = UpdateHandle::event(&token, "staged") else {
        return SelfUpdateResult::Failed;
    };
    if fs::write(&stage, &exe_bytes).is_err() {
        let _ = fs::remove_file(&stage);
        return SelfUpdateResult::Failed;
    }
    if let Ok(mut child) = Command::new(&stage)
        .args(["--apply-update", &token])
        .spawn()
    {
        if staged.wait_for_child(&child, 15_000) {
            return SelfUpdateResult::Restarting;
        }
        if unsafe { WaitForSingleObject(child.as_raw_handle().cast(), 0) } == WAIT_TIMEOUT {
            let _ = child.kill();
        }
        let _ = child.wait();
    }
    let _ = fs::remove_file(&stage);
    let _ = fs::remove_file(update_path(&current_exe, &token, "backup"));
    let _ = fs::remove_file(update_path(&current_exe, &token, "replacement"));
    SelfUpdateResult::Failed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_major_minor_patch() {
        assert!(is_newer_version("1.1.0", "v1.2.0"));
        assert!(is_newer_version("1.2.0", "v1.10.0"));
        assert!(is_newer_version("1.2.0", "2.0.0"));
        assert!(!is_newer_version("1.2.0", "v1.2.0"));
        assert!(!is_newer_version("1.2.0", "v1.1.9"));
        assert!(!is_newer_version("1.10.0", "v1.2.0"));
        assert!(!is_newer_version("1.2.0", "invalid"));
    }

    #[test]
    fn extracts_tag_from_redirect_location() {
        assert_eq!(
            extract_tag_from_redirect_url("https://github.com/MertBak/battray/releases/tag/v1.2.0"),
            Some("v1.2.0".to_string())
        );
        assert_eq!(
            extract_tag_from_redirect_url(
                "https://github.com/MertBak/battray/releases/tag/v2.0.1?utm=test"
            ),
            Some("v2.0.1".to_string())
        );
        assert_eq!(
            extract_tag_from_redirect_url("https://github.com/MertBak/battray/releases"),
            None
        );
    }

    #[test]
    fn extracts_tag_from_github_api_json() {
        let json = r#"{"url":"https://api.github.com/repos/MertBak/battray/releases/1","tag_name": "v1.3.0","name":"BatTray v1.3.0"}"#;
        assert_eq!(
            extract_tag_from_github_json(json),
            Some("v1.3.0".to_string())
        );
        assert_eq!(
            extract_tag_from_github_json(r#"{"message":"Not Found"}"#),
            None
        );
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn parses_sha256sums_for_battray_exe() {
        let sums =
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  battray.exe\n";
        assert_eq!(
            parse_sha256sums_for_exe(sums),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_string())
        );
        assert_eq!(parse_sha256sums_for_exe("invalid  other.exe\n"), None);
    }

    #[test]
    fn update_check_due_handles_intervals_and_clock_jumps() {
        let interval = 21_600;
        assert!(is_update_check_due(0, 1000, interval));
        assert!(is_update_check_due(1000, 0, interval));
        assert!(!is_update_check_due(10_000, 1_000, interval));
        assert!(is_update_check_due(22_600, 1_000, interval));
        assert!(is_update_check_due(30_000, 1_000, interval));
        assert!(is_update_check_due(1_000, 30_000, interval));
    }

    #[test]
    fn staged_update_resolves_only_its_original_executable() {
        let exe = Path::new(r"C:\Program Files\BatTray\Píl İzleyici.exe");
        let stage = update_path(exe, "12-34", STAGE_SUFFIX);
        assert_eq!(update_target(&stage, "12-34").as_deref(), Some(exe));
        assert!(update_target(&stage, "21-34").is_none());
        assert!(update_target(&stage, "12-?").is_none());
        assert!(update_target(exe, "12-34").is_none());
    }

    #[test]
    fn replacement_and_rollback_keep_the_executable_path() {
        let root = std::env::temp_dir().join(format!("battray-update-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let exe = root.join("app.exe");
        let backup = root.join("backup");
        let replacement = root.join("replacement");
        fs::write(&exe, b"old").unwrap();
        fs::copy(&exe, &backup).unwrap();
        assert!(!move_over(&replacement, &exe));
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        fs::write(&replacement, b"new").unwrap();
        assert!(move_over(&replacement, &exe));
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert!(move_over(&backup, &exe));
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        fs::remove_file(&exe).unwrap();
        fs::remove_dir(&root).unwrap();
    }
}

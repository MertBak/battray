use std::ffi::{OsString, c_void};
use std::fs;
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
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

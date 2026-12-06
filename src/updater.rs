use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_REDIRECTS,
    WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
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
pub fn open_url_in_browser(url: &str) {
    if !url.starts_with("https://github.com/MertBak/battray/") {
        return;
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
        );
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
}

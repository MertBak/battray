use std::ffi::{OsString, c_void};
use std::fs;
use std::io::Write;
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_REDIRECTS,
    WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_PAD_PKCS1, BCRYPT_PKCS1_PADDING_INFO, BCRYPT_RSA_ALGORITHM, BCRYPT_RSAPUBLIC_BLOB,
    BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider, BCryptDestroyKey, BCryptHash,
    BCryptImportKeyPair, BCryptOpenAlgorithmProvider, BCryptVerifySignature,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateEventW, EVENT_MODIFY_STATE, OpenEventW, OpenProcess,
    PROCESS_SYNCHRONIZE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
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

use crate::to_wide;

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Parse a stable three-component release version, optionally prefixed by v.
pub fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let s = s.trim();
    let mut parts = s.strip_prefix(['v', 'V']).unwrap_or(s).split('.');
    let mut number = || {
        let part = parts.next()?;
        if (part.len() > 1 && part.starts_with('0')) || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse::<u32>().ok()
    };
    let version = (number()?, number()?, number()?);
    parts.next().is_none().then_some(version)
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

struct WinHttpRequest {
    // Field order ensures the child request handle drops before its parent connection handle.
    request: WinHttpHandle,
    _connect: WinHttpHandle,
}

fn https_request(
    session: &WinHttpHandle,
    method: &str,
    host: &str,
    path: &str,
    headers: Option<&str>,
    disable_redirects: bool,
) -> Option<(WinHttpRequest, u32)> {
    let host_w = to_wide(host);
    let method_w = to_wide(method);
    let path_w = to_wide(path);
    let headers_w = headers.map(to_wide);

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

    if disable_redirects {
        let opt: u32 = WINHTTP_DISABLE_REDIRECTS;
        if unsafe {
            WinHttpSetOption(
                request.as_raw(),
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&raw const opt).cast(),
                size_of::<u32>() as u32,
            )
        } == 0
        {
            return None;
        }
    }

    let (hdr_ptr, hdr_len) = match &headers_w {
        Some(w) => (w.as_ptr(), u32::MAX),
        None => (null(), 0),
    };
    if unsafe { WinHttpSendRequest(request.as_raw(), hdr_ptr, hdr_len, null(), 0, 0, 0) } == 0 {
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
            (&mut status as *mut u32).cast(),
            &mut status_len,
            null_mut(),
        )
    } != 0;
    if !status_ok {
        return None;
    }
    Some((
        WinHttpRequest {
            request,
            _connect: connect,
        },
        status,
    ))
}

fn query_location(request: &WinHttpHandle) -> Option<String> {
    let mut buf = [0u16; 4096];
    let mut buf_bytes = (buf.len() * size_of::<u16>()) as u32;
    let loc_ok = unsafe {
        WinHttpQueryHeaders(
            request.as_raw(),
            WINHTTP_QUERY_LOCATION,
            null(),
            buf.as_mut_ptr().cast(),
            &mut buf_bytes,
            null_mut(),
        )
    } != 0;
    if !loc_ok || buf_bytes == 0 {
        return None;
    }
    let u16_len = (buf_bytes as usize / size_of::<u16>()).min(buf.len());
    Some(
        String::from_utf16_lossy(&buf[..u16_len])
            .trim_end_matches('\0')
            .to_string(),
    )
}

fn fetch_latest_tag_via_redirect(session: &WinHttpHandle) -> Option<String> {
    let (req, status) = https_request(
        session,
        "HEAD",
        "github.com",
        LATEST_RELEASE_PATH,
        None,
        true,
    )?;
    if !(300..400).contains(&status) {
        return None;
    }
    let location = query_location(&req.request)?;
    extract_tag_from_redirect_url(&location)
}

fn fetch_latest_tag_via_api(session: &WinHttpHandle) -> Option<String> {
    let (req, status) = https_request(
        session,
        "GET",
        "api.github.com",
        API_LATEST_PATH,
        Some("Accept: application/vnd.github+json\r\n"),
        false,
    )?;
    if status != 200 {
        return None;
    }

    // Read at most 32 KB (GitHub latest release JSON header/tag_name is within the first ~1 KB)
    let mut body = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    while body.len() < 32 * 1024 {
        let mut read_bytes = 0u32;
        let ok = unsafe {
            WinHttpReadData(
                req.request.as_raw(),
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

fn parse_sha256sums(text: &str, asset: &str) -> Option<String> {
    let mut result = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(file) = parts.next() else {
            continue;
        };
        if file.eq_ignore_ascii_case(asset)
            && parts.next().is_none()
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && result.replace(hash.to_ascii_lowercase()).is_some()
        {
            return None;
        }
    }
    result
}

fn parse_https_url(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if !matches!(
        host,
        "github.com"
            | "release-assets.githubusercontent.com"
            | "objects.githubusercontent.com"
            | "github-releases.githubusercontent.com"
    ) {
        return None;
    }
    Some((host, path))
}

fn download_https_bytes(session: &WinHttpHandle, url: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let mut current_url = url.to_string();
    for _ in 0..5 {
        let (host, path) = parse_https_url(&current_url)?;
        let (req, status) = https_request(session, "GET", host, path, None, true)?;

        if (300..400).contains(&status) {
            current_url = query_location(&req.request)?;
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
                    req.request.as_raw(),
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

pub enum InstallResult {
    Restarting(UpdateHandoff),
    Failed,
}

const UPDATE_PUBLIC_KEY: &[u8] = include_bytes!("../assets/update-key.bin");

fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    let mut provider = null_mut();
    let mut digest = [0; 32];
    unsafe {
        if BCryptOpenAlgorithmProvider(&mut provider, BCRYPT_SHA256_ALGORITHM, null(), 0) < 0 {
            return None;
        }
        let status = BCryptHash(
            provider,
            null(),
            0,
            data.as_ptr(),
            data.len() as u32,
            digest.as_mut_ptr(),
            digest.len() as u32,
        );
        BCryptCloseAlgorithmProvider(provider, 0);
        (status >= 0).then_some(digest)
    }
}

fn verify_update_manifest(tag: &str, manifest: &[u8], signature: &[u8]) -> bool {
    let mut payload = format!("BatTray-Update {tag}\n").into_bytes();
    payload.extend_from_slice(manifest);
    let Some(digest) = sha256(&payload) else {
        return false;
    };
    let mut provider = null_mut();
    let mut key = null_mut();
    unsafe {
        if BCryptOpenAlgorithmProvider(&mut provider, BCRYPT_RSA_ALGORITHM, null(), 0) < 0 {
            return false;
        }
        let imported = BCryptImportKeyPair(
            provider,
            null_mut(),
            BCRYPT_RSAPUBLIC_BLOB,
            &mut key,
            UPDATE_PUBLIC_KEY.as_ptr(),
            UPDATE_PUBLIC_KEY.len() as u32,
            0,
        ) >= 0;
        let padding = BCRYPT_PKCS1_PADDING_INFO {
            pszAlgId: BCRYPT_SHA256_ALGORITHM,
        };
        let verified = imported
            && BCryptVerifySignature(
                key,
                (&raw const padding).cast(),
                digest.as_ptr(),
                digest.len() as u32,
                signature.as_ptr(),
                signature.len() as u32,
                BCRYPT_PAD_PKCS1,
            ) >= 0;
        if imported {
            BCryptDestroyKey(key);
        }
        BCryptCloseAlgorithmProvider(provider, 0);
        verified
    }
}

fn trusted_download(info: &UpdateInfo, with_setup: bool) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    if !is_safe_tag(&info.tag) || !is_newer_version(current_version(), &info.tag) {
        return None;
    }
    let ua = to_wide(&format!("BatTray/{}", current_version()));
    let session = WinHttpHandle::new(unsafe {
        WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        )
    })?;
    if unsafe { WinHttpSetTimeouts(session.as_raw(), 5_000, 10_000, 10_000, 30_000) } == 0 {
        return None;
    }
    let base = format!(
        "https://github.com/{REPO_OWNER}/{REPO_NAME}/releases/download/{}",
        info.tag
    );
    let manifest = download_https_bytes(&session, &format!("{base}/SHA256SUMS.txt"), 16 * 1024)?;
    let signature = download_https_bytes(&session, &format!("{base}/SHA256SUMS.txt.sig"), 1024)?;
    if !verify_update_manifest(&info.tag, &manifest, &signature) {
        return None;
    }
    let manifest = std::str::from_utf8(&manifest).ok()?;
    let binary = verified_asset(&session, &base, manifest, "battray.exe")?;
    let setup = if with_setup {
        Some(verified_asset(
            &session,
            &base,
            manifest,
            "BatTray-Setup.exe",
        )?)
    } else {
        None
    };
    Some((binary, setup))
}

fn verified_asset(
    session: &WinHttpHandle,
    base: &str,
    manifest: &str,
    name: &str,
) -> Option<Vec<u8>> {
    let expected = parse_sha256sums(manifest, name)?;
    let bytes = download_https_bytes(session, &format!("{base}/{name}"), 32 * 1024 * 1024)?;
    if !bytes.starts_with(b"MZ") {
        return None;
    }
    let actual: String = sha256(&bytes)?
        .into_iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    (actual == expected).then_some(bytes)
}

fn has_setup_receipt(exe: &Path) -> bool {
    const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8E2B6B7C-4F1D-4C2B-9A3E-7D5F2B1A0E91}_is1";
    let key = to_wide(UNINSTALL_KEY);
    let value = to_wide("Inno Setup: App Path");
    let mut buffer = vec![0u16; 32_768];
    let mut size = (buffer.len() * size_of::<u16>()) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result != ERROR_SUCCESS {
        return false;
    }
    let path = &buffer[..size as usize / size_of::<u16>()];
    let Some(end) = path
        .iter()
        .position(|&unit| unit == 0)
        .filter(|&end| end > 0)
    else {
        return false;
    };
    setup_path_matches(exe, Path::new(&OsString::from_wide(&path[..end])))
}

fn setup_path_matches(exe: &Path, registered: &Path) -> bool {
    let Some(parent) = exe.parent() else {
        return false;
    };
    fs::canonicalize(parent)
        .ok()
        .zip(fs::canonicalize(registered).ok())
        .is_some_and(|(parent, registered)| parent == registered)
}

fn write_stage(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

fn unique_update_token() -> Option<String> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("{}-{time}", std::process::id()))
}

pub struct UpdateHandoff {
    child: Child,
    commit: UpdateHandle,
}

impl UpdateHandoff {
    pub fn commit(mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None)) && unsafe { SetEvent(self.commit.0) != 0 }
    }
}

pub fn install_update(info: &UpdateInfo) -> InstallResult {
    install_update_inner(info).map_or(InstallResult::Failed, InstallResult::Restarting)
}

fn install_update_inner(info: &UpdateInfo) -> Option<UpdateHandoff> {
    let exe = std::env::current_exe().ok()?;
    if crate::config::is_dev_build_path(&exe.to_string_lossy()) {
        return None;
    }
    let token = unique_update_token()?;
    let commit = UpdateHandle::event(&token, "commit")?;
    if let Some(scoop) = scoop_home(&exe) {
        return start_managed_scoop_update(&exe, scoop, info, &token, commit);
    }
    let with_setup = managed_store_dir(&exe).is_none() && has_setup_receipt(&exe);
    let (bytes, setup) = trusted_download(info, with_setup)?;
    let stage = update_path(&exe, &token, STAGE_SUFFIX);
    let ready = UpdateHandle::event(&token, "staged")?;
    let installer = update_path(&exe, &token, "setup.exe");
    write_stage(&stage, &bytes).ok()?;
    if let Some(setup) = setup
        && write_stage(&installer, &setup).is_err()
    {
        let _ = fs::remove_file(&stage);
        return None;
    }
    if let Ok(mut child) = Command::new(&stage)
        .args(["--apply-update", &token])
        .spawn()
    {
        if ready.wait_for_child(&child, 15_000) {
            return Some(UpdateHandoff { child, commit });
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = fs::remove_file(&stage);
    if with_setup {
        let _ = fs::remove_file(&installer);
    }
    let _ = fs::remove_file(update_path(&exe, &token, "replacement"));
    let _ = fs::remove_file(update_path(&exe, &token, "backup"));
    None
}

/// Remove leftover `<exe>.old` binary from a previous self-update.
pub fn cleanup_old_binary() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    cleanup_update_artifacts(&exe);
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

// Windows kernel handles are process-wide and this wrapper owns its handle.
unsafe impl Send for UpdateHandle {}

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

fn is_valid_update_token(token: &str) -> bool {
    let Some((pid, nonce)) = token.split_once('-') else {
        return false;
    };
    pid.parse::<u32>().is_ok() && nonce.parse::<u128>().is_ok()
}

fn update_target(stage: &Path, token: &str) -> Option<PathBuf> {
    if !is_valid_update_token(token) {
        return None;
    }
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

fn restart_installed(exe: &Path, failed: bool) {
    let mut command = Command::new(exe);
    command.arg("--wait-update");
    if failed {
        command.arg("--update-failed");
    }
    let _ = command.spawn();
}

fn open_commit_event(token: &str) -> Option<UpdateHandle> {
    let name = update_event_name(token, "commit");
    // SYNCHRONIZE access right (0x0010_0000) for waiting on the event handle.
    const SYNCHRONIZE: u32 = 0x0010_0000;
    UpdateHandle::new(unsafe { OpenEventW(SYNCHRONIZE, 0, name.as_ptr()) })
}

fn await_parent_exit(parent: &UpdateHandle, commit: Option<UpdateHandle>) -> bool {
    // Older BatTray builds only signal readiness. They exit directly after it.
    if let Some(commit) = commit {
        let handles = [commit.0, parent.0];
        if unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, 300_000) } != WAIT_OBJECT_0 {
            return false;
        }
    }
    unsafe { WaitForSingleObject(parent.0, 30_000) == WAIT_OBJECT_0 }
}

fn path_name_is(path: &Path, name: &str) -> bool {
    path.file_name()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case(name))
}

fn store_addon_dir(exe: &Path) -> Option<&Path> {
    let version = exe.parent()?;
    parse_semver(version.file_name()?.to_str()?)?;
    let addon = version.parent()?;
    let root = addon.parent()?;
    (path_name_is(exe, "battray.exe")
        && path_name_is(addon, "battray")
        && (path_name_is(root, "rustyfiles-addons") || path_name_is(root, "addons")))
    .then_some(addon)
}

fn managed_store_dir(exe: &Path) -> Option<&Path> {
    store_addon_dir(exe).filter(|dir| dir.join("installed.json").exists())
}

fn installed_store_version<'a>(json: &'a str, exe: &Path) -> Option<&'a str> {
    // rustyfiles writes a flat object with these two plain ASCII string fields.
    let mut rest = json
        .trim()
        .strip_prefix('{')?
        .trim_end()
        .strip_suffix('}')?;
    let mut version = None;
    let mut name = None;
    loop {
        let (key, after_key) = rest.trim_start().strip_prefix('"')?.split_once('"')?;
        let field = match key {
            "version" => &mut version,
            "exe" => &mut name,
            _ => return None,
        };
        let (value, tail) = after_key
            .trim_start()
            .strip_prefix(':')?
            .trim_start()
            .strip_prefix('"')?
            .split_once('"')?;
        if value.contains(['\\', '\r', '\n']) || field.replace(value).is_some() {
            return None;
        }
        if tail.trim().is_empty() {
            break;
        }
        rest = tail.trim_start().strip_prefix(',')?;
    }
    let version = version?;
    let name = name?;
    (parse_semver(version).is_some()
        && path_name_is(exe, name)
        && path_name_is(exe.parent()?, version))
    .then_some(version)
}

fn apply_store_update(
    stage: &Path,
    old_exe: &Path,
    addon: &Path,
    token: &str,
    parent: &UpdateHandle,
    ready: &UpdateHandle,
) -> Option<()> {
    let manifest = addon.join("installed.json");
    let before = fs::read_to_string(&manifest).ok()?;
    let old_version = installed_store_version(&before, old_exe)?;
    let version = current_version();
    if !is_newer_version(old_version, version) {
        return None;
    }
    let target = addon.join(version).join("battray.exe");
    let update = fs::read(stage).ok()?;
    let target_preexisted = target.exists();
    if target_preexisted {
        if fs::read(&target).ok()? != update {
            return None;
        }
    } else {
        crate::config::write_atomic(&target, &update).ok()?;
    }

    let commit = open_commit_event(token);
    let handoff = signal_update_event(token, "staged");
    if !handoff || !await_parent_exit(parent, commit) {
        if !target_preexisted
            && fs::read_to_string(&manifest).ok().as_deref() == Some(before.as_str())
        {
            let _ = fs::remove_file(target);
        }
        return None;
    }

    if let Ok(mut child) = Command::new(&target)
        .args(["--wait-update", "--update-ready", token])
        .spawn()
    {
        let metadata = format!("{{\"version\":\"{version}\",\"exe\":\"battray.exe\"}}\n");
        if ready.wait_for_child(&child, 45_000)
            && fs::read_to_string(&manifest).ok().as_deref() == Some(before.as_str())
            && crate::config::write_atomic(&manifest, metadata.as_bytes()).is_ok()
        {
            if let Some(target_dir) = target.parent() {
                let _ = sync_store_current_junction(addon, target_dir);
            }
            return Some(());
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    if fs::read_to_string(&manifest).ok().as_deref() == Some(before.as_str()) {
        if !target_preexisted {
            let _ = fs::remove_file(target);
        }
        restart_installed(old_exe, true);
    }
    None
}

fn scoop_home(exe: &Path) -> Option<&Path> {
    let version = exe.parent()?;
    let app = version.parent()?;
    let apps = app.parent()?;
    (path_name_is(app, "battray")
        && path_name_is(apps, "apps")
        && version.join("manifest.json").is_file()
        && version.join("install.json").is_file())
    .then(|| apps.parent())
    .flatten()
}

fn start_managed_scoop_update(
    exe: &Path,
    root: &Path,
    info: &UpdateInfo,
    token: &str,
    commit: UpdateHandle,
) -> Option<UpdateHandoff> {
    let ready = UpdateHandle::event(token, "staged")?;
    let powershell = PathBuf::from(std::env::var_os("SystemRoot")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let run = r"
        $ErrorActionPreference = 'Stop'
        function Find-Scoop {
            $relative = 'apps/scoop/current/bin/scoop.ps1'
            $direct = Join-Path $env:BATTRAY_UPDATE_ROOT $relative
            if (Test-Path -LiteralPath $direct -PathType Leaf) { return $direct }
            $configHome = $env:XDG_CONFIG_HOME
            if (-not $configHome) { $configHome = Join-Path $env:USERPROFILE '.config' }
            $configFile = Join-Path $configHome 'scoop/config.json'
            $configuredRoot = if (Test-Path -LiteralPath $configFile -PathType Leaf) {
                (Get-Content -LiteralPath $configFile -Raw | ConvertFrom-Json).root_path
            }
            $defaultRoot = Join-Path $env:USERPROFILE 'scoop'
            foreach ($candidate in @($env:SCOOP, $configuredRoot, $defaultRoot)) {
                if (-not $candidate) { continue }
                $script = Join-Path $candidate $relative
                if (Test-Path -LiteralPath $script -PathType Leaf) { return $script }
            }
        }
        $scriptPath = Find-Scoop
        if (-not $scriptPath) { exit 1 }
        $globalApp = $scriptPath -ine (Join-Path $env:BATTRAY_UPDATE_ROOT 'apps/scoop/current/bin/scoop.ps1')
        $owner = Get-Process -Id ([int]$env:BATTRAY_UPDATE_PARENT)
        [void]$owner.Handle
        $commit = [Threading.EventWaitHandle]::OpenExisting($env:BATTRAY_UPDATE_COMMIT)
        $ready = [Threading.EventWaitHandle]::OpenExisting($env:BATTRAY_UPDATE_READY)
        [void]$ready.Set()
        $ready.Dispose()
        if (-not $commit.WaitOne(300000)) { exit 1 }
        $commit.Dispose()
        if (-not $owner.WaitForExit(30000)) { exit 1 }

        $current = Join-Path $env:BATTRAY_UPDATE_ROOT 'apps/battray/current'
        $exe = Join-Path $current 'battray.exe'
        $manifest = Join-Path $current 'manifest.json'
        $ok = $false
        try {
            $ps = Join-Path $PSHOME 'powershell.exe'
            $env:BATTRAY_SCOOP_SCRIPT = $scriptPath
            & $ps -NoProfile -NonInteractive -Command '& $env:BATTRAY_SCOOP_SCRIPT update'
            if ($LASTEXITCODE -ne 0) { throw 'Could not refresh Scoop' }
            if ($globalApp) {
                & $ps -NoProfile -NonInteractive -Command '& $env:BATTRAY_SCOOP_SCRIPT update battray --global'
            } else {
                & $ps -NoProfile -NonInteractive -Command '& $env:BATTRAY_SCOOP_SCRIPT update battray'
            }
            if ($LASTEXITCODE -ne 0) { throw 'Could not update BatTray' }
            $actual = (Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json).version
            $ok = $actual -eq $env:BATTRAY_UPDATE_VERSION
        } catch {
            $ok = $false
        } finally {
            if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { $exe = $env:BATTRAY_UPDATE_ORIGINAL }
            if (Test-Path -LiteralPath $exe -PathType Leaf) {
                if ($ok) { Start-Process -FilePath $exe -ArgumentList '--wait-update' }
                else { Start-Process -FilePath $exe -ArgumentList '--wait-update','--update-failed' }
            }
        }
        if (-not $ok) { exit 1 }
    ";
    let event = |phase| format!("Local\\BatTray.Update.{token}.{phase}");
    let mut child = Command::new(powershell)
        .current_dir(root)
        .args(["-NoProfile", "-NonInteractive", "-Command", run])
        .env("BATTRAY_UPDATE_PARENT", std::process::id().to_string())
        .env("BATTRAY_UPDATE_ROOT", root)
        .env("BATTRAY_UPDATE_ORIGINAL", exe)
        .env("BATTRAY_UPDATE_VERSION", &info.version)
        .env("BATTRAY_UPDATE_READY", event("staged"))
        .env("BATTRAY_UPDATE_COMMIT", event("commit"))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    if ready.wait_for_child(&child, 15_000) {
        Some(UpdateHandoff { child, commit })
    } else {
        let _ = child.kill();
        let _ = child.wait();
        None
    }
}

fn apply_setup_update(exe: &Path, token: &str, parent: &UpdateHandle) -> bool {
    let installer = update_path(exe, token, "setup.exe");
    let Some(dir) = exe.parent() else {
        return false;
    };
    let commit = open_commit_event(token);
    if !installer.is_file() || !signal_update_event(token, "staged") {
        return false;
    }
    if !await_parent_exit(parent, commit) {
        let _ = fs::remove_file(installer);
        return false;
    }

    let mut destination = std::ffi::OsString::from("/DIR=");
    destination.push(dir);
    let result = Command::new(&installer)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/BATTRAYUPDATE=1",
        ])
        .arg(destination)
        .status()
        .is_ok_and(|status| status.success());
    let _ = fs::remove_file(installer);
    restart_installed(exe, !result);
    result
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
    if let Some(addon) = managed_store_dir(&exe) {
        return apply_store_update(&stage, &exe, addon, token, &parent, &ready).is_some();
    }
    let setup = update_path(&exe, token, "setup.exe");
    if setup.is_file() && has_setup_receipt(&exe) {
        return apply_setup_update(&exe, token, &parent);
    }
    // Older versions could stage Setup for a portable copy in a shared folder.
    let _ = fs::remove_file(setup);
    let backup = update_path(&exe, token, "backup");
    let replacement = update_path(&exe, token, "replacement");
    // Open the commit event before signaling "staged" so the parent cannot close it first.
    let commit = open_commit_event(token);
    // Prepare both complete files before letting the running instance exit.
    if fs::copy(&exe, &backup).is_err()
        || fs::copy(&stage, &replacement).is_err()
        || !signal_update_event(token, "staged")
    {
        let _ = fs::remove_file(&backup);
        let _ = fs::remove_file(&replacement);
        return false;
    }
    if !await_parent_exit(&parent, commit) {
        let _ = fs::remove_file(&backup);
        let _ = fs::remove_file(&replacement);
        return false;
    }

    let mut moved = false;
    for _ in 0..10 {
        if move_over(&replacement, &exe) {
            moved = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    if !moved {
        let _ = fs::remove_file(&replacement);
        let _ = fs::remove_file(&backup);
        restart_installed(&exe, true);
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
            restart_installed(&exe, true);
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    // Preserve the complete backup when an external file lock prevents rollback.
    false
}

pub fn cleanup_current_update_artifacts() {
    if let Ok(exe) = std::env::current_exe() {
        cleanup_update_artifacts(&exe);
    }
}

const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;

fn sync_store_current_junction(addon: &Path, target: &Path) -> bool {
    let Ok(canonical) = fs::canonicalize(target) else {
        return false;
    };
    let canonical_str = canonical.to_string_lossy();
    let print_str = canonical_str
        .strip_prefix(r"\\?\")
        .unwrap_or(canonical_str.as_ref());
    if print_str.starts_with(r"UNC\") || print_str.starts_with(r"\\") {
        return false;
    }

    let current = addon.join("current");
    if let Ok(meta) = fs::symlink_metadata(&current) {
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) == 0 {
            return false;
        }
        if fs::canonicalize(&current).ok().as_ref() == Some(&canonical) {
            return true;
        }
        if fs::remove_dir(&current).is_err() {
            return false;
        }
    }

    if fs::create_dir(&current).is_err() {
        return false;
    }

    let substitute_str = format!(r"\??\{print_str}");
    let sub_u16: Vec<u16> = substitute_str.encode_utf16().collect();
    let prn_u16: Vec<u16> = print_str.encode_utf16().collect();
    let (Some(sub_bytes), Some(prn_bytes)) = (
        u16::try_from(sub_u16.len().saturating_mul(2)).ok(),
        u16::try_from(prn_u16.len().saturating_mul(2)).ok(),
    ) else {
        let _ = fs::remove_dir(&current);
        return false;
    };
    let (Some(prn_offset), Some(reparse_data_len)) = (
        sub_bytes.checked_add(2),
        8u16.checked_add(sub_bytes)
            .and_then(|v| v.checked_add(2))
            .and_then(|v| v.checked_add(prn_bytes))
            .and_then(|v| v.checked_add(2)),
    ) else {
        let _ = fs::remove_dir(&current);
        return false;
    };

    let mut buf = Vec::with_capacity(8 + reparse_data_len as usize);
    buf.extend_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    buf.extend_from_slice(&reparse_data_len.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes()); // ReparseDataLength + Reserved
    buf.extend_from_slice(&0u16.to_le_bytes()); // SubstituteNameOffset
    buf.extend_from_slice(&sub_bytes.to_le_bytes()); // SubstituteNameLength
    buf.extend_from_slice(&prn_offset.to_le_bytes()); // PrintNameOffset
    buf.extend_from_slice(&prn_bytes.to_le_bytes()); // PrintNameLength
    for unit in sub_u16 {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());
    for unit in prn_u16 {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());

    let current_w = to_wide(&current.to_string_lossy());
    let ok = unsafe {
        let handle = CreateFileW(
            current_w.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            false
        } else {
            let mut returned = 0u32;
            let res = DeviceIoControl(
                handle,
                FSCTL_SET_REPARSE_POINT,
                buf.as_ptr().cast(),
                buf.len() as u32,
                null_mut(),
                0,
                &mut returned,
                null_mut(),
            );
            CloseHandle(handle);
            res != 0
        }
    };
    if !ok {
        let _ = fs::remove_dir(&current);
    }
    ok
}

fn is_allowed_store_file(name: &str) -> bool {
    if name.eq_ignore_ascii_case("battray.exe") {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("battray.exe.update-") else {
        return false;
    };
    let token = rest
        .strip_suffix(".stage.exe")
        .or_else(|| rest.strip_suffix(".setup.exe"))
        .or_else(|| rest.strip_suffix(".replacement"));
    token.is_some_and(is_valid_update_token)
}

fn remove_old_store_version_dir(dir: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return false;
    };
    if !meta.is_dir() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(entry_meta) = fs::symlink_metadata(&path) else {
            return false;
        };
        if !entry_meta.is_file()
            || (entry_meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        {
            return false;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            return false;
        };
        if !is_allowed_store_file(&name) {
            return false;
        }
        files.push(path);
    }
    for file in files {
        if fs::remove_file(&file).is_err() {
            return false;
        }
    }
    fs::remove_dir(dir).is_ok()
}

fn cleanup_update_artifacts(exe: &Path) {
    cleanup_update_stages(exe);
    let Some(addon) = store_addon_dir(exe) else {
        return;
    };
    let active_verified = managed_store_dir(exe).is_some()
        && fs::read_to_string(addon.join("installed.json"))
            .ok()
            .as_deref()
            .and_then(|json| installed_store_version(json, exe))
            .is_some();
    if active_verified && let Some(active_dir) = exe.parent() {
        let _ = sync_store_current_junction(addon, active_dir);
    }
    if let Ok(entries) = fs::read_dir(addon) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir())
                && entry.file_name().to_str().and_then(parse_semver).is_some()
                && Some(entry.path().as_path()) != exe.parent()
            {
                cleanup_update_stages(&entry.path().join("battray.exe"));
                if active_verified {
                    let _ = remove_old_store_version_dir(&entry.path());
                }
            }
        }
    }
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
            .and_then(|rest| {
                rest.strip_suffix(".stage.exe")
                    .or_else(|| rest.strip_suffix(".setup.exe"))
                    .or_else(|| rest.strip_suffix(".replacement"))
            });
        if token.is_some_and(is_valid_update_token) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_channel_recognizes_current_and_legacy_rustyfiles_layouts() {
        let installed = r#"{"version":"2.11.1","exe":"battray.exe"}"#;
        for location in [
            r"C:\Data\rustyfiles-addons\battray\2.11.1\battray.exe",
            r"C:\Data\rustyfiles\addons\battray\2.11.1\BatTray.exe",
        ] {
            let exe = Path::new(location);
            assert!(store_addon_dir(exe).is_some());
            assert_eq!(installed_store_version(installed, exe), Some("2.11.1"));
            assert_eq!(
                installed_store_version(r#"{"version":"2.11.0","exe":"battray.exe"}"#, exe),
                None
            );
        }
        assert!(store_addon_dir(Path::new(r"C:\Tools\battray.exe")).is_none());
    }

    #[test]
    fn manifest_signature_binds_the_release_tag_and_every_manifest_byte() {
        // The fixture signs only the literal test message below.
        let signature = include_bytes!("../assets/update-test.sig");
        let manifest = b"test-manifest\n";
        assert!(verify_update_manifest("v99.0.0", manifest, signature));
        assert!(!verify_update_manifest("v99.0.1", manifest, signature));
        assert!(!verify_update_manifest(
            "v99.0.0",
            b"test-manifest\r\n",
            signature
        ));
        assert!(!verify_update_manifest(
            "v99.0.0",
            manifest,
            &signature[..383]
        ));
    }

    #[test]
    fn hashes_downloads_and_rejects_untrusted_redirects() {
        let hash = sha256(b"abc").unwrap();
        let text: String = hash.into_iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(
            text,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            parse_sha256sums(&format!("{text}  battray.exe"), "battray.exe"),
            Some(text)
        );
        assert!(
            parse_https_url("https://release-assets.githubusercontent.com/repos/test").is_some()
        );
        assert!(parse_https_url("http://github.com/test").is_none());
        assert!(parse_https_url("https://example.com/test").is_none());
    }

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
    #[test]
    fn audit_store_success_leaves_old_stager_outside_cleanups_scope() {
        let root = std::env::temp_dir().join(format!(
            "battray-audit-stage-{}",
            unique_update_token().unwrap()
        ));
        let store = root.join("rustyfiles-addons").join("battray");
        let old = store.join("2.12.0").join("battray.exe");
        let new = store.join("2.12.1").join("battray.exe");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::create_dir_all(new.parent().unwrap()).unwrap();
        let stage = update_path(&old, "12-34", STAGE_SUFFIX);
        fs::write(&stage, b"fixture").unwrap();
        cleanup_update_artifacts(&new);
        let stage_exists = stage.exists();
        fs::remove_dir_all(&root).unwrap();
        assert!(
            !stage_exists,
            "startup cleanup only checks the new version directory"
        );
    }

    #[test]
    fn audit_store_receipt_corrupt_document_should_not_be_accepted() {
        let file = Path::new(r"C:\local\rustyfiles-addons\battray\2.12.0\battray.exe");
        assert_eq!(
            installed_store_version(r#"{"version":"2.12.0","exe":"battray.exe""#, file),
            None
        );
    }

    #[test]
    fn audit_stable_update_requires_exact_version_shape() {
        assert!(!is_newer_version("2.12.1", "v2.13.0.99"));
        assert!(!is_newer_version("2.12.1", "v2.13.0-beta.1"));
    }

    #[test]
    fn setup_channel_requires_the_registered_installation_directory() {
        let root = std::env::temp_dir().join(format!(
            "battray-receipt-{}",
            unique_update_token().unwrap()
        ));
        let portable = root.join("tools");
        let installed = root.join("installed");
        let addon = portable.join("addons").join("battray");
        let version = addon.join("2.12.3");
        for dir in [&portable, &installed, &version] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(portable.join("unins000.exe"), b"unrelated").unwrap();
        fs::write(portable.join("unins000.dat"), b"unrelated").unwrap();
        let portable_exe = portable.join("battray.exe");
        let add_on_exe = version.join("battray.exe");
        assert!(!setup_path_matches(&portable_exe, &installed));
        assert!(setup_path_matches(
            &installed.join("BatTray.exe"),
            &installed
        ));
        assert!(managed_store_dir(&add_on_exe).is_none());
        fs::write(
            addon.join("installed.json"),
            br#"{"version":"2.12.3","exe":"battray.exe"}"#,
        )
        .unwrap();
        assert_eq!(managed_store_dir(&add_on_exe), Some(addon.as_path()));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn cleanup_update_stages_removes_orphaned_stage_setup_and_replacement_only() {
        let root = std::env::temp_dir().join(format!("battray-cleanup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let exe = root.join("battray.exe");
        let token = "1234-567890";
        let stage = update_path(&exe, token, STAGE_SUFFIX);
        let setup = update_path(&exe, token, "setup.exe");
        let replacement = update_path(&exe, token, "replacement");
        let backup = update_path(&exe, token, "backup");
        let invalid = root.join("battray.exe.update-badtoken.setup.exe");
        for file in [&stage, &setup, &replacement, &backup, &invalid] {
            fs::write(file, b"fixture").unwrap();
        }
        cleanup_update_stages(&exe);
        assert!(!stage.exists());
        assert!(!setup.exists());
        assert!(!replacement.exists());
        assert!(backup.exists());
        assert!(invalid.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn store_cleanup_updates_current_junction_and_prunes_old_versions() {
        let root = std::env::temp_dir().join(format!(
            "battray-store-prune-{}",
            unique_update_token().unwrap()
        ));
        let addon = root.join("rustyfiles-addons").join("battray");
        let old_dir = addon.join("2.30.3");
        let user_dir = addon.join("2.30.5");
        let new_dir = addon.join("2.31.2");
        for dir in [&old_dir, &user_dir, &new_dir] {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join("battray.exe"), b"fixture").unwrap();
        }
        fs::write(user_dir.join("config.ini"), b"keep=1\n").unwrap();
        fs::write(
            addon.join("installed.json"),
            br#"{"version":"2.31.2","exe":"battray.exe"}"#,
        )
        .unwrap();
        assert!(sync_store_current_junction(&addon, &old_dir));

        cleanup_update_artifacts(&new_dir.join("battray.exe"));

        assert!(!old_dir.exists());
        assert!(user_dir.exists());
        assert!(new_dir.exists());
        assert_eq!(
            fs::canonicalize(addon.join("current")).ok(),
            fs::canonicalize(&new_dir).ok()
        );
        let _ = fs::remove_dir(addon.join("current"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn store_cleanup_skips_pruning_when_running_stale_version() {
        let root = std::env::temp_dir().join(format!(
            "battray-store-stale-{}",
            unique_update_token().unwrap()
        ));
        let addon = root.join("rustyfiles-addons").join("battray");
        let old_dir = addon.join("2.30.3");
        let new_dir = addon.join("2.31.2");
        fs::create_dir_all(&old_dir).unwrap();
        fs::create_dir_all(&new_dir).unwrap();
        fs::write(old_dir.join("battray.exe"), b"old").unwrap();
        fs::write(new_dir.join("battray.exe"), b"new").unwrap();
        fs::write(
            addon.join("installed.json"),
            br#"{"version":"2.31.2","exe":"battray.exe"}"#,
        )
        .unwrap();
        assert!(sync_store_current_junction(&addon, &new_dir));

        cleanup_update_artifacts(&old_dir.join("battray.exe"));

        assert!(old_dir.exists());
        assert!(new_dir.exists());
        assert_eq!(
            fs::canonicalize(addon.join("current")).ok(),
            fs::canonicalize(&new_dir).ok()
        );
        let _ = fs::remove_dir(addon.join("current"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn store_junction_never_overwrites_regular_current_directory() {
        let root = std::env::temp_dir().join(format!(
            "battray-store-regular-{}",
            unique_update_token().unwrap()
        ));
        let addon = root.join("rustyfiles-addons").join("battray");
        let current = addon.join("current");
        let new_dir = addon.join("2.31.2");
        fs::create_dir_all(&current).unwrap();
        fs::create_dir_all(&new_dir).unwrap();
        fs::write(current.join("keep.txt"), b"user-data").unwrap();

        assert!(!sync_store_current_junction(&addon, &new_dir));
        assert!(current.join("keep.txt").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}

use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use windows_sys::Win32::Networking::WinHttp::{
    URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
    WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_CUSTOM, WINHTTP_QUERY_ETAG,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_RETRY_AFTER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect,
    WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_QWORD,
    REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};

use crate::payload::{CardItem, QrKind};
use crate::win_util::to_wide;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = "https://github.com/vluzrmos/qr-gen";
const GITHUB_WEB_LATEST_RELEASE_URL: &str = "https://github.com/vluzrmos/qr-gen/releases/latest";
const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/vluzrmos/qr-gen/releases/latest";

pub const AUTO_UPDATE_INTERVAL_SECS: u64 = 12 * 60 * 60;
pub const BACKOFF_MIN_SECS: u64 = 60;
pub const BACKOFF_MAX_SECS: u64 = 86_400;
pub const BACKOFF_DEFAULT_SECS: u64 = 3_600;

const PORTABLE_ASSET_NAME: &str = "qr-gen-portable-x64.exe";
const INSTALLER_ASSET_NAME: &str = "qr-gen-setup-x64.exe";
const CHECKSUMS_ASSET_NAME: &str = "SHA256SUMS.txt";

const REG_SUBKEY: &str = "Software\\QrGen";
const REG_VALUE_AUTO_UPDATE: &str = "AutoUpdateCheck";
const REG_VALUE_LAST_UPDATE_CHECK: &str = "LastUpdateCheck";
const REG_VALUE_LAST_UPDATE_ETAG: &str = "LastUpdateEtag";
const REG_VALUE_UPDATE_BACKOFF_UNTIL: &str = "UpdateBackoffUntil";
const REG_VALUE_MINIMIZE_TO_TRAY: &str = "MinimizeToTrayOnClose";
const REG_VALUE_START_WITH_WINDOWS: &str = "StartWithWindows";
const REG_VALUE_MAIN_CARDS_MASK: &str = "VisibleMainCardsMask";
const REG_VALUE_CARD_ORDER: &str = "CardOrder";
const REG_VALUE_CAMERA: &str = "PreferredCamera";
const REG_RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const REG_RUN_VALUE_NAME: &str = "QrGen";
const INTERNET_SCHEME_HTTPS: i32 = 2;

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub tag_name: String,
    pub html_url: String,
    pub release_notes: String,
    pub portable_url: Option<String>,
    pub installer_url: Option<String>,
    pub checksums_url: Option<String>,
}

#[derive(Debug)]
pub enum CheckOutcome {
    UpdateAvailable { info: UpdateInfo },
    UpToDate,
    Skipped,
    Error(String),
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

struct HttpResponse {
    status: u32,
    body: Vec<u8>,
    etag: Option<String>,
    location: Option<String>,
    retry_after: Option<String>,
    ratelimit_reset: Option<String>,
}

fn read_reg_bool(value_name: &str, default: bool) -> bool {
    unsafe {
        let subkey = to_wide(REG_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return default;
        }
        let val_name = to_wide(value_name);
        let mut val_type: u32 = 0;
        let mut data: u32 = 0;
        let mut data_len: u32 = std::mem::size_of::<u32>() as u32;
        let rc = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut val_type,
            &mut data as *mut u32 as *mut u8,
            &mut data_len,
        );
        RegCloseKey(hkey);
        if rc == 0 && val_type == REG_DWORD {
            data != 0
        } else {
            default
        }
    }
}

fn write_reg_bool(value_name: &str, enabled: bool) {
    unsafe {
        let subkey = to_wide(REG_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            null(),
            &mut hkey,
            null_mut(),
        ) != 0
        {
            return;
        }
        let val_name = to_wide(value_name);
        let data: u32 = if enabled { 1 } else { 0 };
        RegSetValueExW(
            hkey,
            val_name.as_ptr(),
            0,
            REG_DWORD,
            &data as *const u32 as *const u8,
            std::mem::size_of::<u32>() as u32,
        );
        RegCloseKey(hkey);
    }
}

fn read_reg_u64(value_name: &str) -> u64 {
    unsafe {
        let subkey = to_wide(REG_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return 0;
        }
        let val_name = to_wide(value_name);
        let mut val_type: u32 = 0;
        let mut buf = [0u8; 8];
        let mut data_len: u32 = buf.len() as u32;
        let rc = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut val_type,
            buf.as_mut_ptr(),
            &mut data_len,
        );
        RegCloseKey(hkey);
        if rc == 0 && val_type == REG_QWORD && data_len as usize == 8 {
            u64::from_le_bytes(buf)
        } else {
            0
        }
    }
}

fn write_reg_u64(value_name: &str, value: u64) {
    unsafe {
        let subkey = to_wide(REG_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            null(),
            &mut hkey,
            null_mut(),
        ) != 0
        {
            return;
        }
        let val_name = to_wide(value_name);
        let bytes = value.to_le_bytes();
        RegSetValueExW(
            hkey,
            val_name.as_ptr(),
            0,
            REG_QWORD,
            bytes.as_ptr(),
            bytes.len() as u32,
        );
        RegCloseKey(hkey);
    }
}

fn read_reg_string(value_name: &str) -> Option<String> {
    unsafe {
        let subkey = to_wide(REG_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let val_name = to_wide(value_name);
        let mut val_type: u32 = 0;
        let mut buf = vec![0u16; 512];
        let mut byte_len: u32 = (buf.len() * 2) as u32;
        let rc = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut val_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        );
        RegCloseKey(hkey);
        if rc == 0 && val_type == REG_SZ && byte_len >= 2 {
            let chars = (byte_len as usize) / 2;
            let raw = String::from_utf16_lossy(&buf[..chars]);
            let trimmed = raw.trim_matches('\0').trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        } else {
            None
        }
    }
}

fn write_reg_string(value_name: &str, value: &str) {
    unsafe {
        let subkey = to_wide(REG_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            null(),
            &mut hkey,
            null_mut(),
        ) != 0
        {
            return;
        }
        let val_name = to_wide(value_name);
        let w = to_wide(value);
        let byte_len = (w.len() * std::mem::size_of::<u16>()) as u32;
        RegSetValueExW(
            hkey,
            val_name.as_ptr(),
            0,
            REG_SZ,
            w.as_ptr() as *const u8,
            byte_len,
        );
        RegCloseKey(hkey);
    }
}

/// Device link of the camera last chosen by the user in the reader.
pub fn load_preferred_camera() -> Option<String> {
    read_reg_string(REG_VALUE_CAMERA)
}

pub fn save_preferred_camera(link: &str) {
    write_reg_string(REG_VALUE_CAMERA, link);
}

pub fn load_last_update_check() -> u64 {
    read_reg_u64(REG_VALUE_LAST_UPDATE_CHECK)
}

pub fn save_last_update_check(ts: u64) {
    write_reg_u64(REG_VALUE_LAST_UPDATE_CHECK, ts);
}

pub fn load_last_update_etag() -> Option<String> {
    read_reg_string(REG_VALUE_LAST_UPDATE_ETAG)
}

pub fn save_last_update_etag(etag: &str) {
    write_reg_string(REG_VALUE_LAST_UPDATE_ETAG, etag);
}

pub fn load_update_backoff_until() -> u64 {
    read_reg_u64(REG_VALUE_UPDATE_BACKOFF_UNTIL)
}

pub fn save_update_backoff_until(ts: u64) {
    write_reg_u64(REG_VALUE_UPDATE_BACKOFF_UNTIL, ts);
}

/// Reads the persisted auto-update preference from HKCU\Software\QrGen.
/// Defaults to `false` (disabled by default — 100% offline until enabled by the user).
pub fn is_auto_update_enabled() -> bool {
    read_reg_bool(REG_VALUE_AUTO_UPDATE, false)
}

pub fn set_auto_update_enabled(enabled: bool) {
    write_reg_bool(REG_VALUE_AUTO_UPDATE, enabled);
}

/// Whether clicking the window close button hides to the system tray instead of exiting.
/// Defaults to `false` (closing the window exits the app).
pub fn is_minimize_to_tray_enabled() -> bool {
    read_reg_bool(REG_VALUE_MINIMIZE_TO_TRAY, false)
}

pub fn set_minimize_to_tray_enabled(enabled: bool) {
    write_reg_bool(REG_VALUE_MINIMIZE_TO_TRAY, enabled);
}

/// Whether the app is configured to launch automatically with Windows (hidden in tray via `--tray`).
/// Defaults to `false`.
pub fn is_start_with_windows_enabled() -> bool {
    read_reg_bool(REG_VALUE_START_WITH_WINDOWS, false)
}

pub fn load_main_cards_mask() -> u32 {
    unsafe {
        let subkey = to_wide(REG_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return QrKind::DEFAULT_MAIN_MASK;
        }
        let val_name = to_wide(REG_VALUE_MAIN_CARDS_MASK);
        let mut val_type: u32 = 0;
        let mut data: u32 = 0;
        let mut data_len: u32 = std::mem::size_of::<u32>() as u32;
        let rc = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut val_type,
            &mut data as *mut u32 as *mut u8,
            &mut data_len,
        );
        RegCloseKey(hkey);
        if rc == 0 && val_type == REG_DWORD {
            data & 0x0FFF
        } else {
            QrKind::DEFAULT_MAIN_MASK
        }
    }
}

pub fn save_main_cards_mask(mask: u32) {
    unsafe {
        let subkey = to_wide(REG_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            null(),
            &mut hkey,
            null_mut(),
        ) != 0
        {
            return;
        }
        let val_name = to_wide(REG_VALUE_MAIN_CARDS_MASK);
        let data: u32 = mask & 0x0FFF;
        RegSetValueExW(
            hkey,
            val_name.as_ptr(),
            0,
            REG_DWORD,
            &data as *const u32 as *const u8,
            std::mem::size_of::<u32>() as u32,
        );
        RegCloseKey(hkey);
    }
}

pub fn load_card_order() -> Vec<CardItem> {
    unsafe {
        let subkey = to_wide(REG_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return CardItem::default_order();
        }
        let val_name = to_wide(REG_VALUE_CARD_ORDER);
        let mut val_type: u32 = 0;
        let mut buf = vec![0u16; 256];
        let mut byte_len: u32 = (buf.len() * 2) as u32;
        let rc = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut val_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        );
        RegCloseKey(hkey);
        if rc == 0 && val_type == REG_SZ && byte_len >= 2 {
            let chars = (byte_len as usize) / 2;
            let raw = String::from_utf16_lossy(&buf[..chars]);
            let ids: Vec<u8> = raw
                .trim_matches('\0')
                .split(',')
                .filter_map(|p| p.trim().parse::<u8>().ok())
                .collect();
            CardItem::normalize_order(&ids)
        } else {
            CardItem::default_order()
        }
    }
}

pub fn save_card_order(order: &[CardItem]) {
    let serialized: String = order
        .iter()
        .map(|item| item.id().to_string())
        .collect::<Vec<_>>()
        .join(",");
    unsafe {
        let subkey = to_wide(REG_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            null(),
            &mut hkey,
            null_mut(),
        ) != 0
        {
            return;
        }
        let val_name = to_wide(REG_VALUE_CARD_ORDER);
        let w = to_wide(&serialized);
        let byte_len = (w.len() * std::mem::size_of::<u16>()) as u32;
        RegSetValueExW(
            hkey,
            val_name.as_ptr(),
            0,
            REG_SZ,
            w.as_ptr() as *const u8,
            byte_len,
        );
        RegCloseKey(hkey);
    }
}

pub fn set_start_with_windows_enabled(enabled: bool) {
    write_reg_bool(REG_VALUE_START_WITH_WINDOWS, enabled);
    unsafe {
        let run_subkey = to_wide(REG_RUN_SUBKEY);
        let mut run_key: HKEY = null_mut();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            run_subkey.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            null(),
            &mut run_key,
            null_mut(),
        ) == 0
        {
            let run_val = to_wide(REG_RUN_VALUE_NAME);
            if enabled {
                if let Ok(exe) = std::env::current_exe() {
                    let cmd = format!("\"{}\" --tray", exe.display());
                    let cmd_w = to_wide(&cmd);
                    let byte_len = (cmd_w.len() * std::mem::size_of::<u16>()) as u32;
                    RegSetValueExW(
                        run_key,
                        run_val.as_ptr(),
                        0,
                        REG_SZ,
                        cmd_w.as_ptr() as *const u8,
                        byte_len,
                    );
                }
            } else {
                RegDeleteValueW(run_key, run_val.as_ptr());
            }
            RegCloseKey(run_key);
        }
    }
}

pub fn cleanup_old_portable_binary() {
    if let Ok(exe) = std::env::current_exe() {
        let old = append_ext(&exe, "old");
        if old.exists() {
            let _ = std::fs::remove_file(&old);
        }
    }
}

pub fn is_installed_mode() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|dir| dir.join("unins000.exe").exists()))
        .unwrap_or(false)
}

pub fn parse_semver(tag: &str) -> Option<(u32, u32, u32)> {
    let cleaned = tag.trim().trim_start_matches(['v', 'V']);
    let core = cleaned.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(remote_tag: &str, current: &str) -> bool {
    match (parse_semver(remote_tag), parse_semver(current)) {
        (Some(remote), Some(curr)) => remote > curr,
        _ => false,
    }
}

fn parse_release_json(json_bytes: &[u8]) -> Result<UpdateInfo, String> {
    let rel: GhRelease = serde_json::from_slice(json_bytes)
        .map_err(|e| format!("Resposta inválida da API do GitHub: {e}"))?;

    let version = rel.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
    let portable_url = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(PORTABLE_ASSET_NAME))
        .map(|a| a.browser_download_url.clone());
    let installer_url = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(INSTALLER_ASSET_NAME))
        .map(|a| a.browser_download_url.clone());
    let checksums_url = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(CHECKSUMS_ASSET_NAME))
        .map(|a| a.browser_download_url.clone());

    Ok(UpdateInfo {
        version,
        tag_name: rel.tag_name,
        html_url: rel.html_url,
        release_notes: rel.body.trim().to_string(),
        portable_url,
        installer_url,
        checksums_url,
    })
}

pub fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Computes the startup delay in milliseconds with per-PID jitter: `45s + (pid % 60)s`.
pub fn startup_check_delay_ms(pid: u32) -> u32 {
    (45 + (pid % 60)) * 1000
}

/// Extracts the release tag from a GitHub `/releases/tag/<tag>` redirect `Location` header.
pub fn extract_tag_from_location(location: &str) -> Option<String> {
    let trimmed = location.trim();
    let without_fragment = trimmed.split('#').next()?;
    let without_query = without_fragment.split('?').next()?;
    let (_, after) = without_query.split_once("/releases/tag/")?;
    let tag = after.trim_end_matches('/').trim();
    if tag.is_empty() || tag.contains('/') {
        None
    } else {
        Some(tag.to_string())
    }
}

/// Builds deterministic GitHub Release download URLs from a tag without hitting `api.github.com`.
pub fn build_fallback_update_info(tag: &str) -> UpdateInfo {
    let tag_trimmed = tag.trim();
    let version = tag_trimmed.trim_start_matches(['v', 'V']).to_string();
    let base_download = format!("{REPO_URL}/releases/download/{tag_trimmed}");
    UpdateInfo {
        version,
        tag_name: tag_trimmed.to_string(),
        html_url: format!("{REPO_URL}/releases/tag/{tag_trimmed}"),
        release_notes: String::new(),
        portable_url: Some(format!("{base_download}/{PORTABLE_ASSET_NAME}")),
        installer_url: Some(format!("{base_download}/{INSTALLER_ASSET_NAME}")),
        checksums_url: Some(format!("{base_download}/{CHECKSUMS_ASSET_NAME}")),
    }
}

fn merge_api_release_with_fallback(api_info: UpdateInfo, fallback: UpdateInfo) -> UpdateInfo {
    if !is_newer_version(&api_info.tag_name, CURRENT_VERSION) {
        return fallback;
    }
    if api_info.tag_name.eq_ignore_ascii_case(&fallback.tag_name) {
        UpdateInfo {
            version: api_info.version,
            tag_name: api_info.tag_name,
            html_url: if api_info.html_url.trim().is_empty() {
                fallback.html_url
            } else {
                api_info.html_url
            },
            release_notes: api_info.release_notes,
            portable_url: api_info.portable_url.or(fallback.portable_url),
            installer_url: api_info.installer_url.or(fallback.installer_url),
            checksums_url: api_info.checksums_url.or(fallback.checksums_url),
        }
    } else {
        api_info
    }
}

/// Returns whether an update check should execute given elapsed interval and active backoff.
pub fn should_run_scheduled_check(
    now_secs: u64,
    last_check_secs: u64,
    backoff_until_secs: u64,
    manual: bool,
) -> bool {
    if manual {
        return true;
    }
    if now_secs < backoff_until_secs {
        return false;
    }
    now_secs.saturating_sub(last_check_secs) >= AUTO_UPDATE_INTERVAL_SECS
}

pub fn is_scheduled_check_due() -> bool {
    should_run_scheduled_check(
        current_unix_secs(),
        load_last_update_check(),
        load_update_backoff_until(),
        false,
    )
}

/// Computes `UpdateBackoffUntil` timestamp on HTTP 403/429 responses.
pub fn compute_backoff_until(
    now_secs: u64,
    retry_after: Option<&str>,
    ratelimit_reset: Option<&str>,
) -> u64 {
    if let Some(secs) = retry_after.and_then(|s| s.trim().parse::<u64>().ok()) {
        return now_secs.saturating_add(secs.clamp(BACKOFF_MIN_SECS, BACKOFF_MAX_SECS));
    }
    if let Some(reset_ts) = ratelimit_reset.and_then(|s| s.trim().parse::<u64>().ok()) {
        if reset_ts > now_secs {
            return reset_ts
                .saturating_add(5)
                .min(now_secs.saturating_add(BACKOFF_MAX_SECS));
        }
    }
    now_secs.saturating_add(BACKOFF_DEFAULT_SECS)
}

pub fn check_for_update(manual: bool) -> CheckOutcome {
    let now = current_unix_secs();
    if !manual
        && !should_run_scheduled_check(
            now,
            load_last_update_check(),
            load_update_backoff_until(),
            false,
        )
    {
        return CheckOutcome::Skipped;
    }

    let head_resp =
        match winhttp_request("HEAD", GITHUB_WEB_LATEST_RELEASE_URL, None, false, false) {
            Ok(r) => r,
            Err(e) => return CheckOutcome::Error(e),
        };

    save_last_update_check(now);

    match head_resp.status {
        403 | 429 => {
            let backoff = compute_backoff_until(
                now,
                head_resp.retry_after.as_deref(),
                head_resp.ratelimit_reset.as_deref(),
            );
            save_update_backoff_until(backoff);
            CheckOutcome::Error(format!(
                "GitHub retornou HTTP {} ao verificar atualizações.",
                head_resp.status
            ))
        }
        200 | 404 => CheckOutcome::UpToDate,
        301 | 302 | 303 | 307 | 308 => {
            let Some(tag) = head_resp
                .location
                .as_deref()
                .and_then(extract_tag_from_location)
            else {
                return CheckOutcome::UpToDate;
            };

            if !is_newer_version(&tag, CURRENT_VERSION) {
                return CheckOutcome::UpToDate;
            }

            let fallback = build_fallback_update_info(&tag);

            if now < load_update_backoff_until() {
                return CheckOutcome::UpdateAvailable { info: fallback };
            }

            let cached_etag = load_last_update_etag();
            match winhttp_request(
                "GET",
                GITHUB_LATEST_RELEASE_URL,
                cached_etag.as_deref(),
                true,
                true,
            ) {
                Ok(api_resp) => {
                    if api_resp.status == 403 || api_resp.status == 429 {
                        let backoff = compute_backoff_until(
                            now,
                            api_resp.retry_after.as_deref(),
                            api_resp.ratelimit_reset.as_deref(),
                        );
                        save_update_backoff_until(backoff);
                        return CheckOutcome::UpdateAvailable { info: fallback };
                    }
                    if let Some(ref etag) = api_resp.etag {
                        save_last_update_etag(etag);
                    }
                    if api_resp.status == 200 {
                        if let Ok(api_info) = parse_release_json(&api_resp.body) {
                            return CheckOutcome::UpdateAvailable {
                                info: merge_api_release_with_fallback(api_info, fallback),
                            };
                        }
                    }
                    CheckOutcome::UpdateAvailable { info: fallback }
                }
                Err(_) => CheckOutcome::UpdateAvailable { info: fallback },
            }
        }
        other => CheckOutcome::Error(format!(
            "GitHub retornou HTTP {} ao verificar atualizações.",
            other
        )),
    }
}

pub fn find_checksum_for_file(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name.eq_ignore_ascii_case(filename) && hash.len() == 64 {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn verify_sha256(data: &[u8], expected_hex: &str) -> bool {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let actual: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    actual.eq_ignore_ascii_case(expected_hex.trim())
}

/// Resolves the published hash for `asset_name`. An update must never be installed unverified,
/// so a missing checksums file or entry is an error rather than a skipped check.
fn expected_checksum(status: u32, body: &[u8], asset_name: &str) -> Result<String, String> {
    if status != 200 {
        return Err(format!(
            "Não foi possível baixar o SHA256SUMS.txt (HTTP {status}). A atualização foi cancelada."
        ));
    }
    find_checksum_for_file(&String::from_utf8_lossy(body), asset_name).ok_or_else(|| {
        format!("O SHA256SUMS.txt não contém o hash de {asset_name}. A atualização foi cancelada.")
    })
}

pub fn apply_update(info: &UpdateInfo) -> Result<bool, String> {
    let installed = is_installed_mode();
    let (asset_name, download_url) = if installed {
        let url = info
            .installer_url
            .as_deref()
            .ok_or_else(|| "A release não contém o instalador (.exe).".to_string())?;
        (INSTALLER_ASSET_NAME, url)
    } else {
        let url = info
            .portable_url
            .as_deref()
            .ok_or_else(|| "A release não contém o executável portátil (.exe).".to_string())?;
        (PORTABLE_ASSET_NAME, url)
    };

    let sums_url = info
        .checksums_url
        .as_deref()
        .ok_or_else(|| "A release não contém o arquivo SHA256SUMS.txt.".to_string())?;
    let sums_resp = winhttp_get(sums_url, None, false)?;
    let expected_hash = expected_checksum(sums_resp.status, &sums_resp.body, asset_name)?;

    let bin_resp = winhttp_get(download_url, None, false)?;
    if bin_resp.status != 200 || bin_resp.body.is_empty() {
        return Err(format!(
            "Falha ao baixar a atualização (HTTP {}).",
            bin_resp.status
        ));
    }

    if !verify_sha256(&bin_resp.body, &expected_hash) {
        return Err(
            "Falha na verificação de integridade (SHA-256) do arquivo baixado.".to_string(),
        );
    }

    if installed {
        let temp_setup = std::env::temp_dir().join(format!("qr-gen-setup-{}.exe", info.version));
        std::fs::write(&temp_setup, &bin_resp.body)
            .map_err(|e| format!("Falha ao salvar instalador temporário: {e}"))?;

        Command::new(&temp_setup)
            .args([
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/CLOSEAPPLICATIONS",
                "/RESTARTAPPLICATIONS",
            ])
            .spawn()
            .map_err(|e| format!("Falha ao iniciar o instalador: {e}"))?;

        Ok(true)
    } else {
        let current_exe = std::env::current_exe()
            .map_err(|e| format!("Não foi possível localizar o executável atual: {e}"))?;
        let new_exe = append_ext(&current_exe, "new");
        let old_exe = append_ext(&current_exe, "old");

        std::fs::write(&new_exe, &bin_resp.body)
            .map_err(|e| format!("Falha ao gravar nova versão ao lado do executável: {e}"))?;

        if old_exe.exists() {
            let _ = std::fs::remove_file(&old_exe);
        }

        if let Err(e) = std::fs::rename(&current_exe, &old_exe) {
            let _ = std::fs::remove_file(&new_exe);
            return Err(format!("Não foi possível substituir o executável atual: {e}"));
        }

        if let Err(e) = std::fs::rename(&new_exe, &current_exe) {
            let _ = std::fs::rename(&old_exe, &current_exe);
            return Err(format!("Falha ao mover nova versão: {e}"));
        }

        Command::new(&current_exe)
            .spawn()
            .map_err(|e| format!("Falha ao reiniciar o aplicativo atualizado: {e}"))?;

        Ok(true)
    }
}

fn append_ext(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".");
    os.push(suffix);
    PathBuf::from(os)
}

fn winhttp_get(
    url: &str,
    if_none_match: Option<&str>,
    github_api_headers: bool,
) -> Result<HttpResponse, String> {
    winhttp_request("GET", url, if_none_match, github_api_headers, true)
}

unsafe fn query_winhttp_header(
    h_request: *mut core::ffi::c_void,
    info_level: u32,
    custom_name: Option<&str>,
) -> Option<String> {
    unsafe {
        let custom_w = custom_name.map(to_wide);
        let name_ptr = custom_w.as_ref().map_or(null(), |w| w.as_ptr());
        let mut buf = vec![0u16; 2048];
        let mut bytes = (buf.len() * 2) as u32;
        if WinHttpQueryHeaders(
            h_request,
            info_level,
            name_ptr,
            buf.as_mut_ptr() as *mut _,
            &mut bytes,
            null_mut(),
        ) != 0
        {
            let chars = (bytes as usize) / 2;
            let s = String::from_utf16_lossy(&buf[..chars]);
            let trimmed = s.trim_matches('\0').trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        } else {
            None
        }
    }
}

fn winhttp_request(
    http_method: &str,
    url: &str,
    if_none_match: Option<&str>,
    github_api_headers: bool,
    follow_redirects: bool,
) -> Result<HttpResponse, String> {
    unsafe {
        let url_w = to_wide(url);
        let mut host_buf = vec![0u16; 256];
        let mut path_buf = vec![0u16; 2048];
        let mut extra_buf = vec![0u16; 1024];

        let mut comps: URL_COMPONENTS = std::mem::zeroed();
        comps.dwStructSize = std::mem::size_of::<URL_COMPONENTS>() as u32;
        comps.lpszHostName = host_buf.as_mut_ptr();
        comps.dwHostNameLength = host_buf.len() as u32;
        comps.lpszUrlPath = path_buf.as_mut_ptr();
        comps.dwUrlPathLength = path_buf.len() as u32;
        comps.lpszExtraInfo = extra_buf.as_mut_ptr();
        comps.dwExtraInfoLength = extra_buf.len() as u32;

        if WinHttpCrackUrl(url_w.as_ptr(), 0, 0, &mut comps) == 0 {
            return Err("URL inválida para verificação de atualização.".into());
        }

        let host = String::from_utf16_lossy(&host_buf[..comps.dwHostNameLength as usize]);
        let mut full_path = String::from_utf16_lossy(&path_buf[..comps.dwUrlPathLength as usize]);
        if comps.dwExtraInfoLength > 0 {
            full_path.push_str(&String::from_utf16_lossy(
                &extra_buf[..comps.dwExtraInfoLength as usize],
            ));
        }

        let ua = to_wide(&format!("qr-gen/{CURRENT_VERSION}"));
        let h_session = WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        );
        if h_session.is_null() {
            return Err("Não foi possível iniciar sessão WinHTTP.".into());
        }

        WinHttpSetTimeouts(h_session, 10_000, 10_000, 15_000, 30_000);

        let host_w = to_wide(&host);
        let h_connect = WinHttpConnect(h_session, host_w.as_ptr(), comps.nPort, 0);
        if h_connect.is_null() {
            WinHttpCloseHandle(h_session);
            return Err("Falha ao conectar ao servidor de atualizações.".into());
        }

        let method = to_wide(http_method);
        let path_w = to_wide(&full_path);
        let flags = if comps.nScheme == INTERNET_SCHEME_HTTPS {
            WINHTTP_FLAG_SECURE
        } else {
            0
        };
        let h_request = WinHttpOpenRequest(
            h_connect,
            method.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            flags,
        );
        if h_request.is_null() {
            WinHttpCloseHandle(h_connect);
            WinHttpCloseHandle(h_session);
            return Err("Falha ao criar requisição HTTP.".into());
        }

        if !follow_redirects {
            let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            if WinHttpSetOption(
                h_request,
                WINHTTP_OPTION_REDIRECT_POLICY,
                &policy as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            ) == 0
            {
                WinHttpCloseHandle(h_request);
                WinHttpCloseHandle(h_connect);
                WinHttpCloseHandle(h_session);
                return Err("Falha ao configurar política de redirecionamento HTTP.".into());
            }
        }

        if github_api_headers {
            let hdr = to_wide(
                "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n",
            );
            WinHttpAddRequestHeaders(
                h_request,
                hdr.as_ptr(),
                u32::MAX,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            );
        }

        if let Some(etag) = if_none_match {
            let hdr = to_wide(&format!("If-None-Match: {etag}\r\n"));
            WinHttpAddRequestHeaders(
                h_request,
                hdr.as_ptr(),
                u32::MAX,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            );
        }

        if WinHttpSendRequest(h_request, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(h_request, null_mut()) == 0
        {
            WinHttpCloseHandle(h_request);
            WinHttpCloseHandle(h_connect);
            WinHttpCloseHandle(h_session);
            return Err("Sem conexão ou tempo esgotado ao contatar o GitHub.".into());
        }

        let mut status: u32 = 0;
        let mut status_len: u32 = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            h_request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as *mut _,
            &mut status_len,
            null_mut(),
        );

        let etag = query_winhttp_header(h_request, WINHTTP_QUERY_ETAG, None);
        let location = query_winhttp_header(h_request, WINHTTP_QUERY_LOCATION, None);
        let retry_after = query_winhttp_header(h_request, WINHTTP_QUERY_RETRY_AFTER, None);
        let ratelimit_reset =
            query_winhttp_header(h_request, WINHTTP_QUERY_CUSTOM, Some("X-RateLimit-Reset"));

        let mut body = Vec::new();
        if !http_method.eq_ignore_ascii_case("HEAD") && status == 200 {
            const MAX_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_request, &mut avail) == 0 || avail == 0 {
                    break;
                }
                if body.len().saturating_add(avail as usize) > MAX_DOWNLOAD_BYTES {
                    WinHttpCloseHandle(h_request);
                    WinHttpCloseHandle(h_connect);
                    WinHttpCloseHandle(h_session);
                    return Err("Arquivo de atualização excedeu o limite permitido.".into());
                }
                let mut chunk = vec![0u8; avail as usize];
                let mut read: u32 = 0;
                if WinHttpReadData(
                    h_request,
                    chunk.as_mut_ptr() as *mut _,
                    avail,
                    &mut read,
                ) == 0
                    || read == 0
                {
                    break;
                }
                body.extend_from_slice(&chunk[..read as usize]);
            }
        }

        WinHttpCloseHandle(h_request);
        WinHttpCloseHandle(h_connect);
        WinHttpCloseHandle(h_session);

        Ok(HttpResponse {
            status,
            body,
            etag,
            location,
            retry_after,
            ratelimit_reset,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions() {
        assert_eq!(parse_semver("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_semver("1.4.2-beta.1"), Some((1, 4, 2)));
        assert!(is_newer_version("v0.2.0", "0.1.0"));
        assert!(is_newer_version("v1.0.0", "0.9.9"));
        assert!(!is_newer_version("v0.1.0", "0.1.0"));
        assert!(!is_newer_version("v0.0.9", "0.1.0"));
        assert!(!is_newer_version("invalid", "0.1.0"));
    }

    #[test]
    fn parses_github_release_json_and_assets() {
        let sample = br###"{
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/vluzrmos/qr-gen/releases/tag/v0.2.0",
            "body": "## Novidades\n- Exportacao SVG e PNG",
            "assets": [
                {
                    "name": "qr-gen-portable-x64.exe",
                    "browser_download_url": "https://example.com/portable.exe"
                },
                {
                    "name": "qr-gen-setup-x64.exe",
                    "browser_download_url": "https://example.com/setup.exe"
                },
                {
                    "name": "SHA256SUMS.txt",
                    "browser_download_url": "https://example.com/SHA256SUMS.txt"
                }
            ]
        }"###;

        let info = parse_release_json(sample).expect("should parse release JSON");
        assert_eq!(info.version, "0.2.0");
        assert_eq!(
            info.portable_url.as_deref(),
            Some("https://example.com/portable.exe")
        );
        assert_eq!(
            info.installer_url.as_deref(),
            Some("https://example.com/setup.exe")
        );
        assert_eq!(
            info.checksums_url.as_deref(),
            Some("https://example.com/SHA256SUMS.txt")
        );
    }

    #[test]
    fn verifies_sha256_and_checksums_file() {
        let data = b"hello qr-gen";
        let mut hasher = Sha256::new();
        hasher.update(data);
        let actual: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        assert!(verify_sha256(data, &actual));
        let sums = format!("{actual}  qr-gen-portable-x64.exe\n");
        assert_eq!(
            find_checksum_for_file(&sums, PORTABLE_ASSET_NAME).as_deref(),
            Some(actual.as_str())
        );
    }

    #[test]
    fn refuses_update_without_published_checksum() {
        let hash = "a".repeat(64);
        let sums = format!("{hash}  {PORTABLE_ASSET_NAME}\n");
        assert_eq!(
            expected_checksum(200, sums.as_bytes(), PORTABLE_ASSET_NAME),
            Ok(hash)
        );
        assert!(expected_checksum(404, sums.as_bytes(), PORTABLE_ASSET_NAME).is_err());
        assert!(expected_checksum(200, sums.as_bytes(), INSTALLER_ASSET_NAME).is_err());
        assert!(expected_checksum(200, b"", PORTABLE_ASSET_NAME).is_err());

        let mut info = build_fallback_update_info("v99.0.0");
        info.checksums_url = None;
        assert!(apply_update(&info).unwrap_err().contains("SHA256SUMS.txt"));
    }

    #[test]
    fn extracts_tag_from_location_header() {
        assert_eq!(
            extract_tag_from_location("https://github.com/vluzrmos/qr-gen/releases/tag/v0.2.0")
                .as_deref(),
            Some("v0.2.0")
        );
        assert_eq!(
            extract_tag_from_location("https://github.com/vluzrmos/qr-gen/releases/tag/v0.2.0/")
                .as_deref(),
            Some("v0.2.0")
        );
        assert_eq!(
            extract_tag_from_location(
                "https://github.com/vluzrmos/qr-gen/releases/tag/v0.2.0?utm_source=test"
            )
            .as_deref(),
            Some("v0.2.0")
        );
        assert_eq!(
            extract_tag_from_location(
                "https://github.com/vluzrmos/qr-gen/releases/tag/v0.2.0#assets"
            )
            .as_deref(),
            Some("v0.2.0")
        );
        assert_eq!(
            extract_tag_from_location(
                "https://github.com/vluzrmos/qr-gen/releases/tag/v0.2.0/?a=1#top"
            )
            .as_deref(),
            Some("v0.2.0")
        );
        assert_eq!(
            extract_tag_from_location("/vluzrmos/qr-gen/releases/tag/v1.0.0").as_deref(),
            Some("v1.0.0")
        );
        assert_eq!(
            extract_tag_from_location("https://github.com/vluzrmos/qr-gen/releases"),
            None
        );
        assert_eq!(
            extract_tag_from_location("https://github.com/vluzrmos/qr-gen/releases/tag/"),
            None
        );
        assert_eq!(
            extract_tag_from_location("https://github.com/vluzrmos/qr-gen/releases/tag/?x=1"),
            None
        );
        assert_eq!(
            extract_tag_from_location(
                "https://github.com/vluzrmos/qr-gen/releases/tag/v0.2.0/extra"
            ),
            None
        );
    }

    #[test]
    fn builds_deterministic_fallback_download_urls() {
        let info = build_fallback_update_info("v0.2.0");
        assert_eq!(info.version, "0.2.0");
        assert_eq!(info.tag_name, "v0.2.0");
        assert_eq!(
            info.html_url,
            "https://github.com/vluzrmos/qr-gen/releases/tag/v0.2.0"
        );
        assert_eq!(info.release_notes, "");
        assert_eq!(
            info.portable_url.as_deref(),
            Some("https://github.com/vluzrmos/qr-gen/releases/download/v0.2.0/qr-gen-portable-x64.exe")
        );
        assert_eq!(
            info.installer_url.as_deref(),
            Some("https://github.com/vluzrmos/qr-gen/releases/download/v0.2.0/qr-gen-setup-x64.exe")
        );
        assert_eq!(
            info.checksums_url.as_deref(),
            Some("https://github.com/vluzrmos/qr-gen/releases/download/v0.2.0/SHA256SUMS.txt")
        );
    }

    #[test]
    fn enforces_schedule_interval_backoff_and_manual_override() {
        let now = 1_700_000_000u64;
        assert!(should_run_scheduled_check(now, 0, 0, false));
        assert!(!should_run_scheduled_check(
            now,
            now - (AUTO_UPDATE_INTERVAL_SECS - 1),
            0,
            false
        ));
        assert!(should_run_scheduled_check(
            now,
            now - AUTO_UPDATE_INTERVAL_SECS,
            0,
            false
        ));
        assert!(!should_run_scheduled_check(
            now,
            now - AUTO_UPDATE_INTERVAL_SECS,
            now + 120,
            false
        ));
        assert!(should_run_scheduled_check(
            now,
            now - AUTO_UPDATE_INTERVAL_SECS,
            now,
            false
        ));
        assert!(should_run_scheduled_check(now, now - 10, now + 3600, true));
    }

    #[test]
    fn computes_backoff_from_headers_and_fallback() {
        let now = 1_700_000_000u64;
        assert_eq!(compute_backoff_until(now, Some("10"), None), now + 60);
        assert_eq!(compute_backoff_until(now, Some("300"), None), now + 300);
        assert_eq!(
            compute_backoff_until(now, Some("100000"), None),
            now + 86_400
        );
        assert_eq!(
            compute_backoff_until(now, Some("120"), Some("1700009000")),
            now + 120
        );
        assert_eq!(
            compute_backoff_until(now, Some("invalid"), Some("1700000900")),
            1_700_000_905
        );
        assert_eq!(
            compute_backoff_until(now, None, Some("1700000900")),
            now + 905
        );
        assert_eq!(
            compute_backoff_until(now, None, Some("1700100000")),
            now + 86_400
        );
        assert_eq!(
            compute_backoff_until(now, None, Some("1700000000")),
            now + 3_600
        );
        assert_eq!(
            compute_backoff_until(now, None, Some("1699999000")),
            now + 3_600
        );
        assert_eq!(compute_backoff_until(now, None, None), now + 3_600);
    }

    #[test]
    fn computes_startup_delay_with_pid_jitter() {
        assert_eq!(startup_check_delay_ms(0), 45_000);
        assert_eq!(startup_check_delay_ms(59), 104_000);
        assert_eq!(startup_check_delay_ms(60), 45_000);
        assert_eq!(startup_check_delay_ms(1234), (45 + (1234 % 60)) * 1000);
    }

    #[test]
    fn merges_api_release_with_fallback() {
        let fallback = build_fallback_update_info("v99.0.0");
        let api_partial = UpdateInfo {
            version: "99.0.0".to_string(),
            tag_name: "v99.0.0".to_string(),
            html_url: String::new(),
            release_notes: "Notas da release".to_string(),
            portable_url: Some("https://custom.example/portable.exe".to_string()),
            installer_url: None,
            checksums_url: None,
        };
        let merged = merge_api_release_with_fallback(api_partial, fallback.clone());
        assert_eq!(merged.html_url, fallback.html_url);
        assert_eq!(merged.release_notes, "Notas da release");
        assert_eq!(
            merged.portable_url.as_deref(),
            Some("https://custom.example/portable.exe")
        );
        assert_eq!(merged.installer_url, fallback.installer_url);
        assert_eq!(merged.checksums_url, fallback.checksums_url);

        let api_stale = UpdateInfo {
            version: "0.0.1".to_string(),
            tag_name: "v0.0.1".to_string(),
            html_url: "https://example.com".to_string(),
            release_notes: "stale".to_string(),
            portable_url: None,
            installer_url: None,
            checksums_url: None,
        };
        let kept_fallback = merge_api_release_with_fallback(api_stale, fallback.clone());
        assert_eq!(kept_fallback.tag_name, fallback.tag_name);
        assert_eq!(kept_fallback.portable_url, fallback.portable_url);
    }
}

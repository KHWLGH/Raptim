//! Direct-connection, rename-in-place updater for Windows portable builds.
//!
//! Zero external crates and zero shell scripts: downloads strictly from GitHub Releases over
//! WinHTTP HTTPS (inheriting Windows system proxy), verifies SHA-256 against `SHA256SUMS.txt`
//! using a pure-Rust FIPS 180-4 implementation, extracts whitelisted root files via
//! `crate::zip_read`, smoke-checks `--self-check`, backs up `raptim.db`, and performs atomic
//! same-volume `MoveFileExW` replacement after the event loop exits.

use super::{
    OwnedHandle,
    release_check::{ReleaseInfo, validate_download_url},
    web_icon::{DownloadError, download_to_file},
};
use crate::{diagnostics, i18n, paths, zip_read};
use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
        System::Threading::{
            CREATE_NO_WINDOW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
        },
    },
    core::{PCWSTR, PWSTR},
};

const USER_AGENT: &str = concat!("Raptim/", env!("CARGO_PKG_VERSION"));
const STAGING_DIR_NAME: &str = ".raptim-update";
const CLEANUP_MARKER_NAME: &str = "cleanup.txt";
const BACKUP_FILE_NAME: &str = "raptim-pre-update-backup.db";
const CHECKSUMS_MAX_BYTES: u64 = 32 * 1024;
const PACKAGE_MAX_BYTES: u64 = 32 * 1024 * 1024;
const EXE_MIN_BYTES: usize = 64 * 1024;
const EXE_MAX_BYTES: usize = 32 * 1024 * 1024;
const LICENSE_MAX_BYTES: usize = 256 * 1024;
const NOTICES_MAX_BYTES: usize = 512 * 1024;
const SELF_CHECK_TIMEOUT: Duration = Duration::from_secs(8);
const WAIT_OLD_PID_MS: u32 = 10_000;

static STAGING_SEQ: AtomicU64 = AtomicU64::new(1);

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Streaming pure-Rust FIPS 180-4 SHA-256 hasher.
#[derive(Clone)]
pub struct Sha256 {
    state: [u32; 8],
    bit_len: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09_e667,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ],
            bit_len: 0,
            buf: [0u8; 64],
            buf_len: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.bit_len = self.bit_len.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            let take = need.min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let total_bits = self.bit_len;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..] {
                *b = 0;
            }
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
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

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

pub fn sha256_file(path: &Path) -> Result<[u8; 32], String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize())
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = (bytes[i * 2] as char).to_digit(16)?;
        let lo = (bytes[i * 2 + 1] as char).to_digit(16)?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Some(out)
}

/// Parses a `SHA256SUMS.txt` file and returns the expected digest for `filename`.
/// Accepts both `<hex>  <name>` and `<hex> *<name>` lines, stripping UTF-8 BOM and leading `./`/`.\`.
pub fn parse_sha256sums(text: &str, filename: &str) -> Option<[u8; 32]> {
    let target = filename.trim();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((hex, rest)) = line.split_once(|c: char| c.is_ascii_whitespace()) else {
            continue;
        };
        let rest = rest.trim_start();
        let rest = rest.strip_prefix('*').unwrap_or(rest);
        let rest = rest
            .strip_prefix("./")
            .or_else(|| rest.strip_prefix(".\\"))
            .unwrap_or(rest)
            .trim();
        if rest.eq_ignore_ascii_case(target)
            && let Some(digest) = decode_hex_32(hex.trim())
        {
            return Some(digest);
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateStage {
    DownloadingChecksums,
    DownloadingPackage { downloaded: u64, total: Option<u64> },
    Verifying,
    Extracting,
    SelfChecking,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateError {
    Cancelled,
    Failed(String),
}

impl From<DownloadError> for UpdateError {
    fn from(value: DownloadError) -> Self {
        match value {
            DownloadError::Cancelled => Self::Cancelled,
            DownloadError::Failed(msg) => Self::Failed(msg),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelaunchArgs {
    pub data_dir: Option<PathBuf>,
    pub portable: bool,
}

#[derive(Clone, Debug)]
pub struct StagedUpdate {
    pub target_version: String,
    pub current_version: String,
    pub exe_path: PathBuf,
    pub exe_dir: PathBuf,
    pub exe_name: String,
    pub staging_dir: PathBuf,
    pub staged_exe: PathBuf,
    pub staged_license: Option<PathBuf>,
    pub staged_notices: Option<PathBuf>,
}

impl StagedUpdate {
    /// Removes this attempt's staging directory and prunes the shared staging root
    /// only when empty (never disturbing overlapping retries or cleanup markers).
    pub fn cleanup(&self) {
        let _ = fs::remove_dir_all(&self.staging_dir);
        let _ = fs::remove_dir(self.exe_dir.join(STAGING_DIR_NAME));
    }
}

struct StagingGuard {
    run_dir: PathBuf,
    root_dir: PathBuf,
    armed: bool,
}

impl Drop for StagingGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_dir_all(&self.run_dir);
            let _ = fs::remove_dir(&self.root_dir);
        }
    }
}

/// Validates that `exe_path` resides on a writable local directory (not UNC or read-only).
pub fn check_in_place_target(exe_path: &Path) -> Result<(PathBuf, PathBuf, String), String> {
    let normalized = paths::normal_path(exe_path);
    let raw = normalized.to_string_lossy();
    if raw.starts_with(r"\\") {
        return Err(i18n::t(
            "不支持直接更新网络共享目录中的程序，请前往下载页手动更新",
            "In-place updates are not supported on network shares; download manually from the Release page.",
        )
        .into());
    }
    let exe_dir = normalized
        .parent()
        .ok_or_else(|| {
            i18n::t(
                "无法确定程序所在目录",
                "Unable to determine application directory",
            )
            .to_string()
        })?
        .to_path_buf();
    let exe_name = normalized
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| {
            i18n::t(
                "无法确定程序文件名",
                "Unable to determine executable filename",
            )
            .to_string()
        })?
        .to_string();

    let probe = exe_dir.join(format!(".raptim-update-probe-{}.tmp", std::process::id()));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(|_| {
            i18n::t(
                "程序所在目录不可写（例如 Program Files），请前往下载页手动更新",
                "The application folder is not writable (e.g. Program Files); download manually from the Release page.",
            )
            .to_string()
        })?;
    drop(file);
    let _ = fs::remove_file(&probe);
    Ok((normalized, exe_dir, exe_name))
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = File::create(path).map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    Ok(())
}

fn verify_staged_binary(
    staged_exe: &Path,
    expected_version: &str,
    cancel: &AtomicBool,
) -> Result<(), UpdateError> {
    let mut child = Command::new(staged_exe)
        .arg("--self-check")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map_err(|e| {
            UpdateError::Failed(format!(
                "{}: {e}",
                i18n::t(
                    "新版本自检启动失败",
                    "New binary self-check failed to start"
                )
            ))
        })?;

    let deadline = Instant::now() + SELF_CHECK_TIMEOUT;
    let status = loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(UpdateError::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(UpdateError::Failed(
                        i18n::t("新版本自检超时", "New binary self-check timed out").into(),
                    ));
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(UpdateError::Failed(format!(
                    "{}: {e}",
                    i18n::t("新版本自检失败", "New binary self-check failed")
                )));
            }
        }
    };

    if !status.success() {
        return Err(UpdateError::Failed(format!(
            "{} ({status})",
            i18n::t(
                "新版本自检未通过",
                "New binary self-check returned non-zero status"
            )
        )));
    }
    let mut stdout = Vec::new();
    if let Some(mut pipe) = child.stdout.take() {
        let _ = pipe.read_to_end(&mut stdout);
    }
    let output = String::from_utf8_lossy(&stdout);
    let expected = format!("raptim {expected_version}");
    if output.trim() != expected {
        return Err(UpdateError::Failed(format!(
            "{}: {}",
            i18n::t("新版本自检输出不匹配", "New binary version mismatch"),
            output.trim()
        )));
    }
    Ok(())
}

/// Downloads, verifies, extracts, and self-checks a GitHub Release package into
/// `<exe_dir>\.raptim-update` without touching the running executable.
pub fn stage_in_place_update(
    info: &ReleaseInfo,
    current_version: &str,
    cancel: &AtomicBool,
    on_stage: &mut dyn FnMut(UpdateStage),
) -> Result<StagedUpdate, UpdateError> {
    let package_name = info.package_name.as_deref().ok_or_else(|| {
        UpdateError::Failed(
            i18n::t(
                "当前版本缺少可用的 Windows 更新包",
                "This release has no Windows update archive",
            )
            .into(),
        )
    })?;
    let package_url = info
        .package_url
        .as_deref()
        .and_then(validate_download_url)
        .ok_or_else(|| {
            UpdateError::Failed(i18n::t("更新包下载地址无效", "Invalid package URL").into())
        })?;
    let checksums_url = info
        .checksums_url
        .as_deref()
        .and_then(validate_download_url)
        .ok_or_else(|| {
            UpdateError::Failed(i18n::t("校验文件下载地址无效", "Invalid checksums URL").into())
        })?;

    let current_exe = std::env::current_exe().map_err(|e| UpdateError::Failed(e.to_string()))?;
    let (exe_path, exe_dir, exe_name) =
        check_in_place_target(&current_exe).map_err(UpdateError::Failed)?;

    let staging_root = exe_dir.join(STAGING_DIR_NAME);
    let staging_dir = staging_root.join(format!(
        "run-{}-{}",
        std::process::id(),
        STAGING_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&staging_dir).map_err(|e| UpdateError::Failed(e.to_string()))?;
    let mut guard = StagingGuard {
        run_dir: staging_dir.clone(),
        root_dir: staging_root,
        armed: true,
    };

    if cancel.load(Ordering::SeqCst) {
        return Err(UpdateError::Cancelled);
    }

    on_stage(UpdateStage::DownloadingChecksums);
    let sums_path = staging_dir.join("SHA256SUMS.txt");
    download_to_file(
        &checksums_url,
        USER_AGENT,
        &sums_path,
        CHECKSUMS_MAX_BYTES,
        cancel,
        &mut |_, _| {},
    )?;
    let sums_text =
        fs::read_to_string(&sums_path).map_err(|e| UpdateError::Failed(e.to_string()))?;
    let expected_hash = parse_sha256sums(&sums_text, package_name).ok_or_else(|| {
        UpdateError::Failed(
            i18n::t(
                "SHA256SUMS.txt 中未找到更新包校验值",
                "Package checksum not found in SHA256SUMS.txt",
            )
            .into(),
        )
    })?;

    on_stage(UpdateStage::DownloadingPackage {
        downloaded: 0,
        total: (info.package_size > 0).then_some(info.package_size),
    });
    let zip_path = staging_dir.join("package.zip");
    download_to_file(
        &package_url,
        USER_AGENT,
        &zip_path,
        PACKAGE_MAX_BYTES,
        cancel,
        &mut |downloaded, total| {
            on_stage(UpdateStage::DownloadingPackage { downloaded, total });
        },
    )?;

    if cancel.load(Ordering::SeqCst) {
        return Err(UpdateError::Cancelled);
    }

    on_stage(UpdateStage::Verifying);
    let actual_hash = sha256_file(&zip_path).map_err(UpdateError::Failed)?;
    if actual_hash != expected_hash {
        return Err(UpdateError::Failed(
            i18n::t(
                "更新包 SHA-256 校验失败，已放弃安装",
                "Package SHA-256 verification failed; update aborted",
            )
            .into(),
        ));
    }

    if cancel.load(Ordering::SeqCst) {
        return Err(UpdateError::Cancelled);
    }

    on_stage(UpdateStage::Extracting);
    let zip_bytes = fs::read(&zip_path).map_err(|e| UpdateError::Failed(e.to_string()))?;
    let extracted = zip_read::extract_whitelisted(
        &zip_bytes,
        &[
            ("raptim.exe", EXE_MAX_BYTES),
            ("license", LICENSE_MAX_BYTES),
            ("third_party_notices.md", NOTICES_MAX_BYTES),
        ],
    )
    .map_err(|e| {
        UpdateError::Failed(format!(
            "{}: {e}",
            i18n::t("解压更新包失败", "Failed to extract update archive")
        ))
    })?;
    drop(zip_bytes);

    let exe_bytes = extracted.get("raptim.exe").ok_or_else(|| {
        UpdateError::Failed(
            i18n::t(
                "更新包中缺少 raptim.exe",
                "raptim.exe not found inside update archive",
            )
            .into(),
        )
    })?;
    if exe_bytes.len() < EXE_MIN_BYTES || !exe_bytes.starts_with(b"MZ") {
        return Err(UpdateError::Failed(
            i18n::t(
                "更新包中的可执行文件无效",
                "Executable inside update archive is invalid",
            )
            .into(),
        ));
    }

    let staged_exe = staging_dir.join("raptim.exe");
    write_synced(&staged_exe, exe_bytes).map_err(UpdateError::Failed)?;

    let staged_license = if let Some(bytes) = extracted.get("license") {
        let p = staging_dir.join("LICENSE");
        write_synced(&p, bytes).map_err(UpdateError::Failed)?;
        Some(p)
    } else {
        None
    };
    let staged_notices = if let Some(bytes) = extracted.get("third_party_notices.md") {
        let p = staging_dir.join("THIRD_PARTY_NOTICES.md");
        write_synced(&p, bytes).map_err(UpdateError::Failed)?;
        Some(p)
    } else {
        None
    };

    let _ = fs::remove_file(&zip_path);
    let _ = fs::remove_file(&sums_path);

    on_stage(UpdateStage::SelfChecking);
    verify_staged_binary(&staged_exe, &info.version, cancel)?;

    if cancel.load(Ordering::SeqCst) {
        return Err(UpdateError::Cancelled);
    }

    guard.armed = false;
    Ok(StagedUpdate {
        target_version: info.version.clone(),
        current_version: current_version.to_string(),
        exe_path,
        exe_dir,
        exe_name,
        staging_dir,
        staged_exe,
        staged_license,
        staged_notices,
    })
}

/// Writes a rolling pre-update online SQLite snapshot inside `data_dir`.
pub fn write_pre_update_backup(data_dir: &Path) -> Result<(), String> {
    let db = data_dir.join("raptim.db");
    let backup = data_dir.join(BACKUP_FILE_NAME);
    super::dialogs::write_backup_atomic(&backup, &db).map_err(|e| e.to_string())
}

fn wide_os(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(Some(0)).collect()
}

fn move_file_replace(src: &Path, dst: &Path) -> Result<(), String> {
    let src_w = wide_os(src.as_os_str());
    let dst_w = wide_os(dst.as_os_str());
    unsafe {
        MoveFileExW(
            PCWSTR(src_w.as_ptr()),
            PCWSTR(dst_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|e| e.to_string())
}

fn move_file_retry(src: &Path, dst: &Path, attempts: usize) -> Result<(), String> {
    let mut last_err = String::new();
    for i in 0..attempts.max(1) {
        match move_file_replace(src, dst) {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_err = err;
                if i + 1 < attempts {
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
    Err(last_err)
}

fn build_relaunch_argv(relaunch: &RelaunchArgs, extra: &[String]) -> Vec<String> {
    let mut argv = Vec::with_capacity(2 + extra.len());
    if relaunch.portable {
        argv.push("--portable".to_string());
    } else if let Some(dir) = &relaunch.data_dir {
        argv.push("--data-dir".to_string());
        argv.push(dir.to_string_lossy().into_owned());
    }
    argv.extend(extra.iter().cloned());
    argv
}

fn apply_staged_update_with_spawner<F>(
    staged: &StagedUpdate,
    relaunch: &RelaunchArgs,
    spawn: F,
) -> Result<(), String>
where
    F: FnOnce(&Path, &[String]) -> Result<(), String>,
{
    let old_name = format!("{}.old.{}", staged.exe_name, std::process::id());
    let old_path = staged.exe_dir.join(&old_name);

    // 1. Move the running (or exiting) executable aside on the same volume.
    if let Err(err) = move_file_retry(&staged.exe_path, &old_path, 8) {
        staged.cleanup();
        return Err(format!(
            "{}: {err}",
            i18n::t(
                "无法移动当前程序文件（可能正被安全软件或其它进程占用）",
                "Could not move the current executable (it may be locked by antivirus or another process)"
            )
        ));
    }

    // 2. Move the verified staged executable into place; roll back on failure.
    if let Err(err) = move_file_retry(&staged.staged_exe, &staged.exe_path, 5) {
        let _ = move_file_retry(&old_path, &staged.exe_path, 5);
        staged.cleanup();
        return Err(format!(
            "{}: {err}",
            i18n::t(
                "无法写入新版本程序，已自动回滚到原版本",
                "Could not place the new executable; rolled back to the previous version"
            )
        ));
    }

    // 3. Best-effort sync of accompanying license files (non-fatal).
    if let Some(lic) = &staged.staged_license
        && let Err(err) = move_file_retry(lic, &staged.exe_dir.join("LICENSE"), 3)
    {
        diagnostics::error("update", &format!("LICENSE sync skipped: {err}"));
    }
    if let Some(notices) = &staged.staged_notices
        && let Err(err) =
            move_file_retry(notices, &staged.exe_dir.join("THIRD_PARTY_NOTICES.md"), 3)
    {
        diagnostics::error(
            "update",
            &format!("THIRD_PARTY_NOTICES.md sync skipped: {err}"),
        );
    }

    // 4. Spawn the new process (never passing `--silent` so the user sees completion).
    let extra = vec![
        "--wait-pid".to_string(),
        std::process::id().to_string(),
        "--cleanup-old".to_string(),
        old_name,
        "--updated-from".to_string(),
        staged.current_version.clone(),
    ];
    let argv = build_relaunch_argv(relaunch, &extra);
    if let Err(err) = spawn(&staged.exe_path, &argv) {
        // Automatic rollback if the newly placed binary cannot start.
        let failed = staged.staging_dir.join("failed.exe");
        let _ = move_file_retry(&staged.exe_path, &failed, 5);
        let _ = move_file_retry(&old_path, &staged.exe_path, 5);
        staged.cleanup();
        return Err(format!(
            "{}: {err}",
            i18n::t(
                "新版本启动失败，已自动回滚到原版本",
                "The new version failed to start; rolled back to the previous version"
            )
        ));
    }
    Ok(())
}

/// Replaces the executable atomically on the same volume and launches the updated process.
/// Must be called only after `cpui::run_in_background` has returned and dropped `Store` / `Instance`.
pub fn apply_staged_update_and_relaunch(
    staged: &StagedUpdate,
    relaunch: &RelaunchArgs,
) -> Result<(), String> {
    apply_staged_update_with_spawner(staged, relaunch, |exe, argv| {
        Command::new(exe)
            .args(argv)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
}

/// Best-effort relaunch of the current executable after a failed post-exit update rollback.
pub fn relaunch_current_exe(exe_path: &Path, relaunch: &RelaunchArgs) {
    let argv = build_relaunch_argv(relaunch, &[]);
    if let Err(err) = Command::new(exe_path).args(&argv).spawn() {
        diagnostics::error("update", &format!("failed to relaunch rollback exe: {err}"));
    }
}

/// Strict validator for `--cleanup-old` filenames to prevent arbitrary file deletion.
pub fn is_safe_old_exe_name(candidate: &str, current_exe_name: &str) -> bool {
    if candidate.is_empty()
        || current_exe_name.is_empty()
        || candidate.contains('/')
        || candidate.contains('\\')
        || candidate.contains(':')
        || candidate.contains("..")
        || candidate.contains('\0')
    {
        return false;
    }
    let prefix = format!("{current_exe_name}.old.");
    if candidate.len() <= prefix.len() {
        return false;
    }
    let (head, tail) = candidate.split_at(prefix.len());
    head.eq_ignore_ascii_case(&prefix)
        && !tail.is_empty()
        && tail.bytes().all(|b| b.is_ascii_digit())
}

fn image_path_matches_name(image_path: &str, expected: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    image_path
        .rsplit(['\\', '/'])
        .next()
        .is_some_and(|name| name.eq_ignore_ascii_case(expected))
}

fn process_image_matches(
    handle: windows::Win32::Foundation::HANDLE,
    old_name: Option<&str>,
    exe_name: Option<&str>,
) -> bool {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok()
    };
    if !ok {
        return false;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    old_name.is_some_and(|name| image_path_matches_name(&path, name))
        || exe_name.is_some_and(|name| image_path_matches_name(&path, name))
}

fn wait_for_old_process(pid: u32, old_name: Option<&str>, exe_name: Option<&str>) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    let handle = unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    };
    let Ok(handle) = handle else {
        return;
    };
    let _owned = OwnedHandle(handle);
    if (old_name.is_some() || exe_name.is_some())
        && !process_image_matches(handle, old_name, exe_name)
    {
        return;
    }
    unsafe {
        let _ = WaitForSingleObject(handle, WAIT_OLD_PID_MS);
    }
}

fn cleanup_old_exe_and_staging(exe_dir: &Path, exe_name: &str, cleanup_old: Option<&str>) {
    let staging_dir = exe_dir.join(STAGING_DIR_NAME);
    if let Some(name) = cleanup_old
        && is_safe_old_exe_name(name, exe_name)
    {
        let old_path = exe_dir.join(name);
        let mut removed = !old_path.exists();
        for i in 0..10 {
            if removed {
                break;
            }
            match fs::remove_file(&old_path) {
                Ok(()) => removed = true,
                Err(_) if !old_path.exists() => removed = true,
                Err(_) if i < 9 => thread::sleep(Duration::from_millis(100)),
                Err(_) => break,
            }
        }
        if !removed {
            let _ = fs::create_dir_all(&staging_dir);
            let _ = fs::write(staging_dir.join(CLEANUP_MARKER_NAME), name.as_bytes());
            return;
        }
    }
    let _ = fs::remove_dir_all(&staging_dir);
}

/// Runs at the start of the newly launched updated process before acquiring single-instance lock.
pub fn finish_in_place_update_handoff(wait_pid: Option<u32>, cleanup_old: Option<&str>) {
    let exe_info = std::env::current_exe().ok().and_then(|exe| {
        let dir = exe.parent()?.to_path_buf();
        let name = exe.file_name()?.to_str()?.to_string();
        Some((dir, name))
    });
    if let Some(pid) = wait_pid {
        let exe_name = exe_info.as_ref().map(|(_, name)| name.as_str());
        wait_for_old_process(pid, cleanup_old, exe_name);
    }
    if let Some((dir, name)) = exe_info {
        cleanup_old_exe_and_staging(&dir, &name, cleanup_old);
    }
}

/// Fast-path cleanup on normal startup (single stat when `.raptim-update` is absent).
pub fn sweep_leftover_update_files() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let (Some(dir), Some(name)) = (exe.parent(), exe.file_name().and_then(|n| n.to_str())) else {
        return;
    };
    sweep_leftover_in_dir(dir, name);
}

fn sweep_leftover_in_dir(exe_dir: &Path, exe_name: &str) {
    let staging_dir = exe_dir.join(STAGING_DIR_NAME);
    if !staging_dir.exists() {
        return;
    }
    let marker = staging_dir.join(CLEANUP_MARKER_NAME);
    if let Ok(raw) = fs::read_to_string(&marker) {
        let candidate = raw.trim();
        if is_safe_old_exe_name(candidate, exe_name) {
            let old_path = exe_dir.join(candidate);
            if old_path.exists() && fs::remove_file(&old_path).is_err() {
                return;
            }
        }
    }
    let _ = fs::remove_dir_all(&staging_dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_hex(bytes: &[u8; 32]) -> String {
        let mut s = String::with_capacity(64);
        for b in bytes {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        let mut h = Sha256::new();
        h.update(b"");
        assert_eq!(
            to_hex(&h.finalize()),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let mut h = Sha256::new();
        h.update(b"abc");
        assert_eq!(
            to_hex(&h.finalize()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let mut h = Sha256::new();
        h.update(b"abcdbcdecdefdefgefghfghighijhijk");
        h.update(b"ijkljklmklmnlmnomnopnopq");
        assert_eq!(
            to_hex(&h.finalize()),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn parse_sha256sums_supports_standard_formats_and_bom() {
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let text = format!(
            "\u{feff}# comment\n{digest}  ./Raptim-0.3.6-windows-x64.zip\n{} *other.zip\n",
            digest.to_ascii_uppercase()
        );
        let parsed = parse_sha256sums(&text, "raptim-0.3.6-windows-x64.zip").unwrap();
        assert_eq!(to_hex(&parsed), digest);
        let parsed_star = parse_sha256sums(&text, "other.zip").unwrap();
        assert_eq!(to_hex(&parsed_star), digest);
        assert!(parse_sha256sums(&text, "missing.zip").is_none());
        assert!(parse_sha256sums("deadbeef  raptim.zip\n", "raptim.zip").is_none());
    }

    #[test]
    fn safe_old_exe_name_accepts_renamed_binary_and_blocks_traversal() {
        assert!(is_safe_old_exe_name("raptim.exe.old.1234", "raptim.exe"));
        assert!(is_safe_old_exe_name("MyApp.exe.old.42", "myapp.exe"));
        assert!(!is_safe_old_exe_name("../raptim.exe.old.1", "raptim.exe"));
        assert!(!is_safe_old_exe_name("foo\\bar.old.1", "raptim.exe"));
        assert!(!is_safe_old_exe_name("raptim.exe", "raptim.exe"));
        assert!(!is_safe_old_exe_name("raptim.exe.old.abc", "raptim.exe"));
        assert!(!is_safe_old_exe_name("other.exe.old.1", "raptim.exe"));
        assert!(!is_safe_old_exe_name("raptim.exe.old.", "raptim.exe"));
    }

    #[test]
    fn check_in_place_target_accepts_tempdir_and_rejects_unc() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("MyLauncher.exe");
        let (path, parent, name) = check_in_place_target(&exe).unwrap();
        assert_eq!(path, paths::normal_path(&exe));
        assert_eq!(parent, paths::normal_path(dir.path()));
        assert_eq!(name, "MyLauncher.exe");
        assert!(check_in_place_target(Path::new(r"\\server\share\raptim.exe")).is_err());
    }

    fn make_staged(dir: &Path, old_bytes: &[u8], new_bytes: &[u8]) -> StagedUpdate {
        let exe_path = dir.join("Launcher.exe");
        fs::write(&exe_path, old_bytes).unwrap();
        let staging_dir = dir.join(STAGING_DIR_NAME).join("run-test-1");
        fs::create_dir_all(&staging_dir).unwrap();
        let staged_exe = staging_dir.join("raptim.exe");
        fs::write(&staged_exe, new_bytes).unwrap();
        let lic = staging_dir.join("LICENSE");
        fs::write(&lic, b"NEW-LICENSE").unwrap();
        let notices = staging_dir.join("THIRD_PARTY_NOTICES.md");
        fs::write(&notices, b"NEW-NOTICES").unwrap();
        StagedUpdate {
            target_version: "0.3.6".into(),
            current_version: "0.3.5".into(),
            exe_path,
            exe_dir: dir.to_path_buf(),
            exe_name: "Launcher.exe".into(),
            staging_dir,
            staged_exe,
            staged_license: Some(lic),
            staged_notices: Some(notices),
        }
    }

    #[test]
    fn swap_updates_files_and_passes_clean_relaunch_args() {
        let dir = tempfile::tempdir().unwrap();
        let staged = make_staged(dir.path(), b"OLD-BIN", b"NEW-BIN");
        let relaunch = RelaunchArgs {
            data_dir: Some(PathBuf::from(r"D:\Data")),
            portable: false,
        };
        let mut got_argv = Vec::new();
        apply_staged_update_with_spawner(&staged, &relaunch, |exe, argv| {
            assert_eq!(exe, staged.exe_path);
            got_argv = argv.to_vec();
            Ok(())
        })
        .unwrap();

        assert_eq!(fs::read(&staged.exe_path).unwrap(), b"NEW-BIN");
        assert_eq!(
            fs::read(dir.path().join("LICENSE")).unwrap(),
            b"NEW-LICENSE"
        );
        assert_eq!(
            fs::read(dir.path().join("THIRD_PARTY_NOTICES.md")).unwrap(),
            b"NEW-NOTICES"
        );
        let old_name = format!("Launcher.exe.old.{}", std::process::id());
        assert_eq!(fs::read(dir.path().join(&old_name)).unwrap(), b"OLD-BIN");
        assert!(!got_argv.contains(&"--silent".to_string()));
        assert_eq!(
            got_argv,
            vec![
                "--data-dir",
                r"D:\Data",
                "--wait-pid",
                &std::process::id().to_string(),
                "--cleanup-old",
                &old_name,
                "--updated-from",
                "0.3.5",
            ]
        );
    }

    #[test]
    fn swap_rolls_back_on_move_in_or_spawn_failure() {
        // Spawn failure rollback
        let dir = tempfile::tempdir().unwrap();
        let staged = make_staged(dir.path(), b"OLD-BIN-1", b"NEW-BIN-1");
        let err = apply_staged_update_with_spawner(
            &staged,
            &RelaunchArgs {
                data_dir: None,
                portable: true,
            },
            |_, _| Err("blocked".into()),
        )
        .unwrap_err();
        assert!(err.contains("blocked"));
        assert_eq!(fs::read(&staged.exe_path).unwrap(), b"OLD-BIN-1");
        assert!(!staged.staging_dir.exists());
        assert!(!dir.path().join(STAGING_DIR_NAME).exists());

        // Move-in failure rollback (missing staged_exe)
        let dir2 = tempfile::tempdir().unwrap();
        let staged2 = make_staged(dir2.path(), b"OLD-BIN-2", b"NEW-BIN-2");
        fs::remove_file(&staged2.staged_exe).unwrap();
        let err2 = apply_staged_update_with_spawner(&staged2, &RelaunchArgs::default(), |_, _| {
            panic!("spawner must not run")
        })
        .unwrap_err();
        assert!(!err2.is_empty());
        assert_eq!(fs::read(&staged2.exe_path).unwrap(), b"OLD-BIN-2");
        assert!(!staged2.staging_dir.exists());
        assert!(!dir2.path().join(STAGING_DIR_NAME).exists());
    }

    #[test]
    fn passive_sweep_cleans_marked_old_binary_and_staging_dir() {
        let dir = tempfile::tempdir().unwrap();
        let staging = dir.path().join(STAGING_DIR_NAME);
        fs::create_dir_all(&staging).unwrap();
        let old_file = dir.path().join("raptim.exe.old.999");
        fs::write(&old_file, b"old").unwrap();
        fs::write(staging.join(CLEANUP_MARKER_NAME), "raptim.exe.old.999").unwrap();

        sweep_leftover_in_dir(dir.path(), "raptim.exe");
        assert!(!old_file.exists());
        assert!(!staging.exists());
    }

    #[test]
    fn staging_guard_and_cleanup_isolate_overlapping_attempts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(STAGING_DIR_NAME);
        let run1 = root.join("run-1");
        let run2 = root.join("run-2");
        fs::create_dir_all(&run1).unwrap();
        fs::create_dir_all(&run2).unwrap();
        let keep = run2.join("package.zip");
        fs::write(&keep, b"new-attempt").unwrap();

        let guard1 = StagingGuard {
            run_dir: run1.clone(),
            root_dir: root.clone(),
            armed: true,
        };
        drop(guard1);
        assert!(!run1.exists());
        assert!(keep.exists());
        assert!(root.exists());

        let staged = StagedUpdate {
            target_version: "0.3.6".into(),
            current_version: "0.3.5".into(),
            exe_path: dir.path().join("raptim.exe"),
            exe_dir: dir.path().to_path_buf(),
            exe_name: "raptim.exe".into(),
            staging_dir: run2.clone(),
            staged_exe: run2.join("raptim.exe"),
            staged_license: None,
            staged_notices: None,
        };
        let marker = root.join(CLEANUP_MARKER_NAME);
        fs::write(&marker, b"raptim.exe.old.1").unwrap();
        staged.cleanup();
        assert!(!run2.exists());
        assert!(marker.exists());

        fs::remove_file(&marker).unwrap();
        staged.cleanup();
        assert!(!root.exists());
    }

    #[test]
    fn image_path_matches_name_requires_exact_filename_segment() {
        assert!(image_path_matches_name(
            r"C:\Apps\Raptim\raptim.exe.old.123",
            "Raptim.exe.old.123"
        ));
        assert!(image_path_matches_name(
            "C:/Apps/Raptim/raptim.exe",
            "raptim.exe"
        ));
        assert!(!image_path_matches_name(
            r"C:\Apps\Raptim\evil_raptim.exe",
            "raptim.exe"
        ));
        assert!(!image_path_matches_name(
            r"C:\Apps\Raptim\raptim.exe.old.1234",
            "raptim.exe.old.123"
        ));
        assert!(!image_path_matches_name(r"C:\Apps\Raptim\raptim.exe", ""));
    }

    #[test]
    #[ignore = "live GitHub Releases download smoke check"]
    fn live_github_latest_release_download_smoke() {
        use super::super::release_check::{UpdateStatus, check_github_release};
        let status = check_github_release("0.0.1");
        let UpdateStatus::Available(info) = status else {
            panic!("expected Available release from GitHub API, got {status:?}");
        };
        if let Ok(tag) = std::env::var("RAPTIM_TEST_RELEASE_TAG") {
            assert_eq!(
                format!("v{}", info.version),
                tag,
                "unexpected latest release"
            );
        }
        assert!(
            info.can_in_place_update(),
            "release {} missing archive or SHA256SUMS.txt: {info:?}",
            info.version
        );
        let package_name = info.package_name.as_deref().unwrap();
        let package_url = info
            .package_url
            .as_deref()
            .and_then(validate_download_url)
            .expect("valid package URL");
        let checksums_url = info
            .checksums_url
            .as_deref()
            .and_then(validate_download_url)
            .expect("valid checksums URL");

        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let sums_path = dir.path().join("SHA256SUMS.txt");
        let sums_bytes = download_to_file(
            &checksums_url,
            USER_AGENT,
            &sums_path,
            CHECKSUMS_MAX_BYTES,
            &cancel,
            &mut |_, _| {},
        )
        .expect("download SHA256SUMS.txt");
        assert!(sums_bytes > 0);
        let sums_text = fs::read_to_string(&sums_path).unwrap();
        let expected_hash =
            parse_sha256sums(&sums_text, package_name).expect("checksum entry for package");

        let zip_path = dir.path().join("package.zip");
        let zip_len = download_to_file(
            &package_url,
            USER_AGENT,
            &zip_path,
            PACKAGE_MAX_BYTES,
            &cancel,
            &mut |_, _| {},
        )
        .expect("download release zip");
        assert!(zip_len > 0);
        let actual_hash = sha256_file(&zip_path).unwrap();
        assert_eq!(actual_hash, expected_hash, "SHA-256 mismatch");

        let zip_bytes = fs::read(&zip_path).unwrap();
        let extracted = zip_read::extract_whitelisted(
            &zip_bytes,
            &[
                ("raptim.exe", EXE_MAX_BYTES),
                ("license", LICENSE_MAX_BYTES),
                ("third_party_notices.md", NOTICES_MAX_BYTES),
            ],
        )
        .expect("extract whitelisted files");
        let exe = extracted.get("raptim.exe").expect("raptim.exe present");
        assert!(exe.len() >= EXE_MIN_BYTES && exe.starts_with(b"MZ"));
        assert!(extracted.contains_key("license"));
        assert!(extracted.contains_key("third_party_notices.md"));
        println!(
            "live smoke ok: v{} ({package_name}, {zip_len} B, exe {} B)",
            info.version,
            exe.len()
        );
    }
}

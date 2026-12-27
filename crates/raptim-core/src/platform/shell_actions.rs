use super::{Pidl, *};
use windows::core::{Interface, PCSTR};

pub(super) fn known_folder_path(
    folder: &windows::core::GUID,
) -> Result<std::path::PathBuf, String> {
    let _com = ComGuard::new()?;
    unsafe {
        let p = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None).map_err(|e| e.to_string())?;
        let value = p.to_string().map_err(|e| e.to_string());
        CoTaskMemFree(Some(p.0.cast()));
        Ok(std::path::PathBuf::from(value?))
    }
}

pub fn desktop_shortcut(name: &str, target: &Target) -> Result<std::path::PathBuf, String> {
    let desktop = known_folder_path(&FOLDERID_Desktop)?;
    create_shortcut_in(&desktop, name, target)
}

fn decode_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Expand `%VAR%` environment placeholders commonly stored in `.lnk` working directories
/// and target paths (e.g. `%HOMEDRIVE%%HOMEPATH%`, `%windir%\system32`).
pub(super) fn expand_env_vars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else {
            out.push('%');
            out.push_str(after);
            return out;
        };
        let name = &after[..end];
        if name.is_empty() || name.contains(['\\', '/']) {
            out.push('%');
            rest = after;
            continue;
        }
        if let Ok(val) = std::env::var(name) {
            out.push_str(&val);
        } else {
            out.push('%');
            out.push_str(name);
            out.push('%');
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn is_url_shortcut_target(target: &Target) -> Option<&Path> {
    if let Target::Shortcut { path, .. } = target {
        let p = Path::new(path);
        if p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("url"))
        {
            return Some(p);
        }
    }
    None
}

pub(super) const MAX_URL_SHORTCUT_BYTES: usize = 64 * 1024;

pub(super) struct InternetShortcut {
    pub url: String,
    pub icon_file: String,
    pub icon_index: i32,
}

/// Disk shortcuts and OLE file contents use the same INI format. Only the
/// InternetShortcut section describes the target, including Steam game icons.
pub(super) fn parse_url_shortcut(bytes: &[u8]) -> Option<InternetShortcut> {
    if bytes.is_empty() || bytes.len() > MAX_URL_SHORTCUT_BYTES {
        return None;
    }
    let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(b"[\0") {
        let words = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c));
        std::borrow::Cow::Owned(
            char::decode_utf16(words)
                .collect::<Result<String, _>>()
                .ok()?,
        )
    } else {
        String::from_utf8_lossy(bytes)
    };
    let mut in_section = false;
    let mut url = None;
    let mut icon_file = "";
    let mut icon_index = 0;
    for raw in text.trim_end_matches('\0').lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_section = line.eq_ignore_ascii_case("[InternetShortcut]");
            continue;
        }
        if in_section && let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if key.eq_ignore_ascii_case("URL") && url.is_none() {
                url = Some(crate::model::normalize_url(value)?);
            } else if key.eq_ignore_ascii_case("IconFile") {
                icon_file = value.trim().trim_matches('"');
            } else if key.eq_ignore_ascii_case("IconIndex") {
                icon_index = value.trim().parse().unwrap_or(0);
            }
        }
    }
    Some(InternetShortcut {
        url: url?,
        icon_file: icon_file.to_owned(),
        icon_index,
    })
}

pub(super) fn read_url_shortcut(path: &Path) -> Option<InternetShortcut> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_URL_SHORTCUT_BYTES as u64 {
        return None;
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize + 1);
    file.take(MAX_URL_SHORTCUT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    parse_url_shortcut(&bytes)
}

/// Read an `.url` Internet Shortcut file without executing anything.
pub fn resolve_url_file(path: &Path) -> Option<String> {
    read_url_shortcut(path).map(|shortcut| shortcut.url)
}

pub(super) unsafe fn fill_wide_growing(
    buf: &mut Vec<u16>,
    max_len: usize,
    mut query: impl FnMut(&mut [u16]) -> windows::core::Result<()>,
) -> bool {
    if buf.is_empty() {
        buf.resize(1024.min(max_len).max(1), 0);
    }
    loop {
        buf[0] = 0;
        if query(buf).is_err() {
            return false;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        if len + 1 < buf.len() || buf.len() >= max_len {
            return true;
        }
        let next = (buf.len() * 2).min(max_len);
        buf.resize(next, 0);
    }
}

/// Reusable `.lnk` resolver that amortizes `IShellLinkW` / `IPersistFile` COM creation and
/// keeps UTF-16 scratch buffers on the heap (avoiding 80 KiB per-call stack frames).
pub(super) struct LnkResolver {
    link: IShellLinkW,
    persist: IPersistFile,
    data_list: Option<IShellLinkDataList>,
    target_buf: Vec<u16>,
    args_buf: Vec<u16>,
    dir_buf: Vec<u16>,
    wide_path: Vec<u16>,
}

impl LnkResolver {
    /// Requires the caller's thread to have an initialized COM apartment (e.g. `ComGuard`).
    pub(super) fn new() -> Option<Self> {
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let persist: IPersistFile = link.cast().ok()?;
            let data_list = link.cast::<IShellLinkDataList>().ok();
            Some(Self {
                link,
                persist,
                data_list,
                target_buf: vec![0u16; 1024],
                args_buf: vec![0u16; 1024],
                dir_buf: vec![0u16; 1024],
                wide_path: Vec::with_capacity(260),
            })
        }
    }

    pub(super) fn resolve(&mut self, path: &Path) -> Option<Target> {
        if !path.is_file() {
            return None;
        }
        self.wide_path.clear();
        self.wide_path
            .extend(path.to_string_lossy().encode_utf16().chain(Some(0)));
        unsafe {
            self.persist
                .Load(PCWSTR(self.wide_path.as_ptr()), STGM_READ)
                .ok()?;
            let flags = self
                .data_list
                .as_ref()
                .and_then(|data| data.GetFlags().ok())
                .unwrap_or(0);
            // MSI advertised (Darwin) links resolve through installer tokens rather than a normal exe.
            if flags & SLDF_HAS_DARWINID.0 as u32 != 0 {
                return None;
            }
            if !fill_wide_growing(&mut self.target_buf, 32768, |buf| {
                self.link.GetPath(buf, std::ptr::null_mut(), 0)
            }) {
                return None;
            }
            let target_path = expand_env_vars(decode_wide(&self.target_buf).trim())
                .trim()
                .to_string();
            if target_path.is_empty() {
                return None;
            }
            let arguments =
                if fill_wide_growing(&mut self.args_buf, 4096, |buf| self.link.GetArguments(buf)) {
                    decode_wide(&self.args_buf).trim().to_string()
                } else {
                    String::new()
                };
            let working_dir = if fill_wide_growing(&mut self.dir_buf, 4096, |buf| {
                self.link.GetWorkingDirectory(buf)
            }) {
                expand_env_vars(decode_wide(&self.dir_buf).trim().trim_matches('"').trim())
                    .trim()
                    .to_string()
            } else {
                String::new()
            };
            let show = match self.link.GetShowCmd() {
                Ok(cmd) if cmd == SW_SHOWMAXIMIZED => ShowMode::Maximized,
                Ok(cmd) if cmd == SW_SHOWMINIMIZED || cmd == SW_SHOWMINNOACTIVE => {
                    ShowMode::Minimized
                }
                _ => ShowMode::Normal,
            };
            let elevated = flags & SLDF_RUNAS_USER.0 as u32 != 0;
            let ext = Path::new(&target_path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let is_dir = Path::new(&target_path).is_dir();
            let target = if is_dir && arguments.is_empty() && !elevated && show == ShowMode::Normal
            {
                Target::Folder { path: target_path }
            } else if matches!(ext.as_str(), "exe" | "bat" | "cmd" | "com" | "msi")
                || !arguments.is_empty()
                || !working_dir.is_empty()
                || elevated
                || show != ShowMode::Normal
            {
                Target::Program {
                    path: target_path,
                    arguments,
                    working_dir,
                    elevated,
                    show,
                }
            } else {
                Target::File { path: target_path }
            };
            target.validate().ok()?;
            Some(target)
        }
    }
}

/// Inspect a `.lnk` Shell link offline without UI or search heuristics. Returns `None` for MSI
/// advertised shortcuts, virtual shell targets, or unparseable files so the caller can keep `Shortcut`.
pub fn resolve_lnk_file(path: &Path) -> Option<Target> {
    if !path.is_file() {
        return None;
    }
    let _com = ComGuard::new().ok()?;
    let mut resolver = LnkResolver::new()?;
    resolver.resolve(path)
}

/// Reserve a unique filename before writing. Never replace an existing desktop file.
pub fn create_shortcut_in(
    directory: &Path,
    name: &str,
    target: &Target,
) -> Result<std::path::PathBuf, String> {
    if matches!(
        target,
        Target::SystemAction { .. } | Target::Keystroke { .. }
    ) {
        return Err(crate::i18n::t(
            "系统功能和快捷键不支持创建桌面快捷方式",
            "System actions and keystrokes cannot be exported as desktop shortcuts.",
        )
        .into());
    }
    target.validate().map_err(|e| e.to_string())?;
    let _com = ComGuard::new()?;
    let safe: String = name
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .take(80)
        .collect();
    let mut safe = safe.trim().trim_end_matches('.').to_string();
    if safe.is_empty() {
        safe = crate::i18n::t("Raptim 快捷方式", "Raptim Shortcut").into();
    }
    let stem = safe.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
    {
        safe.insert(0, '_');
    }
    let url_shortcut_src = is_url_shortcut_target(target);
    let ext = if matches!(target, Target::Url { .. }) || url_shortcut_src.is_some() {
        "url"
    } else {
        "lnk"
    };
    let (path, file) = (0..10000)
        .find_map(|n| {
            let path = directory.join(if n == 0 {
                format!("{safe}.{ext}")
            } else {
                format!("{safe} ({n}).{ext}")
            });
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => Some(Ok((path, file))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(e) => Some(Err(e.to_string())),
            }
        })
        .unwrap_or_else(|| {
            Err(crate::i18n::t("同名快捷方式过多", "Too many shortcuts with the same name").into())
        })?;
    let result: Result<(), String> = (|| {
        if let Target::Url { url } = target {
            use std::io::Write;
            let url = super::executor::sanitized_url_for_shell(url).map_err(|e| e.message())?;
            let mut file = file;
            let content = format!("[InternetShortcut]\r\nURL={url}\r\n");
            if content.is_ascii() {
                file.write_all(content.as_bytes())
            } else {
                // Windows INI readers recognize Unicode shortcuts by their UTF-16LE BOM.
                let bytes: Vec<u8> = std::iter::once(0xfeff)
                    .chain(content.encode_utf16())
                    .flat_map(u16::to_le_bytes)
                    .collect();
                file.write_all(&bytes)
            }
            .map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
        } else if let Some(src) = url_shortcut_src {
            use std::io::Write;
            let meta = std::fs::metadata(src).map_err(|e| e.to_string())?;
            if !meta.is_file() || meta.len() > 256 * 1024 {
                return Err(crate::i18n::t(
                    "无法读取快捷方式文件",
                    "Cannot read internet shortcut file.",
                )
                .into());
            }
            let bytes = std::fs::read(src).map_err(|e| e.to_string())?;
            let mut file = file;
            file.write_all(&bytes).map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
        } else {
            drop(file);
            unsafe {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| e.to_string())?;
                let persist: IPersistFile = link.cast().map_err(|e| e.to_string())?;
                let value = wide(target.value());
                match target {
                    Target::Shortcut { .. } => persist
                        .Load(PCWSTR(value.as_ptr()), STGM_READ)
                        .map_err(|e| e.to_string())?,
                    Target::App { aumid } => {
                        let value = wide(&format!("shell:AppsFolder\\{aumid}"));
                        let mut id = std::ptr::null_mut();
                        SHParseDisplayName(PCWSTR(value.as_ptr()), None, &mut id, 0, None)
                            .map_err(|e| e.to_string())?;
                        let id = Pidl(id);
                        link.SetIDList(id.0).map_err(|e| e.to_string())?;
                    }
                    _ => link
                        .SetPath(PCWSTR(value.as_ptr()))
                        .map_err(|e| e.to_string())?,
                }
                if let Target::Program {
                    arguments,
                    working_dir,
                    elevated,
                    ..
                } = target
                {
                    link.SetArguments(PCWSTR(wide(arguments).as_ptr()))
                        .map_err(|e| e.to_string())?;
                    if !working_dir.is_empty() {
                        link.SetWorkingDirectory(PCWSTR(wide(working_dir).as_ptr()))
                            .map_err(|e| e.to_string())?;
                    }
                    if *elevated {
                        let data: IShellLinkDataList = link.cast().map_err(|e| e.to_string())?;
                        data.SetFlags(
                            data.GetFlags().map_err(|e| e.to_string())? | SLDF_RUNAS_USER.0 as u32,
                        )
                        .map_err(|e| e.to_string())?;
                    }
                }
                if let Target::Program { show, .. } | Target::Shortcut { show, .. } = target {
                    link.SetShowCmd(show_cmd(*show))
                        .map_err(|e| e.to_string())?;
                }
                link.SetDescription(PCWSTR(wide(name).as_ptr()))
                    .map_err(|e| e.to_string())?;
                persist
                    .Save(PCWSTR(wide(&path.to_string_lossy()).as_ptr()), true)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_file(&path);
        return Err(error);
    }
    Ok(path)
}

struct ShellMenu {
    v2: Option<IContextMenu2>,
    v3: Option<IContextMenu3>,
}
unsafe extern "system" fn shell_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        if matches!(
            msg,
            WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR
        ) {
            let menu = &*(data as *const ShellMenu);
            let mut result = LRESULT(0);
            if menu
                .v3
                .as_ref()
                .is_some_and(|m| m.HandleMenuMsg2(msg, wp, lp, Some(&mut result)).is_ok())
            {
                return result;
            }
            if msg != WM_MENUCHAR
                && menu
                    .v2
                    .as_ref()
                    .is_some_and(|m| m.HandleMenuMsg(msg, wp, lp).is_ok())
            {
                return LRESULT(isize::from(matches!(msg, WM_DRAWITEM | WM_MEASUREITEM)));
            }
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
pub fn shell_context_menu(window: NativeWindow, path: &Path) -> Result<(), String> {
    let _com = ComGuard::new()?;
    let hwnd = hwnd_from_native(window)
        .ok_or_else(|| crate::i18n::t("窗口未就绪", "Window is not ready"))?;
    unsafe {
        let mut pidl = std::ptr::null_mut();
        SHParseDisplayName(
            PCWSTR(wide(&path.to_string_lossy()).as_ptr()),
            None,
            &mut pidl,
            0,
            None,
        )
        .map_err(|e| e.to_string())?;
        let pidl = Pidl(pidl);
        let mut child = std::ptr::null_mut();
        let folder: IShellFolder =
            SHBindToParent(pidl.0, Some(&mut child)).map_err(|e| e.to_string())?;
        // `child` is not an allocation of its own: measured on Windows 11 it is `pidl + 440` every
        // time, an interior pointer into the block above. The Shell's documentation for
        // `SHBindToParent`'s `ppidlLast` says the caller frees it, and doing that here aborts the
        // process with STATUS_HEAP_CORRUPTION. So this is deliberately not wrapped in `Pidl`, and
        // `pidl` has to outlive every use of `child` below.
        let context: IContextMenu = folder
            .GetUIObjectOf(hwnd, &[child], None)
            .map_err(|e| e.to_string())?;
        let menu = CreatePopupMenu().map_err(|e| e.to_string())?;
        let result = (|| {
            context
                .QueryContextMenu(menu, 0, 1, 0x7fff, CMF_NORMAL)
                .ok()
                .map_err(|e| e.to_string())?;
            let bridge = ShellMenu {
                v2: context.cast().ok(),
                v3: context.cast().ok(),
            };
            if !SetWindowSubclass(
                hwnd,
                Some(shell_proc),
                0xD144,
                &bridge as *const ShellMenu as usize,
            )
            .as_bool()
            {
                return Err(crate::i18n::t(
                    "无法连接系统菜单",
                    "Failed to attach Windows context menu",
                )
                .into());
            }
            let (x, y) = cursor();
            let _ = SetForegroundWindow(hwnd);
            let command = TrackPopupMenuEx(
                menu,
                (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON).0,
                x,
                y,
                hwnd,
                None,
            )
            .0 as u32;
            let _ = RemoveWindowSubclass(hwnd, Some(shell_proc), 0xD144);
            if command != 0 {
                context
                    .InvokeCommand(&CMINVOKECOMMANDINFO {
                        cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                        hwnd,
                        lpVerb: PCSTR((command - 1) as usize as *const u8),
                        nShow: SW_SHOWNORMAL.0,
                        ..Default::default()
                    })
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })();
        let _ = DestroyMenu(menu);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_and_resolves_lnk_and_url_shortcuts() {
        let dir = tempfile::tempdir().unwrap();
        let program = Target::Program {
            path: "C:\\Windows\\System32\\notepad.exe".into(),
            arguments: "\"C:\\资料 文件.txt\"".into(),
            working_dir: "C:\\Windows".into(),
            elevated: true,
            show: ShowMode::Maximized,
        };
        let lnk = create_shortcut_in(dir.path(), "记事本", &program).unwrap();
        assert_eq!(resolve_lnk_file(&lnk), Some(program));

        let url = create_shortcut_in(
            dir.path(),
            "示例",
            &Target::Url {
                url: "https://example.com/a?q=1".into(),
            },
        )
        .unwrap();
        assert_eq!(
            resolve_url_file(&url).as_deref(),
            Some("https://example.com/a?q=1")
        );
    }

    #[test]
    fn expands_env_vars_in_lnk_working_dir() {
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        assert_eq!(
            expand_env_vars(r"%SystemRoot%\System32"),
            format!(r"{sys_root}\System32")
        );
        assert_eq!(
            expand_env_vars(r"C:\Tools\%RAPTIM_MISSING_ENV_VAR%\app"),
            r"C:\Tools\%RAPTIM_MISSING_ENV_VAR%\app"
        );
        assert_eq!(
            expand_env_vars(r"%100\%SystemRoot%"),
            format!(r"%100\{sys_root}")
        );
        assert_eq!(expand_env_vars("plain%unclosed"), "plain%unclosed");

        let dir = tempfile::tempdir().unwrap();
        let lnk = create_shortcut_in(
            dir.path(),
            "EnvCmd",
            &Target::Program {
                path: r"C:\Windows\System32\cmd.exe".into(),
                arguments: String::new(),
                working_dir: "%SystemRoot%".into(),
                elevated: false,
                show: ShowMode::Normal,
            },
        )
        .unwrap();
        let Some(Target::Program { working_dir, .. }) = resolve_lnk_file(&lnk) else {
            panic!("expected Program target");
        };
        assert_eq!(working_dir.to_lowercase(), sys_root.to_lowercase());
        assert!(Path::new(&working_dir).is_dir());
    }

    #[test]
    fn exports_url_shortcut_target_without_shell_link_load() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("SteamGame.url");
        let content = "[InternetShortcut]\r\nURL=steam://rungameid/730\r\nIconIndex=0\r\n";
        std::fs::write(&src, content).unwrap();
        assert_eq!(
            resolve_url_file(&src).as_deref(),
            Some("steam://rungameid/730")
        );
        let out_dir = dir.path().join("desktop");
        std::fs::create_dir(&out_dir).unwrap();

        let target = Target::Shortcut {
            path: src.to_string_lossy().into_owned(),
            show: ShowMode::Normal,
        };
        let exported = create_shortcut_in(&out_dir, "Steam Game", &target).unwrap();
        assert_eq!(exported.extension().and_then(|e| e.to_str()), Some("url"));
        assert_eq!(std::fs::read_to_string(&exported).unwrap(), content);
    }

    #[test]
    fn app_link_shortcuts_round_trip_through_the_file_importer() {
        let dir = tempfile::tempdir().unwrap();
        for url in [
            "steam://run/730//+Map%20Dust/",
            "myapp://Open/../A?K=Ab%2F#Part",
            "obsidian://open?vault=资料&file=笔记%2F工作",
            "ms-settings:display",
        ] {
            let target = Target::Url { url: url.into() };
            let path = create_shortcut_in(dir.path(), "Game", &target).unwrap();
            assert_eq!(resolve_url_file(&path).as_deref(), Some(url));
            let imported = crate::importing::file_entries(vec![(path, 2)]).unwrap();
            assert_eq!(imported[0].target, target);
        }
    }
}

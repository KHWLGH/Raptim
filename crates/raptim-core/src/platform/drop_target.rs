//! One OLE target per application HWND. Only Drop reads data; hovering never imports.
use super::{
    NativeWindow, hwnd_from_native,
    shell_actions::{MAX_URL_SHORTCUT_BYTES, parse_url_shortcut},
};
use crate::importing::ExternalDrop;
use crate::model::{Error, Result, Target as LaunchTarget};
use std::{cell::Cell, path::PathBuf, rc::Rc};
use windows::{
    Win32::{
        Foundation::*,
        System::{
            Com::*, DataExchange::RegisterClipboardFormatW, Memory::*, Ole::*,
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::Shell::*,
    },
    core::{PCWSTR, Ref, implement},
};

const FILE_DROP: u16 = 15; // CF_HDROP

/// Programs receiving paths must consume ordinary Windows argv quoting. Batch files and
/// command hosts can interpret path characters as source text instead.
pub fn can_open_files(target: &LaunchTarget) -> bool {
    let LaunchTarget::Program { path, .. } = target else {
        return false;
    };
    let path = std::path::Path::new(path);
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return false;
    }
    let Some(name) = path.file_stem() else {
        return false;
    };
    ![
        "cmd",
        "powershell",
        "pwsh",
        "wscript",
        "cscript",
        "mshta",
        "bash",
        "wsl",
    ]
    .iter()
    .any(|s| name.eq_ignore_ascii_case(s))
}

/// Append separately quoted paths to an already resolved, one-shot launch target.
pub fn with_files(mut target: LaunchTarget, files: &[PathBuf]) -> Result<LaunchTarget> {
    use crate::i18n::t;
    let supported = can_open_files(&target) && (1..=500).contains(&files.len());
    let (path, arguments) = match &mut target {
        LaunchTarget::Program {
            path, arguments, ..
        } if supported => (path, arguments),
        _ => {
            return Err(Error::Invalid(
                t(
                    "无法用此程序打开拖入的文件",
                    "Cannot open the dropped files with this program",
                )
                .into(),
            ));
        }
    };
    let too_long = || {
        Error::Invalid(
            t(
                "启动参数过长，请分批拖入",
                "Command line too long. Drop fewer files at once.",
            )
            .into(),
        )
    };
    for file in files {
        let value = file
            .to_str()
            .filter(|s| file.is_absolute() && !s.contains(['"', '\0', '\r', '\n']))
            .ok_or_else(|| {
                Error::Invalid(t("拖入的文件路径无效", "Invalid dropped file path").into())
            })?;
        if !arguments.is_empty() {
            arguments.push(' ');
        }
        arguments.push_str(&super::quote_win_arg(value));
        if arguments.len() > 32760 {
            return Err(too_long());
        }
    }
    // Account for quotes around the executable, the separator and terminating NUL.
    if path.encode_utf16().count() + arguments.encode_utf16().count() + 4 > 32767 {
        return Err(too_long());
    }
    target.validate()?;
    Ok(target)
}

pub enum DropEvent {
    Hover(i32, i32),
    Leave,
    Data(ExternalDrop, i32, i32),
}
type Listener = Rc<dyn Fn(DropEvent, bool)>;
#[implement(IDropTarget)]
struct Target {
    listener: Listener,
    accepted_format: Cell<Option<u16>>,
}
fn format(id: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: id,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}
fn registered(name: &str) -> u16 {
    let wide: Vec<_> = name.encode_utf16().chain(Some(0)).collect();
    unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) as u16 }
}
#[derive(Clone, Copy, PartialEq)]
enum Payload {
    Files,
    MozUrl,
    VirtualShortcut,
    Unicode,
    Ansi,
}

fn formats() -> &'static [(u16, Payload); 6] {
    static FORMATS: std::sync::OnceLock<[(u16, Payload); 6]> = std::sync::OnceLock::new();
    FORMATS.get_or_init(|| {
        [
            (FILE_DROP, Payload::Files),
            (registered("text/x-moz-url"), Payload::MozUrl),
            (registered("FileGroupDescriptorW"), Payload::VirtualShortcut),
            (registered("UniformResourceLocatorW"), Payload::Unicode),
            (13, Payload::Unicode),
            (registered("UniformResourceLocator"), Payload::Ansi),
        ]
    })
}
fn offered_format(data: &IDataObject) -> Option<u16> {
    formats()
        .iter()
        .map(|&(id, _)| id)
        .find(|&id| id != 0 && unsafe { data.QueryGetData(&format(id)).is_ok() })
}
struct Medium(STGMEDIUM);
impl Medium {
    fn global_bytes(&self, size: Option<usize>, limit: usize) -> Option<Vec<u8>> {
        if self.0.tymed != TYMED_HGLOBAL.0 as u32 {
            return None;
        }
        let handle = unsafe { self.0.u.hGlobal };
        let capacity = unsafe { GlobalSize(handle) };
        let len = size.unwrap_or(capacity);
        if len == 0 || len > capacity || len > limit {
            return None;
        }
        let mut bytes = vec![0; len];
        unsafe {
            let ptr = GlobalLock(handle);
            if ptr.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(ptr.cast::<u8>(), bytes.as_mut_ptr(), len);
            let _ = GlobalUnlock(handle);
        }
        Some(bytes)
    }

    fn shortcut_contents(&self, length: Option<usize>) -> Option<Vec<u8>> {
        if self.0.tymed != TYMED_ISTREAM.0 as u32 {
            return self.global_bytes(length, MAX_URL_SHORTCUT_BYTES);
        }
        // The STGMEDIUM owns this reference until ReleaseStgMedium.
        let stream = unsafe { self.0.u.pstm.as_ref()? };
        let mut bytes = vec![0; length.unwrap_or(MAX_URL_SHORTCUT_BYTES + 1)];
        let mut count = 0;
        let result = unsafe {
            stream.Read(
                bytes.as_mut_ptr().cast(),
                bytes.len() as u32,
                Some(&mut count),
            )
        };
        if result.is_err()
            || count as usize > MAX_URL_SHORTCUT_BYTES
            || length.is_some_and(|len| len != count as usize)
        {
            return None;
        }
        bytes.truncate(count as usize);
        Some(bytes)
    }
}
impl Drop for Medium {
    fn drop(&mut self) {
        unsafe {
            ReleaseStgMedium(&mut self.0);
        }
    }
}
fn parse_moz_url(text: &str) -> Option<ExternalDrop> {
    let mut lines = text.lines().map(str::trim);
    let url = lines.find(|line| !line.is_empty())?;
    let title = lines.next().unwrap_or_default();
    Some(ExternalDrop::BrowserUrl {
        url: url.to_string(),
        title: title.to_string(),
    })
}

fn negotiated_effect(accepted: bool, allowed: DROPEFFECT) -> DROPEFFECT {
    if !accepted {
        return DROPEFFECT_NONE;
    }
    if (allowed & DROPEFFECT_COPY) != DROPEFFECT_NONE {
        DROPEFFECT_COPY
    } else if (allowed & DROPEFFECT_LINK) != DROPEFFECT_NONE {
        DROPEFFECT_LINK
    } else {
        DROPEFFECT_NONE
    }
}

/// Some drag sources offer a single virtual Internet Shortcut instead of a disk
/// path. Read it only at release. Never materialize it or open an embedded icon path.
fn virtual_shortcut(data: &IDataObject, descriptor: &Medium) -> Option<ExternalDrop> {
    let size = size_of::<FILEGROUPDESCRIPTORW>();
    let header = descriptor.global_bytes(Some(size), size)?;
    // FILEGROUPDESCRIPTORW contains space for its first FILEDESCRIPTORW.
    let group = unsafe {
        header
            .as_ptr()
            .cast::<FILEGROUPDESCRIPTORW>()
            .read_unaligned()
    };
    if group.cItems != 1 {
        return None;
    }
    let [file] = group.fgd;
    let name = file.cFileName;
    let end = name.iter().position(|&c| c == 0)?;
    let name = String::from_utf16(&name[..end]).ok()?;
    let path = std::path::Path::new(&name);
    if !path.extension()?.eq_ignore_ascii_case("url") {
        return None;
    }
    let title = path.file_stem()?.to_str()?.to_owned();
    let length = if file.dwFlags & FD_FILESIZE.0 as u32 != 0 {
        if file.nFileSizeHigh != 0
            || !(1..=MAX_URL_SHORTCUT_BYTES).contains(&(file.nFileSizeLow as usize))
        {
            return None;
        }
        Some(file.nFileSizeLow as usize)
    } else {
        None
    };
    let request = FORMATETC {
        lindex: 0,
        tymed: (TYMED_ISTREAM.0 | TYMED_HGLOBAL.0) as u32,
        ..format(registered("FileContents"))
    };
    let content = Medium(unsafe { data.GetData(&request) }.ok()?);
    let bytes = content.shortcut_contents(length)?;
    let url = parse_url_shortcut(&bytes)?.url;
    Some(ExternalDrop::BrowserUrl { url, title })
}

fn read(data: &IDataObject) -> Option<ExternalDrop> {
    for &(id, payload) in formats() {
        if id == 0 {
            continue;
        }
        let Ok(raw) = (unsafe { data.GetData(&format(id)) }) else {
            continue;
        };
        let medium = Medium(raw);
        if payload == Payload::VirtualShortcut {
            if let Some(shortcut) = virtual_shortcut(data, &medium) {
                return Some(shortcut);
            }
            continue;
        }
        if medium.0.tymed != TYMED_HGLOBAL.0 as u32 {
            continue;
        }
        let handle = unsafe { medium.0.u.hGlobal };
        if payload == Payload::Files {
            let drop = HDROP(handle.0);
            let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
            if count == 0 {
                continue;
            }
            if count > 500 {
                return Some(ExternalDrop::Files(vec![]));
            }
            let mut paths = Vec::with_capacity(count as usize);
            let mut buffer = Vec::new();
            for i in 0..count {
                let length = unsafe { DragQueryFileW(drop, i, None) };
                if length == 0 {
                    continue;
                }
                buffer.resize(length as usize + 1, 0);
                let written = unsafe { DragQueryFileW(drop, i, Some(&mut buffer)) } as usize;
                if written == 0 {
                    continue;
                }
                use std::os::windows::ffi::OsStringExt;
                paths.push(PathBuf::from(std::ffi::OsString::from_wide(
                    &buffer[..written.min(buffer.len())],
                )));
            }
            if !paths.is_empty() {
                return Some(ExternalDrop::Files(paths));
            }
            continue;
        }
        let size = unsafe { GlobalSize(handle) };
        if size == 0 || size > 1024 * 1024 {
            continue;
        }
        let ptr = unsafe { GlobalLock(handle) };
        if ptr.is_null() {
            continue;
        }
        let text = if payload == Payload::Ansi {
            let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size) };
            String::from_utf8_lossy(bytes.split(|b| *b == 0).next().unwrap_or_default())
                .into_owned()
        } else {
            let words = unsafe { std::slice::from_raw_parts(ptr.cast::<u16>(), size / 2) };
            String::from_utf16_lossy(words.split(|b| *b == 0).next().unwrap_or_default())
        };
        unsafe {
            let _ = GlobalUnlock(handle);
        }
        if payload == Payload::MozUrl {
            if let Some(drop) = parse_moz_url(&text) {
                return Some(drop);
            }
        } else if !text.trim().is_empty() {
            return Some(ExternalDrop::Text(text));
        }
    }
    None
}
#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let offered = data.as_ref().and_then(offered_format);
        self.accepted_format.set(offered);
        let allowed = if effect.is_null() {
            DROPEFFECT_NONE
        } else {
            unsafe { *effect }
        };
        let chosen = negotiated_effect(offered.is_some(), allowed);
        if !effect.is_null() {
            unsafe {
                *effect = chosen;
            }
        }
        if chosen != DROPEFFECT_NONE {
            (self.listener)(
                DropEvent::Hover(point.x, point.y),
                offered == Some(FILE_DROP),
            );
        }
        Ok(())
    }
    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let allowed = if effect.is_null() {
            DROPEFFECT_NONE
        } else {
            unsafe { *effect }
        };
        let offered = self.accepted_format.get();
        let chosen = negotiated_effect(offered.is_some(), allowed);
        if !effect.is_null() {
            unsafe {
                *effect = chosen;
            }
        }
        if chosen != DROPEFFECT_NONE {
            (self.listener)(
                DropEvent::Hover(point.x, point.y),
                offered == Some(FILE_DROP),
            );
        } else {
            (self.listener)(DropEvent::Leave, false);
        }
        Ok(())
    }
    fn DragLeave(&self) -> windows::core::Result<()> {
        self.accepted_format.set(None);
        (self.listener)(DropEvent::Leave, false);
        Ok(())
    }
    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let allowed = if effect.is_null() {
            DROPEFFECT_NONE
        } else {
            unsafe { *effect }
        };
        let chosen = negotiated_effect(self.accepted_format.get().is_some(), allowed);
        if !effect.is_null() {
            unsafe {
                *effect = DROPEFFECT_NONE;
            }
        }
        if chosen != DROPEFFECT_NONE
            && let Some(value) = data.as_ref().and_then(read)
        {
            let files = matches!(value, ExternalDrop::Files(_));
            (self.listener)(DropEvent::Data(value, point.x, point.y), files);
            if !effect.is_null() {
                unsafe {
                    *effect = chosen;
                }
            }
        } else {
            (self.listener)(DropEvent::Leave, false);
        }
        self.accepted_format.set(None);
        Ok(())
    }
}
pub struct Registration {
    hwnd: HWND,
    target: Option<IDropTarget>,
}
impl Registration {
    pub fn new(
        window: NativeWindow,
        listener: impl Fn(DropEvent) + 'static,
    ) -> windows::core::Result<Self> {
        Self::with_file_hint(window, move |event, _| listener(event))
    }

    /// While hovering, the hint reflects QueryGetData(CF_HDROP). At release it reflects
    /// the actual decoded payload, including fallback to text when a file list is empty.
    pub fn with_file_hint(
        window: NativeWindow,
        listener: impl Fn(DropEvent, bool) + 'static,
    ) -> windows::core::Result<Self> {
        let hwnd = hwnd_from_native(window).ok_or_else(|| windows::core::Error::from(E_HANDLE))?;
        unsafe {
            OleInitialize(None)?;
        }
        let target: IDropTarget = Target {
            listener: Rc::new(listener),
            accepted_format: Cell::new(None),
        }
        .into();
        if let Err(e) = unsafe { RegisterDragDrop(hwnd, &target) } {
            drop(target);
            unsafe {
                OleUninitialize();
            }
            return Err(e);
        }
        Ok(Self {
            hwnd,
            target: Some(target),
        })
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(self.hwnd);
            drop(self.target.take());
            OleUninitialize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[implement(IDataObject)]
    struct TestData(Vec<(u16, Vec<u16>)>);
    #[allow(non_snake_case)]
    impl IDataObject_Impl for TestData_Impl {
        fn GetData(&self, f: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
            let fmt = unsafe { (*f).cfFormat };
            let Some((_, text)) = self.0.iter().find(|(id, _)| *id == fmt) else {
                return Err(DV_E_FORMATETC.into());
            };
            if fmt == registered("FileContents") && unsafe { (*f).lindex } != 0 {
                return Err(DV_E_LINDEX.into());
            }
            let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, text.len() * 2)? };
            let ptr = unsafe { GlobalLock(handle) };
            if ptr.is_null() {
                unsafe {
                    let _ = GlobalFree(Some(handle));
                }
                return Err(E_OUTOFMEMORY.into());
            }
            unsafe {
                std::ptr::copy_nonoverlapping(text.as_ptr(), ptr.cast(), text.len());
                let _ = GlobalUnlock(handle);
            }
            Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: handle },
                pUnkForRelease: Default::default(),
            })
        }
        fn QueryGetData(&self, f: *const FORMATETC) -> windows::core::HRESULT {
            let fmt = unsafe { (*f).cfFormat };
            if self.0.iter().any(|(id, _)| *id == fmt) {
                S_OK
            } else {
                DV_E_FORMATETC
            }
        }
        fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn GetCanonicalFormatEtc(
            &self,
            _: *const FORMATETC,
            _: *mut FORMATETC,
        ) -> windows::core::HRESULT {
            E_NOTIMPL
        }
        fn SetData(
            &self,
            _: *const FORMATETC,
            _: *const STGMEDIUM,
            _: windows::core::BOOL,
        ) -> windows::core::Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn EnumFormatEtc(&self, _: u32) -> windows::core::Result<IEnumFORMATETC> {
            Err(E_NOTIMPL.into())
        }
        fn DAdvise(
            &self,
            _: *const FORMATETC,
            _: u32,
            _: Ref<'_, IAdviseSink>,
        ) -> windows::core::Result<u32> {
            Err(E_NOTIMPL.into())
        }
        fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
            Err(E_NOTIMPL.into())
        }
    }
    #[test]
    fn ui_flow_native_file_hover_and_release_preserve_paths_and_order() {
        let paths = [r"C:\Project docs\演示.txt", r"D:\work\"];
        // DROPFILES (20 bytes, fWide = TRUE), followed by a doubly terminated UTF-16 list.
        let mut payload = vec![20, 0, 0, 0, 0, 0, 0, 0, 1, 0];
        for path in paths {
            payload.extend(path.encode_utf16().chain([0]));
        }
        payload.push(0);
        let data: IDataObject = TestData(vec![(FILE_DROP, payload)]).into();
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let captured = events.clone();
        let target: IDropTarget = Target {
            listener: Rc::new(move |event, files| captured.borrow_mut().push((event, files))),
            accepted_format: Cell::new(None),
        }
        .into();
        let mut effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        let point = POINTL::default();
        unsafe {
            target
                .DragEnter(&data, MODIFIERKEYS_FLAGS(0), point, &mut effect)
                .unwrap();
            target
                .DragOver(MODIFIERKEYS_FLAGS(0), point, &mut effect)
                .unwrap();
            target
                .Drop(&data, MODIFIERKEYS_FLAGS(0), point, &mut effect)
                .unwrap();
        }
        assert_eq!(effect, DROPEFFECT_COPY);
        assert!(matches!(&events.borrow()[..], [
            (DropEvent::Hover(..), true),
            (DropEvent::Hover(..), true),
            (DropEvent::Data(ExternalDrop::Files(files), ..), true)
        ] if *files == paths.map(PathBuf::from)));
    }

    #[test]
    fn open_with_rejects_command_hosts_invalid_paths_and_overlong_batches() {
        let program = |path: &str| LaunchTarget::Program {
            path: path.into(),
            arguments: "--reuse".into(),
            working_dir: String::new(),
            elevated: false,
            show: Default::default(),
        };
        for host in [
            "build.cmd",
            "open.bat",
            r"C:\Windows\System32\CMD.EXE",
            "pwsh.exe",
        ] {
            assert!(with_files(program(host), &[r"D:\a.txt".into()]).is_err());
        }
        let exe = program("editor.EXE");
        for invalid in [r#"C:\quote".txt"#, "--flag", "C:\\bad\0name"] {
            assert!(with_files(exe.clone(), &[invalid.into()]).is_err());
        }
        assert!(with_files(exe.clone(), &[]).is_err());
        let batch = vec![PathBuf::from(format!("C:\\{}", "a".repeat(100))); 400];
        assert!(with_files(exe, &batch).is_err());
    }

    #[test]
    fn ui_flow_virtual_shortcut_preserves_filename_and_rejects_incomplete_content() {
        use std::mem::{ManuallyDrop, offset_of};
        let link = "steam://run/730//+Map%20Dust/?mode=ABC#Part";
        let raw = format!("[InternetShortcut]\r\nURL={link}\r\n");
        let descriptor = registered("FileGroupDescriptorW");
        let contents = registered("FileContents");
        let data = |name: &str, count: u16, len: usize| -> IDataObject {
            let mut header = vec![0u16; size_of::<FILEGROUPDESCRIPTORW>() / 2];
            header[0] = count;
            let start = offset_of!(FILEGROUPDESCRIPTORW, fgd) / 2;
            header[start] = FD_FILESIZE.0 as u16;
            let size = start + offset_of!(FILEDESCRIPTORW, nFileSizeLow) / 2;
            header[size] = len as u16;
            header[size + 1] = (len >> 16) as u16;
            let filename = start + offset_of!(FILEDESCRIPTORW, cFileName) / 2;
            for (slot, unit) in header[filename..].iter_mut().zip(name.encode_utf16()) {
                *slot = unit;
            }
            let mut words: Vec<_> = raw.encode_utf16().collect();
            words.extend([88; 4]); // padding outside of the declared file length
            TestData(vec![(descriptor, header), (contents, words)]).into()
        };
        let len = raw.encode_utf16().count() * 2;
        let valid = data("游戏 730.URL", 1, len);
        assert_eq!(offered_format(&valid), Some(descriptor));
        assert_eq!(
            read(&valid),
            Some(ExternalDrop::BrowserUrl {
                url: link.into(),
                title: "游戏 730".into(),
            })
        );
        assert!(read(&data("web.txt", 1, len)).is_none());
        assert!(read(&data("web.url", 2, len)).is_none());
        assert!(read(&data("web.url", 1, len + 1024)).is_none());
        assert!(read(&data("web.url", 1, MAX_URL_SHORTCUT_BYTES + 1)).is_none());

        let stream = || {
            Medium(STGMEDIUM {
                tymed: TYMED_ISTREAM.0 as u32,
                u: STGMEDIUM_0 {
                    pstm: ManuallyDrop::new(unsafe { SHCreateMemStream(Some(raw.as_bytes())) }),
                },
                pUnkForRelease: Default::default(),
            })
        };
        let bytes = stream().shortcut_contents(None).unwrap();
        assert_eq!(parse_url_shortcut(&bytes).unwrap().url, link);
        assert!(stream().shortcut_contents(Some(raw.len() + 1)).is_none());
    }

    #[test]
    fn ui_flow_native_protocol_drop_keeps_the_application_payload() {
        let link = "steam://run/730//+Map%20Dust/?mode=ABC#Part";
        for format in [
            13,
            registered("UniformResourceLocatorW"),
            registered("text/x-moz-url"),
        ] {
            let data: IDataObject = TestData(vec![(
                format,
                format!("{link}\n游戏\0").encode_utf16().collect(),
            )])
            .into();
            let entry = match read(&data).unwrap() {
                ExternalDrop::BrowserUrl { url, title } => {
                    crate::importing::browser_url_entry(&url, &title, 2).unwrap()
                }
                ExternalDrop::Text(text) => crate::importing::url_entries(&text, 2)
                    .unwrap()
                    .pop()
                    .unwrap(),
                ExternalDrop::Files(_) => panic!("expected a link"),
            };
            assert_eq!(entry.name, "游戏");
            assert_eq!(entry.target.value(), link);
            assert_eq!(entry.target.app_protocol().as_deref(), Some("steam"));
        }
    }

    #[test]
    fn native_unicode_browser_data_and_cancel_do_not_import() {
        for format in [
            13,
            registered("UniformResourceLocatorW"),
            registered("text/x-moz-url"),
        ] {
            let data: IDataObject = TestData(vec![(
                format,
                "https://example.com/中文\n标题\0".encode_utf16().collect(),
            )])
            .into();
            assert_eq!(offered_format(&data), Some(format));
            match read(&data) {
                Some(ExternalDrop::BrowserUrl { url, title }) => {
                    assert_eq!(url, "https://example.com/中文");
                    assert_eq!(title, "标题");
                }
                Some(ExternalDrop::Text(text)) => {
                    assert_eq!(
                        crate::importing::url_entries(&text, 2).unwrap()[0].name,
                        "标题"
                    );
                }
                _ => panic!("missing Unicode URL"),
            }
            let imported = Rc::new(Cell::new(0));
            let count = imported.clone();
            let target: IDropTarget = Target {
                listener: Rc::new(move |e, _| {
                    if matches!(e, DropEvent::Data(..)) {
                        count.set(count.get() + 1);
                    }
                }),
                accepted_format: Cell::new(None),
            }
            .into();
            let mut effect = DROPEFFECT_COPY;
            unsafe {
                target
                    .DragEnter(
                        &data,
                        MODIFIERKEYS_FLAGS(0),
                        POINTL { x: 10, y: 10 },
                        &mut effect,
                    )
                    .unwrap();
                target.DragLeave().unwrap();
            }
            assert_eq!(imported.get(), 0);
            unsafe {
                target
                    .DragEnter(
                        &data,
                        MODIFIERKEYS_FLAGS(0),
                        POINTL { x: 10, y: 10 },
                        &mut effect,
                    )
                    .unwrap();
                target
                    .Drop(
                        &data,
                        MODIFIERKEYS_FLAGS(0),
                        POINTL { x: 10, y: 10 },
                        &mut effect,
                    )
                    .unwrap();
            }
            assert_eq!(imported.get(), 1);
        }
    }

    #[test]
    fn prefers_moz_url_with_title_over_bare_uniform_resource_locator() {
        let data: IDataObject = TestData(vec![
            (
                registered("UniformResourceLocatorW"),
                "https://example.com/path\0".encode_utf16().collect(),
            ),
            (
                registered("text/x-moz-url"),
                "https://example.com/path\n网页标题\0"
                    .encode_utf16()
                    .collect(),
            ),
        ])
        .into();
        let Some(ExternalDrop::BrowserUrl { url, title }) = read(&data) else {
            panic!("missing browser URL")
        };
        assert_eq!(url, "https://example.com/path");
        assert_eq!(title, "网页标题");

        let bare: IDataObject = TestData(vec![(
            registered("text/x-moz-url"),
            "https://nodejs.org/en\0".encode_utf16().collect(),
        )])
        .into();
        assert!(matches!(
            read(&bare),
            Some(ExternalDrop::BrowserUrl { url, title })
                if url == "https://nodejs.org/en" && title.is_empty()
        ));

        let dotted: IDataObject = TestData(vec![(
            registered("text/x-moz-url"),
            "https://nodejs.org/en\r\nNode.js\0"
                .encode_utf16()
                .collect(),
        )])
        .into();
        assert!(matches!(
            read(&dotted),
            Some(ExternalDrop::BrowserUrl { url, title })
                if url == "https://nodejs.org/en" && title == "Node.js"
        ));

        let hash_title: IDataObject = TestData(vec![(
            registered("text/x-moz-url"),
            "https://github.com/org/repo/issues/42\n#42 Fix crash\0"
                .encode_utf16()
                .collect(),
        )])
        .into();
        assert!(matches!(
            read(&hash_title),
            Some(ExternalDrop::BrowserUrl { url, title })
                if url == "https://github.com/org/repo/issues/42" && title == "#42 Fix crash"
        ));
    }

    #[test]
    fn negotiates_drop_effect_without_requesting_move() {
        assert_eq!(
            negotiated_effect(true, DROPEFFECT_COPY | DROPEFFECT_LINK),
            DROPEFFECT_COPY
        );
        assert_eq!(negotiated_effect(true, DROPEFFECT_LINK), DROPEFFECT_LINK);
        assert_eq!(
            negotiated_effect(true, DROPEFFECT_MOVE | DROPEFFECT_LINK),
            DROPEFFECT_LINK
        );
        assert_eq!(negotiated_effect(true, DROPEFFECT_MOVE), DROPEFFECT_NONE);
        assert_eq!(negotiated_effect(false, DROPEFFECT_COPY), DROPEFFECT_NONE);

        let data: IDataObject = TestData(vec![(
            registered("text/x-moz-url"),
            "https://example.com/link\nLink Only\0"
                .encode_utf16()
                .collect(),
        )])
        .into();
        let dropped = Rc::new(Cell::new(0));
        let count = dropped.clone();
        let target: IDropTarget = Target {
            listener: Rc::new(move |e, _| {
                if matches!(e, DropEvent::Data(..)) {
                    count.set(count.get() + 1);
                }
            }),
            accepted_format: Cell::new(None),
        }
        .into();
        let mut effect = DROPEFFECT_LINK;
        unsafe {
            target
                .DragEnter(
                    &data,
                    MODIFIERKEYS_FLAGS(0),
                    POINTL { x: 10, y: 10 },
                    &mut effect,
                )
                .unwrap();
            assert_eq!(effect, DROPEFFECT_LINK);
            target
                .DragOver(MODIFIERKEYS_FLAGS(0), POINTL { x: 12, y: 12 }, &mut effect)
                .unwrap();
            assert_eq!(effect, DROPEFFECT_LINK);
            target
                .Drop(
                    &data,
                    MODIFIERKEYS_FLAGS(0),
                    POINTL { x: 12, y: 12 },
                    &mut effect,
                )
                .unwrap();
            assert_eq!(effect, DROPEFFECT_LINK);
        }
        assert_eq!(dropped.get(), 1);

        let mut move_only = DROPEFFECT_MOVE;
        unsafe {
            target
                .DragEnter(
                    &data,
                    MODIFIERKEYS_FLAGS(0),
                    POINTL { x: 10, y: 10 },
                    &mut move_only,
                )
                .unwrap();
            assert_eq!(move_only, DROPEFFECT_NONE);
            let mut move_drop = DROPEFFECT_MOVE;
            target
                .Drop(
                    &data,
                    MODIFIERKEYS_FLAGS(0),
                    POINTL { x: 10, y: 10 },
                    &mut move_drop,
                )
                .unwrap();
            assert_eq!(move_drop, DROPEFFECT_NONE);
        }
        assert_eq!(dropped.get(), 1);
    }

    #[test]
    fn empty_cf_hdrop_falls_back_to_next_supported_format() {
        #[implement(IDataObject)]
        struct EmptyHdropWithUrl(u16);
        #[allow(non_snake_case)]
        impl IDataObject_Impl for EmptyHdropWithUrl_Impl {
            fn GetData(&self, f: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
                let fmt = unsafe { (*f).cfFormat };
                if fmt == 15 {
                    // Empty DROPFILES header (20 bytes header + 2 NUL terminators = 0 files).
                    let payload = [
                        20u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0,
                    ];
                    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, payload.len())? };
                    let ptr = unsafe { GlobalLock(handle) };
                    if ptr.is_null() {
                        unsafe {
                            let _ = GlobalFree(Some(handle));
                        }
                        return Err(E_OUTOFMEMORY.into());
                    }
                    unsafe {
                        std::ptr::copy_nonoverlapping(payload.as_ptr(), ptr.cast(), payload.len());
                        let _ = GlobalUnlock(handle);
                    }
                    return Ok(STGMEDIUM {
                        tymed: TYMED_HGLOBAL.0 as u32,
                        u: STGMEDIUM_0 { hGlobal: handle },
                        pUnkForRelease: Default::default(),
                    });
                }
                if fmt == self.0 {
                    let text: Vec<u16> = "https://example.com/fallback\nFallback\0"
                        .encode_utf16()
                        .collect();
                    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, text.len() * 2)? };
                    let ptr = unsafe { GlobalLock(handle) };
                    if ptr.is_null() {
                        unsafe {
                            let _ = GlobalFree(Some(handle));
                        }
                        return Err(E_OUTOFMEMORY.into());
                    }
                    unsafe {
                        std::ptr::copy_nonoverlapping(text.as_ptr(), ptr.cast(), text.len());
                        let _ = GlobalUnlock(handle);
                    }
                    return Ok(STGMEDIUM {
                        tymed: TYMED_HGLOBAL.0 as u32,
                        u: STGMEDIUM_0 { hGlobal: handle },
                        pUnkForRelease: Default::default(),
                    });
                }
                Err(DV_E_FORMATETC.into())
            }
            fn QueryGetData(&self, f: *const FORMATETC) -> windows::core::HRESULT {
                let fmt = unsafe { (*f).cfFormat };
                if fmt == 15 || fmt == self.0 {
                    S_OK
                } else {
                    DV_E_FORMATETC
                }
            }
            fn GetDataHere(
                &self,
                _: *const FORMATETC,
                _: *mut STGMEDIUM,
            ) -> windows::core::Result<()> {
                Err(E_NOTIMPL.into())
            }
            fn GetCanonicalFormatEtc(
                &self,
                _: *const FORMATETC,
                _: *mut FORMATETC,
            ) -> windows::core::HRESULT {
                E_NOTIMPL
            }
            fn SetData(
                &self,
                _: *const FORMATETC,
                _: *const STGMEDIUM,
                _: windows::core::BOOL,
            ) -> windows::core::Result<()> {
                Err(E_NOTIMPL.into())
            }
            fn EnumFormatEtc(&self, _: u32) -> windows::core::Result<IEnumFORMATETC> {
                Err(E_NOTIMPL.into())
            }
            fn DAdvise(
                &self,
                _: *const FORMATETC,
                _: u32,
                _: Ref<'_, IAdviseSink>,
            ) -> windows::core::Result<u32> {
                Err(E_NOTIMPL.into())
            }
            fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
                Err(E_NOTIMPL.into())
            }
            fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
                Err(E_NOTIMPL.into())
            }
        }

        let data: IDataObject = EmptyHdropWithUrl(registered("text/x-moz-url")).into();
        assert!(matches!(
            read(&data),
            Some(ExternalDrop::BrowserUrl { url, title })
                if url == "https://example.com/fallback" && title == "Fallback"
        ));
    }
}

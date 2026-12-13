//! Native file pickers and error messages.

use super::{ComGuard, wide};
use std::{
    ffi::OsStr,
    fs::OpenOptions,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use windows::{
    Win32::{
        Foundation::ERROR_CANCELLED,
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
        UI::{
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW},
        },
    },
    core::{HRESULT, PCWSTR},
};

static BACKUP_TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub fn write_backup_atomic(path: &Path, database: &Path) -> crate::model::Result<()> {
    use crate::model::Error;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("db"))
    {
        return Err(Error::Invalid(
            crate::i18n::t(
                "请使用 .db 扩展名保存备份",
                "Save the backup with a .db extension",
            )
            .into(),
        ));
    }
    if path.try_exists()? && path.canonicalize()? == database.canonicalize()? {
        return Err(Error::Invalid(
            crate::i18n::t(
                "请选择当前数据库以外的备份文件",
                "Choose a backup file other than the active database",
            )
            .into(),
        ));
    }
    // A journal belongs to the existing destination, never to the new snapshot.
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        if Path::new(&sidecar).try_exists()? {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "目标数据库有活动日志，请选择其他备份文件",
                    "The destination has a database journal. Choose another backup file.",
                )
                .into(),
            ));
        }
    }
    let mut temp_name = path.as_os_str().to_os_string();
    temp_name.push(format!(
        ".raptim-tmp-{}-{}",
        std::process::id(),
        BACKUP_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let temp_path = PathBuf::from(temp_name);
    let mut created = false;
    let result = (|| {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        created = true;
        crate::storage::Store::write_backup(database, &temp_path)?;
        file.sync_all()?;
        drop(file);

        let source = wide_os(temp_path.as_os_str());
        let destination = wide_os(path.as_os_str());
        unsafe {
            MoveFileExW(
                windows::core::PCWSTR(source.as_ptr()),
                windows::core::PCWSTR(destination.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(std::io::Error::other)?;
        Ok(())
    })();
    if result.is_err() && created {
        let _ = std::fs::remove_file(&temp_path);
    }
    result
}

fn wide_os(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(Some(0)).collect()
}

type Filter<'a> = (&'a str, &'a [&'a str]);

fn configure(
    dialog: &IFileDialog,
    options: FILEOPENDIALOGOPTIONS,
    filters: &[Filter<'_>],
    initial_dir: Option<&Path>,
) -> windows::core::Result<()> {
    // Preserve the open/save dialog's default options alongside the requested flags.
    unsafe {
        dialog
            .SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | options)?;
        let specs: Vec<(Vec<u16>, Vec<u16>)> = filters
            .iter()
            .filter(|(_, extensions)| !extensions.is_empty())
            .map(|(label, extensions)| {
                let name = wide(label);
                let pattern = extensions
                    .iter()
                    .map(|extension| format!("*.{extension}"))
                    .collect::<Vec<_>>()
                    .join(";");
                (name, wide(&pattern))
            })
            .collect();
        if !specs.is_empty() {
            let com_specs: Vec<COMDLG_FILTERSPEC> = specs
                .iter()
                .map(|(name, pattern)| COMDLG_FILTERSPEC {
                    pszName: PCWSTR(name.as_ptr()),
                    pszSpec: PCWSTR(pattern.as_ptr()),
                })
                .collect();
            dialog.SetFileTypes(&com_specs)?;
        }
        if let Some(dir) = initial_dir.filter(|p| p.is_dir()) {
            let wide_dir = wide_os(dir.as_os_str());
            if let Ok(folder) =
                SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide_dir.as_ptr()), None)
            {
                let _ = dialog.SetFolder(&folder);
            }
        }
    }
    Ok(())
}

fn show(dialog: &IFileDialog) -> windows::core::Result<bool> {
    match unsafe { dialog.Show(None) } {
        Ok(()) => Ok(true),
        Err(error) if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(false),
        Err(error) => Err(error),
    }
}

fn filesystem_path(item: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string();
        CoTaskMemFree(Some(name.0.cast()));
        path.ok().map(PathBuf::from)
    }
}

fn pick_one(
    options: FILEOPENDIALOGOPTIONS,
    filters: &[Filter<'_>],
    initial_dir: Option<&Path>,
) -> Option<PathBuf> {
    let _com = ComGuard::new().ok()?;
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    configure(&dialog, options, filters, initial_dir).ok()?;
    if !show(&dialog).ok()? {
        return None;
    }
    filesystem_path(&unsafe { dialog.GetResult() }.ok()?)
}

pub fn pick_file(filter: Option<(&str, &[&str])>) -> Option<PathBuf> {
    let list: Vec<Filter<'_>> = filter.into_iter().collect();
    pick_one(FILEOPENDIALOGOPTIONS::default(), &list, None)
}

pub fn pick_file_with_filters(
    initial_dir: Option<&Path>,
    filters: &[(&str, &[&str])],
) -> Option<PathBuf> {
    pick_one(FILEOPENDIALOGOPTIONS::default(), filters, initial_dir)
}

pub fn pick_files() -> Vec<PathBuf> {
    fn paths() -> Option<Vec<PathBuf>> {
        let _com = ComGuard::new().ok()?;
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
        configure(&dialog, FOS_ALLOWMULTISELECT, &[], None).ok()?;
        if !show(&dialog).ok()? {
            return None;
        }
        let items = unsafe { dialog.GetResults() }.ok()?;
        let count = unsafe { items.GetCount() }.ok()?;
        Some(
            (0..count)
                .filter_map(|index| filesystem_path(&unsafe { items.GetItemAt(index) }.ok()?))
                .collect(),
        )
    }
    paths().unwrap_or_default()
}

pub fn pick_folder() -> Option<PathBuf> {
    pick_one(FOS_PICKFOLDERS, &[], None)
}

pub fn save_file(filter: Option<(&str, &[&str])>, default_name: &str) -> Option<PathBuf> {
    let _com = ComGuard::new().ok()?;
    let dialog: IFileSaveDialog =
        unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let list: Vec<Filter<'_>> = filter.into_iter().collect();
    configure(&dialog, FOS_OVERWRITEPROMPT, &list, None).ok()?;
    unsafe {
        if let Some(extension) = filter.and_then(|(_, extensions)| extensions.first()) {
            let extension = wide(extension);
            dialog
                .SetDefaultExtension(PCWSTR(extension.as_ptr()))
                .ok()?;
        }
        let filename = wide(default_name);
        dialog.SetFileName(PCWSTR(filename.as_ptr())).ok()?;
    }
    if !show(&dialog).ok()? {
        return None;
    }
    filesystem_path(&unsafe { dialog.GetResult() }.ok()?)
}

pub fn error_message_box(title: &str, description: &str) {
    let caption = wide(title);
    let body = wide(description);
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(body.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_OK
                | MB_ICONERROR
                | MB_SETFOREGROUND
                | windows::Win32::UI::WindowsAndMessaging::MB_TOPMOST,
        );
    }
}

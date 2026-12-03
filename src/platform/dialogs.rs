//! Native file pickers and error messages.

use super::{ComGuard, wide};
use std::path::PathBuf;
use windows::{
    Win32::{
        Foundation::ERROR_CANCELLED,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
        UI::{
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW},
        },
    },
    core::{HRESULT, PCWSTR},
};

type Filter<'a> = (&'a str, &'a [&'a str]);

fn configure(
    dialog: &IFileDialog,
    options: FILEOPENDIALOGOPTIONS,
    filter: Option<Filter<'_>>,
) -> windows::core::Result<()> {
    // Preserve the open/save dialog's default options alongside the requested flags.
    unsafe {
        dialog
            .SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | options)?;
        if let Some((label, extensions)) = filter.filter(|(_, extensions)| !extensions.is_empty()) {
            let name = wide(label);
            let pattern = extensions
                .iter()
                .map(|extension| format!("*.{extension}"))
                .collect::<Vec<_>>()
                .join(";");
            let pattern = wide(&pattern);
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: PCWSTR(name.as_ptr()),
                pszSpec: PCWSTR(pattern.as_ptr()),
            }])?;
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

fn pick_one(options: FILEOPENDIALOGOPTIONS, filter: Option<Filter<'_>>) -> Option<PathBuf> {
    let _com = ComGuard::new().ok()?;
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    configure(&dialog, options, filter).ok()?;
    if !show(&dialog).ok()? {
        return None;
    }
    filesystem_path(&unsafe { dialog.GetResult() }.ok()?)
}

pub fn pick_file(filter: Option<(&str, &[&str])>) -> Option<PathBuf> {
    pick_one(FILEOPENDIALOGOPTIONS::default(), filter)
}

pub fn pick_files() -> Vec<PathBuf> {
    fn paths() -> Option<Vec<PathBuf>> {
        let _com = ComGuard::new().ok()?;
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
        configure(&dialog, FOS_ALLOWMULTISELECT, None).ok()?;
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
    pick_one(FOS_PICKFOLDERS, None)
}

pub fn save_file(filter: Option<(&str, &[&str])>, default_name: &str) -> Option<PathBuf> {
    let _com = ComGuard::new().ok()?;
    let dialog: IFileSaveDialog =
        unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
    configure(&dialog, FOS_OVERWRITEPROMPT, filter).ok()?;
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
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

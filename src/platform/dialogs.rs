//! Native file pickers and error messages.

use super::{ComGuard, wide};
use std::{
    ffi::OsStr,
    fs::OpenOptions,
    io::Write,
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

static EXPORT_TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub fn write_export_atomic(path: &Path, export: &crate::model::Export) -> std::io::Result<()> {
    let mut temp_name = path.as_os_str().to_os_string();
    temp_name.push(format!(
        ".raptim-tmp-{}-{}",
        std::process::id(),
        EXPORT_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let temp_path = PathBuf::from(temp_name);
    let mut created = false;
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        created = true;
        let mut buffer = std::io::BufWriter::new(&mut file);
        serde_json::to_writer_pretty(&mut buffer, export).map_err(std::io::Error::other)?;
        buffer.flush()?;
        drop(buffer);
        if file.metadata()?.len() > crate::storage::MAX_EXPORT_BYTES as u64 {
            return Err(std::io::Error::other(crate::storage::export_limit_message()));
        }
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
            MB_OK
                | MB_ICONERROR
                | MB_SETFOREGROUND
                | windows::Win32::UI::WindowsAndMessaging::MB_TOPMOST,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Collection, Export, Settings};

    #[test]
    fn atomic_export_creates_and_replaces_without_leaving_temporary_files() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("library.json");
        let export = Export {
            format_version: 2,
            collections: vec![Collection {
                id: 1,
                parent_id: None,
                name: "Group".into(),
                position: 0,
            }],
            entries: Vec::new(),
            settings: Settings::default(),
        };

        write_export_atomic(&destination, &export).unwrap();
        let first = std::fs::read(&destination).unwrap();
        assert_eq!(
            serde_json::from_slice::<Export>(&first)
                .unwrap()
                .collections[0]
                .name,
            "Group"
        );

        let mut replacement = export.clone();
        replacement.collections[0].name = "Replacement".into();
        write_export_atomic(&destination, &replacement).unwrap();
        assert_eq!(
            serde_json::from_slice::<Export>(&std::fs::read(&destination).unwrap())
                .unwrap()
                .collections[0]
                .name,
            "Replacement"
        );
        let previous = std::fs::read(&destination).unwrap();
        let item = crate::model::Entry {
            icon: vec![0; 256 * 1024],
            id: 1,
            collection_id: 1,
            name: "Test".into(),
            aliases: String::new(),
            notes: String::new(),
            position: 0,
            target: crate::model::Target::Url {
                url: "https://example.org/".into(),
            },
        };
        replacement.entries = (1..=97)
            .map(|id| crate::model::Entry {
                id,
                target: crate::model::Target::Url {
                    url: format!("https://example.org/{id}"),
                },
                ..item.clone()
            })
            .collect();
        assert!(write_export_atomic(&destination, &replacement).is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), previous);
        assert_eq!(
            std::fs::read_dir(directory.path())
                .unwrap()
                .filter_map(Result::ok)
                .count(),
            1
        );
    }
}

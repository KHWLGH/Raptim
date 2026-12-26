use super::*;
use rusqlite::OpenFlags;
use std::{fs::File, io::Read};

const MAX_LEGACY_JSON_BYTES: u64 = 32 * 1024 * 1024;

/// The open read transaction pins the same icon pages from preview through confirmation.
pub struct PreparedRestore {
    data: Export,
    base: std::path::PathBuf,
    keys: Vec<String>,
    source: Option<Connection>,
}

impl PreparedRestore {
    pub fn open(path: &Path, data_dir: &Path) -> Result<Self> {
        let base = crate::paths::normal_path(data_dir);
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            let mut bytes = Vec::new();
            File::open(path)?
                .take(MAX_LEGACY_JSON_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_LEGACY_JSON_BYTES {
                return Err(Error::Invalid(
                    crate::i18n::t(
                        "旧 JSON 备份超过 32 MiB",
                        "Legacy JSON backup exceeds 32 MiB",
                    )
                    .into(),
                ));
            }
            let mut data: Export = serde_json::from_slice(&bytes)?;
            data.settings.edge_hide = data.settings.effective_edge_hide();
            data.settings.legacy_corner_enabled = false;
            let keys = Store::restore_keys(&base, &data)?;
            return Ok(Self {
                data,
                base,
                keys,
                source: None,
            });
        }
        let (source, data, keys) = database_snapshot(path, &base)?;
        Ok(Self {
            data,
            base,
            keys,
            source: Some(source),
        })
    }

    pub fn counts(&self) -> (usize, usize) {
        (self.data.collections.len(), self.data.entries.len())
    }

    pub fn settings(&self) -> &Settings {
        &self.data.settings
    }

    pub fn apply(&self, store: &mut Store) -> Result<()> {
        if self.base == store.base {
            store.replace_library_with_keys(&self.data, &self.keys, self.source.as_ref())
        } else {
            store.replace_library(&self.data, self.source.as_ref())
        }
    }
}

fn database_snapshot(path: &Path, base: &Path) -> Result<(Connection, Export, Vec<String>)> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.busy_timeout(Duration::from_secs(2))?;
    conn.execute_batch("PRAGMA trusted_schema=OFF; BEGIN")?;
    let version: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let tables: usize = conn.query_row("SELECT count(*) FROM pragma_table_list WHERE schema='main' AND type='table' AND name IN ('entries','collections','settings','local_state')", [], |r| r.get(0))?;
    if version != SCHEMA_VERSION || tables != 4 {
        return Err(Error::Invalid(
            crate::i18n::t(
                "无法识别此 Raptim 数据库版本或结构",
                "Unsupported Raptim database version or schema",
            )
            .into(),
        ));
    }
    // Verify the v2 columns and covering index even for an empty library.
    conn.prepare("SELECT id,dup_key FROM entries INDEXED BY entries_collection LIMIT 0")?;
    conn.prepare("SELECT id,payload FROM local_state LIMIT 0")?;
    let (entries, collections): (usize, usize) = conn.query_row(
        "SELECT (SELECT count(*) FROM entries), (SELECT count(*) FROM collections)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if entries > MAX_ENTRIES || collections > MAX_COLLECTIONS {
        return Err(Error::Invalid(
            crate::i18n::t(
                "数据量超出当前版本限制",
                "Data exceeds current version limits.",
            )
            .into(),
        ));
    }
    let check: String = conn.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if check != "ok" {
        return Err(Error::Invalid(format!("SQLite: {check}")));
    }
    let data = Export {
        format_version: version,
        collections: Store::collections_in(&conn)?,
        entries: Store::entry_metadata(&conn, entries)?.0,
        settings: Store::settings_in(&conn)?,
    };
    let keys = Store::restore_keys(base, &data)?;
    Ok((conn, data, keys))
}

impl Store {
    /// The caller owns a newly created temporary destination and publishes it after success.
    pub(crate) fn write_backup(source_path: &Path, temporary: &Path) -> Result<()> {
        let (source, _, _) = database_snapshot(
            source_path,
            &crate::paths::normal_path(source_path.parent().unwrap_or(Path::new("."))),
        )?;
        source.backup(rusqlite::MAIN_DB, temporary, None)?;
        // Ship a standalone database, including when opened from read-only media.
        let snapshot = Connection::open(temporary)?;
        snapshot.pragma_update(None, "journal_mode", "DELETE")?;
        snapshot.close().map_err(|(_, error)| error)?;
        Ok(())
    }
}

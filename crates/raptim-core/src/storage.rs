use crate::model::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde::de::DeserializeOwned;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct InitialState {
    pub collections: Vec<Collection>,
    pub entries: Vec<Entry>,
    pub has_icon: HashSet<i64>,
    pub settings: Settings,
}

#[derive(Clone, Debug, Default)]
pub struct FolderSyncReport {
    pub added: Vec<(i64, Target)>,
    pub removed: usize,
    pub updated: usize,
    pub reordered: bool,
}

pub struct Store {
    conn: Connection,
    base: std::path::PathBuf,
    last_data_version: i64,
    last_entry_count: usize,
    initial_state: Option<InitialState>,
    dirty_icons: HashSet<i64>,
    all_icons_dirty: bool,
}
mod backup;
pub use backup::PreparedRestore;

pub const MAX_COLLECTIONS: usize = 10_000;
const MAX_ENTRIES: usize = 100_000;
const SCHEMA_VERSION: u32 = 2;
type ValidatedEntries = (Vec<Entry>, HashSet<i64>, Vec<(i64, String)>, i64);
type InitialSnapshot = (InitialState, Vec<(i64, String)>, i64);
const SCHEMA_DDL: &str = "CREATE TABLE collections (id INTEGER PRIMARY KEY, parent_id INTEGER REFERENCES collections(id) ON DELETE RESTRICT, name TEXT NOT NULL, position INTEGER NOT NULL);
                CREATE TABLE entries (id INTEGER PRIMARY KEY, collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE RESTRICT, payload TEXT NOT NULL, position INTEGER NOT NULL, icon BLOB, dup_key TEXT NOT NULL);
                CREATE INDEX entries_collection ON entries(collection_id, dup_key);
                CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK(id=1), payload TEXT NOT NULL);
                CREATE TABLE local_state (id INTEGER PRIMARY KEY CHECK(id=1), payload TEXT NOT NULL);
                PRAGMA user_version=2;";

#[inline]
fn ensure_entries_sorted(entries: &mut [Entry]) {
    if !entries.is_sorted_by_key(|e| (e.position, e.id)) {
        entries.sort_unstable_by_key(|e| (e.position, e.id));
    }
}

fn json_from_row<T: DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    index: usize,
) -> rusqlite::Result<T> {
    let bytes = match row.get_ref(index)? {
        rusqlite::types::ValueRef::Text(bytes) => bytes,
        other => {
            other.as_str()?;
            unreachable!()
        }
    };
    serde_json::from_slice(bytes).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

#[derive(serde::Serialize)]
struct EntryPayload<'a> {
    icon: &'static str,
    id: i64,
    collection_id: i64,
    name: &'a str,
    aliases: &'a str,
    notes: &'a str,
    target: &'a Target,
    position: i64,
}
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(2))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version != SCHEMA_VERSION {
            let tables: i64 =
                conn.query_row("SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'", [], |row| row.get(0))?;
            if tables != 0 {
                // Raptim restarts its version counter, so a foreign version number cannot tell a
                // future build from a pre-reset one; the table set is what separates the wording.
                let ours: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('collections','entries','settings','local_state')", [], |row| row.get(0))?;
                return Err(Error::Invalid(if ours == 4 {
                    match crate::i18n::locale() {
                        crate::i18n::Locale::ZhCn => format!(
                            "该数据库不是当前版本支持的格式（user_version={version}）；未修改数据"
                        ),
                        crate::i18n::Locale::EnUs => format!(
                            "Unsupported database format (user_version={version}); data left untouched."
                        ),
                    }
                } else {
                    crate::i18n::t(
                        "无法识别该数据库；未修改数据",
                        "Unrecognized database file; data left untouched.",
                    )
                    .into()
                }));
            }
            let tx = conn.transaction()?;
            tx.execute_batch(SCHEMA_DDL)?;
            tx.execute(
                "INSERT INTO collections VALUES (1, NULL, ?1, 0), (2, 1, ?2, 0)",
                params![
                    crate::i18n::default_group_name(),
                    crate::i18n::default_category_name()
                ],
            )?;
            tx.execute(
                "INSERT INTO settings VALUES(1, ?1)",
                [serde_json::to_string(&Settings::for_new_library())?],
            )?;
            tx.commit()?;
        }
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        // Measured, not assumed: capping the page cache at 4 MiB (`cache_size=-4000`) doubled the
        // startup table read from 27.8 to 56.5 ms, because the icon BLOBs alone exceed it. SQLite's
        // 12.5 MiB default stays.
        let base = crate::paths::normal_path(std::path::absolute(path)?.parent().unwrap());
        let mut store = Self {
            conn,
            base,
            last_data_version: 0,
            last_entry_count: 0,
            initial_state: None,
            dirty_icons: HashSet::new(),
            all_icons_dirty: false,
        };
        // Fail visibly on damaged payload/settings. Never silently replace user data.
        let (validated, stale_dup_keys, snapshot_version) = store.read_initial_state()?;
        // SQLite's `entries.id INTEGER PRIMARY KEY` already enforces unique row IDs.
        validate_library_inner(
            &validated.collections,
            &validated.entries,
            &validated.settings,
            false,
        )?;
        store.update_stale_dup_keys(stale_dup_keys)?;
        store.last_entry_count = validated.entries.len();
        store.last_data_version = snapshot_version;
        store.initial_state = Some(validated);
        Ok(store)
    }

    /// Opens a lightweight second SQLite connection for trusted background writes (external
    /// launcher imports and icon batches) without running the startup validation scan.
    pub fn open_background_writer(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        let version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version != SCHEMA_VERSION {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "无法识别该数据库；未修改数据",
                    "Unrecognized database file; data left untouched.",
                )
                .into(),
            ));
        }
        let base = crate::paths::normal_path(std::path::absolute(path)?.parent().unwrap());
        let last_data_version = Self::data_version_in(&conn)?;
        let count: i64 = conn.query_row("SELECT count(*) FROM entries", [], |row| row.get(0))?;
        Ok(Self {
            conn,
            base,
            last_data_version,
            last_entry_count: count as usize,
            initial_state: None,
            dirty_icons: HashSet::new(),
            all_icons_dirty: false,
        })
    }

    /// Acknowledges commits performed by Raptim's own trusted background writer so the next
    /// `entries_meta()` fast path does not force a full external-change validation reset.
    pub fn acknowledge_data_version(&mut self) -> Result<()> {
        self.last_data_version = Self::data_version_in(&self.conn)?;
        Ok(())
    }

    /// Synchronizes cached entry count and `PRAGMA data_version` after swapping in a snapshot
    /// produced by a background import transaction on this process's own writer connection.
    pub fn sync_after_background_snapshot(&mut self, entry_count: usize) -> Result<()> {
        self.last_entry_count = entry_count;
        self.acknowledge_data_version()
    }

    /// Executes an atomic multi-step import inside a single `IMMEDIATE` transaction so groups,
    /// categories, and entries either all commit together or roll back cleanly on error.
    pub(crate) fn in_import_transaction<T>(
        &mut self,
        f: impl FnOnce(&mut ImportTx<'_>) -> Result<T>,
    ) -> Result<T> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let base = self.base.clone();
        let mut import_tx = ImportTx {
            tx,
            base,
            added_entries: 0,
        };
        let output = f(&mut import_tx)?;
        let added = import_tx.added_entries;
        import_tx.tx.commit()?;
        self.last_entry_count += added;
        Ok(output)
    }
    pub fn take_initial(&mut self) -> Result<Export> {
        let export = self.export()?;
        self.initial_state = None;
        Ok(export)
    }
    pub fn take_initial_state(&mut self) -> Result<InitialState> {
        match self.initial_state.take() {
            Some(data) => Ok(data),
            None => {
                let (state, stale_dup_keys, snapshot_version) = self.read_initial_state()?;
                self.update_stale_dup_keys(stale_dup_keys)?;
                self.last_entry_count = state.entries.len();
                self.last_data_version = snapshot_version;
                Ok(state)
            }
        }
    }
    fn read_initial_state(&self) -> Result<InitialSnapshot> {
        let tx = self.conn.unchecked_transaction()?;
        let (entries, has_icon, stale_dup_keys, snapshot_version) =
            self.entries_meta_validated_in(&tx)?;
        let collections = Self::collections_in(&tx)?;
        let settings = Self::settings_in(&tx)?;
        tx.commit()?;
        Ok((
            InitialState {
                collections,
                entries,
                has_icon,
                settings,
            },
            stale_dup_keys,
            snapshot_version,
        ))
    }
    fn update_stale_dup_keys(&mut self, stale: Vec<(i64, String)>) -> Result<()> {
        if stale.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut statement = tx.prepare_cached("UPDATE entries SET dup_key=?1 WHERE id=?2")?;
            for (id, key) in stale {
                statement.execute(params![key, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn window_state(&self) -> Result<crate::session::WindowState> {
        let state: Option<Option<crate::session::WindowState>> = self
            .conn
            .query_row("SELECT payload FROM local_state WHERE id=1", [], |r| {
                let json = r.get_ref(0)?.as_str()?;
                Ok(serde_json::from_str(json).ok())
            })
            .optional()?;
        Ok(state.flatten().unwrap_or_default())
    }
    pub fn save_window_state(&mut self, state: &crate::session::WindowState) -> Result<()> {
        if !state.valid_geometry() {
            return Err(Error::Invalid(
                crate::i18n::t("窗口几何无效", "Invalid window geometry.").into(),
            ));
        }
        self.conn.execute("INSERT INTO local_state VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET payload=excluded.payload", [serde_json::to_string(state)?])?;
        Ok(())
    }
    /// Persists `always_on_top` independently of whether the main window has already saved live
    /// geometry, seeding default valid dimensions if `local_state` is empty or incomplete.
    pub fn save_always_on_top(
        &mut self,
        always_on_top: bool,
    ) -> Result<crate::session::WindowState> {
        let mut state = self.window_state()?;
        state.always_on_top = always_on_top;
        if !state.valid_geometry() {
            state.width = 396.0;
            state.height = 540.0;
            if state
                .edge
                .is_some_and(|id| crate::docking::Edge::from_id(id).is_none())
            {
                state.edge = None;
            }
        }
        self.save_window_state(&state)?;
        Ok(state)
    }
    /// IDs are supplied in display order. All validation completes before any write.
    pub fn batch_entries(
        &mut self,
        ids: &[i64],
        destination: Option<i64>,
        copy: bool,
    ) -> Result<()> {
        if ids.is_empty() {
            return Err(Error::Invalid(
                crate::i18n::t("请先选择项目", "Select at least one item first.").into(),
            ));
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let mut stmt =
            tx.prepare("SELECT id,collection_id,payload,position FROM entries WHERE id=?1")?;
        let mut seen = HashSet::new();
        let mut selected = Vec::with_capacity(ids.len());
        for id in ids {
            if !seen.insert(*id) {
                return Err(Error::Invalid(
                    crate::i18n::t("选择包含重复项目", "Selection contains duplicate items.")
                        .into(),
                ));
            }
            let row = stmt
                .query_row([*id], |r| {
                    let mut entry: Entry = json_from_row(r, 2)?;
                    entry.id = r.get(0)?;
                    entry.collection_id = r.get(1)?;
                    entry.position = r.get(3)?;
                    Ok(entry)
                })
                .optional()?
                .ok_or_else(|| {
                    Error::Invalid(
                        crate::i18n::t(
                            "项目已变化，请重新选择",
                            "Items changed; please select again.",
                        )
                        .into(),
                    )
                })?;
            selected.push(row);
        }
        drop(stmt);
        let linked = Self::linked_set_in(&tx)?;
        if let Some(dest) = destination
            && linked.contains(&dest)
        {
            return Err(Self::linked_readonly_error());
        }
        if (destination.is_none() || !copy)
            && selected.iter().any(|e| linked.contains(&e.collection_id))
        {
            return Err(Self::linked_readonly_error());
        }
        if let Some(dest) = destination {
            if !self
                .collections()?
                .iter()
                .any(|c| c.id == dest && c.parent_id.is_some())
            {
                return Err(Error::Invalid(
                    crate::i18n::t("目标分类已不存在", "Destination category no longer exists.")
                        .into(),
                ));
            }
            // Choosing the category the batch already sits in is not an operation. Refuse it by name:
            // until now the duplicate scan below happened to reject it too, but it reported a clash
            // with a project that was not a clash, which sent the reader looking for one.
            if selected.iter().any(|e| e.collection_id == dest) {
                return Err(Error::Invalid(
                    crate::i18n::t(
                        "项目已经在所选分类里；整批未修改",
                        "Items are already in the selected category; nothing changed.",
                    )
                    .into(),
                ));
            }
            let mut taken = Self::slots_of(&self.conn, &[])?;
            let keys: Vec<String> = selected.iter().map(|e| self.dup_key(e)).collect();
            if let Some(name) = Self::first_clash(
                &mut taken,
                selected
                    .iter()
                    .zip(&keys)
                    .map(|(e, key)| (dest, e, key.as_str())),
            ) {
                return Err(Error::Invalid(match crate::i18n::locale() {
                    crate::i18n::Locale::ZhCn => {
                        format!("目标分类存在重复项目：{name}；整批未修改")
                    }
                    crate::i18n::Locale::EnUs => {
                        format!(
                            "Duplicate target in destination category: {name}; nothing changed."
                        )
                    }
                }));
            }
        }

        let mut position: i64 = tx.query_row(
            "SELECT coalesce(max(position),-1)+1 FROM entries",
            [],
            |r| r.get(0),
        )?;
        let mut copy_ids = allocate_ids(
            &tx,
            "entries",
            if copy && destination.is_some() {
                selected.len()
            } else {
                0
            },
        )?
        .into_iter();
        if let Some(dest) = destination {
            if copy {
                let mut insert = tx.prepare_cached(
                    "INSERT INTO entries(id,collection_id,payload,position,icon,dup_key) SELECT ?6,?1,?2,?3,icon,?4 FROM entries WHERE id=?5",
                )?;
                for entry in selected {
                    let entry_id = entry.id;
                    let mut updated = entry;
                    updated.collection_id = dest;
                    updated.position = position;
                    updated.id = 0;
                    let payload = Self::payload_of(&updated)?;
                    let dup_key = self.dup_key(&updated);
                    insert.execute(params![
                        dest,
                        payload,
                        position,
                        dup_key,
                        entry_id,
                        copy_ids.next().unwrap()
                    ])?;
                    position += 1;
                }
            } else {
                let mut update = tx.prepare_cached(
                    "UPDATE entries SET collection_id=?1,payload=?2,position=?3,dup_key=?4 WHERE id=?5",
                )?;
                for entry in selected {
                    let entry_id = entry.id;
                    let mut updated = entry;
                    updated.collection_id = dest;
                    updated.position = position;
                    let payload = Self::payload_of(&updated)?;
                    let dup_key = self.dup_key(&updated);
                    update.execute(params![dest, payload, position, dup_key, entry_id])?;
                    position += 1;
                }
            }
        } else {
            let mut delete = tx.prepare_cached("DELETE FROM entries WHERE id=?1")?;
            for entry in selected {
                delete.execute([entry.id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    /// Guards the "every group owns at least one real category, no entry sits on a group"
    /// invariant, which the write paths that accept an arbitrary collection id rely on.
    pub fn ensure_categories(&mut self) -> Result<()> {
        let needs: bool = self.conn.query_row("SELECT EXISTS(SELECT 1 FROM collections g WHERE g.parent_id IS NULL AND (NOT EXISTS(SELECT 1 FROM collections c WHERE c.parent_id=g.id) OR EXISTS(SELECT 1 FROM entries e WHERE e.collection_id=g.id)))", [], |r| r.get(0))?;
        if needs {
            let tx = self.conn.transaction()?;
            normalize_categories(&tx)?;
            tx.commit()?;
            self.initial_state = None;
        }
        Ok(())
    }
    /// The dedup identity this store commits: the target as the Shell would see it, resolved
    /// against the directory the database lives in. Every duplicate check and the `dup_key` column
    /// go through here, so a probe cannot answer about a different string than the one it indexes.
    fn write_path_key_into(base: &Path, path: &str, out: &mut String) {
        if path.is_empty() {
            return;
        }
        let append = |text: &str, dst: &mut String| {
            if text.is_ascii() {
                dst.reserve(text.len());
                dst.extend(text.bytes().map(|byte| {
                    char::from(if byte == b'/' {
                        b'\\'
                    } else {
                        byte.to_ascii_lowercase()
                    })
                }));
            } else if text.contains('Σ') {
                for ch in text.to_lowercase().chars() {
                    dst.push(if ch == '/' { '\\' } else { ch });
                }
            } else {
                for character in text.chars() {
                    if character == '/' {
                        dst.push('\\');
                    } else {
                        dst.extend(character.to_lowercase());
                    }
                }
            }
        };
        if crate::paths::is_clean_drive_absolute(path) {
            append(path, out);
        } else {
            let resolved = crate::paths::absolute_normalized_base(path, base);
            append(&resolved.to_string_lossy(), out);
        }
    }

    fn write_storage_key_into(base: &Path, target: &Target, out: &mut String) {
        use std::fmt::Write as _;
        out.clear();
        match target {
            Target::Url { .. }
            | Target::App { .. }
            | Target::SystemAction { .. }
            | Target::Keystroke { .. } => target.write_non_path_duplicate_key_into(out),
            Target::Program {
                path,
                arguments,
                working_dir,
                elevated,
                show,
            } => {
                Self::write_path_key_into(base, path, out);
                let _ = write!(out, "|{arguments}|");
                Self::write_path_key_into(base, working_dir, out);
                let _ = write!(out, "|{elevated}|{}", show.index());
            }
            Target::Shortcut { path, show } => {
                let _ = write!(out, "{}|", target.kind_index());
                Self::write_path_key_into(base, path, out);
                let _ = write!(out, "|{}", show.index());
            }
            Target::File { path } | Target::Folder { path } => {
                let _ = write!(out, "{}|", target.kind_index());
                Self::write_path_key_into(base, path, out);
            }
        }
    }
    fn storage_key(base: &Path, target: &Target) -> String {
        let mut key = String::with_capacity(target.value().len() + 32);
        Self::write_storage_key_into(base, target, &mut key);
        key
    }
    /// The `payload` column: the entry without its icon, which lives in the `icon` BLOB column so
    /// that reading a library never decodes icon bytes. A version 1 database kept both in one JSON
    /// document, where `Vec<u8>` costs ~3.6 text characters per byte and one token each.
    fn payload_of(entry: &Entry) -> Result<String> {
        Ok(serde_json::to_string(&EntryPayload {
            icon: "",
            id: 0,
            collection_id: 0,
            name: &entry.name,
            aliases: &entry.aliases,
            notes: &entry.notes,
            target: &entry.target,
            position: 0,
        })?)
    }
    /// The dedup identity, materialised because `storage_key` absolutises paths against the data
    /// directory and lower-cases URLs, neither of which SQLite can express. It exists so the
    /// duplicate-target check is an index probe instead of a full-table re-read.
    fn dup_key(&self, entry: &Entry) -> String {
        Self::storage_key(&self.base, &entry.target)
    }

    fn slot_taken(conn: &Connection, collection_id: i64, key: &str, except: i64) -> Result<bool> {
        let mut statement = conn.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM entries WHERE collection_id=?1 AND dup_key=?2 AND id<>?3)",
        )?;
        Ok(statement.query_row(params![collection_id, key, except], |row| row.get(0))?)
    }

    fn indexed_slots(conn: &Connection, category: Option<i64>) -> Result<HashSet<(i64, String)>> {
        let sql = if category.is_some() {
            "SELECT collection_id,dup_key FROM entries INDEXED BY entries_collection WHERE collection_id=?1"
        } else {
            "SELECT collection_id,dup_key FROM entries INDEXED BY entries_collection"
        };
        let mut statement = conn.prepare_cached(sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(category), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The slots the committed table already holds, as `(collection_id, dup_key)`, minus the rows in
    /// `except`: a rewrite must not be refused by the slot it is itself vacating. Only the dedup
    /// columns are read — a batch check must not re-parse every payload.
    fn slots_of(conn: &Connection, except: &[i64]) -> Result<HashSet<(i64, String)>> {
        if except.is_empty() {
            return Self::indexed_slots(conn, None);
        }
        let mut out = HashSet::new();
        let skip: HashSet<i64> = except.iter().copied().collect();
        let mut statement = conn.prepare_cached(
            "SELECT collection_id,dup_key,id FROM entries INDEXED BY entries_collection",
        )?;
        let rows = statement.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        for row in rows {
            let (collection_id, dup_key, id) = row?;
            if !skip.contains(&id) {
                out.insert((collection_id, dup_key));
            }
        }
        Ok(out)
    }
    /// The name of the first row whose `(collection, key)` slot is already taken, counting the
    /// earlier rows of the same batch. Keys come from `dup_key`, so a probe never answers about a
    /// different string than the one the write goes on to index. The collection is a parameter
    /// rather than read off the entry because a batch move asks about the *destination*. Each write
    /// path hands in the `taken` that is correct for it — the committed table for a rewrite, the
    /// whole library for a move, nothing for a replacement — and picks its own outcome:
    /// `add_entries` skips a repeat silently, every other path refuses the batch.
    fn first_clash<'a, 'b>(
        taken: &mut HashSet<(i64, String)>,
        batch: impl Iterator<Item = (i64, &'a Entry, &'b str)>,
    ) -> Option<String> {
        for (collection_id, entry, key) in batch {
            if !taken.insert((collection_id, key.to_owned())) {
                return Some(entry.name.clone());
            }
        }
        None
    }
    pub fn collections(&self) -> Result<Vec<Collection>> {
        Self::collections_in(&self.conn)
    }
    fn collections_in(conn: &Connection) -> Result<Vec<Collection>> {
        let mut statement = conn.prepare_cached(
            "SELECT id,parent_id,name,position FROM collections ORDER BY position,id",
        )?;
        Ok(statement
            .query_map([], |r| {
                Ok(Collection {
                    id: r.get(0)?,
                    parent_id: r.get(1)?,
                    name: r.get(2)?,
                    position: r.get(3)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?)
    }
    pub fn entries(&self) -> Result<Vec<Entry>> {
        Self::collect_entries(&self.conn)
    }
    fn collect_entries(conn: &Connection) -> Result<Vec<Entry>> {
        let mut statement =
            conn.prepare_cached("SELECT id,collection_id,payload,position,icon FROM entries")?;
        let rows = statement.query_map([], |r| {
            let mut entry: Entry = json_from_row(r, 2)?;
            entry.id = r.get(0)?;
            entry.collection_id = r.get(1)?;
            entry.position = r.get(3)?;
            entry.icon = r.get::<_, Option<Vec<u8>>>(4)?.unwrap_or_default();
            Ok(entry)
        })?;
        let mut entries: Vec<Entry> = rows.collect::<rusqlite::Result<_>>()?;
        ensure_entries_sorted(&mut entries);
        Ok(entries)
    }
    fn entries_without_icons(&self) -> Result<Vec<Entry>> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT id,collection_id,payload,position FROM entries")?;
        let rows = statement.query_map([], |r| {
            let mut entry: Entry = json_from_row(r, 2)?;
            entry.id = r.get(0)?;
            entry.collection_id = r.get(1)?;
            entry.position = r.get(3)?;
            entry.icon.clear();
            Ok(entry)
        })?;
        let mut entries: Vec<Entry> = rows.collect::<rusqlite::Result<_>>()?;
        ensure_entries_sorted(&mut entries);
        Ok(entries)
    }
    fn entries_meta_validated(&self) -> Result<ValidatedEntries> {
        let tx = self.conn.unchecked_transaction()?;
        let out = self.entries_meta_validated_in(&tx)?;
        tx.commit()?;
        Ok(out)
    }
    fn entries_meta_validated_in(&self, conn: &Connection) -> Result<ValidatedEntries> {
        // Read data_version inside the same DEFERRED read transaction as both scans so
        // external commits between scans cannot split the snapshot or advance data_version
        // past unvalidated rows.
        let (entries, has_icon) = Self::entry_metadata(conn, self.last_entry_count)?;
        let entry_index_by_id: HashMap<_, _> =
            entries.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
        // The dup_key column follows the potentially-large icon BLOB in the table row. Read it
        // separately through the covering index so this validation never traverses BLOB overflow
        // pages merely to check a short key.
        let mut index_statement =
            conn.prepare_cached("SELECT id,dup_key FROM entries INDEXED BY entries_collection")?;
        let mut index_rows = index_statement.query([])?;
        let mut stale_dup_keys = Vec::new();
        let mut expected = String::with_capacity(128);
        while let Some(row) = index_rows.next()? {
            use rusqlite::types::Type;
            let id: i64 = row.get(0)?;
            let Some(&index) = entry_index_by_id.get(&id) else {
                continue;
            };
            Self::write_storage_key_into(&self.base, &entries[index].target, &mut expected);
            let stored = row.get_ref(1)?.as_str().map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(1, Type::Text, Box::new(error))
            })?;
            if stored != expected {
                stale_dup_keys.push((id, expected.clone()));
            }
        }
        drop(index_rows);
        drop(index_statement);
        let snapshot_version = Self::data_version_in(conn)?;
        Ok((entries, has_icon, stale_dup_keys, snapshot_version))
    }
    fn entry_metadata(conn: &Connection, capacity: usize) -> Result<(Vec<Entry>, HashSet<i64>)> {
        let mut statement = conn.prepare_cached(
            "SELECT id,collection_id,payload,position,coalesce(length(icon),0),typeof(icon) \
             FROM entries",
        )?;
        let mut rows = statement.query([])?;
        let cap = capacity.max(128);
        let mut entries = Vec::with_capacity(cap);
        let mut has_icon = HashSet::with_capacity(cap);
        while let Some(row) = rows.next()? {
            use rusqlite::types::{Type, ValueRef};
            let icon_type = match row.get_ref(5)? {
                ValueRef::Text(b"blob" | b"null") => None,
                ValueRef::Text(b"integer") => Some(Type::Integer),
                ValueRef::Text(b"real") => Some(Type::Real),
                _ => Some(Type::Text),
            };
            if let Some(icon_type) = icon_type {
                return Err(rusqlite::Error::InvalidColumnType(4, "icon".into(), icon_type).into());
            }
            let icon_len: i64 = row.get(4)?;
            if icon_len > 256 * 1024 {
                return Err(Error::Invalid(
                    crate::i18n::t("图标数据过大", "Icon data is too large.").into(),
                ));
            }
            let mut entry: Entry = json_from_row(row, 2)?;
            entry.id = row.get(0)?;
            entry.collection_id = row.get(1)?;
            entry.position = row.get(3)?;
            entry.icon = Vec::new();
            if icon_len > 0 {
                has_icon.insert(entry.id);
            }
            entries.push(entry);
        }
        ensure_entries_sorted(&mut entries);
        Ok((entries, has_icon))
    }
    pub fn icon_bytes(&self, id: i64) -> Result<Vec<u8>> {
        Self::read_icon(&self.conn, id)
    }

    pub fn icon_bytes_batch(&self, ids: &[i64]) -> Result<Vec<(i64, Vec<u8>)>> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT icon FROM entries WHERE id=?1")?;
        let mut icons = Vec::with_capacity(ids.len());
        for &id in ids {
            let icon: Option<Vec<u8>> = statement
                .query_row([id], |row| row.get(0))
                .optional()?
                .flatten();
            icons.push((id, icon.unwrap_or_default()));
        }
        Ok(icons)
    }

    #[cfg(test)]
    fn data_version(&self) -> Result<i64> {
        Self::data_version_in(&self.conn)
    }
    fn data_version_in(conn: &Connection) -> Result<i64> {
        Ok(conn
            .prepare_cached("PRAGMA data_version")?
            .query_row([], |row| row.get(0))?)
    }
    fn read_icon(conn: &Connection, id: i64) -> Result<Vec<u8>> {
        Ok(conn
            .prepare_cached("SELECT icon FROM entries WHERE id=?1")?
            .query_row([id], |row| row.get::<_, Option<Vec<u8>>>(0))
            .optional()?
            .flatten()
            .unwrap_or_default())
    }
    /// Returns entry metadata, IDs with stored icons, changed icon IDs, and the full-reset flag.
    #[allow(clippy::type_complexity)]
    pub fn entries_meta(&mut self) -> Result<(Vec<Entry>, HashSet<i64>, HashSet<i64>, bool)> {
        let fast_result = {
            let tx = self.conn.unchecked_transaction()?;
            let mut statement = tx.prepare_cached(
                "SELECT id,collection_id,payload,position,coalesce(length(icon),0) FROM entries",
            )?;
            let mut rows = statement.query([])?;
            let first = rows.next()?;
            // Now the DEFERRED transaction holds a read snapshot; check whether any other
            // connection modified the database since our last validated snapshot.
            let snapshot_version = Self::data_version_in(&tx)?;
            if snapshot_version == self.last_data_version {
                let mut entries = Vec::with_capacity(self.last_entry_count);
                let mut has_icon = HashSet::with_capacity(self.last_entry_count);
                let mut current = first;
                while let Some(row) = current {
                    let icon_len: i64 = row.get(4)?;
                    let mut entry: Entry = json_from_row(row, 2)?;
                    entry.id = row.get(0)?;
                    entry.collection_id = row.get(1)?;
                    entry.position = row.get(3)?;
                    entry.icon.clear();
                    if icon_len > 0 {
                        has_icon.insert(entry.id);
                    }
                    entries.push(entry);
                    current = rows.next()?;
                }
                drop(rows);
                drop(statement);
                tx.commit()?;
                ensure_entries_sorted(&mut entries);
                Some((entries, has_icon))
            } else {
                drop(rows);
                drop(statement);
                tx.commit()?;
                None
            }
        };
        let (entries, has_icon) = match fast_result {
            Some(pair) => pair,
            None => {
                let (entries, has_icon, stale_dup_keys, snapshot_version) =
                    self.entries_meta_validated()?;
                self.update_stale_dup_keys(stale_dup_keys)?;
                self.last_data_version = snapshot_version;
                self.all_icons_dirty = true;
                (entries, has_icon)
            }
        };
        self.last_entry_count = entries.len();
        Ok((
            entries,
            has_icon,
            std::mem::take(&mut self.dirty_icons),
            std::mem::take(&mut self.all_icons_dirty),
        ))
    }
    fn entry_positions(&self) -> Result<Vec<(i64, i64)>> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT id,collection_id FROM entries ORDER BY position,id")?;
        let rows = statement.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    /// Reads all entry metadata while reusing in-memory icon bytes for rows whose icons have not
    /// changed since the last refresh. Only newly inserted rows or rows whose icon column was
    /// modified fetch their BLOB from SQLite.
    pub fn entries_reusing_icons(
        &mut self,
        previous: &mut [Entry],
    ) -> Result<(Vec<Entry>, HashSet<i64>)> {
        if self.all_icons_dirty || previous.is_empty() {
            self.all_icons_dirty = false;
            self.dirty_icons.clear();
            let all = self.entries()?;
            let rehashed = all.iter().map(|e| e.id).collect();
            return Ok((all, rehashed));
        }
        let mut prev_index: HashMap<i64, usize> = previous
            .iter()
            .enumerate()
            .filter(|(_, e)| !self.dirty_icons.contains(&e.id))
            .map(|(idx, e)| (e.id, idx))
            .collect();
        let mut list = self.entries_without_icons()?;
        let mut icon_stmt = self
            .conn
            .prepare_cached("SELECT icon FROM entries WHERE id=?1")?;
        let mut loaded_icons = Vec::new();
        let mut rehashed = HashSet::new();
        for (pos, entry) in list.iter().enumerate() {
            if !prev_index.contains_key(&entry.id) {
                let icon: Option<Vec<u8>> = icon_stmt
                    .query_row([entry.id], |r| r.get(0))
                    .optional()?
                    .flatten();
                loaded_icons.push((pos, icon.unwrap_or_default()));
                rehashed.insert(entry.id);
            }
        }
        drop(icon_stmt);
        for (pos, icon) in loaded_icons {
            list[pos].icon = icon;
        }
        for entry in &mut list {
            if let Some(idx) = prev_index.remove(&entry.id) {
                entry.icon = std::mem::take(&mut previous[idx].icon);
            }
        }
        self.dirty_icons.clear();
        Ok((list, rehashed))
    }
    pub fn settings(&self) -> Result<Settings> {
        Self::settings_in(&self.conn)
    }
    fn settings_in(conn: &Connection) -> Result<Settings> {
        let mut settings: Settings =
            conn.query_row("SELECT payload FROM settings WHERE id=1", [], |row| {
                json_from_row(row, 0)
            })?;
        settings.edge_hide = settings.effective_edge_hide();
        settings.legacy_corner_enabled = false;
        Ok(settings)
    }
    fn linked_readonly_error() -> Error {
        Error::Invalid(
            crate::i18n::t(
                "关联文件夹分类为只读镜像，不支持手动编辑或修改",
                "Linked folder categories are read-only mirrors and cannot be edited manually.",
            )
            .into(),
        )
    }
    fn linked_set_in(conn: &Connection) -> Result<HashSet<i64>> {
        let settings = Self::settings_in(conn)?;
        Ok(settings
            .linked_folders
            .into_iter()
            .map(|link| link.collection_id)
            .collect())
    }
    fn prune_linked_folders_in(conn: &Connection, removed_ids: &[i64]) -> Result<()> {
        if removed_ids.is_empty() {
            return Ok(());
        }
        let mut settings = Self::settings_in(conn)?;
        let before = settings.linked_folders.len();
        settings
            .linked_folders
            .retain(|link| !removed_ids.contains(&link.collection_id));
        if settings.linked_folders.len() != before {
            conn.execute(
                "UPDATE settings SET payload=?1 WHERE id=1",
                [serde_json::to_string(&settings)?],
            )?;
        }
        Ok(())
    }
    fn prune_collection_views_in(conn: &Connection, removed_ids: &[i64]) -> Result<()> {
        if removed_ids.is_empty() {
            return Ok(());
        }
        let mut settings = Self::settings_in(conn)?;
        let before_views = settings.collection_views.len();
        let before_icons = settings.collection_icons.len();
        for id in removed_ids {
            settings.collection_views.remove(id);
            settings.collection_icons.remove(id);
        }
        if settings.collection_views.len() != before_views
            || settings.collection_icons.len() != before_icons
        {
            conn.execute(
                "UPDATE settings SET payload=?1 WHERE id=1",
                [serde_json::to_string(&settings)?],
            )?;
        }
        Ok(())
    }
    pub fn set_linked_folder(
        &mut self,
        collection_id: i64,
        path: Option<String>,
        clear_existing: bool,
    ) -> Result<Settings> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let collections = Self::collections_in(&tx)?;
        if !collections
            .iter()
            .any(|c| c.id == collection_id && c.parent_id.is_some())
        {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "只能为子分类关联文件夹",
                    "Only subcategories can link to a folder.",
                )
                .into(),
            ));
        }
        let mut settings = Self::settings_in(&tx)?;
        match path {
            Some(path) => {
                Target::Folder { path: path.clone() }.validate()?;
                if clear_existing {
                    tx.execute(
                        "DELETE FROM entries WHERE collection_id=?1",
                        [collection_id],
                    )?;
                }
                if let Some(existing) = settings
                    .linked_folders
                    .iter_mut()
                    .find(|link| link.collection_id == collection_id)
                {
                    existing.path = path;
                } else {
                    settings.linked_folders.push(LinkedFolder {
                        collection_id,
                        path,
                    });
                }
            }
            None => {
                if clear_existing {
                    tx.execute(
                        "DELETE FROM entries WHERE collection_id=?1",
                        [collection_id],
                    )?;
                }
                settings
                    .linked_folders
                    .retain(|link| link.collection_id != collection_id);
            }
        }
        validate_settings(&settings)?;
        tx.execute(
            "UPDATE settings SET payload=?1 WHERE id=1",
            [serde_json::to_string(&settings)?],
        )?;
        let total: Option<usize> = if clear_existing {
            Some(tx.query_row("SELECT count(*) FROM entries", [], |r| r.get(0))?)
        } else {
            None
        };
        tx.commit()?;
        if let Some(total) = total {
            self.last_entry_count = total;
        }
        Ok(settings)
    }
    /// Atomically diffs a linked category's entries against a fresh folder scan.
    /// Existing unchanged items retain their ID and cached icon BLOB; vanished items are removed
    /// without touching the user's undo slot; added items are returned for async icon backfill.
    pub fn sync_linked_folder_entries(
        &mut self,
        collection_id: i64,
        scanned: &[Entry],
    ) -> Result<FolderSyncReport> {
        let mut desired: Vec<(Entry, String)> = Vec::with_capacity(scanned.len());
        let mut seen_keys = HashSet::with_capacity(scanned.len());
        for raw in scanned {
            let mut entry = raw.clone();
            entry.collection_id = collection_id;
            entry.validate()?;
            let key = self.dup_key(&entry);
            if seen_keys.insert(key.clone()) {
                desired.push((entry, key));
            }
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let settings = Self::settings_in(&tx)?;
        if !settings.is_linked_category(collection_id) {
            return Ok(FolderSyncReport::default());
        }
        let existing: Vec<(i64, String, i64, Entry)> = {
            let mut stmt = tx.prepare(
                "SELECT id,dup_key,position,payload FROM entries WHERE collection_id=?1 ORDER BY position,id",
            )?;
            let rows = stmt.query_map([collection_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    json_from_row::<Entry>(r, 3)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut existing_by_key: HashMap<String, (i64, i64, Entry)> =
            HashMap::with_capacity(existing.len());
        let mut to_remove: Vec<i64> = Vec::new();
        for (id, key, pos, entry) in &existing {
            if !seen_keys.contains(key) || existing_by_key.contains_key(key) {
                to_remove.push(*id);
            } else {
                existing_by_key.insert(key.clone(), (*id, *pos, entry.clone()));
            }
        }
        let mut to_add_indices = Vec::new();
        for (idx, (_, key)) in desired.iter().enumerate() {
            if !existing_by_key.contains_key(key) {
                to_add_indices.push(idx);
            }
        }
        let mut name_updates: Vec<(i64, Entry)> = Vec::new();
        let mut desired_order_ids: Vec<Option<i64>> = Vec::with_capacity(desired.len());
        for (entry, key) in &desired {
            if let Some((id, _, old)) = existing_by_key.get(key) {
                if old.name != entry.name || old.target != entry.target {
                    let mut updated = old.clone();
                    updated.name.clone_from(&entry.name);
                    updated.target = entry.target.clone();
                    name_updates.push((*id, updated));
                }
                desired_order_ids.push(Some(*id));
            } else {
                desired_order_ids.push(None);
            }
        }
        let order_matches = to_remove.is_empty()
            && to_add_indices.is_empty()
            && existing.len() == desired_order_ids.len()
            && existing
                .iter()
                .zip(&desired_order_ids)
                .all(|((eid, _, _, _), want)| *want == Some(*eid));
        if to_remove.is_empty()
            && to_add_indices.is_empty()
            && name_updates.is_empty()
            && order_matches
        {
            return Ok(FolderSyncReport::default());
        }
        {
            let mut del = tx.prepare_cached("DELETE FROM entries WHERE id=?1")?;
            for id in &to_remove {
                del.execute([id])?;
            }
        }
        let new_ids = allocate_ids(&tx, "entries", to_add_indices.len())?;
        let mut new_id_iter = new_ids.into_iter();
        let mut added = Vec::with_capacity(to_add_indices.len());
        let updated = name_updates.len();
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO entries(id,collection_id,payload,position,icon,dup_key) VALUES(?1,?2,?3,?4,?5,?6)",
            )?;
            let mut update_pos = tx.prepare_cached("UPDATE entries SET position=?1 WHERE id=?2")?;
            let mut update_payload =
                tx.prepare_cached("UPDATE entries SET payload=?1,position=?2 WHERE id=?3")?;
            let updated_map: HashMap<i64, Entry> = name_updates.into_iter().collect();
            for (pos, ((entry, key), slot)) in desired.iter().zip(desired_order_ids).enumerate() {
                let pos = pos as i64;
                if let Some(existing_id) = slot {
                    if let Some(updated) = updated_map.get(&existing_id) {
                        let payload = Self::payload_of(updated)?;
                        update_payload.execute(params![payload, pos, existing_id])?;
                    } else if !order_matches {
                        update_pos.execute(params![pos, existing_id])?;
                    }
                } else {
                    let id = new_id_iter.next().unwrap();
                    let payload = Self::payload_of(entry)?;
                    insert.execute(params![
                        id,
                        collection_id,
                        payload,
                        pos,
                        entry.icon.as_slice(),
                        key
                    ])?;
                    added.push((id, entry.target.clone()));
                }
            }
        }
        let total: usize = tx.query_row("SELECT count(*) FROM entries", [], |r| r.get(0))?;
        tx.commit()?;
        self.last_entry_count = total;
        self.dirty_icons.extend(to_remove.iter().copied());
        self.dirty_icons.extend(added.iter().map(|(id, _)| *id));
        Ok(FolderSyncReport {
            added,
            removed: to_remove.len(),
            updated,
            reordered: !order_matches,
        })
    }
    pub fn save_settings(&mut self, settings: &Settings) -> Result<()> {
        validate_settings(settings)?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let collections = Self::collections_in(&tx)?;
        let subcategory_ids: HashSet<i64> = collections
            .iter()
            .filter(|c| c.parent_id.is_some())
            .map(|c| c.id)
            .collect();
        let collection_ids: HashSet<i64> = collections.iter().map(|c| c.id).collect();
        // `linked_folders` is owned by `set_linked_folder` / collection cleanup; preserve the
        // DB-authoritative links and filter against live subcategories so stale in-memory settings
        // can never write dangling IDs or hijack a reused category ID.
        let mut authoritative = Self::settings_in(&tx)?.linked_folders;
        authoritative.retain(|link| subcategory_ids.contains(&link.collection_id));
        let mut to_save = settings.clone();
        to_save.linked_folders = authoritative;
        to_save
            .collection_views
            .retain(|id, _| collection_ids.contains(id));
        to_save
            .collection_icons
            .retain(|id, _| collection_ids.contains(id));
        to_save.edge_hide = to_save.effective_edge_hide();
        to_save.legacy_corner_enabled = false;
        validate_settings(&to_save)?;
        tx.execute(
            "UPDATE settings SET payload=?1 WHERE id=1",
            [serde_json::to_string(&to_save)?],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn update_targets_checked(&mut self, updates: &[Entry], originals: &[Entry]) -> Result<()> {
        self.rewrite_targets_checked(updates, originals, false)
    }
    pub fn relocate_entry_checked(&mut self, updated: &Entry, original: &Entry) -> Result<()> {
        if updated.id != original.id {
            return Err(Self::stale_preview());
        }
        self.rewrite_targets_checked(
            std::slice::from_ref(updated),
            std::slice::from_ref(original),
            true,
        )
    }
    fn stale_preview() -> Error {
        Error::Invalid(
            crate::i18n::t(
                "项目已变化，请重新预览",
                "Items changed; please preview again.",
            )
            .into(),
        )
    }
    fn rewrite_targets_checked(
        &mut self,
        updates: &[Entry],
        originals: &[Entry],
        clear_icon: bool,
    ) -> Result<()> {
        // Resolved before the transaction because it needs `&self`, which the write borrow denies.
        let keys: Vec<String> = updates.iter().map(|e| self.dup_key(e)).collect();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let linked = Self::linked_set_in(&tx)?;
        if updates.iter().any(|e| linked.contains(&e.collection_id))
            || originals.iter().any(|e| linked.contains(&e.collection_id))
        {
            return Err(Self::linked_readonly_error());
        }
        let rewritten: Vec<i64> = updates.iter().map(|e| e.id).collect();
        let mut taken = Self::slots_of(&tx, &rewritten)?;
        if let Some(name) = Self::first_clash(
            &mut taken,
            updates
                .iter()
                .zip(&keys)
                .map(|(e, key)| (e.collection_id, e, key.as_str())),
        ) {
            return Err(Error::Invalid(match crate::i18n::locale() {
                crate::i18n::Locale::ZhCn => {
                    format!("目标分类已有重复项目：{name}；未修改任何项目")
                }
                crate::i18n::Locale::EnUs => {
                    format!("Destination category already has target: {name}; nothing changed.")
                }
            }));
        }
        for old in originals {
            let (collection_id, entry, position): (i64, Entry, i64) = tx
                .prepare_cached("SELECT collection_id,payload,position FROM entries WHERE id=?1")?
                .query_row([old.id], |r| {
                    Ok((r.get(0)?, json_from_row(r, 1)?, r.get(2)?))
                })
                .optional()?
                .ok_or_else(Self::stale_preview)?;
            if collection_id != old.collection_id
                || position != old.position
                || entry.name != old.name
                || entry.aliases != old.aliases
                || entry.notes != old.notes
                || entry.target != old.target
                || (!clear_icon
                    && !old.icon.is_empty()
                    && Self::read_icon(&tx, old.id)? != old.icon)
            {
                return Err(Self::stale_preview());
            }
        }
        let originals_by_id: HashMap<_, _> = originals.iter().map(|old| (old.id, old)).collect();
        let mut dirty = Vec::new();
        for (e, dup_key) in updates.iter().zip(keys) {
            e.validate()?;
            let original = originals_by_id.get(&e.id);
            let collection_id = match original {
                Some(old) => old.collection_id,
                None => tx.query_row(
                    "SELECT collection_id FROM entries WHERE id=?1",
                    [e.id],
                    |r| r.get(0),
                )?,
            };
            if e.collection_id != collection_id {
                return Err(Self::stale_preview());
            }
            let payload = Self::payload_of(e)?;
            let old_icon = original.map(|old| old.icon.as_slice());
            if !clear_icon && old_icon == Some(&[]) && e.icon.is_empty() {
                tx.prepare_cached("UPDATE entries SET payload=?1,dup_key=?2 WHERE id=?3")?
                    .execute(params![payload, dup_key, e.id])?;
            } else {
                let icon = if clear_icon {
                    &[][..]
                } else {
                    e.icon.as_slice()
                };
                tx.prepare_cached("UPDATE entries SET payload=?1,icon=?2,dup_key=?3 WHERE id=?4")?
                    .execute(params![payload, icon, dup_key, e.id])?;
                if clear_icon || old_icon != Some(icon) {
                    dirty.push(e.id);
                }
            }
        }
        tx.commit()?;
        self.dirty_icons.extend(dirty);
        Ok(())
    }
    pub fn save_collection(
        &mut self,
        id: Option<i64>,
        parent_id: Option<i64>,
        name: &str,
    ) -> Result<i64> {
        validate_name(name)?;
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let all = Self::collections_in(&tx)?;
        if let Some(parent) = parent_id {
            if !all.iter().any(|c| c.id == parent && c.parent_id.is_none()) || id == Some(parent) {
                return Err(Error::Invalid(
                    crate::i18n::t(
                        "分类只能放在一级分组下",
                        "Categories must belong to a top-level group.",
                    )
                    .into(),
                ));
            }
            if id.is_some_and(|id| all.iter().any(|c| c.parent_id == Some(id))) {
                return Err(Error::Invalid(
                    crate::i18n::t(
                        "请先移动该分组下的分类",
                        "Move child categories out of this group first.",
                    )
                    .into(),
                ));
            }
        }
        if all.iter().any(|c| {
            Some(c.id) != id
                && c.parent_id == parent_id
                && c.name.trim().to_lowercase() == name.trim().to_lowercase()
        }) {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "同一位置已有同名分组或分类",
                    "A group or category with the same name already exists here.",
                )
                .into(),
            ));
        }
        if let Some(id) = id {
            if tx.execute(
                "UPDATE collections SET parent_id=?1,name=?2 WHERE id=?3",
                params![parent_id, name.trim(), id],
            )? == 0
            {
                return Err(Error::Invalid(
                    crate::i18n::t("分组已不存在", "Group no longer exists.").into(),
                ));
            }
            if parent_id.is_none() {
                Self::prune_linked_folders_in(&tx, &[id])?;
            }
            normalize_categories(&tx)?;
            tx.commit()?;
            Ok(id)
        } else {
            let ids = allocate_ids(&tx, "collections", if parent_id.is_none() { 2 } else { 1 })?;
            let id = ids[0];
            tx.execute("INSERT INTO collections(id,parent_id,name,position) VALUES(?3,?1,?2,(SELECT coalesce(max(position),-1)+1 FROM collections))", params![parent_id, name.trim(), id])?;
            if parent_id.is_none() {
                tx.execute(
                    "INSERT INTO collections(id,parent_id,name,position) VALUES(?3,?1,?2,0)",
                    params![id, crate::i18n::default_category_name(), ids[1]],
                )?;
            }
            tx.commit()?;
            Ok(id)
        }
    }
    pub fn delete_collection(&mut self, id: i64) -> Result<()> {
        let groups = self.collections()?;
        let has_entries: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM entries WHERE collection_id=?1)",
            [id],
            |r| r.get(0),
        )?;
        if groups.iter().any(|c| c.parent_id == Some(id)) || has_entries {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "请先移走项目和子分类，再删除空分组",
                    "Move items and subcategories out before deleting.",
                )
                .into(),
            ));
        }
        if groups.iter().filter(|c| c.parent_id.is_none()).count() == 1
            && groups.iter().any(|c| c.id == id && c.parent_id.is_none())
        {
            return Err(Error::Invalid(
                crate::i18n::t("至少保留一个分组", "At least one group must remain.").into(),
            ));
        }
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM collections WHERE id=?1", [id])?;
        Self::prune_linked_folders_in(&tx, &[id])?;
        Self::prune_collection_views_in(&tx, &[id])?;
        normalize_categories(&tx)?;
        tx.commit()?;
        Ok(())
    }
    /// Delete a collection together with what hangs off it. The tree is two levels deep, so a
    /// group's children and their entries are everything else that has to go first.
    pub fn delete_collection_with_contents(&mut self, id: i64) -> Result<()> {
        let collections = self.collections()?;
        if collections.iter().filter(|c| c.parent_id.is_none()).count() == 1
            && collections
                .iter()
                .any(|c| c.id == id && c.parent_id.is_none())
        {
            return Err(Error::Invalid(
                crate::i18n::t("至少保留一个分组", "At least one group must remain.").into(),
            ));
        }
        let ids: Vec<i64> = collections
            .iter()
            .filter(|c| c.id == id || c.parent_id == Some(id))
            .map(|c| c.id)
            .collect();
        let tx = self.conn.transaction()?;
        for child in &ids {
            tx.execute("DELETE FROM entries WHERE collection_id=?1", [child])?;
        }
        tx.execute("DELETE FROM collections WHERE parent_id=?1", [id])?;
        tx.execute("DELETE FROM collections WHERE id=?1", [id])?;
        Self::prune_linked_folders_in(&tx, &ids)?;
        Self::prune_collection_views_in(&tx, &ids)?;
        normalize_categories(&tx)?;
        tx.commit()?;
        Ok(())
    }
    pub fn save_entry(&mut self, entry: &Entry) -> Result<i64> {
        entry.validate()?;
        let payload = Self::payload_of(entry)?;
        let dup_key = self.dup_key(entry);
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let linked = Self::linked_set_in(&tx)?;
        if linked.contains(&entry.collection_id) {
            return Err(Self::linked_readonly_error());
        }
        if entry.id != 0 {
            let existing_collection: Option<i64> = tx
                .query_row(
                    "SELECT collection_id FROM entries WHERE id=?1",
                    [entry.id],
                    |r| r.get(0),
                )
                .optional()?;
            if existing_collection.is_some_and(|cid| linked.contains(&cid)) {
                return Err(Self::linked_readonly_error());
            }
        }
        if Self::slot_taken(&tx, entry.collection_id, &dup_key, entry.id)? {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "当前分类已收录同一目标",
                    "This category already contains the same target.",
                )
                .into(),
            ));
        }
        let id = if entry.id == 0 {
            let new_id = allocate_ids(&tx, "entries", 1)?[0];
            tx.execute("INSERT INTO entries(id,collection_id,payload,position,icon,dup_key) VALUES(?5,?1,?2,(SELECT coalesce(max(position),-1)+1 FROM entries),?3,?4)", params![entry.collection_id, payload, entry.icon.as_slice(), dup_key, new_id])?;
            new_id
        } else if tx.execute(
            "UPDATE entries SET collection_id=?1,payload=?2,icon=?3,dup_key=?4 WHERE id=?5",
            params![
                entry.collection_id,
                payload,
                entry.icon.as_slice(),
                dup_key,
                entry.id
            ],
        )? == 0
        {
            return Err(Error::Invalid(
                crate::i18n::t("项目已不存在", "Item no longer exists.").into(),
            ));
        } else {
            entry.id
        };
        tx.commit()?;
        if entry.id != 0 {
            self.dirty_icons.insert(id);
        }
        Ok(id)
    }
    /// Only the icon column. The backfill used to go through `save_entry`, which rewrote the
    /// payload and re-ran the whole duplicate check for a change that touches neither.
    pub fn save_icon(&mut self, id: i64, icon: &[u8]) -> Result<()> {
        if icon.len() > 256 * 1024 {
            return Err(Error::Invalid(
                crate::i18n::t("图标数据过大", "Icon data is too large.").into(),
            ));
        }
        if self
            .conn
            .execute("UPDATE entries SET icon=?2 WHERE id=?1", params![id, icon])?
            == 0
        {
            return Err(Error::Invalid(
                crate::i18n::t("项目已不存在", "Item no longer exists.").into(),
            ));
        }
        self.dirty_icons.insert(id);
        Ok(())
    }
    pub fn clear_dirty_icon(&mut self, id: i64) {
        self.dirty_icons.remove(&id);
    }

    /// Writes a batch of extracted icons in one `IMMEDIATE` transaction, updating only rows
    /// whose `(id, dup_key)` still matches (computed via `Store::storage_key` so relative paths
    /// match SQLite's canonical key) and whose icon slot is still empty so a stale worker can
    /// never overwrite a restored or replaced entry. Returns the IDs actually updated.
    pub fn save_icons_batch_checked(
        &mut self,
        icons: &[(i64, Target, Vec<u8>)],
    ) -> Result<Vec<i64>> {
        if icons.is_empty() {
            return Ok(Vec::new());
        }
        for (_, _, icon) in icons {
            if icon.len() > 256 * 1024 {
                return Err(Error::Invalid(
                    crate::i18n::t("图标数据过大", "Icon data is too large.").into(),
                ));
            }
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let mut updated = Vec::new();
        {
            let mut statement = tx.prepare_cached(
                "UPDATE entries SET icon=?2 WHERE id=?1 AND dup_key=?3 AND coalesce(length(icon),0)=0",
            )?;
            for (id, target, icon) in icons {
                let dup_key = Self::storage_key(&self.base, target);
                if statement.execute(params![id, icon.as_slice(), dup_key])? > 0 {
                    updated.push(*id);
                }
            }
        }
        tx.commit()?;
        for &id in &updated {
            self.dirty_icons.insert(id);
        }
        Ok(updated)
    }
    pub fn delete_entry(&mut self, id: i64) -> Result<()> {
        let linked = Self::linked_set_in(&self.conn)?;
        let existing: Option<i64> = self
            .conn
            .query_row("SELECT collection_id FROM entries WHERE id=?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        if existing.is_some_and(|cid| linked.contains(&cid)) {
            return Err(Self::linked_readonly_error());
        }
        self.conn.execute("DELETE FROM entries WHERE id=?1", [id])?;
        Ok(())
    }
    pub fn drop_clashes(&self, id: i64, category: i64, copy: bool) -> Result<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM entries source JOIN entries dest ON dest.collection_id=?2 AND dest.dup_key=source.dup_key WHERE source.id=?1 AND (?3 OR source.collection_id<>?2))", params![id,category,copy], |row| row.get(0))?)
    }
    /// Returns `true` if moving/copying `ids` into `category` would clash with an existing
    /// item in `category` or duplicate another item within the same incoming batch.
    pub fn batch_drop_clashes(&self, ids: &[i64], category: i64, copy: bool) -> Result<bool> {
        if ids.is_empty() {
            return Ok(false);
        }
        let mut incoming = Vec::with_capacity(ids.len());
        let mut stmt = self
            .conn
            .prepare("SELECT collection_id, dup_key FROM entries WHERE id=?1")?;
        for &id in ids {
            if let Some((col_id, dup_key)) = stmt
                .query_row([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .optional()?
            {
                if !copy && col_id == category {
                    continue;
                }
                incoming.push(dup_key);
            }
        }
        drop(stmt);
        if incoming.is_empty() {
            return Ok(false);
        }
        let mut dest_keys: HashSet<String> = HashSet::new();
        let mut dstmt = self
            .conn
            .prepare("SELECT dup_key FROM entries WHERE collection_id=?1")?;
        let rows = dstmt.query_map([category], |r| r.get::<_, String>(0))?;
        for row in rows {
            dest_keys.insert(row?);
        }
        drop(dstmt);
        for key in incoming {
            if !dest_keys.insert(key) {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub fn remove_with_undo(&mut self, ids: &[i64]) -> Result<()> {
        if ids.is_empty() {
            return Err(Error::Invalid(
                crate::i18n::t("请先选择项目", "Select an item first.").into(),
            ));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let linked = Self::linked_set_in(&tx)?;
        if !linked.is_empty() {
            let mut check = tx.prepare("SELECT collection_id FROM entries WHERE id=?1")?;
            for id in ids {
                if check
                    .query_row([id], |r| r.get::<_, i64>(0))
                    .optional()?
                    .is_some_and(|cid| linked.contains(&cid))
                {
                    return Err(Self::linked_readonly_error());
                }
            }
        }
        tx.execute_batch("DROP TABLE IF EXISTS temp.removed_entries;
            CREATE TEMP TABLE removed_entries(id INTEGER PRIMARY KEY,collection_id INTEGER,payload TEXT,position INTEGER,icon BLOB);")?;
        {
            let mut save = tx.prepare("INSERT INTO temp.removed_entries SELECT id,collection_id,payload,position,icon FROM entries WHERE id=?1")?;
            let mut delete = tx.prepare("DELETE FROM entries WHERE id=?1")?;
            for id in ids {
                if save.execute([id])? != 1 || delete.execute([id])? != 1 {
                    return Err(Error::Invalid(
                        crate::i18n::t("项目已变化，请重新选择", "Items changed. Select again.")
                            .into(),
                    ));
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn discard_undo(&self) -> Result<()> {
        self.conn
            .execute_batch("DROP TABLE IF EXISTS temp.removed_entries")?;
        Ok(())
    }
    pub fn undo_removal(&mut self) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let linked = Self::linked_set_in(&tx)?;
        let mut taken = Self::slots_of(&tx, &[])?;
        let mut rows = Vec::new();
        {
            let mut statement = tx.prepare("SELECT r.id,r.collection_id,r.payload,c.parent_id FROM temp.removed_entries r LEFT JOIN collections c ON c.id=r.collection_id ORDER BY r.position,r.id")?;
            let mut results = statement.query([])?;
            while let Some(row) = results.next()? {
                if row.get::<_, Option<i64>>(3)?.is_none() {
                    return Err(Error::Invalid(
                        crate::i18n::t(
                            "原分类已不存在，无法撤销",
                            "Original category no longer exists.",
                        )
                        .into(),
                    ));
                }
                let mut entry: Entry = json_from_row(row, 2)?;
                entry.id = row.get(0)?;
                entry.collection_id = row.get(1)?;
                if linked.contains(&entry.collection_id) {
                    return Err(Self::linked_readonly_error());
                }
                let key = self.dup_key(&entry);
                rows.push((entry, key));
            }
        }
        if let Some(name) = Self::first_clash(
            &mut taken,
            rows.iter()
                .map(|(entry, key)| (entry.collection_id, entry, key.as_str())),
        ) {
            return Err(Error::Invalid(format!(
                "{} {name}",
                crate::i18n::t(
                    "存在重复目标，无法撤销",
                    "Cannot undo due to a duplicate target"
                )
            )));
        }
        let allocated = allocate_ids(&tx, "entries", rows.len())?;
        let reused: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM temp.removed_entries JOIN entries USING(id))",
            [],
            |row| row.get(0),
        )?;
        let mut restored = Vec::with_capacity(rows.len());
        {
            let mut insert = tx.prepare("INSERT INTO entries(id,collection_id,payload,position,icon,dup_key) SELECT ?1,collection_id,payload,position,icon,?2 FROM temp.removed_entries WHERE id=?3")?;
            for ((entry, key), next) in rows.iter().zip(allocated) {
                let id = if reused { next } else { entry.id };
                insert.execute(params![id, key, entry.id])?;
                restored.push(id);
            }
        }
        tx.execute_batch("DROP TABLE temp.removed_entries")?;
        tx.commit()?;
        self.dirty_icons.extend(restored);
        Ok(())
    }
    pub fn copy_to_collection(&mut self, id: i64, destination: i64) -> Result<i64> {
        if !self
            .collections()?
            .iter()
            .any(|c| c.id == destination && c.parent_id.is_some())
        {
            return Err(Error::Invalid(
                crate::i18n::t("目标分类已不存在", "Destination category no longer exists.").into(),
            ));
        }
        let row = self
            .conn
            .query_row("SELECT payload,icon FROM entries WHERE id=?1", [id], |r| {
                Ok((
                    json_from_row::<Entry>(r, 0)?,
                    r.get::<_, Option<Vec<u8>>>(1)?,
                ))
            })
            .optional()?;
        let Some((mut entry, icon)) = row else {
            return Err(Error::Invalid(
                crate::i18n::t("项目已不存在", "Item no longer exists.").into(),
            ));
        };
        entry.icon = icon.unwrap_or_default();
        entry.id = 0;
        entry.collection_id = destination;
        self.save_entry(&entry)
    }
    /// One drop/picker operation commits atomically; repeated targets are skipped.
    pub fn add_entries(&mut self, entries: &[Entry]) -> Result<(usize, usize)> {
        self.add_entries_with_ids(entries)
            .map(|(ids, skipped)| (ids.len(), skipped))
    }
    pub fn add_entries_with_ids(&mut self, entries: &[Entry]) -> Result<(Vec<i64>, usize)> {
        self.in_import_transaction(|tx| tx.add_entries_with_ids(entries))
    }
    pub fn move_at(&mut self, id: i64, before: i64, after: bool) -> Result<()> {
        let linked = Self::linked_set_in(&self.conn)?;
        let all = self.entry_positions()?;
        let &(_, source_collection) = all.iter().find(|(eid, _)| *eid == id).ok_or_else(|| {
            Error::Invalid(crate::i18n::t("项目已不存在", "Item no longer exists.").into())
        })?;
        if linked.contains(&source_collection) {
            return Err(Self::linked_readonly_error());
        }
        if !all
            .iter()
            .any(|(eid, cid)| *eid == before && *cid == source_collection)
        {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "只能在当前分类内排序",
                    "Items can only be reordered within the same category.",
                )
                .into(),
            ));
        }
        if id == before {
            return Ok(());
        }
        let mut order: Vec<_> = all
            .into_iter()
            .filter(|(eid, cid)| *cid == source_collection && *eid != id)
            .map(|(eid, _)| eid)
            .collect();
        let index = order.iter().position(|e| *e == before).unwrap();
        order.insert(index + usize::from(after), id);
        let tx = self.conn.transaction()?;
        {
            let mut update = tx.prepare_cached("UPDATE entries SET position=?1 WHERE id=?2")?;
            for (position, id) in order.iter().enumerate() {
                update.execute(params![position as i64, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    /// Reorders within the same category, or atomically moves `id` into `before`'s category
    /// (checking duplicate targets first) and places it before/after `before`.
    pub fn move_at_or_across(&mut self, id: i64, before: i64, after: bool) -> Result<()> {
        self.place_entry(id, before, after, false).map(|_| ())
    }
    pub fn place_entry(&mut self, id: i64, before: i64, after: bool, copy: bool) -> Result<i64> {
        if id == before && !copy {
            return Ok(id);
        }
        let all = self.entry_positions()?;
        let Some(&(_, source_collection)) = all.iter().find(|(eid, _)| *eid == id) else {
            return Err(Error::Invalid(
                crate::i18n::t("项目已不存在", "Item no longer exists.").into(),
            ));
        };
        let Some(&(_, dest_collection)) = all.iter().find(|(eid, _)| *eid == before) else {
            return Err(Error::Invalid(
                crate::i18n::t("目标位置已不存在", "Destination item no longer exists.").into(),
            ));
        };
        let linked = Self::linked_set_in(&self.conn)?;
        if linked.contains(&dest_collection) || (!copy && linked.contains(&source_collection)) {
            return Err(Self::linked_readonly_error());
        }
        if source_collection == dest_collection && !copy {
            return self.move_at(id, before, after).map(|_| id);
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let Some(mut entry) = tx
            .query_row("SELECT payload FROM entries WHERE id=?1", [id], |row| {
                json_from_row::<Entry>(row, 0)
            })
            .optional()?
        else {
            return Err(Error::Invalid(
                crate::i18n::t("项目已不存在", "Item no longer exists.").into(),
            ));
        };
        let dup_key = self.dup_key(&entry);
        let mut slots = Self::slots_of(&tx, &[])?;
        if Self::first_clash(
            &mut slots,
            std::iter::once((dest_collection, &entry, dup_key.as_str())),
        )
        .is_some()
        {
            return Err(Error::Invalid(match crate::i18n::locale() {
                crate::i18n::Locale::ZhCn => format!("目标分类已有重复项目：{}", entry.name),
                crate::i18n::Locale::EnUs => {
                    format!("Duplicate target in destination category: {}", entry.name)
                }
            }));
        }
        let source = id;
        let id = if copy {
            allocate_ids(&tx, "entries", 1)?[0]
        } else {
            source
        };
        let mut order: Vec<i64> = all
            .into_iter()
            .filter(|(eid, cid)| *cid == dest_collection && *eid != id)
            .map(|(eid, _)| eid)
            .collect();
        let index = order
            .iter()
            .position(|e| *e == before)
            .unwrap_or(order.len());
        order.insert((index + usize::from(after)).min(order.len()), id);
        let new_pos = order.iter().position(|&eid| eid == id).unwrap_or(0) as i64;
        entry.id = id;
        entry.collection_id = dest_collection;
        entry.position = new_pos;
        let next_payload = Self::payload_of(&entry)?;
        if copy {
            tx.execute("INSERT INTO entries(id,collection_id,payload,position,icon,dup_key) SELECT ?1,?2,?3,?4,icon,?5 FROM entries WHERE id=?6", params![id,dest_collection,next_payload,new_pos,dup_key,source])?;
        } else {
            tx.execute(
                "UPDATE entries SET collection_id=?1,payload=?2,position=?3,dup_key=?4 WHERE id=?5",
                params![dest_collection, next_payload, new_pos, dup_key, id],
            )?;
        }
        {
            let mut update = tx.prepare_cached("UPDATE entries SET position=?1 WHERE id=?2")?;
            for (position, eid) in order.iter().enumerate() {
                update.execute(params![position as i64, eid])?;
            }
        }
        tx.commit()?;
        Ok(id)
    }
    /// Appends `id` to the end of `destination`, reordering within the same category or moving
    /// across categories atomically after duplicate validation.
    pub fn move_to_category_end(&mut self, id: i64, destination: i64) -> Result<()> {
        let linked = Self::linked_set_in(&self.conn)?;
        let all = self.entry_positions()?;
        let Some(&(_, source_collection)) = all.iter().find(|(eid, _)| *eid == id) else {
            return Err(Error::Invalid(
                crate::i18n::t("项目已不存在", "Item no longer exists.").into(),
            ));
        };
        if linked.contains(&source_collection) || linked.contains(&destination) {
            return Err(Self::linked_readonly_error());
        }
        if source_collection != destination {
            return self.move_to_collection(id, destination);
        }
        let mut order: Vec<i64> = all
            .into_iter()
            .filter(|(eid, cid)| *cid == destination && *eid != id)
            .map(|(eid, _)| eid)
            .collect();
        order.push(id);
        let tx = self.conn.transaction()?;
        {
            let mut update = tx.prepare_cached("UPDATE entries SET position=?1 WHERE id=?2")?;
            for (position, eid) in order.iter().enumerate() {
                update.execute(params![position as i64, eid])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn move_entry(&mut self, id: i64, direction: i32) -> Result<()> {
        let linked = Self::linked_set_in(&self.conn)?;
        let all = self.entry_positions()?;
        let Some(&(_, collection_id)) = all.iter().find(|(eid, _)| *eid == id) else {
            return Err(Error::Invalid(
                crate::i18n::t("项目已不存在", "Item no longer exists.").into(),
            ));
        };
        if linked.contains(&collection_id) {
            return Err(Self::linked_readonly_error());
        }
        let mut siblings: Vec<_> = all
            .into_iter()
            .filter(|(_, cid)| *cid == collection_id)
            .map(|(eid, _)| eid)
            .collect();
        let index = siblings.iter().position(|eid| *eid == id).unwrap();
        let next = index as i64 + i64::from(direction.signum());
        if next < 0 || next as usize >= siblings.len() {
            return Ok(());
        }
        siblings.swap(index, next as usize);
        let tx = self.conn.transaction()?;
        {
            let mut update = tx.prepare_cached("UPDATE entries SET position=?1 WHERE id=?2")?;
            for (position, eid) in siblings.iter().enumerate() {
                update.execute(params![position as i64, eid])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn export(&self) -> Result<Export> {
        let tx = self.conn.unchecked_transaction()?;
        let data = Export {
            format_version: SCHEMA_VERSION,
            collections: Self::collections_in(&tx)?,
            entries: Self::collect_entries(&tx)?,
            settings: Self::settings_in(&tx)?,
        };
        tx.commit()?;
        Ok(data)
    }
    /// Resolve relative targets against the destination, including when the snapshot lives elsewhere.
    fn restore_keys(base: &Path, data: &Export) -> Result<Vec<String>> {
        if data.format_version != SCHEMA_VERSION {
            return Err(Error::Invalid(match crate::i18n::locale() {
                crate::i18n::Locale::ZhCn => format!(
                    "此导出文件为版本 {}，Raptim 只能恢复版本 {SCHEMA_VERSION} 的导出",
                    data.format_version
                ),
                crate::i18n::Locale::EnUs => format!(
                    "Export format version is {}; Raptim only supports version {SCHEMA_VERSION}.",
                    data.format_version
                ),
            }));
        }
        validate_library(&data.collections, &data.entries, &data.settings)?;
        let keys: Vec<_> = data
            .entries
            .iter()
            .map(|e| Self::storage_key(base, &e.target))
            .collect();
        if let Some(name) = Self::first_clash(
            &mut HashSet::with_capacity(keys.len()),
            data.entries
                .iter()
                .zip(&keys)
                .map(|(entry, key)| (entry.collection_id, entry, key.as_str())),
        ) {
            return Err(Error::Invalid(format!(
                "{}: {name}",
                crate::i18n::t("分类内有重复目标", "Duplicate target in category")
            )));
        }
        Ok(keys)
    }
    pub fn restore(&mut self, data: &Export) -> Result<()> {
        let keys = Self::restore_keys(&self.base, data)?;
        self.replace_library_with_keys(data, &keys, None)
    }
    fn replace_library(&mut self, data: &Export, icon_source: Option<&Connection>) -> Result<()> {
        let keys = Self::restore_keys(&self.base, data)?;
        self.replace_library_with_keys(data, &keys, icon_source)
    }
    fn replace_library_with_keys(
        &mut self,
        data: &Export,
        keys: &[String],
        icon_source: Option<&Connection>,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM entries", [])?;
        tx.execute("DELETE FROM collections WHERE parent_id IS NOT NULL", [])?;
        tx.execute("DELETE FROM collections", [])?;
        {
            let mut insert_col =
                tx.prepare_cached("INSERT INTO collections VALUES(?1,?2,?3,?4)")?;
            for collection in data
                .collections
                .iter()
                .filter(|c| c.parent_id.is_none())
                .chain(data.collections.iter().filter(|c| c.parent_id.is_some()))
            {
                insert_col.execute(params![
                    collection.id,
                    collection.parent_id,
                    collection.name.trim(),
                    collection.position
                ])?;
            }
        }
        let mut insert = tx.prepare_cached("INSERT INTO entries(id,collection_id,payload,position,icon,dup_key) VALUES(?1,?2,?3,?4,?5,?6)")?;
        for (entry, dup_key) in data.entries.iter().zip(keys) {
            let from_database;
            let icon = if let Some(source) = icon_source {
                from_database = Self::read_icon(source, entry.id)?;
                &from_database
            } else {
                &entry.icon
            };
            insert.execute(params![
                entry.id,
                entry.collection_id,
                Self::payload_of(entry)?,
                entry.position,
                icon.as_slice(),
                dup_key.as_str()
            ])?;
        }
        drop(insert);
        let mut normalized_settings = data.settings.clone();
        let imported_ids: HashSet<i64> = data.collections.iter().map(|c| c.id).collect();
        normalized_settings
            .collection_views
            .retain(|id, _| imported_ids.contains(id));
        normalized_settings
            .collection_icons
            .retain(|id, _| imported_ids.contains(id));
        normalized_settings.edge_hide = normalized_settings.effective_edge_hide();
        normalized_settings.legacy_corner_enabled = false;
        tx.execute(
            "UPDATE settings SET payload=?1 WHERE id=1",
            [serde_json::to_string(&normalized_settings)?],
        )?;
        normalize_categories(&tx)?;
        tx.commit()?;
        self.all_icons_dirty = true;
        self.dirty_icons.clear();
        self.initial_state = None;
        self.last_entry_count = data.entries.len();
        Ok(())
    }
    pub fn reorder_collection_at(&mut self, id: i64, before: i64, after: bool) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let collections = self.collections()?;
        let source = collections.iter().find(|c| c.id == id).ok_or_else(|| {
            Error::Invalid(crate::i18n::t("分组不存在", "Group does not exist.").into())
        })?;
        let parent = source.parent_id;
        if !collections
            .iter()
            .any(|c| c.id == before && c.parent_id == parent)
        {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "只能在同一级排序",
                    "Can only reorder items at the same level.",
                )
                .into(),
            ));
        }
        if id == before {
            return Ok(());
        }
        let mut ids: Vec<_> = collections
            .iter()
            .filter(|c| c.parent_id == parent && c.id != id)
            .map(|c| c.id)
            .collect();
        let at = ids.iter().position(|c| *c == before).unwrap();
        ids.insert(at + usize::from(after), id);
        {
            let mut update = tx.prepare_cached("UPDATE collections SET position=?1 WHERE id=?2")?;
            for (position, cid) in ids.iter().enumerate() {
                update.execute(params![position as i64, cid])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn move_to_collection(&mut self, id: i64, destination: i64) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let Some((current_collection, mut entry, dup_key)) = tx
            .query_row(
                "SELECT collection_id,payload,dup_key FROM entries WHERE id=?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        json_from_row::<Entry>(r, 1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?
        else {
            return Err(Error::Invalid(
                crate::i18n::t("项目不存在", "Item does not exist.").into(),
            ));
        };
        if current_collection == destination {
            return Ok(());
        }
        let linked = Self::linked_set_in(&tx)?;
        if linked.contains(&current_collection) || linked.contains(&destination) {
            return Err(Self::linked_readonly_error());
        }
        if !self
            .collections()?
            .iter()
            .any(|c| c.id == destination && c.parent_id.is_some())
        {
            return Err(Error::Invalid(
                crate::i18n::t("目标分类已不存在", "Destination category no longer exists.").into(),
            ));
        }
        if Self::slot_taken(&tx, destination, &dup_key, id)? {
            return Err(Error::Invalid(match crate::i18n::locale() {
                crate::i18n::Locale::ZhCn => format!("目标分类已有重复项目：{}", entry.name),
                crate::i18n::Locale::EnUs => {
                    format!("Duplicate target in destination category: {}", entry.name)
                }
            }));
        }
        let end: i64 = tx.query_row(
            "SELECT coalesce(max(position),-1)+1 FROM entries WHERE collection_id=?1",
            [destination],
            |r| r.get(0),
        )?;
        entry.id = id;
        entry.collection_id = destination;
        entry.position = end;
        let next_payload = Self::payload_of(&entry)?;
        tx.execute(
            "UPDATE entries SET collection_id=?1,payload=?2,position=?3 WHERE id=?4",
            params![destination, next_payload, end, id],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn migrate_delete(&mut self, id: i64, destination: i64) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let collections = self.collections()?;
        let source = collections.iter().find(|c| c.id == id).ok_or_else(|| {
            Error::Invalid(crate::i18n::t("分组不存在", "Group does not exist.").into())
        })?;
        let dest = collections
            .iter()
            .find(|c| c.id == destination)
            .ok_or_else(|| {
                Error::Invalid(
                    crate::i18n::t("请选择迁移目标", "Select a migration target.").into(),
                )
            })?;
        if id == destination
            || dest.parent_id == Some(id)
            || source.parent_id.is_some() != dest.parent_id.is_some()
        {
            return Err(Error::Invalid(
                crate::i18n::t("迁移目标无效", "Invalid migration target.").into(),
            ));
        }
        let linked = Self::linked_set_in(&tx)?;
        if linked.contains(&destination) {
            return Err(Self::linked_readonly_error());
        }
        let mut stmt = tx.prepare(
            "SELECT id,payload,dup_key FROM entries WHERE collection_id=?1 ORDER BY position,id",
        )?;
        let moving_entries: Vec<(Entry, String)> = stmt
            .query_map([id], |r| {
                let mut entry: Entry = json_from_row(r, 1)?;
                entry.id = r.get(0)?;
                Ok((entry, r.get(2)?))
            })?
            .collect::<std::result::Result<_, _>>()?;
        drop(stmt);

        if !moving_entries.is_empty() {
            let mut stmt = tx.prepare("SELECT dup_key FROM entries WHERE collection_id=?1")?;
            let mut taken: HashSet<String> = stmt
                .query_map([destination], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?;
            drop(stmt);
            let end: i64 = tx.query_row(
                "SELECT coalesce(max(position),-1)+1 FROM entries WHERE collection_id=?1",
                [destination],
                |r| r.get(0),
            )?;
            let mut update = tx.prepare_cached(
                "UPDATE entries SET collection_id=?1,payload=?2,position=?3 WHERE id=?4",
            )?;
            for (offset, (entry, dup_key)) in moving_entries.iter().enumerate() {
                if !taken.insert(dup_key.clone()) {
                    return Err(Error::Invalid(match crate::i18n::locale() {
                        crate::i18n::Locale::ZhCn => {
                            format!("目标分类已有重复项目：{}", entry.name)
                        }
                        crate::i18n::Locale::EnUs => {
                            format!("Duplicate target in destination category: {}", entry.name)
                        }
                    }));
                }
                let position = end + offset as i64;
                let mut entry = entry.clone();
                entry.collection_id = destination;
                entry.position = position;
                update.execute(params![
                    destination,
                    Self::payload_of(&entry)?,
                    position,
                    entry.id
                ])?;
            }
        }

        let next = collections
            .iter()
            .filter(|c| c.parent_id == Some(destination))
            .map(|c| c.position)
            .max()
            .unwrap_or(-1)
            + 1;
        // Track names claimed under `destination` in memory so sibling renames within this same
        // migration avoid colliding with one another before the transaction commits.
        let mut taken: HashSet<String> = collections
            .iter()
            .filter(|c| c.parent_id == Some(destination))
            .map(|c| c.name.trim().to_lowercase())
            .collect();
        let mut dropped = Vec::new();
        let mut moved: i64 = 0;
        for c in collections.iter().filter(|c| c.parent_id == Some(id)) {
            let has_entries: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM entries WHERE collection_id=?1)",
                [c.id],
                |r| r.get(0),
            )?;
            // Default category is a placeholder this app creates by itself, so an empty one is not
            // something to relocate and keep: renaming it would strand a `Default 2` row that
            // normalize_categories never reuses.
            if crate::i18n::is_default_category_name(&c.name)
                && taken.contains(&c.name.trim().to_lowercase())
                && !has_entries
                && !linked.contains(&c.id)
            {
                dropped.push(c.id);
                continue;
            }
            let stem = c.name.trim();
            let mut name = stem.to_string();
            let mut suffix = 2usize;
            while taken.contains(&name.trim().to_lowercase()) {
                let tail = format!(" {suffix}");
                let max_stem = 200usize.saturating_sub(tail.chars().count());
                let prefix: String = stem.chars().take(max_stem).collect();
                name = format!("{}{tail}", prefix.trim_end());
                suffix += 1;
            }
            taken.insert(name.trim().to_lowercase());
            tx.execute(
                "UPDATE collections SET name=?1,parent_id=?2,position=?3 WHERE id=?4",
                params![name, destination, next + moved, c.id],
            )?;
            moved += 1;
        }
        let mut removed_ids = Vec::with_capacity(dropped.len() + 1);
        for dropped_id in dropped {
            tx.execute("DELETE FROM collections WHERE id=?1", [dropped_id])?;
            removed_ids.push(dropped_id);
        }
        tx.execute("DELETE FROM collections WHERE id=?1", [id])?;
        removed_ids.push(id);
        Self::prune_linked_folders_in(&tx, &removed_ids)?;
        Self::prune_collection_views_in(&tx, &removed_ids)?;
        normalize_categories(&tx)?;
        tx.commit()?;
        Ok(())
    }
    pub fn sort_names(&mut self, selected: &HashSet<i64>) -> Result<()> {
        if selected.is_empty() {
            return Ok(());
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let linked = Self::linked_set_in(&tx)?;
        let target_ids: Vec<i64> = selected
            .iter()
            .copied()
            .filter(|id| !linked.contains(id))
            .collect();
        if target_ids.is_empty() {
            return Ok(());
        }
        let mut entries: Vec<(i64, String)> = if target_ids.len() == 1 {
            let mut stmt = tx.prepare_cached(
                "SELECT id,payload FROM entries WHERE collection_id=?1 ORDER BY position,id",
            )?;
            let mut rows = stmt.query([target_ids[0]])?;
            let mut list = Vec::new();
            while let Some(r) = rows.next()? {
                let id: i64 = r.get(0)?;
                let entry: Entry = json_from_row(r, 1)?;
                list.push((id, entry.name.to_lowercase()));
            }
            list
        } else {
            let mut stmt = tx.prepare_cached(
                "SELECT id,collection_id,payload FROM entries ORDER BY position,id",
            )?;
            let mut rows = stmt.query([])?;
            let mut list = Vec::new();
            while let Some(r) = rows.next()? {
                let collection_id: i64 = r.get(1)?;
                if !selected.contains(&collection_id) || linked.contains(&collection_id) {
                    continue;
                }
                let id: i64 = r.get(0)?;
                let entry: Entry = json_from_row(r, 2)?;
                list.push((id, entry.name.to_lowercase()));
            }
            list
        };
        entries.sort_unstable_by(|(aid, aname), (bid, bname)| {
            aname.cmp(bname).then_with(|| aid.cmp(bid))
        });
        {
            let mut update = tx.prepare_cached("UPDATE entries SET position=?1 WHERE id=?2")?;
            for (position, (id, _)) in entries.into_iter().enumerate() {
                update.execute(params![position as i64, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
/// Reserve representable IDs under the caller's write transaction. Imported libraries may
/// already use i32::MAX, in which case deleted or never-used lower IDs are available.
fn allocate_ids(conn: &Connection, table: &str, count: usize) -> Result<Vec<i64>> {
    if count == 0 {
        return Ok(Vec::new());
    }
    let limit = match table {
        "entries" => MAX_ENTRIES,
        "collections" => MAX_COLLECTIONS,
        _ => unreachable!(),
    };
    let size: usize = conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?;
    if size.saturating_add(count) > limit {
        return Err(Error::Invalid(
            crate::i18n::t(
                "数据量超出当前版本限制",
                "Data exceeds current version limits.",
            )
            .into(),
        ));
    }
    let last: i64 = conn.query_row(
        &format!("SELECT coalesce(max(id),0) FROM {table}"),
        [],
        |r| r.get(0),
    )?;
    if last <= i64::from(i32::MAX) - count as i64 {
        return Ok((last + 1..=last + count as i64).collect());
    }
    let mut stmt = conn.prepare(&format!("SELECT id FROM {table}"))?;
    let used = stmt
        .query_map([], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    Ok((1..=i64::from(i32::MAX))
        .filter(|id| !used.contains(id))
        .take(count)
        .collect())
}
fn normalize_categories(conn: &Connection) -> Result<()> {
    let groups: Vec<i64> = conn
        .prepare("SELECT id FROM collections WHERE parent_id IS NULL")?
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    for group in groups {
        let children: i64 = conn.query_row(
            "SELECT count(*) FROM collections WHERE parent_id=?1",
            [group],
            |r| r.get(0),
        )?;
        let direct: i64 = conn.query_row(
            "SELECT count(*) FROM entries WHERE collection_id=?1",
            [group],
            |r| r.get(0),
        )?;
        if children > 0 && direct == 0 {
            continue;
        }
        let empty_default: Option<i64> = conn.query_row(
            "SELECT id FROM collections c WHERE parent_id=?1 AND trim(name) IN ('默认分类','Default') COLLATE NOCASE AND NOT EXISTS(SELECT 1 FROM entries e WHERE e.collection_id=c.id)",
            [group], |r| r.get(0),
        ).optional()?;
        if let Some(category) = empty_default {
            conn.execute(
                "UPDATE entries SET collection_id=?1 WHERE collection_id=?2",
                params![category, group],
            )?;
            continue;
        }
        let mut stmt = conn.prepare("SELECT name FROM collections WHERE parent_id=?1")?;
        let taken: HashSet<String> = stmt
            .query_map([group], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?
            .into_iter()
            .map(|n| n.trim().to_lowercase())
            .collect();
        drop(stmt);
        let base_name = crate::i18n::default_category_name();
        let mut name = base_name.to_string();
        let mut suffix = 2;
        while taken.contains(&name.trim().to_lowercase()) {
            name = format!("{base_name} {suffix}");
            suffix += 1;
        }
        let category = allocate_ids(conn, "collections", 1)?[0];
        conn.execute("INSERT INTO collections(id,parent_id,name,position) VALUES(?3,?1,?2,(SELECT coalesce(max(position),-1)+1 FROM collections))", params![group,name,category])?;
        conn.execute(
            "UPDATE entries SET collection_id=?1 WHERE collection_id=?2",
            params![category, group],
        )?;
    }
    Ok(())
}
pub fn validate_settings(settings: &Settings) -> Result<()> {
    if settings.theme_mode > 2 {
        return Err(Error::Invalid(
            crate::i18n::t(
                "外观主题必须为跟随系统、浅色或深色",
                "Theme must be Follow system, Light, or Dark.",
            )
            .into(),
        ));
    }
    if settings.language > 2 {
        return Err(Error::Invalid(
            crate::i18n::t(
                "界面语言必须为跟随系统、简体中文或 English",
                "Language must be Follow system, Simplified Chinese, or English.",
            )
            .into(),
        ));
    }
    if !(UI_SCALE_MIN_PERCENT..=UI_SCALE_MAX_PERCENT).contains(&settings.ui_scale_percent) {
        return Err(Error::Invalid(
            crate::i18n::t(
                "界面大小应在 80%–175% 之间",
                "UI size must be between 80% and 175%.",
            )
            .into(),
        ));
    }
    if !(UI_SCALE_UI_MIN_PERCENT..=UI_SCALE_UI_MAX_PERCENT).contains(&settings.text_scale_percent) {
        return Err(Error::Invalid(
            crate::i18n::t(
                "文字大小应在 80%–150% 之间",
                "Text size must be between 80% and 150%.",
            )
            .into(),
        ));
    }
    let family = &settings.font_family;
    if family.len() > 256 || family.trim() != family || family.chars().any(char::is_control) {
        return Err(Error::Invalid(
            crate::i18n::t("字体名称无效", "Invalid font family name.").into(),
        ));
    }
    if settings.icon_size > 2 {
        return Err(Error::Invalid(
            crate::i18n::t(
                "图标大小必须为小、中或大",
                "Icon size must be Small, Medium, or Large.",
            )
            .into(),
        ));
    }
    crate::hotkey::parse(&settings.hotkey).map_err(Error::Invalid)?;
    crate::hotkey::parse_pin_shortcut(&settings.pin_shortcut).map_err(Error::Invalid)?;
    if settings
        .summon_position
        .is_some_and(|v| v > Settings::SUMMON_POSITION_AT_CURSOR)
    {
        return Err(Error::Invalid(
            crate::i18n::t("呼出位置选项无效", "Invalid summon position option.").into(),
        ));
    }
    if settings.middle_click_scope > Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR {
        return Err(Error::Invalid(
            crate::i18n::t("中键生效范围选项无效", "Invalid middle-click scope option.").into(),
        ));
    }
    if !(1..=12).contains(&settings.edge_strip_width_px) {
        return Err(Error::Invalid(
            crate::i18n::t(
                "露边宽度应为 1–12 个物理像素",
                "Edge strip width must be 1–12 physical pixels.",
            )
            .into(),
        ));
    }
    if settings.edge_reveal_delay_ms > Settings::EDGE_REVEAL_DELAY_MAX_MS {
        return Err(Error::Invalid(
            crate::i18n::t(
                "贴边呼出延迟应在 0–1000 ms 之间",
                "Edge reveal delay must be between 0 and 1000 ms.",
            )
            .into(),
        ));
    }
    if settings.legacy_corner_mask > 0x0f {
        return Err(Error::Invalid(
            crate::i18n::t("热角配置无效", "Invalid hot corner mask.").into(),
        ));
    }
    if settings.legacy_corner_delay_ms > 1000 {
        return Err(Error::Invalid(
            crate::i18n::t(
                "热角呼出延迟应在 0–1000 ms 之间",
                "Hot corner delay must be between 0 and 1000 ms.",
            )
            .into(),
        ));
    }
    if !(Settings::EDGE_COLLAPSE_DELAY_MIN_MS..=Settings::EDGE_COLLAPSE_DELAY_MAX_MS)
        .contains(&settings.edge_collapse_delay_ms)
    {
        return Err(Error::Invalid(
            crate::i18n::t(
                "贴边收起延迟应在 100–2000 ms 之间",
                "Edge collapse delay must be between 100 and 2000 ms.",
            )
            .into(),
        ));
    }
    if !(Settings::HOVER_DELAY_MIN_MS..=Settings::HOVER_DELAY_MAX_MS)
        .contains(&settings.hover_delay_ms)
    {
        return Err(Error::Invalid(
            crate::i18n::t(
                "悬停延迟应在 100–2000 ms 之间",
                "Hover switch delay must be between 100 and 2000 ms.",
            )
            .into(),
        ));
    }
    if settings.protected_apps.len() > 100 {
        return Err(Error::Invalid(
            crate::i18n::t(
                "应用规则最多 100 项",
                "At most 100 protected apps are allowed.",
            )
            .into(),
        ));
    }
    for path in &settings.protected_apps {
        Target::File { path: path.clone() }.validate()?;
    }
    if settings.linked_folders.len() > MAX_COLLECTIONS {
        return Err(Error::Invalid(
            crate::i18n::t("关联文件夹数量超出限制", "Too many linked folders.").into(),
        ));
    }
    let mut linked_ids = HashSet::with_capacity(settings.linked_folders.len());
    for link in &settings.linked_folders {
        if link.collection_id <= 0
            || link.collection_id > i32::MAX as i64
            || !linked_ids.insert(link.collection_id)
        {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "关联文件夹配置包含重复或无效的分类编号",
                    "Linked folder configuration has duplicate or invalid category IDs.",
                )
                .into(),
            ));
        }
        Target::Folder {
            path: link.path.clone(),
        }
        .validate()?;
    }
    for view in settings.collection_views.values() {
        if view.icon_size.is_some_and(|size| size > 2) {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "分组视图的图标大小必须为小、中或大",
                    "Collection view icon size must be Small, Medium, or Large.",
                )
                .into(),
            ));
        }
    }
    if settings.collection_icons.len() > MAX_COLLECTION_ICONS {
        return Err(Error::Invalid(
            crate::i18n::t("分组图标数量超出限制", "Too many collection icons.").into(),
        ));
    }
    for icon in settings.collection_icons.values() {
        match icon {
            CollectionIcon::Preset { id } => {
                if collection_icon_preset(id).is_none() {
                    return Err(Error::Invalid(
                        crate::i18n::t("分组图标预设无效", "Invalid collection icon preset.")
                            .into(),
                    ));
                }
            }
            CollectionIcon::CustomPng { png_base64 } => {
                let _ = decode_collection_icon_png(png_base64)?;
            }
        }
    }
    Ok(())
}
pub fn validate_export(data: &Export) -> Result<()> {
    if data.format_version != SCHEMA_VERSION {
        return Err(Error::Invalid(match crate::i18n::locale() {
            crate::i18n::Locale::ZhCn => format!(
                "此导出文件为版本 {}，Raptim 只能恢复版本 {SCHEMA_VERSION} 的导出",
                data.format_version
            ),
            crate::i18n::Locale::EnUs => format!(
                "Export format version is {}; Raptim only supports version {SCHEMA_VERSION}.",
                data.format_version
            ),
        }));
    }
    validate_library(&data.collections, &data.entries, &data.settings)?;
    let mut targets = HashSet::with_capacity(data.entries.len());
    for e in &data.entries {
        if !targets.insert((e.collection_id, e.target.duplicate_key())) {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "同一分类存在重复目标",
                    "Duplicate target within the same category.",
                )
                .into(),
            ));
        }
    }
    Ok(())
}

fn validate_library(
    collections: &[Collection],
    items: &[Entry],
    settings: &Settings,
) -> Result<()> {
    validate_library_inner(collections, items, settings, true)
}

fn validate_library_inner(
    collections: &[Collection],
    items: &[Entry],
    settings: &Settings,
    check_entry_id_uniqueness: bool,
) -> Result<()> {
    if collections.len() > MAX_COLLECTIONS || items.len() > MAX_ENTRIES {
        return Err(Error::Invalid(
            crate::i18n::t(
                "数据量超出当前版本限制",
                "Data exceeds current version limits.",
            )
            .into(),
        ));
    }
    if !collections.iter().any(|c| c.parent_id.is_none()) {
        return Err(Error::Invalid(
            crate::i18n::t(
                "至少需要一个一级分组",
                "At least one top-level group is required.",
            )
            .into(),
        ));
    }
    let mut ids = HashSet::with_capacity(collections.len());
    let mut names = HashSet::with_capacity(collections.len());
    let top_level_ids: HashSet<i64> = collections
        .iter()
        .filter(|collection| collection.parent_id.is_none())
        .map(|collection| collection.id)
        .collect();
    for c in collections {
        validate_name(&c.name)?;
        if c.id <= 0
            || c.id > i32::MAX as i64
            || !ids.insert(c.id)
            || !names.insert((c.parent_id, c.name.trim().to_lowercase()))
        {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "分组编号或名称重复/无效",
                    "Duplicate or invalid group/category ID or name.",
                )
                .into(),
            ));
        }
        if let Some(parent) = c.parent_id
            && (parent == c.id || !top_level_ids.contains(&parent))
        {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "分组关系无效或超过两级",
                    "Invalid group hierarchy or exceeds two levels.",
                )
                .into(),
            ));
        }
    }
    if check_entry_id_uniqueness {
        let mut entries = HashSet::with_capacity(items.len());
        for e in items {
            e.validate()?;
            if e.id <= 0
                || e.id > i32::MAX as i64
                || !entries.insert(e.id)
                || !ids.contains(&e.collection_id)
            {
                return Err(Error::Invalid(
                    crate::i18n::t(
                        "项目编号重复或分类不存在",
                        "Duplicate item ID or missing category.",
                    )
                    .into(),
                ));
            }
        }
    } else {
        for e in items {
            e.validate()?;
            if e.id <= 0 || e.id > i32::MAX as i64 || !ids.contains(&e.collection_id) {
                return Err(Error::Invalid(
                    crate::i18n::t(
                        "项目编号重复或分类不存在",
                        "Duplicate item ID or missing category.",
                    )
                    .into(),
                ));
            }
        }
    }
    let subcategory_ids: HashSet<i64> = collections
        .iter()
        .filter(|collection| collection.parent_id.is_some())
        .map(|collection| collection.id)
        .collect();
    for link in &settings.linked_folders {
        if !subcategory_ids.contains(&link.collection_id) {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "关联文件夹引用了不存在的子分类",
                    "Linked folder references a missing subcategory.",
                )
                .into(),
            ));
        }
    }
    validate_settings(settings)
}

/// Scoped single-transaction helper used by `data_import::apply_import` so groups, categories,
/// and entries commit or roll back atomically.
pub(crate) struct ImportTx<'a> {
    tx: rusqlite::Transaction<'a>,
    base: std::path::PathBuf,
    added_entries: usize,
}

impl ImportTx<'_> {
    pub(crate) fn collections(&self) -> Result<Vec<Collection>> {
        Store::collections_in(&self.tx)
    }

    pub(crate) fn linked_set(&self) -> Result<HashSet<i64>> {
        Store::linked_set_in(&self.tx)
    }

    pub(crate) fn create_group(&mut self, name: &str) -> Result<(i64, i64)> {
        validate_name(name)?;
        let trimmed = name.trim();
        let all = self.collections()?;
        if all.iter().any(|c| {
            c.parent_id.is_none() && c.name.trim().to_lowercase() == trimmed.to_lowercase()
        }) {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "同一位置已有同名分组或分类",
                    "A group or category with the same name already exists here.",
                )
                .into(),
            ));
        }
        let ids = allocate_ids(&self.tx, "collections", 2)?;
        let (group_id, default_cat_id) = (ids[0], ids[1]);
        self.tx.execute(
            "INSERT INTO collections(id,parent_id,name,position) VALUES(?3,NULL,?1,(SELECT coalesce(max(position),-1)+1 FROM collections))",
            params![trimmed, group_id, group_id],
        )?;
        self.tx.execute(
            "INSERT INTO collections(id,parent_id,name,position) VALUES(?3,?1,?2,0)",
            params![
                group_id,
                crate::i18n::default_category_name(),
                default_cat_id
            ],
        )?;
        Ok((group_id, default_cat_id))
    }

    pub(crate) fn create_category(&mut self, parent_id: i64, name: &str) -> Result<i64> {
        validate_name(name)?;
        let trimmed = name.trim();
        let all = self.collections()?;
        if !all
            .iter()
            .any(|c| c.id == parent_id && c.parent_id.is_none())
        {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "分类只能放在一级分组下",
                    "Categories must belong to a top-level group.",
                )
                .into(),
            ));
        }
        if all.iter().any(|c| {
            c.parent_id == Some(parent_id) && c.name.trim().to_lowercase() == trimmed.to_lowercase()
        }) {
            return Err(Error::Invalid(
                crate::i18n::t(
                    "同一位置已有同名分组或分类",
                    "A group or category with the same name already exists here.",
                )
                .into(),
            ));
        }
        let id = allocate_ids(&self.tx, "collections", 1)?[0];
        self.tx.execute(
            "INSERT INTO collections(id,parent_id,name,position) VALUES(?3,?1,?2,(SELECT coalesce(max(position),-1)+1 FROM collections))",
            params![parent_id, trimmed, id],
        )?;
        Ok(id)
    }

    pub(crate) fn delete_empty_category(&mut self, id: i64) -> Result<()> {
        let linked = self.linked_set()?;
        if linked.contains(&id) {
            return Ok(());
        }
        let count: i64 = self.tx.query_row(
            "SELECT count(*) FROM entries WHERE collection_id=?1",
            [id],
            |row| row.get(0),
        )?;
        if count == 0 {
            self.tx.execute(
                "DELETE FROM collections WHERE id=?1 AND parent_id IS NOT NULL",
                [id],
            )?;
        }
        Ok(())
    }

    pub(crate) fn add_entries_with_ids(&mut self, entries: &[Entry]) -> Result<(Vec<i64>, usize)> {
        if entries.is_empty() {
            return Ok((Vec::new(), 0));
        }
        let linked = self.linked_set()?;
        if entries.iter().any(|e| linked.contains(&e.collection_id)) {
            return Err(Store::linked_readonly_error());
        }
        // A single drop needs one covering-index probe. A category import only
        // needs that category's slots, including earlier inserts in this transaction.
        let category = entries[0].collection_id;
        let mut keys = if entries.len() == 1 {
            None
        } else if entries.iter().all(|e| e.collection_id == category) {
            Some(Store::indexed_slots(&self.tx, Some(category))?)
        } else {
            Some(Store::slots_of(&self.tx, &[])?)
        };
        if let Some(keys) = &mut keys {
            keys.reserve(entries.len());
        }
        let mut rows = Vec::with_capacity(entries.len());
        for entry in entries {
            entry.validate()?;
            let dup_key = Store::storage_key(&self.base, &entry.target);
            let vacant = match &mut keys {
                Some(keys) => keys.insert((entry.collection_id, dup_key.clone())),
                None => !Store::slot_taken(&self.tx, entry.collection_id, &dup_key, 0)?,
            };
            if vacant {
                rows.push((entry, Store::payload_of(entry)?, dup_key));
            }
        }
        if rows.is_empty() {
            return Ok((Vec::new(), entries.len()));
        }
        let ids = allocate_ids(&self.tx, "entries", rows.len())?;
        let mut next_position: i64 = self.tx.query_row(
            "SELECT coalesce(max(position),-1)+1 FROM entries",
            [],
            |row| row.get(0),
        )?;
        {
            let mut statement = self.tx.prepare_cached(
                "INSERT INTO entries(id,collection_id,payload,position,icon,dup_key) VALUES(?6,?1,?2,?3,?4,?5)",
            )?;
            for ((entry, payload, dup_key), id) in rows.iter().zip(&ids) {
                statement.execute(params![
                    entry.collection_id,
                    payload,
                    next_position,
                    entry.icon.as_slice(),
                    dup_key,
                    id
                ])?;
                next_position += 1;
            }
        }
        let accepted = rows.len();
        self.added_entries += accepted;
        Ok((ids, entries.len() - accepted))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod collection_icon_tests {
    use super::*;

    fn valid_png_icon() -> CollectionIcon {
        CollectionIcon::CustomPng {
            png_base64: encode_collection_icon_png(b"\x89PNG\r\n\x1a\nvalid"),
        }
    }

    #[test]
    fn validate_settings_checks_collection_icons() {
        let mut s = Settings::default();
        s.collection_icons.insert(
            1,
            CollectionIcon::Preset {
                id: "terminal".into(),
            },
        );
        s.collection_icons.insert(2, valid_png_icon());
        assert!(validate_settings(&s).is_ok());

        // Unknown preset rejected.
        let mut bad_preset = Settings::default();
        bad_preset.collection_icons.insert(
            1,
            CollectionIcon::Preset {
                id: "no_such_preset".into(),
            },
        );
        assert!(validate_settings(&bad_preset).is_err());

        // Oversized custom PNG rejected.
        let mut oversized = Settings::default();
        let big = vec![0u8; MAX_COLLECTION_ICON_PNG_BYTES + 1];
        oversized.collection_icons.insert(
            1,
            CollectionIcon::CustomPng {
                png_base64: encode_collection_icon_png(&big),
            },
        );
        assert!(validate_settings(&oversized).is_err());

        // Non-PNG bytes rejected.
        let mut bad_sig = Settings::default();
        bad_sig.collection_icons.insert(
            1,
            CollectionIcon::CustomPng {
                png_base64: encode_collection_icon_png(b"GIF89a"),
            },
        );
        assert!(validate_settings(&bad_sig).is_err());

        // Exceeding MAX_COLLECTION_ICONS rejected.
        let mut too_many = Settings::default();
        for id in 1..=(MAX_COLLECTION_ICONS as i64 + 1) {
            too_many.collection_icons.insert(
                id,
                CollectionIcon::Preset {
                    id: "folder".into(),
                },
            );
        }
        assert!(validate_settings(&too_many).is_err());
    }

    #[test]
    fn collection_icons_are_pruned_across_delete_migrate_save_and_restore() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();

        let g2 = store.save_collection(None, None, "G2").unwrap();
        let g2_default = store
            .collections()
            .unwrap()
            .into_iter()
            .find(|c| c.parent_id == Some(g2))
            .unwrap()
            .id;
        let c_empty = store.save_collection(None, Some(1), "Empty").unwrap();
        let g3 = store.save_collection(None, None, "G3").unwrap();
        let g3_child = store.save_collection(None, Some(g3), "Child").unwrap();

        let mut settings = store.settings().unwrap();
        let preset = |id: &str| CollectionIcon::Preset { id: id.into() };
        settings.collection_icons.insert(1, preset("apps"));
        settings.collection_icons.insert(g2, preset("terminal"));
        settings
            .collection_icons
            .insert(g2_default, valid_png_icon());
        settings.collection_icons.insert(c_empty, preset("notes"));
        settings.collection_icons.insert(g3, preset("media"));
        settings.collection_icons.insert(g3_child, preset("audio"));
        settings.collection_icons.insert(99999, preset("folder"));
        store.save_settings(&settings).unwrap();

        // save_settings prunes dangling ID 99999.
        let saved = store.settings().unwrap();
        assert!(!saved.collection_icons.contains_key(&99999));
        assert!(saved.collection_icons.contains_key(&c_empty));

        // delete_collection prunes c_empty.
        store.delete_collection(c_empty).unwrap();
        assert!(
            !store
                .settings()
                .unwrap()
                .collection_icons
                .contains_key(&c_empty)
        );

        // delete_collection_with_contents prunes g3 and g3_child.
        store.delete_collection_with_contents(g3).unwrap();
        let after_del = store.settings().unwrap();
        assert!(!after_del.collection_icons.contains_key(&g3));
        assert!(!after_del.collection_icons.contains_key(&g3_child));

        // migrate_delete prunes g2 and its auto-dropped empty default category.
        store.migrate_delete(g2, 1).unwrap();
        let after_mig = store.settings().unwrap();
        assert!(!after_mig.collection_icons.contains_key(&g2));
        assert!(!after_mig.collection_icons.contains_key(&g2_default));
        assert!(after_mig.collection_icons.contains_key(&1));

        // replace_library_with_keys prunes dangling IDs in imported settings.
        let mut export = store.export().unwrap();
        export
            .settings
            .collection_icons
            .insert(88888, preset("calc"));
        store.restore(&export).unwrap();
        let restored = store.settings().unwrap();
        assert!(restored.collection_icons.contains_key(&1));
        assert!(!restored.collection_icons.contains_key(&88888));
    }
}

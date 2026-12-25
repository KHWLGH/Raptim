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
                [serde_json::to_string(&Settings::default())?],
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
        validate_library(
            &validated.collections,
            &validated.entries,
            &validated.settings,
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
        for entry in selected {
            if let Some(dest) = destination {
                let entry_id = entry.id;
                let mut updated = entry;
                updated.collection_id = dest;
                updated.position = position;
                if copy {
                    updated.id = 0;
                }
                let payload = Self::payload_of(&updated)?;
                let dup_key = self.dup_key(&updated);
                if copy {
                    tx.execute(
                        "INSERT INTO entries(id,collection_id,payload,position,icon,dup_key) SELECT ?6,?1,?2,?3,icon,?4 FROM entries WHERE id=?5",
                        params![dest, payload, position, dup_key, entry_id, copy_ids.next().unwrap()],
                    )?;
                } else {
                    tx.execute(
                        "UPDATE entries SET collection_id=?1,payload=?2,position=?3,dup_key=?4 WHERE id=?5",
                        params![dest, payload, position, dup_key, entry_id],
                    )?;
                }
                position += 1;
            } else {
                tx.execute("DELETE FROM entries WHERE id=?1", [entry.id])?;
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
            | Target::Keystroke { .. } => out.push_str(&target.duplicate_key()),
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
    /// The slots the committed table already holds, as `(collection_id, dup_key)`, minus the rows in
    /// `except`: a rewrite must not be refused by the slot it is itself vacating. Only the dedup
    /// columns are read — a batch check must not re-parse every payload.
    fn slots_of(conn: &Connection, except: &[i64]) -> Result<HashSet<(i64, String)>> {
        let mut out = HashSet::new();
        if except.is_empty() {
            let mut statement = conn.prepare_cached(
                "SELECT collection_id,dup_key FROM entries INDEXED BY entries_collection",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                out.insert(row?);
            }
            return Ok(out);
        }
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
            .prepare("SELECT id,collection_id FROM entries ORDER BY position,id")?;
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
        let before = settings.collection_views.len();
        for id in removed_ids {
            settings.collection_views.remove(id);
        }
        if settings.collection_views.len() != before {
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
        let clash: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM entries WHERE collection_id=?1 AND dup_key=?2 AND id<>?3)",
            params![entry.collection_id, dup_key, entry.id],
            |r| r.get(0),
        )?;
        if clash {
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
        // Only the dedup columns are read. The previous shape re-parsed every payload, icon bytes
        // included, to answer "is this target already here".
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let linked = Self::linked_set_in(&tx)?;
        if entries.iter().any(|e| linked.contains(&e.collection_id)) {
            return Err(Self::linked_readonly_error());
        }
        let mut keys = Self::slots_of(&tx, &[])?;
        keys.reserve(entries.len());
        let mut rows = Vec::with_capacity(entries.len());
        for entry in entries {
            entry.validate()?;
            let dup_key = self.dup_key(entry);
            if keys.insert((entry.collection_id, dup_key.clone())) {
                rows.push((entry, Self::payload_of(entry)?, dup_key));
            }
        }
        let ids = allocate_ids(&tx, "entries", rows.len())?;
        let mut next_position: i64 = tx.query_row(
            "SELECT coalesce(max(position),-1)+1 FROM entries",
            [],
            |row| row.get(0),
        )?;
        {
            let mut statement = tx.prepare_cached(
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
        tx.commit()?;
        let accepted = rows.len();
        self.last_entry_count += accepted;
        Ok((ids, entries.len() - accepted))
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
        for (position, id) in order.iter().enumerate() {
            tx.execute(
                "UPDATE entries SET position=?1 WHERE id=?2",
                params![position as i64, id],
            )?;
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
        for (position, eid) in order.iter().enumerate() {
            tx.execute(
                "UPDATE entries SET position=?1 WHERE id=?2",
                params![position as i64, eid],
            )?;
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
        for (position, eid) in order.iter().enumerate() {
            tx.execute(
                "UPDATE entries SET position=?1 WHERE id=?2",
                params![position as i64, eid],
            )?;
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
        for (position, eid) in siblings.iter().enumerate() {
            tx.execute(
                "UPDATE entries SET position=?1 WHERE id=?2",
                params![position as i64, eid],
            )?;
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
        validate_export(data)?;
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
        self.replace_library(data, None)
    }
    fn replace_library(&mut self, data: &Export, icon_source: Option<&Connection>) -> Result<()> {
        let keys = Self::restore_keys(&self.base, data)?;
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM entries", [])?;
        tx.execute("DELETE FROM collections WHERE parent_id IS NOT NULL", [])?;
        tx.execute("DELETE FROM collections", [])?;
        for collection in data
            .collections
            .iter()
            .filter(|c| c.parent_id.is_none())
            .chain(data.collections.iter().filter(|c| c.parent_id.is_some()))
        {
            tx.execute(
                "INSERT INTO collections VALUES(?1,?2,?3,?4)",
                params![
                    collection.id,
                    collection.parent_id,
                    collection.name.trim(),
                    collection.position
                ],
            )?;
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
                dup_key
            ])?;
        }
        drop(insert);
        let mut normalized_settings = data.settings.clone();
        let imported_ids: HashSet<i64> = data.collections.iter().map(|c| c.id).collect();
        normalized_settings
            .collection_views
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
        for (position, cid) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE collections SET position=?1 WHERE id=?2",
                params![position as i64, cid],
            )?;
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
        let clash: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM entries WHERE collection_id=?1 AND dup_key=?2 AND id<>?3)",
            params![destination, dup_key, id],
            |r| r.get(0),
        )?;
        if clash {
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
                tx.execute(
                    "UPDATE entries SET collection_id=?1,payload=?2,position=?3 WHERE id=?4",
                    params![destination, Self::payload_of(&entry)?, position, entry.id],
                )?;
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
        let mut stmt =
            tx.prepare("SELECT id,collection_id,payload FROM entries ORDER BY position,id")?;
        let mut entries: Vec<(i64, String)> = stmt
            .query_map([], |r| {
                let entry: Entry = json_from_row(r, 2)?;
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, entry))
            })?
            .filter_map(|row| match row {
                Ok((id, collection_id, entry))
                    if selected.contains(&collection_id) && !linked.contains(&collection_id) =>
                {
                    Some(Ok((id, entry.name.to_lowercase())))
                }
                Ok(_) => None,
                Err(e) => Some(Err(e.into())),
            })
            .collect::<std::result::Result<Vec<_>, crate::model::Error>>()?;
        drop(stmt);
        entries.sort_by(|(aid, aname), (bid, bname)| (aname, *aid).cmp(&(bname, *bid)));
        for (position, (id, _)) in entries.into_iter().enumerate() {
            tx.execute(
                "UPDATE entries SET position=?1 WHERE id=?2",
                params![position as i64, id],
            )?;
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
        let mut keys = Store::slots_of(&self.tx, &[])?;
        keys.reserve(entries.len());
        let mut rows = Vec::with_capacity(entries.len());
        for entry in entries {
            entry.validate()?;
            let dup_key = Store::storage_key(&self.base, &entry.target);
            if keys.insert((entry.collection_id, dup_key.clone())) {
                rows.push((entry, Store::payload_of(entry)?, dup_key));
            }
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
mod tests {
    use super::*;

    fn entry() -> Entry {
        Entry {
            icon: Vec::new(),
            id: 0,
            collection_id: 2,
            name: "示例".into(),
            aliases: "example".into(),
            notes: String::new(),
            target: Target::Url {
                url: "https://example.com".into(),
            },
            position: 0,
        }
    }

    #[test]
    fn system_action_only_persists_user_selected_icon_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut store = Store::open(&path).unwrap();
        let mut item = Entry {
            target: Target::SystemAction {
                action: SystemAction::ShowDesktop,
            },
            ..entry()
        };
        item.id = store.save_entry(&item).unwrap();
        assert!(store.icon_bytes(item.id).unwrap().is_empty());
        item.icon = crate::icons::encode(crate::icons::RgbaBuffer::new(2, 2)).unwrap();
        store.save_entry(&item).unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.icon_bytes(item.id).unwrap(), item.icon);
        item.icon.clear();
        store.save_entry(&item).unwrap();
        assert!(store.icon_bytes(item.id).unwrap().is_empty());
    }

    #[test]
    fn undo_retains_only_last_committed_removal_for_this_connection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut store = Store::open(&path).unwrap();
        let second = Entry {
            target: Target::Url {
                url: "https://other.example.com".into(),
            },
            ..entry()
        };
        let (ids, _) = store.add_entries_with_ids(&[entry(), second]).unwrap();
        store.remove_with_undo(&[ids[0]]).unwrap();
        store.remove_with_undo(&[ids[1]]).unwrap();
        assert!(store.remove_with_undo(&[ids[0]]).is_err());
        store.undo_removal().unwrap();
        let restored = store.entries().unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].id, ids[1]);
        store.remove_with_undo(&[ids[1]]).unwrap();
        drop(store);
        let mut reopened = Store::open(&path).unwrap();
        assert!(reopened.undo_removal().is_err());
        assert!(reopened.entries().unwrap().is_empty());
    }

    #[test]
    fn undo_removal_is_atomic_and_never_overwrites_reused_ids_or_targets() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
        let mut first = entry();
        first.icon = vec![3, 4];
        let second = Entry {
            target: Target::Url {
                url: "https://second.example.com".into(),
            },
            ..entry()
        };
        let (ids, _) = store
            .add_entries_with_ids(&[first.clone(), second.clone()])
            .unwrap();
        let original = store.entries().unwrap();
        assert!(store.remove_with_undo(&[ids[0], ids[0]]).is_err());
        assert_eq!(store.entries().unwrap(), original);
        store.remove_with_undo(&ids).unwrap();
        store.undo_removal().unwrap();
        assert_eq!(store.entries().unwrap(), original);
        store.remove_with_undo(&ids).unwrap();
        let replacement = store.save_entry(&second).unwrap();
        assert!(store.undo_removal().is_err());
        assert_eq!(store.entries().unwrap().len(), 1);
        store.delete_entry(replacement).unwrap();
        first.target = Target::Url {
            url: "https://other.example.com".into(),
        };
        store.save_entry(&first).unwrap();
        store.undo_removal().unwrap();
        assert_eq!(store.entries().unwrap().len(), 3);
    }
    #[test]
    fn sqlite_backup_roundtrips_large_live_wal_and_preserves_host_state() {
        use crate::platform::dialogs::write_backup_atomic;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let backup = dir.path().join("snapshot.db");
        let mut store = Store::open(&path).unwrap();
        store
            .conn
            .pragma_update(None, "wal_autocheckpoint", 0)
            .unwrap();
        write_backup_atomic(&backup, &path).unwrap();
        for i in 1..=129 {
            store
                .save_entry(&Entry {
                    icon: vec![i; 256 * 1024],
                    target: Target::Url {
                        url: format!("https://example.com/{i}"),
                    },
                    ..entry()
                })
                .unwrap();
        }
        assert!(dir.path().join("raptim.db-wal").metadata().unwrap().len() > 32 << 20);
        assert!(write_backup_atomic(&path, &path).is_err());
        write_backup_atomic(&backup, &path).unwrap();
        assert!(backup.metadata().unwrap().len() > 32 << 20);
        assert!(!dir.path().join("snapshot.db-wal").exists());
        let restore = PreparedRestore::open(&backup, dir.path()).unwrap();
        assert_eq!(restore.counts(), (2, 129));
        let mut destination = Store::open(&dir.path().join("destination.db")).unwrap();
        destination
            .save_window_state(&crate::session::WindowState {
                always_on_top: true,
                width: 500.0,
                height: 500.0,
                ..Default::default()
            })
            .unwrap();
        restore.apply(&mut destination).unwrap();
        assert!(destination.window_state().unwrap().always_on_top);
        for i in 1..=129 {
            assert_eq!(
                destination.icon_bytes(i.into()).unwrap(),
                vec![i; 256 * 1024]
            );
        }
    }

    #[test]
    fn sqlite_restore_pins_preview_and_rolls_back_failed_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.db");
        let mut writer = Store::open(&source).unwrap();
        let id = writer
            .save_entry(&Entry {
                icon: vec![1, 2],
                ..entry()
            })
            .unwrap();
        let prepared = PreparedRestore::open(&source, dir.path()).unwrap();
        writer.save_icon(id, &[3]).unwrap();
        let mut dest = Store::open(&dir.path().join("destination.db")).unwrap();
        dest.save_entry(&Entry {
            name: "Original".into(),
            ..entry()
        })
        .unwrap();
        dest.conn.execute_batch("CREATE TEMP TRIGGER stop_restore BEFORE UPDATE ON settings BEGIN SELECT RAISE(ABORT,'interrupted'); END").unwrap();
        assert!(prepared.apply(&mut dest).is_err());
        assert_eq!(dest.entries().unwrap()[0].name, "Original");
        dest.conn
            .execute_batch("DROP TRIGGER stop_restore")
            .unwrap();
        prepared.apply(&mut dest).unwrap();
        assert_eq!(dest.icon_bytes(id).unwrap(), [1, 2]);
    }

    #[test]
    fn backup_rejects_destination_path_clashes_and_preserves_existing_file_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.db");
        let backup = dir.path().join("snapshot.db");
        let mut store = Store::open(&source).unwrap();
        for path in [
            r".\app.exe".into(),
            crate::paths::normal_path(other.path())
                .join("app.exe")
                .to_string_lossy()
                .into_owned(),
        ] {
            store
                .save_entry(&Entry {
                    target: Target::File { path },
                    ..entry()
                })
                .unwrap();
        }
        crate::platform::dialogs::write_backup_atomic(&backup, &source).unwrap();
        assert!(PreparedRestore::open(&backup, other.path()).is_err());
        let original = std::fs::read(&backup).unwrap();
        store.conn.pragma_update(None, "user_version", 99).unwrap();
        assert!(crate::platform::dialogs::write_backup_atomic(&backup, &source).is_err());
        assert_eq!(std::fs::read(&backup).unwrap(), original);
        assert!(PreparedRestore::open(&source, dir.path()).is_err());
    }

    #[test]
    fn legacy_json_restore_accepts_v2_and_keeps_its_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.json");
        let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
        let id = store
            .save_entry(&Entry {
                icon: vec![7, 8],
                ..entry()
            })
            .unwrap();
        std::fs::write(&path, serde_json::to_vec(&store.export().unwrap()).unwrap()).unwrap();
        let prepared = PreparedRestore::open(&path, dir.path()).unwrap();
        store.save_icon(id, &[4]).unwrap();
        prepared.apply(&mut store).unwrap();
        assert_eq!(store.icon_bytes(id).unwrap(), [7, 8]);
        std::fs::File::create(&path)
            .unwrap()
            .set_len((32 << 20) + 1)
            .unwrap();
        assert!(PreparedRestore::open(&path, dir.path()).is_err());
    }

    #[test]
    fn legacy_duplicates_open_but_cannot_be_added_or_restored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let mut store = Store::open(&path).unwrap();
        store.save_entry(&entry()).unwrap();
        store.conn.execute_batch("INSERT INTO entries(collection_id,payload,position,icon,dup_key) SELECT collection_id,payload,position+1,icon,dup_key FROM entries").unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.take_initial_state().unwrap().entries.len(), 2);
        assert!(store.save_entry(&entry()).is_err());
        assert!(PreparedRestore::open(&path, dir.path()).is_err());
        assert!(store.restore(&store.export().unwrap()).is_err());
    }

    #[test]
    fn concurrent_adds_claim_a_target_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let mut single = Store::open(&path).unwrap();
        let mut batch = Store::open(&path).unwrap();
        let barrier = std::sync::Barrier::new(2);
        let results = std::thread::scope(|scope| {
            let one = scope.spawn(|| {
                barrier.wait();
                usize::from(single.save_entry(&entry()).is_ok())
            });
            barrier.wait();
            let (added, _) = batch.add_entries(&[entry()]).unwrap();
            one.join().unwrap() + added
        });
        assert_eq!(results, 1);
        assert_eq!(single.entries().unwrap().len(), 1);
    }

    #[test]
    fn category_repair_refreshes_first_snapshot_and_moves_direct_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let mut store = Store::open(&path).unwrap();
        store.save_entry(&entry()).unwrap();
        store
            .conn
            .execute_batch("UPDATE entries SET collection_id=1; DELETE FROM collections WHERE id=2")
            .unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        store.ensure_categories().unwrap();
        let state = store.take_initial_state().unwrap();
        assert_eq!(state.collections, store.collections().unwrap());
        assert!(
            state
                .collections
                .iter()
                .any(|c| c.id == state.entries[0].collection_id && c.parent_id == Some(1))
        );
    }

    #[test]
    fn restored_names_ids_and_resolved_targets_stay_valid() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let mut store = Store::open(&db).unwrap();
        let mut data = store.export().unwrap();
        data.collections[1].id = i32::MAX.into();
        data.collections[1].name = " Work ".into();
        let original = Entry {
            id: i32::MAX.into(),
            collection_id: i32::MAX.into(),
            target: Target::File {
                path: r".\one".into(),
            },
            ..entry()
        };
        data.entries.push(original.clone());
        store.restore(&data).unwrap();
        assert_eq!(store.take_initial_state().unwrap().entries.len(), 1);
        assert!(store.save_collection(None, Some(1), "work").is_err());
        let dest = store.save_collection(None, Some(1), "Other").unwrap();
        store
            .batch_entries(&[original.id], Some(dest), true)
            .unwrap();
        data.entries.push(Entry {
            id: 1,
            target: Target::File {
                path: dir.path().join("one").to_string_lossy().into(),
            },
            ..original
        });
        assert!(store.restore(&data).is_err());
        drop(store);
        let reopened = Store::open(&db).unwrap();
        assert_eq!(reopened.entries().unwrap().len(), 2);
        assert_eq!(reopened.collections().unwrap().len(), 3);
    }

    #[test]
    fn adding_a_group_reserves_capacity_for_its_default_category() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let mut store = Store::open(&path).unwrap();
        store.conn.execute_batch("WITH RECURSIVE n(i) AS (VALUES(3) UNION ALL SELECT i+1 FROM n WHERE i<9999) INSERT INTO collections SELECT i,1,'category-'||i,i FROM n").unwrap();
        assert!(store.save_collection(None, None, "Extra").is_err());
        store.save_collection(None, Some(1), "Last").unwrap();
        assert!(store.save_collection(None, Some(1), "Overflow").is_err());
        drop(store);
        assert_eq!(
            Store::open(&path).unwrap().collections().unwrap().len(),
            MAX_COLLECTIONS
        );
    }

    #[test]
    fn startup_metadata_loads_icons_on_demand() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut store = Store::open(&path).unwrap();
        let mut with_icon = entry();
        with_icon.icon = vec![1, 2, 3];
        let id = store.save_entry(&with_icon).unwrap();
        let mut without_icon = entry();
        without_icon.target = Target::File {
            path: r".\Document.txt".into(),
        };
        let plain_id = store.save_entry(&without_icon).unwrap();
        let settings = store.settings().unwrap();
        drop(store);

        let mut store = Store::open(&path).unwrap();
        let initial = store.take_initial_state().unwrap();
        assert_eq!(initial.collections, store.collections().unwrap());
        assert_eq!(initial.settings, settings);
        assert_eq!(initial.has_icon, HashSet::from([id]));
        assert!(initial.entries.iter().all(|entry| entry.icon.is_empty()));
        assert_eq!(store.take_initial().unwrap().entries[0].icon, [1, 2, 3]);
        assert_eq!(store.icon_bytes(id).unwrap(), [1, 2, 3]);
        assert!(store.icon_bytes(plain_id).unwrap().is_empty());
        assert!(store.icon_bytes(i64::MAX).unwrap().is_empty());

        store.save_icon(plain_id, &[4]).unwrap();
        let (entries, has_icon, dirty_icons, all_icons_dirty) = store.entries_meta().unwrap();
        assert_eq!(entries, initial.entries);
        assert_eq!(has_icon, HashSet::from([id, plain_id]));
        assert_eq!(dirty_icons, HashSet::from([plain_id]));
        assert!(!all_icons_dirty);
        assert_eq!(store.take_initial_state().unwrap().has_icon, has_icon);
        assert!(store.entries_meta().unwrap().2.is_empty());

        let export = store.export().unwrap();
        store.restore(&export).unwrap();
        assert!(store.entries_meta().unwrap().3);
        assert!(!store.entries_meta().unwrap().3);
    }

    #[test]
    fn payload_serialization_matches_an_entry_without_identity_and_icon() {
        let mut original = entry();
        original.icon = vec![1, 2, 3];
        original.id = 8;
        original.collection_id = 12;
        original.position = 4;

        let mut expected = original.clone();
        expected.icon.clear();
        expected.id = 0;
        expected.collection_id = 0;
        expected.position = 0;

        assert_eq!(
            Store::payload_of(&original).unwrap(),
            serde_json::to_string(&expected).unwrap()
        );
    }

    #[test]
    fn startup_rejects_an_oversized_icon() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut store = Store::open(&path).unwrap();
        let id = store.save_entry(&entry()).unwrap();
        store
            .conn
            .execute("UPDATE entries SET icon=zeroblob(262145) WHERE id=?1", [id])
            .unwrap();
        drop(store);

        assert!(matches!(Store::open(&path), Err(Error::Invalid(_))));
    }

    #[test]
    fn external_data_version_changes_trigger_dup_key_repair_and_icon_validation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut store = Store::open(&path).unwrap();
        let mut with_icon = entry();
        with_icon.icon = vec![1, 2, 3];
        let id = store.save_entry(&with_icon).unwrap();
        let external = Connection::open(&path).unwrap();
        let version_before_external_write = store.data_version().unwrap();

        external
            .execute("UPDATE entries SET dup_key='stale' WHERE id=?1", [id])
            .unwrap();
        assert_ne!(store.data_version().unwrap(), version_before_external_write);
        let (entries, _, _, all_icons_dirty) = store.entries_meta().unwrap();
        assert!(!entries.is_empty());
        assert!(all_icons_dirty);
        assert!(!store.entries_meta().unwrap().3);
        let repaired: String = external
            .query_row("SELECT dup_key FROM entries WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(repaired, Store::storage_key(&store.base, &with_icon.target));

        let version_before_invalid_type = store.data_version().unwrap();
        external
            .execute("UPDATE entries SET icon='invalid' WHERE id=?1", [id])
            .unwrap();
        assert_ne!(store.data_version().unwrap(), version_before_invalid_type);
        assert!(store.entries_meta().is_err());

        let version_before_oversized_icon = store.data_version().unwrap();
        external
            .execute("UPDATE entries SET icon=zeroblob(262145) WHERE id=?1", [id])
            .unwrap();
        assert_ne!(store.data_version().unwrap(), version_before_oversized_icon);
        assert!(matches!(store.entries_meta(), Err(Error::Invalid(_))));
    }

    #[test]
    fn batched_icon_lookup_preserves_ids_and_empty_values() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let mut image = entry();
        image.icon = vec![9, 8, 7];
        let image_id = store.save_entry(&image).unwrap();
        let empty_id = store
            .save_entry(&Entry {
                target: Target::File {
                    path: r"C:\other".into(),
                },
                ..entry()
            })
            .unwrap();
        assert_eq!(
            store
                .icon_bytes_batch(&[image_id, empty_id, i64::MAX])
                .unwrap(),
            vec![
                (image_id, vec![9, 8, 7]),
                (empty_id, Vec::new()),
                (i64::MAX, Vec::new())
            ]
        );
    }

    #[test]
    fn duplicate_key_validation_uses_the_covering_index() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let plan: String = store
            .conn
            .query_row(
                "EXPLAIN QUERY PLAN SELECT id,dup_key FROM entries INDEXED BY entries_collection",
                [],
                |row| row.get(3),
            )
            .unwrap();
        assert!(plan.contains("COVERING INDEX entries_collection"), "{plan}");
    }

    #[test]
    fn metadata_target_updates_preserve_icons_and_relocation_clears_them() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let mut item = entry();
        item.target = Target::File {
            path: r".\a.txt".into(),
        };
        item.icon = vec![1, 2, 3];
        let id = store.save_entry(&item).unwrap();
        let mut other = entry();
        other.target = Target::File {
            path: r".\b.txt".into(),
        };
        store.save_entry(&other).unwrap();

        let (entries, _, _, _) = store.entries_meta().unwrap();
        let original = &entries[0];
        let mut updated = original.clone();
        updated.target = crate::paths::resolve_for_shell(&original.target, &store.base);
        store
            .update_targets_checked(
                std::slice::from_ref(&updated),
                std::slice::from_ref(original),
            )
            .unwrap();
        assert_eq!(store.icon_bytes(id).unwrap(), [1, 2, 3]);
        assert!(store.entries_meta().unwrap().2.is_empty());
        assert!(store.relocate_entry_checked(&updated, original).is_err());

        let original = updated.clone();
        updated.target = other.target;
        assert!(store.relocate_entry_checked(&updated, &original).is_err());
        assert_eq!(store.icon_bytes(id).unwrap(), [1, 2, 3]);

        updated.target = Target::File {
            path: r".\c.txt".into(),
        };
        store.relocate_entry_checked(&updated, &original).unwrap();
        let (entries, has_icon, dirty_icons, _) = store.entries_meta().unwrap();
        assert_eq!(entries[0], updated);
        assert!(!has_icon.contains(&id));
        assert_eq!(dirty_icons, HashSet::from([id]));
        assert!(store.icon_bytes(id).unwrap().is_empty());
    }

    #[test]
    fn target_update_detects_changes_to_a_loaded_icon() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let mut item = entry();
        item.icon = vec![1];
        let id = store.save_entry(&item).unwrap();
        let original = store.entries().unwrap().remove(0);
        store.save_icon(id, &[2]).unwrap();
        let mut updated = original.clone();
        updated.target = Target::File {
            path: r".\a.txt".into(),
        };
        assert!(
            store
                .update_targets_checked(&[updated], &[original])
                .is_err()
        );
        assert_eq!(store.icon_bytes(id).unwrap(), [2]);
    }

    #[test]
    fn storage_keys_match_shell_resolution_for_every_target_kind() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let cases = [
            Target::Program {
                path: "./Tools/App.EXE".into(),
                arguments: "--Name Value".into(),
                working_dir: "../Data/Working".into(),
                elevated: true,
                show: ShowMode::Maximized,
            },
            Target::Program {
                path: "./Tools/App.EXE".into(),
                arguments: String::new(),
                working_dir: String::new(),
                elevated: false,
                show: ShowMode::Normal,
            },
            Target::Shortcut {
                path: "Tools/App.lnk".into(),
                show: ShowMode::Minimized,
            },
            Target::File {
                path: "../Docs/Readme.TXT".into(),
            },
            Target::Folder {
                path: "./Tools".into(),
            },
            Target::Url {
                url: "https://EXAMPLE.com/Mixed?case=Preserved".into(),
            },
            Target::App {
                aumid: "Example.Package_1.0!App".into(),
            },
        ];
        for target in cases {
            assert_eq!(
                Store::storage_key(&store.base, &target),
                crate::paths::resolve_for_shell(&target, &store.base).duplicate_key(),
                "{target:?}"
            );
        }
    }

    #[test]
    fn entries_crud_dedup_and_ordering() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let first = store.save_entry(&entry()).unwrap();
        assert!(store.save_entry(&entry()).is_err());

        let mut second = entry();
        second.name = "Alpha".into();
        second.icon = vec![9u8; 32];
        second.target = Target::Url {
            url: "https://alpha.example.com".into(),
        };
        let second_id = store.save_entry(&second).unwrap();

        assert!(store.save_icon(first, &vec![0u8; 256 * 1024 + 1]).is_err());
        store.save_icon(first, &[7u8; 64]).unwrap();
        store.move_at(second_id, first, false).unwrap();
        let (mut entries, rehashed) = store.entries_reusing_icons(&mut []).unwrap();
        assert_eq!(rehashed.len(), 2);
        assert_eq!(
            entries.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![second_id, first]
        );
        assert_eq!(
            entries.iter().find(|e| e.id == first).unwrap().icon,
            vec![7u8; 64]
        );

        // Reordering does not dirty any icon, so incremental refresh reuses in-memory bytes.
        store.move_entry(second_id, 1).unwrap();
        let (mut entries_after_move, rehashed_after_move) =
            store.entries_reusing_icons(&mut entries).unwrap();
        assert!(rehashed_after_move.is_empty());
        assert_eq!(
            entries_after_move.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![first, second_id]
        );

        let other = store.save_collection(None, Some(1), "另一分类").unwrap();
        let copied = store.copy_to_collection(first, other).unwrap();
        assert_ne!(copied, first);
        store
            .batch_entries(&[second_id], Some(other), false)
            .unwrap();
        let (after_batch, rehashed_batch) = store
            .entries_reusing_icons(&mut entries_after_move)
            .unwrap();
        assert_eq!(rehashed_batch, HashSet::from([copied]));
        assert_eq!(
            after_batch.iter().find(|e| e.id == second_id).unwrap().icon,
            vec![9u8; 32]
        );
        store.delete_entry(first).unwrap();
        assert_eq!(store.entries().unwrap().len(), 2);
    }

    #[test]
    fn collections_hierarchy_and_deletion() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        assert_eq!(store.collections().unwrap().len(), 2);

        let group = store.save_collection(None, None, "工作").unwrap();
        let tools = store.save_collection(None, Some(1), "工具").unwrap();
        let mut e = entry();
        e.collection_id = tools;
        store.save_entry(&e).unwrap();

        let long_name = "a".repeat(200);
        store.save_collection(None, Some(1), &long_name).unwrap();
        store
            .save_collection(None, Some(group), &long_name)
            .unwrap();
        store.migrate_delete(1, group).unwrap();
        let collections = store.collections().unwrap();
        assert!(!collections.iter().any(|c| c.id == 1));
        assert_eq!(store.entries().unwrap()[0].collection_id, tools);
        assert!(collections.iter().all(|c| c.name.chars().count() <= 200));

        store.delete_collection_with_contents(tools).unwrap();
        assert!(store.entries().unwrap().is_empty());
    }

    #[test]
    fn export_restore_and_settings_roundtrip() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let mut item = entry();
        item.icon = vec![1, 2, 3, 4];
        store.save_entry(&item).unwrap();

        let mut settings = store.settings().unwrap();
        settings.hotkey = "Ctrl+Shift+F12".into();
        settings.summon_at_cursor = true;
        settings.ui_scale_percent = 125;
        store.save_settings(&settings).unwrap();

        let state = crate::session::WindowState {
            always_on_top: true,
            width: 440.,
            height: 640.,
            group: 1,
            category: 2,
            ..Default::default()
        };
        store.save_window_state(&state).unwrap();

        let exported = serde_json::to_vec(&store.export().unwrap()).unwrap();
        store.delete_entry(1).unwrap();
        store
            .restore(&serde_json::from_slice(&exported).unwrap())
            .unwrap();
        assert_eq!(store.entries().unwrap()[0].icon, vec![1, 2, 3, 4]);
        let restored_settings = store.settings().unwrap();
        assert_eq!(restored_settings.hotkey, "Ctrl+Shift+F12");
        assert!(restored_settings.summon_at_cursor);
        assert_eq!(restored_settings.ui_scale_percent, 125);
        assert_eq!(store.window_state().unwrap(), state);
    }

    #[test]
    fn save_always_on_top_succeeds_on_empty_and_existing_local_state() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        // Empty local_state has invalid default (0x0) geometry; save_always_on_top seeds valid
        // default dimensions instead of rejecting with "Invalid window geometry".
        let seeded = store.save_always_on_top(true).unwrap();
        assert!(seeded.always_on_top);
        assert!(seeded.valid_geometry());
        assert_eq!(store.window_state().unwrap(), seeded);

        // Existing docked state is preserved intact when toggling always_on_top.
        let docked = crate::session::WindowState {
            always_on_top: true,
            x: 1520,
            y: 120,
            width: 440.,
            height: 640.,
            monitor: r"\\.\DISPLAY1".into(),
            edge: Some(1),
            group: 1,
            category: 2,
            ..Default::default()
        };
        store.save_window_state(&docked).unwrap();
        let toggled = store.save_always_on_top(false).unwrap();
        assert!(!toggled.always_on_top);
        assert_eq!(toggled.edge, Some(1));
        assert_eq!(toggled.x, 1520);
        assert_eq!(toggled.width, 440.);
        assert_eq!(store.window_state().unwrap(), toggled);
    }

    #[test]
    fn ui_scale_setting_validation_and_legacy_json_defaults() {
        for valid in [80, 90, 100, 115, 125, 150, 175] {
            let s = Settings {
                ui_scale_percent: valid,
                ..Settings::default()
            };
            assert!(validate_settings(&s).is_ok(), "{valid}");
        }
        for invalid in [0, 79, 176] {
            let s = Settings {
                ui_scale_percent: invalid,
                ..Settings::default()
            };
            assert!(validate_settings(&s).is_err(), "{invalid}");
        }

        let legacy: Settings = serde_json::from_str(r#"{"hotkey":"Ctrl+Alt+Space"}"#).unwrap();
        assert_eq!(legacy.ui_scale_percent, DEFAULT_UI_SCALE_PERCENT);
        assert!(!legacy.summon_at_cursor);
        assert!(validate_settings(&legacy).is_ok());
    }

    #[test]
    fn summon_and_edge_settings_roundtrip_and_validation() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let mut settings = store.settings().unwrap();
        settings.hotkey_enabled = false;
        settings.summon_position = Some(Settings::SUMMON_POSITION_CURSOR_SCREEN);
        settings.middle_click_summon = true;
        settings.middle_click_long_press = false;
        settings.middle_click_scope = Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR;
        settings.edge_reveal_delay_ms = 450;
        settings.edge_hover_reveal = false;
        settings.show_icon_labels = false;
        settings.tile_view = true;
        settings.launch_on_cursor_screen = true;
        store.save_settings(&settings).unwrap();

        let loaded = store.settings().unwrap();
        assert!(!loaded.hotkey_enabled);
        assert_eq!(
            loaded.summon_position,
            Some(Settings::SUMMON_POSITION_CURSOR_SCREEN)
        );
        assert!(loaded.middle_click_summon);
        assert!(!loaded.middle_click_long_press);
        assert_eq!(
            loaded.middle_click_scope,
            Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR
        );
        assert_eq!(loaded.edge_reveal_delay_ms, 450);
        assert!(!loaded.edge_hover_reveal);
        assert!(!loaded.show_icon_labels);
        assert!(loaded.tile_view);
        assert!(loaded.launch_on_cursor_screen);

        let exported = serde_json::to_vec(&store.export().unwrap()).unwrap();
        store.save_settings(&Settings::default()).unwrap();
        store
            .restore(&serde_json::from_slice(&exported).unwrap())
            .unwrap();
        let restored = store.settings().unwrap();
        assert!(!restored.hotkey_enabled);
        assert_eq!(
            restored.summon_position,
            Some(Settings::SUMMON_POSITION_CURSOR_SCREEN)
        );
        assert!(restored.middle_click_summon);
        assert!(!restored.middle_click_long_press);
        assert_eq!(
            restored.middle_click_scope,
            Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR
        );
        assert_eq!(restored.edge_reveal_delay_ms, 450);
        assert!(!restored.edge_hover_reveal);
        assert!(!restored.show_icon_labels);
        assert!(restored.tile_view);
        assert!(restored.launch_on_cursor_screen);

        settings.middle_click_long_press = true;
        store.save_settings(&settings).unwrap();
        assert!(store.settings().unwrap().middle_click_long_press);

        for (raw, expected_pos) in [
            (
                r#"{"hotkey":"Ctrl+Alt+Space","summon_at_cursor":false}"#,
                Settings::SUMMON_POSITION_REMEMBER,
            ),
            (
                r#"{"hotkey":"Ctrl+Alt+Space","summon_at_cursor":true}"#,
                Settings::SUMMON_POSITION_AT_CURSOR,
            ),
        ] {
            let legacy: Settings = serde_json::from_str(raw).unwrap();
            assert!(legacy.hotkey_enabled);
            assert_eq!(legacy.summon_position, None);
            assert!(!legacy.middle_click_summon);
            assert!(legacy.middle_click_long_press);
            assert_eq!(
                legacy.middle_click_scope,
                Settings::MIDDLE_CLICK_SCOPE_GLOBAL
            );
            assert_eq!(legacy.edge_reveal_delay_ms, 120);
            assert!(legacy.edge_hover_reveal);
            assert!(legacy.show_icon_labels);
            assert!(!legacy.tile_view);
            assert!(!legacy.launch_on_cursor_screen);
            assert_eq!(legacy.effective_summon_position(), expected_pos);
            assert!(validate_settings(&legacy).is_ok());
        }

        for valid_pos in [
            None,
            Some(Settings::SUMMON_POSITION_REMEMBER),
            Some(Settings::SUMMON_POSITION_CURSOR_SCREEN),
            Some(Settings::SUMMON_POSITION_AT_CURSOR),
        ] {
            let s = Settings {
                summon_position: valid_pos,
                ..Settings::default()
            };
            assert!(validate_settings(&s).is_ok(), "{valid_pos:?}");
        }
        for valid_delay in [0, 120, 1000] {
            let s = Settings {
                edge_reveal_delay_ms: valid_delay,
                ..Settings::default()
            };
            assert!(validate_settings(&s).is_ok(), "{valid_delay}");
        }

        let bad_pos = Settings {
            summon_position: Some(3),
            ..Settings::default()
        };
        assert!(matches!(
            validate_settings(&bad_pos),
            Err(Error::Invalid(_))
        ));

        let bad_scope = Settings {
            middle_click_scope: 2,
            ..Settings::default()
        };
        assert!(matches!(
            validate_settings(&bad_scope),
            Err(Error::Invalid(_))
        ));

        let bad_delay = Settings {
            edge_reveal_delay_ms: 1001,
            ..Settings::default()
        };
        assert!(matches!(
            validate_settings(&bad_delay),
            Err(Error::Invalid(_))
        ));

        let bad_pin = Settings {
            pin_shortcut: "Enter".into(),
            ..Settings::default()
        };
        assert!(matches!(
            validate_settings(&bad_pin),
            Err(Error::Invalid(_))
        ));

        let bad_corners = Settings {
            legacy_corner_mask: 0x10,
            ..Settings::default()
        };
        assert!(matches!(
            validate_settings(&bad_corners),
            Err(Error::Invalid(_))
        ));

        let bad_corner_delay = Settings {
            legacy_corner_delay_ms: 1001,
            ..Settings::default()
        };
        assert!(matches!(
            validate_settings(&bad_corner_delay),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn move_at_or_across_moves_between_categories_and_rejects_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
        let cat_a = store
            .collections()
            .unwrap()
            .into_iter()
            .find(|c| c.parent_id.is_some())
            .unwrap()
            .id;
        let cat_b = store.save_collection(None, Some(1), "Second").unwrap();

        let make = |cid: i64, name: &str, target: Target| Entry {
            icon: vec![],
            id: 0,
            collection_id: cid,
            name: name.into(),
            aliases: String::new(),
            notes: String::new(),
            target,
            position: 0,
        };

        let a1 = store
            .save_entry(&make(
                cat_a,
                "Show Desktop",
                Target::SystemAction {
                    action: SystemAction::ShowDesktop,
                },
            ))
            .unwrap();
        let a2 = store
            .save_entry(&make(
                cat_a,
                "Win+D",
                Target::Keystroke {
                    keys: "Win+D".into(),
                },
            ))
            .unwrap();
        let b1 = store
            .save_entry(&make(
                cat_b,
                "Lock",
                Target::SystemAction {
                    action: SystemAction::LockScreen,
                },
            ))
            .unwrap();
        let b2 = store
            .save_entry(&make(
                cat_b,
                "Same Keystroke",
                Target::Keystroke {
                    keys: "win + d".into(),
                },
            ))
            .unwrap();

        // Moving a1 after b1 across categories succeeds and preserves order.
        store.move_at_or_across(a1, b1, true).unwrap();
        let b_ids: Vec<i64> = store
            .entries()
            .unwrap()
            .into_iter()
            .filter(|e| e.collection_id == cat_b)
            .map(|e| e.id)
            .collect();
        assert_eq!(b_ids, vec![b1, a1, b2]);

        // Moving a2 into cat_b is rejected because b2 has the normalized same keystroke dup_key.
        assert!(store.move_at_or_across(a2, b1, false).is_err());

        // Moving b1 to the end of its own category cat_b reorders it to the tail.
        store.move_to_category_end(b1, cat_b).unwrap();
        let b_ids_after: Vec<i64> = store
            .entries()
            .unwrap()
            .into_iter()
            .filter(|e| e.collection_id == cat_b)
            .map(|e| e.id)
            .collect();
        assert_eq!(b_ids_after, vec![a1, b2, b1]);

        // Moving b1 to the end of another category cat_a appends cleanly.
        store.move_to_category_end(b1, cat_a).unwrap();
        let a_ids_after: Vec<i64> = store
            .entries()
            .unwrap()
            .into_iter()
            .filter(|e| e.collection_id == cat_a)
            .map(|e| e.id)
            .collect();
        assert_eq!(a_ids_after, vec![a2, b1]);

        assert!(!store.drop_clashes(a1, cat_a, true).unwrap());
        let copied = store.place_entry(a1, b1, false, true).unwrap();
        assert_ne!(copied, a1);
        assert!(store.drop_clashes(a1, cat_a, true).unwrap());
        assert!(store.place_entry(a1, b1, true, true).is_err());
        let entries = store.entries().unwrap();
        let ids_in = |category| {
            entries
                .iter()
                .filter(|entry| entry.collection_id == category)
                .map(|entry| entry.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids_in(cat_a), vec![a2, copied, b1]);
        assert_eq!(ids_in(cat_b), vec![a1, b2]);
    }

    #[test]
    fn linked_folder_sync_preserves_icons_enforces_readonly_mirror_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("raptim.db");
        let mut store = Store::open(&db).unwrap();
        let normal_cat = store.save_collection(None, Some(1), "普通").unwrap();
        let linked_cat = store.save_collection(None, Some(1), "镜像").unwrap();

        // Top-level group cannot be linked.
        assert!(
            store
                .set_linked_folder(1, Some(r"C:\Apps".into()), false)
                .is_err()
        );

        let settings = store
            .set_linked_folder(linked_cat, Some(r"C:\Apps".into()), false)
            .unwrap();
        assert_eq!(settings.linked_folder(linked_cat), Some(r"C:\Apps"));

        let mk = |name: &str, target: Target| Entry {
            icon: vec![],
            id: 0,
            collection_id: linked_cat,
            name: name.into(),
            aliases: String::new(),
            notes: String::new(),
            target,
            position: 0,
        };
        let initial = vec![
            mk(
                "Subfolder",
                Target::Folder {
                    path: r"C:\Apps\Subfolder".into(),
                },
            ),
            mk(
                "Alpha",
                Target::File {
                    path: r"C:\Apps\Alpha.txt".into(),
                },
            ),
            mk(
                "Beta",
                Target::File {
                    path: r"C:\Apps\Beta.txt".into(),
                },
            ),
        ];
        let report1 = store
            .sync_linked_folder_entries(linked_cat, &initial)
            .unwrap();
        assert_eq!(report1.added.len(), 3);
        assert_eq!(report1.removed, 0);

        let alpha_id = report1.added[1].0;
        let fake_icon = vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4];
        store.save_icon(alpha_id, &fake_icon).unwrap();

        // Identical rescan is a pure no-op.
        let noop = store
            .sync_linked_folder_entries(linked_cat, &initial)
            .unwrap();
        assert!(noop.added.is_empty());
        assert_eq!(noop.removed, 0);
        assert_eq!(noop.updated, 0);
        assert!(!noop.reordered);

        // Case-only rename or target spelling change (same dup_key) reports `updated == 1`.
        let mut case_renamed = initial.clone();
        case_renamed[1].name = "ALPHA".into();
        case_renamed[1].target = Target::File {
            path: r"C:\Apps\ALPHA.txt".into(),
        };
        let rename_report = store
            .sync_linked_folder_entries(linked_cat, &case_renamed)
            .unwrap();
        assert!(rename_report.added.is_empty());
        assert_eq!(rename_report.removed, 0);
        assert_eq!(rename_report.updated, 1);
        assert!(!rename_report.reordered);
        assert_eq!(store.icon_bytes(alpha_id).unwrap(), fake_icon);
        assert_eq!(
            store
                .entries()
                .unwrap()
                .iter()
                .find(|e| e.id == alpha_id)
                .unwrap()
                .name,
            "ALPHA"
        );
        // Restore original casing before the next diff step.
        let restore_case = store
            .sync_linked_folder_entries(linked_cat, &initial)
            .unwrap();
        assert_eq!(restore_case.updated, 1);

        // Remove Beta, add Gamma: Alpha must preserve its ID and cached icon BLOB.
        let updated = vec![
            initial[0].clone(),
            initial[1].clone(),
            mk(
                "Gamma",
                Target::File {
                    path: r"C:\Apps\Gamma.txt".into(),
                },
            ),
        ];
        let report2 = store
            .sync_linked_folder_entries(linked_cat, &updated)
            .unwrap();
        assert_eq!(report2.added.len(), 1);
        assert_eq!(report2.removed, 1);
        assert_eq!(store.icon_bytes(alpha_id).unwrap(), fake_icon);

        // Read-only mirror write guards reject all manual edits/deletes/reorders/moves.
        let mut manual = entry();
        manual.collection_id = linked_cat;
        assert!(store.save_entry(&manual).is_err());
        assert!(store.add_entries(&[manual]).is_err());
        assert!(store.delete_entry(alpha_id).is_err());
        assert!(store.remove_with_undo(&[alpha_id]).is_err());
        assert!(store.move_entry(alpha_id, 1).is_err());
        assert!(store.move_to_collection(alpha_id, normal_cat).is_err());
        assert!(store.move_to_category_end(alpha_id, linked_cat).is_err());
        assert!(store.batch_entries(&[alpha_id], None, false).is_err());
        assert!(
            store
                .batch_entries(&[alpha_id], Some(normal_cat), false)
                .is_err()
        );

        // Copying FROM linked TO a regular category is allowed; copying INTO linked is rejected.
        let copied_id = store.copy_to_collection(alpha_id, normal_cat).unwrap();
        assert!(store.copy_to_collection(copied_id, linked_cat).is_err());

        // Export & restore preserve linked_folders under format_version = 2.
        let exported = store.export().unwrap();
        assert_eq!(exported.format_version, 2);
        assert_eq!(exported.settings.linked_folders.len(), 1);
        store.restore(&exported).unwrap();
        assert_eq!(
            store.settings().unwrap().linked_folder(linked_cat),
            Some(r"C:\Apps")
        );

        // Unlinking with clear_existing = true removes the link and clears mirrored items only,
        // without touching sibling regular categories.
        let unlinked_settings = store.set_linked_folder(linked_cat, None, true).unwrap();
        assert!(unlinked_settings.linked_folders.is_empty());
        assert!(
            !store
                .entries()
                .unwrap()
                .iter()
                .any(|e| e.collection_id == linked_cat)
        );
        assert!(
            store
                .entries()
                .unwrap()
                .iter()
                .any(|e| e.id == copied_id && e.collection_id == normal_cat)
        );

        // Re-link and verify deleting a linked category cleans up its linked_folders record too.
        store
            .set_linked_folder(linked_cat, Some(r"C:\Apps".into()), false)
            .unwrap();
        store.delete_collection_with_contents(linked_cat).unwrap();
        assert!(store.settings().unwrap().linked_folders.is_empty());
    }

    #[test]
    fn group_reorder_moves_to_exact_slot_without_skipping() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("raptim.db");
        let mut store = Store::open(&db).unwrap();
        let g1 = 1;
        let g2 = store.save_collection(None, None, "工具").unwrap();
        let g3 = store.save_collection(None, None, "游戏").unwrap();
        let g4 = store.save_collection(None, None, "工作").unwrap();

        let group_ids = |s: &Store| -> Vec<i64> {
            s.collections()
                .unwrap()
                .into_iter()
                .filter(|c| c.parent_id.is_none())
                .map(|c| c.id)
                .collect()
        };
        assert_eq!(group_ids(&store), vec![g1, g2, g3, g4]);

        // Drop g1 after g2 -> [g2, g1, g3, g4]
        store.reorder_collection_at(g1, g2, true).unwrap();
        assert_eq!(group_ids(&store), vec![g2, g1, g3, g4]);

        // Drop g4 before g2 -> [g4, g2, g1, g3]
        store.reorder_collection_at(g4, g2, false).unwrap();
        assert_eq!(group_ids(&store), vec![g4, g2, g1, g3]);

        // Dropping onto itself is a pure no-op.
        store.reorder_collection_at(g1, g1, true).unwrap();
        assert_eq!(group_ids(&store), vec![g4, g2, g1, g3]);

        // Adjacent step left / right via reorder_collection (before).
        store.reorder_collection(g1, g2).unwrap();
        assert_eq!(group_ids(&store), vec![g4, g1, g2, g3]);
        store.reorder_collection(g2, g1).unwrap();
        assert_eq!(group_ids(&store), vec![g4, g2, g1, g3]);
    }

    #[test]
    fn stale_save_settings_and_promotion_cannot_leave_dangling_or_hijacked_linked_folders() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("raptim.db");
        let mut store = Store::open(&db).unwrap();
        let linked_cat = store.save_collection(None, Some(1), "镜像").unwrap();
        let stale_settings = store
            .set_linked_folder(linked_cat, Some(r"C:\Apps".into()), false)
            .unwrap();
        assert!(stale_settings.is_linked_category(linked_cat));

        // Deleting the linked category prunes SQLite; saving stale settings must not re-introduce it.
        store.delete_collection_with_contents(linked_cat).unwrap();
        let mut modified = stale_settings.clone();
        modified.list_view = true;
        store.save_settings(&modified).unwrap();
        assert!(store.settings().unwrap().linked_folders.is_empty());
        assert!(store.settings().unwrap().list_view);

        // Reopening must succeed (never bricked by a dangling linked_folders entry).
        drop(store);
        let mut store = Store::open(&db).unwrap();
        assert!(store.settings().unwrap().linked_folders.is_empty());

        // Even if a newly created subcategory reuses the deleted ID, stale settings must not
        // hijack it as a linked folder.
        let reused_id = store.save_collection(None, Some(1), "新普通分类").unwrap();
        assert_eq!(reused_id, linked_cat);
        store.save_settings(&stale_settings).unwrap();
        assert!(!store.settings().unwrap().is_linked_category(reused_id));

        // Promoting a linked subcategory to a top-level group prunes its linked folder record so
        // reopening still passes `validate_library`.
        store
            .set_linked_folder(reused_id, Some(r"C:\Apps".into()), false)
            .unwrap();
        store
            .save_collection(Some(reused_id), None, "提升为分组")
            .unwrap();
        assert!(store.settings().unwrap().linked_folders.is_empty());
        drop(store);
        let reopened = Store::open(&db).unwrap();
        assert!(reopened.settings().unwrap().linked_folders.is_empty());
    }

    #[test]
    fn legacy_json_restore_folds_hot_corner_enabled_into_edge_hide() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("raptim.db");
        let json_path = dir.path().join("legacy-corner.json");
        let mut store = Store::open(&db).unwrap();
        let mut raw_export = serde_json::to_value(store.export().unwrap()).unwrap();
        let settings_obj = raw_export["settings"].as_object_mut().unwrap();
        settings_obj.insert("edge_hide".into(), serde_json::Value::Bool(false));
        settings_obj.insert("hot_corner_enabled".into(), serde_json::Value::Bool(true));
        std::fs::write(&json_path, serde_json::to_vec(&raw_export).unwrap()).unwrap();

        let prepared = PreparedRestore::open(&json_path, dir.path()).unwrap();
        assert!(prepared.settings().edge_hide);
        assert!(!prepared.settings().legacy_corner_enabled);
        prepared.apply(&mut store).unwrap();
        assert!(store.settings().unwrap().edge_hide);

        drop(store);
        let reopened = Store::open(&db).unwrap();
        assert!(reopened.settings().unwrap().edge_hide);
    }

    #[test]
    fn save_icons_batch_checked_guards_dup_key_and_non_empty_icons() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
        let mut e1 = entry();
        e1.icon.clear();
        let first_id = store.save_entry(&e1).unwrap();

        let mut e_rel = entry();
        e_rel.target = Target::File {
            path: r".\Relative.exe".into(),
        };
        e_rel.icon.clear();
        let rel_id = store.save_entry(&e_rel).unwrap();

        let mut e2 = entry();
        e2.target = Target::File {
            path: r".\Second.txt".into(),
        };
        e2.icon = vec![9, 9];
        let second_id = store.save_entry(&e2).unwrap();

        let wrong_target = Target::File {
            path: r".\Wrong.txt".into(),
        };
        let updated = store
            .save_icons_batch_checked(&[
                (first_id, e1.target.clone(), vec![1, 2]),
                (first_id, wrong_target, vec![7, 7]),
                (rel_id, e_rel.target.clone(), vec![4, 5]),
                (second_id, e2.target.clone(), vec![3, 4]),
            ])
            .unwrap();
        assert_eq!(updated, vec![first_id, rel_id]);
        assert_eq!(store.icon_bytes(first_id).unwrap(), [1, 2]);
        assert_eq!(store.icon_bytes(rel_id).unwrap(), [4, 5]);
        assert_eq!(store.icon_bytes(second_id).unwrap(), [9, 9]);

        assert!(store.save_icons_batch_checked(&[]).unwrap().is_empty());
        assert!(
            store
                .save_icons_batch_checked(&[(first_id, e1.target, vec![0u8; 256 * 1024 + 1])])
                .is_err()
        );
    }

    #[test]
    fn acknowledge_data_version_keeps_fast_path_for_own_writer_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut main = Store::open(&path).unwrap();
        let mut e1 = entry();
        e1.icon.clear();
        let id = main.save_entry(&e1).unwrap();
        let _ = main.entries_meta().unwrap();

        let mut writer = Store::open_background_writer(&path).unwrap();
        let updated = writer
            .save_icons_batch_checked(&[(id, e1.target.clone(), vec![5, 6, 7])])
            .unwrap();
        assert_eq!(updated, vec![id]);
        drop(writer);

        // Explicit acknowledgment of Raptim's own writer keeps `entries_meta()` on the fast path.
        main.acknowledge_data_version().unwrap();
        let (entries, has_icon, dirty_icons, all_dirty) = main.entries_meta().unwrap();
        assert_eq!(entries.len(), 1);
        assert!(has_icon.contains(&id));
        assert!(!all_dirty);
        assert!(dirty_icons.is_empty());
        assert_eq!(main.icon_bytes(id).unwrap(), [5, 6, 7]);

        // An unacknowledged external modification still triggers full validation & icon reset.
        let mut e2 = entry();
        e2.target = Target::File {
            path: r".\External.txt".into(),
        };
        let mut external = Store::open_background_writer(&path).unwrap();
        external.save_entry(&e2).unwrap();
        drop(external);
        let (entries, _, _, all_dirty) = main.entries_meta().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(all_dirty);
    }

    #[test]
    fn sync_linked_folder_marks_deleted_and_reused_ids_dirty_for_icons() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut store = Store::open(&path).unwrap();
        let cat = store.save_collection(None, Some(1), "Mirror").unwrap();
        store
            .set_linked_folder(cat, Some(dir.path().to_string_lossy().into_owned()), false)
            .unwrap();
        let beta = Entry {
            id: 0,
            collection_id: cat,
            name: "Beta.txt".into(),
            aliases: String::new(),
            notes: String::new(),
            target: Target::File {
                path: dir.path().join("Beta.txt").to_string_lossy().into_owned(),
            },
            position: 0,
            icon: vec![1, 2, 3, 4],
        };
        let report = store.sync_linked_folder_entries(cat, &[beta]).unwrap();
        let beta_id = report.added[0].0;
        let (mut prev_entries, _) = store.entries_reusing_icons(&mut Vec::new()).unwrap();
        assert_eq!(
            prev_entries.iter().find(|e| e.id == beta_id).unwrap().icon,
            [1, 2, 3, 4]
        );

        let gamma = Entry {
            id: 0,
            collection_id: cat,
            name: "Gamma.txt".into(),
            aliases: String::new(),
            notes: String::new(),
            target: Target::File {
                path: dir.path().join("Gamma.txt").to_string_lossy().into_owned(),
            },
            position: 0,
            icon: Vec::new(),
        };
        let report2 = store.sync_linked_folder_entries(cat, &[gamma]).unwrap();
        let gamma_id = report2.added[0].0;
        assert_eq!(gamma_id, beta_id, "allocator reuses highest deleted id");
        let (next_entries, _) = store.entries_reusing_icons(&mut prev_entries).unwrap();
        assert!(
            next_entries
                .iter()
                .find(|e| e.id == gamma_id)
                .unwrap()
                .icon
                .is_empty(),
            "replacement entry must not inherit deleted entry's icon bytes"
        );
    }

    #[test]
    fn collection_view_overrides_persist_and_prune_with_collections() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut store = Store::open(&path).unwrap();
        let cat = store.save_collection(None, Some(1), "分类1").unwrap();
        let mut settings = store.settings().unwrap();
        let mut list_view = settings.view_for(cat);
        list_view.list_view = true;
        settings.set_view_for(cat, list_view);
        settings.collection_views.insert(
            9999,
            CollectionView {
                list_view: Some(true),
                ..CollectionView::default()
            },
        );
        store.save_settings(&settings).unwrap();

        let reloaded = store.settings().unwrap();
        assert!(reloaded.view_for(cat).list_view);
        assert!(!reloaded.collection_views.contains_key(&9999));

        let mut invalid = reloaded.clone();
        invalid.collection_views.insert(
            cat,
            CollectionView {
                icon_size: Some(9),
                ..CollectionView::default()
            },
        );
        assert!(validate_settings(&invalid).is_err());

        store.delete_collection_with_contents(cat).unwrap();
        assert!(store.settings().unwrap().collection_views.is_empty());
    }

    #[test]
    fn migrate_delete_prunes_collection_views_and_prevents_id_reuse_inheritance() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut store = Store::open(&path).unwrap();
        let dest = store.save_collection(None, Some(1), "Dest").unwrap();
        let doomed = store.save_collection(None, Some(1), "Doomed").unwrap();
        let mut settings = store.settings().unwrap();
        let mut view = settings.view_for(doomed);
        view.list_view = true;
        settings.set_view_for(doomed, view);
        store.save_settings(&settings).unwrap();
        assert!(
            store
                .settings()
                .unwrap()
                .collection_views
                .contains_key(&doomed)
        );

        store.migrate_delete(doomed, dest).unwrap();
        assert!(
            !store
                .settings()
                .unwrap()
                .collection_views
                .contains_key(&doomed),
            "migrate_delete must prune view overrides for deleted categories"
        );

        let recreated = store.save_collection(None, Some(1), "Recreated").unwrap();
        assert_eq!(recreated, doomed, "SQLite reuses the freed category ID");
        assert!(
            !store.settings().unwrap().view_for(recreated).list_view,
            "new category reusing a deleted ID must not inherit the old view override"
        );
    }

    #[test]
    fn migrate_delete_group_prunes_dropped_empty_default_category_view() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut store = Store::open(&path).unwrap();
        let g2 = store.save_collection(None, None, "Group 2").unwrap();
        let empty_default = store
            .collections()
            .unwrap()
            .into_iter()
            .find(|c| c.parent_id == Some(g2))
            .expect("creating a group auto-creates its default category")
            .id;
        let mut settings = store.settings().unwrap();
        let mut view = settings.view_for(empty_default);
        view.list_view = true;
        view.compact_list = true;
        settings.set_view_for(empty_default, view);
        let mut gview = settings.view_for(g2);
        gview.tile_view = true;
        settings.set_view_for(g2, gview);
        store.save_settings(&settings).unwrap();

        store.migrate_delete(g2, 1).unwrap();
        let after = store.settings().unwrap();
        assert!(!after.collection_views.contains_key(&g2));
        assert!(!after.collection_views.contains_key(&empty_default));
    }

    #[test]
    fn replace_library_prunes_dangling_collection_views() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut store = Store::open(&path).unwrap();
        let mut export = store.export().unwrap();
        export.settings.collection_views.insert(
            1,
            CollectionView {
                tile_view: Some(true),
                ..CollectionView::default()
            },
        );
        export.settings.collection_views.insert(
            7777,
            CollectionView {
                list_view: Some(true),
                ..CollectionView::default()
            },
        );
        store.restore(&export).unwrap();
        let restored = store.settings().unwrap();
        assert!(restored.collection_views.contains_key(&1));
        assert!(!restored.collection_views.contains_key(&7777));
    }

    #[test]
    fn batch_drop_clashes_detects_dest_and_intra_batch_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raptim.db");
        let mut store = Store::open(&path).unwrap();
        let src_a = store.save_collection(None, Some(1), "SrcA").unwrap();
        let src_b = store.save_collection(None, Some(1), "SrcB").unwrap();
        let dest = store.save_collection(None, Some(1), "Dest").unwrap();
        let clean = store.save_collection(None, Some(1), "Clean").unwrap();
        let mut save = |cat: i64, name: &str, url: &str| {
            store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: cat,
                    name: name.into(),
                    aliases: String::new(),
                    notes: String::new(),
                    target: Target::Url { url: url.into() },
                    position: 0,
                    icon: vec![],
                })
                .unwrap()
        };
        let a1 = save(src_a, "A1", "https://example.com/1");
        let a2 = save(src_a, "A2", "https://example.com/2");
        let b2 = save(src_b, "B2", "https://example.com/2");
        let _d2 = save(dest, "D2", "https://example.com/2");

        // Second item in batch clashes with existing item in `dest`.
        assert!(store.batch_drop_clashes(&[a1, a2], dest, false).unwrap());
        // Clean target accepts [a1, a2].
        assert!(!store.batch_drop_clashes(&[a1, a2], clean, false).unwrap());
        // Two items from different categories sharing a dup_key clash with each other.
        assert!(store.batch_drop_clashes(&[a2, b2], clean, false).unwrap());
        assert!(!store.batch_drop_clashes(&[], dest, false).unwrap());
    }
}

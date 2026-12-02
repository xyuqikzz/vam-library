pub mod schema;

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rusqlite::{params, Connection, OpenFlags};
use sha2::{Digest, Sha256};

use crate::errors::AppError;
use crate::services::resource_files::path_key;

const READ_POOL_MAX_IDLE: usize = 6;

struct MultiInstanceConfig {
    app_data_dir: PathBuf,
    legacy_db_path: PathBuf,
    active_key: Option<String>,
}

struct DbState {
    conn: Connection,
    multi: Option<MultiInstanceConfig>,
}

struct ReadPoolInner {
    db_path: PathBuf,
    generation: u64,
    max_idle: usize,
    idle: VecDeque<Connection>,
}

struct ReadPool {
    inner: Mutex<ReadPoolInner>,
}

impl ReadPool {
    fn new(db_path: PathBuf, max_idle: usize) -> Self {
        Self {
            inner: Mutex::new(ReadPoolInner {
                db_path,
                generation: 0,
                max_idle,
                idle: VecDeque::with_capacity(max_idle),
            }),
        }
    }

    /// 借出一个只读连接：优先复用当前 generation 的空闲连接，否则在释放池锁后新建并发只读连接。
    fn checkout(&self) -> Result<(Connection, u64), AppError> {
        let (path, generation) = {
            let mut guard = self.inner.lock().map_err(|e| {
                AppError::Database(format!("Failed to acquire read pool lock: {}", e))
            })?;
            if let Some(conn) = guard.idle.pop_front() {
                return Ok((conn, guard.generation));
            }
            (guard.db_path.clone(), guard.generation)
        };
        let conn = open_read_connection(&path)?;
        Ok((conn, generation))
    }

    /// 归还只读连接：若期间发生多实例切换（generation 改变）或超出上限，直接销毁连接，避免串实例或泄漏句柄。
    fn checkin(&self, conn: Connection, generation: u64) {
        if let Ok(mut guard) = self.inner.lock() {
            if guard.generation == generation && guard.idle.len() < guard.max_idle {
                guard.idle.push_back(conn);
                return;
            }
        }
        drop(conn);
    }

    /// 多实例切换时原子递增 generation、替换路径并关闭清空全部旧实例空闲连接。
    fn reset_for_path(&self, next_path: PathBuf) -> Result<(), AppError> {
        let drained: Vec<Connection> = {
            let mut guard = self.inner.lock().map_err(|e| {
                AppError::Database(format!("Failed to acquire read pool lock: {}", e))
            })?;
            guard.generation = guard.generation.wrapping_add(1);
            guard.db_path = next_path;
            guard.idle.drain(..).collect()
        };
        drop(drained);
        Ok(())
    }

    #[cfg(test)]
    fn pool_stats(&self) -> (u64, usize) {
        let guard = self.inner.lock().unwrap();
        (guard.generation, guard.idle.len())
    }
}

struct PooledReadGuard<'a> {
    pool: &'a ReadPool,
    conn: Option<Connection>,
    generation: u64,
}

impl Drop for PooledReadGuard<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            self.pool.checkin(conn, self.generation);
        }
    }
}

/// Application database wrapper with single writer connection and concurrent read-only pool.
/// Supports both single-file databases (tests) and per-instance isolated databases (app runtime).
#[derive(Clone)]
pub struct Database {
    state: Arc<Mutex<DbState>>,
    read_pool: Arc<ReadPool>,
    instance_epoch: Arc<AtomicU64>,
    pub(crate) dependency_analysis: Arc<crate::services::dependency_analysis::AnalysisCache>,
}

#[allow(dead_code)]
impl Database {
    /// Open (or create) a single database file at the given path and run migrations.
    pub fn new(db_path: &Path) -> Result<Self, AppError> {
        let conn = open_connection(db_path)?;
        Ok(Self {
            state: Arc::new(Mutex::new(DbState { conn, multi: None })),
            read_pool: Arc::new(ReadPool::new(db_path.to_path_buf(), READ_POOL_MAX_IDLE)),
            instance_epoch: Arc::new(AtomicU64::new(0)),
            dependency_analysis: Arc::default(),
        })
    }

    /// Open (or create) an instance-scoped database under `app_data_dir`.
    /// When switching to an instance for the first time, matching records from legacy
    /// `vamlibrary.db` are migrated read-only so existing users retain their index and metadata.
    pub fn new_for_instance(
        app_data_dir: &Path,
        active_vam_root: Option<&str>,
    ) -> Result<Self, AppError> {
        let legacy_db_path = app_data_dir.join("vamlibrary.db");
        let active_key = active_vam_root.and_then(instance_key);
        let db_path = instance_db_path(app_data_dir, active_key.as_deref());
        let conn = open_connection(&db_path)?;
        if needs_legacy_instance_migration(&conn, active_key.as_deref(), &legacy_db_path)? {
            let root_keys = candidate_root_keys(active_vam_root.unwrap_or_default());
            if let Err(error) = migrate_from_legacy_db(&conn, &legacy_db_path, &root_keys) {
                log::warn!("Failed to migrate legacy database for instance: {}", error);
            }
        }
        Ok(Self {
            state: Arc::new(Mutex::new(DbState {
                conn,
                multi: Some(MultiInstanceConfig {
                    app_data_dir: app_data_dir.to_path_buf(),
                    legacy_db_path,
                    active_key,
                }),
            })),
            read_pool: Arc::new(ReadPool::new(db_path, READ_POOL_MAX_IDLE)),
            instance_epoch: Arc::new(AtomicU64::new(0)),
            dependency_analysis: Arc::default(),
        })
    }

    /// Switch the active database connection to the database belonging to `active_vam_root`.
    /// Atomically swaps the writer connection and closes/rebuilds the read-only pool.
    /// Returns `Ok(true)` when the underlying database changed, or `Ok(false)` if unchanged.
    pub fn switch_instance(&self, active_vam_root: Option<&str>) -> Result<bool, AppError> {
        let next_key = active_vam_root.and_then(instance_key);
        let mut guard = self
            .state
            .lock()
            .map_err(|e| AppError::Database(format!("Failed to acquire database lock: {}", e)))?;

        let Some(ref multi) = guard.multi else {
            return Ok(false);
        };
        if multi.active_key == next_key {
            return Ok(false);
        }

        let db_path = instance_db_path(&multi.app_data_dir, next_key.as_deref());
        let legacy_path = multi.legacy_db_path.clone();
        let conn = open_connection(&db_path)?;
        if needs_legacy_instance_migration(&conn, next_key.as_deref(), &legacy_path)? {
            let root_keys = candidate_root_keys(active_vam_root.unwrap_or_default());
            if let Err(error) = migrate_from_legacy_db(&conn, &legacy_path, &root_keys) {
                log::warn!("Failed to migrate legacy database for instance: {}", error);
            }
        }

        // 原子切换写连接与只读连接池，立即释放旧实例的只读连接句柄
        guard.conn = conn;
        self.read_pool.reset_for_path(db_path)?;
        if let Some(ref mut multi_mut) = guard.multi {
            multi_mut.active_key = next_key;
        }
        self.instance_epoch.fetch_add(1, Ordering::SeqCst);
        self.dependency_analysis.clear();
        Ok(true)
    }

    /// Monotonic counter incremented whenever the active instance database switches.
    pub(crate) fn instance_epoch(&self) -> u64 {
        self.instance_epoch.load(Ordering::SeqCst)
    }

    /// Normalized key of the currently active instance, if running in multi-instance mode.
    pub fn active_instance_key(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|guard| guard.multi.as_ref().and_then(|m| m.active_key.clone()))
    }

    /// Persist global cleanup policy to the legacy/shared database file so newly opened instances
    /// inherit the latest retention and background-indexing preferences.
    pub fn sync_cleanup_policy_to_legacy(
        &self,
        retention_days: i64,
        auto_purge: bool,
        background_index: bool,
    ) {
        let legacy_path = {
            let Ok(guard) = self.state.lock() else {
                return;
            };
            let Some(ref multi) = guard.multi else {
                return;
            };
            if multi.active_key.is_none() {
                return;
            }
            multi.legacy_db_path.clone()
        };

        if let Ok(conn) = open_connection(&legacy_path) {
            let _ = conn.execute(
                "UPDATE cleanup_policy SET retention_days=?1, auto_purge=?2, background_index=?3 WHERE id=1",
                params![retention_days, i64::from(auto_purge), i64::from(background_index)],
            );
        }
    }

    /// Like with_conn, but isolate mutex wait time from work done in the closure.
    pub(crate) fn with_conn_timed<F, T>(&self, label: &'static str, f: F) -> Result<T, AppError>
    where
        F: FnOnce(&Connection) -> Result<T, AppError>,
    {
        let timer = crate::services::perf::CommandTimer::new(label);
        let guard = self
            .state
            .lock()
            .map_err(|e| AppError::Database(e.to_string()))?;
        drop(timer);
        f(&guard.conn)
    }

    /// Execute a closure with a reference to the single writer database connection.
    /// This acquires the writer mutex lock for the duration of the closure.
    pub fn with_conn<F, T>(&self, f: F) -> Result<T, AppError>
    where
        F: FnOnce(&Connection) -> Result<T, AppError>,
    {
        let guard = self
            .state
            .lock()
            .map_err(|e| AppError::Database(format!("Failed to acquire database lock: {}", e)))?;
        f(&guard.conn)
    }

    /// 使用只读连接池并发执行只读查询（WAL 模式下无需等待写连接锁）。
    pub fn with_read_conn<F, T>(&self, f: F) -> Result<T, AppError>
    where
        F: FnOnce(&Connection) -> Result<T, AppError>,
    {
        let (conn, generation) = self.read_pool.checkout()?;
        let guard = PooledReadGuard {
            pool: &self.read_pool,
            conn: Some(conn),
            generation,
        };
        let conn_ref = guard
            .conn
            .as_ref()
            .ok_or_else(|| AppError::Database("Read connection missing".into()))?;
        f(conn_ref)
    }

    /// 带耗时统计的并发只读查询。
    pub(crate) fn with_read_conn_timed<F, T>(&self, label: &'static str, f: F) -> Result<T, AppError>
    where
        F: FnOnce(&Connection) -> Result<T, AppError>,
    {
        let timer = crate::services::perf::CommandTimer::new(label);
        let (conn, generation) = self.read_pool.checkout()?;
        drop(timer);
        let guard = PooledReadGuard {
            pool: &self.read_pool,
            conn: Some(conn),
            generation,
        };
        let conn_ref = guard
            .conn
            .as_ref()
            .ok_or_else(|| AppError::Database("Read connection missing".into()))?;
        f(conn_ref)
    }
}

/// Normalize a VAM root directory path into a stable, case-insensitive instance key.
pub fn instance_key(vam_root: &str) -> Option<String> {
    let trimmed = vam_root.trim();
    if trimmed.is_empty() {
        return None;
    }
    let resolved = std::fs::canonicalize(trimmed)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| trimmed.to_string());
    let key = normalize_root_key(&resolved);
    (!key.is_empty()).then_some(key)
}

fn normalize_root_key(path: &str) -> String {
    path_key(path).trim_end_matches('/').to_string()
}

fn candidate_root_keys(vam_root: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let trimmed = vam_root.trim();
    if trimmed.is_empty() {
        return keys;
    }
    let raw = normalize_root_key(trimmed);
    if !raw.is_empty() {
        keys.push(raw);
    }
    if let Ok(canonical) = std::fs::canonicalize(trimmed) {
        let canon = normalize_root_key(&canonical.to_string_lossy());
        if !canon.is_empty() && !keys.iter().any(|existing| existing == &canon) {
            keys.push(canon);
        }
    }
    keys
}

pub fn path_belongs_to_root(path: &str, root_keys: &[String]) -> bool {
    let candidate = normalize_root_key(path);
    if candidate.is_empty() {
        return false;
    }
    root_keys.iter().any(|root| {
        candidate == *root || candidate.starts_with(&format!("{root}/"))
    })
}

fn instance_db_path(app_data_dir: &Path, active_key: Option<&str>) -> PathBuf {
    match active_key {
        None => app_data_dir.join("vamlibrary.db"),
        Some(key) => {
            let mut hasher = Sha256::new();
            hasher.update(key.as_bytes());
            let digest = hex::encode(hasher.finalize());
            app_data_dir
                .join("instances")
                .join(format!("{}.db", &digest[..16]))
        }
    }
}

fn open_connection(db_path: &Path) -> Result<Connection, AppError> {
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            AppError::Database(format!("Failed to create database directory: {}", e))
        })?;
    }

    let conn = Connection::open(db_path)
        .map_err(|e| AppError::Database(format!("Failed to open database: {}", e)))?;

    // Performance & concurrency tuning.
    //
    // The whole app shares a single Mutex<DbState>, and several
    // background workers (scanner, download worker, file watcher) compete
    // with UI read queries. WAL allows concurrent readers alongside a
    // single writer, NORMAL synchronous is safe under WAL and far faster,
    // and busy_timeout prevents transient lock contention from surfacing as
    // immediate "database is locked" errors. The cache/mmap/temp settings
    // speed up bulk scan writes and large-library queries.
    //
    // journal_mode=WAL returns a result row, so PRAGMAs are executed as a
    // batch via execute_batch.
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;\n\
         PRAGMA synchronous=NORMAL;\n\
         PRAGMA foreign_keys=ON;\n\
         PRAGMA busy_timeout=5000;\n\
         PRAGMA temp_store=MEMORY;\n\
         PRAGMA cache_size=-65536;\n\
         PRAGMA mmap_size=268435456;",
    )
    .map_err(|e| AppError::Database(format!("Failed to configure database pragmas: {}", e)))?;

    schema::create_tables(&conn)?;
    Ok(conn)
}

fn open_read_connection(db_path: &Path) -> Result<Connection, AppError> {
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| AppError::Database(format!("Failed to open read-only database connection: {}", e)))?;

    conn.execute_batch(
        "PRAGMA query_only=ON;\n\
         PRAGMA busy_timeout=5000;\n\
         PRAGMA temp_store=MEMORY;\n\
         PRAGMA cache_size=-32768;\n\
         PRAGMA mmap_size=268435456;",
    )
    .map_err(|e| {
        AppError::Database(format!(
            "Failed to configure read-only connection pragmas: {}",
            e
        ))
    })?;
    Ok(conn)
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool, AppError> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |row| row.get(0),
    )?;
    Ok(exists)
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool, AppError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table))?;
    let cols = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(cols.iter().any(|c| c == column))
}

/// 多实例旧库迁移完成标记（记录于 `migration_log`，避免中断残留空库永久跳过迁移，也防止主动清空后误迁回）。
const LEGACY_INSTANCE_MIGRATION_VERSION: i64 = 2;

/// 判断当前实例库是否需要从旧版单库 `vamlibrary.db` 迁移数据。
fn needs_legacy_instance_migration(
    conn: &Connection,
    active_key: Option<&str>,
    legacy_db_path: &Path,
) -> Result<bool, AppError> {
    if active_key.is_none() {
        return Ok(false);
    }
    let already_recorded: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM migration_log WHERE version = ?1)",
        [LEGACY_INSTANCE_MIGRATION_VERSION],
        |row| row.get(0),
    )?;
    if already_recorded {
        return Ok(false);
    }
    let has_existing_data: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM packages) OR EXISTS(SELECT 1 FROM physical_packages)",
        [],
        |row| row.get(0),
    )?;
    if has_existing_data {
        conn.execute(
            "INSERT OR IGNORE INTO migration_log (version, description) VALUES (?1, 'Legacy instance migration already populated')",
            [LEGACY_INSTANCE_MIGRATION_VERSION],
        )?;
        return Ok(false);
    }
    if !legacy_db_path.exists() {
        conn.execute(
            "INSERT OR IGNORE INTO migration_log (version, description) VALUES (?1, 'Fresh instance without legacy database')",
            [LEGACY_INSTANCE_MIGRATION_VERSION],
        )?;
        return Ok(false);
    }
    Ok(true)
}

/// Migrate matching records for `root_keys` from the legacy single-file `vamlibrary.db`
/// into a newly created instance database. Read-only on the legacy database.
fn migrate_from_legacy_db(
    target: &Connection,
    legacy_path: &Path,
    root_keys: &[String],
) -> Result<(), AppError> {
    if root_keys.is_empty() || !legacy_path.exists() {
        return Ok(());
    }

    let legacy = Connection::open_with_flags(
        legacy_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| AppError::Database(format!("Failed to open legacy database: {}", e)))?;

    let tx = target.unchecked_transaction()?;

    // 迁移期间暂停逐行 FTS5 触发器，所有表迁完后用单条 CTE SQL 一次性构建 packages_fts
    schema::with_fts_paused_rebuild_all(&tx, || {
        // 1. Global cleanup policy
        if table_exists(&legacy, "cleanup_policy")? {
        let has_bg = column_exists(&legacy, "cleanup_policy", "background_index")?;
        let policy_sql = if has_bg {
            "SELECT retention_days, auto_purge, background_index FROM cleanup_policy WHERE id=1"
        } else {
            "SELECT retention_days, auto_purge, 1 FROM cleanup_policy WHERE id=1"
        };
        if let Ok((days, auto_purge, bg)) = legacy.query_row(policy_sql, [], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
        }) {
            tx.execute(
                "UPDATE cleanup_policy SET retention_days=?1, auto_purge=?2, background_index=?3 WHERE id=1",
                params![days, auto_purge, bg],
            )?;
        }
    }

    // 2. Per-instance cleanup marks
    if table_exists(&legacy, "cleanup_marks")? {
        let mut stmt = legacy.prepare(
            "SELECT library_key, package_id, pending, protected FROM cleanup_marks",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut insert = tx.prepare_cached(
            "INSERT OR IGNORE INTO cleanup_marks(library_key, package_id, pending, protected) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (library_key, package_id, pending, protected) in rows {
            if path_belongs_to_root(&library_key, root_keys) {
                insert.execute(params![library_key, package_id, pending, protected])?;
            }
        }
    }

    // 3. Per-instance reference cache
    if table_exists(&legacy, "cleanup_reference_cache")? {
        let mut stmt = legacy.prepare(
            "SELECT library_key, path_key, version, payload FROM cleanup_reference_cache",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut insert = tx.prepare_cached(
            "INSERT OR IGNORE INTO cleanup_reference_cache(library_key, path_key, version, payload) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (library_key, pk, version, payload) in rows {
            if path_belongs_to_root(&library_key, root_keys) {
                insert.execute(params![library_key, pk, version, payload])?;
            }
        }
    }

    // 4. Per-instance scene display names
    if table_exists(&legacy, "game_content_names")? {
        let mut stmt =
            legacy.prepare("SELECT vam_root, resource_key, name FROM game_content_names")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut insert = tx.prepare_cached(
            "INSERT OR IGNORE INTO game_content_names(vam_root, resource_key, name) VALUES (?1, ?2, ?3)",
        )?;
        for (vam_root, resource_key, name) in rows {
            if path_belongs_to_root(&vam_root, root_keys) {
                insert.execute(params![vam_root, resource_key, name])?;
            }
        }
    }

    // 5. Per-root dedup cache
    if table_exists(&legacy, "dedup_file_cache")? {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS dedup_file_cache(root TEXT NOT NULL, path TEXT NOT NULL, version INTEGER NOT NULL, payload TEXT NOT NULL, PRIMARY KEY(root,path))",
        )?;
        let mut stmt =
            legacy.prepare("SELECT root, path, version, payload FROM dedup_file_cache")?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut insert = tx.prepare_cached(
            "INSERT OR IGNORE INTO dedup_file_cache(root, path, version, payload) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (root, path, version, payload) in rows {
            if path_belongs_to_root(&root, root_keys) {
                insert.execute(params![root, path, version, payload])?;
            }
        }
    }

    // 6. Core package index tables (filtered by file_path prefix belonging to this instance)
    let mut matched_package_ids = HashSet::new();
    let mut foreign_physical_found = false;

    if table_exists(&legacy, "physical_packages")? {
        let has_modified = column_exists(&legacy, "physical_packages", "modified_time")?;
        let has_status = column_exists(&legacy, "physical_packages", "scan_status")?;
        let has_error = column_exists(&legacy, "physical_packages", "last_error")?;
        let sql = format!(
            "SELECT file_path, package_id, size_bytes, {}, file_md5, scan_time, {}, {} FROM physical_packages",
            if has_modified { "modified_time" } else { "NULL" },
            if has_status { "scan_status" } else { "'ok'" },
            if has_error { "last_error" } else { "NULL" },
        );
        let mut stmt = legacy.prepare(&sql)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut insert = tx.prepare_cached(
            "INSERT OR IGNORE INTO physical_packages(file_path, package_id, size_bytes, modified_time, file_md5, scan_time, scan_status, last_error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        for (fp, pkg_id, size, modified, md5, scan_time, status, last_err) in rows {
            if path_belongs_to_root(&fp, root_keys) {
                matched_package_ids.insert(pkg_id.clone());
                insert.execute(params![
                    fp, pkg_id, size, modified, md5, scan_time, status, last_err
                ])?;
            } else {
                foreign_physical_found = true;
            }
        }
    }

    let mut migrated_package_ids = HashSet::new();
    if table_exists(&legacy, "packages")? {
        let has_created = column_exists(&legacy, "packages", "file_created_time")?;
        let sql = format!(
            "SELECT id, creator, name, version, file_path, size_bytes, license_type, description, credits, instructions, promotional_link, meta_json, resource_types, {}, scan_time, created_at, updated_at FROM packages",
            if has_created { "file_created_time" } else { "NULL" },
        );
        let mut stmt = legacy.prepare(&sql)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, String>(12)?,
                    r.get::<_, Option<String>>(13)?,
                    r.get::<_, String>(14)?,
                    r.get::<_, String>(15)?,
                    r.get::<_, String>(16)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut insert = tx.prepare_cached(
            "INSERT OR IGNORE INTO packages(id, creator, name, version, file_path, size_bytes, license_type, description, credits, instructions, promotional_link, meta_json, resource_types, file_created_time, scan_time, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        )?;
        for row in rows {
            if path_belongs_to_root(&row.4, root_keys) || matched_package_ids.contains(&row.0) {
                migrated_package_ids.insert(row.0.clone());
                insert.execute(params![
                    row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8, row.9, row.10,
                    row.11, row.12, row.13, row.14, row.15, row.16
                ])?;
            }
        }
    }

    if !migrated_package_ids.is_empty() {
        if table_exists(&legacy, "contents")? {
            let has_hash = column_exists(&legacy, "contents", "file_hash")?;
            let sql = format!(
                "SELECT package_id, file_path, resource_type, size_bytes, {} FROM contents",
                if has_hash { "file_hash" } else { "NULL" }
            );
            let mut stmt = legacy.prepare(&sql)?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, Option<String>>(4)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut insert = tx.prepare_cached(
                "INSERT INTO contents(package_id, file_path, resource_type, size_bytes, file_hash) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (pkg_id, fp, rtype, size, hash) in rows {
                if migrated_package_ids.contains(&pkg_id) {
                    insert.execute(params![pkg_id, fp, rtype, size, hash])?;
                }
            }
        }

        if table_exists(&legacy, "dependencies")? {
            let mut stmt = legacy.prepare(
                "SELECT package_id, depends_on_id, required_version FROM dependencies",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO dependencies(package_id, depends_on_id, required_version) VALUES (?1, ?2, ?3)",
            )?;
            for (pkg_id, dep_id, req_ver) in rows {
                if migrated_package_ids.contains(&pkg_id) {
                    insert.execute(params![pkg_id, dep_id, req_ver])?;
                }
            }
        }

        if table_exists(&legacy, "scene_references")? {
            let mut stmt = legacy.prepare(
                "SELECT scene_package_id, scene_file_path, referenced_package_id, referenced_file_path FROM scene_references",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut insert = tx.prepare_cached(
                "INSERT INTO scene_references(scene_package_id, scene_file_path, referenced_package_id, referenced_file_path) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (scene_pkg, scene_path, ref_pkg, ref_path) in rows {
                if migrated_package_ids.contains(&scene_pkg) {
                    insert.execute(params![scene_pkg, scene_path, ref_pkg, ref_path])?;
                }
            }
        }

        if table_exists(&legacy, "package_tags")? {
            let mut stmt =
                legacy.prepare("SELECT package_id, tag, created_at FROM package_tags")?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO package_tags(package_id, tag, created_at) VALUES (?1, ?2, ?3)",
            )?;
            for (pkg_id, tag, created_at) in rows {
                if migrated_package_ids.contains(&pkg_id) {
                    insert.execute(params![pkg_id, tag, created_at])?;
                }
            }
        }
    }

    // 7. Migration log & legacy trash belonging to this instance
    if table_exists(&legacy, "resource_migration_log")? {
        let has_mtime = column_exists(&legacy, "resource_migration_log", "file_modified_time")?;
        let sql = format!(
            "SELECT task_id, package_id, source_path, destination_path, action, size_bytes, status, error, created_at, completed_at, rolled_back_at, {} FROM resource_migration_log",
            if has_mtime { "file_modified_time" } else { "NULL" }
        );
        let mut stmt = legacy.prepare(&sql)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, Option<String>>(10)?,
                    r.get::<_, Option<String>>(11)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO resource_migration_log(task_id, package_id, source_path, destination_path, action, size_bytes, status, error, created_at, completed_at, rolled_back_at, file_modified_time)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?;
        for row in rows {
            if path_belongs_to_root(&row.2, root_keys) || path_belongs_to_root(&row.3, root_keys) {
                insert.execute(params![
                    row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8, row.9, row.10,
                    row.11
                ])?;
            }
        }
    }

    if table_exists(&legacy, "cleanup_trash")? {
        let mut stmt = legacy.prepare(
            "SELECT package_id, original_path, trash_path, size_bytes, created_at, restored_at FROM cleanup_trash",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut insert = tx.prepare_cached(
            "INSERT INTO cleanup_trash(package_id, original_path, trash_path, size_bytes, created_at, restored_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for (pkg_id, orig, trash, size, created, restored) in rows {
            if path_belongs_to_root(&orig, root_keys) || path_belongs_to_root(&trash, root_keys) {
                insert.execute(params![pkg_id, orig, trash, size, created, restored])?;
            }
        }
    }

    if !foreign_physical_found && !migrated_package_ids.is_empty() {
        if table_exists(&legacy, "on_demand_plans")? {
            let mut stmt = legacy.prepare(
                "SELECT id, name, package_ids, created_at, updated_at FROM on_demand_plans",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO on_demand_plans(id, name, package_ids, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (id, name, pkg_ids, created, updated) in rows {
                insert.execute(params![id, name, pkg_ids, created, updated])?;
            }
        }
        if table_exists(&legacy, "on_demand_state")? {
            let mut stmt = legacy.prepare("SELECT key, value FROM on_demand_state")?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut insert = tx.prepare_cached(
                "INSERT OR IGNORE INTO on_demand_state(key, value) VALUES (?1, ?2)",
            )?;
            for (k, v) in rows {
                insert.execute(params![k, v])?;
            }
        }
    }

        Ok(())
    })?;

    tx.execute(
        "INSERT OR IGNORE INTO migration_log (version, description) VALUES (?1, 'Legacy multi-instance migration completed')",
        [LEGACY_INSTANCE_MIGRATION_VERSION],
    )?;

    tx.commit()?;
    Ok(())
}

/// Initialize the database with the default app data path.
pub fn init_db(app_data_dir: &Path) -> Result<Database, AppError> {
    let db_path = app_data_dir.join("vamlibrary.db");
    Database::new(&db_path)
}

/// Initialize the application database scoped to the currently active VAM instance.
pub fn init_db_for_instance(
    app_data_dir: &Path,
    active_vam_root: Option<&str>,
) -> Result<Database, AppError> {
    Database::new_for_instance(app_data_dir, active_vam_root)
}

#[cfg(test)]
mod multi_instance_tests {
    use super::*;
    use crate::services::resource_files::tests::TestDir;

    fn insert_pkg(conn: &Connection, id: &str, file_path: &str, tag: Option<&str>) {
        conn.execute(
            "INSERT INTO packages(id, creator, name, version, file_path, scan_time) VALUES (?1, 'Auth', ?1, 1, ?2, '2026-01-01T00:00:00Z')",
            params![id, file_path],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO physical_packages(file_path, package_id, size_bytes, scan_time) VALUES (?1, ?2, 100, '2026-01-01T00:00:00Z')",
            params![file_path, id],
        )
        .unwrap();
        if let Some(tag) = tag {
            conn.execute(
                "INSERT INTO package_tags(package_id, tag) VALUES (?1, ?2)",
                params![id, tag],
            )
            .unwrap();
        }
    }

    #[test]
    fn switching_instances_isolates_packages_tags_and_dependency_cache() {
        let dir = TestDir::new();
        let data = dir.0.join("app_data");
        let inst_a = dir.0.join("VaM_A");
        let inst_b = dir.0.join("VaM_B");
        std::fs::create_dir_all(inst_a.join("AddonPackages")).unwrap();
        std::fs::create_dir_all(inst_b.join("AddonPackages")).unwrap();

        let db = init_db_for_instance(&data, Some(inst_a.to_str().unwrap())).unwrap();
        let pkg_a_path = inst_a.join("AddonPackages/Auth.OnlyA.1.var");
        db.with_conn(|c| {
            insert_pkg(c, "Auth.OnlyA.1", pkg_a_path.to_str().unwrap(), Some("favA"));
            c.execute(
                "INSERT INTO dependencies(package_id, depends_on_id) VALUES ('Auth.OnlyA.1', 'Missing.InA.1')",
                [],
            )?;
            Ok(())
        })
        .unwrap();

        // Populate dependency cache for instance A
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let missing_a = runtime
            .block_on(crate::services::dependency_analysis::get(&db))
            .unwrap();
        assert_eq!(missing_a.missing.len(), 1);
        assert_eq!(missing_a.missing[0].depends_on_id, "Missing.InA.1");

        // Switch to instance B: must start clean and not expose A's packages or cache
        assert!(db.switch_instance(Some(inst_b.to_str().unwrap())).unwrap());
        let count_b: i64 = db
            .with_conn(|c| Ok(c.query_row("SELECT COUNT(*) FROM packages", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(count_b, 0);
        let missing_b = runtime
            .block_on(crate::services::dependency_analysis::get(&db))
            .unwrap();
        assert!(missing_b.missing.is_empty());

        let pkg_b_path = inst_b.join("AddonPackages/Auth.OnlyB.1.var");
        db.with_conn(|c| {
            insert_pkg(c, "Auth.OnlyB.1", pkg_b_path.to_str().unwrap(), Some("favB"));
            Ok(())
        })
        .unwrap();

        // Switch back to instance A: A's packages and tags are completely intact
        assert!(db.switch_instance(Some(inst_a.to_str().unwrap())).unwrap());
        let (ids_a, tags_a): (Vec<String>, Vec<String>) = db
            .with_conn(|c| {
                let mut s1 = c.prepare("SELECT id FROM packages")?;
                let ids = s1
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let mut s2 = c.prepare("SELECT tag FROM package_tags")?;
                let tags = s2
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((ids, tags))
            })
            .unwrap();
        assert_eq!(ids_a, vec!["Auth.OnlyA.1"]);
        assert_eq!(tags_a, vec!["favA"]);
    }

    #[test]
    fn read_pool_supports_concurrent_reads_and_resets_cleanly_on_instance_switch() {
        let dir = TestDir::new();
        let data = dir.0.join("app_data");
        let inst_a = dir.0.join("VaM_ReadA");
        let inst_b = dir.0.join("VaM_ReadB");
        std::fs::create_dir_all(inst_a.join("AddonPackages")).unwrap();
        std::fs::create_dir_all(inst_b.join("AddonPackages")).unwrap();

        let db = init_db_for_instance(&data, Some(inst_a.to_str().unwrap())).unwrap();
        db.with_conn(|c| {
            insert_pkg(
                c,
                "Auth.ReadA.1",
                inst_a.join("AddonPackages/Auth.ReadA.1.var").to_str().unwrap(),
                Some("tagReadA"),
            );
            Ok(())
        })
        .unwrap();

        // 持有写锁的同时验证只读连接池仍能真正并发读取，且强制 query_only 拒绝写操作
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let db_writer = db.clone();
        let b_writer = Arc::clone(&barrier);
        let writer_handle = std::thread::spawn(move || {
            db_writer
                .with_conn(|_w| {
                    b_writer.wait();
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    Ok(())
                })
                .unwrap();
        });
        let db_reader = db.clone();
        let reader_handle = std::thread::spawn(move || {
            barrier.wait();
            let count: i64 = db_reader
                .with_read_conn(|r| {
                    // 只读连接禁止写操作
                    assert!(r.execute("DELETE FROM packages", []).is_err());
                    Ok(r.query_row("SELECT COUNT(*) FROM packages", [], |row| row.get(0))?)
                })
                .unwrap();
            assert_eq!(count, 1);
        });
        writer_handle.join().unwrap();
        reader_handle.join().unwrap();

        let (gen_before, idle_before) = db.read_pool.pool_stats();
        assert!(idle_before >= 1, "read connection should be pooled after checkout");

        // 切换到实例 B 后，只读池 generation 递增、旧空闲句柄被全部关闭清空，且读到的必须是实例 B 的隔离数据
        assert!(db.switch_instance(Some(inst_b.to_str().unwrap())).unwrap());
        let (gen_after, idle_after) = db.read_pool.pool_stats();
        assert_eq!(gen_after, gen_before + 1);
        assert_eq!(idle_after, 0, "old instance idle read handles must be drained on switch");

        let count_b: i64 = db
            .with_read_conn(|r| Ok(r.query_row("SELECT COUNT(*) FROM packages", [], |row| row.get(0))?))
            .unwrap();
        assert_eq!(count_b, 0, "read pool must never leak instance A rows into instance B");
    }

    #[test]
    fn legacy_database_migrates_only_matching_instance_records_and_global_policy() {
        let dir = TestDir::new();
        let data = dir.0.join("app_data");
        let inst_a = dir.0.join("VaM_A");
        let inst_b = dir.0.join("VaM_B");
        std::fs::create_dir_all(inst_a.join("AddonPackages")).unwrap();
        std::fs::create_dir_all(inst_b.join("AddonPackages")).unwrap();

        // Populate legacy single-file vamlibrary.db with mixed records
        let legacy = init_db(&data).unwrap();
        let key_a = instance_key(inst_a.to_str().unwrap()).unwrap();
        let key_b = instance_key(inst_b.to_str().unwrap()).unwrap();
        let pkg_a = inst_a.join("AddonPackages/Auth.A.1.var");
        let pkg_b = inst_b.join("AddonPackages/Auth.B.1.var");
        legacy
            .with_conn(|c| {
                insert_pkg(c, "Auth.A.1", pkg_a.to_str().unwrap(), Some("tagA"));
                insert_pkg(c, "Auth.B.1", pkg_b.to_str().unwrap(), Some("tagB"));
                c.execute(
                    "UPDATE cleanup_policy SET retention_days=45, auto_purge=1, background_index=0 WHERE id=1",
                    [],
                )?;
                c.execute(
                    "INSERT INTO cleanup_marks(library_key, package_id, pending, protected) VALUES (?1, 'auth.a.1', 0, 1)",
                    [&key_a],
                )?;
                c.execute(
                    "INSERT INTO cleanup_marks(library_key, package_id, pending, protected) VALUES (?1, 'auth.b.1', 1, 0)",
                    [&key_b],
                )?;
                c.execute(
                    "INSERT INTO game_content_names(vam_root, resource_key, name) VALUES (?1, 'scene:a', 'Alias A')",
                    [inst_a.to_str().unwrap()],
                )?;
                c.execute(
                    "INSERT INTO game_content_names(vam_root, resource_key, name) VALUES (?1, 'scene:b', 'Alias B')",
                    [inst_b.to_str().unwrap()],
                )?;
                Ok(())
            })
            .unwrap();
        drop(legacy);

        // Open instance A: only A's records + global policy migrated
        let db = init_db_for_instance(&data, Some(inst_a.to_str().unwrap())).unwrap();
        db.with_conn(|c| {
            let pkgs: Vec<String> = c
                .prepare("SELECT id FROM packages")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            assert_eq!(pkgs, vec!["Auth.A.1"]);
            let marks: Vec<String> = c
                .prepare("SELECT package_id FROM cleanup_marks")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            assert_eq!(marks, vec!["auth.a.1"]);
            let aliases: Vec<String> = c
                .prepare("SELECT name FROM game_content_names")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            assert_eq!(aliases, vec!["Alias A"]);
            let policy: (i64, i64, i64) = c.query_row(
                "SELECT retention_days, auto_purge, background_index FROM cleanup_policy WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            assert_eq!(policy, (45, 1, 0));
            Ok(())
        })
        .unwrap();

        // Switch to instance B: only B's records + global policy migrated
        assert!(db.switch_instance(Some(inst_b.to_str().unwrap())).unwrap());
        db.with_conn(|c| {
            let pkgs: Vec<String> = c
                .prepare("SELECT id FROM packages")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            assert_eq!(pkgs, vec!["Auth.B.1"]);
            let aliases: Vec<String> = c
                .prepare("SELECT name FROM game_content_names")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            assert_eq!(aliases, vec!["Alias B"]);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn interrupted_empty_instance_db_retries_legacy_migration_and_clears_stay_empty() {
        let dir = TestDir::new();
        let data = dir.0.join("app_data");
        let inst = dir.0.join("VaM_Main");
        std::fs::create_dir_all(inst.join("AddonPackages")).unwrap();
        let inst_str = inst.to_str().unwrap();

        // 1. 构造旧版 vamlibrary.db，包含包、场景内容、标签和清理保护标记
        let legacy = Database::new(&data.join("vamlibrary.db")).unwrap();
        let pkg_path = inst.join("AddonPackages/Creator.Recovered.1.var");
        let lib_key = normalize_root_key(&inst.join("AddonPackages").to_string_lossy());
        legacy
            .with_conn(|c| {
                insert_pkg(c, "Creator.Recovered.1", pkg_path.to_str().unwrap(), Some("KeepMe"));
                c.execute(
                    "INSERT INTO contents(package_id, file_path, resource_type, size_bytes) VALUES ('Creator.Recovered.1', 'Saves/scene/MidnightStage.json', 'scene', 512)",
                    [],
                )?;
                c.execute(
                    "INSERT INTO cleanup_marks(library_key, package_id, pending, protected) VALUES (?1, 'creator.recovered.1', 0, 1)",
                    [&lib_key],
                )?;
                Ok(())
            })
            .unwrap();
        drop(legacy);

        // 2. 模拟上次首次迁移卡死被强退后残留的空实例库（存在文件，但 packages=0 且无 version=2 标记）
        let key = instance_key(inst_str).unwrap();
        let interrupted_db_path = instance_db_path(&data, Some(&key));
        let empty_conn = open_connection(&interrupted_db_path).unwrap();
        drop(empty_conn);

        // 3. 重新初始化实例库应自动补迁旧库全部数据并构建对齐 rowid 的 FTS5 索引
        let db = init_db_for_instance(&data, Some(inst_str)).unwrap();
        db.with_read_conn(|c| {
            let pkg_count: i64 = c.query_row("SELECT COUNT(*) FROM packages", [], |r| r.get(0))?;
            assert_eq!(pkg_count, 1);
            let mark_count: i64 = c.query_row("SELECT COUNT(*) FROM cleanup_marks", [], |r| r.get(0))?;
            assert_eq!(mark_count, 1);
            let fts_hits: i64 = c.query_row(
                "SELECT COUNT(*) FROM packages p WHERE p.rowid IN (SELECT rowid FROM packages_fts WHERE packages_fts MATCH 'MidnightStage*')",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(fts_hits, 1);
            let has_v2: bool = c.query_row(
                "SELECT EXISTS(SELECT 1 FROM migration_log WHERE version = ?1)",
                [LEGACY_INSTANCE_MIGRATION_VERSION],
                |r| r.get(0),
            )?;
            assert!(has_v2);
            Ok(())
        })
        .unwrap();

        // 4. 模拟用户主动清空当前实例数据库（保留 migration_log version=2），再次启动不应错误迁回旧库
        db.with_conn(|c| {
            c.execute_batch(
                "UPDATE fts_sync_control SET paused = 1 WHERE id = 1;
                 DELETE FROM physical_packages;
                 DELETE FROM contents;
                 DELETE FROM package_tags;
                 DELETE FROM packages;
                 DELETE FROM packages_fts;
                 UPDATE fts_sync_control SET paused = 0 WHERE id = 1;",
            )?;
            Ok(())
        })
        .unwrap();
        drop(db);

        let reopened = init_db_for_instance(&data, Some(inst_str)).unwrap();
        reopened
            .with_read_conn(|c| {
                let pkg_count: i64 = c.query_row("SELECT COUNT(*) FROM packages", [], |r| r.get(0))?;
                assert_eq!(pkg_count, 0, "用户主动清空后重启不应再次从旧库迁回");
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn bulk_contents_indexing_and_migration_stay_fast_with_aligned_fts_rowids() {
        let dir = TestDir::new();
        let db = Database::new(&dir.0.join("bulk.db")).unwrap();
        let start = std::time::Instant::now();

        // 构造 60 个包 × 60 个场景/预设内容（共 3,600 行）批量写入
        db.with_conn(|c| {
            let tx = c.unchecked_transaction()?;
            schema::with_fts_paused_rebuild_all(&tx, || {
                for idx in 0..60 {
                    let pkg = crate::models::var_package::VarPackage {
                        id: format!("Author{idx}.Pack{idx}.1"),
                        creator: format!("Author{idx}"),
                        name: format!("Pack{idx}"),
                        version: 1,
                        file_path: format!("E:/VaM/AddonPackages/Author{idx}.Pack{idx}.1.var"),
                        size_bytes: 1024,
                        meta: None,
                        resource_types: vec!["scene".into(), "appearance".into()],
                        contents: (0..60)
                            .map(|j| {
                                (
                                    if j % 2 == 0 {
                                        format!("Saves/scene/Stage_{idx}_{j}.json")
                                    } else {
                                        format!("Custom/Atom/Person/Appearance/Preset_Look_{idx}_{j}.vap")
                                    },
                                    128,
                                )
                            })
                            .collect(),
                        created_time: "2026-01-01T00:00:00Z".into(),
                        modified_time: "2026-01-01T00:00:00Z".into(),
                        scan_time: "2026-01-01T00:00:00Z".into(),
                    };
                    crate::services::resource_files::index_parsed_package(&tx, &pkg)?;
                }
                Ok(())
            })?;
            tx.commit()?;
            Ok(())
        })
        .unwrap();

        let elapsed = start.elapsed();
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "批量写入 3,600 行内容并构建 FTS5 耗时异常: {:?}",
            elapsed
        );

        // 单包覆盖更新（不经过外层 paused），验证单包刷新与 rowid 对齐
        db.with_conn(|c| {
            let updated = crate::models::var_package::VarPackage {
                id: "Author59.Pack59.1".into(),
                creator: "Author59".into(),
                name: "Pack59".into(),
                version: 1,
                file_path: "E:/VaM/AddonPackages/Author59.Pack59.1.var".into(),
                size_bytes: 2048,
                meta: None,
                resource_types: vec!["scene".into()],
                contents: vec![("Saves/scene/RenamedFinale.json".into(), 256)],
                created_time: "2026-01-01T00:00:00Z".into(),
                modified_time: "2026-01-02T00:00:00Z".into(),
                scan_time: "2026-01-01T00:00:00Z".into(),
            };
            crate::services::resource_files::index_parsed_package(c, &updated)?;
            Ok(())
        })
        .unwrap();

        db.with_read_conn(|c| {
            let mismatches: i64 = c.query_row(
                "SELECT COUNT(*) FROM packages p LEFT JOIN packages_fts f ON f.rowid = p.rowid WHERE f.rowid IS NULL",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(mismatches, 0, "packages_fts.rowid 必须与 packages.rowid 严格一致");
            let hit_new: i64 = c.query_row(
                "SELECT COUNT(*) FROM packages p WHERE p.rowid IN (SELECT rowid FROM packages_fts WHERE packages_fts MATCH 'RenamedFinale*')",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(hit_new, 1);
            let hit_old: i64 = c.query_row(
                "SELECT COUNT(*) FROM packages p WHERE p.rowid IN (SELECT rowid FROM packages_fts WHERE packages_fts MATCH 'Stage_59_0*')",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(hit_old, 0);
            Ok(())
        })
        .unwrap();
    }
}

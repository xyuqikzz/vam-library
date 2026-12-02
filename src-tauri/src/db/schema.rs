use rusqlite::Connection;

use crate::errors::AppError;

/// SQL for creating the packages table
const CREATE_PACKAGES_TABLE: &str = "
CREATE TABLE IF NOT EXISTS packages (
    id              TEXT PRIMARY KEY,
    creator         TEXT NOT NULL,
    name            TEXT NOT NULL,
    version         INTEGER NOT NULL,
    file_path       TEXT NOT NULL UNIQUE,
    size_bytes      INTEGER NOT NULL DEFAULT 0,
    license_type    TEXT NOT NULL DEFAULT '',
    description     TEXT,
    credits         TEXT,
    instructions    TEXT,
    promotional_link TEXT,
    meta_json       TEXT,
    resource_types  TEXT NOT NULL DEFAULT '[]',
    file_created_time TEXT,
    scan_time       TEXT NOT NULL,
    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at      TEXT NOT NULL DEFAULT (datetime('now'))
);
";

/// SQL for creating the contents table (files inside .var packages)
const CREATE_CONTENTS_TABLE: &str = "
CREATE TABLE IF NOT EXISTS contents (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    package_id      TEXT NOT NULL,
    file_path       TEXT NOT NULL,
    resource_type   TEXT NOT NULL DEFAULT 'other',
    size_bytes      INTEGER NOT NULL DEFAULT 0,
    file_hash       TEXT,
    FOREIGN KEY (package_id) REFERENCES packages(id) ON DELETE CASCADE
);
";

/// SQL for creating the dependencies table
const CREATE_DEPENDENCIES_TABLE: &str = "
CREATE TABLE IF NOT EXISTS dependencies (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    package_id      TEXT NOT NULL,
    depends_on_id   TEXT NOT NULL,
    required_version TEXT NOT NULL DEFAULT 'latest',
    FOREIGN KEY (package_id) REFERENCES packages(id) ON DELETE CASCADE,
    UNIQUE(package_id, depends_on_id)
);
";

/// SQL for creating the scene_references table
const CREATE_SCENE_REFERENCES_TABLE: &str = "
CREATE TABLE IF NOT EXISTS scene_references (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    scene_package_id TEXT NOT NULL,
    scene_file_path TEXT NOT NULL,
    referenced_package_id TEXT NOT NULL,
    referenced_file_path  TEXT NOT NULL,
    FOREIGN KEY (scene_package_id) REFERENCES packages(id) ON DELETE CASCADE
);
";

/// SQL for creating the migration_log table
const CREATE_MIGRATION_LOG_TABLE: &str = "
CREATE TABLE IF NOT EXISTS migration_log (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    version         INTEGER NOT NULL UNIQUE,
    description     TEXT NOT NULL,
    applied_at      TEXT NOT NULL DEFAULT (datetime('now'))
);
";

const CREATE_RESOURCE_MIGRATION_LOG_TABLE: &str = "
CREATE TABLE IF NOT EXISTS resource_migration_log (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id         TEXT NOT NULL,
    package_id      TEXT NOT NULL,
    source_path     TEXT NOT NULL,
    destination_path TEXT NOT NULL,
    action          TEXT NOT NULL,
    size_bytes      INTEGER NOT NULL DEFAULT 0,
    status          TEXT NOT NULL,
    error           TEXT,
    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
    completed_at    TEXT,
    rolled_back_at  TEXT
);
";

const CREATE_CLEANUP_TRASH_TABLE: &str = "
CREATE TABLE IF NOT EXISTS cleanup_trash (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    package_id      TEXT NOT NULL,
    original_path   TEXT NOT NULL,
    trash_path      TEXT NOT NULL,
    size_bytes      INTEGER NOT NULL DEFAULT 0,
    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
    restored_at     TEXT
);
";

const CREATE_PACKAGE_TAGS_TABLE: &str = "
CREATE TABLE IF NOT EXISTS package_tags (
    package_id      TEXT NOT NULL,
    tag             TEXT NOT NULL,
    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (package_id, tag),
    FOREIGN KEY (package_id) REFERENCES packages(id) ON DELETE CASCADE
);
";

/// SQL for creating the physical_packages table
const CREATE_PHYSICAL_PACKAGES_TABLE: &str = "
CREATE TABLE IF NOT EXISTS physical_packages (
    file_path       TEXT PRIMARY KEY,
    package_id      TEXT NOT NULL,
    size_bytes      INTEGER NOT NULL DEFAULT 0,
    modified_time   TEXT,
    file_md5        TEXT,
    scan_time       TEXT NOT NULL,
    scan_status     TEXT NOT NULL DEFAULT 'ok',
    last_error      TEXT
);
";

const CREATE_ON_DEMAND_PLANS_TABLE: &str = "
CREATE TABLE IF NOT EXISTS on_demand_plans (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    package_ids     TEXT NOT NULL DEFAULT '[]',
    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at      TEXT NOT NULL DEFAULT (datetime('now'))
);
";

const CREATE_ON_DEMAND_STATE_TABLE: &str = "
CREATE TABLE IF NOT EXISTS on_demand_state (
    key             TEXT PRIMARY KEY,
    value           TEXT NOT NULL
);
";

const CREATE_HUB_UPDATE_IGNORES_TABLE: &str = "
CREATE TABLE IF NOT EXISTS hub_update_ignores (
    package_key     TEXT NOT NULL,
    ignored_version INTEGER NOT NULL DEFAULT 0,
    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (package_key, ignored_version)
);
";

const CREATE_SCENE_PROFILES_TABLE: &str = "
CREATE TABLE IF NOT EXISTS scene_profiles (
    id              TEXT PRIMARY KEY,
    name            TEXT NOT NULL,
    description     TEXT NOT NULL DEFAULT '',
    package_ids     TEXT NOT NULL DEFAULT '[]',
    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at      TEXT NOT NULL DEFAULT (datetime('now'))
);
";

const CREATE_PROFILE_STATE_TABLE: &str = "
CREATE TABLE IF NOT EXISTS profile_state (
    key             TEXT PRIMARY KEY,
    value           TEXT NOT NULL
);
";

/// FTS5 同步控制表（单行开关）：批量扫描/迁移/单包内容写入期间临时暂停逐行触发器，结束后统一刷新。
const CREATE_FTS_SYNC_CONTROL_TABLE: &str = "
CREATE TABLE IF NOT EXISTS fts_sync_control (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    paused  INTEGER NOT NULL DEFAULT 0
);
INSERT OR IGNORE INTO fts_sync_control (id, paused) VALUES (1, 0);
";

/// SQLite FTS5 全文检索虚表：以 packages.rowid 作为 docid 主键，索引包 ID、作者、包名、描述、标签、包内场景名与预设名。
const CREATE_PACKAGES_FTS_TABLE: &str = "
CREATE VIRTUAL TABLE IF NOT EXISTS packages_fts USING fts5(
    package_id UNINDEXED,
    search_id,
    creator,
    name,
    description,
    tags,
    scene_names,
    preset_names,
    tokenize = 'unicode61 remove_diacritics 2'
);
";

/// 清理旧版按 UNINDEXED package_id 全表扫描删除的 FTS5 触发器。
const DROP_PACKAGES_FTS_TRIGGERS: &str = "
DROP TRIGGER IF EXISTS trg_packages_fts_ai;
DROP TRIGGER IF EXISTS trg_packages_fts_au;
DROP TRIGGER IF EXISTS trg_packages_fts_ad;
DROP TRIGGER IF EXISTS trg_package_tags_fts_ai;
DROP TRIGGER IF EXISTS trg_package_tags_fts_ad;
DROP TRIGGER IF EXISTS trg_contents_fts_ai;
DROP TRIGGER IF EXISTS trg_contents_fts_ad;
";

/// 新版 FTS5 同步触发器：全部按 packages.rowid 走 O(log N) 主键定位，并在 fts_sync_control.paused = 1 时跳过逐行重写。
const CREATE_PACKAGES_FTS_TRIGGERS: &str = "
CREATE TRIGGER IF NOT EXISTS trg_packages_fts_ai
AFTER INSERT ON packages
WHEN (SELECT paused FROM fts_sync_control WHERE id = 1) = 0
BEGIN
    DELETE FROM packages_fts WHERE rowid = NEW.rowid;
    INSERT INTO packages_fts(rowid, package_id, search_id, creator, name, description, tags, scene_names, preset_names)
    SELECT
        p.rowid,
        p.id,
        replace(p.id, '.', ' '),
        p.creator,
        p.name,
        COALESCE(p.description, ''),
        COALESCE((SELECT GROUP_CONCAT(pt.tag, ' ') FROM package_tags pt WHERE pt.package_id = p.id), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type = 'scene'), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type IN ('appearance', 'clothing', 'hair', 'morph', 'plugin') AND (lower(c.file_path) LIKE '%.vap' OR lower(c.file_path) LIKE '%.vaj' OR lower(c.file_path) LIKE '%.json')), '')
    FROM packages p
    WHERE p.rowid = NEW.rowid;
END;

CREATE TRIGGER IF NOT EXISTS trg_packages_fts_au
AFTER UPDATE OF creator, name, description ON packages
WHEN (SELECT paused FROM fts_sync_control WHERE id = 1) = 0
BEGIN
    DELETE FROM packages_fts WHERE rowid = OLD.rowid;
    INSERT INTO packages_fts(rowid, package_id, search_id, creator, name, description, tags, scene_names, preset_names)
    SELECT
        p.rowid,
        p.id,
        replace(p.id, '.', ' '),
        p.creator,
        p.name,
        COALESCE(p.description, ''),
        COALESCE((SELECT GROUP_CONCAT(pt.tag, ' ') FROM package_tags pt WHERE pt.package_id = p.id), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type = 'scene'), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type IN ('appearance', 'clothing', 'hair', 'morph', 'plugin') AND (lower(c.file_path) LIKE '%.vap' OR lower(c.file_path) LIKE '%.vaj' OR lower(c.file_path) LIKE '%.json')), '')
    FROM packages p
    WHERE p.rowid = NEW.rowid;
END;

CREATE TRIGGER IF NOT EXISTS trg_packages_fts_ad
AFTER DELETE ON packages
WHEN (SELECT paused FROM fts_sync_control WHERE id = 1) = 0
BEGIN
    DELETE FROM packages_fts WHERE rowid = OLD.rowid;
END;

CREATE TRIGGER IF NOT EXISTS trg_package_tags_fts_ai
AFTER INSERT ON package_tags
WHEN (SELECT paused FROM fts_sync_control WHERE id = 1) = 0
BEGIN
    DELETE FROM packages_fts WHERE rowid = (SELECT rowid FROM packages WHERE id = NEW.package_id);
    INSERT INTO packages_fts(rowid, package_id, search_id, creator, name, description, tags, scene_names, preset_names)
    SELECT
        p.rowid,
        p.id,
        replace(p.id, '.', ' '),
        p.creator,
        p.name,
        COALESCE(p.description, ''),
        COALESCE((SELECT GROUP_CONCAT(pt.tag, ' ') FROM package_tags pt WHERE pt.package_id = p.id), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type = 'scene'), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type IN ('appearance', 'clothing', 'hair', 'morph', 'plugin') AND (lower(c.file_path) LIKE '%.vap' OR lower(c.file_path) LIKE '%.vaj' OR lower(c.file_path) LIKE '%.json')), '')
    FROM packages p
    WHERE p.id = NEW.package_id;
END;

CREATE TRIGGER IF NOT EXISTS trg_package_tags_fts_ad
AFTER DELETE ON package_tags
WHEN (SELECT paused FROM fts_sync_control WHERE id = 1) = 0
 AND EXISTS (SELECT 1 FROM packages WHERE id = OLD.package_id)
BEGIN
    DELETE FROM packages_fts WHERE rowid = (SELECT rowid FROM packages WHERE id = OLD.package_id);
    INSERT INTO packages_fts(rowid, package_id, search_id, creator, name, description, tags, scene_names, preset_names)
    SELECT
        p.rowid,
        p.id,
        replace(p.id, '.', ' '),
        p.creator,
        p.name,
        COALESCE(p.description, ''),
        COALESCE((SELECT GROUP_CONCAT(pt.tag, ' ') FROM package_tags pt WHERE pt.package_id = p.id), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type = 'scene'), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type IN ('appearance', 'clothing', 'hair', 'morph', 'plugin') AND (lower(c.file_path) LIKE '%.vap' OR lower(c.file_path) LIKE '%.vaj' OR lower(c.file_path) LIKE '%.json')), '')
    FROM packages p
    WHERE p.id = OLD.package_id;
END;

CREATE TRIGGER IF NOT EXISTS trg_contents_fts_ai
AFTER INSERT ON contents
WHEN (SELECT paused FROM fts_sync_control WHERE id = 1) = 0
 AND (
    NEW.resource_type = 'scene'
    OR (NEW.resource_type IN ('appearance', 'clothing', 'hair', 'morph', 'plugin')
        AND (lower(NEW.file_path) LIKE '%.vap' OR lower(NEW.file_path) LIKE '%.vaj' OR lower(NEW.file_path) LIKE '%.json'))
 )
BEGIN
    DELETE FROM packages_fts WHERE rowid = (SELECT rowid FROM packages WHERE id = NEW.package_id);
    INSERT INTO packages_fts(rowid, package_id, search_id, creator, name, description, tags, scene_names, preset_names)
    SELECT
        p.rowid,
        p.id,
        replace(p.id, '.', ' '),
        p.creator,
        p.name,
        COALESCE(p.description, ''),
        COALESCE((SELECT GROUP_CONCAT(pt.tag, ' ') FROM package_tags pt WHERE pt.package_id = p.id), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type = 'scene'), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type IN ('appearance', 'clothing', 'hair', 'morph', 'plugin') AND (lower(c.file_path) LIKE '%.vap' OR lower(c.file_path) LIKE '%.vaj' OR lower(c.file_path) LIKE '%.json')), '')
    FROM packages p
    WHERE p.id = NEW.package_id;
END;

CREATE TRIGGER IF NOT EXISTS trg_contents_fts_ad
AFTER DELETE ON contents
WHEN (SELECT paused FROM fts_sync_control WHERE id = 1) = 0
 AND EXISTS (SELECT 1 FROM packages WHERE id = OLD.package_id)
 AND (
    OLD.resource_type = 'scene'
    OR (OLD.resource_type IN ('appearance', 'clothing', 'hair', 'morph', 'plugin')
        AND (lower(OLD.file_path) LIKE '%.vap' OR lower(OLD.file_path) LIKE '%.vaj' OR lower(OLD.file_path) LIKE '%.json'))
 )
BEGIN
    DELETE FROM packages_fts WHERE rowid = (SELECT rowid FROM packages WHERE id = OLD.package_id);
    INSERT INTO packages_fts(rowid, package_id, search_id, creator, name, description, tags, scene_names, preset_names)
    SELECT
        p.rowid,
        p.id,
        replace(p.id, '.', ' '),
        p.creator,
        p.name,
        COALESCE(p.description, ''),
        COALESCE((SELECT GROUP_CONCAT(pt.tag, ' ') FROM package_tags pt WHERE pt.package_id = p.id), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type = 'scene'), ''),
        COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type IN ('appearance', 'clothing', 'hair', 'morph', 'plugin') AND (lower(c.file_path) LIKE '%.vap' OR lower(c.file_path) LIKE '%.vaj' OR lower(c.file_path) LIKE '%.json')), '')
    FROM packages p
    WHERE p.id = OLD.package_id;
END;
";

/// FTS5 rowid 主键触发器与批量同步机制的迁移版本号。
const FTS_ROWID_TRIGGERS_MIGRATION_VERSION: i64 = 3;

/// Index creation statements for query performance
const CREATE_INDEXES: &str = "
CREATE INDEX IF NOT EXISTS idx_packages_creator ON packages(creator);
CREATE INDEX IF NOT EXISTS idx_packages_name ON packages(name);
CREATE INDEX IF NOT EXISTS idx_packages_scan_time ON packages(scan_time);
CREATE INDEX IF NOT EXISTS idx_contents_package_id ON contents(package_id);
CREATE INDEX IF NOT EXISTS idx_contents_resource_type ON contents(resource_type);
CREATE INDEX IF NOT EXISTS idx_contents_file_hash ON contents(file_hash);
CREATE INDEX IF NOT EXISTS idx_dependencies_package_id ON dependencies(package_id);
CREATE INDEX IF NOT EXISTS idx_dependencies_depends_on ON dependencies(depends_on_id);
CREATE INDEX IF NOT EXISTS idx_scene_refs_scene_pkg ON scene_references(scene_package_id);
CREATE INDEX IF NOT EXISTS idx_scene_refs_ref_pkg ON scene_references(referenced_package_id);
CREATE INDEX IF NOT EXISTS idx_phys_pkg_id ON physical_packages(package_id);
CREATE INDEX IF NOT EXISTS idx_phys_normalized_path ON physical_packages(lower(replace(file_path, '\\', '/')));
CREATE INDEX IF NOT EXISTS idx_packages_normalized_path ON packages(lower(replace(file_path, '\\', '/')));
CREATE INDEX IF NOT EXISTS idx_phys_pkg_md5 ON physical_packages(file_md5);
CREATE INDEX IF NOT EXISTS idx_on_demand_plans_updated ON on_demand_plans(updated_at);
CREATE INDEX IF NOT EXISTS idx_resource_migration_task ON resource_migration_log(task_id);
CREATE INDEX IF NOT EXISTS idx_cleanup_trash_restored ON cleanup_trash(restored_at);
CREATE INDEX IF NOT EXISTS idx_package_tags_tag ON package_tags(tag);
CREATE INDEX IF NOT EXISTS idx_hub_update_ignores_key ON hub_update_ignores(package_key);
";

/// Execute all CREATE TABLE and CREATE INDEX statements
pub fn create_tables(conn: &Connection) -> Result<(), AppError> {
    crate::services::resource_cleanup::init_schema(conn)?;
    conn.execute_batch("CREATE TABLE IF NOT EXISTS game_content_names (
        vam_root TEXT NOT NULL, resource_key TEXT NOT NULL, name TEXT NOT NULL,
        PRIMARY KEY (vam_root, resource_key)
    );")?;
    conn.execute_batch(CREATE_PACKAGES_TABLE)
        .map_err(|e| AppError::Database(format!("Failed to create packages table: {}", e)))?;
    ensure_column(conn, "packages", "enabled", "INTEGER NOT NULL DEFAULT 1")?;

    conn.execute_batch(CREATE_PHYSICAL_PACKAGES_TABLE)
        .map_err(|e| {
            AppError::Database(format!("Failed to create physical_packages table: {}", e))
        })?;
    ensure_column(conn, "physical_packages", "modified_time", "TEXT")?;
    ensure_column(
        conn,
        "physical_packages",
        "scan_status",
        "TEXT NOT NULL DEFAULT 'ok'",
    )?;
    ensure_column(conn, "physical_packages", "last_error", "TEXT")?;
    ensure_column(
        conn,
        "physical_packages",
        "enabled",
        "INTEGER NOT NULL DEFAULT 1",
    )?;

    conn.execute_batch(CREATE_CONTENTS_TABLE)
        .map_err(|e| AppError::Database(format!("Failed to create contents table: {}", e)))?;

    // Perform migration if database existed before and lacks the file_hash column
    let has_file_hash = {
        let mut stmt = conn.prepare("PRAGMA table_info(contents)").map_err(|e| {
            AppError::Database(format!("Failed to prepare table info query: {}", e))
        })?;
        let mut rows = stmt
            .query([])
            .map_err(|e| AppError::Database(format!("Failed to query table info: {}", e)))?;
        let mut found = false;
        while let Some(row) = rows
            .next()
            .map_err(|e| AppError::Database(format!("Failed to retrieve table info row: {}", e)))?
        {
            let col_name: String = row
                .get(1)
                .map_err(|e| AppError::Database(format!("Failed to read column name: {}", e)))?;
            if col_name == "file_hash" {
                found = true;
                break;
            }
        }
        found
    };

    if !has_file_hash {
        conn.execute("ALTER TABLE contents ADD COLUMN file_hash TEXT;", [])
            .map_err(|e| {
                AppError::Database(format!(
                    "Failed to add file_hash column to contents table: {}",
                    e
                ))
            })?;
    }

    let has_file_created_time = {
        let mut stmt = conn.prepare("PRAGMA table_info(packages)").map_err(|e| {
            AppError::Database(format!(
                "Failed to prepare packages table info query: {}",
                e
            ))
        })?;
        let mut rows = stmt.query([]).map_err(|e| {
            AppError::Database(format!("Failed to query packages table info: {}", e))
        })?;
        let mut found = false;
        while let Some(row) = rows.next().map_err(|e| {
            AppError::Database(format!("Failed to retrieve packages table info row: {}", e))
        })? {
            let col_name: String = row.get(1).map_err(|e| {
                AppError::Database(format!("Failed to read packages column name: {}", e))
            })?;
            if col_name == "file_created_time" {
                found = true;
                break;
            }
        }
        found
    };

    if !has_file_created_time {
        conn.execute(
            "ALTER TABLE packages ADD COLUMN file_created_time TEXT;",
            [],
        )
        .map_err(|e| {
            AppError::Database(format!(
                "Failed to add file_created_time column to packages table: {}",
                e
            ))
        })?;
    }

    conn.execute_batch(CREATE_DEPENDENCIES_TABLE)
        .map_err(|e| AppError::Database(format!("Failed to create dependencies table: {}", e)))?;

    conn.execute_batch(CREATE_SCENE_REFERENCES_TABLE)
        .map_err(|e| {
            AppError::Database(format!("Failed to create scene_references table: {}", e))
        })?;

    conn.execute_batch(CREATE_MIGRATION_LOG_TABLE)
        .map_err(|e| AppError::Database(format!("Failed to create migration_log table: {}", e)))?;

    conn.execute_batch(CREATE_RESOURCE_MIGRATION_LOG_TABLE)
        .map_err(|e| {
            AppError::Database(format!(
                "Failed to create resource_migration_log table: {}",
                e
            ))
        })?;

    ensure_column(conn, "resource_migration_log", "file_modified_time", "TEXT")?;

    conn.execute_batch(CREATE_CLEANUP_TRASH_TABLE)
        .map_err(|e| AppError::Database(format!("Failed to create cleanup_trash table: {}", e)))?;

    conn.execute_batch(CREATE_PACKAGE_TAGS_TABLE)
        .map_err(|e| AppError::Database(format!("Failed to create package_tags table: {}", e)))?;

    conn.execute_batch(CREATE_ON_DEMAND_PLANS_TABLE)
        .map_err(|e| {
            AppError::Database(format!("Failed to create on_demand_plans table: {}", e))
        })?;

    conn.execute_batch(CREATE_ON_DEMAND_STATE_TABLE)
        .map_err(|e| {
            AppError::Database(format!("Failed to create on_demand_state table: {}", e))
        })?;

    conn.execute_batch(CREATE_HUB_UPDATE_IGNORES_TABLE)
        .map_err(|e| {
            AppError::Database(format!("Failed to create hub_update_ignores table: {}", e))
        })?;

    conn.execute_batch(CREATE_SCENE_PROFILES_TABLE)
        .map_err(|e| {
            AppError::Database(format!("Failed to create scene_profiles table: {}", e))
        })?;

    conn.execute_batch(CREATE_PROFILE_STATE_TABLE)
        .map_err(|e| {
            AppError::Database(format!("Failed to create profile_state table: {}", e))
        })?;

    conn.execute_batch(CREATE_INDEXES)
        .map_err(|e| AppError::Database(format!("Failed to create indexes: {}", e)))?;

    conn.execute_batch(CREATE_FTS_SYNC_CONTROL_TABLE)
        .map_err(|e| AppError::Database(format!("Failed to create fts_sync_control table: {}", e)))?;

    conn.execute_batch(CREATE_PACKAGES_FTS_TABLE)
        .map_err(|e| AppError::Database(format!("Failed to create packages_fts table: {}", e)))?;

    let has_fts_v2: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM migration_log WHERE version = ?1)",
            [FTS_ROWID_TRIGGERS_MIGRATION_VERSION],
            |r| r.get(0),
        )
        .map_err(|e| AppError::Database(format!("Failed to inspect migration_log: {}", e)))?;

    if !has_fts_v2 {
        // 首次升级：先移除旧版按 UNINDEXED package_id 全表扫描删除的触发器，再安装 rowid 主键触发器并重建对齐 rowid
        conn.execute_batch(DROP_PACKAGES_FTS_TRIGGERS)
            .map_err(|e| AppError::Database(format!("Failed to drop legacy FTS5 triggers: {}", e)))?;
        conn.execute_batch(CREATE_PACKAGES_FTS_TRIGGERS)
            .map_err(|e| AppError::Database(format!("Failed to create FTS5 triggers: {}", e)))?;
        rebuild_all_packages_fts(conn)?;
        conn.execute(
            "INSERT OR IGNORE INTO migration_log (version, description) VALUES (?1, 'FTS5 rowid triggers and batch sync')",
            [FTS_ROWID_TRIGGERS_MIGRATION_VERSION],
        )
        .map_err(|e| AppError::Database(format!("Failed to record FTS5 migration: {}", e)))?;
    } else {
        conn.execute_batch(CREATE_PACKAGES_FTS_TRIGGERS)
            .map_err(|e| AppError::Database(format!("Failed to ensure FTS5 triggers: {}", e)))?;
        ensure_packages_fts_synced(conn)?;
    }

    crate::services::dependency_analysis::init_schema(conn)?;

    // Record initial migration if not already present
    conn.execute(
        "INSERT OR IGNORE INTO migration_log (version, description) VALUES (1, 'Initial schema')",
        [],
    )
    .map_err(|e| AppError::Database(format!("Failed to record migration: {}", e)))?;

    Ok(())
}

fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    definition: &str,
) -> Result<(), AppError> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({})", table))
        .map_err(|e| {
            AppError::Database(format!(
                "Failed to prepare {} table info query: {}",
                table, e
            ))
        })?;
    let mut rows = stmt
        .query([])
        .map_err(|e| AppError::Database(format!("Failed to query {} table info: {}", table, e)))?;

    while let Some(row) = rows.next().map_err(|e| {
        AppError::Database(format!(
            "Failed to retrieve {} table info row: {}",
            table, e
        ))
    })? {
        let col_name: String = row.get(1).map_err(|e| {
            AppError::Database(format!("Failed to read {} column name: {}", table, e))
        })?;
        if col_name == column {
            return Ok(());
        }
    }

    let sql = format!(
        "ALTER TABLE {} ADD COLUMN {} {};",
        table, column, definition
    );
    conn.execute(&sql, []).map_err(|e| {
        AppError::Database(format!(
            "Failed to add {} column to {} table: {}",
            column, table, e
        ))
    })?;
    Ok(())
}

/// 查询当前连接上 FTS5 逐行触发器是否处于暂停状态。
pub(crate) fn is_fts_paused(conn: &Connection) -> Result<bool, AppError> {
    let paused: i64 = conn.query_row(
        "SELECT paused FROM fts_sync_control WHERE id = 1",
        [],
        |r| r.get(0),
    )?;
    Ok(paused != 0)
}

/// 设置 FTS5 逐行触发器的暂停开关（仅在批量写库或单包多行写入期间使用）。
pub(crate) fn set_fts_paused(conn: &Connection, paused: bool) -> Result<(), AppError> {
    conn.execute(
        "UPDATE fts_sync_control SET paused = ?1 WHERE id = 1",
        [i64::from(paused)],
    )?;
    Ok(())
}

/// 按 packages.rowid 精准刷新单个资源包的 FTS5 索引行（O(log N) 主键定位）。
pub(crate) fn refresh_package_fts(conn: &Connection, package_id: &str) -> Result<(), AppError> {
    conn.prepare_cached(
        "DELETE FROM packages_fts WHERE rowid = (SELECT rowid FROM packages WHERE id = ?1)",
    )?
    .execute([package_id])?;
    conn.prepare_cached(
        "INSERT INTO packages_fts(rowid, package_id, search_id, creator, name, description, tags, scene_names, preset_names)
         SELECT
             p.rowid,
             p.id,
             replace(p.id, '.', ' '),
             p.creator,
             p.name,
             COALESCE(p.description, ''),
             COALESCE((SELECT GROUP_CONCAT(pt.tag, ' ') FROM package_tags pt WHERE pt.package_id = p.id), ''),
             COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type = 'scene'), ''),
             COALESCE((SELECT GROUP_CONCAT(replace(replace(c.file_path, '/', ' '), '_', ' '), ' ') FROM contents c WHERE c.package_id = p.id AND c.resource_type IN ('appearance', 'clothing', 'hair', 'morph', 'plugin') AND (lower(c.file_path) LIKE '%.vap' OR lower(c.file_path) LIKE '%.vaj' OR lower(c.file_path) LIKE '%.json')), '')
         FROM packages p
         WHERE p.id = ?1",
    )?
    .execute([package_id])?;
    Ok(())
}

/// 使用单条 CTE 聚合 SQL 一次性重建全库 `packages_fts`，保证 rowid 与 packages.rowid 严格一致。
pub(crate) fn rebuild_all_packages_fts(conn: &Connection) -> Result<(), AppError> {
    conn.execute("DELETE FROM packages_fts", [])?;
    conn.execute(
        "WITH tag_agg AS (
             SELECT package_id, GROUP_CONCAT(tag, ' ') AS tags
             FROM package_tags
             GROUP BY package_id
         ),
         content_agg AS (
             SELECT
                 package_id,
                 GROUP_CONCAT(
                     CASE WHEN resource_type = 'scene'
                          THEN replace(replace(file_path, '/', ' '), '_', ' ')
                     END,
                     ' '
                 ) AS scene_names,
                 GROUP_CONCAT(
                     CASE WHEN resource_type IN ('appearance', 'clothing', 'hair', 'morph', 'plugin')
                           AND (lower(file_path) LIKE '%.vap' OR lower(file_path) LIKE '%.vaj' OR lower(file_path) LIKE '%.json')
                          THEN replace(replace(file_path, '/', ' '), '_', ' ')
                     END,
                     ' '
                 ) AS preset_names
             FROM contents
             WHERE resource_type IN ('scene', 'appearance', 'clothing', 'hair', 'morph', 'plugin')
             GROUP BY package_id
         )
         INSERT INTO packages_fts(rowid, package_id, search_id, creator, name, description, tags, scene_names, preset_names)
         SELECT
             p.rowid,
             p.id,
             replace(p.id, '.', ' '),
             p.creator,
             p.name,
             COALESCE(p.description, ''),
             COALESCE(ta.tags, ''),
             COALESCE(ca.scene_names, ''),
             COALESCE(ca.preset_names, '')
         FROM packages p
         LEFT JOIN tag_agg ta ON ta.package_id = p.id
         LEFT JOIN content_agg ca ON ca.package_id = p.id",
        [],
    )?;
    Ok(())
}

/// 在批量写入期间暂停逐行 FTS5 触发器，完成后一次性执行全量 CTE 重建（支持嵌套调用，异常自动恢复开关）。
pub(crate) fn with_fts_paused_rebuild_all<F, T>(conn: &Connection, f: F) -> Result<T, AppError>
where
    F: FnOnce() -> Result<T, AppError>,
{
    let already_paused = is_fts_paused(conn)?;
    if !already_paused {
        set_fts_paused(conn, true)?;
    }
    let result = f();
    if already_paused {
        return result;
    }
    match result {
        Ok(value) => {
            let rebuild_res = rebuild_all_packages_fts(conn);
            let resume_res = set_fts_paused(conn, false);
            rebuild_res?;
            resume_res?;
            Ok(value)
        }
        Err(err) => {
            let _ = set_fts_paused(conn, false);
            Err(err)
        }
    }
}

/// 检查 `packages_fts` 行数与 rowid 映射是否与 `packages` 一致，不一致时自动一次性重建。
fn ensure_packages_fts_synced(conn: &Connection) -> Result<(), AppError> {
    let pkg_count: i64 = conn.query_row("SELECT COUNT(*) FROM packages", [], |r| r.get(0))?;
    let fts_count: i64 = conn.query_row("SELECT COUNT(*) FROM packages_fts", [], |r| r.get(0))?;
    let has_rowid_mismatch: bool = if pkg_count == fts_count {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM packages p LEFT JOIN packages_fts f ON f.rowid = p.rowid WHERE f.rowid IS NULL)",
            [],
            |r| r.get(0),
        )?
    } else {
        true
    };
    if !has_rowid_mismatch {
        return Ok(());
    }
    rebuild_all_packages_fts(conn)
}

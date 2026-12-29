use rusqlite::Connection;

pub struct Migration {
    pub version: i64,
    pub name: &'static str,
    pub sql: &'static str,
}

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial_schema",
        sql: r#"
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY NOT NULL,
            value_json TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS bookmarks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            url TEXT NOT NULL,
            folder TEXT NOT NULL DEFAULT 'Bookmarks',
            created_at INTEGER NOT NULL
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_bookmarks_url ON bookmarks(url);

        CREATE TABLE IF NOT EXISTS history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            url TEXT NOT NULL,
            title TEXT NOT NULL,
            visited_at INTEGER NOT NULL,
            visit_count INTEGER NOT NULL DEFAULT 1
        );
        CREATE UNIQUE INDEX IF NOT EXISTS idx_history_url ON history(url);
        CREATE INDEX IF NOT EXISTS idx_history_visited_at ON history(visited_at DESC);

        CREATE TABLE IF NOT EXISTS downloads (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            url TEXT NOT NULL,
            filename TEXT NOT NULL,
            target_path TEXT NOT NULL,
            total_bytes INTEGER,
            received_bytes INTEGER NOT NULL DEFAULT 0,
            status TEXT NOT NULL,
            started_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS web_panels (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            url TEXT NOT NULL,
            position INTEGER NOT NULL,
            isolated_context INTEGER NOT NULL DEFAULT 1,
            created_at INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS tab_groups (
            id TEXT PRIMARY KEY NOT NULL,
            title TEXT NOT NULL,
            color TEXT NOT NULL,
            collapsed INTEGER NOT NULL DEFAULT 0,
            position INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS session_tabs (
            id TEXT PRIMARY KEY NOT NULL,
            title TEXT NOT NULL,
            url TEXT NOT NULL,
            group_id TEXT,
            pinned INTEGER NOT NULL DEFAULT 0,
            suspended INTEGER NOT NULL DEFAULT 0,
            position INTEGER NOT NULL,
            active INTEGER NOT NULL DEFAULT 0,
            private_mode INTEGER NOT NULL DEFAULT 0,
            scroll_y INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS site_permissions (
            origin TEXT NOT NULL,
            permission TEXT NOT NULL,
            decision TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY (origin, permission)
        );
    "#,
    },
    Migration {
        version: 2,
        name: "workspaces_and_containers",
        sql: r#"
        ALTER TABLE tab_groups ADD COLUMN workspace_id TEXT NOT NULL DEFAULT 'default';
        ALTER TABLE session_tabs ADD COLUMN workspace_id TEXT NOT NULL DEFAULT 'default';
        ALTER TABLE session_tabs ADD COLUMN container_id INTEGER NOT NULL DEFAULT 0;
    "#,
    },
    Migration {
        version: 3,
        name: "pinned_urls",
        sql: r#"
        ALTER TABLE session_tabs ADD COLUMN pinned_url TEXT;
    "#,
    },
    Migration {
        version: 4,
        name: "site_favicons",
        sql: r#"
        CREATE TABLE IF NOT EXISTS site_favicons (
            host TEXT PRIMARY KEY NOT NULL,
            icon_png BLOB NOT NULL,
            updated_at INTEGER NOT NULL
        );
    "#,
    },
    Migration {
        version: 5,
        name: "container_isolation",
        sql: r#"
        CREATE TABLE bookmarks_v5 (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            url TEXT NOT NULL,
            folder TEXT NOT NULL DEFAULT 'Bookmarks',
            container_id INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );
        INSERT INTO bookmarks_v5 (id, title, url, folder, container_id, created_at)
        SELECT id, title, url, folder, 0, created_at FROM bookmarks;
        DROP TABLE bookmarks;
        ALTER TABLE bookmarks_v5 RENAME TO bookmarks;
        CREATE UNIQUE INDEX idx_bookmarks_url_container ON bookmarks(url, container_id);

        CREATE TABLE history_v5 (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            url TEXT NOT NULL,
            title TEXT NOT NULL,
            visited_at INTEGER NOT NULL,
            visit_count INTEGER NOT NULL DEFAULT 1,
            container_id INTEGER NOT NULL DEFAULT 0
        );
        INSERT INTO history_v5 (id, url, title, visited_at, visit_count, container_id)
        SELECT id, url, title, visited_at, visit_count, 0 FROM history;
        DROP TABLE history;
        ALTER TABLE history_v5 RENAME TO history;
        CREATE UNIQUE INDEX idx_history_url_container ON history(url, container_id);
        CREATE INDEX idx_history_container_visited ON history(container_id, visited_at DESC);

        ALTER TABLE web_panels ADD COLUMN container_id INTEGER NOT NULL DEFAULT 0;
    "#,
    },
];

pub fn apply_migrations(conn: &mut Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        r#"
        PRAGMA foreign_keys = ON;
        PRAGMA journal_mode = WAL;
        CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            applied_at INTEGER NOT NULL
        );
        "#,
    )?;

    let current_version: i64 = conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |row| row.get(0),
    )?;

    let now = unix_timestamp_secs();
    for migration in MIGRATIONS {
        if migration.version > current_version {
            let tx = conn.transaction()?;
            tx.execute_batch(migration.sql)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![migration.version, migration.name, now],
            )?;
            tx.commit()?;
        }
    }

    Ok(())
}

pub(crate) fn unix_timestamp_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

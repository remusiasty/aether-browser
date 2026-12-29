use crate::config::AppConfig;
use crate::storage::migrations::{apply_migrations, unix_timestamp_secs};
use crate::storage::models::{
    BookmarkRecord, DownloadRecord, DownloadStatus, HistoryEntry, PermissionDecision,
    PermissionRecord, TabGroupRecord, TabSessionRecord, WebPanelRecord,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;
use std::sync::{Arc, Mutex};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Database mutex poisoned")]
    Poisoned,
}

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    /// Open or create a persistent SQLite database at `path` and run migrations.
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut conn = Connection::open(path)?;
        apply_migrations(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Open an isolated in-memory SQLite database (useful for tests or private-only runs).
    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, StorageError> {
        let mut conn = Connection::open_in_memory()?;
        apply_migrations(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn with_conn<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T, StorageError>,
    ) -> Result<T, StorageError> {
        let mut guard = self.conn.lock().map_err(|_| StorageError::Poisoned)?;
        f(&mut guard)
    }

    pub fn load_config(&self) -> Result<AppConfig, StorageError> {
        self.with_conn(|conn| {
            let json: Option<String> = conn
                .query_row(
                    "SELECT value_json FROM settings WHERE key = 'app_config'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            match json {
                Some(raw) => Ok(serde_json::from_str(&raw)?),
                None => Ok(AppConfig::default()),
            }
        })
    }

    pub fn save_config(&self, config: &AppConfig) -> Result<(), StorageError> {
        let raw = serde_json::to_string(config)?;
        let now = unix_timestamp_secs();
        self.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO settings (key, value_json, updated_at)
                VALUES ('app_config', ?1, ?2)
                ON CONFLICT(key) DO UPDATE SET
                    value_json = excluded.value_json,
                    updated_at = excluded.updated_at
                "#,
                params![raw, now],
            )?;
            Ok(())
        })
    }

    pub fn upsert_bookmark(
        &self,
        title: &str,
        url: &str,
        folder: &str,
        container_id: u32,
    ) -> Result<BookmarkRecord, StorageError> {
        let now = unix_timestamp_secs();
        self.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO bookmarks (title, url, folder, container_id, created_at)
                VALUES (?1, ?2, ?3, ?4, ?5)
                ON CONFLICT(url, container_id) DO UPDATE SET
                    title = excluded.title,
                    folder = excluded.folder
                "#,
                params![title, url, folder, container_id, now],
            )?;
            let record = conn.query_row(
                "SELECT id, title, url, folder, container_id, created_at FROM bookmarks WHERE url = ?1 AND container_id = ?2",
                params![url, container_id],
                |row| {
                    Ok(BookmarkRecord {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        url: row.get(2)?,
                        folder: row.get(3)?,
                        container_id: row.get(4)?,
                        created_at: row.get(5)?,
                    })
                },
            )?;
            Ok(record)
        })
    }

    pub fn remove_bookmark_by_url(&self, url: &str, container_id: u32) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM bookmarks WHERE url = ?1 AND container_id = ?2",
                params![url, container_id],
            )?;
            Ok(())
        })
    }

    pub fn list_bookmarks(&self) -> Result<Vec<BookmarkRecord>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, title, url, folder, container_id, created_at FROM bookmarks ORDER BY created_at DESC, id DESC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(BookmarkRecord {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    url: row.get(2)?,
                    folder: row.get(3)?,
                    container_id: row.get(4)?,
                    created_at: row.get(5)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
        })
    }

    pub fn record_history_visit(
        &self,
        url: &str,
        title: &str,
        container_id: u32,
    ) -> Result<(), StorageError> {
        if url.is_empty()
            || url == "about:blank"
            || url.starts_with("aether://")
            || url.starts_with("about:")
        {
            return Ok(());
        }
        let now = unix_timestamp_secs();
        self.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO history (url, title, visited_at, visit_count, container_id)
                VALUES (?1, ?2, ?3, 1, ?4)
                ON CONFLICT(url, container_id) DO UPDATE SET
                    title = CASE WHEN length(excluded.title) > 0 THEN excluded.title ELSE history.title END,
                    visited_at = excluded.visited_at,
                    visit_count = history.visit_count + 1
                "#,
                params![url, title, now, container_id],
            )?;
            Ok(())
        })
    }

    #[allow(dead_code)]
    pub fn list_top_visited_history(
        &self,
        limit: usize,
    ) -> Result<Vec<HistoryEntry>, StorageError> {
        self.list_top_visited_history_for_container(0, limit)
    }

    pub fn list_top_visited_history_for_container(
        &self,
        container_id: u32,
        limit: usize,
    ) -> Result<Vec<HistoryEntry>, StorageError> {
        let fetch_limit = (limit.saturating_mul(8)).max(48);
        let raw_rows = self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, url, title, visited_at, visit_count, container_id FROM history
                 WHERE container_id = ?1 AND url NOT LIKE 'aether://%' AND url NOT LIKE 'about:%'
                 ORDER BY visit_count DESC, visited_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![container_id, fetch_limit as i64], |row| {
                Ok(HistoryEntry {
                    id: row.get(0)?,
                    url: row.get(1)?,
                    title: row.get(2)?,
                    visited_at: row.get(3)?,
                    visit_count: row.get(4)?,
                    container_id: row.get(5)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
        })?;

        fn site_key(url: &str) -> String {
            let trimmed = url.trim();
            let without = trimmed
                .strip_prefix("https://")
                .or_else(|| trimmed.strip_prefix("http://"))
                .unwrap_or(trimmed);
            let host = without.split(['/', '?', '#']).next().unwrap_or(without);
            host.strip_prefix("www.")
                .unwrap_or(host)
                .to_ascii_lowercase()
        }

        fn url_clean_score(url: &str) -> (u8, usize) {
            let has_query = u8::from(url.contains('?'));
            (has_query, url.len())
        }

        let mut deduped: std::collections::HashMap<String, HistoryEntry> =
            std::collections::HashMap::new();
        for entry in raw_rows {
            let key = site_key(&entry.url);
            if key.is_empty() {
                continue;
            }
            if let Some(existing) = deduped.get_mut(&key) {
                existing.visit_count += entry.visit_count;
                existing.visited_at = existing.visited_at.max(entry.visited_at);
                if url_clean_score(&entry.url) < url_clean_score(&existing.url) {
                    existing.url = entry.url;
                    if !entry.title.trim().is_empty() {
                        existing.title = entry.title;
                    }
                }
            } else {
                deduped.insert(key, entry);
            }
        }
        let mut out: Vec<HistoryEntry> = deduped.into_values().collect();
        out.sort_by(|a, b| {
            b.visit_count
                .cmp(&a.visit_count)
                .then_with(|| b.visited_at.cmp(&a.visited_at))
        });
        out.truncate(limit);
        Ok(out)
    }

    pub fn upsert_site_favicon(&self, host: &str, png_bytes: &[u8]) -> Result<(), StorageError> {
        let norm = host
            .trim()
            .strip_prefix("www.")
            .unwrap_or(host.trim())
            .to_ascii_lowercase();
        if norm.is_empty() || png_bytes.is_empty() {
            return Ok(());
        }
        let now = unix_timestamp_secs();
        self.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO site_favicons (host, icon_png, updated_at)
                VALUES (?1, ?2, ?3)
                ON CONFLICT(host) DO UPDATE SET
                    icon_png = excluded.icon_png,
                    updated_at = excluded.updated_at
                "#,
                params![norm, png_bytes, now],
            )?;
            Ok(())
        })
    }

    pub fn list_site_favicons(&self) -> Result<Vec<(String, Vec<u8>)>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT host, icon_png FROM site_favicons")?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
        })
    }

    #[allow(dead_code)]
    pub fn list_history(&self, limit: usize) -> Result<Vec<HistoryEntry>, StorageError> {
        self.list_history_for_container(0, limit)
    }

    pub fn list_history_for_container(
        &self,
        container_id: u32,
        limit: usize,
    ) -> Result<Vec<HistoryEntry>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, url, title, visited_at, visit_count, container_id FROM history
                 WHERE container_id = ?1 ORDER BY visited_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![container_id, limit as i64], |row| {
                Ok(HistoryEntry {
                    id: row.get(0)?,
                    url: row.get(1)?,
                    title: row.get(2)?,
                    visited_at: row.get(3)?,
                    visit_count: row.get(4)?,
                    container_id: row.get(5)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
        })
    }

    pub fn clear_history(&self) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM history", [])?;
            Ok(())
        })
    }

    pub fn add_download(
        &self,
        url: &str,
        filename: &str,
        target_path: &str,
        total_bytes: Option<i64>,
    ) -> Result<DownloadRecord, StorageError> {
        let now = unix_timestamp_secs();
        self.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO downloads (url, filename, target_path, total_bytes, received_bytes, status, started_at)
                VALUES (?1, ?2, ?3, ?4, 0, 'in_progress', ?5)
                "#,
                params![url, filename, target_path, total_bytes, now],
            )?;
            let id = conn.last_insert_rowid();
            Ok(DownloadRecord {
                id,
                url: url.to_owned(),
                filename: filename.to_owned(),
                target_path: target_path.to_owned(),
                total_bytes,
                received_bytes: 0,
                status: DownloadStatus::InProgress,
                started_at: now,
            })
        })
    }

    pub fn update_download_details(
        &self,
        id: i64,
        target_path: &str,
        filename: &str,
        received_bytes: i64,
        total_bytes: Option<i64>,
        status: DownloadStatus,
    ) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                r#"
                UPDATE downloads
                SET target_path = CASE WHEN length(?1) > 0 THEN ?1 ELSE target_path END,
                    filename = CASE WHEN length(?2) > 0 THEN ?2 ELSE filename END,
                    received_bytes = ?3,
                    total_bytes = COALESCE(?4, total_bytes),
                    status = ?5
                WHERE id = ?6
                "#,
                params![
                    target_path,
                    filename,
                    received_bytes,
                    total_bytes,
                    status.as_str(),
                    id
                ],
            )?;
            Ok(())
        })
    }

    pub fn clear_all_downloads(&self) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM downloads", [])?;
            Ok(())
        })
    }

    pub fn reset_all_for_first_run(&self) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute_batch(
                r#"
                DELETE FROM settings;
                DELETE FROM bookmarks;
                DELETE FROM history;
                DELETE FROM downloads;
                DELETE FROM web_panels;
                DELETE FROM tab_groups;
                DELETE FROM session_tabs;
                DELETE FROM site_permissions;
                DELETE FROM site_favicons;
                "#,
            )?;
            Ok(())
        })
    }

    pub fn list_downloads(&self) -> Result<Vec<DownloadRecord>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, url, filename, target_path, total_bytes, received_bytes, status, started_at FROM downloads ORDER BY started_at DESC, id DESC",
            )?;
            let rows = stmt.query_map([], |row| {
                let status_str: String = row.get(6)?;
                Ok(DownloadRecord {
                    id: row.get(0)?,
                    url: row.get(1)?,
                    filename: row.get(2)?,
                    target_path: row.get(3)?,
                    total_bytes: row.get(4)?,
                    received_bytes: row.get(5)?,
                    status: DownloadStatus::from_db(&status_str),
                    started_at: row.get(7)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
        })
    }

    pub fn upsert_web_panel(&self, panel: &WebPanelRecord) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO web_panels (id, name, url, position, isolated_context, container_id, created_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    url = excluded.url,
                    position = excluded.position,
                    isolated_context = excluded.isolated_context,
                    container_id = excluded.container_id
                "#,
                params![
                    panel.id,
                    panel.name,
                    panel.url,
                    panel.position,
                    panel.isolated_context as i64,
                    panel.container_id,
                    panel.created_at
                ],
            )?;
            Ok(())
        })
    }

    pub fn remove_web_panel(&self, id: &str) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM web_panels WHERE id = ?1", params![id])?;
            Ok(())
        })
    }

    pub fn list_web_panels(&self) -> Result<Vec<WebPanelRecord>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, url, position, isolated_context, container_id, created_at FROM web_panels ORDER BY position ASC, created_at ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok(WebPanelRecord {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    url: row.get(2)?,
                    position: row.get(3)?,
                    isolated_context: row.get::<_, i64>(4)? != 0,
                    container_id: row.get(5)?,
                    created_at: row.get(6)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
        })
    }

    pub fn save_session(
        &self,
        groups: &[TabGroupRecord],
        tabs: &[TabSessionRecord],
    ) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            tx.execute("DELETE FROM tab_groups", [])?;
            tx.execute("DELETE FROM session_tabs", [])?;

            for group in groups {
                tx.execute(
                    "INSERT INTO tab_groups (id, title, color, collapsed, position, workspace_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![group.id, group.title, group.color, group.collapsed as i64, group.position, group.workspace_id],
                )?;
            }

            for tab in tabs {
                if tab.private_mode {
                    continue;
                }
                tx.execute(
                    r#"
                    INSERT INTO session_tabs (id, title, url, group_id, workspace_id, container_id, pinned, pinned_url, suspended, position, active, private_mode, scroll_y)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, ?12)
                    "#,
                    params![
                        tab.id,
                        tab.title,
                        tab.url,
                        tab.group_id,
                        tab.workspace_id,
                        tab.container_id,
                        tab.pinned as i64,
                        tab.pinned_url,
                        tab.suspended as i64,
                        tab.position,
                        tab.active as i64,
                        tab.scroll_y
                    ],
                )?;
            }

            tx.commit()?;
            Ok(())
        })
    }

    pub fn load_session(
        &self,
    ) -> Result<(Vec<TabGroupRecord>, Vec<TabSessionRecord>), StorageError> {
        self.with_conn(|conn| {
            let mut group_stmt = conn.prepare(
                "SELECT id, title, color, collapsed, position, workspace_id FROM tab_groups ORDER BY position ASC",
            )?;
            let groups = group_stmt
                .query_map([], |row| {
                    Ok(TabGroupRecord {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        color: row.get(2)?,
                        collapsed: row.get::<_, i64>(3)? != 0,
                        position: row.get(4)?,
                        workspace_id: row.get(5)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;

            let mut tab_stmt = conn.prepare(
                "SELECT id, title, url, group_id, workspace_id, container_id, pinned, pinned_url, suspended, position, active, private_mode, scroll_y FROM session_tabs ORDER BY position ASC",
            )?;
            let tabs = tab_stmt
                .query_map([], |row| {
                    Ok(TabSessionRecord {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        url: row.get(2)?,
                        group_id: row.get(3)?,
                        workspace_id: row.get(4)?,
                        container_id: row.get(5)?,
                        pinned: row.get::<_, i64>(6)? != 0,
                        pinned_url: row.get(7)?,
                        suspended: row.get::<_, i64>(8)? != 0,
                        position: row.get(9)?,
                        active: row.get::<_, i64>(10)? != 0,
                        private_mode: row.get::<_, i64>(11)? != 0,
                        scroll_y: row.get(12)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;

            Ok((groups, tabs))
        })
    }

    #[allow(dead_code)]
    pub fn set_permission(
        &self,
        origin: &str,
        permission: &str,
        decision: PermissionDecision,
    ) -> Result<(), StorageError> {
        let now = unix_timestamp_secs();
        self.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT INTO site_permissions (origin, permission, decision, updated_at)
                VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT(origin, permission) DO UPDATE SET
                    decision = excluded.decision,
                    updated_at = excluded.updated_at
                "#,
                params![origin, permission, decision.as_str(), now],
            )?;
            Ok(())
        })
    }

    pub fn delete_site_permissions(&self, origin: &str) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM site_permissions WHERE origin = ?1",
                params![origin],
            )?;
            Ok(())
        })
    }

    pub fn clear_all_permissions(&self) -> Result<(), StorageError> {
        self.with_conn(|conn| {
            conn.execute("DELETE FROM site_permissions", [])?;
            Ok(())
        })
    }

    pub fn list_permissions(&self) -> Result<Vec<PermissionRecord>, StorageError> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT origin, permission, decision, updated_at FROM site_permissions ORDER BY origin ASC, permission ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                let dec: String = row.get(2)?;
                Ok(PermissionRecord {
                    origin: row.get(0)?,
                    permission: row.get(1)?,
                    decision: PermissionDecision::from_db(&dec),
                    updated_at: row.get(3)?,
                })
            })?;
            rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_config_bookmarks_history_panels_and_session() -> Result<(), StorageError> {
        let db = Database::open_in_memory()?;

        let mut cfg = AppConfig {
            appearance_mode: crate::config::AppearanceMode::Glass,
            ..Default::default()
        };
        cfg.glass.intensity = 0.88;
        db.save_config(&cfg)?;
        let loaded = db.load_config()?;
        assert_eq!(loaded, cfg);

        db.upsert_bookmark("Mozilla", "https://www.mozilla.org/", "Tech", 0)?;
        assert_eq!(db.list_bookmarks()?.len(), 1);
        db.remove_bookmark_by_url("https://www.mozilla.org/", 0)?;
        assert!(db.list_bookmarks()?.is_empty());

        db.record_history_visit("https://example.org/", "Example Domain", 0)?;
        db.record_history_visit("https://example.org/", "Example Domain", 0)?;
        let history = db.list_history(10)?;
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].visit_count, 2);

        let panel = WebPanelRecord {
            id: "panel-1".to_owned(),
            name: "Docs".to_owned(),
            url: "https://doc.rust-lang.org/".to_owned(),
            position: 0,
            isolated_context: true,
            container_id: 2,
            created_at: 100,
        };
        db.upsert_web_panel(&panel)?;
        let loaded_panels = db.list_web_panels()?;
        assert_eq!(loaded_panels.len(), 1);
        assert_eq!(loaded_panels[0].container_id, 2);

        let groups = vec![TabGroupRecord {
            id: "grp-1".to_owned(),
            title: "Work".to_owned(),
            color: "#60A5FA".to_owned(),
            collapsed: false,
            position: 0,
            workspace_id: "default".to_owned(),
        }];
        let tabs = vec![
            TabSessionRecord {
                id: "tab-1".to_owned(),
                title: "Public".to_owned(),
                url: "https://example.org/mail/msg/42".to_owned(),
                group_id: Some("grp-1".to_owned()),
                workspace_id: "default".to_owned(),
                container_id: 0,
                pinned: true,
                pinned_url: Some("https://example.org/mail/".to_owned()),
                suspended: false,
                position: 0,
                active: true,
                private_mode: false,
                scroll_y: 120,
            },
            TabSessionRecord {
                id: "tab-priv".to_owned(),
                title: "Secret".to_owned(),
                url: "https://private.example/".to_owned(),
                group_id: None,
                workspace_id: "default".to_owned(),
                container_id: 0,
                pinned: false,
                pinned_url: None,
                suspended: false,
                position: 1,
                active: false,
                private_mode: true,
                scroll_y: 0,
            },
        ];
        db.save_session(&groups, &tabs)?;
        let (loaded_groups, loaded_tabs) = db.load_session()?;
        assert_eq!(loaded_groups.len(), 1);
        assert_eq!(loaded_tabs.len(), 1);
        assert_eq!(loaded_tabs[0].id, "tab-1");
        assert_eq!(loaded_tabs[0].url, "https://example.org/mail/msg/42");
        assert_eq!(
            loaded_tabs[0].pinned_url.as_deref(),
            Some("https://example.org/mail/")
        );

        Ok(())
    }

    #[test]
    fn deduplicates_top_visited_history_by_domain_and_persists_favicons() -> Result<(), StorageError>
    {
        let db = Database::open_in_memory()?;

        db.record_history_visit(
            "https://www.youtube.com/?themeRefresh=1",
            "YouTube Refresh",
            0,
        )?;
        db.record_history_visit("https://www.youtube.com/", "YouTube", 0)?;
        db.record_history_visit(
            "https://youtube.com/watch?v=dQw4w9WgXcQ",
            "YouTube Video",
            0,
        )?;
        db.record_history_visit("https://github.com/rust-lang/rust", "Rust Repo", 0)?;

        let top = db.list_top_visited_history(8)?;
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].url, "https://www.youtube.com/");
        assert_eq!(top[0].visit_count, 3);
        assert_eq!(top[1].url, "https://github.com/rust-lang/rust");

        let sample_png = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        db.upsert_site_favicon("www.youtube.com", &sample_png)?;
        let icons = db.list_site_favicons()?;
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].0, "youtube.com");
        assert_eq!(icons[0].1, sample_png);

        db.reset_all_for_first_run()?;
        assert!(db.list_site_favicons()?.is_empty());
        assert!(db.list_top_visited_history(8)?.is_empty());
        Ok(())
    }

    #[test]
    fn isolates_history_top_visited_and_bookmarks_per_container() -> Result<(), StorageError> {
        let db = Database::open_in_memory()?;

        db.record_history_visit("https://personal.example/", "Personal", 0)?;
        db.record_history_visit("https://work-docs.example/", "Work Docs", 2)?;

        let c0 = db.list_history_for_container(0, 20)?;
        let c2 = db.list_history_for_container(2, 20)?;
        let c3 = db.list_history_for_container(3, 20)?;
        assert_eq!(c0.len(), 1);
        assert_eq!(c0[0].url, "https://personal.example/");
        assert_eq!(c2.len(), 1);
        assert_eq!(c2[0].url, "https://work-docs.example/");
        assert!(c3.is_empty());

        let top0 = db.list_top_visited_history_for_container(0, 8)?;
        let top2 = db.list_top_visited_history_for_container(2, 8)?;
        assert_eq!(top0.len(), 1);
        assert_eq!(top0[0].url, "https://personal.example/");
        assert_eq!(top2.len(), 1);
        assert_eq!(top2[0].url, "https://work-docs.example/");

        db.upsert_bookmark("Work Repo", "https://github.com/org/repo", "Bookmarks", 2)?;
        db.upsert_bookmark(
            "Everyday Repo",
            "https://github.com/org/repo",
            "Bookmarks",
            0,
        )?;
        let bms = db.list_bookmarks()?;
        assert_eq!(bms.len(), 2);
        assert!(bms.iter().any(|b| b.container_id == 2));
        assert!(bms.iter().any(|b| b.container_id == 0));
        db.remove_bookmark_by_url("https://github.com/org/repo", 2)?;
        let bms_after = db.list_bookmarks()?;
        assert_eq!(bms_after.len(), 1);
        assert_eq!(bms_after[0].container_id, 0);

        Ok(())
    }
}

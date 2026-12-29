use crate::storage::{BookmarkRecord, Database, StorageError};

pub fn toggle_bookmark(
    db: &Database,
    title: &str,
    url: &str,
    folder: &str,
    container_id: u32,
    currently_bookmarked: bool,
) -> Result<Vec<BookmarkRecord>, StorageError> {
    if currently_bookmarked {
        db.remove_bookmark_by_url(url, container_id)?;
    } else {
        let clean_title = if title.trim().is_empty() { url } else { title };
        db.upsert_bookmark(clean_title, url, folder, container_id)?;
    }
    db.list_bookmarks()
}

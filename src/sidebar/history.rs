use crate::storage::{Database, HistoryEntry, StorageError};

#[allow(dead_code)]
pub fn filter_history<'a>(entries: &'a [HistoryEntry], query: &str) -> Vec<&'a HistoryEntry> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return entries.iter().collect();
    }
    entries
        .iter()
        .filter(|e| {
            e.title.to_ascii_lowercase().contains(&q) || e.url.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

#[allow(dead_code)]
pub fn clear_all(db: &Database) -> Result<(), StorageError> {
    db.clear_history()
}

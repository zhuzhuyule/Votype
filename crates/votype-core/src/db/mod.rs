pub mod history;
pub mod hotwords;
pub mod learning;
pub mod schema;
pub mod summary;

use crate::error::CoreResult;
use rusqlite::Connection;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Single persistent WAL SQLite connection (`votype.db`) shared safely across core services.
#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    /// Monotonic version bumped whenever hotwords, corrections, or learning rules change,
    /// allowing O(1) in-memory glossary cache validation on the dictation hot path.
    vocab_version: Arc<AtomicU64>,
}

impl Database {
    pub fn open(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        configure_wal(&conn)?;
        schema::apply_migrations(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            vocab_version: Arc::new(AtomicU64::new(1)),
        })
    }

    pub fn open_in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        schema::apply_migrations(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            vocab_version: Arc::new(AtomicU64::new(1)),
        })
    }

    pub fn cache_identity(&self) -> usize {
        Arc::as_ptr(&self.conn) as usize
    }

    pub fn vocab_version(&self) -> u64 {
        self.vocab_version.load(Ordering::Acquire)
    }

    pub fn bump_vocab_version(&self) {
        self.vocab_version.fetch_add(1, Ordering::AcqRel);
    }

    pub fn with_conn<T, F>(&self, f: F) -> CoreResult<T>
    where
        F: FnOnce(&Connection) -> CoreResult<T>,
    {
        let guard = self.conn.lock().expect("sqlite mutex poisoned");
        f(&guard)
    }

    pub fn with_conn_mut<T, F>(&self, f: F) -> CoreResult<T>
    where
        F: FnOnce(&mut Connection) -> CoreResult<T>,
    {
        let mut guard = self.conn.lock().expect("sqlite mutex poisoned");
        f(&mut guard)
    }

    pub fn journal_mode(&self) -> CoreResult<String> {
        self.with_conn(|c| {
            let mode: String = c.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
            Ok(mode)
        })
    }

    /// Releases transient SQLite page cache memory when the UI WebView closes.
    pub fn shrink_memory(&self) {
        let _ = self.with_conn(|c| {
            c.execute_batch("PRAGMA shrink_memory;")?;
            Ok(())
        });
    }
}

fn configure_wal(conn: &Connection) -> CoreResult<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "busy_timeout", 5000)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn opens_single_persistent_wal_database() {
        let tmp = tempdir().unwrap();
        let db = Database::open(&tmp.path().join("votype.db")).unwrap();
        assert_eq!(db.journal_mode().unwrap().to_ascii_lowercase(), "wal");
    }
}

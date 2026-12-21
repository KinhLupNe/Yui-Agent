//! What Yui remembers (design 8.7, after skydive_plan 4.2): one SQLite file
//! in WAL mode with
//!
//! 1. notes: small text files per piece of work (plan.md, state.md,
//!    data.md) that the model reads and patches;
//! 2. history: one row per event (what the user said, what Yui said, an
//!    action, its result), each with the id of the user's request that led
//!    to it. Images are stored once by SHA-256 in their own table, only for
//!    a step that failed or was blocked, and deleted after 7 days or when
//!    nothing points at them. Screen video and microphone audio are never
//!    stored;
//! 3. checkpoints: the handoffs written before the context fills up.
//!
//! Crash recovery (part 4) comes with the shell (phase 7).

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

/// Notes the model may write.
pub const NOTE_FILES: [&str; 3] = ["plan.md", "state.md", "data.md"];
/// Largest note (characters).
pub const NOTE_MAX: usize = 32_000;
/// Images of failed steps are kept this long.
pub const IMAGE_DAYS: i64 = 7;

pub struct Memory {
    db: Connection,
    /// The piece of work notes belong to.
    work: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The user's words.
    User,
    /// Yui's words.
    Yui,
    Action,
    Result,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::User => "user",
            Kind::Yui => "yui",
            Kind::Action => "action",
            Kind::Result => "result",
        }
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn err(e: rusqlite::Error) -> String {
    format!("bộ nhớ: {e}")
}

/// `%LOCALAPPDATA%\Yui\memory.db`.
pub fn default_path() -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Yui");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("memory.db"))
}

/// Replace `find` (once, exactly) with `with` in `body`.
pub fn patch(body: &str, find: &str, with: &str) -> Result<String, String> {
    if find.is_empty() {
        return Err("patch cần đoạn 'find'".into());
    }
    match body.matches(find).count() {
        0 => Err("không thấy đoạn 'find' trong file".into()),
        1 => Ok(body.replacen(find, with, 1)),
        n => Err(format!(
            "đoạn 'find' xuất hiện {n} lần, hãy dài hơn để chỉ khớp một chỗ"
        )),
    }
}

impl Memory {
    pub fn open(path: &Path, work: &str) -> Result<Memory, String> {
        let db = Connection::open(path).map_err(err)?;
        Self::init(db, work)
    }

    pub fn in_memory(work: &str) -> Result<Memory, String> {
        Self::init(Connection::open_in_memory().map_err(err)?, work)
    }

    fn init(db: Connection, work: &str) -> Result<Memory, String> {
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON;
             CREATE TABLE IF NOT EXISTS notes (
                 work TEXT NOT NULL, path TEXT NOT NULL, body TEXT NOT NULL, updated INTEGER NOT NULL,
                 PRIMARY KEY (work, path));
             CREATE TABLE IF NOT EXISTS images (
                 digest TEXT PRIMARY KEY, bytes BLOB NOT NULL, created INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS history (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, work TEXT NOT NULL,
                 request INTEGER, kind TEXT NOT NULL, text TEXT NOT NULL,
                 image TEXT REFERENCES images(digest) ON DELETE SET NULL);
             CREATE INDEX IF NOT EXISTS history_request ON history(request);
             CREATE TABLE IF NOT EXISTS checkpoints (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, work TEXT NOT NULL, body TEXT NOT NULL);",
        )
        .map_err(err)?;
        let m = Memory {
            db,
            work: work.to_string(),
        };
        m.gc()?;
        Ok(m)
    }

    pub fn work(&self) -> &str {
        &self.work
    }

    /// Start a new piece of work (notes are per work).
    pub fn set_work(&mut self, work: &str) {
        self.work = work.to_string();
    }

    fn check_path(path: &str) -> Result<(), String> {
        if NOTE_FILES.contains(&path) {
            Ok(())
        } else {
            Err(format!("chỉ có các file {}", NOTE_FILES.join(", ")))
        }
    }

    pub fn read(&self, path: &str) -> Result<Option<String>, String> {
        Self::check_path(path)?;
        self.db
            .query_row(
                "SELECT body FROM notes WHERE work = ?1 AND path = ?2",
                params![self.work, path],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)
    }

    pub fn write(&self, path: &str, body: &str) -> Result<(), String> {
        Self::check_path(path)?;
        if body.chars().count() > NOTE_MAX {
            return Err(format!("file quá dài (tối đa {NOTE_MAX} ký tự)"));
        }
        self.db
            .execute(
                "INSERT INTO notes (work, path, body, updated) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(work, path) DO UPDATE SET body = excluded.body, updated = excluded.updated",
                params![self.work, path, body, now()],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Replace one exact passage of a note (a new note if it is empty and
    /// `find` is empty).
    pub fn patch(&self, path: &str, find: &str, with: &str) -> Result<(), String> {
        let body = self.read(path)?.unwrap_or_default();
        if body.is_empty() && find.is_empty() {
            return self.write(path, with);
        }
        self.write(path, &patch(&body, find, with)?)
    }

    pub fn list(&self) -> Result<Vec<(String, usize)>, String> {
        let mut st = self
            .db
            .prepare("SELECT path, length(body) FROM notes WHERE work = ?1 ORDER BY path")
            .map_err(err)?;
        let rows = st
            .query_map(params![self.work], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize))
            })
            .map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)
    }

    /// Store an image once; returns its digest.
    fn put_image(&self, bytes: &[u8]) -> Result<String, String> {
        let digest: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        self.db
            .execute(
                "INSERT OR IGNORE INTO images (digest, bytes, created) VALUES (?1, ?2, ?3)",
                params![digest, bytes, now()],
            )
            .map_err(err)?;
        Ok(digest)
    }

    /// One event. `image` only for a step that failed or was blocked.
    pub fn log(&self, request: Option<i64>, kind: Kind, text: &str, image: Option<&[u8]>) -> Result<i64, String> {
        let digest = match image {
            Some(b) => Some(self.put_image(b)?),
            None => None,
        };
        self.db
            .execute(
                "INSERT INTO history (at, work, request, kind, text, image) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![now(), self.work, request, kind.as_str(), text, digest],
            )
            .map_err(err)?;
        Ok(self.db.last_insert_rowid())
    }

    /// The user's and Yui's recent lines ("user: ..." / "yui: ..."),
    /// oldest first.
    pub fn recent_talk(&self, limit: usize) -> Result<Vec<String>, String> {
        let mut st = self
            .db
            .prepare(
                "SELECT kind, text FROM history WHERE work = ?1 AND kind IN ('user', 'yui')
                 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(err)?;
        let rows = st
            .query_map(params![self.work, limit as i64], |r| {
                Ok(format!("{}: {}", r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(err)?;
        let mut v = rows.collect::<Result<Vec<_>, _>>().map_err(err)?;
        v.reverse();
        Ok(v)
    }

    /// What one request led to, in order.
    pub fn trail(&self, request: i64) -> Result<Vec<String>, String> {
        let mut st = self
            .db
            .prepare("SELECT kind, text FROM history WHERE request = ?1 OR id = ?1 ORDER BY id")
            .map_err(err)?;
        let rows = st
            .query_map(params![request], |r| {
                Ok(format!("{}: {}", r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(err)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(err)
    }

    pub fn save_checkpoint(&self, body: &str) -> Result<(), String> {
        self.db
            .execute(
                "INSERT INTO checkpoints (at, work, body) VALUES (?1, ?2, ?3)",
                params![now(), self.work, body],
            )
            .map_err(err)?;
        Ok(())
    }

    pub fn last_checkpoint(&self) -> Result<Option<String>, String> {
        self.db
            .query_row(
                "SELECT body FROM checkpoints WHERE work = ?1 ORDER BY id DESC LIMIT 1",
                params![self.work],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)
    }

    /// Images older than 7 days lose their place in the history and go;
    /// so do images nothing points at.
    pub fn gc(&self) -> Result<(), String> {
        let old = now() - IMAGE_DAYS * 86_400;
        self.db
            .execute_batch(&format!(
                "UPDATE history SET image = NULL WHERE image IN (SELECT digest FROM images WHERE created < {old});
                 DELETE FROM images WHERE created < {old}
                    OR digest NOT IN (SELECT image FROM history WHERE image IS NOT NULL);"
            ))
            .map_err(err)
    }

    pub fn image_count(&self) -> Result<i64, String> {
        self.db
            .query_row("SELECT count(*) FROM images", [], |r| r.get(0))
            .map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_read_write_patch() {
        let m = Memory::in_memory("w1").unwrap();
        assert_eq!(m.read("state.md").unwrap(), None);
        m.write("state.md", "bước 1: mở Notepad").unwrap();
        m.patch("state.md", "bước 1", "bước 2").unwrap();
        assert_eq!(m.read("state.md").unwrap().unwrap(), "bước 2: mở Notepad");
        assert!(m.patch("state.md", "không có", "x").is_err());
        assert!(m.write("secret.txt", "x").is_err());
        m.patch("plan.md", "", "kế hoạch").unwrap();
        assert_eq!(m.list().unwrap().len(), 2);
        // Notes are per work.
        let mut m = m;
        m.set_work("w2");
        assert_eq!(m.read("state.md").unwrap(), None);
    }

    #[test]
    fn patch_must_match_once() {
        assert_eq!(patch("a b a", "b", "c").unwrap(), "a c a");
        assert!(patch("a b a", "a", "c").is_err());
        assert!(patch("abc", "", "c").is_err());
    }

    #[test]
    fn history_and_images() {
        let m = Memory::in_memory("w").unwrap();
        let req = m.log(None, Kind::User, "mở Notepad", None).unwrap();
        m.log(Some(req), Kind::Action, "open \"Notepad\"", None).unwrap();
        m.log(Some(req), Kind::Result, "lỗi: bị chặn", Some(b"jpeg")).unwrap();
        m.log(Some(req), Kind::Result, "lỗi lần 2", Some(b"jpeg")).unwrap();
        // Stored once.
        assert_eq!(m.image_count().unwrap(), 1);
        m.log(None, Kind::Yui, "Dạ, mở rồi", None).unwrap();
        assert_eq!(m.trail(req).unwrap().len(), 4);
        assert_eq!(m.recent_talk(10).unwrap(), vec!["user: mở Notepad", "yui: Dạ, mở rồi"]);
        m.gc().unwrap();
        assert_eq!(m.image_count().unwrap(), 1);
        m.db.execute("UPDATE images SET created = 0", []).unwrap();
        m.gc().unwrap();
        assert_eq!(m.image_count().unwrap(), 0);
    }

    #[test]
    fn checkpoints() {
        let m = Memory::in_memory("w").unwrap();
        assert_eq!(m.last_checkpoint().unwrap(), None);
        m.save_checkpoint("một").unwrap();
        m.save_checkpoint("hai").unwrap();
        assert_eq!(m.last_checkpoint().unwrap().unwrap(), "hai");
    }
}

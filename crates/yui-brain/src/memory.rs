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
//! 3. checkpoints: the handoffs written before the context fills up;
//! 4. runs: crash recovery. Each piece of work records the PID of the Yui
//!    that holds it, an epoch that goes up each time a process takes it,
//!    and a snapshot of where it was (at most 7 MiB). A work left
//!    "running" by a process that is gone becomes "paused": Yui never
//!    carries it on by itself, it asks. The epoch stops two Yui processes
//!    from writing the same work.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

/// Notes the model may write.
pub const NOTE_FILES: [&str; 3] = ["plan.md", "state.md", "data.md"];
/// Largest note (characters).
pub const NOTE_MAX: usize = 32_000;
/// Images of failed steps are kept this long.
pub const IMAGE_DAYS: i64 = 7;
/// Largest snapshot of a work's state (design 8.7, part 4).
pub const SNAPSHOT_MAX: usize = 7 * 1024 * 1024;

/// A work a Yui process left behind when it stopped without quitting.
#[derive(Debug, Clone, PartialEq)]
pub struct Paused {
    pub work: String,
    /// When its state was last written (seconds since 1970).
    pub updated: i64,
    pub snapshot: String,
    pub state_md: Option<String>,
    pub plan_md: Option<String>,
    pub handoff: Option<String>,
}

pub struct Memory {
    db: Connection,
    /// The piece of work notes belong to.
    work: String,
    /// This process's claim on the work (0: none taken).
    epoch: i64,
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

/// Where Yui keeps its files: `%LOCALAPPDATA%\Yui`, or YUI_HOME (a test run
/// must not write into the user's own memory).
pub fn home() -> Option<std::path::PathBuf> {
    if let Some(d) = std::env::var_os("YUI_HOME").filter(|d| !d.is_empty()) {
        return Some(d.into());
    }
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Yui"))
}

/// `memory.db` in [`home`].
pub fn default_path() -> Option<std::path::PathBuf> {
    let dir = home()?;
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
                 id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, work TEXT NOT NULL, body TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS runs (
                 work TEXT PRIMARY KEY, pid INTEGER NOT NULL, epoch INTEGER NOT NULL,
                 status TEXT NOT NULL, snapshot TEXT, updated INTEGER NOT NULL);",
        )
        .map_err(err)?;
        let m = Memory {
            db,
            work: work.to_string(),
            epoch: 0,
        };
        m.gc()?;
        Ok(m)
    }

    pub fn work(&self) -> &str {
        &self.work
    }

    /// Start a new piece of work (notes are per work). A claim on the old
    /// one is dropped.
    pub fn set_work(&mut self, work: &str) {
        self.work = work.to_string();
        self.epoch = 0;
    }

    // ------------------------------------------------------------ runs

    /// Works left "running" by a process that is gone (`alive` says which
    /// PIDs still run a Yui) become "paused". The paused works, newest
    /// first.
    pub fn recover(&self, alive: impl Fn(u32) -> bool) -> Result<Vec<Paused>, String> {
        let running: Vec<(String, i64)> = {
            let mut st = self
                .db
                .prepare("SELECT work, pid FROM runs WHERE status = 'running'")
                .map_err(err)?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(err)?
                .collect::<Result<_, _>>()
                .map_err(err)?
        };
        for (work, pid) in running {
            if !alive(pid as u32) {
                self.db
                    .execute("UPDATE runs SET status = 'paused' WHERE work = ?1", params![work])
                    .map_err(err)?;
            }
        }
        let rows: Vec<(String, i64, Option<String>)> = {
            let mut st = self
                .db
                .prepare("SELECT work, updated, snapshot FROM runs WHERE status = 'paused' ORDER BY updated DESC")
                .map_err(err)?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(err)?
                .collect::<Result<_, _>>()
                .map_err(err)?
        };
        let note = |work: &str, path: &str| -> Result<Option<String>, String> {
            self.db
                .query_row(
                    "SELECT body FROM notes WHERE work = ?1 AND path = ?2",
                    params![work, path],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)
        };
        let mut out = Vec::new();
        for (work, updated, snapshot) in rows {
            let handoff = self
                .db
                .query_row(
                    "SELECT body FROM checkpoints WHERE work = ?1 ORDER BY id DESC LIMIT 1",
                    params![work],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?;
            out.push(Paused {
                state_md: note(&work, "state.md")?,
                plan_md: note(&work, "plan.md")?,
                handoff,
                snapshot: snapshot.unwrap_or_default(),
                work,
                updated,
            });
        }
        Ok(out)
    }

    /// Take the current work for process `pid`: a new epoch, status
    /// "running". Another process holding it stops being able to write.
    pub fn claim(&mut self, pid: u32) -> Result<i64, String> {
        let epoch: i64 = self
            .db
            .query_row("SELECT coalesce(max(epoch), 0) + 1 FROM runs", [], |r| r.get(0))
            .map_err(err)?;
        self.db
            .execute(
                "INSERT INTO runs (work, pid, epoch, status, snapshot, updated) VALUES (?1, ?2, ?3, 'running', NULL, ?4)
                 ON CONFLICT(work) DO UPDATE SET pid = ?2, epoch = ?3, status = 'running', updated = ?4",
                params![self.work, pid as i64, epoch, now()],
            )
            .map_err(err)?;
        self.epoch = epoch;
        Ok(epoch)
    }

    /// Whether this process still holds the work (when it claimed one).
    fn guard(&self) -> Result<(), String> {
        if self.epoch == 0 {
            return Ok(());
        }
        let now_epoch: Option<i64> = self
            .db
            .query_row("SELECT epoch FROM runs WHERE work = ?1", params![self.work], |r| {
                r.get(0)
            })
            .optional()
            .map_err(err)?;
        if now_epoch != Some(self.epoch) {
            return Err("việc này đã được một Yui khác nhận; Yui này không ghi nữa".into());
        }
        Ok(())
    }

    /// Where the work is now (JSON from the caller), at most 7 MiB.
    pub fn snapshot(&self, state: &str) -> Result<(), String> {
        self.guard()?;
        let mut s = state;
        if s.len() > SNAPSHOT_MAX {
            let mut cut = SNAPSHOT_MAX;
            while !s.is_char_boundary(cut) {
                cut -= 1;
            }
            s = &s[..cut];
        }
        self.db
            .execute(
                "UPDATE runs SET snapshot = ?1, updated = ?2 WHERE work = ?3",
                params![s, now(), self.work],
            )
            .map_err(err)?;
        Ok(())
    }

    /// The work stops cleanly ("idle"), or is set aside ("dropped").
    pub fn finish(&self, status: &str) -> Result<(), String> {
        self.guard()?;
        self.db
            .execute(
                "UPDATE runs SET status = ?1, updated = ?2 WHERE work = ?3",
                params![status, now(), self.work],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Set another work aside (an older paused one nobody took up).
    pub fn drop_work(&self, work: &str) -> Result<(), String> {
        self.db
            .execute(
                "UPDATE runs SET status = 'dropped', updated = ?1 WHERE work = ?2 AND status = 'paused'",
                params![now(), work],
            )
            .map_err(err)?;
        Ok(())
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
        self.guard()?;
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
        self.guard()?;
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
    fn a_crashed_run_is_paused_and_offered_back() {
        let path = std::env::temp_dir().join(format!("yui-mem-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let mut m = Memory::open(&path, "live-1").unwrap();
            m.claim(111).unwrap();
            m.write("state.md", "đang điền ô thứ 3").unwrap();
            m.snapshot("{\"request\":\"điền form\"}").unwrap();
            // Killed here: no finish().
        }
        let m = Memory::open(&path, "live-2").unwrap();
        // 111 still runs: nothing to recover yet.
        assert!(m.recover(|pid| pid == 111).unwrap().is_empty());
        // 111 is gone: the work is paused, with its state.
        let p = m.recover(|_| false).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].work, "live-1");
        assert_eq!(p[0].state_md.as_deref(), Some("đang điền ô thứ 3"));
        assert!(p[0].snapshot.contains("điền form"));
        // Picked up by the new process: running again under a new epoch.
        let mut m = m;
        m.set_work("live-1");
        m.claim(222).unwrap();
        assert!(m.recover(|_| true).unwrap().is_empty());
        m.finish("idle").unwrap();
        assert!(m.recover(|_| false).unwrap().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn two_processes_cannot_write_one_work() {
        let path = std::env::temp_dir().join(format!("yui-mem2-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut a = Memory::open(&path, "w").unwrap();
        a.claim(1).unwrap();
        a.write("state.md", "a").unwrap();
        let mut b = Memory::open(&path, "w").unwrap();
        b.claim(2).unwrap();
        b.write("state.md", "b").unwrap();
        // a lost the work: its writes are refused.
        assert!(a.write("state.md", "a2").is_err());
        assert!(a.snapshot("{}").is_err());
        assert_eq!(b.read("state.md").unwrap().as_deref(), Some("b"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn snapshots_are_capped() {
        let mut m = Memory::in_memory("w").unwrap();
        m.claim(1).unwrap();
        m.snapshot(&"é".repeat(SNAPSHOT_MAX)).unwrap();
        let n: i64 =
            m.db.query_row("SELECT length(CAST(snapshot AS BLOB)) FROM runs", [], |r| r.get(0))
                .unwrap();
        assert!(n as usize <= SNAPSHOT_MAX);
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

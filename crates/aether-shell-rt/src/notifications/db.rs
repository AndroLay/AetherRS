//! A cheap "is there anything new?" for Windows notifications. Listing them through the official API makes Windows
//! look up every app again and write to its database, which looks like a change and would cause the next read.
//! This only asks the database for its newest toast, read-only, with the SQLite that ships with Windows.

use std::ffi::{c_char, c_int, c_void, CString};

use windows::core::{s, w, PCSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

type Db = *mut c_void;
type Stmt = *mut c_void;
type OpenV2 = unsafe extern "system" fn(*const c_char, *mut Db, c_int, *const c_char) -> c_int;
type PrepareV2 = unsafe extern "system" fn(Db, *const c_char, c_int, *mut Stmt, *mut *const c_char) -> c_int;
type OnStmt = unsafe extern "system" fn(Stmt) -> c_int;
type OnDb = unsafe extern "system" fn(Db) -> c_int;
type Column = unsafe extern "system" fn(Stmt, c_int) -> i64;
type BusyTimeout = unsafe extern "system" fn(Db, c_int) -> c_int;

const SQLITE_ROW: c_int = 100;
const SQLITE_OPEN_READONLY: c_int = 1;
const NEWEST: &str = "SELECT ifnull(max(\"Order\"),0), ifnull(max(Id),0), count(*) FROM Notification WHERE Type='toast'";

struct Api {
    open: OpenV2,
    prepare: PrepareV2,
    step: OnStmt,
    reset: OnStmt,
    finalize: OnStmt,
    column: Column,
    close: OnDb,
    busy: BusyTimeout,
}

fn api() -> Option<Api> {
    // SAFETY: a system DLL from System32 only; every export is checked and has the documented C signature.
    unsafe {
        let m = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        unsafe fn get<T: Copy>(m: HMODULE, name: PCSTR) -> Option<T> {
            let p = unsafe { GetProcAddress(m, name) }?;
            debug_assert_eq!(std::mem::size_of::<T>(), std::mem::size_of_val(&p));
            // SAFETY: callers name the documented type of the function, and it is as large as a pointer.
            Some(unsafe { std::mem::transmute_copy::<_, T>(&p) })
        }
        Some(Api {
            open: get(m, s!("sqlite3_open_v2"))?,
            prepare: get(m, s!("sqlite3_prepare_v2"))?,
            step: get(m, s!("sqlite3_step"))?,
            reset: get(m, s!("sqlite3_reset"))?,
            finalize: get(m, s!("sqlite3_finalize"))?,
            column: get(m, s!("sqlite3_column_int64"))?,
            close: get(m, s!("sqlite3_close"))?,
            busy: get(m, s!("sqlite3_busy_timeout"))?,
        })
    }
}

/// Newest order number, highest id and number of stored toasts. Any new or removed toast changes it.
pub type Stamp = (i64, i64, i64);

pub struct ToastProbe {
    api: Api,
    db: Db,
    stmt: Stmt,
}

impl ToastProbe {
    /// None when the database cannot be read; the caller then lists notifications the ordinary way.
    pub fn open(path: &std::path::Path) -> Option<Self> {
        let file = CString::new(path.to_str()?).ok()?;
        let sql = CString::new(NEWEST).ok()?;
        let mut p = ToastProbe { api: api()?, db: std::ptr::null_mut(), stmt: std::ptr::null_mut() };
        // SAFETY: NUL-terminated strings that live for the calls; Drop releases whatever was opened.
        unsafe {
            if (p.api.open)(file.as_ptr(), &mut p.db, SQLITE_OPEN_READONLY, std::ptr::null()) != 0 {
                return None;
            }
            (p.api.busy)(p.db, 50);
            if (p.api.prepare)(p.db, sql.as_ptr(), -1, &mut p.stmt, std::ptr::null_mut()) != 0 {
                return None;
            }
        }
        Some(p)
    }

    /// Windows' own database of the signed-in user.
    pub fn open_system() -> Option<Self> {
        let base = std::env::var_os("LOCALAPPDATA")?;
        Self::open(&std::path::Path::new(&base).join(r"Microsoft\Windows\Notifications\wpndatabase.db"))
    }

    pub fn stamp(&self) -> Option<Stamp> {
        // SAFETY: the statement is valid while self lives; reset ends the read so the database is never held.
        unsafe {
            let row = (self.api.step)(self.stmt) == SQLITE_ROW;
            let s = row.then(|| ((self.api.column)(self.stmt, 0), (self.api.column)(self.stmt, 1), (self.api.column)(self.stmt, 2)));
            (self.api.reset)(self.stmt);
            s
        }
    }
}

impl Drop for ToastProbe {
    fn drop(&mut self) {
        // SAFETY: both accept null; each handle is released once.
        unsafe {
            (self.api.finalize)(self.stmt);
            (self.api.close)(self.db);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exec(path: &std::path::Path, sql: &[&str]) {
        let a = api().unwrap();
        let file = CString::new(path.to_str().unwrap()).unwrap();
        unsafe {
            let mut db = std::ptr::null_mut();
            assert_eq!((a.open)(file.as_ptr(), &mut db, 2 | 4, std::ptr::null()), 0);
            for q in sql {
                let q = CString::new(*q).unwrap();
                let mut st = std::ptr::null_mut();
                assert_eq!((a.prepare)(db, q.as_ptr(), -1, &mut st, std::ptr::null_mut()), 0, "{q:?}");
                (a.step)(st);
                (a.finalize)(st);
            }
            (a.close)(db);
        }
    }

    #[test]
    fn only_a_new_or_removed_toast_changes_the_stamp() {
        let d = std::env::temp_dir().join(format!("aether-notifdb-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("n.db");
        exec(&f, &[
            "PRAGMA journal_mode=WAL",
            "CREATE TABLE Notification (\"Order\" INTEGER PRIMARY KEY, Id INTEGER, Type TEXT, Payload TEXT)",
        ]);
        let p = ToastProbe::open(&f).unwrap();
        assert_eq!(p.stamp(), Some((0, 0, 0)));
        exec(&f, &["INSERT INTO Notification VALUES (7, 70, 'toast', 'a')"]);
        let one = p.stamp();
        assert_eq!(one, Some((7, 70, 1)));
        // Badges, tiles and rewrites of the same toast are not news.
        exec(&f, &["INSERT INTO Notification VALUES (8, 80, 'tile', 'b')", "UPDATE Notification SET Payload='c' WHERE Id=70"]);
        assert_eq!(p.stamp(), one);
        exec(&f, &["INSERT INTO Notification VALUES (9, 90, 'toast', 'd')"]);
        assert_eq!(p.stamp(), Some((9, 90, 2)));
        exec(&f, &["DELETE FROM Notification WHERE Id=70"]);
        assert_eq!(p.stamp(), Some((9, 90, 1)));
        drop(p);
        let _ = std::fs::remove_dir_all(&d);
        assert!(!d.exists(), "the database was still held open");
    }

    #[test]
    fn a_missing_database_is_no_error() {
        assert!(ToastProbe::open(std::path::Path::new(r"C:\no\such\file.db")).is_none());
    }
}

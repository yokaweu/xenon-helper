//! Очистка: поиск временных файлов и перенос их в Корзину.
//!
//! Xenon Helper ничего не удаляет навсегда: файлы переносятся в Корзину штатным механизмом Windows,
//! и любой из них можно восстановить. Затрагиваются только папки текущего пользователя
//! из списка ниже; ссылки и точки соединения (junction) не открываются, чтобы не выйти за их пределы.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub struct Target {
    pub id: &'static str,
    pub icon: char,
    pub title: &'static str,
    pub explain: &'static str,
    dirs: fn() -> Vec<PathBuf>,
    /// Брать только то, что не менялось дольше этого срока.
    min_age: Duration,
}

pub struct Found {
    pub entries: Vec<PathBuf>,
    pub bytes: u64,
    pub files: u64,
}

fn local(sub: &str) -> Vec<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|b| vec![PathBuf::from(b).join(sub)])
        .unwrap_or_default()
}

pub fn targets() -> Vec<Target> {
    vec![
        Target {
            id: "temp",
            icon: '\u{E7C3}',
            title: "Временные файлы",
            explain: "Программы и установщики оставляют их в папке TEMP и часто забывают удалить. Берутся только файлы, которые не менялись больше суток, чтобы не задеть работающие программы.",
            dirs: || std::env::var_os("TEMP").map(|t| vec![PathBuf::from(t)]).unwrap_or_default(),
            min_age: Duration::from_secs(24 * 3600),
        },
        Target {
            id: "crashdumps",
            icon: '\u{E7BA}',
            title: "Дампы сбоев программ",
            explain: "Снимки памяти программ, которые когда-то вылетели. Нужны только разработчикам, а занимать могут гигабайты.",
            dirs: || local("CrashDumps"),
            min_age: Duration::from_secs(3600),
        },
        Target {
            id: "wer",
            icon: '\u{E9D9}',
            title: "Отчёты об ошибках Windows",
            explain: "Отчёты, которые Windows собирала для отправки в Microsoft. Уже отправленные и неотправленные отчёты больше не нужны.",
            dirs: || {
                let mut v = local(r"Microsoft\Windows\WER\ReportArchive");
                v.extend(local(r"Microsoft\Windows\WER\ReportQueue"));
                v
            },
            min_age: Duration::from_secs(3600),
        },
    ]
}

fn is_link(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_type().is_symlink() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// Размер, число файлов и самое позднее время изменения внутри.
fn measure(path: &Path) -> (u64, u64, SystemTime) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return (0, 0, SystemTime::now());
    };
    let mtime = meta.modified().unwrap_or_else(|_| SystemTime::now());
    if is_link(&meta) {
        return (0, 0, SystemTime::now()); // ссылки не трогаем
    }
    if meta.is_file() {
        return (meta.len(), 1, mtime);
    }
    let mut total = (0u64, 0u64, mtime);
    if let Ok(rd) = std::fs::read_dir(path) {
        for e in rd.flatten() {
            let (b, f, t) = measure(&e.path());
            total.0 += b;
            total.1 += f;
            total.2 = total.2.max(t);
        }
    }
    total
}

pub fn scan(t: &Target) -> Found {
    let now = SystemTime::now();
    let mut found = Found { entries: Vec::new(), bytes: 0, files: 0 };
    for dir in (t.dirs)() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
            if is_link(&meta) {
                continue;
            }
            let (bytes, files, newest) = measure(&p);
            let old_enough = now.duration_since(newest).map(|d| d >= t.min_age).unwrap_or(false);
            if old_enough && (bytes > 0 || files > 0 || meta.is_dir()) {
                found.entries.push(p);
                found.bytes += bytes;
                found.files += files;
            }
        }
    }
    found
}

fn wide_multi(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let mut v: Vec<u16> = p.as_os_str().encode_wide().collect();
    v.push(0);
    v.push(0);
    v
}

/// Переносит путь в Корзину. Возвращает true, если путь больше не существует.
fn to_recycle_bin(p: &Path) -> bool {
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, SHFILEOPSTRUCTW};
    const FO_DELETE: u32 = 3;
    const FOF_SILENT: u16 = 0x4;
    const FOF_NOCONFIRMATION: u16 = 0x10;
    const FOF_ALLOWUNDO: u16 = 0x40;
    const FOF_NOERRORUI: u16 = 0x400;
    let from = wide_multi(p);
    unsafe {
        let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
        op.wFunc = FO_DELETE as _;
        op.pFrom = from.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as _;
        SHFileOperationW(&mut op);
    }
    std::fs::symlink_metadata(p).is_err()
}

pub struct CleanResult {
    pub moved: usize,
    pub skipped: usize,
}

/// Переносит найденное в Корзину. Занятые файлы пропускаются.
pub fn clean(entries: &[PathBuf]) -> CleanResult {
    let mut r = CleanResult { moved: 0, skipped: 0 };
    for p in entries {
        if to_recycle_bin(p) {
            r.moved += 1;
        } else {
            r.skipped += 1;
        }
    }
    r
}

/// Размер и число объектов в Корзине.
pub fn recycle_bin_size() -> (u64, u64) {
    use windows_sys::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    unsafe {
        let mut info: SHQUERYRBINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHQUERYRBINFO>() as u32;
        if SHQueryRecycleBinW(std::ptr::null(), &mut info) == 0 {
            (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64)
        } else {
            (0, 0)
        }
    }
}

pub fn human_size(b: u64) -> String {
    let f = b as f64;
    let s = if f >= 1024f64.powi(3) {
        format!("{:.1} ГБ", f / 1024f64.powi(3))
    } else if f >= 1024f64.powi(2) {
        format!("{:.0} МБ", f / 1024f64.powi(2))
    } else if f >= 1024.0 {
        format!("{:.0} КБ", f / 1024.0)
    } else {
        format!("{b} Б")
    };
    s.replace('.', ",")
}

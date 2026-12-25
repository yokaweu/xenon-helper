//! Папки, закреплённые в левой части Проводника («Быстрый доступ»).
//!
//! Xenon Helper открепляет и закрепляет их теми же командами, что и правая кнопка мыши в Проводнике.
//! Сами папки и файлы не меняются. Перед откреплением папка записывается в explorer-pins.json,
//! поэтому её можно вернуть. После каждой команды список читается заново: если Windows
//! не выполнила её, об этом говорится, а не считается сделанным.

use crate::backup::app_dir;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use windows::core::{Interface, BSTR, VARIANT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{Folder, Folder2, FolderItem, FolderItem2, IShellDispatch, Shell};

/// Закреплённые и часто используемые папки.
const FREQUENT: &str = "shell:::{3936E9E4-D92C-4EEE-A85A-BC16D5EA0819}";
/// «Быстрый доступ» целиком, вместе с недавними файлами.
const QUICK_ACCESS: &str = "shell:::{679F85CB-0220-4080-B29B-5540CC05AAB6}";

#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    pub path: String,
    pub name: String,
    /// Закреплена сейчас. Если нет, её открепил Xenon Helper и может вернуть.
    pub shown: bool,
}

/// Папка, которую открепил Xenon Helper.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase")]
struct Unpinned {
    path: String,
    name: String,
    /// Каким по счёту был этот значок: в том же порядке папки и возвращаются.
    position: usize,
}

/// Действия и чтение идут строго по одному: запись отката не перемешается, а список не устареет.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('\\').to_lowercase() == b.trim_end_matches('\\').to_lowercase()
}

// -------------------------------------------------------------- запись отката

fn file() -> std::path::PathBuf {
    app_dir().join("explorer-pins.json")
}

fn load() -> Result<Vec<Unpinned>, String> {
    match std::fs::read_to_string(file()) {
        Ok(s) => serde_json::from_str(&s)
            .map_err(|_| format!("Список откреплённых папок повреждён, Xenon Helper его не меняет: {}", file().display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("Не удалось прочитать список откреплённых папок: {e}")),
    }
}

fn save(list: &[Unpinned]) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(app_dir())?;
        let tmp = file().with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(list)?)?;
        std::fs::rename(&tmp, file())
    };
    write().map_err(|e| format!("Не удалось сохранить список откреплённых папок: {e}"))
}

fn forget(path: &str) -> Result<(), String> {
    let mut list = load()?;
    list.retain(|u| !same(&u.path, path));
    save(&list)
}

/// Закреплённые сейчас папки вместе с теми, что открепил Xenon Helper, на прежних местах.
fn merge(pinned: Vec<(String, String)>, mut unpinned: Vec<Unpinned>) -> Vec<Pin> {
    let mut out: Vec<Pin> = pinned.into_iter().map(|(path, name)| Pin { path, name, shown: true }).collect();
    unpinned.sort_by_key(|u| u.position);
    for u in unpinned {
        if !out.iter().any(|p| same(&p.path, &u.path)) {
            out.insert(u.position.min(out.len()), Pin { path: u.path, name: u.name, shown: false });
        }
    }
    out
}

// ------------------------------------------------------------ команды Проводника

/// Выполняет работу в отдельном потоке, как того требуют компоненты Проводника.
fn with_shell<T: Send>(work: impl FnOnce(&IShellDispatch) -> Result<T, String> + Send) -> Result<T, String> {
    std::thread::scope(|s| {
        s.spawn(|| unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(|e| e.message())?;
            let result = CoCreateInstance::<_, IShellDispatch>(&Shell, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("Проводник не ответил: {}", e.message()))
                .and_then(|shell| work(&shell));
            CoUninitialize();
            result
        })
        .join()
        .unwrap_or_else(|_| Err("Не удалось обратиться к Проводнику.".into()))
    })
}

fn namespace(shell: &IShellDispatch, path: &str) -> windows::core::Result<Folder> {
    unsafe { shell.NameSpace(&VARIANT::from(path)) }
}

/// Закреплённые папки из одного раздела Проводника.
fn pinned_in(shell: &IShellDispatch, place: &str) -> windows::core::Result<Vec<(FolderItem, String, String)>> {
    let mut out = Vec::new();
    unsafe {
        let items = namespace(shell, place)?.Items()?;
        for i in 0..items.Count()? {
            let Ok(item) = items.Item(&VARIANT::from(i)) else { continue };
            if !item.IsFolder().is_ok_and(|b| b.as_bool()) {
                continue;
            }
            let pinned = item
                .cast::<FolderItem2>()
                .and_then(|x| x.ExtendedProperty(&BSTR::from("System.Home.IsPinned")))
                .is_ok_and(|v| bool::try_from(&v).unwrap_or(false));
            let (Ok(path), Ok(name)) = (item.Path(), item.Name()) else { continue };
            // Только настоящие папки: у виртуальных разделов вместо пути стоит «::{…}».
            if pinned && !path.is_empty() && !path.to_string().starts_with("::") {
                out.push((item, path.to_string(), name.to_string()));
            }
        }
    }
    Ok(out)
}

fn pinned(shell: &IShellDispatch) -> Result<Vec<(String, String)>, String> {
    let strip = |v: Vec<(FolderItem, String, String)>| v.into_iter().map(|(_, p, n)| (p, n)).collect::<Vec<_>>();
    match pinned_in(shell, FREQUENT) {
        Ok(v) if !v.is_empty() => Ok(strip(v)),
        _ => pinned_in(shell, QUICK_ACCESS)
            .map(strip)
            .map_err(|_| "Не удалось прочитать закреплённые папки: Проводник не дал их список.".to_string()),
    }
}

fn is_pinned(shell: &IShellDispatch, path: &str) -> Result<bool, String> {
    Ok(pinned(shell)?.iter().any(|(p, _)| same(p, path)))
}

/// Ждёт, пока Проводник выполнит команду, и возвращает, получилось ли.
fn wait_pinned(shell: &IShellDispatch, path: &str, want: bool) -> Result<bool, String> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, PM_REMOVE};
    let until = Instant::now() + Duration::from_millis(2000);
    loop {
        // Командам Проводника нужна очередь сообщений в этом потоке.
        unsafe {
            let mut msg = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if is_pinned(shell, path)? == want {
            return Ok(true);
        }
        if Instant::now() >= until {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// «Закрепить на панели быстрого доступа» для папки. В части сборок Windows 11 та же команда
/// на закреплённой папке открепляет её.
fn invoke_pin(shell: &IShellDispatch, path: &str) -> windows::core::Result<()> {
    unsafe { namespace(shell, path)?.cast::<Folder2>()?.Self_()?.InvokeVerb(&VARIANT::from("pintohome")) }
}

fn unpin(shell: &IShellDispatch, path: &str) -> Result<(), String> {
    let now = pinned(shell)?;
    let Some(position) = now.iter().position(|(p, _)| same(p, path)) else { return Ok(()) };

    // 1. Сначала запоминаем, как вернуть. Если не удалось, ничего не меняем.
    let mut list = load()?;
    list.retain(|u| !same(&u.path, path));
    // Место считаем вместе с уже откреплёнными, чтобы порядок не сбивался.
    let shift = list.iter().filter(|u| u.position <= position).count();
    list.push(Unpinned { path: now[position].0.clone(), name: now[position].1.clone(), position: position + shift });
    save(&list)?;

    // 2. Открепляем и проверяем, что папка действительно ушла.
    for place in [FREQUENT, QUICK_ACCESS] {
        let Ok(items) = pinned_in(shell, place) else { continue };
        if let Some((item, ..)) = items.iter().find(|(_, p, _)| same(p, path)) {
            unsafe {
                let _ = item.InvokeVerb(&VARIANT::from("unpinfromhome"));
            }
            if wait_pinned(shell, path, false)? {
                return Ok(());
            }
        }
    }
    if is_pinned(shell, path)? && invoke_pin(shell, path).is_ok() && wait_pinned(shell, path, false)? {
        return Ok(());
    }
    forget(path)?;
    Err(format!(
        "Windows не дала открепить «{}». Сделайте это в Проводнике: правая кнопка на папке, «Открепить от панели быстрого доступа».",
        now[position].1
    ))
}

fn pin(shell: &IShellDispatch, path: &str, name: &str) -> Result<(), String> {
    if !is_pinned(shell, path)? {
        if !std::path::Path::new(path).is_dir() {
            return Err(format!("Папки «{name}» больше нет на диске, закрепить нечего: {path}"));
        }
        let _ = invoke_pin(shell, path);
        if !wait_pinned(shell, path, true)? {
            return Err(format!(
                "Windows не дала закрепить «{name}». Сделайте это в Проводнике: правая кнопка на папке, «Закрепить на панели быстрого доступа»."
            ));
        }
    }
    forget(path)
}

// --------------------------------------------------------- для страницы «Проводник»

/// Читает список. Ничего не меняет. Вызывать в фоне.
pub fn scan() -> Result<Vec<Pin>, String> {
    let _guard = one_at_a_time();
    let unpinned = load()?;
    with_shell(pinned).map(|now| merge(now, unpinned))
}

pub fn set_shown(p: &Pin, shown: bool) -> Result<(), String> {
    let _guard = one_at_a_time();
    with_shell(|s| if shown { pin(s, &p.path, &p.name) } else { unpin(s, &p.path) })
}

fn all_ok(errors: Vec<String>) -> Result<(), String> {
    if errors.is_empty() { Ok(()) } else { Err(errors.join(" ")) }
}

/// Открепляет всё, кроме папки «Загрузки».
pub fn keep_only_downloads() -> Result<(), String> {
    let _guard = one_at_a_time();
    with_shell(|s| {
        let downloads = unsafe {
            namespace(s, "shell:Downloads")
                .and_then(|f| f.cast::<Folder2>()?.Self_()?.Path())
                .map_err(|_| "Не удалось найти папку «Загрузки», закреплённые папки не изменены.".to_string())?
                .to_string()
        };
        let list = pinned(s)?;
        all_ok(list.iter().filter(|(p, _)| !same(p, &downloads)).filter_map(|(p, _)| unpin(s, p).err()).collect())
    })
}

/// Есть ли откреплённые папки, которые можно вернуть.
pub fn changed() -> bool {
    load().map_or(true, |l| !l.is_empty())
}

/// Закрепляет обратно всё, что открепил Xenon Helper, в прежнем порядке.
pub fn restore_all() -> Result<(), String> {
    let _guard = one_at_a_time();
    let mut list = load()?;
    if list.is_empty() {
        return Ok(());
    }
    list.sort_by_key(|u| u.position);
    with_shell(|s| all_ok(list.iter().filter_map(|u| pin(s, &u.path, &u.name).err()).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpinned_folders_stay_in_place() {
        let now = vec![("C:\\U\\Downloads".to_string(), "Загрузки".to_string())];
        let u = |p: &str, position| Unpinned { path: p.into(), name: p.into(), position };
        let got = merge(now, vec![u("C:\\U\\Pictures", 2), u("C:\\U\\Desktop", 0), u("c:\\u\\downloads\\", 1)]);
        let names: Vec<_> = got.iter().map(|p| (p.path.as_str(), p.shown)).collect();
        assert_eq!(names, [("C:\\U\\Desktop", false), ("C:\\U\\Downloads", true), ("C:\\U\\Pictures", false)]);
    }

    /// Настоящая проверка на ПК с Windows: открепляет первую папку и закрепляет обратно.
    #[test]
    #[ignore = "меняет закреплённые папки Проводника и возвращает их"]
    fn pin_roundtrip_real() {
        let before = scan().unwrap();
        println!("{before:?}");
        let p = before.iter().find(|p| p.shown).expect("нет закреплённых папок").clone();
        set_shown(&p, false).unwrap();
        assert!(scan().unwrap().iter().any(|x| x.path == p.path && !x.shown));
        set_shown(&p, true).unwrap();
        assert!(scan().unwrap().iter().any(|x| x.path == p.path && x.shown));
    }
}

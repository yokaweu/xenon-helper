//! Автозагрузка: те же переключатели, что в Диспетчере задач.
//!
//! Программы не удаляются из автозагрузки: Windows хранит отметку «отключено» в ключе
//! StartupApproved, а сама запись остаётся на месте. Перед первым изменением Xenon Helper
//! сохраняет исходную отметку в startup-backup.json, «Вернуть всё как было» восстанавливает её.
//! Записи всех пользователей (HKLM, общая папка) меняются через запрос UAC.

use crate::backup::app_dir;
use crate::system::{self, Kind, Root};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Source {
    UserRun,
    MachineRun,
    MachineRun32,
    UserFolder,
    CommonFolder,
    /// Приложение из Microsoft Store (Teams, Copilot, WhatsApp): отметка хранится в ключе самого приложения.
    StoreTask,
}

impl Source {
    fn root(self) -> Root {
        match self {
            Source::UserRun | Source::UserFolder | Source::StoreTask => Root::User,
            _ => Root::Machine,
        }
    }

    fn approved_key(self) -> String {
        let sub = match self {
            Source::UserRun | Source::MachineRun => "Run",
            Source::MachineRun32 => "Run32",
            Source::UserFolder | Source::CommonFolder => "StartupFolder",
            Source::StoreTask => "",
        };
        format!(r"{APPROVED}\{sub}")
    }

    fn tag(self) -> &'static str {
        match self {
            Source::UserRun => "user-run",
            Source::MachineRun => "machine-run",
            Source::MachineRun32 => "machine-run32",
            Source::UserFolder => "user-folder",
            Source::CommonFolder => "common-folder",
            Source::StoreTask => "store-task",
        }
    }

    pub fn needs_admin(self) -> bool {
        self.root() == Root::Machine
    }
}

pub struct Entry {
    pub source: Source,
    /// Имя значения в Run или имя файла в папке «Автозагрузка».
    pub name: String,
    /// Что запускается: команда, файл или ключ задачи приложения Store.
    pub command: String,
    pub enabled: bool,
    /// Объяснение для известных программ.
    pub hint: Option<&'static str>,
    /// Защищённая запись (значок Безопасности Windows): Xenon Helper её не трогает.
    pub protected: bool,
    /// Xenon Helper уже менял эту запись, исходная отметка сохранена.
    pub changed: bool,
    /// Запись осталась, а самой программы на диске уже нет: запускаться нечему.
    pub missing: bool,
}

impl Entry {
    fn key(&self) -> String {
        match self.source {
            Source::StoreTask => format!("{}|{}", self.source.tag(), self.command),
            _ => format!("{}|{}", self.source.tag(), self.name),
        }
    }
}

fn is_enabled(bytes: Option<Vec<u8>>) -> bool {
    bytes.and_then(|b| b.first().copied()).is_none_or(|b| b & 1 == 0)
}

fn hint(name: &str, command: &str) -> Option<&'static str> {
    // Сравниваем начала слов в имени и в имени файла: папки пользователя и «login» не должны совпасть.
    let file = command.split(".exe").next().unwrap_or(command).rsplit(['\\', '/']).next().unwrap_or(command);
    let s = format!("{name} {file}").to_lowercase();
    const TEAMS: &str = "Microsoft Teams. Нужен только для работы или учёбы.";
    const LOGITECH: &str = "Утилита Logitech для мыши и клавиатуры. Без неё могут сброситься настройки DPI и кнопок.";
    let known: &[(&str, &str)] = &[
        ("steam", "Steam. Если нужен сразу после входа (друзья, загрузки), оставьте. Иначе он откроется при запуске игры."),
        ("discord", "Discord. Отключение не мешает запускать его вручную, просто он не будет висеть в фоне с самого старта."),
        ("epic", "Epic Games Launcher. Запускается сам, когда вы открываете игру из Epic."),
        ("onedrive", "OneDrive. Если не храните файлы в облаке Microsoft, можно отключить."),
        ("msteams", TEAMS),
        ("teams", TEAMS),
        ("spotify", "Spotify. Откроется, когда понадобится."),
        ("telegram", "Telegram. Отключите, если уведомления сразу после включения ПК не нужны."),
        ("nvidia", "Компонент драйвера NVIDIA. Обычно лучше оставить."),
        ("rtkaud", "Панель звука Realtek. Нужна для эффектов и разъёмов на передней панели, лучше оставить."),
        ("realtek", "Компонент звука Realtek. Лучше оставить."),
        ("razer", "Утилита Razer для мыши и клавиатуры. Без неё могут не работать подсветка и макросы."),
        ("lghub", LOGITECH),
        ("logitech", LOGITECH),
        ("logioptions", LOGITECH),
        ("microsoftedge", "Microsoft Edge. Отключение убирает фоновый запуск браузера."),
        ("opera", "Браузер Opera. Отключение убирает фоновый запуск браузера."),
        ("yandex", "Яндекс Браузер или его помощник. Можно отключить."),
        ("battle", "Battle.net. Откроется при запуске игры."),
        ("faceit", "Клиент FACEIT. Нужен перед матчем, можно запускать вручную."),
        ("obs64", "OBS Studio. Отключите, если не стримите каждый день."),
    ];
    known
        .iter()
        .find(|(k, _)| s.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(k)))
        .map(|(_, t)| *t)
}

fn startup_folder(common: bool) -> Option<std::path::PathBuf> {
    let base = if common { std::env::var("ProgramData").ok()? } else { std::env::var("APPDATA").ok()? };
    Some(std::path::PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs\Startup"))
}

/// Читает все записи автозагрузки. Только чтение, без прав администратора.
pub fn scan() -> Vec<Entry> {
    let mut out = Vec::new();
    let run = r"Software\Microsoft\Windows\CurrentVersion\Run";
    let run32 = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    for (source, root, path) in [
        (Source::UserRun, Root::User, run),
        (Source::MachineRun, Root::Machine, run),
        (Source::MachineRun32, Root::Machine, run32),
    ] {
        for (name, command) in system::reg_string_values(root, path) {
            let enabled = is_enabled(system::reg_binary(source.root(), &source.approved_key(), &name));
            let protected = name.eq_ignore_ascii_case("SecurityHealth");
            let hint = if protected { Some("Значок «Безопасность Windows» в трее. Xenon Helper не трогает защиту Windows.") } else { hint(&name, &command) };
            out.push(Entry { source, name, command, enabled, hint, protected, changed: false, missing: false });
        }
    }
    for (source, common) in [(Source::UserFolder, false), (Source::CommonFolder, true)] {
        let Some(dir) = startup_folder(common) else { continue };
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for f in rd.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let command = f.path().display().to_string();
            let enabled = is_enabled(system::reg_binary(source.root(), &source.approved_key(), &name));
            let hint = hint(&name, &command);
            out.push(Entry { source, name, command, enabled, hint, protected: false, changed: false, missing: false });
        }
    }
    out.extend(store_tasks());
    let backup = load_backup();
    for e in &mut out {
        e.changed = backup.contains_key(&e.key());
        e.missing = matches!(e.source, Source::UserRun | Source::MachineRun | Source::MachineRun32)
            && program_path(&e.command).is_some_and(|p| is_gone(&p));
    }
    out.sort_by_key(|e| (e.protected, e.name.to_lowercase()));
    out
}

/// Полный путь к программе из команды автозапуска. `None`, если путь неполный: тогда ничего не утверждаем.
fn program_path(command: &str) -> Option<std::path::PathBuf> {
    let cmd = expand_env(command.trim());
    let path = match cmd.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?.to_string(),
        None => {
            let end = cmd.to_ascii_lowercase().find(".exe")? + 4;
            cmd[..end].to_string()
        }
    };
    let b = path.as_bytes();
    (b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')).then(|| path.into())
}

/// Подставляет переменные вида %ProgramFiles%. Неизвестные оставляет как есть.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        let Some(len) = rest[i + 1..].find('%') else { break };
        let name = &rest[i + 1..i + 1 + len];
        out.push_str(&rest[..i]);
        match std::env::var(name) {
            Ok(v) if !name.is_empty() => out.push_str(&v),
            _ => out.push_str(&rest[i..i + len + 2]),
        }
        rest = &rest[i + len + 2..];
    }
    out + rest
}

/// Файла точно нет. Если диск отключён или нет доступа, считаем, что программа на месте.
fn is_gone(path: &std::path::Path) -> bool {
    let disk_ready = path.ancestors().last().is_some_and(|root| root.exists());
    disk_ready && matches!(path.try_exists(), Ok(false))
}

/// Установлен ли пакет с таким семейством (Имя_издатель). После удаления приложения Windows
/// оставляет его ключ автозапуска, такие записи не показываем.
fn family_installed(packages: &[system::PackageInfo], family: &str) -> bool {
    packages.is_empty()
        || packages.iter().any(|p| {
            let n = &p.full_name;
            family.split_once('_').is_some_and(|(name, publisher)| {
                n.split('_').next().is_some_and(|x| x.eq_ignore_ascii_case(name))
                    && n.rsplit('_').next().is_some_and(|x| x.eq_ignore_ascii_case(publisher))
            })
        })
}

const STORE_TASKS: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

/// Задачи автозапуска приложений Store: AppModel\SystemAppData\<пакет>\<задача>, параметр State.
/// 0 и 1 означают «выключено», 2 «включено», 3 и 4 задаёт политика (такие не трогаем).
fn store_tasks() -> Vec<Entry> {
    let mut out = Vec::new();
    let packages = system::packages();
    for pkg in system::reg_subkeys(STORE_TASKS) {
        if !family_installed(&packages, &pkg) {
            continue;
        }
        for task in system::reg_subkeys(&format!(r"{STORE_TASKS}\{pkg}")) {
            let key = format!(r"{STORE_TASKS}\{pkg}\{task}");
            // Параметр State на этом уровне бывает только у задач автозапуска (StartupTask из манифеста).
            // Отметки UserEnabledStartupOnce и LastDisabledTime есть не у всех: у задач, которые
            // ни разу не включали, их нет, а Диспетчер задач всё равно их показывает.
            let Some(state) = system::reg_read(&key, "State").filter(|c| c.kind == Kind::DWord) else { continue };
            let enabled = match state.data.as_str() {
                "0" | "1" => false,
                "2" => true,
                _ => continue,
            };
            let name = store_title(&pkg);
            let hint = hint(&name, &pkg);
            out.push(Entry { source: Source::StoreTask, name, command: key, enabled, hint, protected: false, changed: false, missing: false });
        }
    }
    out
}

/// Понятное имя приложения Store из имени пакета вида Microsoft.Copilot_8wekyb3d8bbwe.
fn store_title(pkg: &str) -> String {
    let id = pkg.split('_').next().unwrap_or(pkg);
    let known = [
        ("Microsoft.GamingApp", "Xbox"),
        ("Microsoft.WindowsTerminal", "Терминал Windows"),
        ("Microsoft.ZuneMusic", "Медиаплеер"),
        ("Microsoft.Windows.Photos", "Фотографии"),
    ];
    if let Some((_, t)) = known.iter().find(|(k, _)| *k == id) {
        return t.to_string();
    }
    if let Some(a) = crate::apps::CATALOG.iter().find(|a| a.name == id) {
        return a.title.to_string();
    }
    id.rsplit('.').next().unwrap_or(id).to_string()
}

fn set_store_task(e: &Entry, enable: bool) -> Result<(), String> {
    let mut map = load_backup();
    let id = e.key();
    let fresh = !map.contains_key(&id);
    if fresh {
        let state = system::reg_read(&e.command, "State").ok_or("Эта запись уже исчезла из Windows.")?.data;
        map.insert(id.clone(), Original { root: Root::User, key: e.command.clone(), name: "State".into(), bytes: None, state: Some(state) });
        save_backup(&map)?;
    }
    let res = system::reg_write(&e.command, "State", &Kind::DWord, if enable { "2" } else { "1" });
    if res.is_err() && fresh {
        map.remove(&id);
        let _ = save_backup(&map);
    }
    res
}

// ------------------------------------------------------------------ бэкап

/// Исходная отметка StartupApproved: None значит, что отметки не было.
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase")]
struct Original {
    root: Root,
    key: String,
    name: String,
    bytes: Option<Vec<u8>>,
    /// Исходное состояние задачи приложения Store (параметр State).
    #[serde(default)]
    state: Option<String>,
}

fn backup_file() -> std::path::PathBuf {
    app_dir().join("startup-backup.json")
}

fn load_backup() -> BTreeMap<String, Original> {
    std::fs::read_to_string(backup_file())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_backup(map: &BTreeMap<String, Original>) -> Result<(), String> {
    std::fs::create_dir_all(app_dir()).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
    let tmp = backup_file().with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("Не удалось сохранить бэкап автозагрузки: {e}"))?;
    std::fs::rename(&tmp, backup_file()).map_err(|e| format!("Не удалось сохранить бэкап автозагрузки: {e}"))
}

/// Сколько записей автозагрузки Xenon Helper изменил.
pub fn changed_count() -> usize {
    load_backup().len()
}

/// Включает или отключает программу в автозагрузке, как Диспетчер задач.
pub fn set_enabled(e: &Entry, enable: bool) -> Result<(), String> {
    if e.protected {
        return Err("Эту запись Xenon Helper не меняет.".into());
    }
    if e.source == Source::StoreTask {
        return set_store_task(e, enable);
    }
    let root = e.source.root();
    let key = e.source.approved_key();
    let mut map = load_backup();
    let id = e.key();
    let fresh = !map.contains_key(&id);
    if fresh {
        map.insert(id.clone(), Original { root, key: key.clone(), name: e.name.clone(), bytes: system::reg_binary(root, &key, &e.name), state: None });
        save_backup(&map)?;
    }
    let mut bytes = vec![0u8; 12];
    if enable {
        bytes[0] = 0x02;
    } else {
        bytes[0] = 0x03;
        // Время отключения (FILETIME), как пишет Диспетчер задач.
        let ft = (chrono::Utc::now().timestamp() as u64 + 11_644_473_600) * 10_000_000;
        bytes[4..12].copy_from_slice(&ft.to_le_bytes());
    }
    let res = system::set_binary(root, &key, &e.name, &bytes);
    if res.is_err() && fresh {
        map.remove(&id);
        let _ = save_backup(&map);
    }
    res
}

/// Возвращает исходные отметки всех изменённых записей.
pub fn revert_all() -> Result<usize, String> {
    let mut map = load_backup();
    let mut done = 0;
    let mut err = None;
    for (id, o) in map.clone() {
        let r = match (&o.state, &o.bytes) {
            (Some(s), _) => system::reg_write(&o.key, &o.name, &Kind::DWord, s),
            (None, Some(b)) => system::set_binary(o.root, &o.key, &o.name, b),
            (None, None) => system::delete_value(o.root, &o.key, &o.name),
        };
        match r {
            Ok(()) => {
                map.remove(&id);
                done += 1;
            }
            Err(e) => {
                err = Some(e);
                // Пользователь отказал в правах: не показываем ему ещё десять таких же запросов.
                if o.root == Root::Machine {
                    break;
                }
            }
        }
    }
    save_backup(&map)?;
    match err {
        Some(e) => Err(e),
        None => Ok(done),
    }
}

#[cfg(test)]
mod tests {

    /// Проверка на настоящем ПК со своей пробной записью в HKCU Run (программы пользователя не трогает).
    #[test]
    #[ignore = "создаёт и удаляет пробную запись автозагрузки"]
    fn run_entry_roundtrip_real() {
        let run = r"Software\Microsoft\Windows\CurrentVersion\Run";
        let approved = Source::UserRun.approved_key();
        assert_eq!(changed_count(), 0, "бэкап автозагрузки должен быть пуст");
        system::reg_write(run, "XhCheck", &Kind::String, r"C:\Windows\System32\notepad.exe").unwrap();
        let get = || scan().into_iter().find(|e| e.name == "XhCheck").unwrap();
        let result = std::panic::catch_unwind(|| {
            assert!(get().enabled && !get().changed);
            set_enabled(&get(), false).unwrap();
            assert_eq!(system::reg_binary(Root::User, &approved, "XhCheck").unwrap()[0], 3);
            assert!(!get().enabled && get().changed);
            assert_eq!(revert_all().unwrap(), 1);
            assert!(system::reg_binary(Root::User, &approved, "XhCheck").is_none());
            assert!(get().enabled && !get().changed);
        });
        let _ = system::reg_delete_value(run, "XhCheck");
        let _ = system::reg_delete_value(&approved, "XhCheck");
        result.unwrap();
        println!("startup ok");
    }

    use super::*;

    #[test]
    fn state_and_hints() {
        assert!(is_enabled(None));
        assert!(is_enabled(Some(vec![2, 0])));
        assert!(!is_enabled(Some(vec![3, 0])));
        assert!(hint("Steam", r#""C:\Program Files (x86)\Steam\steam.exe" -silent"#).unwrap().starts_with("Steam"));
        assert!(hint("MicrosoftEdgeAutoLaunch_AB", "msedge.exe").unwrap().contains("Edge"));
        assert!(hint("Helper", r"C:\Users\steam\login\knowledge.exe").is_none());
    }

    #[test]
    fn finds_programs_that_are_gone() {
        let p = |s: &str| program_path(s).map(|p| p.display().to_string());
        assert_eq!(p(r#""C:\Program Files\A B\a.exe" -x"#).unwrap(), r"C:\Program Files\A B\a.exe");
        assert_eq!(p(r"C:\Program Files\A B\a.EXE --b c.exe").unwrap(), r"C:\Program Files\A B\a.EXE");
        assert_eq!(p("rundll32.exe x.dll,Run"), None);
        std::env::set_var("XH_TEST_DIR", r"C:\xh");
        assert_eq!(p(r"%XH_TEST_DIR%\a.exe").unwrap(), r"C:\xh\a.exe");
        assert_eq!(expand_env("50% и %НЕТ_ТАКОЙ%"), "50% и %НЕТ_ТАКОЙ%");
        assert!(!is_gone(&std::env::current_exe().unwrap()));
        assert!(is_gone(std::path::Path::new(r"C:\xh-no-such-file.exe")));
        assert!(!is_gone(std::path::Path::new(r"Q:\game.exe")), "отключённый диск не повод считать программу удалённой");
        let list = [system::PackageInfo { full_name: "Microsoft.Copilot_1.2_x64__8wekyb3d8bbwe".into(), root_folder: String::new() }];
        assert!(family_installed(&list, "Microsoft.Copilot_8wekyb3d8bbwe"));
        assert!(!family_installed(&list, "MSTeams_8wekyb3d8bbwe"));
    }

    /// Полный круг в настоящем реестре: выключить, проверить, вернуть.
    #[test]
    #[ignore = "меняет реестр: запускать только на тестовой машине"]
    fn disable_and_revert_roundtrip() {
        let run = r"Software\Microsoft\Windows\CurrentVersion\Run";
        let task = format!(r"{STORE_TASKS}\Test.XhApp_1234\StartupId");
        system::reg_write(run, "XhTest", &Kind::String, r"C:\xh.exe").unwrap();
        system::reg_write(&task, "State", &Kind::DWord, "2").unwrap();
        system::reg_write(&task, "UserEnabledStartupOnce", &Kind::DWord, "0").unwrap();
        let pkg = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages\Test.XhApp_1.0_x64__1234";
        system::reg_write(pkg, "PackageRootFolder", &Kind::String, "").unwrap();
        assert!(scan().iter().any(|e| e.name == "XhTest" && e.missing));
        let get = |n: &str| scan().into_iter().find(|e| e.name == n).unwrap();
        for n in ["XhTest", "XhApp"] {
            assert!(get(n).enabled && !get(n).changed);
            set_enabled(&get(n), false).unwrap();
            assert!(!get(n).enabled && get(n).changed);
            set_enabled(&get(n), true).unwrap();
            set_enabled(&get(n), false).unwrap();
        }
        assert_eq!(revert_all().unwrap(), 2);
        assert!(get("XhTest").enabled && get("XhApp").enabled);
        assert!(system::reg_binary(Root::User, &Source::UserRun.approved_key(), "XhTest").is_none());
        assert_eq!(changed_count(), 0);
        system::reg_delete_value(run, "XhTest").unwrap();
        system::reg_delete_value(&task, "State").unwrap();
    }
}

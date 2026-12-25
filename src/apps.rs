//! Встроенные приложения Windows, которые можно убрать у текущего пользователя.
//!
//! Удаление идёт штатной командой Remove-AppxPackage только для вашей учётной записи,
//! права администратора не нужны. Перед удалением Xenon Helper запоминает полное имя пакета
//! и папку, чтобы вернуть его одной кнопкой (Add-AppxPackage -Register). Если файлы пакета
//! Windows уже убрала, приложение возвращается из Microsoft Store по ссылке.

use crate::backup::app_dir;
use crate::system;
use serde::{Deserialize, Serialize};

pub struct App {
    /// Имя пакета без версии, например Microsoft.BingNews.
    pub name: &'static str,
    pub icon: char,
    pub title: &'static str,
    /// Что это за приложение и почему его можно убрать.
    pub explain: &'static str,
    /// Есть ли приложение в Microsoft Store на случай, если Windows уже стёрла его файлы.
    pub in_store: bool,
}

pub const CATALOG: &[App] = &[
    App { name: "Microsoft.BingNews", icon: '\u{E736}', title: "Новости (Microsoft Start)", explain: "Лента новостей Microsoft. Подгружает статьи в фоне и присылает уведомления.", in_store: true },
    App { name: "Microsoft.BingWeather", icon: '\u{E706}', title: "Погода", explain: "Прогноз погоды от MSN. Обновляется в фоне, ту же погоду показывает браузер или телефон.", in_store: true },
    App { name: "Microsoft.MicrosoftSolitaireCollection", icon: '\u{E7FC}', title: "Solitaire Collection", explain: "Пасьянсы с рекламой и подпиской.", in_store: true },
    App { name: "Clipchamp.Clipchamp", icon: '\u{E714}', title: "Clipchamp", explain: "Простой видеоредактор Microsoft, работает через браузерный движок.", in_store: true },
    App { name: "Microsoft.Copilot", icon: '\u{E99A}', title: "Copilot", explain: "Чат-ассистент Microsoft. Может запускаться вместе с Windows и держать процесс в памяти.", in_store: true },
    App { name: "Microsoft.Windows.Ai.Copilot.Provider", icon: '\u{E99A}', title: "Copilot (встроенный в Windows)", explain: "Встроенная часть Copilot в старых сборках Windows 11.", in_store: false },
    App { name: "Microsoft.MicrosoftOfficeHub", icon: '\u{E8A5}', title: "Microsoft 365 (Office)", explain: "Ярлык-витрина подписки Microsoft 365. Сам Office, если вы его ставили, не затрагивается.", in_store: true },
    App { name: "Microsoft.OutlookForWindows", icon: '\u{E715}', title: "Outlook (новый)", explain: "Новый почтовый клиент Microsoft. Убирайте, если пользуетесь почтой в браузере или другой программе.", in_store: true },
    App { name: "MSTeams", icon: '\u{E716}', title: "Microsoft Teams", explain: "Мессенджер для работы и учёбы. Обычно стартует вместе с Windows.", in_store: true },
    App { name: "Microsoft.Todos", icon: '\u{E73A}', title: "Microsoft To Do", explain: "Списки дел Microsoft.", in_store: true },
    App { name: "Microsoft.GetHelp", icon: '\u{E897}', title: "Техническая поддержка", explain: "Чат поддержки Microsoft.", in_store: true },
    App { name: "Microsoft.Getstarted", icon: '\u{E82F}', title: "Советы", explain: "Подсказки по Windows для новичков.", in_store: false },
    App { name: "Microsoft.WindowsFeedbackHub", icon: '\u{E939}', title: "Центр отзывов", explain: "Отправка отзывов в Microsoft. Иногда сама просит оценить Windows.", in_store: true },
    App { name: "Microsoft.PowerAutomateDesktop", icon: '\u{E945}', title: "Power Automate", explain: "Инструмент автоматизации для офиса.", in_store: true },
    App { name: "Microsoft.BingSearch", icon: '\u{E721}', title: "Поиск Bing", explain: "Отдельное приложение поиска Bing. Поиск в Пуске продолжит работать.", in_store: true },
    App { name: "Microsoft.WindowsMaps", icon: '\u{E707}', title: "Карты", explain: "Офлайн-карты Windows, которые фоном скачивают обновления карт.", in_store: false },
    App { name: "MicrosoftCorporationII.QuickAssist", icon: '\u{E8AF}', title: "Быстрая помощь", explain: "Удалённый доступ к ПК для поддержки. Если не помогаете знакомым, он не нужен.", in_store: true },
    App { name: "Microsoft.YourPhone", icon: '\u{E8EA}', title: "Связь с телефоном", explain: "Связка ПК с Android или iPhone. Работает в фоне, пока включена.", in_store: true },
    App { name: "Microsoft.Windows.DevHome", icon: '\u{E943}', title: "Dev Home", explain: "Панель для разработчиков.", in_store: false },
    App { name: "Microsoft.549981C3F5F10", icon: '\u{E99A}', title: "Cortana", explain: "Старый голосовой помощник Windows 10, в России не работает.", in_store: false },
    App { name: "Microsoft.MixedReality.Portal", icon: '\u{E7F4}', title: "Портал смешанной реальности", explain: "Нужен только для VR-шлемов Windows Mixed Reality.", in_store: false },
];

fn installed(name: &str) -> Option<system::PackageInfo> {
    find(system::packages(), name)
}

/// Имя пакета в полном имени идёт до первого «_».
fn find(list: Vec<system::PackageInfo>, name: &str) -> Option<system::PackageInfo> {
    list.into_iter().find(|p| p.full_name.split('_').next() == Some(name))
}

/// Какие приложения из списка установлены (номера в CATALOG). Читает реестр, быстро.
pub fn scan() -> Vec<usize> {
    let list = system::packages();
    let names: std::collections::HashSet<&str> = list.iter().filter_map(|p| p.full_name.split('_').next()).collect();
    (0..CATALOG.len()).filter(|&i| names.contains(CATALOG[i].name)).collect()
}

/// Удалённые через Xenon Helper приложения, которых сейчас нет в системе.
pub fn pending_restore() -> Vec<Removed> {
    let mut list = load_removed();
    if !list.is_empty() {
        let now = system::packages();
        list.retain(|r| !now.iter().any(|p| p.full_name.split('_').next() == Some(r.name.as_str())));
    }
    list
}

/// Запись об удалённом приложении: по ней Xenon Helper его вернёт.
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct Removed {
    pub name: String,
    pub title: String,
    pub full_name: String,
    pub root_folder: String,
    pub removed_at: String,
}

impl Removed {
    /// Ссылка на страницу приложения в Microsoft Store.
    pub fn store_link(&self) -> String {
        let publisher = self.full_name.rsplit('_').next().unwrap_or_default();
        format!("ms-windows-store://pdp/?PFN={}_{publisher}", self.name)
    }
}

fn removed_file() -> std::path::PathBuf {
    app_dir().join("removed-apps.json")
}

fn load_removed() -> Vec<Removed> {
    std::fs::read_to_string(removed_file())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_removed(list: &[Removed]) -> Result<(), String> {
    std::fs::create_dir_all(app_dir()).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    let tmp = removed_file().with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| format!("Не удалось сохранить список удалённых приложений: {e}"))?;
    std::fs::rename(&tmp, removed_file()).map_err(|e| format!("Не удалось сохранить список удалённых приложений: {e}"))
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub struct RemoveResult {
    pub removed: Vec<String>,
    pub failed: Vec<String>,
}

/// Удаляет выбранные приложения у текущего пользователя. Сначала записывает, как их вернуть.
pub fn remove(indices: &[usize]) -> RemoveResult {
    let mut result = RemoveResult { removed: Vec::new(), failed: Vec::new() };
    let mut list = load_removed();
    for &i in indices {
        let app = &CATALOG[i];
        let Some(pkg) = installed(app.name) else { continue };
        // 1. Запоминаем, как вернуть. Если не удалось записать, не удаляем.
        let before = list.clone();
        list.retain(|r| r.name != app.name);
        list.push(Removed {
            name: app.name.into(),
            title: app.title.into(),
            full_name: pkg.full_name.clone(),
            root_folder: pkg.root_folder.clone(),
            removed_at: chrono::Local::now().to_rfc3339(),
        });
        if save_removed(&list).is_err() {
            result.failed.push(app.title.into());
            list = before;
            continue;
        }
        // 2. Удаляем только у текущего пользователя.
        let script = format!(
            "try {{ Remove-AppxPackage -Package {} -ErrorAction Stop; 'ok' }} catch {{ 'fail' }}",
            ps_quote(&pkg.full_name)
        );
        let ok = system::run_powershell(&script).is_ok_and(|o| o.trim().ends_with("ok"))
            && installed(app.name).is_none();
        if ok {
            result.removed.push(app.title.into());
        } else {
            result.failed.push(app.title.into());
            list = before;
            let _ = save_removed(&list);
        }
    }
    result
}

/// Возвращает удалённое приложение. `Ok(false)` значит, что файлов уже нет и нужен Microsoft Store.
pub fn restore(name: &str) -> Result<bool, String> {
    let mut list = load_removed();
    let Some(r) = list.iter().find(|r| r.name == name).cloned() else {
        return Err("Этого приложения нет в списке удалённых.".into());
    };
    if installed(name).is_some() {
        list.retain(|x| x.name != name);
        save_removed(&list)?;
        return Ok(true);
    }
    let manifest = std::path::Path::new(&r.root_folder).join("AppxManifest.xml");
    if r.root_folder.is_empty() || !manifest.exists() {
        return Ok(false);
    }
    let script = format!(
        "try {{ Add-AppxPackage -DisableDevelopmentMode -Register {} -ErrorAction Stop; 'ok' }} catch {{ 'fail' }}",
        ps_quote(&manifest.display().to_string())
    );
    let _ = system::run_powershell(&script);
    if installed(name).is_none() {
        return Ok(false);
    }
    list.retain(|x| x.name != name);
    save_removed(&list)?;
    Ok(true)
}

pub struct RestoreAll {
    pub restored: usize,
    /// Файлов уже нет: эти приложения можно вернуть только из Microsoft Store.
    pub from_store: Vec<String>,
}

/// Возвращает всё, что было удалено через Xenon Helper.
pub fn restore_all() -> RestoreAll {
    let mut r = RestoreAll { restored: 0, from_store: Vec::new() };
    for a in pending_restore() {
        match restore(&a.name) {
            Ok(true) => r.restored += 1,
            _ => r.from_store.push(a.title),
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_store_links() {
        let mk = |n: &str| system::PackageInfo { full_name: n.into(), root_folder: String::new() };
        let list = vec![mk("Microsoft.Copilot.Extra_1.0_x64__8wekyb3d8bbwe"), mk("Microsoft.Copilot_1.2.3_x64__8wekyb3d8bbwe")];
        assert_eq!(find(list, "Microsoft.Copilot").unwrap().full_name, "Microsoft.Copilot_1.2.3_x64__8wekyb3d8bbwe");
        let r = Removed {
            name: "Clipchamp.Clipchamp".into(),
            title: String::new(),
            full_name: "Clipchamp.Clipchamp_3.1_neutral__yxz26nhyzhsrt".into(),
            root_folder: String::new(),
            removed_at: String::new(),
        };
        assert_eq!(r.store_link(), "ms-windows-store://pdp/?PFN=Clipchamp.Clipchamp_yxz26nhyzhsrt");
        let mut seen = std::collections::HashSet::new();
        assert!(CATALOG.iter().all(|a| seen.insert(a.name)), "имена в списке не повторяются");
    }
}

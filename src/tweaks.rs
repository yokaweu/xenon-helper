//! Список твиков Xenon Helper, разбитый на уровни: база → игры → глубже.
//!
//! Правила отбора:
//!  - только штатные настройки Windows, которые есть в «Параметрах» или «Панели управления»;
//!  - только текущий пользователь (HKCU) либо штатная утилита (powercfg);
//!  - исключение: два системных параметра HKLM из «Safe Game Tweaks». Их Xenon Helper пишет
//!    штатной reg.exe через отдельный запрос UAC, сохранив исходное значение для отката;
//!  - ничего не удаляется, не отключаются защитник, обновления, брандмауэр и службы;
//!  - перед изменением исходное значение сохраняется в бэкап, каждый твик полностью откатывается.
//!
//! Состояние читается с учётом значений Windows по умолчанию: если параметра нет в реестре,
//! Windows ведёт себя так, как будто стоит значение по умолчанию (например, игровой режим включён).

use crate::backup::{BackupStore, RegistryOriginal, TweakBackup};
use crate::hardware::Hardware;
use crate::system::{self, Kind};

// ------------------------------------------------------------------ уровни

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Basic,
    Gaming,
    Deep,
    Max,
    /// Отдельная страница «Приватность», в уровни не входит.
    Privacy,
    /// Отдельная страница «Проводник», в уровни не входит.
    Explorer,
}

impl Stage {
    pub const ALL: [Stage; 4] = [Stage::Basic, Stage::Gaming, Stage::Deep, Stage::Max];

    pub fn number(self) -> usize {
        match self {
            Stage::Basic => 1,
            Stage::Gaming => 2,
            Stage::Deep => 3,
            Stage::Max => 4,
            Stage::Privacy => 5,
            Stage::Explorer => 6,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Stage::Basic => "База",
            Stage::Gaming => "Игры",
            Stage::Deep => "Глубже",
            Stage::Max => "Максимум",
            Stage::Privacy => "Приватность",
            Stage::Explorer => "Проводник",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Stage::Basic => "Мышь, клавиатура",
            Stage::Gaming => "Запись и Game Bar",
            Stage::Deep => "Функции Windows",
            Stage::Max => "Питание и система",
            Stage::Privacy => "Телеметрия",
            Stage::Explorer => "Что видно слева",
        }
    }

    pub fn intro(self) -> &'static str {
        match self {
            Stage::Basic => "Начните отсюда. Это настройки ввода и игровой режим: они ничего не отнимают у системы, но сразу делают управление точнее, а игру приоритетнее.",
            Stage::Gaming => "Следующий шаг: убираем то, что работает во время игры и мешает ей. Фоновая запись, Game Bar в фоне и уведомления поверх игры.",
            Stage::Deep => "Встроенные функции Windows, которые работают постоянно и понемногу отнимают процессор, память и сеть: виджеты, облачный поиск, эффекты, фоновые приложения, реклама. Здесь их удобно выключить в одном месте. Сильнее всего помогает слабым ПК и ноутбукам.",
            Stage::Explorer => "Что показывает Проводник.",
            Stage::Privacy => "Что Windows отправляет в Microsoft и чем пользуется для подсказок.",
            Stage::Max => "Самый глубокий уровень: процессор, USB и PCIe перестают экономить энергию ради минимальной задержки. ПК потребляет больше электричества и сильнее греется, зато не тратит время на «пробуждение» ядер и устройств. Здесь же два системных параметра: для них Windows спросит права администратора. Включайте, когда базовые уровни уже пройдены.",
        }
    }
}

// --------------------------------------------------------- рекомендации

/// Совет Xenon Helper для конкретного ПК.
pub enum Rec {
    Yes(String),
    Neutral(String),
    No(String),
}

pub struct Meta {
    pub id: &'static str,
    pub stage: Stage,
    pub icon: char,
    pub title: &'static str,
    /// Одна строка о том, что делает настройка.
    pub summary: &'static str,
    /// Как влияет на работу ПК.
    pub effect: &'static str,
    /// Почему стоит включить.
    pub why: &'static str,
    /// Минусы, о которых стоит знать.
    pub caveat: Option<&'static str>,
    /// Короткая пометка, например «после перезахода».
    pub note: Option<&'static str>,
    /// Страница «Параметров» Windows с этой настройкой.
    pub settings_uri: Option<&'static str>,
    pub recommend: fn(&Hardware) -> Rec,
    /// Подробный список изменений: (что меняется, как влияет). Пусто у простых твиков.
    pub changes: &'static [(&'static str, &'static str)],
    /// Важные побочные эффекты, о которых нужно предупредить.
    pub warnings: &'static [&'static str],
}

pub trait Tweak {
    fn meta(&self) -> &Meta;
    fn is_available(&self) -> bool {
        true
    }
    /// Нужен ли запрос прав администратора (UAC) для включения и отката.
    fn needs_admin(&self) -> bool {
        false
    }
    /// Предлагать ли в карточке перезагрузку ПК, после которой видно изменение.
    fn needs_restart(&self) -> bool {
        false
    }
    fn is_applied(&self) -> bool;
    fn apply(&self, backup: &mut BackupStore) -> Result<(), String>;
    fn revert(&self, backup: &mut BackupStore) -> Result<(), String>;
}

// ------------------------------------------------------------ твики реестра

pub enum Target {
    Dword(u32),
    Str(&'static str),
    /// Строка с числом-флагами: нужно снять указанные биты, остальные сохранить.
    StrFlagsClear(u32),
    /// Строка вида «Ключ=значение;Ключ2=значение;»: выставить один ключ, остальные сохранить.
    KvSet(&'static str, &'static str),
}

fn kv_get<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    s.split(';').filter_map(|p| p.split_once('=')).find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim())
}

fn kv_set(s: &str, key: &str, value: &str) -> String {
    let mut found = false;
    let mut out = String::new();
    for part in s.split(';').filter(|p| !p.trim().is_empty()) {
        match part.split_once('=') {
            Some((k, _)) if k.trim() == key => {
                found = true;
                out.push_str(&format!("{key}={value};"));
            }
            _ => {
                out.push_str(part);
                out.push(';');
            }
        }
    }
    if !found {
        out.push_str(&format!("{key}={value};"));
    }
    out
}

pub struct RegValue {
    path: &'static str,
    name: &'static str,
    target: Target,
    /// Как ведёт себя Windows, если значения нет в реестре.
    default: Option<&'static str>,
}

impl RegValue {
    /// Текущее «действующее» значение с учётом значения по умолчанию.
    fn effective(&self) -> Option<String> {
        system::reg_read(self.path, self.name)
            .map(|c| c.data)
            .or_else(|| self.default.map(str::to_string))
    }

    fn is_target(&self) -> bool {
        let Some(v) = self.effective() else { return false };
        match self.target {
            Target::Dword(t) => v.trim() == (t as i32).to_string(),
            Target::Str(t) => v.trim() == t,
            Target::StrFlagsClear(mask) => v.trim().parse::<u32>().is_ok_and(|f| f & mask == 0),
            Target::KvSet(k, t) => kv_get(&v, k) == Some(t),
        }
    }

    fn write_target(&self) -> Result<(), String> {
        match self.target {
            Target::Dword(t) => system::reg_write(self.path, self.name, &Kind::DWord, &(t as i32).to_string()),
            Target::Str(t) => system::reg_write(self.path, self.name, &Kind::String, t),
            Target::StrFlagsClear(mask) => {
                let current = self
                    .effective()
                    .and_then(|v| v.trim().parse::<u32>().ok())
                    .ok_or_else(|| format!("Не удалось прочитать {}.", self.name))?;
                system::reg_write(self.path, self.name, &Kind::String, &(current & !mask).to_string())
            }
            Target::KvSet(k, t) => {
                let current = system::reg_read(self.path, self.name).map(|c| c.data).unwrap_or_default();
                system::reg_write(self.path, self.name, &Kind::String, &kv_set(&current, k, t))
            }
        }
    }
}

fn dword(path: &'static str, name: &'static str, v: u32, default: Option<&'static str>) -> RegValue {
    RegValue { path, name, target: Target::Dword(v), default }
}

fn string(path: &'static str, name: &'static str, v: &'static str, default: Option<&'static str>) -> RegValue {
    RegValue { path, name, target: Target::Str(v), default }
}

fn flags_clear(path: &'static str, name: &'static str, mask: u32, default: &'static str) -> RegValue {
    RegValue { path, name, target: Target::StrFlagsClear(mask), default: Some(default) }
}

pub struct RegistryTweak {
    meta: Meta,
    values: Vec<RegValue>,
    after_change: Option<fn()>,
    /// Префикс пакета Store, без которого твик не нужен (например, Xbox Game Bar).
    package: Option<&'static str>,
    /// Первая сборка Windows, в которой настройка есть. 0: в любой.
    min_build: u32,
    restart: bool,
    /// Дополнительная проверка, есть ли на этом ПК то, что меняет твик.
    present: Option<fn() -> bool>,
}

impl Tweak for RegistryTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn is_available(&self) -> bool {
        self.package.is_none_or(system::package_installed)
            && (self.min_build == 0 || system::windows_build().is_some_and(|b| b >= self.min_build))
            && self.present.is_none_or(|f| f())
    }

    fn needs_restart(&self) -> bool {
        self.restart
    }

    fn is_applied(&self) -> bool {
        self.values.iter().all(RegValue::is_target)
    }

    fn apply(&self, backup: &mut BackupStore) -> Result<(), String> {
        // 0. Работаем только с типами, которые умеем точно восстановить.
        for v in &self.values {
            if let Some(c) = system::reg_read(v.path, v.name) {
                if let Kind::Other(t) = c.kind {
                    return Err(format!(
                        "Параметр {} имеет неожиданный тип ({t}). Xenon Helper не будет его трогать.",
                        v.name
                    ));
                }
            }
        }

        // 1. Сначала сохраняем исходные значения. Если сохранить не удалось, ничего не меняем.
        backup.save_if_missing(self.meta.id, || {
            let mut b = TweakBackup::now();
            b.registry = self
                .values
                .iter()
                .map(|v| {
                    let cur = system::reg_read(v.path, v.name);
                    RegistryOriginal {
                        path: v.path.into(),
                        name: v.name.into(),
                        existed: cur.is_some(),
                        kind: cur.as_ref().map(|c| c.kind.as_str().into()),
                        data: cur.map(|c| c.data),
                    }
                })
                .collect();
            for v in &self.values {
                for key in system::reg_missing_keys(v.path) {
                    if !b.created_keys.contains(&key) {
                        b.created_keys.push(key);
                    }
                }
            }
            b
        })?;

        // 2. Затем пишем новые значения.
        for v in &self.values {
            v.write_target()?;
        }
        if let Some(f) = self.after_change {
            f();
        }
        Ok(())
    }

    fn revert(&self, backup: &mut BackupStore) -> Result<(), String> {
        let saved = backup
            .get(self.meta.id)
            .cloned()
            .ok_or("Эта настройка уже была такой до Xenon Helper, поэтому откатывать нечего.")?;

        for o in &saved.registry {
            if !o.existed {
                system::reg_delete_value(&o.path, &o.name)?;
                continue;
            }
            let kind = Kind::parse(o.kind.as_deref().unwrap_or_default())?;
            system::reg_write(&o.path, &o.name, &kind, o.data.as_deref().unwrap_or_default())?;
        }
        for key in saved.created_keys.iter().rev() {
            system::reg_delete_key_if_empty(key)?;
        }

        backup.remove(self.meta.id)?;
        if let Some(f) = self.after_change {
            f();
        }
        Ok(())
    }
}

// ------------------------------------------- прежнее контекстное меню (Windows 11)

const CLASSES_CLSID: &str = r"Software\Classes\CLSID";
/// Компоненты нового контекстного меню Windows 11. Пустой InprocServer32 у текущего пользователя
/// не даёт Проводнику их загрузить, и он показывает прежнее меню.
/// Второй компонент появился в сборках 26100/26200/26300 с осени 2026 (KB5127936, KB5132061):
/// там одного первого ключа уже недостаточно. На более старых сборках он ни на что не влияет.
const NEW_MENU_CLSIDS: [&str; 2] = [
    "{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}",
    "{51668040-5e31-4023-bbe3-149163bd80f1}",
];

pub struct ClassicMenuTweak {
    meta: Meta,
}

fn inproc_path(clsid: &str) -> String {
    format!(r"{CLASSES_CLSID}\{clsid}\InprocServer32")
}

impl ClassicMenuTweak {
    /// Возвращает значения и убирает ключи, созданные Xenon Helper.
    fn restore(saved: &TweakBackup) -> Result<(), String> {
        for o in &saved.registry {
            if o.existed {
                let kind = Kind::parse(o.kind.as_deref().unwrap_or_default())?;
                system::reg_write(&o.path, &o.name, &kind, o.data.as_deref().unwrap_or_default())?;
            } else {
                system::reg_delete_value(&o.path, &o.name)?;
            }
        }
        // Сам ключ, даже пустой, может мешать новому меню, поэтому убираем и его.
        for key in saved.created_keys.iter().rev() {
            system::reg_delete_key_if_empty(key)?;
        }
        Ok(())
    }
}

impl Tweak for ClassicMenuTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    /// В Windows 10 прежнее меню и так единственное.
    fn is_available(&self) -> bool {
        system::windows_build().is_some_and(|b| b >= 22000)
    }

    fn needs_restart(&self) -> bool {
        true
    }

    fn is_applied(&self) -> bool {
        NEW_MENU_CLSIDS
            .iter()
            .all(|c| system::reg_read(&inproc_path(c), "").is_some_and(|v| v.data.is_empty() && v.kind == Kind::String))
    }

    fn apply(&self, backup: &mut BackupStore) -> Result<(), String> {
        for c in NEW_MENU_CLSIDS {
            if let Some(Kind::Other(t)) = system::reg_read(&inproc_path(c), "").map(|v| v.kind) {
                return Err(format!("Параметр {c} имеет неожиданный тип ({t}). Xenon Helper не будет его трогать."));
            }
        }

        // 1. Сохраняем исходные значения и список ключей, которых ещё нет.
        let had_backup = backup.has(self.meta.id);
        backup.save_if_missing(self.meta.id, || {
            let mut b = TweakBackup::now();
            let mut keys = vec![CLASSES_CLSID.to_string()];
            for c in NEW_MENU_CLSIDS {
                let path = inproc_path(c);
                let cur = system::reg_read(&path, "");
                keys.push(format!(r"{CLASSES_CLSID}\{c}"));
                keys.push(path.clone());
                b.registry.push(RegistryOriginal {
                    path,
                    name: String::new(),
                    existed: cur.is_some(),
                    kind: cur.as_ref().map(|v| v.kind.as_str().into()),
                    data: cur.map(|v| v.data),
                });
            }
            b.created_keys = keys.into_iter().filter(|k| !system::reg_key_exists(k)).collect();
            b
        })?;

        // 2. Пишем оба ключа. Если Windows не дала, не оставляем половину изменения.
        for c in NEW_MENU_CLSIDS {
            if let Err(e) = system::reg_write(&inproc_path(c), "", &Kind::String, "") {
                if !had_backup {
                    if let Some(saved) = backup.get(self.meta.id).cloned() {
                        Self::restore(&saved)?;
                        backup.remove(self.meta.id)?;
                    }
                }
                return Err(format!("Windows не дала вернуть прежнее меню. {e}"));
            }
        }
        Ok(())
    }

    fn revert(&self, backup: &mut BackupStore) -> Result<(), String> {
        let saved = backup
            .get(self.meta.id)
            .cloned()
            .ok_or("Эта настройка уже была такой до Xenon Helper, поэтому откатывать нечего.")?;
        Self::restore(&saved)?;
        backup.remove(self.meta.id)
    }
}

fn rec_clean_start(_: &Hardware) -> Rec {
    Rec::Neutral("По вкусу: включайте, если открываете программы закреплёнными значками или поиском. На FPS не влияет.".into())
}

const START: &str = r"Software\Microsoft\Windows\CurrentVersion\Start";
const EXPLORER_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer";
const EXPLORER_ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

/// Разделы левой части Проводника. Windows прячет их сама, если у пользователя
/// System.IsPinnedToNameSpaceTree = 0.
const NAV_HOME: &str = r"Software\Classes\CLSID\{f874310e-b6b7-47dc-bc84-b9e6b38f5903}";
const NAV_GALLERY: &str = r"Software\Classes\CLSID\{e88865ea-0e1c-4e20-9aa6-edcd0212c87c}";
const NAV_ONEDRIVE: &str = r"Software\Classes\CLSID\{018D5C66-4533-4307-9B53-224DE2ED1FE6}";
const NAV_NETWORK: &str = r"Software\Classes\CLSID\{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}";
const NAV_LINUX: &str = r"Software\Classes\CLSID\{B2B4A4D1-2754-4140-A2EB-9A76D9D7CDC6}";

fn rec_explorer(_: &Hardware) -> Rec {
    Rec::Neutral("По вкусу: на скорость ПК не влияет.".into())
}

/// Есть ли в этой Windows новый Пуск с отдельным переключателем блока «Недавнее»
/// (сборки 26100/26200/26300 с обновлением ноября 2026 и новее).
fn has_new_start() -> bool {
    let by_build = match system::windows_build() {
        Some(26100 | 26200 | 26300) => system::windows_revision().is_some_and(|r| r >= 9974),
        Some(b) => b > 26300,
        None => false,
    };
    by_build
        || ["ShowRecentSection", "ShowAllAppsSection"].iter().any(|n| system::reg_read(START, n).is_some())
}

/// Все параметры ниже есть в «Параметрах» → «Персонализация» → «Пуск».
fn clean_start_values(new_start: bool) -> Vec<RegValue> {
    // Новый Пуск: остаётся только раздел «Закреплено».
    let mut v = vec![
        dword(START, "ShowPinnedSection", 1, Some("1")),
        dword(START, "ShowRecentSection", 0, Some("1")),
        dword(START, "ShowAllAppsSection", 0, Some("1")),
    ];
    // В прежнем Пуске разделы целиком не выключаются, поэтому убираем содержимое «Рекомендуем».
    // Start_TrackDocs в новом Пуске отвечает уже за Проводник, там его не трогаем.
    if !new_start {
        v.extend([
            dword(START, "ShowRecentList", 0, Some("1")),
            dword(START, "ShowFrequentList", 0, Some("0")),
            dword(EXPLORER_ADVANCED, "Start_IrisRecommendations", 0, Some("1")),
            dword(EXPLORER_ADVANCED, "Start_AccountNotifications", 0, Some("1")),
            dword(EXPLORER_ADVANCED, "Start_TrackDocs", 0, Some("1")),
        ]);
    }
    v
}

fn rec_classic_menu(_: &Hardware) -> Rec {
    let uac_off = system::reg_read_machine(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System", "EnableLUA")
        .is_some_and(|c| c.data.trim() == "0");
    if uac_off {
        Rec::No("На этом ПК выключен контроль учётных записей (UAC). В таком режиме Windows не учитывает эту настройку, и меню, скорее всего, не изменится.".into())
    } else {
        Rec::Neutral("Дело привычки: включайте, если прежнее меню удобнее. На FPS не влияет.".into())
    }
}

// ------------------------------------------- системные параметры (HKLM, UAC)

/// Один DWORD в HKLM. Чтение без прав, запись и откат через reg.exe с запросом UAC.
pub struct MachineTweak {
    meta: Meta,
    path: &'static str,
    name: &'static str,
    value: u32,
    /// Как ведёт себя Windows, если значения нет в реестре.
    default: u32,
    /// Ещё одно место, где Windows хранит то же самое (например, переключатель в «Параметрах»).
    also: Option<fn() -> bool>,
}

impl MachineTweak {
    fn current(&self) -> u32 {
        system::reg_read_machine(self.path, self.name)
            .and_then(|c| c.data.trim().parse::<i64>().ok())
            .map(|v| v as u32)
            .unwrap_or(self.default)
    }
}

impl Tweak for MachineTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn needs_admin(&self) -> bool {
        true
    }

    fn is_applied(&self) -> bool {
        self.current() == self.value || self.also.is_some_and(|f| f())
    }

    fn apply(&self, backup: &mut BackupStore) -> Result<(), String> {
        let cur = system::reg_read_machine(self.path, self.name);
        if let Some(c) = &cur {
            if c.kind != Kind::DWord {
                return Err(format!(
                    "Параметр {} имеет неожиданный тип ({}). Xenon Helper не будет его трогать.",
                    self.name,
                    c.kind.as_str()
                ));
            }
        }

        // 1. Сохраняем исходное значение до запроса прав.
        let had_backup = backup.has(self.meta.id);
        backup.save_if_missing(self.meta.id, || {
            let mut b = TweakBackup::now();
            b.registry = vec![RegistryOriginal {
                path: format!(r"HKLM\{}", self.path),
                name: self.name.into(),
                existed: cur.is_some(),
                kind: cur.as_ref().map(|c| c.kind.as_str().into()),
                data: cur.as_ref().map(|c| c.data.clone()),
            }];
            b
        })?;

        // 2. Пишем через UAC. Если пользователь отказал, бэкап не оставляем.
        if let Err(e) = system::machine_set_dword(self.path, self.name, self.value) {
            if !had_backup {
                let _ = backup.remove(self.meta.id);
            }
            return Err(e);
        }
        Ok(())
    }

    fn revert(&self, backup: &mut BackupStore) -> Result<(), String> {
        let saved = backup
            .get(self.meta.id)
            .cloned()
            .ok_or("Эта настройка уже была такой до Xenon Helper, поэтому откатывать нечего.")?;
        let o = saved.registry.first().ok_or("Бэкап этой настройки пуст.")?;
        if o.existed {
            let v: i64 = o
                .data
                .as_deref()
                .unwrap_or_default()
                .trim()
                .parse()
                .map_err(|_| format!("В бэкапе неверное значение {}.", self.name))?;
            system::machine_set_dword(self.path, self.name, v as u32)?;
        } else {
            system::machine_delete_value(self.path, self.name)?;
        }
        backup.remove(self.meta.id)?;
        Ok(())
    }
}

// ------------------------------------------------------------ схема питания

fn active_scheme() -> Option<String> {
    system::powercfg(&["/getactivescheme"]).ok().and_then(|s| system::find_guid(&s))
}


// ------------------------------------------------- план питания «Низкая задержка»

const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
/// GUID схемы, которую создаёт Xenon Helper. Постоянный, чтобы её всегда можно было найти и убрать.
pub const XENON_PLAN: &str = "7a3e1f5c-0b2d-4c8e-9f61-5e0a0c4b2d77";
const PLAN_NAME: &str = "Xenon Helper Low Latency";
const PLAN_ABOUT: &str = "Минимальная задержка: без парковки ядер, троттлинга и энергосбережения USB и PCIe. Создано Xenon Helper.";
const SUB_NONE: &str = "fea3413e-7e05-4911-9a71-700331f1c294";

/// Значения «от сети» из плана Hybred Low Latency (B), который прислал пользователь.
/// (подгруппа, параметр, значение). Значения «от батареи» остаются как в «Сбалансированной».
const LOW_LATENCY: &[(&str, &str, u32)] = &[
    // Жёсткий диск / NVMe
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "51dea550-bb38-4bc4-991b-eacf37be5ec8", 100),
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "6738e2c4-e8a5-4a42-b16a-e040e769756e", 0),
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "d3d55efd-c1ff-424e-9dc3-441be7833010", 60000),
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "d639518a-e56d-4345-8af2-b9f32fb26109", 60000),
    ("0012ee47-9041-4b5d-9b77-535fba8b1442", "dab60367-53fe-4fbc-825e-521d069d2456", 300000),
    // Фон рабочего стола
    ("0d7dbae2-4294-402a-ba8e-26777e8488cd", "309dce9b-bef4-4119-9921-a851fb12f0f4", 1),
    // Сон
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "25dfa149-5dd1-4736-b5ab-e8a37b5b8187", 0),
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "7bc4a2f9-d8fc-4469-b07b-33eb785aaca0", 4294967280),
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "94ac6d29-73ce-41a6-809f-6363ba21b47e", 0),
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "a4b195f5-8225-47d8-8012-9d41369786e2", 1),
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "abfc2519-3608-4c2a-94ea-171b0ed546ab", 0),
    ("238c9fa8-0aad-41ed-83f4-97be242c8f20", "bd3b718a-0680-4d9d-8ab2-e1d2b4ac806d", 0),
    // Тип схемы: производительность
    (SUB_NONE, "245d8541-3943-4422-b025-13a784f679b7", 1),
    // USB
    ("2a737441-1930-4402-8d77-b2bebba308a3", "0853a681-27c8-4100-a2fd-82013e970683", 100000),
    ("2a737441-1930-4402-8d77-b2bebba308a3", "48e6b7a6-50f5-4782-a5d4-53bb8f07e226", 0),
    ("2a737441-1930-4402-8d77-b2bebba308a3", "498c044a-201b-4631-a522-5c744ed4e678", 1),
    ("2a737441-1930-4402-8d77-b2bebba308a3", "d4e98f31-5ffe-4ce1-be31-1b38b384c009", 0),
    // Устойчивость простоя
    ("2e601130-5351-4d9d-8e04-252966bad054", "d502f7ee-1dc7-4efd-a55d-f04b6f5c0545", 0),
    // Прерывания
    ("48672f38-7a9a-4bb2-8bf8-3d85be19de4e", "2bfc24f9-5ea2-4801-8213-3dbae01aa39d", 3),
    ("48672f38-7a9a-4bb2-8bf8-3d85be19de4e", "d6ba4903-386f-4c2c-8adb-5c21b3328d25", 0),
    // Кнопки питания
    ("4f971e89-eebd-4455-a8de-9e59040e7347", "7648efa3-dd9c-4e3e-b566-50f929386280", 3),
    ("4f971e89-eebd-4455-a8de-9e59040e7347", "96996bc0-ad50-47ec-923b-6f41874dd9eb", 0),
    // PCI Express
    ("501a4d13-42af-4429-9fd1-a8218c268e20", "ee12f906-d277-404b-b6da-e5fa1a576df5", 0),
    // Процессор
    ("54533251-82be-4824-96c1-47b60b740d00", "06cadf0e-64ed-448a-8927-ce7bf90eb35d", 0),
    ("54533251-82be-4824-96c1-47b60b740d00", "0cc5b647-c1df-4637-891a-dec35c318583", 100),
    ("54533251-82be-4824-96c1-47b60b740d00", "1299023c-bc28-4f0a-81ec-d3295a8d815d", 1),
    ("54533251-82be-4824-96c1-47b60b740d00", "12a0ab44-fe28-4fa9-b3bd-4b64f44960a6", 100),
    ("54533251-82be-4824-96c1-47b60b740d00", "2ddd5a84-5a71-437e-912a-db0b8c788732", 1),
    ("54533251-82be-4824-96c1-47b60b740d00", "3b04d4fd-1cc7-4f23-ab1c-d1337819c4bb", 0),
    ("54533251-82be-4824-96c1-47b60b740d00", "4b92d758-5a24-4851-a470-815d78aee119", 100),
    ("54533251-82be-4824-96c1-47b60b740d00", "4d2b0152-7d5c-498b-88e2-34345392a2c5", 5000),
    ("54533251-82be-4824-96c1-47b60b740d00", "5b33697b-e89d-4d38-aa46-9e7dfb7cd2f9", 1000),
    ("54533251-82be-4824-96c1-47b60b740d00", "5d76a2ca-e8c0-402f-a133-2158492d58ad", 0),
    ("54533251-82be-4824-96c1-47b60b740d00", "68dd2f27-a4ce-4e11-8487-3794e4135dfa", 90),
    ("54533251-82be-4824-96c1-47b60b740d00", "71021b41-c749-4d21-be74-a00f335d582b", 1),
    ("54533251-82be-4824-96c1-47b60b740d00", "7b224883-b3cc-4d79-819f-8374152cbe7c", 100),
    ("54533251-82be-4824-96c1-47b60b740d00", "7d24baa7-0b84-480f-840c-1b0743c00f5f", 128),
    ("54533251-82be-4824-96c1-47b60b740d00", "7d24baa7-0b84-480f-840c-1b0743c00f60", 128),
    ("54533251-82be-4824-96c1-47b60b740d00", "7f2492b6-60b1-45e5-ae55-773f8cd5caec", 100),
    ("54533251-82be-4824-96c1-47b60b740d00", "8809c2d8-b155-42d4-bcda-0d345651b1db", 1000),
    ("54533251-82be-4824-96c1-47b60b740d00", "893dee8e-2bef-41e0-89c6-b55d0929964c", 5),
    ("54533251-82be-4824-96c1-47b60b740d00", "8f7b45e3-c393-480a-878c-f67ac3d07082", 1),
    ("54533251-82be-4824-96c1-47b60b740d00", "943c8cb6-6f93-4227-ad87-e9a3feec08d1", 5),
    ("54533251-82be-4824-96c1-47b60b740d00", "9ac18e92-aa3c-4e27-b307-01ae37307129", 1),
    ("54533251-82be-4824-96c1-47b60b740d00", "c4581c31-89ab-4597-8e2b-9c9cab440e6b", 200000),
    ("54533251-82be-4824-96c1-47b60b740d00", "c7be0679-2817-4d69-9d02-519a537ed0c6", 2),
    ("54533251-82be-4824-96c1-47b60b740d00", "cfeda3d0-7697-4566-a922-a9086cd49dfa", 0),
    ("54533251-82be-4824-96c1-47b60b740d00", "d8edeb9b-95cf-4f95-a73c-b061973693c8", 100),
    ("54533251-82be-4824-96c1-47b60b740d00", "df142941-20f3-4edf-9a4a-9c83d3d717d1", 5),
    ("54533251-82be-4824-96c1-47b60b740d00", "dfd10d17-d5eb-45dd-877a-9a34ddd15c82", 100),
    ("54533251-82be-4824-96c1-47b60b740d00", "e70867f1-fa2f-4f4e-aea1-4d8a0ba23b20", 0),
    ("54533251-82be-4824-96c1-47b60b740d00", "f735a673-2066-4f80-a0c5-ddee0cf1bf5d", 0),
    // Экран
    ("7516b95f-f776-4464-8c53-06167f40cc99", "3c0bc021-c8a8-4e07-a973-6b14cbcb2b7e", 0),
    ("7516b95f-f776-4464-8c53-06167f40cc99", "aded5e82-b909-4619-9949-f5d71dac0bcb", 100),
];

/// Создаёт отдельную схему «Xenon Helper Low Latency» на основе «Сбалансированной» и включает её.
/// Схемы пользователя не меняются и не удаляются. При откате возвращается прежняя активная
/// схема, а удаляется только схема, созданную Xenon Helper.
pub struct LowLatencyPlanTweak {
    meta: Meta,
}

fn scheme_exists(guid: &str) -> bool {
    system::powercfg(&["/list"])
        .map(|s| s.to_ascii_lowercase().contains(guid))
        .unwrap_or(false)
}

impl Tweak for LowLatencyPlanTweak {
    fn meta(&self) -> &Meta {
        &self.meta
    }

    fn is_available(&self) -> bool {
        scheme_exists(BALANCED)
    }

    fn is_applied(&self) -> bool {
        active_scheme().as_deref() == Some(XENON_PLAN)
    }

    fn apply(&self, backup: &mut BackupStore) -> Result<(), String> {
        let current = active_scheme().ok_or("Не удалось определить текущую схему питания.")?;
        backup.save_if_missing(self.meta.id, || {
            let mut b = TweakBackup::now();
            b.power_scheme_guid = Some(current.clone());
            b.created_scheme = Some(XENON_PLAN.to_string());
            b
        })?;

        let build = || -> Result<usize, String> {
            // Схему Xenon Helper пересоздаём с нуля, чтобы в ней были ровно нужные значения.
            if scheme_exists(XENON_PLAN) && current != XENON_PLAN {
                system::powercfg(&["/delete", XENON_PLAN])?;
            }
            if !scheme_exists(XENON_PLAN) {
                system::powercfg(&["/duplicatescheme", BALANCED, XENON_PLAN])?;
            }
            let _ = system::powercfg(&[
                "/changename",
                XENON_PLAN,
                PLAN_NAME,
                PLAN_ABOUT,
            ]);
            let mut applied = 0;
            for (sub, setting, value) in LOW_LATENCY {
                // Часть параметров есть не на каждом процессоре: такие просто пропускаем.
                if system::powercfg(&["/setacvalueindex", XENON_PLAN, sub, setting, &value.to_string()]).is_ok() {
                    applied += 1;
                }
            }
            system::powercfg(&["/setactive", XENON_PLAN])?;
            Ok(applied)
        };

        match build() {
            Ok(_) => Ok(()),
            Err(e) => {
                // Не получилось: возвращаем прежнюю схему и убираем то, что успели создать.
                let _ = system::powercfg(&["/setactive", &current]);
                if current != XENON_PLAN {
                    let _ = system::powercfg(&["/delete", XENON_PLAN]);
                }
                let _ = backup.remove(self.meta.id);
                Err(format!("Не удалось создать план питания: {e}"))
            }
        }
    }

    fn revert(&self, backup: &mut BackupStore) -> Result<(), String> {
        let saved = backup
            .get(self.meta.id)
            .cloned()
            .ok_or("Этот план не включался через Xenon Helper, поэтому откатывать нечего.")?;
        let previous = saved
            .power_scheme_guid
            .as_deref()
            .and_then(system::find_guid)
            .filter(|g| g != XENON_PLAN && scheme_exists(g))
            .unwrap_or_else(|| BALANCED.to_string());
        if active_scheme().as_deref() == Some(XENON_PLAN) {
            system::powercfg(&["/setactive", &previous])?;
        }
        if scheme_exists(XENON_PLAN) {
            system::powercfg(&["/delete", XENON_PLAN])?;
        }
        backup.remove(self.meta.id)
    }
}

fn rec_low_latency(hw: &Hardware) -> Rec {
    if !hw.loaded {
        return Rec::Neutral("Анализирую ПК…".into());
    }
    if hw.is_laptop() {
        Rec::Neutral("Ноутбук: от сети станет отзывчивее, но заметно горячее. От батареи план работает как «Сбалансированный».".into())
    } else {
        Rec::Yes("Настольный ПК: батареи нет, а лишние ватты почти не заметны. Хороший выбор для игр.".into())
    }
}

const LOW_LATENCY_CHANGES: &[(&str, &str)] = &[
    (
        "Парковка ядер отключена",
        "Обычно Windows «паркует» неиспользуемые ядра процессора, чтобы экономить энергию. Когда нагрузка резко растёт, ядра приходится будить, и это даёт микрозадержки. Здесь все ядра всегда в работе (минимум незапаркованных ядер 100%).",
    ),
    (
        "Глубокий сон ядер ограничен (C-states)",
        "Простой полностью не отключён, и это правильно, но ядра уходят только в неглубокие состояния и выходят из них практически мгновенно.",
    ),
    (
        "Частота растёт сразу",
        "Процессор поднимает частоту при любой нагрузке (порог повышения 0%), а сбрасывает её с задержкой. Поэтому в игре нет просадок, пока частота «догоняет» нагрузку.",
    ),
    (
        "Троттлинг запрещён",
        "Windows не может принудительно урезать производительность процессора ради экономии энергии. Защита от перегрева в самом процессоре продолжает работать.",
    ),
    (
        "USB без энергосбережения",
        "Отключена приостановка USB-портов и энергосбережение USB 3, поэтому мышь и клавиатура не засыпают и не дают редких задержек ввода.",
    ),
    (
        "PCIe без энергосбережения (ASPM)",
        "Видеокарта и NVMe-накопитель не переходят в режим пониженного потребления, поэтому нет задержки на «пробуждение». Диски дольше не уходят в простой.",
    ),
    (
        "Прерывания идут только на активные ядра",
        "Сигналы от устройств обрабатывают ядра, которые уже работают, а не те, что пришлось бы будить.",
    ),
];

const LOW_LATENCY_WARNINGS: &[&str] = &[
    "От сети компьютер не уходит в сон сам, а экран и диски не отключаются. Выключайте монитор кнопкой или переводите ПК в сон вручную.",
    "Отключены гибридный сон, ждущий режим и таймеры пробуждения: Windows не будет будить ПК ночью для обслуживания.",
    "Яркость экрана 100%, кнопка сна на клавиатуре ничего не делает.",
    "Выше энергопотребление и нагрев. Значения от батареи остаются как в «Сбалансированной» схеме.",
];

// ------------------------------------------------------------------ каталог

fn rec_power_throttling(hw: &Hardware) -> Rec {
    if !hw.loaded {
        return Rec::Neutral("Анализирую ПК…".into());
    }
    if hw.is_laptop() {
        Rec::No("Это ноутбук: без «энергорегулирования» фоновые процессы будут сильнее сажать батарею.".into())
    } else {
        Rec::Yes("Настольный ПК: экономить батарею не нужно, а фоновые процессы не будут «засыпать» на медленных ядрах.".into())
    }
}

fn rec_responsiveness(hw: &Hardware) -> Rec {
    if !hw.loaded {
        return Rec::Neutral("Анализирую ПК…".into());
    }
    if hw.cores > 0 && hw.cores <= 4 {
        Rec::Yes(format!("{} ядра: каждый процент процессора на счету, игре достанется чуть больше.", hw.cores))
    } else {
        Rec::Neutral("Безопасно, но на многоядерном процессоре прирост будет небольшим.".into())
    }
}

fn rec_yes_generic(_: &Hardware) -> Rec {
    Rec::Yes("Полезно на любом ПК.".into())
}

fn rec_neutral(_: &Hardware) -> Rec {
    Rec::Neutral("По желанию: на скорость влияет мало.".into())
}

fn rec_mouse(_: &Hardware) -> Rec {
    Rec::Yes("Нужно любому, кто играет в шутеры: прицел становится предсказуемым.".into())
}

fn rec_game_mode(_: &Hardware) -> Rec {
    Rec::Yes("Рекомендуем на любом ПК: Windows сама выключает его вне игр.".into())
}

fn rec_dvr(hw: &Hardware) -> Rec {
    if !hw.loaded {
        return rec_yes_generic(hw);
    }
    if hw.has_discrete_gpu() {
        Rec::Yes("Даже на дискретной видеокарте запись отнимает кадры и место на диске.".into())
    } else {
        Rec::Yes("Встроенная графика: фоновая запись забирает у игры заметную часть мощности.".into())
    }
}

fn rec_visual(hw: &Hardware) -> Rec {
    if !hw.loaded {
        return rec_neutral(hw);
    }
    if !hw.has_discrete_gpu() {
        Rec::Yes("Встроенная графика: эффекты окон делят с игрой одну видеокарту и память.".into())
    } else if hw.ram_gb() <= 8.0 {
        Rec::Yes("Мало памяти: эффекты отнимают её часть.".into())
    } else {
        Rec::Neutral("Мощная видеокарта: на FPS почти не влияет, включайте по вкусу.".into())
    }
}

fn rec_background(hw: &Hardware) -> Rec {
    if !hw.loaded {
        return rec_neutral(hw);
    }
    if hw.ram_gb() <= 8.0 {
        Rec::Yes(format!("{:.0} ГБ памяти: каждое фоновое приложение заметно.", hw.ram_gb()))
    } else if hw.is_laptop() {
        Rec::Yes("Ноутбук: меньше фоновой работы, дольше от батареи.".into())
    } else {
        Rec::Neutral(format!("{:.0} ГБ памяти хватает, выигрыш будет небольшим.", hw.ram_gb()))
    }
}

/// В «Параметрах» уже выбраны только обязательные диагностические данные.
fn diagnostics_off_in_settings() -> bool {
    system::reg_read_machine(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\DataCollection", "AllowTelemetry")
        .is_some_and(|c| matches!(c.data.trim(), "0" | "1"))
}

fn rec_privacy(_: &Hardware) -> Rec {
    Rec::Yes("Подходит любому ПК: играм и программам эти данные не нужны.".into())
}

/// Переименовывает план питания, созданный версиями до 0.7. GUID тот же, поэтому откат работает как раньше.
pub fn rename_old_plan() {
    let old = system::powercfg(&["/list"]).is_ok_and(|s| s.contains(XENON_PLAN) && s.contains("(Xenon Low Latency)"));
    if old {
        let _ = system::powercfg(&["/changename", XENON_PLAN, PLAN_NAME, PLAN_ABOUT]);
    }
}

pub fn all() -> Vec<Box<dyn Tweak>> {
    use Stage::*;
    fn reg(
        meta: Meta,
        values: Vec<RegValue>,
        after_change: Option<fn()>,
    ) -> Box<dyn Tweak> {
        Box::new(RegistryTweak { meta, values, after_change, package: None, min_build: 0, restart: false, present: None })
    }
    fn reg_pkg(meta: Meta, values: Vec<RegValue>, package: &'static str) -> Box<dyn Tweak> {
        Box::new(RegistryTweak { meta, values, after_change: None, package: Some(package), min_build: 0, restart: false, present: None })
    }
    #[allow(clippy::too_many_arguments)]
    fn explorer(
        id: &'static str,
        icon: char,
        title: &'static str,
        summary: &'static str,
        why: &'static str,
        caveat: Option<&'static str>,
        values: Vec<RegValue>,
        present: Option<fn() -> bool>,
    ) -> Box<dyn Tweak> {
        let meta = Meta {
            id,
            stage: Explorer,
            icon,
            title,
            summary,
            effect: "Меняет только вид Проводника у вашей учётной записи. Файлы, папки и программы остаются на месте.",
            why,
            caveat,
            note: None,
            settings_uri: None,
            recommend: rec_explorer,
            changes: &[],
            warnings: &[],
        };
        Box::new(RegistryTweak { meta, values, after_change: None, package: None, min_build: 0, restart: true, present })
    }

    vec![
        // ------------------------------------------------ Уровень 1: База
        reg(
            Meta {
                id: "input.mouse-accel-off",
                stage: Basic,
                icon: '\u{E962}',
                title: "Отключить ускорение мыши",
                summary: "Курсор и прицел двигаются ровно на столько, на сколько двигается мышь.",
                effect: "Windows по умолчанию ускоряет курсор при быстрых движениях («Повышенная точность установки указателя»). Из-за этого одно и то же движение рукой даёт разный поворот камеры в зависимости от скорости.",
                why: "Без ускорения мышечная память работает: резкий и медленный разворот на 180° требует одного и того же движения. Это стандарт для киберспорта.",
                caveat: Some("В Windows курсор может показаться медленнее. Поднимите чувствительность в самой мыши (DPI) или в игре."),
                note: None,
                settings_uri: Some("ms-settings:mousetouchpad"),
                recommend: rec_mouse,
                changes: &[],
                warnings: &[],
            },
            vec![
                string(r"Control Panel\Mouse", "MouseSpeed", "0", None),
                string(r"Control Panel\Mouse", "MouseThreshold1", "0", None),
                string(r"Control Panel\Mouse", "MouseThreshold2", "0", None),
            ],
            Some(system::apply_mouse_from_registry as fn()),
        ),
        reg(
            Meta {
                id: "input.keyboard-fast",
                stage: Basic,
                icon: '\u{E765}',
                title: "Быстрый повтор клавиш",
                summary: "Минимальная задержка перед повтором зажатой клавиши.",
                effect: "Когда клавиша зажата, Windows сначала ждёт (по умолчанию около 0,5 с) и только потом начинает повторять символ. Настройка сокращает паузу до минимума (около 0,25 с).",
                why: "Меню, чат, редакторы и навигация стрелками откликаются быстрее. На движение в играх (WASD) не влияет, так что ничего не ломает.",
                caveat: None,
                note: None,
                settings_uri: None,
                recommend: rec_neutral,
                changes: &[],
                warnings: &[],
            },
            vec![string(r"Control Panel\Keyboard", "KeyboardDelay", "0", Some("1"))],
            Some(system::apply_keyboard_from_registry as fn()),
        ),
        reg(
            Meta {
                id: "input.sticky-keys-off",
                stage: Basic,
                icon: '\u{E765}',
                title: "Не предлагать залипание клавиш",
                summary: "Окно «Залипание клавиш» не выскакивает после пяти нажатий Shift.",
                effect: "Снимает только горячую клавишу (5 × Shift), сама функция специальных возможностей остаётся доступной в Параметрах.",
                why: "В играх Shift жмут постоянно. Всплывающее окно сворачивает игру в самый неподходящий момент.",
                caveat: None,
                note: Some("после перезахода"),
                settings_uri: Some("ms-settings:easeofaccess-keyboard"),
                recommend: rec_yes_generic,
                changes: &[],
                warnings: &[],
            },
            vec![flags_clear(r"Control Panel\Accessibility\StickyKeys", "Flags", 0x4, "510")],
            None,
        ),
        reg(
            Meta {
                id: "input.filter-keys-off",
                stage: Basic,
                icon: '\u{E765}',
                title: "Не предлагать фильтрацию и озвучку клавиш",
                summary: "Не будет окон после долгого зажатия правого Shift или NumLock.",
                effect: "Снимает горячие клавиши «Фильтрации ввода» (зажатый правый Shift 8 с) и «Озвучивания переключения» (зажатый NumLock 5 с). Сами функции остаются в Параметрах.",
                why: "В играх Shift часто держат долго (бег). Фильтрация ввода, включённая случайно, начинает игнорировать короткие нажатия, и управление «залипает».",
                caveat: None,
                note: Some("после перезахода"),
                settings_uri: Some("ms-settings:easeofaccess-keyboard"),
                recommend: rec_yes_generic,
                changes: &[],
                warnings: &[],
            },
            vec![
                flags_clear(r"Control Panel\Accessibility\Keyboard Response", "Flags", 0x4, "126"),
                flags_clear(r"Control Panel\Accessibility\ToggleKeys", "Flags", 0x4, "62"),
            ],
            None,
        ),
        reg(
            Meta {
                id: "game.mode",
                stage: Basic,
                icon: '\u{E7FC}',
                title: "Игровой режим Windows",
                summary: "Windows отдаёт игре приоритет и не мешает ей обновлениями.",
                effect: "Когда игра запущена, Windows выделяет ей больше ресурсов процессора и видеокарты, откладывает установку драйверов через Центр обновления и не показывает уведомления о перезагрузке.",
                why: "Меньше просадок FPS из-за фоновых задач. Вне игр режим ни на что не влияет.",
                caveat: None,
                note: None,
                settings_uri: Some("ms-settings:gaming-gamemode"),
                recommend: rec_game_mode,
                changes: &[],
                warnings: &[],
            },
            vec![
                dword(r"Software\Microsoft\GameBar", "AutoGameModeEnabled", 1, Some("1")),
                dword(r"Software\Microsoft\GameBar", "AllowAutoGameMode", 1, Some("1")),
            ],
            None,
        ),
        // ------------------------------------------------ Уровень 2: Игры
        reg(
            Meta {
                id: "game.dvr-off",
                stage: Gaming,
                icon: '\u{E714}',
                title: "Отключить фоновую запись Xbox Game Bar",
                summary: "Игра не записывается в фоне «на всякий случай».",
                effect: "Фоновая запись постоянно кодирует видео последних минут игры. Это нагружает видеокарту (кодировщик и память) и диск.",
                why: "Освобождает ресурсы видеокарты и убирает микрофризы из-за записи на диск. Скриншоты и ручная запись через Win+Alt+R продолжат работать.",
                caveat: Some("Перестанет работать «Записать последние 30 секунд»."),
                note: None,
                settings_uri: Some("ms-settings:gaming-gamedvr"),
                recommend: rec_dvr,
                changes: &[],
                warnings: &[],
            },
            vec![
                dword(r"System\GameConfigStore", "GameDVR_Enabled", 0, Some("1")),
                dword(r"Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", 0, Some("1")),
            ],
            None,
        ),
        reg(
            Meta {
                id: "game.nexus-off",
                stage: Gaming,
                icon: '\u{E7FC}',
                title: "Не открывать Game Bar кнопкой геймпада",
                summary: "Кнопка Xbox на геймпаде не вызывает оверлей посреди игры.",
                effect: "Отключает открытие Xbox Game Bar по кнопке Xbox на геймпаде. Сам Game Bar остаётся доступен по Win+G.",
                why: "Случайное нажатие кнопки больше не выбрасывает из игры в оверлей.",
                caveat: None,
                note: None,
                settings_uri: Some("ms-settings:gaming-gamebar"),
                recommend: rec_neutral,
                changes: &[],
                warnings: &[],
            },
            vec![dword(r"Software\Microsoft\GameBar", "UseNexusForGameBarEnabled", 0, Some("1"))],
            None,
        ),
        reg(
            Meta {
                id: "ui.toasts-off",
                stage: Gaming,
                icon: '\u{E7ED}',
                title: "Отключить всплывающие уведомления",
                summary: "Уведомления не появляются поверх игры.",
                effect: "Windows перестаёт показывать всплывающие баннеры. Уведомления по-прежнему копятся в центре уведомлений (Win+N).",
                why: "Баннер поверх полноэкранной игры может вызвать короткий фриз или свернуть её. И просто отвлекает.",
                caveat: Some("Сообщения из мессенджеров и почты придётся смотреть в центре уведомлений."),
                note: Some("после перезахода"),
                settings_uri: Some("ms-settings:notifications"),
                recommend: rec_neutral,
                changes: &[],
                warnings: &[],
            },
            vec![dword(
                r"Software\Microsoft\Windows\CurrentVersion\PushNotifications",
                "ToastEnabled",
                0,
                Some("1"),
            )],
            None,
        ),
        reg_pkg(
            Meta {
                id: "game.gamebar-background-off",
                stage: Gaming,
                icon: '\u{E7FC}',
                title: "Не держать Xbox Game Bar в фоне",
                summary: "Game Bar запускается, только когда вы нажимаете Win+G.",
                effect: "Windows разрешает приложению Xbox Game Bar работать в фоне всё время, даже если вы им не пользуетесь. Настройка снимает это разрешение (Параметры → Приложения → Game Bar → Фоновая работа).",
                why: "Минус один постоянный фоновый процесс с оверлеем и счётчиками производительности. Сам Game Bar остаётся и открывается по Win+G.",
                caveat: Some("Виджеты Game Bar (производительность, звук) будут открываться на секунду дольше."),
                note: None,
                settings_uri: Some("ms-settings:appsfeatures"),
                recommend: rec_yes_generic,
                changes: &[],
                warnings: &[],
            },
            vec![
                dword(
                    r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications\Microsoft.XboxGamingOverlay_8wekyb3d8bbwe",
                    "Disabled",
                    1,
                    Some("0"),
                ),
                dword(
                    r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications\Microsoft.XboxGamingOverlay_8wekyb3d8bbwe",
                    "DisabledByUser",
                    1,
                    Some("0"),
                ),
            ],
            "Microsoft.XboxGamingOverlay_",
        ),
        reg(
            Meta {
                id: "game.windowed-optimizations",
                stage: Gaming,
                icon: '\u{E7F4}',
                title: "Оптимизация для игр в окне",
                summary: "Игры в окне и «без рамки» выводят кадры так же быстро, как в полноэкранном режиме.",
                effect: "Включает штатную настройку «Оптимизации для игр в оконном режиме» (Параметры → Дисплей → Графика). Старые игры на DirectX 10 и 11 переводятся на современную модель вывода кадров (flip model).",
                why: "Ниже задержка ввода и работают G-Sync/FreeSync и Auto HDR в оконном режиме. Остальные графические настройки Windows в этой строке Xenon Helper не трогает.",
                caveat: Some("В редких старых играх может появиться мерцание. Тогда выключите настройку."),
                note: Some("после перезапуска игры"),
                settings_uri: Some("ms-settings:display-advancedgraphics"),
                recommend: rec_yes_generic,
                changes: &[],
                warnings: &[],
            },
            vec![RegValue {
                path: r"Software\Microsoft\DirectX\UserGpuPreferences",
                name: "DirectXUserGlobalSettings",
                target: Target::KvSet("SwapEffectUpgradeEnable", "1"),
                default: None,
            }],
            None,
        ),
        // ------------------------------------------------ Уровень 3: Глубже
        reg_pkg(
            Meta {
                id: "ui.widgets-off",
                stage: Deep,
                icon: '\u{E8A9}',
                title: "Отключить виджеты",
                summary: "Кнопка виджетов с погодой и новостями исчезает с панели задач.",
                effect: "Панель виджетов построена на WebView2, то есть на движке браузера Edge. Пока кнопка на панели задач, Windows держит процессы виджетов запущенными и периодически подгружает новости и погоду.",
                why: "Освобождает обычно 100–300 МБ памяти и фоновую сетевую активность. На играх это заметно, если памяти 16 ГБ и меньше.",
                caveat: Some("Погода на панели задач и лента новостей пропадут. Вернуть можно здесь же или в Параметрах."),
                note: None,
                settings_uri: Some("ms-settings:taskbar"),
                recommend: rec_background,
                changes: &[],
                warnings: &[],
            },
            vec![dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "TaskbarDa", 0, Some("1"))],
            "MicrosoftWindows.Client.WebExperience_",
        ),
        reg(
            Meta {
                id: "system.search-cloud-off",
                stage: Deep,
                icon: '\u{E721}',
                title: "Поиск без интернета",
                summary: "Поиск в Пуске ищет только на компьютере, без Bing и облака.",
                effect: "Выключает веб-результаты Bing в поиске, поиск по OneDrive, Outlook и рабочей учётной записи, а также историю поиска на устройстве (Параметры → Конфиденциальность → Разрешения для поиска).",
                why: "Каждое нажатие клавиши в поиске больше не уходит в интернет: результаты появляются быстрее, меньше фоновой сетевой активности.",
                caveat: Some("Файлы из OneDrive, которых нет на диске, в поиске Пуска больше не найдутся."),
                note: Some("после перезахода"),
                settings_uri: Some("ms-settings:search-permissions"),
                recommend: rec_yes_generic,
                changes: &[],
                warnings: &[],
            },
            vec![
                dword(r"Software\Microsoft\Windows\CurrentVersion\Search", "BingSearchEnabled", 0, Some("1")),
                dword(r"Software\Microsoft\Windows\CurrentVersion\SearchSettings", "IsMSACloudSearchEnabled", 0, Some("1")),
                dword(r"Software\Microsoft\Windows\CurrentVersion\SearchSettings", "IsAADCloudSearchEnabled", 0, Some("1")),
                dword(r"Software\Microsoft\Windows\CurrentVersion\SearchSettings", "IsDeviceSearchHistoryEnabled", 0, Some("1")),
            ],
            None,
        ),
        reg(
            Meta {
                id: "ui.transparency-off",
                stage: Deep,
                icon: '\u{E790}',
                title: "Отключить прозрачность окон",
                summary: "Без эффекта «стекла» у панели задач, Пуска и окон.",
                effect: "Прозрачность и размытие рассчитываются видеокартой постоянно, пока на экране есть такие элементы.",
                why: "Освобождает немного ресурсов видеокарты и памяти. Сильнее всего заметно на встроенной графике и ноутбуках.",
                caveat: Some("Интерфейс станет более «плоским»."),
                note: None,
                settings_uri: Some("ms-settings:colors"),
                recommend: rec_visual,
                changes: &[],
                warnings: &[],
            },
            vec![dword(
                r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "EnableTransparency",
                0,
                Some("1"),
            )],
            None,
        ),
        reg(
            Meta {
                id: "ui.animations-off",
                stage: Deep,
                icon: '\u{E916}',
                title: "Отключить анимацию окон",
                summary: "Окна сворачиваются и разворачиваются мгновенно.",
                effect: "Убирает анимацию сворачивания и разворачивания окон. Альт-таб из игры и обратно происходит без задержки на эффект.",
                why: "Система ощущается быстрее, особенно на слабом ПК.",
                caveat: None,
                note: None,
                settings_uri: Some("ms-settings:easeofaccess-visualeffects"),
                recommend: rec_visual,
                changes: &[],
                warnings: &[],
            },
            vec![string(r"Control Panel\Desktop\WindowMetrics", "MinAnimate", "0", Some("1"))],
            Some(system::apply_animation_from_registry as fn()),
        ),
        Box::new(RegistryTweak {
            meta: Meta {
                id: "ui.clean-start",
                stage: Deep,
                icon: '\u{E8FC}',
                title: "Чистый пуск",
                summary: "В меню «Пуск» остаются только закреплённые приложения.",
                effect: "Выключает в Пуске разделы «Недавние» (новые приложения, недавние файлы, советы) и «Все» (полный список приложений). Раздел «Закреплено» остаётся.",
                why: "В Пуске только то, что вы закрепили сами, а недавние файлы не видны тем, кто рядом с экраном. Это про порядок: прироста FPS не ждите.",
                caveat: Some("Приложения и файлы не удаляются. Незакреплённую программу можно найти поиском: нажмите Win и начните вводить название. При выключении всё вернётся."),
                note: Some("после перезагрузки"),
                settings_uri: Some("ms-settings:personalization-start"),
                recommend: rec_clean_start,
                changes: &[
                    ("Что меняется", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Start: ShowPinnedSection = 1, ShowRecentSection = 0, ShowAllAppsSection = 0. Это переключатели из Параметров → Персонализация → Пуск."),
                    ("Если Windows 11 давно не обновлялась", "В прежнем Пуске нельзя выключить разделы целиком. Тогда убираются недавние приложения, файлы, советы и напоминания об учётной записи. На месте блока может остаться пустота, а недавние файлы пропадут и в Проводнике."),
                ],
                warnings: &[],
            },
            values: clean_start_values(has_new_start()),
            after_change: None,
            package: None,
            min_build: 22000,
            restart: true,
            present: None,
        }),
        Box::new(ClassicMenuTweak {
            meta: Meta {
                id: "ui.classic-context-menu",
                stage: Deep,
                icon: '\u{E8FD}',
                title: "Вернуть старое контекстное меню",
                summary: "Правая кнопка мыши сразу открывает полное меню, как в Windows 10.",
                effect: "В Windows 11 правая кнопка мыши открывает сокращённое меню, а остальные команды спрятаны за пунктом «Показать дополнительные параметры». Настройка не даёт Проводнику загрузить новое меню, и он показывает прежнее, где все пункты на виду.",
                why: "Команды архиваторов, редакторов и видеодрайвера доступны без лишнего клика. Это про удобство: прироста FPS не ждите.",
                caveat: Some("Меню сменится после перезагрузки ПК. Ссылка есть в этой карточке, перед перезагрузкой Xenon Helper переспросит."),
                note: Some("после перезагрузки"),
                settings_uri: None,
                recommend: rec_classic_menu,
                changes: &[(
                    "Что меняется",
                    r"HKCU\Software\Classes\CLSID: два ключа, {86ca1aa0-34aa-4e8b-a509-50c905bae2a2} и {51668040-5e31-4023-bbe3-149163bd80f1}, с пустым InprocServer32. Второй нужен после обновлений Windows с осени 2026. При выключении созданные ключи удаляются.",
                )],
                warnings: &["Microsoft официально не поддерживает этот способ. После крупного обновления Windows новое меню может вернуться, даже если здесь включено."],
            },
        }),
        reg(
            Meta {
                id: "ui.menu-delay",
                stage: Deep,
                icon: '\u{E700}',
                title: "Быстрые меню",
                summary: "Вложенные меню открываются почти сразу.",
                effect: "Сокращает задержку перед открытием подменю с 400 до 100 мс.",
                why: "Контекстные меню и меню программ откликаются заметно живее.",
                caveat: None,
                note: Some("после перезахода"),
                settings_uri: None,
                recommend: rec_neutral,
                changes: &[],
                warnings: &[],
            },
            vec![string(r"Control Panel\Desktop", "MenuShowDelay", "100", Some("400"))],
            None,
        ),
        reg(
            Meta {
                id: "system.background-apps-off",
                stage: Deep,
                icon: '\u{E71D}',
                title: "Запретить фоновую работу приложений",
                summary: "Приложения из Microsoft Store не работают в фоне.",
                effect: "Приложения Store (Почта, Погода, Xbox и другие) не запускаются в фоне, когда вы их не используете. Обычные программы (Steam, Discord) не затрагиваются.",
                why: "Меньше занятой памяти и фоновой активности процессора и сети.",
                caveat: Some("Уведомления этих приложений могут приходить с задержкой."),
                note: Some("после перезахода"),
                settings_uri: Some("ms-settings:privacy-backgroundapps"),
                recommend: rec_background,
                changes: &[],
                warnings: &[],
            },
            vec![
                dword(
                    r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications",
                    "GlobalUserDisabled",
                    1,
                    Some("0"),
                ),
                dword(r"Software\Microsoft\Windows\CurrentVersion\Search", "BackgroundAppGlobalToggle", 0, Some("1")),
            ],
            None,
        ),
        reg(
            Meta {
                id: "system.tips-off",
                stage: Deep,
                icon: '\u{E789}',
                title: "Отключить советы и рекламу Windows",
                summary: "Без «рекомендаций», рекламы в Пуске и рекламного идентификатора.",
                effect: "Windows перестаёт подгружать советы, предложения приложений и рекламу в меню «Пуск» и на экране блокировки, а приложениям не выдаётся рекламный идентификатор.",
                why: "Меньше фоновых загрузок и всплывающих подсказок, больше приватности.",
                caveat: None,
                note: None,
                settings_uri: Some("ms-settings:privacy-general"),
                recommend: rec_yes_generic,
                changes: &[],
                warnings: &[],
            },
            vec![
                dword(
                    r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                    "SubscribedContent-338389Enabled",
                    0,
                    Some("1"),
                ),
                dword(
                    r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                    "SystemPaneSuggestionsEnabled",
                    0,
                    Some("1"),
                ),
                dword(
                    r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
                    "SoftLandingEnabled",
                    0,
                    Some("1"),
                ),
                dword(r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0, Some("1")),
            ],
            None,
        ),
        reg(
            Meta {
                id: "ui.taskbar-peek-off",
                stage: Deep,
                icon: '\u{E75B}',
                title: "Отключить анимации панели задач и Aero Peek",
                summary: "Панель задач без анимаций, рабочий стол не «просвечивает» при наведении.",
                effect: "Выключает анимацию значков и миниатюр на панели задач (TaskbarAnimations) и Aero Peek: предпросмотр рабочего стола, когда курсор у правого края панели задач (EnableAeroPeek).",
                why: "Меньше работы для DWM, который рисует рабочий стол. Панель задач откликается мгновенно, а случайное наведение в углу не делает все окна прозрачными посреди игры.",
                caveat: Some("Миниатюры окон при наведении на значок останутся, просто без анимации."),
                note: Some("после перезахода"),
                settings_uri: Some("ms-settings:easeofaccess-visualeffects"),
                recommend: rec_visual,
                changes: &[],
                warnings: &[],
            },
            vec![
                dword(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "TaskbarAnimations", 0, Some("1")),
                dword(r"Software\Microsoft\Windows\DWM", "EnableAeroPeek", 0, Some("1")),
            ],
            None,
        ),
        // ------------------------------------------------ Страница «Проводник»: разделы слева
        explorer(
            "explorer.nav-home", '\u{E80F}', "Скрыть «Главную»", "Раздел с недавними файлами и закреплёнными папками.", "Без «Главной» список слева короче, а недавние файлы не на виду.", None,
            vec![dword(NAV_HOME, "System.IsPinnedToNameSpaceTree", 0, Some("1"))],
            Some(|| system::windows_build().is_some_and(|b| b >= 22621)),
        ),
        explorer(
            "explorer.nav-gallery", '\u{E91B}', "Скрыть «Галерею»", "Лента всех фотографий из папки «Изображения» и OneDrive.", "Если смотрите фото в папках, раздел только занимает место.", Some("Сами фотографии остаются в своих папках."),
            vec![dword(NAV_GALLERY, "System.IsPinnedToNameSpaceTree", 0, Some("1"))],
            Some(|| system::windows_build().is_some_and(|b| b >= 22631)),
        ),
        explorer(
            "explorer.nav-onedrive", '\u{E753}', "Скрыть OneDrive", "Облачная папка Microsoft.", "Если не пользуетесь облаком Microsoft, раздел не нужен. Синхронизация и файлы не затрагиваются.", Some("OneDrive может вернуть раздел после своего обновления. Тогда скройте его ещё раз."),
            vec![dword(NAV_ONEDRIVE, "System.IsPinnedToNameSpaceTree", 0, Some("1"))],
            Some(|| system::reg_key_exists(NAV_ONEDRIVE)),
        ),
        explorer(
            "explorer.nav-network", '\u{E968}', "Скрыть «Сеть»", "Компьютеры и устройства в локальной сети.", "Дома раздел обычно пуст, а при открытии долго ищет устройства.", Some(r"Общие папки по-прежнему открываются по адресу вида \\имя-пк."),
            vec![dword(NAV_NETWORK, "System.IsPinnedToNameSpaceTree", 0, Some("1"))],
            None,
        ),
        explorer(
            "explorer.nav-linux", '\u{E756}', "Скрыть Linux", "Файлы подсистемы Windows для Linux (WSL).", "Если открываете файлы Linux из терминала, раздел слева не нужен.", None,
            vec![dword(NAV_LINUX, "System.IsPinnedToNameSpaceTree", 0, Some("1"))],
            Some(|| system::reg_key_exists(r"Software\Microsoft\Windows\CurrentVersion\Lxss")),
        ),
        // ------------------------------------------------ Страница «Проводник»: поведение
        explorer(
            "explorer.open-this-pc", '\u{E7F4}', "Открывать «Этот компьютер»",
            "Проводник сразу показывает диски, а не «Главную».",
            "До дисков и игр на один клик меньше.",
            None,
            vec![dword(EXPLORER_ADVANCED, "LaunchTo", 1, Some("2"))],
            None,
        ),
        explorer(
            "explorer.no-recent", '\u{E81C}', "Не показывать недавние файлы и частые папки",
            "На «Главной» и слева остаётся только то, что вы закрепили сами.",
            "Проводник не добавляет папки в список слева сам, а недавние файлы не видны посторонним.",
            Some("Файлы не удаляются, исчезают только ссылки на них."),
            vec![
                dword(EXPLORER_KEY, "ShowRecent", 0, Some("1")),
                dword(EXPLORER_KEY, "ShowFrequent", 0, Some("1")),
                dword(EXPLORER_KEY, "ShowRecommendations", 0, Some("1")),
                dword(EXPLORER_KEY, "ShowCloudFilesInQuickAccess", 0, Some("1")),
            ],
            None,
        ),
        explorer(
            "explorer.no-ads", '\u{E789}', "Не показывать рекламу OneDrive",
            "Проводник не предлагает подписку и резервное копирование в облако.",
            "Над файлами не появляются баннеры Microsoft.",
            Some("Вместе с рекламой пропадут и уведомления о состоянии синхронизации OneDrive в окне Проводника."),
            vec![dword(EXPLORER_ADVANCED, "ShowSyncProviderNotifications", 0, Some("1"))],
            None,
        ),
        // ------------------------------------------------ Уровень 4: Максимум
        Box::new(MachineTweak {
            meta: Meta {
                id: "system.power-throttling-off",
                stage: Max,
                icon: '\u{E9F5}',
                title: "Отключить Power Throttling",
                summary: "Windows не переводит фоновые программы в режим экономии энергии.",
                effect: "Power Throttling (EcoQoS) сам решает, какие процессы «неважны», и запускает их на пониженной частоте или на энергоэффективных ядрах. Параметр PowerThrottlingOff = 1 выключает это для всей системы.",
                why: "Иногда Windows ошибается и душит то, что нужно игре: Discord, OBS, античит, лаунчер или саму игру, если она свернута на втором мониторе. Без троттлинга все процессы получают полную частоту.",
                caveat: Some("Чуть выше энергопотребление в простое. На ноутбуке заметно сократит время от батареи."),
                note: Some("после перезагрузки"),
                settings_uri: None,
                recommend: rec_power_throttling,
                changes: &[
                    ("Что меняется", r"HKLM\SYSTEM\CurrentControlSet\Control\Power\PowerThrottling, PowerThrottlingOff = 1 (по умолчанию параметра нет, троттлинг включён)."),
                    ("Почему нужен администратор", "Это общесистемный параметр. Windows покажет запрос UAC только для одной команды reg.exe, сам Xenon Helper продолжает работать без прав."),
                ],
                warnings: &[],
            },
            path: r"SYSTEM\CurrentControlSet\Control\Power\PowerThrottling",
            name: "PowerThrottlingOff",
            value: 1,
            default: 0,
            also: None,
        }),
        Box::new(MachineTweak {
            meta: Meta {
                id: "system.responsiveness",
                stage: Max,
                icon: '\u{E9D9}',
                title: "Меньше резерва процессора для фона",
                summary: "Мультимедийный планировщик оставляет фоновым задачам 10% процессора вместо 20%.",
                effect: "Служба планировщика мультимедиа (MMCSS) повышает приоритет игр и звука, но всегда держит часть процессора для низкоприоритетных фоновых задач. SystemResponsiveness = 10 уменьшает этот резерв с 20% до 10%, это минимум по документации Microsoft.",
                why: "Игре и звуку, которые используют MMCSS, достаётся больше процессорного времени под нагрузкой. Значение 0, которое советуют некоторые сборки, Windows всё равно считает за 10, поэтому Xenon Helper сразу ставит 10.",
                caveat: Some("Эффект небольшой и заметен в основном на процессорах с малым числом ядер."),
                note: Some("после перезагрузки"),
                settings_uri: None,
                recommend: rec_responsiveness,
                changes: &[
                    ("Что меняется", r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile, SystemResponsiveness = 10 (по умолчанию 20)."),
                    ("Почему нужен администратор", "Это общесистемный параметр. Windows покажет запрос UAC только для одной команды reg.exe, сам Xenon Helper продолжает работать без прав."),
                ],
                warnings: &[],
            },
            path: r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile",
            name: "SystemResponsiveness",
            value: 10,
            default: 20,
            also: None,
        }),
        Box::new(LowLatencyPlanTweak {
            meta: Meta {
                id: "power.low-latency-plan",
                stage: Max,
                icon: '\u{E7E8}',
                title: "План питания «Низкая задержка»",
                summary: "Процессор, USB и PCIe не экономят энергию ради минимальной задержки.",
                effect: "Xenon Helper создаёт отдельную схему «Xenon Helper Low Latency» на основе «Сбалансированной» и выставляет в ней параметры из плана Hybred Low Latency. Ваши схемы питания не меняются.",
                why: "Убирает микрозадержки, которые возникают, когда Windows будит ядра процессора, USB-порты и PCIe-устройства. Меньше задержка ввода и ровнее время кадра.",
                caveat: Some("Пока план включён, активна схема «Xenon Helper Low Latency». При выключении Xenon Helper вернёт ту схему, что была активна до него, и удалит только свою."),
                note: None,
                settings_uri: Some("ms-settings:powersleep"),
                recommend: rec_low_latency,
                changes: LOW_LATENCY_CHANGES,
                warnings: LOW_LATENCY_WARNINGS,
            },
        }),
        // ------------------------------------------------ Приватность
        Box::new(MachineTweak {
            meta: Meta {
                id: "privacy.optional-diagnostics-off",
                stage: Privacy,
                icon: '\u{E9D9}',
                title: "Не отправлять необязательные диагностические данные",
                summary: "В Microsoft уходят только обязательные данные, без истории сайтов и программ.",
                effect: "Необязательные данные включают сведения о том, какие программы вы запускаете и сколько ими пользуетесь, посещённые в Edge сайты и расширенные отчёты об ошибках. Эта настройка оставляет только обязательный уровень: сведения об устройстве, его исправности и обновлениях.",
                why: "Меньше личных данных уходит с ПК и меньше фоновых отправок. На FPS это почти не влияет, смысл здесь в приватности.",
                caveat: Some("В Параметрах появится пометка, что настройкой управляет организация: так Windows показывает любую политику. Если вы участник Windows Insider, не включайте: программе нужны необязательные данные."),
                note: Some("после перезагрузки"),
                settings_uri: Some("ms-settings:privacy-feedback"),
                recommend: rec_privacy,
                changes: &[
                    ("Что меняется", r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection, AllowTelemetry = 1 (по умолчанию параметра нет, выбор делается в Параметрах)."),
                    ("Почему нужен администратор", "Это общесистемный параметр. Windows покажет запрос UAC только для одной команды reg.exe, сам Xenon Helper продолжает работать без прав."),
                ],
                warnings: &[],
            },
            path: r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
            name: "AllowTelemetry",
            value: 1,
            default: 3,
            also: Some(diagnostics_off_in_settings),
        }),
        reg(
            Meta {
                id: "privacy.tailored-off",
                stage: Privacy,
                icon: '\u{E789}',
                title: "Отключить персонализированные предложения",
                summary: "Windows не подбирает советы и рекламу по диагностическим данным.",
                effect: "Windows использует диагностические данные этого ПК, чтобы показывать подобранные под вас советы, рекламу и рекомендации. Настройка запрещает такое использование.",
                why: "Меньше навязчивых подсказок сразу после установки Windows, и данные о вас не идут на рекламу.",
                caveat: Some("Обычные советы могут остаться. Их выключает твик «Отключить советы и рекламу Windows» на уровне 3."),
                note: None,
                settings_uri: Some("ms-settings:privacy-feedback"),
                recommend: rec_privacy,
                changes: &[],
                warnings: &[],
            },
            vec![dword(
                r"Software\Microsoft\Windows\CurrentVersion\Privacy",
                "TailoredExperiencesWithDiagnosticDataEnabled",
                0,
                Some("1"),
            )],
            None,
        ),
        Box::new(MachineTweak {
            meta: Meta {
                id: "privacy.activity-history-off",
                stage: Privacy,
                icon: '\u{E81C}',
                title: "Не вести журнал действий",
                summary: "Windows не записывает, какие программы, файлы и сайты вы открывали.",
                effect: "Журнал действий хранит на ПК список открытых программ, документов и сайтов. Настройка запрещает Windows его пополнять.",
                why: "На ПК не копится история ваших действий. Прироста FPS не ждите, это про приватность.",
                caveat: Some("Уже записанный журнал не удаляется. Очистить его можно в Параметрах."),
                note: Some("после перезагрузки"),
                settings_uri: Some("ms-settings:privacy-activityhistory"),
                recommend: rec_privacy,
                changes: &[
                    ("Что меняется", r"HKLM\SOFTWARE\Policies\Microsoft\Windows\System, PublishUserActivities = 0 (по умолчанию параметра нет, журнал ведётся)."),
                    ("Почему нужен администратор", "Это общесистемный параметр. Windows покажет запрос UAC только для одной команды reg.exe, сам Xenon Helper продолжает работать без прав."),
                ],
                warnings: &[],
            },
            path: r"SOFTWARE\Policies\Microsoft\Windows\System",
            name: "PublishUserActivities",
            value: 0,
            default: 1,
            also: None,
        }),
        reg(
            Meta {
                id: "privacy.feedback-off",
                stage: Privacy,
                icon: '\u{E939}',
                title: "Не спрашивать отзывы о Windows",
                summary: "Windows не показывает окна с просьбой оценить её работу.",
                effect: "Частота запросов отзывов ставится на «Никогда» (Параметры → Конфиденциальность → Диагностика и отзывы).",
                why: "Окно с опросом не выскочит во время игры или работы.",
                caveat: None,
                note: None,
                settings_uri: Some("ms-settings:privacy-feedback"),
                recommend: rec_privacy,
                changes: &[],
                warnings: &[],
            },
            vec![dword(r"Software\Microsoft\Siuf\Rules", "NumberOfSIUFInPeriod", 0, None)],
            None,
        ),
    ]
}

#[cfg(test)]
mod tests {

    /// Проверка на настоящем ПК: выключить план «Низкая задержка» и включить снова.
    /// Требует, чтобы план был включён через Xenon Helper; в конце всё как было.
    #[test]
    #[ignore = "меняет активную схему питания и возвращает её"]
    fn plan_roundtrip_real() {
        let (mut backup, _) = BackupStore::load();
        let t = all().into_iter().find(|t| t.meta().id == "power.low-latency-plan").unwrap();
        assert!(t.is_applied(), "план должен быть включён до проверки");
        let previous = backup.get("power.low-latency-plan").unwrap().power_scheme_guid.clone().unwrap();
        t.revert(&mut backup).unwrap();
        assert_eq!(active_scheme().as_deref(), Some(previous.as_str()));
        assert!(!scheme_exists(XENON_PLAN));
        assert!(!backup.has("power.low-latency-plan"));
        t.apply(&mut backup).unwrap();
        assert!(t.is_applied());
        assert_eq!(backup.get("power.low-latency-plan").unwrap().power_scheme_guid.as_deref(), Some(previous.as_str()));
        println!("plan ok: previous {previous}");
    }

    use super::*;

    /// Каждый твик HKCU включается и возвращает реестр ровно в исходное состояние.
    #[test]
    #[ignore = "меняет реестр: запускать только на тестовой машине"]
    fn user_tweaks_revert_exactly() {
        let (mut backup, _) = BackupStore::load();
        let snapshot = |t: &TweakBackup| -> Vec<Option<(String, String)>> {
            t.registry
                .iter()
                .map(|o| system::reg_read(&o.path, &o.name).map(|c| (c.kind.as_str().to_string(), c.data)))
                .collect()
        };
        let mut n = 0;
        for t in all().iter().filter(|t| !t.needs_admin() && t.meta().id != "power.low-latency-plan") {
            let id = t.meta().id;
            t.apply(&mut backup).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert!(t.is_applied(), "{id} не включился");
            let saved = backup.get(id).unwrap().clone();
            t.revert(&mut backup).unwrap();
            let original: Vec<_> = saved
                .registry
                .iter()
                .map(|o| o.existed.then(|| (o.kind.clone().unwrap(), o.data.clone().unwrap())))
                .collect();
            assert_eq!(snapshot(&saved), original, "{id} не вернулся");
            assert!(!backup.has(id));
            for key in &saved.created_keys {
                assert!(!system::reg_key_exists(key), "{id}: остался ключ {key}");
            }
            n += 1;
        }
        assert!(n >= 20, "{n}");
    }

    /// Чужое значение и чужие ключи рядом после отката остаются как были.
    #[test]
    #[ignore = "меняет реестр: запускать только на тестовой машине"]
    fn classic_menu_keeps_foreign_keys() {
        let (mut backup, _) = BackupStore::load();
        let t = all().into_iter().find(|t| t.meta().id == "ui.classic-context-menu").unwrap();
        let first = inproc_path(NEW_MENU_CLSIDS[0]);
        let second = inproc_path(NEW_MENU_CLSIDS[1]);
        assert!(!system::reg_key_exists(&first) && !system::reg_key_exists(&second), "ключи уже есть");
        // Старый способ: только первый ключ. Это ещё не «включено», второй добавляет Xenon Helper.
        system::reg_write(&first, "", &Kind::String, "").unwrap();
        system::reg_write(&first, "ThreadingModel", &Kind::String, "Apartment").unwrap();
        assert!(!t.is_applied());
        t.apply(&mut backup).unwrap();
        t.apply(&mut backup).unwrap(); // повторное включение не портит бэкап
        assert!(t.is_applied());
        t.revert(&mut backup).unwrap();
        assert_eq!(system::reg_read(&first, "").unwrap().data, "");
        assert_eq!(system::reg_read(&first, "ThreadingModel").unwrap().data, "Apartment");
        assert!(!system::reg_key_exists(&format!(r"{CLASSES_CLSID}\{}", NEW_MENU_CLSIDS[1])));
        // Убираем за собой.
        system::reg_delete_value(&first, "").unwrap();
        system::reg_delete_value(&first, "ThreadingModel").unwrap();
        system::reg_delete_key_if_empty(&first).unwrap();
        system::reg_delete_key_if_empty(&format!(r"{CLASSES_CLSID}\{}", NEW_MENU_CLSIDS[0])).unwrap();
    }

    /// В новом Пуске меняются только три раздела, общий параметр Проводника не трогаем.
    #[test]
    fn clean_start_touches_only_sections() {
        let names = |new| clean_start_values(new).iter().map(|v| v.name).collect::<Vec<_>>();
        assert_eq!(names(true), ["ShowPinnedSection", "ShowRecentSection", "ShowAllAppsSection"]);
        assert!(names(false).contains(&"Start_TrackDocs"));
    }

    #[test]
    fn every_tweak_is_explained() {
        let mut ids = std::collections::HashSet::new();
        for t in all() {
            let m = t.meta();
            assert!(ids.insert(m.id), "{} повторяется", m.id);
            assert!(!m.summary.is_empty() && !m.effect.is_empty() && !m.why.is_empty(), "{}", m.id);
        }
    }
}

//! Работа с Windows: реестр текущего пользователя (HKCU), системные параметры HKLM
//! (только через запрос UAC), SystemParametersInfo,
//! powercfg, точка восстановления, скругление углов окна.
//!
//! Здесь нет ничего, что удаляет файлы, трогает службы, защитник или обновления.

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::Command;
use winreg::enums::*;
use winreg::RegKey;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// ---------------------------------------------------------------- реестр HKCU

/// Тип значения реестра. Поддерживаются только те, что можно точно сохранить и восстановить.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    DWord,
    QWord,
    String,
    ExpandString,
    Other(String),
}

impl Kind {
    /// Имя типа в формате бэкапа (совпадает с RegistryValueKind из C#-версии).
    pub fn as_str(&self) -> &str {
        match self {
            Kind::DWord => "DWord",
            Kind::QWord => "QWord",
            Kind::String => "String",
            Kind::ExpandString => "ExpandString",
            Kind::Other(s) => s,
        }
    }

    pub fn parse(s: &str) -> Result<Kind, String> {
        match s {
            "DWord" => Ok(Kind::DWord),
            "QWord" => Ok(Kind::QWord),
            "String" => Ok(Kind::String),
            "ExpandString" => Ok(Kind::ExpandString),
            other => Err(format!("Тип {other} не поддерживается для отката.")),
        }
    }
}

/// Текущее значение параметра: тип и данные в виде строки (числа как знаковые десятичные).
pub struct Current {
    pub kind: Kind,
    pub data: String,
}

fn hkcu() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

fn utf16_to_string(bytes: &[u8]) -> String {
    let wide: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&wide)
        .trim_end_matches('\0')
        .to_string()
}

/// Читает значение из HKCU. `None`, если ключа или значения нет.
pub fn reg_read(path: &str, name: &str) -> Option<Current> {
    read_from(&hkcu(), path, name)
}

/// Читает значение из HKLM. Чтение не требует прав администратора.
pub fn reg_read_machine(path: &str, name: &str) -> Option<Current> {
    read_from(&RegKey::predef(HKEY_LOCAL_MACHINE), path, name)
}

fn read_from(root: &RegKey, path: &str, name: &str) -> Option<Current> {
    let key = root.open_subkey_with_flags(path, KEY_READ).ok()?;
    let raw = key.get_raw_value(name).ok()?;
    let bytes: &[u8] = &raw.bytes;
    let current = match raw.vtype {
        REG_DWORD if bytes.len() >= 4 => Current {
            kind: Kind::DWord,
            data: i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]).to_string(),
        },
        REG_QWORD if bytes.len() >= 8 => {
            let mut b = [0u8; 8];
            b.copy_from_slice(&bytes[..8]);
            Current {
                kind: Kind::QWord,
                data: i64::from_le_bytes(b).to_string(),
            }
        }
        REG_SZ => Current {
            kind: Kind::String,
            data: utf16_to_string(bytes),
        },
        REG_EXPAND_SZ => Current {
            kind: Kind::ExpandString,
            data: utf16_to_string(bytes),
        },
        ref other => Current {
            kind: Kind::Other(format!("{other:?}")),
            data: String::new(),
        },
    };
    Some(current)
}

/// Пишет значение в HKCU, создавая ключ при необходимости.
pub fn reg_write(path: &str, name: &str, kind: &Kind, data: &str) -> Result<(), String> {
    let (key, _) = hkcu()
        .create_subkey(path)
        .map_err(|e| format!("Не удалось открыть HKCU\\{path}: {e}"))?;
    let err = |e: std::io::Error| format!("Не удалось записать {name}: {e}");
    match kind {
        Kind::DWord => {
            let v: i64 = data
                .trim()
                .parse()
                .map_err(|_| format!("Неверное число для {name}: {data}"))?;
            key.set_value(name, &(v as u32)).map_err(err)
        }
        Kind::QWord => {
            let v: i64 = data
                .trim()
                .parse()
                .map_err(|_| format!("Неверное число для {name}: {data}"))?;
            key.set_value(name, &(v as u64)).map_err(err)
        }
        Kind::String | Kind::ExpandString => {
            let mut bytes: Vec<u8> = data.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
            bytes.extend_from_slice(&[0, 0]);
            let vtype = if *kind == Kind::String { REG_SZ } else { REG_EXPAND_SZ };
            let value = winreg::RegValue {
                bytes: bytes.into(),
                vtype,
            };
            key.set_raw_value(name, &value).map_err(err)
        }
        Kind::Other(t) => Err(format!("Тип {t} не поддерживается.")),
    }
}

/// Удаляет значение (не ключ!) из HKCU. Используется только при откате, если значения до Xenon Helper не было.
pub fn reg_delete_value(path: &str, name: &str) -> Result<(), String> {
    let Ok(key) = hkcu().open_subkey_with_flags(path, KEY_SET_VALUE) else {
        return Ok(());
    };
    match key.delete_value(name) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Не удалось вернуть {name}: {e}")),
    }
}

/// Есть ли такой ключ в HKCU.
pub fn reg_key_exists(path: &str) -> bool {
    hkcu().open_subkey_with_flags(path, KEY_READ).is_ok()
}

/// Каких ключей на пути ещё нет, от внешнего к вложенному.
pub fn reg_missing_keys(path: &str) -> Vec<String> {
    path.match_indices('\\')
        .map(|(i, _)| &path[..i])
        .chain([path])
        .filter(|p| !reg_key_exists(p))
        .map(str::to_string)
        .collect()
}

/// Удаляет ключ HKCU, только если в нём нет ни значений, ни вложенных ключей.
/// Используется при откате для ключей, которые создал сам Xenon Helper.
pub fn reg_delete_key_if_empty(path: &str) -> Result<(), String> {
    let Ok(key) = hkcu().open_subkey_with_flags(path, KEY_READ) else {
        return Ok(());
    };
    if key.enum_values().next().is_some() || key.enum_keys().next().is_some() {
        return Ok(());
    }
    drop(key);
    hkcu()
        .delete_subkey(path)
        .map_err(|e| format!("Не удалось убрать ключ HKCU\\{path}: {e}"))
}

/// Номер сборки Windows. Windows 11 начинается с 22000.
pub fn windows_build() -> Option<u32> {
    reg_read_machine(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber")
        .and_then(|c| c.data.trim().parse().ok())
}

/// Номер обновления внутри сборки (вторая часть «26200.9974»).
pub fn windows_revision() -> Option<u32> {
    reg_read_machine(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "UBR")
        .and_then(|c| c.data.trim().parse().ok())
}

/// Установлен ли у текущего пользователя пакет Microsoft Store с таким префиксом имени.
/// Читает список пакетов из HKCU, ничего не запускает.
pub fn package_installed(prefix: &str) -> bool {
    let path = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    let Ok(key) = hkcu().open_subkey_with_flags(path, KEY_READ) else {
        return true; // не смогли проверить: не прячем твик
    };
    key.enum_keys().flatten().any(|k| k.starts_with(prefix))
}

// ------------------------------------------------- значения автозагрузки (двоичные)

/// Где лежит параметр: у текущего пользователя или в системе.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Root {
    User,
    Machine,
}

fn root_key(root: Root) -> RegKey {
    match root {
        Root::User => hkcu(),
        Root::Machine => RegKey::predef(HKEY_LOCAL_MACHINE),
    }
}

/// Строковые значения ключа (имя, данные). Для списков автозагрузки Run.
pub fn reg_string_values(root: Root, path: &str) -> Vec<(String, String)> {
    let Ok(key) = root_key(root).open_subkey_with_flags(path, KEY_READ) else {
        return Vec::new();
    };
    key.enum_values()
        .flatten()
        .filter(|(_, v)| matches!(v.vtype, REG_SZ | REG_EXPAND_SZ))
        .map(|(name, v)| (name, utf16_to_string(&v.bytes)))
        .filter(|(name, _)| !name.is_empty())
        .collect()
}

/// Двоичное значение (REG_BINARY), например состояние программы в StartupApproved.
pub fn reg_binary(root: Root, path: &str, name: &str) -> Option<Vec<u8>> {
    let key = root_key(root).open_subkey_with_flags(path, KEY_READ).ok()?;
    let raw = key.get_raw_value(name).ok()?;
    (raw.vtype == REG_BINARY).then(|| raw.bytes.to_vec())
}

/// Имя попадает в командную строку reg.exe, поэтому кавычки и обратная черта в конце недопустимы.
fn check_reg_name(name: &str) -> Result<(), String> {
    if name.contains('"') || name.ends_with('\\') {
        return Err(format!("Необычное имя записи, Xenon Helper её не меняет: {name}"));
    }
    Ok(())
}

/// Пишет REG_BINARY. Для системы (HKLM) через запрос UAC и reg.exe.
pub fn set_binary(root: Root, path: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    match root {
        Root::User => {
            let (key, _) = hkcu()
                .create_subkey(path)
                .map_err(|e| format!("Не удалось открыть HKCU\\{path}: {e}"))?;
            let value = winreg::RegValue { bytes: bytes.to_vec().into(), vtype: REG_BINARY };
            key.set_raw_value(name, &value).map_err(|e| format!("Не удалось записать {name}: {e}"))
        }
        Root::Machine => {
            check_reg_name(name)?;
            let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
            run_reg_elevated(
                &format!("add \"HKLM\\{path}\" /v \"{name}\" /t REG_BINARY /d {hex} /f"),
                name,
            )
        }
    }
}

/// Удаляет значение. Для системы (HKLM) через запрос UAC.
pub fn delete_value(root: Root, path: &str, name: &str) -> Result<(), String> {
    match root {
        Root::User => reg_delete_value(path, name),
        Root::Machine => {
            if reg_binary(root, path, name).is_none() && reg_read_machine(path, name).is_none() {
                return Ok(());
            }
            check_reg_name(name)?;
            run_reg_elevated(&format!("delete \"HKLM\\{path}\" /v \"{name}\" /f"), name)
        }
    }
}

/// Сведения о пакете Store из HKCU: полное имя и папка установки.
pub struct PackageInfo {
    pub full_name: String,
    pub root_folder: String,
}

const PACKAGES: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

/// Основные пакеты Store текущего пользователя. Пакеты ресурсов (языки, масштабы) пропускаются:
/// у основного пакета поле ресурса пустое, поэтому в полном имени стоит «__» перед издателем.
pub fn packages() -> Vec<PackageInfo> {
    let Ok(key) = hkcu().open_subkey_with_flags(PACKAGES, KEY_READ) else {
        return Vec::new();
    };
    key.enum_keys()
        .flatten()
        .filter(|k| k.contains("__"))
        .map(|k| {
            let root_folder = key
                .open_subkey_with_flags(&k, KEY_READ)
                .ok()
                .and_then(|sub| sub.get_value::<String, _>("PackageRootFolder").ok())
                .unwrap_or_default();
            PackageInfo { full_name: k, root_folder }
        })
        .collect()
}

/// Имена вложенных ключей HKCU.
pub fn reg_subkeys(path: &str) -> Vec<String> {
    hkcu()
        .open_subkey_with_flags(path, KEY_READ)
        .map(|k| k.enum_keys().flatten().collect())
        .unwrap_or_default()
}

// ------------------------------------------------- применение «на лету» (WinAPI)

/// Применяет параметры мыши из реестра сразу, без перезахода.
pub fn apply_mouse_from_registry() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPIF_SENDCHANGE, SPI_SETMOUSE,
    };
    let get = |n: &str, d: i32| {
        reg_read("Control Panel\\Mouse", n)
            .and_then(|c| c.data.trim().parse::<i32>().ok())
            .unwrap_or(d)
    };
    let mut mouse = [
        get("MouseThreshold1", 6),
        get("MouseThreshold2", 10),
        get("MouseSpeed", 1),
    ];
    unsafe {
        SystemParametersInfoW(
            SPI_SETMOUSE,
            0,
            mouse.as_mut_ptr() as *mut c_void,
            SPIF_SENDCHANGE,
        );
    }
}

/// Применяет анимацию сворачивания окон из реестра сразу.
pub fn apply_animation_from_registry() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, ANIMATIONINFO, SPIF_SENDCHANGE, SPI_SETANIMATION,
    };
    let on = reg_read("Control Panel\\Desktop\\WindowMetrics", "MinAnimate")
        .map(|c| c.data.trim() != "0")
        .unwrap_or(true);
    let mut info = ANIMATIONINFO {
        cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32,
        iMinAnimate: on as i32,
    };
    unsafe {
        SystemParametersInfoW(
            SPI_SETANIMATION,
            info.cbSize,
            &mut info as *mut _ as *mut c_void,
            SPIF_SENDCHANGE,
        );
    }
}

// ------------------------------------------------------------------- powercfg

pub fn powercfg(args: &[&str]) -> Result<String, String> {
    let out = Command::new(sys_exe("powercfg.exe"))
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Не удалось запустить powercfg: {e}"))?;
    if !out.status.success() {
        return Err("powercfg завершился с ошибкой.".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Находит первый GUID вида xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx.
pub fn find_guid(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let groups = [8, 4, 4, 4, 12];
    'outer: for start in 0..b.len() {
        let mut i = start;
        for (g, &len) in groups.iter().enumerate() {
            for _ in 0..len {
                if i >= b.len() || !b[i].is_ascii_hexdigit() {
                    continue 'outer;
                }
                i += 1;
            }
            if g < groups.len() - 1 {
                if i >= b.len() || b[i] != b'-' {
                    continue 'outer;
                }
                i += 1;
            }
        }
        return Some(s[start..i].to_ascii_lowercase());
    }
    None
}

// -------------------------------------------------------- точка восстановления

pub enum RestoreResult {
    Created,
    /// Windows не создала новую точку (не чаще раза в сутки).
    NotNew,
    Cancelled,
    Failed,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Результат запуска программы с правами администратора.
enum Elevated {
    Exit(u32),
    Cancelled,
    Failed,
}

/// Запускает программу через UAC («runas») и ждёт её завершения.
fn run_elevated(file: &str, params: &str) -> Elevated {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, WaitForSingleObject, INFINITE,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let params = wide(params);
    let file = wide(file);
    let verb = wide("runas");

    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = SW_HIDE as _;

        if ShellExecuteExW(&mut info) == 0 {
            return if GetLastError() == ERROR_CANCELLED {
                Elevated::Cancelled
            } else {
                Elevated::Failed
            };
        }
        if info.hProcess.is_null() {
            return Elevated::Failed;
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code: u32 = 1;
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        Elevated::Exit(code)
    }
}

/// Создаёт точку восстановления штатной командой Checkpoint-Computer.
/// Windows сама покажет запрос UAC.
pub fn create_restore_point() -> RestoreResult {
    let script = "try { \
        $b = @(Get-ComputerRestorePoint -ErrorAction SilentlyContinue).Count; \
        Checkpoint-Computer -Description 'Xenon Helper' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop; \
        $a = @(Get-ComputerRestorePoint -ErrorAction SilentlyContinue).Count; \
        if ($a -gt $b) { exit 0 } else { exit 2 } \
    } catch { exit 1 }";
    let params = format!("-NoProfile -NonInteractive -WindowStyle Hidden -Command \"{script}\"");
    match run_elevated(&sys_exe(POWERSHELL), &params) {
        Elevated::Exit(0) => RestoreResult::Created,
        Elevated::Exit(2) => RestoreResult::NotNew,
        Elevated::Cancelled => RestoreResult::Cancelled,
        _ => RestoreResult::Failed,
    }
}

// ------------------------------------------------- системный реестр (HKLM, через UAC)

/// Полный путь к программе Windows: так вместо неё не запустится файл, подложенный рядом с .exe.
fn sys_exe(name: &str) -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    format!(r"{root}\System32\{name}")
}

const POWERSHELL: &str = r"WindowsPowerShell\v1.0\powershell.exe";

fn run_reg_elevated(params: &str, what: &str) -> Result<(), String> {
    match run_elevated(&sys_exe("reg.exe"), params) {
        Elevated::Exit(0) => Ok(()),
        Elevated::Exit(code) => Err(format!("Windows не дала изменить {what} (код {code}).")),
        Elevated::Cancelled => Err("Запрос прав администратора отклонён, ничего не изменено.".into()),
        Elevated::Failed => Err("Не удалось запросить права администратора.".into()),
    }
}

/// Пишет DWORD в HKLM. Windows покажет запрос UAC только для этой одной команды reg.exe.
pub fn machine_set_dword(path: &str, name: &str, value: u32) -> Result<(), String> {
    run_reg_elevated(
        &format!("add \"HKLM\\{path}\" /v {name} /t REG_DWORD /d {value} /f"),
        name,
    )
}

/// Удаляет значение (не ключ) из HKLM. Только для отката, если значения до Xenon Helper не было.
pub fn machine_delete_value(path: &str, name: &str) -> Result<(), String> {
    if reg_read_machine(path, name).is_none() {
        return Ok(());
    }
    run_reg_elevated(&format!("delete \"HKLM\\{path}\" /v {name} /f"), name)
}

// --------------------------------------------------------------------- окно

/// Просит Windows 11 скруглить углы окна без рамки. На Windows 10 просто ничего не делает.
pub fn round_window_corners(hwnd: isize) {
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE};
    let pref: i32 = 2; // DWMWCP_ROUND
    unsafe {
        DwmSetWindowAttribute(
            hwnd as _,
            DWMWA_WINDOW_CORNER_PREFERENCE as _,
            &pref as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

/// Находит окно Xenon Helper текущего процесса по заголовку и скругляет ему углы.
pub fn round_window_corners_by_title(title: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    let t = wide(title);
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), t.as_ptr());
        if hwnd.is_null() {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == std::process::id() {
            round_window_corners(hwnd as isize);
        }
    }
}

/// Применяет задержку повтора клавиш из реестра сразу.
pub fn apply_keyboard_from_registry() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPIF_SENDCHANGE};
    const SPI_SETKEYBOARDDELAY: u32 = 0x0017;
    let delay = reg_read("Control Panel\\Keyboard", "KeyboardDelay")
        .and_then(|c| c.data.trim().parse::<u32>().ok())
        .unwrap_or(1);
    unsafe {
        SystemParametersInfoW(SPI_SETKEYBOARDDELAY as _, delay, std::ptr::null_mut(), SPIF_SENDCHANGE);
    }
}


/// Запускает PowerShell-скрипт без окна и возвращает его вывод (UTF-8).
/// Скрипт передаётся открытым текстом через `-Command`: без `-EncodedCommand` и без обхода
/// политики выполнения, чтобы антивирус видел ровно ту команду, которую выполняет программа.
pub fn run_powershell(script: &str) -> Result<String, String> {
    let script = format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8\n{script}");
    let out = Command::new(sys_exe(POWERSHELL))
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(script)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Не удалось запустить PowerShell: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Открывает адрес (страницу «Параметров», сайт) или программу штатным способом Windows.
pub fn open(target: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let verb = wide("open");
    let file = wide(target);
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL as _,
        );
    }
}

/// Обычная перезагрузка Windows. Программы закрываются сами и могут попросить сохранить файлы:
/// `/t 0` без `/f` не завершает их принудительно (любая другая задержка включила бы `/f`).
pub fn restart_windows() -> Result<(), String> {
    const FAIL: &str = "Не удалось начать перезагрузку. Перезагрузите ПК через меню «Пуск».";
    let status = Command::new(sys_exe("shutdown.exe"))
        .args(["/r", "/t", "0"])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|_| FAIL.to_string())?;
    if status.success() { Ok(()) } else { Err(FAIL.into()) }
}

/// Открывает папку в Проводнике.
pub fn open_folder(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    let _ = Command::new("explorer.exe").arg(path).spawn();
}

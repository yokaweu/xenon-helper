//! Проверка готовности ПК к FACEIT. Только чтение: ничего не меняется и права администратора не нужны.
//!
//! Требования FACEIT (faceit.com, «FACEIT Finalises Windows Security Rollout»): TPM 2.0 и Secure Boot
//! обязательны для всех с 25.11.2025, Windows 11 с 14.10.2026, IOMMU и VBS включают волнами.

use crate::system;
use serde::Deserialize;
use std::ffi::c_void;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    On,
    Off,
    /// Windows не дала точного ответа. Так и пишем, а не гадаем.
    Unknown,
}

pub struct Check {
    pub icon: char,
    pub title: &'static str,
    pub state: State,
    /// Что именно увидел Xenon Helper.
    pub found: String,
    pub what: &'static str,
    /// Для кого FACEIT это требует.
    pub required: &'static str,
    pub how: &'static str,
}

pub struct Report {
    pub checks: Vec<Check>,
}

impl Report {
    pub fn missing(&self) -> Vec<&'static str> {
        self.with(State::Off)
    }
    pub fn unknown(&self) -> Vec<&'static str> {
        self.with(State::Unknown)
    }
    fn with(&self, s: State) -> Vec<&'static str> {
        self.checks.iter().filter(|c| c.state == s).map(|c| c.title).collect()
    }
}

// ------------------------------------------------------------ чтение Windows

/// Функция системной библиотеки по имени. `None`, если в этой Windows её нет.
fn system_fn(dll: &str, name: &[u8]) -> Option<unsafe extern "system" fn() -> isize> {
    let dll: Vec<u16> = dll.encode_utf16().chain([0]).collect();
    debug_assert_eq!(name.last(), Some(&0));
    unsafe {
        let lib = LoadLibraryExW(dll.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if lib.is_null() {
            return None;
        }
        GetProcAddress(lib, name.as_ptr())
    }
}

/// Версия TPM по данным службы TBS: Ok(2) означает 2.0. Прав администратора не требует.
fn tpm_version() -> Result<u32, u32> {
    type GetDeviceInfo = unsafe extern "system" fn(u32, *mut c_void) -> u32;
    let f = system_fn("tbs.dll", b"Tbsi_GetDeviceInfo\0").ok_or(0u32)?;
    // TPM_DEVICE_INFO: structVersion, tpmVersion, tpmInterfaceType, tpmImpRevision.
    let mut info = [1u32, 0, 0, 0];
    let code = unsafe {
        let f: GetDeviceInfo = std::mem::transmute(f);
        f(std::mem::size_of_val(&info) as u32, info.as_mut_ptr() as *mut c_void)
    };
    if code == 0 { Ok(info[1]) } else { Err(code) }
}

/// Работает ли защищённое ядро VBS (NtQuerySystemInformation, SystemIsolatedUserModeInformation).
fn secure_kernel_running() -> Option<bool> {
    type Query = unsafe extern "system" fn(i32, *mut c_void, u32, *mut u32) -> i32;
    let f = system_fn("ntdll.dll", b"NtQuerySystemInformation\0")?;
    let mut info = [0u64; 2];
    let status = unsafe {
        let f: Query = std::mem::transmute(f);
        f(165, info.as_mut_ptr() as *mut c_void, 16, std::ptr::null_mut())
    };
    (status == 0).then_some(info[0] & 1 == 1)
}

/// Есть ли в прошивке таблица IOMMU: DMAR у Intel (VT-d) или IVRS у AMD (AMD-Vi).
fn iommu_table() -> Option<bool> {
    use windows_sys::Win32::System::SystemInformation::EnumSystemFirmwareTables;
    const ACPI: u32 = u32::from_be_bytes(*b"ACPI");
    let mut buf = vec![0u8; 4096];
    let n = unsafe { EnumSystemFirmwareTables(ACPI, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n > buf.len() {
        return None;
    }
    Some(buf[..n].chunks_exact(4).any(|c| c == b"DMAR" || c == b"IVRS"))
}

/// Ответ Win32_DeviceGuard. Если Windows не ответила без прав администратора, поля пустые.
#[derive(Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
struct DeviceGuard {
    vbs: Option<i32>,
    props: Option<Vec<i32>>,
}

const SCRIPT: &str = r"$ErrorActionPreference = 'Stop'
try {
  $d = Get-CimInstance -ClassName Win32_DeviceGuard -Namespace root\Microsoft\Windows\DeviceGuard
  [pscustomobject]@{ Vbs = [int]$d.VirtualizationBasedSecurityStatus; Props = @($d.AvailableSecurityProperties | ForEach-Object { [int]$_ }) } | ConvertTo-Json -Compress
} catch { '{}' }";

fn device_guard() -> DeviceGuard {
    system::run_powershell(SCRIPT)
        .ok()
        .and_then(|s| serde_json::from_str(s.trim().trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default()
}

fn machine(path: &str, name: &str) -> Option<i64> {
    system::reg_read_machine(path, name).and_then(|c| c.data.trim().parse().ok())
}

// ------------------------------------------------------------ выводы

type Verdict = (State, String);

fn windows(build: Option<i64>) -> Verdict {
    match build {
        Some(b) if b >= 22000 => (State::On, format!("Windows 11, сборка {b}")),
        Some(b) => (State::Off, format!("Windows 10 или старее, сборка {b}")),
        None => (State::Unknown, "Не удалось прочитать номер сборки".into()),
    }
}

/// `firmware`: 1 обычный BIOS (Legacy), 2 UEFI.
fn secure_boot(enabled: Option<i64>, firmware: Option<i64>) -> Verdict {
    match (enabled, firmware) {
        (Some(1), _) => (State::On, "Включён".into()),
        (_, Some(1)) => (State::Off, "Windows установлена в режиме Legacy BIOS, Secure Boot в нём не работает".into()),
        (Some(_), _) => (State::Off, "Выключен".into()),
        (None, _) => (State::Unknown, "Windows не сообщает состояние Secure Boot".into()),
    }
}

fn tpm(v: Result<u32, u32>) -> Verdict {
    const TBS_E_TPM_NOT_FOUND: u32 = 0x8028_400F;
    match v {
        Ok(2) => (State::On, "Найден TPM 2.0".into()),
        Ok(1) => (State::Off, "Найден старый TPM 1.2".into()),
        Err(TBS_E_TPM_NOT_FOUND) => (State::Off, "Windows не видит TPM: он выключен в BIOS или его нет".into()),
        Ok(_) | Err(_) => (State::Unknown, "Windows не ответила на запрос о TPM".into()),
    }
}

fn vbs(wmi: Option<i32>, kernel: Option<bool>) -> Verdict {
    match (wmi, kernel) {
        (Some(2), _) | (None, Some(true)) => (State::On, "Работает".into()),
        (Some(1), _) => (State::Off, "Включена в Windows, но не запущена. Обычно в BIOS выключена виртуализация".into()),
        (Some(0), _) | (None, Some(false)) => (State::Off, "Выключена".into()),
        _ => (State::Unknown, "Windows не сообщает состояние VBS".into()),
    }
}

fn iommu(props: Option<&[i32]>, table: Option<bool>) -> Verdict {
    match (props.map(|p| p.contains(&3)), table) {
        (Some(true), _) => (State::On, "Windows видит защиту DMA".into()),
        (_, Some(true)) => (State::Unknown, "IOMMU включён в BIOS, но Windows не подтвердила защиту DMA".into()),
        (_, Some(false)) => (State::Off, "BIOS не передаёт Windows таблицу IOMMU, значит он выключен".into()),
        (Some(false), None) => (State::Off, "Windows не видит защиту DMA".into()),
        (None, None) => (State::Unknown, "Windows не сообщает состояние IOMMU".into()),
    }
}

/// Собирает отчёт. Занимает пару секунд, вызывать в фоновом потоке.
pub fn check() -> Report {
    let dg = device_guard();
    let cur = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let ctl = r"SYSTEM\CurrentControlSet\Control";
    let mk = |icon, title, (state, found): Verdict, what, required, how| Check { icon, title, state, found, what, required, how };
    Report {
        checks: vec![
            mk(
                '\u{E72E}',
                "Secure Boot",
                secure_boot(machine(&format!(r"{ctl}\SecureBoot\State"), "UEFISecureBootEnabled"), machine(ctl, "PEFirmwareType")),
                "При включении ПК запускает только подписанный загрузчик. Чит не может загрузиться раньше Windows и спрятаться от античита.",
                "Обязателен для всех игроков с 25 ноября 2025 года.",
                "В BIOS: раздел Boot или Security, пункт Secure Boot, значение Enabled. Режим загрузки должен быть UEFI. Если Windows стоит в режиме Legacy BIOS, сначала нужно перевести диск в GPT (утилита mbr2gpt), иначе Windows не загрузится.",
            ),
            mk(
                '\u{E8D7}',
                "TPM 2.0",
                tpm(tpm_version()),
                "Модуль безопасности в процессоре или на плате. По нему античит узнаёт компьютер и проверяет, что загрузку не подменили.",
                "Обязателен для всех игроков с 25 ноября 2025 года.",
                "В BIOS: у Intel пункт PTT, у AMD пункт fTPM, значение Enabled. Если диск зашифрован BitLocker, до изменения сохраните ключ восстановления.",
            ),
            mk(
                '\u{E83D}',
                "VBS",
                vbs(dg.vbs, secure_kernel_running()),
                "Безопасность на основе виртуализации. Держит важные части Windows в отдельной защищённой области памяти. Может стоить несколько процентов FPS, поэтому, если не играете на FACEIT, решайте по своему ПК.",
                "FACEIT требует её волнами: выше 3000 Elo с августа 2025 года, остальным включают постепенно.",
                "В BIOS включите виртуализацию (Intel VT-x или AMD SVM). Затем в Windows: Безопасность Windows, Безопасность устройства, Изоляция ядра, Целостность памяти. После этого перезагрузите ПК.",
            ),
            mk(
                '\u{E950}',
                "IOMMU",
                iommu(dg.props.as_deref(), iommu_table()),
                "Не даёт устройствам читать память компьютера напрямую. Закрывает читы на отдельных платах (DMA).",
                "FACEIT требует его волнами: выше 3000 Elo с августа 2025 года, остальным включают постепенно.",
                "В BIOS: у Intel пункт VT-d, у AMD пункт IOMMU, значение Enabled.",
            ),
            mk(
                '\u{E770}',
                "Windows 11",
                windows(machine(cur, "CurrentBuildNumber")),
                "Windows 10 больше не получает обновления безопасности, поэтому FACEIT перестал её поддерживать.",
                "Обязательна для всех игроков с 14 октября 2026 года.",
                "Обновите систему через Параметры, Центр обновления Windows, или установите Windows 11 заново.",
            ),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdicts() {
        assert_eq!(windows(Some(26100)).0, State::On);
        assert_eq!(windows(Some(19045)).0, State::Off);
        assert_eq!(secure_boot(Some(1), Some(2)).0, State::On);
        assert_eq!(secure_boot(Some(0), Some(2)).0, State::Off);
        assert_eq!(secure_boot(None, Some(1)).0, State::Off);
        assert_eq!(secure_boot(None, None).0, State::Unknown);
        assert_eq!(tpm(Ok(2)).0, State::On);
        assert_eq!(tpm(Ok(1)).0, State::Off);
        assert_eq!(tpm(Err(0x8028_400F)).0, State::Off);
        assert_eq!(tpm(Err(5)).0, State::Unknown);
        assert_eq!(vbs(Some(2), None).0, State::On);
        assert_eq!(vbs(Some(1), Some(false)).0, State::Off);
        assert_eq!(vbs(None, Some(true)).0, State::On);
        assert_eq!(vbs(None, None).0, State::Unknown);
        assert_eq!(iommu(Some(&[1, 2, 3]), None).0, State::On);
        assert_eq!(iommu(Some(&[1, 2]), Some(true)).0, State::Unknown);
        assert_eq!(iommu(None, Some(false)).0, State::Off);
        assert_eq!(iommu(None, None).0, State::Unknown);
    }

    #[test]
    fn device_guard_json() {
        let d: DeviceGuard = serde_json::from_str(r#"{"Vbs":2,"Props":[1,2,3]}"#).unwrap();
        assert_eq!((d.vbs, d.props), (Some(2), Some(vec![1, 2, 3])));
        let d: DeviceGuard = serde_json::from_str("{}").unwrap();
        assert!(d.vbs.is_none() && d.props.is_none());
    }

    #[test]
    fn reads_without_panicking() {
        assert_eq!(check().checks.len(), 5);
    }

    /// Настоящая проверка на этом ПК: `cargo test --release -- --ignored faceit_real --nocapture`.
    #[test]
    #[ignore]
    fn faceit_real() {
        let dg = device_guard();
        println!("device guard: vbs {:?} props {:?}", dg.vbs, dg.props);
        for c in check().checks {
            println!("{}: {:?} ({})", c.title, c.state, c.found);
        }
        let hw = crate::hardware::Hardware::detect().unwrap();
        println!("hw: {} / {} ГБ / {:?}", hw.cpu, hw.ram_gb() as i32, hw.gpus.iter().map(|g| &g.name).collect::<Vec<_>>());
    }
}

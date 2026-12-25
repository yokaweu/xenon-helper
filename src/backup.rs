//! Бэкап исходных значений: %LocalAppData%\Xenon Helper\backup.json.
//!
//! Исходное значение записывается только ОДИН раз, при первом применении твика,
//! и удаляется после успешного отката. Повторное применение его не перезаписывает,
//! поэтому «настоящее» исходное состояние не теряется.
//!
//! Формат файла совместим с C#-версией Xenon 0.1: откат работает и для изменений,
//! сделанных старой версией.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Исходное значение одного параметра реестра до вмешательства Xenon Helper.
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(rename_all = "PascalCase", default)]
pub struct RegistryOriginal {
    pub path: String,
    pub name: String,
    pub existed: bool,
    pub kind: Option<String>,
    pub data: Option<String>,
}

/// Всё, что нужно, чтобы откатить один твик.
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(rename_all = "PascalCase", default)]
pub struct TweakBackup {
    pub saved_at: String,
    pub registry: Vec<RegistryOriginal>,
    pub power_scheme_guid: Option<String>,
    /// Схема питания, которую создал сам Xenon Helper (удаляется при откате).
    pub created_scheme: Option<String>,
    /// Ключи HKCU, которых не было до Xenon Helper, от внешнего к вложенному.
    /// При откате удаляются, только если остались пустыми.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub created_keys: Vec<String>,
}

impl TweakBackup {
    pub fn now() -> Self {
        TweakBackup {
            saved_at: chrono::Local::now().to_rfc3339(),
            ..Default::default()
        }
    }
}

/// Файлы данных, которые переезжают из папки прежних версий.
const DATA_FILES: [&str; 4] = ["backup.json", "startup-backup.json", "removed-apps.json", "settings.json"];

/// Папка данных: %LocalAppData%\Xenon Helper.
///
/// До версии 0.7 программа называлась Xenon и хранила бэкап в %LocalAppData%\Xenon. При первом
/// запуске файлы копируются в новую папку, поэтому изменения старых версий по-прежнему откатываются.
/// Старая папка остаётся на месте. Если скопировать не удалось, работаем с ней, чтобы не потерять бэкап.
pub fn app_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        resolve_dir(&base)
    })
    .clone()
}

fn resolve_dir(base: &Path) -> PathBuf {
    let (old, new) = (base.join("Xenon"), base.join("Xenon Helper"));
    match migrate(&old, &new) {
        Ok(()) => new,
        Err(_) => old,
    }
}

fn migrate(old: &Path, new: &Path) -> std::io::Result<()> {
    for name in DATA_FILES {
        let (from, to) = (old.join(name), new.join(name));
        if to.exists() || !from.exists() {
            continue;
        }
        fs::create_dir_all(new)?;
        let tmp = new.join(format!("{name}.tmp"));
        fs::copy(&from, &tmp)?;
        fs::rename(&tmp, &to)?;
    }
    Ok(())
}

pub struct BackupStore {
    file: PathBuf,
    items: BTreeMap<String, TweakBackup>,
}

impl BackupStore {
    /// Загружает бэкап. Второе значение: предупреждение, если файл был повреждён.
    pub fn load() -> (Self, Option<String>) {
        let file = app_dir().join("backup.json");
        let mut warning = None;
        let items = match fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(items) => items,
                Err(_) => {
                    // Повреждённый бэкап не удаляем: откладываем копию, чтобы его можно было восстановить вручную.
                    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
                    let copy = file.with_extension(format!("json.broken-{stamp}"));
                    let _ = fs::copy(&file, &copy);
                    warning = Some(format!(
                        "Файл бэкапа повреждён. Его копия сохранена: {}",
                        copy.display()
                    ));
                    BTreeMap::new()
                }
            },
            Err(_) => BTreeMap::new(),
        };
        (BackupStore { file, items }, warning)
    }

    pub fn path(&self) -> &Path {
        &self.file
    }

    pub fn has(&self, id: &str) -> bool {
        self.items.contains_key(id)
    }

    pub fn get(&self, id: &str) -> Option<&TweakBackup> {
        self.items.get(id)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Сохраняет бэкап, только если для этого твика его ещё нет.
    /// Если записать файл не удалось, возвращает ошибку, и твик не должен применяться.
    pub fn save_if_missing(
        &mut self,
        id: &str,
        create: impl FnOnce() -> TweakBackup,
    ) -> Result<(), String> {
        if self.items.contains_key(id) {
            return Ok(());
        }
        self.items.insert(id.to_string(), create());
        if let Err(e) = self.flush() {
            self.items.remove(id);
            return Err(format!("Не удалось сохранить бэкап, изменение отменено: {e}"));
        }
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        if self.items.remove(id).is_some() {
            self.flush()
                .map_err(|e| format!("Значение возвращено, но бэкап не обновился: {e}"))?;
        }
        Ok(())
    }

    fn flush(&self) -> std::io::Result<()> {
        if let Some(dir) = self.file.parent() {
            fs::create_dir_all(dir)?;
        }
        // Пишем во временный файл и подменяем: бэкап не повредится при сбое посреди записи.
        let tmp = self.file.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(&self.items)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_backup_moves_once() {
        let base = std::env::temp_dir().join(format!("xh-migrate-{}", std::process::id()));
        let (old, new) = (base.join("Xenon"), base.join("Xenon Helper"));
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("backup.json"), "{\"a\":{}}").unwrap();
        assert_eq!(resolve_dir(&base), new);
        assert_eq!(fs::read_to_string(new.join("backup.json")).unwrap(), "{\"a\":{}}");
        assert!(old.join("backup.json").exists());
        // После отката старый бэкап не должен вернуться.
        fs::write(new.join("backup.json"), "{}").unwrap();
        resolve_dir(&base);
        assert_eq!(fs::read_to_string(new.join("backup.json")).unwrap(), "{}");
        let _ = fs::remove_dir_all(&base);
    }
}

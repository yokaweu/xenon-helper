//! Анализ комплектующих. Только чтение: штатные запросы WMI через PowerShell,
//! права администратора не нужны, ничего не устанавливается и не меняется.

use serde::{Deserialize, Deserializer};

/// null в JSON превращаем в значение по умолчанию.
fn nd<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "PascalCase", default)]
pub struct Gpu {
    #[serde(deserialize_with = "nd")]
    pub name: String,
    #[serde(deserialize_with = "nd")]
    pub driver_version: String,
    #[serde(deserialize_with = "nd")]
    pub driver_date: String,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "PascalCase", default)]
pub struct Disk {
    #[serde(deserialize_with = "nd")]
    pub name: String,
    #[serde(deserialize_with = "nd")]
    pub media: String,
    #[serde(deserialize_with = "nd")]
    pub bus: String,
    #[serde(deserialize_with = "nd")]
    pub size: i64,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "PascalCase", default)]
pub struct Hardware {
    #[serde(skip)]
    pub loaded: bool,
    #[serde(deserialize_with = "nd")]
    pub cpu: String,
    #[serde(deserialize_with = "nd")]
    pub cores: i32,
    #[serde(deserialize_with = "nd")]
    pub threads: i32,
    #[serde(deserialize_with = "nd")]
    pub mhz: i32,
    #[serde(deserialize_with = "nd")]
    pub ram_bytes: i64,
    #[serde(deserialize_with = "nd")]
    pub manufacturer: String,
    #[serde(deserialize_with = "nd")]
    pub model: String,
    #[serde(deserialize_with = "nd")]
    pub pc_type: i32,
    #[serde(deserialize_with = "nd")]
    pub batteries: i32,
    #[serde(deserialize_with = "nd")]
    pub os: String,
    #[serde(deserialize_with = "nd")]
    pub build: String,
    #[serde(deserialize_with = "nd")]
    pub gpus: Vec<Gpu>,
    #[serde(deserialize_with = "nd")]
    pub disks: Vec<Disk>,
}

const SCRIPT: &str = include_str!("scripts/hardware.ps1");

impl Hardware {
    /// Собирает сведения о ПК (несколько секунд). Вызывать в фоновом потоке.
    pub fn detect() -> Result<Hardware, String> {
        let out = crate::system::run_powershell(SCRIPT)?;
        let json = out.trim().trim_start_matches('\u{feff}');
        let mut hw: Hardware =
            serde_json::from_str(json).map_err(|e| format!("Не удалось разобрать сведения о ПК: {e}"))?;
        hw.loaded = true;
        hw.gpus.retain(|g| !g.name.is_empty());
        Ok(hw)
    }

    pub fn ram_gb(&self) -> f64 {
        self.ram_bytes as f64 / 1024f64.powi(3)
    }

    pub fn is_laptop(&self) -> bool {
        self.batteries > 0 || self.pc_type == 2
    }

    pub fn has_discrete_gpu(&self) -> bool {
        self.gpus.iter().any(|g| gpu_kind(&g.name) == GpuKind::Discrete)
    }

    pub fn main_gpu(&self) -> Option<&Gpu> {
        self.gpus
            .iter()
            .find(|g| gpu_kind(&g.name) == GpuKind::Discrete)
            .or_else(|| self.gpus.first())
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum GpuKind {
    Discrete,
    Integrated,
    Basic,
}

pub fn gpu_kind(name: &str) -> GpuKind {
    let n = name.to_lowercase();
    if n.contains("microsoft basic") || n.contains("базовый") {
        GpuKind::Basic
    } else if n.contains("nvidia")
        || n.contains("geforce")
        || n.contains("quadro")
        || n.contains("radeon rx")
        || n.contains("radeon pro")
        || n.contains("intel(r) arc")
        || n.contains("intel arc")
        || (n.contains("arc") && n.contains("a7"))
    {
        GpuKind::Discrete
    } else {
        GpuKind::Integrated
    }
}

// ---------------------------------------------------------------- выводы

pub enum Insight {
    Good(String),
    Tip(String),
    Warn(String),
}

/// Короткие выводы о ПК для страницы «Обзор».
pub fn insights(hw: &Hardware) -> Vec<Insight> {
    let mut v = Vec::new();
    match hw.main_gpu() {
        Some(g) if gpu_kind(&g.name) == GpuKind::Discrete => v.push(Insight::Good(format!(
            "Дискретная видеокарта {}: эффекты Windows почти не влияют на FPS, главное для неё свежий драйвер.",
            g.name
        ))),
        Some(g) if gpu_kind(&g.name) == GpuKind::Basic => v.push(Insight::Warn(
            "Видеокарта работает на стандартном драйвере Windows. Установите драйвер производителя, это важнее любых твиков.".into(),
        )),
        Some(g) => v.push(Insight::Tip(format!(
            "Встроенная графика {}: она делит память с системой, поэтому отключение прозрачности, анимаций и фоновой записи даст заметный прирост.",
            g.name
        ))),
        None => {}
    }

    let ram = hw.ram_gb();
    if ram <= 8.5 {
        v.push(Insight::Tip(format!(
            "{ram:.0} ГБ памяти: для современных игр это минимум. Отключите фоновые приложения и закрывайте браузер во время игры."
        )));
    } else if ram <= 16.5 {
        v.push(Insight::Good(format!("{ram:.0} ГБ памяти: хватает для большинства игр.")));
    } else {
        v.push(Insight::Good(format!("{ram:.0} ГБ памяти: с запасом, фоновые программы не мешают играм.")));
    }

    if hw.cores > 0 && hw.cores <= 4 {
        v.push(Insight::Tip(format!(
            "Процессор с {} ядрами: фоновые задачи заметно отнимают у игры время. Уровень 3 твиков особенно полезен.",
            hw.cores
        )));
    }

    if hw.disks.iter().any(|d| d.media.eq_ignore_ascii_case("HDD")) {
        v.push(Insight::Tip(
            "Есть жёсткий диск (HDD). Устанавливайте игры на SSD: загрузки будут в разы быстрее.".into(),
        ));
    } else if !hw.disks.is_empty() {
        v.push(Insight::Good("Все накопители SSD: быстрые загрузки игр.".into()));
    }

    if hw.is_laptop() {
        v.push(Insight::Tip(
            "Это ноутбук: играйте от сети, а план питания «Низкая задержка» включайте только при подключённой зарядке.".into(),
        ));
    }

    v
}

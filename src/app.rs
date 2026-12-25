//! Главное окно Xenon Helper: боковое меню и страницы «Обзор», «Твики» и «Очистка» (остальные в setup_pages.rs).

mod setup_pages;

use crate::apps;
use crate::backup::{app_dir, BackupStore};
use crate::cleanup::{self, human_size, CleanResult, Found};
use crate::explorer;
use crate::faceit;
use crate::hardware::{self, gpu_kind, GpuKind, Hardware, Insight};
use crate::startup;
use crate::system::{self, RestoreResult};
use crate::theme::{self, icons, semibold, Palette, Theme};
use crate::tweaks::{self, Rec, Stage, Tweak};
use crate::widgets::{self, BtnKind};
use eframe::egui::{
    self, vec2, Align, Color32, Frame, Id, LayerId, Layout, Margin, Order, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, ViewportCommand,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver, Sender};

// ------------------------------------------------------------------ настройки

#[derive(Serialize, Deserialize, Default)]
struct Settings {
    #[serde(default)]
    theme: Theme,
}

impl Settings {
    fn file() -> std::path::PathBuf {
        app_dir().join("settings.json")
    }
    fn load() -> Self {
        std::fs::read_to_string(Self::file())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    fn save(&self) {
        let _ = std::fs::create_dir_all(app_dir());
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::file(), s);
        }
    }
}

// ------------------------------------------------------------------ состояние

struct Row {
    tweak: Box<dyn Tweak>,
    available: bool,
    applied: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Apps,
    Startup,
    Tweaks,
    Explorer,
    Privacy,
    Cleanup,
    Faceit,
}

enum Msg {
    Hardware(Result<Hardware, String>),
    Scanned(Vec<Found>, (u64, u64)),
    Cleaned(CleanResult, Vec<Found>, (u64, u64)),
    Restore(RestoreResult),
    AppsRemoved(apps::RemoveResult),
    /// Результат возврата и страница Microsoft Store на случай, если файлов уже нет.
    AppRestored(Result<bool, String>, String),
    AllAppsRestored(apps::RestoreAll),
    Faceit(faceit::Report),
    /// Закреплённые папки Проводника после действия (если оно было) и новый список.
    Pins(Option<(&'static str, Result<(), String>)>, Result<Vec<explorer::Pin>, String>),
}

enum Action {
    Toggle(usize, bool),
    ApplyRecommended(Stage),
    RevertAll,
    CreateRestore,
    DismissBanner,
    SetTheme(Theme),
    Go(Page),
    GoStage(Stage),
    Expand(&'static str),
    Open(String),
    OpenBackupDir,
    RescanHardware,
    Scan,
    Clean,
    ToggleCleanTarget(usize),
    ToggleApp(usize),
    ClearApps,
    RemoveApps,
    RestoreApp(String),
    ToggleStartup(usize),
    RevertStartup,
    RefreshStartup,
    CheckFaceit,
    TogglePin(usize),
    CleanExplorer,
    RevertExplorer,
    AskRestart,
    CancelRestart,
    RestartWindows,
}

pub struct XenonApp {
    rows: Vec<Row>,
    backup: BackupStore,
    settings: Settings,
    theme_applied: Option<Theme>,
    status: String,
    status_err: bool,
    page: Page,
    stage: Stage,
    expanded: HashSet<&'static str>,
    show_banner: bool,
    restore_busy: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    hw: Hardware,
    hw_busy: bool,
    hw_error: Option<String>,
    clean_targets: Vec<cleanup::Target>,
    clean_found: Option<Vec<Found>>,
    clean_selected: Vec<bool>,
    clean_busy: bool,
    recycle: (u64, u64),
    was_focused: bool,
    /// Найденные встроенные приложения и отмеченные к удалению (номера в apps::CATALOG).
    apps_found: Vec<usize>,
    apps_selected: std::collections::BTreeSet<usize>,
    apps_removed: Vec<apps::Removed>,
    apps_busy: bool,
    startup: Vec<startup::Entry>,
    startup_changed: usize,
    faceit: Option<faceit::Report>,
    faceit_busy: bool,
    pins: Vec<explorer::Pin>,
    pins_error: Option<String>,
    pins_loaded: bool,
    /// Сколько фоновых обращений к Проводнику ещё не закончилось.
    pins_busy: usize,
    /// Есть откреплённые папки, которые можно вернуть.
    pins_changed: bool,
    /// Открыт вопрос «Перезагрузить ПК?».
    restart_ask: bool,
    /// Ошибка отката настроек: показывается вместе с результатом возврата приложений.
    revert_error: Option<String>,
}

impl XenonApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        let (backup, warning) = BackupStore::load();
        let rows = tweaks::all()
            .into_iter()
            .map(|tweak| Row { tweak, available: false, applied: false })
            .collect();
        let (tx, rx) = channel();
        let clean_targets = cleanup::targets();
        let n = clean_targets.len();

        let (status, status_err) = match warning {
            Some(w) => (w, true),
            None => (
                "Изменения применяются сразу. Перед каждым изменением Xenon Helper сохраняет исходное значение.".to_string(),
                false,
            ),
        };

        let mut app = XenonApp {
            rows,
            backup,
            settings: Settings::load(),
            theme_applied: None,
            status,
            status_err,
            page: Page::Overview,
            stage: Stage::Basic,
            expanded: HashSet::new(),
            show_banner: true,
            restore_busy: false,
            tx,
            rx,
            hw: Hardware::default(),
            hw_busy: false,
            hw_error: None,
            clean_targets,
            clean_found: None,
            clean_selected: vec![true; n],
            clean_busy: false,
            recycle: cleanup::recycle_bin_size(),
            was_focused: true,
            apps_found: Vec::new(),
            apps_selected: Default::default(),
            apps_removed: Vec::new(),
            apps_busy: false,
            startup: Vec::new(),
            startup_changed: 0,
            faceit: None,
            faceit_busy: false,
            pins: Vec::new(),
            pins_error: None,
            pins_loaded: false,
            pins_busy: 0,
            pins_changed: explorer::changed(),
            restart_ask: false,
            revert_error: None,
        };
        std::thread::spawn(tweaks::rename_old_plan);
        app.refresh_all();
        app.spawn_hardware(&cc.egui_ctx);
        app.spawn_faceit(&cc.egui_ctx);
        app.spawn_pins(&cc.egui_ctx, None);
        // План питания раскрыт сразу: в нём важно видеть, что именно меняется.
        app.expanded.insert("power.low-latency-plan");
        // Для скриншотов и отладки: XENON_PAGE=apps|startup|tweaks|explorer|privacy|cleanup|faceit, XENON_STAGE=1..4, XENON_EXPAND=<id твика>.
        match std::env::var("XENON_PAGE").as_deref() {
            Ok("tweaks") => app.page = Page::Tweaks,
            Ok("apps") => app.page = Page::Apps,
            Ok("startup") => app.page = Page::Startup,
            Ok("explorer") => app.page = Page::Explorer,
            Ok("privacy") => app.page = Page::Privacy,
            Ok("faceit") => app.page = Page::Faceit,
            Ok("cleanup") => {
                app.page = Page::Cleanup;
                app.spawn_scan(&cc.egui_ctx);
            }
            _ => {}
        }
        if let Ok(n) = std::env::var("XENON_STAGE") {
            if let Some(s) = Stage::ALL.into_iter().find(|s| s.number().to_string() == n) {
                app.stage = s;
            }
        }
        if let Ok(id) = std::env::var("XENON_EXPAND") {
            if let Some(row) = app.rows.iter().find(|r| r.tweak.meta().id == id) {
                app.expanded.insert(row.tweak.meta().id);
            }
        }
        app
    }

    // -------------------------------------------------------------- логика

    fn set_status(&mut self, text: impl Into<String>, err: bool) {
        self.status = text.into();
        self.status_err = err;
    }

    /// Перечитывает реальное состояние всех настроек из Windows.
    fn refresh_all(&mut self) {
        for row in &mut self.rows {
            row.available = row.tweak.is_available();
            row.applied = row.available && row.tweak.is_applied();
        }
        self.refresh_startup();
        if !self.apps_busy {
            self.refresh_apps();
        }
    }

    fn refresh_startup(&mut self) {
        self.startup = startup::scan();
        self.startup_changed = startup::changed_count();
    }

    fn refresh_apps(&mut self) {
        self.apps_found = apps::scan();
        self.apps_removed = apps::pending_restore();
        let found = &self.apps_found;
        self.apps_selected.retain(|i| found.contains(i));
    }

    /// Есть ли что возвращать кнопкой «Вернуть всё как было».
    fn anything_changed(&self) -> bool {
        !self.backup.is_empty() || self.startup_changed > 0 || !self.apps_removed.is_empty() || self.pins_changed
    }

    /// Выполняет работу в фоне и присылает результат в окно.
    fn spawn(&self, ctx: &egui::Context, work: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    /// Выполняет действие с закреплёнными папками в фоне и перечитывает их список.
    #[allow(clippy::type_complexity)]
    fn spawn_pins(
        &mut self,
        ctx: &egui::Context,
        work: Option<(&'static str, Box<dyn FnOnce() -> Result<(), String> + Send>)>,
    ) {
        self.pins_busy += 1;
        self.spawn(ctx, move || Msg::Pins(work.map(|(done, f)| (done, f())), explorer::scan()));
    }

    fn spawn_faceit(&mut self, ctx: &egui::Context) {
        if !self.faceit_busy {
            self.faceit_busy = true;
            self.spawn(ctx, || Msg::Faceit(faceit::check()));
        }
    }

    fn refresh(&mut self, i: usize) {
        let row = &mut self.rows[i];
        row.applied = row.available && row.tweak.is_applied();
    }

    fn rec(&self, i: usize) -> Rec {
        (self.rows[i].tweak.meta().recommend)(&self.hw)
    }

    fn stage_rows(&self, stage: Stage) -> Vec<usize> {
        (0..self.rows.len())
            .filter(|&i| self.rows[i].tweak.meta().stage == stage)
            .collect()
    }

    fn stage_progress(&self, stage: Stage) -> (usize, usize) {
        let idx = self.stage_rows(stage);
        let avail: Vec<_> = idx.iter().filter(|&&i| self.rows[i].available).collect();
        (avail.iter().filter(|&&&i| self.rows[i].applied).count(), avail.len())
    }

    fn recommended_pending(&self, stage: Option<Stage>) -> Vec<usize> {
        (0..self.rows.len())
            .filter(|&i| {
                let r = &self.rows[i];
                r.available
                    && !r.applied
                    && stage.map_or(!matches!(r.tweak.meta().stage, Stage::Privacy | Stage::Explorer), |s| r.tweak.meta().stage == s)
                    && !r.tweak.needs_admin()
                    && matches!(self.rec(i), Rec::Yes(_))
            })
            .collect()
    }

    fn spawn_hardware(&mut self, ctx: &egui::Context) {
        if self.hw_busy {
            return;
        }
        self.hw_busy = true;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Hardware(Hardware::detect()));
            ctx.request_repaint();
        });
    }

    fn spawn_scan(&mut self, ctx: &egui::Context) {
        if self.clean_busy {
            return;
        }
        self.clean_busy = true;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let found = cleanup::targets().iter().map(cleanup::scan).collect();
            let _ = tx.send(Msg::Scanned(found, cleanup::recycle_bin_size()));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Hardware(Ok(hw)) => {
                    self.hw = hw;
                    self.hw_busy = false;
                    self.hw_error = None;
                }
                Msg::Hardware(Err(e)) => {
                    self.hw_busy = false;
                    self.hw_error = Some(e);
                }
                Msg::Scanned(found, bin) => {
                    self.clean_found = Some(found);
                    self.recycle = bin;
                    self.clean_busy = false;
                }
                Msg::Cleaned(r, found, bin) => {
                    self.clean_found = Some(found);
                    self.recycle = bin;
                    self.clean_busy = false;
                    let skipped = if r.skipped > 0 {
                        format!(" Пропущено (заняты программами): {}.", r.skipped)
                    } else {
                        String::new()
                    };
                    self.set_status(
                        format!("Перенесено в Корзину: {}.{skipped} Место освободится после очистки Корзины.", r.moved),
                        false,
                    );
                }
                Msg::Faceit(r) => {
                    self.faceit = Some(r);
                    self.faceit_busy = false;
                }
                Msg::AppsRemoved(r) => {
                    self.apps_busy = false;
                    self.apps_selected.clear();
                    self.refresh_all();
                    if r.failed.is_empty() {
                        self.set_status(format!("Удалено приложений: {}. Вернуть их можно внизу страницы.", r.removed.len()), false);
                    } else {
                        self.set_status(format!("Windows не дала удалить: {}. Удалено: {}.", r.failed.join(", "), r.removed.len()), true);
                    }
                }
                Msg::AppRestored(r, store) => {
                    self.apps_busy = false;
                    self.refresh_all();
                    match r {
                        Ok(true) => self.set_status("Приложение возвращено.", false),
                        Ok(false) => {
                            system::open(&store);
                            self.set_status("Файлов приложения уже нет на диске. Открываю его страницу в Microsoft Store.", false);
                        }
                        Err(e) => self.set_status(e, true),
                    }
                }
                Msg::AllAppsRestored(r) => {
                    self.apps_busy = false;
                    self.refresh_all();
                    let mut parts: Vec<String> = self.revert_error.take().into_iter().collect();
                    let failed = !parts.is_empty();
                    if !failed {
                        parts.push("Настройки возвращены.".into());
                    }
                    if r.restored > 0 {
                        parts.push(format!("Возвращено приложений: {}.", r.restored));
                    }
                    if !r.from_store.is_empty() {
                        parts.push(format!("Верните из Microsoft Store на странице «Приложения»: {}.", r.from_store.join(", ")));
                    }
                    self.set_status(parts.join(" "), failed);
                }
                Msg::Pins(done, list) => {
                    self.pins_busy = self.pins_busy.saturating_sub(1);
                    self.pins_changed = explorer::changed();
                    self.pins_loaded = true;
                    match list {
                        Ok(l) => (self.pins, self.pins_error) = (l, None),
                        Err(e) => self.pins_error = Some(e),
                    }
                    match done {
                        Some((text, Ok(()))) => self.set_status(text, false),
                        Some((_, Err(e))) => self.set_status(e, true),
                        None => {}
                    }
                }
                Msg::Restore(r) => {
                    self.restore_busy = false;
                    match r {
                        RestoreResult::Created => {
                            self.show_banner = false;
                            self.set_status("Точка восстановления создана.", false);
                        }
                        RestoreResult::NotNew => {
                            self.show_banner = false;
                            self.set_status(
                                "Windows не создала новую точку: она делает не больше одной в сутки, свежая точка уже есть.",
                                false,
                            );
                        }
                        RestoreResult::Cancelled => self.set_status("Создание точки восстановления отменено.", false),
                        RestoreResult::Failed => self.set_status(
                            "Не удалось создать точку. Возможно, защита системы выключена.",
                            true,
                        ),
                    }
                }
            }
        }
    }

    fn handle(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Toggle(i, on) => {
                let row = &self.rows[i];
                let title = row.tweak.meta().title;
                let res = if on {
                    row.tweak.apply(&mut self.backup)
                } else {
                    row.tweak.revert(&mut self.backup)
                };
                let hint = if row.tweak.needs_restart() {
                    ". Изменение появится после перезагрузки ПК."
                } else {
                    ""
                };
                match res {
                    Ok(()) if on => self.set_status(format!("Включено: {title}{hint}"), false),
                    Ok(()) => self.set_status(format!("Возвращено как было: {title}{hint}"), false),
                    Err(e) => self.set_status(e, true),
                }
                self.refresh(i);
            }
            Action::ApplyRecommended(stage) => {
                let mut done = 0;
                let mut failed = Vec::new();
                for i in self.recommended_pending(Some(stage)) {
                    match self.rows[i].tweak.apply(&mut self.backup) {
                        Ok(()) => done += 1,
                        Err(_) => failed.push(self.rows[i].tweak.meta().title),
                    }
                    self.refresh(i);
                }
                if failed.is_empty() {
                    self.set_status(format!("Уровень {}: включено рекомендованных настроек: {done}.", stage.number()), false);
                } else {
                    self.set_status(format!("Не удалось включить: {}", failed.join(", ")), true);
                }
            }
            Action::RevertAll => {
                let mut failed = Vec::new();
                let mut restart = false;
                for i in 0..self.rows.len() {
                    if !self.backup.has(self.rows[i].tweak.meta().id) {
                        continue;
                    }
                    if self.rows[i].tweak.revert(&mut self.backup).is_err() {
                        failed.push(self.rows[i].tweak.meta().title);
                    } else {
                        restart |= self.rows[i].tweak.needs_restart();
                    }
                    self.refresh(i);
                }
                if let Err(e) = startup::revert_all() {
                    failed.push("автозагрузка");
                    self.set_status(e, true);
                }
                self.refresh_startup();
                if self.pins_changed {
                    self.spawn_pins(ctx, Some(("Все изменения возвращены как было. Меню Windows и Проводник обновятся после перезагрузки ПК.", Box::new(explorer::restore_all))));
                }
                self.revert_error = (!failed.is_empty()).then(|| format!("Не удалось откатить: {}.", failed.join(", ")));
                if !self.apps_removed.is_empty() && !self.apps_busy {
                    self.apps_busy = true;
                    self.set_status("Настройки возвращены, возвращаю приложения…", false);
                    self.spawn(ctx, || Msg::AllAppsRestored(apps::restore_all()));
                } else if let Some(e) = self.revert_error.take() {
                    self.set_status(e, true);
                } else if restart {
                    self.set_status("Все изменения возвращены как было. Меню Windows обновятся после перезагрузки ПК.", false);
                } else {
                    self.set_status("Все изменения Xenon Helper возвращены как было.", false);
                }
            }
            Action::CreateRestore => {
                let tx = self.tx.clone();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Restore(system::create_restore_point()));
                    ctx.request_repaint();
                });
                self.restore_busy = true;
                self.set_status("Создаю точку восстановления… Подтвердите запрос Windows.", false);
            }
            Action::DismissBanner => self.show_banner = false,
            Action::SetTheme(t) => {
                self.settings.theme = t;
                self.settings.save();
            }
            Action::Go(p) => {
                self.page = p;
                if p == Page::Cleanup && self.clean_found.is_none() {
                    self.spawn_scan(ctx);
                }
            }
            Action::GoStage(s) => {
                self.page = Page::Tweaks;
                self.stage = s;
            }
            Action::Expand(id) => {
                if !self.expanded.remove(id) {
                    self.expanded.insert(id);
                }
            }
            Action::Open(target) => system::open(&target),
            Action::OpenBackupDir => system::open_folder(&app_dir()),
            Action::RescanHardware => self.spawn_hardware(ctx),
            Action::ToggleApp(i) => {
                if !self.apps_selected.remove(&i) {
                    self.apps_selected.insert(i);
                }
            }
            Action::ClearApps => self.apps_selected.clear(),
            Action::RemoveApps => {
                if self.apps_busy || self.apps_selected.is_empty() {
                    return;
                }
                let list: Vec<usize> = self.apps_selected.iter().copied().collect();
                self.apps_busy = true;
                self.set_status("Удаляю отмеченные приложения…", false);
                self.spawn(ctx, move || Msg::AppsRemoved(apps::remove(&list)));
            }
            Action::RestoreApp(name) => {
                let Some(r) = self.apps_removed.iter().find(|r| r.name == name) else { return };
                let store = r.store_link();
                self.apps_busy = true;
                self.set_status("Возвращаю приложение…", false);
                self.spawn(ctx, move || Msg::AppRestored(apps::restore(&name), store));
            }
            Action::ToggleStartup(i) => {
                let Some(e) = self.startup.get(i) else { return };
                let (name, on) = (e.name.clone(), !e.enabled);
                match startup::set_enabled(e, on) {
                    Ok(()) if on => self.set_status(format!("Будет запускаться вместе с Windows: {name}"), false),
                    Ok(()) => self.set_status(format!("Отключено в автозагрузке: {name}"), false),
                    Err(e) => self.set_status(e, true),
                }
                self.refresh_startup();
            }
            Action::RevertStartup => {
                match startup::revert_all() {
                    Ok(n) => self.set_status(format!("Автозагрузка возвращена как было, записей: {n}."), false),
                    Err(e) => self.set_status(e, true),
                }
                self.refresh_startup();
            }
            Action::RefreshStartup => {
                self.refresh_startup();
                self.set_status(format!("Автозагрузка прочитана заново, записей: {}.", self.startup.len()), false);
            }
            Action::CheckFaceit => self.spawn_faceit(ctx),
            Action::TogglePin(i) => {
                let Some(pin) = self.pins.get(i).cloned() else { return };
                let on = !pin.shown;
                let done = if on { "Папка снова закреплена в Проводнике." } else { "Папка откреплена. Сама папка и файлы на месте." };
                self.set_status("Меняю закреплённые папки…", false);
                self.spawn_pins(ctx, Some((done, Box::new(move || explorer::set_shown(&pin, on)))));
            }
            Action::CleanExplorer => {
                let mut failed = Vec::new();
                for i in self.stage_rows(Stage::Explorer) {
                    let row = &self.rows[i];
                    if row.available && !row.applied && row.tweak.apply(&mut self.backup).is_err() {
                        failed.push(row.tweak.meta().title);
                    }
                    self.refresh(i);
                }
                let failed = (!failed.is_empty()).then(|| format!("Не удалось: {}.", failed.join(", ")));
                self.set_status("Убираю лишнее из Проводника…", false);
                self.spawn_pins(
                    ctx,
                    Some((
                        "Лишнее из Проводника убрано. Разделы исчезнут после перезагрузки ПК.",
                        Box::new(move || match (explorer::keep_only_downloads(), failed) {
                            (r, None) => r,
                            (Ok(()), Some(f)) => Err(f),
                            (Err(e), Some(f)) => Err(format!("{f} {e}")),
                        }),
                    )),
                );
            }
            Action::RevertExplorer => {
                let mut failed = Vec::new();
                for i in self.stage_rows(Stage::Explorer) {
                    let t = &self.rows[i].tweak;
                    if self.backup.has(t.meta().id) && t.revert(&mut self.backup).is_err() {
                        failed.push(t.meta().title);
                    }
                    self.refresh(i);
                }
                let failed = (!failed.is_empty()).then(|| format!("Не удалось вернуть: {}.", failed.join(", ")));
                self.set_status("Возвращаю Проводник как было…", false);
                self.spawn_pins(
                    ctx,
                    Some((
                        "Проводник возвращён как было. Разделы появятся после перезагрузки ПК.",
                        Box::new(move || match (explorer::restore_all(), failed) {
                            (r, None) => r,
                            (Ok(()), Some(f)) => Err(f),
                            (Err(e), Some(f)) => Err(format!("{f} {e}")),
                        }),
                    )),
                );
            }
            Action::AskRestart => self.restart_ask = true,
            Action::CancelRestart => self.restart_ask = false,
            Action::RestartWindows => {
                self.restart_ask = false;
                match system::restart_windows() {
                    Ok(()) => self.set_status("Windows перезагружается…", false),
                    Err(e) => self.set_status(e, true),
                }
            }
            Action::Scan => self.spawn_scan(ctx),
            Action::ToggleCleanTarget(i) => self.clean_selected[i] = !self.clean_selected[i],
            Action::Clean => {
                let Some(found) = &self.clean_found else { return };
                let entries: Vec<_> = found
                    .iter()
                    .zip(&self.clean_selected)
                    .filter(|(_, &sel)| sel)
                    .flat_map(|(f, _)| f.entries.clone())
                    .collect();
                if entries.is_empty() {
                    return;
                }
                self.clean_busy = true;
                self.set_status("Переношу файлы в Корзину…", false);
                let tx = self.tx.clone();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let r = cleanup::clean(&entries);
                    let found = cleanup::targets().iter().map(cleanup::scan).collect();
                    let _ = tx.send(Msg::Cleaned(r, found, cleanup::recycle_bin_size()));
                    ctx.request_repaint();
                });
            }
        }
    }

    // ------------------------------------------------------------ каркас

    fn sidebar(&self, ui: &mut Ui, p: &Palette, actions: &mut Vec<Action>) {
        // Верх боковой панели тоже служит для перетаскивания окна.
        let top = Rect::from_min_size(ui.max_rect().min + vec2(0.0, 5.0), vec2(ui.max_rect().width(), 52.0));
        drag_area(ui, top, "side_drag");

        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            widgets::logo(ui, p, 30.0);
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("Xenon Helper").size(18.0).family(semibold()).color(p.text));
                ui.label(RichText::new(concat!("версия ", env!("CARGO_PKG_VERSION"))).size(11.5).color(p.faint));
            });
        });
        ui.add_space(26.0);

        let (on, total) = Stage::ALL.iter().fold((0, 0), |acc, &s| {
            let (a, b) = self.stage_progress(s);
            (acc.0 + a, acc.1 + b)
        });
        let clean_badge = self.clean_found.as_ref().map(|f| {
            let b: u64 = f.iter().map(|x| x.bytes).sum();
            (human_size(b), p.accent)
        });

        ui.spacing_mut().item_spacing.y = 4.0;
        let privacy = self.stage_progress(Stage::Privacy);
        let faceit_badge = self.faceit.as_ref().map(|r| {
            let ready = r.checks.iter().filter(|c| c.state == faceit::State::On).count();
            (format!("{ready}/{}", r.checks.len()), p.accent)
        });
        let count = |n: usize| (n > 0).then(|| (n.to_string(), p.accent));
        let items: [(Page, char, &str, Option<(String, Color32)>); 8] = [
            (Page::Overview, '\u{E80F}', "Обзор", None),
            (Page::Apps, '\u{E71D}', "Приложения", count(self.apps_found.len())),
            (Page::Startup, '\u{E768}', "Автозагрузка", count(self.startup.iter().filter(|e| e.enabled && !e.missing).count())),
            (Page::Tweaks, '\u{E713}', "Твики", Some((format!("{on}/{total}"), p.accent))),
            (Page::Explorer, '\u{E8B7}', "Проводник", None),
            (Page::Privacy, '\u{E72E}', "Приватность", Some((format!("{}/{}", privacy.0, privacy.1), p.accent))),
            (Page::Cleanup, '\u{EA99}', "Очистка", clean_badge),
            (Page::Faceit, '\u{E83D}', "FACEIT", faceit_badge),
        ];
        for (page, icon, label, badge) in items {
            if widgets::nav_item(ui, p, icon, label, badge, self.page == page).clicked() {
                actions.push(Action::Go(page));
            }
        }

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(14.0);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 34.0), Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("Тема").size(12.5).color(p.muted));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(4.0);
                    if let Some(t) = widgets::theme_switch(ui, p, self.settings.theme) {
                        actions.push(Action::SetTheme(t));
                    }
                });
            });
            ui.add_space(6.0);
            let label = if self.restore_busy { "Создаю точку…" } else { "Точка восстановления" };
            if widgets::button(ui, p, Some('\u{E777}'), label, BtnKind::Secondary, !self.restore_busy)
                .on_hover_text("Сохранить состояние Windows, чтобы к нему можно было вернуться целиком")
                .clicked()
            {
                actions.push(Action::CreateRestore);
            }
        });
    }

    fn title_bar(&self, ui: &mut Ui, p: &Palette) {
        let rect = ui.max_rect();
        drag_area(ui, Rect::from_min_max(rect.min + vec2(0.0, 5.0), rect.max), "title_drag");
        let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if widgets::window_button(ui, p, '\u{E8BB}', true).clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
            let max_glyph = if maximized { '\u{E923}' } else { '\u{E922}' };
            if widgets::window_button(ui, p, max_glyph, false).clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }
            if widgets::window_button(ui, p, '\u{E921}', false).clicked() {
                ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
            }
        });
    }

    fn status_bar(&self, ui: &mut Ui, p: &Palette, actions: &mut Vec<Action>) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::link(ui, p, Some('\u{E838}'), "Папка бэкапа")
                .on_hover_text(self.backup.path().display().to_string())
                .clicked()
            {
                actions.push(Action::OpenBackupDir);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let (glyph, col) = if self.status_err { ('\u{E7BA}', p.danger) } else { ('\u{E946}', p.muted) };
                ui.label(RichText::new(glyph.to_string()).family(icons()).size(12.5).color(col));
                ui.add(egui::Label::new(RichText::new(&self.status).size(12.5).color(col)).truncate())
                    .on_hover_text(&self.status);
            });
        });
    }

    // ------------------------------------------------------------ Обзор

    fn page_overview(&self, ui: &mut Ui, p: &Palette, w: f32, actions: &mut Vec<Action>) {
        let (on, total) = Stage::ALL.iter().fold((0, 0), |acc, &s| {
            let (a, b) = self.stage_progress(s);
            (acc.0 + a, acc.1 + b)
        });
        let frac = if total == 0 { 0.0 } else { on as f32 / total as f32 };
        let next_stage = Stage::ALL
            .into_iter()
            .find(|&s| {
                let (a, b) = self.stage_progress(s);
                a < b
            })
            .unwrap_or(Stage::Max);
        let narrow = w < 860.0;

        card(p).inner_margin(Margin::same(24)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let buttons = |ui: &mut Ui, actions: &mut Vec<Action>| {
                let text = if on == 0 {
                    "Начать с уровня 1".to_string()
                } else {
                    format!("Продолжить: уровень {}", next_stage.number())
                };
                if widgets::button(ui, p, Some('\u{E768}'), &text, BtnKind::Primary, true).clicked() {
                    actions.push(Action::GoStage(next_stage));
                }
                if widgets::button(ui, p, Some('\u{E7A7}'), "Вернуть всё как было", BtnKind::Secondary, self.anything_changed())
                    .on_hover_text("Вернуть настройки, автозагрузку и удалённые приложения")
                    .clicked()
                {
                    actions.push(Action::RevertAll);
                }
            };
            ui.horizontal(|ui| {
                widgets::ring(ui, p, frac, 88.0, &format!("{on}/{total}"));
                ui.add_space(16.0);
                let text_w = if narrow { ui.available_width() } else { ui.available_width() - 470.0 };
                ui.allocate_ui_with_layout(vec2(text_w, 88.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(text_w);
                    ui.add_space(10.0);
                    ui.label(RichText::new(pc_title(&self.hw)).size(23.0).family(semibold()).color(p.text));
                    ui.add_space(-2.0);
                    let sub = if self.hw.loaded {
                        format!("Включено настроек: {on} из {total}. Xenon Helper подобрал советы под ваши комплектующие.")
                    } else {
                        format!("Включено настроек: {on} из {total}. Анализирую комплектующие…")
                    };
                    ui.label(RichText::new(sub).size(13.5).color(p.muted));
                });
                if !narrow {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut tmp = Vec::new();
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            buttons(ui, &mut tmp);
                        });
                        actions.extend(tmp);
                    });
                }
            });
            if narrow {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    buttons(ui, actions);
                });
            }
        });

        if self.show_banner {
            ui.add_space(14.0);
            self.restore_banner(ui, p, w, actions);
        }

        ui.add_space(24.0);
        self.setup_steps(ui, p, w, actions);

        ui.add_space(24.0);
        section_title(ui, p, '\u{E950}', "Комплектующие", None);
        ui.add_space(4.0);
        if !self.hw.loaded {
            card(p).inner_margin(Margin::same(20)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    if let Some(e) = &self.hw_error {
                        ui.label(RichText::new(e).color(p.danger));
                        if widgets::link(ui, p, None, "Повторить").clicked() {
                            actions.push(Action::RescanHardware);
                        }
                    } else {
                        ui.add(egui::Spinner::new().color(p.accent));
                        ui.label(RichText::new("Анализирую процессор, видеокарту, память и диски…").color(p.muted));
                    }
                });
            });
        } else {
            self.hardware_grid(ui, p, w);
        }

        if self.hw.loaded {
            ui.add_space(24.0);
            section_title(ui, p, '\u{E82F}', "Что Xenon Helper советует для вашего ПК", None);
            ui.add_space(4.0);
            card(p).inner_margin(Margin::symmetric(20, 16)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 10.0;
                for ins in hardware::insights(&self.hw) {
                    let (glyph, col, text) = match &ins {
                        Insight::Good(t) => ('\u{E73E}', p.success, t),
                        Insight::Tip(t) => ('\u{E82F}', p.accent, t),
                        Insight::Warn(t) => ('\u{E7BA}', p.danger, t),
                    };
                    ui.horizontal_top(|ui| {
                        widgets::icon_badge(ui, glyph, col, 26.0, true);
                        ui.add_space(4.0);
                        let tw = ui.available_width();
                        ui.allocate_ui_with_layout(vec2(tw, 0.0), Layout::top_down(Align::Min), |ui| {
                            ui.set_width(tw);
                            ui.add_space(3.0);
                            ui.label(RichText::new(text).size(13.5).color(p.text));
                        });
                    });
                }
                let pending = self.recommended_pending(None);
                if !pending.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Рекомендовано и ещё не включено: {} настроек.", pending.len()))
                                .size(13.0)
                                .color(p.muted),
                        );
                        if widgets::link(ui, p, None, "Открыть твики →").clicked() {
                            actions.push(Action::GoStage(next_stage));
                        }
                    });
                }
            });
        }
    }

    fn hardware_grid(&self, ui: &mut Ui, p: &Palette, w: f32) {
        let hw = &self.hw;
        let gpu = hw.main_gpu();
        let gpu_sub = gpu.map(|g| {
            let kind = match gpu_kind(&g.name) {
                GpuKind::Discrete => "дискретная",
                GpuKind::Integrated => "встроенная",
                GpuKind::Basic => "без драйвера",
            };
            format!("{kind} · драйвер {}", if g.driver_date.is_empty() { "—" } else { &g.driver_date })
        });
        let ssd = hw.disks.iter().filter(|d| d.media.eq_ignore_ascii_case("SSD")).count();
        let hdd = hw.disks.iter().filter(|d| d.media.eq_ignore_ascii_case("HDD")).count();
        let disk_total: i64 = hw.disks.iter().map(|d| d.size).sum();
        let mut disk_kinds = Vec::new();
        if ssd > 0 {
            disk_kinds.push(format!("{ssd} × SSD"));
        }
        if hdd > 0 {
            disk_kinds.push(format!("{hdd} × HDD"));
        }
        let items: Vec<(char, &str, String, String)> = vec![
            (
                '\u{E950}',
                "Процессор",
                short_cpu(&hw.cpu),
                format!("{} ядер · {} потоков · {:.1} ГГц", hw.cores, hw.threads, hw.mhz as f32 / 1000.0).replace('.', ","),
            ),
            (
                '\u{E7F4}',
                "Видеокарта",
                gpu.map(|g| g.name.clone()).unwrap_or_else(|| "не найдена".into()),
                gpu_sub.unwrap_or_default(),
            ),
            (
                '\u{E964}',
                "Память",
                format!("{:.0} ГБ", hw.ram_gb()),
                if hw.ram_gb() <= 8.5 { "минимум для игр".into() } else if hw.ram_gb() <= 16.5 { "хватает для игр".into() } else { "с запасом".into() },
            ),
            (
                '\u{EDA2}',
                "Накопители",
                if disk_kinds.is_empty() { "—".into() } else { disk_kinds.join(", ") },
                format!("всего {}", human_size(disk_total.max(0) as u64)),
            ),
            (
                if hw.is_laptop() { '\u{E7F8}' } else { '\u{E977}' },
                "Тип",
                if hw.is_laptop() { "Ноутбук".into() } else { "Настольный ПК".into() },
                format!("{} {}", hw.manufacturer, hw.model).trim().to_string(),
            ),
            (
                '\u{E770}',
                "Система",
                hw.os.replace("Майкрософт ", "").replace("Microsoft ", ""),
                format!("сборка {}", hw.build),
            ),
        ];
        let cols = if w >= 900.0 { 3 } else if w >= 560.0 { 2 } else { 1 };
        let gap = 12.0;
        let cw = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        for chunk in items.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (icon, label, value, sub) in chunk {
                    card(p).inner_margin(Margin::same(16)).show(ui, |ui| {
                        ui.set_width(cw - 34.0);
                        ui.set_height(52.0);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.horizontal_top(|ui| {
                            widgets::icon_badge(ui, *icon, p.accent, 40.0, true);
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(RichText::new(*label).size(12.0).color(p.muted));
                                ui.add(egui::Label::new(RichText::new(value).size(14.5).family(semibold()).color(p.text)).truncate())
                                    .on_hover_text(value);
                                ui.add(egui::Label::new(RichText::new(sub).size(12.0).color(p.faint)).truncate());
                            });
                        });
                    });
                }
            });
            ui.add_space(gap - 8.0);
        }
    }

    fn restore_banner(&self, ui: &mut Ui, p: &Palette, w: f32, actions: &mut Vec<Action>) {
        let narrow = w < 820.0;
        Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0_f32, p.border))
            .corner_radius(12)
            .inner_margin(Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let busy = self.restore_busy;
                let buttons = |ui: &mut Ui, actions: &mut Vec<Action>| {
                    let label = if busy { "Создаю…" } else { "Создать точку" };
                    if widgets::button(ui, p, Some('\u{E777}'), label, BtnKind::Primary, !busy).clicked() {
                        actions.push(Action::CreateRestore);
                    }
                    if widgets::button(ui, p, None, "Позже", BtnKind::Ghost, !busy).clicked() {
                        actions.push(Action::DismissBanner);
                    }
                };
                ui.horizontal(|ui| {
                    widgets::icon_badge(ui, '\u{EA18}', p.accent, 40.0, true);
                    ui.add_space(6.0);
                    let text_w = if narrow { ui.available_width() } else { ui.available_width() - 330.0 };
                    ui.allocate_ui_with_layout(vec2(text_w, 40.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(text_w);
                        ui.label(RichText::new("Сначала создайте точку восстановления").size(15.0).family(semibold()).color(p.text));
                        ui.add_space(-4.0);
                        ui.label(
                            RichText::new("Так Windows можно вернуть к текущему состоянию целиком. Windows спросит права администратора.")
                                .size(13.0)
                                .color(p.muted),
                        );
                    });
                    if !narrow {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut tmp = Vec::new();
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| buttons(ui, &mut tmp));
                            actions.extend(tmp);
                        });
                    }
                });
                if narrow {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| buttons(ui, actions));
                }
            });
    }

    // ------------------------------------------------------------ Твики

    fn page_tweaks(&self, ui: &mut Ui, p: &Palette, w: f32, actions: &mut Vec<Action>) {
        page_header(
            ui,
            p,
            "Твики",
            "Настройки Windows по уровням: от базовых к более глубоким. Каждую можно выключить, и вернётся исходное значение.",
            |ui| {
                if widgets::button(ui, p, Some('\u{E7A7}'), "Вернуть всё как было", BtnKind::Secondary, self.anything_changed())
                    .clicked()
                {
                    actions.push(Action::RevertAll);
                }
            },
        );
        ui.add_space(18.0);

        // Шаги уровней.
        let gap = 12.0;
        let stacked = w < 860.0;
        let sw = if stacked { w } else { (w - gap * 3.0) / 4.0 };
        let mut draw_step = |ui: &mut Ui, s: Stage| {
            let (done, total) = self.stage_progress(s);
            if widgets::stage_step(ui, p, s.number(), s.title(), s.subtitle(), done, total, self.stage == s, sw).clicked() {
                actions.push(Action::GoStage(s));
            }
        };
        if stacked {
            for s in Stage::ALL {
                draw_step(ui, s);
            }
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for s in Stage::ALL {
                    draw_step(ui, s);
                }
            });
        }
        ui.add_space(16.0);

        // Введение уровня.
        let stage = self.stage;
        let pending = self.recommended_pending(Some(stage));
        Frame::new()
            .fill(p.accent_soft)
            .corner_radius(12)
            .inner_margin(Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let text_w = if stacked { ui.available_width() } else { ui.available_width() - 290.0 };
                    ui.allocate_ui_with_layout(vec2(text_w, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(text_w);
                        ui.label(
                            RichText::new(format!("Уровень {} · {}", stage.number(), stage.title()))
                                .size(15.0)
                                .family(semibold())
                                .color(p.text),
                        );
                        ui.label(RichText::new(stage.intro()).size(13.0).color(p.muted));
                    });
                    if !stacked {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let label = if pending.is_empty() {
                                "Всё рекомендованное включено".to_string()
                            } else {
                                format!("Включить рекомендованное ({})", pending.len())
                            };
                            if widgets::button(ui, p, Some('\u{E945}'), &label, BtnKind::Primary, !pending.is_empty()).clicked() {
                                actions.push(Action::ApplyRecommended(stage));
                            }
                        });
                    }
                });
                if stacked && !pending.is_empty() {
                    ui.add_space(8.0);
                    if widgets::button(ui, p, Some('\u{E945}'), &format!("Включить рекомендованное ({})", pending.len()), BtnKind::Primary, true)
                        .clicked()
                    {
                        actions.push(Action::ApplyRecommended(stage));
                    }
                }
            });
        ui.add_space(14.0);

        for i in self.stage_rows(stage) {
            self.tweak_card(ui, p, i, w, actions);
            ui.add_space(4.0);
        }

        if stage != Stage::Max {
            let next = Stage::ALL[stage.number()];
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if widgets::button(ui, p, Some('\u{E76C}'), &format!("Дальше: уровень {} · {}", next.number(), next.title()), BtnKind::Secondary, true)
                    .clicked()
                {
                    actions.push(Action::GoStage(next));
                }
            });
        }
    }

    /// Вопрос перед перезагрузкой: без явного согласия ПК не перезагружается.
    fn restart_dialog(&self, ctx: &egui::Context, p: &Palette, actions: &mut Vec<Action>) {
        let modal = egui::Modal::new(Id::new("restart_ask"))
            .frame(
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(12)
                    .inner_margin(Margin::same(22)),
            )
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new("Перезагрузить ПК?").size(18.0).family(semibold()).color(p.text));
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Сначала сохраните открытые файлы и дождитесь конца загрузок. Настройки уже записаны: можно перезагрузить ПК и позже, как обычно.")
                        .size(13.0)
                        .color(p.muted),
                );
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if widgets::button(ui, p, Some('\u{E72C}'), "Перезагрузить", BtnKind::Primary, true).clicked() {
                        actions.push(Action::RestartWindows);
                    }
                    if widgets::button(ui, p, None, "Позже", BtnKind::Secondary, true).clicked() {
                        actions.push(Action::CancelRestart);
                    }
                });
            });
        if modal.should_close() {
            actions.push(Action::CancelRestart);
        }
    }

    fn tweak_card(&self, ui: &mut Ui, p: &Palette, i: usize, w: f32, actions: &mut Vec<Action>) {
        let row = &self.rows[i];
        let m = row.tweak.meta();
        let id = Id::new(("card", m.id));
        let has_backup = self.backup.has(m.id);
        let by_windows = row.applied && !has_backup;
        let expanded = self.expanded.contains(m.id);
        let rec = self.rec(i);

        let hovered_prev: bool = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(false);
        let ht = ui.ctx().animate_bool_with_time(id.with("hover"), hovered_prev, 0.12);
        let on_t = ui.ctx().animate_bool_with_time(id.with("on"), row.applied, 0.2);
        let fill = widgets::lerp_color(p.surface, p.surface_hover, ht);
        let border = widgets::lerp_color(
            widgets::lerp_color(p.border, p.border_strong, ht),
            p.accent.gamma_multiply(0.35),
            on_t,
        );

        let inner = Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, border))
            .corner_radius(12)
            .inner_margin(Margin::same(18))
            .show(ui, |ui| {
                let inner_w = w - 38.0;
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.horizontal_top(|ui| {
                    let icon_col = widgets::lerp_color(p.muted, p.accent, on_t);
                    widgets::icon_badge(ui, m.icon, icon_col, 42.0, row.applied);
                    ui.add_space(6.0);
                    let text_w = inner_w - 42.0 - 6.0 - 8.0 * 3.0 - 46.0 - 6.0;
                    ui.allocate_ui_with_layout(vec2(text_w, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(text_w);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let title_col = if row.available { p.text } else { p.faint };
                        ui.label(RichText::new(m.title).size(15.5).family(semibold()).color(title_col));
                        let summary = if row.available { m.summary } else { "Недоступно на этом ПК." };
                        ui.label(RichText::new(summary).size(13.0).color(p.muted));

                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            match &rec {
                                Rec::Yes(_) if row.available => widgets::tag(ui, "рекомендуем для вашего ПК", p.success),
                                Rec::No(_) => widgets::tag(ui, "не рекомендуем для вашего ПК", p.danger),
                                _ => {}
                            }
                            if by_windows {
                                widgets::tag(ui, "уже включено в Windows", p.accent);
                            } else if has_backup {
                                widgets::tag(ui, "включено Xenon Helper · оригинал сохранён", p.accent);
                            }
                            if row.tweak.needs_admin() {
                                widgets::tag(ui, "нужны права администратора", p.warning);
                            }
                            if let Some(note) = m.note {
                                widgets::tag(ui, note, p.warning);
                            }
                        });

                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 16.0;
                            let (txt, glyph) = if expanded { ("Свернуть", '\u{E70E}') } else { ("Подробнее: как влияет и зачем", '\u{E70D}') };
                            if widgets::link(ui, p, Some(glyph), txt).clicked() {
                                actions.push(Action::Expand(m.id));
                            }
                            if let Some(uri) = m.settings_uri {
                                if widgets::link(ui, p, Some('\u{E713}'), "Открыть в Параметрах").clicked() {
                                    actions.push(Action::Open(uri.to_string()));
                                }
                            }
                            if row.available
                                && row.tweak.needs_restart()
                                && widgets::link(ui, p, Some('\u{E72C}'), "Перезагрузить ПК").clicked()
                            {
                                actions.push(Action::AskRestart);
                            }
                        });

                        if expanded {
                            ui.add_space(6.0);
                            explain_block(ui, p, '\u{E9D9}', "Как влияет на ПК", m.effect, p.accent);
                            explain_block(ui, p, '\u{E73E}', "Почему стоит включить", m.why, p.success);
                            let (rt, rc) = match &rec {
                                Rec::Yes(t) => (t.as_str(), p.success),
                                Rec::Neutral(t) => (t.as_str(), p.muted),
                                Rec::No(t) => (t.as_str(), p.danger),
                            };
                            explain_block(ui, p, '\u{E950}', "Для вашего ПК", rt, rc);
                            for (title, text) in m.changes {
                                explain_block(ui, p, '\u{E73E}', title, text, p.accent);
                            }
                            if let Some(c) = m.caveat {
                                explain_block(ui, p, '\u{E7BA}', "Что нужно знать", c, p.warning);
                            }
                            for w in m.warnings {
                                explain_block(ui, p, '\u{E7BA}', "Обратите внимание", w, p.warning);
                            }
                        }
                    });
                    ui.add_space(6.0);
                    let enabled = row.available && !by_windows;
                    let resp = widgets::toggle(ui, p, id.with("toggle"), row.applied, enabled);
                    let resp = if by_windows {
                        resp.on_hover_text(if m.settings_uri.is_some() {
                            "Эта настройка уже включена в самой Windows, Xenon Helper её не менял. Выключить её можно в Параметрах."
                        } else {
                            "Эта настройка уже была включена до Xenon Helper, он её не менял. Выключить её можно там же, где её включали."
                        })
                    } else {
                        resp
                    };
                    if resp.clicked() {
                        actions.push(Action::Toggle(i, !row.applied));
                    }
                });
            });
        let hovered = ui.rect_contains_pointer(inner.response.rect);
        ui.ctx().data_mut(|d| d.insert_temp(id, hovered));
    }

    // ------------------------------------------------------------ Очистка

    fn page_cleanup(&self, ui: &mut Ui, p: &Palette, w: f32, actions: &mut Vec<Action>) {
        page_header(
            ui,
            p,
            "Очистка",
            "Xenon Helper ничего не удаляет навсегда: найденное переносится в Корзину, и любой файл можно вернуть. Место на диске освободится, когда вы очистите Корзину.",
            |ui| {
                if widgets::button(ui, p, Some('\u{E72C}'), "Проверить снова", BtnKind::Secondary, !self.clean_busy).clicked() {
                    actions.push(Action::Scan);
                }
            },
        );
        ui.add_space(18.0);

        let selected_bytes: u64 = self
            .clean_found
            .as_ref()
            .map(|f| f.iter().zip(&self.clean_selected).filter(|(_, &s)| s).map(|(x, _)| x.bytes).sum())
            .unwrap_or(0);
        let selected_entries: usize = self
            .clean_found
            .as_ref()
            .map(|f| f.iter().zip(&self.clean_selected).filter(|(_, &s)| s).map(|(x, _)| x.entries.len()).sum())
            .unwrap_or(0);

        card(p).inner_margin(Margin::same(22)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::icon_badge(ui, '\u{EA99}', p.accent, 56.0, true);
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if self.clean_found.is_none() || (self.clean_busy && selected_bytes == 0) {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().color(p.accent));
                            ui.label(RichText::new("Ищу лишние файлы…").size(16.0).color(p.text));
                        });
                    } else {
                        ui.label(RichText::new(human_size(selected_bytes)).size(28.0).family(semibold()).color(p.text));
                        ui.label(RichText::new("можно перенести в Корзину").size(13.0).color(p.muted));
                    }
                });
                if w >= 700.0 {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if self.clean_busy { "Работаю…" } else { "Перенести в Корзину" };
                        if widgets::button(ui, p, Some('\u{E74D}'), label, BtnKind::Primary, !self.clean_busy && selected_entries > 0)
                            .clicked()
                        {
                            actions.push(Action::Clean);
                        }
                    });
                }
            });
            if w < 700.0 {
                ui.add_space(10.0);
                if widgets::button(ui, p, Some('\u{E74D}'), "Перенести в Корзину", BtnKind::Primary, !self.clean_busy && selected_entries > 0).clicked() {
                    actions.push(Action::Clean);
                }
            }
        });
        ui.add_space(14.0);

        for (i, t) in self.clean_targets.iter().enumerate() {
            let found = self.clean_found.as_ref().and_then(|f| f.get(i));
            let sel = self.clean_selected[i];
            card(p).inner_margin(Margin::same(18)).show(ui, |ui| {
                ui.set_width(w - 38.0);
                ui.horizontal_top(|ui| {
                    widgets::icon_badge(ui, t.icon, if sel { p.accent } else { p.muted }, 42.0, sel);
                    ui.add_space(6.0);
                    let text_w = w - 38.0 - 42.0 - 6.0 - 24.0 - 46.0 - 130.0;
                    ui.allocate_ui_with_layout(vec2(text_w, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(text_w);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.label(RichText::new(t.title).size(15.5).family(semibold()).color(p.text));
                        ui.label(RichText::new(t.explain).size(13.0).color(p.muted));
                    });
                    ui.allocate_ui_with_layout(vec2(124.0, 44.0), Layout::top_down(Align::Max), |ui| {
                        ui.set_width(124.0);
                        match found {
                            Some(f) => {
                                ui.label(RichText::new(human_size(f.bytes)).size(15.0).family(semibold()).color(p.text));
                                ui.label(RichText::new(format!("файлов: {}", f.files)).size(12.0).color(p.faint));
                            }
                            None => {
                                ui.add(egui::Spinner::new().color(p.accent));
                            }
                        }
                    });
                    if widgets::toggle(ui, p, Id::new(("clean", t.id)), sel, true).clicked() {
                        actions.push(Action::ToggleCleanTarget(i));
                    }
                });
            });
            ui.add_space(4.0);
        }

        ui.add_space(18.0);
        section_title(ui, p, '\u{E74D}', "Корзина и средства Windows", None);
        ui.add_space(4.0);
        card(p).inner_margin(Margin::same(18)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(
                RichText::new(format!(
                    "В Корзине сейчас: {} (объектов: {}). Проверьте её и очистите сами, когда убедитесь, что ничего нужного там нет.",
                    human_size(self.recycle.0),
                    self.recycle.1
                ))
                .size(13.0)
                .color(p.text),
            );
            ui.label(
                RichText::new("«Очистка диска» и «Контроль памяти» Windows дополнительно находят кэш обновлений и старые версии Windows. Им нужны права администратора, и решения там принимаете вы.")
                    .size(13.0)
                    .color(p.muted),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if widgets::button(ui, p, Some('\u{E74D}'), "Открыть Корзину", BtnKind::Secondary, true).clicked() {
                    actions.push(Action::Open("shell:RecycleBinFolder".into()));
                }
                if widgets::button(ui, p, Some('\u{EDA2}'), "Очистка диска", BtnKind::Secondary, true).clicked() {
                    actions.push(Action::Open("cleanmgr.exe".into()));
                }
                if widgets::button(ui, p, Some('\u{E713}'), "Контроль памяти", BtnKind::Secondary, true).clicked() {
                    actions.push(Action::Open("ms-settings:storagesense".into()));
                }
            });
        });
    }
}

// ------------------------------------------------------------------ помощники

fn card(p: &Palette) -> Frame {
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(12)
}

fn drag_area(ui: &mut Ui, rect: Rect, id: &str) {
    let resp = ui.interact(rect, Id::new(id), Sense::click_and_drag());
    let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
    if resp.double_clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
}

fn section_title(ui: &mut Ui, p: &Palette, icon: char, text: &str, right: Option<&str>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon.to_string()).family(icons()).size(15.0).color(p.accent));
        ui.add_space(2.0);
        ui.label(RichText::new(text).size(16.0).family(semibold()).color(p.text));
        if let Some(r) = right {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(r).size(12.5).color(p.muted));
            });
        }
    });
}

fn page_header(ui: &mut Ui, p: &Palette, title: &str, sub: &str, right: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        let text_w = (ui.available_width() - 260.0).max(240.0);
        ui.allocate_ui_with_layout(vec2(text_w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(text_w);
            ui.label(RichText::new(title).size(26.0).family(semibold()).color(p.text));
            ui.label(RichText::new(sub).size(13.5).color(p.muted));
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.add_space(0.0);
            right(ui);
        });
    });
}

fn explain_block(ui: &mut Ui, p: &Palette, icon: char, title: &str, text: &str, col: Color32) {
    Frame::new()
        .fill(p.surface_hover)
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon.to_string()).family(icons()).size(12.0).color(col));
                ui.label(RichText::new(title).size(12.5).family(semibold()).color(p.muted));
            });
            ui.label(RichText::new(text).size(13.0).color(p.text));
        });
}

fn short_cpu(name: &str) -> String {
    name.replace("(R)", "")
        .replace("(TM)", "")
        .replace("CPU ", "")
        .replace("  ", " ")
        .trim()
        .to_string()
}

fn pc_title(hw: &Hardware) -> String {
    if !hw.loaded {
        return "Ваш компьютер".into();
    }
    let gpu = hw.main_gpu().map(|g| g.name.replace("NVIDIA ", "").replace("AMD ", "")).unwrap_or_default();
    let kind = if hw.is_laptop() { "Ноутбук" } else { "ПК" };
    let cpu = short_cpu(&hw.cpu)
        .replace("12th Gen ", "")
        .replace("13th Gen ", "")
        .replace("14th Gen ", "")
        .replace("Intel Core ", "")
        .replace("AMD Ryzen", "Ryzen");
    let mut parts = vec![cpu];
    if !gpu.is_empty() {
        parts.push(gpu);
    }
    parts.push(format!("{:.0} ГБ", hw.ram_gb()));
    format!("{kind}: {}", parts.join(" · "))
}

// ------------------------------------------------------------------ eframe

impl eframe::App for XenonApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::palette(self.settings.theme).bg.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        if self.theme_applied.is_none() {
            system::round_window_corners_by_title("Xenon Helper");
        }
        if self.theme_applied != Some(self.settings.theme) {
            theme::apply_style(ctx, self.settings.theme);
            self.theme_applied = Some(self.settings.theme);
        }
        // Вернулись в окно: перечитываем настройки, их могли поменять в Параметрах Windows.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.was_focused {
            self.refresh_all();
            if self.pins_busy == 0 {
                self.spawn_pins(ctx, None);
            }
        }
        self.was_focused = focused;

        let p = theme::palette(self.settings.theme);
        let mut actions = Vec::new();

        egui::SidePanel::left("nav")
            .exact_width(236.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(p.sidebar)
                    .inner_margin(Margin { left: 14, right: 14, top: 0, bottom: 0 }),
            )
            .show(ctx, |ui| self.sidebar(ui, &p, &mut actions));

        egui::TopBottomPanel::top("title")
            .exact_height(44.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::symmetric(8, 0)))
            .show(ctx, |ui| self.title_bar(ui, &p));

        egui::TopBottomPanel::bottom("status")
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(p.bg)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(24, 8)),
            )
            .show(ctx, |ui| self.status_bar(ui, &p, &mut actions));

        egui::CentralPanel::default().frame(Frame::new().fill(p.bg)).show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(match self.page {
                    Page::Overview => "s_overview",
                    Page::Tweaks => "s_tweaks",
                    Page::Apps => "s_apps",
                    Page::Startup => "s_startup",
                    Page::Privacy => "s_privacy",
                    Page::Explorer => "s_explorer",
                    Page::Faceit => "s_faceit",
                    Page::Cleanup => "s_cleanup",
                })
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let avail = ui.available_width();
                    let w = (avail - 64.0).min(1040.0);
                    let pad = ((avail - w) / 2.0).max(0.0);
                    ui.horizontal(|ui| {
                        ui.add_space(pad);
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            ui.add_space(4.0);
                            match self.page {
                                Page::Overview => self.page_overview(ui, &p, w, &mut actions),
                                Page::Tweaks => self.page_tweaks(ui, &p, w, &mut actions),
                                Page::Cleanup => self.page_cleanup(ui, &p, w, &mut actions),
                                Page::Apps => self.page_apps(ui, &p, w, &mut actions),
                                Page::Startup => self.page_startup(ui, &p, w, &mut actions),
                                Page::Explorer => self.page_explorer(ui, &p, w, &mut actions),
                                Page::Privacy => self.page_privacy(ui, &p, w, &mut actions),
                                Page::Faceit => self.page_faceit(ui, &p, w, &mut actions),
                            }
                            ui.add_space(28.0);
                        });
                    });
                });
        });

        if self.restart_ask {
            self.restart_dialog(ctx, &p, &mut actions);
        }

        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if !maximized {
            ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("window_border")))
                .rect_stroke(ctx.screen_rect(), 0.0, Stroke::new(1.0_f32, p.border_strong), StrokeKind::Inside);
        }
        widgets::handle_resize(ctx);

        for a in actions {
            self.handle(a, ctx);
        }
    }
}

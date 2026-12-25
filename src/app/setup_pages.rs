//! Страницы настройки после переустановки: «Приложения», «Автозагрузка», «Приватность», «FACEIT»
//! и список шагов на «Обзоре».

use super::*;
use crate::faceit::State;

/// Колонка справа от значка: текст занимает всю ширину, кроме места под переключатель.
fn body(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 4.0;
        add(ui);
    });
}

fn title(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).size(15.0).family(semibold()).color(p.text));
}

fn text(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(p.muted));
}

/// Спокойная плашка с пояснением ко всей странице.
fn notice(ui: &mut Ui, p: &Palette, head: &str, lines: &str) {
    Frame::new().fill(p.accent_soft).corner_radius(12).inner_margin(Margin::symmetric(20, 16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        title(ui, p, head);
        text(ui, p, lines);
    });
}

/// Рамка вокруг списка: строки внутри разделены тонкими линиями.
fn list(ui: &mut Ui, p: &Palette, w: f32, n: usize, mut row: impl FnMut(&mut Ui, usize, f32)) {
    card(p).inner_margin(Margin::symmetric(20, 4)).show(ui, |ui| {
        let inner = w - 42.0;
        ui.set_width(inner);
        ui.spacing_mut().item_spacing.y = 0.0;
        for i in 0..n {
            ui.add_space(12.0);
            row(ui, i, inner);
            ui.add_space(12.0);
            if i + 1 < n {
                let y = ui.cursor().top();
                ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, p.border));
            }
        }
    });
}

/// Как раздел называется в самом Проводнике.
fn nav_name(id: &str) -> &'static str {
    match id {
        "explorer.nav-home" => "Главная",
        "explorer.nav-gallery" => "Галерея",
        "explorer.nav-onedrive" => "OneDrive",
        "explorer.nav-network" => "Сеть",
        "explorer.nav-linux" => "Linux",
        _ => "",
    }
}

impl XenonApp {
    // ------------------------------------------------------------ Приложения

    pub(super) fn page_apps(&self, ui: &mut Ui, p: &Palette, w: f32, actions: &mut Vec<Action>) {
        page_header(
            ui,
            p,
            "Приложения",
            "Встроенные приложения Windows, без которых система работает как обычно. Отметьте лишние: они удалятся только у вашей учётной записи.",
            |_| {},
        );
        ui.add_space(16.0);
        notice(
            ui,
            p,
            "Как вернуть удалённое",
            "Удалённое появится внизу этой страницы с кнопкой «Вернуть». Если Windows уже стёрла файлы, откроется страница приложения в Microsoft Store. Настройки внутри самих приложений при удалении не сохраняются.",
        );
        ui.add_space(16.0);

        let n = self.apps_selected.len();
        ui.horizontal(|ui| {
            let label = if n == 0 { "Удалить отмеченные".to_string() } else { format!("Удалить отмеченные ({n})") };
            if widgets::button(ui, p, Some('\u{E74D}'), &label, BtnKind::Primary, n > 0 && !self.apps_busy).clicked() {
                actions.push(Action::RemoveApps);
            }
            if n > 0 && !self.apps_busy && widgets::button(ui, p, None, "Снять отметки", BtnKind::Ghost, true).clicked() {
                actions.push(Action::ClearApps);
            }
            if self.apps_busy {
                ui.add(egui::Spinner::new().color(p.accent));
                text(ui, p, "Работаю с приложениями…");
            }
        });
        ui.add_space(8.0);

        if self.apps_found.is_empty() {
            card(p).inner_margin(Margin::same(20)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                title(ui, p, "Лишних встроенных приложений не найдено");
                text(ui, p, "Всё из этого списка уже удалено или не ставилось с Windows.");
            });
        } else {
            list(ui, p, w, self.apps_found.len(), |ui, row, inner| {
                let i = self.apps_found[row];
                let a = &apps::CATALOG[i];
                let on = self.apps_selected.contains(&i);
                let r = ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.add_space(10.0);
                        widgets::checkbox(ui, p, on);
                    });
                    ui.add_space(4.0);
                    widgets::icon_badge(ui, a.icon, if on { p.accent } else { p.muted }, 40.0, on);
                    ui.add_space(4.0);
                    body(ui, inner - 100.0, |ui| {
                        title(ui, p, a.title);
                        text(ui, p, a.explain);
                        let back = if a.in_store {
                            "Вернуть: кнопкой внизу страницы или из Microsoft Store"
                        } else {
                            "Вернуть: кнопкой внизу страницы, пока Windows хранит файлы. В Microsoft Store его может не быть"
                        };
                        ui.label(RichText::new(back).size(12.0).color(p.faint));
                    });
                });
                // Отметку ставит щелчок по любой части строки.
                let hit = Rect::from_min_size(r.response.rect.min, vec2(inner, r.response.rect.height()));
                let resp = ui.interact(hit, Id::new(("app", a.name)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, a.title));
                if resp.clicked() && !self.apps_busy {
                    actions.push(Action::ToggleApp(i));
                }
            });
        }

        if !self.apps_removed.is_empty() {
            ui.add_space(24.0);
            section_title(ui, p, '\u{E7A7}', "Удалено через Xenon Helper", None);
            ui.add_space(4.0);
            list(ui, p, w, self.apps_removed.len(), |ui, row, inner| {
                let r = &self.apps_removed[row];
                ui.horizontal(|ui| {
                    body(ui, inner - 130.0, |ui| {
                        title(ui, p, &r.title);
                        let day = r.removed_at.get(..10).unwrap_or("");
                        let day = day.split('-').rev().collect::<Vec<_>>().join(".");
                        text(ui, p, &format!("Удалено {day}"));
                    });
                    if widgets::button(ui, p, None, "Вернуть", BtnKind::Secondary, !self.apps_busy).clicked() {
                        actions.push(Action::RestoreApp(r.name.clone()));
                    }
                });
            });
        }
    }

    // ------------------------------------------------------------ Автозагрузка

    pub(super) fn page_startup(&self, ui: &mut Ui, p: &Palette, w: f32, actions: &mut Vec<Action>) {
        let changed = self.startup.iter().any(|e| e.changed) || self.startup_changed > 0;
        page_header(
            ui,
            p,
            "Автозагрузка",
            "Что сейчас запускается вместе с Windows на этом ПК. Список читается заново при каждом запуске Xenon Helper и при возврате в окно.",
            |ui| {
                if widgets::button(ui, p, Some('\u{E7A7}'), "Вернуть как было", BtnKind::Secondary, changed).clicked() {
                    actions.push(Action::RevertStartup);
                }
                if widgets::button(ui, p, Some('\u{E72C}'), "Обновить", BtnKind::Ghost, true).clicked() {
                    actions.push(Action::RefreshStartup);
                }
            },
        );
        ui.add_space(16.0);
        notice(
            ui,
            p,
            "Программы отключаются, а не удаляются",
            "Меньше программ на старте: быстрее вход и больше свободной памяти для игр. Переключатель ставит ту же отметку, что и Диспетчер задач. Сама программа и её запись в автозагрузке остаются, вернуть её можно в любой момент.",
        );
        ui.add_space(16.0);

        if self.startup.is_empty() {
            card(p).inner_margin(Margin::same(20)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                title(ui, p, "В автозагрузке пусто");
                text(ui, p, "Вместе с Windows не запускается ни одна программа.");
            });
            return;
        }
        list(ui, p, w, self.startup.len(), |ui, i, inner| {
            let e = &self.startup[i];
            ui.horizontal_top(|ui| {
                body(ui, inner - 62.0, |ui| {
                    title(ui, p, &e.name);
                    if let Some(h) = e.hint {
                        text(ui, p, h);
                    }
                    let cmd = if e.source == startup::Source::StoreTask { "Приложение из Microsoft Store" } else { &e.command };
                    ui.add(egui::Label::new(RichText::new(cmd).size(12.0).color(p.faint)).truncate()).on_hover_text(&e.command);
                    if e.changed || e.missing || e.source.needs_admin() {
                        ui.horizontal_wrapped(|ui| {
                            if e.source.needs_admin() && !e.protected {
                                widgets::tag(ui, "для всех пользователей, нужны права администратора", p.warning);
                            }
                            if e.missing {
                                widgets::tag(ui, "программы уже нет на диске, запускаться нечему", p.warning);
                            }
                            if e.changed {
                                widgets::tag(ui, "изменено Xenon Helper, оригинал сохранён", p.accent);
                            }
                        });
                    }
                });
                if widgets::toggle(ui, p, Id::new(("startup", i, &e.name)), e.enabled, !e.protected).clicked() {
                    actions.push(Action::ToggleStartup(i));
                }
            });
        });
    }

    // ------------------------------------------------------------ Проводник

    pub(super) fn page_explorer(&self, ui: &mut Ui, p: &Palette, w: f32, actions: &mut Vec<Action>) {
        let rows: Vec<usize> = self.stage_rows(Stage::Explorer).into_iter().filter(|&i| self.rows[i].available).collect();
        let is_nav = |i: &usize| self.rows[*i].tweak.meta().id.starts_with("explorer.nav-");
        let nav: Vec<usize> = rows.iter().copied().filter(is_nav).collect();
        let changed = self.pins_changed || rows.iter().any(|&i| self.backup.has(self.rows[i].tweak.meta().id));

        page_header(
            ui,
            p,
            "Проводник",
            "Выберите, что оставить в Проводнике. Файлы и папки не удаляются, меняется только то, что видно.",
            |ui| {
                if widgets::button(ui, p, Some('\u{E7A7}'), "Вернуть как было", BtnKind::Secondary, changed && self.pins_busy == 0).clicked() {
                    actions.push(Action::RevertExplorer);
                }
            },
        );
        ui.add_space(16.0);
        notice(
            ui,
            p,
            "Оставить только «Этот компьютер» и «Загрузки»",
            "Одна кнопка выключает всё остальное на этой странице. Потом любой пункт можно включить обратно по отдельности. Закреплённые папки меняются сразу, разделы после перезагрузки ПК.",
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if widgets::button(ui, p, Some('\u{E73E}'), "Оставить только нужное", BtnKind::Primary, self.pins_loaded && self.pins_busy == 0).clicked() {
                actions.push(Action::CleanExplorer);
            }
            if widgets::button(ui, p, Some('\u{E72C}'), "Перезагрузить ПК", BtnKind::Secondary, true).clicked() {
                actions.push(Action::AskRestart);
            }
        });
        ui.add_space(20.0);

        section_title(ui, p, '\u{E8FD}', "Разделы слева: включено, значит видно", None);
        ui.add_space(4.0);
        list(ui, p, w, nav.len() + 1, |ui, n, inner| {
            // Первая строка для ясности: этот раздел остаётся всегда.
            let Some(&i) = n.checked_sub(1).and_then(|n| nav.get(n)) else {
                ui.horizontal_top(|ui| {
                    widgets::icon_badge(ui, '\u{E7F4}', p.accent, 40.0, true);
                    ui.add_space(4.0);
                    body(ui, inner - 40.0 - 20.0 - 62.0, |ui| {
                        title(ui, p, "Этот компьютер");
                        text(ui, p, "Диски и устройства. Остаётся всегда.");
                    });
                });
                return;
            };
            let row = &self.rows[i];
            let m = row.tweak.meta();
            let ours = self.backup.has(m.id);
            let shown = !row.applied;
            ui.horizontal_top(|ui| {
                widgets::icon_badge(ui, m.icon, if shown { p.accent } else { p.muted }, 40.0, shown);
                ui.add_space(4.0);
                body(ui, inner - 40.0 - 20.0 - 62.0, |ui| {
                    title(ui, p, nav_name(m.id));
                    text(ui, p, m.summary);
                    text(ui, p, &format!("Зачем скрывать: {}", m.why));
                    if let Some(c) = m.caveat {
                        text(ui, p, c);
                    }
                    if row.applied {
                        widgets::tag(ui, if ours { "скрыто Xenon Helper, оригинал сохранён" } else { "уже скрыто в Windows" }, p.accent);
                    }
                });
                let resp = widgets::toggle(ui, p, Id::new(("nav", m.id)), shown, shown || ours);
                if resp.clicked() {
                    actions.push(Action::Toggle(i, shown));
                }
            });
        });
        ui.add_space(20.0);

        section_title(ui, p, '\u{E718}', "Закреплённые папки: включено, значит видно", None);
        ui.add_space(4.0);
        if self.pins.is_empty() {
            card(p).inner_margin(Margin::same(20)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                match &self.pins_error {
                    _ if !self.pins_loaded => text(ui, p, "Читаю список папок…"),
                    Some(e) => text(ui, p, e),
                    None => text(ui, p, "Закреплённых папок нет."),
                }
            });
        } else {
            list(ui, p, w, self.pins.len(), |ui, i, inner| {
                let pin = &self.pins[i];
                ui.horizontal_top(|ui| {
                    body(ui, inner - 62.0, |ui| {
                        title(ui, p, &pin.name);
                        ui.add(egui::Label::new(RichText::new(&pin.path).size(12.0).color(p.faint)).truncate());
                        if !pin.shown {
                            widgets::tag(ui, "откреплена Xenon Helper, можно вернуть", p.accent);
                        }
                    });
                    if widgets::toggle(ui, p, Id::new(("pin", &pin.path)), pin.shown, self.pins_busy == 0).clicked() {
                        actions.push(Action::TogglePin(i));
                    }
                });
            });
        }
        ui.add_space(20.0);

        section_title(ui, p, '\u{E713}', "Поведение", None);
        ui.add_space(4.0);
        for i in rows.into_iter().filter(|i| !is_nav(i)) {
            self.tweak_card(ui, p, i, w, actions);
            ui.add_space(4.0);
        }
    }

    // ------------------------------------------------------------ Приватность

    pub(super) fn page_privacy(&self, ui: &mut Ui, p: &Palette, w: f32, actions: &mut Vec<Action>) {
        page_header(
            ui,
            p,
            "Приватность",
            "Что Windows отправляет в Microsoft и что записывает о вас. Каждую настройку можно выключить, и вернётся исходное значение.",
            |_| {},
        );
        ui.add_space(16.0);
        notice(
            ui,
            p,
            "Полностью отключить телеметрию нельзя",
            "В Windows Home и Pro обязательные диагностические данные отправляются всегда: Microsoft разрешает отключать их только в версиях Enterprise, Education и Server. Xenon Helper убирает необязательную часть. Заметного прироста FPS от этого не будет.",
        );
        ui.add_space(16.0);
        for i in self.stage_rows(Stage::Privacy) {
            self.tweak_card(ui, p, i, w, actions);
            ui.add_space(4.0);
        }
    }

    // ------------------------------------------------------------ FACEIT

    pub(super) fn page_faceit(&self, ui: &mut Ui, p: &Palette, w: f32, actions: &mut Vec<Action>) {
        page_header(
            ui,
            p,
            "Готовность к FACEIT",
            "Проверяет, что требует античит FACEIT. Эта страница только показывает состояние и ничего не меняет.",
            |ui| {
                if widgets::button(ui, p, Some('\u{E72C}'), "Проверить снова", BtnKind::Secondary, !self.faceit_busy).clicked() {
                    actions.push(Action::CheckFaceit);
                }
            },
        );
        ui.add_space(16.0);

        let Some(r) = &self.faceit else {
            card(p).inner_margin(Margin::same(20)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().color(p.accent));
                    text(ui, p, "Проверяю Secure Boot, TPM, VBS и IOMMU…");
                });
            });
            return;
        };

        let (missing, unknown) = (r.missing(), r.unknown());
        let (head, sub) = if !missing.is_empty() {
            (
                format!("Не готово: {}", missing.join(", ")),
                "FACEIT может не пустить в матч. Ниже написано, где это включить.".to_string(),
            )
        } else if !unknown.is_empty() {
            (
                "Всё, что удалось проверить, включено".to_string(),
                format!("Проверьте вручную: {}. Подробности есть в «Сведениях о системе».", unknown.join(", ")),
            )
        } else {
            ("Всё нужное для FACEIT включено".to_string(), "Точный ответ даёт сам античит при запуске.".to_string())
        };
        notice(ui, p, &head, &sub);
        ui.add_space(16.0);

        list(ui, p, w, r.checks.len(), |ui, i, inner| {
            let c = &r.checks[i];
            let (glyph, label, col) = match c.state {
                State::On => ('\u{E73E}', "Включено", p.accent),
                State::Off => ('\u{E711}', "Не готово", p.text),
                State::Unknown => ('\u{E9CE}', "Не определено", p.muted),
            };
            ui.horizontal_top(|ui| {
                widgets::icon_badge(ui, c.icon, if c.state == State::On { p.accent } else { p.muted }, 40.0, true);
                ui.add_space(4.0);
                body(ui, inner - 40.0 - 20.0 - 152.0, |ui| {
                    title(ui, p, c.title);
                    ui.label(RichText::new(&c.found).size(13.0).color(p.text));
                    text(ui, p, c.what);
                    text(ui, p, c.required);
                    if c.state != State::On {
                        ui.add_space(4.0);
                        explain_block(ui, p, '\u{E713}', "Как включить", c.how, p.accent);
                    }
                });
                ui.add_space(8.0);
                ui.allocate_ui_with_layout(vec2(136.0, 24.0), Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(label).size(13.0).family(semibold()).color(col));
                    ui.label(RichText::new(glyph.to_string()).family(icons()).size(13.0).color(col));
                });
            });
        });
        ui.add_space(16.0);
        text(ui, p, "Перед изменениями в BIOS сохраните ключ восстановления BitLocker, если диск зашифрован. Требования FACEIT проверены в декабре 2026 года и могут измениться.");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (icon, label, target) in [
                ('\u{E946}', "Сведения о системе", "msinfo32.exe"),
                ('\u{E83D}', "Безопасность устройства", "windowsdefender://devicesecurity"),
                ('\u{E774}', "Требования FACEIT", "https://www.faceit.com/en/news/faceit-rollout-of-tpm-secure-boot-iommu-and-vbs"),
            ] {
                if widgets::button(ui, p, Some(icon), label, BtnKind::Secondary, true).clicked() {
                    actions.push(Action::Open(target.into()));
                }
            }
        });
    }

    // ------------------------------------------------------------ шаги на «Обзоре»

    pub(super) fn setup_steps(&self, ui: &mut Ui, p: &Palette, w: f32, actions: &mut Vec<Action>) {
        section_title(ui, p, '\u{E9D5}', "После переустановки Windows", None);
        ui.add_space(4.0);
        let on = self.startup.iter().filter(|e| e.enabled && !e.missing).count();
        let tweaks = Stage::ALL.iter().fold((0, 0), |a, &s| {
            let (x, y) = self.stage_progress(s);
            (a.0 + x, a.1 + y)
        });
        let privacy = self.stage_progress(Stage::Privacy);
        let faceit = match &self.faceit {
            None => "проверяю".to_string(),
            Some(r) if !r.missing().is_empty() => format!("не готово: {}", r.missing().len()),
            Some(r) if !r.unknown().is_empty() => format!("не определено: {}", r.unknown().len()),
            Some(_) => "готово".to_string(),
        };
        let steps = [
            (Page::Apps, "Убрать лишние приложения", "Новости, Solitaire, Copilot и другие", format!("найдено: {}", self.apps_found.len())),
            (Page::Startup, "Проверить автозагрузку", "Что запускается вместе с Windows", format!("включено: {on}")),
            (Page::Tweaks, "Настроить Windows для игр", "Мышь, запись, фоновые функции, питание", format!("{} из {}", tweaks.0, tweaks.1)),
            (Page::Explorer, "Убрать лишнее из Проводника", "Главная, Галерея, OneDrive, закреплённые папки", String::new()),
            (Page::Privacy, "Сократить телеметрию", "Диагностика, журнал действий, отзывы", format!("{} из {}", privacy.0, privacy.1)),
            (Page::Faceit, "Проверить готовность к FACEIT", "Secure Boot, TPM 2.0, VBS, IOMMU", faceit),
        ];
        list(ui, p, w, steps.len(), |ui, i, inner| {
            let (page, name, sub, state) = &steps[i];
            if widgets::step_row(ui, p, i + 1, name, sub, state, inner).clicked() {
                actions.push(Action::Go(*page));
            }
        });
    }
}

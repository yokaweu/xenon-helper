//! Собственные элементы интерфейса: кнопки, переключатель, метки, кольцо прогресса, логотип.

use crate::theme::{icons, semibold, Palette, Theme, LOGO};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CursorIcon, FontFamily, FontId, Pos2, Rect, Response,
    Sense, Shape, Stroke, StrokeKind, Ui, ViewportCommand,
};
use std::f32::consts::TAU;

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

#[derive(Clone, Copy, PartialEq)]
pub enum BtnKind {
    Primary,
    Secondary,
    Ghost,
}

/// Кнопка со скруглением, необязательным значком и плавной подсветкой.
pub fn button(
    ui: &mut Ui,
    p: &Palette,
    icon: Option<char>,
    text: &str,
    kind: BtnKind,
    enabled: bool,
) -> Response {
    let fg = match kind {
        BtnKind::Primary => p.on_accent,
        _ => p.text,
    };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::new(14.0, semibold()), fg);
    let icon_galley =
        icon.map(|c| ui.painter().layout_no_wrap(c.to_string(), FontId::new(14.0, icons()), fg));
    let gap = 8.0;
    let pad_x = 16.0;
    let icon_w = icon_galley.as_ref().map_or(0.0, |g| g.size().x + gap);
    let size = vec2(galley.size().x + icon_w + pad_x * 2.0, 36.0);

    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("h"), enabled && resp.hovered(), 0.12);
    let pressed = enabled && resp.is_pointer_button_down_on();

    let (fill, stroke) = match kind {
        BtnKind::Primary => (lerp_color(p.accent, p.accent_hover, hover_t), Stroke::NONE),
        BtnKind::Secondary => (
            lerp_color(p.surface, p.surface_hover, hover_t),
            Stroke::new(1.0_f32, lerp_color(p.border, p.border_strong, hover_t)),
        ),
        BtnKind::Ghost => (
            lerp_color(Color32::TRANSPARENT, p.surface_hover, hover_t),
            Stroke::NONE,
        ),
    };
    let dim = if enabled { 1.0 } else { 0.45 };
    let rect_draw = if pressed { rect.shrink(1.0) } else { rect };
    let painter = ui.painter();
    painter.rect_filled(rect_draw, 8.0, fill.gamma_multiply(dim));
    if stroke.width > 0.0 {
        painter.rect_stroke(rect_draw, 8.0, Stroke::new(stroke.width, stroke.color.gamma_multiply(dim)), StrokeKind::Inside);
    }

    let mut x = rect.left() + pad_x;
    let cy = rect.center().y;
    if let Some(g) = icon_galley {
        let gs = g.size();
        painter.galley(pos2(x, cy - gs.y / 2.0), g, fg.gamma_multiply(dim));
        x += gs.x + gap;
    }
    let gs = galley.size();
    painter.galley(pos2(x, cy - gs.y / 2.0), galley, fg.gamma_multiply(dim));

    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Переключатель. Возвращает Response: клик означает «переключить».
pub fn toggle(ui: &mut Ui, p: &Palette, id: egui::Id, on: bool, enabled: bool) -> Response {
    let size = vec2(46.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let t = ui.ctx().animate_bool_with_time(id, on, 0.16);
    let hover = enabled && resp.hovered();
    let mut bg = lerp_color(p.track, p.accent, t);
    if hover {
        bg = lerp_color(bg, p.text, 0.08);
    }
    if !enabled {
        bg = bg.gamma_multiply(0.55);
    }
    let painter = ui.painter();
    painter.rect_filled(rect, 13.0, bg);
    let r = 10.0;
    let x = egui::lerp((rect.left() + 13.0)..=(rect.right() - 13.0), t);
    let c = pos2(x, rect.center().y);
    painter.circle_filled(c + vec2(0.0, 1.0), r, Color32::from_black_alpha(40));
    painter.circle_filled(c, r, if enabled { Color32::WHITE } else { Color32::from_gray(210) });
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Пункт бокового меню. Выбранный пункт: ступень поверхности и тонкая линия, без цветной заливки.
pub fn nav_item(ui: &mut Ui, p: &Palette, icon: char, label: &str, badge: Option<(String, Color32)>, selected: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
    let sel = ui.ctx().animate_bool_with_time(resp.id.with("s"), selected, 0.15);
    let painter = ui.painter();
    let fill = lerp_color(lerp_color(Color32::TRANSPARENT, p.surface_hover, hover), p.accent_soft, sel);
    painter.rect_filled(rect, 8.0, fill);
    if sel > 0.01 {
        painter.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, p.border.gamma_multiply(sel)), StrokeKind::Inside);
    }
    let col = lerp_color(p.faint, p.accent, sel);
    let tcol = lerp_color(lerp_color(p.muted, p.text, hover), p.text, sel);
    painter.text(pos2(rect.left() + 20.0, rect.center().y), Align2::CENTER_CENTER, icon, FontId::new(16.0, icons()), col);
    painter.text(pos2(rect.left() + 40.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::new(14.0, FontFamily::Proportional), tcol);
    if let Some((text, _)) = badge {
        painter.text(pos2(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, text, FontId::new(12.0, FontFamily::Proportional), p.faint);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Шаг уровня: номер в кружке, название, подпись и прогресс.
pub fn stage_step(ui: &mut Ui, p: &Palette, number: usize, title: &str, subtitle: &str, done: usize, total: usize, selected: bool, width: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 72.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
    let sel = ui.ctx().animate_bool_with_time(resp.id.with("s"), selected, 0.15);
    let painter = ui.painter();
    painter.rect_filled(rect, 12.0, lerp_color(lerp_color(p.surface, p.surface_hover, hover), p.accent_soft, sel));
    painter.rect_stroke(rect, 12.0, Stroke::new(1.0_f32, lerp_color(p.border, p.accent.gamma_multiply(0.8), sel)), StrokeKind::Inside);

    let complete = total > 0 && done == total;
    let c = pos2(rect.left() + 34.0, rect.center().y);
    if complete {
        painter.circle_stroke(c, 15.5, Stroke::new(1.5_f32, p.accent));
        painter.text(c, Align2::CENTER_CENTER, '\u{E73E}', FontId::new(13.0, icons()), p.accent);
    } else {
        painter.circle_stroke(c, 15.5, Stroke::new(1.5_f32, lerp_color(p.border_strong, p.accent, sel)));
        painter.text(c, Align2::CENTER_CENTER, number.to_string(), FontId::new(14.0, semibold()), lerp_color(p.muted, p.accent, sel));
    }
    let x = rect.left() + 62.0;
    painter.text(pos2(x, rect.top() + 22.0), Align2::LEFT_CENTER, title, FontId::new(14.0, semibold()), p.text);
    painter.text(pos2(x, rect.top() + 41.0), Align2::LEFT_CENTER, subtitle, FontId::new(12.0, FontFamily::Proportional), p.muted);
    // полоска прогресса
    let bar = Rect::from_min_max(pos2(x, rect.bottom() - 16.0), pos2(rect.right() - 18.0, rect.bottom() - 13.0));
    painter.rect_filled(bar, 1.5, p.track);
    if total > 0 && done > 0 {
        let mut f = bar;
        f.set_width(bar.width() * done as f32 / total as f32);
        painter.rect_filled(f, 1.5, p.accent);
    }
    painter.text(pos2(rect.right() - 18.0, rect.top() + 22.0), Align2::RIGHT_CENTER, format!("{done}/{total}"), FontId::new(12.0, FontFamily::Proportional), p.faint);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Текстовая ссылка-кнопка.
pub fn link(ui: &mut Ui, p: &Palette, icon: Option<char>, text: &str) -> Response {
    let font = FontId::new(13.0, semibold());
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, p.accent);
    let iw = if icon.is_some() { 18.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + iw, 20.0), Sense::click());
    let col = if resp.hovered() { p.accent_hover } else { p.accent };
    let painter = ui.painter();
    if let Some(c) = icon {
        painter.text(pos2(rect.left() + 7.0, rect.center().y), Align2::CENTER_CENTER, c, FontId::new(11.0, icons()), col);
    }
    let pos = pos2(rect.left() + iw, rect.center().y - g.size().y / 2.0);
    let w = g.size().x;
    painter.galley(pos, g, col);
    if resp.hovered() {
        let y = rect.bottom() - 1.0;
        painter.line_segment([pos2(rect.left() + iw, y), pos2(rect.left() + iw + w, y)], Stroke::new(1.0_f32, col));
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Метка состояния: цветная точка и спокойный текст, без цветной плашки.
pub fn tag(ui: &mut Ui, text: &str, dot: Color32) {
    let muted = ui.visuals().widgets.noninteractive.fg_stroke.color.gamma_multiply(0.62);
    let g = ui.painter().layout_no_wrap(text.to_owned(), FontId::new(12.0, FontFamily::Proportional), muted);
    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 12.0, 18.0), Sense::hover());
    let painter = ui.painter();
    painter.circle_filled(pos2(rect.left() + 3.0, rect.center().y), 3.0, dot);
    painter.galley(pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0), g, muted);
}

/// Значок в скруглённом квадрате.
pub fn icon_badge(ui: &mut Ui, glyph: char, color: Color32, size: f32, strong: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let painter = ui.painter();
    let _ = strong;
    painter.rect_filled(rect, 8.0, ui.visuals().faint_bg_color);
    painter.rect_stroke(rect, 8.0, ui.visuals().widgets.noninteractive.bg_stroke, StrokeKind::Inside);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph,
        FontId::new((size * 0.42).round(), icons()),
        color,
    );
}

/// Кольцо прогресса «включено N из M».
pub fn ring(ui: &mut Ui, p: &Palette, frac: f32, size: f32, label: &str) {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let t = ui.ctx().animate_value_with_time(resp.id.with("ring"), frac, 0.45);
    let painter = ui.painter();
    let c = rect.center();
    let width = 6.0;
    let r = size / 2.0 - width / 2.0 - 1.0;
    painter.circle_stroke(c, r, Stroke::new(width, p.track));
    if t > 0.001 {
        let n = (96.0 * t).ceil().max(2.0) as usize;
        let start = -TAU / 4.0;
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = start + TAU * t * (i as f32 / n as f32);
                c + vec2(a.cos(), a.sin()) * r
            })
            .collect();
        painter.add(Shape::line(pts.clone(), Stroke::new(width, p.accent)));
        painter.circle_filled(pts[0], width / 2.0, p.accent);
        painter.circle_filled(*pts.last().unwrap(), width / 2.0, p.accent);
    }
    painter.text(c, Align2::CENTER_CENTER, label, FontId::new(size * 0.24, semibold()), p.text);
}

/// Логотип: шестиугольник одного синего цвета с вырезанной буквой X.
/// Рисуется векторно, поэтому чёткий при любом масштабе экрана.
pub fn logo(ui: &mut Ui, p: &Palette, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint_logo(ui.painter(), rect, LOGO, p.sidebar);
}

fn paint_logo(painter: &egui::Painter, rect: Rect, fill: Color32, cut: Color32) {
    let c = rect.center();
    let r = rect.width() / 2.0;
    let hex: Vec<Pos2> = (0..6)
        .map(|i| {
            let a = TAU / 6.0 * i as f32 - TAU / 4.0; // остриём вверх
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    painter.add(Shape::convex_polygon(hex, fill, Stroke::NONE));
    // Буква X: два штриха с прямыми срезами по квадрату, как в значке .exe.
    let k = r * 0.38;
    let h = r * 0.105 * std::f32::consts::SQRT_2; // полутолщина по горизонтали
    for sign in [1.0f32, -1.0] {
        let pts = vec![
            c + vec2(-k, -k * sign),
            c + vec2(-k + h, -k * sign),
            c + vec2(k, (k - h) * sign),
            c + vec2(k, k * sign),
            c + vec2(k - h, k * sign),
            c + vec2(-k, (-k + h) * sign),
        ];
        painter.add(Shape::convex_polygon(pts, cut, Stroke::NONE));
    }
}

/// Кнопка шапки окна (свернуть, развернуть, закрыть).
pub fn window_button(ui: &mut Ui, p: &Palette, glyph: char, danger: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(44.0, 32.0), Sense::click());
    let t = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.1);
    let hover_fill = if danger { Color32::from_rgb(0xE8, 0x11, 0x23) } else { p.surface_hover };
    let fg = if danger { lerp_color(p.muted, Color32::WHITE, t) } else { lerp_color(p.muted, p.text, t) };
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, lerp_color(Color32::TRANSPARENT, hover_fill, t));
    painter.text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::new(10.0, icons()), fg);
    resp
}

/// Переключатель темы: солнце / луна. Возвращает новую тему, если её сменили.
pub fn theme_switch(ui: &mut Ui, p: &Palette, theme: Theme) -> Option<Theme> {
    let seg = vec2(36.0, 28.0);
    let pad = 3.0;
    let (rect, _) = ui.allocate_exact_size(vec2(seg.x * 2.0 + pad * 2.0, seg.y + pad * 2.0), Sense::hover());
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 8.0, p.surface);
    painter.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, p.border), StrokeKind::Inside);

    let t = ui
        .ctx()
        .animate_bool_with_time(egui::Id::new("theme_knob"), theme == Theme::Dark, 0.18);
    let left = Rect::from_min_size(rect.min + vec2(pad, pad), seg);
    let right = left.translate(vec2(seg.x, 0.0));
    let knob = left.translate(vec2(seg.x * t, 0.0));
    painter.rect_filled(knob, 6.0, p.accent_soft);
    painter.rect_stroke(knob, 6.0, Stroke::new(1.0_f32, p.border_strong), StrokeKind::Inside);

    let mut result = None;
    for (r, glyph, target, tip) in [
        (left, '\u{E706}', Theme::Light, "Светлая тема"),
        (right, '\u{E708}', Theme::Dark, "Тёмная тема"),
    ] {
        let resp = ui
            .interact(r, egui::Id::new(("theme", tip)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(tip);
        let active = theme == target;
        let col = if active { p.accent } else if resp.hovered() { p.text } else { p.muted };
        painter.text(r.center(), Align2::CENTER_CENTER, glyph, FontId::new(14.0, icons()), col);
        if resp.clicked() && !active {
            result = Some(target);
        }
    }
    result
}

/// Изменение размера окна без системной рамки: курсор у края окна.
pub fn handle_resize(ctx: &egui::Context) {
    use egui::viewport::ResizeDirection as D;
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.latest_pos()) else {
        return;
    };
    let r = ctx.screen_rect();
    let m = 5.0;
    let (l, rt, t, b) = (
        pos.x <= r.left() + m,
        pos.x >= r.right() - m,
        pos.y <= r.top() + m,
        pos.y >= r.bottom() - m,
    );
    let dir = match (l, rt, t, b) {
        (true, _, true, _) => D::NorthWest,
        (_, true, true, _) => D::NorthEast,
        (true, _, _, true) => D::SouthWest,
        (_, true, _, true) => D::SouthEast,
        (true, _, _, _) => D::West,
        (_, true, _, _) => D::East,
        (_, _, true, _) => D::North,
        (_, _, _, true) => D::South,
        _ => return,
    };
    let cursor = match dir {
        D::North | D::South => CursorIcon::ResizeVertical,
        D::East | D::West => CursorIcon::ResizeHorizontal,
        D::NorthWest | D::SouthEast => CursorIcon::ResizeNwSe,
        D::NorthEast | D::SouthWest => CursorIcon::ResizeNeSw,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}

/// Значок окна: тот же знак, что в шапке и в .exe, 256×256 со сглаживанием.
pub fn window_icon() -> egui::IconData {
    let n = 256usize;
    egui::IconData { rgba: crate::logo_raster::render_logo(n), width: n as u32, height: n as u32 }
}

/// Квадратик с галочкой. Щелчок обрабатывает вся строка списка.
pub fn checkbox(ui: &mut Ui, p: &Palette, on: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
    let painter = ui.painter();
    if on {
        painter.rect_filled(rect, 4.0, p.accent);
        painter.text(rect.center(), Align2::CENTER_CENTER, '\u{E73E}', FontId::new(12.0, icons()), p.on_accent);
    } else {
        painter.rect_stroke(rect, 4.0, Stroke::new(1.5_f32, p.faint), StrokeKind::Inside);
    }
}

/// Шаг настройки на «Обзоре»: номер, название, пояснение и текущее состояние. Вся строка нажимается.
pub fn step_row(ui: &mut Ui, p: &Palette, number: usize, title: &str, sub: &str, state: &str, width: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
    let t = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
    let painter = ui.painter();
    let plain = |s: f32| FontId::new(s, FontFamily::Proportional);
    painter.text(pos2(rect.left() + 8.0, rect.center().y), Align2::CENTER_CENTER, number.to_string(), FontId::new(15.0, semibold()), p.accent);
    painter.text(pos2(rect.left() + 32.0, rect.top() + 10.0), Align2::LEFT_CENTER, title, FontId::new(14.0, semibold()), lerp_color(p.text, p.accent, t));
    painter.text(pos2(rect.left() + 32.0, rect.top() + 30.0), Align2::LEFT_CENTER, sub, plain(12.5), p.muted);
    painter.text(pos2(rect.right(), rect.center().y), Align2::RIGHT_CENTER, '\u{E76C}', FontId::new(11.0, icons()), lerp_color(p.faint, p.accent, t));
    painter.text(pos2(rect.right() - 24.0, rect.center().y), Align2::RIGHT_CENTER, state, plain(13.0), p.muted);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

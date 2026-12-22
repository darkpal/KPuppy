//! The probe (remote codes and system facts), diagnostics and the report
//! pager. Layout is in 1920×1080 base units scaled to the drawable; colours
//! follow the web app (src/styles/global.css).

use crate::app::{App, DIAG_BUTTONS, DIAG_HUD, DIAG_PROBE, DIAG_REPORT, ReportView, Screen as Page};
use crate::gfx::{Color, Gfx};
use crate::input::{Button, DIAGNOSTICS_COMBO_TEXT, HOLD_EXIT};
use crate::sentry::Sending;
use crate::text::{MEDIUM, REGULAR, Style, Text};
use crate::theme;

pub const BG: Color = theme::BG;
const PANEL: Color = theme::SURFACE;
const PANEL_SEEN: Color = theme::RAISED;
const TRACK: Color = theme::RAISED;
const RED: Color = theme::ACCENT;
const WHITE: Color = theme::TEXT;
const SECONDARY: Color = theme::TEXT_2;
const MUTED: Color = theme::TEXT_3;
const GOOD: Color = theme::POSITIVE;
const REMOTE_RED: Color = theme::KEY_RED;
const REMOTE_GREEN: Color = theme::KEY_GREEN;
const REMOTE_YELLOW: Color = theme::KEY_YELLOW;
const REMOTE_BLUE: Color = theme::KEY_BLUE;
const ERROR: Color = theme::ERROR;

/// Report pages: text size, first baseline, line step and last baseline
/// in base units; `main` wraps and paginates with the same numbers.
pub const REPORT_TEXT_PX: f32 = 19.0;
pub const REPORT_MARGIN: f32 = 48.0;
const REPORT_TOP: f32 = 152.0;
const REPORT_LINE: f32 = 27.0;
const REPORT_BOTTOM: f32 = 1004.0;

pub fn report_lines_per_page() -> usize {
    ((REPORT_BOTTOM - REPORT_TOP) / REPORT_LINE) as usize + 1
}

/// Data shown on screen that does not come from [`App`].
pub struct View {
    pub title: String,
    pub meta: String,
    pub system: Vec<String>,
    pub refresh_hz: f32,
    pub frames: u64,
    /// webOS release and model.
    pub device: String,
    /// Display mode and sizes.
    pub display: String,
    /// Where the journal is kept.
    pub journal_place: String,
    pub texture_bytes: usize,
    /// Posters: textures, decoding and uploads (diagnostics screen).
    pub images: Vec<String>,
    /// Rows of the glyph atlas in use, and whether a glyph did not fit.
    pub atlas: (i32, bool),
    /// How many times over the last frame painted the screen, and its draw
    /// calls.
    pub painted: (f32, u32),
    /// The most of any frame since the last STATS of the control channel.
    pub most_painted: std::cell::Cell<f32>,
    /// Test builds: the text of the yellow banner shown on every screen
    /// (build marking and control-channel pairing code). None in releases.
    pub test_banner: Option<String>,
}

pub fn uptime_text(seconds: f64) -> String {
    let s = seconds as u64;
    match s {
        0..=59 => format!("{s} с"),
        60..=3599 => format!("{} мин {} с", s / 60, s % 60),
        _ => format!("{} ч {} мин", s / 3600, s % 3600 / 60),
    }
}

pub struct Screen<'a> {
    pub gfx: &'a mut Gfx,
    pub text: &'a mut Text,
    /// Pixels per base unit.
    pub s: f32,
    /// Drawable size in pixels.
    pub width: f32,
}

impl Screen<'_> {
    fn base_width(&self) -> f32 {
        self.width / self.s
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        let s = self.s;
        self.gfx.rect((x * s).round(), (y * s).round(), (w * s).round(), (h * s).round(), c);
    }

    fn frame(&mut self, x: f32, y: f32, w: f32, h: f32, t: f32, c: Color) {
        let s = self.s;
        self.gfx.frame((x * s).round(), (y * s).round(), (w * s).round(), (h * s).round(), (t * s).max(1.0).round(), c);
    }

    fn style(&self, font: usize, px: f32) -> Style {
        Style { font, px: (px * self.s).max(6.0) }
    }

    /// Draws text cut to `max_w` base units; returns the width drawn.
    #[allow(clippy::too_many_arguments)]
    fn label(&mut self, font: usize, px: f32, x: f32, baseline: f32, text: &str, c: Color, max_w: f32) -> f32 {
        let style = self.style(font, px);
        let s = self.s;
        self.text.draw_fit(self.gfx, style, (x * s).round(), (baseline * s).round(), text, c, max_w * s) / s
    }

    fn measure(&mut self, font: usize, px: f32, text: &str) -> f32 {
        let style = self.style(font, px);
        self.text.measure(style, text) / self.s
    }

    fn label_right(&mut self, font: usize, px: f32, right: f32, baseline: f32, text: &str, c: Color) {
        let w = self.measure(font, px, text);
        self.label(font, px, right - w, baseline, text, c, w + 1.0);
    }

    fn label_center(&mut self, font: usize, px: f32, center: f32, baseline: f32, text: &str, c: Color) {
        let w = self.measure(font, px, text);
        self.label(font, px, center - w / 2.0, baseline, text, c, w + 1.0);
    }
}

/// The player research's panel over the video (test builds, stage 3).
pub fn draw_video_probe(sc: &mut Screen, lines: &[String]) {
    let bw = sc.base_width();
    let line_h = 34.0;
    let h = 28.0 + line_h * lines.len() as f32;
    let top = 1080.0 - 48.0 - h;
    sc.rect(48.0, top, bw - 96.0, h, Color([0, 0, 0, 200]));
    for (i, line) in lines.iter().enumerate() {
        let (font, color) = match i {
            0 => (MEDIUM, WHITE),
            _ if line.starts_with("Ошибка") => (REGULAR, ERROR),
            _ => (REGULAR, SECONDARY),
        };
        sc.label(font, 23.0, 72.0, top + 40.0 + line_h * i as f32, line, color, bw - 144.0);
    }
}

fn button_code(app: &App, b: Button) -> Option<String> {
    app.seen.find(b).map(|k| match k.scancode {
        crate::input::SC_POINTER_CLICK => "щелчок колесом".to_owned(),
        _ => format!("{} · {:#x}", k.scancode, k.keycode),
    })
}

pub fn draw(sc: &mut Screen, app: &App, view: &View, now: f64, cursor_px: Option<(f32, f32)>) {
    match app.top() {
        Page::Browse | Page::Auth | Page::Item | Page::Seasons | Page::Player => {}
        Page::Probe => draw_probe(sc, app, view, now),
        Page::Diagnostics => draw_diagnostics(sc, app, view, now),
        Page::Report(report) => draw_report(sc, report),
    }
    draw_test_banner(sc, view);
    if *app.top() != Page::Probe {
        return;
    }
    if let Some((cx, cy)) = cursor_px {
        // Pointer marker in pixels: a ring with a dot, drawn on top.
        let r = (14.0 * sc.s).round();
        let t = (3.0 * sc.s).max(2.0).round();
        let color = if app.cursor_visible == Some(false) { MUTED } else { RED };
        sc.gfx.frame((cx - r).round(), (cy - r).round(), 2.0 * r, 2.0 * r, t, color);
        sc.gfx.rect((cx - t).round(), (cy - t).round(), 2.0 * t, 2.0 * t, WHITE);
    }
}

/// Test builds are marked on every screen so they cannot pass for a release.
pub fn draw_test_banner(sc: &mut Screen, view: &View) {
    if let Some(banner) = &view.test_banner {
        let bw = sc.base_width();
        sc.rect(0.0, 0.0, bw, 30.0, REMOTE_YELLOW);
        sc.label(MEDIUM, 20.0, 48.0, 22.0, banner, BG, bw - 96.0);
    }
}

fn draw_probe(sc: &mut Screen, app: &App, view: &View, now: f64) {
    let bw = sc.base_width();
    let margin = 48.0;
    let gap = 52.0;
    let left_w = ((bw - 2.0 * margin - gap) * 0.485).floor();
    let right_x = margin + left_w + gap;
    let right_w = bw - margin - right_x;

    draw_header(sc, app, view, now, bw, margin, &view.title);

    // Left column: remote buttons.
    sc.label(MEDIUM, 19.0, margin, 160.0, "КНОПКИ ПУЛЬТА", MUTED, left_w);
    sc.label(
        REGULAR,
        21.0,
        margin,
        192.0,
        "Нажмите по очереди все кнопки пульта, затем сфотографируйте экран.",
        SECONDARY,
        left_w,
    );
    draw_color_buttons(sc, app, now, margin, 212.0, left_w);
    draw_dpad(sc, app, now, margin, 304.0);
    draw_side_boxes(sc, app, now, margin + 456.0, 304.0, left_w - 456.0);
    draw_seen_keys(sc, app, margin, 548.0, left_w);

    // Right column: system facts and the event log.
    sc.label(MEDIUM, 19.0, right_x, 160.0, "СИСТЕМА", MUTED, right_w);
    let mut y = 190.0;
    for (i, line) in view.system.iter().enumerate() {
        let color = if i == 0 { WHITE } else { SECONDARY };
        sc.label(REGULAR, 18.0, right_x, y, line, color, right_w);
        y += 25.0;
    }
    y += 16.0;
    let header = format!("СОБЫТИЯ · всего {}", app.log.total);
    sc.label(MEDIUM, 19.0, right_x, y, &header, MUTED, right_w);
    y += 30.0;
    for line in app.log.lines.iter().rev() {
        if y > 935.0 {
            break;
        }
        let repeats = if line.repeats > 1 { format!(" ×{}", line.repeats) } else { String::new() };
        let text = format!("{:>7.2}  {}{}", line.time, line.text, repeats);
        sc.label(REGULAR, 18.0, right_x, y, &text, SECONDARY, right_w);
        y += 25.0;
    }

    // Footer.
    sc.label(
        REGULAR,
        19.0,
        margin,
        1050.0,
        "Back — к диагностике · удерживайте OK 3 с — запасной выход",
        MUTED,
        left_w,
    );
    let combo = format!("Диагностика и отчёт: {DIAGNOSTICS_COMBO_TEXT}");
    sc.label_right(REGULAR, 19.0, bw - margin, 1050.0, &combo, SECONDARY);

    draw_banners(sc, app, now, bw);
}

#[allow(clippy::too_many_arguments)]
fn draw_header(sc: &mut Screen, app: &App, view: &View, now: f64, bw: f32, margin: f32, title: &str) {
    sc.rect(margin, 36.0, 8.0, 56.0, RED);
    sc.label(MEDIUM, 40.0, margin + 24.0, 80.0, title, WHITE, bw * 0.5);
    sc.label_right(REGULAR, 21.0, bw - margin, 60.0, &view.meta, SECONDARY);

    let expected = app.stats.presented_ms().unwrap_or(1000.0 / view.refresh_hz.clamp(1.0, 60.0));
    let perf = match (app.stats.frame_ms(now, 2.0), app.stats.presented_hz()) {
        (Some((avg, max)), Some(hz)) => format!(
            "{:.0} кадр/с из {hz:.0} · кадр {:.1} мс (макс. {:.1}) · пропусков: {} за 10 с, {} всего",
            app.stats.fps(now),
            avg,
            max,
            app.stats.long_recent(),
            app.stats.long_frames
        ),
        (Some((avg, max)), None) => format!(
            "{:.0} кадр/с · кадр {:.1} мс (макс. {:.1}) · измеряю частоту показа…",
            app.stats.fps(now),
            avg,
            max
        ),
        (None, _) => "измеряю частоту кадров…".to_owned(),
    };
    let smooth =
        app.stats.long_recent() == 0 && app.stats.frame_ms(now, 2.0).is_some_and(|(avg, _)| avg < expected * 1.2);
    sc.label_right(REGULAR, 21.0, bw - margin, 90.0, &perf, if smooth { GOOD } else { SECONDARY });

    // A block sweeping at constant speed: dropped frames show as jumps.
    let track_y = 112.0;
    let track_w = bw - 2.0 * margin;
    sc.rect(margin, track_y, track_w, 6.0, TRACK);
    let phase = (now / 2.0).fract();
    let tri = if phase < 0.5 { phase * 2.0 } else { 2.0 - phase * 2.0 } as f32;
    sc.rect(margin + (track_w - 160.0) * tri, track_y, 160.0, 6.0, RED);
}

fn draw_color_buttons(sc: &mut Screen, app: &App, now: f64, x0: f32, y: f32, width: f32) {
    let colors = [REMOTE_RED, REMOTE_GREEN, REMOTE_YELLOW, REMOTE_BLUE];
    let cw = ((width - 3.0 * 16.0) / 4.0).floor();
    for (i, (&b, &color)) in Button::COLORS.iter().zip(colors.iter()).enumerate() {
        let x = x0 + i as f32 * (cw + 16.0);
        let code = button_code(app, b);
        let fill = if code.is_some() { color } else { color.with_alpha(70) };
        sc.rect(x, y, cw, 76.0, fill);
        let flash = app.flash(b, now);
        if flash > 0.0 {
            sc.frame(x - 4.0, y - 4.0, cw + 8.0, 84.0, 3.0, WHITE.with_alpha((255.0 * flash) as u8));
        }
        sc.label(MEDIUM, 24.0, x + 14.0, y + 34.0, b.label(), WHITE, cw - 20.0);
        let (line, c) = match code {
            Some(code) => (code, WHITE),
            None => ("не нажата".to_owned(), WHITE.with_alpha(170)),
        };
        sc.label(REGULAR, 17.0, x + 14.0, y + 62.0, &line, c, cw - 20.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn key_cell(sc: &mut Screen, app: &App, now: f64, b: Button, x: f32, y: f32, w: f32, h: f32, title: &str) {
    let code = button_code(app, b);
    sc.rect(x, y, w, h, if code.is_some() { PANEL_SEEN } else { PANEL });
    let flash = app.flash(b, now);
    if flash > 0.0 {
        sc.rect(x, y, w, h, RED.with_alpha((200.0 * flash) as u8));
    }
    if app.held.contains(&b) {
        sc.frame(x, y, w, h, 3.0, RED);
    }
    sc.label(MEDIUM, 22.0, x + 12.0, y + 28.0, title, WHITE, w - 20.0);
    let (line, c) = match code {
        Some(code) => (code, SECONDARY),
        None => ("не нажата".to_owned(), MUTED),
    };
    sc.label(REGULAR, 16.0, x + 12.0, y + 52.0, &line, c, w - 20.0);
}

fn draw_dpad(sc: &mut Screen, app: &App, now: f64, x0: f32, y0: f32) {
    let (w, h, g) = (140.0, 62.0, 8.0);
    let cells = [
        (Button::Up, 1.0, 0.0, "Up"),
        (Button::Left, 0.0, 1.0, "Left"),
        (Button::Ok, 1.0, 1.0, "OK"),
        (Button::Right, 2.0, 1.0, "Right"),
        (Button::Down, 1.0, 2.0, "Down"),
    ];
    for (b, col, row, title) in cells {
        key_cell(sc, app, now, b, x0 + col * (w + g), y0 + row * (h + g), w, h, title);
    }
}

fn draw_side_boxes(sc: &mut Screen, app: &App, now: f64, x: f32, y0: f32, w: f32) {
    key_cell(sc, app, now, Button::Back, x, y0, w, 62.0, "Back");
    if app.back.is_armed(now) {
        sc.frame(x, y0, w, 62.0, 3.0, RED);
    }
    key_cell(sc, app, now, Button::Exit, x, y0 + 70.0, w, 62.0, "Exit");

    let y = y0 + 140.0;
    sc.rect(x, y, w, 62.0, PANEL);
    let pos = match app.cursor {
        Some((cx, cy)) => format!("Курсор: {cx}, {cy}"),
        None => "Курсор: не было движения".to_owned(),
    };
    sc.label(MEDIUM, 20.0, x + 12.0, y + 27.0, &pos, WHITE, w - 20.0);
    let visible = match app.cursor_visible {
        Some(true) => "виден",
        Some(false) => "скрыт",
        None => "—",
    };
    let details = format!("{visible} · движений {} · колесо {}", app.motion_events, app.wheel.1);
    sc.label(REGULAR, 16.0, x + 12.0, y + 52.0, &details, SECONDARY, w - 20.0);
}

fn draw_seen_keys(sc: &mut Screen, app: &App, x0: f32, y0: f32, width: f32) {
    let header = format!("ВСЕ НАЖАТЫЕ КНОПКИ · {}", app.seen.keys.len());
    sc.label(MEDIUM, 19.0, x0, y0, &header, MUTED, width);
    let col_w = ((width - 24.0) / 2.0).floor();
    let rows = 14usize;
    for (i, key) in app.seen.keys.iter().take(rows * 2).enumerate() {
        let x = x0 + (i / rows) as f32 * (col_w + 24.0);
        let y = y0 + 32.0 + (i % rows) as f32 * 26.0;
        let mut text = format!("{} ×{}", key.label, key.presses);
        if key.releases == 0 {
            text.push_str(" · без отпускания");
        }
        sc.label(REGULAR, 18.0, x, y, &text, SECONDARY, col_w);
    }
    if app.seen.keys.is_empty() {
        sc.label(REGULAR, 18.0, x0, y0 + 32.0, "Пока ни одной.", MUTED, width);
    }
}

fn draw_banners(sc: &mut Screen, app: &App, now: f64, bw: f32) {
    let (w, h) = (860.0, 66.0);
    let (x, y) = (((bw - w) / 2.0).floor(), 950.0);
    if let Some(p) = app.hold.progress(now) {
        sc.rect(x, y, w, h, PANEL_SEEN);
        sc.rect(x, y, w * p, h, RED);
        let left = (HOLD_EXIT * (1.0 - p as f64)).max(0.0);
        let text = format!("Удерживайте OK — выход через {left:.1} с");
        sc.label_center(MEDIUM, 26.0, bw / 2.0, y + 43.0, &text, WHITE);
    } else if app.back.is_armed(now) {
        sc.rect(x, y, w, h, RED);
        sc.label_center(MEDIUM, 26.0, bw / 2.0, y + 43.0, "Нажмите Back ещё раз, чтобы выйти", WHITE);
    }
}

fn journal_color(kind: &str) -> Color {
    match kind {
        "panic" | "fatal" | "error" => ERROR,
        "warn" => REMOTE_YELLOW,
        "key" => WHITE,
        _ => SECONDARY,
    }
}

fn draw_diagnostics(sc: &mut Screen, app: &App, view: &View, now: f64) {
    let bw = sc.base_width();
    let margin = 48.0;
    let gap = 52.0;
    let left_w = ((bw - 2.0 * margin - gap) * 0.46).floor();
    let right_x = margin + left_w + gap;
    let right_w = bw - margin - right_x;
    draw_header(sc, app, view, now, bw, margin, "Диагностика");

    let mut y = 160.0;
    let block = |sc: &mut Screen, title: &str, lines: &[(String, Color)], y: &mut f32| {
        sc.label(MEDIUM, 19.0, margin, *y, title, MUTED, left_w);
        *y += 34.0;
        for (line, color) in lines {
            sc.label(REGULAR, 22.0, margin, *y, line, *color, left_w);
            *y += 31.0;
        }
        *y += 18.0;
    };
    let perf = match app.stats.frame_ms(now, 2.0) {
        Some((avg, max)) => {
            format!("{:.0} кадр/с · кадр {avg:.1} мс, худший за 2 с {max:.1} мс", app.stats.fps(now))
        }
        None => "измеряю…".to_owned(),
    };
    let work = match app.stats.work_ms(now, 2.0) {
        Some((avg, max)) => format!("Работа приложения: {avg:.1} мс за кадр, худшая за 2 с {max:.1} мс"),
        None => "Работа приложения: измеряю…".to_owned(),
    };
    let now_lines = [
        (perf, WHITE),
        (work, WHITE),
        (
            format!(
                "Пропущено кадров: {} за 10 с · {} всего (от ТВ {}) · кадров {}",
                app.stats.long_recent(),
                app.stats.long_frames,
                app.stats.held_frames,
                view.frames
            ),
            WHITE,
        ),
        (
            format!(
                "Память текстур: {:.1} МБ · атлас знаков: {} из {} строк{} · работает {}",
                view.texture_bytes as f64 / (1024.0 * 1024.0),
                view.atlas.0,
                crate::gfx::ATLAS_H,
                if view.atlas.1 { ", переполнен" } else { "" },
                uptime_text(now)
            ),
            if view.atlas.1 { ERROR } else { SECONDARY },
        ),
    ];
    block(sc, "СЕЙЧАС", &now_lines, &mut y);
    let image_lines: Vec<(String, Color)> = view.images.iter().map(|l| (l.clone(), SECONDARY)).collect();
    block(sc, "ПОСТЕРЫ", &image_lines, &mut y);
    let device_lines = [(view.device.clone(), SECONDARY), (view.display.clone(), SECONDARY)];
    block(sc, "УСТРОЙСТВО", &device_lines, &mut y);
    let previous = app.journal.previous.describe();
    let previous_color =
        if previous.starts_with("CRASHED") || previous.starts_with("did not") { ERROR } else { SECONDARY };
    let app_lines = [
        (view.meta.clone(), SECONDARY),
        (format!("Журнал: {}", view.journal_place), SECONDARY),
        (format!("Прошлый запуск: {previous}"), previous_color),
    ];
    block(sc, "ПРИЛОЖЕНИЕ", &app_lines, &mut y);

    // Buttons, one under another; Up and Down move the focus, OK presses.
    let hud = if app.hud {
        "Счётчик кадров: включён"
    } else {
        "Счётчик кадров: выключен"
    };
    let labels = [(DIAG_REPORT, "Отправить отчёт"), (DIAG_HUD, hud), (DIAG_PROBE, "Пульт и система")];
    let (bx, bwid, bh, gap) = (margin, 440.0, 58.0, 14.0);
    let top = 764.0;
    for (i, label) in labels {
        let by = top + i as f32 * (bh + gap);
        let focused = app.diag_focus == i;
        sc.rect(bx, by, bwid, bh, if focused { RED } else { PANEL_SEEN });
        if focused {
            sc.frame(bx - 5.0, by - 5.0, bwid + 10.0, bh + 10.0, 3.0, WHITE);
        }
        sc.label_center(MEDIUM, 24.0, bx + bwid / 2.0, by + 38.0, label, WHITE);
    }
    let note = match app.diag_focus {
        DIAG_HUD => "Счётчик кадров показывается поверх главной и каталогов.",
        DIAG_PROBE => "Коды кнопок пульта, курсор и сведения о системе (этап 0).",
        _ => "Сервер для отчётов ещё не настроен: отчёт откроется на экране.",
    };
    sc.label(REGULAR, 19.0, margin, top + DIAG_BUTTONS as f32 * (bh + gap) + 18.0, note, SECONDARY, left_w);

    let header = format!("ЖУРНАЛ · записей {} · новые сверху", app.journal.total);
    sc.label(MEDIUM, 19.0, right_x, 160.0, &header, MUTED, right_w);
    let mut y = 192.0;
    for entry in app.journal.entries().rev() {
        if y > 1004.0 {
            break;
        }
        sc.label(REGULAR, 17.0, right_x, y, &entry.line(), journal_color(entry.kind), right_w);
        y += 24.0;
    }

    sc.label(REGULAR, 19.0, margin, 1050.0, "Up / Down — выбрать · OK — нажать · Back — назад", MUTED, left_w);
}

fn draw_report(sc: &mut Screen, report: &ReportView) {
    let bw = sc.base_width();
    let margin = REPORT_MARGIN;
    sc.rect(margin, 36.0, 8.0, 56.0, RED);
    let title = sc.label(MEDIUM, 40.0, margin + 24.0, 80.0, &format!("Отчёт {}", report.id), WHITE, bw * 0.5);
    let (state, color, hint) = match report.sending {
        Sending::Nowhere => ("", MUTED, " · сфотографируйте каждую страницу"),
        Sending::Going => ("отправляется…", SECONDARY, ""),
        Sending::Sent => ("отправлен, достаточно назвать этот номер", GOOD, ""),
        Sending::Failed => ("не отправился", ERROR, " · сфотографируйте каждую страницу"),
    };
    sc.label(REGULAR, 28.0, margin + 24.0 + title + 28.0, 79.0, state, color, bw * 0.5);
    let total = report.pages.len().max(1);
    let page = report.page.min(total - 1);
    sc.label_right(MEDIUM, 28.0, bw - margin, 78.0, &format!("страница {} из {total}", page + 1), WHITE);
    sc.rect(margin, 112.0, bw - 2.0 * margin, 2.0, TRACK);
    let width = bw - 2.0 * margin;
    let mut y = REPORT_TOP;
    for line in report.pages.get(page).into_iter().flatten() {
        match line.strip_prefix("## ") {
            Some(title) => sc.label(MEDIUM, REPORT_TEXT_PX + 1.0, margin, y, title, WHITE, width),
            None => sc.label(REGULAR, REPORT_TEXT_PX, margin, y, line, SECONDARY, width),
        };
        y += REPORT_LINE;
    }
    sc.label(REGULAR, 19.0, margin, 1050.0, &format!("Left / Right — листать · Back — назад{hint}"), MUTED, width);
}

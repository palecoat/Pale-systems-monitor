#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod gpu;
mod services;

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId,
    Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextStyle, Ui,
    Vec2,
};
use services::{ServiceAction, ServicesState, state_label};
use sysinfo::{ProcessesToUpdate, System};

// ---------------------------------------------------------------------------
// Palette & scale
// ---------------------------------------------------------------------------

const BG: Color32 = Color32::from_rgb(0x19, 0x19, 0x19);
const DIVIDER: Color32 = Color32::from_rgb(0x07, 0x07, 0x07);
const PANEL: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x2e);
const ACTIVE_PILL: Color32 = Color32::from_rgb(0xda, 0xda, 0xda);
const INACTIVE_PILL: Color32 = Color32::from_rgb(0x68, 0x68, 0x68);
const TEXT: Color32 = Color32::from_rgb(0xf2, 0xf2, 0xf2);
const MUTED: Color32 = Color32::from_rgb(0xa8, 0xa8, 0xa8);
const DIM: Color32 = Color32::from_rgb(0x82, 0x82, 0x82);
const ACCENT: Color32 = Color32::from_rgb(0xf2, 0xf2, 0xf2);
const TRACK: Color32 = Color32::from_rgb(0x3b, 0x3b, 0x3b);

const SIDEBAR_W: f32 = 128.0;
const NAV_W: f32 = 103.0;
const CARD_R: u8 = 22;
const RADIUS: u8 = 12;

const HISTORY: usize = 60;
const SAMPLE: Duration = Duration::from_millis(600);

// ---------------------------------------------------------------------------
// Data
// ---------------------------------------------------------------------------

struct Sample {
    cpu: f32,
    gpu: f32,
    ram: f32,
}

struct ProcRow {
    pid: u32,
    name: String,
    cpu: f32,
    mem: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Performance,
    Processes,
    Details,
    Services,
    Settings,
}

impl View {
    const ALL: [View; 5] = [
        View::Performance,
        View::Processes,
        View::Details,
        View::Services,
        View::Settings,
    ];
    fn label(self) -> &'static str {
        match self {
            View::Performance => "PERFORMANCE",
            View::Processes => "PROCESSES",
            View::Details => "DETAILS",
            View::Services => "SERVICES",
            View::Settings => "SETTINGS",
        }
    }
}

struct Settings {
    refresh_secs: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            refresh_secs: 0.6,
        }
    }
}

struct PaleApp {
    system: System,
    gpu: gpu::GpuMonitor,
    view: View,
    cpu: f32,
    gpu_util: f32,
    ram_used: u64,
    ram_total: u64,
    history: Vec<Sample>,
    processes: Vec<ProcRow>,
    proc_filter: String,
    selected_pid: Option<u32>,
    proc_limit: usize,
    services: ServicesState,
    service_filter: String,
    last_sample: Instant,
    refresh_interval: Duration,
    settings: Settings,
    fade: f32,
    pending: Vec<(View, f32)>,
}

impl PaleApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        install_style(&cc.egui_ctx);

        let mut system = System::new_all();
        system.refresh_cpu_usage();
        system.refresh_memory();
        system.refresh_processes(ProcessesToUpdate::All, true);

        let mut app = Self {
            system,
            gpu: gpu::GpuMonitor::new(),
            view: View::Performance,
            cpu: 0.0,
            gpu_util: 0.0,
            ram_used: 0,
            ram_total: 1,
            history: Vec::with_capacity(HISTORY),
            processes: Vec::new(),
            proc_filter: String::new(),
            selected_pid: None,
            proc_limit: 20,
            services: ServicesState::default(),
            service_filter: String::new(),
            last_sample: Instant::now() - Duration::from_secs(5),
            refresh_interval: SAMPLE,
            settings: Settings::default(),
            fade: 1.0,
            pending: Vec::new(),
        };
        app.sample();
        app
    }

    fn sample(&mut self) {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.system.refresh_processes(ProcessesToUpdate::All, true);

        self.cpu = self.system.global_cpu_usage().clamp(0.0, 100.0);
        self.gpu_util = self.gpu.poll().clamp(0.0, 100.0);
        self.ram_used = self.system.used_memory();
        self.ram_total = self.system.total_memory().max(1);

        if self.history.len() == HISTORY {
            self.history.remove(0);
        }
        self.history.push(Sample {
            cpu: self.cpu,
            gpu: self.gpu_util,
            ram: self.ram_fraction() * 100.0,
        });

        let mut rows: Vec<ProcRow> = self
            .system
            .processes()
            .iter()
            .map(|(pid, p)| ProcRow {
                pid: pid.as_u32(),
                name: p.name().to_string_lossy().into_owned(),
                cpu: p.cpu_usage(),
                mem: p.memory(),
            })
            .collect();
        rows.sort_by(|a, b| {
            b.cpu
                .partial_cmp(&a.cpu)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.mem.cmp(&a.mem))
        });
        self.processes = rows;
    }

    /// A fully populated app with no OS probes, for headless rendering tests.
    #[cfg(test)]
    fn for_test(view: View) -> Self {
        let mut app = Self {
            system: System::new(),
            gpu: gpu::GpuMonitor::new(),
            view,
            cpu: 42.0,
            gpu_util: 18.0,
            ram_used: 8 * 1024 * 1024 * 1024,
            ram_total: 16 * 1024 * 1024 * 1024,
            history: (0..30)
                .map(|i| Sample {
                    cpu: 35.0 + (i as f32 * 0.7).sin() * 12.0,
                    gpu: 20.0 + (i as f32 * 0.4).cos() * 8.0,
                    ram: 50.0,
                })
                .collect(),
            processes: vec![
                ProcRow { pid: 4, name: "System".into(), cpu: 0.2, mem: 64 * 1024 },
                ProcRow { pid: 412, name: "explorer.exe".into(), cpu: 1.5, mem: 96 * 1024 * 1024 },
                ProcRow { pid: 900, name: "pale.exe".into(), cpu: 12.0, mem: 24 * 1024 * 1024 },
            ],
            proc_filter: String::new(),
            selected_pid: Some(900),
            proc_limit: 20,
            services: ServicesState::default(),
            service_filter: String::new(),
            last_sample: Instant::now(),
            refresh_interval: Duration::from_secs(3600),
            settings: Settings::default(),
            fade: 1.0,
            pending: Vec::new(),
        };
        app.services.services = vec![
            services::ServiceInfo { name: "Spooler".into(), state: "RUNNING".into(), pid: 1200 },
            services::ServiceInfo { name: "W32Time".into(), state: "STOPPED".into(), pid: 0 },
        ];
        app.gpu.available = true;
        app
    }

    fn ram_fraction(&self) -> f32 {
        (self.ram_used as f32 / self.ram_total as f32).clamp(0.0, 1.0)
    }

    fn select_view(&mut self, view: View) {
        if self.view != view {
            self.pending.push((view, 1.0));
            if self.view == View::Services {
                self.services.request_refresh();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Fonts & style
// ---------------------------------------------------------------------------

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // Segoe UI gives the calm, native Windows feel; egui's bundled fonts stay
    // as fallback for glyphs Segoe doesn't carry.
    for (name, path) in [
        ("segoe", r"C:\Windows\Fonts\segoeui.ttf"),
        ("segoe-semibold", r"C:\Windows\Fonts\seguisb.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), std::sync::Arc::new(FontData::from_owned(bytes)));
        }
    }
    if fonts.font_data.contains_key("segoe") {
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe".to_owned());
        if fonts.font_data.contains_key("segoe-semibold") {
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "segoe-semibold".to_owned());
        }
    }
    ctx.set_fonts(fonts);
}

fn install_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(22.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(12.5, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(11.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
        ]
        .into();
        style.visuals.dark_mode = true;
        style.visuals.panel_fill = BG;
        style.visuals.window_fill = BG;
        style.visuals.extreme_bg_color = BG;
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.widgets.noninteractive.bg_fill = BG;
        style.visuals.widgets.inactive.bg_fill = INACTIVE_PILL;
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x3a, 0x3a, 0x3a);
        style.visuals.widgets.active.bg_fill = Color32::from_rgb(0x45, 0x45, 0x45);
        style.visuals.selection.bg_fill = INACTIVE_PILL;
        style.visuals.selection.stroke = Stroke::new(1.0, TEXT);
        // Text-edit selections use `text_cursor`/`selection.bg_fill`; keep the
        // focus ring and text caret gray so no blue leaks into the palette.
        style.visuals.text_cursor.stroke = Stroke::new(2.0, TEXT);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, MUTED);
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, TRACK);
        style.visuals.extreme_bg_color = BG;
        style.visuals.hyperlink_color = TEXT;
        style.visuals.warn_fg_color = TEXT;
        style.visuals.error_fg_color = TEXT;
        style.spacing.item_spacing = Vec2::new(8.0, 8.0);
        style.spacing.button_padding = Vec2::new(12.0, 7.0);
    });
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        style.visuals.panel_fill = BG;
        style.visuals.window_fill = BG;
    });
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn bytes_human(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{v:.0} {}", UNITS[u])
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

fn uptime_human(secs: u64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3_600;
    let m = (secs % 3_600) / 60;
    if d > 0 {
        format!("{d}d {h}h")
    } else {
        format!("{h}h {m}m")
    }
}

fn nav_button(ui: &mut Ui, view: View, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(NAV_W, 54.0), Sense::click());
    let fill = if active {
        ACTIVE_PILL
    } else if resp.hovered() {
        Color32::from_rgb(0x7c, 0x7c, 0x7c)
    } else {
        INACTIVE_PILL
    };
    let text_color = if active {
        Color32::from_rgb(0x1a, 0x1a, 0x1a)
    } else {
        TEXT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(27), fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        view.label(),
        FontId::new(12.0, FontFamily::Proportional),
        text_color,
    );
    if resp.hovered() || resp.has_focus() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(29),
            Stroke::new(1.5, ACCENT),
            StrokeKind::Outside,
        );
    }
    resp
}

fn arc_points(center: Pos2, radius: f32, start: f32, sweep: f32, steps: usize) -> Vec<Pos2> {
    (0..=steps)
        .map(|i| {
            let a = start + sweep * (i as f32 / steps as f32);
            Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect()
}

fn draw_gauge(ui: &mut Ui, rect: Rect, fraction: f32, value_text: &str, label: &str) {
    let painter = ui.painter();
    let radius = rect.width().min(rect.height()) * 0.5 - 6.0;
    let center = rect.center();
    let start = std::f32::consts::PI * 0.75;
    let sweep = std::f32::consts::PI * 1.5;
    let bg = Stroke::new(10.0, TRACK);
    painter.add(egui::Shape::line(arc_points(center, radius, start, sweep, 48), bg));
    let frac = fraction.clamp(0.0, 1.0);
    if frac > 0.002 {
        painter.add(egui::Shape::line(
            arc_points(center, radius, start, sweep * frac, 48),
            Stroke::new(10.0, ACCENT),
        ));
    }
    painter.text(
        center + Vec2::new(0.0, -8.0),
        Align2::CENTER_CENTER,
        value_text,
        FontId::new(30.0, FontFamily::Proportional),
        TEXT,
    );
    painter.text(
        center + Vec2::new(0.0, 20.0),
        Align2::CENTER_CENTER,
        label,
        FontId::new(11.0, FontFamily::Proportional),
        MUTED,
    );
}

fn draw_graph(ui: &mut Ui, rect: Rect, history: &[Sample], pick: fn(&Sample) -> f32, max: f32) {
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(RADIUS), Color32::from_rgb(0x23, 0x23, 0x23));
    // faint baseline for orientation
    painter.line_segment(
        [
            Pos2::new(rect.left() + 10.0, rect.bottom() - 10.0),
            Pos2::new(rect.right() - 10.0, rect.bottom() - 10.0),
        ],
        Stroke::new(1.0, Color32::from_rgb(0x33, 0x33, 0x33)),
    );
    if history.len() < 2 {
        return;
    }
    let n = history.len();
    let font = FontId::new(10.5, FontFamily::Proportional);
    let top = rect.top() + 12.0;
    let bottom = rect.bottom() - 12.0;
    let left = rect.left() + 6.0;
    let right = rect.right() - 6.0;
    let points: Vec<Pos2> = history
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let x = left + (right - left) * (i as f32 / (n - 1) as f32);
            let v = (pick(s) / max).clamp(0.0, 1.0);
            let y = bottom - (bottom - top) * v;
            Pos2::new(x, y)
        })
        .collect();
    // Soft fill under the line. The area polygon is not convex, so fan it with
    // a triangle strip between the curve and the baseline instead of the convex
    // hull (which connected every point back to the first one).
    let fill_color = Color32::from_rgba_unmultiplied(0xf2, 0xf2, 0xf2, 30);
    let mut mesh = eframe::epaint::Mesh::default();
    for (i, point) in points.iter().enumerate() {
        let top_idx = mesh.vertices.len() as u32;
        mesh.colored_vertex(*point, fill_color);
        mesh.colored_vertex(Pos2::new(point.x, bottom), fill_color);
        if i > 0 {
            let prev = top_idx - 2;
            mesh.add_triangle(prev, top_idx + 1, top_idx);
            mesh.add_triangle(prev, prev + 1, top_idx + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
    painter.add(egui::Shape::line(points, Stroke::new(1.8, ACCENT)));
    let latest = history.last().map(|s| pick(s)).unwrap_or(0.0);
    painter.text(
        rect.right_top() + Vec2::new(-10.0, 8.0),
        Align2::RIGHT_TOP,
        format!("{latest:.0}%"),
        font,
        MUTED,
    );
}

fn section_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(MUTED));
    ui.add_space(2.0);
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

impl PaleApp {
    fn draw(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // Fill the whole window with BG first so no strip at the top (above
        // the content) can show a different color.
        ui.painter().rect_filled(ui.clip_rect(), 0, BG);

        // --- housekeeping -------------------------------------------------
        let now = Instant::now();
        if now.duration_since(self.last_sample) >= self.refresh_interval {
            self.last_sample = now;
            self.sample();
        }
        if self.view == View::Services {
            services::maybe_refresh(&mut self.services, Duration::from_secs(5));
        }
        let _ = self.services.poll();

        // view cross-fade
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        if !self.pending.is_empty() {
            let done = {
                let (_, alpha) = self.pending.last_mut().unwrap();
                *alpha -= dt * 8.0;
                *alpha <= 0.0
            };
            if done {
                if let Some((next, _)) = self.pending.pop() {
                    self.view = next;
                    self.fade = 1.0;
                }
                if self.pending.is_empty() {
                    self.fade = 1.0;
                }
            } else if let Some((_, alpha)) = self.pending.last() {
                self.fade = *alpha;
            }
        } else {
            self.fade = (self.fade + dt * 5.0).min(1.0);
        }
        // --- sidebar ------------------------------------------------------
        egui::Panel::left("sidebar")
            .exact_size(SIDEBAR_W)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(BG)
                    .inner_margin(Margin {
                        left: 12,
                        right: 13,
                        top: 24,
                        bottom: 10,
                    }),
            )
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 16.0);
                for view in View::ALL {
                    let active = self.view == view && self.pending.is_empty();
                    if nav_button(ui, view, active).clicked() {
                        self.select_view(view);
                    }
                }
            });

        // 7px divider, matching the reference
        let divider_rect = ui.available_rect_before_wrap();
        // Paint the divider full-height first, then cover the narrow strip that
        // the central panel's own margin (`left: 25`) leaves uncovered, using
        // the central panel frame's `outer_margin` instead of `add_space`,
        // which used to push the panel down 7px and expose a dark corner.
        let divider_left = divider_rect.left();
        let divider_top = divider_rect.top();
        let divider_h = divider_rect.height();
        ui.painter().rect_filled(
            Rect::from_min_size(Pos2::new(divider_left, divider_top), Vec2::new(7.0, divider_h)),
            0,
            DIVIDER,
        );

        // --- content ------------------------------------------------------
        let fade = self.fade.clamp(0.0, 1.0);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(BG)
                    .outer_margin(Margin {
                        left: 7,
                        right: 0,
                        top: 0,
                        bottom: 0,
                    })
                    .inner_margin(Margin {
                        left: 18,
                        right: 18,
                        top: 0,
                        bottom: 10,
                    }),
            )
            .show(ui, |ui| {
                ui.multiply_opacity(fade);
                match self.view {
                    View::Performance => self.view_performance(ui),
                    View::Processes => self.view_processes(ui),
                    View::Details => self.view_details(ui),
                    View::Services => self.view_services(ui),
                    View::Settings => self.view_settings(ui),
                }
            });

        if !self.pending.is_empty() {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }
}

impl eframe::App for PaleApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Frame rate might be high, so this is rarely visible — but wherever
        // no panel covers the screen (e.g. above the panels), eframe would
        // otherwise clear to its default dark rgba(12,12,12,180), showing as
        // a black strip at the top. Match the app background instead.
        BG.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }
}

impl PaleApp {
    fn view_performance(&mut self, ui: &mut Ui) {
        ui.add_space(16.0);
        let avail = ui.available_size();
        ui.horizontal(|ui| {
            // three cards, equal width
            let gap = 14.0;
            let card_w = ((avail.x - gap * 2.0) / 3.0).floor();
            let card_h = (avail.y - 4.0).floor().max(200.0);

            performance_card(ui, card_w, card_h, "CPU", |ui, graph, gauge| {
                draw_graph(ui, graph, &self.history, |s| s.cpu, 100.0);
                draw_gauge(ui, gauge, self.cpu / 100.0, &format!("{:.0}%", self.cpu), "utilization");
            });
            ui.add_space(gap);
            performance_card(ui, card_w, card_h, "GPU", |ui, graph, gauge| {
                draw_graph(ui, graph, &self.history, |s| s.gpu, 100.0);
                draw_gauge(ui, gauge, self.gpu_util / 100.0, &format!("{:.0}%", self.gpu_util), "utilization");
            });
            ui.add_space(gap);
            performance_card(ui, card_w, card_h, "RAM", |ui, graph, gauge| {
                draw_graph(ui, graph, &self.history, |s| s.ram, 100.0);
                draw_gauge(
                    ui,
                    gauge,
                    self.ram_fraction(),
                    &bytes_human(self.ram_used),
                    &format!("of {}", bytes_human(self.ram_total)),
                );
            });
        });
    }

    fn view_processes(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            section_title(ui, "PROCESSES");
        });
        ui.add_space(4.0);
        // Paint the counter against the content's right edge directly: a
        // right_to_left child inside horizontal() overflowed past the
        // window's right side, printing the label off-screen.
        let counter = format!("{} running", self.processes.len());
        ui.scope(|ui| {
            let right = ui.available_rect_before_wrap().right();
            let search = egui::TextEdit::singleline(&mut self.proc_filter)
                .hint_text("Filter by name")
                .desired_width(260.0);
            ui.horizontal(|ui| {
                ui.set_min_width((right - ui.min_rect().left()).max(0.0));
                ui.add(search).accessible_name("Filter processes by name");
            });
            let y = ui.cursor().center().y;
            ui.painter().text(
                Pos2::new(right, y),
                Align2::RIGHT_CENTER,
                counter,
                FontId::new(13.5, FontFamily::Proportional),
                MUTED,
            );
        });
        ui.add_space(2.0);
        header_row(ui, &["NAME", "PID", "CPU %", "MEMORY"]);

        let limit = self.proc_limit;
        let filter = self.proc_filter.trim().to_lowercase();
        let rows: Vec<(u32, String, f32, u64)> = self
            .processes
            .iter()
            .filter(|p| filter.is_empty() || p.name.to_lowercase().contains(&filter))
            .take(limit)
            .map(|p| (p.pid, p.name.clone(), p.cpu, p.mem))
            .collect();

        let mut clicked: Option<u32> = None;
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (pid, name, cpu, mem) in &rows {
                let selected = self.selected_pid == Some(*pid);
                if data_row(ui, name, *pid, *cpu, *mem, selected) {
                    clicked = Some(*pid);
                }
            }
            if rows.is_empty() {
                empty_state(ui, "No matching processes", "Try a different filter, or clear it to see everything.");
            }
            if rows.len() == limit && self.processes.len() > limit {
                ui.add_space(6.0);
                if ui
                    .add(secondary_button("Show more processes"))
                    .clicked()
                {
                    self.proc_limit = (self.proc_limit + 30).min(self.processes.len().max(20));
                }
            }
        });
        if let Some(pid) = clicked {
            self.selected_pid = if self.selected_pid == Some(pid) { None } else { Some(pid) };
        }

        if let Some(pid) = self.selected_pid {
            if let Some(row) = self.processes.iter().find(|p| p.pid == pid) {
                resizable_panel(ui, &row.name, |ui| {
                    kv(ui, "PID", &row.pid.to_string());
                    kv(ui, "CPU", &format!("{:.1}%", row.cpu));
                    kv(ui, "Memory", &bytes_human(row.mem));
                    kv(ui, "Executable", &self
                        .system
                        .process(sysinfo::Pid::from_u32(row.pid))
                        .and_then(|p| p.exe().map(|e| e.display().to_string()))
                        .unwrap_or_else(|| "—".into()));
                });
            }
        }
    }

    fn view_details(&mut self, ui: &mut Ui) {
        let os = System::name().unwrap_or_else(|| "Windows".into());
        let kernel = System::kernel_version().unwrap_or_default();
        let host = System::host_name().unwrap_or_default();
        let uptime = uptime_human(System::uptime());
        let cpu_brand = self
            .system
            .cpus()
            .first()
            .map(|c| c.brand().to_string())
            .unwrap_or_else(|| "—".into());
        let cores = self.system.cpus().len();
        let freq = self
            .system
            .cpus()
            .first()
            .map(|c| c.frequency())
            .unwrap_or(0);

        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            section_title(ui, "SYSTEM");
            ui.add_space(2.0);
            details_group(ui, "MACHINE", |ui| {
                kv(ui, "Host", &host);
                kv(ui, "Operating system", &format!("{os}  ·  {kernel}"));
                kv(ui, "Uptime", &uptime);
            });
            ui.add_space(10.0);
            details_group(ui, "PROCESSOR", |ui| {
                kv(ui, "Model", &cpu_brand);
                kv(ui, "Logical cores", &cores.to_string());
                kv(ui, "Base frequency", &format!("{:.2} GHz", freq as f64 / 1000.0));
                kv(ui, "Current load", &format!("{:.0}%", self.cpu));
            });
            ui.add_space(10.0);
            details_group(ui, "MEMORY", |ui| {
                kv(ui, "Total", &bytes_human(self.ram_total));
                kv(ui, "In use", &bytes_human(self.ram_used));
                kv(ui, "Available", &bytes_human(self.ram_total.saturating_sub(self.ram_used)));
            });
            ui.add_space(10.0);
            details_group(ui, "GRAPHICS", |ui| {
                kv(ui, "Utilization", &format!("{:.0}%", self.gpu_util));
                kv(
                    ui,
                    "Source",
                    if self.gpu.available {
                        "Windows GPU Engine counters"
                    } else {
                        "Unavailable on this system"
                    },
                );
            });
        });
    }

    fn view_services(&mut self, ui: &mut Ui) {
        let (total, running, stopped) = self.services.counts();
        let mut start: Option<(ServiceAction, String)> = None;

        ui.horizontal(|ui| {
            section_title(ui, "SERVICES");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(secondary_button("Refresh")).clicked() {
                    self.services.request_refresh();
                }
            });
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let search = egui::TextEdit::singleline(&mut self.service_filter)
                .hint_text("Filter by name")
                .desired_width(260.0);
            ui.add(search).accessible_name("Filter services by name");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{total} services · {running} running · {stopped} stopped")).color(MUTED));
            });
        });
        if let Some(note) = &self.services.notice {
            ui.label(RichText::new(note.clone()).color(ACCENT));
        }
        if let Some(err) = &self.services.error {
            ui.label(RichText::new(format!("Couldn't list services: {err}")).color(TEXT));
        }
        if self.services.loading && self.services.services.is_empty() {
            ui.add_space(12.0);
            ui.label(RichText::new("Reading services…").color(MUTED));
            return;
        }
        ui.add_space(2.0);
        header_row(ui, &["SERVICE", "PID", "STATE", ""]);

        let filter = self.service_filter.trim().to_lowercase();
        let rows: Vec<(String, u32, String)> = self
            .services
            .services
            .iter()
            .filter(|s| filter.is_empty() || s.name.to_lowercase().contains(&filter))
            .map(|s| (s.name.clone(), s.pid, s.state.clone()))
            .collect();
        let busy = self.services.is_busy();
        let pending_action = self.services.pending.clone();
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (name, pid, state) in &rows {
                if service_row(ui, name, *pid, state, busy, &pending_action) {
                    let action = if state.as_str() == "RUNNING" {
                        ServiceAction::Stop
                    } else {
                        ServiceAction::Start
                    };
                    start = Some((action, name.clone()));
                }
            }
            if rows.is_empty() && !self.services.services.is_empty() {
                empty_state(ui, "No matching services", "Try a different filter.");
            }
        });
        if let Some((action, name)) = start {
            self.services.request_action(action, &name);
        }
    }

    fn view_settings(&mut self, ui: &mut Ui) {
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            section_title(ui, "SETTINGS");
            ui.add_space(2.0);
            details_group(ui, "SAMPLING", |ui| {
                ui.label(RichText::new("Refresh interval").color(MUTED));
                let mut ms = self.settings.refresh_secs;
                if ui
                    .add(
                        egui::Slider::new(&mut ms, 0.25..=2.0)
                            .text("Refresh interval")
                            .custom_formatter(|v, _| format!("{v:.2} s")),
                    )
                    .changed()
                {
                    self.settings.refresh_secs = ms;
                    self.refresh_interval = Duration::from_secs_f32(ms);
                }
            });
        });
    }
}

// ---------------------------------------------------------------------------
// Widgets
// ---------------------------------------------------------------------------

fn performance_card(
    ui: &mut Ui,
    w: f32,
    h: f32,
    title: &str,
    add: impl FnOnce(&mut Ui, Rect, Rect),
) {
    let (outer, _) = ui.allocate_exact_size(egui::vec2(w, h), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(outer, CornerRadius::same(CARD_R), PANEL);
    painter.text(
        outer.center_top() + Vec2::new(0.0, 18.0),
        Align2::CENTER_TOP,
        title,
        FontId::new(13.0, FontFamily::Proportional),
        TEXT,
    );
    let inner = Rect::from_min_max(
        outer.min + Vec2::new(20.0, 50.0),
        outer.max - Vec2::new(20.0, 20.0),
    );
    let split = inner.top() + inner.height() * 0.44;
    let graph = Rect::from_min_max(inner.min, Pos2::new(inner.right(), split));
    let gauge_area = Rect::from_min_max(Pos2::new(inner.left(), split), inner.max);
    let gauge_size = gauge_area
        .width()
        .min(gauge_area.height() / 0.78)
        .min(190.0)
        .max(96.0);
    let gauge = Rect::from_center_size(
        Pos2::new(gauge_area.center().x, gauge_area.center().y - gauge_size * 0.06),
        egui::vec2(gauge_size, gauge_size * 0.78),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    add(&mut child, graph, gauge);
}

/// Column layout shared by the table header and data rows so their right edges
/// line up exactly. Fractions of the width; the first column takes the rest.
fn column_edges(table_width: f32) -> [f32; 4] {
    // edges[i] is the right edge of column i, relative to the table's left.
    // The 4 columns are NAME | PID | CPU/MEM/STATE | MEMORY/action.
    let w1 = 0.12 * table_width; // PID
    let w2 = 0.12 * table_width; // CPU / STATE
    let w3 = 0.16 * table_width; // MEMORY / action
    [
        table_width - w1 - w2 - w3,
        table_width - w2 - w3,
        table_width - w3,
        table_width,
    ]
}

fn header_row(ui: &mut Ui, cols: &[&str]) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::hover());
    let edges = column_edges(width);
    let painter = ui.painter();
    for (i, c) in cols.iter().enumerate() {
        let (anchor, x) = if i == 0 {
            (Align2::LEFT_CENTER, rect.left() + 8.0)
        } else {
            (Align2::RIGHT_CENTER, rect.left() + edges[i.min(3)] - 8.0)
        };
        painter.text(
            Pos2::new(x, rect.center().y),
            anchor,
            *c,
            FontId::new(10.5, FontFamily::Proportional),
            DIM,
        );
    }
    ui.add_space(2.0);
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.bottom() + 1.0),
            Pos2::new(rect.right(), rect.bottom() + 1.0),
            ],
        Stroke::new(1.0, Color32::from_rgb(0x2c, 0x2c, 0x2c)),
    );
    ui.add_space(4.0);
}

    fn data_row(ui: &mut Ui, name: &str, pid: u32, cpu: f32, mem: u64, selected: bool) -> bool {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 30.0), Sense::click());
    let fill = if selected {
        Color32::from_rgb(0x3a, 0x3a, 0x3a)
    } else if resp.hovered() {
        Color32::from_rgb(0x24, 0x24, 0x24)
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same(8), fill);
    }
    let edges = column_edges(width);
    let mut x = rect.left() + 8.0;
    for (i, edge) in edges.iter().enumerate() {
        let text = match i {
            0 => name.to_string(),
            1 => pid.to_string(),
            2 => format!("{cpu:.1}"),
            _ => bytes_human(mem),
        };
        let color = if i == 0 { TEXT } else { MUTED };
        if i == 0 {
            painter.text(
                Pos2::new(x, rect.center().y),
                Align2::LEFT_CENTER,
                truncate(name, 46),
                FontId::new(13.0, FontFamily::Proportional),
                color,
            );
        } else {
            painter.text(
                Pos2::new(rect.left() + *edge - 8.0, rect.center().y),
                Align2::RIGHT_CENTER,
                text,
                FontId::new(12.5, FontFamily::Proportional),
                color,
            );
        }
        x = rect.left() + *edge;
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn service_row(
    ui: &mut Ui,
    name: &str,
    pid: u32,
    state: &str,
    busy: bool,
    pending_action: &Option<(ServiceAction, String)>,
) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
    let edges = column_edges(width);
    let y = rect.center().y;

    // Real Label widget (not just painted text) so assistive tech and tests see it.
    let name_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 8.0, rect.top()),
        Pos2::new(rect.left() + edges[1] - 8.0, rect.bottom()),
    );
    let mut name_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(name_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    name_ui.add(
        egui::Label::new(RichText::new(name).color(TEXT).size(13.0))
            .truncate()
            .selectable(false),
    );

    let painter = ui.painter();
    painter.text(
        Pos2::new(rect.left() + edges[1] - 8.0, y),
        Align2::RIGHT_CENTER,
        if pid == 0 { "—".to_string() } else { pid.to_string() },
        FontId::new(12.5, FontFamily::Proportional),
        MUTED,
    );
    let state_color = match state {
        "RUNNING" => ACCENT,
        "STOPPED" => DIM,
        _ => MUTED,
    };
    painter.text(
        Pos2::new(rect.left() + edges[2] - 8.0, y),
        Align2::RIGHT_CENTER,
        state_label(state),
        FontId::new(12.5, FontFamily::Proportional),
        state_color,
    );

    let is_pending = pending_action.as_ref().is_some_and(|(_, n)| n == name);
    let label = if state == "RUNNING" {
        "Stop"
    } else {
        "Start"
    };
    let btn = egui::Button::new(
        RichText::new(if is_pending { "…" } else { label })
            .size(12.0)
            .color(TEXT),
    )
    .fill(Color32::from_rgb(0x33, 0x33, 0x33))
    .corner_radius(CornerRadius::same(10))
    .min_size(Vec2::new(54.0, 24.0));
    let slot = Rect::from_center_size(
        Pos2::new(rect.left() + (edges[2] + edges[3]) * 0.5, y),
        Vec2::new(54.0, 24.0),
    );
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(slot));
    let resp = child.add_enabled(!busy, btn);
    resp.clicked()
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn resizable_panel(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(10.0);
    egui::Frame::NONE
        .fill(PANEL)
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.label(RichText::new(title).color(TEXT).size(14.0));
            ui.add_space(4.0);
            add(ui);
        });
}

fn details_group(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(PANEL)
        .corner_radius(CornerRadius::same(RADIUS))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(11.0).color(DIM));
            ui.add_space(6.0);
            add(ui);
        });
}

fn kv(ui: &mut Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).color(MUTED).size(12.5));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(value).color(TEXT).size(13.0));
        });
    });
}

fn empty_state(ui: &mut Ui, title: &str, hint: &str) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(title).color(TEXT));
        ui.label(RichText::new(hint).color(MUTED).size(12.5));
    });
    ui.add_space(24.0);
}

fn secondary_button(label: &str) -> egui::Button<'static> {
    let owned = label.to_owned();
    egui::Button::new(RichText::new(owned).color(TEXT).size(12.5))
        .fill(Color32::from_rgb(0x33, 0x33, 0x33))
        .corner_radius(CornerRadius::same(10))
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Pale")
            .with_inner_size([800.0, 400.0])
            .with_min_inner_size([720.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Pale",
        options,
        Box::new(|cc| Ok(Box::new(PaleApp::new(cc)))),
    )
}

#[cfg(test)]
mod headless_tests {
    use super::*;
    use egui_kittest::kittest::Queryable;
    use egui::epaint::Primitive;

    fn harness_for(view: View) -> egui_kittest::Harness<'static, PaleApp> {
        egui_kittest::Harness::builder()
            .with_size([800.0, 400.0])
            .with_pixels_per_point(1.0)
            .allow_missing_glyphs()
            .with_context_setup(|ctx| {
                install_fonts(ctx);
                install_style(ctx);
            })
            .build_ui_state(|ui, app| app.draw(ui), PaleApp::for_test(view))
    }

    /// Tessellate the current frame into the same colored triangles a GPU
    /// backend would consume, then assert every emitted paint color is gray.
    fn assert_current_frame_gray(harness: &egui_kittest::Harness<PaleApp>) {
        let output = harness.output();
        let primitives = harness.ctx.tessellate(output.shapes.clone(), output.pixels_per_point);
        let mut colors = std::collections::BTreeMap::<(u8, u8, u8, u8), usize>::new();
        for clipped in &primitives {
            if let Primitive::Mesh(mesh) = &clipped.primitive {
                for vertex in &mesh.vertices {
                    let c = vertex.color;
                    *colors.entry((c.r(), c.g(), c.b(), c.a())).or_default() += 1;
                }
            }
        }
        assert!(!colors.is_empty(), "frame produced no paint primitives");
        for ((r, g, b, _a), count) in &colors {
            assert_eq!(r, g, "non-gray color rgb({r},{g},{b}) used {count} times");
            assert_eq!(g, b, "non-gray color rgb({r},{g},{b}) used {count} times");
        }
    }

    /// The nav pills are `Sense::click` rects with painted labels, so they do
    /// not appear in the accessibility tree; send pointer events directly.
    fn click_nav_pill(harness: &mut egui_kittest::Harness<PaleApp>, index: usize) {
        let pos = Pos2::new(12.0 + NAV_W * 0.5, 24.0 + index as f32 * (54.0 + 16.0) + 27.0);
        harness.input_mut().events.push(egui::Event::PointerMoved(pos));
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
        harness.input_mut().events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.step();
    }

    #[test]
    fn every_page_renders_headlessly_in_gray() {
        for view in View::ALL {
            let mut harness = harness_for(view);
            harness.run_steps(3);
            assert_current_frame_gray(&mut harness);
        }
    }

    #[test]
    fn sidebar_navigation_switches_views_headlessly() {
        let mut harness = harness_for(View::Performance);
        harness.run();
        assert_eq!(harness.state().view, View::Performance);
        assert!(harness.query_by_role(egui::accesskit::Role::Slider).is_none());

        click_nav_pill(&mut harness, 4);
        harness.run_steps(10);
        assert_eq!(harness.state().view, View::Settings);
        assert!(harness.query_by_role(egui::accesskit::Role::Slider).is_some());
        assert_current_frame_gray(&mut harness);

        click_nav_pill(&mut harness, 3);
        harness.run_steps(10);
        assert_eq!(harness.state().view, View::Services);
        assert!(harness.query_by_label("Spooler").is_some());
        assert_current_frame_gray(&mut harness);
    }

    #[test]
    fn services_filter_and_counts_work_headlessly() {
        let mut harness = harness_for(View::Services);
        harness.run();
        assert_eq!(harness.state().services.counts(), (2, 1, 1));
        harness.get_by_role(egui::accesskit::Role::TextInput).click();
        harness.step();
        harness.get_by_role(egui::accesskit::Role::TextInput).type_text("s");
        harness.run();
        assert_eq!(harness.state().service_filter, "s");
        assert_current_frame_gray(&mut harness);
    }

    fn collect_text_bounds(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<(String, Rect)>) {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => {
                    out.push((t.galley.text().to_owned(), Rect::from_min_size(t.pos, t.galley.size())));
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                _ => {}
            }
        }
        for clipped in shapes {
            walk(&clipped.shape, out);
        }
    }

    /// Every visible text run in the Processes view must sit inside the window.
    /// Regression: a column-edge table with an unset final edge painted MEMORY
    /// at x = -8 (invisible) and pushed PID/CPU under the wrong headers.
    #[test]
    fn process_row_values_stay_inside_the_window() {
        let mut harness = harness_for(View::Processes);
        harness.run_steps(3);
        let output = harness.output();
        let mut texts = Vec::new();
        collect_text_bounds(&output.shapes, &mut texts);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 400.0));
        let mut saw_pid = false;
        let mut saw_memory = false;
        for (text, rect) in &texts {
            assert!(
                rect.left() >= screen.left() - 0.5 && rect.right() <= screen.right() + 0.5,
                "text {text:?} spans {rect:?}, outside the window horizontally"
            );
            if text == "900" {
                saw_pid = true;
            }
            if text == "24.0 MB" {
                saw_memory = true;
            }
        }
        assert!(saw_pid, "PID 900 of pale.exe was not painted");
        assert!(saw_memory, "memory of pale.exe was not painted");
        let x_of = |needle: &str| {
            texts
                .iter()
                .find(|(t, _)| t == needle)
                .map(|(_, r)| r.right())
                .unwrap()
        };
        assert!(x_of("PID") < x_of("CPU %"));
        assert!(x_of("CPU %") < x_of("MEMORY"));
        assert!(x_of("900") <= x_of("PID") + 1.0 && x_of("900") > x_of("PID") - 40.0);
        assert!(x_of("24.0 MB") <= x_of("MEMORY") + 1.0);
    }

    /// Regression for the strip above the content: the very first thing the
    /// frame paints must be a window-sized rectangle in the app background.
    #[test]
    fn frame_starts_with_full_window_background() {
        let mut harness = harness_for(View::Processes);
        harness.run_steps(3);
        let output = harness.output();
        // The panel paints its own inset BG rect too, so require a BG rect
        // that covers the entire window.
        let full = output.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Rect(r)
                if r.fill == BG
                    && r.rect.left() <= 0.5
                    && r.rect.top() <= 0.5
                    && r.rect.right() >= 799.5
                    && r.rect.bottom() >= 399.5 =>
            {
                Some(r.rect)
            }
            _ => None,
        });
        assert_eq!(full, Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 400.0))));
    }

    /// Regression for the small black square at the top of the divider:
    /// the central panel's BG fill must start at the very top of the window,
    /// not 7px down (the old `ui.add_space(7.0)` pushed the panel down and
    /// exposed a dark DIVIDER corner above it).
    #[test]
    fn central_panel_starts_at_the_top_of_the_window() {
        let mut harness = harness_for(View::Performance);
        harness.run_steps(3);
        let output = harness.output();
        // The harness inset the viewport by 8px (its own root-Ui margin), so
        // the central panel fill starts there — the key property is that it
        // touches the top of the *available* rect and starts immediately to
        // the right of the divider, with no 7px gap above it.
        let started_at_top = output.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Rect(r) => {
                r.fill == BG
                    && r.rect.left() >= 142.5
                    && r.rect.left() <= 143.5
                    && r.rect.top() <= 8.5
                    && r.rect.right() >= 799.5
            }
            _ => false,
        });
        assert!(
            started_at_top,
            "no BG rect covers the central panel from the top of the available rect"
        );
    }

    /// Settings must offer only the sampling control: no Performance Panel
    /// group and no About section.
    #[test]
    fn settings_shows_only_the_sampling_group() {
        let mut harness = harness_for(View::Settings);
        harness.run_steps(3);
        let output = harness.output();
        let mut texts = Vec::new();
        collect_text_bounds(&output.shapes, &mut texts);
        let has = |needle: &str| texts.iter().any(|(t, _)| t == needle);
        assert!(has("SAMPLING"), "sampling group should be present");
        assert!(!has("PERFORMANCE PANEL"), "performance panel group should be gone");
        assert!(!has("ABOUT"), "about group should be gone");
        assert!(
            !has("Show 60-second history graphs"),
            "graph toggle should be gone"
        );
        assert!(!has("About Pale"), "about button should be gone");
    }

}

#[cfg(test)]
mod helper_tests {
    use super::*;

    #[test]
    fn bytes_human_formats_units() {
        assert_eq!(bytes_human(512), "512 B");
        assert_eq!(bytes_human(1536), "1.5 KB");
        assert_eq!(bytes_human(8 * 1024 * 1024 * 1024), "8.0 GB");
    }

    #[test]
    fn uptime_human_switches_to_days() {
        assert_eq!(uptime_human(3 * 3600 + 25 * 60), "3h 25m");
        assert_eq!(uptime_human(2 * 86_400 + 5 * 3600), "2d 5h");
    }

    #[test]
    fn truncate_keeps_short_and_clips_long() {
        assert_eq!(truncate("pale.exe", 46), "pale.exe");
        let t = truncate("abcdefghij", 5);
        assert_eq!(t, "abcd…");
        assert_eq!(t.chars().count(), 5);
    }
}



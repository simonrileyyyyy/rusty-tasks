#![allow(deprecated)]
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use crate::collect::{self, Proc, Shared, Snapshot, Static};
use crate::rf_theme::{self, Look, Pref};
use crate::{icon_art, startup, win};

const HIST: usize = 61;
const RH: f32 = 30.0;

const G_MENU: &str = "\u{E700}";
const G_PROC: &str = "\u{E71D}";
const G_PERF: &str = "\u{E9D2}";
const G_START: &str = "\u{EC4A}";
const G_DETAILS: &str = "\u{E8FD}";
const G_SETTINGS: &str = "\u{E713}";
const G_SEARCH: &str = "\u{E721}";
const G_RUN: &str = "\u{E710}";
const G_END: &str = "\u{E711}";
const G_CHEV_R: &str = "\u{E76C}";
const G_CHEV_D: &str = "\u{E70D}";
const G_CHEV_U: &str = "\u{E70E}";
const G_APP: &str = "\u{ECAA}";
const G_SHIELD: &str = "\u{EA18}";
const G_FOLDER: &str = "\u{E838}";
const G_REFRESH: &str = "\u{E72C}";
const G_ON: &str = "\u{E73E}";

/// Processes Windows itself needs; ending one would crash or lock the PC.
const CRITICAL: [&str; 11] = [
    "system", "registry", "smss.exe", "csrss.exe", "wininit.exe", "services.exe", "lsass.exe", "winlogon.exe",
    "memory compression", "system idle process", "secure system",
];

// ---------------- settings ----------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Processes,
    Performance,
    Startup,
    Details,
    Settings,
}

impl Page {
    fn key(self) -> &'static str {
        match self {
            Page::Processes => "processes",
            Page::Performance => "performance",
            Page::Startup => "startup",
            Page::Details => "details",
            Page::Settings => "settings",
        }
    }
    fn title(self) -> &'static str {
        match self {
            Page::Processes => "Processes",
            Page::Performance => "Performance",
            Page::Startup => "Startup apps",
            Page::Details => "Details",
            Page::Settings => "Settings",
        }
    }
    fn glyph(self) -> &'static str {
        match self {
            Page::Processes => G_PROC,
            Page::Performance => G_PERF,
            Page::Startup => G_START,
            Page::Details => G_DETAILS,
            Page::Settings => G_SETTINGS,
        }
    }
}

#[derive(Clone)]
pub struct Settings {
    pub theme: u8,
    pub interval: u64,
    pub on_top: bool,
    pub page: Page,
    pub nav_open: bool,
    pub w: f32,
    pub h: f32,
}

impl Settings {
    fn path() -> PathBuf {
        PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join("RustyTasks").join("settings.txt")
    }
    pub fn load() -> Self {
        let mut s = Settings { theme: if rf_theme::installed() { 3 } else { 0 }, interval: 1000, on_top: false, page: Page::Processes, nav_open: true, w: 1040.0, h: 700.0 };
        if let Ok(t) = std::fs::read_to_string(Self::path()) {
            for line in t.lines() {
                let Some((k, v)) = line.split_once('=') else { continue };
                match k.trim() {
                    "appearance" => {
                        s.theme = match v.trim() {
                            "light" => 1,
                            "dark" => 2,
                            "rustyfiles" => 3,
                            _ => 0,
                        }
                    }
                    "interval" => s.interval = v.trim().parse().unwrap_or(1000),
                    "on_top" => s.on_top = v.trim() == "1",
                    "nav_open" => s.nav_open = v.trim() != "0",
                    "w" => s.w = v.trim().parse().unwrap_or(1040.0f32).clamp(560.0, 4000.0),
                    "h" => s.h = v.trim().parse().unwrap_or(700.0f32).clamp(380.0, 3000.0),
                    "page" => {
                        s.page = match v.trim() {
                            "performance" => Page::Performance,
                            "startup" => Page::Startup,
                            "details" => Page::Details,
                            _ => Page::Processes,
                        }
                    }
                    _ => {}
                }
            }
        }
        s
    }
    fn save(&self) {
        let p = Self::path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(
            p,
            format!(
                "appearance={}\ninterval={}\non_top={}\npage={}\nnav_open={}\nw={:.0}\nh={:.0}\n",
                ["system", "light", "dark", "rustyfiles"][self.theme.min(3) as usize],
                self.interval,
                self.on_top as u8,
                self.page.key(),
                self.nav_open as u8,
                self.w,
                self.h
            ),
        );
    }
}

// ---------------- palette ----------------

// Rusty Files' built-in "system" theme (crates/rf-app/src/theme.rs, MIT): Fluent surfaces over Mica.
#[derive(Clone)]
struct Pal {
    dark: bool,
    window: Color32,
    content: Color32,
    card: Color32,
    tile: Color32,
    line: Color32,
    border: Color32,
    text: Color32,
    faint: Color32,
    hover: Color32,
    hover_solid: Color32,
    sel: Color32,
    accent: Color32,
    graph_bg: Color32,
}

fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn hexa(c: u32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied((c >> 16) as u8, (c >> 8) as u8, c as u8, (a * 255.0).round() as u8)
}

/// (accent for dark, accent for light), picked from Windows' accent palette as Rusty Files does.
fn lerp_white(c: Color32, t: f32) -> Color32 {
    let f = |x: u8| (x as f32 + (255.0 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

fn windows_accent() -> (Color32, Color32) {
    match win::accent_palette() {
        Some(p) => (hex(p[1]), hex(p[4])),
        None => (hex(0x60CDFF), hex(0x005FB8)),
    }
}

impl Pal {
    /// Rusty Files' palette for this mode, with its Black theme, theme-folder colours, custom accent and
    /// solid material laid over it as Rusty Files does (theme.rs `for_window`).
    fn new(dark: bool, accent: (Color32, Color32), look: &Look, black: bool) -> Self {
        let mut p = Self::base(dark, accent);
        if dark && black {
            p.window = hex(0x000000);
            p.content = hex(0x000000);
            p.card = hex(0x0A0A0A);
            p.tile = hexa(0xFFFFFF, 0.04);
            p.graph_bg = p.tile;
            p.hover_solid = hexa(0xFFFFFF, 0.08);
            p.border = hexa(0xFFFFFF, 0.14);
            p.line = hexa(0xFFFFFF, 0.12);
            p.text = hex(0xFFFFFF);
            p.faint = hexa(0xFFFFFF, 0.72);
            p.hover = hexa(0xFFFFFF, 0.08);
            p.sel = hexa(0xFFFFFF, 0.11);
        }
        if let Some(a) = look.accent {
            p.accent = if dark { lerp_white(hex(a), 0.30) } else { hex(a) };
        }
        if look.backdrop == 1 && !(dark && black) {
            p.window = if dark { hex(0x202020) } else { hex(0xF3F3F3) };
        }
        for (k, c) in if dark { &look.dark } else { &look.light } {
            let c = Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
            match k.as_str() {
                "window_bg" => p.window = c,
                "content_bg" => p.content = c,
                "card_bg" => p.card = c,
                "tile_bg" => {
                    p.tile = c;
                    p.graph_bg = c;
                }
                "tile_hover" => p.hover_solid = c,
                "border" => p.border = c,
                "divider" => p.line = c,
                "text" => p.text = c,
                "text_secondary" => p.faint = c,
                "hover" => p.hover = c,
                "selection" => p.sel = c,
                "accent" => p.accent = c,
                _ => {}
            }
        }
        p
    }

    fn base(dark: bool, accent: (Color32, Color32)) -> Self {
        if dark {
            Pal {
                dark,
                window: hexa(0x202020, 0.40),
                content: hexa(0x141414, 0.45),
                card: hex(0x2C2C2C),
                tile: hexa(0xFFFFFF, 0.0512),
                line: hexa(0xFFFFFF, 0.07),
                border: hexa(0xFFFFFF, 0.08),
                text: hexa(0xFFFFFF, 0.94),
                faint: hexa(0xFFFFFF, 0.70),
                hover: hexa(0xFFFFFF, 0.06),
                hover_solid: hexa(0xFFFFFF, 0.0837),
                sel: hexa(0xFFFFFF, 0.085),
                accent: accent.0,
                graph_bg: hexa(0xFFFFFF, 0.0512),
            }
        } else {
            Pal {
                dark,
                window: hexa(0xF3F3F3, 0.30),
                content: hexa(0xFFFFFF, 0.50),
                card: hex(0xF9F9F9),
                tile: hexa(0xFFFFFF, 0.70),
                line: hexa(0x000000, 0.07),
                border: hexa(0x000000, 0.07),
                text: hexa(0x000000, 0.90),
                faint: hexa(0x000000, 0.62),
                hover: hexa(0x000000, 0.04),
                hover_solid: hexa(0xF9F9F9, 0.50),
                sel: hexa(0x000000, 0.06),
                accent: accent.1,
                graph_bg: hexa(0xFFFFFF, 0.70),
            }
        }
    }
    fn heat(&self, t: f32) -> Color32 {
        let t = t.clamp(0.0, 1.0);
        if self.dark { hexa(0xFFB43C, 0.07 + 0.38 * t) } else { hexa(0xFFAA28, 0.14 + 0.46 * t) }
    }
}

/// The selection as Rusty Files draws it: a quiet neutral fill plus a rounded accent pill on the left.
fn selection(p: &egui::Painter, rect: Rect, pal: &Pal) {
    p.rect_filled(rect.shrink2(vec2(4.0, 1.0)), 4.0, pal.sel);
    p.rect_filled(Rect::from_center_size(pos2(rect.left() + 5.5, rect.center().y), vec2(3.0, 16.0)), 1.5, pal.accent);
}

fn visuals(p: &Pal) -> egui::Visuals {
    let dark = p.dark;
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.extreme_bg_color = p.card;
    v.selection.bg_fill = p.accent.gamma_multiply(0.55);
    v.hyperlink_color = p.accent;
    v.widgets.noninteractive.fg_stroke.color = p.text;
    v.widgets.noninteractive.bg_stroke.color = p.line;
    v.widgets.inactive.fg_stroke.color = p.text;
    v.widgets.inactive.weak_bg_fill = p.tile;
    v.widgets.inactive.bg_fill = if dark { hexa(0xFFFFFF, 0.10) } else { hexa(0x000000, 0.08) };
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.hovered.weak_bg_fill = p.hover_solid;
    v.widgets.hovered.bg_fill = if dark { hexa(0xFFFFFF, 0.16) } else { hexa(0x000000, 0.12) };
    v.widgets.active.weak_bg_fill = p.sel;
    v.widgets.active.bg_fill = p.accent;
    v.widgets.open.weak_bg_fill = p.hover_solid;
    v
}

// kind colours, as in Windows Task Manager
fn c_cpu() -> Color32 {
    rgb(30, 144, 230)
}
fn c_mem() -> Color32 {
    rgb(166, 75, 214)
}
fn c_disk() -> Color32 {
    rgb(84, 170, 30)
}
fn c_net() -> Color32 {
    rgb(214, 120, 26)
}
fn c_gpu() -> Color32 {
    rgb(18, 168, 182)
}

// ---------------- formatting ----------------

fn thousands(v: f64, dec: usize) -> String {
    let s = format!("{v:.dec$}");
    let (int, frac) = match s.split_once('.') {
        Some((a, b)) => (a.to_string(), format!(".{b}")),
        None => (s.clone(), String::new()),
    };
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out + &frac
}
fn fmt_mb(b: u64) -> String {
    format!("{} MB", thousands(b as f64 / 1048576.0, 1))
}
fn fmt_gb(b: u64) -> String {
    format!("{:.1} GB", b as f64 / 1073741824.0)
}
fn fmt_rate(bps: f64) -> String {
    let mb = bps / 1048576.0;
    if mb < 0.05 { "0 MB/s".into() } else { format!("{mb:.1} MB/s") }
}
fn fmt_pct(v: f32) -> String {
    if v < 0.05 { "0%".into() } else { format!("{v:.1}%") }
}
fn fmt_bits(bytes_ps: f64) -> String {
    let b = bytes_ps * 8.0;
    if b >= 1e9 {
        format!("{:.1} Gbps", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} Mbps", b / 1e6)
    } else {
        format!("{:.0} Kbps", b / 1e3)
    }
}
fn fmt_speed(b: f64) -> String {
    if b >= 1e9 { format!("{:.1} Gbps", b / 1e9) } else { format!("{:.0} Mbps", b / 1e6) }
}
fn fmt_uptime(s: u64) -> String {
    format!("{}:{:02}:{:02}:{:02}", s / 86400, s / 3600 % 24, s / 60 % 60, s % 60)
}
fn stem(name: &str) -> String {
    let n = name.trim();
    if n.len() > 4 && n[n.len() - 4..].eq_ignore_ascii_case(".exe") { n[..n.len() - 4].to_string() } else { n.to_string() }
}
fn heat_cpu(v: f32) -> f32 {
    if v < 0.1 { 0.0 } else { (v / 60.0).sqrt().min(1.0) }
}
fn heat_mem(b: u64, total: u64) -> f32 {
    if b < 1 << 20 { 0.0 } else { ((b as f64 / total.max(1) as f64 / 0.25).sqrt() as f32).min(1.0) }
}
fn heat_disk(bps: f64) -> f32 {
    let mb = bps / 1048576.0;
    if mb < 0.05 { 0.0 } else { ((mb / 25.0).sqrt() as f32).min(1.0) }
}

// ---------------- data shaped for the UI ----------------

struct Meta {
    tex: Option<egui::TextureHandle>,
    desc: Option<String>,
    company: Option<String>,
}

struct IconMsg {
    path: String,
    img: Option<(usize, Vec<u8>)>,
    desc: Option<String>,
    company: Option<String>,
}

struct Group {
    key: String,
    exe: String,
    name: String,
    procs: Vec<usize>,
    cpu: f32,
    mem: u64,
    disk: f64,
    gpu: f32,
    sec: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortCol {
    Name,
    Pid,
    Cpu,
    Mem,
    Disk,
    Gpu,
    GpuMem,
    Publisher,
    Status,
    Source,
}

#[derive(Clone, PartialEq, Eq)]
enum Sel {
    Group(String),
    Pid(u32),
    Startup(String),
}

#[derive(Clone, PartialEq)]
enum PItem {
    Cpu,
    Mem,
    Disk(String),
    Net(String),
    Gpu,
}

#[derive(Default)]
struct Hist {
    cpu: VecDeque<f32>,
    cores: Vec<VecDeque<f32>>,
    mem: VecDeque<f32>,
    disk: HashMap<String, [VecDeque<f32>; 3]>,
    net: HashMap<String, [VecDeque<f32>; 2]>,
    gpu: VecDeque<f32>,
    eng: HashMap<String, VecDeque<f32>>,
    gpu_mem: VecDeque<f32>,
}

fn push(q: &mut VecDeque<f32>, v: f32) {
    if q.len() >= HIST {
        q.pop_front();
    }
    q.push_back(v);
}

struct Col {
    title: &'static str,
    w: f32,
    right: bool,
    sum: String,
    sort: Option<SortCol>,
}

fn col(title: &'static str, w: f32, right: bool, sum: String, sort: Option<SortCol>) -> Col {
    Col { title, w, right, sum, sort }
}

struct Row {
    section: Option<String>,
    icon: Option<String>,
    level: u8,
    chevron: Option<bool>,
    name: String,
    sub: String,
    cells: Vec<(String, f32)>,
    selected: bool,
    dim: bool,
    tip: Option<String>,
}

impl Row {
    fn section(t: String) -> Self {
        Row { section: Some(t), icon: None, level: 0, chevron: None, name: String::new(), sub: String::new(), cells: vec![], selected: false, dim: false, tip: None }
    }
}

#[derive(Default)]
struct TableEv {
    click: Option<usize>,
    dbl: Option<usize>,
    chev: Option<usize>,
}

enum Action {
    End(Vec<u32>, String, bool),
    Priority(Vec<u32>, u32),
    Open(String),
    Copy(String),
    Search(String),
    Toggle(String),
    StartupSet(String, bool),
}

struct Confirm {
    pids: Vec<u32>,
    label: String,
}

// ---------------- the app ----------------

pub struct App {
    shared: Arc<Shared>,
    st: Static,
    snap: Arc<Snapshot>,
    groups: Vec<Group>,
    hist: Hist,
    settings: Settings,
    page: Page,
    search: String,
    search_id: egui::Id,
    sort: (SortCol, bool),
    dsort: (SortCol, bool),
    ssort: (SortCol, bool),
    expanded: HashSet<String>,
    sel: Option<Sel>,
    meta: HashMap<String, Meta>,
    pending: HashSet<String>,
    icon_tx: mpsc::Sender<String>,
    icon_rx: mpsc::Receiver<IconMsg>,
    pitem: PItem,
    logical_view: bool,
    startup: Vec<startup::Item>,
    run_open: bool,
    run_text: String,
    run_admin: bool,
    confirm: Option<Confirm>,
    toast: Option<(String, Instant)>,
    accent: (Color32, Color32),
    hwnd: Option<isize>,
    applied: Option<(bool, i32)>,
    look: Look,
    black: bool,
    look_stamp: Option<std::time::SystemTime>,
    look_check: Instant,
    elevated: bool,
    logo: egui::TextureHandle,
    size_dirty: Option<Instant>,
    copy_pending: Option<String>,
    me: u32,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: Settings) -> Self {
        let ctx = cc.egui_ctx.clone();
        let accent = windows_accent();
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get()),
                _ => None,
            }
        };
        ctx.all_styles_mut(|s| {
            use egui::TextStyle::*;
            s.text_styles.insert(Body, FontId::proportional(14.0));
            s.text_styles.insert(Button, FontId::proportional(14.0));
            s.text_styles.insert(Small, FontId::proportional(12.0));
            s.text_styles.insert(Heading, FontId::new(22.0, FontFamily::Name("semibold".into())));
            s.spacing.button_padding = vec2(12.0, 6.0);
            s.spacing.item_spacing = vec2(8.0, 6.0);
            s.interaction.selectable_labels = false;
        });

        let st = collect::static_info();
        let shared = Arc::new(Shared {
            snap: Mutex::new(None),
            interval: AtomicU64::new(settings.interval),
            now: AtomicBool::new(false),
        });
        collect::spawn(shared.clone(), ctx.clone(), st.logical);

        let (icon_tx, req_rx) = mpsc::channel::<String>();
        let (res_tx, icon_rx) = mpsc::channel::<IconMsg>();
        let ictx = ctx.clone();
        std::thread::Builder::new()
            .name("icons".into())
            .spawn(move || {
                win::com_init();
                while let Ok(path) = req_rx.recv() {
                    let img = win::file_icon(&path);
                    let (desc, company) = win::version_strings(&path);
                    if res_tx.send(IconMsg { path, img, desc, company }).is_err() {
                        break;
                    }
                    ictx.request_repaint();
                }
            })
            .ok();

        let logo_px = 64usize;
        let logo = ctx.load_texture(
            "logo",
            egui::ColorImage::from_rgba_unmultiplied([logo_px, logo_px], &icon_art::icon_rgba(logo_px as u32)),
            egui::TextureOptions::LINEAR,
        );

        let mut app = App {
            shared,
            st,
            snap: Arc::new(Snapshot::default()),
            groups: Vec::new(),
            hist: Hist::default(),
            page: settings.page,
            settings,
            search: String::new(),
            search_id: egui::Id::new("search"),
            sort: (SortCol::Name, false),
            dsort: (SortCol::Name, false),
            ssort: (SortCol::Name, false),
            expanded: HashSet::new(),
            sel: None,
            meta: HashMap::new(),
            pending: HashSet::new(),
            icon_tx,
            icon_rx,
            pitem: PItem::Cpu,
            logical_view: false,
            startup: Vec::new(),
            run_open: false,
            run_text: String::new(),
            run_admin: false,
            confirm: None,
            toast: None,
            accent,
            hwnd,
            applied: None,
            look: Look::default(),
            black: false,
            look_stamp: None,
            look_check: Instant::now(),
            elevated: win::is_elevated(),
            logo,
            size_dirty: None,
            copy_pending: None,
            me: std::process::id(),
        };
        app.apply_look(&ctx);
        app
    }

    /// The appearance: Rusty Files' (re-read from its settings) or the one chosen here.
    fn apply_look(&mut self, ctx: &egui::Context) {
        self.accent = windows_accent();
        let follow = self.settings.theme == 3 && rf_theme::installed();
        self.look = if follow { rf_theme::read() } else { Look::default() };
        self.look_stamp = rf_theme::stamp();
        let pref = if follow {
            self.look.pref
        } else {
            match self.settings.theme {
                1 => Pref::Light,
                2 => Pref::Dark,
                _ => Pref::System,
            }
        };
        self.black = pref == Pref::Black;
        ctx.set_visuals_of(egui::Theme::Dark, visuals(&Pal::new(true, self.accent, &self.look, self.black)));
        ctx.set_visuals_of(egui::Theme::Light, visuals(&Pal::new(false, self.accent, &self.look, false)));
        ctx.set_theme(match pref {
            Pref::Light => egui::ThemePreference::Light,
            Pref::Dark | Pref::Black => egui::ThemePreference::Dark,
            Pref::System => egui::ThemePreference::System,
        });
        self.applied = None;
        ctx.request_repaint();
    }

    fn want_meta(&mut self, path: &str) {
        if path.is_empty() || self.meta.contains_key(path) || self.pending.contains(path) {
            return;
        }
        self.pending.insert(path.to_string());
        let _ = self.icon_tx.send(path.to_string());
    }

    fn ingest(&mut self, s: Arc<Snapshot>) {
        let h = &mut self.hist;
        push(&mut h.cpu, s.cpu);
        if h.cores.len() != s.cores.len() {
            h.cores = vec![VecDeque::new(); s.cores.len()];
        }
        for (q, v) in h.cores.iter_mut().zip(&s.cores) {
            push(q, *v);
        }
        let used = s.mem.total.saturating_sub(s.mem.avail);
        push(&mut h.mem, used as f32 / s.mem.total.max(1) as f32 * 100.0);
        for d in &s.disks {
            let e = h.disk.entry(d.name.clone()).or_default();
            push(&mut e[0], d.active);
            push(&mut e[1], d.read as f32);
            push(&mut e[2], d.write as f32);
        }
        for n in &s.nets {
            let e = h.net.entry(n.name.clone()).or_default();
            push(&mut e[0], n.rx as f32);
            push(&mut e[1], n.tx as f32);
        }
        push(&mut h.gpu, s.gpu);
        for (k, v) in &s.engines {
            push(h.eng.entry(k.clone()).or_default(), *v);
        }
        push(&mut h.gpu_mem, s.gpu_ded as f32);

        // group processes by executable, as Task Manager groups an app's processes
        let windir = (std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()) + "\\").to_lowercase();
        let mut idx: HashMap<String, usize> = HashMap::new();
        let mut groups: Vec<Group> = Vec::new();
        let mut want = Vec::new();
        for (i, p) in s.procs.iter().enumerate() {
            if p.pid == 0 {
                continue;
            }
            let key = if p.exe.is_empty() { p.name.to_lowercase() } else { p.exe.to_lowercase() };
            let gi = *idx.entry(key.clone()).or_insert_with(|| {
                groups.push(Group { key, exe: p.exe.clone(), name: p.name.clone(), procs: vec![], cpu: 0.0, mem: 0, disk: 0.0, gpu: 0.0, sec: 1 });
                groups.len() - 1
            });
            let g = &mut groups[gi];
            g.procs.push(i);
            g.cpu += p.cpu;
            g.mem += p.mem;
            g.disk += p.disk;
            g.gpu = (g.gpu + p.gpu).min(100.0);
            if !p.exe.is_empty() {
                want.push(p.exe.clone());
            }
        }
        for g in &mut groups {
            let any_window = g.procs.iter().any(|&i| s.procs[i].window);
            g.sec = if any_window {
                0
            } else if g.exe.is_empty() || g.exe.to_lowercase().starts_with(&windir) {
                2
            } else {
                1
            };
        }
        for p in want {
            self.want_meta(&p);
        }
        self.groups = groups;
        self.snap = s;
    }

    fn name_of(&self, exe: &str, name: &str) -> String {
        self.meta.get(exe).and_then(|m| m.desc.clone()).filter(|d| d.len() > 1).unwrap_or_else(|| stem(name))
    }

    fn toast(&mut self, t: impl Into<String>) {
        self.toast = Some((t.into(), Instant::now()));
    }

    fn end_task(&mut self, pids: Vec<u32>, label: String, windows: bool) {
        let crit = pids.iter().any(|pid| {
            self.snap.procs.iter().any(|p| p.pid == *pid && CRITICAL.contains(&p.name.to_lowercase().as_str())) || *pid <= 4
        });
        if crit {
            self.toast(format!("{label} can't be ended: Windows needs it to keep running."));
            return;
        }
        if pids.contains(&self.me) {
            std::process::exit(0);
        }
        if windows {
            self.confirm = Some(Confirm { pids, label });
            return;
        }
        self.kill_now(pids, label);
    }

    fn kill_now(&mut self, pids: Vec<u32>, label: String) {
        let failed = pids.iter().filter(|&&p| !win::kill(p)).count();
        if failed > 0 {
            if self.elevated {
                self.toast(format!("Windows refused to end {label}."));
            } else {
                self.toast(format!("Access denied for {label}. Restart Rusty Tasks as administrator (Settings) to end it."));
            }
        }
        self.shared.now.store(true, Ordering::Relaxed);
    }

    fn apply(&mut self, a: Action) {
        match a {
            Action::End(pids, label, windows) => self.end_task(pids, label, windows),
            Action::Priority(pids, class) => {
                let failed = pids.iter().filter(|&&p| !win::set_priority(p, class)).count();
                if failed > 0 {
                    self.toast("Couldn't change the priority. It may need administrator rights.");
                }
            }
            Action::Open(path) => open_location(&path),
            Action::Copy(t) => self.copy_pending = Some(t),
            Action::Search(q) => {
                let q: String = q.chars().map(|c| if c.is_alphanumeric() || c == '.' { c } else { '+' }).collect();
                win::shell("open", &format!("https://www.bing.com/search?q={q}"), "", "");
            }
            Action::Toggle(k) => {
                if !self.expanded.remove(&k) {
                    self.expanded.insert(k);
                }
            }
            Action::StartupSet(name, on) => {
                if let Some(it) = self.startup.iter().find(|i| i.name == name).cloned() {
                    if startup::set_enabled(&it, on) {
                        self.startup = startup::load();
                    } else if it.all_users() && !self.elevated {
                        self.toast(format!("{} is set up for all users. Restart as administrator (Settings) to change it.", it.name));
                    } else {
                        self.toast(format!("Couldn't change {}.", it.name));
                    }
                }
            }
        }
    }
}

fn open_location(path: &str) {
    let folder = std::path::Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    if folder.is_empty() {
        return;
    }
    let rf = std::env::var("LOCALAPPDATA").unwrap_or_default() + "\\rustyfiles\\current\\rustyfiles.exe";
    if std::path::Path::new(&rf).exists() {
        win::shell("open", &rf, &format!("\"{folder}\""), "");
    } else {
        win::shell("open", &folder, "", "");
    }
}

// ---------------- drawing helpers ----------------

fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}
fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

fn text_w(ui: &Ui, t: &str, f: FontId) -> f32 {
    ui.painter().layout_no_wrap(t.to_string(), f, Color32::WHITE).size().x
}

fn cmd_btn(ui: &mut Ui, pal: &Pal, glyph: &str, label: &str, enabled: bool) -> bool {
    let w = text_w(ui, label, FontId::proportional(14.0)) + 46.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 34.0), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    if enabled && resp.hovered() {
        p.rect_filled(rect, 4.0, pal.hover_solid);
    }
    let c = if enabled { pal.text } else { pal.faint.gamma_multiply(0.55) };
    p.text(pos2(rect.left() + 17.0, rect.center().y), Align2::CENTER_CENTER, glyph, icons(14.0), c);
    p.text(pos2(rect.left() + 33.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), c);
    enabled && resp.clicked()
}

fn page_header(ui: &mut Ui, pal: &Pal, title: &str, right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_height(44.0);
        ui.add_space(4.0);
        ui.label(egui::RichText::new(title).font(semibold(20.0)).color(pal.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
}

fn col_xs(cols: &[Col], x0: f32, x1: f32) -> Vec<(f32, f32)> {
    let fixed: f32 = cols.iter().filter(|c| c.w > 0.0).map(|c| c.w).sum();
    let flex_n = cols.iter().filter(|c| c.w <= 0.0).count().max(1) as f32;
    let flex = ((x1 - x0 - fixed) / flex_n).max(150.0);
    let mut x = x0;
    cols.iter()
        .map(|c| {
            let w = if c.w > 0.0 { c.w } else { flex };
            let r = (x, x + w);
            x += w;
            r
        })
        .collect()
}

fn header(ui: &mut Ui, cols: &[Col], sort: (SortCol, bool), pal: &Pal) -> Option<SortCol> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
    let xs = col_xs(cols, rect.left(), rect.right());
    let mut out = None;
    let painter = ui.painter().clone();
    for (i, (c, (a, b))) in cols.iter().zip(xs).enumerate() {
        let r = Rect::from_x_y_ranges(a..=b, rect.y_range());
        let resp = ui.interact(r, ui.id().with(("hdr", i)), Sense::click());
        if resp.hovered() {
            painter.rect_filled(r, 0.0, pal.hover);
        }
        if resp.clicked() {
            out = c.sort;
        }
        let p = painter.with_clip_rect(r);
        if i > 0 {
            p.line_segment([pos2(a, rect.top() + 10.0), pos2(a, rect.bottom() - 10.0)], Stroke::new(1.0, pal.line));
        }
        if c.right {
            if !c.sum.is_empty() {
                p.text(pos2(b - 10.0, rect.top() + 17.0), Align2::RIGHT_CENTER, &c.sum, semibold(15.0), pal.text);
            }
            p.text(pos2(b - 10.0, rect.top() + 36.0), Align2::RIGHT_CENTER, c.title, FontId::proportional(12.5), pal.faint);
        } else {
            p.text(pos2(a + 12.0, rect.top() + 36.0), Align2::LEFT_CENTER, c.title, FontId::proportional(12.5), pal.faint);
        }
        if c.sort.is_some() && c.sort == Some(sort.0) {
            p.text(pos2((a + b) / 2.0, rect.top() + 6.0), Align2::CENTER_CENTER, if sort.1 { G_CHEV_D } else { G_CHEV_U }, icons(8.0), pal.faint);
        }
    }
    painter.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, pal.line));
    out
}

fn table(
    ui: &mut Ui,
    salt: &str,
    cols: &[Col],
    rows: &[Row],
    meta: &HashMap<String, Meta>,
    pal: &Pal,
    menu: &mut dyn FnMut(&mut Ui, usize),
) -> TableEv {
    let mut ev = TableEv::default();
    egui::ScrollArea::vertical().id_salt(salt).auto_shrink([false, false]).show_rows(ui, RH, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for i in range {
            let row = &rows[i];
            let sense = if row.section.is_some() { Sense::hover() } else { Sense::click() };
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), RH), sense);
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let p = ui.painter().clone();
            let cy = rect.center().y;
            if let Some(t) = &row.section {
                p.text(pos2(rect.left() + 12.0, cy + 3.0), Align2::LEFT_CENTER, t, semibold(14.0), pal.text);
                continue;
            }
            let xs = col_xs(cols, rect.left(), rect.right());
            for (k, cell) in row.cells.iter().enumerate() {
                if cell.1 > 0.0 && k + 1 < xs.len() {
                    let (a, b) = xs[k + 1];
                    p.rect_filled(Rect::from_x_y_ranges(a..=b - 1.0, rect.top()..=rect.bottom() - 1.0), 0.0, pal.heat(cell.1));
                }
            }
            if row.selected {
                selection(&p, rect, pal);
            } else if resp.hovered() {
                p.rect_filled(rect.shrink2(vec2(4.0, 1.0)), 4.0, pal.hover);
            }
            let (a, b) = xs[0];
            let pc = p.with_clip_rect(Rect::from_x_y_ranges(a..=b - 6.0, rect.y_range()));
            let mut x = a + 8.0 + row.level as f32 * 26.0;
            if let Some(open) = row.chevron {
                pc.text(pos2(x + 7.0, cy), Align2::CENTER_CENTER, if open { G_CHEV_D } else { G_CHEV_R }, icons(10.0), pal.faint);
                if resp.clicked() {
                    if let Some(pp) = resp.interact_pointer_pos() {
                        if pp.x >= x - 4.0 && pp.x <= x + 18.0 {
                            ev.chev = Some(i);
                        }
                    }
                }
            }
            x += 20.0;
            let ir = Rect::from_center_size(pos2(x + 9.0, cy), vec2(18.0, 18.0));
            match row.icon.as_ref().and_then(|k| meta.get(k)).and_then(|m| m.tex.as_ref()) {
                Some(t) => {
                    pc.image(t.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                None => {
                    pc.text(ir.center(), Align2::CENTER_CENTER, G_APP, icons(15.0), pal.faint);
                }
            }
            x += 28.0;
            let nr = pc.text(pos2(x, cy), Align2::LEFT_CENTER, &row.name, FontId::proportional(14.0), if row.dim { pal.faint } else { pal.text });
            if !row.sub.is_empty() {
                pc.text(pos2(nr.right() + 8.0, cy), Align2::LEFT_CENTER, &row.sub, FontId::proportional(13.0), pal.faint);
            }
            for (k, cell) in row.cells.iter().enumerate() {
                let Some(&(a, b)) = xs.get(k + 1) else { break };
                let cp = p.with_clip_rect(Rect::from_x_y_ranges(a..=b, rect.y_range()));
                let c = &cols[k + 1];
                let col = if row.dim { pal.faint } else { pal.text };
                if c.right {
                    cp.text(pos2(b - 10.0, cy), Align2::RIGHT_CENTER, &cell.0, FontId::proportional(14.0), col);
                } else {
                    cp.text(pos2(a + 12.0, cy), Align2::LEFT_CENTER, &cell.0, FontId::proportional(14.0), col);
                }
            }
            if resp.clicked() && ev.chev != Some(i) {
                ev.click = Some(i);
            }
            if resp.double_clicked() {
                ev.dbl = Some(i);
            }
            if resp.secondary_clicked() {
                ev.click = Some(i);
            }
            resp.context_menu(|ui| menu(ui, i));
            if let Some(t) = &row.tip {
                resp.on_hover_text(t);
            }
        }
    });
    ev
}

/// A line graph, newest sample at the right edge, as in Task Manager.
fn graph(ui: &mut Ui, size: Vec2, series: &[(&VecDeque<f32>, Color32)], max: f32, pal: &Pal, grid: bool) -> Rect {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter().with_clip_rect(rect);
    let base = series.first().map(|s| s.1).unwrap_or(pal.accent);
    p.rect_filled(rect, 0.0, pal.graph_bg);
    if grid {
        let gc = base.gamma_multiply(if pal.dark { 0.22 } else { 0.16 });
        for k in 1..10 {
            let x = rect.left() + rect.width() * k as f32 / 10.0;
            let y = rect.top() + rect.height() * k as f32 / 10.0;
            p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.0, gc));
            p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, gc));
        }
    }
    let max = max.max(1e-6);
    for (si, (q, c)) in series.iter().enumerate() {
        let n = q.len();
        if n < 2 {
            continue;
        }
        let pts: Vec<_> = q
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let x = rect.right() - (n - 1 - i) as f32 / (HIST - 1) as f32 * rect.width();
                let y = rect.bottom() - (v / max).clamp(0.0, 1.0) * rect.height();
                pos2(x, y)
            })
            .collect();
        if si == 0 {
            let fill = c.gamma_multiply(if pal.dark { 0.25 } else { 0.14 });
            for w in pts.windows(2) {
                p.add(egui::Shape::convex_polygon(
                    vec![w[0], w[1], pos2(w[1].x, rect.bottom()), pos2(w[0].x, rect.bottom())],
                    fill,
                    Stroke::NONE,
                ));
            }
        }
        p.add(egui::Shape::line(pts, Stroke::new(1.4, *c)));
    }
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, base.gamma_multiply(0.8)), StrokeKind::Inside);
    rect
}

fn nice_max(v: f32, floor: f32) -> f32 {
    let v = v.max(floor);
    let mag = 10f32.powf(v.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if v <= m * mag {
            return m * mag;
        }
    }
    10.0 * mag
}

fn stat(ui: &mut Ui, pal: &Pal, label: &str, value: &str) {
    ui.vertical(|ui| {
        ui.set_min_width(118.0);
        ui.label(egui::RichText::new(label).size(12.5).color(pal.faint));
        ui.label(egui::RichText::new(value).font(semibold(19.0)).color(pal.text));
    });
}

fn kv(ui: &mut Ui, pal: &Pal, k: &str, v: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(k).size(13.0).color(pal.faint));
        ui.add_space(6.0);
        ui.label(egui::RichText::new(v).size(13.0).color(pal.text));
    });
}

// ---------------- pages ----------------

impl App {
    fn matches(&self, q: &str, name: &str, exe: &str, pid: Option<u32>) -> bool {
        q.is_empty()
            || name.to_lowercase().contains(q)
            || exe.to_lowercase().contains(q)
            || pid.is_some_and(|p| p.to_string().starts_with(q))
            || self.meta.get(exe).and_then(|m| m.company.as_ref()).is_some_and(|c| c.to_lowercase().contains(q))
    }

    fn proc_cells(&self, cpu: f32, mem: u64, disk: f64, gpu: f32) -> Vec<(String, f32)> {
        let total = self.snap.mem.total;
        vec![
            (fmt_pct(cpu), heat_cpu(cpu)),
            (fmt_mb(mem), heat_mem(mem, total)),
            (fmt_rate(disk), heat_disk(disk)),
            (fmt_pct(gpu), heat_cpu(gpu)),
        ]
    }

    fn sort_procs(&self, v: &mut [&Proc], sort: (SortCol, bool)) {
        v.sort_by(|a, b| {
            let o = match sort.0 {
                SortCol::Cpu => a.cpu.total_cmp(&b.cpu),
                SortCol::Mem => a.mem.cmp(&b.mem),
                SortCol::Disk => a.disk.total_cmp(&b.disk),
                SortCol::Gpu => a.gpu.total_cmp(&b.gpu),
                SortCol::GpuMem => a.gpu_mem.cmp(&b.gpu_mem),
                SortCol::Pid => a.pid.cmp(&b.pid),
                _ => self.name_of(&a.exe, &a.name).to_lowercase().cmp(&self.name_of(&b.exe, &b.name).to_lowercase()),
            };
            if sort.1 { o.reverse() } else { o }
        });
    }

    fn click_sort(cur: &mut (SortCol, bool), c: SortCol) {
        if cur.0 == c {
            cur.1 = !cur.1;
        } else {
            *cur = (c, !matches!(c, SortCol::Name | SortCol::Pid | SortCol::Publisher | SortCol::Status | SortCol::Source));
        }
    }

    fn page_processes(&mut self, ui: &mut Ui, pal: &Pal) {
        let sel_pids: Option<(Vec<u32>, String, bool)> = match &self.sel {
            Some(Sel::Group(k)) => self.groups.iter().find(|g| &g.key == k).map(|g| {
                (g.procs.iter().map(|&i| self.snap.procs[i].pid).collect(), self.name_of(&g.exe, &g.name), g.sec == 2)
            }),
            Some(Sel::Pid(pid)) => self.snap.procs.iter().find(|p| p.pid == *pid).map(|p| {
                (vec![p.pid], self.name_of(&p.exe, &p.name), self.groups.iter().any(|g| g.sec == 2 && g.procs.iter().any(|&i| self.snap.procs[i].pid == p.pid)))
            }),
            _ => None,
        };
        let mut acts: Vec<Action> = Vec::new();
        page_header(ui, pal, "Processes", |ui| {
            if cmd_btn(ui, pal, G_END, "End task", sel_pids.is_some()) {
                if let Some((p, l, w)) = sel_pids.clone() {
                    acts.push(Action::End(p, l, w));
                }
            }
            if cmd_btn(ui, pal, G_RUN, "Run new task", true) {
                self.run_open = true;
            }
        });

        let s = self.snap.clone();
        let used = s.mem.total.saturating_sub(s.mem.avail);
        let disk_max = s.disks.iter().map(|d| d.active).fold(0.0, f32::max);
        let cols = [
            col("Name", 0.0, false, String::new(), Some(SortCol::Name)),
            col("CPU", 84.0, true, format!("{:.0}%", s.cpu), Some(SortCol::Cpu)),
            col("Memory", 112.0, true, format!("{:.0}%", used as f64 / s.mem.total.max(1) as f64 * 100.0), Some(SortCol::Mem)),
            col("Disk", 92.0, true, format!("{disk_max:.0}%"), Some(SortCol::Disk)),
            col("GPU", 76.0, true, format!("{:.0}%", s.gpu), Some(SortCol::Gpu)),
        ];
        if let Some(c) = header(ui, &cols, self.sort, pal) {
            Self::click_sort(&mut self.sort, c);
        }

        let q = self.search.trim().to_lowercase();
        let mut rows: Vec<Row> = Vec::new();
        let mut refs: Vec<Option<(usize, Option<u32>)>> = Vec::new();
        for (sec, title) in [(0u8, "Apps"), (1, "Background processes"), (2, "Windows processes")] {
            let mut gs: Vec<usize> = (0..self.groups.len())
                .filter(|&gi| {
                    let g = &self.groups[gi];
                    g.sec == sec
                        && self.matches(&q, &self.name_of(&g.exe, &g.name), &g.exe, None)
                        || (g.sec == sec && !q.is_empty() && g.procs.iter().any(|&i| s.procs[i].pid.to_string().starts_with(&q)))
                })
                .collect();
            if gs.is_empty() {
                continue;
            }
            gs.sort_by(|&a, &b| {
                let (a, b) = (&self.groups[a], &self.groups[b]);
                let o = match self.sort.0 {
                    SortCol::Cpu => a.cpu.total_cmp(&b.cpu),
                    SortCol::Mem => a.mem.cmp(&b.mem),
                    SortCol::Disk => a.disk.total_cmp(&b.disk),
                    SortCol::Gpu => a.gpu.total_cmp(&b.gpu),
                    _ => self.name_of(&a.exe, &a.name).to_lowercase().cmp(&self.name_of(&b.exe, &b.name).to_lowercase()),
                };
                if self.sort.1 { o.reverse() } else { o }
            });
            rows.push(Row::section(format!("{title} ({})", gs.len())));
            refs.push(None);
            for gi in gs {
                let g = &self.groups[gi];
                let n = g.procs.len();
                let open = n > 1 && self.expanded.contains(&g.key);
                let name = self.name_of(&g.exe, &g.name);
                rows.push(Row {
                    section: None,
                    icon: Some(g.exe.clone()),
                    level: 0,
                    chevron: (n > 1).then_some(open),
                    name: if n > 1 { format!("{name} ({n})") } else { name },
                    sub: String::new(),
                    cells: self.proc_cells(g.cpu, g.mem, g.disk, g.gpu),
                    selected: self.sel == Some(Sel::Group(g.key.clone())),
                    dim: false,
                    tip: (!g.exe.is_empty()).then(|| g.exe.clone()),
                });
                refs.push(Some((gi, None)));
                if open {
                    let mut ps: Vec<&Proc> = g.procs.iter().map(|&i| &s.procs[i]).collect();
                    self.sort_procs(&mut ps, self.sort);
                    for p in ps {
                        rows.push(Row {
                            section: None,
                            icon: Some(p.exe.clone()),
                            level: 1,
                            chevron: None,
                            name: self.name_of(&p.exe, &p.name),
                            sub: format!("PID {}", p.pid),
                            cells: self.proc_cells(p.cpu, p.mem, p.disk, p.gpu),
                            selected: self.sel == Some(Sel::Pid(p.pid)),
                            dim: false,
                            tip: None,
                        });
                        refs.push(Some((gi, Some(p.pid))));
                    }
                }
            }
        }
        if rows.is_empty() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| ui.label(egui::RichText::new("No processes match your search.").color(pal.faint)));
            for a in acts {
                self.apply(a);
            }
            return;
        }

        let groups = &self.groups;
        let procs = &s.procs;
        let names: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
        let mut menu = |ui: &mut Ui, i: usize| {
            let Some((gi, pid)) = refs[i] else { return };
            let g = &groups[gi];
            let pids: Vec<u32> = match pid {
                Some(p) => vec![p],
                None => g.procs.iter().map(|&k| procs[k].pid).collect(),
            };
            let exe = pid.and_then(|p| procs.iter().find(|x| x.pid == p)).map(|x| x.exe.clone()).unwrap_or(g.exe.clone());
            if ui.button("End task").clicked() {
                acts.push(Action::End(pids.clone(), names[i].clone(), g.sec == 2));
                ui.close();
            }
            if pid.is_none() && g.procs.len() > 1 {
                let open = self.expanded.contains(&g.key);
                if ui.button(if open { "Collapse" } else { "Expand" }).clicked() {
                    acts.push(Action::Toggle(g.key.clone()));
                    ui.close();
                }
            }
            ui.menu_button("Set priority", |ui| {
                let cur = win::get_priority(pids[0]);
                for (label, class) in win::PRIORITIES {
                    let mark = if cur == Some(class) { "\u{2713}  " } else { "      " };
                    if ui.button(format!("{mark}{label}")).clicked() {
                        acts.push(Action::Priority(pids.clone(), class));
                        ui.close();
                    }
                }
            });
            ui.separator();
            if !exe.is_empty() && ui.button("Open file location").clicked() {
                acts.push(Action::Open(exe.clone()));
                ui.close();
            }
            if ui.button("Search online").clicked() {
                acts.push(Action::Search(names[i].clone()));
                ui.close();
            }
            if !exe.is_empty() && ui.button("Copy file path").clicked() {
                acts.push(Action::Copy(exe.clone()));
                ui.close();
            }
        };
        let ev = table(ui, "procs", &cols, &rows, &self.meta, pal, &mut menu);
        if let Some(i) = ev.click {
            if let Some((gi, pid)) = refs[i] {
                self.sel = Some(match pid {
                    Some(p) => Sel::Pid(p),
                    None => Sel::Group(self.groups[gi].key.clone()),
                });
            }
        }
        for i in [ev.chev, ev.dbl].into_iter().flatten() {
            if let Some((gi, None)) = refs[i] {
                if self.groups[gi].procs.len() > 1 {
                    acts.push(Action::Toggle(self.groups[gi].key.clone()));
                }
            }
        }
        if ui.input(|i| i.key_pressed(egui::Key::Delete)) && !ui.ctx().egui_wants_keyboard_input() {
            if let Some((p, l, w)) = sel_pids {
                acts.push(Action::End(p, l, w));
            }
        }
        for a in acts {
            self.apply(a);
        }
    }

    fn page_details(&mut self, ui: &mut Ui, pal: &Pal) {
        let s = self.snap.clone();
        let sel_pid = match self.sel {
            Some(Sel::Pid(p)) => s.procs.iter().find(|x| x.pid == p).map(|x| (x.pid, self.name_of(&x.exe, &x.name), x.exe.clone())),
            _ => None,
        };
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
        let mut acts: Vec<Action> = Vec::new();
        page_header(ui, pal, "Details", |ui| {
            if cmd_btn(ui, pal, G_END, "End task", sel_pid.is_some()) {
                if let Some((p, l, e)) = sel_pid.clone() {
                    acts.push(Action::End(vec![p], l, e.is_empty() || e.to_lowercase().starts_with(&windir)));
                }
            }
            if cmd_btn(ui, pal, G_RUN, "Run new task", true) {
                self.run_open = true;
            }
        });
        let cols = [
            col("Name", 0.0, false, String::new(), Some(SortCol::Name)),
            col("PID", 74.0, true, String::new(), Some(SortCol::Pid)),
            col("CPU", 70.0, true, format!("{:.0}%", s.cpu), Some(SortCol::Cpu)),
            col("Memory", 112.0, true, String::new(), Some(SortCol::Mem)),
            col("Disk", 90.0, true, String::new(), Some(SortCol::Disk)),
            col("GPU", 66.0, true, format!("{:.0}%", s.gpu), Some(SortCol::Gpu)),
            col("GPU memory", 110.0, true, String::new(), Some(SortCol::GpuMem)),
        ];
        if let Some(c) = header(ui, &cols, self.dsort, pal) {
            Self::click_sort(&mut self.dsort, c);
        }
        let q = self.search.trim().to_lowercase();
        let mut ps: Vec<&Proc> = s.procs.iter().filter(|p| self.matches(&q, &p.name, &p.exe, Some(p.pid))).collect();
        self.sort_procs(&mut ps, self.dsort);
        let total = s.mem.total;
        let rows: Vec<Row> = ps
            .iter()
            .map(|p| Row {
                section: None,
                icon: Some(p.exe.clone()),
                level: 0,
                chevron: None,
                name: p.name.clone(),
                sub: self.meta.get(&p.exe).and_then(|m| m.desc.clone()).unwrap_or_default(),
                cells: vec![
                    (p.pid.to_string(), 0.0),
                    (fmt_pct(p.cpu), heat_cpu(p.cpu)),
                    (fmt_mb(p.mem), heat_mem(p.mem, total)),
                    (fmt_rate(p.disk), heat_disk(p.disk)),
                    (fmt_pct(p.gpu), heat_cpu(p.gpu)),
                    (if p.gpu_mem > 0 { fmt_mb(p.gpu_mem) } else { "0 MB".into() }, 0.0),
                ],
                selected: self.sel == Some(Sel::Pid(p.pid)),
                dim: false,
                tip: (!p.exe.is_empty()).then(|| p.exe.clone()),
            })
            .collect();
        let pids: Vec<(u32, String, String)> = ps.iter().map(|p| (p.pid, p.name.clone(), p.exe.clone())).collect();
        let mut menu = |ui: &mut Ui, i: usize| {
            let (pid, name, exe) = &pids[i];
            if ui.button("End task").clicked() {
                acts.push(Action::End(vec![*pid], name.clone(), exe.is_empty() || exe.to_lowercase().starts_with(&windir)));
                ui.close();
            }
            ui.menu_button("Set priority", |ui| {
                let cur = win::get_priority(*pid);
                for (label, class) in win::PRIORITIES {
                    let mark = if cur == Some(class) { "\u{2713}  " } else { "      " };
                    if ui.button(format!("{mark}{label}")).clicked() {
                        acts.push(Action::Priority(vec![*pid], class));
                        ui.close();
                    }
                }
            });
            ui.separator();
            if !exe.is_empty() && ui.button("Open file location").clicked() {
                acts.push(Action::Open(exe.clone()));
                ui.close();
            }
            if ui.button("Search online").clicked() {
                acts.push(Action::Search(name.clone()));
                ui.close();
            }
            if ui.button("Copy PID").clicked() {
                acts.push(Action::Copy(pid.to_string()));
                ui.close();
            }
        };
        let ev = table(ui, "details", &cols, &rows, &self.meta, pal, &mut menu);
        if let Some(i) = ev.click {
            self.sel = Some(Sel::Pid(pids[i].0));
        }
        if ui.input(|i| i.key_pressed(egui::Key::Delete)) && !ui.ctx().egui_wants_keyboard_input() {
            if let Some((p, l, e)) = sel_pid {
                acts.push(Action::End(vec![p], l, e.is_empty() || e.to_lowercase().starts_with(&windir)));
            }
        }
        for a in acts {
            self.apply(a);
        }
    }

    fn page_startup(&mut self, ui: &mut Ui, pal: &Pal) {
        if self.startup.is_empty() {
            self.startup = startup::load();
            let exes: Vec<String> = self.startup.iter().map(|i| i.exe.clone()).collect();
            for e in exes {
                self.want_meta(&e);
            }
        }
        let sel = match &self.sel {
            Some(Sel::Startup(n)) => self.startup.iter().find(|i| &i.name == n).cloned(),
            _ => None,
        };
        let mut acts: Vec<Action> = Vec::new();
        page_header(ui, pal, "Startup apps", |ui| {
            if let Some(it) = &sel {
                let (g, l) = if it.enabled { (G_END, "Disable") } else { (G_ON, "Enable") };
                if cmd_btn(ui, pal, g, l, true) {
                    acts.push(Action::StartupSet(it.name.clone(), !it.enabled));
                }
                if cmd_btn(ui, pal, G_FOLDER, "Open file location", true) {
                    acts.push(Action::Open(it.exe.clone()));
                }
            } else {
                cmd_btn(ui, pal, G_END, "Disable", false);
            }
            if cmd_btn(ui, pal, G_REFRESH, "Refresh", true) {
                self.startup.clear();
            }
        });
        let enabled = self.startup.iter().filter(|i| i.enabled).count();
        ui.label(egui::RichText::new(format!("{enabled} of {} apps start with Windows.", self.startup.len())).size(13.0).color(pal.faint));
        ui.add_space(4.0);
        let cols = [
            col("Name", 0.0, false, String::new(), Some(SortCol::Name)),
            col("Publisher", 190.0, false, String::new(), Some(SortCol::Publisher)),
            col("Status", 96.0, false, String::new(), Some(SortCol::Status)),
            col("Where it's set", 180.0, false, String::new(), Some(SortCol::Source)),
        ];
        if let Some(c) = header(ui, &cols, self.ssort, pal) {
            Self::click_sort(&mut self.ssort, c);
        }
        let q = self.search.trim().to_lowercase();
        let company = |e: &str| self.meta.get(e).and_then(|m| m.company.clone()).unwrap_or_default();
        let disp = |i: &startup::Item| -> String {
            self.meta.get(&i.exe).and_then(|m| m.desc.clone()).filter(|d| d.len() > 1 && !i.exe.ends_with(".lnk")).unwrap_or(i.name.clone())
        };
        let mut items: Vec<&startup::Item> = self.startup.iter().filter(|i| self.matches(&q, &i.name, &i.command, None)).collect();
        let ss = self.ssort;
        items.sort_by(|a, b| {
            let o = match ss.0 {
                SortCol::Publisher => company(&a.exe).to_lowercase().cmp(&company(&b.exe).to_lowercase()),
                SortCol::Status => b.enabled.cmp(&a.enabled),
                SortCol::Source => a.source.cmp(b.source),
                _ => disp(a).to_lowercase().cmp(&disp(b).to_lowercase()),
            };
            if ss.1 { o.reverse() } else { o }
        });
        let rows: Vec<Row> = items
            .iter()
            .map(|i| Row {
                section: None,
                icon: Some(i.exe.clone()),
                level: 0,
                chevron: None,
                name: disp(i),
                sub: String::new(),
                cells: vec![
                    (company(&i.exe), 0.0),
                    ((if i.enabled { "Enabled" } else { "Disabled" }).into(), 0.0),
                    (i.source.to_string(), 0.0),
                ],
                selected: self.sel == Some(Sel::Startup(i.name.clone())),
                dim: !i.enabled,
                tip: Some(i.command.clone()),
            })
            .collect();
        let keys: Vec<(String, bool, String)> = items.iter().map(|i| (i.name.clone(), i.enabled, i.exe.clone())).collect();
        let mut menu = |ui: &mut Ui, i: usize| {
            let (name, on, exe) = &keys[i];
            if ui.button(if *on { "Disable" } else { "Enable" }).clicked() {
                acts.push(Action::StartupSet(name.clone(), !on));
                ui.close();
            }
            if ui.button("Open file location").clicked() {
                acts.push(Action::Open(exe.clone()));
                ui.close();
            }
            if ui.button("Search online").clicked() {
                acts.push(Action::Search(name.clone()));
                ui.close();
            }
        };
        let ev = table(ui, "startup", &cols, &rows, &self.meta, pal, &mut menu);
        if let Some(i) = ev.click {
            self.sel = Some(Sel::Startup(keys[i].0.clone()));
        }
        if let Some(i) = ev.dbl {
            acts.push(Action::StartupSet(keys[i].0.clone(), !keys[i].1));
        }
        for a in acts {
            self.apply(a);
        }
    }

    fn page_performance(&mut self, ui: &mut Ui, pal: &Pal) {
        let s = self.snap.clone();
        let st = &self.st;
        // keep the selection valid as devices come and go
        let valid = match &self.pitem {
            PItem::Disk(n) => s.disks.iter().any(|d| &d.name == n),
            PItem::Net(n) => s.nets.iter().any(|d| &d.name == n),
            _ => true,
        };
        if !valid {
            self.pitem = PItem::Cpu;
        }
        let used = s.mem.total.saturating_sub(s.mem.avail);
        let ghz = st.base_mhz * s.mhz as f64 / 100.0 / 1000.0;
        let mut items: Vec<(PItem, String, String, Color32, VecDeque<f32>, f32)> = vec![
            (PItem::Cpu, "CPU".into(), format!("{:.0}%  {:.2} GHz", s.cpu, ghz), c_cpu(), self.hist.cpu.clone(), 100.0),
            (
                PItem::Mem,
                "Memory".into(),
                format!("{:.1}/{:.1} GB ({:.0}%)", used as f64 / 1073741824.0, s.mem.total as f64 / 1073741824.0, used as f64 / s.mem.total.max(1) as f64 * 100.0),
                c_mem(),
                self.hist.mem.clone(),
                100.0,
            ),
        ];
        for d in &s.disks {
            let h = self.hist.disk.get(&d.name).map(|x| x[0].clone()).unwrap_or_default();
            items.push((PItem::Disk(d.name.clone()), d.name.clone(), format!("{:.0}%", d.active), c_disk(), h, 100.0));
        }
        for n in &s.nets {
            let h = self.hist.net.get(&n.name).map(|x| x[0].clone()).unwrap_or_default();
            let mx = h.iter().cloned().fold(0.0, f32::max);
            items.push((PItem::Net(n.name.clone()), n.name.clone(), format!("S: {}  R: {}", fmt_bits(n.tx), fmt_bits(n.rx)), c_net(), h, nice_max(mx, 12_500.0)));
        }
        items.push((PItem::Gpu, "GPU 0".into(), format!("{}\n{:.0}%", short_gpu(&st.gpu_name), s.gpu), c_gpu(), self.hist.gpu.clone(), 100.0));

        let avail = ui.available_size();
        ui.horizontal_top(|ui| {
            // device list
            egui::ScrollArea::vertical().id_salt("plist").max_width(236.0).auto_shrink([true, false]).show(ui, |ui| {
                ui.set_width(228.0);
                ui.add_space(6.0);
                for (it, title, sub, c, h, max) in &items {
                    let (rect, resp) = ui.allocate_exact_size(vec2(224.0, 66.0), Sense::click());
                    let p = ui.painter().clone();
                    if *it == self.pitem {
                        p.rect_filled(rect, 6.0, pal.sel);
                        p.rect_filled(Rect::from_center_size(pos2(rect.left() + 1.5, rect.center().y), vec2(3.0, 18.0)), 1.5, pal.accent);
                    } else if resp.hovered() {
                        p.rect_filled(rect, 6.0, pal.hover);
                    }
                    let gr = Rect::from_min_size(rect.min + vec2(8.0, 10.0), vec2(66.0, 46.0));
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(gr));
                    graph(&mut child, gr.size(), &[(h, *c)], *max, pal, false);
                    p.text(pos2(gr.right() + 12.0, rect.top() + 20.0), Align2::LEFT_CENTER, title, semibold(14.0), pal.text);
                    let tp = p.with_clip_rect(Rect::from_x_y_ranges(gr.right()..=rect.right() - 4.0, rect.y_range()));
                    for (k, line) in sub.lines().enumerate() {
                        tp.text(pos2(gr.right() + 12.0, rect.top() + 39.0 + k as f32 * 15.0), Align2::LEFT_CENTER, line, FontId::proportional(12.5), pal.faint);
                    }
                    if resp.clicked() {
                        self.pitem = it.clone();
                    }
                    ui.add_space(2.0);
                }
            });
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.set_width((avail.x - 250.0).max(300.0));
                egui::ScrollArea::vertical().id_salt("pdetail").auto_shrink([false, false]).show(ui, |ui| {
                    self.perf_detail(ui, pal, &s);
                });
            });
        });
    }

    fn perf_title(ui: &mut Ui, pal: &Pal, title: &str, right: &str) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(title).font(semibold(26.0)).color(pal.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(14.0);
                ui.label(egui::RichText::new(right).size(15.0).color(pal.text));
            });
        });
    }

    fn axis(ui: &mut Ui, pal: &Pal, left: &str, right: &str) {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(left).size(12.5).color(pal.faint));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(14.0);
                ui.label(egui::RichText::new(right).size(12.5).color(pal.faint));
            });
        });
    }

    fn perf_detail(&mut self, ui: &mut Ui, pal: &Pal, s: &Snapshot) {
        let w = ui.available_width() - 14.0;
        let gh = (ui.available_height() - 250.0).clamp(150.0, 420.0);
        let st = &self.st;
        match self.pitem.clone() {
            PItem::Cpu => {
                Self::perf_title(ui, pal, "CPU", &st.cpu_name);
                ui.horizontal(|ui| {
                    if ui.selectable_label(!self.logical_view, "Overall utilization").clicked() {
                        self.logical_view = false;
                    }
                    if ui.selectable_label(self.logical_view, "Logical processors").clicked() {
                        self.logical_view = true;
                    }
                });
                Self::axis(ui, pal, "% Utilization over 60 seconds", "100%");
                if self.logical_view && !self.hist.cores.is_empty() {
                    let n = self.hist.cores.len();
                    let per_row = (n as f32).sqrt().ceil().max(1.0) as usize;
                    let per_row = if n > 8 { per_row.max(4) * if w > 700.0 { 2 } else { 1 } } else { per_row };
                    let per_row = per_row.min(n).max(1);
                    let rows = n.div_ceil(per_row);
                    let cw = (w - (per_row - 1) as f32 * 4.0) / per_row as f32;
                    let ch = ((gh - (rows - 1) as f32 * 4.0) / rows as f32).max(36.0);
                    for r in 0..rows {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for c in 0..per_row {
                                let i = r * per_row + c;
                                if i < n {
                                    graph(ui, vec2(cw, ch), &[(&self.hist.cores[i], c_cpu())], 100.0, pal, false);
                                }
                            }
                        });
                        ui.add_space(4.0 - ui.spacing().item_spacing.y);
                    }
                } else {
                    graph(ui, vec2(w, gh), &[(&self.hist.cpu, c_cpu())], 100.0, pal, true);
                }
                Self::axis(ui, pal, "60 seconds", "0");
                ui.add_space(8.0);
                let threads: u32 = s.mem.threads;
                ui.horizontal_wrapped(|ui| {
                    stat(ui, pal, "Utilization", &format!("{:.0}%", s.cpu));
                    stat(ui, pal, "Speed", &format!("{:.2} GHz", st.base_mhz * s.mhz as f64 / 100.0 / 1000.0));
                    stat(ui, pal, "Processes", &s.mem.procs.to_string());
                    stat(ui, pal, "Threads", &thousands(threads as f64, 0));
                    stat(ui, pal, "Handles", &thousands(s.mem.handles as f64, 0));
                    stat(ui, pal, "Up time", &fmt_uptime(s.uptime));
                });
                ui.add_space(6.0);
                kv(ui, pal, "Base speed:", &format!("{:.2} GHz", st.base_mhz / 1000.0));
                kv(ui, pal, "Cores:", &st.cores.to_string());
                kv(ui, pal, "Logical processors:", &st.logical.to_string());
            }
            PItem::Mem => {
                let m = &s.mem;
                Self::perf_title(ui, pal, "Memory", &fmt_gb(m.total));
                Self::axis(ui, pal, "Memory usage", &fmt_gb(m.total));
                graph(ui, vec2(w, gh), &[(&self.hist.mem, c_mem())], 100.0, pal, true);
                Self::axis(ui, pal, "60 seconds", "0");
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Memory composition").size(12.5).color(pal.faint));
                let used = m.total.saturating_sub(m.avail);
                let cached = m.cached.min(m.avail);
                let (rect, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
                let p = ui.painter();
                let x1 = rect.left() + rect.width() * (used as f32 / m.total.max(1) as f32);
                let x2 = x1 + rect.width() * (cached as f32 / m.total.max(1) as f32);
                p.rect_filled(Rect::from_x_y_ranges(rect.left()..=x1, rect.y_range()), 0.0, c_mem().gamma_multiply(0.55));
                p.rect_filled(Rect::from_x_y_ranges(x1..=x2, rect.y_range()), 0.0, c_mem().gamma_multiply(0.18));
                p.rect_stroke(rect, 0.0, Stroke::new(1.0, c_mem()), StrokeKind::Inside);
                p.line_segment([pos2(x1, rect.top()), pos2(x1, rect.bottom())], Stroke::new(1.0, c_mem()));
                if used as f32 / m.total.max(1) as f32 > 0.12 {
                    p.text(pos2(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, format!("In use {}", fmt_gb(used)), FontId::proportional(12.5), pal.text);
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    stat(ui, pal, "In use", &fmt_gb(used));
                    stat(ui, pal, "Available", &fmt_gb(m.avail));
                    stat(ui, pal, "Committed", &format!("{:.1}/{:.1} GB", m.commit as f64 / 1073741824.0, m.commit_limit as f64 / 1073741824.0));
                    stat(ui, pal, "Cached", &fmt_gb(m.cached));
                    stat(ui, pal, "Paged pool", &fmt_mb(m.paged));
                    stat(ui, pal, "Non-paged pool", &fmt_mb(m.nonpaged));
                });
            }
            PItem::Disk(name) => {
                let Some(d) = s.disks.iter().find(|d| d.name == name) else { return };
                let h = self.hist.disk.get(&name);
                let empty = VecDeque::new();
                let (act, rd, wr) = match h {
                    Some(x) => (&x[0], &x[1], &x[2]),
                    None => (&empty, &empty, &empty),
                };
                Self::perf_title(ui, pal, &name, "");
                Self::axis(ui, pal, "Active time", "100%");
                graph(ui, vec2(w, gh * 0.62), &[(act, c_disk())], 100.0, pal, true);
                Self::axis(ui, pal, "60 seconds", "0");
                let mx = nice_max(rd.iter().chain(wr.iter()).cloned().fold(0.0, f32::max), 1048576.0);
                Self::axis(ui, pal, "Disk transfer rate (read solid, write light)", &fmt_rate(mx as f64));
                graph(ui, vec2(w, gh * 0.38), &[(rd, c_disk()), (wr, c_disk().gamma_multiply(0.5))], mx, pal, true);
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    stat(ui, pal, "Active time", &format!("{:.0}%", d.active));
                    stat(ui, pal, "Average response time", &format!("{:.1} ms", d.resp_ms));
                    stat(ui, pal, "Read speed", &fmt_rate(d.read));
                    stat(ui, pal, "Write speed", &fmt_rate(d.write));
                });
            }
            PItem::Net(name) => {
                let Some(n) = s.nets.iter().find(|d| d.name == name) else { return };
                let empty = VecDeque::new();
                let (rx, tx) = match self.hist.net.get(&name) {
                    Some(x) => (&x[0], &x[1]),
                    None => (&empty, &empty),
                };
                Self::perf_title(ui, pal, &name, &n.desc);
                let mx = nice_max(rx.iter().chain(tx.iter()).cloned().fold(0.0, f32::max), 12_500.0);
                Self::axis(ui, pal, "Throughput (receive solid, send light)", &fmt_bits(mx as f64));
                graph(ui, vec2(w, gh), &[(rx, c_net()), (tx, c_net().gamma_multiply(0.5))], mx, pal, true);
                Self::axis(ui, pal, "60 seconds", "0");
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    stat(ui, pal, "Send", &fmt_bits(n.tx));
                    stat(ui, pal, "Receive", &fmt_bits(n.rx));
                    stat(ui, pal, "Link speed", &fmt_speed(n.bw));
                });
            }
            PItem::Gpu => {
                Self::perf_title(ui, pal, "GPU 0", &st.gpu_name);
                let n = s.engines.len().max(1);
                let per_row = if n > 4 { 3 } else { 2 };
                let cw = (w - (per_row - 1) as f32 * 8.0) / per_row as f32;
                let eh = (gh * 0.42).max(80.0);
                let empty = VecDeque::new();
                for chunk in s.engines.chunks(per_row) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (k, v) in chunk {
                            ui.vertical(|ui| {
                                ui.set_width(cw);
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(engine_label(k)).size(12.5).color(pal.faint));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        ui.label(egui::RichText::new(format!("{v:.0}%")).size(12.5).color(pal.faint));
                                    });
                                });
                                graph(ui, vec2(cw, eh), &[(self.hist.eng.get(k).unwrap_or(&empty), c_gpu())], 100.0, pal, true);
                            });
                        }
                    });
                }
                ui.add_space(4.0);
                let total = st.gpu_total.max(1) as f32;
                Self::axis(ui, pal, "Dedicated GPU memory usage", &fmt_gb(st.gpu_total));
                graph(ui, vec2(w, (gh * 0.3).max(60.0)), &[(&self.hist.gpu_mem, c_gpu())], total, pal, true);
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    stat(ui, pal, "Utilization", &format!("{:.0}%", s.gpu));
                    stat(ui, pal, "Dedicated GPU memory", &format!("{:.1}/{:.1} GB", s.gpu_ded as f64 / 1073741824.0, st.gpu_total as f64 / 1073741824.0));
                    stat(ui, pal, "Shared GPU memory", &fmt_gb(s.gpu_shared));
                });
            }
        }
    }

    fn page_settings(&mut self, ui: &mut Ui, pal: &Pal) {
        page_header(ui, pal, "Settings", |_| {});
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(640.0);
            let sec = |ui: &mut Ui, t: &str| {
                ui.add_space(14.0);
                ui.label(egui::RichText::new(t).font(semibold(15.0)).color(pal.text));
                ui.add_space(2.0);
            };
            let mut changed = false;
            sec(ui, "Appearance");
            let mut pick: Option<u8> = None;
            if rf_theme::installed() {
                if ui.radio(self.settings.theme == 3, "Match Rusty Files").clicked() {
                    pick = Some(3);
                }
                if self.settings.theme == 3 {
                    let l = &self.look;
                    let theme = match l.pref {
                        Pref::System => "System",
                        Pref::Light => "Light",
                        Pref::Dark => "Dark",
                        Pref::Black => "Black",
                    };
                    let material = match l.backdrop {
                        1 => "Solid",
                        3 => "Acrylic",
                        4 => "Mica Alt",
                        _ => "Mica",
                    };
                    let folder = if l.theme_name.is_empty() { String::new() } else { format!(", {} colours", l.theme_name) };
                    let accent = if l.accent.is_some() { ", custom accent" } else { "" };
                    ui.label(egui::RichText::new(format!("Following Rusty Files: {theme}{folder}, {material}{accent}. Changes there show here at once.")).size(12.5).color(pal.faint));
                }
            }
            ui.horizontal(|ui| {
                for (i, l) in ["Use Windows setting", "Light", "Dark"].iter().enumerate() {
                    if ui.radio(self.settings.theme == i as u8, *l).clicked() {
                        pick = Some(i as u8);
                    }
                }
            });
            if let Some(t) = pick {
                self.settings.theme = t;
                let ctx = ui.ctx().clone();
                self.apply_look(&ctx);
                changed = true;
            }
            sec(ui, "Update speed");
            ui.horizontal_wrapped(|ui| {
                for (ms, l) in [(500u64, "High (twice a second)"), (1000, "Normal (every second)"), (4000, "Low (every 4 seconds)"), (0, "Paused")] {
                    if ui.radio(self.settings.interval == ms, l).clicked() {
                        self.settings.interval = ms;
                        self.shared.interval.store(ms, Ordering::Relaxed);
                        changed = true;
                    }
                }
            });
            sec(ui, "Window");
            if ui.checkbox(&mut self.settings.on_top, "Always on top").changed() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.settings.on_top {
                    egui::WindowLevel::AlwaysOnTop
                } else {
                    egui::WindowLevel::Normal
                }));
                changed = true;
            }
            ui.horizontal(|ui| {
                ui.label("Open on");
                egui::ComboBox::from_id_salt("startpage").selected_text(self.settings.page.title()).show_ui(ui, |ui| {
                    for p in [Page::Processes, Page::Performance, Page::Startup, Page::Details] {
                        if ui.selectable_label(self.settings.page == p, p.title()).clicked() {
                            self.settings.page = p;
                            changed = true;
                        }
                    }
                });
            });

            sec(ui, "Ctrl+Shift+Esc");
            let ifeo = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\taskmgr.exe";
            let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let cur = win::reg_string(win::HKLM, ifeo, "Debugger").unwrap_or_default();
            let ours = !cur.is_empty() && cur.trim_matches('"').eq_ignore_ascii_case(&exe);
            if ours {
                ui.label(egui::RichText::new("Ctrl+Shift+Esc and \"Task Manager\" open Rusty Tasks.").color(pal.text));
                if ui.button("Give them back to Windows Task Manager").clicked() {
                    win::shell("runas", "reg.exe", &format!("delete \"HKLM\\{ifeo}\" /v Debugger /f"), "");
                }
            } else {
                ui.label(egui::RichText::new("Ctrl+Shift+Esc opens Windows Task Manager.").color(pal.text));
                if ui.button("Open Rusty Tasks with Ctrl+Shift+Esc instead").clicked() {
                    win::shell("runas", "reg.exe", &format!("add \"HKLM\\{ifeo}\" /v Debugger /t REG_SZ /d \"\\\"{exe}\\\"\" /f"), "");
                }
            }
            ui.label(egui::RichText::new("Windows asks for permission. Windows Task Manager stays installed either way.").size(12.5).color(pal.faint));

            sec(ui, "Administrator");
            if self.elevated {
                ui.label(egui::RichText::new(format!("{G_SHIELD}")).font(icons(14.0)).color(pal.accent));
                ui.label("Running as administrator: you can end and change any process.");
            } else {
                ui.label("Some system processes can only be ended or changed as administrator.");
                if ui.button("Restart as administrator").clicked() {
                    if win::shell("runas", &exe, "--restarted", "") {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }

            sec(ui, "About");
            let me = self.snap.procs.iter().find(|p| p.pid == self.me);
            ui.label(format!("Rusty Tasks {} · written in Rust", env!("CARGO_PKG_VERSION")));
            if let Some(m) = me {
                ui.label(egui::RichText::new(format!("Right now it uses {} of memory and {} CPU.", fmt_mb(m.mem), fmt_pct(m.cpu))).color(pal.faint));
            }
            if changed {
                self.settings.save();
            }
        });
    }

    fn nav(&mut self, ui: &mut Ui, pal: &Pal) {
        let open = self.settings.nav_open;
        let w = if open { 200.0 } else { 48.0 };
        let item = |ui: &mut Ui, glyph: &str, label: &str, selected: bool| -> bool {
            let (rect, resp) = ui.allocate_exact_size(vec2(w - 8.0, 40.0), Sense::click());
            let p = ui.painter();
            if selected {
                p.rect_filled(rect, 5.0, pal.sel);
                p.rect_filled(Rect::from_center_size(pos2(rect.left() + 1.5, rect.center().y), vec2(3.0, 16.0)), 1.5, pal.accent);
            } else if resp.hovered() {
                p.rect_filled(rect, 5.0, pal.hover);
            }
            p.text(pos2(rect.left() + 20.0, rect.center().y), Align2::CENTER_CENTER, glyph, icons(16.0), pal.text);
            if open {
                p.text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), pal.text);
            }
            let clicked = resp.clicked();
            if !open {
                resp.on_hover_text(label);
            }
            clicked
        };
        ui.add_space(4.0);
        if item(ui, G_MENU, "", false) {
            self.settings.nav_open = !open;
            self.settings.save();
        }
        ui.add_space(4.0);
        for p in [Page::Processes, Page::Performance, Page::Startup, Page::Details] {
            if item(ui, p.glyph(), p.title(), self.page == p) {
                self.page = p;
            }
            ui.add_space(2.0);
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(8.0);
            if item(ui, G_SETTINGS, "Settings", self.page == Page::Settings) {
                self.page = Page::Settings;
            }
        });
    }

    fn top(&mut self, ui: &mut Ui, pal: &Pal) {
        let rect = ui.max_rect();
        ui.horizontal_centered(|ui| {
            ui.add_space(12.0);
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(vec2(20.0, 20.0)));
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Rusty Tasks").size(13.5).color(pal.text));
            if self.elevated {
                ui.label(egui::RichText::new("Administrator").size(12.0).color(pal.faint));
            }
        });
        let sw = (rect.width() * 0.42).clamp(220.0, 460.0);
        let sr = Rect::from_center_size(pos2(rect.center().x + 40.0, rect.center().y), vec2(sw, 32.0));
        let p = ui.painter();
        p.rect_filled(sr, 6.0, pal.tile);
        p.rect_stroke(sr, 6.0, Stroke::new(1.0, pal.border), StrokeKind::Inside);
        p.line_segment([pos2(sr.left() + 6.0, sr.bottom() - 0.5), pos2(sr.right() - 6.0, sr.bottom() - 0.5)], Stroke::new(1.0, pal.faint.gamma_multiply(0.6)));
        p.text(pos2(sr.left() + 16.0, sr.center().y), Align2::CENTER_CENTER, G_SEARCH, icons(13.0), pal.faint);
        let er = Rect::from_min_max(pos2(sr.left() + 30.0, sr.top() + 4.0), pos2(sr.right() - 8.0, sr.bottom() - 4.0));
        let te = egui::TextEdit::singleline(&mut self.search)
            .id(self.search_id)
            .frame(egui::Frame::NONE)
            .hint_text("Type a name, publisher, or PID to search")
            
            .desired_width(er.width());
        let r = ui.put(er, te);
        if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.search.clear();
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context, pal: &Pal) {
        if self.run_open {
            let mut close = false;
            let mut go = false;
            egui::Modal::new(egui::Id::new("run")).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(egui::RichText::new("Create new task").font(semibold(18.0)));
                ui.add_space(4.0);
                ui.label(egui::RichText::new("Type the name of a program, folder, document, or website.").color(pal.faint));
                ui.add_space(6.0);
                let r = ui.add(egui::TextEdit::singleline(&mut self.run_text).desired_width(f32::INFINITY).hint_text("e.g. notepad"));
                r.request_focus();
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    go = true;
                }
                ui.checkbox(&mut self.run_admin, "Create this task with administrative privileges");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("  OK  ").clicked() {
                        go = true;
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        close = true;
                    }
                });
            });
            if go {
                let t = self.run_text.trim().to_string();
                if !t.is_empty() {
                    let (f, args) = if let Some(rest) = t.strip_prefix('"') {
                        match rest.split_once('"') {
                            Some((a, b)) => (a.to_string(), b.trim().to_string()),
                            None => (rest.to_string(), String::new()),
                        }
                    } else if std::path::Path::new(&t).exists() {
                        (t.clone(), String::new())
                    } else {
                        match t.split_once(' ') {
                            Some((a, b)) => (a.to_string(), b.to_string()),
                            None => (t.clone(), String::new()),
                        }
                    };
                    if win::shell(if self.run_admin { "runas" } else { "open" }, &f, &args, "") {
                        close = true;
                        self.run_text.clear();
                    } else {
                        self.toast(format!("Windows couldn't find \"{t}\"."));
                    }
                }
            }
            if close {
                self.run_open = false;
            }
        }
        if let Some(c) = &self.confirm {
            let label = c.label.clone();
            let mut decide: Option<bool> = None;
            egui::Modal::new(egui::Id::new("confirm")).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(egui::RichText::new(format!("End {label}?")).font(semibold(18.0)));
                ui.add_space(4.0);
                ui.label("This is part of Windows. Ending it can make Windows unstable, close other apps, or need a restart.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("End process").clicked() {
                        decide = Some(true);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        decide = Some(false);
                    }
                });
            });
            if let Some(d) = decide {
                let c = self.confirm.take().unwrap();
                if d {
                    self.kill_now(c.pids, c.label);
                }
            }
        }
        if let Some((t, at)) = &self.toast {
            let age = at.elapsed();
            if age > Duration::from_secs(6) {
                self.toast = None;
            } else {
                let t = t.clone();
                egui::Area::new(egui::Id::new("toast")).anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -16.0)).show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0, pal.border))
                        .corner_radius(8)
                        .inner_margin(egui::Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            ui.set_max_width(380.0);
                            ui.label(egui::RichText::new(t).color(pal.text));
                        });
                });
                ctx.request_repaint_after(Duration::from_secs(6) - age);
            }
        }
    }
}

fn short_gpu(n: &str) -> String {
    n.replace("AMD Radeon ", "Radeon ").replace("NVIDIA GeForce ", "GeForce ")
}

fn engine_label(k: &str) -> &str {
    match k {
        "VideoDecode" => "Video Decode",
        "VideoEncode" => "Video Encode",
        "VideoProcessing" => "Video Processing",
        k => k,
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let latest = self.shared.snap.lock().unwrap().clone();
        if let Some(s) = latest {
            if !Arc::ptr_eq(&s, &self.snap) {
                self.ingest(s);
            }
        }
        while let Ok(m) = self.icon_rx.try_recv() {
            let tex = m.img.map(|(sz, px)| {
                ctx.load_texture(format!("ico:{}", m.path), egui::ColorImage::from_rgba_unmultiplied([sz, sz], &px), egui::TextureOptions::LINEAR)
            });
            self.pending.remove(&m.path);
            self.meta.insert(m.path, Meta { tex, desc: m.desc, company: m.company });
        }
        if let Some(c) = self.copy_pending.take() {
            ctx.copy_text(c);
        }
        // follow Rusty Files: its settings.toml changed (theme, material, accent)
        if self.settings.theme == 3 && self.look_check.elapsed() > Duration::from_millis(1000) {
            self.look_check = Instant::now();
            if rf_theme::stamp() != self.look_stamp {
                self.apply_look(ctx);
            }
        }
        if self.settings.theme == 3 {
            ctx.request_repaint_after(Duration::from_millis(1100));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let pal = Pal::new(ui.visuals().dark_mode, self.accent, &self.look, self.black);
        let want = (pal.dark, self.look.backdrop);
        if self.applied != Some(want) {
            if let Some(h) = self.hwnd {
                win::apply_backdrop(h, want.0, want.1);
            }
            self.applied = Some(want);
        }
        ui.painter().rect_filled(ctx.content_rect(), 0.0, pal.window);

        // remember the window size
        if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
            if (r.width() - self.settings.w).abs() > 1.0 || (r.height() - self.settings.h).abs() > 1.0 {
                self.settings.w = r.width();
                self.settings.h = r.height();
                self.size_dirty = Some(Instant::now());
            }
        }
        if let Some(t) = self.size_dirty {
            if t.elapsed() > Duration::from_millis(800) {
                self.settings.save();
                self.size_dirty = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(850));
            }
        }

        // keyboard
        if ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::F)) {
            ctx.memory_mut(|m| m.request_focus(self.search_id));
        }
        if ui.input(|i| i.key_pressed(egui::Key::F5)) {
            self.shared.now.store(true, Ordering::Relaxed);
            if self.page == Page::Startup {
                self.startup.clear();
            }
        }

        egui::Panel::top("top").exact_size(52.0).frame(egui::Frame::NONE).show_separator_line(false).show(ui, |ui| {
            self.top(ui, &pal);
        });
        let nav_w = if self.settings.nav_open { 200.0 } else { 48.0 };
        egui::Panel::left("nav")
            .exact_size(nav_w)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 4, right: 4, top: 0, bottom: 0 }))
            .show(ui, |ui| self.nav(ui, &pal));
        egui::CentralPanel::no_frame()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter().add(egui::Shape::rect_filled(
                    r,
                    egui::CornerRadius { nw: 8, ne: 0, sw: 0, se: 0 },
                    pal.content,
                ));
                ui.painter().rect_stroke(r, egui::CornerRadius { nw: 8, ne: 0, sw: 0, se: 0 }, Stroke::new(1.0, pal.line), StrokeKind::Inside);
                let inner = r.shrink2(vec2(14.0, 6.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
                match self.page {
                    Page::Processes => self.page_processes(&mut child, &pal),
                    Page::Performance => self.page_performance(&mut child, &pal),
                    Page::Startup => self.page_startup(&mut child, &pal),
                    Page::Details => self.page_details(&mut child, &pal),
                    Page::Settings => self.page_settings(&mut child, &pal),
                }
            });
        self.dialogs(&ctx, &pal);
    }
}

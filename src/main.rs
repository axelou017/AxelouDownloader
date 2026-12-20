#![windows_subsystem = "windows"]

mod download;
mod link;
mod settings;
mod update;

use download::{Fmt, Handle, LocalModel, Opts, Quality, Shared, Upscale};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Id, Key,
    Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const BLACK: Color32 = Color32::BLACK;
const WHITE: Color32 = Color32::WHITE;
const GREY: Color32 = Color32::from_gray(150);
const LIGHT: Color32 = Color32::from_gray(232);

const TITLE: &str = "AXELOUDOWNLOADER";

const ICON: [&str; 16] = [
    "................",
    "................",
    ".......##.......",
    ".......##.......",
    ".......##.......",
    ".......##.......",
    "...##..##..##...",
    "....##.##.##....",
    ".....######.....",
    "......####......",
    ".......##.......",
    "................",
    "...##########...",
    "...##########...",
    "................",
    "................",
];

fn main() -> eframe::Result<()> {
    // Mode test caché : AXD_TEST_URL + AXD_TEST_FMT écrivent le résultat dans AXD_TEST_OUT.
    if let (Some(u), Some(out)) = (std::env::var_os("AXD_TEST_URL"), std::env::var_os("AXD_TEST_OUT")) {
        let fmt = std::env::var("AXD_TEST_FMT").ok().and_then(|k| Fmt::from_key(&k)).unwrap_or(Fmt::Mp3);
        let quality = std::env::var("AXD_TEST_Q").ok().and_then(|k| Quality::from_key(&k)).unwrap_or(Quality::Q1080);
        let playlist = std::env::var("AXD_TEST_PL").is_ok_and(|v| v == "1");
        let h: Handle = Arc::new(Mutex::new(Shared::default()));
        let upscale = std::env::var("AXD_TEST_UP").ok().and_then(|k| Upscale::from_key(&k)).unwrap_or(Upscale::Off);
        let api_key = std::env::var("AXD_TEST_API").ok().filter(|k| !k.is_empty());
        let name_tpl = std::env::var("AXD_TEST_NAME").unwrap_or_else(|_| download::DEFAULT_NAME.into());
        let target_mb = std::env::var("AXD_TEST_MB").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let model = std::env::var("AXD_TEST_MODEL").ok().and_then(|k| LocalModel::from_key(&k)).unwrap_or(LocalModel::Video);
        let opts = Opts { quality, playlist, upscale, model, api_key, name_tpl, target_mb };
        download::start(u.to_string_lossy().into(), fmt, opts, PathBuf::from(&out), h.clone());
        loop {
            std::thread::sleep(std::time::Duration::from_millis(200));
            let s = h.lock().unwrap();
            if let Some(r) = s.result.clone() {
                let txt = format!("{r:?}\nnote={}\n", s.note);
                let _ = std::fs::write(PathBuf::from(&out).join("result.txt"), txt);
                return Ok(());
            }
        }
    }
    // Mode test caché : AXD_TEST_UPDATE vérifie la dernière Release et l'installe sans fenêtre.
    if let Some(out) = std::env::var_os("AXD_TEST_UPDATE") {
        use update::UpdState;
        let st = update::new_state();
        let ctx = egui::Context::default();
        let wait = |st: &update::Upd| loop {
            std::thread::sleep(std::time::Duration::from_millis(200));
            let s = st.lock().unwrap().clone();
            if !matches!(s, UpdState::Checking | UpdState::Downloading(_)) {
                return s;
            }
        };
        update::check(st.clone(), ctx.clone());
        let mut s = wait(&st);
        let found = format!("{s:?}");
        if let UpdState::Available { url, .. } = s.clone() {
            update::install(st.clone(), url, ctx.clone());
            s = wait(&st);
        }
        let _ = std::fs::write(PathBuf::from(out), format!("check={found}\nfinal={s:?}\n"));
        return Ok(());
    }
    // Lien venu du navigateur (axeloudl://...) ou simple lancement.
    let incoming = std::env::args().skip(1).find_map(|a| link::parse_arg(&a));
    // Déjà ouverte ? On lui passe le lien (ou on la ramène devant) et on s'arrête.
    // Relancée juste après une mise à jour : l'ancienne instance se ferme, on attend son port.
    let updated = std::env::args().any(|a| a == "--updated");
    let ask = incoming.clone().unwrap_or(link::Incoming { url: String::new(), fmt: None });
    if !updated && link::send_to_running(&ask) {
        return Ok(());
    }
    let mut listener = link::bind();
    if updated {
        for _ in 0..40 {
            if listener.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
            listener = link::bind();
        }
    }
    link::register_protocol();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AxelouDownloader")
            .with_inner_size([980.0, 620.0])
            .with_min_inner_size([760.0, 500.0])
            .with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native(
        "AxelouDownloader",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, listener, incoming)))),
    )
}

fn icon() -> egui::IconData {
    let scale = 4;
    let size = 16 * scale;
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let on = ICON[y / scale].as_bytes()[x / scale] == b'#';
            let v = if on { 255 } else { 0 };
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    egui::IconData { rgba, width: size as u32, height: size as u32 }
}

/// Progression 0..1 découpée en `n` marches (pas de lissage, rendu pixel).
fn steps(t: f32, n: f32) -> f32 {
    (t.clamp(0.0, 1.0) * n).floor() / n
}

fn prog(now: f64, t0: f64, dur: f64) -> f32 {
    ((now - t0) / dur).clamp(0.0, 1.0) as f32
}

fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

fn title_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("title".into()))
}

struct Particle {
    pos: Pos2,
    vel: Vec2,
    size: f32,
}

#[derive(PartialEq)]
enum Phase {
    Idle,
    Running,
    Done { t: f64, file: Option<PathBuf>, size: Option<String> },
    Error { t: f64, msg: String },
    Cancelled { t: f64 },
}

struct App {
    url: String,
    fmt: Fmt,
    quality: Quality,
    playlist: bool,
    upscale: Upscale,
    model: LocalModel,
    api_key: Option<String>,
    /// Message bref sous la ligne de clé API (ex. « PRESSE-PAPIERS VIDE »).
    key_msg: Option<(f64, &'static str)>,
    out_dir: PathBuf,
    menu_open: bool,
    menu_t: f64,
    phase: Phase,
    shake_t: f64,
    shared: Handle,
    shown_pct: f32,
    burst_done: bool,
    particles: Vec<Particle>,
    /// Liens reçus du navigateur, pas encore traités.
    inbox: link::Inbox,
    /// Liens en attente pendant qu'un téléchargement tourne.
    queue: std::collections::VecDeque<link::Incoming>,
    settings_open: bool,
    settings_t: f64,
    /// Modèle du nom des fichiers.
    name_tpl: String,
    /// Poids max en Mo (0 = aucun).
    target_mb: u32,
    /// Saisie libre du poids max (vide = une des puces).
    target_txt: String,
    auto_update: bool,
    upd: update::Upd,
    upd_banner: bool,
    relaunched: bool,
}

impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        listener: Option<std::net::TcpListener>,
        incoming: Option<link::Incoming>,
    ) -> Self {
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert(
            "title".into(),
            Arc::new(FontData::from_static(include_bytes!("../assets/Silkscreen-Bold.ttf"))),
        );
        fonts.font_data.insert(
            "mono".into(),
            Arc::new(FontData::from_static(include_bytes!(
                "../assets/DepartureMono-Regular.otf"
            ))),
        );
        fonts
            .families
            .insert(FontFamily::Name("title".into()), vec!["title".into(), "mono".into()]);
        for fam in [FontFamily::Monospace, FontFamily::Proportional] {
            fonts.families.entry(fam).or_default().insert(0, "mono".into());
        }
        cc.egui_ctx.set_fonts(fonts);

        cc.egui_ctx.set_theme(egui::ThemePreference::Light);
        let mut v = egui::Visuals::light();
        v.panel_fill = WHITE;
        v.window_fill = WHITE;
        v.extreme_bg_color = WHITE;
        v.override_text_color = Some(BLACK);
        v.selection.bg_fill = BLACK;
        v.selection.stroke = Stroke::new(1.0, WHITE);
        v.text_cursor.stroke = Stroke::new(2.0, BLACK);
        cc.egui_ctx.all_styles_mut(|st| st.visuals = v.clone());

        let cfg = load_config();
        let inbox: link::Inbox = Arc::new(Mutex::new(incoming.into_iter().collect()));
        if let Some(l) = listener {
            link::serve(l, inbox.clone(), cc.egui_ctx.clone());
        }
        update::cleanup_old();
        let upd = update::new_state();
        if cfg.auto_update {
            update::check(upd.clone(), cc.egui_ctx.clone());
        }
        let target_txt = if target_is_chip(cfg.target_mb) { String::new() } else { cfg.target_mb.to_string() };
        Self {
            inbox,
            queue: Default::default(),
            url: String::new(),
            fmt: cfg.fmt,
            quality: cfg.quality,
            playlist: cfg.playlist,
            upscale: cfg.upscale,
            model: cfg.model,
            api_key: cfg.api_key,
            key_msg: None,
            out_dir: cfg.dir,
            menu_open: false,
            menu_t: 0.0,
            phase: Phase::Idle,
            shake_t: -10.0,
            shared: Arc::new(Mutex::new(Shared::default())),
            shown_pct: 0.0,
            burst_done: false,
            particles: Vec::new(),
            settings_open: std::env::var_os("AXD_SHOW_SETTINGS").is_some(),
            settings_t: 0.0,
            name_tpl: cfg.name_tpl,
            target_mb: cfg.target_mb,
            target_txt,
            auto_update: cfg.auto_update,
            upd,
            upd_banner: true,
            relaunched: false,
        }
    }

    fn start_download(&mut self, now: f64) {
        let url = self.url.trim().to_string();
        if url.is_empty() {
            self.shake_t = now;
            return;
        }
        self.shared = Arc::new(Mutex::new(Shared::default()));
        self.shown_pct = 0.0;
        self.burst_done = false;
        self.particles.clear();
        self.phase = Phase::Running;
        let opts = Opts {
            quality: self.quality,
            playlist: self.playlist,
            upscale: self.upscale,
            model: self.model,
            api_key: self.api_key.clone(),
            name_tpl: if self.name_tpl.trim().is_empty() { download::DEFAULT_NAME.into() } else { self.name_tpl.clone() },
            target_mb: self.target_mb,
        };
        download::start(url, self.fmt, opts, self.out_dir.clone(), self.shared.clone());
    }

    fn save(&self) {
        save_config(&Config {
            dir: self.out_dir.clone(),
            fmt: self.fmt,
            quality: self.quality,
            playlist: self.playlist,
            upscale: self.upscale,
            model: self.model,
            api_key: self.api_key.clone(),
            name_tpl: self.name_tpl.clone(),
            target_mb: self.target_mb,
            auto_update: self.auto_update,
        });
    }

    fn fmt_label(&self) -> String {
        if self.fmt == Fmt::Mp4 {
            if self.upscale == Upscale::Off {
                format!("MP4 {}", self.quality.name())
            } else {
                format!("MP4 {} + IA {}", self.quality.name(), self.upscale.name())
            }
        } else {
            self.fmt.name().to_string()
        }
    }

    fn cancel(&mut self) {
        if let Ok(mut s) = self.shared.lock() {
            s.cancel = true;
            if let Some(pid) = s.pid {
                std::thread::spawn(move || download::kill_tree(pid));
            }
        }
    }

    /// Traite les liens arrivés du navigateur : premier plan, puis téléchargement
    /// tout de suite, ou à la suite si un autre est en cours.
    fn take_links(&mut self, ctx: &egui::Context, now: f64) {
        let got: Vec<link::Incoming> = self.inbox.lock().map(|mut v| v.drain(..).collect()).unwrap_or_default();
        if !got.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        self.queue.extend(got.into_iter().filter(|i| !i.url.is_empty()));
        if self.phase == Phase::Running {
            return;
        }
        if let Some(inc) = self.queue.pop_front() {
            if let Some(f) = inc.fmt.as_deref().and_then(Fmt::from_key) {
                self.fmt = f;
            }
            self.url = inc.url;
            self.menu_open = false;
            self.start_download(now);
        }
    }

    fn poll(&mut self, now: f64) {
        if self.phase != Phase::Running {
            return;
        }
        let result = self.shared.lock().ok().and_then(|mut s| s.result.take());
        match result {
            Some(Ok(file)) => {
                let size = file
                    .as_ref()
                    .and_then(|f| f.metadata().ok())
                    .filter(|m| m.is_file())
                    .map(|m| download::fmt_size(m.len() as f64));
                self.phase = Phase::Done { t: now, file, size }
            }
            Some(Err(e)) if e == "__CANCEL__" => self.phase = Phase::Cancelled { t: now },
            Some(Err(e)) => {
                self.phase = Phase::Error { t: now, msg: e };
                self.shake_t = now;
            }
            None => {}
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(WHITE))
            .show(ui, |ui| self.draw(ui));
    }
}

impl App {
    fn draw(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        self.poll(now);
        self.take_links(&ctx, now);
        if !self.queue.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }

        let screen = ui.max_rect();
        let p = ui.painter().clone();
        let w = screen.width();
        let cx = screen.center().x;
        let mut animating = false;
        let running = self.phase == Phase::Running;

        // ---------- TITRE : frappe lettre par lettre ----------
        let n = TITLE.chars().count() as f32;
        // largeur réelle de chaque lettre + un "pixel" de police entre elles
        // encre réelle de chaque lettre (sans l'espace intégré à la police)
        let ink = |ch: char, sz: f32| -> (f32, f32) {
            let g = p.layout_no_wrap(ch.to_string(), title_font(sz), BLACK);
            g.rows
                .first()
                .and_then(|r| r.glyphs.first())
                .map(|gl| (gl.uv_rect.offset.x, gl.uv_rect.size.x))
                .unwrap_or((0.0, sz * 0.5))
        };
        let glyph_w = |ch: char, sz: f32| ink(ch, sz).1;
        let ink_100: f32 = TITLE.chars().map(|c| glyph_w(c, 100.0)).sum();
        let gap_ratio = 0.125;
        let mut size = ((w * 0.84) / ((ink_100 / 100.0) + gap_ratio * (n - 1.0))).min(96.0);
        size = (size / 8.0).floor().max(2.0) * 8.0;
        let gap = (size * gap_ratio).round();
        let widths: Vec<f32> = TITLE.chars().map(|c| glyph_w(c, size).round()).collect();
        let total_w: f32 = widths.iter().sum::<f32>() + gap * (n - 1.0);
        let title_y = (screen.top() + screen.height() * 0.30).round();
        let x0 = (cx - total_w / 2.0).round();
        let t_start = 0.25;
        let per = 0.045;
        let typed = (((now - t_start) / per).floor().max(0.0) as usize).min(TITLE.len());
        let mut xs = Vec::with_capacity(widths.len() + 1);
        let mut x = x0;
        for wd in &widths {
            xs.push(x);
            x += wd + gap;
        }
        xs.push(x);
        for (i, ch) in TITLE.chars().enumerate().take(typed) {
            let off = ink(ch, size).0;
            p.text(Pos2::new((xs[i] - off).round(), title_y), Align2::LEFT_CENTER, ch, title_font(size), BLACK);
        }
        let adv = widths.iter().sum::<f32>() / n + gap;
        let type_end = t_start + per * n as f64;
        if now < type_end + 0.9 {
            animating = true;
            let blink = now < type_end || ((now * 6.0) as i64) % 2 == 0;
            if blink && now > 0.1 {
                let bx = xs[typed];
                let r = Rect::from_min_size(
                    Pos2::new(bx, (title_y - size * 0.32).round()),
                    Vec2::new((adv * 0.62).round(), (size * 0.64).round()),
                );
                p.rect_filled(r, 0.0, BLACK);
            }
        }

        // sous-titre : apparition en 4 paliers
        let sub_y = title_y + size * 0.62 + 18.0;
        let sub_a = steps(prog(now, type_end, 0.24), 4.0);
        if sub_a < 1.0 {
            animating = true;
        }
        if sub_a > 0.0 {
            let c = Color32::from_black_alpha((sub_a * 255.0) as u8);
            p.text(
                Pos2::new(cx, sub_y),
                Align2::CENTER_CENTER,
                "YOUTUBE · TIKTOK · INSTA · X · SPOTIFY…  →  MP4 · MP3 · WAV",
                mono(16.0),
                c,
            );
        }

        // ---------- LIGNE : champ + format + bouton ----------
        let row_w = (w - 120.0).min(780.0);
        let row_h = 52.0;
        let fmt_w = 150.0;
        let btn_w = 190.0;
        let row_y = (sub_y + 56.0).round();

        let shake = {
            let k = prog(now, self.shake_t, 0.42);
            if k < 1.0 {
                animating = true;
                let a = (1.0 - k) * 10.0;
                let s = ((now - self.shake_t) * 40.0).sin() as f32 * a;
                (s / 2.0).round() * 2.0
            } else {
                0.0
            }
        };
        let row = Rect::from_min_size(
            Pos2::new((cx - row_w / 2.0).round() + shake, row_y),
            Vec2::new(row_w.round(), row_h),
        );
        let input_r = Rect::from_min_max(row.min, Pos2::new(row.max.x - fmt_w - btn_w, row.max.y));
        let fmt_r = Rect::from_min_max(
            Pos2::new(input_r.max.x - 1.0, row.min.y),
            Pos2::new(input_r.max.x + fmt_w, row.max.y),
        );
        let btn_r = Rect::from_min_max(Pos2::new(fmt_r.max.x, row.min.y), row.max);

        // révélation : le cadre s'ouvre depuis le centre en 10 paliers
        let row_t0 = type_end + 0.15;
        let reveal = steps(prog(now, row_t0, 0.3), 10.0);
        if reveal < 1.0 {
            animating = true;
        }
        let half = row.width() * reveal / 2.0 + 12.0 * reveal;
        let clip = Rect::from_min_max(
            Pos2::new(row.center().x - half, row.min.y - 20.0),
            Pos2::new(row.center().x + half, row.max.y + 20.0),
        );
        let rp = p.with_clip_rect(clip);
        let ready = reveal >= 1.0;

        // champ URL
        let input_id = Id::unique("url");
        let focused = ctx.memory(|m| m.has_focus(input_id));
        let bw = if focused { 2.0 } else { 1.0 };
        rp.rect_stroke(input_r, 0.0, Stroke::new(bw, BLACK), StrokeKind::Inside);
        if ready {
            let bg = ui.interact(input_r, Id::unique("url_bg"), Sense::click());
            let inner = input_r.shrink2(Vec2::new(18.0, 0.0));
            let te = egui::TextEdit::singleline(&mut self.url)
                .id(input_id)
                .frame(egui::Frame::NONE)
                .font(mono(16.0))
                .text_color(BLACK)
                .hint_text(egui::RichText::new("COLLE UN LIEN (YOUTUBE, TIKTOK, INSTA, X…)").font(mono(16.0)).color(GREY))
                .interactive(!running);
            let te_rect = Rect::from_center_size(inner.center(), Vec2::new(inner.width(), 24.0));
            let resp = ui.put(te_rect, te);
            if resp.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter)) && !running {
                self.menu_open = false;
                self.start_download(now);
            }
            if bg.clicked() {
                resp.request_focus();
            }
            if bg.hovered() {
                ctx.set_cursor_icon(CursorIcon::Text);
            }
        }

        // menu format
        let fmt_resp = ui.interact(fmt_r, Id::unique("fmt"), Sense::click());
        let fmt_hover = fmt_resp.hovered() && !running && ready;
        if fmt_hover {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }
        let mut just_opened = false;
        if fmt_resp.clicked() && !running && ready {
            self.menu_open = !self.menu_open;
            self.menu_t = now;
            just_opened = true;
        }
        let fmt_bg = if self.menu_open { BLACK } else { WHITE };
        let fmt_fg = if self.menu_open { WHITE } else if running { GREY } else { BLACK };
        rp.rect_filled(fmt_r, 0.0, fmt_bg);
        rp.rect_stroke(fmt_r, 0.0, Stroke::new(1.0, BLACK), StrokeKind::Inside);
        rp.text(
            Pos2::new(fmt_r.min.x + 22.0, fmt_r.center().y),
            Align2::LEFT_CENTER,
            self.fmt_label(),
            mono(16.0),
            fmt_fg,
        );
        let chev_y = fmt_r.center().y + if fmt_hover && !self.menu_open { 2.0 } else { 0.0 };
        chevron(&rp, Pos2::new(fmt_r.max.x - 28.0, chev_y), self.menu_open, fmt_fg);

        // bouton télécharger / annuler : la face "décolle" de son ombre tramée au survol
        let btn_resp = ui.interact(btn_r, Id::unique("btn"), Sense::click());
        let hov = btn_resp.hovered() && ready;
        if hov {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }
        let pressed = btn_resp.is_pointer_button_down_on();
        let target: f32 = if pressed { 0.0 } else if hov { 4.0 } else { 0.0 };
        let lift = ctx.animate_value_with_time(Id::unique("lift"), target, 0.08).round();
        if lift > 0.0 {
            dither(&rp, btn_r, 2.0);
        }
        let face = btn_r.translate(Vec2::new(-lift, -lift));
        rp.rect_filled(face, 0.0, BLACK);
        let label = if running { "ANNULER" } else { "TÉLÉCHARGER" };
        rp.text(face.center(), Align2::CENTER_CENTER, label, mono(16.0), WHITE);
        if btn_resp.clicked() && ready {
            if running {
                self.cancel();
            } else {
                self.menu_open = false;
                self.start_download(now);
            }
        }

        // case PLAYLIST ENTIÈRE
        if ready {
            let ty = (row.max.y + 18.0).round();
            let bx0 = row.min.x;
            let lbl = p.layout_no_wrap("PLAYLIST ENTIÈRE".into(), mono(13.0), BLACK);
            let hit = Rect::from_min_max(
                Pos2::new(bx0 - 4.0, ty - 10.0),
                Pos2::new(bx0 + 22.0 + lbl.size().x + 4.0, ty + 10.0),
            );
            let pr = ui.interact(hit, Id::unique("pl"), Sense::click());
            let col = if running { GREY } else { BLACK };
            if pr.hovered() && !running {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
            let bx = Rect::from_min_size(Pos2::new(bx0, ty - 6.0), Vec2::splat(12.0));
            p.rect_stroke(bx, 0.0, Stroke::new(if pr.hovered() && !running { 2.0 } else { 1.0 }, col), StrokeKind::Inside);
            if self.playlist {
                p.rect_filled(bx.shrink(3.0), 0.0, col);
            }
            p.galley(Pos2::new(bx0 + 22.0, ty - lbl.size().y / 2.0), lbl, col);
            if pr.clicked() && !running {
                self.playlist = !self.playlist;
                self.save();
            }
        }

        // ---------- ZONE DE PROGRESSION ----------
        let bar_top = row.max.y + 44.0;
        self.draw_status(&ctx, ui, &p, now, dt, row, bar_top, &mut animating);

        // ---------- MENU DÉROULANT (au-dessus de tout) ----------
        if self.menu_open {
            animating |= self.draw_menu(&ctx, now, fmt_r, just_opened);
        }

        // ---------- PIED DE PAGE ----------
        let fy = (screen.max.y - 30.0).round();
        let dir_txt = format!("DOSSIER  {}", self.out_dir.display());
        let g = p.layout_no_wrap(dir_txt, mono(13.0), GREY);
        let gw = g.size().x;
        let gh = g.size().y;
        let dir_pos = Pos2::new(screen.min.x + 32.0, fy - gh / 2.0);
        p.galley(dir_pos, g, GREY);
        let chg = p.layout_no_wrap("[CHANGER]".into(), mono(13.0), BLACK);
        let csz = chg.size();
        let ch_r = Rect::from_min_size(Pos2::new(dir_pos.x + gw + 14.0, fy - csz.y / 2.0), csz)
            .expand(4.0);
        let ch_resp = ui.interact(ch_r, Id::unique("chdir"), Sense::click());
        if ch_resp.hovered() && !running {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
            p.rect_filled(ch_r, 0.0, BLACK);
            p.galley(ch_r.min + Vec2::splat(4.0), chg, WHITE);
        } else {
            p.galley(ch_r.min + Vec2::splat(4.0), chg, BLACK);
        }
        if ch_resp.clicked() && !running {
            if let Some(d) = rfd::FileDialog::new().set_directory(&self.out_dir).pick_folder() {
                self.out_dir = d;
                self.save();
            }
        }
        let ver = p.layout_no_wrap(format!("AXELOU · V{}", update::current()), mono(13.0), GREY);
        let ver_w = ver.size().x;
        p.galley(Pos2::new(screen.max.x - 32.0 - ver_w, fy - ver.size().y / 2.0), ver, GREY);
        let sg = p.layout_no_wrap("[PARAMÈTRES]".into(), mono(13.0), BLACK);
        let ssz = sg.size();
        let st_r = Rect::from_min_size(Pos2::new(screen.max.x - 32.0 - ver_w - 18.0 - ssz.x, fy - ssz.y / 2.0), ssz)
            .expand(4.0);
        let st_resp = ui.interact(st_r, Id::new("open_settings"), Sense::click());
        if st_resp.hovered() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
            p.rect_filled(st_r, 0.0, BLACK);
            p.galley(st_r.min + Vec2::splat(4.0), sg, WHITE);
        } else {
            p.galley(st_r.min + Vec2::splat(4.0), sg, BLACK);
        }
        if st_resp.clicked() {
            self.open_settings(now);
        }

        // ---------- BANDEAU MISE À JOUR ----------
        animating |= self.draw_update_banner(ui, &ctx, screen);

        // ---------- PARAMÈTRES (calque au-dessus de tout) ----------
        if self.settings_open {
            animating |= self.draw_settings(&ctx, now, screen);
        }

        // particules carrées avec gravité
        if !self.particles.is_empty() {
            animating = true;
            let floor = screen.max.y + 20.0;
            for pa in &mut self.particles {
                pa.vel.y += 1100.0 * dt;
                pa.pos += pa.vel * dt;
            }
            self.particles.retain(|pa| pa.pos.y < floor);
            let lp = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("fx")));
            for pa in &self.particles {
                let pos = Pos2::new((pa.pos.x / 2.0).round() * 2.0, (pa.pos.y / 2.0).round() * 2.0);
                lp.rect_filled(Rect::from_min_size(pos, Vec2::splat(pa.size)), 0.0, BLACK);
            }
        }

        if animating || running {
            ctx.request_repaint();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_status(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        p: &egui::Painter,
        now: f64,
        dt: f32,
        row: Rect,
        top: f32,
        animating: &mut bool,
    ) {
        let s = self.shared.lock().map(|s| s.clone()).unwrap_or_default();
        let cell_w = 10.0;
        let gap = 4.0;
        let cell_h = 14.0;
        let cells = ((row.width() + gap) / (cell_w + gap)).floor() as usize;
        let bar_w = cells as f32 * (cell_w + gap) - gap;
        let bx = (row.center().x - bar_w / 2.0).round();
        let by = (top + 22.0).round();
        let cell = |i: usize| {
            Rect::from_min_size(
                Pos2::new(bx + i as f32 * (cell_w + gap), by),
                Vec2::new(cell_w, cell_h),
            )
        };

        match &self.phase {
            Phase::Idle => {}
            Phase::Running => {
                // le pourcentage affiché rattrape la vraie valeur, puis est découpé en cases
                let target = s.pct.clamp(0.0, 1.0);
                self.shown_pct += (target - self.shown_pct) * (1.0 - (-dt * 8.0).exp());
                let lit = (self.shown_pct * cells as f32).floor() as usize;
                let head_on = ((now * 6.0) as i64) % 2 == 0;
                let k = ((now * 22.0) as usize) % (cells + 6);
                for i in 0..cells {
                    let on = if s.busy_bar {
                        !(i + 4 >= k && i < k)
                    } else {
                        i < lit || (i == lit && head_on)
                    };
                    p.rect_filled(cell(i), 0.0, if on { BLACK } else { LIGHT });
                }
                let left = if s.title.is_empty() { s.label.clone() } else { clip(&s.title, 54) };
                p.text(Pos2::new(bx, top), Align2::LEFT_CENTER, left, mono(14.0), BLACK);
                let pct_txt = if s.busy_bar {
                    "···".to_string()
                } else {
                    format!("{:03}%", (self.shown_pct * 100.0).round() as i32)
                };
                p.text(
                    Pos2::new(bx + bar_w, top),
                    Align2::RIGHT_CENTER,
                    pct_txt,
                    mono(14.0),
                    BLACK,
                );
                let info = if s.info.is_empty() {
                    s.label.clone()
                } else {
                    format!("{} · {}", s.label, s.info)
                };
                p.text(
                    Pos2::new(bx, by + cell_h + 18.0),
                    Align2::LEFT_CENTER,
                    info,
                    mono(13.0),
                    GREY,
                );
            }
            Phase::Done { t, file, size } => {
                let t = *t;
                let k = now - t;
                // flashs inversés, puis la barre éclate en pixels
                if k < 0.42 {
                    *animating = true;
                    let flash = ((k / 0.07) as i64) % 2 == 1;
                    for i in 0..cells {
                        p.rect_filled(cell(i), 0.0, if flash { LIGHT } else { BLACK });
                    }
                } else if !self.burst_done {
                    self.burst_done = true;
                    for i in 0..cells {
                        let c = cell(i);
                        for _ in 0..2 {
                            self.particles.push(Particle {
                                pos: Pos2::new(
                                    c.min.x + fastrand::f32() * cell_w,
                                    c.min.y + fastrand::f32() * cell_h,
                                ),
                                vel: Vec2::new(
                                    (fastrand::f32() - 0.5) * 280.0,
                                    -160.0 - fastrand::f32() * 340.0,
                                ),
                                size: if fastrand::bool() { 4.0 } else { 6.0 },
                            });
                        }
                    }
                }
                let name = file
                    .as_ref()
                    .and_then(|f| f.file_name())
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| s.title.clone());
                let a = steps(prog(now, t + 0.42, 0.2), 4.0);
                if a < 1.0 {
                    *animating = true;
                }
                if a > 0.0 {
                    let c = Color32::from_black_alpha((a * 255.0) as u8);
                    p.text(
                        Pos2::new(row.center().x, by + 6.0),
                        Align2::CENTER_CENTER,
                        match size {
                            Some(sz) => format!("TERMINÉ  {}  ·  {sz}", clip(&name, 48)),
                            None => format!("TERMINÉ  {}", clip(&name, 56)),
                        },
                        mono(14.0),
                        c,
                    );
                    if !s.note.is_empty() {
                        let g = Color32::from_rgba_unmultiplied(GREY.r(), GREY.g(), GREY.b(), (a * 255.0) as u8);
                        p.text(
                            Pos2::new(row.center().x, by + 23.0),
                            Align2::CENTER_CENTER,
                            clip(&s.note, 70),
                            mono(11.0),
                            g,
                        );
                    }
                    let og = p.layout_no_wrap("[OUVRIR LE DOSSIER]".into(), mono(13.0), BLACK);
                    let r = Rect::from_center_size(Pos2::new(row.center().x, by + 42.0), og.size())
                        .expand(5.0);
                    let resp = ui.interact(r, Id::unique("open"), Sense::click());
                    let col = if resp.hovered() {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                        p.rect_filled(r, 0.0, BLACK);
                        WHITE
                    } else {
                        c
                    };
                    p.galley(r.min + Vec2::splat(5.0), og, col);
                    if resp.clicked() {
                        open_folder(file.as_ref(), &self.out_dir);
                    }
                }
            }
            Phase::Error { t, msg } => {
                let a = steps(prog(now, *t, 0.2), 4.0);
                if a < 1.0 {
                    *animating = true;
                }
                let c = Color32::from_black_alpha((a * 255.0) as u8);
                p.text(
                    Pos2::new(row.center().x, by + 6.0),
                    Align2::CENTER_CENTER,
                    format!("ERREUR  {msg}"),
                    mono(14.0),
                    c,
                );
            }
            Phase::Cancelled { t } => {
                let t = *t;
                if now - t < 1.6 {
                    *animating = true;
                    let a = 1.0 - steps(prog(now, t + 1.2, 0.4), 4.0);
                    let c = Color32::from_black_alpha((a * 255.0) as u8);
                    p.text(
                        Pos2::new(row.center().x, by + 6.0),
                        Align2::CENTER_CENTER,
                        "ANNULÉ",
                        mono(14.0),
                        c,
                    );
                } else {
                    self.phase = Phase::Idle;
                }
            }
        }
    }

    /// Renvoie true tant que l'animation d'ouverture tourne.
    fn draw_menu(&mut self, ctx: &egui::Context, now: f64, fmt_r: Rect, just_opened: bool) -> bool {
        let lp = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("menu")));
        let item_h = 44.0;
        let head_h = 24.0;
        let q_h = 40.0;
        let menu_w = 300.0;
        let key_h = 34.0;
        let x0 = fmt_r.max.x - menu_w;
        let y0 = fmt_r.max.y + 8.0;
        let nf = Fmt::ALL.len();
        // blocs : chaque format, le bloc qualité, le bloc upscale IA, la ligne clé API
        let n = nf + 3;
        let block_h = |i: usize| {
            if i < nf {
                item_h
            } else if i < nf + 2 {
                head_h + q_h
            } else {
                key_h
            }
        };
        let total_h: f32 = (0..n).map(block_h).sum();
        let full = Rect::from_min_size(Pos2::new(x0, y0), Vec2::new(menu_w, total_h));

        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let clicked = ctx.input(|i| i.pointer.primary_clicked()) && !just_opened;
        let mut pick_fmt = None;
        let mut pick_q = None;
        let mut pick_up = None;
        let mut key_click = false;

        let shown = (((now - self.menu_t) / 0.04).floor() as usize + 1).min(n);
        let vis_h: f32 = (0..shown).map(block_h).sum();
        let vis = Rect::from_min_size(full.min, Vec2::new(menu_w, vis_h));
        dither(&lp, vis.translate(Vec2::new(4.0, 4.0)), 2.0);
        lp.rect_filled(vis, 0.0, WHITE);

        for (i, f) in Fmt::ALL.into_iter().enumerate().take(shown) {
            let r = Rect::from_min_size(Pos2::new(x0, y0 + item_h * i as f32), Vec2::new(menu_w, item_h));
            let hov = pointer.is_some_and(|pp| r.contains(pp));
            let (bg, fg) = if hov { (BLACK, WHITE) } else { (WHITE, BLACK) };
            lp.rect_filled(r, 0.0, bg);
            if f == self.fmt {
                let m = Rect::from_center_size(Pos2::new(r.min.x + 20.0, r.center().y), Vec2::splat(6.0));
                lp.rect_filled(m, 0.0, fg);
            }
            lp.text(Pos2::new(r.min.x + 38.0, r.center().y), Align2::LEFT_CENTER, f.name(), mono(16.0), fg);
            lp.text(
                Pos2::new(r.max.x - 16.0, r.center().y),
                Align2::RIGHT_CENTER,
                f.detail(),
                mono(12.0),
                if hov { WHITE } else { GREY },
            );
            if hov {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
                if clicked {
                    pick_fmt = Some(f);
                }
            }
        }

        if shown > nf {
            let ty = y0 + item_h * nf as f32;
            lp.hline(x0..=x0 + menu_w, ty, Stroke::new(1.0, BLACK));
            lp.text(
                Pos2::new(x0 + 16.0, ty + head_h / 2.0 + 1.0),
                Align2::LEFT_CENTER,
                "QUALITÉ VIDÉO",
                mono(11.0),
                GREY,
            );
            let qs = Quality::ALL;
            let pad = 8.0;
            let cw = (menu_w - pad * 2.0) / qs.len() as f32;
            let cy = ty + head_h;
            for (k, q) in qs.into_iter().enumerate() {
                let r = Rect::from_min_size(
                    Pos2::new((x0 + pad + cw * k as f32).round(), cy),
                    Vec2::new(cw.round() - 2.0, q_h - pad),
                );
                let hov = pointer.is_some_and(|pp| r.contains(pp));
                let sel = q == self.quality && self.fmt == Fmt::Mp4;
                let (bg, fg) = if sel || hov { (BLACK, WHITE) } else { (WHITE, BLACK) };
                lp.rect_filled(r, 0.0, bg);
                lp.rect_stroke(r, 0.0, Stroke::new(1.0, BLACK), StrokeKind::Inside);
                lp.text(r.center(), Align2::CENTER_CENTER, q.name(), mono(13.0), fg);
                if hov {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                    if clicked {
                        pick_q = Some(q);
                    }
                }
            }
        }

        if shown > nf + 1 {
            let ty = y0 + item_h * nf as f32 + head_h + q_h;
            lp.hline(x0..=x0 + menu_w, ty, Stroke::new(1.0, BLACK));
            lp.text(
                Pos2::new(x0 + 16.0, ty + head_h / 2.0 + 1.0),
                Align2::LEFT_CENTER,
                "UPSCALE IA",
                mono(11.0),
                GREY,
            );
            lp.text(
                Pos2::new(x0 + menu_w - 16.0, ty + head_h / 2.0 + 1.0),
                Align2::RIGHT_CENTER,
                "MP4 SEULEMENT",
                mono(11.0),
                GREY,
            );
            let us = Upscale::ALL;
            let pad = 8.0;
            let cw = (menu_w - pad * 2.0) / us.len() as f32;
            let cy = ty + head_h;
            for (k, u) in us.into_iter().enumerate() {
                let r = Rect::from_min_size(
                    Pos2::new((x0 + pad + cw * k as f32).round(), cy),
                    Vec2::new(cw.round() - 2.0, q_h - pad),
                );
                let hov = pointer.is_some_and(|pp| r.contains(pp));
                let sel = u == self.upscale;
                let (bg, fg) = if sel || hov { (BLACK, WHITE) } else { (WHITE, BLACK) };
                lp.rect_filled(r, 0.0, bg);
                lp.rect_stroke(r, 0.0, Stroke::new(1.0, BLACK), StrokeKind::Inside);
                lp.text(r.center(), Align2::CENTER_CENTER, u.name(), mono(13.0), fg);
                if hov {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                    if clicked {
                        pick_up = Some(u);
                    }
                }
            }
        }

        if shown > nf + 2 {
            let ty = y0 + item_h * nf as f32 + (head_h + q_h) * 2.0;
            let r = Rect::from_min_size(Pos2::new(x0, ty), Vec2::new(menu_w, key_h));
            let hov = pointer.is_some_and(|pp| r.contains(pp));
            let (bg, fg) = if hov { (BLACK, WHITE) } else { (WHITE, BLACK) };
            lp.rect_filled(r, 0.0, bg);
            lp.hline(x0..=x0 + menu_w, ty, Stroke::new(1.0, BLACK));
            let msg = self.key_msg.filter(|(t, _)| now - *t < 2.5).map(|(_, m)| m);
            let (left, right) = match (msg, self.api_key.is_some()) {
                (Some(m), _) => (m, ""),
                (None, true) => ("CLÉ API SECOURS OK", "RETIRER"),
                (None, false) => ("CLÉ API SECOURS", "COLLER"),
            };
            lp.text(Pos2::new(x0 + 16.0, r.center().y), Align2::LEFT_CENTER, left, mono(12.0), fg);
            lp.text(Pos2::new(r.max.x - 16.0, r.center().y), Align2::RIGHT_CENTER, right, mono(12.0), if hov { WHITE } else { GREY });
            if msg.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(300));
            }
            if hov {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
                if clicked {
                    key_click = true;
                }
            }
        }
        lp.rect_stroke(vis, 0.0, Stroke::new(1.0, BLACK), StrokeKind::Inside);

        if key_click {
            if self.api_key.is_some() {
                self.api_key = None;
                self.key_msg = Some((now, "CLÉ RETIRÉE"));
            } else {
                match read_api_key() {
                    Some(k) => {
                        self.api_key = Some(k);
                        self.key_msg = Some((now, "CLÉ ENREGISTRÉE"));
                    }
                    None => self.key_msg = Some((now, "COPIE D'ABORD TA CLÉ API")),
                }
            }
            self.save();
        } else if let Some(u) = pick_up {
            self.upscale = u;
            if u != Upscale::Off {
                self.fmt = Fmt::Mp4;
            }
            self.menu_open = false;
            self.save();
        } else if let Some(q) = pick_q {
            self.quality = q;
            self.fmt = Fmt::Mp4;
            self.menu_open = false;
            self.save();
        } else if let Some(f) = pick_fmt {
            self.fmt = f;
            self.menu_open = false;
            self.save();
        } else if clicked && pointer.is_some_and(|pp| !full.contains(pp) && !fmt_r.contains(pp)) {
            self.menu_open = false;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.menu_open = false;
        }
        shown < n
    }
}

/// Lit une clé API dans le presse-papiers (un seul mot, sans espace).
fn read_api_key() -> Option<String> {
    let txt = arboard::Clipboard::new().ok()?.get_text().ok()?;
    let k = txt.trim().trim_matches('"').trim();
    let ok = k.len() >= 20
        && k.len() <= 200
        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    ok.then(|| k.to_string())
}

/// Chevron dessiné pixel par pixel (pas de glyphe).
fn chevron(p: &egui::Painter, c: Pos2, up: bool, col: Color32) {
    let px = 2.0;
    let rows: [&str; 4] = ["##...##", ".##.##.", "..###..", "...#..."];
    for (j, row) in rows.iter().enumerate() {
        let jj = if up { 3 - j } else { j };
        for (i, ch) in row.bytes().enumerate() {
            if ch == b'#' {
                let pos = Pos2::new(
                    (c.x + (i as f32 - 3.5) * px).round(),
                    (c.y + (jj as f32 - 2.0) * px).round(),
                );
                p.rect_filled(Rect::from_min_size(pos, Vec2::splat(px)), 0.0, col);
            }
        }
    }
}

/// Trame en damier (ombre pixel).
fn dither(p: &egui::Painter, r: Rect, s: f32) {
    let cols = (r.width() / s) as i32;
    let rows = (r.height() / s) as i32;
    for y in 0..rows {
        for x in 0..cols {
            if (x + y) % 2 == 0 {
                let pos = Pos2::new(r.min.x + x as f32 * s, r.min.y + y as f32 * s);
                p.rect_filled(Rect::from_min_size(pos, Vec2::splat(s)), 0.0, BLACK);
            }
        }
    }
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n - 1).collect();
        t.push('…');
        t
    }
}

fn open_folder(file: Option<&PathBuf>, dir: &std::path::Path) {
    let mut cmd = std::process::Command::new("explorer");
    match file {
        Some(f) if f.is_file() => {
            use std::os::windows::process::CommandExt;
            cmd.raw_arg(format!("/select,\"{}\"", f.display()));
        }
        _ => {
            cmd.arg(dir);
        }
    }
    let _ = cmd.spawn();
}

fn config_path() -> PathBuf {
    download::data_dir().join("config.txt")
}

fn default_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|h| PathBuf::from(h).join("Downloads"))
        .unwrap_or_else(|| PathBuf::from("."))
}

struct Config {
    dir: PathBuf,
    fmt: Fmt,
    quality: Quality,
    playlist: bool,
    upscale: Upscale,
    model: LocalModel,
    api_key: Option<String>,
    name_tpl: String,
    target_mb: u32,
    auto_update: bool,
}

/// Le poids correspond à une des puces des paramètres.
fn target_is_chip(mb: u32) -> bool {
    matches!(mb, 0 | 10 | 25 | 50 | 100 | 250)
}

fn load_config() -> Config {
    let mut c = Config {
        dir: default_dir(),
        fmt: Fmt::Mp4,
        quality: Quality::Q1080,
        playlist: false,
        upscale: Upscale::Off,
        model: LocalModel::Video,
        api_key: None,
        name_tpl: download::DEFAULT_NAME.into(),
        target_mb: 0,
        auto_update: true,
    };
    if let Ok(txt) = std::fs::read_to_string(config_path()) {
        for line in txt.lines() {
            if let Some(v) = line.strip_prefix("dir=") {
                let p = PathBuf::from(v);
                if p.is_dir() {
                    c.dir = p;
                }
            } else if let Some(v) = line.strip_prefix("fmt=") {
                c.fmt = Fmt::from_key(v).unwrap_or(c.fmt);
            } else if let Some(v) = line.strip_prefix("q=") {
                c.quality = Quality::from_key(v).unwrap_or(c.quality);
            } else if let Some(v) = line.strip_prefix("pl=") {
                c.playlist = v == "1";
            } else if let Some(v) = line.strip_prefix("up=") {
                c.upscale = Upscale::from_key(v).unwrap_or(c.upscale);
            } else if let Some(v) = line.strip_prefix("model=") {
                c.model = LocalModel::from_key(v.trim()).unwrap_or(c.model);
            } else if let Some(v) = line.strip_prefix("api=") {
                let v = v.trim();
                if !v.is_empty() {
                    c.api_key = Some(v.to_string());
                }
            } else if let Some(v) = line.strip_prefix("name=") {
                if !v.trim().is_empty() {
                    c.name_tpl = v.to_string();
                }
            } else if let Some(v) = line.strip_prefix("target=") {
                c.target_mb = v.trim().parse().unwrap_or(0);
            } else if let Some(v) = line.strip_prefix("upd=") {
                c.auto_update = v.trim() != "0";
            }
        }
    }
    c
}

fn save_config(c: &Config) {
    let _ = std::fs::create_dir_all(download::data_dir());
    let _ = std::fs::write(
        config_path(),
        format!(
            "dir={}\nfmt={}\nq={}\npl={}\nup={}\nmodel={}\napi={}\nname={}\ntarget={}\nupd={}\n",
            c.dir.display(),
            c.fmt.key(),
            c.quality.key(),
            if c.playlist { 1 } else { 0 },
            c.upscale.key(),
            c.model.key(),
            c.api_key.as_deref().unwrap_or(""),
            c.name_tpl,
            c.target_mb,
            if c.auto_update { 1 } else { 0 }
        ),
    );
}

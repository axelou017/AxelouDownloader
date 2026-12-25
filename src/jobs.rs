//! Liste des tâches (téléchargements et upscales) et onglet UPSCALER.

use super::*;
use settings::{bracket, chip, chip_row, header, text_w};

const VIDEO_EXT: [&str; 14] =
    ["mp4", "mov", "mkv", "webm", "avi", "m4v", "wmv", "flv", "mts", "m2ts", "ts", "mpg", "mpeg", "3gp"];

const ROW_H: f32 = 56.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Download,
    Upscale,
}

#[derive(Clone)]
pub(crate) enum Task {
    Url(String, Fmt),
    File(PathBuf),
}

impl Task {
    fn tab(&self) -> Tab {
        match self {
            Task::Url(..) => Tab::Download,
            Task::File(_) => Tab::Upscale,
        }
    }
}

#[derive(PartialEq)]
pub(crate) enum Phase {
    Waiting,
    Running,
    Done { t: f64, file: Option<PathBuf>, size: Option<String>, burst: bool },
    Error(String),
    Cancelled,
}

pub(crate) struct Job {
    id: u64,
    task: Task,
    opts: Opts,
    dir: PathBuf,
    phase: Phase,
    shared: Handle,
    shown_pct: f32,
}

impl Job {
    fn active(&self) -> bool {
        matches!(self.phase, Phase::Waiting | Phase::Running)
    }

    /// Ce qui a été demandé : « MP4 1080P + IA X2 », « X2 · RAPIDE VIDÉO ».
    fn tag(&self) -> String {
        match &self.task {
            Task::Url(_, Fmt::Mp4) if self.opts.upscale != Upscale::Off => {
                format!("MP4 {} + IA {}", self.opts.quality.name(), self.opts.upscale.name())
            }
            Task::Url(_, Fmt::Mp4) => format!("MP4 {}", self.opts.quality.name()),
            Task::Url(_, f) => f.name().to_string(),
            Task::File(_) => format!("{} · {}", self.opts.upscale.name(), self.opts.model.name()),
        }
    }

    fn cancel(&mut self) {
        if self.phase == Phase::Waiting {
            self.phase = Phase::Cancelled;
        } else if let Ok(mut s) = self.shared.lock() {
            s.cancel = true;
            if let Some(pid) = s.pid {
                std::thread::spawn(move || download::kill_tree(pid));
            }
        }
    }
}

/// Places libres pour lancer d'autres téléchargements (`max` 0 = sans limite).
fn room(running: usize, max: u32) -> usize {
    if max == 0 { usize::MAX } else { (max as usize).saturating_sub(running) }
}

/// Nombre conseillé pour ce PC, parmi les puces des paramètres.
pub(crate) fn auto_parallel() -> u32 {
    match std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4) {
        0..=4 => 2,
        5..=8 => 3,
        9..=16 => 5,
        _ => 8,
    }
}

/// Plusieurs liens collés d'un coup : un téléchargement par lien.
fn split_links(txt: &str) -> Vec<String> {
    let parts: Vec<&str> = txt.split_whitespace().collect();
    if parts.len() > 1 && parts.iter().all(|p| p.starts_with("http://") || p.starts_with("https://")) {
        parts.into_iter().map(String::from).collect()
    } else {
        vec![txt.trim().to_string()]
    }
}

impl App {
    pub(crate) fn busy(&self) -> bool {
        self.jobs.iter().any(Job::active)
    }

    fn push(&mut self, task: Task, upscale: Upscale) {
        self.next_id += 1;
        self.scroll_end = true;
        self.jobs.push(Job {
            id: self.next_id,
            task,
            opts: Opts {
                quality: self.quality,
                playlist: self.playlist,
                upscale,
                model: self.model,
                api_key: self.api_key.clone(),
                name_tpl: if self.name_tpl.trim().is_empty() { download::DEFAULT_NAME.into() } else { self.name_tpl.clone() },
                target_mb: self.target_mb,
            },
            dir: self.out_dir.clone(),
            phase: Phase::Waiting,
            shared: Default::default(),
            shown_pct: 0.0,
        });
    }

    /// Ajoute un lien à la liste, sauf s'il y est déjà en cours dans ce format.
    pub(crate) fn add_url(&mut self, url: String, fmt: Fmt) -> bool {
        let twin = |j: &Job| j.active() && matches!(&j.task, Task::Url(u, f) if *u == url && *f == fmt);
        if url.is_empty() || self.jobs.iter().any(twin) {
            return false;
        }
        self.push(Task::Url(url, fmt), self.upscale);
        true
    }

    pub(crate) fn submit(&mut self, now: f64) {
        self.menu_open = false;
        let mut added = false;
        for u in split_links(&self.url) {
            added |= self.add_url(u, self.fmt);
        }
        if added {
            self.url.clear();
        } else {
            self.shake_t = now;
        }
    }

    pub(crate) fn add_files(&mut self, files: Vec<PathBuf>, now: f64) {
        let mut added = false;
        for f in files {
            let video = f
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| VIDEO_EXT.contains(&e.to_ascii_lowercase().as_str()));
            if video && f.is_file() {
                self.push(Task::File(f), self.up_level);
                added = true;
            }
        }
        if !added {
            self.shake_t = now;
        }
    }

    /// Relève les tâches finies et lance les suivantes. Tourne aussi fenêtre réduite.
    pub(crate) fn run_jobs(&mut self, now: f64) {
        for j in self.jobs.iter_mut().filter(|j| j.phase == Phase::Running) {
            let result = j.shared.lock().ok().and_then(|mut s| s.result.take());
            match result {
                Some(Ok(file)) => {
                    let size = file
                        .as_ref()
                        .and_then(|f| f.metadata().ok())
                        .filter(|m| m.is_file())
                        .map(|m| download::fmt_size(m.len() as f64));
                    j.phase = Phase::Done { t: now, file, size, burst: false };
                }
                Some(Err(e)) if e == "__CANCEL__" => j.phase = Phase::Cancelled,
                Some(Err(e)) => j.phase = Phase::Error(e),
                None => {}
            }
        }
        for tab in [Tab::Download, Tab::Upscale] {
            let running = self.jobs.iter().filter(|j| j.phase == Phase::Running && j.task.tab() == tab).count();
            // les upscales passent un par un : chacun prend toute la carte graphique
            let free = room(running, if tab == Tab::Upscale { 1 } else { self.max_par });
            for j in self.jobs.iter_mut().filter(|j| j.phase == Phase::Waiting && j.task.tab() == tab).take(free) {
                j.phase = Phase::Running;
                j.shared = Default::default();
                j.shown_pct = 0.0;
                let (opts, dir, h) = (j.opts.clone(), j.dir.clone(), j.shared.clone());
                match j.task.clone() {
                    Task::Url(u, f) => download::start(u, f, opts, dir, h),
                    Task::File(f) => download::start_upscale(f, opts, dir, h),
                }
            }
        }
    }

    /// Onglets en haut de la fenêtre, avec le nombre de tâches actives.
    pub(crate) fn draw_tabs(&mut self, ui: &mut egui::Ui, cx: f32, y: f32) {
        let tabs = [(Tab::Download, "TÉLÉCHARGER"), (Tab::Upscale, "UPSCALER")];
        let w = 160.0;
        for (i, (tab, name)) in tabs.into_iter().enumerate() {
            let n = self.jobs.iter().filter(|j| j.active() && j.task.tab() == tab).count();
            let label = if n > 0 { format!("{name} ({n})") } else { name.to_string() };
            let r = Rect::from_min_size(Pos2::new((cx - w).round() + i as f32 * (w - 1.0), y), Vec2::new(w, 28.0));
            if chip(ui, r, Id::unique(("tab", i)), &label, self.tab == tab, true) {
                self.tab = tab;
                self.menu_open = false;
            }
        }
    }

    /// Onglet UPSCALER : zone de dépôt, taille voulue et modèle.
    pub(crate) fn draw_import(&mut self, ui: &mut egui::Ui, row: Rect, now: f64) {
        let ctx = ui.ctx().clone();
        let lvl_w = 70.0;
        let zone = Rect::from_min_max(row.min, Pos2::new(row.max.x - lvl_w * 2.0 + 1.0, row.max.y));
        let resp = ui.interact(zone, Id::unique("up_zone"), Sense::click());
        let hot = resp.hovered() || ctx.input(|i| !i.raw.hovered_files.is_empty());
        if resp.hovered() {
            ctx.set_cursor_icon(CursorIcon::PointingHand);
        }
        let p = ui.painter();
        p.rect_filled(zone, 0.0, if hot { BLACK } else { WHITE });
        p.rect_stroke(zone, 0.0, Stroke::new(1.0, BLACK), StrokeKind::Inside);
        p.text(
            zone.center(),
            Align2::CENTER_CENTER,
            "GLISSE TES VIDÉOS ICI OU CLIQUE POUR CHOISIR",
            mono(16.0),
            if hot { WHITE } else { BLACK },
        );
        for (i, u) in [Upscale::X2, Upscale::K4].into_iter().enumerate() {
            let r = Rect::from_min_size(
                Pos2::new(row.max.x - lvl_w * (2 - i) as f32, row.min.y),
                Vec2::new(lvl_w + if i == 0 { 1.0 } else { 0.0 }, row.height()),
            );
            if chip(ui, r, Id::unique(("up_lvl", i)), u.name(), self.up_level == u, true) {
                self.up_level = u;
                self.save();
            }
        }
        let y = (row.max.y + 10.0).round();
        header(ui, row.min.x, y + 6.0, "MODÈLE IA");
        let items: Vec<(String, bool)> =
            LocalModel::ALL.iter().map(|m| (m.name().to_string(), *m == self.model)).collect();
        let x = row.min.x + text_w(ui, "MODÈLE IA", 11.0) + 14.0;
        if let (Some(i), _) = chip_row(ui, x, y, row.max.x, "up_model", &items, true) {
            self.model = LocalModel::ALL[i];
            self.save();
        }
        if resp.clicked() {
            if let Some(f) = rfd::FileDialog::new().add_filter("Vidéos", &VIDEO_EXT).pick_files() {
                self.add_files(f, now);
            }
        }
    }

    /// Liste des tâches de l'onglet ouvert. Renvoie true tant que quelque chose bouge.
    pub(crate) fn draw_jobs(&mut self, ui: &mut egui::Ui, area: Rect, now: f64, dt: f32) -> bool {
        let tab = self.tab;
        if !self.jobs.iter().any(|j| j.task.tab() == tab) {
            return false;
        }
        // le menu des formats est peint par-dessus la liste : elle ne doit pas prendre ses clics
        let enabled = !self.menu_open;
        let mut animating = false;

        let count = |f: fn(&Phase) -> bool| self.jobs.iter().filter(|j| j.task.tab() == tab && f(&j.phase)).count();
        let running = count(|p| *p == Phase::Running);
        let waiting = count(|p| *p == Phase::Waiting);
        let ended = count(|p| !matches!(p, Phase::Running | Phase::Waiting));
        let head = format!("{running} EN COURS · {waiting} EN ATTENTE · {ended} FINI{}", if ended > 1 { "S" } else { "" });
        let hy = area.min.y + 8.0;
        ui.painter().text(Pos2::new(area.min.x, hy), Align2::LEFT_CENTER, head, mono(11.0), GREY);
        if ended > 0 {
            let w = text_w(ui, "[VIDER LES FINIS]", 13.0);
            if bracket(ui, Pos2::new(area.max.x - w, hy), Id::unique("jobs_clear"), "VIDER LES FINIS", enabled).0 {
                self.jobs.retain(|j| j.active() || j.task.tab() != tab);
            }
        }

        let list = Rect::from_min_max(Pos2::new(area.min.x, area.min.y + 22.0), Pos2::new(area.max.x + 14.0, area.max.y));
        let mut remove = None;
        let particles = &mut self.particles;
        let jobs = &mut self.jobs;
        let scroll_end = std::mem::take(&mut self.scroll_end);
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                for j in jobs.iter_mut().filter(|j| j.task.tab() == tab) {
                    let (full, _) = ui.allocate_exact_size(Vec2::new(area.width(), ROW_H), Sense::hover());
                    if !ui.is_rect_visible(full) {
                        continue;
                    }
                    animating |= draw_job(ui, j, full, now, dt, enabled, particles, &mut remove);
                }
                if scroll_end {
                    ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                }
            });
        });
        if let Some(id) = remove {
            self.jobs.retain(|j| j.id != id);
        }
        animating
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_job(
    ui: &mut egui::Ui,
    j: &mut Job,
    r: Rect,
    now: f64,
    dt: f32,
    enabled: bool,
    particles: &mut Vec<Particle>,
    remove: &mut Option<u64>,
) -> bool {
    let s = j.shared.lock().map(|s| s.clone()).unwrap_or_default();
    let p = ui.painter().clone();
    p.hline(r.min.x..=r.max.x, r.min.y, Stroke::new(1.0, LIGHT));
    let mut animating = false;

    // ---- boutons à droite ----
    let btn_w = 120.0;
    let x1 = r.max.x - btn_w;
    let mid = r.center().y;
    let main = match &j.phase {
        Phase::Waiting | Phase::Running => "ANNULER",
        Phase::Done { .. } => "DOSSIER",
        _ => "RELANCER",
    };
    let on = enabled && !s.cancel || !j.active();
    if bracket(ui, Pos2::new(x1 + 8.0, mid), Id::unique(("job", j.id)), main, on && enabled).0 {
        match &j.phase {
            Phase::Waiting | Phase::Running => j.cancel(),
            Phase::Done { file, .. } => open_folder(file.as_ref(), &j.dir),
            _ => j.phase = Phase::Waiting,
        }
    }
    if !j.active() && bracket(ui, Pos2::new(r.max.x - 26.0, mid), Id::unique(("job_x", j.id)), "×", enabled).0 {
        *remove = Some(j.id);
    }

    // ---- barre ----
    let (cell, gap) = (8.0, 3.0);
    let cells = ((x1 - r.min.x + gap) / (cell + gap)).floor() as usize;
    let end = r.min.x + cells as f32 * (cell + gap) - gap;
    let cell_r = |i: usize| {
        Rect::from_min_size(
            Pos2::new((r.min.x + i as f32 * (cell + gap)).round(), (r.min.y + 25.0).round()),
            Vec2::new(cell, 10.0),
        )
    };
    let chars = |w: f32, size: f32| ((w / (size * 0.61)).floor() as usize).max(8);

    let name = match (&j.phase, &j.task) {
        (Phase::Done { file: Some(f), .. }, _) => f.file_name().map(|n| n.to_string_lossy().to_string()),
        (_, Task::File(f)) => f.file_name().map(|n| n.to_string_lossy().to_string()),
        (_, Task::Url(u, _)) => Some(if s.title.is_empty() { u.clone() } else { s.title.clone() }),
    }
    .unwrap_or_default();
    let mut right = String::new();
    let mut info = j.tag();
    let mut strong = false;

    match &mut j.phase {
        Phase::Waiting => info = format!("EN ATTENTE · {info}"),
        Phase::Running => {
            animating = true;
            // le pourcentage affiché rattrape la vraie valeur, puis est découpé en cases
            j.shown_pct += (s.pct.clamp(0.0, 1.0) - j.shown_pct) * (1.0 - (-dt * 8.0).exp());
            let lit = (j.shown_pct * cells as f32).floor() as usize;
            let head_on = ((now * 6.0) as i64) % 2 == 0;
            let k = ((now * 22.0) as usize) % (cells + 6);
            for i in 0..cells {
                let on = if s.busy_bar { !(i + 4 >= k && i < k) } else { i < lit || (i == lit && head_on) };
                p.rect_filled(cell_r(i), 0.0, if on { BLACK } else { LIGHT });
            }
            right = if s.busy_bar { "···".into() } else { format!("{:03}%", (j.shown_pct * 100.0).round() as i32) };
            for part in [if s.cancel { "ANNULATION" } else { &s.label }, &s.info] {
                if !part.is_empty() {
                    info = format!("{info} · {part}");
                }
            }
        }
        Phase::Done { t, size, burst, .. } => {
            let k = now - *t;
            // flashs inversés, puis la barre éclate en pixels
            if k < 0.42 {
                animating = true;
                let flash = ((k / 0.07) as i64) % 2 == 1;
                for i in 0..cells {
                    p.rect_filled(cell_r(i), 0.0, if flash { LIGHT } else { BLACK });
                }
            } else if !*burst {
                *burst = true;
                // une tâche finie pendant que la liste était cachée n'éclate pas en retard
                if k < 1.0 {
                    animating = true;
                    for i in 0..cells {
                        let c = cell_r(i);
                        particles.push(Particle {
                            pos: Pos2::new(c.min.x + fastrand::f32() * cell, c.min.y + fastrand::f32() * 10.0),
                            vel: Vec2::new((fastrand::f32() - 0.5) * 280.0, -160.0 - fastrand::f32() * 340.0),
                            size: if fastrand::bool() { 4.0 } else { 6.0 },
                        });
                    }
                }
            }
            strong = true;
            let sz = size.as_deref().map(|s| format!(" · {s}")).unwrap_or_default();
            info = format!("TERMINÉ{sz} · {info}");
            if !s.note.is_empty() {
                info = format!("{info} · {}", s.note);
            }
        }
        Phase::Error(msg) => {
            strong = true;
            info = format!("ERREUR · {msg}");
        }
        Phase::Cancelled => info = format!("ANNULÉ · {info}"),
    }

    // sans barre, le texte se recentre dans la ligne
    let bar = animating;
    let (y1, y2) = if bar { (r.min.y + 13.0, r.min.y + 46.0) } else { (r.min.y + 19.0, r.min.y + 38.0) };
    p.text(Pos2::new(r.min.x, y1), Align2::LEFT_CENTER, clip(&name, chars(end - r.min.x - 50.0, 14.0)), mono(14.0), BLACK);
    p.text(Pos2::new(end, y1), Align2::RIGHT_CENTER, right, mono(14.0), BLACK);
    let col = if strong { BLACK } else { GREY };
    let line = p.text(Pos2::new(r.min.x, y2), Align2::LEFT_CENTER, clip(&info, chars(end - r.min.x, 11.0)), mono(11.0), col);
    ui.interact(line, Id::unique(("job_info", j.id)), Sense::hover()).on_hover_text(info);
    animating
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots() {
        assert_eq!(room(50, 0), usize::MAX);
        assert_eq!(room(1, 3), 2);
        // limite baissée pendant que ça tourne : rien ne démarre, rien ne déborde
        assert_eq!(room(5, 3), 0);
    }

    #[test]
    fn links() {
        assert_eq!(split_links(" https://a.fr/1 https://b.fr/2 ").len(), 2);
        assert_eq!(split_links("https://a.fr/1"), ["https://a.fr/1"]);
        assert_eq!(split_links("pas un lien").len(), 1);
    }

    fn job(task: Task, dir: PathBuf) -> Job {
        let opts = Opts {
            quality: Quality::Q1080,
            playlist: false,
            upscale: Upscale::Off,
            model: LocalModel::Video,
            api_key: None,
            name_tpl: download::DEFAULT_NAME.into(),
            target_mb: 0,
        };
        Job { id: 1, task, opts, dir, phase: Phase::Waiting, shared: Default::default(), shown_pct: 0.0 }
    }

    /// Clique dans la ligne d'une tâche ; renvoie true si elle demande à être retirée.
    fn click(ctx: &egui::Context, j: &mut Job, x: f32) -> bool {
        let row = Rect::from_min_size(Pos2::ZERO, Vec2::new(780.0, 56.0));
        let pos = Pos2::new(x, row.center().y);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let mut remove = None;
        for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                draw_job(ui, j, row, 0.0, 0.016, true, &mut Vec::new(), &mut remove);
            });
        }
        remove.is_some()
    }

    #[test]
    fn buttons() {
        let ctx = egui::Context::default();
        let mut j = job(Task::Url("https://a.fr/1".into(), Fmt::Mp4), PathBuf::new());
        assert!(!click(&ctx, &mut j, 700.0));
        assert!(j.phase == Phase::Cancelled); // ANNULER en attente
        click(&ctx, &mut j, 700.0);
        assert!(j.phase == Phase::Waiting); // RELANCER
        j.phase = Phase::Running;
        click(&ctx, &mut j, 700.0);
        assert!(j.shared.lock().unwrap().cancel); // ANNULER en cours
        j.phase = Phase::Error("ÉCHEC".into());
        assert!(click(&ctx, &mut j, 764.0)); // ×
    }
}

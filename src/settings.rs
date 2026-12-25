//! Écran PARAMÈTRES : calque plein écran au-dessus de l'app.

use super::*;
use update::UpdState;

const TARGETS: [u32; 6] = [0, 10, 25, 50, 100, 250];
/// Choix de téléchargements simultanés (0 = sans limite).
const PARALLEL: [u32; 6] = [0, 1, 2, 3, 5, 8];

/// Bouton puce : cadre noir, plein noir si choisi ou survolé.
pub(crate) fn chip(ui: &mut egui::Ui, r: Rect, id: Id, label: &str, on: bool, enabled: bool) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    let hov = resp.hovered() && enabled;
    if hov {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let p = ui.painter();
    let fill = on || hov;
    p.rect_filled(r, 0.0, if fill { BLACK } else { WHITE });
    p.rect_stroke(r, 0.0, Stroke::new(1.0, if enabled { BLACK } else { GREY }), StrokeKind::Inside);
    let col = if fill { WHITE } else if enabled { BLACK } else { GREY };
    p.text(r.center(), Align2::CENTER_CENTER, label, mono(12.0), col);
    resp.clicked() && enabled
}

/// Bouton texte entre crochets, inversé au survol. `pos` = bord gauche, milieu.
pub(crate) fn bracket(ui: &mut egui::Ui, pos: Pos2, id: Id, label: &str, enabled: bool) -> (bool, Rect) {
    let g = ui.painter().layout_no_wrap(format!("[{label}]"), mono(13.0), BLACK);
    let r = Rect::from_min_size(Pos2::new(pos.x, pos.y - g.size().y / 2.0), g.size()).expand(4.0);
    let resp = ui.interact(r, id, Sense::click());
    let p = ui.painter();
    let col = if !enabled {
        GREY
    } else if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        p.rect_filled(r, 0.0, BLACK);
        WHITE
    } else {
        BLACK
    };
    p.galley(r.min + Vec2::splat(4.0), g, col);
    (resp.clicked() && enabled, r)
}

pub(crate) fn text_w(ui: &egui::Ui, s: &str, size: f32) -> f32 {
    ui.painter().layout_no_wrap(s.to_string(), mono(size), BLACK).size().x
}

/// Rangée de puces qui passe à la ligne. Renvoie l'index cliqué et le bas de la rangée.
pub(crate) fn chip_row(
    ui: &mut egui::Ui,
    x0: f32,
    y: f32,
    max_x: f32,
    id: &str,
    items: &[(String, bool)],
    enabled: bool,
) -> (Option<usize>, f32) {
    let h = 24.0;
    let gap = 6.0;
    let (mut x, mut y) = (x0, y);
    let mut hit = None;
    for (i, (label, on)) in items.iter().enumerate() {
        let w = (text_w(ui, label, 12.0) + 20.0).round();
        if x > x0 && x + w > max_x {
            x = x0;
            y += h + gap;
        }
        let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        if chip(ui, r, Id::new((id, i)), label, *on, enabled) {
            hit = Some(i);
        }
        x += w + gap;
    }
    (hit, y + h)
}

pub(crate) fn header(ui: &egui::Ui, x: f32, y: f32, s: &str) {
    ui.painter().text(Pos2::new(x, y), Align2::LEFT_TOP, s, mono(11.0), GREY);
}

/// Champ texte au cadre pixel.
fn field(ui: &mut egui::Ui, r: Rect, id: Id, txt: &mut String, hint: &str, limit: usize) -> egui::Response {
    let focused = ui.ctx().memory(|m| m.has_focus(id));
    ui.painter()
        .rect_stroke(r, 0.0, Stroke::new(if focused { 2.0 } else { 1.0 }, BLACK), StrokeKind::Inside);
    let inner = r.shrink2(Vec2::new(10.0, 0.0));
    let te = egui::TextEdit::singleline(txt)
        .id(id)
        .frame(egui::Frame::NONE)
        .font(mono(13.0))
        .text_color(BLACK)
        .char_limit(limit)
        .hint_text(egui::RichText::new(hint).font(mono(13.0)).color(GREY));
    let resp = ui.put(Rect::from_center_size(inner.center(), Vec2::new(inner.width(), 20.0)), te);
    if ui.interact(r, id.with("bg"), Sense::click()).clicked() {
        resp.request_focus();
    }
    resp
}

impl App {
    pub(crate) fn open_settings(&mut self, now: f64) {
        self.settings_open = true;
        self.settings_t = now;
        self.menu_open = false;
    }

    /// Dessine l'écran PARAMÈTRES. Renvoie true tant qu'il s'anime.
    pub(crate) fn draw_settings(&mut self, ctx: &egui::Context, now: f64, screen: Rect) -> bool {
        let mut animating = false;
        let running = self.busy();
        egui::Area::new(Id::new("settings"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .constrain(false)
            .show(ctx, |ui| {
                // voile qui bloque l'app derrière
                let bg = ui.allocate_rect(screen, Sense::click());
                let veil = ui.painter().add(egui::Shape::Noop);
                let shadow = ui.painter().add(egui::Shape::Noop);
                let card_bg = ui.painter().add(egui::Shape::Noop);

                let card_w = (screen.width() - 48.0).min(860.0).round();
                let pad = 24.0;
                let x0 = (screen.center().x - card_w / 2.0).round();
                let top = (screen.min.y + 24.0).max(screen.center().y - 230.0).round();
                let col_w = ((card_w - pad * 3.0) / 2.0).floor();
                let lx = x0 + pad;
                let rx = lx + col_w + pad;
                let lmax = lx + col_w;
                let rmax = rx + col_w;

                // ---- en-tête ----
                let hy = top + pad;
                ui.painter().text(Pos2::new(lx, hy + 2.0), Align2::LEFT_TOP, "PARAMÈTRES", title_font(24.0), BLACK);
                let fw = text_w(ui, "[FERMER]", 13.0);
                let (close, _) = bracket(ui, Pos2::new(rmax - fw - 4.0, hy + 14.0), Id::new("set_close"), "FERMER", true);
                let sep = hy + 42.0;
                ui.painter().rect_filled(
                    Rect::from_min_size(Pos2::new(lx, sep), Vec2::new(card_w - pad * 2.0, 2.0)),
                    0.0,
                    BLACK,
                );

                // ================= COLONNE GAUCHE =================
                let mut y = sep + 20.0;
                header(ui, lx, y, "DOSSIER DE SORTIE");
                y += 26.0;
                let cw = text_w(ui, "[CHANGER]", 13.0) + 8.0;
                let max_chars = (((col_w - cw - 12.0) / 7.8).floor() as usize).max(8);
                let dir = keep_end(&self.out_dir.display().to_string(), max_chars);
                ui.painter().text(Pos2::new(lx, y), Align2::LEFT_CENTER, dir, mono(13.0), BLACK);
                let (chg, _) = bracket(ui, Pos2::new(lmax - cw + 4.0, y), Id::new("set_dir"), "CHANGER", true);
                if chg {
                    if let Some(d) = rfd::FileDialog::new().set_directory(&self.out_dir).pick_folder() {
                        self.out_dir = d;
                        self.save();
                    }
                }

                y += 30.0;
                header(ui, lx, y, "NOM DES FICHIERS");
                y += 18.0;
                let fr = Rect::from_min_size(Pos2::new(lx, y), Vec2::new(col_w, 32.0));
                let name_id = Id::new("set_name");
                let resp = field(ui, fr, name_id, &mut self.name_tpl, download::DEFAULT_NAME, 120);
                if resp.changed() {
                    self.name_tpl.retain(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'));
                    self.save();
                }
                y += 40.0;
                let vars: Vec<(String, bool)> = download::NAME_VARS
                    .iter()
                    .map(|(k, l)| (format!("+ {l}"), self.name_tpl.contains(k)))
                    .collect();
                let (hit, bottom) = chip_row(ui, lx, y, lmax, "set_var", &vars, true);
                if let Some(i) = hit {
                    let var = download::NAME_VARS[i].0;
                    if !self.name_tpl.is_empty() && !self.name_tpl.ends_with([' ', '-', '_']) {
                        self.name_tpl.push_str(" - ");
                    }
                    self.name_tpl.push_str(var);
                    self.save();
                }
                y = bottom + 16.0;
                let dw = text_w(ui, "[DÉFAUT]", 13.0) + 8.0;
                let tpl = if self.name_tpl.trim().is_empty() { download::DEFAULT_NAME } else { &self.name_tpl };
                let ex = download::name_preview(tpl, self.fmt);
                let ex_chars = (((col_w - dw - 12.0) / 6.6).floor() as usize).max(8);
                ui.painter().text(
                    Pos2::new(lx, y),
                    Align2::LEFT_CENTER,
                    format!("EX : {}", clip(&ex, ex_chars)),
                    mono(11.0),
                    GREY,
                );
                let (def, _) = bracket(ui, Pos2::new(lmax - dw + 4.0, y), Id::new("set_def"), "DÉFAUT", self.name_tpl != download::DEFAULT_NAME);
                if def {
                    self.name_tpl = download::DEFAULT_NAME.into();
                    self.save();
                }

                y += 26.0;
                header(ui, lx, y, "POIDS MAX (COMPRESSE SI PLUS LOURD)");
                y += 18.0;
                let custom = !self.target_txt.is_empty();
                let items: Vec<(String, bool)> = TARGETS
                    .iter()
                    .map(|&m| {
                        let l = if m == 0 { "AUCUN".to_string() } else { format!("{m} MO") };
                        (l, !custom && self.target_mb == m)
                    })
                    .collect();
                let field_w = 92.0;
                let (hit, bottom) = chip_row(ui, lx, y, lmax - field_w - 6.0, "set_mb", &items, true);
                if let Some(i) = hit {
                    self.target_mb = TARGETS[i];
                    self.target_txt.clear();
                    ctx.memory_mut(|m| m.surrender_focus(Id::new("set_mb_txt")));
                    self.save();
                }
                let mr = Rect::from_min_size(Pos2::new(lmax - field_w, bottom - 24.0), Vec2::new(field_w, 24.0));
                let resp = field(ui, mr, Id::new("set_mb_txt"), &mut self.target_txt, "AUTRE", 5);
                if resp.changed() {
                    self.target_txt.retain(|c| c.is_ascii_digit());
                    self.target_mb = self.target_txt.parse().unwrap_or(0);
                    self.save();
                }
                if custom {
                    ui.painter().text(
                        Pos2::new(mr.max.x - 8.0, mr.center().y),
                        Align2::RIGHT_CENTER,
                        "MO",
                        mono(11.0),
                        GREY,
                    );
                }

                y = bottom + 18.0;
                header(ui, lx, y, "TÉLÉCHARGEMENTS EN MÊME TEMPS");
                y += 18.0;
                let items: Vec<(String, bool)> = PARALLEL
                    .iter()
                    .map(|&n| (if n == 0 { "SANS LIMITE".to_string() } else { n.to_string() }, self.max_par == n))
                    .collect();
                let aw = text_w(ui, "[AUTO]", 13.0) + 8.0;
                let (hit, bottom) = chip_row(ui, lx, y, lmax, "set_par", &items, true);
                let (auto, _) = bracket(ui, Pos2::new(lmax - aw + 4.0, y - 11.0), Id::new("set_par_auto"), "AUTO", true);
                let pick = if auto { Some(jobs::auto_parallel()) } else { hit.map(|i| PARALLEL[i]) };
                if let Some(n) = pick {
                    self.max_par = n;
                    self.save();
                }
                let left_bottom = bottom;

                // ================= COLONNE DROITE =================
                let mut y = sep + 20.0;
                header(ui, rx, y, "QUALITÉ PAR DÉFAUT (MP4)");
                y += 18.0;
                let items: Vec<(String, bool)> =
                    Quality::ALL.iter().map(|q| (q.name().to_string(), *q == self.quality)).collect();
                let (hit, bottom) = chip_row(ui, rx, y, rmax, "set_q", &items, true);
                if let Some(i) = hit {
                    self.quality = Quality::ALL[i];
                    self.save();
                }
                y = bottom + 18.0;
                header(ui, rx, y, "UPSCALE IA PAR DÉFAUT");
                y += 18.0;
                let items: Vec<(String, bool)> =
                    Upscale::ALL.iter().map(|u| (u.name().to_string(), *u == self.upscale)).collect();
                let (hit, bottom) = chip_row(ui, rx, y, rmax, "set_up", &items, true);
                if let Some(i) = hit {
                    self.upscale = Upscale::ALL[i];
                    self.save();
                }

                y = bottom + 18.0;
                header(ui, rx, y, "MODÈLE IA LOCAL");
                y += 18.0;
                let items: Vec<(String, bool)> =
                    LocalModel::ALL.iter().map(|m| (m.name().to_string(), *m == self.model)).collect();
                let (hit, bottom) = chip_row(ui, rx, y, rmax, "set_model", &items, true);
                if let Some(i) = hit {
                    self.model = LocalModel::ALL[i];
                    self.save();
                }

                y = bottom + 18.0;
                header(ui, rx, y, "CLÉ API UPSCALE (REPLICATE OU MAGIC HOUR)");
                y += 26.0;
                let key_txt = match &self.api_key {
                    Some(k) => {
                        let tail: String = k.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
                        format!("ENREGISTRÉE  ····{tail}")
                    }
                    None => "AUCUNE CLÉ".to_string(),
                };
                ui.painter().text(Pos2::new(rx, y), Align2::LEFT_CENTER, key_txt, mono(13.0), BLACK);
                let lbl = if self.api_key.is_some() { "RETIRER" } else { "COLLER" };
                let kw = text_w(ui, &format!("[{lbl}]"), 13.0) + 8.0;
                let (kc, _) = bracket(ui, Pos2::new(rmax - kw + 4.0, y), Id::new("set_key"), lbl, true);
                if kc {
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
                }
                y += 18.0;
                let msg = self.key_msg.filter(|(t, _)| now - *t < 2.5).map(|(_, m)| m);
                if let Some(m) = msg {
                    animating = true;
                    ui.painter().text(Pos2::new(rx, y), Align2::LEFT_CENTER, m, mono(11.0), BLACK);
                } else {
                    ui.painter().text(Pos2::new(rx, y), Align2::LEFT_CENTER, "COPIE LA CLÉ PUIS CLIQUE COLLER", mono(11.0), GREY);
                }

                y += 24.0;
                header(ui, rx, y, "MISES À JOUR");
                y += 18.0;
                let items = vec![
                    ("AUTO : OUI".to_string(), self.auto_update),
                    ("AUTO : NON".to_string(), !self.auto_update),
                ];
                let (hit, bottom) = chip_row(ui, rx, y, rmax, "set_upd", &items, true);
                if let Some(i) = hit {
                    self.auto_update = i == 0;
                    self.save();
                }
                let st = self.upd.lock().map(|s| s.clone()).unwrap_or(UpdState::Idle);
                let busy = matches!(st, UpdState::Checking | UpdState::Downloading(_) | UpdState::Ready);
                let vw = text_w(ui, "[VÉRIFIER]", 13.0) + 8.0;
                let (vc, _) = bracket(ui, Pos2::new(rmax - vw + 4.0, bottom - 12.0), Id::new("set_chk"), "VÉRIFIER", !busy);
                if vc {
                    update::check(self.upd.clone(), ctx.clone());
                }
                y = bottom + 18.0;
                let cur = update::current();
                let (line, strong) = match &st {
                    UpdState::Idle => (format!("VERSION {cur}"), false),
                    UpdState::Checking => ("RECHERCHE…".to_string(), false),
                    UpdState::UpToDate => (format!("VERSION {cur} · À JOUR"), false),
                    UpdState::Available { ver, .. } => (format!("VERSION {ver} DISPONIBLE"), true),
                    UpdState::Downloading(k) => (format!("TÉLÉCHARGEMENT {:.0} %", k * 100.0), true),
                    UpdState::Failed(e) | UpdState::CheckFailed(e) => (clip(e, 34), true),
                    UpdState::Ready => ("REDÉMARRAGE…".to_string(), true),
                };
                if busy {
                    animating = true;
                }
                ui.painter().text(Pos2::new(rx, y), Align2::LEFT_CENTER, line, mono(11.0), if strong { BLACK } else { GREY });
                match &st {
                    UpdState::Available { url, .. } => {
                        let l = if running { "QUAND LA LISTE EST FINIE" } else { "INSTALLER" };
                        let iw = text_w(ui, &format!("[{l}]"), 13.0) + 8.0;
                        let (ic, _) = bracket(ui, Pos2::new(rmax - iw + 4.0, y), Id::new("set_inst"), l, !running);
                        if ic {
                            self.upd_banner = true;
                            update::install(self.upd.clone(), url.clone(), ctx.clone());
                        }
                    }
                    UpdState::Failed(_) | UpdState::CheckFailed(_) => {
                        let iw = text_w(ui, "[PAGE GITHUB]", 13.0) + 8.0;
                        let (ic, _) = bracket(ui, Pos2::new(rmax - iw + 4.0, y), Id::new("set_gh"), "PAGE GITHUB", true);
                        if ic {
                            update::open_page();
                        }
                    }
                    _ => {}
                }
                let right_bottom = y + 10.0;

                // ---- carte : fond + ombre tramée (posés sous le contenu) ----
                let card = Rect::from_min_max(
                    Pos2::new(x0, top),
                    Pos2::new(x0 + card_w, left_bottom.max(right_bottom) + pad),
                );
                let mut sh = Vec::new();
                let sr = card.translate(Vec2::new(6.0, 6.0));
                let s = 2.0;
                let (cols, rows) = ((sr.width() / s) as i32, (sr.height() / s) as i32);
                for yy in 0..rows {
                    for xx in 0..cols {
                        let pos = Pos2::new(sr.min.x + xx as f32 * s, sr.min.y + yy as f32 * s);
                        if (xx + yy) % 2 == 0 && !card.contains(pos + Vec2::splat(s / 2.0)) {
                            sh.push(egui::Shape::rect_filled(Rect::from_min_size(pos, Vec2::splat(s)), 0.0, BLACK));
                        }
                    }
                }
                let p = ui.painter();
                p.set(veil, egui::Shape::rect_filled(screen, 0.0, Color32::from_white_alpha(225)));
                p.set(shadow, egui::Shape::Vec(sh));
                p.set(
                    card_bg,
                    egui::Shape::Vec(vec![
                        egui::Shape::rect_filled(card, 0.0, WHITE),
                        egui::Shape::rect_stroke(card, 0.0, Stroke::new(2.0, BLACK), StrokeKind::Inside),
                    ]),
                );

                // apparition : la carte s'ouvre en 6 paliers
                let k = steps(prog(now, self.settings_t, 0.16), 6.0);
                if k < 1.0 {
                    animating = true;
                    let h = card.height() * (1.0 - k) / 2.0;
                    let hide = [
                        Rect::from_min_max(card.min - Vec2::splat(8.0), Pos2::new(card.max.x + 8.0, card.min.y + h)),
                        Rect::from_min_max(Pos2::new(card.min.x - 8.0, card.max.y - h), card.max + Vec2::splat(8.0)),
                    ];
                    for r in hide {
                        ui.painter().rect_filled(r, 0.0, Color32::from_gray(250));
                    }
                }

                let outside = bg.clicked()
                    && ctx
                        .input(|i| i.pointer.interact_pos())
                        .is_some_and(|pos| !card.expand(8.0).contains(pos));
                let esc = ctx.input(|i| i.key_pressed(Key::Escape));
                if close || outside || esc {
                    self.settings_open = false;
                    ctx.memory_mut(|m| m.surrender_focus(name_id));
                }
            });
        animating
    }

    /// Bandeau noir en haut : nouvelle version disponible.
    pub(crate) fn draw_update_banner(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, screen: Rect) -> bool {
        let st = self.upd.lock().map(|s| s.clone()).unwrap_or(UpdState::Idle);
        if st == UpdState::Ready {
            if !self.relaunched {
                self.relaunched = true;
                if update::relaunch() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else if let Ok(mut s) = self.upd.lock() {
                    *s = UpdState::Failed("RELANCE L'APP À LA MAIN".into());
                }
            }
            return true;
        }
        let show = self.upd_banner
            && matches!(st, UpdState::Available { .. } | UpdState::Downloading(_) | UpdState::Failed(_));
        if !show {
            return false;
        }
        let running = self.busy();
        let bar = Rect::from_min_size(screen.min, Vec2::new(screen.width(), 34.0));
        // le bandeau capte les clics de sa zone
        ui.interact(bar, Id::new("upd_bar"), Sense::click());
        let p = ui.painter().clone();
        p.rect_filled(bar, 0.0, BLACK);
        let y = bar.center().y;
        let txt = match &st {
            UpdState::Available { ver, .. } => format!("NOUVELLE VERSION {ver} DISPONIBLE"),
            UpdState::Downloading(k) => format!("MISE À JOUR… {:.0} %", k * 100.0),
            UpdState::Failed(e) => format!("MISE À JOUR RATÉE : {}", clip(e, 40)),
            _ => String::new(),
        };
        p.text(Pos2::new(bar.min.x + 32.0, y), Align2::LEFT_CENTER, txt, mono(13.0), WHITE);
        if let UpdState::Downloading(k) = st {
            // jauge en 20 carrés
            let n = 20;
            let filled = (k * n as f32).floor() as i32;
            let x1 = bar.max.x - 32.0;
            for i in 0..n {
                let r = Rect::from_min_size(Pos2::new(x1 - (n - i) as f32 * 10.0, y - 4.0), Vec2::splat(8.0));
                if i < filled {
                    p.rect_filled(r, 0.0, WHITE);
                } else {
                    p.rect_stroke(r, 0.0, Stroke::new(1.0, WHITE), StrokeKind::Inside);
                }
            }
            return true;
        }
        // boutons blancs, inversés au survol
        let mut x = bar.max.x - 32.0;
        let labels: Vec<&str> = match &st {
            UpdState::Available { .. } => vec!["PLUS TARD", if running { "QUAND LA LISTE EST FINIE" } else { "METTRE À JOUR" }],
            _ => vec!["FERMER", "PAGE GITHUB"],
        };
        for (i, l) in labels.iter().enumerate() {
            let g = p.layout_no_wrap(format!("[{l}]"), mono(13.0), WHITE);
            let r = Rect::from_min_size(Pos2::new(x - g.size().x, y - g.size().y / 2.0), g.size()).expand(4.0);
            x = r.min.x - 14.0;
            let resp = ui.interact(r, Id::new(("upd_btn", i)), Sense::click());
            let enabled = !(i == 1 && running && matches!(st, UpdState::Available { .. }));
            let col = if resp.hovered() && enabled {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
                p.rect_filled(r, 0.0, WHITE);
                BLACK
            } else if enabled {
                WHITE
            } else {
                GREY
            };
            p.galley(r.min + Vec2::splat(4.0), g, col);
            if resp.clicked() && enabled {
                match (i, &st) {
                    (0, _) => self.upd_banner = false,
                    (1, UpdState::Available { url, .. }) => {
                        update::install(self.upd.clone(), url.clone(), ctx.clone());
                    }
                    (1, _) => update::open_page(),
                    _ => {}
                }
            }
        }
        false
    }
}

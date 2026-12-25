// ---------- Upscale IA ----------
// Real-ESRGAN tourne sur la carte graphique du PC. La vidéo passe par petits
// paquets d'images : ffmpeg décode, Real-ESRGAN agrandit, ffmpeg réencode avec
// le son d'origine. Le disque ne garde jamais plus d'un paquet à la fois.
// Si la carte graphique ne suit pas, l'API Replicate prend le relais (avec la
// clé que l'utilisateur a collée dans l'app).

use super::*;

const RESR_URL: &str =
    "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesrgan-ncnn-vulkan-20220424-windows.zip";
const RESR_EXE: &str = "realesrgan-ncnn-vulkan.exe";
const CUGAN_URL: &str =
    "https://github.com/nihui/realcugan-ncnn-vulkan/releases/download/20220728/realcugan-ncnn-vulkan-20220728-windows.zip";
const CUGAN_EXE: &str = "realcugan-ncnn-vulkan.exe";
/// Modèle Replicate (en ligne).
const MODEL: &str = "realesr-animevideov3";
/// Images par paquet.
const CHUNK: usize = 24;
const API: &str = "https://api.replicate.com/v1";
const API_MODEL: &str = "lucataco/real-esrgan-video";
const API_MAX: u64 = 100 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Upscale {
    Off,
    X2,
    K4,
}

/// Modèle IA utilisé pour l'upscale sur le PC.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LocalModel {
    Video,
    Real,
    Anime,
    Cugan,
}

impl LocalModel {
    pub const ALL: [LocalModel; 4] = [LocalModel::Video, LocalModel::Real, LocalModel::Anime, LocalModel::Cugan];

    pub fn name(self) -> &'static str {
        match self {
            LocalModel::Video => "RAPIDE VIDÉO",
            LocalModel::Real => "RÉALISTE",
            LocalModel::Anime => "ANIME",
            LocalModel::Cugan => "REAL-CUGAN",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            LocalModel::Video => "video",
            LocalModel::Real => "real",
            LocalModel::Anime => "anime",
            LocalModel::Cugan => "cugan",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.key() == k)
    }

    /// Nom du modèle Real-ESRGAN (aucun pour Real-CUGAN).
    fn resr_name(self) -> Option<&'static str> {
        match self {
            LocalModel::Video => Some("realesr-animevideov3"),
            LocalModel::Real => Some("realesrgan-x4plus"),
            LocalModel::Anime => Some("realesrgan-x4plus-anime"),
            LocalModel::Cugan => None,
        }
    }

    /// Les modèles x4plus ne savent faire que x4 ; l'encodeur ramène ensuite à la bonne taille.
    fn factor(self, wanted: u32) -> u32 {
        match self {
            LocalModel::Real | LocalModel::Anime => 4,
            _ => wanted,
        }
    }

    /// Taille de tuile : les modèles x4plus plantent la mémoire du GPU en mode auto.
    fn tile(self) -> &'static str {
        match self {
            LocalModel::Real | LocalModel::Anime => "200",
            _ => "0",
        }
    }

    fn args(self, factor: u32) -> Vec<String> {
        let f = factor.to_string();
        match self.resr_name() {
            Some(m) => vec!["-n".into(), m.into(), "-s".into(), f],
            None => vec!["-n".into(), "0".into(), "-s".into(), f, "-m".into(), "models-se".into()],
        }
    }
}

impl Upscale {
    pub const ALL: [Upscale; 3] = [Upscale::Off, Upscale::X2, Upscale::K4];

    pub fn name(self) -> &'static str {
        match self {
            Upscale::Off => "OFF",
            Upscale::X2 => "X2",
            Upscale::K4 => "4K",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Upscale::Off => "off",
            Upscale::X2 => "x2",
            Upscale::K4 => "4k",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|u| u.key() == k)
    }
}

fn note(h: &Handle, msg: &str) {
    let msg = msg.to_string();
    set(h, |s| s.note = msg);
}

/// Un seul upscale local à la fois : il prend toute la carte graphique.
static GPU: Mutex<()> = Mutex::new(());

/// Facteur Real-ESRGAN et hauteur visée (côté court de l'image).
fn plan(mode: Upscale, w: u32, hgt: u32) -> Option<(u32, u32)> {
    let short = w.min(hgt);
    if short == 0 || short >= 2160 {
        return None;
    }
    match mode {
        Upscale::Off => None,
        Upscale::X2 => Some((2, (short * 2).min(2160))),
        Upscale::K4 => {
            let f = [2, 3, 4].into_iter().find(|f| short * f >= 2160).unwrap_or(4);
            Some((f, 2160))
        }
    }
}

fn parse_rate(r: &str) -> Option<f64> {
    let (a, b) = r.split_once('/').unwrap_or((r, "1"));
    let (a, b): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (a > 0.0 && b > 0.0).then(|| a / b)
}

pub(super) fn upscale(file: &Path, ffmpeg: &Path, opts: &Opts, h: &Handle, i: usize, n: usize) -> Result<(), String> {
    if opts.upscale == Upscale::Off {
        return Ok(());
    }
    let Some(p) = probe(ffmpeg, file) else { return Ok(()) };
    let Some((factor, target)) = plan(opts.upscale, p.width, p.height) else {
        if p.width.min(p.height) >= 2160 {
            note(h, "DÉJÀ EN 4K, PAS D'UPSCALE");
        }
        return Ok(());
    };
    match enlarge(file, file, ffmpeg, &p, opts, factor, target, h, i, n) {
        Err(e) if e != "__CANCEL__" => {
            note(h, &format!("UPSCALE IMPOSSIBLE : {e}"));
            Ok(())
        }
        r => r,
    }
}

/// Upscale d'une vidéo du PC vers `dest`. Ici un échec est une vraie erreur.
pub(super) fn import(file: &Path, dest: &Path, ffmpeg: &Path, opts: &Opts, h: &Handle) -> Result<(), String> {
    let p = probe(ffmpeg, file).filter(|p| p.width > 0).ok_or("VIDÉO ILLISIBLE")?;
    let (factor, target) = plan(opts.upscale, p.width, p.height).ok_or("DÉJÀ EN 4K, PAS D'UPSCALE")?;
    enlarge(file, dest, ffmpeg, &p, opts, factor, target, h, 0, 1)
}

/// Sur le PC d'abord, puis en ligne si ça échoue et qu'une clé est enregistrée.
#[allow(clippy::too_many_arguments)]
fn enlarge(
    file: &Path,
    dest: &Path,
    ffmpeg: &Path,
    p: &Probe,
    opts: &Opts,
    factor: u32,
    target: u32,
    h: &Handle,
    i: usize,
    n: usize,
) -> Result<(), String> {
    let local = {
        let _g = turn(&GPU, h, "ATTENTE DE LA CARTE GRAPHIQUE")?;
        local_upscale(file, dest, ffmpeg, p, opts.model, factor, target, h, i, n)
    };
    let err = match local {
        Err(e) if e != "__CANCEL__" => e,
        r => return r,
    };
    let Some(key) = opts.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) else {
        return Err(err);
    };
    if key.starts_with("mhk_") {
        mh_upscale(file, dest, ffmpeg, p, target, key, h, i, n)?;
    } else {
        api_upscale(file, dest, ffmpeg, p, target, key, h, i, n)?;
    }
    note(h, "UPSCALE FAIT EN LIGNE");
    Ok(())
}

// ----- Real-ESRGAN en local -----

fn resr_dir() -> PathBuf {
    bin_dir().join("realesrgan")
}

fn cugan_dir() -> PathBuf {
    bin_dir().join("realcugan")
}

/// Installe le moteur du modèle choisi s'il manque, et renvoie son exe.
fn ensure_engine(model: LocalModel, h: &Handle) -> Result<PathBuf, String> {
    let _g = turn(&SETUP, h, "ATTENTE DE L'INSTALLATION")?;
    let (url, dir, exe_name, models, check, tag) = match model.resr_name() {
        Some(m) => {
            let check = if model == LocalModel::Video { format!("{m}-x4.bin") } else { format!("{m}.bin") };
            (RESR_URL, resr_dir(), RESR_EXE, "models", check, "realesrgan")
        }
        None => (CUGAN_URL, cugan_dir(), CUGAN_EXE, "models-se", "up2x-no-denoise.bin".to_string(), "realcugan"),
    };
    let exe = dir.join(exe_name);
    if exe.is_file() && dir.join(models).join(&check).is_file() {
        return Ok(exe);
    }
    std::fs::create_dir_all(bin_dir()).map_err(|e| e.to_string())?;
    let zip_path = bin_dir().join(format!("{tag}.zip"));
    http_download(url, &zip_path, h, &format!("INSTALLATION MODÈLE {}", model.name()))?;
    set(h, |s| {
        s.label = "EXTRACTION MODÈLE IA".into();
        s.busy_bar = true;
        s.info.clear();
    });
    let work = bin_dir().join(format!("{tag}_new"));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.join(models)).map_err(|e| e.to_string())?;
    let marker = format!("{models}/");
    {
        let f = std::fs::File::open(&zip_path).map_err(|e| e.to_string())?;
        let mut archive = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().map(|n| n.replace('\\', "/")).unwrap_or_default();
            let base = name.rsplit('/').next().unwrap_or("").to_string();
            let in_models = name.contains(&marker);
            let out = if in_models {
                work.join(models).join(&base)
            } else if !name.contains("models") && (base == exe_name || base.to_ascii_lowercase().ends_with(".dll")) {
                work.join(&base)
            } else {
                continue;
            };
            let mut o = std::fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut o).map_err(|e| e.to_string())?;
        }
    }
    let _ = std::fs::remove_file(&zip_path);
    if !work.join(exe_name).is_file() || !work.join(models).join(&check).is_file() {
        let _ = std::fs::remove_dir_all(&work);
        return Err("UPSCALER INTROUVABLE DANS L'ARCHIVE".into());
    }
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&work, &dir).map_err(|e| e.to_string())?;
    Ok(exe)
}

fn tiny_bmp(w: u32, hgt: u32) -> Vec<u8> {
    let row = (w * 3).div_ceil(4) * 4;
    let data = row * hgt;
    let size = 54 + data;
    let mut v = Vec::with_capacity(size as usize);
    v.extend_from_slice(b"BM");
    v.extend_from_slice(&size.to_le_bytes());
    v.extend_from_slice(&[0u8; 4]);
    v.extend_from_slice(&54u32.to_le_bytes());
    v.extend_from_slice(&40u32.to_le_bytes());
    v.extend_from_slice(&(w as i32).to_le_bytes());
    v.extend_from_slice(&(hgt as i32).to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&24u16.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&data.to_le_bytes());
    v.extend_from_slice(&2835i32.to_le_bytes());
    v.extend_from_slice(&2835i32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    for y in 0..hgt {
        for x in 0..row {
            v.push(((x * 7 + y * 13) % 251) as u8);
        }
    }
    v
}

/// Note une carte graphique : la dédiée avant celle intégrée au processeur.
fn gpu_score(name: &str) -> u32 {
    let n = name.to_ascii_lowercase();
    if n.contains("llvmpipe") || n.contains("swiftshader") || n.contains("microsoft basic") {
        0
    } else if n.contains("nvidia") || n.contains("geforce") || n.contains("rtx") || n.contains("quadro") {
        4
    } else if n.contains("radeon rx") || n.contains("radeon pro") || n.contains(" arc") {
        3
    } else {
        1
    }
}

/// Lance Real-ESRGAN une fois sur une petite image, lit la liste des cartes
/// graphiques qu'il affiche et garde la plus puissante.
fn pick_gpu(exe: &Path, test_args: &[String]) -> Result<u32, String> {
    static CACHE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    if let Some(g) = CACHE.get() {
        return Ok(*g);
    }
    let dir = tmp_dir().join("gpu_test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let input = dir.join("in.bmp");
    let output = dir.join("out.png");
    std::fs::write(&input, tiny_bmp(32, 32)).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    if let Some(d) = exe.parent() {
        cmd.current_dir(d);
    }
    cmd.arg("-i").arg(&input).arg("-o").arg(&output).args(test_args);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    hidden(&mut cmd);
    let out = cmd.output().map_err(|e| format!("UPSCALER IA BLOQUÉ ({e})"))?;
    let text = String::from_utf8_lossy(&out.stderr);
    let mut best: Option<(u32, u32)> = None; // (score, id)
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix('[') else { continue };
        let Some((inner, _)) = rest.split_once(']') else { continue };
        let Some((id, name)) = inner.split_once(' ') else { continue };
        let Ok(id) = id.parse::<u32>() else { continue };
        let sc = gpu_score(name);
        if best.is_none_or(|(bs, _)| sc > bs) {
            best = Some((sc, id));
        }
    }
    let ok = out.status.success() && output.is_file();
    let _ = std::fs::remove_dir_all(&dir);
    let Some((_, id)) = best else {
        return Err("CARTE GRAPHIQUE NON COMPATIBLE (VULKAN)".into());
    };
    if !ok {
        let why = text.lines().filter(|l| !l.trim_start().starts_with('[') && !l.contains('%')).last().unwrap_or("").trim().to_string();
        return Err(format!("LA CARTE GRAPHIQUE A REFUSÉ L'UPSCALE {why}").trim().to_string());
    }
    let _ = CACHE.set(id);
    Ok(id)
}

/// Lit 6 octets ; `false` si le flux est fini proprement.
fn read_head(rd: &mut impl Read, head: &mut [u8; 6]) -> Result<bool, String> {
    let mut got = 0;
    while got < head.len() {
        let r = rd.read(&mut head[got..]).map_err(|e| e.to_string())?;
        if r == 0 {
            return if got == 0 { Ok(false) } else { Err("FLUX VIDÉO COUPÉ".into()) };
        }
        got += r;
    }
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn local_upscale(
    file: &Path,
    dest: &Path,
    ffmpeg: &Path,
    p: &Probe,
    model: LocalModel,
    factor: u32,
    target: u32,
    h: &Handle,
    i: usize,
    n: usize,
) -> Result<(), String> {
    let factor = model.factor(factor);
    let exe = ensure_engine(model, h)?;
    set(h, |s| {
        s.label = "PRÉPARATION UPSCALE IA".into();
        s.busy_bar = true;
        s.info.clear();
    });
    let gpu = pick_gpu(&exe, &model.args(factor))?;
    let fps = parse_rate(&p.fps).map(|_| p.fps.clone()).unwrap_or_else(|| "30".into());
    let fps_f = parse_rate(&fps).unwrap_or(30.0);
    let total = ((p.duration * fps_f).round() as u64).max(1);

    let work = tmp_dir().join("upscale");
    let din = work.join("in");
    let dout = work.join("out");
    let tmp = dest.with_extension("axdup.mp4");

    let mut dec = Command::new(ffmpeg);
    dec.args(["-hide_banner", "-v", "error", "-nostdin", "-i"]).arg(file);
    dec.args(["-map", "0:v:0", "-vf", &format!("fps={fps}"), "-f", "image2pipe", "-c:v", "bmp", "-pix_fmt", "bgr24", "-"]);
    dec.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    hidden(&mut dec);
    let mut dec = dec.spawn().map_err(|e| format!("Impossible de lancer ffmpeg ({e})"))?;

    // calculé par ffmpeg sur l'image reçue : une vidéo de téléphone est annoncée couchée mais décodée debout
    let scale = format!("scale=w='if(gte(iw,ih),-2,{target})':h='if(gte(iw,ih),{target},-2)':flags=lanczos");
    let mut enc = Command::new(ffmpeg);
    enc.args(["-hide_banner", "-v", "error", "-y", "-f", "image2pipe", "-framerate", &fps, "-c:v", "png", "-i", "-", "-i"])
        .arg(file);
    enc.args(["-map", "0:v:0", "-map", "1:a?", "-map_metadata", "1", "-vf", &scale]);
    enc.args(enc_args(pick_encoder(ffmpeg), false));
    if p.acodec == "aac" {
        enc.args(["-c:a", "copy"]);
    } else {
        enc.args(["-c:a", "aac", "-b:a", "192k"]);
    }
    enc.args(["-movflags", "+faststart"]).arg(&tmp);
    enc.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    hidden(&mut enc);
    let mut enc = match enc.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = dec.kill();
            let _ = dec.wait();
            return Err(format!("Impossible de lancer ffmpeg ({e})"));
        }
    };

    let base = format!("UPSCALE IA X{factor}");
    let label = if n > 1 { format!("{base} {}/{n}", i + 1) } else { base };
    let started = std::time::Instant::now();

    let res = (|| -> Result<(), String> {
        let out = dec.stdout.take().ok_or("FLUX VIDÉO ILLISIBLE")?;
        let mut rd = BufReader::with_capacity(1 << 20, out);
        let mut wr = enc.stdin.take().ok_or("ENCODEUR ILLISIBLE")?;
        let mut done: u64 = 0;
        loop {
            if cancelled(h) {
                return Err("__CANCEL__".into());
            }
            let _ = std::fs::remove_dir_all(&work);
            std::fs::create_dir_all(&din).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&dout).map_err(|e| e.to_string())?;

            // 1. un paquet d'images sorti de ffmpeg
            let mut k = 0;
            while k < CHUNK {
                let mut head = [0u8; 6];
                if !read_head(&mut rd, &mut head)? {
                    break;
                }
                if &head[..2] != b"BM" {
                    return Err("FLUX VIDÉO ILLISIBLE".into());
                }
                let size = u32::from_le_bytes([head[2], head[3], head[4], head[5]]) as usize;
                if size < 54 {
                    return Err("FLUX VIDÉO ILLISIBLE".into());
                }
                let mut buf = vec![0u8; size];
                buf[..6].copy_from_slice(&head);
                rd.read_exact(&mut buf[6..]).map_err(|_| "FLUX VIDÉO COUPÉ")?;
                std::fs::write(din.join(format!("{k:08}.bmp")), &buf).map_err(|e| e.to_string())?;
                k += 1;
            }
            if k == 0 {
                break;
            }

            // 2. Real-ESRGAN sur la carte graphique
            let mut c = Command::new(&exe);
            if let Some(d) = exe.parent() {
                c.current_dir(d);
            }
            c.arg("-i").arg(&din).arg("-o").arg(&dout);
            c.args(model.args(factor)).args(["-f", "png", "-g", &gpu.to_string(), "-t", model.tile()]);
            c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            hidden(&mut c);
            let mut child = c.spawn().map_err(|e| format!("UPSCALER IA BLOQUÉ ({e})"))?;
            track(h, child.id());
            let status = child.wait().map_err(|e| e.to_string())?;
            set(h, |s| s.pid = None);
            if cancelled(h) {
                return Err("__CANCEL__".into());
            }
            if !status.success() {
                return Err("L'UPSCALER IA S'EST ARRÊTÉ".into());
            }

            // 3. les images agrandies partent dans l'encodeur, dans l'ordre
            let mut outs: Vec<PathBuf> = std::fs::read_dir(&dout)
                .map_err(|e| e.to_string())?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")))
                .collect();
            outs.sort();
            if outs.len() != k {
                return Err("IMAGES MANQUANTES APRÈS UPSCALE".into());
            }
            for f in &outs {
                let bytes = std::fs::read(f).map_err(|e| e.to_string())?;
                wr.write_all(&bytes).map_err(|_| "L'ENCODEUR S'EST ARRÊTÉ")?;
            }

            done += k as u64;
            let frac = (done as f64 / total as f64).clamp(0.0, 1.0);
            let el = started.elapsed().as_secs_f64();
            let ips = done as f64 / el.max(0.001);
            let eta = if frac > 0.01 { Some(el / frac - el) } else { None };
            let overall = ((i as f64 + frac) / n as f64) as f32;
            let label = label.clone();
            set(h, |s| {
                s.label = label;
                s.busy_bar = false;
                s.pct = overall;
                let speed = format!("{ips:.1} IMG/S").replace('.', ",");
                s.info = match eta {
                    Some(e) => format!("{}% · {speed} · RESTE {}", (frac * 100.0) as u32, fmt_eta(e)),
                    None => format!("{}% · {speed}", (frac * 100.0) as u32),
                };
            });
            if k < CHUNK {
                break;
            }
        }
        drop(wr);
        set(h, |s| {
            s.label = "FINALISATION UPSCALE".into();
            s.busy_bar = true;
        });
        let st = enc.wait().map_err(|e| e.to_string())?;
        let _ = dec.wait();
        let good = st.success() && std::fs::metadata(&tmp).map(|m| m.len() > 0).unwrap_or(false);
        if !good {
            return Err("L'ENCODAGE FINAL A ÉCHOUÉ".into());
        }
        Ok(())
    })();

    let _ = std::fs::remove_dir_all(&work);
    match res {
        Ok(()) => std::fs::rename(&tmp, dest).map_err(|e| e.to_string()),
        Err(e) => {
            let _ = dec.kill();
            let _ = enc.kill();
            let _ = dec.wait();
            let _ = enc.wait();
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

// ----- API Replicate (secours) -----

fn api_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(401) | ureq::Error::StatusCode(403) => "CLÉ API REFUSÉE".into(),
        ureq::Error::StatusCode(402) => "PLUS DE CRÉDIT SUR LE COMPTE API".into(),
        ureq::Error::StatusCode(413) => "VIDÉO TROP LOURDE POUR L'API".into(),
        ureq::Error::StatusCode(429) => "API SATURÉE, RÉESSAIE PLUS TARD".into(),
        other => format!("API INJOIGNABLE ({other})"),
    }
}

/// Lit une chaîne JSON qui suit `"key":` (ou le premier élément d'une liste).
fn json_str(t: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let mut from = 0;
    while let Some(pos) = t[from..].find(&pat) {
        let after = from + pos + pat.len();
        if let Some(r) = t[after..].trim_start().strip_prefix(':') {
            let r = r.trim_start();
            let r = r.strip_prefix('[').map(str::trim_start).unwrap_or(r);
            return r.strip_prefix('"').map(unescape);
        }
        from = after;
    }
    None
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => break,
            '\\' => match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') => {
                    let hex: String = it.by_ref().take(4).collect();
                    if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        out.push(ch);
                    }
                }
                Some(o) => out.push(o),
                None => break,
            },
            c => out.push(c),
        }
    }
    out
}

fn read_body(mut r: ureq::http::Response<ureq::Body>) -> Result<String, String> {
    r.body_mut().read_to_string().map_err(|e| format!("RÉPONSE API ILLISIBLE ({e})"))
}

fn sleep_or_cancel(h: &Handle, secs: u64) -> bool {
    for _ in 0..secs * 5 {
        if cancelled(h) {
            return true;
        }
        thread::sleep(std::time::Duration::from_millis(200));
    }
    cancelled(h)
}

#[allow(clippy::too_many_arguments)]
fn api_upscale(
    file: &Path,
    dest: &Path,
    ffmpeg: &Path,
    p: &Probe,
    target: u32,
    key: &str,
    h: &Handle,
    i: usize,
    n: usize,
) -> Result<(), String> {
    let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    if size > API_MAX {
        return Err("VIDÉO TROP LOURDE POUR L'API (100 MO MAX)".into());
    }
    let tag = if n > 1 { format!(" {}/{n}", i + 1) } else { String::new() };
    set(h, |s| {
        s.label = format!("ENVOI À L'API UPSCALE{tag}");
        s.busy_bar = true;
        s.info.clear();
    });
    let auth = format!("Bearer {key}");

    // version du modèle
    let r = ureq::get(&format!("{API}/models/{API_MODEL}"))
        .header("Authorization", &auth)
        .call()
        .map_err(api_err)?;
    let txt = read_body(r)?;
    let version = txt
        .find("\"latest_version\"")
        .and_then(|at| json_str(&txt[at..], "id"))
        .ok_or("MODÈLE API INTROUVABLE")?;

    // envoi de la vidéo
    let boundary = format!("axd{:016x}", fastrand::u64(..));
    let mut body: Vec<u8> = Vec::with_capacity(size as usize + 512);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"content\"; filename=\"video.mp4\"\r\nContent-Type: video/mp4\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend(std::fs::read(file).map_err(|e| e.to_string())?);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let r = ureq::post(&format!("{API}/files"))
        .header("Authorization", &auth)
        .header("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
        .send(&body[..])
        .map_err(api_err)?;
    drop(body);
    let txt = read_body(r)?;
    let video_url = json_str(&txt, "get").ok_or("ENVOI À L'API RATÉ")?;

    // lancement
    let res = if target > 1440 {
        "4k"
    } else if target > 1080 {
        "2k"
    } else {
        "FHD"
    };
    let payload = format!(
        r#"{{"version":"{version}","input":{{"video_path":"{video_url}","resolution":"{res}","model":"{MODEL}"}}}}"#
    );
    let r = ureq::post(&format!("{API}/predictions"))
        .header("Authorization", &auth)
        .header("Content-Type", "application/json")
        .send(payload.as_bytes())
        .map_err(api_err)?;
    let txt = read_body(r)?;
    let get_url = json_str(&txt, "get").ok_or("API : LANCEMENT RATÉ")?;
    let cancel_url = json_str(&txt, "cancel");

    // attente du résultat
    let started = std::time::Instant::now();
    let output = loop {
        if sleep_or_cancel(h, 3) {
            if let Some(c) = &cancel_url {
                let _ = ureq::post(c).header("Authorization", &auth).send_empty();
            }
            return Err("__CANCEL__".into());
        }
        let r = ureq::get(&get_url).header("Authorization", &auth).call().map_err(api_err)?;
        let txt = read_body(r)?;
        let status = json_str(&txt, "status").unwrap_or_default();
        match status.as_str() {
            "succeeded" => break json_str(&txt, "output").ok_or("API : RÉSULTAT VIDE")?,
            "failed" | "canceled" => {
                let why = json_str(&txt, "error").unwrap_or_else(|| "ÉCHEC".into());
                return Err(format!("API : {}", clip_str(&why, 60)));
            }
            _ => {}
        }
        let el = started.elapsed().as_secs();
        if el > 3 * 3600 {
            return Err("API : TROP LONG".into());
        }
        let wait = if status == "starting" { "DÉMARRAGE" } else { "EN COURS" };
        set(h, |s| {
            s.label = format!("UPSCALE EN LIGNE{tag}");
            s.busy_bar = true;
            s.info = format!("{wait} · {}:{:02}", el / 60, el % 60);
        });
    };

    // récupération
    set(h, |s| {
        s.label = format!("RÉCUPÉRATION UPSCALE{tag}");
        s.info.clear();
    });
    let up = tmp_dir().join("api_upscale.mp4");
    {
        let mut r = ureq::get(&output).call().map_err(api_err)?;
        let mut rd = r.body_mut().with_config().limit(u64::MAX).reader();
        let mut f = std::fs::File::create(&up).map_err(|e| e.to_string())?;
        std::io::copy(&mut rd, &mut f).map_err(|e| format!("RÉCUPÉRATION COUPÉE ({e})"))?;
    }

    finish_api(&up, file, dest, ffmpeg, p, h, i, n)
}

/// Remet le son d'origine sur la vidéo agrandie reçue de l'API puis remplace le fichier.
#[allow(clippy::too_many_arguments)]
fn finish_api(up: &Path, file: &Path, dest: &Path, ffmpeg: &Path, p: &Probe, h: &Handle, i: usize, n: usize) -> Result<(), String> {
    let up = up.to_path_buf();
    let tmp = dest.with_extension("axdup.mp4");
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-v", "error", "-y", "-i"]).arg(&up).arg("-i").arg(file);
    cmd.args(["-map", "0:v:0", "-map", "1:a?", "-map_metadata", "1", "-c:v", "copy"]);
    if p.acodec == "aac" {
        cmd.args(["-c:a", "copy"]);
    } else {
        cmd.args(["-c:a", "aac", "-b:a", "192k"]);
    }
    cmd.args(["-shortest", "-movflags", "+faststart"]).arg(&tmp);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    hidden(&mut cmd);
    let ok = cmd.status().map(|s| s.success()).unwrap_or(false)
        && std::fs::metadata(&tmp).map(|m| m.len() > 0).unwrap_or(false);
    let _ = std::fs::remove_file(&up);
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        return Err("ASSEMBLAGE DU RÉSULTAT RATÉ".into());
    }
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())?;
    // le résultat peut arriver dans un format mal lu : même contrôle qu'au téléchargement
    fix_video(dest, ffmpeg, h, i, n)
}

// ----- API Magic Hour -----

const MH_API: &str = "https://api.magichour.ai/v1";

fn mh_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(402) => "MAGIC HOUR : PLUS DE CRÉDIT (FORFAIT PAYANT REQUIS)".into(),
        ureq::Error::StatusCode(422) => "MAGIC HOUR : DEMANDE REFUSÉE (FORFAIT PAYANT REQUIS ?)".into(),
        other => api_err(other),
    }
}

#[allow(clippy::too_many_arguments)]
fn mh_upscale(
    file: &Path,
    dest: &Path,
    ffmpeg: &Path,
    p: &Probe,
    target: u32,
    key: &str,
    h: &Handle,
    i: usize,
    n: usize,
) -> Result<(), String> {
    let tag = if n > 1 { format!(" {}/{n}", i + 1) } else { String::new() };
    set(h, |s| {
        s.label = format!("ENVOI À MAGIC HOUR{tag}");
        s.busy_bar = true;
        s.info.clear();
    });
    let auth = format!("Bearer {key}");

    // adresse d'envoi
    let r = ureq::post(&format!("{MH_API}/files/upload-urls"))
        .header("Authorization", &auth)
        .header("Content-Type", "application/json")
        .send(r#"{"items":[{"type":"video","extension":"mp4"}]}"#.as_bytes())
        .map_err(mh_err)?;
    let txt = read_body(r)?;
    let upload_url = json_str(&txt, "upload_url").ok_or("MAGIC HOUR : ENVOI IMPOSSIBLE")?;
    let file_path = json_str(&txt, "file_path").ok_or("MAGIC HOUR : ENVOI IMPOSSIBLE")?;

    // envoi de la vidéo
    let data = std::fs::read(file).map_err(|e| e.to_string())?;
    ureq::put(&upload_url)
        .header("Content-Type", "video/mp4")
        .send(&data[..])
        .map_err(|e| format!("ENVOI À MAGIC HOUR RATÉ ({e})"))?;
    drop(data);

    // lancement
    let res = if target > 1440 {
        "4k"
    } else if target > 1080 {
        "2k"
    } else if target > 720 {
        "1080p"
    } else {
        "720p"
    };
    let end = (p.duration.max(1.0) * 1000.0).round() / 1000.0;
    let fp = file_path.replace('\\', "\\\\").replace('"', "\\\"");
    let payload = format!(
        r#"{{"name":"AxelouDownloader","assets":{{"video_file_path":"{fp}"}},"resolution":"{res}","start_seconds":0,"end_seconds":{end}}}"#
    );
    let idem = format!("axd-{:016x}", fastrand::u64(..));
    let r = ureq::post(&format!("{MH_API}/ai-video-upscaler"))
        .header("Authorization", &auth)
        .header("Content-Type", "application/json")
        .header("Idempotency-Key", &idem)
        .send(payload.as_bytes())
        .map_err(mh_err)?;
    let txt = read_body(r)?;
    let id = json_str(&txt, "id").ok_or("MAGIC HOUR : LANCEMENT RATÉ")?;

    // attente du résultat
    let started = std::time::Instant::now();
    let output = loop {
        if sleep_or_cancel(h, 3) {
            return Err("__CANCEL__".into());
        }
        let r = ureq::get(&format!("{MH_API}/video-projects/{id}"))
            .header("Authorization", &auth)
            .call()
            .map_err(mh_err)?;
        let txt = read_body(r)?;
        let status = json_str(&txt, "status").unwrap_or_default();
        match status.as_str() {
            "complete" => {
                let at = txt.find("\"downloads\"").ok_or("MAGIC HOUR : RÉSULTAT VIDE")?;
                break json_str(&txt[at..], "url").ok_or("MAGIC HOUR : RÉSULTAT VIDE")?;
            }
            "error" | "canceled" => {
                let why = json_str(&txt, "message").unwrap_or_else(|| "ÉCHEC (CRÉDITS RENDUS)".into());
                return Err(format!("MAGIC HOUR : {}", clip_str(&why, 60)));
            }
            _ => {}
        }
        let el = started.elapsed().as_secs();
        if el > 3 * 3600 {
            return Err("MAGIC HOUR : TROP LONG".into());
        }
        set(h, |s| {
            s.label = format!("UPSCALE MAGIC HOUR{tag}");
            s.busy_bar = true;
            s.info = format!("EN COURS · {}:{:02}", el / 60, el % 60);
        });
    };

    // récupération
    set(h, |s| {
        s.label = format!("RÉCUPÉRATION UPSCALE{tag}");
        s.info.clear();
    });
    let up = tmp_dir().join("api_upscale.mp4");
    {
        let mut r = ureq::get(&output).call().map_err(api_err)?;
        let mut rd = r.body_mut().with_config().limit(u64::MAX).reader();
        let mut f = std::fs::File::create(&up).map_err(|e| e.to_string())?;
        std::io::copy(&mut rd, &mut f).map_err(|e| format!("RÉCUPÉRATION COUPÉE ({e})"))?;
    }
    finish_api(&up, file, dest, ffmpeg, p, h, i, n)
}

fn clip_str(s: &str, max: usize) -> String {
    let s = s.trim().replace('\n', " ");
    if s.chars().count() <= max {
        s.to_uppercase()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>().to_uppercase())
    }
}

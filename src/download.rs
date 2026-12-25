// Moteur de téléchargement : pilote yt-dlp + ffmpeg dans un thread à part.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const NO_WINDOW: u32 = 0x0800_0000;

const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const FFMPEG_URL: &str =
    "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fmt {
    Mp4,
    Mp3,
    Wav,
}

impl Fmt {
    pub const ALL: [Fmt; 3] = [Fmt::Mp4, Fmt::Mp3, Fmt::Wav];
    pub fn name(self) -> &'static str {
        match self {
            Fmt::Mp4 => "MP4",
            Fmt::Mp3 => "MP3",
            Fmt::Wav => "WAV",
        }
    }
    pub fn detail(self) -> &'static str {
        match self {
            Fmt::Mp4 => "VIDÉO",
            Fmt::Mp3 => "AUDIO 320K",
            Fmt::Wav => "AUDIO WAV",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Fmt::Mp4 => "mp4",
            Fmt::Mp3 => "mp3",
            Fmt::Wav => "wav",
        }
    }
    pub fn from_key(k: &str) -> Option<Fmt> {
        Fmt::ALL.into_iter().find(|f| f.key() == k)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quality {
    Max,
    Q2160,
    Q1440,
    Q1080,
    Q720,
}

impl Quality {
    pub const ALL: [Quality; 5] = [Quality::Max, Quality::Q2160, Quality::Q1440, Quality::Q1080, Quality::Q720];
    pub fn name(self) -> &'static str {
        match self {
            Quality::Max => "MAX",
            Quality::Q2160 => "4K",
            Quality::Q1440 => "1440P",
            Quality::Q1080 => "1080P",
            Quality::Q720 => "720P",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Quality::Max => "max",
            Quality::Q2160 => "2160",
            Quality::Q1440 => "1440",
            Quality::Q1080 => "1080",
            Quality::Q720 => "720",
        }
    }
    pub fn from_key(k: &str) -> Option<Quality> {
        Quality::ALL.into_iter().find(|q| q.key() == k)
    }
    /// Ordre de préférence donné à yt-dlp : la définition d'abord, puis la fluidité,
    /// puis l'image normale (pas HDR) et le H.264 qui passe partout.
    fn sort(self) -> String {
        let res = match self {
            Quality::Max => "res".to_string(),
            q => format!("res:{}", q.key()),
        };
        format!("{res},fps,hdr:sdr,vcodec:h264,acodec:m4a")
    }
}

/// Réglages d'un téléchargement.
#[derive(Clone, Debug)]
pub struct Opts {
    pub quality: Quality,
    pub playlist: bool,
    pub upscale: Upscale,
    pub model: LocalModel,
    pub api_key: Option<String>,
    /// Modèle du nom des fichiers, avec des variables comme {titre}.
    pub name_tpl: String,
    /// Poids maximum voulu en Mo (0 = pas de limite).
    pub target_mb: u32,
}

/// Variables du nom de fichier : (à taper, ce qu'elle donne).
pub const NAME_VARS: [(&str, &str); 6] = [
    ("{titre}", "TITRE"),
    ("{chaine}", "CHAÎNE"),
    ("{date}", "DATE"),
    ("{qualite}", "QUALITÉ"),
    ("{format}", "FORMAT"),
    ("{id}", "ID"),
];

pub const DEFAULT_NAME: &str = "{titre}";

fn var_key(k: &str) -> String {
    k.trim()
        .to_lowercase()
        .replace(['é', 'è', 'ê'], "e")
        .replace('î', "i")
        .replace(['à', 'â'], "a")
}

/// Texte fixe du modèle : sans caractères interdits par Windows, et sans `%`
/// qui veut dire « variable » pour yt-dlp.
fn literal(s: &str) -> String {
    s.chars()
        .filter(|c| !"<>:\"/\\|?*".contains(*c) && !c.is_control())
        .collect::<String>()
        .replace('%', "%%")
}

/// Remplace les variables d'un modèle ; `var` renvoie la valeur d'une variable connue.
fn expand(tpl: &str, var: impl Fn(&str) -> Option<String>) -> String {
    let tpl = if tpl.trim().is_empty() { DEFAULT_NAME } else { tpl.trim() };
    let mut out = String::new();
    let mut rest = tpl;
    while let Some(a) = rest.find('{') {
        out.push_str(&literal(&rest[..a]));
        let after = &rest[a..];
        match after.find('}') {
            Some(b) => {
                match var(&var_key(&after[1..b])) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&literal(&after[..=b])),
                }
                rest = &after[b + 1..];
            }
            None => {
                out.push_str(&literal(after));
                rest = "";
            }
        }
    }
    out.push_str(&literal(rest));
    out
}

/// Nom donné à yt-dlp (sans l'extension). `sp` = (titre complet, artiste) pour Spotify.
fn name_template(tpl: &str, fmt: Fmt, sp: Option<(&str, &str)>) -> String {
    let fixed = |v: &str| safe_name(v).replace('%', "%%");
    let out = expand(tpl, |k| {
        Some(match k {
            "titre" | "title" => match sp {
                Some((name, _)) => fixed(name),
                None => "%(title).150B".into(),
            },
            "chaine" | "artiste" | "auteur" => match sp {
                Some((_, artist)) if !artist.is_empty() => fixed(artist),
                _ => "%(channel,uploader,creator|inconnu).80B".into(),
            },
            "date" => "%(upload_date>%Y-%m-%d|sans-date)s".into(),
            "qualite" => match fmt {
                Fmt::Mp4 => "%(height|)sp".into(),
                Fmt::Mp3 => "320K".into(),
                Fmt::Wav => "WAV".into(),
            },
            "format" => fmt.name().into(),
            "id" => "%(id)s".into(),
            _ => return None,
        })
    });
    if out.trim().trim_matches('.').is_empty() { "%(title).150B".into() } else { out }
}

/// Exemple de nom pour l'écran des paramètres.
pub fn name_preview(tpl: &str, fmt: Fmt) -> String {
    let out = expand(tpl, |k| {
        Some(match k {
            "titre" | "title" => "Ma vidéo".into(),
            "chaine" | "artiste" | "auteur" => "Axelou".into(),
            "date" => "2026-12-17".into(),
            "qualite" => match fmt {
                Fmt::Mp4 => "1080p".into(),
                Fmt::Mp3 => "320K".into(),
                Fmt::Wav => "WAV".into(),
            },
            "format" => fmt.name().into(),
            "id" => "dQw4w9WgXcQ".into(),
            _ => return None,
        })
    })
    .replace("%%", "%");
    let out = if out.trim().is_empty() { "Ma vidéo".to_string() } else { out };
    format!("{out}.{}", fmt.name().to_lowercase())
}

mod upscale;
pub use upscale::{LocalModel, Upscale};

/// Ce que le thread de travail partage avec l'interface.
#[derive(Default, Clone)]
pub struct Shared {
    pub label: String,
    pub pct: f32,
    pub info: String,
    pub title: String,
    pub busy_bar: bool,
    pub pid: Option<u32>,
    pub cancel: bool,
    pub result: Option<Result<Option<PathBuf>, String>>,
    /// Remarque affichée sous « TERMINÉ » (upscale sauté, fait en ligne, raté).
    pub note: String,
}

pub type Handle = Arc<Mutex<Shared>>;

fn set(h: &Handle, f: impl FnOnce(&mut Shared)) {
    if let Ok(mut s) = h.lock() {
        f(&mut s);
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("AxelouDownloader")
}

fn bin_dir() -> PathBuf {
    data_dir().join("bin")
}

thread_local! {
    /// Chaque tâche tourne dans son propre thread : ce nom isole son dossier temporaire.
    static JOB: String = format!("{:016x}", fastrand::u64(..));
}

fn tmp_root() -> PathBuf {
    data_dir().join("tmp")
}

fn tmp_dir() -> PathBuf {
    JOB.with(|j| tmp_root().join(j))
}

/// Restes d'une session coupée net. À appeler avant de lancer la moindre tâche.
pub fn clean_tmp() {
    let _ = std::fs::remove_dir_all(tmp_root());
}

/// Une seule installation d'outil à la fois.
static SETUP: Mutex<()> = Mutex::new(());
/// Une seule conversion ou compression à la fois : elle prend déjà toute la machine.
static CONVERT: Mutex<()> = Mutex::new(());

/// Attend son tour, en restant annulable.
fn turn(lock: &'static Mutex<()>, h: &Handle, label: &str) -> Result<MutexGuard<'static, ()>, String> {
    let mut shown = false;
    loop {
        if cancelled(h) {
            return Err("__CANCEL__".into());
        }
        if let Ok(g) = lock.try_lock() {
            return Ok(g);
        }
        if !shown {
            shown = true;
            set(h, |s| {
                s.label = label.into();
                s.busy_bar = true;
                s.info.clear();
            });
        }
        thread::sleep(std::time::Duration::from_millis(150));
    }
}

fn cancelled(h: &Handle) -> bool {
    h.lock().map(|s| s.cancel).unwrap_or(false)
}

/// Note le programme lancé, et l'arrête tout de suite si l'annulation est arrivée juste avant.
fn track(h: &Handle, pid: u32) {
    set(h, |s| s.pid = Some(pid));
    if cancelled(h) {
        kill_tree(pid);
    }
}

fn find_tool(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        dirs.push(d);
    }
    dirs.push(bin_dir());
    if std::env::var_os("AXD_FORCE_SETUP").is_none() {
        if let Some(path) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path));
        }
    }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    cmd.creation_flags(NO_WINDOW);
    cmd
}

/// Tue yt-dlp et tous ses enfants (ffmpeg compris).
pub fn kill_tree(pid: u32) {
    let _ = hidden(Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn http_download(url: &str, dest: &Path, h: &Handle, label: &str) -> Result<(), String> {
    set(h, |s| {
        s.label = label.into();
        s.pct = 0.0;
        s.info = "PREMIER LANCEMENT, UNE SEULE FOIS".into();
        s.busy_bar = false;
    });
    let mut resp = ureq::get(url)
        .call()
        .map_err(|e| format!("Connexion impossible ({e})"))?;
    let total: Option<u64> = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    let part = dest.with_extension("part");
    let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut reader = resp.body_mut().with_config().limit(u64::MAX).reader();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done: u64 = 0;
    let t0 = std::time::Instant::now();
    loop {
        if h.lock().map(|s| s.cancel).unwrap_or(false) {
            drop(file);
            let _ = std::fs::remove_file(&part);
            return Err("__CANCEL__".into());
        }
        let n = reader.read(&mut buf).map_err(|e| format!("Téléchargement coupé ({e})"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        let speed = done as f64 / t0.elapsed().as_secs_f64().max(0.001);
        set(h, |s| {
            if let Some(t) = total {
                s.pct = (done as f64 / t as f64) as f32;
            }
            s.info = format!(
                "PREMIER LANCEMENT · {} · {}",
                fmt_size(done as f64),
                fmt_speed(speed)
            );
        });
    }
    drop(file);
    std::fs::rename(&part, dest).map_err(|e| e.to_string())?;
    Ok(())
}

fn ensure_ytdlp(h: &Handle) -> Result<PathBuf, String> {
    let _g = turn(&SETUP, h, "ATTENTE DE L'INSTALLATION")?;
    if let Some(p) = find_tool("yt-dlp.exe") {
        return Ok(p);
    }
    std::fs::create_dir_all(bin_dir()).map_err(|e| e.to_string())?;
    let dest = bin_dir().join("yt-dlp.exe");
    http_download(YTDLP_URL, &dest, h, "INSTALLATION YT-DLP")?;
    Ok(dest)
}

fn ensure_ffmpeg(h: &Handle) -> Result<PathBuf, String> {
    let _g = turn(&SETUP, h, "ATTENTE DE L'INSTALLATION")?;
    if let Some(p) = find_tool("ffmpeg.exe") {
        return Ok(p);
    }
    std::fs::create_dir_all(bin_dir()).map_err(|e| e.to_string())?;
    let zip_path = bin_dir().join("ffmpeg.zip");
    http_download(FFMPEG_URL, &zip_path, h, "INSTALLATION FFMPEG")?;
    set(h, |s| {
        s.label = "EXTRACTION FFMPEG".into();
        s.busy_bar = true;
    });
    let f = std::fs::File::open(&zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().map(|n| n.replace('\\', "/")).unwrap_or_default();
        let base = name.rsplit('/').next().unwrap_or("").to_string();
        if base == "ffmpeg.exe" || base == "ffprobe.exe" {
            let out = bin_dir().join(&base);
            let mut o = std::fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut o).map_err(|e| e.to_string())?;
        }
    }
    let _ = std::fs::remove_file(&zip_path);
    let p = bin_dir().join("ffmpeg.exe");
    if p.is_file() {
        Ok(p)
    } else {
        Err("ffmpeg introuvable dans l'archive".into())
    }
}

const DENO_URL: &str = "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip";

/// Deno aide yt-dlp à lire YouTube en haute définition.
/// S'il ne s'installe pas, on continue sans lui.
fn ensure_deno(h: &Handle) -> Option<PathBuf> {
    let _g = turn(&SETUP, h, "ATTENTE DE L'INSTALLATION").ok()?;
    if let Some(p) = find_tool("deno.exe") {
        return Some(p);
    }
    let res: Result<PathBuf, String> = (|| {
        std::fs::create_dir_all(bin_dir()).map_err(|e| e.to_string())?;
        let zip_path = bin_dir().join("deno.zip");
        http_download(DENO_URL, &zip_path, h, "INSTALLATION DENO")?;
        let out = bin_dir().join("deno.exe");
        let part = bin_dir().join("deno.exe.part");
        {
            let f = std::fs::File::open(&zip_path).map_err(|e| e.to_string())?;
            let mut archive = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
            let mut entry = archive.by_name("deno.exe").map_err(|e| e.to_string())?;
            let mut o = std::fs::File::create(&part).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut o).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_file(&zip_path);
        std::fs::rename(&part, &out).map_err(|e| e.to_string())?;
        Ok(out)
    })();
    res.ok()
}

fn is_youtube(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    u.contains("youtube.com") || u.contains("youtu.be")
}

// ---------- Conversion ----------
// Les vidéos en 1440p/4K (et celles de TikTok) arrivent en VP9, AV1 ou HEVC.
// Beaucoup de logiciels les affichent mal (images figées, cassées, écran vert).
// On vérifie le fichier final et on le convertit en H.264 avec la carte graphique.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Enc {
    Nvenc,
    Amf,
    Qsv,
    Cpu,
}

/// Teste une fois les encodeurs de la machine, du plus rapide au plus sûr.
fn pick_encoder(ffmpeg: &Path) -> Enc {
    static CACHE: std::sync::OnceLock<Enc> = std::sync::OnceLock::new();
    *CACHE.get_or_init(|| {
        for (enc, name) in [(Enc::Nvenc, "h264_nvenc"), (Enc::Amf, "h264_amf"), (Enc::Qsv, "h264_qsv")] {
            let ok = hidden(Command::new(ffmpeg).args([
                "-hide_banner",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=256x256:d=0.2",
                "-frames:v",
                "3",
                "-pix_fmt",
                if enc == Enc::Qsv { "nv12" } else { "yuv420p" },
                "-c:v",
                name,
                "-f",
                "null",
                "-",
            ]))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
            if ok {
                return enc;
            }
        }
        Enc::Cpu
    })
}

fn enc_args(enc: Enc, hevc: bool) -> Vec<&'static str> {
    let mut a = match (enc, hevc) {
        (Enc::Nvenc, false) => vec!["-c:v", "h264_nvenc", "-preset", "p5", "-rc", "vbr", "-cq", "19", "-b:v", "0"],
        (Enc::Nvenc, true) => vec!["-c:v", "hevc_nvenc", "-preset", "p5", "-rc", "vbr", "-cq", "21", "-b:v", "0"],
        (Enc::Amf, false) => vec!["-c:v", "h264_amf", "-quality", "quality", "-rc", "cqp", "-qp_i", "18", "-qp_p", "20"],
        (Enc::Amf, true) => vec!["-c:v", "hevc_amf", "-quality", "quality", "-rc", "cqp", "-qp_i", "20", "-qp_p", "22"],
        (Enc::Qsv, false) => vec!["-c:v", "h264_qsv", "-global_quality", "20"],
        (Enc::Qsv, true) => vec!["-c:v", "hevc_qsv", "-global_quality", "22"],
        (Enc::Cpu, false) => vec!["-c:v", "libx264", "-preset", "veryfast", "-crf", "18"],
        (Enc::Cpu, true) => vec!["-c:v", "libx265", "-preset", "fast", "-crf", "20"],
    };
    a.extend(["-pix_fmt", if enc == Enc::Qsv { "nv12" } else { "yuv420p" }]);
    if hevc {
        a.extend(["-tag:v", "hvc1"]);
    }
    a
}

#[derive(Default, Debug)]
struct Probe {
    vcodec: String,
    acodec: String,
    width: u32,
    height: u32,
    /// Images par seconde, telles que ffprobe les donne (ex. « 30000/1001 »).
    fps: String,
    duration: f64,
}

fn probe(ffmpeg: &Path, file: &Path) -> Option<Probe> {
    let ffprobe = Some(ffmpeg.with_file_name("ffprobe.exe"))
        .filter(|p| p.is_file())
        .or_else(|| find_tool("ffprobe.exe"))?;
    let out = hidden(
        Command::new(&ffprobe)
            .args(["-v", "error", "-show_entries", "stream=codec_name,codec_type,width,height,avg_frame_rate:format=duration", "-of", "default=nw=1"])
            .arg(file),
    )
    .stdin(Stdio::null())
    .stderr(Stdio::null())
    .output()
    .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut p = Probe::default();
    let mut name = String::new();
    let mut first_video = false;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k {
            "codec_name" => {
                name = v.to_string();
                first_video = false;
            }
            "codec_type" if v == "video" && p.vcodec.is_empty() => {
                p.vcodec = name.clone();
                first_video = true;
            }
            "codec_type" if v == "audio" && p.acodec.is_empty() => p.acodec = name.clone(),
            "width" if first_video => p.width = v.parse().unwrap_or(0),
            "height" if first_video => p.height = v.parse().unwrap_or(0),
            "avg_frame_rate" if first_video => p.fps = v.to_string(),
            "duration" => p.duration = v.parse().unwrap_or(0.0),
            _ => {}
        }
    }
    Some(p)
}

/// Convertit `file` en H.264 (HEVC au-delà de la 4K) s'il ne l'est pas déjà.
/// Si la conversion échoue, on garde le fichier d'origine.
fn fix_video(file: &Path, ffmpeg: &Path, h: &Handle, i: usize, n: usize) -> Result<(), String> {
    let Some(p) = probe(ffmpeg, file) else { return Ok(()) };
    let hevc = p.height > 2160;
    let want = if hevc { "hevc" } else { "h264" };
    if p.vcodec.is_empty() || p.vcodec == want {
        return Ok(());
    }
    let _g = turn(&CONVERT, h, "ATTENTE DE LA CONVERSION")?;
    set(h, |s| {
        s.label = "PRÉPARATION CONVERSION".into();
        s.busy_bar = true;
        s.info.clear();
    });
    let enc = pick_encoder(ffmpeg);
    let tmp = file.with_extension("axd.mp4");
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-v", "error", "-nostats", "-progress", "pipe:1", "-y", "-i"]).arg(file);
    cmd.args(["-map", "0:v:0", "-map", "0:a?", "-map_metadata", "0"]);
    cmd.args(enc_args(enc, hevc));
    if p.acodec == "aac" {
        cmd.args(["-c:a", "copy"]);
    } else {
        cmd.args(["-c:a", "aac", "-b:a", "192k"]);
    }
    cmd.args(["-movflags", "+faststart"]).arg(&tmp);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    hidden(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("Impossible de lancer ffmpeg ({e})"))?;
    track(h, child.id());

    let base = if enc == Enc::Cpu { "CONVERSION" } else { "CONVERSION GPU" };
    let label = if n > 1 { format!("{base} {}/{n}", i + 1) } else { base.to_string() };
    let started = std::time::Instant::now();
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) else {
                continue;
            };
            if p.duration <= 0.0 || us <= 0.0 {
                continue;
            }
            let frac = (us / 1e6 / p.duration).clamp(0.0, 1.0);
            let el = started.elapsed().as_secs_f64();
            let eta = if frac > 0.02 { Some(el / frac - el) } else { None };
            let overall = ((i as f64 + frac) / n as f64) as f32;
            let label = label.clone();
            set(h, |s| {
                s.label = label;
                s.busy_bar = false;
                s.pct = overall;
                s.info = match eta {
                    Some(e) => format!("{}% · RESTE {}", (frac * 100.0) as u32, fmt_eta(e)),
                    None => format!("{}%", (frac * 100.0) as u32),
                };
            });
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    set(h, |s| s.pid = None);
    if h.lock().map(|s| s.cancel).unwrap_or(false) {
        let _ = std::fs::remove_file(&tmp);
        return Err("__CANCEL__".into());
    }
    let good = status.success() && std::fs::metadata(&tmp).map(|m| m.len() > 0).unwrap_or(false);
    if good {
        std::fs::rename(&tmp, file).map_err(|e| e.to_string())?;
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

/// « POIDS ≈ 45,2 MO » (et « → 25 MO » si un poids cible le réduira).
fn estimate(fmt: Fmt, size: Option<f64>, dur: Option<f64>, target_mb: u32) -> String {
    let bytes = match fmt {
        Fmt::Mp4 => size,
        // MP3 320 kbit/s et WAV 48 kHz stéréo 16 bits : le poids dépend de la durée.
        Fmt::Mp3 => dur.map(|d| d * 40_000.0),
        Fmt::Wav => dur.map(|d| d * 192_000.0),
    };
    let Some(b) = bytes.filter(|b| *b > 0.0) else { return String::new() };
    let target = target_mb as f64 * 1024.0 * 1024.0;
    if target_mb > 0 && b > target && fmt != Fmt::Wav {
        format!("POIDS ≈ {} → {target_mb} MO", fmt_size(b))
    } else {
        format!("POIDS ≈ {}", fmt_size(b))
    }
}

fn add_note(h: &Handle, msg: &str) {
    set(h, |s| {
        if s.note.is_empty() {
            s.note = msg.to_string();
        } else if !s.note.contains(msg) {
            s.note = format!("{} · {msg}", s.note);
        }
    });
}

/// Lance ffmpeg (avec `-progress pipe:1`) et suit son avancement.
/// `from`/`span` placent cette étape dans la barre du fichier.
#[allow(clippy::too_many_arguments)]
fn ffmpeg_step(mut cmd: Command, dur: f64, h: &Handle, label: &str, from: f64, span: f64, i: usize, n: usize) -> Result<bool, String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    hidden(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("Impossible de lancer ffmpeg ({e})"))?;
    track(h, child.id());
    set(h, |s| {
        s.label = label.to_string();
        s.busy_bar = false;
    });
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) else {
                continue;
            };
            if dur <= 0.0 || us <= 0.0 {
                continue;
            }
            let frac = from + (us / 1e6 / dur).clamp(0.0, 1.0) * span;
            let overall = ((i as f64 + frac) / n as f64) as f32;
            set(h, |s| {
                s.pct = overall;
                s.info = format!("{}%", (frac * 100.0) as u32);
            });
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    set(h, |s| s.pid = None);
    if h.lock().map(|s| s.cancel).unwrap_or(false) {
        return Err("__CANCEL__".into());
    }
    Ok(status.success())
}

/// Recompresse le fichier s'il dépasse le poids voulu.
/// Vidéo : H.264 en deux passes, le seul moyen de tomber juste sur un poids.
/// Si le résultat dépasse encore, on refait avec un débit plus bas (3 essais).
fn shrink(file: &Path, fmt: Fmt, ffmpeg: &Path, target_mb: u32, h: &Handle, i: usize, n: usize) -> Result<(), String> {
    if target_mb == 0 {
        return Ok(());
    }
    let target = target_mb as f64 * 1024.0 * 1024.0;
    let size = std::fs::metadata(file).map(|m| m.len() as f64).unwrap_or(0.0);
    if size <= target {
        return Ok(());
    }
    if fmt == Fmt::Wav {
        add_note(h, "WAV NON COMPRESSIBLE : POIDS CIBLE IGNORÉ");
        return Ok(());
    }
    let Some(p) = probe(ffmpeg, file) else { return Ok(()) };
    if p.duration <= 0.0 {
        return Ok(());
    }
    let _g = turn(&CONVERT, h, "ATTENTE DE LA COMPRESSION")?;
    set(h, |s| {
        s.label = "COMPRESSION".into();
        s.busy_bar = true;
        s.info.clear();
    });
    let ext = if fmt == Fmt::Mp4 { "axd.mp4" } else { "axd.mp3" };
    let tmp = file.with_extension(ext);
    let log = tmp_dir().join(format!("pass{}", fastrand::u32(..)));
    let label = |k: u32| {
        let base = if k == 0 { "COMPRESSION".to_string() } else { format!("COMPRESSION ESSAI {}", k + 1) };
        if n > 1 { format!("{base} {}/{n}", i + 1) } else { base }
    };
    let mut factor = 0.95;
    let mut best: Option<f64> = None;
    for k in 0..3u32 {
        // débit total en kbit/s qui donne le poids voulu sur cette durée
        let total = target * 8.0 / 1000.0 / p.duration * factor;
        let ok = if fmt == Fmt::Mp3 {
            let kbps = [320.0, 256.0, 224.0, 192.0, 160.0, 128.0, 112.0, 96.0, 80.0, 64.0, 48.0, 32.0]
                .into_iter()
                .find(|b| *b <= total)
                .unwrap_or(32.0);
            let mut cmd = Command::new(ffmpeg);
            cmd.args(["-hide_banner", "-v", "error", "-nostats", "-progress", "pipe:1", "-y", "-i"]).arg(file);
            cmd.args(["-map", "0:a:0", "-map", "0:v?", "-map_metadata", "0", "-c:v", "copy", "-c:a", "libmp3lame"]);
            cmd.arg("-b:a").arg(format!("{kbps}k"));
            cmd.args(["-id3v2_version", "3"]).arg(&tmp);
            ffmpeg_step(cmd, p.duration, h, &label(k), 0.0, 1.0, i, n)?
        } else {
            let audio = if total > 1500.0 { 128.0 } else if total > 500.0 { 96.0 } else { 64.0 };
            let video = total - if p.acodec.is_empty() { 0.0 } else { audio };
            if video < 60.0 {
                add_note(h, "POIDS CIBLE TROP BAS POUR CETTE DURÉE");
                return Ok(());
            }
            // moins de débit = moins de pixels, sinon l'image se décompose en blocs
            let cap = if video < 350.0 {
                360
            } else if video < 800.0 {
                480
            } else if video < 1800.0 {
                720
            } else if video < 4500.0 {
                1080
            } else {
                2160
            };
            let vb = format!("{}k", video.floor() as u64);
            let base = |pass: &str| {
                let mut c = Command::new(ffmpeg);
                c.args(["-hide_banner", "-v", "error", "-nostats", "-progress", "pipe:1", "-y", "-i"]).arg(file);
                c.args(["-map", "0:v:0"]);
                if p.height > cap {
                    c.arg("-vf").arg(format!("scale=-2:{cap}"));
                }
                c.args(["-c:v", "libx264", "-preset", "medium", "-pix_fmt", "yuv420p", "-b:v"]).arg(&vb);
                c.args(["-pass", pass, "-passlogfile"]).arg(&log);
                c
            };
            let mut p1 = base("1");
            p1.args(["-an", "-f", "null", "NUL"]);
            let first = ffmpeg_step(p1, p.duration, h, &label(k), 0.0, 0.5, i, n)?;
            let mut p2 = base("2");
            p2.args(["-map", "0:a?", "-map_metadata", "0", "-c:a", "aac", "-b:a"]).arg(format!("{}k", audio as u32));
            p2.args(["-movflags", "+faststart"]).arg(&tmp);
            first && ffmpeg_step(p2, p.duration, h, &label(k), 0.5, 0.5, i, n)?
        };
        let got = std::fs::metadata(&tmp).map(|m| m.len() as f64).unwrap_or(0.0);
        if !ok || got <= 0.0 {
            break;
        }
        if got <= target {
            cleanup_pass(&log);
            std::fs::rename(&tmp, file).map_err(|e| e.to_string())?;
            return Ok(());
        }
        best = Some(got);
        factor *= target / got * 0.97;
    }
    cleanup_pass(&log);
    let _ = std::fs::remove_file(&tmp);
    add_note(
        h,
        if best.is_some() { "POIDS CIBLE TROP BAS : FICHIER GARDÉ TEL QUEL" } else { "COMPRESSION RATÉE : FICHIER GARDÉ TEL QUEL" },
    );
    Ok(())
}

fn cleanup_pass(log: &Path) {
    let name = log.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if let Ok(rd) = std::fs::read_dir(tmp_dir()) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(&name) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

pub fn fmt_size(b: f64) -> String {
    let mo = b / (1024.0 * 1024.0);
    if mo >= 1024.0 {
        format!("{:.2} GO", mo / 1024.0).replace('.', ",")
    } else {
        format!("{mo:.1} MO").replace('.', ",")
    }
}

pub fn fmt_speed(bps: f64) -> String {
    format!("{}/S", fmt_size(bps))
}

fn fmt_eta(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn num(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok()
}

fn friendly_error(raw: &str) -> String {
    let l = raw.to_lowercase();
    if l.contains("is not a valid url") || l.contains("unsupported url") {
        "LIEN NON RECONNU".into()
    } else if l.contains("video unavailable") || l.contains("private video") {
        "VIDÉO INDISPONIBLE OU PRIVÉE".into()
    } else if l.contains("confirm your age") || l.contains("age-restricted") {
        "VIDÉO AVEC LIMITE D'ÂGE".into()
    } else if l.contains("http error 404") || l.contains("http error 410") {
        "PAGE OU VIDÉO INTROUVABLE".into()
    } else if l.contains("http error") {
        "LE SITE REFUSE LE TÉLÉCHARGEMENT".into()
    } else if l.contains("unable to download webpage") || l.contains("getaddrinfo") {
        "PAS DE CONNEXION INTERNET".into()
    } else if l.contains("ffmpeg") && l.contains("not found") {
        "FFMPEG INTROUVABLE".into()
    } else {
        let msg = raw.trim_start_matches("ERROR:").trim();
        let msg: String = msg.chars().take(90).collect();
        if msg.is_empty() {
            "ÉCHEC DU TÉLÉCHARGEMENT".into()
        } else {
            msg
        }
    }
}

pub fn start(url: String, fmt: Fmt, opts: Opts, out_dir: PathBuf, h: Handle) {
    spawn(h, move |h| run(&url, fmt, opts, &out_dir, h));
}

/// Agrandit une vidéo du PC ; l'original n'est jamais touché.
pub fn start_upscale(file: PathBuf, opts: Opts, out_dir: PathBuf, h: Handle) {
    spawn(h, move |h| {
        let ffmpeg = ensure_ffmpeg(h)?;
        std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(tmp_dir()).map_err(|e| e.to_string())?;
        let stem = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let dest = free_name(&out_dir, &format!("{stem}_{}", opts.upscale.name()));
        upscale::import(&file, &dest, &ffmpeg, &opts, h)?;
        Ok(Some(dest))
    });
}

/// Premier nom libre : « clip_X2.mp4 », puis « clip_X2 (2).mp4 »…
fn free_name(dir: &Path, base: &str) -> PathBuf {
    let mut p = dir.join(format!("{base}.mp4"));
    let mut k = 2;
    while p.exists() {
        p = dir.join(format!("{base} ({k}).mp4"));
        k += 1;
    }
    p
}

fn spawn(h: Handle, work: impl FnOnce(&Handle) -> Result<Option<PathBuf>, String> + Send + 'static) {
    thread::spawn(move || {
        let res = work(&h);
        let _ = std::fs::remove_dir_all(tmp_dir());
        set(&h, |s| {
            s.pid = None;
            s.result = Some(res);
        });
    });
}

fn run(url: &str, fmt: Fmt, opts: Opts, out_dir: &Path, h: &Handle) -> Result<Option<PathBuf>, String> {
    let ytdlp = ensure_ytdlp(h)?;
    let ffmpeg = ensure_ffmpeg(h)?;
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(tmp_dir()).map_err(|e| e.to_string())?;

    set(h, |s| {
        s.label = "ANALYSE DU LIEN".into();
        s.info.clear();
        s.pct = 0.0;
        s.busy_bar = true;
    });

    let sp = if is_spotify(url) {
        let t = spotify_track(url)?;
        let name = if t.artist.is_empty() { t.title.clone() } else { format!("{} - {}", t.artist, t.title) };
        set(h, |s| {
            s.title = name.clone();
            s.label = "RECHERCHE SUR YOUTUBE".into();
        });
        Some((t, name))
    } else {
        None
    };
    let playlist = (opts.playlist || is_pure_playlist(url)) && sp.is_none();
    let deno = if sp.is_some() || is_youtube(url) { ensure_deno(h) } else { None };
    set(h, |s| {
        if sp.is_none() {
            s.label = "ANALYSE DU LIEN".into();
        }
        s.busy_bar = true;
        s.pct = 0.0;
    });

    let target = match &sp {
        Some((_, name)) if fmt == Fmt::Mp4 => format!("ytsearch1:{name}"),
        Some((_, name)) => format!("ytsearch1:{name} audio"),
        None => url.to_string(),
    };
    let base = name_template(&opts.name_tpl, fmt, sp.as_ref().map(|(t, name)| (name.as_str(), t.artist.as_str())));
    let out_tpl = if playlist {
        // Playlist : un dossier au nom de la playlist, fichiers numérotés dans l'ordre.
        // Lien simple avec le réglage playlist actif : "." = directement dans le dossier choisi.
        format!("%(playlist_title|.).120B/%(playlist_index&{{}} - |)s{base}.%(ext)s")
    } else {
        format!("{base}.%(ext)s")
    };
    // Morceaux téléchargés en parallèle, selon le nombre de coeurs de la machine.
    let frags = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(4, 16);

    let mut cmd = Command::new(&ytdlp);
    if playlist {
        cmd.args(["--yes-playlist", "-i"]);
    } else {
        cmd.arg("--no-playlist");
    }
    cmd.args([
        "--newline",
        "--no-mtime",
        "--encoding",
        "utf-8",
        "--no-simulate",
        "--progress",
        "--print",
        "before_dl:__T__%(playlist_index|)s|%(n_entries|)s|%(filesize,filesize_approx|)s|%(duration|)s|%(title)s",
        "--print",
        "after_move:__F__%(filepath)s",
        "--progress-template",
        "download:__P__%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s",
        "-o",
    ]);
    cmd.arg(&out_tpl);
    cmd.arg("-N").arg(frags.to_string());
    cmd.arg("-P").arg(out_dir);
    cmd.arg("-P").arg(format!("temp:{}", tmp_dir().display()));
    cmd.arg("--ffmpeg-location").arg(&ffmpeg);
    if let Some(d) = &deno {
        cmd.arg("--js-runtimes").arg(format!("deno:{}", d.display()));
    }
    match fmt {
        Fmt::Mp4 => {
            cmd.args(["-f", "bv*+ba/b", "-S"]);
            cmd.arg(opts.quality.sort());
            cmd.args(["--merge-output-format", "mp4"]);
        }
        Fmt::Mp3 => {
            cmd.args(["-f", "ba/b", "-x", "--audio-format", "mp3", "--audio-quality", "320K"]);
        }
        Fmt::Wav => {
            cmd.args(["-f", "ba/b", "-x", "--audio-format", "wav"]);
        }
    }
    cmd.arg("--").arg(&target);
    cmd.env("PYTHONIOENCODING", "utf-8");
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
    hidden(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| format!("Impossible de lancer yt-dlp ({e})"))?;
    track(h, child.id());

    let (tx, rx) = mpsc::channel::<(bool, String)>();
    for (is_err, stream) in [
        (false, child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>)),
        (true, child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)),
    ] {
        if let Some(stream) = stream {
            let tx = tx.clone();
            thread::spawn(move || {
                let mut r = BufReader::new(stream);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match r.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let line = String::from_utf8_lossy(&buf).trim_end().to_string();
                            if tx.send((is_err, line)).is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        }
    }
    drop(tx);

    let mut stage = 0u32;
    let mut last_frac = 0.0f64;
    let mut idx = 1usize;
    let mut count = 1usize;
    let mut files: Vec<PathBuf> = Vec::new();
    let mut last_error = String::new();
    let mut last_err_line = String::new();
    // Poids estimé du fichier en cours, affiché pendant le téléchargement.
    let mut est = String::new();

    for (is_err, line) in rx {
        if let Some(t) = line.strip_prefix("__T__") {
            let mut it = t.splitn(5, '|');
            let i = it.next().and_then(|x| x.trim().parse::<usize>().ok());
            let c = it.next().and_then(|x| x.trim().parse::<usize>().ok());
            let size = it.next().and_then(num);
            let dur = it.next().and_then(num);
            let title = it.next().unwrap_or("").to_string();
            est = estimate(fmt, size, dur, opts.target_mb);
            let e = est.clone();
            set(h, |s| s.info = e);
            if playlist {
                idx = i.unwrap_or(idx).max(1);
                count = c.unwrap_or(count).max(idx);
            }
            stage = 0;
            last_frac = 0.0;
            if sp.is_none() {
                let shown = if playlist && count > 1 { format!("{idx}/{count} · {title}") } else { title };
                set(h, |s| s.title = shown);
            }
        } else if let Some(f) = line.strip_prefix("__F__") {
            files.push(PathBuf::from(f));
        } else if let Some(p) = line.strip_prefix("__P__") {
            let parts: Vec<&str> = p.split('|').collect();
            if parts.len() < 5 {
                continue;
            }
            let done = num(parts[0]).unwrap_or(0.0);
            let total = num(parts[1]).or_else(|| num(parts[2])).unwrap_or(0.0);
            let speed = num(parts[3]);
            let eta = num(parts[4]);
            let frac = if total > 0.0 { (done / total).clamp(0.0, 1.0) } else { 0.0 };
            if last_frac > 0.9 && frac < 0.2 {
                stage += 1;
            }
            last_frac = frac;
            let item = match fmt {
                Fmt::Mp4 if stage == 0 => frac * 0.85,
                Fmt::Mp4 => 0.85 + frac.min(1.0) * 0.15,
                _ => frac,
            };
            let overall = ((idx - 1) as f64 + item) / count as f64;
            let label = match (fmt, stage) {
                (Fmt::Mp4, 0) => "VIDÉO",
                _ => "AUDIO",
            };
            let finished = total > 0.0 && done >= total;
            let mut info = Vec::new();
            if !est.is_empty() {
                info.push(est.clone());
            } else if total > 0.0 {
                info.push(format!("{} / {}", fmt_size(done), fmt_size(total)));
            }
            if let Some(sp) = speed {
                info.push(fmt_speed(sp));
            }
            if let Some(e) = eta {
                info.push(format!("RESTE {}", fmt_eta(e)));
            }
            set(h, |s| {
                s.label = if finished { "FINALISATION".into() } else { label.into() };
                s.busy_bar = finished;
                s.pct = s.pct.max(overall as f32);
                s.info = info.join(" · ");
            });
        } else if is_err {
            if line.starts_with("ERROR:") {
                last_error = line.clone();
            }
            if !line.trim().is_empty() {
                last_err_line = line;
            }
        }
    }

    let status = child.wait().map_err(|e| e.to_string())?;
    set(h, |s| s.pid = None);
    if h.lock().map(|s| s.cancel).unwrap_or(false) {
        return Err("__CANCEL__".into());
    }
    // Playlist : quelques vidéos privées ou supprimées ne font pas échouer le reste.
    if !(status.success() || (playlist && !files.is_empty())) {
        let raw = if last_error.is_empty() { last_err_line } else { last_error };
        return Err(friendly_error(&raw));
    }
    if let Some((t, _)) = &sp {
        let Some(f) = files.last() else {
            return Err("MORCEAU INTROUVABLE SUR YOUTUBE".into());
        };
        set(h, |s| {
            s.label = "TAGS ET POCHETTE".into();
            s.busy_bar = true;
        });
        tag_file(f, t, fmt, &ffmpeg);
    }
    let n = files.len();
    for (i, f) in files.iter().enumerate() {
        if fmt == Fmt::Mp4 {
            fix_video(f, &ffmpeg, h, i, n)?;
            upscale::upscale(f, &ffmpeg, &opts, h, i, n)?;
        }
        shrink(f, fmt, &ffmpeg, opts.target_mb, h, i, n)?;
    }
    Ok(files.last().cloned())
}

// ---------- Spotify ----------
// L'audio Spotify est protégé : on lit le titre, l'artiste et la pochette
// sur la page publique du morceau, puis on télécharge le même morceau sur YouTube.

pub struct SpotifyTrack {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: Option<String>,
}

/// Lien qui ne désigne qu'une liste (pas une vidéo dans une liste).
pub fn is_pure_playlist(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    (u.contains("/playlist?") || u.contains("/playlist/") || (u.contains("soundcloud.com/") && u.contains("/sets/")))
        && !u.contains("watch?v=")
}

pub fn is_spotify(url: &str) -> bool {
    let l = url.to_lowercase();
    l.contains("open.spotify.com") || l.contains("spotify.link") || l.starts_with("spotify:")
}

fn html_unescape(s: &str) -> String {
    let mut out = s
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">");
    // entités numériques restantes (&#233; &#xE9;)
    while let Some(i) = out.find("&#") {
        let Some(j) = out[i..].find(';').map(|j| i + j) else { break };
        let code = &out[i + 2..j];
        let n = if let Some(hx) = code.strip_prefix('x').or_else(|| code.strip_prefix('X')) {
            u32::from_str_radix(hx, 16).ok()
        } else {
            code.parse().ok()
        };
        match n.and_then(char::from_u32) {
            Some(c) => out.replace_range(i..=j, &c.to_string()),
            None => break,
        }
    }
    out.replace("&amp;", "&")
}

fn meta(html: &str, prop: &str) -> Option<String> {
    let key = format!("property=\"{prop}\" content=\"");
    let i = html.find(&key)? + key.len();
    let j = html[i..].find('"')? + i;
    Some(html_unescape(&html[i..j]))
}

fn spotify_track(url: &str) -> Result<SpotifyTrack, String> {
    let mut url = url.trim().to_string();
    if let Some(id) = url.strip_prefix("spotify:track:") {
        url = format!("https://open.spotify.com/track/{id}");
    }
    let low = url.to_lowercase();
    if low.contains("/album/") || low.contains("/playlist/") || low.contains("/artist/") {
        return Err("ALBUMS ET PLAYLISTS SPOTIFY PAS ENCORE GÉRÉS, COLLE UN TITRE".into());
    }
    if low.contains("/episode/") || low.contains("/show/") {
        return Err("PODCASTS SPOTIFY NON GÉRÉS".into());
    }
    let html = fetch_text(&url)?;
    let page = meta(&html, "og:url").unwrap_or_default();
    if page.contains("/track/") && meta(&html, "og:type").as_deref() == Some("music.song") {
        if let Some(title) = meta(&html, "og:title").filter(|t| !t.is_empty()) {
            // og:description = "Artiste · Album · Song · 1987"
            let desc = meta(&html, "og:description").unwrap_or_default();
            let mut parts = desc.split(" · ");
            let artist = parts.next().unwrap_or("").trim().to_string();
            let album = parts.next().unwrap_or("").trim().to_string();
            return Ok(SpotifyTrack { title, artist, album, cover: meta(&html, "og:image") });
        }
    }
    // Plan B : le lecteur intégré de Spotify, qui contient les mêmes infos en JSON.
    let id = track_id(&url).or_else(|| track_id(&page)).or_else(|| track_id(&html));
    let Some(id) = id else {
        return Err("LIEN SPOTIFY NON RECONNU, COLLE LE LIEN D'UN TITRE".into());
    };
    let embed = fetch_text(&format!("https://open.spotify.com/embed/track/{id}"))?;
    let ent = embed.find("\"entity\":{").map(|i| &embed[i..]).ok_or("TITRE SPOTIFY ILLISIBLE")?;
    let title = json_str(ent, "\"name\":").ok_or("TITRE SPOTIFY ILLISIBLE")?;
    let artist = ent
        .find("\"artists\":[")
        .and_then(|i| json_str(&ent[i..], "\"name\":"))
        .unwrap_or_default();
    let cover = ent.find("\"url\":\"https://i.scdn.co").and_then(|i| json_str(&ent[i..], "\"url\":"));
    Ok(SpotifyTrack { title, artist, album: String::new(), cover })
}

fn fetch_text(url: &str) -> Result<String, String> {
    // Un navigateur "complet" reçoit une page vide remplie en JavaScript : on reste minimal.
    ureq::get(url)
        .header("User-Agent", "Mozilla/5.0")
        .call()
        .map_err(|_| "PAS DE CONNEXION INTERNET".to_string())?
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| e.to_string())
}

fn track_id(s: &str) -> Option<String> {
    let i = s.find("/track/")? + 7;
    let id: String = s[i..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    (id.len() >= 10).then_some(id)
}

/// Lit la chaîne JSON qui suit `key` (gère \" et \uXXXX).
fn json_str(s: &str, key: &str) -> Option<String> {
    let i = s.find(key)? + key.len();
    let mut it = s[i..].trim_start().strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = it.next() {
        match c {
            '"' => return Some(out),
            '\\' => match it.next()? {
                'u' => {
                    let hex: String = it.by_ref().take(4).collect();
                    out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('?'));
                }
                'n' => out.push(' '),
                o => out.push(o),
            },
            c => out.push(c),
        }
    }
    None
}

fn safe_name(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    let s = s.trim().trim_end_matches('.').to_string();
    s.chars().take(150).collect()
}

/// Écrit titre, artiste, album (et la pochette en MP3) dans le fichier final.
fn tag_file(file: &Path, t: &SpotifyTrack, fmt: Fmt, ffmpeg: &Path) {
    let cover = if fmt == Fmt::Mp3 {
        t.cover.as_ref().and_then(|u| {
            let mut r = ureq::get(u).call().ok()?;
            let bytes = r.body_mut().with_config().limit(10 * 1024 * 1024).read_to_vec().ok()?;
            let p = tmp_dir().join("cover.jpg");
            std::fs::write(&p, bytes).ok()?;
            Some(p)
        })
    } else {
        None
    };
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("bin").to_string();
    let out = file.with_extension(format!("tag.{ext}"));
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-y", "-v", "error", "-i"]).arg(file);
    if let Some(c) = &cover {
        cmd.arg("-i").arg(c);
        cmd.args(["-map", "0:a", "-map", "1:0", "-c:v", "copy", "-disposition:v", "attached_pic"]);
        cmd.args(["-metadata:s:v", "title=Album cover", "-metadata:s:v", "comment=Cover (front)"]);
    } else {
        cmd.args(["-map", "0"]);
    }
    cmd.args(["-c:a", "copy"]);
    if fmt == Fmt::Mp4 {
        cmd.args(["-c", "copy"]);
    }
    if fmt == Fmt::Mp3 {
        cmd.args(["-id3v2_version", "3"]);
    }
    cmd.arg("-metadata").arg(format!("title={}", t.title));
    cmd.arg("-metadata").arg(format!("artist={}", t.artist));
    if !t.album.is_empty() {
        cmd.arg("-metadata").arg(format!("album={}", t.album));
    }
    cmd.arg(&out).stdout(Stdio::null()).stderr(Stdio::null()).stdin(Stdio::null());
    hidden(&mut cmd);
    let ok = cmd.status().map(|s| s.success()).unwrap_or(false);
    if ok && std::fs::rename(&out, file).is_ok() {
        return;
    }
    let _ = std::fs::remove_file(&out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upscale_never_overwrites() {
        let d = tmp_dir();
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(free_name(&d, "clip_X2"), d.join("clip_X2.mp4"));
        std::fs::write(d.join("clip_X2.mp4"), "x").unwrap();
        assert_eq!(free_name(&d, "clip_X2"), d.join("clip_X2 (2).mp4"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn each_job_has_its_own_tmp() {
        assert_ne!(tmp_dir(), thread::spawn(tmp_dir).join().unwrap());
        assert_eq!(tmp_dir(), tmp_dir());
    }

    #[test]
    fn waiting_can_be_cancelled() {
        static L: Mutex<()> = Mutex::new(());
        let _held = L.lock().unwrap();
        let h: Handle = Default::default();
        set(&h, |s| s.cancel = true);
        assert!(turn(&L, &h, "").is_err());
    }
}

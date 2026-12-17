//! Mises à jour via les Releases GitHub du dépôt public.
//!
//! Vérifie la dernière release, télécharge le nouvel .exe à côté de l'actuel,
//! échange les deux fichiers (Windows autorise à renommer un .exe en cours
//! d'exécution) puis relance l'app.

use eframe::egui;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const REPO: &str = "axelou017/AxelouDownloader";
const UA: &str = "AxelouDownloader";

#[derive(Clone, PartialEq, Debug)]
pub enum UpdState {
    Idle,
    Checking,
    UpToDate,
    Available { ver: String, url: String },
    Downloading(f32),
    Failed(String),
    /// Vérification ratée : affichée seulement dans les paramètres, jamais en bandeau.
    CheckFailed(String),
    /// Nouveau fichier en place : il reste à relancer l'app.
    Ready,
}

pub type Upd = Arc<Mutex<UpdState>>;

pub fn new_state() -> Upd {
    Arc::new(Mutex::new(UpdState::Idle))
}

pub fn releases_page() -> String {
    format!("https://github.com/{REPO}/releases/latest")
}

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn set(st: &Upd, v: UpdState, ctx: &egui::Context) {
    if let Ok(mut s) = st.lock() {
        *s = v;
    }
    ctx.request_repaint();
}

/// « v1.2.0 » → [1, 2, 0]
fn parse_ver(s: &str) -> Vec<u32> {
    s.trim()
        .trim_start_matches(['v', 'V'])
        .split(['.', '-', '+'])
        .map_while(|p| p.parse().ok())
        .collect()
}

fn newer(remote: &str, local: &str) -> bool {
    let (mut a, mut b) = (parse_ver(remote), parse_ver(local));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    !a.is_empty() && a > b
}

fn net_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(404) => "AUCUNE VERSION PUBLIÉE".into(),
        ureq::Error::StatusCode(403) | ureq::Error::StatusCode(429) => "GITHUB SATURÉ, RÉESSAIE PLUS TARD".into(),
        ureq::Error::StatusCode(c) => format!("GITHUB A RÉPONDU {c}"),
        _ => "PAS DE CONNEXION".into(),
    }
}

/// Cherche une version plus récente, sans bloquer l'interface.
pub fn check(st: Upd, ctx: egui::Context) {
    {
        let Ok(mut s) = st.lock() else { return };
        if matches!(*s, UpdState::Checking | UpdState::Downloading(_) | UpdState::Ready) {
            return;
        }
        *s = UpdState::Checking;
    }
    std::thread::spawn(move || {
        let r = latest();
        let v = match r {
            Ok(Some((ver, url))) if newer(&ver, current()) => UpdState::Available { ver, url },
            Ok(_) => UpdState::UpToDate,
            Err(e) => UpdState::CheckFailed(e),
        };
        set(&st, v, &ctx);
    });
}

/// (version, lien du .exe) de la dernière release.
fn latest() -> Result<Option<(String, String)>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let mut resp = ureq::get(&url)
        .header("User-Agent", UA)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(net_err)?;
    let txt = resp
        .body_mut()
        .read_to_string()
        .map_err(|_| "RÉPONSE GITHUB ILLISIBLE".to_string())?;
    let j: serde_json::Value = serde_json::from_str(&txt).map_err(|_| "RÉPONSE GITHUB ILLISIBLE".to_string())?;
    let Some(tag) = j["tag_name"].as_str() else {
        return Ok(None);
    };
    let exe = j["assets"].as_array().and_then(|a| {
        a.iter()
            .filter_map(|x| x["browser_download_url"].as_str())
            .find(|u| u.to_ascii_lowercase().ends_with(".exe"))
            .map(str::to_string)
    });
    Ok(exe.map(|u| (tag.trim_start_matches(['v', 'V']).to_string(), u)))
}

fn exe_path() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|_| "APP INTROUVABLE".to_string())
}

fn sibling(exe: &std::path::Path, ext: &str) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

/// Télécharge le nouvel .exe et le met à la place de l'actuel.
pub fn install(st: Upd, url: String, ctx: egui::Context) {
    set(&st, UpdState::Downloading(0.0), &ctx);
    std::thread::spawn(move || {
        let v = match fetch_and_swap(&url, &st, &ctx) {
            Ok(()) => UpdState::Ready,
            Err(e) => UpdState::Failed(e),
        };
        set(&st, v, &ctx);
    });
}

fn fetch_and_swap(url: &str, st: &Upd, ctx: &egui::Context) -> Result<(), String> {
    let exe = exe_path()?;
    let new = sibling(&exe, ".new");
    let old = sibling(&exe, ".old");

    let mut resp = ureq::get(url).header("User-Agent", UA).call().map_err(net_err)?;
    let total: u64 = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut reader = resp.body_mut().with_config().limit(u64::MAX).reader();
    let mut f = std::fs::File::create(&new).map_err(|_| "PAS LE DROIT D'ÉCRIRE DANS LE DOSSIER DE L'APP".to_string())?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut got: u64 = 0;
    let mut head = [0u8; 2];
    let mut last = 0.0f32;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => {
                drop(f);
                let _ = std::fs::remove_file(&new);
                return Err("TÉLÉCHARGEMENT COUPÉ".into());
            }
        };
        if got == 0 && n >= 2 {
            head.copy_from_slice(&buf[..2]);
        }
        if f.write_all(&buf[..n]).is_err() {
            drop(f);
            let _ = std::fs::remove_file(&new);
            return Err("DISQUE PLEIN ?".into());
        }
        got += n as u64;
        if total > 0 {
            let k = (got as f32 / total as f32).min(1.0);
            if k - last >= 0.01 {
                last = k;
                set(st, UpdState::Downloading(k), ctx);
            }
        }
    }
    let _ = f.flush();
    drop(f);
    // Fichier complet et vrai programme Windows (commence par « MZ »).
    if (total > 0 && got != total) || got < 500_000 || &head != b"MZ" {
        let _ = std::fs::remove_file(&new);
        return Err("FICHIER REÇU ABÎMÉ".into());
    }
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|_| {
        let _ = std::fs::remove_file(&new);
        "PAS LE DROIT DE REMPLACER L'APP".to_string()
    })?;
    if std::fs::rename(&new, &exe).is_err() {
        // on remet l'ancienne en place
        let _ = std::fs::rename(&old, &exe);
        let _ = std::fs::remove_file(&new);
        return Err("PAS LE DROIT DE REMPLACER L'APP".into());
    }
    Ok(())
}

/// Lance la nouvelle version (elle attend que celle-ci libère sa place).
pub fn relaunch() -> bool {
    let Ok(exe) = exe_path() else { return false };
    std::process::Command::new(exe).arg("--updated").spawn().is_ok()
}

/// Supprime l'ancienne version laissée par une mise à jour.
pub fn cleanup_old() {
    std::thread::spawn(|| {
        let Ok(exe) = exe_path() else { return };
        let old = sibling(&exe, ".old");
        for _ in 0..20 {
            if !old.exists() || std::fs::remove_file(&old).is_ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
}

pub fn open_page() {
    let _ = std::process::Command::new("explorer").arg(releases_page()).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(newer("1.2.0", "1.1.0"));
        assert!(newer("v1.10", "1.9.9"));
        assert!(!newer("1.1.0", "1.1.0"));
        assert!(!newer("1.0.9", "1.1"));
        assert!(!newer("", "1.1"));
    }
}

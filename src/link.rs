//! Lien navigateur -> app.
//!
//! - Une seule fenêtre : l'app écoute sur 127.0.0.1:PORT (mini serveur HTTP).
//!   Une 2e instance lancée par le protocole y envoie son lien puis se ferme.
//! - L'extension appelle ce même serveur (POST /dl) ; si l'app est fermée,
//!   elle ouvre axeloudl://dl/?u=...&f=... qui lance l'app.
//! - Protections : en-tête X-AXD obligatoire (une page web ne peut pas l'ajouter
//!   sans pré-vérification, refusée hors extensions), Host contrôlé (pas de
//!   « DNS rebinding »), lien http(s) seulement.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PORT: u16 = 47217;
const OK: &str = "AXD-OK";

#[derive(Clone, Debug)]
pub struct Incoming {
    /// Vide = simple demande de passer au premier plan.
    pub url: String,
    pub fmt: Option<String>,
}

pub type Inbox = Arc<Mutex<Vec<Incoming>>>;

// ---------- encodage ----------

pub fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let h = |c: u8| (c as char).to_digit(16);
            if let (Some(a), Some(c)) = (h(b[i + 1]), h(b[i + 2])) {
                out.push((a * 16 + c) as u8);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for &c in s.as_bytes() {
        if c.is_ascii_alphanumeric() || b"-_.~".contains(&c) {
            out.push(c as char);
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
    }
    out
}

fn query_of(target: &str) -> Incoming {
    let q = target.split_once('?').map(|x| x.1).unwrap_or("");
    let mut url = String::new();
    let mut fmt = None;
    for kv in q.split('&') {
        if let Some((k, v)) = kv.split_once('=') {
            match k {
                "u" => url = decode(v),
                "f" => fmt = Some(decode(v).to_ascii_lowercase()),
                _ => {}
            }
        }
    }
    Incoming { url: url.trim().to_string(), fmt }
}

fn valid_url(u: &str) -> bool {
    let l = u.to_ascii_lowercase();
    (l.starts_with("http://") || l.starts_with("https://"))
        && u.len() <= 4000
        && !u.chars().any(|c| c.is_control() || c == ' ')
}

/// Lit l'argument passé par le protocole : axeloudl://dl/?u=...&f=mp3
pub fn parse_arg(arg: &str) -> Option<Incoming> {
    let a = arg.trim().trim_matches('"');
    if !a.to_ascii_lowercase().starts_with("axeloudl:") {
        return None;
    }
    let inc = query_of(a);
    valid_url(&inc.url).then_some(inc)
}

// ---------- client (2e instance) ----------

#[link(name = "user32")]
unsafe extern "system" {
    fn AllowSetForegroundWindow(pid: u32) -> i32;
}

/// Envoie le lien (ou une simple demande de premier plan) à l'app déjà ouverte.
/// Renvoie true si elle a répondu.
pub fn send_to_running(inc: &Incoming) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], PORT));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(400)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    // laisse l'instance ouverte passer devant les autres fenêtres
    unsafe {
        AllowSetForegroundWindow(u32::MAX);
    }
    let path = if inc.url.is_empty() {
        "/focus".to_string()
    } else {
        let mut p = format!("/dl?u={}", encode(&inc.url));
        if let Some(f) = &inc.fmt {
            p.push_str(&format!("&f={}", encode(f)));
        }
        p
    };
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nX-AXD: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    if s.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = Vec::new();
    let _ = s.take(4096).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).contains(OK)
}

// ---------- serveur (instance principale) ----------

/// Réserve le port tôt (avant la fenêtre) pour qu'aucune 2e instance ne le prenne.
pub fn bind() -> Option<TcpListener> {
    TcpListener::bind(("127.0.0.1", PORT)).ok()
}

/// Démarre l'écoute. Chaque lien reçu va dans `inbox` et réveille l'interface.
pub fn serve(listener: TcpListener, inbox: Inbox, ctx: eframe::egui::Context) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let inbox = inbox.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || handle(stream, &inbox, &ctx));
        }
    });
}

fn is_ext_origin(o: &str) -> bool {
    let o = o.to_ascii_lowercase();
    o.starts_with("chrome-extension://") || o.starts_with("moz-extension://") || o.starts_with("extension://")
}

fn handle(mut s: TcpStream, inbox: &Inbox, ctx: &eframe::egui::Context) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(3)));
    // lit l'en-tête (16 Ko max)
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16384 {
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let head = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split(' ');
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let mut host = String::new();
    let mut origin = String::new();
    let mut has_key = false;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            let v = v.trim();
            match k.trim().to_ascii_lowercase().as_str() {
                "host" => host = v.to_ascii_lowercase(),
                "origin" => origin = v.to_string(),
                "x-axd" => has_key = v == "1",
                _ => {}
            }
        }
    }

    let host_ok = host == format!("127.0.0.1:{PORT}") || host == format!("localhost:{PORT}");
    let origin_ok = origin.is_empty() || is_ext_origin(&origin);
    let cors = if is_ext_origin(&origin) {
        format!("Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Methods: POST, GET\r\nAccess-Control-Allow-Headers: X-AXD\r\nVary: Origin\r\n")
    } else {
        String::new()
    };
    let reply = |s: &mut TcpStream, code: &str, body: &str| {
        let r = format!(
            "HTTP/1.1 {code}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n{cors}Connection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = s.write_all(r.as_bytes());
    };

    if !host_ok || !origin_ok {
        reply(&mut s, "403 Forbidden", "");
        return;
    }
    if method == "OPTIONS" {
        reply(&mut s, "204 No Content", "");
        return;
    }
    if !has_key {
        reply(&mut s, "403 Forbidden", "");
        return;
    }
    let path = target.split('?').next().unwrap_or("");
    match (method, path) {
        ("GET", "/ping") | ("POST", "/ping") => reply(&mut s, "200 OK", OK),
        ("POST", "/focus") => {
            push(inbox, ctx, Incoming { url: String::new(), fmt: None });
            reply(&mut s, "200 OK", OK);
        }
        ("POST", "/dl") => {
            let inc = query_of(target);
            if valid_url(&inc.url) {
                push(inbox, ctx, inc);
                reply(&mut s, "200 OK", OK);
            } else {
                reply(&mut s, "400 Bad Request", "BAD-URL");
            }
        }
        _ => reply(&mut s, "404 Not Found", ""),
    }
}

fn push(inbox: &Inbox, ctx: &eframe::egui::Context, inc: Incoming) {
    if let Ok(mut v) = inbox.lock() {
        if v.len() < 200 {
            v.push(inc);
        }
    }
    ctx.request_repaint();
}

// ---------- protocole Windows ----------

/// Inscrit axeloudl:// pour l'utilisateur courant (pas besoin d'être admin).
/// Refait à chaque lancement : si l'exe a été déplacé, le chemin suit.
pub fn register_protocol() {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let Ok(exe) = std::env::current_exe() else { return };
    let exe = exe.display().to_string();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok((k, _)) = hkcu.create_subkey(r"Software\Classes\axeloudl") else { return };
    let _ = k.set_value("", &"URL:AxelouDownloader");
    let _ = k.set_value("URL Protocol", &"");
    if let Ok((ic, _)) = k.create_subkey("DefaultIcon") {
        let _ = ic.set_value("", &format!("\"{exe}\",0"));
    }
    if let Ok((c, _)) = k.create_subkey(r"shell\open\command") {
        let _ = c.set_value("", &format!("\"{exe}\" \"%1\""));
    }
}

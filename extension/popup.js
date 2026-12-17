import { sendToApp, isHttp, SITE } from "./send.js";

const $ = (s) => document.querySelector(s);
const status = $("#status");
const buttons = [...document.querySelectorAll("button[data-f]")];

function say(text, err = false) {
  status.textContent = text;
  status.classList.remove("err");
  if (err) {
    void status.offsetWidth; // relance l'animation
    status.classList.add("err");
  }
}

// texte qui s'écrit lettre par lettre, façon terminal
function type(text) {
  status.classList.remove("err");
  let i = 0;
  clearInterval(type.t);
  type.t = setInterval(() => {
    status.textContent = text.slice(0, ++i);
    if (i >= text.length) clearInterval(type.t);
  }, 18);
}

const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
const url = tab?.url || "";

if (!isHttp(url)) {
  $("#page").textContent = "AUCUNE PAGE WEB";
  buttons.forEach((b) => (b.disabled = true));
  say("OUVRE UNE VIDÉO (YOUTUBE, TIKTOK, INSTA, X…)");
} else {
  $("#page").textContent = url.replace(/^https?:\/\/(www\.)?/i, "");
  $("#page").title = url;
}

for (const b of buttons) {
  b.addEventListener("click", async () => {
    const f = b.dataset.f;
    buttons.forEach((x) => (x.disabled = true));
    b.classList.add("on");
    type("ENVOI À L'APP…");
    const r = await sendToApp(url, f, tab.id, () =>
      type("OUVERTURE DE L'APP… (ACCEPTE SI LE NAVIGATEUR DEMANDE)")
    );
    if (r === "missing") {
      buttons.forEach((x) => (x.disabled = false));
      b.classList.remove("on");
      status.innerHTML = "";
      say("APP INTROUVABLE. ", true);
      const a = document.createElement("a");
      a.href = SITE;
      a.target = "_blank";
      a.textContent = "INSTALLE-LA ICI";
      status.append(a);
      return;
    }
    type(`ENVOYÉ EN ${f.toUpperCase()}. ÇA TÉLÉCHARGE DANS L'APP.`);
    setTimeout(() => window.close(), 1600);
  });
}

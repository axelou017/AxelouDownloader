// Envoi d'un lien à l'app AxelouDownloader installée sur le PC.
// 1. L'app ouverte écoute sur 127.0.0.1:47217 : on lui passe le lien directement.
// 2. Sinon on la lance par le lien axeloudl://, puis on attend qu'elle réponde.

const BASE = "http://127.0.0.1:47217";
export const SITE = "https://dl.axelou.dev";

async function call(path, ms = 1500) {
  const c = new AbortController();
  const t = setTimeout(() => c.abort(), ms);
  try {
    const r = await fetch(BASE + path, {
      method: "POST",
      headers: { "X-AXD": "1" },
      signal: c.signal,
    });
    return r.ok && (await r.text()).includes("AXD-OK");
  } catch {
    return false;
  } finally {
    clearTimeout(t);
  }
}

export function isHttp(u) {
  return /^https?:\/\//i.test(u || "");
}

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * @returns "sent" (app déjà ouverte), "launched" (app lancée avec le lien)
 *          ou "missing" (app introuvable ou lancement refusé).
 */
export async function sendToApp(url, fmt, tabId, onLaunching) {
  const q = `?u=${encodeURIComponent(url)}&f=${encodeURIComponent(fmt)}`;
  if (await call("/dl" + q)) return "sent";

  // app fermée : le navigateur la lance (il peut demander « Ouvrir AxelouDownloader ? »)
  onLaunching?.();
  if (tabId != null) {
    try {
      await chrome.tabs.update(tabId, { url: `axeloudl://dl/${q}` });
    } catch {
      return "missing";
    }
  }
  // 20 s pour laisser le temps de cliquer « Ouvrir » et à l'app de démarrer
  for (let i = 0; i < 40; i++) {
    await wait(500);
    if (await call("/ping", 400)) return "launched";
  }
  return "missing";
}

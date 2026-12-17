import { sendToApp, isHttp, SITE } from "./send.js";

const FORMATS = [
  ["mp4", "MP4 · vidéo"],
  ["mp3", "MP3 · audio"],
  ["wav", "WAV · audio"],
];

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "axd",
      title: "Télécharger avec AxelouDownloader",
      contexts: ["page", "link", "video", "audio"],
    });
    for (const [k, label] of FORMATS) {
      chrome.contextMenus.create({
        id: "axd-" + k,
        parentId: "axd",
        title: label,
        contexts: ["page", "link", "video", "audio"],
      });
    }
  });
});

function badge(text, color) {
  chrome.action.setBadgeBackgroundColor({ color });
  chrome.action.setBadgeText({ text });
  if (text !== "…") setTimeout(() => chrome.action.setBadgeText({ text: "" }), 4000);
}

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const id = String(info.menuItemId);
  if (!id.startsWith("axd-")) return;
  const fmt = id.slice(4);
  // lien cliqué > fichier du lecteur (sauf blob:) > page
  const url = [info.linkUrl, info.srcUrl, info.pageUrl].find(isHttp);
  if (!url) return badge("!", "#000000");
  badge("…", "#000000");
  const r = await sendToApp(url, fmt, tab?.id);
  if (r === "missing") {
    badge("!", "#000000");
    chrome.tabs.create({ url: SITE });
  } else {
    badge("OK", "#000000");
  }
});

(() => {
  const root = document.documentElement;
  const reduce = !root.classList.contains('js');
  root.classList.add('tabbed');
  const $ = s => document.querySelector(s), $$ = s => [...document.querySelectorAll(s)];
  if ('scrollRestoration' in history) history.scrollRestoration = 'manual';
  const t = $('#t');
  t.innerHTML = [...t.textContent].map(c => `<span>${c}</span>`).join('');

  // Filet de sécurité : si quelque chose plante, tout s'affiche quand même.
  const showAll = () => $$('.a').forEach(e => e.classList.add('on'));
  if (reduce) showAll();
  let ok = false;
  setTimeout(() => { if (!ok) showAll(); }, 7000);

  // ---------- Deux calques : dessin de fond (derrière) et effets (devant) ----------
  const P = 6;
  const mk = (z, front) => {
    const c = document.createElement('canvas');
    c.setAttribute('aria-hidden', 'true');
    c.style.cssText = `position:fixed;inset:0;pointer-events:none;z-index:${z}`;
    front ? document.body.appendChild(c) : document.body.prepend(c);
    return c;
  };
  const bv = mk(0, false), bc = bv.getContext('2d');
  const cv = mk(50, true), cx = cv.getContext('2d');
  let W, H;
  const snap = (v, s = P) => Math.floor(v / s) * s;

  // ---------- Dessin de fond : une flèche tombe dans un dossier, des fichiers en sortent ----------
  let S = 8, ox = 0, oy = 0, narrow = false, col, cyc = performance.now();
  const lay = () => {
    const m = $('main').getBoundingClientRect();
    const wide = W >= 1280;
    S = wide ? 8 : W < 600 ? 5 : 6;
    if (wide) {
      $('main').style.paddingBottom = '';
      const mc = (m.right + W) / 2;
      ox = Math.round(Math.min(mc - 13 * S, W - 37 * S - 8)); oy = Math.round(H * .55);
    } else {
      // Petit écran : une zone réservée sous le contenu, juste au-dessus du pied de page
      $('main').style.paddingBottom = (36 * S + 32) + 'px';
      ox = Math.round(W / 2 - 13 * S);
    }
    narrow = !wide;
    col = wide ? { l: '#d9d9d9', f: '#f3f3f3', a: '#e0e0e0' } : { l: '#e6e6e6', f: '#f7f7f7', a: '#ebebeb' };
  };

  const GL = {
    M: ['101', '111', '101', '101', '101'], P: ['110', '101', '110', '100', '100'],
    4: ['101', '101', '111', '001', '001'], 3: ['111', '001', '011', '001', '111'],
    W: ['101', '101', '101', '111', '101'], A: ['010', '101', '111', '101', '101'],
    V: ['101', '101', '101', '101', '010']
  };
  const fileCells = label => {
    const out = [], ink = new Set();
    [...label].forEach((ch, k) => GL[ch].forEach((row, y) => [...row].forEach((b, x) => { if (b === '1') ink.add((1 + k * 4 + x) + ',' + (8 + y)); })));
    for (let y = 0; y < 15; y++) for (let x = 0; x < 13; x++) {
      if (x - y > 8) continue;
      const edge = x === 0 || y === 14 || x === 12 || y === 0 || x - y === 8 || (x === 8 && y <= 4) || (y === 4 && x >= 8);
      const line = (y === 2 || y === 4) && x >= 2 && x <= 6;
      out.push({ x, y, l: edge || line || ink.has(x + ',' + y) });
    }
    return out;
  };
  const FILES = ['MP4', 'MP3', 'WAV'].map(fileCells);
  const ENDS = [[-10, -11], [7, -16], [24, -11]];
  const ARROW = [];
  for (let y = 0; y < 8; y++) for (let x = 4; x < 8; x++) ARROW.push([x, y]);
  [[0, 11], [1, 10], [2, 9], [3, 8], [4, 7], [5, 6]].forEach(([a, b], k) => { for (let x = a; x <= b; x++) ARROW.push([x, 8 + k]); });
  const hash = (x, y, i) => ((Math.imul(x + 7, 73856093) ^ Math.imul(y + 19, 19349663) ^ Math.imul(i + 3, 83492791)) >>> 0) % 1000 / 1000;

  const drawBg = tm => {
    bc.clearRect(0, 0, W, H);
    if (narrow) {
      oy = Math.round($('footer').getBoundingClientRect().top - 18 * S - 16);
      if (oy > H + 4 * S || oy < -20 * S) return;
    }
    const px = (x, y, c) => { bc.fillStyle = c; bc.fillRect(ox + x * S, oy + y * S, S, S); };
    const box = (x, y, w, h) => {
      bc.fillStyle = col.l; bc.fillRect(ox + x * S, oy + y * S, w * S, h * S);
      bc.fillStyle = col.f; bc.fillRect(ox + (x + 1) * S, oy + (y + 1) * S, (w - 2) * S, (h - 2) * S);
    };
    box(0, 0, 10, 3);
    box(0, 2, 26, 16);
    if (tm < 800) {
      const k = tm / 800, ay = Math.round(-30 + 34 * k * k);
      for (const [x, y] of ARROW) px(7 + x, ay + y, col.a);
    }
    const d = tm >= 3900 ? (tm - 3900) / 800 : 0;
    if (d < 1) FILES.forEach((cells, i) => {
      const s0 = 950 + i * 160;
      if (tm < s0) return;
      const k = Math.min(1, (tm - s0) / 700), [ex, ey] = ENDS[i];
      const eo = 1 - Math.pow(1 - k, 3), ei = k < .5 ? 2 * k * k : 1 - 2 * (1 - k) * (1 - k);
      const x = Math.round(7 + (ex - 7) * ei);
      let y = Math.round(6 + (ey - 6) * eo);
      if (k === 1 && Math.floor((tm - s0 - 700) / 380 + i) % 2) y -= 1;
      for (const c of cells) {
        const X = x + c.x, Y = y + c.y;
        if (Y >= 17 && X >= 0 && X <= 25) continue;
        if (d && hash(c.x, c.y, i) < d) continue;
        px(X, Y, c.l ? col.l : col.f);
      }
    });
    const bump = tm >= 800 && tm < 1000 ? 1 : 0;
    box(0, 6 + bump, 26, 12 - bump);
  };

  const fit = () => {
    const dpr = window.devicePixelRatio || 1; W = innerWidth; H = innerHeight;
    for (const [c, x] of [[cv, cx], [bv, bc]]) {
      c.width = W * dpr; c.height = H * dpr; c.style.width = W + 'px'; c.style.height = H + 'px';
      x.setTransform(dpr, 0, 0, dpr, 0, 0); x.imageSmoothingEnabled = false;
    }
    lay();
    if (reduce) drawBg(2600);
  };
  fit(); addEventListener('resize', fit);
  if (reduce) addEventListener('scroll', () => drawBg(2600), { passive: true });

  // ---------- Traînée de souris et onde au clic ----------
  const trail = [], waves = [], bursts = [], minis = [], parts = [], traces = [];
  let last = null;
  addEventListener('pointermove', e => {
    if (reduce || e.pointerType === 'touch') return;
    const x = snap(e.clientX), y = snap(e.clientY);
    if (last) {
      const dx = x - last.x, dy = y - last.y, n = Math.max(Math.abs(dx), Math.abs(dy)) / P;
      for (let i = 1; i <= n; i++) trail.push({ x: snap(last.x + dx * i / n), y: snap(last.y + dy * i / n), t: 0 });
    } else trail.push({ x, y, t: 0 });
    last = { x, y };
    if (trail.length > 90) trail.splice(0, trail.length - 90);
  });
  addEventListener('pointerleave', () => last = null);
  addEventListener('pointerdown', e => { if (!reduce) waves.push({ x: e.clientX, y: e.clientY, r: 0 }); });

  // ---------- Particules qui s'assemblent (titre, bouton) ----------
  const assemble = (el, pts, s, onDone) => {
    const r = el.getBoundingClientRect(), now = performance.now();
    if (!pts.length) { onDone(); return; }
    const g = { el, left: pts.length, onDone };
    for (const p of pts) {
      const a = Math.random() * Math.PI * 2, d = 140 + Math.random() * 360;
      parts.push({
        g, ox: p.x, oy: p.y, s,
        sx: r.left + p.x + Math.cos(a) * d, sy: r.top + p.y + Math.sin(a) * d * .6,
        t0: now + (p.x / Math.max(1, r.width)) * 380 + Math.random() * 260,
        dur: 420 + Math.random() * 380, grey: Math.random() < .3, done: false
      });
    }
  };
  const textPts = (el, step) => {
    const r = el.getBoundingClientRect(), c = document.createElement('canvas');
    c.width = Math.ceil(r.width); c.height = Math.ceil(r.height);
    const x = c.getContext('2d', { willReadFrequently: true }), cs = getComputedStyle(el);
    x.font = `${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
    x.textBaseline = 'alphabetic'; x.fillStyle = '#000';
    const m = x.measureText('A'), asc = m.fontBoundingBoxAscent, desc = m.fontBoundingBoxDescent;
    for (const sp of el.children) {
      const q = sp.getBoundingClientRect();
      x.fillText(sp.textContent, q.left - r.left, q.top - r.top + (q.height - asc - desc) / 2 + asc);
    }
    const d = x.getImageData(0, 0, c.width, c.height).data, pts = [], h = step >> 1;
    for (let y = 0; y + h < c.height; y += step)
      for (let X = 0; X + h < c.width; X += step)
        if (d[((y + h) * c.width + X + h) * 4 + 3] > 120) pts.push({ x: X, y });
    return pts;
  };
  const fillPts = (el, s) => {
    const r = el.getBoundingClientRect(), pts = [];
    for (let y = 0; y < r.height - 1; y += s) for (let x = 0; x < r.width - 1; x += s) pts.push({ x, y });
    return pts;
  };

  // ---------- Texte qui se décode ----------
  const CH = '#%&@*+=<>/?$01';
  const CHS = 'ABCDEHKMNPRSTVXZ#';
  const rnd = set => set[Math.random() * set.length | 0];
  const textNodes = el => {
    const nodes = [], wk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    while (wk.nextNode()) if (wk.currentNode.data.trim()) nodes.push([wk.currentNode, wk.currentNode.data]);
    return nodes;
  };
  const decode = (el, ms = 650) => {
    const nodes = textNodes(el);
    const total = nodes.reduce((a, [, s]) => a + s.length, 0);
    const lock = el.classList.contains('btn');
    const set = /Silk/.test(getComputedStyle(el).fontFamily) ? CHS : CH;
    if (lock) el.style.width = el.getBoundingClientRect().width + 'px';
    ms = Math.min(1100, Math.max(ms, total * 6));
    const t0 = performance.now();
    const draw = () => {
      const k = Math.min(1, (performance.now() - t0) / ms), shown = Math.floor(total * k);
      let i = 0;
      for (const [n, s] of nodes) {
        let o = '';
        for (const c of s) { o += i < shown || c === ' ' || c === '\n' ? c : rnd(set); i++; }
        n.data = o;
      }
      if (k < 1) setTimeout(draw, 33);
      else if (lock) el.style.width = '';
    };
    draw();
    el.classList.add('on');
  };

  // ---------- Machine à écrire (étapes numérotées) ----------
  const type = el => {
    const nodes = textNodes(el);
    const total = nodes.reduce((a, [, s]) => a + s.length, 0);
    el.style.minHeight = el.getBoundingClientRect().height + 'px';
    nodes.forEach(([n]) => n.data = '');
    el.classList.add('on', 'typing');
    const ms = Math.min(900, total * 18), t0 = performance.now();
    const draw = () => {
      const k = Math.min(1, (performance.now() - t0) / ms);
      let left = Math.round(total * k);
      for (const [n, s] of nodes) { const c = Math.min(s.length, Math.max(0, left)); n.data = s.slice(0, c); left -= s.length; }
      if (k < 1) setTimeout(draw, 33);
      else setTimeout(() => { el.classList.remove('typing'); el.style.minHeight = ''; }, 500);
    };
    draw();
  };

  // ---------- Serpent pixel qui trace le cadre ----------
  const trace = (el, s, dashed, onDone) => {
    const r = el.getBoundingClientRect(), w = snap(r.width - s, s), h = snap(r.height - s, s), pts = [];
    for (let x = 0; x <= w; x += s) pts.push([x, 0]);
    for (let y = s; y <= h; y += s) pts.push([w, y]);
    for (let x = w - s; x >= 0; x -= s) pts.push([x, h]);
    for (let y = h - s; y > 0; y -= s) pts.push([0, y]);
    if (el.classList.contains('fmts')) [...el.children].slice(0, -1).forEach(k => {
      const q = k.getBoundingClientRect();
      if (q.width > r.width - 8) { const y = snap(q.bottom - r.top - s / 2, s); for (let x = 0; x <= w; x += s) pts.push([x, y]); }
      else { const x = snap(q.right - r.left - s / 2, s); for (let y = s; y < h; y += s) pts.push([x, y]); }
    });
    const keep = dashed ? pts.filter((_, i) => i % 3 !== 2) : pts;
    traces.push({ el, pts: keep, i: 0, s, step: Math.max(1, Math.ceil(keep.length / 14)), onDone });
  };

  // ---------- Petits fichiers pixel qui jaillissent du bouton ----------
  const MINI = [];
  for (let y = 0; y < 7; y++) for (let x = 0; x < 6; x++) if (x - y <= 3)
    MINI.push([x, y, x === 0 || y === 6 || x === 5 || y === 0 || x - y === 3]);
  const burst = el => {
    const r = el.getBoundingClientRect(), mx = r.left + r.width / 2, my = r.top + r.height / 2;
    for (let i = 0; i < 10; i++) minis.push({
      x: mx + (Math.random() - .5) * r.width * .8, y: r.top,
      vx: (Math.random() - .5) * 10, vy: -9 - Math.random() * 7, t: 0, life: 24 + Math.random() * 10 | 0, f: Math.random() < .5
    });
    for (let i = 0; i < 25; i++) {
      const a = Math.random() * Math.PI * 2, v = 4 + Math.random() * 8;
      bursts.push({ x: mx + Math.cos(a) * r.width / 2, y: my + Math.sin(a) * r.height / 2, vx: Math.cos(a) * v, vy: Math.sin(a) * v, t: 0, life: 10 + Math.random() * 10 | 0 });
    }
  };

  // ---------- Onglets ----------
  const tabs = $$('.tab'), panes = tabs.map(b => document.getElementById(b.getAttribute('aria-controls')));
  const box = $('.panes');
  let cur = 0, want = 0, wipe = null;
  const seen = new Set();
  const enter = i => {
    if (reduce || seen.has(i)) return;
    seen.add(i);
    const pane = panes[i];
    setTimeout(() => pane.querySelectorAll('.a').forEach(e => e.classList.add('on')), 4000);
    let d = 0;
    for (const el of pane.children) {
      if (el.tagName === 'OL') {
        const lis = [...el.children];
        lis.forEach((li, k) => setTimeout(() => type(li), d + k * 260));
        d += lis.length * 260;
      } else if (!el.classList.contains('a')) continue;
      else if (el.tagName === 'H2') { setTimeout(() => decode(el, 400), d); d += 150; }
      else if (el.matches('.fmts,.note')) {
        const e = el; setTimeout(() => trace(e, 4, e.classList.contains('note'), () => decode(e, 600)), d); d += 450;
      } else { setTimeout(() => decode(el, 800), d); d += 200; }
    }
  };
  const show = i => {
    panes.forEach((p, k) => p.hidden = k !== i);
    cur = i;
    if (started) enter(i);
  };
  const open = (i, focus) => {
    tabs.forEach((b, k) => { b.setAttribute('aria-selected', k === i); b.tabIndex = k === i ? 0 : -1; });
    if (focus) tabs[i].focus();
    want = i;
    if (reduce || !started) { show(i); return; }
    if (i === cur && !wipe) return;
    const r = box.getBoundingClientRect(), C = 12, cells = [];
    for (let y = 0; y < r.height; y += C) for (let x = 0; x < r.width; x += C) cells.push([x, y, Math.random() < .14]);
    for (let k = cells.length - 1; k > 0; k--) { const j = Math.random() * (k + 1) | 0; [cells[k], cells[j]] = [cells[j], cells[k]]; }
    wipe = { phase: 0, f: 0, cells, C };
  };
  tabs.forEach((b, i) => {
    b.addEventListener('click', () => open(i));
    b.addEventListener('keydown', e => {
      const n = tabs.length;
      const j = e.key === 'ArrowRight' ? (i + 1) % n : e.key === 'ArrowLeft' ? (i + n - 1) % n : e.key === 'Home' ? 0 : e.key === 'End' ? n - 1 : -1;
      if (j < 0) return;
      e.preventDefault(); open(j, true);
    });
  });
  let started = false;
  const fromHash = panes.findIndex(p => '#' + p.id === location.hash);
  open(fromHash >= 0 ? fromHash : 0);

  // ---------- Boucle de rendu (30 images/s, saccadé exprès) ----------
  let prev = performance.now(), acc = 0;
  const tick = now => {
    acc += now - prev; prev = now;
    if (acc >= 33) {
      acc = 0;
      drawBg((now - cyc) % 5600);
      cx.clearRect(0, 0, W, H);
      // particules d'assemblage
      const rects = new Map();
      for (let i = parts.length - 1; i >= 0; i--) {
        const p = parts[i], g = p.g;
        if (g.left <= 0) { parts.splice(i, 1); continue; }
        let r = rects.get(g); if (!r) { r = g.el.getBoundingClientRect(); rects.set(g, r); }
        const tx = r.left + p.ox, ty = r.top + p.oy;
        let k = (now - p.t0) / p.dur;
        if (k < 0) continue;
        if (k >= 1) { k = 1; if (!p.done) { p.done = true; g.left--; } }
        const e = 1 - Math.pow(1 - k, 3);
        let x = p.sx + (tx - p.sx) * e, y = p.sy + (ty - p.sy) * e;
        if (k < 1) { x = snap(x, p.s); y = snap(y, p.s); }
        const sz = k < .12 ? p.s / 2 : p.s;
        cx.fillStyle = p.grey && k < .8 ? '#8a8a8a' : '#111';
        cx.fillRect(x, y, sz, sz);
      }
      for (const g of new Set(parts.map(p => p.g))) if (g.left <= 0 && !g.fired) { g.fired = true; g.onDone(); }
      // serpents qui tracent les cadres
      for (let i = traces.length - 1; i >= 0; i--) {
        const tr = traces[i];
        tr.i = Math.min(tr.pts.length, tr.i + tr.step);
        if (!tr.el.closest('[hidden]')) {
          const r = tr.el.getBoundingClientRect();
          for (let k = 0; k < tr.i; k++) {
            cx.fillStyle = k >= tr.i - tr.step ? '#8a8a8a' : '#111';
            cx.fillRect(r.left + tr.pts[k][0], r.top + tr.pts[k][1], tr.s, tr.s);
          }
        }
        if (tr.i >= tr.pts.length) { traces.splice(i, 1); tr.onDone(); }
      }
      // petits fichiers éjectés par le bouton
      const M = 3;
      for (let i = minis.length - 1; i >= 0; i--) {
        const m = minis[i]; m.t++; m.x += m.vx; m.y += m.vy; m.vx *= .96; m.vy += .8;
        if (m.t > m.life) { minis.splice(i, 1); continue; }
        if (m.t % 3 === 0) m.f = !m.f;
        const bx = snap(m.x, M), by = snap(m.y, M), fade = m.t > m.life * .7;
        for (const [x, y, edge] of MINI) {
          if (fade && (x + y + m.t) % 2) continue;
          cx.fillStyle = edge ? (fade ? '#8a8a8a' : '#111') : '#fff';
          cx.fillRect(bx + (m.f ? 5 - x : x) * M, by + y * M, M, M);
        }
      }
      for (let i = bursts.length - 1; i >= 0; i--) {
        const b = bursts[i]; b.t++; b.x += b.vx; b.y += b.vy; b.vx *= .86; b.vy = b.vy * .86 + .6;
        if (b.t > b.life) { bursts.splice(i, 1); continue; }
        const s = b.t < b.life * .6 ? P : P / 2;
        cx.fillStyle = b.t > b.life * .6 ? '#8a8a8a' : '#111';
        cx.fillRect(snap(b.x), snap(b.y), s, s);
      }
      // traînée de souris
      for (let i = trail.length - 1; i >= 0; i--) {
        const p = trail[i]; p.t++;
        if (p.t > 14) { trail.splice(i, 1); continue; }
        const s = p.t < 5 ? P : p.t < 10 ? P * 2 / 3 : P / 3, o = (P - s) / 2;
        cx.fillStyle = p.t % 2 && p.t > 9 ? '#8a8a8a' : '#111';
        cx.fillRect(p.x + o, p.y + o, s, s);
      }
      // onde au clic
      for (let i = waves.length - 1; i >= 0; i--) {
        const w = waves[i]; w.r += P * 1.5;
        if (w.r > P * 30) { waves.splice(i, 1); continue; }
        const steps = Math.max(12, Math.floor(w.r * 2 * Math.PI / P)), seenK = new Set();
        cx.fillStyle = w.r > P * 20 ? '#8a8a8a' : '#111';
        for (let k = 0; k < steps; k++) {
          const a = k / steps * Math.PI * 2, gx = snap(w.x + Math.cos(a) * w.r), gy = snap(w.y + Math.sin(a) * w.r), key = gx + ',' + gy;
          if (seenK.has(key)) continue; seenK.add(key);
          if (w.r > P * 20 && (gx / P + gy / P) % 2) continue;
          cx.fillRect(gx, gy, P, P);
        }
      }
      // fondu en pixels au changement d'onglet
      if (wipe) {
        const r = box.getBoundingClientRect(), n = wipe.cells.length;
        wipe.f++;
        const a = wipe.phase === 0 ? 0 : Math.floor(n * wipe.f / 5), b = wipe.phase === 0 ? Math.floor(n * wipe.f / 5) : n;
        for (let k = a; k < b; k++) {
          const [x, y, dark] = wipe.cells[k];
          cx.fillStyle = dark ? '#111' : '#e4e4e4';
          cx.fillRect(r.left + x, r.top + y, wipe.C, wipe.C);
        }
        if (wipe.f >= 5) {
          if (wipe.phase === 0) { show(want); wipe.phase = 1; wipe.f = 0; }
          else wipe = want !== cur ? (wipe.phase = 0, wipe.f = 0, wipe) : null;
        }
      }
    }
    requestAnimationFrame(tick);
  };
  if (!reduce) requestAnimationFrame(tick);

  // ---------- Bouton ----------
  const dl = $('#dl'), cta = $('#cta');
  dl.addEventListener('click', () => {
    cta.classList.remove('go'); void cta.offsetWidth; cta.classList.add('go');
    if (!reduce) { burst(dl); cyc = performance.now(); }
  });

  // Lettres du titre en volet qui bascule au survol
  t.addEventListener('mouseover', e => {
    const sp = e.target; if (sp.parentNode !== t || reduce || sp.dataset.c) return;
    const c = sp.textContent; if (c === ' ') return;
    sp.dataset.c = c;
    sp.style.display = 'inline-block'; sp.style.width = sp.getBoundingClientRect().width + 'px';
    let n = 0;
    const step = () => {
      sp.classList.remove('flap'); void sp.offsetWidth;
      if (n++ < 3) { sp.textContent = rnd(CHS); sp.classList.add('flap'); setTimeout(step, 70); }
      else { sp.textContent = c; sp.classList.add('flap'); sp.style.width = ''; sp.style.display = ''; delete sp.dataset.c; }
    };
    step();
  });

  if (reduce) return;

  // ---------- Séquence d'arrivée ----------
  const start = () => {
    started = true;
    const hs = parseFloat(getComputedStyle(t).fontSize);
    const step = Math.max(2, Math.round(hs / 16));
    assemble(t, textPts(t, step), step, () => t.classList.add('on'));
    setTimeout(() => decode($('.sub'), 700), 900);
    setTimeout(() => assemble(dl, fillPts(dl, 4), 4, () => { decode(dl, 500); setTimeout(() => decode($('.meta'), 500), 250); }), 600);
    tabs.forEach((b, k) => setTimeout(() => decode(b, 400), 1100 + k * 90));
    setTimeout(() => enter(cur), 1300);
    setTimeout(() => decode($('footer'), 600), 1700);
    ok = true;
  };
  (document.fonts ? document.fonts.ready : Promise.resolve()).then(start, start);
})();

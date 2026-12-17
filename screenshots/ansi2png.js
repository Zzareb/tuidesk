// Render a `tmux capture-pane -e -p` dump to PNG via Chromium.
// usage: node ansi2png.js in.ansi out.png [cols rows]
const fs = require('fs');
const { chromium } = require('playwright');
const path = require('path');
// the font tuidesk bundles, so screenshots match what ships
const fontDir = path.join(__dirname, '..', 'assets', 'fonts');
const fontFace = (file, weight, style) =>
  `@font-face{font-family:'TD Mono';src:url(data:font/ttf;base64,${fs.readFileSync(path.join(fontDir, file)).toString('base64')}) format('truetype');font-weight:${weight};font-style:${style}}`;
const FONTS = fontFace('JetBrainsMonoNerdFontMono-Regular.ttf', 400, 'normal') +
  fontFace('JetBrainsMonoNerdFontMono-Bold.ttf', 700, 'normal') +
  fontFace('JetBrainsMonoNerdFontMono-Italic.ttf', 400, 'italic');

const [, , input, output, colsArg = '110', rowsArg = '32'] = process.argv;
const COLS = +colsArg, ROWS = +rowsArg;

// xterm palette (Tango-ish base 16)
const base = ['#1d1f21','#cc3333','#5fa84a','#d8a23a','#3f7fc8','#a35fb5','#3aa6a6','#c5c8c6',
              '#666666','#ef5f5f','#8ae05a','#f5d36a','#6fa8ef','#d18cdf','#6fd9d9','#ffffff'];
function idx(n) {
  if (n < 16) return base[n];
  if (n < 232) {
    n -= 16;
    const v = [0, 95, 135, 175, 215, 255];
    return `rgb(${v[Math.floor(n / 36)]},${v[Math.floor(n / 6) % 6]},${v[n % 6]})`;
  }
  const g = 8 + (n - 232) * 10;
  return `rgb(${g},${g},${g})`;
}
const FG = '#cdd6f4', BG = '#11111b';

const esc = s => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const text = fs.readFileSync(input, 'utf8').replace(/\n$/, '');
let html = '';
// tmux capture keeps SGR state across line breaks, so the state does too
let st = { fg: null, bg: null, b: 0, d: 0, i: 0, u: 0, r: 0 };
for (const line of text.split('\n').slice(0, ROWS)) {
  let out = '', cols = 0;
  const span = s => {
    let fg = st.fg || FG, bg = st.bg || 'transparent';
    if (st.r) { const t = fg; fg = st.bg || BG; bg = t; }
    const css = [`color:${fg}`, `background:${bg}`];
    if (st.b) css.push('font-weight:700');
    if (st.d) css.push('opacity:.6');
    if (st.i) css.push('font-style:italic');
    if (st.u) css.push('text-decoration:underline');
    return `<span style="${css.join(';')}">${esc(s)}</span>`;
  };
  const parts = line.split(/(\x1b\[[0-9;]*m)/);
  for (const p of parts) {
    const m = p.match(/^\x1b\[([0-9;]*)m$/);
    if (!m) {
      // draw half blocks as CSS so they join without font seams
      for (const piece of p.split(/([▀▄▐▌]+)/)) {
        if (!piece) continue;
        const n = [...piece].length;
        if (/^[▀▄▐▌]+$/.test(piece)) {
          let fg = st.fg || FG, bg = st.bg || BG;
          if (st.r) [fg, bg] = [bg, fg];
          for (const ch of piece) {
            const g = { '▀': `${fg} 50%, ${bg} 50%`, '▄': `${bg} 50%, ${fg} 50%`,
                        '▐': `to right, ${bg} 50%, ${fg} 50%`, '▌': `to right, ${fg} 50%, ${bg} 50%` }[ch];
            out += `<span style="background:linear-gradient(${g})"> </span>`;
          }
        } else out += span(piece);
        cols += n;
      }
      continue;
    }
    const a = (m[1] || '0').split(';').map(Number);
    for (let k = 0; k < a.length; k++) {
      const c = a[k];
      if (c === 0) st = { fg: null, bg: null, b: 0, d: 0, i: 0, u: 0, r: 0 };
      else if (c === 1) st.b = 1; else if (c === 2) st.d = 1; else if (c === 3) st.i = 1;
      else if (c === 4) st.u = 1; else if (c === 7) st.r = 1;
      else if (c === 22) st.b = st.d = 0; else if (c === 23) st.i = 0;
      else if (c === 24) st.u = 0; else if (c === 27) st.r = 0;
      else if (c >= 30 && c <= 37) st.fg = idx(c - 30);
      else if (c >= 90 && c <= 97) st.fg = idx(c - 82);
      else if (c >= 40 && c <= 47) st.bg = idx(c - 40);
      else if (c >= 100 && c <= 107) st.bg = idx(c - 92);
      else if (c === 39) st.fg = null; else if (c === 49) st.bg = null;
      else if (c === 38 || c === 48) {
        let col;
        if (a[k + 1] === 5) { col = idx(a[k + 2]); k += 2; }
        else { col = `rgb(${a[k + 2]},${a[k + 3]},${a[k + 4]})`; k += 4; }
        if (c === 38) st.fg = col; else st.bg = col;
      }
    }
  }
  if (cols < COLS) out += span(' '.repeat(COLS - cols));
  html += `<div class="l">${out}</div>`;
}

const page = `<!DOCTYPE html><html><head><style>
  ${FONTS}
  body { margin:0; background:#0b0b12; padding:18px; display:inline-block; }
  .win { border-radius:10px; overflow:hidden; box-shadow:0 10px 40px rgba(0,0,0,.6); background:${BG}; }
  .bar { height:28px; background:#181825; display:flex; align-items:center; padding-left:12px; gap:8px; }
  .dot { width:12px; height:12px; border-radius:50%; }
  .term { padding:8px 10px; font: 14px/17px 'TD Mono',monospace; white-space:pre; color:${FG}; }
  .l { height:17px; }
</style></head><body><div class="win"><div class="bar">
  <div class="dot" style="background:#ff5f57"></div><div class="dot" style="background:#febc2e"></div><div class="dot" style="background:#28c840"></div>
</div><div class="term">${html}</div></div></body></html>`;

(async () => {
  const browser = await chromium.launch();
  const pg = await browser.newPage({ deviceScaleFactor: 2, viewport: { width: 1400, height: 900 } });
  await pg.setContent(page);
  await pg.evaluate(() => document.fonts.ready);
  await (await pg.$('body')).screenshot({ path: output });
  await browser.close();
})();

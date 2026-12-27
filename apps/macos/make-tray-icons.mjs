// Draws the menu bar icons (icons/tray/<figure>.png) from the figures in ui/orbis. macOS colors a
// template image itself and only reads its alpha: body black, eyes cut out. Run after a figure changes:
//   node apps/macos/make-tray-icons.mjs [preview.png]
import { chromium } from '@playwright/test';
import { readFileSync, writeFileSync } from 'node:fs';

const here = new URL('./', import.meta.url);
const figures = ['strobi', 'freddy', 'citrus', 'nova', 'rundi', 'sunee', 'kirby', 'cloudee', 'cubee', 'onee', 'rauti', 'trixi', 'tropi', 'mopsi', 'dosi'];
const SIZE = 36; // 18 points at 2x

const browser = await chromium.launch();
const page = await browser.newPage();
const made = [];
for (const figure of figures) {
  const svg = readFileSync(new URL(`ui/orbis/orbi-${figure}-light.svg`, here), 'utf8')
    .replace(/fill="#[0-9A-Fa-f]{6}"/g, 'fill="#000000"')
    .replace(/width="\d+" height="\d+"/, 'width="640" height="640"');
  const data = await page.evaluate(async ({ svg, size }) => {
    const image = new Image();
    image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
    await image.decode();
    const big = new OffscreenCanvas(640, 640), context = big.getContext('2d');
    context.drawImage(image, 0, 0, 640, 640);
    const pixels = context.getImageData(0, 0, 640, 640), p = pixels.data;
    let left = 640, top = 640, right = 0, bottom = 0;
    for (let i = 0; i < p.length; i += 4) {
      const alpha = Math.round(p[i + 3] * (1 - (p[i] * 299 + p[i + 1] * 587 + p[i + 2] * 114) / 255000));
      p[i] = p[i + 1] = p[i + 2] = 0;
      p[i + 3] = alpha;
      if (alpha > 20) {
        const x = (i / 4) % 640, y = Math.floor(i / 4 / 640);
        left = Math.min(left, x); right = Math.max(right, x + 1);
        top = Math.min(top, y); bottom = Math.max(bottom, y + 1);
      }
    }
    context.putImageData(pixels, 0, 0);
    const small = document.createElement('canvas');
    small.width = small.height = size;
    const out = small.getContext('2d');
    out.imageSmoothingQuality = 'high';
    const width = right - left, height = bottom - top, scale = (size - 2) / Math.max(width, height);
    out.drawImage(big, left, top, width, height, (size - width * scale) / 2, (size - height * scale) / 2, width * scale, height * scale);
    return small.toDataURL('image/png').split(',')[1];
  }, { svg, size: SIZE });
  writeFileSync(new URL(`icons/tray/${figure}.png`, here), Buffer.from(data, 'base64'));
  made.push({ figure, data });
}
if (process.argv[2]) {
  // All icons on a light and a dark menu bar, large, to look at.
  const row = (background, filter) => `<div style="display:flex;gap:18px;padding:14px;background:${background}">${made
    .map(icon => `<img width="72" height="72" style="filter:${filter}" src="data:image/png;base64,${icon.data}">`).join('')}</div>`;
  await page.setContent(`<body style="margin:0;width:1400px">${row('#ececec', 'none')}${row('#2b2b2e', 'invert(1)')}</body>`);
  await page.setViewportSize({ width: 1400, height: 200 });
  await page.screenshot({ path: process.argv[2] });
}
await browser.close();

// Draws the Ronin Pocket icon (an annunciator strip: one lit green capsule over two unlit ones on a
// black plate) as SVG and renders a 1024 px PNG with the system Chrome.
// `npx tauri icon assets/icon-1024.png -o src-tauri/icons` then makes every platform size.
//
//   node scripts/make-icon.mjs
import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const chromePath = process.env.CHROME_PATH ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";

const capsule = (y, lit) =>
  lit
    ? `<rect x="212" y="${y}" width="600" height="168" rx="18" fill="#3fdc5a"/>
       <rect x="300" y="${y + 66}" width="424" height="36" fill="#000"/>`
    : `<rect x="224" y="${y + 12}" width="576" height="144" rx="12" fill="none" stroke="#8a8a8a" stroke-width="24"/>`;

const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
  <rect width="1024" height="1024" rx="96" fill="#000"/>
  <rect x="120" y="120" width="784" height="784" rx="40" fill="none" stroke="#f2f2f2" stroke-width="28"/>
  ${capsule(228, true)}
  ${capsule(428, false)}
  ${capsule(628, false)}
</svg>`;

mkdirSync(resolve(root, "assets"), { recursive: true });
writeFileSync(resolve(root, "assets", "icon.svg"), svg);
const browser = await chromium.launch({ executablePath: chromePath, headless: true });
try {
  const page = await browser.newPage({ viewport: { width: 1024, height: 1024 }, deviceScaleFactor: 1 });
  await page.setContent(`<html><body style="margin:0;background:transparent">${svg}</body></html>`);
  await page.locator("svg").screenshot({ path: resolve(root, "assets", "icon-1024.png"), omitBackground: true });
} finally {
  await browser.close();
}
console.log("wrote assets/icon.svg and assets/icon-1024.png");

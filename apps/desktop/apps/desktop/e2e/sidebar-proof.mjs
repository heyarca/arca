/* global console */
// Run after `pnpm --filter @arca/desktop exec vite build --mode e2e --base ./`.
// Uses only synthetic UI fixture data in a real Electron renderer.
import { app, BrowserWindow } from "electron";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
const here = dirname(fileURLToPath(import.meta.url));
const html = `file://${resolve(here, "../dist/e2e/index.html")}#ui-fixture`;
const shellCss = readFileSync(resolve(process.argv[3] ?? resolve(here, "../../electron/src/renderer/shell.css")), "utf8");
const out = resolve(process.argv[2] ?? process.cwd());
const metrics = () => win.webContents.executeJavaScript(`(() => {
  const s = document.querySelector('.swift-shell');
  const r = s.querySelector('[role="separator"]');
  return { viewport: innerWidth, grid: getComputedStyle(s).gridTemplateColumns,
    sidebar: Math.round(s.querySelector('.sidebar').getBoundingClientRect().width),
    workspace: Math.round(s.querySelector('.workspace').getBoundingClientRect().width),
    aria: r?.getAttribute('aria-valuenow'), collapsed: s.dataset.sidebarCollapsed ?? null,
    handleLeft: r ? Math.round(r.getBoundingClientRect().left) : null,
    navRight: Math.round(s.querySelector('.primary-nav .nav-button').getBoundingClientRect().right) };
})()`);
const paint = () => win.webContents.executeJavaScript('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
let win;
(async () => {
  await app.whenReady();
  win = new BrowserWindow({ width: 1440, height: 800, show: true, backgroundColor: '#fff', webPreferences: { contextIsolation: true, sandbox: true, partition: `sidebar-proof-${process.pid}` } });
  await win.loadURL(html);
  await win.webContents.executeJavaScript(`new Promise((resolve, reject) => {
    const ready = () => document.querySelector('[data-fixture="arca-e2e-ui-fixture"] .thread-row');
    if (ready()) return resolve(true);
    const observer = new MutationObserver(() => { if (ready()) { observer.disconnect(); resolve(true); } });
    observer.observe(document.body, { childList: true, subtree: true });
    setTimeout(() => { observer.disconnect(); reject(new Error('fixture did not mount')); }, 10000);
  })`);
  await win.webContents.insertCSS(shellCss);
  await paint();
  const before = await metrics();
  console.log('BEFORE', JSON.stringify(before));
  if (before.sidebar !== 272 || !before.grid.startsWith('272px')) throw new Error('initial grid did not use sidebar width');
  writeFileSync(out + '/electron-sidebar-before.png', (await win.webContents.capturePage()).toPNG());
  const x = 272, y = 300;
  win.webContents.sendInputEvent({ type: 'mouseMove', x, y });
  win.webContents.sendInputEvent({ type: 'mouseDown', x, y, button: 'left', clickCount: 1 });
  win.webContents.sendInputEvent({ type: 'mouseMove', x: 420, y, button: 'left' });
  win.webContents.sendInputEvent({ type: 'mouseUp', x: 420, y, button: 'left', clickCount: 1 });
  await paint();
  const after = await metrics();
  console.log('AFTER', JSON.stringify(after));
  if (after.aria !== '420' || after.sidebar !== 420 || after.workspace < 900 || after.handleLeft < after.navRight) throw new Error('drag did not resize sidebar and preserve workspace or avoid nav overlap');
  writeFileSync(out + '/electron-sidebar-after.png', (await win.webContents.capturePage()).toPNG());
  win.setSize(900, 800);
  await paint();
  const narrow = await metrics();
  console.log('NARROW', JSON.stringify(narrow));
  if (narrow.sidebar !== 200 || narrow.collapsed !== 'true' || narrow.workspace !== 700) throw new Error('narrow sidebar did not leave the page its room');
  writeFileSync(out + '/electron-sidebar-900.png', (await win.webContents.capturePage()).toPNG());
  app.quit();
})().catch(error => { console.error(error); app.exit(1); });

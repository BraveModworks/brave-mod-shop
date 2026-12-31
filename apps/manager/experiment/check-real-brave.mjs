// EXPERIMENT, disposable CI machine only. node check-real-brave.mjs <manager.exe> <bundle> <shots>
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
if (process.env.GITHUB_ACTIONS !== 'true') throw new Error('CI only');
const leg = process.argv[2]; const [exe, shots, ...bundles] = process.argv.slice(3).map((p) => resolve(p)); const PORT = 9444; mkdirSync(shots, { recursive: true });
const log = (...a) => console.log(new Date().toISOString().slice(11, 19), ...a);
const ps = (script, timeout = 60_000) => { const r = spawnSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', script], { encoding: 'utf8', timeout }); if (r.status !== 0) throw new Error(`powershell: ${r.stderr?.slice(0, 600)}`); return r.stdout.trim(); };
const win = (...args) => { const r = spawnSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', resolve(import.meta.dirname, 'win.ps1'), ...args], { encoding: 'utf8', timeout: 100_000 }); if (r.status !== 0) throw new Error(`win.ps1: ${r.stderr?.slice(0, 600)}`); return r.stdout.trim(); };
async function until(what, check, seconds = 60) { const end = Date.now() + seconds * 1000; let last; while (Date.now() < end) { try { const v = await check(); if (v) return v; } catch (e) { last = e; } await sleep(250); } throw new Error(`Timed out: ${what}${last ? ` (${last.message})` : ''}`); }
async function attach(what, ready, seconds = 60) {
  return until(what, async () => {
    for (const { type, webSocketDebuggerUrl } of await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json()) {
      if (type !== 'page') continue; const ws = new WebSocket(webSocketDebuggerUrl); await new Promise((d, f) => { ws.onopen = d; ws.onerror = () => f(new Error('connect')); });
      let id = 0; const wait = new Map(); ws.onmessage = ({ data }) => { const m = JSON.parse(data); wait.get(m.id)?.(m); wait.delete(m.id); };
      const send = (method, params = {}) => new Promise((d, f) => { const n = ++id; const t = setTimeout(() => f(new Error(`${method} silent`)), 20_000); wait.set(n, (m) => { clearTimeout(t); m.error ? f(new Error(m.error.message)) : d(m.result); }); ws.send(JSON.stringify({ id: n, method, params })); });
      const run = async (expression) => { const { result, exceptionDetails: x } = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }); if (x) throw new Error(x.exception?.description ?? JSON.stringify(x.exception?.value) ?? x.text); return result.value; };
      const page = { run, text: () => run('document.body.innerText'), invoke: (c, a = {}) => run(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(c)}, ${JSON.stringify(a)})`),
        click: (label, s = 60) => until(`button "${label}"`, () => run(`(() => { const b = [...document.querySelectorAll('button')].find((b) => b.innerText.trim() === ${JSON.stringify(label)} && !b.disabled); b?.click(); return !!b; })()`), s),
        shot: async (n) => writeFileSync(join(shots, `${n}.png`), Buffer.from((await send('Page.captureScreenshot')).data, 'base64')), close: () => ws.close() };
      if (await ready(page).catch(() => false)) return page; ws.close();
    } return null; }, seconds);
}
const screen = (name) => { try { ps(`Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[Windows.Forms.SystemInformation]::VirtualScreen; $i=New-Object Drawing.Bitmap $b.Width,$b.Height; $g=[Drawing.Graphics]::FromImage($i); $g.CopyFromScreen(0,0,0,0,$i.Size); $i.Save('${join(shots, `${name}.png`)}')`); } catch (e) { log('no screenshot', e.message); } };
const count = (image) => (execFileSync('tasklist', ['/FI', `IMAGENAME eq ${image}`, '/NH'], { encoding: 'utf8' }).match(new RegExp(image.replace('.', '\\.'), 'gi')) ?? []).length;
const traces = () => { const out = []; const walk = (d, n) => { if (n > 6 || !existsSync(d)) return; for (const e of readdirSync(d, { withFileTypes: true })) { const p = join(d, e.name); if (e.isDirectory()) walk(p, n + 1); else if (e.name === 'native-drag-trace.log') out.push(p); } }; for (const r of [process.env.LOCALAPPDATA, process.env.APPDATA]) walk(join(r, 'community.bravemodworks.manager'), 0); return out.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs); };
const brave = 'C:\\Program Files\\BraveSoftware\\Brave-Browser\\Application\\brave.exe';
const prompt = (what, text = /org\.example/) => attach(what, async (p) => text.test(await p.text()) && !(await p.run('!!document.querySelector("nav")')));
const nav = async (p) => (await p.run('document.querySelectorAll("nav button").length')) > 2;
let page; let bad = 0; const check = (name, ok, detail = '') => { if (!ok) bad++; log(`RESULT ${ok ? 'pass' : 'FAIL'}: ${name}`, detail); };
try {
  spawn(brave, ['--no-first-run', 'about:blank'], { detached: true, stdio: 'ignore' }).unref(); await until('Brave first start', () => count('brave.exe') > 3); await sleep(7000);
  if (leg === 'maximised') log(win('maximise')); await sleep(1500); log(win('rect')); log(win('close')); await until('Brave first close', () => count('brave.exe') === 0, 40);
  if (leg === 'scaled') log(win('scale', '1'));
  spawn(exe, { detached: true, stdio: 'ignore', env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` } }).unref();
  page = await attach('manager', (p) => p.invoke('regular_status'));
  await page.run(`localStorage.setItem('bmw.setup', '1'); location.reload()`).catch(() => {}); page.close(); await sleep(1500); page = await attach('manager after reload', nav);
  const status = () => page.invoke('regular_status');
  await until('compatible runtime', async () => (await status()).compatibility === 'compatible', 90); log('ready', JSON.stringify(await status()));
  for (const bundle of bundles) {
    await page.run(`window.__imported = null; void window.__TAURI_INTERNALS__.invoke('import_preview').then((r) => (window.__imported = r ?? 'cancelled'), (e) => (window.__imported = String(e)))`);
    await until('the bundle to be imported', async () => { if (await page.run('window.__imported')) return true; log('picker:', win('pick', bundle)); await sleep(1200); return page.run('!!window.__imported'); }, 60);
    const r = await page.run('window.__imported'); assert.equal(typeof r, 'object', `import: ${r}`);
  }
  await page.run('location.reload()').catch(() => {}); page.close(); await sleep(1500); page = await attach('manager with the mods', nav);
  await page.run(`document.querySelectorAll('nav button')[1].click()`);
  await until('switches', async () => (await page.run(`document.querySelectorAll('main [role=switch]').length`)) >= bundles.length);
  for (let i = 0; i < bundles.length; i++) { await page.run(`[...document.querySelectorAll('main [role=switch]')][${i}].click()`); await sleep(1500); }
  await page.shot('1-staged');
  const apply = () => Promise.any([page.click('Start Brave with these mods', 20), page.click('Restart Brave to apply', 20)]);
  const brave0 = () => ps(`(Get-Process brave -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1).Id`);
  // Answer "Close all tabs?" until a new Brave process has a window.
  const reopened = (old) => until('Brave to reopen', async () => { const now = brave0(); if (now && now !== old) return true; if (now) win('answer'); await sleep(700); return false; }, 60);
  if (leg === 'scaled') {
    await apply(); await sleep(4000); const text = await page.text(); await page.shot('2-scaled');
    check('explains the scaling before starting Brave', text.includes('Your mods need a screen at 100% scaling') && count('brave.exe') === 0);
    // The scaling changes after the check: Brave opens where the mods cannot work.
    log(win('scale', '0')); await apply(); const consent = await prompt('scaled prompt'); log(win('scale', '1')); const at = Date.now();
    await consent.click('Start Brave', 10); consent.close(); const s = await until('the start to fail', async () => { const s = await status(); return (s.failure || ['recovery', 'running'].includes(s.phase)) && s; }, 60);
    log(win('rect')); await sleep(1500); await page.shot('3-scaled-late'); check('names scaling as the cause', s.phase === 'recovery' && s.failure === 'native.activationScaling', `${Date.now() - at} ms ${s.phase} ${s.failure}`);
    log(win('scale', '0')); await page.run(`[...document.querySelectorAll('button')].find((b) => b.innerText.trim() === 'Close')?.click()`); await sleep(500);
    await page.click('Recover and restart', 10); const ask = await prompt('recovery prompt', /recover/i); await ask.shot('4-recover'); const old = brave0(); await ask.click('Recover and restart', 10); ask.close();
    await reopened(old); const off = await until('recovered', async () => { const s = await status(); return s.phase === 'off' && s; }, 60); screen('5-recovered');
    check('recovery reopens an ordinary Brave', !off.failure && count('brave.exe') > 3);
  }
  const requests = () => { const t = traces()[0]; return t ? (readFileSync(t, 'utf8').match(/requested a tab strip layout/g) ?? []).length : 0; };
  const start = async (name, press) => {
    await press(); const consent = await prompt(`${name}: prompt`); const at = Date.now();
    await Promise.any([consent.click('Start Brave', 10), consent.click('Restart Brave', 10)]); consent.close(); let before = '';
    const s = await until(`${name}: mods on`, async () => { const s = await status(); if (!before && s.phase === 'starting') { const r = win('rect'); if (r !== 'no window') before = r; } return (s.failure || s.phase === 'recovery' || s.phase === 'running') && s; }, 60);
    const took = Date.now() - at; await sleep(3500); const after = win('rect');
    check(`${name}: mods on without touching Brave`, s.phase === 'running' && s.members.length === bundles.length, `${took} ms, ${requests()} layout requests, ${s.members?.length} mods, ${s.failure}`);
    check(`${name}: window kept its size`, !before || before === after, `${before} -> ${after}`); screen(name); if (s.phase !== 'running') throw new Error(JSON.stringify(s));
  };
  const ids = (image) => [...execFileSync('tasklist', ['/FI', `IMAGENAME eq ${image}`, '/FO', 'CSV', '/NH'], { encoding: 'utf8' }).matchAll(/^"[^"]+","(\d+)"/gm)].map(([, id]) => id);
  const workers = () => ps(`(Get-Process | Where-Object { $_.Name -match '^bms-|Stack Tabs' } | ForEach-Object Name) -join ','`);
  const visible = () => win('visible') === 'True';
  const traced = () => { const t = traces()[0]; return t ? statSync(t).size : 0; };
  const tab = async (title) => { spawn(brave, [`data:text/html,<title>${title}</title>`], { stdio: 'ignore' }); await sleep(1200); };
  const shut = async (name) => { await page.run(`document.querySelector('header button[aria-label="Close"]').click()`); await until(`${name}: window to hide`, () => !visible(), 20); };
  const same = async (name, manager, browser) => { const s = await status(); const now = [ids('BraveModworks.exe').join(), brave0(), workers()];
    check(`${name}: mods still on`, s.phase === 'running' && !s.failure && s.members.length === bundles.length && now[0] === manager && now[1] === browser && !!now[2], JSON.stringify([s.phase, s.failure, s.members?.length, ...now])); };
  await start('1-mods-on', apply); await tab('One'); await tab('Two'); await tab('Three');
  const manager = ids('BraveModworks.exe').join(); const browser = brave0(); log('manager', manager, 'browser', browser, 'workers', workers());
  await shut('first close'); await sleep(1500); screen('2-closed'); await same('window closed', manager, browser);
  const before = traced(); log(win('drag', '660,480')); await sleep(1500); screen('3-stacked-while-closed');
  check('the mod handles a drag with the window closed', traced() > before, `trace ${before} -> ${traced()}`);
  await tab('Four'); await sleep(20_000); screen('4-later'); await same('20 seconds later', manager, browser);
  log('tray', win('tray', 'left')); await until('the icon to open the window', () => visible(), 15).then(() => check('a click on the icon opens the window', true), () => check('a click on the icon opens the window', false)); await sleep(1200); screen('5-reopened');
  await same('window reopened', manager, browser);
  await shut('second close'); spawn(exe, { detached: true, stdio: 'ignore' }).unref(); await until('a second start to open the window', async () => visible() && ids('BraveModworks.exe').length === 1, 30); check('a second start opens the same window', ids('BraveModworks.exe').join() === manager);
  await shut('third close'); await same('closed three times', manager, browser);
  log('tray', win('tray', 'right')); await sleep(800); screen('6-menu'); log(win('menu', 'Quit and turn off mods')); page.close(); const at = Date.now();
  await until('the manager to quit', () => ids('BraveModworks.exe').length === 0, 30); const took = Date.now() - at; await until('the mod controller to stop', () => !workers().includes('bms-'), 30).catch(() => {}); await sleep(2000); screen('7-quit');
  // The launcher only waits for the Brave it started, so it ends with that.
  check('Quit ends the manager and the mod controller, and leaves Brave open', !workers().includes('bms-') && brave0() === browser, `${took} ms, workers "${workers()}", browser ${browser} -> ${brave0()}`);
  spawn(exe, { detached: true, stdio: 'ignore', env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` } }).unref();
  page = await attach('manager started again', nav); await sleep(3000); const again = await status(); await page.shot('8-started-again');
  check('the next start needs no recovery', again.phase === 'off' && !again.failure, JSON.stringify([again.phase, again.failure]));
  log(win('close')); await until('Brave to close', () => count('brave.exe') === 0, 40); await until('the launcher to end', () => !workers(), 20).then(() => check('nothing is left once Brave closes', true), () => check('nothing is left once Brave closes', false, workers()));
  const last = await status(); check('and still no recovery', last.phase === 'off' && !last.failure, JSON.stringify([last.phase, last.failure]));
  if (bad) process.exitCode = 1;
} catch (error) { screen('failure-screen'); await page?.shot('failure-manager').catch(() => {}); log('FAILED', error.message); try { log(await page?.text()); log(JSON.stringify(await page?.invoke('regular_status'))); } catch {} for (const t of traces().slice(0, 1)) log('trace tail', readFileSync(t, 'utf8').slice(-1500).replace(/\r?\n/g, ' | '));
  try { const list = (d, n = 0) => { if (n > 7 || !existsSync(d)) return; for (const e of readdirSync(d, { withFileTypes: true })) { const p = join(d, e.name); if (e.isDirectory()) { if (!/EBWebView|objects/.test(e.name)) list(p, n + 1); continue; } const z = statSync(p).size; let text = ''; if (z < 6000 && !/\.(exe|dll|bmsdev)$/.test(e.name)) text = readFileSync(p).toString('latin1').replace(/[^\x20-\x7e\n]/g, '.').slice(0, 700); log('file', p.replace(process.env.LOCALAPPDATA, '').replace(process.env.APPDATA, ''), z, text); } };
    for (const r of [process.env.LOCALAPPDATA, process.env.APPDATA]) list(join(r, 'community.bravemodworks.manager')); } catch (e) { log(e.message); }
  try { log('processes', ps(`Get-CimInstance Win32_Process | ? { $_.Name -match 'brave|bms|Stack' -and $_.CommandLine -notmatch '--type=' } | % { "$($_.ProcessId) <- $($_.ParentProcessId) $($_.Name) $($_.CommandLine)" }`).replace(/\r?\n/g, ' || ')); } catch (e) { log(e.message); } process.exitCode = 1;
}
finally { for (const i of ['brave.exe', 'BraveModworks.exe']) try { execFileSync('taskkill', ['/F', '/T', '/IM', i], { stdio: 'ignore' }); } catch {} }

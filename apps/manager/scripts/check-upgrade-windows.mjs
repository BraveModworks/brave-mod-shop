// Installs a released manager, upgrades it with a new setup EXE and opens the
// result, clicking through the same windows a person would.
//
// It changes the current user's installation, so it only runs on a disposable CI
// machine: node scripts/check-upgrade-windows.mjs <old setup> <new setup> <screenshot folder>
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

if (process.platform !== 'win32' || process.env.GITHUB_ACTIONS !== 'true') {
  throw new Error('Run this only on a disposable Windows CI machine.');
}
const [oldSetup, newSetup, shots] = process.argv.slice(2).map((path) => resolve(path));
const { version } = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
const EXE = 'BraveModworks.exe';
const PORT = 9333;
/** The window in use, for a screenshot when something fails. */
let current = null;
mkdirSync(shots, { recursive: true });

async function until(what, check, seconds = 60) {
  const end = Date.now() + seconds * 1000;
  let last;
  while (Date.now() < end) {
    try {
      const value = await check();
      if (value) return value;
    } catch (error) {
      last = error;
    }
    await sleep(250);
  }
  throw new Error(`Timed out: ${what}${last ? ` (${last.message})` : ''}`);
}

/** The window whose page title matches, over WebView2's debugging port. */
async function attach(what, ready) {
  return until(what, async () => {
    const pages = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
    for (const { type, webSocketDebuggerUrl } of pages) {
      if (type !== 'page') continue;
      const socket = new WebSocket(webSocketDebuggerUrl);
      await new Promise((done, fail) => { socket.onopen = done; socket.onerror = () => fail(new Error('no connection')); });
      let id = 0;
      const waiting = new Map();
      socket.onmessage = ({ data }) => {
        const message = JSON.parse(data);
        waiting.get(message.id)?.(message);
        waiting.delete(message.id);
      };
      const send = (method, params = {}) => new Promise((done, fail) => {
        const call = ++id;
        const timer = setTimeout(() => fail(new Error(`${method} did not answer`)), 15_000);
        waiting.set(call, ({ result, error }) => { clearTimeout(timer); error ? fail(new Error(error.message)) : done(result); });
        socket.send(JSON.stringify({ id: call, method, params }));
      });
      const run = async (expression) => {
        const { result, exceptionDetails } = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
        if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
        return result.value;
      };
      const page = {
        run,
        text: () => run('document.body.innerText'),
        invoke: (command, args = {}) => run(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`),
        click: (label) => until(`button "${label}"`, () => run(`(() => {
          const button = [...document.querySelectorAll('button')].find((b) => b.innerText.trim() === ${JSON.stringify(label)} && !b.disabled);
          button?.click();
          return !!button;
        })()`), 90),
        shot: async (name) => writeFileSync(join(shots, `${name}.png`), Buffer.from((await send('Page.captureScreenshot')).data, 'base64')),
        close: () => socket.close(),
      };
      if (await ready(page).catch(() => false)) return (current = page);
      socket.close();
    }
    return null;
  });
}

const shows = (pattern) => async (page) => pattern.test(await page.text());
const stop = () => { try { execFileSync('taskkill', ['/F', '/T', '/IM', EXE], { stdio: 'ignore' }); } catch { /* not running */ } };
const processes = () => [...execFileSync('tasklist', ['/FI', `IMAGENAME eq ${EXE}`, '/FO', 'CSV', '/NH'], { encoding: 'utf8' })
  .matchAll(/^"[^"]+","(\d+)"/gm)].map(([, id]) => id);
const running = () => processes().length > 0;
const powershell = (script) => execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', script], { encoding: 'utf8' }).trim();
/** Asks a manager to quit, as setup does. Older ones don't listen: they quit with their window. */
const quit = (id) => powershell(`$quit = $null
  $listening = [Threading.EventWaitHandle]::TryOpenExisting('Local\\BraveModworks.manager.${id}.quit', [ref] $quit)
  if ($listening) { [void] $quit.Set() }
  $listening`) === 'True';
const setupDone = (page) => page.run("localStorage.getItem('bmw.setup')");
const registry = (name) => execFileSync('reg', ['query', 'HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\BraveModworks', '/v', name], { encoding: 'utf8' })
  .match(/REG_\w+\s+(.*)/)[1].trim();

/** Clicks through setup and returns the manager it opens at the end. */
async function install(setup, action, name) {
  spawn(setup, { detached: true, stdio: 'ignore', env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` } }).unref();
  const page = await attach(`${name} setup window`, async (p) => (await p.invoke('installer_info')).mode === 'install');
  await page.shot(`${name}-1-setup`);
  await page.click('Next');
  await page.click(action);
  await until(`${name} installation`, shows(/Installation complete/).bind(null, page), 120);
  await page.shot(`${name}-2-installed`);
  await page.click('Next');
  await page.click('Open BraveModworks');
  page.close();
  return attach(`${name} manager`, async (p) => (await p.invoke('check_manager_update')).current && (await p.text()).trim().length > 40);
}

try {
  const old = await install(oldSetup, 'Install', 'old');
  const previous = (await old.invoke('check_manager_update')).current;
  assert.notEqual(previous, version);
  assert.equal(registry('DisplayVersion'), previous);
  // First-run setup, then a preference that the upgrade has to keep.
  for (const label of ['Next', 'Next', 'Set up', 'Next', 'Open BraveModworks']) await old.click(label);
  await until('the old manager', async () => (await old.run('document.querySelectorAll("nav button").length')) > 2);
  const before = await old.invoke('get_preferences');
  assert.ok(await setupDone(old));
  await old.shot('old-3-manager');
  // Close it as an update does. Killing it would also kill its web engine,
  // which saves the finished setup a moment later.
  old.close();
  if (!processes().map(quit).includes(true)) execFileSync('taskkill', ['/IM', EXE], { stdio: 'ignore' });
  await until('the old manager to exit', async () => !running() && !(await fetch(`http://127.0.0.1:${PORT}/json/list`).catch(() => null)));

  const page = await install(newSetup, 'Update', 'new');
  assert.equal((await page.invoke('check_manager_update')).current, version);
  assert.equal(registry('DisplayVersion'), version);
  const digest = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');
  const installed = join(registry('InstallLocation').replace(/^"|"$/g, ''), EXE);
  assert.equal(digest(installed), digest(newSetup));

  assert.ok(await setupDone(page), 'The new manager asks for first-run setup again.');
  await until('the new manager', async () => (await page.run('document.querySelectorAll("nav button").length')) > 2);
  const after = await page.invoke('get_preferences');
  for (const [key, value] of Object.entries(before)) assert.deepEqual(after[key], value, `preference ${key}`);
  const status = await page.invoke('regular_status');
  assert.equal(status.available, true);
  assert.equal(status.phase, 'off');
  for (let index = 0; index < 4; index++) {
    await page.run(`document.querySelectorAll('nav button')[${index}].click()`);
    await until(`page ${index + 1}`, () => page.run('!!document.querySelector("main h1")?.innerText.trim()'));
    await sleep(700);
    await page.shot(`new-3-page-${index + 1}`);
  }

  // Closing the window leaves the manager, and so the mods, running. Starting
  // it again brings back that window. Twice, because the second close has to
  // work on a window that another process asked for.
  const manager = processes();
  assert.equal(manager.length, 1);
  // Not Process.MainWindowHandle: the manager also has an empty helper window
  // that always counts as visible.
  const visible = () => powershell(`Add-Type -Namespace Native -Name Window -MemberDefinition '
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string type, string title);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);'
    [Native.Window]::IsWindowVisible([Native.Window]::FindWindow([NullString]::Value, 'BraveModworks'))`) === 'True';
  await until('the manager window', async () => visible());
  for (let round = 1; round <= 2; round++) {
    await page.run(`document.querySelector('header button[aria-label="Close"]').click()`);
    await until(`window to hide, round ${round}`, async () => !visible());
    await sleep(1500);
    assert.deepEqual(processes(), manager, 'Closing the window ended the manager.');
    assert.equal((await page.invoke('regular_status')).available, true);
    spawn(installed, { detached: true, stdio: 'ignore' }).unref();
    await until(`window to come back, round ${round}`, async () => visible() && processes().length === 1);
  }
  await page.run(`document.querySelector('header button[aria-label="Close"]').click()`);
  await until('window to hide before quitting', async () => !visible());
  page.close();
  current = null;
  assert.ok(quit(manager[0]), 'The hidden manager does not listen to setup.');
  await until('the hidden manager to quit', async () => !running(), 30);
  console.log(`Upgraded ${previous} to ${version}, kept the preferences, opened every page and stayed on with the window closed.`);
} catch (error) {
  await current?.shot('failure').catch(() => {});
  console.error(await current?.text().catch(() => 'The window is gone.'));
  throw error;
} finally {
  stop();
}

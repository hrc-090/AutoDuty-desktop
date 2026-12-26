// Run only on a fresh hosted Windows runner. Never touch a developer's profile.
const assert = require('node:assert/strict');
const { spawn, execFileSync } = require('node:child_process');
const { once } = require('node:events');
const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const { setTimeout: delay } = require('node:timers/promises');
const { chromium } = require('playwright');
const { version } = require('../package.json');
const { identifier } = require('../../src-tauri/tauri.conf.json');

async function openApp(exe, args) {
  const socket = net.createServer().listen(0, '127.0.0.1');
  await once(socket, 'listening');
  const { port } = socket.address();
  await new Promise(resolve => socket.close(resolve));
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'autoduty-webview-'));
  const child = spawn(exe, args, {
    env: { ...process.env, WEBVIEW2_USER_DATA_FOLDER: profile,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=' + port },
    stdio: 'inherit',
  });
  let browser;
  try {
    const url = 'http://127.0.0.1:' + port;
    const deadline = Date.now() + 60000;
    for (;;) {
      assert.equal(child.exitCode, null, 'AutoDuty exited during startup');
      if (await fetch(url + '/json/version').then(r => r.ok).catch(() => false)) break;
      assert(Date.now() < deadline, 'WebView2 did not start');
      await delay(300);
    }
    browser = await chromium.connectOverCDP(url, { timeout: 20000 });
    const context = browser.contexts()[0];
    const page = context.pages()[0] || await context.waitForEvent('page', { timeout: 20000 });
    page.on('pageerror', e => console.error(e.message));
    await page.locator('#manual-date').waitFor({ timeout: 30000 });
    const config = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('config_get'));
    assert.equal(config.currentVersion, version);
    assert.equal(config.autoNotify, false);
    assert.equal(config.autoStart, false);
    assert.equal(config.registerProtocol, false);
    assert.equal(config.apiUrl, '');
    const book = await page.evaluate(() => window.__TAURI_INTERNALS__.invoke('table_get', {name: 'duty'}));
    assert(book.headers.includes('值日日期') && book.rows.length > 0);
    await page.getByText('当天没有值日安排', {exact: true}).waitFor();
    await page.getByText('设置', {exact: true}).first().click();
    await page.getByText('AutoDuty · v' + version, {exact: true}).waitFor();
    console.log('WebView2 UI, configuration, Excel and version passed for', exe);
  } finally {
    if (browser) await browser.close().catch(() => {});
    if (child.exitCode === null && !child.signalCode) {
      const closed = once(child, 'exit');
      child.kill();
      await closed;
    }
  }
}

async function main() {
  assert.equal(process.platform, 'win32');
  assert.equal(process.env.RUNNER_ENVIRONMENT, 'github-hosted');
  assert.equal(process.env.GITHUB_ACTIONS, 'true');
  for (const name of [identifier, 'AutoDuty']) {
    assert(!fs.existsSync(path.join(process.env.APPDATA, name)), 'Expected a fresh Windows profile');
  }
  const [installer, portable] = process.argv.slice(2);
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'autoduty-setup-'));
  execFileSync(installer, ['/S', '/NS', '/D=' + temp], { timeout: 180000, stdio: 'inherit' });
  const installed = path.join(temp, 'autoduty.exe');
  assert(fs.existsSync(installed), 'NSIS did not install the application');
  await openApp(installed, []);
  await openApp(portable, ['--duty-update']);
  console.log('Windows installation and portable upgrade launch passed.');
}

main().catch(error => {
  console.error(error);
  process.exitCode = 1;
});

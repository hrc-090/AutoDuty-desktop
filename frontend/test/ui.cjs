// Chromium 中运行实际 dist，模拟 Electron 桥接和网络，Excel 文件仅在临时目录中创建。
const { chromium } = require('playwright');
const path = require('node:path');
const fs = require('node:fs');
const os = require('node:os');
const { pathToFileURL } = require('node:url');
const assert = require('node:assert/strict');
const root = path.resolve(__dirname, '../../resources/app');
const fetchPath = require.resolve('node-fetch', { paths: [root] });
const sent = [];
require.cache[fetchPath] = {
  id: fetchPath,
  filename: fetchPath,
  loaded: true,
  exports: async (_, options) => {
    sent.push(options.body);
    return { ok: true };
  },
};
const core = require(root + '/duty-core');
const tables = require(root + '/tables');
const { createNotifications } = require(root + '/notifications');

async function test() {
  const browser = await chromium.launch({ args: ['--allow-file-access-from-files'] });
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'autoduty-ui-'));
  try {
    const paths = core.ensureDataFiles(dir);
    const config = new Map(
      Object.entries({
        switchHour: 18,
        theme: 'light',
        apiUrl: 'https://example.invalid',
        dutyTemplate: '',
        autoNotify: true,
      })
    );
    const notifications = createNotifications(
      config,
      () => dir,
      () => {}
    );
    core.writeDutyTable(paths.dutyPath, {
      headers: ['扫地', '值日日期', '擦窗', '备注'],
      rows: [
        ['甲组', '2026-06-01', '乙组', ''],
        ['丙组', '2026-06-02', '丁组', ''],
        ['戊组', '', '', ''],
      ],
    });
    core.writeAliasTable(paths.aliasPath, [
      { name: '张三', alias: 'zs' },
      { name: '赵四', alias: 'zs' },
    ]);
    const read = () => tables.readTable(paths, 'duty');
    const page = await browser.newPage({ viewport: { width: 760, height: 680 }, hasTouch: true });
    const errors = [];
    page.on('pageerror', (e) => errors.push(e.message));
    page.on('console', (m) => {
      if (m.type() === 'error') errors.push(m.text().slice(0, 250));
    });
    page.on('dialog', (d) => d.accept());
    page.setDefaultTimeout(7000);
    await page.exposeFunction('tableGet', (name) => tables.readTable(paths, name));
    await page.exposeFunction('tableEdit', (...args) => {
      try {
        return tables.editTable(paths, ...args);
      } catch (e) {
        return { success: false, message: e.message };
      }
    });
    await page.exposeFunction('preview', (date, tpl) => core.previewDuty(dir, 18, tpl, date));
    await page.exposeFunction('execute', (opts) => notifications.execute('手动', opts));
    await page.exposeFunction('historyGet', notifications.history);
    await page.exposeFunction('configGet', () => Object.fromEntries(config));
    await page.exposeFunction('configSet', (changes) => {
      for (const [key, value] of Object.entries(changes)) config.set(key, value);
    });
    await page.addInitScript(() => {
      let listeners = [];
      window.autoduty = {
        getConfig: window.configGet,
        setConfig: window.configSet,
        getHistory: window.historyGet,
        previewDuty: window.preview,
        getTable: window.tableGet,
        editTable: window.tableEdit,
        executeDuty: async (opts) => {
          const result = await window.execute(opts);
          window.handleResult(result);
          return result;
        },
        onDutyExternalChange: (f) => {
          listeners.push(f);
          return () => {
            listeners = listeners.filter((a) => a !== f);
          };
        },
        trigger: () => listeners.forEach((f) => f()),
        onDutyResult: (f) => (window.handleResult = f),
        getProxyList: async () => [],
        updateStatus: async () => ({}),
        onUpdateProgress: () => {},
      };
    });
    const tap = (text) => page.getByText(text, { exact: true }).first().tap();
    const screenshot = async (name) => {
      if (process.env.SHOTS)
        await page.screenshot({ path: path.join(process.env.SHOTS, name + '.png') });
    };
    const synced = () => page.locator('.editor [role="status"]').filter({ hasText: '已同步' }).waitFor();
    const third = page.getByLabel('第3行 扫地');
    await page.goto(pathToFileURL(path.join(root, 'dist/index.html')).href);
    await page.locator('#manual-date').fill('2026-06-02');
    await page.locator('.preview').filter({ hasText: '丙组' }).waitFor();
    await screenshot('home');
    await tap('发送 2026-06-02 的安排');
    await page.locator('.last-run').filter({ hasText: '发送成功' }).waitFor();
    assert.deepEqual(sent, ['扫地：丙组、擦窗：丁组']);
    await tap('值日表');
    await third.fill('新组');
    await tap('分配日期');
    await tap('确认分配');
    await synced();
    assert.deepEqual(read().rows[2], ['新组', '2026-06-02~2026-06-03', '', '']);
    await third.fill('草稿');
    await tap('发送记录');
    await page.locator('li.panel').filter({ hasText: '2026-06-02' }).waitFor();
    await screenshot('history');
    await page.getByRole('button', { name: /未发送/ }).tap();
    await page.locator('.empty').waitFor();
    await tap('值日表');
    assert.equal(await third.inputValue(), '草稿');
    await page.reload();
    await tap('值日表');
    assert.equal(await third.inputValue(), '草稿');
    const disk = read();
    disk.rows[2][0] = '外部修改';
    core.writeDutyTable(paths.dutyPath, disk);
    await page.evaluate(() => window.autoduty.trigger());
    await page.locator('.conflict').waitFor();
    assert.equal(await third.inputValue(), '草稿');
    await tap('读取本地表格');
    await synced();
    assert.equal(await third.inputValue(), '外部修改');
    await third.fill('zs');
    await tap('自动填充姓名');
    await tap('赵四');
    await third.press('Control+s');
    await synced();
    assert.equal(read().rows[2][0], '赵四');
    await page.getByLabel('第3行 值日日期').evaluate((el) => {
      const data = new DataTransfer();
      data.setData('text/plain', '2026-06-03\t新甲\n2026-06-04\t新乙');
      el.dispatchEvent(
        new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true })
      );
    });
    await tap('保存值日表');
    await synced();
    assert.deepEqual(read().rows[3], ['新乙', '2026-06-04', '', '']);
    await page.getByLabel('第4行 值日日期').fill('2026-02-30');
    await tap('分配日期');
    await tap('确认分配');
    await page.locator('[role="alert"]').filter({ hasText: '日期无效' }).waitFor();
    assert.equal(read().rows[3][1], '2026-06-04');
    await tap('取消');
    await tap('撤销未保存修改');
    await synced();
    await tap('别名表');
    await page.getByLabel('第1行 中文名').waitFor();
    await tap('设置');
    await page.locator('.ad-number').waitFor();
    await page.locator('.ad-number').fill('19');
    await page.getByText('保存设置', { exact: true }).first().click();
    await page.getByText('设置已保存', { exact: true }).waitFor();
    assert.equal(config.get('switchHour'), 19);
    await page.setViewportSize({ width: 560, height: 500 });
    await tap('值日表');
    await synced();
    await page.evaluate(() => {
      document.documentElement.className = 'theme-dark';
    });
    await screenshot('small-dark');
    await page.getByLabel('删除第4行').tap();
    await tap('保存值日表');
    await synced();
    assert.equal(read().rows.length, 3);
    assert.deepEqual(errors, []);
    console.log(
      '触屏导航、手动发送、历史筛选、续排、草稿、冲突处理、重名确认、粘贴、校验、设置、删除测试通过'
    );
  } finally {
    await browser.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
}
test().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});

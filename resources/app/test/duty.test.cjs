const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const XLSX = require('xlsx');

// 测试不会发出任何网络请求。
const sent = [];
const fetchPath = require.resolve('node-fetch');
require.cache[fetchPath] = {
  id: fetchPath,
  filename: fetchPath,
  loaded: true,
  exports: async (_, options) => {
    sent.push(options.body);
    return { ok: true };
  },
};
const core = require('../duty-core');
const dates = require('../dates');
const { editTable, readTable } = require('../tables');
const { createNotifications } = require('../notifications');
const config = new Map([
  ['apiUrl', 'https://example.invalid'],
  ['switchHour', 18],
]);
const headers = ['值日日期', '扫地'];
const weekdays = [1, 2, 3, 4, 5];
function fixture(t, rows) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'autoduty-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const paths = core.ensureDataFiles(dir);
  core.writeDutyTable(paths.dutyPath, { headers, rows });
  return { dir, paths, file: paths.dutyPath, read: () => readTable(paths, 'duty') };
}

test('相邻范围按切换小时接班，行顺序不影响选择', (t) => {
  const rows = [
    ['2026-06-01~2026-06-02', '甲'],
    ['2026-06-02~2026-06-03', '乙'],
  ];
  const { file } = fixture(t, rows);
  const at = (hour, min) =>
    core.getDutyForDate(file, dates.getTargetDate(18, new Date(2026, 5, 2, hour, min)), '{扫地}');
  for (const order of [rows, [...rows].reverse()]) {
    core.writeDutyTable(file, { headers, rows: order });
    assert.equal(at(17, 59), '甲');
    assert.equal(at(18, 0), '乙');
    assert.equal(core.getDutyForDate(file, '2026-06-01'), null);
  }
  assert.deepEqual(core.parseDateRange('2026-06-01~2026-06-03'), ['2026-06-02', '2026-06-03']);
});

test('短格式、跨年、闰日以及无效日期', () => {
  const june = new Date(2026, 5, 1);
  for (const key of ['6/1', '6.1', '2026年6月1日', '26-06-01'])
    assert.equal(core.normalizeDate(key, june), '2026-06-01');
  assert.equal(core.normalizeDate('6.1-2', june), '2026-06-01~2026-06-02');
  assert.equal(core.normalizeDate('2024/2/29'), '2024-02-29');
  for (const bad of ['2026-02-29', '2026-04-31', '2026-13-01', '6.4-6.1', '2026-06-04~2026-06-01'])
    assert.equal(core.normalizeDate(bad), '');
  assert.equal(core.normalizeDate('12.31-1.1', new Date(2026, 11, 29)), '2026-12-31~2027-01-01');
  assert.equal(core.normalizeDate('12.31-1.1', new Date(2027, 0, 1)), '2026-12-31~2027-01-01');
  assert.ok(core.isDateInRange('2027-01-01', '12.31-1.1'));
  assert.equal(core.findDateColumnIndex(['时间', '值日日期']), 1);
  assert.equal(core.findDateColumnIndex(['扫地', '值日时间']), 1);
});

test('续排与一次排完一致，跨年写明年份', (t) => {
  const first = ['2026-12-30~2026-12-31', '甲'];
  const once = fixture(t, [first, ['', '乙'], ['', '丙']]);
  const twice = fixture(t, [first, ['', '乙']]);
  core.assignDates(once.file, weekdays);
  core.assignDates(twice.file, weekdays);
  core.writeDutyTable(twice.file, { headers, rows: [...twice.read().rows, ['', '丙']] });
  core.assignDates(twice.file, weekdays);
  assert.deepEqual(twice.read().rows, once.read().rows);
  assert.equal(once.read().rows[1][0], '2026-12-31~2027-01-01');
  assert.equal(core.getDutyForDate(once.file, '2027-01-01', '{扫地}'), '乙');
});

test('Excel 1900 和 1904 日期系统，只转换日期列', (t) => {
  const { dir, file, read } = fixture(t, []);
  for (const date1904 of [false, true]) {
    const wb = XLSX.utils.book_new();
    const serial = 46174 - (date1904 ? 1462 : 0);
    const ws = XLSX.utils.aoa_to_sheet([headers, [serial + 0.5, 46174]]);
    ws.A2.z = 'yyyy-mm-dd';
    XLSX.utils.book_append_sheet(wb, ws, '表');
    wb.Workbook = { WBProps: { date1904 } };
    const from = path.join(dir, 'input.xlsx');
    XLSX.writeFile(wb, from);
    assert.ok(core.importDutyTable(from, file).success);
    assert.deepEqual(read().rows, [['2026-06-01', '46174']]);
  }
});

test('错误日期、重叠区间和外部冲突不会覆盖本地文件', (t) => {
  const { paths, file, read } = fixture(t, [['2026-06-01', '甲']]);
  const old = read();
  for (const rows of [[['2026-02-31', '甲']], [...old.rows, ['2026-05-30~2026-06-01', '乙']]]) {
    assert.throws(() => editTable(paths, 'duty', 'save', old.version, { headers, rows }), /日期/);
    assert.deepEqual(read(), old);
  }
  core.writeDutyTable(file, { headers, rows: [['2026-06-01', '外部修改']] });
  assert.ok(editTable(paths, 'duty', 'save', old.version, old).conflict);
  assert.equal(read().rows[0][1], '外部修改');
});

test('预览与手动发送共用解析器，数据改变后拦截旧预览', async (t) => {
  const { file, dir, read } = fixture(t, [
    ['2026-06-01', '甲'],
    ['2026-06-02', 'zs'],
  ]);
  const manualDate = '2026-06-02';
  const expected = core.previewDuty(dir, 18, '{值日生}', manualDate);
  assert.equal(expected.dutyText, '张三');
  const run = () => core.runDuty(dir, 18, config.get('apiUrl'), '{值日生}', { manualDate, expected });
  const before = sent.length;
  assert.equal((await run()).success, true);
  assert.equal(sent.at(-1), '张三');
  assert.equal(read().rows[1][1], 'zs');
  core.writeDutyTable(file, { headers, rows: [['2026-06-02', '新安排']] });
  assert.match((await run()).message, /已变化/);
  assert.equal(sent.length, before + 1);
});

test('简拼重名仅阻止涉及该姓名的安排，手动确认后可以发送', async (t) => {
  const { dir, paths, file } = fixture(t, [
    ['2026-06-01', '甲'],
    ['2026-06-02', 'zs、ls'],
  ]);
  core.writeAliasTable(paths.aliasPath, [
    { name: '张三', alias: 'zs' },
    { name: '赵四', alias: 'zs' },
    { name: '李四', alias: 'ls' },
  ]);
  const filled = core.fillDutyWithRealNames(file, core.loadAliases(paths.aliasPath));
  assert.equal(filled.ambiguities[0].line, 3);
  assert.deepEqual(filled.ambiguities[0].names, ['张三', '赵四']);
  const opts = { manualDate: '2026-06-02' };
  const run = () => core.runDuty(dir, 18, config.get('apiUrl'), '{值日生}', opts);
  const before = sent.length;
  assert.equal((await run()).success, false);
  assert.equal(sent.length, before);
  assert.equal(core.previewDuty(dir, 18, '{值日生}', '2026-06-01').dutyText, '甲');
  core.writeDutyTable(file, { headers, rows: [['2026-06-02', '张三、李四']] });
  assert.ok((await run()).success);
  assert.equal(sent.at(-1), '张三、李四');
});

test('最近 100 条只存结果摘要，识别重复触发与无安排', async (t) => {
  const { dir } = fixture(t, [['2026-06-01', '测试人员']]);
  const store = new Map(config);
  store.set(
    'sendHistory',
    Array.from({ length: 100 }, (_, time) => ({ time }))
  );
  const events = [];
  const { execute, history } = createNotifications(
    store,
    () => dir,
    (e) => events.push(e)
  );
  const opts = { manualDate: '2026-06-01' };
  const request = execute('手动', opts);
  assert.match((await execute('协议', opts)).message, /正在发送/);
  assert.equal((await request).success, true);
  await execute('定时', { manualDate: '2026-06-02' });
  assert.equal(history().length, 100);
  assert.equal(events.length, 2);
  assert.equal(history()[0].success, false);
  assert.equal(history()[1].source, '手动');
  assert.doesNotMatch(JSON.stringify(history()), /测试人员|example.invalid/);
});

test('修改交接星期后仍从已有安排的结束时刻接班', (t) => {
  const { file, read } = fixture(t, [
    ['2026-06-01~2026-06-02', '甲'],
    ['', '乙'],
  ]);
  core.assignDates(file, [5]);
  assert.equal(read().rows[1][0], '2026-06-02~2026-06-05');
  assert.equal(core.getDutyForDate(file, '2026-06-03', '{扫地}'), '乙');
});

test('导入旧版文本序号、普通短日期和没有日期列的名单', (t) => {
  const { dir, file, read } = fixture(t, []);
  function load(rows) {
    const wb = XLSX.utils.book_new();
    const input = path.join(dir, 'input.xlsx');
    XLSX.utils.book_append_sheet(wb, XLSX.utils.aoa_to_sheet(rows), '数据');
    XLSX.writeFile(wb, input);
    assert.ok(core.importDutyTable(input, file).success);
  }
  load([headers, ['46174', '甲'], [6.2, '乙']]);
  assert.deepEqual(read().rows, [
    ['2026-06-01', '甲'],
    ['6.2', '乙'],
  ]);
  load([['扫地'], ['甲']]);
  assert.deepEqual(read().headers, headers);
  assert.deepEqual(read().rows, [['', '甲']]);
});

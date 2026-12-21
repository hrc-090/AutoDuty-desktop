/**
 * duty-core.js - 核心业务逻辑
 * 支持按组轮转值日表，值日日期可选
 */

const XLSX = require('xlsx');
const { pinyin } = require('pinyin-pro');
const path = require('path');
const fs = require('fs');
const fetch = require('node-fetch');

const dates = require('./dates');
const {
  getTargetDate,
  formatDate,
  normalizeDate,
  parseDatePeriod,
  parseDateRange,
  isDateInRange,
  isNowInPeriod,
  bounds,
  day,
  offset,
} = dates;

// ==================== Excel 操作 ====================

/**
 * 确保数据文件存在
 */
function ensureDataFiles(dataDir) {
  const dutyPath = path.join(dataDir, '值日表.xlsx');
  const aliasPath = path.join(dataDir, 'aliases.xlsx');

  if (!fs.existsSync(dataDir)) {
    fs.mkdirSync(dataDir, { recursive: true });
  }

  if (!fs.existsSync(dutyPath)) {
    const wb = XLSX.utils.book_new();
    const data = [
      ['星期', '扫', '拖', '倒', '伞', '值日日期', '组次', '注'],
      [null, '张三', '李四', '王五', '赵六', null, '1', null],
      [null, '钱七', '孙八', '周九', '吴十', null, '2', null],
    ];
    const ws = XLSX.utils.aoa_to_sheet(data);
    ws['!cols'] = [
      { wch: 8 },
      { wch: 14 },
      { wch: 14 },
      { wch: 14 },
      { wch: 10 },
      { wch: 14 },
      { wch: 8 },
      { wch: 16 },
    ];
    XLSX.utils.book_append_sheet(wb, ws, '值日表');
    XLSX.writeFile(wb, dutyPath);
  }

  if (!fs.existsSync(aliasPath)) {
    const wb = XLSX.utils.book_new();
    const data = [
      ['中文名', '别名'],
      ['张三', 'zs'],
      ['李四', 'lisi'],
    ];
    const ws = XLSX.utils.aoa_to_sheet(data);
    XLSX.utils.book_append_sheet(wb, ws, '别名表');
    XLSX.writeFile(wb, aliasPath);
  }

  return { dutyPath, aliasPath };
}

/**
 * 读取值日表 - 返回原始结构（headers + rows）
 * 不再强制要求日期列
 */
function readDutyTable(dutyPath) {
  if (!fs.existsSync(dutyPath)) return { headers: [], rows: [] };

  const wb = XLSX.readFile(dutyPath, { cellNF: true });
  return workbookTable(wb);
}

function workbookTable(wb) {
  const sheet = wb.Sheets[wb.SheetNames[0]];
  const raw = XLSX.utils.sheet_to_json(sheet, { header: 1, defval: '' });
  if (!raw.length) return { headers: [], rows: [] };
  const headers = raw[0].map((cell) => String(cell).trim());
  const dateIndex = findDateColumnIndex(headers);
  const date1904 = !!wb.Workbook?.WBProps?.date1904;
  const origin = XLSX.utils.decode_range(sheet['!ref']).s;
  const rows = raw.slice(1).map((row, i) =>
    headers.map((_, col) => {
      const value = row[col];
      // 兼容旧版本把 Excel 序号保存为文本的表格，同时保留 6.1 这类短日期。
      if (col === dateIndex && (typeof value === 'number' || /^\d{5}(?:\.\d+)?$/.test(value))) {
        const cell = sheet[XLSX.utils.encode_cell({ r: origin.r + i + 1, c: origin.c + col })];
        if (Number(value) < 100 && !XLSX.SSF.is_date(cell?.z || 'General')) return String(value);
        const date = XLSX.SSF.parse_date_code(Number(value), { date1904 });
        if (!date) throw new Error('第 ' + (i + 2) + ' 行 Excel 日期无效');
        return [date.y, date.m, date.d].join('-').replace(/-(\d)(?=-|$)/g, '-0$1');
      }
      return cellText(value).trim();
    })
  );
  return { headers, rows };
}

function validateDates(headers, rows) {
  const index = findDateColumnIndex(headers);
  if (index < 0) return; // 允许先编辑未包含日期列的表
  const periods = [];
  rows.forEach((row, i) => {
    if (!cellText(row[index]).trim()) return;
    const span = bounds(row[index]);
    if (!span) throw new Error('第 ' + (i + 2) + ' 行日期无效，请检查日期和起止顺序');
    periods.push({ ...span, line: i + 2 });
  });
  periods.sort((a, b) => a.first.localeCompare(b.first));
  for (let i = 1; i < periods.length; i++) {
    if (periods[i].first <= periods[i - 1].last) {
      throw new Error('第 ' + periods[i - 1].line + '、' + periods[i].line + ' 行值日日期重叠');
    }
  }
}

// 先完成写入再替换，Excel 占用文件时保留原表。
function replaceWorkbook(wb, file) {
  const temp = file + '.tmp.xlsx';
  try {
    XLSX.writeFile(wb, temp);
    fs.renameSync(temp, file);
  } finally {
    fs.rmSync(temp, { force: true });
  }
}

/**
 * 写回值日表 - 接受原始结构
 */
function writeDutyTable(dutyPath, data) {
  const { headers, rows } = data;
  validateDates(headers, rows);
  const aoa = [headers, ...rows];

  const wb = XLSX.utils.book_new();
  const ws = XLSX.utils.aoa_to_sheet(aoa);
  ws['!cols'] = headers.map((_, i) => {
    // 日期列和值日日期列宽一些
    const h = headers[i] || '';
    if (h.includes('日期') || h.includes('时间')) return { wch: 26 };
    if (h === '注') return { wch: 20 };
    if (h === '组次') return { wch: 8 };
    return { wch: 14 };
  });
  XLSX.utils.book_append_sheet(wb, ws, '值日表');
  replaceWorkbook(wb, dutyPath);
}

/**
 * 查找"值日日期"列的索引
 */
function findDateColumnIndex(headers) {
  const primary = headers.indexOf('值日日期');
  if (primary >= 0) return primary;
  const date = headers.findIndex((h) => /日期/.test(h));
  return date >= 0 ? date : headers.findIndex((h) => /时间/.test(h));
}

function getActiveDuty(dutyPath, switchHour, template) {
  return getDutyForDate(dutyPath, getTargetDate(switchHour), template);
}

function isTask(header) {
  return !!header && !['星期', '组次', '注', '备注'].includes(header) && !/日期|时间/.test(header);
}

/**
 * 根据 headers 和 row 拼接值日文本
 * @param {string[]} headers - 表头
 * @param {string[]} row - 行数据
 * @param {string} [template] - 自定义模板（如「今日值日生：{姓名}」）；为空时回退自动拼接
 * 占位符规则：
 *  - {表头}：替换对应列的值（如 {姓名}、{姓名2}、{日期}、{星期}）
 *  - {值日生}：所有任务列（非日期/星期/组次/注）的值用顿号连接
 *  - 未匹配到的占位符会被清空
 */
function buildDutyText(headers, row, template) {
  if (template && String(template).trim()) {
    return renderDutyTemplate(template, headers, row);
  }

  const parts = [];
  headers.forEach((h, i) => {
    if (!isTask(h)) return;
    if (row[i]) {
      parts.push(`${h}：${row[i]}`);
    }
  });

  return parts.length > 0 ? parts.join('、') : null;
}

/**
 * 用自定义模板渲染值日文本（{表头} 占位符替换）
 */
function renderDutyTemplate(template, headers, row) {
  // {值日生}：所有任务列（人员列）的值用顿号连接
  const personParts = [];
  headers.forEach((h, i) => {
    if (!isTask(h)) return;
    const v = row[i];
    if (v != null && String(v).trim()) personParts.push(String(v).trim());
  });
  const personText = personParts.join('、');

  let out = String(template);
  const used = new Set();
  const placeholderKeys = [...String(template).matchAll(/\{([^}]+)\}/g)].map((m) => m[1]);

  for (const key of placeholderKeys) {
    if (used.has(key)) continue;
    used.add(key);

    let val = '';
    if (key === '值日生') {
      val = personText;
    } else {
      // 精确表头优先；其次去掉末尾数字后比较；再退化为包含关系
      const plain = key.replace(/\d+$/, '');
      let idx = -1;
      for (let i = 0; i < headers.length; i++) {
        if (String(headers[i] || '') === key) {
          idx = i;
          break;
        }
      }
      if (idx < 0) {
        for (let i = 0; i < headers.length; i++) {
          if (String(headers[i] || '').replace(/\d+$/, '') === plain) {
            idx = i;
            break;
          }
        }
      }
      if (idx < 0) {
        for (let i = 0; i < headers.length; i++) {
          const h = String(headers[i] || '');
          if (h && (h.includes(key) || key.includes(h))) {
            idx = i;
            break;
          }
        }
      }
      if (idx >= 0) val = cellText(row[idx]);
    }
    out = out.split(`{${key}}`).join(val);
  }

  // 清理未匹配到的占位符
  return out.replace(/\{[^}]*\}/g, '');
}

function cellText(v) {
  return v != null && v !== '' ? String(v) : '';
}

/**
 * 获取指定日期的值日信息（手动查询用）
 * 在值日日期列中查找匹配的行
 */
function getDutyForDate(dutyPath, targetDate, template) {
  const { headers, row } = selectRow(dutyPath, targetDate);
  return row ? buildDutyText(headers, row, template) : null;
}

function selectRow(dutyPath, targetDate) {
  const { headers, rows } = readDutyTable(dutyPath);
  const idx = findDateColumnIndex(headers);
  const matches = [];
  if (idx >= 0)
    rows.forEach((row, i) => {
      if (isDateInRange(targetDate, row[idx])) matches.push(i);
    });
  if (matches.length > 1)
    throw new Error('值日日期重叠，请检查第 ' + matches.map((i) => i + 2).join('、') + ' 行');
  const i = matches[0];
  return { headers, row: rows[i], line: i + 2 };
}

/**
 * 获取下一个未分配日期的行索引
 */
function getNextUnassignedRowIndex(dutyPath) {
  const { headers, rows } = readDutyTable(dutyPath);
  if (rows.length === 0) return -1;

  const dateColIdx = findDateColumnIndex(headers);
  if (dateColIdx < 0) return 0;

  for (let i = 0; i < rows.length; i++) {
    if (!rows[i][dateColIdx]) return i;
  }
  return -1; // 全部分配了
}

// 续排从已有区间的结束边界接班，首个空表从明天开始。
function assignDates(dutyPath, weekdays) {
  const { headers, rows } = readDutyTable(dutyPath);
  const dateColIdx = findDateColumnIndex(headers);
  if (dateColIdx < 0) return { assigned: 0, message: '未找到日期列' };
  validateDates(headers, rows);
  const daySet = new Set(
    (weekdays || []).map(Number).filter((n) => Number.isInteger(n) && n >= 1 && n <= 7)
  );
  if (!daySet.size) return { assigned: 0, message: '请至少选择一个值日星期' };
  const unassignedIndices = [];
  let last = '';
  rows.forEach((row, i) => {
    const span = bounds(row[dateColIdx]);
    if (!span) unassignedIndices.push(i);
    else if (span.last > last) last = span.last;
  });
  if (!unassignedIndices.length) return { assigned: 0, message: '所有行已分配日期' };
  const cur = day(last || offset(formatDate(new Date()), 1));

  // JS getDay()：0=周日…6=周六 → 统一为 1=周一…7=周日
  const toWeekday = (d) => (d.getDay() === 0 ? 7 : d.getDay());

  // 收集交接日：需要 未分配行数+1 个（第 N+1 个用于确定最后一组的结束日）
  const need = unassignedIndices.length + 1;
  // 已经排好的交接边界不能跳过，即使这次修改了所选星期。
  const handovers = last ? [cur] : [];
  const d = new Date(cur);
  if (last) d.setDate(d.getDate() + 1);
  while (handovers.length < need && d.getFullYear() - cur.getFullYear() <= 5) {
    if (daySet.has(toWeekday(d))) handovers.push(new Date(d));
    d.setDate(d.getDate() + 1);
  }
  if (handovers.length < need) {
    return { assigned: 0, message: '日期计算异常，请重试' };
  }

  unassignedIndices.forEach((row, i) => {
    rows[row][dateColIdx] = formatDate(handovers[i]) + '~' + formatDate(handovers[i + 1]);
  });

  // 写回
  writeDutyTable(dutyPath, { headers, rows });

  return {
    assigned: unassignedIndices.length,
    message: `已分配 ${unassignedIndices.length} 组的值日日期`,
  };
}

// ==================== 别名管理 ====================

/**
 * 加载别名词典
 */
function loadAliases(aliasPath) {
  const aliasDict = Object.create(null);

  if (!fs.existsSync(aliasPath)) return aliasDict;

  const wb = XLSX.readFile(aliasPath);
  const ws = wb.Sheets[wb.SheetNames[0]];
  const raw = XLSX.utils.sheet_to_json(ws, { header: 1 });

  for (let i = 1; i < raw.length; i++) {
    const row = raw[i];
    if (!row || !row[0]) continue;

    const realName = String(row[0]).trim();
    const manualAlias = row[1] ? String(row[1]).trim() : '';

    const addEntry = (key, name) => {
      const k = key.toLowerCase();
      if (!aliasDict[k]) aliasDict[k] = [];
      if (!aliasDict[k].includes(name)) aliasDict[k].push(name);
    };

    // 手动别名
    if (manualAlias) addEntry(manualAlias, realName);

    // 自动生成全拼
    const fullPinyin = pinyin(realName, { toneType: 'none', type: 'array' }).join('').toLowerCase();
    addEntry(fullPinyin, realName);

    // 自动生成简拼
    const shortPinyin = pinyin(realName, { toneType: 'none', pattern: 'first', type: 'array' })
      .join('')
      .toLowerCase();
    addEntry(shortPinyin, realName);
  }

  return aliasDict;
}

/**
 * 读取别名表原始数据
 */
function readAliasTable(aliasPath) {
  if (!fs.existsSync(aliasPath)) return [];

  const wb = XLSX.readFile(aliasPath);
  const ws = wb.Sheets[wb.SheetNames[0]];
  return XLSX.utils
    .sheet_to_json(ws, { header: 1 })
    .slice(1)
    .filter((row) => row && row[0])
    .map((row) => ({
      name: String(row[0]).trim(),
      alias: row[1] ? String(row[1]).trim() : '',
    }));
}

/**
 * 写回别名表
 */
function writeAliasTable(aliasPath, entries) {
  const data = [['中文名', '别名']];
  entries.forEach((e) => data.push([e.name, e.alias]));

  const wb = XLSX.utils.book_new();
  const ws = XLSX.utils.aoa_to_sheet(data);
  XLSX.utils.book_append_sheet(wb, ws, '别名表');
  replaceWorkbook(wb, aliasPath);
}

// 预览、手动填表和实际发送共用解析器；预览和发送不改写文件。
function resolveNames(headers, source, dict, line) {
  const ambiguities = [];
  const row = source.map((value, col) => {
    if (!isTask(headers[col]) || !value) return value;
    const parts = value.split(/[,，、\s]+/).filter(Boolean);
    let changed = false;
    const resolved = parts.map((part) => {
      const names = dict[part.toLowerCase()];
      if (!Array.isArray(names) || names.includes(part)) return part;
      if (names.length !== 1) {
        ambiguities.push({ line, col, original: part, names });
        return part;
      }
      changed = true;
      return names[0];
    });
    return changed ? resolved.join('、') : value;
  });
  return { row, ambiguities };
}

function fillDutyWithRealNames(dutyPath, dict) {
  const table = readDutyTable(dutyPath);
  const ambiguities = [];
  let changed = false;
  const rows = table.rows.map((source, i) => {
    const result = resolveNames(table.headers, source, dict, i + 2);
    ambiguities.push(...result.ambiguities);
    if (result.row.some((v, col) => v !== source[col])) changed = true;
    return result.row;
  });
  if (changed) writeDutyTable(dutyPath, { headers: table.headers, rows });
  return { changed, ambiguities };
}

function previewDuty(dataDir, switchHour, template, manualDate) {
  const targetDate = manualDate || getTargetDate(switchHour);
  const empty = { targetDate, dutyText: null };
  if (!/^\d{4}-\d{2}-\d{2}$/.test(targetDate) || normalizeDate(targetDate) !== targetDate) {
    return { ...empty, message: '目标日期无效' };
  }
  const { dutyPath, aliasPath } = ensureDataFiles(dataDir);
  const { headers, row, line } = selectRow(dutyPath, targetDate);
  if (!row) return { ...empty, message: '当天没有值日安排' };
  const resolved = resolveNames(headers, row, loadAliases(aliasPath), line);
  if (resolved.ambiguities.length) {
    return {
      ...empty,
      ambiguities: resolved.ambiguities,
      message: '第 ' + line + ' 行存在重名，请在值日表中填入全名',
    };
  }
  const dutyText = buildDutyText(headers, resolved.row, template);
  if (!dutyText?.trim()) return { ...empty, message: '发送内容为空，请检查人员和模板' };
  return { targetDate, dutyText };
}

// ==================== 通知发送 ====================

async function sendNotification(apiUrl, content) {
  if (!content) {
    return { success: false, message: '没有值日信息，跳过发送' };
  }

  try {
    const response = await fetch(apiUrl, {
      method: 'POST',
      headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
      body: content,
      timeout: 15000,
    });

    if (response.ok) {
      return { success: true, message: '发送成功' };
    } else {
      return { success: false, message: `发送失败：HTTP ${response.status}` };
    }
  } catch (err) {
    return {
      success: false,
      message:
        err.type === 'request-timeout' ? '请求超时，请检查接收端' : '发送失败，请检查网络和 API 地址',
    };
  }
}

// ==================== 一键执行 ====================

async function runDuty(dataDir, switchHour, apiUrl, template, options = {}) {
  const preview = previewDuty(dataDir, switchHour, template, options.manualDate);
  const { targetDate, dutyText } = preview;
  if (!dutyText) return { ...preview, success: false };
  if (
    options.expected &&
    (options.expected.targetDate !== targetDate || options.expected.dutyText !== dutyText)
  ) {
    return { success: false, targetDate, message: '安排已变化，请核对新预览后再次发送' };
  }
  if (!apiUrl) return { success: false, targetDate, message: '请先在设置中填写 API 地址' };
  return { ...(await sendNotification(apiUrl, dutyText)), targetDate, dutyText };
}

function importDutyTable(srcPath, destPath) {
  const table = workbookTable(XLSX.readFile(srcPath, { cellNF: true }));
  if (!table.rows.length) return { success: false, message: '文件为空或没有数据行' };
  if (findDateColumnIndex(table.headers) < 0) {
    table.headers.unshift('值日日期');
    table.rows.forEach((row) => row.unshift(''));
  }
  writeDutyTable(destPath, table);
  return { success: true, message: '导入成功，共 ' + table.rows.length + ' 条记录' };
}

/**
 * 从外部 xlsx 导入别名表
 */
function importAliasTable(srcPath, destPath) {
  if (!fs.existsSync(srcPath)) {
    return { success: false, message: '源文件不存在' };
  }

  const wb = XLSX.readFile(srcPath);
  const ws = wb.Sheets[wb.SheetNames[0]];
  const raw = XLSX.utils.sheet_to_json(ws, { header: 1 });

  if (raw.length < 2) {
    return { success: false, message: '文件为空或没有数据行' };
  }

  const newWb = XLSX.utils.book_new();
  const newWs = XLSX.utils.aoa_to_sheet(raw);
  XLSX.utils.book_append_sheet(newWb, newWs, '别名表');
  replaceWorkbook(newWb, destPath);

  const rowCount = raw.length - 1;
  return { success: true, message: `导入成功，共 ${rowCount} 条记录` };
}

module.exports = {
  getTargetDate,
  formatDate,
  normalizeDate,
  parseDatePeriod,
  parseDateRange,
  isDateInRange,
  isNowInPeriod,
  ensureDataFiles,
  readDutyTable,
  writeDutyTable,
  findDateColumnIndex,
  getActiveDuty,
  buildDutyText,
  getDutyForDate,
  getNextUnassignedRowIndex,
  assignDates,
  getAllDates: () => [],
  loadAliases,
  readAliasTable,
  writeAliasTable,
  fillDutyWithRealNames,
  sendNotification,
  previewDuty,
  runDuty,
  importDutyTable,
  importAliasTable,
};

const fs = require('fs');
const core = require('./duty-core');

function fileVersion(file) {
  const stat = fs.statSync(file, { bigint: true });
  return [stat.ino, stat.mtimeNs, stat.size].join('-');
}

function readTable(paths, name) {
  if (name === 'alias') {
    const rows = core.readAliasTable(paths.aliasPath).map((e) => [e.name, e.alias]);
    return { headers: ['中文名', '别名'], rows, version: fileVersion(paths.aliasPath) };
  }
  const { headers, rows } = core.readDutyTable(paths.dutyPath);
  return {
    headers,
    rows,
    dateIndex: core.findDateColumnIndex(headers),
    version: fileVersion(paths.dutyPath),
  };
}

// 读取版本后到写回之间无异步等待。导入对话框关闭后也重新校验。
function editTable(paths, name, action, version, data = {}) {
  const { dutyPath, aliasPath } = paths;
  const alias = name === 'alias';
  const file = alias ? aliasPath : dutyPath;
  if (fileVersion(file) !== version) {
    return { success: false, conflict: true, message: '本地表格已更改，请先核对两个版本' };
  }
  let result;
  if (action === 'save') {
    if (alias) {
      const entries = data.rows
        .map(([name, value], i) => {
          if (!name.trim() && value.trim()) throw new Error('第 ' + (i + 2) + ' 行缺少中文名');
          return { name: name.trim(), alias: value.trim() };
        })
        .filter((e) => e.name);
      core.writeAliasTable(file, entries);
    } else {
      core.writeDutyTable(file, data);
    }
    result = { success: true, message: '表格已保存' };
  } else if (action === 'import') {
    result = alias ? core.importAliasTable(data.file, file) : core.importDutyTable(data.file, file);
  } else if (!alias && action === 'assign') {
    const assigned = core.assignDates(file, data.weekdays);
    result = { success: assigned.assigned > 0, ...assigned };
  } else if (!alias && action === 'fill') {
    const fill = core.fillDutyWithRealNames(file, core.loadAliases(aliasPath));
    result = { success: true, message: fill.changed ? '已填充姓名' : '没有可自动替换的姓名', ...fill };
  } else {
    throw new Error('未知表格操作');
  }
  return { ...result, version: fileVersion(file) };
}
module.exports = { readTable, editTable };

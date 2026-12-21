// 日期键使用本地日历。交接日 S 到 E 覆盖的目标日期为 (S, E]，
// 即从 S 当天的切换时刻开始，到 E 当天的切换时刻结束。
const pad = (n) => String(n).padStart(2, '0');
function formatDate(d) {
  return [d.getFullYear(), pad(d.getMonth() + 1), pad(d.getDate())].join('-');
}
function day(key) {
  const [y, m, d] = key.split('-').map(Number);
  return new Date(y, m - 1, d);
}
function offset(key, days) {
  const date = day(key);
  date.setDate(date.getDate() + days);
  return formatDate(date);
}
function getTargetDate(switchHour, now = new Date()) {
  return offset(formatDate(now), now.getHours() >= switchHour ? 1 : 0);
}
function key(y, m, d) {
  if (y < 1000 || y > 9999) return '';
  const date = new Date(y, m - 1, d);
  return date.getMonth() + 1 === m && date.getDate() === d ? formatDate(date) : '';
}
function parts(text) {
  const match = text.match(/^(?:(\d{4}|\d{2})[-/.年])?(\d{1,2})[-/.月](\d{1,2})日?$/);
  if (!match) return null;
  const [, y, m, d] = match;
  return { y: y ? Number(y.length === 2 ? '20' + y : y) : null, m: +m, d: +d };
}
function normalizeDate(value, reference = new Date()) {
  const text = String(value ?? '')
    .trim()
    .replace(/\s+/g, '');
  if (!text) return '';
  const pair = text.split(/[~～至—]/);
  if (pair.length > 2) return '';
  if (pair.length === 1) {
    const range =
      text.match(/^((?:\d{4}[-/.])?\d{1,2}[./]\d{1,2})-((?:(?:\d{4}[-/.])?\d{1,2}[./])?\d{1,2})$/) ||
      text.match(/^(\d{4}-\d{1,2}-\d{1,2})-(\d{4}-\d{1,2}-\d{1,2})$/);
    if (range) pair.splice(0, 1, range[1], range[2]);
  }
  const a = parts(pair[0]);
  if (!a) return '';
  let year = a.y ?? reference.getFullYear();
  if (pair.length === 1) return key(year, a.m, a.d);
  const b = /^\d{1,2}$/.test(pair[1]) ? { m: a.m, d: +pair[1] } : parts(pair[1]);
  if (!b) return '';
  const rollover = b.m < a.m;
  // 兼容旧表 12.31-1.1，元旦后读取时应从上一年开始。
  if (!a.y && b.y) year = b.y - Number(rollover);
  else if (!a.y && rollover && reference.getMonth() + 1 <= b.m) year--;
  const start = key(year, a.m, a.d);
  const end = key(b.y ?? year + Number(rollover), b.m, b.d);
  return start && end && end > start ? start + '~' + end : '';
}
function bounds(value, reference) {
  const normalized = normalizeDate(value, reference);
  if (!normalized) return null;
  const [start, end] = normalized.split('~');
  return { first: end ? offset(start, 1) : start, last: end || start };
}
function parseDateRange(value, reference) {
  const span = bounds(value, reference);
  if (!span) return [];
  const dates = [];
  for (let k = span.first; k <= span.last; k = offset(k, 1)) {
    dates.push(k);
    if (k === span.last) break;
  }
  return dates;
}
function isDateInRange(target, value) {
  const span = bounds(value, day(target));
  return !!span && target >= span.first && target <= span.last;
}
function parseDatePeriod(value, switchHour) {
  const span = bounds(value);
  if (!span) return null;
  const start = day(offset(span.first, -1));
  const end = day(span.last);
  start.setHours(switchHour, 0, 0, 0);
  end.setHours(switchHour, 0, 0, 0);
  return { start, end };
}
function isNowInPeriod(value, switchHour) {
  return isDateInRange(getTargetDate(switchHour), value);
}
module.exports = {
  formatDate,
  day,
  offset,
  getTargetDate,
  normalizeDate,
  bounds,
  parseDatePeriod,
  parseDateRange,
  isDateInRange,
  isNowInPeriod,
};

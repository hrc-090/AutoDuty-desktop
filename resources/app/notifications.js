const core = require('./duty-core');

// 仅保存结果摘要，不将学生名单、模板或 API 地址写入历史。
function createNotifications(store, getDataDir, notify) {
  const history = () => store.get('sendHistory') ?? [];
  const inFlight = new Set();

  async function execute(source, options = {}) {
    const switchHour = store.get('switchHour', 18);
    const targetDate = options.manualDate || core.getTargetDate(switchHour);
    if (inFlight.has(targetDate)) {
      return { success: false, targetDate, message: '该日期正在发送，请稍候' };
    }
    inFlight.add(targetDate);
    let result;
    try {
      const template = options.template ?? store.get('dutyTemplate', '');
      result = await core.runDuty(getDataDir(), switchHour, store.get('apiUrl'), template, options);
    } catch (error) {
      result = {
        success: false,
        targetDate,
        message: error.message.startsWith('值日日期重叠')
          ? error.message
          : '无法读取表格，请检查文件和日期',
      };
    } finally {
      inFlight.delete(targetDate);
    }
    const entry = {
      time: Date.now(),
      source,
      targetDate: result.targetDate,
      success: result.success,
      message: result.message,
    };
    try {
      store.set('sendHistory', [entry, ...history()].slice(0, 100));
    } catch {
      entry.message += '（记录未保存）';
    }
    notify(entry);
    return entry;
  }
  return { execute, history };
}
module.exports = { createNotifications };

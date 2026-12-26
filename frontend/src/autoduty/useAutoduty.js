import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

// Pages unsubscribe synchronously, sometimes before Tauri finishes registering the listener.
function subscribe(event, callback) {
  let active = true;
  const subscription = listen(event, ({ payload }) => {
    if (active) callback(payload);
  }).catch((error) => console.error('无法订阅 ' + event, error));
  return () => {
    active = false;
    subscription.then((off) => off?.()).catch((error) => console.error('无法取消订阅 ' + event, error));
  };
}

function createTauriApi() {
  // Keep template keystrokes and settings patches in order across IPC worker threads.
  let pending = Promise.resolve();
  return {
    runtime: 'tauri',
    getConfig: () => pending.then(() => invoke('config_get')),
    setConfig(patch) {
      const result = pending.then(() => invoke('config_set', { patch }));
      pending = result.catch(() => {});
      return result;
    },
    previewDuty: (manualDate, template) =>
      invoke('duty_preview', { manualDate: manualDate || null, template: template ?? null }),
    executeDuty: (options) => invoke('duty_execute', { options }),
    getHistory: () => invoke('duty_history'),
    getTable: (name) => invoke('table_get', { name }),
    editTable: (name, action, version, data = {}) =>
      invoke('table_edit', { request: { name, action, version, data } }),
    openLocalTable: (name) => invoke('table_open_local', { name }),
    onDutyResult: (callback) => subscribe('duty:result', callback),
    onDutyExternalChange: (callback) => subscribe('duty:externalChange', callback),
    onUpdateAvailable: (callback) => subscribe('update:available', callback),
    checkUpdate: () => invoke('update_check'),
    installUpdate: (version) => invoke('update_install', { version }),
    openReleases: () => invoke('open_releases'),
  };
}

export const autodutyApi = globalThis.window?.autoduty ?? (isTauri() ? createTauriApi() : null);

export function useAutoduty() {
  return autodutyApi;
}

/**
 * preload.js - 安全桥接
 */

const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('autoduty', {
  // 配置
  getConfig: () => ipcRenderer.invoke('config:get'),
  setConfig: (config) => ipcRenderer.invoke('config:set', config),

  executeDuty: (options) => ipcRenderer.invoke('duty:execute', options),
  previewDuty: (date, template) => ipcRenderer.invoke('duty:preview', date, template),
  getHistory: () => ipcRenderer.invoke('duty:history'),
  getTable: (name) => ipcRenderer.invoke('table:get', name),
  editTable: (name, action, version, data) => ipcRenderer.invoke('table:edit', name, action, version, data),

  // 软件更新
  checkUpdate: (manual) => ipcRenderer.invoke('update:check', manual),
  downloadUpdate: (url) => ipcRenderer.invoke('update:download', url),
  installUpdate: (dest) => ipcRenderer.invoke('update:install', dest),
  updateStatus: () => ipcRenderer.invoke('update:status'),
  getProxyList: () => ipcRenderer.invoke('update:proxyList'),
  testProxySpeed: (url) => ipcRenderer.invoke('update:testSpeed', url),
  cancelDownload: () => ipcRenderer.invoke('update:cancel'),

  // 窗口控制
  minimize: () => ipcRenderer.invoke('window:minimize'),
  close: () => ipcRenderer.invoke('window:close'),

  // 本地打开表格文件（系统默认程序），name: 'duty' | 'alias'
  openLocalTable: (name) => ipcRenderer.invoke('table:openLocal', name),

  // 事件监听
  onDutyResult: (callback) => {
    ipcRenderer.on('duty:result', (_, result) => callback(result));
  },
  onDutyExternalChange: (callback) => {
    const listener = () => callback();
    ipcRenderer.on('duty:externalChange', listener);
    return () => ipcRenderer.removeListener('duty:externalChange', listener);
  },
  onUpdateAvailable: (callback) => {
    ipcRenderer.on('update:available', (_, info) => callback(info));
  },
  onUpdateProgress: (callback) => {
    const listener = (_, info) => callback(info);
    ipcRenderer.on('update:progress', listener);
    return () => ipcRenderer.removeListener('update:progress', listener);
  },
});
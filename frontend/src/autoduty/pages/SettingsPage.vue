<template>
  <ScrollViewer class="ad-scroll" VerticalScrollBarVisibility="Auto" VerticalScrollMode="Auto">
    <div class="ad-page">
      <TextBlock class="ad-page-title" Text="设置" FontSize="24" FontWeight="600" />

      <div class="ad-card">
        <TextBlock class="ad-section-title" Text="通知设置" FontSize="16" FontWeight="600" />

        <div class="ad-field">
          <TextBox Header="API 地址" PlaceholderText="http://localhost:36000/duty" v-model:Text="settings.apiUrl" />
          <TextBlock class="ad-hint" Text="接收值日通知的 API 端点" FontSize="12" />
        </div>

        <div class="ad-field">
          <TextBlock class="ad-label" Text="切换时间（小时）" FontSize="14" />
          <input type="number" class="ad-input ad-number" v-model.number="settings.switchHour" min="0" max="23" />
          <TextBlock class="ad-hint" Text="超过此时间后自动读取次日安排" FontSize="12" />
        </div>

        <ToggleSwitch Header="定时自动发送通知" :IsOn="settings.autoNotify" @update:IsOn="settings.autoNotify = $event" />
      </div>

      <div class="ad-card">
        <TextBlock class="ad-section-title" Text="系统设置" FontSize="16" FontWeight="600" />

        <ToggleSwitch Header="开机自启动" :IsOn="settings.autoStart" @update:IsOn="settings.autoStart = $event" />
        <ToggleSwitch Header="启动时隐藏主界面" :IsOn="settings.startHidden" @update:IsOn="settings.startHidden = $event" />
        <ToggleSwitch v-if="supportsProtocol" Header="注册 duty:// URL 协议" :IsOn="settings.registerProtocol" @update:IsOn="settings.registerProtocol = $event" />

        <div class="ad-field">
          <TextBlock class="ad-label" Text="外观主题" FontSize="14" />
          <select class="ad-input ad-select" :value="settings.theme" @change="onThemeChange">
            <option value="system">跟随系统</option>
            <option value="light">浅色</option>
            <option value="dark">深色</option>
          </select>
        </div>
      </div>

      <div class="ad-card">
        <TextBlock class="ad-section-title" Text="软件更新" FontSize="16" FontWeight="600" />

        <template v-if="rust">
          <TextBlock class="ad-version" :Text="'AutoDuty Preview · v' + currentVersion" FontSize="14" />
          <template v-if="signedUpdates">
            <ToggleSwitch Header="启动时自动检查更新" :IsOn="settings.autoUpdate" @update:IsOn="settings.autoUpdate = $event" />
            <TextBlock class="ad-hint" Text="仅安装通过签名验证的 Windows 更新。" FontSize="12" />
            <TextBlock v-if="updateResult" class="ad-update-result" :Text="updateResult" FontSize="14" :MaxLines="6" />
            <div class="ad-row">
              <Button Content="检查更新" :IsEnabled="!updating" @Click="checkSignedUpdate" />
              <Button v-if="newVersion" Style="AccentButtonStyle" Content="下载并安装" :IsEnabled="!updating" @Click="installSignedUpdate" />
            </div>
          </template>
          <template v-else>
            <TextBlock class="ad-hint" Text="此试用版尚未配置自动更新，可在 GitHub 查看已发布的版本。" FontSize="12" />
            <div class="ad-row">
              <Button Content="查看 GitHub 发布页" @Click="openReleases" />
            </div>
          </template>
        </template>
        <template v-else>
        <TextBlock class="ad-hint" Text="更新源：GitHub Releases（hrc-090/AutoDuty-desktop）" FontSize="12" />

        <ToggleSwitch Header="启动时自动检查更新" :IsOn="settings.autoUpdate" @update:IsOn="settings.autoUpdate = $event" />

        <div class="ad-field">
          <TextBlock class="ad-label" Text="GitHub 加速节点" FontSize="14" />
          <select class="ad-input ad-select" v-model="settings.updateProxy">
            <option value="">自动测速（下载时自动选择最快节点）</option>
            <option v-for="n in sortedOptions" :key="n.url" :value="n.url">{{ nodeOptionLabel(n) }}</option>
          </select>
          <TextBlock class="ad-hint" Text="加速节点来自 github-proxy 镜像列表，用于加速更新包下载" FontSize="12" />
          <div class="ad-row">
            <Button Style="DefaultButtonStyle" Content="节点测速" @Click="onTestSpeed" :IsEnabled="!speedTesting" />
          </div>
          <TextBlock v-if="speedTesting" class="ad-hint" Text="正在测延迟，最多约 5 秒…" FontSize="12" />
          <div v-else-if="speedResults.length" class="ad-speed-list">
            <div v-for="(r, i) in speedResults" :key="r.url || 'direct'" class="ad-speed-item">
              <span class="ad-speed-rank">{{ i + 1 }}</span>
              <span class="ad-speed-name">{{ r.label }}</span>
              <span class="ad-speed-value" :class="r.ok ? 'is-ok' : 'is-bad'">
                {{ r.ok ? r.ms + ' ms' : '不可用' }}
              </span>
            </div>
          </div>
        </div>

        <TextBlock class="ad-label" Text="当前版本" FontSize="14" />
        <TextBlock class="ad-version" :Text="currentVersion" FontSize="14" />

        <TextBlock class="ad-update-result" :Text="updateResult" FontSize="14" :MaxLines="6" />

        <div class="ad-row">
          <Button Style="DefaultButtonStyle" Content="检查更新" @Click="onCheckUpdate" />
          <Button v-if="updateUrl && downloadState !== 'done'" Style="AccentButtonStyle" Content="下载更新" @Click="onDownloadUpdate" />
          <Button v-if="downloadState === 'done'" Style="AccentButtonStyle" Content="立即安装" @Click="onInstallUpdate" />
        </div>

        <div v-if="downloadState === 'downloading'" class="ad-download">
          <ProgressBar :Value="downloadProgress" Maximum="100" MinHeight="4" />
          <TextBlock class="ad-hint" :Text="`正在下载更新包… ${downloadProgress}%`" FontSize="12" />
          <div class="ad-row">
            <Button Style="DefaultButtonStyle" Content="取消下载" @Click="onCancelDownload" />
          </div>
        </div>
        </template>
      </div>

      <Button Style="AccentButtonStyle" Content="保存设置" :IsEnabled="loaded && !saving" @Click="onSave" />
    </div>
  </ScrollViewer>
</template>

<script setup>
import { ScrollViewer, TextBlock, Button, ProgressBar, ToggleSwitch, TextBox } from 'winuionweb';
import { ref, reactive, computed, onMounted, onBeforeUnmount } from 'vue';
import { useAutoduty } from '../useAutoduty';
import { showToast } from '../toast';
import { applyTheme } from '../theme';

const api = useAutoduty();
const rust = api?.runtime === 'tauri';
const loaded = ref(false);
const saving = ref(false);
const supportsProtocol = ref(!rust);
const signedUpdates = ref(false);
const updating = ref(false);
const newVersion = ref('');
const report = (error) => showToast(error?.message || String(error));
const settings = reactive({
  apiUrl: '',
  switchHour: 18,
  autoNotify: true,
  autoStart: false,
  startHidden: false,
  registerProtocol: true,
  autoUpdate: true,
  updateProxy: '',
  theme: 'system',
});
const currentVersion = ref('-');
const updateResult = ref('');
const updateUrl = ref('');
const downloadState = ref('idle'); // idle | downloading | done | error
const downloadProgress = ref(0);
const downloadedPath = ref('');
const proxyNodes = ref([]);
const speedResults = ref([]);
const speedTesting = ref(false);
// 测速结果标注：下拉框选项实时显示节点耗时（key：'direct' 或节点 url）
const speedOf = ref({});

// 测速后下拉框按延迟排序：可用节点在前（ms 升序），未测速保持原顺序，不可用排最后
const sortedOptions = computed(() => {
  const opts = [
    { url: 'direct', label: '直连（不使用加速）' },
    ...proxyNodes.value.map((n) => ({ url: n.url, label: n.label })),
  ];
  const scored = opts.map((o, idx) => {
    const r = speedOf.value[o.url];
    let grp;
    if (!r) grp = 1; // 未测速
    else if (r.ok) grp = 0; // 可用
    else grp = 2; // 不可用
    return { ...o, grp, ms: r && r.ok ? r.ms : Infinity, idx };
  });
  scored.sort((a, b) => {
    if (a.grp !== b.grp) return a.grp - b.grp;
    if (a.grp === 0) return a.ms - b.ms;
    return a.idx - b.idx;
  });
  return scored;
});

// 节点下拉框选项文本：测速完成后附加耗时（ms）/ 不可用标记
function nodeOptionLabel(n) {
  const r = speedOf.value[n.url];
  if (!r) return n.label;
  return r.ok ? `${n.label}（${r.ms} ms）` : `${n.label}（不可用）`;
}

async function loadSettings() {
  if (!api) return;
  const config = await api.getConfig();
  if (!config) return;
  settings.apiUrl = config.apiUrl || '';
  settings.switchHour = config.switchHour;
  settings.autoNotify = config.autoNotify;
  settings.autoStart = config.autoStart;
  settings.startHidden = config.startHidden;
  settings.registerProtocol = config.registerProtocol;
  settings.autoUpdate = config.autoUpdate;
  settings.updateProxy = config.updateProxy || '';
  settings.theme = config.theme || 'system';
  currentVersion.value = config.currentVersion || '-';
  supportsProtocol.value = !rust || !!config.supportsProtocol;
  signedUpdates.value = !!config.signedUpdates;
  loaded.value = true;
}

async function loadProxyList() {
  if (!api) return;
  try {
    const list = await api.getProxyList();
    proxyNodes.value = Array.isArray(list) ? list : [];
  } catch (e) {
    proxyNodes.value = [];
  }
}

async function onSave() {
  if (!api) return;
  if (!Number.isInteger(settings.switchHour) || settings.switchHour < 0 || settings.switchHour > 23) {
    showToast('请输入 0 到 23 之间的整点小时');
    return;
  }
  saving.value = true;
  try {
    await api.setConfig({
      apiUrl: settings.apiUrl.trim(),
      switchHour: settings.switchHour,
      autoNotify: settings.autoNotify,
      autoStart: settings.autoStart,
      startHidden: settings.startHidden,
      ...(supportsProtocol.value ? { registerProtocol: settings.registerProtocol } : {}),
      ...(!rust || signedUpdates.value ? { autoUpdate: settings.autoUpdate } : {}),
      ...(!rust ? { updateProxy: settings.updateProxy } : {}),
      theme: settings.theme,
    });
    applyTheme(settings.theme);
    showToast('设置已保存');
  } catch (error) {
    report(error);
  } finally {
    saving.value = false;
  }
}

// 主题切换即时生效并立即持久化（无需再点「保存设置」，重启后保持）
async function onThemeChange(e) {
  const previous = settings.theme;
  const v = e.target.value;
  settings.theme = v;
  if (!v) return;
  applyTheme(v);
  try {
    await api?.setConfig({ theme: v });
  } catch (error) {
    if (settings.theme === v) {
      settings.theme = previous;
      applyTheme(previous);
    }
    report(error);
  }
}

async function openReleases() {
  await api.openReleases().catch(report);
}

async function checkSignedUpdate() {
  if (updating.value) return;
  updating.value = true;
  newVersion.value = '';
  updateResult.value = '正在检查更新…';
  try {
    const info = await api.checkUpdate();
    newVersion.value = info.hasUpdate ? info.latest : '';
    renderUpdateResult(info);
  } catch (error) {
    updateResult.value = error?.message || String(error);
  } finally {
    updating.value = false;
  }
}

async function installSignedUpdate() {
  if (updating.value || !newVersion.value) return;
  updating.value = true;
  updateResult.value = '正在下载并验证安装包…';
  try {
    await api.installUpdate(newVersion.value);
    updateResult.value = '正在安装更新…';
  } catch (error) {
    updateResult.value = error?.message || String(error);
  } finally {
    updating.value = false;
  }
}

async function onCheckUpdate() {
  if (!api) return;
  const r = await api.checkUpdate(true);
  renderUpdateResult(r);
}

async function onDownloadUpdate() {
  if (!api || !updateUrl.value) return;
  downloadState.value = 'downloading';
  downloadProgress.value = 0;
  const res = await api.downloadUpdate(updateUrl.value);
  if (res?.success) {
    downloadState.value = 'done';
    downloadedPath.value = res.path;
    showToast(`更新包已下载：${res.path}`);
  } else {
    downloadState.value = 'error';
    showToast(res?.message || '下载失败');
  }
}

async function onCancelDownload() {
  if (!api) return;
  const r = await api.cancelDownload();
  showToast(r?.success ? '正在取消下载…' : (r?.message || '取消失败'));
}

async function onTestSpeed() {
  if (!api) return;
  speedTesting.value = true;
  speedResults.value = [];
  speedOf.value = {};
  try {
    const res = await api.testProxySpeed(updateUrl.value || '');
    const arr = Array.isArray(res) ? res : [];
    speedResults.value = arr;
    // 供下拉框标注：直连结果映射到 select 的 'direct' 值，其余按节点 url 对应
    const map = {};
    arr.forEach((r) => { map[r.url === '' ? 'direct' : r.url] = r; });
    speedOf.value = map;
  } catch (e) {
    console.error('[testSpeed]', e, e?.stack);
    speedResults.value = [];
    showToast('测速失败：' + (e?.message || e));
  } finally {
    speedTesting.value = false;
  }
}

async function onInstallUpdate() {
  if (!api || !downloadedPath.value) return;
  const res = await api.installUpdate(downloadedPath.value);
  showToast(res?.message || (res?.success ? '正在启动安装…' : '启动安装失败'));
}

function onUpdateProgress(info) {
  if (info && typeof info.percent === 'number' && info.percent >= 0) {
    downloadProgress.value = info.percent;
  }
}

function renderUpdateResult(r) {
  updateUrl.value = '';
  downloadState.value = 'idle';
  downloadProgress.value = 0;
  downloadedPath.value = '';
  if (!r) {
    updateResult.value = '';
    return;
  }
  if (r.error) {
    updateResult.value = r.error;
    return;
  }
  if (r.hasUpdate && r.latest) {
    let text = `发现新版本 v${r.latest}（当前 v${r.current}）`;
    if (r.note) text += `\n${r.note}`;
    updateResult.value = text;
    if (r.url) updateUrl.value = r.url;
  } else if (r.latest) {
    updateResult.value = `已是最新版本 v${r.latest}`;
  } else {
    updateResult.value = '暂无可用更新';
  }
}

let unsubscribe;
onMounted(() => {
  loadSettings().catch(report);
  if (!rust) loadProxyList();
  unsubscribe = api?.onUpdateProgress?.(onUpdateProgress);
});
onBeforeUnmount(() => unsubscribe?.());
</script>

<style scoped>
.ad-scroll {
  height: 100%;
}

.ad-page {
  display: flex;
  flex-direction: column;
  gap: 16px;
  padding: 24px 32px 40px;
  max-width: 760px;
}

.ad-page-title {
  color: var(--text-primary);
}

.ad-card {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 16px;
  border-radius: var(--ControlCornerRadius, 4px);
  background: var(--card-bg);
  border: 1px solid var(--card-stroke);
}

.ad-section-title {
  color: var(--text-primary);
}

.ad-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.ad-label {
  color: var(--text-secondary);
}

.ad-hint {
  color: var(--text-tertiary);
}

.ad-version {
  color: var(--text-primary);
  font-variant-numeric: tabular-nums;
}

.ad-update-result {
  color: var(--accent-base);
  white-space: pre-wrap;
}

.ad-input {
  height: 32px;
  padding: 0 8px;
  border: 1px solid var(--control-stroke-color-default);
  border-radius: var(--ControlCornerRadius, 4px);
  background: var(--control-color-fill-input);
  color: var(--text-primary);
  font: inherit;
  outline: none;
}

.ad-input:focus {
  border-color: var(--accent-base);
}

.ad-select {
  max-width: 420px;
  height: 38px;
  cursor: pointer;
}

.ad-speed-list {
  display: flex;
  flex-direction: column;
  max-height: 220px;
  overflow-y: auto;
  border: 1px solid var(--card-stroke);
  border-radius: var(--ControlCornerRadius, 4px);
  background: var(--card-bg-secondary);
}

.ad-speed-item {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 10px;
  border-bottom: 1px solid var(--card-stroke);
  font-size: 13px;
}

.ad-speed-item:last-child {
  border-bottom: none;
}

.ad-speed-rank {
  width: 22px;
  color: var(--text-tertiary);
  font-variant-numeric: tabular-nums;
}

.ad-speed-name {
  flex: 1;
  color: var(--text-primary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.ad-speed-value {
  color: var(--text-secondary);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.ad-speed-value.is-ok {
  color: var(--accent-base);
}

.ad-speed-value.is-bad {
  color: var(--text-disabled);
}

.ad-number {
  width: 140px;
}

.ad-row {
  display: flex;
  gap: 8px;
}

.ad-download {
  display: flex;
  flex-direction: column;
  gap: 6px;
}
</style>

<style>
/* ===== 深色主题下拉框适配 =====
   独立非 scoped 块：scoped + :global(html.theme-dark) 前缀规则在构建压缩时
   会被错误合并丢失选择器（同 TouchTable.vue 教训），深色覆盖必须写在此处 */
html.theme-dark .ad-select {
  background-color: #2e2e2e;
  color: #e8e8e8;
  border-color: #3a3a3a;
}

html.theme-dark .ad-select option {
  background-color: #2e2e2e;
  color: #e8e8e8;
}
</style>
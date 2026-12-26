<template>
  <div class="ad-shell">
    <TitleBar
      v-if="api?.runtime !== 'tauri'"
      Title="AutoDuty"
      Subtitle="值日提醒"
      PreferredHeightOption="Tall"
      :IconSource="{ Glyph: '\uE816' }"
    >
    </TitleBar>

    <NavigationView
      v-model:SelectedItem="selectedNav"
      :MenuItems="navMenuItems"
      :IsSettingsVisible="false"
      :IsPaneToggleButtonVisible="false"
      PaneTitle="AutoDuty"
      PaneDisplayMode="Left"
      :OpenPaneLength="170"
      IsBackButtonVisible="Collapsed"
    >
      <main class="ad-content">
        <component :is="currentComponent" />
      </main>
    </NavigationView>

    <Teleport to="body">
      <Transition name="ad-toast">
        <div v-if="toastState.visible" class="ad-toast" role="status">{{ toastState.text }}</div>
      </Transition>
    </Teleport>
  </div>
</template>

<script setup>
import { TitleBar, NavigationView } from 'winuionweb';
import { ref, computed, onMounted } from 'vue';
import DutyHomePage from './pages/DutyHomePage.vue';
import DutyTablePage from './pages/DutyTablePage.vue';
import AliasTablePage from './pages/AliasTablePage.vue';
import HistoryPage from './pages/HistoryPage.vue';
import SettingsPage from './pages/SettingsPage.vue';
import { autodutyApi as api } from './useAutoduty';
import { toastState, showToast } from './toast';
import { homeState } from './state';

const navMenuItems = [
  { Tag: 'home', Icon: '\uE80F', Content: '首页' },
  { Tag: 'duty', Icon: '\uE8FD', Content: '值日表' },
  { Tag: 'alias', Icon: '\uE8D2', Content: '别名表' },
  { Tag: 'history', Icon: '\uE81C', Content: '发送记录' },
  // Tag 不能用 'settings'：组件 resolveSelectedValue 会把 Tag==='settings' 的对象
  // 直接解析为内置设置项（字符串 'settings'），导致受控选中链路拿不到 nvi-N 值，
  // itemRefs 查找失败、蓝条指示器不移动。改用非保留值 'prefs'。
  { Tag: 'prefs', Icon: '\uE713', Content: '设置' },
];

const pages = {
  home: DutyHomePage,
  duty: DutyTablePage,
  alias: AliasTablePage,
  history: HistoryPage,
  prefs: SettingsPage,
};

const selectedNav = ref(navMenuItems[0]);
const currentComponent = computed(() => pages[selectedNav.value?.Tag] || pages.home);

onMounted(() => {
  // 统一监听一次值日执行结果，写入共享状态 + Toast
  if (api && typeof api.onDutyResult === 'function') {
    api.onDutyResult((result) => {
      const msg = result?.success ? `✅ ${result.message}` : `❌ ${result?.message ?? '执行失败'}`;
      homeState.tick += 1;
      showToast(result.targetDate + ' · ' + msg, 4000);
    });
  }
  if (api && typeof api.onUpdateAvailable === 'function') {
    api.onUpdateAvailable((info) => {
      if (info && info.hasUpdate) {
        showToast(`发现新版本 v${info.latest}，请到「设置 → 软件更新」查看`, 5000);
      }
    });
  }
});
</script>

<style scoped>
:global(html, body, #app) {
  height: 100%;
  margin: 0;
}

.ad-shell {
  display: flex;
  flex-direction: column;
  height: 100vh;
  overflow: hidden;
}

:deep(.win-nav-shell) {
  flex: 1;
  min-height: 0;
  height: auto;
}

/* 标题栏已经占用布局高度，无须再预留一行。 */
:deep(.win-nav-content-inner) {
  padding-top: 0 !important;
}

/* 标题栏右侧预留约 138px 给原生窗口管理按钮（env(titlebar-area-width) 不可用时的兜底） */
:deep(.win-titlebar) {
  width: calc(100% - 138px) !important;
}

.ad-content {
  height: 100%;
  min-height: 0;
  overflow: hidden;
}

.ad-toast {
  pointer-events: none;
  position: fixed;
  bottom: 16px;
  right: 16px;
  z-index: 9999;
  max-width: 360px;
  padding: 12px 16px;
  border-radius: var(--ControlCornerRadius, 4px);
  background: var(--layer-default);
  border: 1px solid var(--card-stroke);
  border-left: 3px solid var(--accent-base);
  box-shadow: var(--flyout-shadow, 0 8px 24px rgba(0, 0, 0, 0.18));
  color: var(--text-primary);
  font-size: 14px;
  line-height: 20px;
  word-break: break-word;
}

.ad-toast-enter-active,
.ad-toast-leave-active {
  transition:
    opacity 0.18s ease,
    transform 0.18s ease;
}

.ad-toast-enter-from,
.ad-toast-leave-to {
  opacity: 0;
  transform: translateY(-8px);
}
</style>

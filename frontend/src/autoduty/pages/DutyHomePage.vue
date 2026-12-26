<template>
  <section class="work-page home">
    <header class="work-heading">
      <h1>值日安排</h1>
      <span class="muted"
        >{{ manualDate ? '手动选择' : '自动选择' }} · {{ preview.targetDate || '读取中' }}</span
      >
    </header>
    <div v-if="hasDraft" class="warning">表格有未保存的草稿。预览和发送使用 Excel 中已保存的安排。</div>
    <div class="panel">
      <div class="actions">
        <label for="manual-date">目标日期</label>
        <input id="manual-date" type="date" v-model="manualDate" :disabled="sending" />
        <button :disabled="sending" @click="manualDate = ''">恢复自动</button>
      </div>
      <div class="muted">每天 {{ switchHour }}:00 切换到次日，手选日期不影响定时发送。</div>
      <div class="preview" aria-live="polite">
        {{ loading ? '正在核对安排…' : preview.dutyText || preview.message }}
      </div>
      <div v-for="a in preview.ambiguities" :key="a.col + a.original" class="warning">
        {{ a.original }} 可能是 {{ a.names.join('、') }}
      </div>
      <button class="primary send" :disabled="sending || loading || !preview.dutyText" @click="send">
        {{ sending ? '正在发送…' : '发送 ' + (preview.targetDate || '') + ' 的安排' }}
      </button>
    </div>
    <div class="panel">
      <label for="tpl">发送内容模板</label>
      <textarea
        id="tpl"
        rows="2"
        v-model="template"
        :disabled="sending || !ready"
        placeholder="今日值日生：{值日生}"
        @input="saveTemplate"
      ></textarea>
      <div class="muted">
        用 {值日生} 显示全部人员，或用 {扫地} 等表头插入对应内容。留空自动拼接，修改后同步用于定时发送。
      </div>
    </div>
    <div class="last-run">
      <span class="muted">最近一次</span>
      <span v-if="last">{{ last.targetDate }} · {{ last.source }} · {{ last.message }}</span>
      <span v-else>暂无发送记录</span>
    </div>
  </section>
</template>

<script setup>
import { ref, onMounted, onBeforeUnmount, watch } from 'vue';
import { autodutyApi as api } from '../useAutoduty';
import { homeState } from '../state';
import { showToast } from '../toast';

const hasDraft = ['duty', 'alias'].some((name) => localStorage.getItem('autoduty-draft-' + name));
const manualDate = ref('');
const template = ref('');
const switchHour = ref(18);
const preview = ref({});
const loading = ref(true);
const sending = ref(false);
const ready = ref(false);
const last = ref(null);
let seq = 0,
  timer,
  unsubscribe;

async function refresh() {
  if (!ready.value) return;
  const request = ++seq;
  loading.value = true;
  try {
    const next = await api.previewDuty(manualDate.value, template.value);
    if (request === seq) preview.value = next;
  } catch (e) {
    if (request === seq) preview.value = { message: e?.message || String(e) };
  } finally {
    if (request === seq) loading.value = false;
  }
}
function saveTemplate(event) {
  if (event.isComposing) return;
  api.setConfig({ dutyTemplate: event.target.value }).catch(() => showToast('模板保存失败'));
}
async function send() {
  if (sending.value || loading.value || !preview.value.dutyText) return;
  sending.value = true;
  try {
    const { targetDate, dutyText } = preview.value;
    const result = await api.executeDuty({
      manualDate: manualDate.value,
      template: template.value,
      expected: { targetDate, dutyText },
    });
    if (!result.time) showToast(result.message);
    await refresh();
  } catch (e) {
    showToast(e?.message || String(e));
  } finally {
    sending.value = false;
  }
}
async function loadLast() {
  last.value = (await api.getHistory())[0];
}
watch([manualDate, template], refresh);
watch(
  () => homeState.tick,
  () => {
    loadLast();
    refresh();
  }
);
onMounted(async () => {
  if (!api) return;
  unsubscribe = api.onDutyExternalChange(refresh);
  timer = setInterval(() => {
    if (!manualDate.value && !sending.value) refresh();
  }, 60000);
  try {
    const config = await api.getConfig();
    template.value = config.dutyTemplate || '';
    switchHour.value = config.switchHour;
    ready.value = true;
    await Promise.all([refresh(), loadLast()]);
  } catch {
    showToast('读取配置或发送记录失败');
  }
});
onBeforeUnmount(() => {
  clearInterval(timer);
  unsubscribe?.();
});
</script>

<style scoped>
.home {
  max-width: 900px;
}
.panel {
  display: grid;
  gap: 12px;
  min-width: 0;
  padding: 16px;
}
.preview {
  font-size: 19px;
  font-weight: 600;
  line-height: 1.55;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  padding: 6px 0;
}
.send {
  justify-self: start;
}
textarea {
  resize: vertical;
  min-height: 62px;
  line-height: 1.5;
}
.last-run {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 10px;
  font-size: 14px;
}
</style>

<template>
  <section class="work-page editor" @keydown.ctrl.s.prevent="perform('save')">
    <header class="work-heading">
      <h1>{{ alias ? '别名表' : '值日表' }}</h1>
      <span class="muted" role="status">{{ rows.length }} 行 · {{ status }}</span>
    </header>
    <div class="actions">
      <button :disabled="locked" @click="perform('open')">打开本地表格</button>
      <button :disabled="locked" @click="perform('import')">导入 Excel</button>
      <button
        v-if="!alias"
        :disabled="locked"
        :aria-expanded="assignOpen"
        @click="assignOpen = !assignOpen"
      >
        分配日期
      </button>
      <button :disabled="locked" @click="addRow">＋ 添加行</button>
    </div>
    <div v-if="assignOpen" class="panel assign">
      <div class="muted">选择交接日，按顺序填入所有空日期。区间从首日切换时刻到末日切换时刻前。</div>
      <div class="actions" aria-label="交接日">
        <button
          v-for="(label, i) in days"
          :key="label"
          :disabled="locked"
          :aria-pressed="weekdays.includes(i + 1)"
          @click="toggleDay(i + 1)"
        >
          周{{ label }}
        </button>
      </div>
      <div class="actions">
        <button class="primary" :disabled="locked || !weekdays.length" @click="perform('assign')">
          确认分配
        </button>
        <button :disabled="busy" @click="assignOpen = false">取消</button>
      </div>
    </div>
    <div v-if="conflict" class="warning panel conflict">
      本地 Excel 已更改。当前显示你的草稿，请先核对后再选择保留哪个版本。
      <div class="actions">
        <button :disabled="busy" @click="discard">读取本地表格</button>
        <button :disabled="busy" @click="overwrite">用草稿覆盖本地</button>
      </div>
    </div>
    <div v-if="error" class="warning" role="alert">{{ error }}</div>
    <div v-if="!ready && !busy" class="actions"><button @click="load()">重新读取</button></div>
    <div v-if="ambiguities.length" class="panel choices">
      <div class="warning">有 {{ ambiguities.length }} 处重名，请选择正确姓名并保存。</div>
      <div class="actions" v-for="(item, i) in ambiguities" :key="i">
        <span>序号 {{ item.line - 1 }} · {{ headers[item.col] }} · {{ item.original }}</span>
        <button
          v-for="person in item.names"
          :key="person"
          :disabled="locked"
          @click="resolve(item, person)"
        >
          {{ person }}
        </button>
      </div>
    </div>
    <div class="panel sheet">
      <TouchTable
        ref="table"
        v-model:rows="rows"
        :columns="cols"
        :storage-key="name"
        :disabled="locked"
        @remove="removeRow"
        @edit="edited"
      />
    </div>
    <div class="actions">
      <button class="primary" :disabled="locked" @click="perform('save')">
        保存{{ alias ? '别名表' : '值日表' }}
      </button>
      <button v-if="!alias" :disabled="locked" @click="perform('fill')">自动填充姓名</button>
      <button v-if="dirty && !conflict" :disabled="busy" @click="discard">撤销未保存修改</button>
    </div>
    <div class="muted">
      {{
        alias
          ? '别名可留空，系统会识别全拼和简拼。'
          : '支持 9/26 或 2026-09-26~2026-09-28。可从 Excel 粘贴多行，Ctrl+S 保存。'
      }}
    </div>
  </section>
</template>
<script setup>
import { ref, computed, nextTick, onMounted, onBeforeUnmount } from 'vue';
import TouchTable from './TouchTable.vue';
import { autodutyApi as api } from './useAutoduty';
import { showToast } from './toast';

const { name } = defineProps({ name: { type: String, required: true } });
const alias = name === 'alias';
const draftKey = 'autoduty-draft-' + name;
const headers = ref([]),
  rows = ref([]),
  dateIndex = ref(-1);
const ready = ref(false),
  busy = ref(false),
  dirty = ref(false),
  conflict = ref(false);
const table = ref(),
  error = ref(''),
  ambiguities = ref([]);
const weekdays = ref([1, 2, 3, 4, 5]),
  days = [...'一二三四五六日'],
  assignOpen = ref(false);
const locked = computed(() => !ready.value || busy.value || conflict.value);
const status = computed(() =>
  busy.value ? '处理中…' : dirty.value ? '未保存到 Excel' : ready.value ? '已同步' : '等待读取'
);
const cols = computed(() =>
  headers.value.map((label, i) => ({
    label,
    type: i === dateIndex.value ? 'date' : 'text',
    placeholder: alias ? (i ? '如 zs' : '如 张三') : undefined,
  }))
);
let version,
  externalVersion,
  unsubscribe,
  checking = 0;

function snapshot() {
  return {
    headers: [...headers.value],
    rows: rows.value.map((row) => [...row]),
    dateIndex: dateIndex.value,
  };
}
function edited() {
  dirty.value = true;
  error.value = '';
  ambiguities.value = [];
  try {
    localStorage.setItem(draftKey, JSON.stringify({ ...snapshot(), version }));
  } catch {
    error.value = '草稿存储不可用，请先保存再切换页面';
  }
}
function apply(data) {
  version = data.version;
  headers.value = data.headers;
  rows.value = data.rows;
  dateIndex.value = data.dateIndex ?? -1;
  ready.value = true;
}
async function load() {
  const request = ++checking;
  try {
    const disk = await api.getTable(name);
    if (request !== checking) return;
    const draft = JSON.parse(localStorage.getItem(draftKey) || 'null');
    externalVersion = disk.version;
    conflict.value = !!draft && draft.version !== disk.version;
    dirty.value = !!draft;
    apply(draft || disk);
    error.value = '';
    if (draft && !conflict.value) showToast('已恢复未保存的草稿');
  } catch (e) {
    error.value = '读取失败，请检查文件。' + (e?.message || String(e));
  }
}
async function checkExternal() {
  if (busy.value || !ready.value) return;
  const request = ++checking;
  try {
    const disk = await api.getTable(name);
    if (request !== checking || disk.version === version) return;
    if (dirty.value) {
      externalVersion = disk.version;
      conflict.value = true;
    } else {
      apply(disk);
      ambiguities.value = [];
      showToast('已同步本地表格');
    }
  } catch {
    error.value = '读取本地修改失败，当前内容已保留';
  }
}
function addRow() {
  rows.value.push(headers.value.map(() => ''));
  edited();
  nextTick(() => table.value?.focusCell(rows.value.length - 1, 0));
}
function removeRow(i) {
  if (
    rows.value[i].some(Boolean) &&
    !window.confirm('删除第 ' + (i + 1) + ' 行？保存前可撤销未保存修改。')
  )
    return;
  rows.value.splice(i, 1);
  edited();
}
function toggleDay(n) {
  weekdays.value = weekdays.value.includes(n)
    ? weekdays.value.filter((d) => d !== n)
    : [...weekdays.value, n];
}
function resolve(item, person) {
  const row = rows.value[item.line - 2];
  const remaining = ambiguities.value.filter(
    (a) => !(a.line === item.line && a.col === item.col && a.original === item.original)
  );
  row[item.col] = row[item.col]
    .split(/([,，、\s]+)/)
    .map((v) => (v === item.original ? person : v))
    .join('');
  edited();
  ambiguities.value = remaining;
}
async function discard() {
  if (!window.confirm('放弃当前草稿，重新读取本地表格？')) return;
  busy.value = true;
  try {
    const disk = await api.getTable(name);
    localStorage.removeItem(draftKey);
    apply(disk);
    conflict.value = dirty.value = false;
    ambiguities.value = [];
    error.value = '';
  } catch {
    error.value = '重新读取失败，草稿已保留';
  } finally {
    busy.value = false;
  }
}
function overwrite() {
  if (!window.confirm('确认用草稿覆盖 Excel 中的本地修改？')) return;
  version = externalVersion;
  conflict.value = false;
  perform('save');
}
async function edit(action, data) {
  const result = await api.editTable(name, action, version, data);
  if (result.conflict) {
    const disk = await api.getTable(name);
    if (!dirty.value) {
      apply(disk);
      ambiguities.value = [];
      error.value = '本地表格已更改，已重新读取，请核对后重试';
      return null;
    }
    externalVersion = disk.version;
    conflict.value = true;
  }
  if (!result.success) {
    if (!result.canceled) error.value = result.message || '操作失败';
    return null;
  }
  version = result.version;
  return result;
}
async function perform(action) {
  if (locked.value) return;
  if (action === 'import' && !window.confirm('导入将替换当前表格，请确认已有备份。')) return;
  busy.value = true;
  ++checking;
  error.value = '';
  try {
    if (dirty.value && action !== 'import') {
      const saved = await edit('save', snapshot());
      if (!saved) return;
      dirty.value = false;
      localStorage.removeItem(draftKey);
    }
    if (action === 'open') {
      const result = await api.openLocalTable(name);
      showToast(result.message);
      return;
    }
    if (action === 'save') {
      showToast('表格已保存');
    } else {
      const result = await edit(action, { weekdays: [...weekdays.value] });
      if (!result) return;
      if (action === 'assign') assignOpen.value = false;
      if (action === 'import') {
        dirty.value = false;
        localStorage.removeItem(draftKey);
      }
      ambiguities.value = result.ambiguities || [];
      showToast(result.message);
    }
    await load();
  } catch (e) {
    error.value = e?.message || String(e);
  } finally {
    busy.value = false;
  }
}
onMounted(() => {
  unsubscribe = api?.onDutyExternalChange(checkExternal);
  load();
});
onBeforeUnmount(() => {
  ++checking;
  unsubscribe?.();
});
</script>
<style scoped>
.editor {
  gap: 10px;
}
.editor .sheet {
  flex: 1 0 190px;
  display: flex;
  flex-direction: column;
  min-width: 0;
  overflow: hidden;
}
.assign,
.conflict,
.choices {
  padding: 12px;
  display: grid;
  gap: 10px;
}
.choices {
  max-height: 170px;
  overflow: auto;
}
.assign button[aria-pressed] {
  padding-inline: 10px;
  min-width: 48px;
}
</style>

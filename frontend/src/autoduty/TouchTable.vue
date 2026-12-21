<template>
  <div ref="root" class="tt" :style="{ '--tt-row-h': rowHeight + 'px' }">
    <div class="tt-grid" :style="{ minWidth: gridWidth }">
      <!-- 表头固定（横向同步滚动，纵向不跟随） -->
      <div class="tt-head">
        <div class="tt-index">序号</div>
        <div
          v-for="(col, c) in displayColumns"
          :key="'th' + c"
          class="tt-th"
          :class="{ 'tt-th-date': col.type === 'date' }"
          :style="colStyle(c)"
        >
          <span class="tt-th-text">{{ col.label }}</span>
          <div
            v-if="resizable"
            class="tt-resize"
            :title="'拖动调整列宽，双击恢复默认'"
            @pointerdown="startResize($event, c)"
            @dblclick.stop.prevent="resetColWidth(c)"
          ></div>
        </div>
        <div class="tt-action">操作</div>
      </div>

      <div class="tt-body">
        <div v-if="!rows.length" class="tt-empty">暂无数据，点击上方「添加行」新增</div>
        <div v-for="(row, r) in rows" :key="'tr' + r" class="tt-tr">
          <div class="tt-index">{{ r + 1 }}</div>
          <div
            v-for="(col, c) in displayColumns"
            :key="'td' + c"
            class="tt-td"
            :class="{ 'tt-td-date': col.type === 'date' }"
            :style="colStyle(c)"
          >
            <input
              class="tt-input"
              autocomplete="off"
              type="text"
              :disabled="disabled"
              :value="row[col.index] ?? ''"
              :aria-label="'第' + (r + 1) + '行 ' + col.label"
              :placeholder="col.placeholder || (col.type === 'date' ? '如 9/26' : '点击输入')"
              @input="onInput(r, col.index, $event.target.value)"
              @paste="paste($event, r, c)"
              @keydown.enter="move($event, r, c)"
            />
          </div>
          <div class="tt-action">
            <button
              :disabled="disabled"
              :aria-label="'删除第' + (r + 1) + '行'"
              @click="emit('remove', r)"
            >
              删除
            </button>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup>
import { ref, watch, computed } from 'vue';
import { showToast } from './toast';
const root = ref(null);
const emit = defineEmits(['remove', 'edit']);

const props = defineProps({
  disabled: Boolean,
  // [{ label, type: 'text'|'date', placeholder? }]
  columns: { type: Array, required: true },
  // 行高（触屏推荐 ≥52px）
  rowHeight: { type: Number, default: 52 },
  // 是否允许拖拽表头调整列宽（默认开启）
  resizable: { type: Boolean, default: true },
  // 列宽持久化作用域：不同表格互不干扰（如 duty / alias）
  storageKey: { type: String, default: 'default' },
});

const rows = defineModel('rows', { type: Array, default: () => [] });

// 日期置顶只改变显示和粘贴顺序，保存时保留工作簿原始列序。
const displayColumns = computed(() =>
  props.columns
    .map((column, index) => ({ ...column, index }))
    .sort((a, b) => Number(b.type === 'date') - Number(a.type === 'date'))
);

// ===== 列宽拖拽调整 =====
const MIN_W = 64; // 列宽下限
const DEFAULT_TEXT_W = 140; // 文本列默认宽度（未拖动时仍为弹性撑满，仅作为拖拽起点）
const WIDTHS_KEY = 'autoduty-touchtable-widths:';

const colWidths = ref([]); // 仅记录被拖动过的列宽，null = 用默认布局

function loadWidths() {
  try {
    return JSON.parse(localStorage.getItem(WIDTHS_KEY + props.storageKey) || '{}');
  } catch (e) {
    return {};
  }
}

function saveWidths() {
  const map = {};
  displayColumns.value.forEach((col, i) => {
    const w = colWidths.value[i];
    if (w != null) map[col.label] = Math.round(w);
  });
  try {
    localStorage.setItem(WIDTHS_KEY + props.storageKey, JSON.stringify(map));
  } catch (e) {
    // 存储不可用时静默忽略（宽度仅本次会话生效）
  }
}

watch(
  displayColumns,
  (columns) => {
    const saved = loadWidths();
    colWidths.value = columns.map((col) =>
      typeof saved[col.label] === 'number' ? saved[col.label] : null
    );
  },
  { immediate: true }
);

// 列样式：拖动过的列用固定宽度，其余走默认布局（文本列弹性撑满、日期列 248px）
const gridWidth = computed(
  () =>
    displayColumns.value.reduce(
      (total, col, index) => total + (colWidths.value[index] ?? (col.type === 'date' ? 248 : 96)),
      111
    ) + 'px'
);

function colStyle(c) {
  const w = colWidths.value[c];
  if (w != null) return { width: w + 'px', flex: '0 0 auto', minWidth: w + 'px' };
  return null;
}

let resizeState = null;

function startResize(e, c) {
  if (!props.resizable) return;
  e.preventDefault();
  // 以表头当前实际宽度为起点，避免从默认宽度跳变
  const th = e.currentTarget.parentElement;
  const startW = th && th.offsetWidth > 0 ? th.offsetWidth : DEFAULT_TEXT_W;
  resizeState = { c, startX: e.clientX, startW };
  const el = e.currentTarget;
  try {
    el.setPointerCapture(e.pointerId);
  } catch (err) {
    // 个别环境不支持指针捕获时忽略
  }
  el.addEventListener('pointermove', onResizeMove);
  el.addEventListener('pointerup', onResizeEnd);
  el.addEventListener('pointercancel', onResizeEnd);
}

function onResizeMove(e) {
  if (!resizeState) return;
  const delta = e.clientX - resizeState.startX;
  colWidths.value[resizeState.c] = Math.max(MIN_W, resizeState.startW + delta);
}

function onResizeEnd(e) {
  if (!resizeState) return;
  const el = e.currentTarget;
  el.removeEventListener('pointermove', onResizeMove);
  el.removeEventListener('pointerup', onResizeEnd);
  el.removeEventListener('pointercancel', onResizeEnd);
  saveWidths();
  resizeState = null;
}

// 双击表头分隔线恢复默认列宽
function resetColWidth(c) {
  colWidths.value[c] = null;
  saveWidths();
}

function onInput(r, c, value) {
  rows.value[r][c] = value;
  emit('edit');
}
function paste(event, r, c) {
  const text = event.clipboardData.getData('text/plain').replace(/\r\n?/g, '\n').replace(/\n$/, '');
  if (!/[\t\n]/.test(text)) return;
  event.preventDefault();
  const block = text.split('\n').map((line) => line.split('\t'));
  if (block.some((line) => c + line.length > props.columns.length)) {
    showToast('粘贴区域超出表格列数，请重新选择');
    return;
  }
  block.forEach((line, i) => {
    if (!rows.value[r + i]) rows.value.push(props.columns.map(() => ''));
    line.forEach((cell, j) => {
      rows.value[r + i][displayColumns.value[c + j].index] = cell;
    });
  });
  emit('edit');
}
function focusCell(r, c) {
  const input = root.value.querySelectorAll('.tt-tr')[r]?.querySelectorAll('input')[c];
  if (input) {
    input.focus({ preventScroll: true });
    input.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }
}
function move(event, r, c) {
  if (event.isComposing) return;
  event.preventDefault();
  focusCell(r + (event.shiftKey ? -1 : 1), c);
}
defineExpose({ focusCell });
</script>

<style scoped>
/* 表格容器：独立滚动区域（触屏原生惯性滚动），表头 sticky 固定 */
.tt {
  flex: 1 1 auto;
  min-height: 0;
  overflow: auto;
  touch-action: pan-x pan-y;
  scroll-padding: 52px 0 0 48px;
  background: #fff;
}

.tt-head {
  position: sticky;
  top: 0;
  z-index: 5;
  display: flex;
  background: #f3f3f3;
  border-bottom: 1px solid #e0e0e0;
}

.tt-th {
  position: relative;
  flex: 1 1 0;
  min-width: 96px;
  display: flex;
  align-items: center;
  height: 44px;
  padding: 0 12px;
  box-sizing: border-box;
}

/* 列宽拖拽手柄：贴表头右缘，鼠标/触屏均可拖动 */
.tt-resize {
  position: absolute;
  right: -7px;
  top: 0;
  bottom: 0;
  width: 14px;
  cursor: col-resize;
  touch-action: none;
  user-select: none;
  z-index: 6;
}

.tt-resize:hover,
.tt-resize:active {
  background: rgba(0, 103, 192, 0.15);
}

.tt-th-date {
  flex: 0 0 248px;
}

.tt-th-text {
  font-size: 13px;
  font-weight: 600;
  color: #616161;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tt-body {
  position: relative;
}

.tt-tr {
  display: flex;
  min-height: var(--tt-row-h, 52px);
  border-bottom: 1px solid #f0f0f0;
}

.tt-tr:last-child {
  border-bottom: none;
}

.tt-td {
  flex: 1 1 0;
  min-width: 96px;
  box-sizing: border-box;
  border-right: 1px solid #f0f0f0;
}

.tt-td:last-child {
  border-right: none;
}

.tt-td-date {
  flex: 0 0 248px;
  position: relative;
}

/* 单元格输入：透明背景整格点击即可输入，聚焦高亮 */
.tt-input {
  width: 100%;
  height: 100%;
  min-height: var(--tt-row-h, 52px);
  border: none;
  background: transparent;
  padding: 0 12px;
  font: inherit;
  font-size: 15px;
  color: #1f1f1f;
  outline: none;
  box-sizing: border-box;
  border-radius: 0;
}

.tt-input::placeholder {
  color: #b0b0b0;
}

.tt-input:focus {
  background: rgba(0, 103, 192, 0.06);
}

.tt-empty {
  padding: 28px 16px;
  color: #b0b0b0;
  font-size: 14px;
  text-align: center;
}

/* 触屏兜底：进一步加大触摸目标与字号 */
@media (any-pointer: coarse) {
  .tt-input {
    font-size: 16px;
  }

  .tt-th {
    height: 48px;
  }

  .tt-th-text {
    font-size: 14px;
  }

  .tt-resize {
    width: 20px;
    right: -10px;
  }
}

.tt-index,
.tt-action {
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--text-secondary);
  font-size: 13px;
  background: var(--sheet-bg, #fff);
  flex: 0 0 64px;
}
.tt-index {
  flex-basis: 46px;
  position: sticky;
  left: 0;
  z-index: 2;
  border-right: 1px solid var(--card-stroke, #8884);
}
.tt-action button {
  padding: 5px;
  min-width: 48px;
}
.tt-head > * {
  background: var(--sheet-head, #f3f3f3);
}
.tt-td {
  background: var(--sheet-bg, #fff);
}
.tt-tr:focus-within .tt-index {
  background: var(--action-bg);
  color: var(--action-fg);
}
.tt-input:focus {
  box-shadow: inset 0 0 0 2px var(--action-bg);
}
.tt-resize::after {
  content: '';
  display: block;
  margin: 14px auto;
  height: 18px;
  width: 2px;
  background: #8887;
}
</style>

<style>
/* ===== 深色主题适配（暗色 Excel 风格，跟随 html.theme-dark） =====
   独立非 scoped 块：scoped + :global(html.theme-dark) 前缀规则在构建压缩时
   会被错误合并丢失选择器（产物变成 html.theme-dark{...}），导致表格深色失效 */
html.theme-dark .tt {
  --sheet-bg: #232323;
  --sheet-head: #2e2e2e;
  background: #232323;
}

html.theme-dark .tt-head {
  background: #2e2e2e;
  border-bottom-color: #3a3a3a;
}

html.theme-dark .tt-th-text {
  color: #b8b8b8;
}

html.theme-dark .tt-tr {
  border-bottom-color: #333333;
}

html.theme-dark .tt-td {
  border-right-color: #333333;
}

html.theme-dark .tt-input {
  color: #e8e8e8;
}

html.theme-dark .tt-input::placeholder {
  color: #7c7c7c;
}

html.theme-dark .tt-input:focus {
  background: rgba(76, 194, 255, 0.1);
}

html.theme-dark .tt-empty {
  color: #7c7c7c;
}
</style>

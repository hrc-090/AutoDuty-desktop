<template>
  <section class="work-page">
    <header class="work-heading">
      <h1>发送记录</h1>
      <span class="muted">仅在本机保留最近 100 次结果</span>
    </header>
    <div class="actions" role="group" aria-label="按发送结果筛选">
      <button
        v-for="item in filters"
        :key="item.label"
        :aria-pressed="filter === item.value"
        @click="filter = item.value"
      >
        {{ item.label }} · {{ count(item.value) }}
      </button>
    </div>
    <div v-if="error" class="warning">{{ error }}</div>
    <div v-else-if="!visible.length" class="panel empty">暂无符合条件的发送记录</div>
    <ol v-else>
      <li class="panel" v-for="item in visible" :key="item.time + item.source">
        <div class="work-heading">
          <strong>{{ item.targetDate }} 值日</strong>
          <span :class="item.success ? 'ok' : 'warning'">{{ item.success ? '已发送' : '未发送' }}</span>
        </div>
        <div class="muted">
          {{ new Date(item.time).toLocaleString('zh-CN', { hour12: false }) }} · {{ item.source }}触发
        </div>
        <div v-if="!item.success || item.message !== '发送成功'">{{ item.message }}</div>
      </li>
    </ol>
  </section>
</template>
<script setup>
import { computed, ref, watch } from 'vue';
import { autodutyApi as api } from '../useAutoduty';
import { homeState } from '../state';
const entries = ref([]);
const error = ref('');
const filter = ref(null);
const filters = [
  { label: '全部', value: null },
  { label: '已发送', value: true },
  { label: '未发送', value: false },
];
const matches = (value) => entries.value.filter((item) => value === null || item.success === value);
const count = (value) => matches(value).length;
const visible = computed(() => matches(filter.value));
watch(
  () => homeState.tick,
  async () => {
    try {
      entries.value = await api.getHistory();
      error.value = '';
    } catch {
      error.value = '无法读取发送记录';
    }
  },
  { immediate: true }
);
</script>
<style scoped>
ol {
  list-style: none;
  padding: 0;
  margin: 0;
  display: grid;
  gap: 8px;
}
li,
.empty {
  padding: 14px 16px;
  display: grid;
  gap: 6px;
  font-size: 14px;
}
.ok {
  color: var(--ok-color);
}
</style>

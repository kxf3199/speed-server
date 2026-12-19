<script setup lang="ts">
/**
 * 虚拟滚动表格（ADR-0001 v1.3.1 §5.1 `DataTableGrid.vue`）。
 *
 * 只负责窗口计算与渲染；单元格文本由父级 `rowProvider` 提供，
 * 父级在帧到货后 bump `version` 触发重算。
 */

import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import type { ColumnView } from '@speedteam/protocol-ts';

import { centerRowOf, computeVisibleWindow } from './virtualScroll.ts';

const props = withDefaults(
  defineProps<{
    columns: ColumnView[];
    totalRows: number;
    rowHeight?: number;
    overscan?: number;
    version: number;
    rowProvider: (rowIndex: number) => string[] | null;
  }>(),
  { rowHeight: 28, overscan: 6 },
);

const emit = defineEmits<{
  (event: 'viewport', payload: { start: number; end: number; centerRow: number }): void;
}>();

const scrollElement = ref<HTMLDivElement | null>(null);
const scrollTop = ref(0);
const viewportHeight = ref(600);
let resizeObserver: ResizeObserver | null = null;
let frameHandle = 0;

const windowRange = computed(() => {
  props.version;
  return computeVisibleWindow(
    scrollTop.value,
    viewportHeight.value,
    props.rowHeight,
    props.totalRows,
    props.overscan,
  );
});

const placeholderCells = computed(() => props.columns.map(() => '···'));

const renderedRows = computed(() => {
  props.version;
  const range = windowRange.value;
  const rows: Array<{ index: number; cells: string[] | null }> = [];
  for (let index = range.start; index < range.end; index += 1) {
    rows.push({ index, cells: props.rowProvider(index) });
  }
  return rows;
});

const gridStyle = computed(() => ({
  gridTemplateColumns: `64px repeat(${Math.max(1, props.columns.length)}, minmax(140px, 1fr))`,
}));

const rowStyle = computed(() => ({ height: `${props.rowHeight}px`, lineHeight: `${props.rowHeight}px` }));

const spacerStyle = computed(() => ({ height: `${props.totalRows * props.rowHeight}px` }));

const rowsStyle = computed(() => ({
  transform: `translateY(${windowRange.value.offsetPx}px)`,
}));

function onScroll(event: Event): void {
  const target = event.target as HTMLDivElement;
  if (frameHandle !== 0) {
    return;
  }
  frameHandle = requestAnimationFrame(() => {
    frameHandle = 0;
    scrollTop.value = target.scrollTop;
  });
}

function scrollToRow(rowIndex: number): void {
  const element = scrollElement.value;
  if (!element || props.totalRows === 0) {
    return;
  }
  const clamped = Math.min(props.totalRows - 1, Math.max(0, rowIndex));
  element.scrollTop = clamped * props.rowHeight;
  scrollTop.value = element.scrollTop;
}

watch(
  windowRange,
  (range) => {
    emit('viewport', {
      start: range.start,
      end: range.end,
      centerRow: centerRowOf(
        scrollTop.value,
        viewportHeight.value,
        props.rowHeight,
        props.totalRows,
      ),
    });
  },
  { immediate: true },
);

onMounted(() => {
  const element = scrollElement.value;
  if (!element) {
    return;
  }
  viewportHeight.value = element.clientHeight;
  resizeObserver = new ResizeObserver(() => {
    viewportHeight.value = element.clientHeight;
  });
  resizeObserver.observe(element);
});

onBeforeUnmount(() => {
  resizeObserver?.disconnect();
  resizeObserver = null;
  if (frameHandle !== 0) {
    cancelAnimationFrame(frameHandle);
    frameHandle = 0;
  }
});

defineExpose({ scrollToRow });
</script>

<template>
  <div class="st-grid" ref="scrollElement" @scroll="onScroll">
    <div class="st-grid-inner">
      <div class="st-grid-header" :style="gridStyle">
        <div class="st-cell st-gutter">#</div>
        <div v-for="column in columns" :key="column.name" class="st-cell">
          <span class="st-name">{{ column.name }}</span>
          <span class="st-type">{{ column.logicalType }}</span>
        </div>
      </div>
      <div class="st-grid-spacer" :style="spacerStyle">
        <div class="st-grid-rows" :style="rowsStyle">
          <div
            v-for="row in renderedRows"
            :key="row.index"
            class="st-row"
            :style="[gridStyle, rowStyle]"
          >
            <div class="st-cell st-gutter">{{ row.index + 1 }}</div>
            <div
              v-for="(cell, columnIndex) in row.cells ?? placeholderCells"
              :key="columnIndex"
              class="st-cell st-value"
              :class="{ 'st-missing': row.cells === null }"
            >
              {{ cell }}
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.st-grid {
  height: 100%;
  overflow: auto;
  background: #0f172a;
  color: #e2e8f0;
  font-variant-numeric: tabular-nums;
}

.st-grid-inner {
  min-width: max-content;
}

.st-grid-header {
  position: sticky;
  top: 0;
  z-index: 2;
  display: grid;
  background: #111c33;
  border-bottom: 1px solid #23324d;
  font-weight: 600;
  height: 36px;
  line-height: 36px;
}

.st-grid-spacer {
  position: relative;
}

.st-grid-rows {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
}

.st-row {
  display: grid;
  border-bottom: 1px solid #17233a;
  white-space: nowrap;
}

.st-row:hover {
  background: #16233c;
}

.st-cell {
  padding: 0 10px;
  overflow: hidden;
  text-overflow: ellipsis;
}

.st-gutter {
  color: #64748b;
  text-align: right;
  border-right: 1px solid #1c2a44;
}

.st-name {
  margin-right: 6px;
}

.st-type {
  color: #7dd3fc;
  font-size: 11px;
  font-weight: 400;
}

.st-missing {
  color: #475569;
}
</style>

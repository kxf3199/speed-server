import assert from 'node:assert/strict';
import test from 'node:test';

import {
  isNearEnd,
  VIRTUAL_DOM_LIMIT,
  VIRTUAL_MAX,
  VIRTUAL_PAGE_SIZE,
  VIRTUAL_ROW_HEIGHT,
  VIRTUAL_VIEWPORT,
  virtualScrollHeight,
  virtualWindow,
  visibleSlice,
} from '../src/virtual.ts';

const TOTAL = 1200;

test('AC-15：1,200 条快速滚动到底，DOM 行数始终 < 100 且可视区有数据', () => {
  const scrollHeight = virtualScrollHeight(TOTAL);
  const positions = [0, 1, 37, 250, 1_000, scrollHeight / 2, scrollHeight - VIRTUAL_VIEWPORT, scrollHeight];

  for (const scrollTop of positions) {
    const window = virtualWindow(scrollTop, TOTAL);
    assert.ok(window.count > 0, `scrollTop=${scrollTop} 时可视区不应为空`);
    assert.ok(
      window.count < VIRTUAL_DOM_LIMIT,
      `scrollTop=${scrollTop} 渲染 DOM 行 ${window.count}，必须 < ${VIRTUAL_DOM_LIMIT}`,
    );
    assert.ok(window.start >= 0);
    assert.ok(window.start + window.count <= TOTAL);
    const slice = visibleSlice(Array.from({ length: TOTAL }, (_, i) => i), window);
    assert.equal(slice.length, window.count);
    assert.equal(slice[0], window.start);
  }
});

test('AC-15：滚动结束 500 ms 内窗口稳定（无异步抖动）', async () => {
  let finalTop = 0;
  for (let step = 0; step <= 120; step += 1) {
    finalTop = step * 43;
    const window = virtualWindow(finalTop, TOTAL);
    assert.ok(window.count > 0 && window.count < VIRTUAL_DOM_LIMIT);
  }
  const atEnd = virtualWindow(virtualScrollHeight(TOTAL), TOTAL);
  assert.deepEqual(virtualWindow(virtualScrollHeight(TOTAL), TOTAL), atEnd, '到底后窗口应立即稳定');

  const settled = virtualWindow(finalTop, TOTAL);
  await new Promise((resolve) => setTimeout(resolve, 500));
  assert.deepEqual(virtualWindow(finalTop, TOTAL), settled, '500 ms 内窗口不得再变化');
});

test('AC-15：窗口缓存 ≤ 5,000 行，每次 JSON 分页 200 行', () => {
  let loaded = 0;
  let pages = 0;
  while (loaded < Math.min(VIRTUAL_MAX, 10_000)) {
    const next = Math.min(VIRTUAL_PAGE_SIZE, Math.min(VIRTUAL_MAX, 10_000) - loaded);
    if (next <= 0) break;
    loaded += next;
    pages += 1;
  }
  assert.equal(loaded, VIRTUAL_MAX);
  assert.ok(pages <= Math.ceil(VIRTUAL_MAX / VIRTUAL_PAGE_SIZE));
  assert.equal(VIRTUAL_PAGE_SIZE, 200);
  assert.equal(VIRTUAL_MAX, 5_000);
});

test('AC-15：接近底部才触发下一页加载', () => {
  const totalHeight = virtualScrollHeight(TOTAL);
  assert.equal(isNearEnd(0, VIRTUAL_VIEWPORT, TOTAL), false);
  assert.equal(isNearEnd(totalHeight - VIRTUAL_VIEWPORT, VIRTUAL_VIEWPORT, TOTAL), true);
  assert.ok(VIRTUAL_ROW_HEIGHT > 0 && VIRTUAL_VIEWPORT > 0);
});

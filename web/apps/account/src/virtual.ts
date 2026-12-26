/**
 * 用户列表虚拟滚动窗口计算（AC-15）。
 *
 * 只渲染可视区 + overscan 的行；窗口缓存与分页常量集中在此，供页面与测试共用。
 */
export const VIRTUAL_ROW_HEIGHT = 50;
export const VIRTUAL_VIEWPORT = 520;
export const VIRTUAL_OVERSCAN = 5;
export const VIRTUAL_PAGE_SIZE = 200;
export const VIRTUAL_MAX = 5000;
/** AC-15：DOM 行数必须 < 100。 */
export const VIRTUAL_DOM_LIMIT = 100;

export interface VirtualWindow {
  start: number;
  count: number;
}

export function virtualWindow(scrollTop: number, totalRows: number): VirtualWindow {
  if (totalRows <= 0) return { start: 0, count: 0 };
  const safeTop = Number.isFinite(scrollTop) ? Math.max(0, scrollTop) : 0;
  const visible = Math.ceil(VIRTUAL_VIEWPORT / VIRTUAL_ROW_HEIGHT) + VIRTUAL_OVERSCAN * 2;
  const start = Math.min(
    Math.max(0, totalRows - 1),
    Math.max(0, Math.floor(safeTop / VIRTUAL_ROW_HEIGHT) - VIRTUAL_OVERSCAN),
  );
  return { start, count: Math.min(totalRows - start, visible) };
}

export function visibleSlice<T>(rows: readonly T[], window: VirtualWindow): T[] {
  return rows.slice(window.start, window.start + window.count);
}

export function virtualScrollHeight(totalRows: number): number {
  return totalRows * VIRTUAL_ROW_HEIGHT;
}

export function isNearEnd(
  scrollTop: number,
  clientHeight: number,
  totalRows: number,
  threshold = 200,
): boolean {
  return scrollTop + clientHeight >= virtualScrollHeight(totalRows) - threshold;
}

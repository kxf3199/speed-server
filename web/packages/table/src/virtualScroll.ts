/**
 * 虚拟滚动窗口计算（ADR-0001 v1.3.1 §5.2）。
 *
 * 只负责「给定滚动位置返回渲染行区间」，不依赖 DOM，便于单测。
 */

export interface VisibleWindow {
  /** 渲染起始行（含 overscan）。 */
  start: number;
  /** 渲染结束行（不含）。 */
  end: number;
  /** 渲染块相对滚动内容的像素偏移。 */
  offsetPx: number;
  /** 滚动内容总高度。 */
  totalPx: number;
}

export function computeVisibleWindow(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  totalRows: number,
  overscan = 6,
): VisibleWindow {
  const safeRowHeight = Math.max(1, rowHeight);
  const safeTotal = Math.max(0, totalRows);
  const totalPx = safeTotal * safeRowHeight;
  if (safeTotal === 0) {
    return { start: 0, end: 0, offsetPx: 0, totalPx: 0 };
  }
  const clampedTop = Math.min(Math.max(0, scrollTop), Math.max(0, totalPx - viewportHeight));
  const firstVisible = Math.floor(clampedTop / safeRowHeight);
  const lastVisible = Math.ceil((clampedTop + Math.max(0, viewportHeight)) / safeRowHeight);
  const start = Math.max(0, firstVisible - overscan);
  const end = Math.min(safeTotal, lastVisible + overscan);
  return { start, end, offsetPx: start * safeRowHeight, totalPx };
}

/** 视口中心行（用于预取与 ±3 帧窗口）。 */
export function centerRowOf(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  totalRows: number,
): number {
  if (totalRows <= 0) {
    return 0;
  }
  const row = Math.floor((scrollTop + viewportHeight / 2) / Math.max(1, rowHeight));
  return Math.min(totalRows - 1, Math.max(0, row));
}

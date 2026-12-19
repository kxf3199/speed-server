/**
 * 预取策略（ADR-0001 v1.3.1 §3.8）。
 *
 * 常速预取 2 帧，快速滚动（> 3 屏/s）预取 3 帧；单连接顺序拉取。
 */

export class PrefetchController {
  private target: 2 | 3 = 2;
  private lastCenterRow = 0;
  private lastAt = 0;

  get targetFrames(): 2 | 3 {
    return this.target;
  }

  onViewport(centerRow: number, screensPerSecond: number): void {
    this.target = screensPerSecond > 3 ? 3 : 2;
    this.lastCenterRow = centerRow;
    this.lastAt = performance.now();
  }

  /** 已缓冲的前向帧数不足目标值时继续拉取。 */
  shouldPull(bufferedFramesAhead: number): boolean {
    return bufferedFramesAhead < this.target;
  }

  canRender(rowIndex: number, frame: unknown): boolean {
    return frame !== undefined && rowIndex >= 0;
  }

  get centerRow(): number {
    return this.lastCenterRow;
  }

  get updatedAt(): number {
    return this.lastAt;
  }
}

/** 由两次视口事件估算滚动速度（屏/秒）。 */
export function estimateScreensPerSecond(
  previousCenterRow: number,
  currentCenterRow: number,
  elapsedMs: number,
  rowsPerScreen: number,
): number {
  if (elapsedMs <= 0 || rowsPerScreen <= 0) {
    return 0;
  }
  const screens = Math.abs(currentCenterRow - previousCenterRow) / rowsPerScreen;
  return (screens * 1000) / elapsedMs;
}

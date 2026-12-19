/**
 * CodecId 数值 ⇄ codec 名称（契约 v0.4 §2.3）。
 *
 * 线上只允许 1/2/3；`4` 是 rle 保留值，任何未知值都必须硬报错，
 * 不允许静默按 plain 解释。
 */

import type { CodecId } from './generated/CodecId.js';
import type { CodecName } from './view.js';

/** 冻结值由 `generated/CodecId.ts` 的常量测试守护。 */
export const SUPPORTED_CODEC_IDS: readonly CodecId[] = [1, 2, 3];

/** 数值 CodecId → 名称；4 与未知值抛错。 */
export function codecNameFromId(id: number): CodecName {
  switch (id) {
    case 1:
      return 'plain';
    case 2:
      return 'dictionary';
    case 3:
      return 'delta';
    default:
      throw new RangeError(`unsupported codec id: ${String(id)}`);
  }
}

/** 名称 → 数值 CodecId；rle 与未知名称抛错。 */
export function codecIdFromName(name: string): CodecId {
  switch (name) {
    case 'plain':
      return 1;
    case 'dictionary':
      return 2;
    case 'delta':
      return 3;
    default:
      throw new RangeError(`unsupported codec: ${name}`);
  }
}

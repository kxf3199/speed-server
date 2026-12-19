/**
 * delta 前缀和还原（ADR-0001 v1.3.1 §3.5.1 / §5.4）。
 *
 * 帧内首个非空值是绝对值，其后是相对前一个非空值的差；null 位置写 0 且不更新基准。
 * 统一产出 `Float64Array`，32/64 位组都由协议范围约束保证可被 Number 精确表示。
 */

import { DecodeError } from '../errors.ts';

const TWO_POW_53 = 2 ** 53;

export function restoreDelta32(
  values: Int32Array,
  rows: number,
  validity: Uint8Array | null,
): Float64Array {
  const out = new Float64Array(rows);
  let base = 0;
  let hasBase = false;
  for (let index = 0; index < rows; index += 1) {
    if (validity !== null && validity[index] === 0) {
      continue;
    }
    const delta = values[index];
    if (!hasBase) {
      base = delta;
      hasBase = true;
    } else {
      base += delta;
    }
    out[index] = base;
  }
  return out;
}

export function restoreDelta64(
  values: BigInt64Array,
  rows: number,
  validity: Uint8Array | null,
): Float64Array {
  const out = new Float64Array(rows);
  let base = 0;
  let hasBase = false;
  for (let index = 0; index < rows; index += 1) {
    if (validity !== null && validity[index] === 0) {
      continue;
    }
    const delta = values[index];
    const asNumber = Number(delta);
    if (!Number.isSafeInteger(asNumber) || Math.abs(asNumber) >= TWO_POW_53) {
      throw new DecodeError(
        'PROTOCOL_ERROR',
        `delta value exceeds the 2^53 restore range: ${delta}`,
        false,
      );
    }
    if (!hasBase) {
      base = asNumber;
      hasBase = true;
    } else {
      base += asNumber;
    }
    if (Math.abs(base) >= TWO_POW_53) {
      throw new DecodeError(
        'PROTOCOL_ERROR',
        `restored value exceeds the 2^53 range: ${base}`,
        false,
      );
    }
    out[index] = base;
  }
  return out;
}

/**
 * 列视图 → 单元格文本（ADR-0001 v1.3.1 §5.2 不展开列约定）。
 *
 * 纯函数，方便单测；渲染层只调用 `formatCell`。
 */

import type { ColumnView } from '@speedteam/protocol-ts';

const decoder = new TextDecoder();

const HALF_CACHE = new Float32Array(65536);
let halfReady = false;

function halfToNumber(bits: number): number {
  if (!halfReady) {
    for (let value = 0; value < 65536; value += 1) {
      const sign = value & 0x8000 ? -1 : 1;
      const exponent = (value >> 10) & 0x1f;
      const fraction = value & 0x3ff;
      let result: number;
      if (exponent === 0) {
        result = fraction === 0 ? 0 : sign * 2 ** -14 * (fraction / 1024);
      } else if (exponent === 0x1f) {
        result = fraction === 0 ? sign * Number.POSITIVE_INFINITY : Number.NaN;
      } else {
        result = sign * 2 ** (exponent - 15) * (1 + fraction / 1024);
      }
      HALF_CACHE[value] = result;
    }
    halfReady = true;
  }
  return HALF_CACHE[bits];
}

function pad(value: number, width = 2): string {
  return String(value).padStart(width, '0');
}

function isoDate(ms: number): string {
  return new Date(ms).toISOString().slice(0, 10);
}

function isoDateTime(ms: number): string {
  return new Date(ms).toISOString().replace('T', ' ').replace('Z', '');
}

function formatTimestamp(value: number, unit: 's' | 'ms' | 'us' | 'ns' | undefined): string {
  const divisor = unit === 's' ? 1e-3 : unit === 'us' ? 1e3 : unit === 'ns' ? 1e6 : 1;
  return isoDateTime(value / divisor);
}

function formatTimeOfDay(secondsOfDay: number): string {
  const total = Math.floor(secondsOfDay);
  const hours = Math.floor(total / 3600) % 24;
  const minutes = Math.floor(total / 60) % 60;
  const seconds = total % 60;
  return `${pad(hours)}:${pad(minutes)}:${pad(seconds)}`;
}

function decimalToString(bytes: Uint8Array, scale: number): string {
  let value = 0n;
  for (let index = bytes.length - 1; index >= 0; index -= 1) {
    value = (value << 8n) | BigInt(bytes[index]);
  }
  const bits = BigInt(bytes.length * 8);
  if (value >= 1n << (bits - 1n)) {
    value -= 1n << bits;
  }
  const negative = value < 0n;
  const digits = (negative ? -value : value).toString().padStart(scale + 1, '0');
  const integer = digits.slice(0, digits.length - scale) || '0';
  const fraction = scale > 0 ? `.${digits.slice(digits.length - scale)}` : '';
  return `${negative ? '-' : ''}${integer}${fraction}`;
}

function formatNumber(value: number, column: ColumnView): string {
  switch (column.logicalType) {
    case 'date32':
      return isoDate(value * 86_400_000);
    case 'date64':
      return isoDate(value);
    case 'timestamp':
      return formatTimestamp(value, column.typeMeta?.unit);
    case 'time32':
      return formatTimeOfDay(value);
    case 'time64':
      return formatTimeOfDay(value / (column.typeMeta?.unit === 'ns' ? 1e9 : 1e6));
    case 'float32':
    case 'float64':
      return Number.isFinite(value) ? String(Number(value.toPrecision(12))) : String(value);
    default:
      return String(value);
  }
}

function formatRaw(column: ColumnView, index: number): string {
  const buffers = column.raw?.buffers ?? [];
  const first = buffers[0];
  if (!first) {
    return `<${column.logicalType}>`;
  }
  const bytes = new Uint8Array(first);
  switch (column.logicalType) {
    case 'float16': {
      const view = new DataView(first);
      return String(halfToNumber(view.getUint16(index * 2, true)));
    }
    case 'decimal128':
      return decimalToString(bytes.subarray(index * 16, index * 16 + 16), column.typeMeta?.scale ?? 0);
    case 'decimal256':
      return decimalToString(bytes.subarray(index * 32, index * 32 + 32), column.typeMeta?.scale ?? 0);
    case 'binary': {
      const offsetsBuffer = buffers[1];
      if (!offsetsBuffer) {
        return `<binary ${bytes.length} B>`;
      }
      const offsets = new Int32Array(offsetsBuffer);
      const start = offsets[index];
      const end = offsets[index + 1];
      const slice = bytes.subarray(start, Math.min(end, start + 16));
      const hex = [...slice].map((byte) => byte.toString(16).padStart(2, '0')).join(' ');
      return `${end - start} B: ${hex}${end - start > 16 ? ' …' : ''}`;
    }
    default:
      return `<${column.logicalType}>`;
  }
}

export function isNullCell(column: ColumnView, rowIndex: number): boolean {
  return column.validity !== null && column.validity !== undefined && column.validity[rowIndex] === 0;
}

export function formatCell(column: ColumnView, rowIndex: number): string {
  if (isNullCell(column, rowIndex)) {
    return '';
  }
  if (column.utf8) {
    const { offsets, bytes } = column.utf8;
    return decoder.decode(bytes.subarray(offsets[rowIndex], offsets[rowIndex + 1]));
  }
  const values = column.values;
  if (values === null) {
    return formatRaw(column, rowIndex);
  }
  if (Array.isArray(values)) {
    return `<${column.logicalType}>`;
  }
  if (values instanceof BigInt64Array || values instanceof BigUint64Array) {
    return values[rowIndex].toString();
  }
  if (column.logicalType === 'bool' && values instanceof Uint8Array) {
    return values[rowIndex] === 0 ? 'false' : 'true';
  }
  return formatNumber(values[rowIndex], column);
}

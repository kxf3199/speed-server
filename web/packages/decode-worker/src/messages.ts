/**
 * Arrow IPC 逐消息解析（ADR-0001 v1.3.1 §5.4 实现 A）。
 *
 * DATA 帧不含 schema message，因此把「缓存的 schema message + 本帧
 * DictionaryBatch... + RecordBatch」拼成一个可解析缓冲交给 apache-arrow，
 * 得到与其它帧完全独立的 `Table`。
 */

import { tableFromIPC, type Schema, type Table } from 'apache-arrow';

/** 只含 schema message 的缓冲可解析出 0 行的 `Table`，取其 schema。 */
export function parseArrowSchema(schemaMessage: Uint8Array): Schema {
  return tableFromIPC(schemaMessage).schema;
}

export function concatBytes(left: Uint8Array, right: Uint8Array): Uint8Array {
  const joined = new Uint8Array(left.length + right.length);
  joined.set(left, 0);
  joined.set(right, left.length);
  return joined;
}

/** 帧独立解析：schema + 本帧全部消息 → 独立 RecordBatch 集合。 */
export function parseArrowTable(schemaMessage: Uint8Array, payload: Uint8Array): Table {
  return tableFromIPC(concatBytes(schemaMessage, payload));
}

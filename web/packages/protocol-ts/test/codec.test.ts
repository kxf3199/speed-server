import assert from 'node:assert/strict';
import test from 'node:test';

import { CODEC_ID } from '../src/generated/CodecId.ts';
import { codecIdFromName, codecNameFromId } from '../src/codec.ts';

test('CodecId 1/2/3 映射为 plain/dictionary/delta', () => {
  assert.equal(codecNameFromId(CODEC_ID.PLAIN), 'plain');
  assert.equal(codecNameFromId(CODEC_ID.DICTIONARY), 'dictionary');
  assert.equal(codecNameFromId(CODEC_ID.DELTA), 'delta');

  assert.equal(codecIdFromName('plain'), CODEC_ID.PLAIN);
  assert.equal(codecIdFromName('dictionary'), CODEC_ID.DICTIONARY);
  assert.equal(codecIdFromName('delta'), CODEC_ID.DELTA);
});

test('保留值 4 与未知 CodecId 硬报错，不降级 plain', () => {
  for (const id of [CODEC_ID.RLE, 0, 5, -1, 1.5, Number.NaN]) {
    assert.throws(() => codecNameFromId(id as number), RangeError, String(id));
  }
  for (const name of ['rle', 'plain2', '', 'PLAIN']) {
    assert.throws(() => codecIdFromName(name), RangeError, name);
  }
});

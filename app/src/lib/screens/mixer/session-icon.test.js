// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';

const icon = await import('./session-icon.js').catch(() => ({}));

test('PNG bytes are converted to an image data URL', () => {
  assert.equal(typeof icon.pngDataUrl, 'function');
  assert.equal(icon.pngDataUrl([137, 80, 78, 71, 13, 10, 26, 10, 0, 255]), 'data:image/png;base64,iVBORw0KGgoA/w==');
});

test('missing or invalid PNG data falls back safely', () => {
  for (const bytes of [null, undefined, [], [1, 2], [137, 80, 78, 71, 13, 10, 26, 10, 256]]) {
    assert.equal(icon.pngDataUrl(bytes), null);
  }
});

test('session names fall back to the executable then a localized placeholder', () => {
  assert.equal(icon.sessionName({ display_name: 'Browser', executable: 'browser.exe' }, 'Unknown'), 'Browser');
  assert.equal(icon.sessionName({ display_name: ' ', executable: 'C:\\Apps\\browser.exe' }, 'Unknown'), 'browser.exe');
  assert.equal(icon.sessionName({ display_name: '', executable: null }, 'Unknown'), 'Unknown');
});

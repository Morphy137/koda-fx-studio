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

test('system sessions across devices combine while applications remain separate', () => {
  const sessions = [{ pid: 0, endpoint_id: 'a', instance_id: '1', level: .3 }, { pid: 0, endpoint_id: 'a', instance_id: '2', level: .7 }, { pid: 0, endpoint_id: 'b', instance_id: '3', level: .2 }, { pid: 4, endpoint_id: 'a', instance_id: '4', level: .1 }];
  const grouped = icon.groupSessions(sessions);
  assert.equal(grouped.length, 2);
  assert.equal(grouped[0].level, .7);
  assert.equal(grouped[1].pid, 4);
});

test('resource-reference system sessions group with system sounds on the same device', () => {
  const grouped = icon.groupSessions([
    { pid: 0, endpoint_id: 'a', instance_id: '1', display_name: '', level: .2 },
    { pid: 25, endpoint_id: 'a', instance_id: '2', display_name: '@%SystemRoot%\\system32\\sounds.dll,-1', level: .8 },
  ]);
  assert.equal(grouped.length, 1);
  assert.equal(grouped[0].level, .8);
});

test('system sessions across outputs share a card and retain device names', () => {
  const grouped = icon.groupSessions([
    { pid: 0, endpoint_id: 'a', endpoint_name: 'Headphones', instance_id: '1', level: .2 },
    { pid: 25, endpoint_id: 'b', endpoint_name: 'Speakers', display_name: '@resource', instance_id: '2', level: .8 },
  ]);
  assert.equal(grouped.length, 1);
  assert.equal(grouped[0].endpoint_name, 'Headphones, Speakers');
  assert.equal(grouped[0].level, .8);
});

test('session names fall back to the executable then a localized placeholder', () => {
  assert.equal(icon.sessionName({ display_name: 'Browser', executable: 'browser.exe' }, 'Unknown'), 'Browser');
  assert.equal(icon.sessionName({ display_name: ' ', executable: 'C:\\Apps\\browser.exe' }, 'Unknown'), 'browser');
  assert.equal(icon.sessionName({ display_name: '@resource.dll,-42', executable: 'C:\\Apps\\player.exe' }, 'Unknown'), 'player');
  assert.equal(icon.sessionName({ display_name: '@resource.dll,-42' }, 'Unknown'), 'Unknown');
  assert.equal(icon.sessionName({ display_name: '', executable: null }, 'Unknown'), 'Unknown');
});

// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { groupSessions, pngDataUrl, sessionName } from './session-icon.js';

test('PNG bytes are converted to an image data URL', () => {
  assert.equal(pngDataUrl([137, 80, 78, 71, 13, 10, 26, 10, 0, 255]), 'data:image/png;base64,iVBORw0KGgoA/w==');
});

test('missing or invalid PNG data falls back safely', () => {
  for (const bytes of [null, undefined, [], [1, 2], [137, 80, 78, 71, 13, 10, 26, 10, 256]]) {
    assert.equal(pngDataUrl(bytes), null);
  }
});

test('all system sounds sessions become one card listing every output', () => {
  const grouped = groupSessions([
    { system_sounds: true, pid: 0, endpoint_id: 'a', endpoint_name: 'Headphones', instance_id: '1', display_name: '', level: 0.2 },
    { system_sounds: false, pid: 25, endpoint_id: 'b', endpoint_name: 'Speakers', instance_id: '2', display_name: '@%SystemRoot%\\System32\\AudioSrv.Dll,-202', level: 0.8 },
    { system_sounds: true, pid: 0, endpoint_id: 'a', endpoint_name: 'Headphones', instance_id: '3', display_name: '', level: 0.1 },
    { system_sounds: false, pid: 4, endpoint_id: 'a', endpoint_name: 'Headphones', instance_id: '4', executable: 'chrome.exe', display_name: 'Google Chrome', level: 0.1 },
  ]);
  assert.equal(grouped.length, 2);
  assert.equal(grouped[0].system, true);
  assert.deepEqual(grouped[0].devices, ['Headphones', 'Speakers']);
  assert.equal(grouped[0].level, 0.8);
  assert.equal(grouped[0].executable, null);
  assert.equal(grouped[1].system, false);
  assert.deepEqual(grouped[1].devices, ['Headphones']);
});

test('session names prefer the file description, then the executable without .exe', () => {
  assert.equal(sessionName({ display_name: 'Google Chrome', executable: 'chrome.exe' }, 'Unknown'), 'Google Chrome');
  assert.equal(sessionName({ display_name: ' ', executable: 'C:\\Apps\\Spotify.exe' }, 'Unknown'), 'Spotify');
  assert.equal(sessionName({ display_name: '@resource.dll,-42', executable: 'C:\\Apps\\player.exe' }, 'Unknown'), 'player');
  assert.equal(sessionName({ display_name: '@resource.dll,-42' }, 'Unknown'), 'Unknown');
  assert.equal(sessionName({ display_name: '', executable: null }, 'Unknown'), 'Unknown');
});

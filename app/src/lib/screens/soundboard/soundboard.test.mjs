import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createSoundboardMock } from '../../audio/soundboard-mock.ts';

test('imports supported file names and rejects unsupported files', () => {
  const board = createSoundboardMock();
  assert.equal(board.add('hello.WAV').name, 'hello.WAV');
  assert.throws(() => board.add('not-audio.txt'));
  assert.equal(board.sounds().length, 1);
});

test('validates trim bounds without changing existing settings', () => {
  const board = createSoundboardMock();
  const sound = board.add('voice.mp3');
  board.update(sound.id, { start: 1, end: 2, volume: 0.5, loop: true, shortcut: 'Ctrl+1' });
  assert.throws(() => board.update(sound.id, { start: 3 }));
  assert.throws(() => board.update(sound.id, { volume: 2 }));
  assert.deepEqual(board.sounds()[0], { ...sound, start: 1, end: 2, volume: 0.5, loop: true, shortcut: 'Ctrl+1' });
});

test('simulates independent triggers and stops without producing audio', () => {
  const board = createSoundboardMock();
  const a = board.add('a.ogg');
  const b = board.add('b.flac');
  board.trigger(a.id); board.trigger(b.id);
  assert.deepEqual(board.playing(), [a.id, b.id]);
  board.stop(a.id);
  assert.deepEqual(board.playing(), [b.id]);
  board.remove(b.id);
  assert.deepEqual(board.playing(), []);
  assert.throws(() => board.trigger(b.id));
});

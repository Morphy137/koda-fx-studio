// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as communications from './communications.js';

test('selection uses case-insensitive basenames and keeps Discord built in', async () => {
  assert.equal(communications.isCommunicationsApp('C:\\Apps\\DISCORD.EXE', []), true);
  assert.equal(communications.isCommunicationsApp('C:\\Apps\\Teams.exe', ['teams.EXE']), true);
  assert.deepEqual(communications.updateCommunications(['other.exe'], 'C:\\Apps\\Teams.exe', true), ['other.exe', 'Teams.exe']);
  assert.deepEqual(communications.updateCommunications(['teams.EXE', 'other.exe'], 'teams.exe', false), ['other.exe']);
  assert.deepEqual(communications.updateCommunications([], 'discord.exe', false), []);
});


test('mock command transport persists selection and emits snapshots', async () => {
  const { createCommunicationsMock } = await import('./communications.js');
  let emitted;
  const mock = createCommunicationsMock(value => { emitted = value; });
  assert.deepEqual(await mock.invoke('stream_safe_communications_get'), []);
  assert.deepEqual(await mock.invoke('stream_safe_communications_set', { executables: ['teams.exe'] }), ['teams.exe']);
  assert.deepEqual(emitted, ['teams.exe']);
  assert.deepEqual(await mock.invoke('stream_safe_communications_get'), ['teams.exe']);
});


test('mock selection survives transport recreation', async () => {
  const { createCommunicationsMock } = await import('./communications.js');
  let stored = [];
  const storage = { load: () => stored, save: value => { stored = value; } };
  const first = createCommunicationsMock(() => {}, storage);
  await first.invoke('stream_safe_communications_set', { executables: ['teams.exe'] });
  const second = createCommunicationsMock(() => {}, storage);
  assert.deepEqual(await second.invoke('stream_safe_communications_get'), ['teams.exe']);
});


test('only valid executable basenames can be marked', async () => {
  assert.equal(communications.canMarkCommunications(String.raw`C:\Apps\Teams.exe`), true);
  assert.equal(communications.canMarkCommunications(''), false);
  assert.equal(communications.canMarkCommunications('audio service'), false);
  assert.equal(communications.canMarkCommunications('discord.exe'), false);
});

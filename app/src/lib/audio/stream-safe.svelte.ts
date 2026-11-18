import { backendMode, invoke, listen } from './backend';
import { createStreamSafeController, fixMonitor } from './stream-safe.js';
import { mockSnapshot, setMockRoute } from './stream-safe-mock.js';
import { createCommunicationsMock, updateCommunications } from './communications.js';
import { soundboardApi } from './api';
import { engine } from './engine.svelte';
import { soundboard } from './soundboard.svelte';
import { reportError, toServiceError } from './errors';
import type { AudioDevice } from './types';

export type RouteNotRoutable = 'system_sounds' | 'own_app' | 'no_audio_context' | 'unsupported' | 'pending';
/** Per-app output state of a session: `override_id` is the app's own output (null = follows the Windows default). */
export interface StreamSafeRoute { routable: boolean; override_id: string | null; override_name: string | null; not_routable: RouteNotRoutable | null }
export interface RoutingTarget { id: string; name: string; is_virtual: boolean }
export interface StreamSafeRouting { status: 'pending' | 'supported' | 'unsupported'; build: number | null; variant: string | null; reason: string | null; targets: RoutingTarget[]; stream_mix: { second_cable: string | null; available: boolean } }
export interface StreamSafeSession { endpoint_id: string; endpoint_name: string; instance_id: string; pid: number; executable: string | null; display_name: string; system_sounds: boolean; icon_png: number[] | null; state: 'active' | 'inactive' | 'expired'; level: number; route: StreamSafeRoute }
export interface StreamSafeFinding { code: string; severity: 'info' | 'warning' | 'problem'; action: string; detail: string | null }
export interface StreamSafeSnapshot { stream_mode_active: boolean; cable_mode: 'exclusive' | 'shared' | 'unknown'; default_output_virtual: boolean | null; communications_output_virtual: boolean | null; communications_app_virtual: boolean | null; listen: boolean | null; default_output_id: string | null; devices: AudioDevice[]; device_error: string | null; sessions: StreamSafeSession[]; session_error: string | null; sessions_complete: boolean; enumeration_failures: string[]; communications_executables: string[]; routing: StreamSafeRouting; findings: StreamSafeFinding[] }

let scenario = 'warnings';
let mockMode = false;
let mockVoice = true;
let mockSoundboard = true;
let mockRouting: { status: StreamSafeRouting['status']; secondCable: boolean; overrides: Record<number, string> } = { status: 'supported', secondCable: false, overrides: {} };
let tick = 0;
let mockTimer: ReturnType<typeof setInterval> | undefined;
let mixerVisible = false;
const mockStorage = {
  load: (): string[] => {
    try { const value = JSON.parse(localStorage.getItem('stream-safe-communications') ?? '[]'); return Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : []; } catch { return []; }
  },
  save: (value: string[]) => { try { localStorage.setItem('stream-safe-communications', JSON.stringify(value)); } catch { /* storage can be unavailable */ } },
};
let mockSelected: string[] = backendMode === 'mock' ? mockStorage.load() : [];
const example = () => ({ ...mockSnapshot(scenario, mockMode, tick, mockVoice, mockSoundboard, mockRouting), communications_executables: [...mockSelected] }) as unknown as StreamSafeSnapshot;
let mockListener: ((snapshot: StreamSafeSnapshot) => void) | undefined;
const communicationsMock = createCommunicationsMock((selected) => { mockSelected = selected; mockListener?.(example()); }, mockStorage);
const communicationsCommand = (command: string, args?: { executables: string[] }) => backendMode === 'mock' ? communicationsMock.invoke(command, args) : invoke<string[]>(command, args);
const transport = {
  listen: async (cb: (snapshot: StreamSafeSnapshot) => void) => {
    if (backendMode !== 'mock') return listen<StreamSafeSnapshot>('stream-safe://snapshot', cb);
    mockListener = cb; mockTimer = setInterval(() => { tick += 0.4; mockListener?.(example()); }, 250); return () => { clearInterval(mockTimer); mockListener = undefined; };
  },
  visible: async (enabled: boolean) => { if (backendMode !== 'mock') await invoke('stream_safe_set_visible', { visible: enabled }); },
  snapshot: async () => backendMode === 'mock' ? example() : invoke<StreamSafeSnapshot>('stream_safe_snapshot'),
  toggle: async () => {
    if (backendMode === 'mock') { mockMode = !mockMode; return example(); }
    return invoke<StreamSafeSnapshot>('stream_safe_toggle_mode');
  },
  routeSet: async (pid: number, endpointId: string | null) => {
    if (backendMode === 'mock') { mockRouting = { ...mockRouting, overrides: setMockRoute(mockRouting.overrides, pid, endpointId, mockRouting.status) }; return example(); }
    return invoke<StreamSafeSnapshot>('stream_safe_routing_set', { pid, endpointId });
  },
  routeClear: async (pid: number) => {
    if (backendMode === 'mock') { mockRouting = { ...mockRouting, overrides: setMockRoute(mockRouting.overrides, pid, null, mockRouting.status) }; return example(); }
    return invoke<StreamSafeSnapshot>('stream_safe_routing_clear', { pid });
  },
  routeClearAll: async () => {
    if (backendMode === 'mock') { mockRouting = { ...mockRouting, overrides: {} }; return example(); }
    return invoke<StreamSafeSnapshot>('stream_safe_routing_clear_all');
  },
};
export const streamSafe = $state<{ status: 'unknown' | 'observed'; snapshot: StreamSafeSnapshot | null; busy: boolean; communications: string[] | null }>({ status: 'unknown', snapshot: null, busy: false, communications: null });
const controller = createStreamSafeController(transport, (next) => { streamSafe.status = next.status; streamSafe.snapshot = next.snapshot; if (Array.isArray(next.snapshot?.communications_executables)) streamSafe.communications = next.snapshot.communications_executables; });
/** Runs one routing command under the busy flag; the returned snapshot replaces the current one. */
async function runRouting(command: () => Promise<StreamSafeSnapshot>) {
  if (streamSafe.busy) return;
  streamSafe.busy = true;
  try { streamSafe.snapshot = await command(); } catch (error) { reportError(toServiceError(error)); } finally { streamSafe.busy = false; }
}
export const streamSafeUi = {
  start: async () => { mixerVisible = true; await Promise.all([controller.start(), (async () => { try { streamSafe.communications = await communicationsCommand('stream_safe_communications_get'); } catch (error) { streamSafe.communications = null; reportError(toServiceError(error)); } })()]); },
  stop: () => { mixerVisible = false; return controller.stop(); },
  toggle: async () => { if (streamSafe.busy) return; streamSafe.busy = true; try { await controller.toggle(); } finally { streamSafe.busy = false; } },
  background: () => {
    let stopped = false;
    const refresh = async () => {
      if (mixerVisible || stopped) return;
      try { const snapshot = await transport.snapshot(); if (!stopped && !mixerVisible) { streamSafe.snapshot = snapshot; streamSafe.status = 'observed'; } }
      catch { if (!stopped && !mixerVisible) { streamSafe.status = 'unknown'; streamSafe.snapshot = null; } }
    };
    void refresh();
    const timer = setInterval(refresh, 2000);
    return () => { stopped = true; clearInterval(timer); };
  },
  fix: async (action: string) => {
    if (streamSafe.busy) return;
    streamSafe.busy = true;
    try {
      await fixMonitor(action, { voice: (enabled) => engine.setMonitorEnabled(enabled), getMix: soundboardApi.mixGet, setMix: async (mix) => { soundboard.mix = await soundboardApi.mixSet(mix); } });
      if (backendMode === 'mock') { if (action === 'disable_voice_monitor') mockVoice = false; else mockSoundboard = false; }
      streamSafe.snapshot = await transport.snapshot();
    } catch (error) { reportError(toServiceError(error)); } finally { streamSafe.busy = false; }
  },
  markCommunications: async (executable: string, marked: boolean) => {
    if (streamSafe.busy || !streamSafe.communications) return;
    streamSafe.busy = true;
    try {
      const executables = updateCommunications(streamSafe.communications, executable, marked);
      streamSafe.communications = await communicationsCommand('stream_safe_communications_set', { executables });
    } catch (error) { reportError(toServiceError(error)); } finally { streamSafe.busy = false; }
  },
  /** Sends an app to another output (`null` = back to the Windows default). */
  setRoute: (pid: number, endpointId: string | null) => runRouting(() => transport.routeSet(pid, endpointId)),
  resetRoute: (pid: number) => runRouting(() => transport.routeClear(pid)),
  /** Resets EVERY app's output on the machine, including routes set in Windows settings. */
  resetAllRoutes: () => runRouting(() => transport.routeClearAll()),
  mock: backendMode === 'mock',
  get routingMode() { return mockRouting.status; },
  get secondCable() { return mockRouting.secondCable; },
  setRoutingMode: (status: StreamSafeRouting['status']) => { if (backendMode !== 'mock') return; mockRouting = { ...mockRouting, status }; mockListener?.(example()); },
  setSecondCable: (present: boolean) => { if (backendMode !== 'mock') return; mockRouting = { ...mockRouting, secondCable: present }; mockListener?.(example()); },
  get scenario() { return scenario; },
  setScenario: (value: string) => { if (backendMode !== 'mock') return; scenario = value; mockVoice = true; mockSoundboard = true; mockListener?.(example()); },
};

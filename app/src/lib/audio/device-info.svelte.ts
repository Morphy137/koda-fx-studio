// Loads the read-only details of the active microphone from the backend.
import { invoke } from "./backend";
import type { MicDeviceInfo } from "./device-info";

export type DeviceInfoState =
  | { status: "idle" }
  | { status: "loading" }
  | { status: "ready"; info: MicDeviceInfo }
  | { status: "unavailable" };

class DeviceInfoStore {
  state = $state.raw<DeviceInfoState>({ status: "idle" });
  #request = 0;

  /** Reads the details of one capture endpoint; a stale answer is dropped. */
  async load(endpointId: string | null): Promise<void> {
    const request = ++this.#request;
    if (endpointId === null) {
      this.state = { status: "idle" };
      return;
    }
    this.state = { status: "loading" };
    try {
      const info = await invoke<MicDeviceInfo>("device_mic_info", { endpointId });
      if (request === this.#request) this.state = { status: "ready", info };
    } catch {
      if (request === this.#request) this.state = { status: "unavailable" };
    }
  }
}

export const deviceInfo = new DeviceInfoStore();

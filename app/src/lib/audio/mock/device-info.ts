// Simulated device details: a K688 (profile), a USB condenser and a built-in array that
// reports almost nothing, so the preview shows full and "not reported" cases.
import type { MicDeviceInfo } from "../device-info";

const BLANK: Omit<MicDeviceInfo, "endpoint_id" | "name"> = {
  manufacturer: null,
  model: null,
  connection: null,
  bus: null,
  vendor_id: null,
  product_id: null,
  serial: null,
  firmware_revision: null,
  sample_rate: null,
  channels: null,
  bits_per_sample: null,
};

const BY_ENDPOINT: Record<string, Partial<MicDeviceInfo>> = {
  "{0.0.1.00000000}.{k688-capture}": {
    manufacturer: "FIFINE",
    model: "FIFINE K688",
    connection: "usb",
    bus: "USB",
    vendor_id: "3142",
    product_id: "0068",
    firmware_revision: "01.00",
    sample_rate: 48000,
    channels: 2,
    bits_per_sample: 16,
  },
  "{0.0.1.00000000}.{usb-condenser}": {
    manufacturer: "Samson Technologies",
    model: "Samson Q2U USB Microphone",
    connection: "usb",
    bus: "USB",
    vendor_id: "17A0",
    product_id: "0030",
    serial: "Q2U0042",
    firmware_revision: "02.01",
    sample_rate: 44100,
    channels: 1,
    bits_per_sample: 16,
  },
  "{0.0.1.00000000}.{realtek-array}": {
    model: "Microphone Array",
    connection: "other",
    bus: "HDAUDIO",
    sample_rate: 48000,
    channels: 2,
    bits_per_sample: 24,
  },
};

export function mockMicInfo(endpointId: string, name: string): MicDeviceInfo {
  return { endpoint_id: endpointId, name, ...BLANK, ...BY_ENDPOINT[endpointId] };
}

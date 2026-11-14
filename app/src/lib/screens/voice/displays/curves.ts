// Pure math behind the curve previews of the compressor and the saturation stage. They only
// illustrate the settings; the audio itself is processed by the backend.

/** Output level of a compressor with a soft knee for a given input level, all in dB. */
export function compressorOutputDb(inputDb: number, thresholdDb: number, ratio: number, kneeDb: number): number {
  const over = inputDb - thresholdDb;
  const slope = 1 / Math.max(ratio, 1) - 1;
  if (kneeDb > 0 && 2 * Math.abs(over) <= kneeDb) {
    const into = over + kneeDb / 2;
    return inputDb + (slope * into * into) / (2 * kneeDb);
  }
  return over <= 0 ? inputDb : thresholdDb + over / Math.max(ratio, 1);
}

/** Bias that makes the asymmetric character lean to one side of the waveform. */
const ASYMMETRIC_BIAS = 0.35;

/**
 * Output of the saturation stage for an input sample in -1..1: a tanh shaper (biased for the
 * asymmetric character) normalised so its larger peak lands on full scale, blended with the dry
 * signal by `mix` (0..1).
 */
export function shaperOutput(sample: number, driveDb: number, asymmetric: boolean, mix: number): number {
  const gain = Math.pow(10, driveDb / 20);
  const bias = asymmetric ? ASYMMETRIC_BIAS : 0;
  const shape = (x: number) => Math.tanh(gain * x + bias) - Math.tanh(bias);
  const peak = Math.max(Math.abs(shape(1)), Math.abs(shape(-1)));
  return mix * (shape(sample) / peak) + (1 - mix) * sample;
}

/** SVG path through `count + 1` evenly spaced samples of `fn` over [from, to]. */
export function samplePath(
  fn: (x: number) => number,
  from: number,
  to: number,
  count: number,
  project: (x: number, y: number) => [number, number],
): string {
  let path = "";
  for (let index = 0; index <= count; index++) {
    const x = from + ((to - from) * index) / count;
    const [px, py] = project(x, fn(x));
    path += `${index === 0 ? "M" : "L"}${px.toFixed(2)} ${py.toFixed(2)}`;
  }
  return path;
}

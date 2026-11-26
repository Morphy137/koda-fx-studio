// The icon set: flat, slightly chunky, rounded, on a 24x24 grid.
// `stroke` paths are drawn as 2 px rounded lines; `fill` paths are solid shapes that
// get a 1.5 px rounded outline in the same colour (see Icon.svelte). Everything uses
// currentColor.

export interface IconShape {
  stroke?: string;
  fill?: string;
}

/** Closed circle as a path (two arcs). */
function circle(cx: number, cy: number, r: number): string {
  return `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0z`;
}

/** Rounded rectangle as a path. */
function rect(x: number, y: number, w: number, h: number, r: number): string {
  return `M${x + r} ${y}h${w - 2 * r}a${r} ${r} 0 0 1 ${r} ${r}v${h - 2 * r}a${r} ${r} 0 0 1 ${-r} ${r}h${-(w - 2 * r)}a${r} ${r} 0 0 1 ${-r} ${-r}v${-(h - 2 * r)}a${r} ${r} 0 0 1 ${r} ${-r}z`;
}

const SPEAKER = "M4 9.5v5h3.5L12 18.5v-13L7.5 9.5z";
const SPARKLE = (cx: number, cy: number, r: number) =>
  `M${cx} ${cy - r}l${r * 0.3} ${r * 0.7}l${r * 0.7} ${r * 0.3}l${-r * 0.7} ${r * 0.3}l${-r * 0.3} ${r * 0.7}l${-r * 0.3} ${-r * 0.7}l${-r * 0.7} ${-r * 0.3}l${r * 0.7} ${-r * 0.3}z`;
const ARROW_HEAD_RIGHT = "M14 6l6 6-6 6";
const GEAR =
  "M10.08 4.85L10.47 2.32L13.53 2.32L13.92 4.85A7.4 7.4 0 0 1 15.70 5.59L17.76 4.07L19.93 6.24L18.41 8.30A7.4 7.4 0 0 1 19.15 10.08L21.68 10.47L21.68 13.53L19.15 13.92A7.4 7.4 0 0 1 18.41 15.70L19.93 17.76L17.76 19.93L15.70 18.41A7.4 7.4 0 0 1 13.92 19.15L13.53 21.68L10.47 21.68L10.08 19.15A7.4 7.4 0 0 1 8.30 18.41L6.24 19.93L4.07 17.76L5.59 15.70A7.4 7.4 0 0 1 4.85 13.92L2.32 13.53L2.32 10.47L4.85 10.08A7.4 7.4 0 0 1 5.59 8.30L4.07 6.24L6.24 4.07L8.30 5.59A7.4 7.4 0 0 1 10.08 4.85z";

export const ICONS = {
  home: { stroke: "M3.5 11 12 4l8.5 7M6 9.5V19a1 1 0 0 0 1 1h3.5v-5h3v5H17a1 1 0 0 0 1-1V9.5" },
  microphone: {
    fill: "M12 3a3 3 0 0 0-3 3v5a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3z",
    stroke: "M6 11a6 6 0 0 0 12 0M12 17v4M9 21h6",
  },
  "microphone-off": {
    stroke:
      "M15 9.3V6a3 3 0 0 0-5.9-.8M9 9v2a3 3 0 0 0 5 2.2M6 11a6 6 0 0 0 9.6 4.8M18 11c0 .8-.2 1.5-.5 2.2M12 17v4M9 21h6M4 4l16 16",
  },
  sliders: {
    stroke: "M6 4v5M6 15v5M12 4v1M12 11v9M18 4v9M18 19v1",
    fill: `${circle(6, 12, 2)}${circle(12, 8, 2)}${circle(18, 16, 2)}`,
  },
  wand: {
    stroke: "M4.5 19.5 13 11M6 4.5v3M4.5 6h3",
    fill: SPARKLE(17, 7, 4.5),
  },
  pads: {
    fill: `${rect(4, 4, 6, 6, 1.5)}${rect(14, 14, 6, 6, 1.5)}`,
    stroke: `${rect(14, 4, 6, 6, 1.5)}${rect(4, 14, 6, 6, 1.5)}`,
  },
  faders: {
    stroke: "M6 3v18M12 3v18M18 3v18",
    fill: `${rect(4, 14, 4, 3, 1)}${rect(10, 6, 4, 3, 1)}${rect(16, 10, 4, 3, 1)}`,
  },
  usb: {
    stroke: "M12 19V6M12 15l-4-2.5v-1.5M12 11.5l4-2.5v-1",
    fill: `M12 3l2 3h-4z${circle(8, 9.5, 1)}M15 5.8h2.5v2.5H15z${circle(12, 19.5, 1.5)}`,
  },
  gear: { stroke: `${GEAR}${circle(12, 12, 3)}` },
  palette: {
    stroke:
      "M12 3a9 9 0 1 0 0 18c1.4 0 2-1 2-2s-.5-1.6-.5-2.6c0-1 .8-1.6 1.8-1.6H18a3 3 0 0 0 3-3A9 9 0 0 0 12 3z",
    fill: `${circle(7.8, 11.5, 0.5)}${circle(10, 7.4, 0.5)}${circle(14.8, 7.4, 0.5)}`,
  },
  globe: { stroke: `${circle(12, 12, 9)}M3 12h18M12 3c3.2 3 3.2 15 0 18M12 3c-3.2 3-3.2 15 0 18` },
  power: { stroke: "M12 3v8M6.3 6.8a8 8 0 1 0 11.4 0" },
  play: { fill: "M8 6v12l10-6z" },
  stop: { fill: rect(6.5, 6.5, 11, 11, 1.5) },
  record: { fill: circle(12, 12, 6.5) },
  pause: { fill: `${rect(7, 6, 3, 12, 1)}${rect(14, 6, 3, 12, 1)}` },
  "volume-off": { fill: SPEAKER, stroke: "M16 9.5l5 5M21 9.5l-5 5" },
  volume: { fill: SPEAKER, stroke: "M15.5 9a4 4 0 0 1 0 6M18.3 6.3a8 8 0 0 1 0 11.4" },
  // The sound coming back from the speaker, cut: echo cancellation.
  "echo-cancel": { fill: SPEAKER, stroke: "M15.5 9a4 4 0 0 1 0 6M18.3 6.3a8 8 0 0 1 0 11.4M14.5 20.5l7-17" },
  headphones: {
    stroke: "M4 15v-3a8 8 0 0 1 16 0v3",
    fill: `${rect(4, 14.5, 4, 6, 1.5)}${rect(16, 14.5, 4, 6, 1.5)}`,
  },
  "noise-gate": { stroke: "M3 9h18M6 19v-3M10 19v-4M14 19V5M18 19V7" },
  denoise: {
    stroke: "M3 15c2-4 4-4 6 0s4 4 6 0 2-2 3-2.4",
    fill: SPARKLE(18, 7, 4.5),
  },
  equalizer: {
    fill: `${rect(5, 11, 3, 8, 1)}${rect(10.5, 4, 3, 15, 1)}${rect(16, 8, 3, 11, 1)}`,
  },
  compressor: { stroke: "M12 3v6M9 6.5l3 3 3-3M12 21v-6M9 17.5l3-3 3 3M4 12h16" },
  "de-esser": {
    stroke:
      "M16 7c-.9-1.5-2.4-2.3-4-2.3-2.2 0-3.8 1.1-3.8 2.8 0 4 7.6 2.3 7.6 6.4 0 1.8-1.7 3-3.8 3-1.7 0-3.2-.7-4.2-2.2M3 12h2M19 12h2",
  },
  saturation: {
    stroke:
      "M12 3c.5 3.5 5.5 5.5 5.5 11a5.5 5.5 0 0 1-11 0c0-2.2 1-3.7 2-4.7.2 1.5.9 2.2 1.7 2.7C10 8.7 10.8 5.5 12 3z",
  },
  limiter: { stroke: "M3 5.5h18M6 19v-9M10 19V8M14 19V8M18 19v-6" },
  gain: { stroke: "M5 4.5v15L19.5 12zM9 12h4M11 10v4" },
  spectrum: {
    fill: `${rect(4, 13, 3, 7, 1)}${rect(8.5, 6, 3, 14, 1)}${rect(13, 9, 3, 11, 1)}${rect(17.5, 4, 3, 16, 1)}`,
  },
  waveform: { stroke: "M4 10v4M8 6v12M12 3v18M16 7v10M20 10v4" },
  clock: { stroke: `${circle(12, 12, 9)}M12 7v5l3.5 2` },
  save: {
    stroke: "M5 4h11l3 3v12a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1zM8 4v5h7V4M8 20v-6h8v6",
  },
  "folder-open": {
    stroke:
      "M3.5 18.5V6.5A1.5 1.5 0 0 1 5 5h4l2 2.5h6.5A1.5 1.5 0 0 1 19 9v1.5M3.5 18.5 6 11.5a1.5 1.5 0 0 1 1.4-1h13.2a1 1 0 0 1 1 1.3l-2.1 6.2a1.5 1.5 0 0 1-1.4 1H4.5a1 1 0 0 1-1-.5z",
  },
  import: {
    stroke: "M12 3v12M7.5 10.5 12 15l4.5-4.5M4 17v2.5A1.5 1.5 0 0 0 5.5 21h13a1.5 1.5 0 0 0 1.5-1.5V17",
  },
  export: {
    stroke: "M12 15V3M7.5 7.5 12 3l4.5 4.5M4 17v2.5A1.5 1.5 0 0 0 5.5 21h13a1.5 1.5 0 0 0 1.5-1.5V17",
  },
  trash: {
    stroke:
      "M4 6.5h16M9 6.5V4.5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2M6.5 6.5l.8 13a1.5 1.5 0 0 0 1.5 1.4h6.4a1.5 1.5 0 0 0 1.5-1.4l.8-13M10 11v6M14 11v6",
  },
  pencil: {
    stroke:
      "M4 20l1-4.5L16.5 4a1.9 1.9 0 0 1 2.7 0l.8.8a1.9 1.9 0 0 1 0 2.7L8.5 19zM14.5 6l3.5 3.5",
  },
  copy: { stroke: `${rect(9, 9, 11, 11, 2)}M15 9V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h3` },
  plus: { stroke: "M12 5v14M5 12h14" },
  minus: { stroke: "M5 12h14" },
  close: { stroke: "M6 6l12 12M18 6 6 18" },
  check: { stroke: "M5 12.5l4.5 4.5L19 7.5" },
  "chevron-up": { stroke: "M6 15l6-6 6 6" },
  "chevron-down": { stroke: "M6 9l6 6 6-6" },
  "chevron-left": { stroke: "M15 6l-6 6 6 6" },
  "chevron-right": { stroke: "M9 6l6 6-6 6" },
  "arrow-up": { stroke: "M12 20V4M6 10l6-6 6 6" },
  "arrow-down": { stroke: "M12 4v16M6 14l6 6 6-6" },
  "arrow-left": { stroke: "M20 12H4M10 6l-6 6 6 6" },
  "arrow-right": { stroke: `M4 12h16${ARROW_HEAD_RIGHT}` },
  "drag-handle": {
    fill: [9, 15]
      .flatMap((x) => [6, 12, 18].map((y) => circle(x, y, 0.6)))
      .join(""),
  },
  "more-horizontal": { fill: [5, 12, 19].map((x) => circle(x, 12, 0.8)).join("") },
  "more-vertical": { fill: [5, 12, 19].map((y) => circle(12, y, 0.8)).join("") },
  info: { stroke: `${circle(12, 12, 9)}M12 11v5`, fill: circle(12, 7.8, 0.4) },
  warning: { stroke: "M12 3.8 2.8 19.8a.9.9 0 0 0 .8 1.2h16.8a.9.9 0 0 0 .8-1.2zM12 10v4.5", fill: circle(12, 17.6, 0.4) },
  error: { stroke: `${circle(12, 12, 9)}M9 9l6 6M15 9l-6 6` },
  lock: {
    stroke: `${rect(5, 10.5, 14, 10, 2.5)}M8 10.5V8a4 4 0 0 1 8 0v2.5`,
    fill: circle(12, 15.5, 0.6),
  },
  refresh: { stroke: "M20 11a8 8 0 0 0-14.3-4M4 4v4h4M4 13a8 8 0 0 0 14.3 4M20 20v-4h-4" },
  search: { stroke: `${circle(10.5, 10.5, 6.5)}M15.5 15.5l5 5` },
  filter: { stroke: "M3.5 5h17l-6.5 7.5V19l-4-2v-4.5z" },
  pin: { stroke: "M9 4h6l-1 5 3.5 3.5h-11L10 9zM12 12.5V20" },
  "window-minimize": { stroke: "M6 17h12" },
  "window-maximize": { stroke: rect(5.5, 5.5, 13, 13, 2.5) },
  "window-restore": { stroke: `${rect(5.5, 9.5, 9, 9, 2)}M9.5 9.5V8a2.5 2.5 0 0 1 2.5-2.5h4A2.5 2.5 0 0 1 18.5 8v4a2.5 2.5 0 0 1-2.5 2.5h-1.5` },
  "window-close": { stroke: "M6 6l12 12M18 6 6 18" },
  tray: {
    stroke:
      "M4 14l2.5-8.4A1.5 1.5 0 0 1 8 4.5h8a1.5 1.5 0 0 1 1.5 1.1L20 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18.5zM4 14h4.5l1 2h5l1-2H20",
  },
  keyboard: {
    stroke: `${rect(2.5, 6, 19, 12, 3)}M6.5 10h.01M10.5 10h.01M14 10h.01M17.5 10h.01M8 14h8`,
  },
  sun: {
    stroke: `${circle(12, 12, 4)}M12 2.5v2.5M12 19v2.5M2.5 12H5M19 12h2.5M5.3 5.3l1.8 1.8M16.9 16.9l1.8 1.8M18.7 5.3l-1.8 1.8M7.1 16.9l-1.8 1.8`,
  },
  moon: { stroke: "M20 14.5A8.5 8.5 0 0 1 9.5 4 8.5 8.5 0 1 0 20 14.5z" },
  star: {
    stroke: "M12 3.5l2.6 5.3 5.9.8-4.3 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8-4.3-4.1 5.9-.8z",
  },
  "star-filled": {
    fill: "M12 3.8l2.5 5 5.5.8-4 3.9.9 5.5-4.9-2.6-4.9 2.6.9-5.5-4-3.9 5.5-.8z",
  },
  "fx-master": {
    fill: `${SPARKLE(10.5, 12, 6.2)}${SPARKLE(18.5, 6.5, 2.6)}${SPARKLE(18.5, 17.5, 2.2)}`,
  },
  "fx-pitch": {
    stroke: "M4.5 10v4M8 6.5v11M11.5 9.5v5M17.5 5v14M15 7.5 17.5 5 20 7.5M15 16.5 17.5 19 20 16.5",
  },
  "fx-autotune": {
    stroke: "M10.1 17.5V6l8-2v12M10.1 9.6l8-2",
    fill: `${circle(7.8, 17.5, 2.3)}${circle(15.8, 16, 2.3)}`,
  },
  "fx-vocoder": {
    stroke: "M3 19l4.2-9v9l4.2-9v9l4.2-9v9l4.2-9M6 3.5v3M10 4.5v1.5M14 3v4M18 4v2",
  },
  "fx-ringmod": {
    stroke: `${circle(9.2, 12, 5.5)}${circle(14.8, 12, 5.5)}`,
    fill: circle(12, 12, 1.1),
  },
  "fx-bitcrusher": {
    stroke: "M3 15h3v-5h3V6h3v12h3v-6h3v-3h3",
  },
  "fx-radio": {
    stroke: `${rect(5.5, 9, 9.5, 11.5, 2)}M8.5 9V3.5M18 6.8a4.8 4.8 0 0 1 0 5.4M20.2 4.6a7.8 7.8 0 0 1 0 9.8M8 13h4.5M8 16h4.5`,
  },
  "fx-delay": {
    stroke: `${circle(7.8, 12, 4.3)}M12.8 7.8a4.3 4.3 0 0 1 0 8.4M16.5 8.8a3.8 3.8 0 0 1 0 6.4`,
    fill: circle(7.8, 12, 0.9),
  },
  "fx-reverb": {
    stroke:
      "M7 8.5c-1.6 2-1.6 5 0 7M17 8.5c1.6 2 1.6 5 0 7M4.5 5.8c-2.4 3.6-2.4 8.8 0 12.4M19.5 5.8c2.4 3.6 2.4 8.8 0 12.4",
    fill: circle(12, 12, 1.6),
  },
  "fx-harmonizer": {
    stroke: "M7 18V7l11-2v11M7 11l11-2",
    fill: `${circle(5.5, 18, 2)}${circle(16.5, 16, 2)}${circle(11, 14, 1.6)}`,
  },
  "fx-chorus": {
    stroke: "M3.5 9c2.2-3.5 4.8-3.5 7 0s4.8 3.5 7 0M6.5 15c2.2-3.5 4.8-3.5 7 0s4.8 3.5 7 0",
  },
  "fx-whisper": {
    stroke: "M4 9h9.5a2.5 2.5 0 1 0-2.5-2.5M4 13h13a2.5 2.5 0 1 1-2.5 2.5M4 17h7.5",
  },
  "fx-distortion": {
    stroke: "M3 16h3l2.5-10 3 12 3-12 2.5 10h4M5 4.5h14M5 19.5h14",
  },
  "fx-spatial-8d": {
    stroke: "M12 12c-2.5-3.5-6.5-3.5-6.5 0s4 3.5 6.5 0 6.5-3.5 6.5 0-4 3.5-6.5 0z",
    fill: circle(12, 12, 1.3),
  },
  "fx-underwater": {
    stroke: "M3.5 7.5c2-2 4-2 6 0s4 2 6 0 3-1.5 5-.5",
    fill: `${circle(8, 14, 1.5)}${circle(14.5, 12.5, 1.1)}${circle(11.5, 18, 1.8)}`,
  },
  "fx-shimmer": {
    stroke: "M5 17c1.8-4 4.2-4 6 0s4.2 4 6 0",
    fill: `${SPARKLE(12, 7.5, 4)}${SPARKLE(6.5, 9.5, 2.2)}${SPARKLE(17.5, 9.5, 2.2)}`,
  },
  "fx-reverse-echo": {
    stroke: "M11 12H3.5M7.5 8l-4 4 4 4M14.5 7.5a5.5 5.5 0 0 1 0 9M18 5.5a8.5 8.5 0 0 1 0 13",
  },
  "fx-vintage-tape": {
    stroke: `${rect(3, 5.5, 18, 13, 2.5)}M7.5 18.5l2-3h5l2 3`,
    fill: `${circle(8.2, 11.5, 1.6)}${circle(15.8, 11.5, 1.6)}`,
  },
  "fx-packet-loss": {
    stroke: "M4 16v-3M8 16v-6M12 7v2M12 14v2M16 16V6M20 11v5M10.5 4.5l3 3M13.5 4.5l-3 3",
  },
  "fx-cyber-sweep": {
    stroke: "M3.5 14.5c3-8 6.5-8 9.5 0s6.5 8 7.5 0M3.5 9.5c3 8 6.5 8 9.5 0s6.5-8 7.5 0",
  },
  "fx-tremolo": {
    stroke: "M4 11v2M7.2 8v8M10.4 5v14M13.6 9.5v5M16.8 6.5v11M20 10.5v3",
  },
  "fx-bleep": {
    fill: SPEAKER,
    stroke: "M15.5 9.5l5 5M20.5 9.5l-5 5M18 8.5v7M14.5 12h7",
  },
  "fx-stutter": {
    stroke: "M4.5 6v12M8.5 6v12M12.5 6v12M16 12h4.5M18 9l2.5 3-2.5 3",
  },
  "fx-wobble": {
    stroke: "M3.5 13.5c1.5-5 3.5 4 5.5-2s3.5 6 5.5-1 3.5 4 6-1",
  },
  "fx-voice-synth": {
    stroke: "M3.5 15.5h3.5v-7h4v7h4v-7h5.5",
  },
  "char-none": {
    stroke: `${circle(12, 12, 8.5)}M6.5 17.5 17.5 6.5`,
  },
  "char-high": {
    stroke: "M12 19V6M6.5 11.5 12 6l5.5 5.5M7 21h10",
  },
  "char-deep": {
    stroke: "M12 5v13M6.5 12.5 12 18l5.5-5.5M7 3h10",
  },
  "char-chipmunk": {
    stroke:
      "M5.5 8.5a2.8 2.8 0 0 1 4.8-2M18.5 8.5a2.8 2.8 0 0 0-4.8-2M7.5 8.5c2-1.2 7-1.2 9 0 2 1.2 3.5 3.5 3.5 5.8 0 3.2-3.2 5.2-8 5.2s-8-2-8-5.2c0-2.3 1.5-4.6 3.5-5.8zM11 16.5v1.8h2v-1.8",
    fill: `${circle(9.5, 12.5, 0.5)}${circle(14.5, 12.5, 0.5)}M11.2 14.5h1.6l-.8 1z`,
  },
  "char-giant": {
    stroke: "M6 5h12l1.5 6.5L17.5 19.5h-11L4.5 11.5zM7.5 10l4.5 1.5L16.5 10M9.5 16h5",
    fill: `${circle(9, 12.5, 0.5)}${circle(15, 12.5, 0.5)}`,
  },
  "char-demon": {
    stroke:
      "M6.5 9C5 6 5.5 3.5 7.5 3c-.2 2 .8 3.5 2.2 4.3M17.5 9c1.5-3 1-5.5-1-6 .2 2-.8 3.5-2.2 4.3M6.5 9c1.8-.8 3.6-1 5.5-1s3.7.2 5.5 1c.8 2.5.8 5.2-.5 7.5L12 20.5 7 16.5C5.7 14.2 5.7 11.5 6.5 9zM8.5 12l2.5 1M15.5 12l-2.5 1M9.5 16c1.5 1.2 3.5 1.2 5 0",
  },
  "char-alien": {
    stroke: "M12 3.5c4.5 0 7.5 3 7.5 7.2 0 4.5-4.2 9.8-7.5 9.8S4.5 15.2 4.5 10.7C4.5 6.5 7.5 3.5 12 3.5zM10.8 16.8h2.4",
    fill: "M7.2 10.6c1.4-.4 2.8.8 2.8 2.2-.8.6-2.4-.2-2.8-2.2zM16.8 10.6c-1.4-.4-2.8.8-2.8 2.2.8.6 2.4-.2 2.8-2.2z",
  },
  "char-ghost": {
    stroke: "M5.5 19.5V11a6.5 6.5 0 0 1 13 0v8.5l-2.2-1.8-2.1 1.8-2.2-1.8-2.2 1.8-2.1-1.8z",
    fill: `${circle(9.8, 11, 0.6)}${circle(14.2, 11, 0.6)}${circle(12, 14.5, 0.7)}`,
  },
  "char-robot": {
    stroke: `${rect(5, 6.5, 14, 13, 2.5)}M12 6.5V3.5M3 11.5v3M21 11.5v3M8.5 16h7M10.5 14.8v2.4M13.5 14.8v2.4`,
    fill: `${circle(12, 3.2, 0.6)}${circle(9.2, 11.5, 0.6)}${circle(14.8, 11.5, 0.6)}`,
  },
  "char-child": {
    stroke: `${circle(12, 13, 7)}M10 6.3c.8-2.2 3.2-2.2 4 0M9 15.2c1.5 1.8 4.5 1.8 6 0`,
    fill: `${circle(9.5, 12, 0.5)}${circle(14.5, 12, 0.5)}`,
  },
  "char-elder": {
    stroke: `M5.5 10.5a6.5 6.5 0 0 1 13 0v1.5c0 4.5-2.9 8.5-6.5 8.5S5.5 16.5 5.5 12z${circle(9.2, 10.5, 2.2)}${circle(14.8, 10.5, 2.2)}M11.4 10.5h1.2M8 15.6c1.4-1.4 2.8-1.4 4-.2 1.2-1.2 2.6-1.2 4 .2`,
  },
  "char-radio": {
    stroke: `${rect(3.5, 7.5, 17, 12.5, 2.5)}M7 7.5l9-4${circle(9, 13.8, 3)}M14.5 11.8h3M14.5 15.8h3`,
  },
  "char-megaphone": {
    stroke: "M4 10.5v3l10.5 4.5V6zM7.5 14l1.5 5h2.5l-1.2-4.2M17.5 9.5a3.8 3.8 0 0 1 0 5M19.8 7.5a6.8 6.8 0 0 1 0 9",
  },
  "char-synth": {
    stroke: `${rect(3.5, 6, 17, 12, 2.5)}M3.5 14h17M7.5 14v4M11 14v4M14.5 14v4M17.5 14v4M7 10h2.5M13 10h4`,
  },
  "char-tuned": {
    stroke: "M8.5 3.5v8a3.5 3.5 0 0 0 7 0v-8M12 15v5.5M10 20.5h4",
  },
  bolt: { fill: "M13 3 6 13.5h5.5L10.5 21 18 10.5h-5.5z" },
  heart: { fill: "M12 20s-7.5-4.6-7.5-10A4.3 4.3 0 0 1 12 7.6 4.3 4.3 0 0 1 19.5 10c0 5.4-7.5 10-7.5 10z" },
  music: {
    stroke: "M9 18V5.5l10-2V16M9 9l10-2",
    fill: `${circle(6.5, 18, 2.5)}${circle(16.5, 16, 2.5)}`,
  },
  bell: { stroke: "M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 1.5h-15zM10 20.5h4" },
  smile: {
    stroke: `${circle(12, 12, 9)}M8.5 14.5c1.8 2 5.2 2 7 0`,
    fill: `${circle(9, 10, 0.8)}${circle(15, 10, 0.8)}`,
  },
  flame: { stroke: "M12 3c1 3.5 5.5 5.5 5.5 10.5a5.5 5.5 0 0 1-11 0c0-2 1-3.5 2-4.5.2 1.5 1 2.2 1.8 2.5C10 8.5 10.5 5.5 12 3z" },
  rocket: {
    stroke: "M12 3c3.5 2.5 5 6 4.5 10l-2 2.5h-5L7.5 13C7 9 8.5 5.5 12 3zM9.5 15.5 7 18.5l-2.5.5.5-2.5 2.5-1.5M14.5 15.5l2.5 3 2.5.5-.5-2.5-2.5-1.5M10 19.5l2 2 2-2",
    fill: circle(12, 9.5, 1.5),
  },
  cloud: { stroke: "M7 18.5a4 4 0 0 1-.6-7.9A5.5 5.5 0 0 1 17 9.5a4.5 4.5 0 0 1 .5 9z" },
} satisfies Record<string, IconShape>;

export type IconName = keyof typeof ICONS;
export const ICON_NAMES = Object.keys(ICONS) as IconName[];

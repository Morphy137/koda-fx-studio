// The interactive tour: its stops across the app and the pure helpers of the coach mark
// (keyboard, step bounds, where the card goes next to the highlighted element).

/**
 * One stop. `target` is the value of a `data-tour` attribute on a real element of `path`;
 * `tryIt` names an optional small action the card offers.
 * @typedef {{id: string, path: string, target: string, tryIt?: 'start_engine' | 'speak' | 'monitor_fx' | 'play_clip'}} TourStep
 */

/** @type {readonly TourStep[]} */
export const TOUR_STEPS = Object.freeze([
  { id: 'transport', path: '/', target: 'transport', tryIt: 'start_engine' },
  { id: 'meter', path: '/', target: 'input-meter', tryIt: 'speak' },
  { id: 'presets', path: '/', target: 'presets' },
  { id: 'voice', path: '/voice', target: 'voice-chain' },
  { id: 'effects', path: '/effects', target: 'characters', tryIt: 'monitor_fx' },
  { id: 'catalog', path: '/effects', target: 'effects-catalog' },
  { id: 'soundboard', path: '/soundboard', target: 'pads', tryIt: 'play_clip' },
  { id: 'stream_safe', path: '/mixer', target: 'stream-safe' },
  { id: 'device', path: '/device', target: 'devices' },
  { id: 'settings', path: '/settings', target: 'settings' },
]);

/** @param {number} index @param {number} [count] */
export function clampStep(index, count = TOUR_STEPS.length) {
  return Math.min(Math.max(index, 0), count - 1);
}

/**
 * The tour command for a key, or null to let the key do what it normally does. Enter is left to
 * the focused button.
 * @param {{key: string, altKey?: boolean, ctrlKey?: boolean, metaKey?: boolean}} event
 * @returns {'next' | 'prev' | 'exit' | 'first' | 'last' | null}
 */
export function tourKey(event) {
  if (event.altKey || event.ctrlKey || event.metaKey) return null;
  switch (event.key) {
    case 'Escape':
      return 'exit';
    case 'ArrowRight':
    case 'ArrowDown':
      return 'next';
    case 'ArrowLeft':
    case 'ArrowUp':
      return 'prev';
    case 'Home':
      return 'first';
    case 'End':
      return 'last';
    default:
      return null;
  }
}

/** Space kept between the highlighted element, the card and the window edges, in px. */
const GAP = 12;

/**
 * Where the card goes: below the element if it fits, else above, else beside it, else centred
 * over the bottom of the window (tiny windows). Always kept inside the viewport.
 * @param {{top: number, left: number, width: number, height: number} | null} target
 * @param {{width: number, height: number}} card
 * @param {{width: number, height: number}} viewport
 * @returns {{top: number, left: number, side: 'below' | 'above' | 'right' | 'left' | 'center'}}
 */
export function placeCard(target, card, viewport) {
  /** @param {number} x */
  const clampX = (x) => Math.min(Math.max(x, GAP), Math.max(GAP, viewport.width - card.width - GAP));
  /** @param {number} y */
  const clampY = (y) => Math.min(Math.max(y, GAP), Math.max(GAP, viewport.height - card.height - GAP));
  if (!target) {
    return { top: clampY((viewport.height - card.height) / 2), left: clampX((viewport.width - card.width) / 2), side: 'center' };
  }
  const bottom = target.top + target.height;
  const right = target.left + target.width;
  const alignedLeft = clampX(target.left);
  if (bottom + GAP + card.height + GAP <= viewport.height) return { top: bottom + GAP, left: alignedLeft, side: 'below' };
  if (target.top - GAP - card.height >= GAP) return { top: target.top - GAP - card.height, left: alignedLeft, side: 'above' };
  if (right + GAP + card.width + GAP <= viewport.width) return { top: clampY(target.top), left: right + GAP, side: 'right' };
  if (target.left - GAP - card.width >= GAP) return { top: clampY(target.top), left: target.left - GAP - card.width, side: 'left' };
  return { top: clampY(viewport.height - card.height - GAP), left: clampX((viewport.width - card.width) / 2), side: 'center' };
}

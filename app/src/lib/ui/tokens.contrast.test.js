// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const THEMES = ['retro-cream', 'midnight-mod', 'mint-soda', 'sunset-tape', 'mono-ink'];
const HUES = ['red', 'orange', 'yellow', 'green', 'blue', 'purple'];

const css = readFileSync(new URL('./tokens.css', import.meta.url), 'utf8');

/** Hex custom properties declared in the block of one theme. */
function themeTokens(theme) {
  const open = `[data-theme="${theme}"] {`;
  const start = css.indexOf(open);
  assert.notEqual(start, -1, `tokens.css has no block for ${theme}`);
  const block = css.slice(start + open.length, css.indexOf('}', start));
  return Object.fromEntries([...block.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6});/gi)].map((match) => [match[1], match[2]]));
}

/** WCAG relative luminance of a `#rrggbb` colour. */
function luminance(hex) {
  const [r, g, b] = [1, 3, 5].map((start) => {
    const unit = parseInt(hex.slice(start, start + 2), 16) / 255;
    return unit <= 0.04045 ? unit / 12.92 : ((unit + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(tokens, foreground, background) {
  for (const name of [foreground, background]) assert.ok(tokens[name], `--${name} must be a #rrggbb value`);
  const [high, low] = [luminance(tokens[foreground]), luminance(tokens[background])].sort((a, b) => b - a);
  return (high + 0.05) / (low + 0.05);
}

for (const theme of THEMES) {
  const tokens = themeTokens(theme);

  test(`${theme}: text on every solid hue reaches 4.5:1`, () => {
    for (const hue of HUES) {
      const ratio = contrast(tokens, `on-${hue}`, hue);
      assert.ok(ratio >= 4.5, `--on-${hue} on --${hue} is ${ratio.toFixed(2)}:1`);
    }
  });

  test(`${theme}: faint ink on a surface reaches 3:1`, () => {
    const ratio = contrast(tokens, 'ink-faint', 'surface');
    assert.ok(ratio >= 3, `--ink-faint on --surface is ${ratio.toFixed(2)}:1`);
  });
}

test('purple keeps light text in every theme', () => {
  for (const theme of THEMES) {
    const tokens = themeTokens(theme);
    assert.ok(luminance(tokens['on-purple']) > luminance(tokens.purple), theme);
  }
});

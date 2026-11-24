// @ts-nocheck
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { TOUR_STEPS, clampStep, placeCard, tourKey } from './tour.js';

test('the tour visits every section once, home first', () => {
  const paths = new Set(TOUR_STEPS.map((step) => step.path));
  for (const path of ['/', '/voice', '/effects', '/soundboard', '/mixer', '/device', '/settings']) assert.ok(paths.has(path), path);
  assert.equal(TOUR_STEPS[0].path, '/');
  assert.equal(new Set(TOUR_STEPS.map((step) => step.id)).size, TOUR_STEPS.length);
});

test('keys map to tour commands; modified keys and Enter are left alone', () => {
  assert.equal(tourKey({ key: 'Escape' }), 'exit');
  assert.equal(tourKey({ key: 'ArrowRight' }), 'next');
  assert.equal(tourKey({ key: 'ArrowLeft' }), 'prev');
  assert.equal(tourKey({ key: 'Home' }), 'first');
  assert.equal(tourKey({ key: 'End' }), 'last');
  assert.equal(tourKey({ key: 'Enter' }), null);
  assert.equal(tourKey({ key: 'ArrowRight', ctrlKey: true }), null);
});

test('steps are clamped', () => {
  assert.equal(clampStep(-1), 0);
  assert.equal(clampStep(99), TOUR_STEPS.length - 1);
});

const card = { width: 300, height: 160 };
const viewport = { width: 1200, height: 800 };

test('the card goes below, above, beside, or centred', () => {
  assert.equal(placeCard({ top: 100, left: 50, width: 400, height: 100 }, card, viewport).side, 'below');
  assert.equal(placeCard({ top: 600, left: 50, width: 400, height: 150 }, card, viewport).side, 'above');
  assert.equal(placeCard({ top: 0, left: 50, width: 400, height: 800 }, card, viewport).side, 'right');
  assert.equal(placeCard({ top: 0, left: 800, width: 400, height: 800 }, card, viewport).side, 'left');
  assert.equal(placeCard(null, card, viewport).side, 'center');
  assert.equal(placeCard({ top: 0, left: 0, width: 1200, height: 800 }, card, viewport).side, 'center');
});

test('the card stays inside a small window', () => {
  const small = { width: 360, height: 300 };
  const place = placeCard({ top: 40, left: 300, width: 200, height: 40 }, card, small);
  assert.ok(place.left >= 12 && place.left + card.width <= small.width - 12 + 0.001);
  assert.ok(place.top >= 12 && place.top + card.height <= small.height);
});

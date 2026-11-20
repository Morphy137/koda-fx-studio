// @ts-nocheck
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  FX_CATALOG_META,
  FX_CATEGORIES,
  filterAndSortCatalog,
  fxCatalogMeta,
  groupCatalogByCategory,
} from "./fx-catalog.js";

function sampleCatalog() {
  return [
    {
      id: "fx_ringmod",
      name: "Modulador en anillo",
      shortTag: "Tono metálico",
      summary: "Le da a tu voz un brillo metálico o robótico.",
      categoryLabel: "Fun",
      keywords: "modulador anillo alienigena metalico robot dalek",
      ...fxCatalogMeta("fx_ringmod"),
      used: false,
      favorite: false,
    },
    {
      id: "fx_reverb",
      name: "Reverberación",
      shortTag: "Espacio y sala",
      summary: "Mete tu voz en una sala o una cueva enorme.",
      categoryLabel: "Ambientes",
      keywords: "reverb reverberacion sala catedral cueva cañón tunel",
      ...fxCatalogMeta("fx_reverb"),
      used: true,
      favorite: true,
    },
    {
      id: "fx_pitch",
      name: "Tono y formante",
      shortTag: "Tono y timbre",
      summary: "Vuelve tu voz más aguda o grave.",
      categoryLabel: "Voz",
      keywords: ["tono", "formante", "agudo", "grave"],
      ...fxCatalogMeta("fx_pitch"),
      used: false,
      favorite: true,
    },
    {
      id: "fx_radio",
      name: "Radio / Walkie",
      shortTag: "Walkie-talkie",
      summary: "Clásico sonido de walkie-talkie con estática.",
      categoryLabel: "Retro & Radio",
      keywords: "radio walkie talkie estatica pitido",
      ...fxCatalogMeta("fx_radio"),
      used: true,
      favorite: false,
    },
    {
      id: "fx_autotune",
      name: "Auto-Tune",
      shortTag: "Afinación",
      summary: "Afina tu voz a una escala musical.",
      categoryLabel: "Voz",
      keywords: "autotune afinacion vocal robotico",
      ...fxCatalogMeta("fx_autotune"),
      used: true,
      favorite: false,
    },
    {
      id: "fx_delay",
      name: "Retardo / Eco",
      shortTag: "Ecos",
      summary: "Devuelve tu voz en forma de ecos.",
      categoryLabel: "Ambientes",
      keywords: "delay retardo eco cañón cueva ping pong",
      ...fxCatalogMeta("fx_delay"),
      used: false,
      favorite: true,
    },
  ];
}

test("FX_CATALOG_META maps all 25 built-in FX modules and falls back to fun", () => {
  assert.deepEqual(FX_CATEGORIES, ["voice", "spaces", "retro", "fun"]);
  assert.equal(Object.keys(FX_CATALOG_META).length, 25);

  assert.deepEqual(fxCatalogMeta("fx_pitch"), { category: "voice", latencyMs: 40 });
  assert.deepEqual(fxCatalogMeta("fx_autotune"), { category: "voice", latencyMs: 40 });
  assert.deepEqual(fxCatalogMeta("fx_harmonizer"), { category: "voice", latencyMs: 40 });
  assert.deepEqual(fxCatalogMeta("fx_chorus"), { category: "voice", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_whisper"), { category: "voice", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_distortion"), { category: "voice", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_reverb"), { category: "spaces", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_ir_reverb"), { category: "spaces", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_delay"), { category: "spaces", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_spatial_8d"), { category: "spaces", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_underwater"), { category: "spaces", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_shimmer"), { category: "spaces", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_reverse_echo"), { category: "spaces", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_radio"), { category: "retro", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_vocoder"), { category: "retro", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_vintage_tape"), { category: "retro", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_packet_loss"), { category: "retro", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_cyber_sweep"), { category: "retro", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_bitcrusher"), { category: "fun", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_ringmod"), { category: "fun", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_tremolo"), { category: "fun", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_bleep"), { category: "fun", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_stutter"), { category: "fun", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_wobble"), { category: "fun", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("fx_voice_synth"), { category: "fun", latencyMs: 25 });

  assert.deepEqual(fxCatalogMeta("fx_unknown"), { category: "fun", latencyMs: 0 });
  assert.deepEqual(fxCatalogMeta("toString"), { category: "fun", latencyMs: 0 });
});

test("multi-category filtering returns items in selected categories and treats empty set as all", () => {
  const items = sampleCatalog();

  const all = filterAndSortCatalog(items, { categories: new Set() });
  assert.equal(all.length, items.length);

  const voiceAndRetro = filterAndSortCatalog(items, {
    categories: new Set(["voice", "retro"]),
  });
  assert.deepEqual(
    voiceAndRetro.map((item) => item.id),
    ["fx_pitch", "fx_autotune", "fx_radio"],
  );
});

test("combined boolean filters apply together", () => {
  const items = sampleCatalog();

  const favInstantAvailable = filterAndSortCatalog(items, {
    onlyFavorites: true,
    onlyInstant: true,
    onlyAvailable: true,
  });
  assert.deepEqual(
    favInstantAvailable.map((item) => item.id),
    ["fx_delay"],
  );

  const favInChain = filterAndSortCatalog(items, {
    onlyFavorites: true,
    onlyInChain: true,
  });
  assert.deepEqual(
    favInChain.map((item) => item.id),
    ["fx_reverb"],
  );

  const impossible = filterAndSortCatalog(items, {
    onlyAvailable: true,
    onlyInChain: true,
  });
  assert.deepEqual(impossible, []);
});

test("diacritic- and case-insensitive search matches across name, shortTag, summary, categoryLabel, and keywords", () => {
  const items = sampleCatalog();

  assert.deepEqual(
    filterAndSortCatalog(items, { query: "cañon" }).map((item) => item.id),
    ["fx_reverb", "fx_delay"],
  );
  assert.deepEqual(
    filterAndSortCatalog(items, { query: "CANON" }).map((item) => item.id),
    ["fx_reverb", "fx_delay"],
  );
  assert.deepEqual(
    filterAndSortCatalog(items, { query: "cueva" }).map((item) => item.id),
    ["fx_reverb", "fx_delay"],
  );
  assert.deepEqual(
    filterAndSortCatalog(items, { query: "robot" }).map((item) => item.id),
    ["fx_autotune", "fx_ringmod"],
  );
  assert.deepEqual(
    filterAndSortCatalog(items, { query: "retro walkie" }).map((item) => item.id),
    ["fx_radio"],
  );
  assert.deepEqual(
    filterAndSortCatalog(items, { query: "timbre" }).map((item) => item.id),
    ["fx_pitch"],
  );
});

test("sorting modes order by category, az, and favorites", () => {
  const items = sampleCatalog();

  const byCategory = filterAndSortCatalog(items, { sortBy: "category" });
  assert.deepEqual(
    byCategory.map((item) => item.id),
    ["fx_pitch", "fx_autotune", "fx_reverb", "fx_delay", "fx_radio", "fx_ringmod"],
  );

  const byAz = filterAndSortCatalog(items, { sortBy: "az" });
  assert.deepEqual(
    byAz.map((item) => item.id),
    ["fx_autotune", "fx_ringmod", "fx_radio", "fx_delay", "fx_reverb", "fx_pitch"],
  );

  const byFavorites = filterAndSortCatalog(items, { sortBy: "favorites" });
  assert.deepEqual(
    byFavorites.map((item) => item.id),
    ["fx_reverb", "fx_pitch", "fx_delay", "fx_ringmod", "fx_radio", "fx_autotune"],
  );
});

test("groupCatalogByCategory emits ordered non-empty groups", () => {
  const items = sampleCatalog().filter((item) => item.id !== "fx_radio");
  const groups = groupCatalogByCategory(items);

  assert.deepEqual(
    groups.map((group) => ({
      category: group.category,
      ids: group.items.map((item) => item.id),
    })),
    [
      { category: "voice", ids: ["fx_pitch", "fx_autotune"] },
      { category: "spaces", ids: ["fx_reverb", "fx_delay"] },
      { category: "fun", ids: ["fx_ringmod"] },
    ],
  );
});

test("filterAndSortCatalog and groupCatalogByCategory keep the input array immutable", () => {
  const items = Object.freeze(sampleCatalog().map((item) => Object.freeze(item)));
  const beforeIds = items.map((item) => item.id);

  const sorted = filterAndSortCatalog(items, {
    query: " ",
    categories: new Set(),
    sortBy: "az",
  });
  const grouped = groupCatalogByCategory(items);

  assert.notEqual(sorted, items);
  assert.deepEqual(
    items.map((item) => item.id),
    beforeIds,
  );
  assert.equal(grouped.length, 4);
  assert.deepEqual(
    items.map((item) => item.id),
    beforeIds,
  );
});

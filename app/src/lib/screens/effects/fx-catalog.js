// Pure catalog metadata, filtering, sorting, and category grouping helpers for the Effects Market.
// Kept framework-free with JSDoc types so both `node --test` and `svelte-check` run on it directly.

/** Ordered category IDs displayed in the Effects Market. */
export const FX_CATEGORIES = /** @type {const} */ (["voice", "spaces", "retro", "fun"]);

/** @typedef {(typeof FX_CATEGORIES)[number]} FxCategory */
/** @typedef {"category" | "az" | "favorites"} FxCatalogSort */

/**
 * @typedef {Object} FxCatalogMeta
 * @property {FxCategory} category
 * @property {number} latencyMs
 */

/**
 * @typedef {Object} FxCatalogItem
 * @property {string} [id]
 * @property {FxCategory | (string & {})} category
 * @property {string} name
 * @property {string | null} [shortTag]
 * @property {string | null} [summary]
 * @property {string | null} [categoryLabel]
 * @property {string | readonly string[] | null} [keywords]
 * @property {number} latencyMs
 * @property {boolean} used
 * @property {boolean} favorite
 */

/**
 * @typedef {Object} FxCatalogFilters
 * @property {string} [query]
 * @property {ReadonlySet<string>} [categories]
 * @property {boolean} [onlyFavorites]
 * @property {boolean} [onlyInstant]
 * @property {boolean} [onlyAvailable]
 * @property {boolean} [onlyInChain]
 * @property {FxCatalogSort} [sortBy]
 */

/** @type {Readonly<Record<string, FxCatalogMeta>>} */
export const FX_CATALOG_META = Object.freeze({
  fx_pitch: Object.freeze({ category: "voice", latencyMs: 40 }),
  fx_autotune: Object.freeze({ category: "voice", latencyMs: 40 }),
  fx_harmonizer: Object.freeze({ category: "voice", latencyMs: 40 }),
  fx_chorus: Object.freeze({ category: "voice", latencyMs: 0 }),
  fx_whisper: Object.freeze({ category: "voice", latencyMs: 0 }),
  fx_distortion: Object.freeze({ category: "voice", latencyMs: 0 }),
  fx_reverb: Object.freeze({ category: "spaces", latencyMs: 0 }),
  fx_ir_reverb: Object.freeze({ category: "spaces", latencyMs: 0 }),
  fx_delay: Object.freeze({ category: "spaces", latencyMs: 0 }),
  fx_spatial_8d: Object.freeze({ category: "spaces", latencyMs: 0 }),
  fx_underwater: Object.freeze({ category: "spaces", latencyMs: 0 }),
  fx_shimmer: Object.freeze({ category: "spaces", latencyMs: 0 }),
  fx_reverse_echo: Object.freeze({ category: "spaces", latencyMs: 0 }),
  fx_radio: Object.freeze({ category: "retro", latencyMs: 0 }),
  fx_vocoder: Object.freeze({ category: "retro", latencyMs: 0 }),
  fx_vintage_tape: Object.freeze({ category: "retro", latencyMs: 0 }),
  fx_packet_loss: Object.freeze({ category: "retro", latencyMs: 0 }),
  fx_cyber_sweep: Object.freeze({ category: "retro", latencyMs: 0 }),
  fx_bitcrusher: Object.freeze({ category: "fun", latencyMs: 0 }),
  fx_ringmod: Object.freeze({ category: "fun", latencyMs: 0 }),
  fx_tremolo: Object.freeze({ category: "fun", latencyMs: 0 }),
  fx_bleep: Object.freeze({ category: "fun", latencyMs: 0 }),
  fx_stutter: Object.freeze({ category: "fun", latencyMs: 0 }),
  fx_wobble: Object.freeze({ category: "fun", latencyMs: 0 }),
  fx_voice_synth: Object.freeze({ category: "fun", latencyMs: 25 }),
});

/** @type {FxCatalogMeta} */
const FALLBACK_META = Object.freeze({ category: "fun", latencyMs: 0 });
const CATEGORY_ORDER = new Map(FX_CATEGORIES.map((category, index) => [category, index]));

/**
 * Normalizes text for case- and diacritic-insensitive matching.
 * @param {string} text
 * @returns {string}
 */
function normalizeSearchText(text) {
  return text.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase().trim();
}

/**
 * Combines searchable fields of an item into a single normalized string.
 * @param {FxCatalogItem} item
 * @returns {string}
 */
function itemSearchHaystack(item) {
  const keywordsText = Array.isArray(item.keywords) ? item.keywords.join(" ") : (item.keywords ?? "");
  return normalizeSearchText(
    [item.name, item.shortTag, item.summary, item.categoryLabel, keywordsText].filter(Boolean).join(" "),
  );
}

/**
 * Returns the category rank (unknown categories sort after known ones).
 * @param {string} category
 * @returns {number}
 */
function categoryRank(category) {
  return CATEGORY_ORDER.get(/** @type {FxCategory} */ (category)) ?? FX_CATEGORIES.length;
}

/**
 * Returns catalog metadata for a built-in FX module, falling back to `{ category: "fun", latencyMs: 0 }`.
 * @param {string} moduleId
 * @returns {FxCatalogMeta}
 */
export function fxCatalogMeta(moduleId) {
  return Object.hasOwn(FX_CATALOG_META, moduleId) ? FX_CATALOG_META[moduleId] : FALLBACK_META;
}

/**
 * Filters and sorts catalog items without mutating the input array.
 * @template {FxCatalogItem} T
 * @param {readonly T[]} items
 * @param {FxCatalogFilters} [filters]
 * @returns {T[]}
 */
export function filterAndSortCatalog(items, filters = {}) {
  const {
    query = "",
    categories,
    onlyFavorites = false,
    onlyInstant = false,
    onlyAvailable = false,
    onlyInChain = false,
    sortBy = "category",
  } = filters;

  const normalizedQuery = normalizeSearchText(query);
  const queryTokens = normalizedQuery ? normalizedQuery.split(/\s+/) : [];
  const hasCategoryFilter = Boolean(categories && categories.size > 0);

  const filtered = items.filter((item) => {
    if (hasCategoryFilter && !categories?.has(item.category)) return false;
    if (onlyFavorites && !item.favorite) return false;
    if (onlyInstant && item.latencyMs !== 0) return false;
    if (onlyAvailable && item.used) return false;
    if (onlyInChain && !item.used) return false;
    if (queryTokens.length > 0) {
      const haystack = itemSearchHaystack(item);
      if (!queryTokens.every((token) => haystack.includes(token))) return false;
    }
    return true;
  });

  if (sortBy === "az") {
    return filtered.sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }));
  }

  if (sortBy === "favorites") {
    return filtered.sort((a, b) => Number(Boolean(b.favorite)) - Number(Boolean(a.favorite)));
  }

  return filtered.sort((a, b) => categoryRank(a.category) - categoryRank(b.category));
}

/**
 * Groups catalog items into ordered non-empty `{ category, items }` sections without mutating input.
 * @template {{ category: string }} T
 * @param {readonly T[]} items
 * @returns {{ category: T["category"], items: T[] }[]}
 */
export function groupCatalogByCategory(items) {
  /** @type {Map<string, T[]>} */
  const buckets = new Map();
  for (const item of items) {
    const bucket = buckets.get(item.category);
    if (bucket) bucket.push(item);
    else buckets.set(item.category, [item]);
  }

  /** @type {{ category: T["category"], items: T[] }[]} */
  const groups = [];
  for (const category of FX_CATEGORIES) {
    const bucket = buckets.get(category);
    if (bucket && bucket.length > 0) {
      groups.push({ category: /** @type {T["category"]} */ (category), items: bucket });
      buckets.delete(category);
    }
  }
  for (const [category, bucket] of buckets) {
    if (bucket.length > 0) {
      groups.push({ category: /** @type {T["category"]} */ (category), items: bucket });
    }
  }
  return groups;
}

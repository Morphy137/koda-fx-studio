// The order cards are listed in: favourites first, then the rest, each group keeping the order the
// backend gave. Shared by the voice and preset grids.

/**
 * @template T
 * @param {readonly T[]} items
 * @param {(item: T) => boolean} isFavourite
 * @returns {T[]}
 */
export function favouritesFirst(items, isFavourite) {
  return [...items.filter(isFavourite), ...items.filter((item) => !isFavourite(item))];
}

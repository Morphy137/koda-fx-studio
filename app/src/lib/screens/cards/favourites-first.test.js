// @ts-nocheck
import assert from "node:assert/strict";
import { test } from "node:test";
import { favouritesFirst } from "./favourites-first.js";

test("favourites come first and each group keeps its own order", () => {
  const ids = ["a", "b", "c", "d", "e"];
  const starred = new Set(["d", "b"]);
  assert.deepEqual(
    favouritesFirst(ids, (id) => starred.has(id)),
    ["b", "d", "a", "c", "e"],
  );
});

test("with no favourites, or only favourites, the order is unchanged", () => {
  const ids = ["x", "y", "z"];
  assert.deepEqual(favouritesFirst(ids, () => false), ids);
  assert.deepEqual(favouritesFirst(ids, () => true), ids);
  assert.deepEqual(favouritesFirst([], () => true), []);
});

test("the input array is not modified", () => {
  const ids = ["a", "b"];
  favouritesFirst(ids, (id) => id === "b");
  assert.deepEqual(ids, ["a", "b"]);
});

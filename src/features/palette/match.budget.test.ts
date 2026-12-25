/**
 * A time budget for the palette's ranking: for each query, the fastest of nine runs over
 * 10,000 references and 5,000 files, built from a seeded generator, must take at most 8 ms.
 */
import { expect, test } from "vitest";
import { rankItems } from "./match";

// The palette ranks on every keystroke, so one query over 10,000 references plus 5,000
// files must fit in half a 16.7 ms frame.
const BUDGET_MS = 8;
const QUERIES = ["f", "fe", "feat/t", "src/mod", "topic-99", "zzz"];

/** Linear congruential generator (Numerical Recipes constants), so the data is the same on every run. */
function lcg(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state / 2 ** 32;
  };
}

/** Shuffles in place with the seeded generator, so matches are spread through the list as in a real repository. */
function shuffle<T>(items: T[], random: () => number): T[] {
  for (let i = items.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1));
    [items[i], items[j]] = [items[j], items[i]];
  }
  return items;
}

const random = lcg(1);
const refs = shuffle(
  Array.from({ length: 10_000 }, (_, i) => `${["feature", "fix", "release", "origin/feature"][i % 4]}/team-${i % 37}/topic-${i}`),
  random,
);
const files = shuffle(
  Array.from({ length: 5_000 }, (_, i) => `src/module-${i % 50}/sub-${i % 13}/file-${i}.tsx`),
  random,
);
const id = (s: string) => s;

test.each(QUERIES)("ranking 10,000 references and 5,000 files for %j takes at most 8 ms", (q) => {
  const run = () => {
    rankItems(q, refs, id, 8);
    rankItems(q, files, id, 8);
  };
  for (let i = 0; i < 3; i++) run();
  const times: number[] = [];
  for (let i = 0; i < 9; i++) {
    const start = performance.now();
    run();
    times.push(performance.now() - start);
  }
  // A busy machine only adds time; a regression raises every run, so the minimum is the measure.
  console.info(`budget ${JSON.stringify(q)}: min ${Math.min(...times).toFixed(3)} ms; runs ${times.map((t) => t.toFixed(3)).join(", ")}`);
  expect(Math.min(...times)).toBeLessThanOrEqual(BUDGET_MS);
});

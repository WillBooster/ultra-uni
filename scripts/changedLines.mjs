const maxRanges = 20;
// Bounds the time and memory spent on a file. Text left unaligned counts as changed.
const maxSteps = 4_000_000;

/**
 * List the lines of `after` that differ from `before`, such as `3, 7-9 (+2), after 11 (-4)`. A number in parentheses
 * is the change in the number of lines, and `after` marks a place where lines were only deleted.
 */
export function changedLines(before, after) {
  const ids = new Map();
  const [old, current] = [before, after].map((text) => splitLines(text).map((line) => lineId(ids, line)));
  return joinClosest(changesBetween(commonRuns(old, current), old.length, current.length))
    .map(describe)
    .join(', ');
}

export function lineRange(first, last) {
  return first === last ? `${first}` : `${first}-${last}`;
}

function splitLines(text) {
  return text.match(/[^\n]*\n|[^\n]+/gu) ?? [];
}

function lineId(ids, line) {
  if (!ids.has(line)) ids.set(line, ids.size);
  return ids.get(line);
}

/** Find unchanged runs of lines as `[index before, index after, length]`, in order. */
function commonRuns(before, after) {
  const shorter = Math.min(before.length, after.length);
  let head = 0;
  while (head < shorter && before[head] === after[head]) head++;
  let tail = 0;
  while (tail < shorter - head && before.at(-1 - tail) === after.at(-1 - tail)) tail++;
  const removed = before.slice(head, before.length - tail);
  const added = after.slice(head, after.length - tail);
  const runs = [[0, 0, head]];
  const budget = { steps: maxSteps };
  let [i, j] = [0, 0];
  for (const [nextI, nextJ] of [...uniqueAnchors(removed, added), [removed.length, added.length]]) {
    for (const [x, y, length] of shortestEdit(removed.slice(i, nextI), added.slice(j, nextJ), budget)) {
      runs.push([head + i + x, head + j + y, length]);
    }
    runs.push([head + nextI, head + nextJ, nextI < removed.length ? 1 : tail]);
    [i, j] = [nextI + 1, nextJ + 1];
  }
  return runs;
}

/** The longest sequence of lines that occur once on both sides and keep their order. */
function uniqueAnchors(before, after) {
  const positions = uniqueLines(after);
  const piles = [];
  for (const [line, i] of uniqueLines(before)) {
    const j = positions.get(line);
    if (i === undefined || j === undefined) continue;
    let low = 0;
    let high = piles.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (piles[middle].j < j) low = middle + 1;
      else high = middle;
    }
    piles[low] = { i, j, previous: piles[low - 1] };
  }
  const sequence = [];
  for (let entry = piles.at(-1); entry; entry = entry.previous) sequence.push([entry.i, entry.j]);
  return sequence.toReversed();
}

function uniqueLines(lines) {
  const positions = new Map();
  for (const [index, line] of lines.entries()) positions.set(line, positions.has(line) ? undefined : index);
  return positions;
}

/** Myers' algorithm. Returns no runs once the budget is spent. */
function shortestEdit(before, after, budget) {
  if (before.length === 0 || after.length === 0) return [];
  const history = [];
  let reached = [0];
  for (let edits = 0; budget.steps > 0; edits++) {
    // `reached[i]` is the furthest index in `before` on the diagonal `2 * i - edits`.
    const next = [];
    for (let i = 0; i <= edits; i++) {
      const diagonal = 2 * i - edits;
      let x = furthest(reached, i, edits);
      const start = x;
      while (x < before.length && x - diagonal < after.length && before[x] === after[x - diagonal]) x++;
      budget.steps -= x - start + 1;
      next.push(x);
      if (x >= before.length && x - diagonal >= after.length) return trace(history, before.length, after.length);
    }
    history.push(next);
    reached = next;
  }
  return [];
}

function furthest(reached, i, edits) {
  if (i === 0) return reached[0];
  if (i === edits) return reached[i - 1] + 1;
  return Math.max(reached[i], reached[i - 1] + 1);
}

function trace(history, x, y) {
  const runs = [];
  for (let edits = history.length; edits > 0; edits--) {
    const i = (x - y + edits) / 2;
    const reached = history[edits - 1];
    const start = furthest(reached, i, edits);
    runs.push([start, start - (x - y), x - start]);
    const isInsertion = i === 0 || (i < edits && reached[i] >= reached[i - 1] + 1);
    [x, y] = isInsertion ? [start, start - (x - y) - 1] : [start - 1, start - (x - y)];
  }
  runs.push([0, 0, x]);
  return runs.toReversed();
}

function changesBetween(runs, removedEnd, addedEnd) {
  const changes = [];
  let [i, j] = [0, 0];
  for (const [nextI, nextJ, length] of [...runs.filter((run) => run[2] > 0), [removedEnd, addedEnd, 0]]) {
    if (nextI > i || nextJ > j) changes.push({ start: j, added: nextJ - j, removed: nextI - i });
    [i, j] = [nextI + length, nextJ + length];
  }
  return changes;
}

/** Join ranges over the shortest unchanged gaps, so that a rewritten file does not print hundreds of ranges. */
function joinClosest(changes) {
  const gaps = changes.slice(1).map(({ start }, index) => ({
    index: index + 1,
    length: start - changes[index].start - changes[index].added,
  }));
  const shortest = gaps.toSorted((a, b) => a.length - b.length).slice(0, Math.max(0, changes.length - maxRanges));
  const joined = new Map(shortest.map(({ index, length }) => [index, length]));
  const ranges = [];
  for (const [index, change] of changes.entries()) {
    const gap = joined.get(index);
    if (gap === undefined) {
      ranges.push({ ...change });
      continue;
    }
    const last = ranges.at(-1);
    last.added += gap + change.added;
    last.removed += gap + change.removed;
  }
  return ranges;
}

function describe({ start, added, removed }) {
  const net = added - removed;
  const range = added === 0 ? `after ${start}` : lineRange(start + 1, start + added);
  return net === 0 ? range : `${range} (${net > 0 ? '+' : ''}${net})`;
}

const maxRanges = 20;

/**
 * List the lines of `after` that differ from `before`, such as `3, 7-9 (+2), after 11 (-4)`. A number in parentheses
 * is the change in the number of lines, and `after` marks a place where lines were only deleted.
 */
export function changedLines(before, after) {
  const changes = [];
  compare(splitLines(before), splitLines(after), 0, changes);
  return mergeClosest(changes).map(describe).join(', ');
}

export function lineRange(first, last) {
  return first === last ? `${first}` : `${first}-${last}`;
}

function splitLines(text) {
  return text.match(/[^\n]*\n|[^\n]+/gu) ?? [];
}

/** Align the lines that occur once on both sides, then compare the text between them. */
function compare(before, after, offset, changes) {
  let head = 0;
  while (head < before.length && head < after.length && before[head] === after[head]) head++;
  let tail = 0;
  while (tail < Math.min(before.length, after.length) - head && before.at(-1 - tail) === after.at(-1 - tail)) tail++;
  const removed = before.slice(head, before.length - tail);
  const added = after.slice(head, after.length - tail);
  if (removed.length === 0 && added.length === 0) return;
  const anchors = removed.length === 0 || added.length === 0 ? [] : commonOrder(removed, added);
  if (anchors.length === 0) {
    changes.push({ start: offset + head, added: added.length, removed: removed.length });
    return;
  }
  let [i, j] = [0, 0];
  for (const [nextI, nextJ] of [...anchors, [removed.length, added.length]]) {
    compare(removed.slice(i, nextI), added.slice(j, nextJ), offset + head + j, changes);
    [i, j] = [nextI + 1, nextJ + 1];
  }
}

/** The longest sequence of unique common lines that keeps its order. */
function commonOrder(before, after) {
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

/** Join ranges over the shortest unchanged gaps, so that a rewritten file does not print hundreds of ranges. */
function mergeClosest(changes) {
  for (let gap = 1; changes.length > maxRanges; gap *= 2) {
    const merged = [];
    for (const change of changes) {
      const last = merged.at(-1);
      const between = last && change.start - last.start - last.added;
      if (last && between <= gap) {
        last.added += between + change.added;
        last.removed += between + change.removed;
      } else merged.push({ ...change });
    }
    changes = merged;
  }
  return changes;
}

function describe({ start, added, removed }) {
  const net = added - removed;
  const range = added === 0 ? `after ${start}` : lineRange(start + 1, start + added);
  return net === 0 ? range : `${range} (${net > 0 ? '+' : ''}${net})`;
}

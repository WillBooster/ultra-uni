import { lineRange } from './changedLines.mjs';
import { groupBy } from './groupBy.mjs';

const defaultLimit = 50;

export function printClones(groups, limit = defaultLimit) {
  for (const { redundantLines, copies } of groups.slice(0, limit)) {
    const files = groupBy(copies, ({ path }) => path);
    const places = [...files].map(
      ([path, members]) => `${path}:${members.map(({ start, end }) => lineRange(start.line, end.line)).join(',')}`
    );
    console.log(`${redundantLines} redundant: ${places.join(' ')}`);
  }
  const hidden = groups.length - limit;
  if (hidden > 0) console.log(`${hidden} more with --limit ${groups.length}`);
}

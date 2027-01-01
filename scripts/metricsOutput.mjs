import { createSummary } from '../dist/summary.js';
import { lineRange } from './changedLines.mjs';

// SonarSource's default limit for the cognitive complexity of a function.
const complexityLimit = 15;
const defaultLimit = 10;

export function metricsOutput(limit = defaultLimit) {
  const summary = createSummary();
  const functions = [];
  return {
    add(file, metrics) {
      summary.add(file, metrics);
      const complex = metrics.functions.filter((entry) => entry.cognitiveComplexity > complexityLimit);
      const starts = new Set(complex.map(({ start }) => positionKey(start)));
      for (const entry of complex) {
        const listedElsewhere = entry.cognitiveContributions
          .filter(({ kind, start }) => kind === 'nested-function' && starts.has(positionKey(start)))
          .reduce((sum, { points }) => sum + points, 0);
        functions.push({ file, ...entry, ownComplexity: entry.cognitiveComplexity - listedElsewhere });
      }
    },
    print() {
      const { functionCount, cyclomaticComplexity, cognitiveComplexity, ncss, maxNestingDepth, directivesIgnored } =
        summary.totals;
      console.log(
        `functions ${functionCount}, cyclomatic ${cyclomaticComplexity}, cognitive ${cognitiveComplexity}, ncss ${ncss}, max nesting ${maxNestingDepth}`
      );
      if (directivesIgnored.length > 0)
        console.log(`conditional directives ignored in ${directivesIgnored.join(', ')}`);
      if (functions.length === 0) return;
      const shown = functions.toSorted((a, b) => b.ownComplexity - a.ownComplexity).slice(0, limit);
      const hidden = functions.length - shown.length;
      const more = hidden > 0 ? ` (${hidden} more with --limit ${functions.length})` : '';
      console.log(`split functions of cognitive complexity over ${complexityLimit}, at their costliest blocks${more}:`);
      for (const entry of shown) console.log(describeFunction(entry));
    },
  };
}

function positionKey({ line, column }) {
  return `${line}:${column}`;
}

function describeFunction({ file, start, end, name, containerName, cognitiveComplexity, cognitiveBlocks }) {
  const label = [containerName, name ?? '(anonymous)'].filter(Boolean).join('.');
  const blocks = cognitiveBlocks.map(
    (block) =>
      `${lineRange(block.start.line, block.end.line)}${block.name ? ` ${block.name}` : ''} (${block.cognitiveComplexity})`
  );
  const split = blocks.length > 0 ? `: ${blocks.join(', ')}` : '';
  return `${file}:${lineRange(start.line, end.line)} ${label} ${cognitiveComplexity}${split}`;
}

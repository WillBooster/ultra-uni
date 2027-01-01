import { describe, expect, test } from 'vitest';

import { compare, decide, type PairedTask } from '../../bench/lib/statistics.ts';

/** Builds tasks of different sizes whose candidate uses `ratio` times the tokens and fails in `failures` tasks. */
function simulate(ratio: number, failures: number): PairedTask[] {
  const noise = [0.9, 1, 1.1, 1.05];
  return Array.from({ length: 17 }, (_, index) => {
    const size = 100_000 * (index + 1);
    return {
      task: `task-${index}`,
      baseline: noise.map((factor) => ({ success: true, tokens: size * factor })),
      candidate: noise.map((factor) => ({ success: index >= failures, tokens: size * ratio * factor })),
    };
  });
}

test('a small but certain drop in success is a loss in spite of fewer tokens', () => {
  expect(decide({ value: -0.02, low: -0.04, high: -0.01 }, { value: 0.8, low: 0.7, high: 0.9 })).toBe(
    'candidate loses'
  );
});

describe('compare', () => {
  test.each([
    {
      name: 'fewer tokens at the same success rate',
      ratio: 0.8,
      failures: 0,
      verdict: 'candidate reaches the milestone',
    },
    { name: 'more tokens', ratio: 1.2, failures: 0, verdict: 'candidate loses' },
    { name: 'fewer tokens but more failures', ratio: 0.8, failures: 6, verdict: 'candidate loses' },
    { name: 'fewer tokens and one failing task', ratio: 0.8, failures: 1, verdict: 'inconclusive' },
    { name: 'no difference', ratio: 1, failures: 0, verdict: 'inconclusive' },
  ] as const)('$name', ({ ratio, failures, verdict }) => {
    const comparison = compare(simulate(ratio, failures));
    expect(comparison.verdict).toBe(verdict);
    expect(comparison.tokenRatio.value).toBeCloseTo(ratio);
    expect(comparison.successDifference.value).toBeCloseTo(-failures / 17);
  });
});

/** The token totals and outcomes of the sessions that one condition had on one task. */
export interface Sample {
  success: boolean;
  tokens: number;
}

export interface PairedTask {
  task: string;
  baseline: Sample[];
  candidate: Sample[];
}

export interface Estimate {
  value: number;
  low: number;
  high: number;
}

export interface Comparison {
  /** Success rate of the candidate minus that of the baseline, averaged over tasks. */
  successDifference: Estimate;
  /** Tokens of the candidate divided by those of the baseline, as the geometric mean over tasks. */
  tokenRatio: Estimate;
  verdict: 'candidate reaches the milestone' | 'candidate loses' | 'inconclusive';
}

/** The largest drop in the success rate that still counts as "at least as often". */
export const successMargin = 0.05;
const resamples = 10_000;

/** Applies the decision rule that README.md states. */
export function compare(tasks: PairedTask[], seed = 1): Comparison {
  const random = createRandom(seed);
  const pick = <T>(values: T[]): T[] => values.map(() => values[Math.floor(random() * values.length)] as T);
  const differences: number[] = [];
  const ratios: number[] = [];
  for (let index = 0; index < resamples; index++) {
    const resampled = pick(tasks).map(({ task, baseline, candidate }) => ({
      task,
      baseline: pick(baseline),
      candidate: pick(candidate),
    }));
    differences.push(successDifferenceOf(resampled));
    ratios.push(tokenRatioOf(resampled));
  }
  const successDifference = { value: successDifferenceOf(tasks), ...interval(differences) };
  const tokenRatio = { value: tokenRatioOf(tasks), ...interval(ratios) };
  return { successDifference, tokenRatio, verdict: decide(successDifference, tokenRatio) };
}

export function decide(successDifference: Estimate, tokenRatio: Estimate): Comparison['verdict'] {
  if (successDifference.high < 0 || tokenRatio.low > 1) return 'candidate loses';
  if (successDifference.low > -successMargin && tokenRatio.high < 1) return 'candidate reaches the milestone';
  return 'inconclusive';
}

/** Standard deviation over tasks of the logarithm of the token ratio, which determines the sample size. */
export function logRatioDeviation(tasks: PairedTask[]): number {
  const logs = tasks.map((task) => logRatio(task));
  const center = mean(logs);
  return Math.sqrt(logs.reduce((sum, log) => sum + (log - center) ** 2, 0) / (logs.length - 1));
}

export function mean(values: number[]): number {
  return values.reduce((sum, value) => sum + value, 0) / values.length;
}

function successDifferenceOf(tasks: PairedTask[]): number {
  const rate = (samples: Sample[]) => mean(samples.map(({ success }) => Number(success)));
  const difference = mean(tasks.map(({ baseline, candidate }) => rate(candidate) - rate(baseline)));
  // The verdict compares the bounds with 0 and the margin, which rounding errors would otherwise cross.
  return Math.round(difference * 1e12) / 1e12;
}

function tokenRatioOf(tasks: PairedTask[]): number {
  return Math.exp(mean(tasks.map((task) => logRatio(task))));
}

function logRatio({ baseline, candidate }: PairedTask): number {
  return Math.log(meanTokens(candidate) / meanTokens(baseline));
}

export function meanTokens(samples: Sample[]): number {
  return mean(samples.map((sample) => sample.tokens));
}

/** The 5th and the 95th percentile, so that each bound alone has an error rate of 5%. */
function interval(values: number[]): { low: number; high: number } {
  const sorted = values.toSorted((a, b) => a - b);
  const at = (quantile: number) => sorted[Math.round(quantile * (sorted.length - 1))] as number;
  return { low: at(0.05), high: at(0.95) };
}

/** Mulberry32. Reports of the same sessions must not differ. */
export function createRandom(seed: number): () => number {
  let state = seed;
  return () => {
    // oxlint-disable-next-line unicorn/prefer-math-trunc -- the state must wrap around at 32 bits
    state = (state + 0x6d_2b_79_f5) | 0;
    let value = Math.imul(state ^ (state >>> 15), state | 1);
    value ^= value + Math.imul(value ^ (value >>> 7), value | 61);
    return ((value ^ (value >>> 14)) >>> 0) / 4_294_967_296;
  };
}

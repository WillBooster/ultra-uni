import { tasks } from '../tasks/index.ts';
import { baselineName, candidateName, type ConditionName } from './condition.ts';
import type { SessionRecord } from './run.ts';
import { compare, type Estimate, logRatioDeviation, mean, meanTokens, type PairedTask } from './statistics.ts';

/** The sample size that the decision rule fixes. */
export const decisiveRepetitions = 20;

const conditionNames = [baselineName, candidateName] as const;

export function report(records: SessionRecord[], commit: string | undefined): string {
  // A session that the API or the network ended was repeated, and the repetition counts.
  const sessions = records.filter((record) => record.end !== 'infrastructure');
  const paired = pairSessions(sessions);
  const sections = [
    `ultra-uni was built from ${commit ?? 'an unknown commit'}.`,
    `${sessions.length} sessions, ${records.length - sessions.length} more ended by infrastructure errors. Cost: $${sum(costs(records)).toFixed(2)}, and ${records.length - costs(records).length} sessions of unknown cost.`,
    table(
      ['per session', ...conditionNames],
      metrics.map(([name, metric]) => [
        name,
        ...conditionNames.map((condition) => metric(sessions.filter((session) => session.condition === condition))),
      ])
    ),
    table(
      [
        'task',
        'category',
        `${baselineName} success`,
        `${candidateName} success`,
        `${baselineName} tokens`,
        `${candidateName} tokens`,
        'ratio',
      ],
      paired.map((pair) => taskRow(pair))
    ),
  ];
  const flagged = sessions.filter((session) => session.exposed || session.lintRuns + session.formatRuns === 0);
  for (const { task, condition, repetition, exposed } of flagged) {
    sections.push(
      `Warning: ${task} [${condition}] #${repetition} ${exposed ? 'names this repository' : 'never ran the tools'}.`
    );
  }
  if (paired.length < 2)
    return [...sections, 'Too few tasks with sessions of both conditions to compare.'].join('\n\n');
  const { successDifference, tokenRatio, verdict } = compare(paired);
  const isComplete =
    commit !== undefined &&
    paired.length === tasks.length &&
    new Set(sessions.map(({ task, condition, repetition }) => `${task} ${condition} ${repetition}`)).size ===
      sessions.length &&
    paired.every(({ baseline, candidate }) =>
      [baseline, candidate].every(({ length }) => length === decisiveRepetitions)
    );
  sections.push(
    `Success rate, ${candidateName} minus ${baselineName}: ${format(successDifference)}`,
    `Total tokens, ${candidateName} / ${baselineName}: ${format(tokenRatio)}`,
    `Standard deviation over tasks of the log token ratio: ${logRatioDeviation(paired).toFixed(3)}`,
    isComplete
      ? `Verdict: ${verdict}`
      : `No verdict: the decision rule needs a known commit and every task with ${decisiveRepetitions} sessions per condition.`
  );
  return sections.join('\n\n');
}

const metrics: [string, (sessions: SessionRecord[]) => string][] = [
  ['sessions', (sessions) => String(sessions.length)],
  ['success rate', (sessions) => `${(100 * mean(sessions.map(({ success }) => Number(success)))).toFixed(1)}%`],
  ['total tokens', average(totalTokens)],
  ['input tokens', average(({ tokens }) => tokens.input)],
  ['cache read tokens', average(({ tokens }) => tokens.cacheRead)],
  ['cache write tokens', average(({ tokens }) => tokens.cacheWrite)],
  ['output tokens', average(({ tokens }) => tokens.output)],
  ['turns', average(({ turns }) => turns, 1)],
  ['cost in USD, if known', (sessions) => mean(costs(sessions)).toFixed(4)],
  ['lint runs', average(({ lintRuns }) => lintRuns, 1)],
  ['format runs', average(({ formatRuns }) => formatRuns, 1)],
  ['characters printed by the tools', average(({ toolOutputLength }) => toolOutputLength)],
  ['denied calls', average(({ deniedCalls }) => deniedCalls, 1)],
  ['ended by a limit', (sessions) => String(sessions.filter(({ end }) => end === 'limit').length)],
];

function pairSessions(sessions: SessionRecord[]): PairedTask[] {
  const samples = (task: string, condition: ConditionName) =>
    sessions
      .filter((session) => session.task === task && session.condition === condition)
      .map((session) => ({ success: session.success, tokens: totalTokens(session) }));
  return tasks
    .map(({ id }) => ({ task: id, baseline: samples(id, baselineName), candidate: samples(id, candidateName) }))
    .filter(({ baseline, candidate }) => baseline.length > 0 && candidate.length > 0);
}

function taskRow({ task, baseline, candidate }: PairedTask): string[] {
  const both = [baseline, candidate];
  const tokens = both.map((samples) => meanTokens(samples));
  return [
    task,
    tasks.find(({ id }) => id === task)?.category ?? '',
    ...both.map((samples) => `${samples.filter(({ success }) => success).length}/${samples.length}`),
    ...tokens.map((count) => count.toFixed(0)),
    ((tokens[1] ?? 0) / (tokens[0] ?? 1)).toFixed(2),
  ];
}

function totalTokens({ tokens }: SessionRecord): number {
  return tokens.input + tokens.cacheRead + tokens.cacheWrite + tokens.output;
}

function average(value: (session: SessionRecord) => number, digits = 0): (sessions: SessionRecord[]) => string {
  return (sessions) => mean(sessions.map((session) => value(session))).toFixed(digits);
}

function costs(records: SessionRecord[]): number[] {
  return records.flatMap(({ costUsd }) => costUsd ?? []);
}

function sum(values: number[]): number {
  return values.reduce((total, value) => total + value, 0);
}

function format({ value, low, high }: Estimate): string {
  return `${value.toFixed(3)} (90% interval ${low.toFixed(3)} to ${high.toFixed(3)})`;
}

function table(header: string[], rows: string[][]): string {
  return [header, header.map(() => '---'), ...rows].map((row) => `| ${row.join(' | ')} |`).join('\n');
}

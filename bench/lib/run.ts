import fs from 'node:fs';
import path from 'node:path';

import { z } from 'zod';

import { tasks } from '../tasks/index.ts';
import { checkWorkspace } from './check.ts';
import { baselineName, candidateName, type Condition } from './condition.ts';
import { hashDirectory } from './files.ts';
import { type Limits, readClaudeVersion, runSession } from './session.ts';
import { createRandom } from './statistics.ts';
import { benchDirectory, createWorkspace } from './workspace.ts';

const recordSchema = z.object({
  task: z.string(),
  condition: z.enum([baselineName, candidateName]),
  repetition: z.number(),
  attempt: z.number(),
  success: z.boolean(),
  checkMessage: z.string(),
  end: z.enum(['completed', 'limit', 'infrastructure']),
  detail: z.string(),
  tokens: z.object({ input: z.number(), cacheRead: z.number(), cacheWrite: z.number(), output: z.number() }),
  costUsd: z.number().optional(),
  claudeVersion: z.string().optional(),
  turns: z.number(),
  durationMs: z.number(),
  lintRuns: z.number(),
  formatRuns: z.number(),
  toolOutputLength: z.number(),
  deniedCalls: z.number(),
  exposed: z.boolean(),
});

const settingsSchema = z.object({
  conditions: z.array(z.object({ name: z.string(), commit: z.string().optional() })),
});

export type SessionRecord = z.infer<typeof recordSchema>;

export interface RunOptions {
  out: string;
  taskIds: string[];
  repetitions: number;
  concurrency: number;
  maxTotalUsd: number;
  limits: Limits;
}

interface Job {
  task: (typeof tasks)[number];
  condition: Condition;
  repetition: number;
}

const maxAttempts = 3;

/** Runs the sessions that `out` does not hold yet, so an interrupted run continues where it stopped. */
export async function run(root: string, conditions: Condition[], options: RunOptions): Promise<void> {
  const isComplete = tasks.every(({ id }) => options.taskIds.length === 0 || options.taskIds.includes(id));
  if (isComplete && conditions.some(({ name, commit }) => name === candidateName && !commit)) {
    throw new Error('A run of all tasks needs a known commit. Build ultra-uni with the build command.');
  }
  fs.mkdirSync(path.join(options.out, 'transcripts'), { recursive: true });
  const lock = path.join(options.out, 'lock');
  try {
    fs.writeFileSync(lock, '', { flag: 'wx' });
  } catch {
    throw new Error(`Another run uses ${options.out}. If it was killed, delete ${lock}.`);
  }
  try {
    await runMissingSessions(root, conditions, options);
  } finally {
    fs.rmSync(lock);
  }
}

async function runMissingSessions(root: string, conditions: Condition[], options: RunOptions): Promise<void> {
  const claude = readClaudeVersion();
  pinSettings(conditions, options, claude);
  const records = readRecords(options.out);
  const recordsOf = ({ task, condition, repetition }: Job) =>
    records.filter(
      (record) => record.task === task.id && record.condition === condition.name && record.repetition === repetition
    );
  const queue = planJobs(conditions, options).filter((job) =>
    recordsOf(job).every((record) => record.end === 'infrastructure')
  );
  // A session of unknown cost can have spent its whole budget.
  const costBound = ({ costUsd }: SessionRecord) => costUsd ?? options.limits.maxBudgetUsd;
  // A killed run leaves transcripts without a record.
  const unrecorded = listTranscripts(options.out).length - records.length;
  let spent = records.reduce((total, record) => total + costBound(record), unrecorded * options.limits.maxBudgetUsd);
  const runAttempt = async (job: Job, attempt: number): Promise<SessionRecord> => {
    // A session in flight can still spend its own budget.
    if (spent + options.limits.maxBudgetUsd * options.concurrency > options.maxTotalUsd) {
      throw new Error(
        `Stopped at up to $${spent.toFixed(2)} because the budgets of the next sessions exceed --max-total-usd.`
      );
    }
    if (readClaudeVersion() !== claude) throw new Error(`Claude Code is no longer ${claude}.`);
    const record = await runJob(root, job, attempt, options);
    if (record.claudeVersion && record.claudeVersion !== claude) {
      throw new Error(`A session ran with Claude Code ${record.claudeVersion} instead of ${claude}.`);
    }
    spent += costBound(record);
    fs.appendFileSync(path.join(options.out, 'sessions.jsonl'), `${JSON.stringify(record)}\n`);
    console.log(describeRecord(record));
    return record;
  };
  await runWorkers(queue, options, runAttempt);
}

async function runWorkers(
  queue: Job[],
  { out, concurrency }: RunOptions,
  runAttempt: (job: Job, attempt: number) => Promise<SessionRecord>
): Promise<void> {
  let failure: unknown;
  const runUnlessFailed: typeof runAttempt = async (job, attempt) => {
    if (failure) throw failure;
    return runAttempt(job, attempt);
  };
  const work = async () => {
    for (let job = queue.shift(); job; job = queue.shift()) {
      await repeatJob(job, out, runUnlessFailed);
    }
  };
  // The other workers finish and record their sessions, but start no more.
  const stop = (error: unknown) => {
    failure ??= error;
  };
  await Promise.all(Array.from({ length: concurrency }, () => work().catch(stop)));
  if (failure) throw failure;
}

async function repeatJob(
  job: Job,
  out: string,
  runAttempt: (job: Job, attempt: number) => Promise<SessionRecord>
): Promise<void> {
  const first = listTranscripts(out).filter((name) => name.startsWith(transcriptPrefix(job))).length + 1;
  let detail = '';
  for (let attempt = first; attempt < first + maxAttempts; attempt++) {
    const record = await runAttempt(job, attempt);
    if (record.end !== 'infrastructure') return;
    ({ detail } = record);
  }
  throw new Error(`${maxAttempts} attempts failed: ${detail}`);
}

function listTranscripts(out: string): string[] {
  return fs.readdirSync(path.join(out, 'transcripts'));
}

function transcriptPrefix({ task, condition, repetition }: Job): string {
  return `${task.id}-${condition.name}-${repetition}-`;
}

export function readRecords(out: string): SessionRecord[] {
  const file = path.join(out, 'sessions.jsonl');
  if (!fs.existsSync(file)) return [];
  const lines = fs.readFileSync(file, 'utf8').split('\n').filter(Boolean);
  return lines.map((line) => recordSchema.parse(JSON.parse(line)));
}

/** Returns the commit that every session in `out` measured, if it is known. */
export function readCandidateCommit(out: string): string | undefined {
  const settings = settingsSchema.parse(JSON.parse(fs.readFileSync(path.join(out, 'settings.json'), 'utf8')));
  return settings.conditions.find(({ name }) => name === candidateName)?.commit;
}

function describeRecord(record: SessionRecord): string {
  const { task, condition, repetition, success, end, detail, turns, costUsd } = record;
  return `${task} [${condition}] #${repetition}: ${success ? 'success' : 'failure'}, ${end} (${detail}), ${turns} turns, ${costUsd === undefined ? 'unknown cost' : `$${costUsd.toFixed(3)}`}`;
}

/** Runs both sessions of a pair next to each other, in random order, so that changes of the service affect both. */
export function planJobs(conditions: Condition[], { taskIds, repetitions }: RunOptions): Job[] {
  const random = createRandom(1);
  const shuffle = <T>(values: T[]): T[] =>
    values
      .map((value) => ({ value, key: random() }))
      .toSorted((a, b) => a.key - b.key)
      .map(({ value }) => value);
  return Array.from({ length: repetitions }, (_, index) => index + 1).flatMap((repetition) =>
    shuffle(tasks)
      .flatMap((task) => shuffle(conditions).map((condition) => ({ task, condition, repetition })))
      .filter(({ task }) => taskIds.length === 0 || taskIds.includes(task.id))
  );
}

/** Sessions with other tasks, tools, limits or agents are not comparable, so they may not share a directory. */
function pinSettings(conditions: Condition[], { out, limits }: RunOptions, claude: string): void {
  const settings = `${JSON.stringify(
    {
      tasks: hashDirectory(path.join(benchDirectory, 'tasks')),
      sources: hashDirectory(path.join(benchDirectory, '3rd-party')),
      limits,
      claude,
      harness: hashDirectory(path.join(benchDirectory, 'lib')),
      conditions: conditions.map(({ name, lint, format, fingerprint, commit }) => ({
        name,
        lint,
        format,
        fingerprint,
        commit,
      })),
    },
    undefined,
    2
  )}\n`;
  const file = path.join(out, 'settings.json');
  if (!fs.existsSync(file)) fs.writeFileSync(file, settings);
  else if (fs.readFileSync(file, 'utf8') !== settings) {
    throw new Error(`${file} describes other settings. Use another --out directory.`);
  }
}

async function runJob(
  root: string,
  { task, condition, repetition }: Job,
  attempt: number,
  { out, limits }: RunOptions
): Promise<SessionRecord> {
  const workspace = createWorkspace(root, task, condition);
  const transcript = path.join(
    out,
    'transcripts',
    `${transcriptPrefix({ task, condition, repetition })}${attempt}.jsonl`
  );
  const result = await runSession(task, condition, workspace, transcript, limits);
  const { passed, message } = checkWorkspace(root, task, workspace);
  return {
    task: task.id,
    condition: condition.name,
    repetition,
    attempt,
    success: passed,
    checkMessage: message,
    ...result,
  };
}

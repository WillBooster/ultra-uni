import fs from 'node:fs';
import path from 'node:path';

import { defineCommand, runCli } from '@willbooster/args';

import { buildCommit } from './lib/build.ts';
import { type CandidateOptions, prepareConditions } from './lib/condition.ts';
import { checkIsolation } from './lib/isolation.ts';
import { decisiveRepetitions, report } from './lib/report.ts';
import { readCandidateCommit, readRecords, run } from './lib/run.ts';
import { validateTasks } from './lib/validate.ts';
import { tasks } from './tasks/index.ts';

const limits = { model: 'claude-haiku-5-5', effort: 'medium', maxTurns: 60, maxBudgetUsd: 0.5, timeoutMs: 900_000 };

const candidateOptions = {
  ultraUni: {
    type: 'string',
    default: path.resolve(import.meta.dirname, '..'),
    description: 'Directory of the ultra-uni package to measure, with its dist/',
  },
  ultraUniLint: { type: 'string', default: 'npx ultra-uni lint src', description: 'Lint command of ultra-uni' },
  ultraUniFormat: {
    type: 'string',
    default: 'npx ultra-uni format --write src',
    description: 'Format command of ultra-uni',
  },
} as const;
const out = { type: 'string', required: true, description: 'Directory of the results' } as const;

await runCli({
  name: 'bench',
  commands: [
    defineCommand({
      name: 'build',
      description: 'Build ultra-uni from a commit for --ultra-uni',
      options: { out: { type: 'string', required: true, description: 'New directory of the build' } },
      positionals: { commit: { type: 'string', required: true, description: 'Commit, branch or tag' } },
      run: ({ commit, out: directory }) => console.log(`Built ${buildCommit(commit, directory)} in ${directory}.`),
    }),
    defineCommand({
      name: 'validate',
      description: 'Check every task against its starting state and its reference solution',
      options: candidateOptions,
      run: (options) =>
        withRoot((root) => {
          if (!validateTasks(root, prepare(root, options))) process.exitCode = 1;
        }),
    }),
    defineCommand({
      name: 'isolation',
      description: 'Check without cost what a session is told and what its commands can reach',
      options: candidateOptions,
      run: (options) => withRoot((root) => checkIsolation(root, prepare(root, options), limits)),
    }),
    defineCommand({
      name: 'run',
      description: 'Run the sessions that the results directory lacks. This costs money',
      options: {
        ...candidateOptions,
        out,
        repetitions: {
          type: 'number',
          default: decisiveRepetitions,
          description: 'Sessions per task and condition',
        },
        task: { type: 'string', multiple: true, choices: tasks.map(({ id }) => id), description: 'Run only this task' },
        concurrency: { type: 'number', default: 3, description: 'Sessions at a time' },
        maxTotalUsd: {
          type: 'number',
          required: true,
          description: 'Start no session whose budget could take the total above this amount',
        },
      },
      run: ({ task, ...options }) =>
        withRoot((root) => run(root, prepare(root, options), { ...options, taskIds: task ?? [], limits })),
    }),
    defineCommand({
      name: 'report',
      description: 'Compare the conditions',
      options: { out },
      run: (options) => console.log(report(readRecords(options.out), readCandidateCommit(options.out))),
    }),
  ],
});

function prepare(root: string, options: CandidateOptions) {
  return prepareConditions(path.join(root, 'tools'), options);
}

/**
 * The workspaces must lie outside this repository, whose instructions and ignore files would apply to them.
 * `os.tmpdir()` is too long on macOS for the temporary directory of a session.
 */
async function withRoot(action: (root: string) => void | Promise<void>): Promise<void> {
  const root = fs.mkdtempSync(path.join(fs.realpathSync('/tmp'), 'b-'));
  try {
    await action(root);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

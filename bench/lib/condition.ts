import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

import { z } from 'zod';

import { readBuildCommit } from './build.ts';
import { hashDirectory } from './files.ts';

export const baselineName = 'oxc';
export const candidateName = 'ultra-uni';
export type ConditionName = typeof baselineName | typeof candidateName;

const oxlintVersion = '1.99.0';
/** The release published together with that version of oxlint. */
const oxfmtVersion = '0.84.0';

export interface Condition {
  name: ConditionName;
  lint: string;
  format: string;
  /** A directory with a `package.json` and the installed `node_modules`. */
  toolchain: string;
  /** Configuration files of the tools, by their path in the workspace. */
  configuration: Record<string, string>;
  /** Identifies the installed tools, because builds of ultra-uni share a version. */
  fingerprint: string;
  /** The commit ultra-uni was built from, if it is known. */
  commit?: string;
}

export interface CandidateOptions {
  ultraUni: string;
  ultraUniLint: string;
  ultraUniFormat: string;
}

export function prepareConditions(root: string, options: CandidateOptions): Condition[] {
  const packageDirectory = path.resolve(options.ultraUni);
  if (!fs.existsSync(path.join(packageDirectory, 'dist', 'node.js'))) {
    throw new Error(`${packageDirectory} has no built package. Build ultra-uni there or pass --ultra-uni.`);
  }
  const packed = path.join(root, 'packed');
  fs.mkdirSync(packed, { recursive: true });
  const output = execFileSync(
    'npm',
    ['pack', '--json', '--ignore-scripts', '--pack-destination', packed, packageDirectory],
    { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }
  );
  const [archive] = z.tuple([z.object({ filename: z.string() })]).parse(JSON.parse(output));
  const archivePath = path.join(packed, archive.filename);
  return [
    {
      name: baselineName,
      lint: 'npx oxlint --format agent src',
      format: 'npx oxfmt src',
      toolchain: install(root, baselineName, [`oxlint@${oxlintVersion}`, `oxfmt@${oxfmtVersion}`]),
      // Without a configuration file, every oxfmt run prints advice to add one.
      configuration: { '.oxfmtrc.json': '{}\n' },
      fingerprint: `oxlint@${oxlintVersion} oxfmt@${oxfmtVersion}`,
    },
    {
      name: candidateName,
      lint: options.ultraUniLint,
      format: options.ultraUniFormat,
      toolchain: install(root, candidateName, [archivePath]),
      configuration: {},
      fingerprint: hashDirectory(path.join(root, candidateName, 'node_modules', 'ultra-uni')),
      commit: readBuildCommit(packageDirectory),
    },
  ];
}

export function runTool(command: string, cwd: string): { status: number | null; output: string } {
  try {
    return { status: 0, output: execFileSync('sh', ['-c', `${command} 2>&1`], { cwd, encoding: 'utf8' }) };
  } catch (error) {
    const { status, stdout } = z.object({ status: z.number().nullable(), stdout: z.string() }).parse(error);
    return { status, output: stdout };
  }
}

function install(root: string, name: string, packages: string[]): string {
  const directory = path.join(root, name);
  fs.mkdirSync(directory, { recursive: true });
  fs.writeFileSync(path.join(directory, 'package.json'), '{ "private": true }\n');
  execFileSync('npm', ['install', '--ignore-scripts', '--no-audit', '--no-fund', '--save-exact', ...packages], {
    cwd: directory,
    stdio: ['ignore', 'ignore', 'inherit'],
  });
  return directory;
}

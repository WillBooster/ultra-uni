import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

import { z } from 'zod';

import { packageName, platform } from './native.mjs';

const targets = [
  'darwin-arm64',
  'darwin-x64',
  'linux-arm64-gnu',
  'linux-arm64-musl',
  'linux-x64-gnu',
  'linux-x64-musl',
  'win32-x64',
];
const registry = 'https://registry.npmjs.org/';
const integrity = z.object({ dist: z.object({ integrity: z.string() }) });
const builds = z.array(z.object({ databaseId: z.number(), status: z.string(), conclusion: z.string().nullable() }));

// semantic-release tags after prepare. A failed platform publish must leave the version retryable.
export async function prepare(_, { cwd, nextRelease: { version, gitHead } }) {
  const run = await waitForBuild(gitHead);
  const temp = path.join(cwd, '.tmp');
  mkdirSync(temp, { recursive: true });
  const directory = mkdtempSync(path.join(temp, 'native-'));
  try {
    execFileSync('gh', ['run', 'download', String(run), '--dir', directory], { cwd, stdio: 'inherit' });
    const file = path.join(cwd, 'package.json');
    const main = JSON.parse(readFileSync(file, 'utf8'));
    const artifact = (target) => path.join(directory, 'ultra-uni-' + target);
    const packages = targets.map((target) => createPackage(cwd, artifact(target), target, version, main));
    const addon = path.join(artifact(platform()), 'ultra-uni.node');
    execFileSync('node', ['scripts/checkNativePackage.mjs', addon], { cwd, stdio: 'inherit' });
    const uploads = [];
    for (const pkg of packages) uploads.push(await publish(pkg, version));
    await Promise.all(uploads.map(waitForRegistry));
    main.optionalDependencies = Object.fromEntries(packages.map(({ name }) => [name, version]));
    writeFileSync(file, JSON.stringify(main, undefined, 2) + '\n');
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

async function waitForBuild(commit) {
  const deadline = Date.now() + 45 * 60_000;
  while (Date.now() < deadline) {
    const result = execFileSync(
      'gh',
      [
        'run',
        'list',
        '--workflow',
        'build-native.yml',
        '--branch',
        'main',
        '--event',
        'push',
        '--commit',
        commit,
        '--json',
        'databaseId,status,conclusion',
      ],
      { encoding: 'utf8' }
    );
    const runs = builds.parse(JSON.parse(result));
    const success = runs.find((run) => run.conclusion === 'success');
    if (success) return success.databaseId;
    if (runs.length > 0 && runs.every((run) => run.status === 'completed')) break;
    console.info('Waiting for Build Native on ' + commit);
    await delay(20_000);
  }
  throw new Error('No successful Build Native run for ' + commit);
}

export function createPackage(root, cwd, target, version, { author, license, repository }) {
  const [os, cpu, abi] = target.split('-');
  const name = packageName(target);
  const main = 'ultra-uni.node';
  if (statSync(path.join(cwd, main)).size === 0) throw new Error('Empty addon for ' + name);
  for (const file of ['LICENSE', 'NOTICE']) copyFileSync(path.join(root, file), path.join(cwd, file));
  const manifest = {
    name,
    version,
    author,
    license,
    repository,
    description: 'Prebuilt native addon for ultra-uni on ' + target,
    main,
    files: [main, 'LICENSE', 'NOTICE'],
    os: [os],
    cpu: [cpu],
    ...(os === 'linux' ? { libc: [abi === 'gnu' ? 'glibc' : 'musl'] } : {}),
    publishConfig: { access: 'public', registry },
  };
  writeFileSync(path.join(cwd, 'package.json'), JSON.stringify(manifest, undefined, 2) + '\n');
  writeFileSync(
    path.join(cwd, 'README.md'),
    `# ${name}

Install [ultra-uni](https://www.npmjs.com/package/ultra-uni) to select the matching native addon automatically.
`
  );
  return { name, cwd };
}

async function publish({ name, cwd }, version) {
  const output = execFileSync('npm', ['pack', '--dry-run', '--json', '--ignore-scripts'], { cwd, encoding: 'utf8' });
  const [local] = z.tuple([z.object({ integrity: z.string() })]).parse(JSON.parse(output));
  const url = registry + name + '/' + version;
  if (!(await matches(url, local.integrity))) {
    execFileSync('npm', ['publish', '--ignore-scripts', '--registry', registry], { cwd, stdio: 'inherit' });
  }
  return { url, expected: local.integrity };
}

async function waitForRegistry({ url, expected }) {
  const deadline = Date.now() + 10 * 60_000;
  while (Date.now() < deadline) {
    if (await matches(url, expected)) return;
    await delay(10_000);
  }
  throw new Error('No published package at ' + url);
}

async function matches(url, expected) {
  const response = await fetch(url);
  if (response.status === 404) return false;
  if (!response.ok) throw new Error(`GET ${url} returned ${response.status}`);
  if (integrity.parse(await response.json()).dist.integrity !== expected) {
    throw new Error('Published package differs from the build at ' + url);
  }
  return true;
}

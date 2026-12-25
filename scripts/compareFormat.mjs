// Compares our formatters with an established one over a directory of real files:
//
//   node scripts/compareFormat.mjs <directory> <command> [argument...]
//
// The command formats its working directory in place, such as `/path/to/oxfmt .`. It runs on a
// copy, so the directory never changes.
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const MAX_LISTED = 20;
const MAX_DIAGNOSTIC_LENGTH = 4000;

const [corpus, command, ...args] = process.argv.slice(2);
if (!corpus || !command) {
  console.error('Usage: node scripts/compareFormat.mjs <directory> <command> [argument...]');
  process.exit(1);
}

const workDir = fs.mkdtempSync(path.join(os.tmpdir(), 'ultra-uni-compare-'));
const oursDir = path.join(workDir, 'ours');
const theirsDir = path.join(workDir, 'theirs');
fs.mkdirSync(oursDir);
// A link in the copy would let the command write to the directory.
fs.cpSync(fs.realpathSync(corpus), theirsDir, {
  recursive: true,
  filter: (source) => !fs.lstatSync(source).isSymbolicLink(),
});

const problems = execFileSync(
  'cargo',
  ['run', '--release', '--quiet', '--example', 'format_directory', '--', path.resolve(corpus), oursDir],
  {
    cwd: path.resolve(import.meta.dirname, '..'),
    encoding: 'utf8',
    maxBuffer: 2 ** 30,
    stdio: ['ignore', 'pipe', 'inherit'],
  }
);
const yardstick = spawnSync(command, args, {
  cwd: theirsDir,
  encoding: 'utf8',
  maxBuffer: 2 ** 30,
  stdio: ['ignore', 'ignore', 'pipe'],
});
if (yardstick.error) throw yardstick.error;

const files = listFiles(oursDir);
// The other formatter may need them, such as its configuration, but they are not differences.
for (const file of new Set(listFiles(theirsDir)).difference(new Set(files))) fs.rmSync(path.join(theirsDir, file));
let lineCount = 0;
let differentLineCount = 0;
const differences = [];
for (const file of files) {
  const ours = path.join(oursDir, file);
  const theirs = path.join(theirsDir, file);
  lineCount += fs.readFileSync(theirs, 'utf8').match(/[^\n]*\n|[^\n]+$/g)?.length ?? 0;
  if (fs.readFileSync(ours).equals(fs.readFileSync(theirs))) continue;
  const { stdout } = spawnSync('git', ['diff', '--no-index', '--numstat', '-z', theirs, ours], { encoding: 'utf8' });
  const [added, removed] = stdout.split('\t').map(Number);
  // A long line that the other formatter breaks counts once for each of its parts.
  differentLineCount += removed;
  differences.push({ file, changed: added + removed });
}

const percent = (part, whole) => `${((100 * part) / Math.max(whole, 1)).toFixed(1)}%`;
const identical = files.length - differences.length;
process.stdout.write(problems);
differences.sort((a, b) => b.changed - a.changed);
for (const { file, changed } of differences.slice(0, MAX_LISTED)) console.log(`different\t${file}\t${changed} lines`);
console.log(`
${files.length} files formatted
${problems.split('\n').filter((line) => line.startsWith('rejected')).length} files rejected
${problems.split('\n').filter((line) => line.startsWith('unstable')).length} files unstable
${identical} files identical (${percent(identical, files.length)})
${lineCount - differentLineCount} of ${lineCount} lines identical (${percent(lineCount - differentLineCount, lineCount)})

To read the differences and then delete them:
  git diff --no-index ${theirsDir} ${oursDir}
  rm -r ${workDir}`);

// Formatters fail when any file has a syntax error and still format the others, so the comparison
// is useful, but a wrong option also ends here with every file as it was.
if (yardstick.status !== 0) {
  console.error(`
The other formatter ended with ${yardstick.signal ?? `status ${yardstick.status}`}, so files that it did not format count above:
${yardstick.stderr.trim().slice(-MAX_DIAGNOSTIC_LENGTH)}`);
  process.exitCode = 1;
}

function listFiles(directory) {
  return fs
    .readdirSync(directory, { recursive: true, withFileTypes: true })
    .filter((entry) => !entry.isDirectory())
    .map((entry) => path.relative(directory, path.join(entry.parentPath, entry.name)));
}

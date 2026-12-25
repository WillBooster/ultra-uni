// Compares our formatters with an established one over a directory of real files:
//
//   work=$(mktemp -d)
//   cp -R <directory>/. "$work/source"
//   chmod -R u+w "$work"
//   cp -R "$work/source" "$work/reference"
//   (cd "$work/reference" && /path/to/oxfmt .)
//   node scripts/compareFormat.mjs "$work"
//
// Run the last line again after changing a formatter. Each run writes our results to a new directory
// in "$work".
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const MAX_LISTED = 20;

const [workDir] = process.argv.slice(2).map((argument) => path.resolve(argument));
if (!workDir) {
  console.error('Usage: node scripts/compareFormat.mjs <work directory>');
  process.exit(1);
}
const source = path.join(workDir, 'source');
const reference = path.join(workDir, 'reference');
const output = fs.mkdtempSync(path.join(workDir, 'ours-'));

const problems = execFileSync(
  'cargo',
  ['run', '--release', '--quiet', '--example', 'format_directory', '--', source, output],
  {
    cwd: path.resolve(import.meta.dirname, '..'),
    encoding: 'utf8',
    maxBuffer: 2 ** 30,
    stdio: ['ignore', 'pipe', 'inherit'],
  }
);

const files = fs
  .readdirSync(output, { recursive: true, withFileTypes: true })
  .filter((entry) => entry.isFile())
  .map((entry) => path.relative(output, path.join(entry.parentPath, entry.name)));
let lineCount = 0;
let differentLineCount = 0;
let untouchedCount = 0;
const differences = [];
for (const file of files) {
  const ours = path.join(output, file);
  const theirs = path.join(reference, file);
  const theirText = fs.readFileSync(theirs, 'utf8');
  lineCount += theirText.match(/[^\n]*\n|[^\n]+$/g)?.length ?? 0;
  if (fs.readFileSync(ours, 'utf8') === theirText) continue;
  if (fs.readFileSync(path.join(source, file), 'utf8') === theirText) untouchedCount++;
  const { stdout } = spawnSync('git', ['diff', '--no-index', '--numstat', '-z', theirs, ours], { encoding: 'utf8' });
  const [added, removed] = stdout.split('\t').map(Number);
  // A long line that the other formatter breaks counts once for each of its parts.
  differentLineCount += removed;
  differences.push({ file, changed: added + removed });
}

const percent = (part, whole) => `${((100 * part) / Math.max(whole, 1)).toFixed(1)}%`;
const quote = (text) => `'${text.replaceAll("'", String.raw`'\''`)}'`;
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
${untouchedCount} of the different files are the same in source and reference, so the other formatter may have skipped them

To read the differences:
  git diff --no-index --diff-filter=M ${quote(reference)} ${quote(output)}`);

#!/usr/bin/env node
import { parseArgs } from 'node:util';

import { cleanFiles } from './cleanFiles.mjs';
import { findClones, format, measureSummary } from './engine.mjs';
import { formatConfigs } from './formatConfig.mjs';
import { lintFiles } from './lintCommand.mjs';
import { processFiles } from './parallelFiles.mjs';
import { collect, configuredFiles, languageOf, repositoryRootOf, requireFiles } from './selection.mjs';
import { printError, readSource } from './sourceFiles.mjs';

const usage = `Usage: ultra-uni <command> [options] <paths...>
  lint     [--cache] [--config file] [--fix [--unsafe] | --fix-dangerously]
           [--deny-warnings | --max-warnings N] [--quiet] [--json | --format json]
           [--type-aware] [--type-check] [--project-config file.json]
  format   [--cache] [--check | --write] [--profile default|oxfmt]
  measure  Print aggregate complexity metrics as JSON
  clones   [--min-tokens N] [--min-similarity N]
           Print groups of copied code as JSON, the most redundant lines first

Pass files or directories. Directory searches skip nested Git repositories,
dependencies, build outputs, lockfiles, test fixtures, symlinks and ignored paths.
Narrow the selection with --language <name>, --ignore-path <file> and
--ignore-pattern <gitignore-pattern>. Each can be repeated.
Use --no-error-on-unmatched-pattern to allow an empty selection.
Named paths that are missing, unsupported, submodules or symbolic links are skipped
with a note.
Automatic ignore files must be regular files. A linked ignore file stops the search.
Use --cache to remember clean single-file checks under .cache/ultra-uni.

lint reads the nearest .oxlintrc.json, .oxlintrc.jsonc or oxlint.config.ts, and format
the nearest .oxfmtrc.json, .oxfmtrc.jsonc or oxfmt.config.ts, [fmt] in bunfig.toml and
.editorconfig. --config and --profile outrank them.

--type-aware adds project lint rules. --type-check also reports type errors.
They check the selected JS, TS and TSX files under the current directory.
--type-check reads no other files. Without it, the checks also read the script
files and package.json files that Git tracks. The tsconfig.json that includes a file sets its options, and
--project-config accepts checkProject options that outrank it.

Use --stdin-filepath <path> instead of paths to read standard input.
With standard input, format prints the result unless --check is set.
With files, format checks unless --write is set.`;

try {
  process.exitCode = await main(process.argv.slice(2));
} catch (error) {
  printError(error.message);
  process.exitCode = 2;
}

async function main([command, ...args]) {
  const flag = { type: 'boolean' };
  const string = { type: 'string' };
  const list = { ...string, multiple: true };
  const commands = new Map([
    [
      'lint',
      {
        config: string,
        cache: flag,
        fix: flag,
        'fix-dangerously': flag,
        unsafe: flag,
        'deny-warnings': flag,
        'max-warnings': string,
        quiet: flag,
        json: flag,
        format: { ...string, short: 'f' },
        'type-aware': flag,
        'type-check': flag,
        'project-config': string,
      },
    ],
    ['format', { cache: flag, check: flag, write: flag, profile: string }],
    ['measure', {}],
    ['clones', { 'min-tokens': string, 'min-similarity': string }],
  ]);
  if (command === '--help' || command === '-h') return help();
  if (!commands.has(command)) throw new Error(usage);
  const { positionals, values } = parseArgs({
    args,
    allowPositionals: true,
    options: {
      ...commands.get(command),
      language: list,
      'ignore-pattern': list,
      'ignore-path': list,
      'no-error-on-unmatched-pattern': flag,
      'stdin-filepath': string,
      help: { ...flag, short: 'h' },
    },
  });
  if (values.help) return help();
  if (values['fix-dangerously']) {
    if (values.fix) throw new Error('Choose one of --fix and --fix-dangerously');
    values.fix = true;
    values.unsafe = true;
  }
  validateOptions(values, positionals);
  const stdin = values['stdin-filepath'];
  const { files, skipped } =
    stdin === undefined
      ? collect(positionals, command, values)
      : { files: new Map([[stdin, languageOf(stdin)]]), skipped: [] };
  if (skipped.length > 0) printError(`Skipped: ${skipped.join(', ')}`);
  if (command === 'format') return formatFiles(values, files);
  if (command === 'lint') return lintFiles(values, files, printError);
  requireFiles([...files], values);
  return run(command === 'clones' ? compareFiles(values) : measureFiles(), files, stdin !== undefined);
}

function help() {
  console.log(usage);
  return 0;
}

function validateOptions(values, positionals) {
  const stdin = values['stdin-filepath'];
  if (stdin === undefined && positionals.length === 0 && !values['no-error-on-unmatched-pattern']) {
    throw new Error('Pass paths or --stdin-filepath');
  }
  if (stdin !== undefined && values.cache) throw new Error('--cache requires files on disk');
  const filters = values.language || values['ignore-path'] || values['ignore-pattern'];
  if (stdin !== undefined && (positionals.length > 0 || filters || values.write || values.fix)) {
    throw new Error('--stdin-filepath cannot be combined with paths, filters, --write or --fix');
  }
  if (values.write && values.check) throw new Error('Choose one of --check and --write');
  if (values.unsafe && !values.fix) throw new Error('--unsafe requires --fix');
}

function run(action, files, stdin) {
  let status = 0;
  for (const [file, language] of files) {
    try {
      const source = readSource(stdin ? 0 : file);
      action.process(file, language, source);
    } catch (error) {
      printError(`${file}: ${error.message}`);
      status = 2;
    }
  }
  action.finish(status);
  return status;
}

function measureFiles() {
  const totals = { functionCount: 0, cyclomaticComplexity: 0, cognitiveComplexity: 0, ncss: 0, maxNestingDepth: 0 };
  const directivesIgnored = [];
  return {
    process(file, language, source) {
      const metrics = measureSummary(language, source);
      for (const key of ['functionCount', 'cyclomaticComplexity', 'cognitiveComplexity', 'ncss']) {
        totals[key] += metrics[key];
      }
      totals.maxNestingDepth = Math.max(totals.maxNestingDepth, metrics.maxNestingDepth);
      if (metrics.directivesIgnored) directivesIgnored.push(file);
    },
    finish(status) {
      if (!status) console.log(JSON.stringify({ ...totals, directivesIgnored }));
    },
  };
}

function compareFiles(flags) {
  const options = {
    minTokens: readInteger(flags, 'min-tokens'),
    minSimilarity: readInteger(flags, 'min-similarity'),
  };
  findClones({}, options);
  const sources = Object.create(null);
  return {
    process(file, _language, source) {
      sources[file] = source;
    },
    finish(status) {
      if (!status) console.log(JSON.stringify(findClones(sources, options)));
    },
  };
}

function readInteger(flags, name) {
  const value = flags[name];
  if (value === undefined) return;
  if (!/^\d+$/.test(value)) throw new Error(`--${name} requires a non-negative integer`);
  return Number(value);
}

async function formatFiles(flags, files) {
  const explicit = flags.profile === undefined ? undefined : { profile: flags.profile };
  if (explicit) format('text', '', explicit);
  const cache = flags.cache ? cleanFiles('format') : undefined;
  const isStdin = flags['stdin-filepath'] !== undefined;
  const prints = isStdin && !flags.check;
  const configs = formatConfigs(repositoryRootOf(), printError);
  const configured = await configuredFiles(files, configs);
  const layouts = configured.map(({ file, language, settings }) => ({
    file,
    language,
    ...(explicit ? { options: explicit } : settings?.(language)),
  }));
  const selected = layouts.filter(({ conflict }) => conflict === undefined);
  noteConflicts(layouts);
  if (prints && selected.length === 0) {
    process.stdout.write(readSource(0));
    return 0;
  }
  if (!isStdin) requireFiles(configured, flags);
  const tasks = selected.map(({ file, language, options }) => {
    return { file, language, options, isStdin, cached: cache?.lookup(file, language, options) };
  });
  const results = await processFiles(tasks, { command: 'format', writes: flags.write, returnsCode: prints });
  for (const [index, { fingerprint }] of results.entries()) {
    if (fingerprint) cache.record(tasks[index].cached.id, fingerprint);
  }
  cache?.save();
  return prints ? printFormatted(results) : listChanged(results, tasks, flags.write);
}

/** Names the files that keep their layout because the one of ultra-uni would contradict their configuration. */
function noteConflicts(layouts) {
  const groups = new Map();
  for (const layout of layouts) {
    if (!layout.conflict) continue;
    if (!groups.has(layout.conflict)) groups.set(layout.conflict, []);
    groups.get(layout.conflict).push(layout);
  }
  for (const [conflict, files] of groups) {
    const languages = [...new Set(files.map(({ language }) => language))].join(', ');
    const count = files.length === 1 ? files[0].file : `${files.length} files`;
    printError(`Left ${count} as written: ultra-uni cannot format ${languages} with ${conflict}`);
  }
}

function printFormatted([result]) {
  if (result.error) printError(result.error);
  else process.stdout.write(result.code);
  return result.status;
}

function listChanged(results, tasks, writes) {
  for (const [index, result] of results.entries()) {
    if (result.error) printError(result.error);
    else if (result.changed) console.log(tasks[index].file);
  }
  if (results.some(({ error }) => error)) return 2;
  return !writes && results.some(({ changed }) => changed) ? 1 : 0;
}

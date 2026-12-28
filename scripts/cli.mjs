#!/usr/bin/env node
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';

import ignore from 'ignore';

import { checkProject, findClones, format, lint, lintAndFix, measureSummary, verifyFiles } from '../dist/node.js';
import { cleanFiles } from './cleanFiles.mjs';
import { lintOutput } from './lintOutput.mjs';
import { collect, languageOf } from './selection.mjs';
import { readSource, replaceFile } from './sourceFiles.mjs';

const usage = `Usage: ultra-uni <command> [options] <paths...>
  lint     [--cache] [--config file.json] [--fix [--unsafe] | --fix-dangerously]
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
Named paths that are missing, unsupported or symbolic links are skipped with a note.
Automatic ignore files must be regular files. A linked ignore file stops the search.
Use --cache to remember clean single-file checks under .cache/ultra-uni.

--type-aware adds project lint rules. --type-check also reports type errors.
Only selected JS, TS, TSX and package.json files under the current directory
form the project. --project-config accepts checkProject options.

Use --stdin-filepath <path> instead of paths to read standard input.
With standard input, format prints the result unless --check is set.
With files, format checks unless --write is set.`;

try {
  process.exitCode = main(process.argv.slice(2));
} catch (error) {
  console.error(error.message);
  process.exitCode = 2;
}

function main([command, ...args]) {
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
  if (skipped.length > 0) console.error(`Skipped: ${skipped.join(', ')}`);
  if (files.size === 0 && !values['no-error-on-unmatched-pattern']) throw new Error('No supported files selected');
  const actions = { clones: compareFiles, format: formatFiles, lint: lintFiles, measure: measureFiles };
  return run(actions[command](values, files), files, stdin !== undefined);
}

function help() {
  console.log(usage);
  return 0;
}

function validateOptions(values, positionals) {
  const stdin = values['stdin-filepath'];
  if (stdin === undefined && positionals.length === 0) throw new Error('Pass paths or --stdin-filepath');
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
      status = Math.max(status, action.process(file, language, source));
    } catch (error) {
      console.error(`${file}: ${error.message}`);
      status = 2;
    }
  }
  return action.finish?.(status) ?? status;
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
      return 0;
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
      return 0;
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

function formatFiles(flags) {
  const options = flags.profile === undefined ? undefined : { profile: flags.profile };
  if (options) format('text', '', options);
  const cache = flags.cache ? cleanFiles('format', options) : undefined;
  return {
    process(file, language, source) {
      if (cache?.hit(file, language, source)) return 0;
      const formatted = format(language, source, options);
      if (flags['stdin-filepath'] !== undefined && !flags.check) {
        process.stdout.write(formatted);
        return 0;
      }
      if (formatted === source) {
        cache?.record(file, language, source);
        return 0;
      }
      if (!flags.write) {
        console.log(file);
        return 1;
      }
      replaceFile(file, source, formatted);
      console.log(file);
      return 0;
    },
    finish() {
      cache?.save();
    },
  };
}

function lintFiles(flags, files) {
  const options = readConfig(flags.config);
  if (options !== undefined) lint('text', '', options);
  const project = lintProject(flags, files, options);
  const output = lintOutput(flags, files.size);
  const cache = flags.cache ? cleanFiles('lint', options) : undefined;
  return {
    process(file, language, source) {
      if (project?.defer(file) || cache?.hit(file, language, source)) {
        project?.add(file, source, []);
        return 0;
      }
      const { code, diagnostics: findings } = flags.fix
        ? lintAndFix(language, source, { ...options, unsafe: Boolean(flags.unsafe) })
        : { code: source, diagnostics: lint(language, source, options) };
      if (code !== source) replaceFile(file, source, code);
      if (findings.length === 0) cache?.record(file, language, code);
      if (project) project.add(file, code, findings);
      else output.add(file, code, findings);
      return 0;
    },
    finish(status) {
      project?.report(output, status);
      cache?.save();
      return Math.max(status, output.finish());
    },
  };
}

function readConfig(file) {
  return file === undefined ? undefined : JSON.parse(readFileSync(file, 'utf8'));
}

function lintProject(flags, files, lintOptions) {
  const project = projectOptions(flags);
  if (!project) return;
  const sources = projectSources(files);
  if (!sources) return;
  const pending = new Map();
  const shared = !flags.fix && !flags.cache;
  const analyze = shared
    ? (checks) => verifyFiles(sources, { lint: lintOptions, project: checks })
    : (checks) => checks && checkProject(sources, checks);
  return {
    defer(file) {
      return shared && Object.hasOwn(sources, file);
    },
    add(file, code, findings) {
      if (Object.hasOwn(sources, file)) sources[file] = code;
      pending.set(file, { findings, text: flags.format && findings.length > 0 ? code : undefined });
    },
    report(output, status) {
      const result = analyze(status === 2 ? undefined : project);
      for (const [file, { findings, text }] of pending) {
        output.add(file, text ?? sources[file], combineDiagnostics(file, findings, result));
      }
    },
  };
}

function projectOptions(flags) {
  const config = flags['project-config'];
  if (!flags['type-aware'] && !flags['type-check']) {
    if (config !== undefined) throw new Error('--project-config requires --type-aware or --type-check');
    return;
  }
  if (flags['stdin-filepath'] !== undefined) throw new Error('Project checks require file or directory paths');
  const options = readConfig(config);
  if (options !== undefined) checkProject({}, options);
  return { ...options, typeCheck: Boolean(flags['type-check']) };
}

function combineDiagnostics(file, findings, result) {
  const project = result?.lint[file] ?? [];
  const types = result?.types[file] ?? [];
  if (project.length === 0 && types.length === 0) return findings;
  const combined = [...findings, ...project, ...types];
  return combined.toSorted((a, b) => a.start.line - b.start.line || a.start.column - b.start.column);
}

function projectSources(files) {
  const sources = Object.create(null);
  let hasTypeScript = false;
  for (const [file, language] of files) {
    if (!['javascript', 'typescript', 'tsx'].includes(language) && path.basename(file) !== 'package.json') continue;
    if (!ignore.isPathValid(file) || path.win32.parse(file).root || (path.sep === '/' && file.includes('\\'))) {
      throw new Error(`${file}: Expected a project path under the current directory`);
    }
    hasTypeScript ||= language === 'typescript' || language === 'tsx';
    sources[file] = '';
  }
  return hasTypeScript ? sources : undefined;
}

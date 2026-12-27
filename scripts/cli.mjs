#!/usr/bin/env node
import { execFileSync, spawnSync } from 'node:child_process';
import {
  accessSync,
  constants,
  copyFileSync,
  lstatSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';

import { detectLanguage, fix, format, lint, measureSummary } from '../dist/node.js';

const usage = `Usage: ultra-uni <command> [options] <files...>
  lint     [--config file.json] [--fix [--unsafe]] [--deny-warnings] [--json]
  format   [--check | --write]
  measure  Print aggregate complexity metrics as JSON

Pass regular files. Use --stdin-filepath <path> instead
of paths to read standard input. With standard input, format prints the result
unless --check is set. With files, format checks unless --write is set.`;

try {
  process.exitCode = main(process.argv.slice(2));
} catch (error) {
  console.error(error.message);
  process.exitCode = 2;
}

function main([command, ...args]) {
  const flag = { type: 'boolean' };
  const string = { type: 'string' };
  const commands = new Map([
    ['lint', { config: string, fix: flag, unsafe: flag, 'deny-warnings': flag, json: flag }],
    ['format', { check: flag, write: flag }],
    ['measure', {}],
  ]);
  if (command === '--help' || command === '-h') return help();
  if (!commands.has(command)) throw new Error(usage);
  const { positionals, values } = parseArgs({
    args,
    allowPositionals: true,
    options: { ...commands.get(command), 'stdin-filepath': string, help: { ...flag, short: 'h' } },
  });
  if (values.help) return help();
  validateOptions(values, positionals);
  const stdin = values['stdin-filepath'];
  const files = stdin === undefined ? collect(positionals) : new Map([[stdin, languageOf(stdin)]]);
  if (files.size === 0) throw new Error('Pass files or --stdin-filepath');
  const action =
    command === 'measure' ? measureFiles() : command === 'format' ? formatFiles(values) : lintFiles(values);
  return run(action, files, stdin !== undefined);
}

function help() {
  console.log(usage);
  return 0;
}

function validateOptions(values, positionals) {
  const stdin = values['stdin-filepath'];
  if (stdin !== undefined && (positionals.length > 0 || values.write || values.fix)) {
    throw new Error('--stdin-filepath cannot be combined with paths, --write or --fix');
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
  action.finish?.(status);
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
      return 0;
    },
    finish(status) {
      if (!status) console.log(JSON.stringify({ ...totals, directivesIgnored }));
    },
  };
}

function formatFiles(flags) {
  return {
    process(file, language, source) {
      const formatted = format(language, source);
      if (flags['stdin-filepath'] !== undefined && !flags.check) {
        process.stdout.write(formatted);
        return 0;
      }
      if (formatted === source) return 0;
      if (!flags.write) {
        console.log(file);
        return 1;
      }
      replaceFile(file, source, formatted);
      console.log(file);
      return 0;
    },
  };
}

function lintFiles(flags) {
  const options = flags.config === undefined ? undefined : JSON.parse(readFileSync(flags.config, 'utf8'));
  if (options !== undefined) lint('text', '', options);
  const diagnostics = [];
  return {
    process(file, language, source) {
      const code = flags.fix ? fix(language, source, { ...options, unsafe: Boolean(flags.unsafe) }) : source;
      const findings = lint(language, code, options);
      if (code !== source) replaceFile(file, source, code);
      report(file, findings, flags.json ? diagnostics : undefined);
      return findings.some(({ severity }) => flags['deny-warnings'] || severity === 'error') ? 1 : 0;
    },
    finish() {
      if (flags.json) console.log(JSON.stringify(diagnostics));
    },
  };
}

function report(file, findings, diagnostics) {
  for (const finding of findings) {
    if (diagnostics) diagnostics.push({ file, ...finding });
    else {
      const { line, column } = finding.start;
      console.log(`${file}:${line}:${column} ${finding.severity} ${finding.rule} ${finding.message}`);
    }
  }
}

function replaceFile(file, source, replacement) {
  const original = lstatSync(file);
  if (!original.isFile() || original.nlink !== 1) throw new Error('Expected a regular file with one link');
  accessSync(file, constants.W_OK);
  const directory = mkdtempSync(path.resolve(path.dirname(file), '.ultra-uni-'));
  const staged = path.join(directory, 'source');
  try {
    stageFile(file, staged);
    writeFileSync(staged, replacement, { flush: true });
    const copy = lstatSync(staged);
    if (copy.uid !== original.uid || copy.gid !== original.gid || copy.mode !== original.mode) {
      throw new Error('Cannot preserve file ownership and permissions');
    }
    if (readSource(file) !== source) throw new Error('File changed during analysis');
    renameSync(staged, file);
  } catch (error) {
    // A copied macOS ACL can forbid deleting even the private copy.
    if (process.platform === 'darwin') spawnSync('/bin/chmod', ['-N', staged]);
    try {
      rmSync(directory, { recursive: true, force: true });
    } catch (error) {
      console.error(error.message);
    }
    throw error;
  }
  rmSync(directory, { recursive: true });
}

function stageFile(file, staged) {
  if (process.platform === 'win32') return copyFileSync(file, staged, constants.COPYFILE_EXCL);
  // Node's copyFile omits file-specific ACLs on macOS.
  const cp = process.platform === 'darwin' ? '/bin/cp' : 'cp';
  execFileSync(cp, ['-p', path.resolve(file), staged]);
}

function readSource(file) {
  const bytes = readFileSync(file);
  if (bytes.includes(0)) throw new Error('Unexpected NUL byte');
  return new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
}

function collect(paths) {
  const files = new Map();
  const cwd = logicalDirectory();
  for (const input of paths.toSorted()) {
    if (!lstatSync(input).isFile()) throw new Error(`${input}: Expected a regular file`);
    const target = realpathSync.native(input);
    const file = path.relative('.', target);
    const language = languageOf(selectedPath(path.resolve(cwd, input), target));
    if (files.has(file) && files.get(file) !== language) throw new Error(`${input}: Conflicting languages for ${file}`);
    files.set(file, language);
  }
  return files;
}

// Lexical normalization of "link/.." can change which file the path names.
function selectedPath(logical, physical) {
  if (logical === physical) return physical;
  try {
    return realpathSync.native(logical) === physical ? logical : physical;
  } catch {
    return physical;
  }
}

function logicalDirectory() {
  const cwd = process.cwd();
  const { PWD } = process.env;
  return PWD && path.isAbsolute(PWD) ? selectedPath(PWD, cwd) : cwd;
}

function languageOf(file) {
  const language = detectLanguage(file);
  if (!language) throw new Error(`${file}: Unsupported file type`);
  return language;
}

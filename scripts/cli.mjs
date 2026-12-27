#!/usr/bin/env node
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  accessSync,
  constants,
  copyFileSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import path from 'node:path';
import { parseArgs } from 'node:util';

import ignore from 'ignore';

import {
  checkProject,
  detectLanguage,
  format,
  lint,
  lintAndFix,
  measureSummary,
  supportedLanguages,
} from '../dist/node.js';

const usage = `Usage: ultra-uni <command> [options] <paths...>
  lint     [--cache] [--config file.json] [--fix [--unsafe]] [--deny-warnings | --max-warnings N] [--quiet] [--json]
           [--type-aware] [--type-check] [--project-config file.json]
  format   [--cache] [--check | --write]
  measure  Print aggregate complexity metrics as JSON

Pass files or directories. Directory searches skip nested Git repositories,
dependencies, build outputs, lockfiles, test fixtures, symlinks and ignored paths.
Narrow the selection with --language <name>, --ignore-path <file> and
--ignore-pattern <gitignore-pattern>. Each can be repeated.
Use --no-error-on-unmatched-pattern to allow an empty selection.
Automatic ignore files must be regular files. A linked ignore file stops the search.
Use --cache to remember clean single-file checks under .cache/ultra-uni.

--type-aware adds project lint rules. --type-check also reports type errors.
Only selected JS, TS, TSX and package.json files under the current directory
form the project. --project-config accepts checkProject options.

Use --stdin-filepath <path> instead of paths to read standard input.
With standard input, format prints the result unless --check is set.
With files, format checks unless --write is set.`;

const excluded = ignore().add(`.git/
.hg/
.svn/
node_modules/
vendor/
.yarn/
.venv/
venv/
.cache/
.gradle/
.next/
.tmp/
dist/
build/
coverage/
target/
__generated__/
__fixtures__/
**/test/fixtures/
**/tests/fixtures/
test-fixtures/
*.min.js
*.min.mjs
*.min.cjs
*.min.css
*.lock
package-lock.json
npm-shrinkwrap.json
pnpm-lock.yaml`);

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
        unsafe: flag,
        'deny-warnings': flag,
        'max-warnings': string,
        quiet: flag,
        json: flag,
        'type-aware': flag,
        'type-check': flag,
        'project-config': string,
      },
    ],
    ['format', { cache: flag, check: flag, write: flag }],
    ['measure', {}],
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
  validateOptions(values, positionals);
  const stdin = values['stdin-filepath'];
  const files = stdin === undefined ? collect(positionals, command, values) : new Map([[stdin, languageOf(stdin)]]);
  if (files.size === 0 && !values['no-error-on-unmatched-pattern']) throw new Error('No supported files selected');
  const action =
    command === 'measure' ? measureFiles() : command === 'format' ? formatFiles(values) : lintFiles(values, files);
  return run(action, files, stdin !== undefined);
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

function formatFiles(flags) {
  const cache = flags.cache ? cleanFiles('format') : undefined;
  return {
    process(file, language, source) {
      if (cache?.hit(language, source)) return 0;
      const formatted = format(language, source);
      if (flags['stdin-filepath'] !== undefined && !flags.check) {
        process.stdout.write(formatted);
        return 0;
      }
      if (formatted === source) {
        cache?.record(language, source);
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
    finish: cache?.save,
  };
}

function lintFiles(flags, files) {
  const options = readConfig(flags.config);
  if (options !== undefined) lint('text', '', options);
  const project = lintProject(flags, files);
  const output = lintOutput(flags);
  const cache = flags.cache ? cleanFiles('lint', options) : undefined;
  return {
    process(file, language, source) {
      if (cache?.hit(language, source)) {
        project?.add(file, source, []);
        return 0;
      }
      const { code, diagnostics: findings } = flags.fix
        ? lintAndFix(language, source, { ...options, unsafe: Boolean(flags.unsafe) })
        : { code: source, diagnostics: lint(language, source, options) };
      if (code !== source) replaceFile(file, source, code);
      if (findings.length === 0) cache?.record(language, code);
      if (project) project.add(file, code, findings);
      else output.add(file, findings);
      return 0;
    },
    finish(status) {
      project?.report(output, status);
      cache?.save();
      return Math.max(status, output.finish());
    },
  };
}

function cleanFiles(command, options) {
  const directory = path.resolve('.cache/ultra-uni');
  for (const dir of [path.dirname(directory), directory]) {
    mkdirSync(dir, { recursive: true });
    if (!lstatSync(dir).isDirectory()) throw new Error(`${dir}: Expected a cache directory`);
  }
  const file = path.join(directory, `${command}.cache`);
  const previous = readCleanFiles(file);
  const current = new Set();
  const build = createHash('sha256')
    .update(readFileSync(new URL('../dist/ultra_uni_bg.wasm', import.meta.url)))
    .update(readFileSync(new URL(import.meta.url)))
    .update(JSON.stringify([command, options]))
    .digest('hex');
  const key = (language, source) =>
    createHash('sha256').update(build).update(language).update('\0').update(source).digest('hex');
  return {
    hit(language, source) {
      const id = key(language, source);
      if (!previous.has(id) && !current.has(id)) return false;
      current.add(id);
      return true;
    },
    record(language, source) {
      current.add(key(language, source));
    },
    save() {
      if ([...current].every((id) => previous.has(id))) return;
      for (const id of current) previous.delete(id);
      const retained = [...previous].slice(-8192);
      saveCleanFiles(directory, file, [...retained, ...current]);
    },
  };
}

function saveCleanFiles(directory, file, current) {
  const staging = mkdtempSync(path.join(directory, '.staging-'));
  const next = path.join(staging, 'clean');
  try {
    writeFileSync(next, JSON.stringify(current));
    renameSync(next, file);
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

function readCleanFiles(file) {
  const entry = lstatSync(file, { throwIfNoEntry: false });
  if (!entry) return new Set();
  if (!entry.isFile()) throw new Error(`${file}: Expected a regular cache file`);
  const keys = JSON.parse(readFileSync(file, 'utf8'));
  if (!Array.isArray(keys)) throw new Error(`${file}: Invalid cache`);
  return new Set(keys);
}

function readConfig(file) {
  return file === undefined ? undefined : JSON.parse(readFileSync(file, 'utf8'));
}

function lintProject(flags, files) {
  const config = flags['project-config'];
  if (!flags['type-aware'] && !flags['type-check']) {
    if (config !== undefined) throw new Error('--project-config requires --type-aware or --type-check');
    return;
  }
  if (flags['stdin-filepath'] !== undefined) throw new Error('Project checks require file or directory paths');
  const options = readConfig(config);
  if (options !== undefined) checkProject({}, options);
  const sources = projectSources(files);
  if (!sources) return;
  const pending = new Map();
  return {
    add(file, code, findings) {
      if (Object.hasOwn(sources, file)) sources[file] = code;
      pending.set(file, findings);
    },
    report(output, status) {
      const result = status === 2 ? undefined : checkProject(sources, options);
      for (const [file, findings] of pending) {
        output.add(file, combineDiagnostics(file, findings, result, flags['type-check']));
      }
    },
  };
}

function combineDiagnostics(file, findings, result, includeTypes) {
  const project = result?.lint[file] ?? [];
  const types = includeTypes ? (result?.types[file] ?? []) : [];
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

function lintOutput(flags) {
  const limit = warningLimit(flags);
  let warnings = 0;
  let hasErrors = false;
  const diagnostics = flags.json ? [] : undefined;
  const emit = diagnostics ? (file, finding) => diagnostics.push({ file, ...finding }) : printDiagnostic;
  return {
    add(file, findings) {
      for (const finding of findings) {
        const error = finding.severity === 'error';
        hasErrors ||= error;
        warnings += Number(!error);
        if (error || !flags.quiet) emit(file, finding);
      }
    },
    finish() {
      if (diagnostics) console.log(JSON.stringify(diagnostics));
      return hasErrors || warnings > limit ? 1 : 0;
    },
  };
}

function warningLimit(flags) {
  const value = flags['max-warnings'];
  if (value === undefined) return flags['deny-warnings'] ? 0 : Infinity;
  if (flags['deny-warnings']) throw new Error('Choose one of --deny-warnings and --max-warnings');
  if (!/^\d+$/u.test(value) || !Number.isSafeInteger(Number(value))) {
    throw new Error('--max-warnings expects a nonnegative integer');
  }
  return Number(value);
}

function printDiagnostic(file, finding) {
  const { line, column } = finding.start;
  console.log(`${file}:${line}:${column} ${finding.severity} ${finding.rule ?? finding.code} ${finding.message}`);
}

function replaceFile(file, source, replacement) {
  const target = path.resolve(file);
  if (realpathSync.native(file) !== target) throw new Error('File path changed during analysis');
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
    if (realpathSync.native(file) !== target || readSource(file) !== source) {
      throw new Error('File changed during analysis');
    }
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

function collect(paths, command, flags) {
  const files = new Map();
  const languages = new Set(flags.language);
  const supported = supportedLanguages();
  for (const name of languages) {
    if (!supported.includes(name)) throw new Error(`Unsupported language: ${name}`);
  }
  const filters = fileFilters(command, flags);
  for (const input of paths) collectPath(input, filters, files);
  const selected = new Map();
  for (const file of [...files.keys()].toSorted((a, b) => (a < b ? -1 : a > b ? 1 : 0))) {
    const language = files.get(file);
    if (languages.size === 0 || languages.has(language)) selected.set(file, language);
  }
  return selected;
}

function fileFilters(command, flags) {
  const patterns = (flags['ignore-path'] ?? []).map(readSource);
  for (const pattern of flags['ignore-pattern'] ?? []) patterns.push(pattern);
  const names = ['.gitignore', '.ultra-uniignore'];
  if (command === 'lint') names.push('.eslintignore');
  if (command === 'format') names.push('.prettierignore');
  const roots = new Map();
  const byRoot = new Map();
  return (base, directory) => {
    const root = repositoryRoot(directory, roots) ?? base;
    if (!byRoot.has(root)) {
      const ignoreCase = ignoresCase(root);
      const extra = ignore({ ignoreCase });
      for (const pattern of patterns) extra.add(pattern);
      byRoot.set(root, { root, extra, names, ignoreCase });
    }
    return { base, ...byRoot.get(root) };
  };
}

function ignoresCase(root) {
  const git = path.join(root, '.git');
  if (!lstatSync(git, { throwIfNoEntry: false })) return false;
  const result = spawnSync('git', ['--git-dir', git, 'config', '--bool', '--get', 'core.ignoreCase'], {
    encoding: 'utf8',
  });
  return result.status === 0 && result.stdout.trim() === 'true';
}

function collectPath(input, filters, files) {
  const entry = lstatSync(input);
  const target = realpathSync.native(input);
  const base = selectionRoot(target, entry.isDirectory());
  if (entry.isFile()) {
    if (!filters(base, path.dirname(target)).extra.ignores(path.relative(base, target)))
      files.set(path.relative('.', target), languageOf(target));
  } else if (entry.isDirectory() && !lstatSync(path.resolve(input)).isSymbolicLink()) {
    walk(target, { ...filters(base, target), start: target, files });
  } else {
    throw new Error(`${input}: Expected a regular file or directory`);
  }
}

function selectionRoot(target, directory) {
  const cwd = process.cwd();
  const relative = path.relative(cwd, target);
  if (!relative || ignore.isPathValid(relative)) return cwd;
  return directory ? target : path.dirname(target);
}

function repositoryRoot(directory, roots) {
  if (roots.has(directory)) return roots.get(directory);
  const parent = path.dirname(directory);
  const marker = lstatSync(path.join(directory, '.git'), { throwIfNoEntry: false });
  const root = marker ? directory : parent === directory ? undefined : repositoryRoot(parent, roots);
  roots.set(directory, root);
  return root;
}

function walk(directory, options, parents = ancestorRules(directory, options)) {
  if (!parents) return;
  const entries = readdirSync(directory, { withFileTypes: true });
  if (directory !== options.start && entries.some((entry) => entry.name === '.git')) return;
  const scopes = localRules(directory, options, parents);
  for (const entry of entries) {
    if (!entry.isDirectory() && !entry.isFile()) continue;
    const target = path.join(directory, entry.name);
    if (isIgnored(target, entry.isDirectory(), options, scopes)) continue;
    if (entry.isDirectory()) walk(target, options, scopes);
    else {
      const language = detectLanguage(target);
      if (language) options.files.set(path.relative('.', target), language);
    }
  }
}

function ancestorRules(directory, options) {
  let parent = options.root;
  let scopes = [];
  if (directory !== parent) {
    for (const segment of path.relative(parent, directory).split(path.sep)) {
      scopes = localRules(parent, options, scopes);
      parent = path.join(parent, segment);
      if (isIgnored(parent, true, options, scopes)) return;
    }
  }
  return scopes;
}

function localRules(directory, { names, ignoreCase }, scopes) {
  const local = [];
  for (const name of names) {
    const file = path.join(directory, name);
    const entry = lstatSync(file, { throwIfNoEntry: false });
    if (!entry) continue;
    if (!entry.isFile()) throw new Error(`${file}: Expected a regular ignore file`);
    local.push({ directory, name, rules: ignore({ ignoreCase }).add(readSource(file)) });
  }
  for (const scope of scopes) local.push(descendantRules(directory, scope, ignoreCase));
  return local;
}

function descendantRules(directory, scope, ignoreCase) {
  const relative = path.relative(scope.directory, directory);
  if (!scope.rules.test(`${relative}/`).ignored) return scope;
  // ignore.test rechecks parents. A closer rule admitted this directory, so cancel
  // its exclusion only in this branch, by depth to avoid interpolating glob characters.
  const depth = relative.split(path.sep).length;
  const rules = ignore({ ignoreCase })
    .add(scope.rules)
    .add(`!/${'*/'.repeat(depth)}`);
  return { ...scope, rules };
}

function isIgnored(target, directory, { root, base, extra }, scopes) {
  const suffix = directory ? '/' : '';
  if (excluded.ignores(path.relative(root, target) + suffix)) return true;
  const relative = path.relative(base, target);
  if (ignore.isPathValid(relative) && extra.ignores(relative + suffix)) return true;
  const included = new Set();
  for (const scope of scopes) {
    if (included.has(scope.name)) continue;
    const result = scope.rules.test(path.relative(scope.directory, target) + suffix);
    if (result.ignored) return true;
    if (result.unignored) included.add(scope.name);
  }
  return false;
}

function languageOf(file) {
  const language = detectLanguage(file);
  if (!language) throw new Error(`${file}: Unsupported file type`);
  return language;
}

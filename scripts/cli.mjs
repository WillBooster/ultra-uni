#!/usr/bin/env node
import { execFileSync, spawnSync } from 'node:child_process';
import {
  accessSync,
  constants,
  copyFileSync,
  lstatSync,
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
  findClones,
  format,
  lint,
  lintAndFix,
  measureSummary,
  supportedLanguages,
  verifyFiles,
} from '../dist/node.js';
import { createSummary } from '../dist/summary.js';
import { cleanFiles } from './cleanFiles.mjs';
import { lintOutput } from './lintOutput.mjs';

const usage = `Usage: ultra-uni <command> [options] <paths...>
  lint     [--cache] [--config file.json] [--fix [--unsafe] | --fix-dangerously]
           [--deny-warnings | --max-warnings N] [--quiet] [--json | --format json]
           [--type-aware] [--type-check] [-A all] [--load-declarations] [--project-config file.json]
  format   [--cache] [--check | --write] [--profile default|oxfmt]
           [--sort-imports] [--sort-package-json]
  measure  Print aggregate complexity metrics as JSON
  clones   [--min-tokens N] [--min-similarity N] [--max-gap-tokens N]
           Print groups of copied code as JSON, the most redundant lines first

Pass files or directories. Directory searches skip nested Git repositories,
dependencies, build outputs, lockfiles, test fixtures, symlinks and ignored paths.
Narrow the selection with --language <name>, --ignore-path <file> and
--ignore-pattern <gitignore-pattern>. Each can be repeated.
Use --no-error-on-unmatched-pattern to allow an empty selection.
Automatic ignore files must be regular files. A linked ignore file stops the search.
Use --cache to remember clean single-file checks under .cache/ultra-uni.

--type-aware adds project lint rules. --type-check also reports type errors.
-A all or --allow all keeps only syntax and type diagnostics and skips fixes.
Only selected JS, TS, TSX and package.json files under the current directory
form the project. --load-declarations adds referenced dependency types as
read-only context. --project-config accepts checkProject options.

Use --stdin-filepath <path> instead of paths to read standard input.
With standard input, format prints the result unless --check is set.
With files, format checks unless --write is set.`;

const generated = new Set(['build', 'coverage', 'target', 'vendor', 'dist']);
const excluded = ignore().add(`.git/
.hg/
.svn/
node_modules/
.yarn/
.venv/
venv/
.cache/
.gradle/
.next/
.tmp/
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
  process.exitCode = await main(process.argv.slice(2));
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
        allow: { ...string, short: 'A' },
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
        'load-declarations': flag,
        'project-config': string,
      },
    ],
    [
      'format',
      { cache: flag, check: flag, write: flag, profile: string, 'sort-imports': flag, 'sort-package-json': flag },
    ],
    ['measure', {}],
    ['clones', { 'min-tokens': string, 'min-similarity': string, 'max-gap-tokens': string }],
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
  if (values.allow !== undefined && values.allow !== 'all') throw new Error('--allow expects all');
  if (values['fix-dangerously']) {
    if (values.fix) throw new Error('Choose one of --fix and --fix-dangerously');
    values.fix = true;
    values.unsafe = true;
  }
  validateOptions(values, positionals);
  if (values.allow === 'all') values.fix = false;
  const stdin = values['stdin-filepath'];
  const files = stdin === undefined ? collect(positionals, command, values) : new Map([[stdin, languageOf(stdin)]]);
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
  const summary = createSummary();
  return {
    process(file, language, source) {
      summary.add(file, measureSummary(language, source));
      return 0;
    },
    finish(status) {
      if (!status) console.log(JSON.stringify(summary.totals));
    },
  };
}

function compareFiles(flags) {
  const options = {
    minTokens: readInteger(flags, 'min-tokens'),
    maxGapTokens: readInteger(flags, 'max-gap-tokens'),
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
  const options = {
    ...(flags.profile === undefined ? {} : { profile: flags.profile }),
    sortImports: Boolean(flags['sort-imports']),
    sortPackageJson: Boolean(flags['sort-package-json']),
  };
  if (flags.profile !== undefined) format('text', '', options);
  const cache = flags.cache ? cleanFiles('format', options) : undefined;
  const isStdin = flags['stdin-filepath'] !== undefined;
  const basename = isStdin ? path.win32.basename : path.basename;
  return {
    process(file, language, source) {
      if (cache?.hit(file, language, source)) return 0;
      const formatted = format(language, source, {
        ...options,
        sortPackageJson: options.sortPackageJson && basename(file) === 'package.json',
      });
      if (isStdin && !flags.check) {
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
    async finish(status) {
      await project?.report(output, status);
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
  return {
    defer(file) {
      return shared && Object.hasOwn(sources, file);
    },
    add(file, code, findings) {
      if (Object.hasOwn(sources, file)) sources[file] = code;
      pending.set(file, { findings, text: flags.format && findings.length > 0 ? code : undefined });
    },
    async report(output, status) {
      const checks = status === 2 ? undefined : project;
      const result = await analyzeProject(sources, checks, lintOptions, shared, flags['load-declarations']);
      for (const [file, { findings, text }] of pending) {
        output.add(file, text ?? sources[file], combineDiagnostics(file, findings, result));
      }
    },
  };
}

async function analyzeProject(sources, project, lint, shared, dependencies) {
  if (dependencies && project) {
    const { checkInstalled } = await import('./declarations.mjs');
    return checkInstalled(sources, project, lint, shared);
  }
  if (shared) return verifyFiles(sources, { lint, project });
  return project && checkProject(sources, project);
}

function projectOptions(flags) {
  const config = flags['project-config'];
  if (!flags['type-aware'] && !flags['type-check']) {
    if (flags['load-declarations']) throw new Error('--load-declarations requires --type-aware or --type-check');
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
  // A trailing separator makes lstat follow the final link. Resolving ".."
  // lexically would instead inspect a different path after a linked parent.
  const entry = lstatSync(path.format(path.parse(input)));
  if (!entry.isDirectory() && (input.endsWith('/') || input.endsWith(path.sep))) {
    throw new Error(`${input}: Expected a directory`);
  }
  const target = realpathSync.native(input);
  const base = selectionRoot(target, entry.isDirectory());
  if (entry.isFile()) {
    if (!filters(base, path.dirname(target)).extra.ignores(path.relative(base, target)))
      files.set(path.relative('.', target), languageOf(target));
  } else if (entry.isDirectory()) {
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
    if (!isSourceEntry(entry)) continue;
    const target = path.join(directory, entry.name);
    if (isIgnored(target, entry.isDirectory(), options, scopes)) continue;
    if (entry.isDirectory()) walk(target, options, scopes);
    else {
      const language = detectLanguage(target);
      if (language) options.files.set(path.relative('.', target), language);
    }
  }
}

function isSourceEntry(entry) {
  return entry.isFile() || (entry.isDirectory() && !generated.has(entry.name));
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

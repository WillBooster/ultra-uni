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

import ignore from 'ignore';

import { defineCommand, runCli } from '../dist/args.js';
import { engine } from '../dist/engine.js';
import {
  checkProject,
  detectLanguage,
  findClones,
  format,
  formatWithDiagnostics,
  lint,
  lintAndFix,
  measureDetailed,
  supportedLanguages,
  verifyFiles,
} from '../dist/node.js';
import { changedLines } from './changedLines.mjs';
import { cleanFiles } from './cleanFiles.mjs';
import { printClones } from './clonesOutput.mjs';
import { describeFindings, locateFindings } from './findings.mjs';
import { lintOutput } from './lintOutput.mjs';
import { metricsOutput } from './metricsOutput.mjs';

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

const flag = (description) => ({ type: 'boolean', negation: 'forbid', description });
const string = (placeholder, description) => ({ type: 'string', placeholder, description });
const integer = (description) => ({ ...string('N', description), parse: parseInteger });

const inputOptions = {
  language: { ...string('name', 'Select only files of this language'), multiple: true },
  ignorePath: { ...string('file', 'Skip the files that the patterns of this ignore file match'), multiple: true },
  ignorePattern: { ...string('pattern', 'Skip the files that this gitignore pattern matches'), multiple: true },
  errorOnUnmatchedPattern: { type: 'boolean', negation: 'only', description: 'Allow an empty selection' },
  stdinFilepath: string('path', 'Read standard input instead of paths, as a file of this path'),
};
const positionals = { paths: { type: 'string', variadic: true, description: 'Files or directories' } };
const cache = flag('Remember clean single-file checks under .cache/ultra-uni');

const changedHelp = `A rewritten file is listed as 'changed <file>: 3, 7-9 (+2), after 11 (-4)': its changed lines as now
numbered, the lines gained or lost there, and 'after' where lines were only deleted.`;

const lintCommand = defineCommand({
  name: 'lint',
  description: 'Report syntax errors and lint findings',
  options: {
    cache,
    config: string('file.json', 'Read the rules from this file'),
    fix: { ...flag('Fix the findings that have a safe fix'), conflicts: ['fixDangerously'] },
    unsafe: flag('Also apply unsafe fixes, with --fix'),
    fixDangerously: flag('Same as --fix --unsafe'),
    denyWarnings: { ...flag('Same as --max-warnings 0'), conflicts: ['maxWarnings'] },
    maxWarnings: integer('Fail when there are more warnings'),
    quiet: flag('Report only errors'),
    limit: integer('Print at most N findings, errors first (default 200)'),
    typeAware: flag('Add the project lint rules'),
    typeCheck: flag('Add the project lint rules and type errors'),
    allow: {
      ...string('rules', 'Keep only syntax and type diagnostics, and skip fixes'),
      alias: 'A',
      choices: ['all'],
    },
    loadDeclarations: flag('Add referenced dependency types as read-only context'),
    projectConfig: string('file.json', 'Read the options of checkProject from this file'),
    ...inputOptions,
  },
  positionals,
  epilogue: `Findings are grouped by file and message. A message is stated where it first occurs, with $1 in place
of the names that follow each line number. A column follows the line number unless the finding starts
where the quoted names first occur in the line, or at its first code if it has none of them.
Lines over 200 characters always have a column.
${changedHelp}
Only selected JS, TS, TSX and package.json files under the current directory
form the project that --type-aware and --type-check analyze.`,
  check: checkInputs,
  run: ({ fix, unsafe, fixDangerously, ...flags }) =>
    execute('lint', lintFiles, {
      ...flags,
      fix: (fix || fixDangerously) && flags.allow !== 'all',
      unsafe: unsafe || fixDangerously,
    }),
});

const formatCommand = defineCommand({
  name: 'format',
  description: 'List or rewrite the files that need formatting',
  options: {
    cache,
    check: { ...flag('List the files that need formatting (default with files)'), conflicts: ['write'] },
    write: flag('Rewrite the files'),
    profile: string('default|oxfmt', 'Formatting profile'),
    sortImports: flag('Sort imports'),
    sortPackageJson: flag('Sort the keys of package.json files'),
    ...inputOptions,
  },
  positionals,
  epilogue: `With --stdin-filepath, the result is printed unless --check is set.
${changedHelp}`,
  check: checkInputs,
  run: (flags) => execute('format', formatFiles, flags),
});

const measureCommand = defineCommand({
  name: 'measure',
  description: 'Print total complexity and the functions most worth splitting',
  options: {
    limit: integer('Print at most N functions (default 10)'),
    ...inputOptions,
  },
  positionals,
  check: checkInputs,
  run: (flags) => execute('measure', measureFiles, flags),
});

const clonesCommand = defineCommand({
  name: 'clones',
  description: 'Print groups of copied code, the most redundant lines first',
  options: {
    minTokens: integer('Smallest number of matching tokens, counting repeated statements of one shape once'),
    minSimilarity: integer('Smallest percentage of matching tokens'),
    maxGapTokens: integer('Largest number of tokens in the statements skipped between two matches'),
    limit: integer('Print at most N groups (default 50)'),
    ...inputOptions,
  },
  positionals,
  check: checkInputs,
  run: (flags) => execute('clones', compareFiles, flags),
});

try {
  await runCli({
    name: 'ultra-uni',
    commands: [lintCommand, formatCommand, measureCommand, clonesCommand],
    epilogue: `Pass files or directories. Directory searches skip nested Git repositories,
dependencies, build outputs, lockfiles, test fixtures, symlinks and ignored paths.
Automatic ignore files must be regular files. A linked ignore file stops the search.
Run 'ultra-uni <command> --help' for the options of a command.`,
    onUsageError(error) {
      error.exitCode = 2;
    },
  });
} catch (error) {
  console.error(error.message);
  process.exitCode = 2;
}

function parseInteger(value) {
  const number = Number(value);
  if (!/^\d+$/u.test(value) || !Number.isSafeInteger(number)) throw new Error('Expected a non-negative integer.');
  return number;
}

function checkInputs(flags) {
  const isStdin = flags.stdinFilepath !== undefined;
  if (!isStdin && flags.paths.length === 0) throw new Error('Pass paths or --stdin-filepath');
  if (isStdin && flags.cache) throw new Error('--cache requires files on disk');
  const filters = flags.language || flags.ignorePath || flags.ignorePattern;
  if (isStdin && (flags.paths.length > 0 || filters || flags.write || flags.fix || flags.fixDangerously)) {
    throw new Error('--stdin-filepath cannot be combined with paths, filters, --write or --fix');
  }
  if (flags.unsafe && !flags.fix && !flags.fixDangerously) throw new Error('--unsafe requires --fix');
}

async function execute(command, action, flags) {
  const stdin = flags.stdinFilepath;
  const files = stdin === undefined ? collect(flags.paths, command, flags) : new Map([[stdin, languageOf(stdin)]]);
  if (files.size === 0 && flags.errorOnUnmatchedPattern) throw new Error('No supported files selected');
  process.exitCode = await run(action(flags, files), files, stdin !== undefined);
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

function measureFiles(flags) {
  const output = metricsOutput(flags.limit);
  return {
    process(file, language, source) {
      if (engine.detectMetricLanguage(file)) output.add(file, measureDetailed(language, source));
      return 0;
    },
    finish(status) {
      if (!status) output.print();
    },
  };
}

function compareFiles(flags) {
  const options = {
    minTokens: flags.minTokens,
    maxGapTokens: flags.maxGapTokens,
    minSimilarity: flags.minSimilarity,
  };
  findClones({}, options);
  const sources = Object.create(null);
  return {
    process(file, _language, source) {
      sources[file] = source;
      return 0;
    },
    finish(status) {
      if (!status) printClones(findClones(sources, options), flags.limit);
    },
  };
}

function formatFiles(flags) {
  const options = {
    ...(flags.profile === undefined ? {} : { profile: flags.profile }),
    sortImports: Boolean(flags.sortImports),
    sortPackageJson: Boolean(flags.sortPackageJson),
  };
  if (flags.profile !== undefined) format('text', '', options);
  const cache = flags.cache ? cleanFiles('format', options) : undefined;
  const isStdin = flags.stdinFilepath !== undefined;
  const basename = isStdin ? path.win32.basename : path.basename;
  return {
    process(file, language, source) {
      if (cache?.hit(file, language, source)) return 0;
      const formatted = formatSource(file, language, source, {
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
      rewriteFile(file, source, formatted);
      return 0;
    },
    finish() {
      cache?.save();
    },
  };
}

function formatSource(file, language, source, options) {
  const { code, diagnostics } = formatWithDiagnostics(language, source, options);
  if (diagnostics.length === 0) return code;
  const limit = 20;
  const shown = locateFindings(file, source, diagnostics.slice(0, limit));
  const hidden = diagnostics.length - limit;
  const more = hidden > 0 ? [`${hidden} more with lint --limit ${diagnostics.length} on this file alone`] : [];
  throw new Error(['Cannot format code with syntax errors', ...describeFindings(shown).get(file), ...more].join('\n'));
}

function lintFiles(flags, files) {
  const options = readConfig(flags.config);
  if (options !== undefined) lint('text', '', options);
  const project = lintProject(flags, files, options);
  const output = lintOutput(flags);
  const cache = flags.cache ? cleanFiles('lint', options) : undefined;
  const report = (file, code, findings) => {
    if (!project?.add(file, code, findings)) output.add(file, code, findings);
  };
  return {
    process(file, language, source) {
      if (project?.defer(file) || cache?.hit(file, language, source)) {
        report(file, source, []);
        return 0;
      }
      const { code, diagnostics: findings } = flags.fix
        ? lintAndFix(language, source, { ...options, unsafe: Boolean(flags.unsafe) })
        : { code: source, diagnostics: lint(language, source, options) };
      if (code !== source) rewriteFile(file, source, code);
      if (findings.length === 0) cache?.record(file, language, code);
      report(file, code, findings);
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
      if (!Object.hasOwn(sources, file)) return false;
      sources[file] = code;
      pending.set(file, findings);
      return true;
    },
    async report(output, status) {
      const checks = status === 2 ? undefined : project;
      const result = await analyzeProject(sources, checks, lintOptions, shared, flags.loadDeclarations);
      for (const [file, findings] of pending) {
        output.add(file, sources[file], combineDiagnostics(file, findings, result));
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
  const config = flags.projectConfig;
  if (!flags.typeAware && !flags.typeCheck) {
    if (flags.loadDeclarations) throw new Error('--load-declarations requires --type-aware or --type-check');
    if (config !== undefined) throw new Error('--project-config requires --type-aware or --type-check');
    return;
  }
  if (flags.stdinFilepath !== undefined) throw new Error('Project checks require file or directory paths');
  const options = readConfig(config);
  if (options !== undefined) checkProject({}, options);
  return { ...options, typeCheck: Boolean(flags.typeCheck) };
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

function rewriteFile(file, source, replacement) {
  replaceFile(file, source, replacement);
  console.log(`changed ${file}: ${changedLines(source, replacement)}`);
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
  const patterns = (flags.ignorePath ?? []).map(readSource);
  for (const pattern of flags.ignorePattern ?? []) patterns.push(pattern);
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

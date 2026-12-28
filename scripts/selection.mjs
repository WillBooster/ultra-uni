import { spawnSync } from 'node:child_process';
import { lstatSync, readdirSync, readlinkSync, realpathSync } from 'node:fs';
import path from 'node:path';

import ignore from 'ignore';

import { ignored } from './configFiles.mjs';
import { detectLanguage, supportedLanguages } from './engine.mjs';
import { readSource } from './sourceFiles.mjs';

const generated = new Set(['build', 'coverage', 'target', 'vendor', 'dist']);
const linkCycle = Symbol('linkCycle');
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
/** Files that package managers write and formatters leave alone even if they are named. */
const lockFiles = new Set(['bun.lock', 'composer.lock', 'package-lock.json', 'Pipfile.lock', 'pnpm-lock.yaml']);

export function collect(paths, command, flags) {
  const files = new Map();
  const skipped = [];
  const languages = new Set(flags.language);
  const supported = supportedLanguages();
  for (const name of languages) {
    if (!supported.includes(name)) throw new Error(`Unsupported language: ${name}`);
  }
  const filters = fileFilters(command, flags, skipped);
  for (const input of paths) {
    if (command === 'format' && lockFiles.has(path.basename(input))) skipped.push(`${input} (lock file)`);
    else collectPath(input, filters, files, skipped);
  }
  const selected = new Map();
  for (const file of [...files.keys()].toSorted((a, b) => (a < b ? -1 : a > b ? 1 : 0))) {
    const language = files.get(file);
    if (languages.size === 0 || languages.has(language)) selected.set(file, language);
  }
  return { files: selected, skipped };
}

/** The files that Git tracks in the repository of the working directory, except those that searches always skip. */
export function trackedFiles(accepts) {
  const directory = realpathSync.native('.');
  const root = repositoryRootOf()(directory);
  if (root === undefined) return [];
  const args = ['-C', root, 'ls-files', '-z', '--deduplicate'];
  const { stdout } = spawnSync('git', args, { encoding: 'utf8', maxBuffer: Infinity });
  return (stdout ?? '')
    .split('\0')
    .filter((file) => file && accepts(file) && !isGenerated(file) && !excluded.ignores(file))
    .map((file) => path.relative(directory, path.join(root, file)));
}

function isGenerated(file) {
  return path.posix
    .dirname(file)
    .split('/')
    .some((name) => generated.has(name));
}

/** Adds the settings of each file and drops the files that a configuration ignores. */
export async function configuredFiles(files, configs) {
  const selected = [];
  for (const [file, language] of files) {
    const settings = await configs.settings(path.resolve(file));
    if (settings !== ignored) selected.push({ file, language, settings });
  }
  return selected;
}

export function requireFiles(selected, flags) {
  if (selected.length === 0 && !flags['no-error-on-unmatched-pattern']) throw new Error('No supported files selected');
}

function fileFilters(command, flags, skipped) {
  const patterns = (flags['ignore-path'] ?? []).map(readSource);
  for (const pattern of flags['ignore-pattern'] ?? []) patterns.push(pattern);
  const names = ['.gitignore', '.ultra-uniignore'];
  if (command === 'lint') names.push('.eslintignore');
  if (command === 'format') names.push('.prettierignore');
  const rootOf = repositoryRootOf();
  const byRoot = new Map();
  const linked = new Set();
  const skipLink = (file) => {
    if (!linked.has(file)) skipped.push(`${path.relative('.', file)} (symbolic link, so its patterns do not apply)`);
    linked.add(file);
  };
  return (base, directory) => {
    const root = rootOf(directory) ?? base;
    if (!byRoot.has(root)) {
      let ignoreCase;
      // Asking Git takes longer than checking a small file, so ask only when there are rules to match.
      const rulesOf = (sources) => {
        if (sources.length === 0) return ignore();
        ignoreCase ??= ignoresCase(root);
        const rules = ignore({ ignoreCase });
        for (const source of sources) rules.add(source);
        return rules;
      };
      byRoot.set(root, { root, extra: rulesOf(patterns), names, rulesOf, skipLink });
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

function collectPath(input, filters, files, skipped) {
  // A trailing separator makes lstat follow the final link. Resolving ".."
  // lexically would instead inspect a different path after a linked parent.
  const entry = entryAt(path.format(path.parse(input)));
  // Hooks pass every changed path, including deleted files, links, submodules and unknown types.
  if (!entry) return skipped.push(`${input} (not found)`);
  if (entry === linkCycle || entry.isSymbolicLink() || hasLinkedParent(input)) {
    return skipped.push(`${input} (symbolic link)`);
  }
  if (!entry.isDirectory() && (input.endsWith('/') || input.endsWith(path.sep))) {
    throw new Error(`${input}: Expected a directory`);
  }
  const target = realpathSync.native(input);
  if (entry.isDirectory() && isSubmodule(target)) return skipped.push(`${input} (submodule)`);
  const base = selectionRoot(target, entry.isDirectory());
  if (entry.isDirectory()) {
    walk(target, { ...filters(base, target), start: target, files });
  } else {
    // A name can also stand for a socket or a pipe, which must not be read.
    const language = entry.isFile() ? detectLanguage(target) : undefined;
    if (!language) return skipped.push(`${input} (unsupported file type)`);
    if (!isIgnoredByTools(target, filters(base, path.dirname(target)))) {
      files.set(path.relative('.', target), language);
    }
  }
}

/**
 * Whether the path leads through a link in the project. Git lists the files of a directory that a link has replaced as
 * deleted, though their paths lead to other files. A link that `..` leaves again only names a directory.
 */
function hasLinkedParent(input) {
  const directory = realpathSync.native('.');
  const project = repositoryRootOf()(directory) ?? directory;
  return follow(directory, input, (parent) => isInside(parent, project)).linked.length > 0;
}

/**
 * Follows a path from a directory. `linked` has the directories that the links on the way stand for, except those that
 * `..` has left. A link counts if `counts` accepts its directory or if it is reached through a link that counts.
 */
function follow(parent, target, counts) {
  let linked = [];
  if (path.isAbsolute(target)) parent = path.parse(path.resolve(target)).root;
  const separator = path.sep === '/' ? '/' : /[/\\]/u;
  for (const segment of target.slice(path.parse(target).root.length).split(separator)) {
    const child = path.join(parent, segment);
    if (segment === '..') {
      linked = linked.filter((directory) => isInside(child, directory));
    } else if (lstatSync(child).isSymbolicLink()) {
      const isCounted = linked.length > 0 || counts(parent);
      const inner = follow(parent, readlinkSync(child), isCounted ? () => true : counts);
      linked.push(...inner.linked, ...(isCounted ? [inner.parent] : []));
      parent = inner.parent;
      continue;
    }
    // The file system can accept other spellings of a name, which comparisons of paths do not.
    parent = realpathSync.native(child);
  }
  return { parent, linked };
}

function isInside(directory, ancestor) {
  const relative = path.relative(ancestor, directory);
  return !relative || ignore.isPathValid(relative);
}

function entryAt(file) {
  try {
    return lstatSync(file, { throwIfNoEntry: false });
  } catch (error) {
    // A file has replaced a parent directory of a deleted path.
    if (error.code === 'ENOTDIR') return;
    if (error.code === 'ELOOP') return linkCycle;
    throw error;
  }
}

/** Whether the repository of the working directory records the directory as a commit of another repository. */
function isSubmodule(directory) {
  if (!lstatSync(path.join(directory, '.git'), { throwIfNoEntry: false })) return false;
  const rootOf = repositoryRootOf();
  const outer = rootOf(path.dirname(directory));
  if (outer === undefined || outer !== rootOf(realpathSync.native('.'))) return false;
  const args = ['-C', outer, '--literal-pathspecs', 'ls-files', '--stage', '--', path.relative(outer, directory)];
  const { stdout } = spawnSync('git', args, { encoding: 'utf8' });
  return Boolean(stdout?.startsWith('160000 '));
}

/** Git tracks files that `.gitignore` matches, so only the ignore files of tools exclude an explicit file. */
function isIgnoredByTools(target, filters) {
  const options = { ...filters, names: filters.names.filter((name) => name !== '.gitignore'), isNamed: true };
  const directory = path.dirname(target);
  const parents = ancestorRules(directory, options, matchesRules);
  return !parents || matchesRules(target, false, options, localRules(directory, options, parents));
}

function selectionRoot(target, directory) {
  const cwd = process.cwd();
  const relative = path.relative(cwd, target);
  if (!relative || ignore.isPathValid(relative)) return cwd;
  return directory ? target : path.dirname(target);
}

/** A lookup of the repository that contains a directory, which remembers the directories it has seen. */
export function repositoryRootOf() {
  const roots = new Map();
  return (directory) => repositoryRoot(directory, roots);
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

function ancestorRules(directory, options, isExcluded = isIgnored) {
  let parent = options.root;
  let scopes = [];
  if (directory !== parent) {
    for (const segment of path.relative(parent, directory).split(path.sep)) {
      scopes = localRules(parent, options, scopes);
      parent = path.join(parent, segment);
      if (isExcluded(parent, true, options, scopes)) return;
    }
  }
  return scopes;
}

function localRules(directory, { names, rulesOf, skipLink, isNamed }, scopes) {
  const local = [];
  for (const name of names) {
    const file = path.join(directory, name);
    const entry = lstatSync(file, { throwIfNoEntry: false });
    if (!entry) continue;
    if (isNamed && entry.isSymbolicLink()) {
      skipLink(file);
      continue;
    }
    if (!entry.isFile()) throw new Error(`${file}: Expected a regular ignore file`);
    local.push({ directory, name, rules: rulesOf([readSource(file)]) });
  }
  for (const scope of scopes) local.push(descendantRules(directory, scope, rulesOf));
  return local;
}

function descendantRules(directory, scope, rulesOf) {
  const relative = path.relative(scope.directory, directory);
  if (!scope.rules.test(`${relative}/`).ignored) return scope;
  // ignore.test rechecks parents. A closer rule admitted this directory, so cancel
  // its exclusion only in this branch, by depth to avoid interpolating glob characters.
  const depth = relative.split(path.sep).length;
  return { ...scope, rules: rulesOf([scope.rules, `!/${'*/'.repeat(depth)}`]) };
}

function isIgnored(target, directory, options, scopes) {
  const suffix = directory ? '/' : '';
  return (
    excluded.ignores(path.relative(options.root, target) + suffix) || matchesRules(target, directory, options, scopes)
  );
}

function matchesRules(target, directory, { base, extra }, scopes) {
  const suffix = directory ? '/' : '';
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

export function languageOf(file) {
  const language = detectLanguage(file);
  if (!language) throw new Error(`${file}: Unsupported file type`);
  return language;
}

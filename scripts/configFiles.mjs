import { existsSync, lstatSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import ignore from 'ignore';

export const ignored = Symbol('ignored');

/**
 * Resolves the settings of each file from `explicit` or else from the nearest configuration file between the file's
 * directory and its repository root. `load` turns a configuration into a function from a path to the settings.
 */
export function configResolver(names, explicit, rootOf, load) {
  const loaded = new Map();
  const loadOnce = (file) => {
    if (!loaded.has(file)) loaded.set(file, readRules(file, load));
    return loaded.get(file);
  };
  const find = nearestConfig(names, rootOf);
  return {
    /** The settings of a file, `undefined` without a configuration, or `ignored`. */
    async settings(target) {
      const file = explicit === undefined ? find(path.dirname(target)) : path.resolve(explicit);
      if (file === undefined) return;
      const { directory, ignores, resolve } = await loadOnce(file);
      const relative = path.relative(directory, target).replaceAll(path.sep, '/');
      if (ignore.isPathValid(relative) && ignores(relative)) return ignored;
      return resolve(relative);
    },
    /** What `load` returned for the configuration of the working directory. */
    async root() {
      const file = explicit === undefined ? find(process.cwd()) : path.resolve(explicit);
      return file === undefined ? undefined : loadOnce(file);
    },
  };
}

/** Finds the nearest configuration of a directory up to its repository root. */
export function nearestConfig(names, rootOf) {
  const nearest = new Map();
  return function find(directory) {
    if (!nearest.has(directory)) {
      const parent = path.dirname(directory);
      const isRoot = parent === directory || rootOf(directory) === directory;
      nearest.set(directory, configIn(directory, names) ?? (isRoot ? undefined : find(parent)));
    }
    return nearest.get(directory);
  };
}

async function readRules(file, load) {
  const loaded = await load(file);
  return { ...loaded, directory: path.dirname(file), ignores: await ignoreMatcher(loaded.ignorePatterns ?? []) };
}

/**
 * Whether patterns with the syntax of `.gitignore` ignore a path. As in oxlint and oxfmt, the last pattern that matches
 * the path itself decides, or else that of its nearest parent, so unlike in Git `["*", "!src/**"]` keeps the files in
 * `src`.
 */
async function ignoreMatcher(patterns) {
  const { default: picomatch } = await import('picomatch');
  const rules = patterns
    .filter((pattern) => pattern.trim() && !pattern.startsWith('#'))
    .map((pattern) => ignoreRule(picomatch, pattern));
  return function isIgnored(relative, isDirectory = false) {
    const rule = rules.findLast(({ matches, inDirectories }) => (isDirectory || !inDirectories) && matches(relative));
    if (rule) return rule.isIgnored;
    const parent = path.posix.dirname(relative);
    return parent !== '.' && isIgnored(parent, true);
  };
}

function ignoreRule(picomatch, pattern) {
  const isIgnored = !pattern.startsWith('!');
  const text = (isIgnored ? pattern : pattern.slice(1)).replace(/(?<!\\)\s+$/u, '');
  const inDirectories = text.endsWith('/');
  const glob = inDirectories ? text.slice(0, -1) : text;
  const anchored = glob.includes('/') ? glob.replace(/^\//u, '') : `**/${glob}`;
  // `src/**` is about what `src` contains, not about `src`. A pattern with `./` matches nothing.
  const matches = globMatcher(picomatch, anchored.replace(/\/\*\*$/u, '/**/*'));
  return { inDirectories, isIgnored, matches: (relative) => !glob.startsWith('./') && matches(relative) };
}

/** Compiles a glob of oxlint and oxfmt, where parentheses stand for themselves and `!` also negates a class. */
function globMatcher(picomatch, glob) {
  const source = glob.replaceAll(
    /\\.|[()]|\[!/gsu,
    (part) => ({ '(': String.raw`\(`, ')': String.raw`\)`, '[!': '[^' })[part] ?? part
  );
  const regex = picomatch.makeRe(source, { dot: true, literalBrackets: false, noext: true, nonegate: true });
  return (relative) => regex.test(relative);
}

function configIn(directory, names) {
  const found = names.filter((name) => lstatSync(path.join(directory, name), { throwIfNoEntry: false }));
  if (found.length > 1) throw new Error(`${directory}: Keep one of ${found.join(' and ')}`);
  return found.length === 0 ? undefined : path.join(directory, found[0]);
}

/** Reads JSON with comments, or the default export of a module, and checks its shape. */
export async function readConfig(file, schema) {
  if (!['.js', '.mjs', '.cjs', '.ts', '.mts', '.cts'].includes(path.extname(file))) {
    return checkShape(file, schema, await readJsonc(file));
  }
  const module = await import(pathToFileURL(regularFile(file)));
  // Like oxlint and oxfmt, which get the configuration as JSON, takes what is undefined for left out.
  // oxlint-disable-next-line unicorn/prefer-structured-clone -- it would keep undefined values
  const config = module.default && JSON.parse(JSON.stringify(module.default));
  return checkShape(file, schema, config);
}

async function readJsonc(file) {
  const { parse, printParseErrorCode } = await import('jsonc-parser');
  const errors = [];
  const value = parse(readText(file), errors, { allowTrailingComma: true });
  if (errors.length > 0) {
    throw new Error(`${file}: ${printParseErrorCode(errors[0].error)} at offset ${errors[0].offset}`);
  }
  return value;
}

/** Editors on Windows can save a configuration with a byte order mark, which parsers reject. */
export function readText(file) {
  return readFileSync(regularFile(file), 'utf8').replace(/^\uFEFF/u, '');
}

/** Rejects a pipe, since reading it may never end. */
function regularFile(file) {
  if (statSync(file).isFile()) return file;
  throw new Error(`${file}: Expected a regular configuration file`);
}

/** The nearest file with the name from the directory up to `isRoot`, among those that `accepts` allows. */
export function findUpwards(name, directory, isRoot = () => false, accepts = () => true) {
  const file = path.join(directory, name);
  if (existsSync(file) && accepts(file)) return file;
  const parent = path.dirname(directory);
  return parent === directory || isRoot(directory) ? undefined : findUpwards(name, parent, isRoot, accepts);
}

export function checkShape(file, schema, value) {
  const result = schema.safeParse(value);
  if (result.success) return result.data;
  const problems = result.error.issues.map(
    ({ path: keys, message }) => `${keys.join('.') || 'configuration'}: ${message}`
  );
  throw new Error(`${file}: ${problems.join('; ')}`);
}

/**
 * Whether the globs of an override select a path relative to the configuration. As in oxlint and oxfmt, a glob without
 * a slash matches the name of a file in any directory.
 */
export async function overrideMatcher({ files, excludeFiles }) {
  const { default: picomatch } = await import('picomatch');
  const matcher = (globs = []) => {
    const matches = [globs].flat().map((glob) => {
      if (!glob.includes('/')) return globMatcher(picomatch, `**/${glob}`);
      const matches = globMatcher(picomatch, glob.replace(/^!/u, ''));
      return glob.startsWith('!') ? (file) => !matches(file) : matches;
    });
    return (file) => matches.some((match) => match(file));
  };
  const isSelected = matcher(files);
  const isExcluded = matcher(excludeFiles);
  return (file) => isSelected(file) && !isExcluded(file);
}

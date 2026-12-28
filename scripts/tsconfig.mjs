import { existsSync, readdirSync, readFileSync, realpathSync, statSync } from 'node:fs';
import path from 'node:path';

import { checkShape, nearestConfig, readJsonc } from './configFiles.mjs';

/** The conditions of package exports with which TypeScript looks up a configuration. */
const conditions = new Set(['default', 'node', 'require', 'types']);
const packageDirectories = new Set(['bower_components', 'jspm_packages', 'node_modules']);

export const strictParts = [
  'noImplicitAny',
  'noImplicitThis',
  'strictBindCallApply',
  'strictNullChecks',
  'strictPropertyInitialization',
];

/**
 * Finds the TypeScript configuration of a file. That is the nearest tsconfig.json or, if it does not include the file,
 * the one among its references that does. `optionsOf` gives the options of `checkProject` that it sets, where those that
 * it leaves out have the defaults of TypeScript. `programOf` lists the TypeScript files of it and its references.
 */
export function tsconfigs(rootOf) {
  const configs = new Map();
  const read = (file) => {
    if (!configs.has(file)) configs.set(file, readConfiguration(file));
    return configs.get(file);
  };
  const find = nearestConfig(['tsconfig.json'], rootOf);
  const configOf = async (target) => {
    const file = find(path.dirname(target));
    return file === undefined ? undefined : ((await including(file, target, read)) ?? read(file));
  };
  const listed = new Set();
  return {
    async optionsOf(target) {
      const config = await configOf(target);
      return config ? projectOptions(config.options) : {};
    },
    /** The files that no earlier call has listed. */
    async programOf(target) {
      const config = await configOf(target);
      return config ? listProgram(config, read, listed) : [];
    },
  };
}

/** Reads the options that a caller passes for `checkProject`, which validates them. */
export function readProjectConfig(file) {
  return JSON.parse(readFileSync(file, 'utf8'));
}

function projectOptions(options) {
  const result = {
    strict: options.strict,
    ...Object.fromEntries(strictParts.map((name) => [name, options[name]])),
    browser: options.lib && options.lib.some((name) => /^dom$/iu.test(name)),
    moduleResolution: moduleResolution(options),
    allowImportingTsExtensions: Boolean(options.allowImportingTsExtensions || options.rewriteRelativeImportExtensions),
    isolatedModules: options.isolatedModules || options.verbatimModuleSyntax,
  };
  return Object.fromEntries(Object.entries(result).filter(([, value]) => value !== undefined));
}

function moduleResolution({ module, moduleResolution: resolution }) {
  const name = (resolution ?? module ?? 'esnext').toLowerCase();
  return name.startsWith('node') && name !== 'node' && name !== 'node10' ? 'nodenext' : 'bundler';
}

async function listProgram(config, read, listed) {
  if (listed.has(config)) return [];
  listed.add(config);
  const files = config.list();
  for (const reference of referencedFiles(config).filter(isFile)) {
    files.push(...(await listProgram(await read(reference), read, listed)));
  }
  return files;
}

/** The configuration that includes the target, among a file and those it references directly or indirectly. */
async function including(file, target, read, seen = new Set()) {
  if (seen.has(file) || !isFile(file)) return;
  seen.add(file);
  const config = await read(file);
  if (config.includes(target)) return config;
  for (const reference of referencedFiles(config)) {
    const found = await including(reference, target, read, seen);
    if (found) return found;
  }
}

function referencedFiles({ directory, references }) {
  return references.map((reference) => {
    const target = path.resolve(directory, reference.path);
    const isDirectory = statSync(target, { throwIfNoEntry: false })?.isDirectory();
    return isDirectory ? path.join(target, 'tsconfig.json') : target;
  });
}

async function readConfiguration(file) {
  const { compilerOptions = {}, files, include, exclude, references = [] } = await readLayers(file);
  const directory = path.dirname(file);
  const { default: picomatch } = await import('picomatch');
  const matchersOf = ({ base, globs }, dot) => globs.map((glob) => pathMatcher(picomatch, base, glob, directory, dot));
  const matcher = (paths, dot) => {
    const matchers = matchersOf(paths, dot);
    return (target) => matchers.some(({ matches }) => matches(target));
  };
  const everything = files === undefined ? { base: directory, globs: ['**/*'] } : { base: directory, globs: [] };
  const isIncluded = matcher(include ?? everything, false);
  const outputs = [compilerOptions.outDir, compilerOptions.declarationDir].filter(Boolean);
  const isExcluded = matcher(exclude ?? { base: directory, globs: outputs }, true);
  const isListed = matcher(files ?? { base: directory, globs: [] }, true);
  const includes = (target) => isListed(target) || (isIncluded(target) && !isExcluded(target));
  return {
    options: compilerOptions,
    directory,
    references,
    includes,
    list() {
      const starts = [...matchersOf(include ?? everything, false), ...matchersOf(files ?? { globs: [] }, true)];
      const found = new Set(starts.flatMap(({ start }) => listTypeScript(start, isExcluded)));
      return [...found].filter(includes);
    },
  };
}

/** The TypeScript files at or below a path, without the directories that TypeScript never searches. */
function listTypeScript(start, isExcluded) {
  if (isTypeScript(start) && isFile(start)) return [start];
  if (isExcluded(start)) return [];
  let children;
  try {
    children = readdirSync(start, { withFileTypes: true });
  } catch {
    // Like TypeScript, takes a directory that it cannot read for an empty one.
    return [];
  }
  return children.flatMap((child) => {
    const target = path.join(start, child.name);
    if (child.isFile()) return isTypeScript(target) ? [target] : [];
    const isSearched = child.isDirectory() && !child.name.startsWith('.') && !packageDirectories.has(child.name);
    return isSearched ? listTypeScript(target, isExcluded) : [];
  });
}

export function isTypeScript(file) {
  return /\.[cm]?tsx?$/u.test(file);
}

function pathMatcher(picomatch, base, glob, configDirectory, dot) {
  const inConfig = glob.startsWith('${configDir}');
  let directory = inConfig ? configDirectory : base;
  let pattern = path.posix.normalize(inConfig ? `.${glob.slice('${configDir}'.length)}` : glob);
  if (path.isAbsolute(pattern)) {
    directory = path.parse(directory).root;
    pattern = pattern.slice(directory.length);
  }
  for (; pattern.startsWith('../'); pattern = pattern.slice(3)) directory = path.dirname(directory);
  pattern = pattern.replace(/\/$/u, '');
  // A name without an extension or a wildcard is a directory with all it contains.
  const isDirectory = !/[*?]|\.[^./]+$/u.test(path.posix.basename(pattern));
  const options = { dot, nobrace: true, nobracket: true, noext: true, nonegate: true };
  const matches = picomatch(isDirectory ? [pattern, path.posix.join(pattern, '**/*')] : pattern, options);
  return {
    /** The path that every match is at or below. */
    start: path.join(directory, isDirectory ? pattern : picomatch.scan(pattern).base),
    matches: (target) => matches(path.relative(directory, target).replaceAll(path.sep, '/')),
  };
}

/** Merges a configuration over those it extends. Its paths stay relative to the file that has them. */
async function readLayers(file, ancestors = []) {
  if (ancestors.includes(file)) throw new Error(`${file}: Circular extends`);
  const { extends: bases = [], ...own } = checkShape(file, await tsconfigSchema(), await readJsonc(file));
  const layers = [];
  for (const base of [bases].flat()) {
    const { references, ...inherited } = await readLayers(resolveBase(base, file), [...ancestors, file]);
    layers.push(inherited);
  }
  const base = path.dirname(file);
  for (const name of ['files', 'include', 'exclude']) if (own[name]) own[name] = { base, globs: own[name] };
  const output = {};
  for (const name of ['outDir', 'declarationDir']) {
    const value = own.compilerOptions?.[name];
    if (value)
      output[name] = value.startsWith('${configDir}') ? value : path.resolve(base, value).replaceAll('\\', '/');
  }
  const compilerOptions = Object.assign(
    {},
    ...layers.map((layer) => layer.compilerOptions),
    own.compilerOptions,
    output
  );
  return { ...Object.assign({}, ...layers, own), compilerOptions };
}

function resolveBase(base, file) {
  const directory = path.dirname(file);
  const isPath = path.isAbsolute(base) || /^\.\.?(?:[/\\]|$)/u.test(base);
  const candidates = isPath ? configCandidates(path.resolve(directory, base)) : packageCandidates(base, file);
  const found = candidates.find(isFile);
  if (!found) throw new Error(`${file}: Cannot find the configuration ${base} to extend`);
  // The packages that a linked package depends on are next to its real directory.
  return realpathSync.native(found);
}

function configCandidates(target) {
  return [target, `${target}.json`, path.join(target, 'tsconfig.json')];
}

function packageCandidates(base, file) {
  const name = base
    .split('/')
    .slice(0, base.startsWith('@') ? 2 : 1)
    .join('/');
  return packageRoots(path.dirname(file)).flatMap((root) => {
    const manifestFile = path.join(root, name, 'package.json');
    const manifest = existsSync(manifestFile) ? JSON.parse(readFileSync(manifestFile, 'utf8')) : {};
    if (manifest.exports !== undefined && manifest.exports !== null) {
      const exported = exportedPreset(path.join(root, name), manifest.exports, `.${base.slice(name.length)}`);
      return exported === undefined ? [] : [exported];
    }
    const isPreset = base === name && typeof manifest.tsconfig === 'string';
    const preset = isPreset ? configCandidates(path.join(root, name, manifest.tsconfig)) : [];
    return [...preset, ...configCandidates(path.join(root, base))];
  });
}

/**
 * The JSON file that a package exports for a subpath. Unlike Node.js, TypeScript takes the first target that exists as a
 * JSON file, whatever the conditions before it name.
 */
function exportedPreset(directory, exported, subpath) {
  const isMap = !Array.isArray(exported) && Object.keys(exported).some((key) => key.startsWith('.'));
  const targets = isMap && typeof exported === 'object' ? exported : { '.': exported };
  const matches = Object.keys(targets).flatMap((key) => {
    if (key === subpath && !key.includes('*')) return [{ key, start: Infinity, rest: '' }];
    const isDirectory = key.endsWith('/');
    const [start, end = isDirectory ? '' : undefined] = key.split('*');
    if (end === undefined || !subpath.startsWith(start) || !subpath.endsWith(end)) return [];
    const rest = subpath.slice(start.length, subpath.length - end.length);
    return rest && subpath.length > start.length + end.length ? [{ key, start: start.length, rest, isDirectory }] : [];
  });
  // An exact key outranks patterns, and among these the longer start and then the longer key.
  const [best] = matches.toSorted((a, b) => b.start - a.start || b.key.length - a.key.length);
  return best && existingPreset(directory, targets[best.key], best);
}

function existingPreset(directory, target, match) {
  if (typeof target === 'string') {
    const file = path.join(directory, match.isDirectory ? target + match.rest : target.replaceAll('*', match.rest));
    return target.startsWith('./') && file.endsWith('.json') && isFile(file) ? file : undefined;
  }
  const entries = Object.entries(target ?? {});
  const applicable = Array.isArray(target) ? entries : entries.filter(([condition]) => conditions.has(condition));
  for (const [, option] of applicable) {
    const found = existingPreset(directory, option, match);
    if (found !== undefined) return found;
  }
}

function packageRoots(directory) {
  const parent = path.dirname(directory);
  const modules = path.join(directory, 'node_modules');
  return parent === directory ? [modules] : [modules, ...packageRoots(parent)];
}

function isFile(file) {
  return Boolean(statSync(file, { throwIfNoEntry: false })?.isFile());
}

async function tsconfigSchema() {
  const { z } = await import('zod');
  const flag = z.boolean().optional();
  const paths = z.array(z.string()).optional();
  return z.looseObject({
    extends: z.union([z.string(), z.array(z.string())]).optional(),
    files: paths,
    include: paths,
    exclude: paths,
    references: z.array(z.looseObject({ path: z.string() })).optional(),
    compilerOptions: z
      .looseObject({
        ...Object.fromEntries(strictParts.map((name) => [name, flag])),
        allowImportingTsExtensions: flag,
        declarationDir: z.string().optional(),
        isolatedModules: flag,
        lib: z.array(z.string()).optional(),
        module: z.string().optional(),
        moduleResolution: z.string().optional(),
        outDir: z.string().optional(),
        rewriteRelativeImportExtensions: flag,
        strict: flag,
        verbatimModuleSyntax: flag,
      })
      .optional(),
  });
}

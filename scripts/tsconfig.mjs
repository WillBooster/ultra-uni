import { existsSync, realpathSync, statSync } from 'node:fs';
import path from 'node:path';

import { checkShape, nearestConfig, readJsonc, readText } from './configFiles.mjs';

/** The conditions of package exports with which TypeScript looks up a configuration. */
const conditions = new Set(['default', 'node', 'require', 'types']);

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
 * it leaves out have the defaults of TypeScript.
 */
export function tsconfigs(rootOf) {
  const configs = new Map();
  const read = (file) => {
    if (!configs.has(file)) configs.set(file, readConfiguration(file));
    return configs.get(file);
  };
  const find = nearestConfig(['tsconfig.json'], rootOf);
  return {
    async optionsOf(target) {
      const file = find(path.dirname(target));
      if (file === undefined) return {};
      const nearest = await read(file);
      const config = nearest.references.length > 0 ? await including(file, target, read) : undefined;
      return projectOptions((config ?? nearest).options);
    },
  };
}

/** Reads the options that a caller passes for `checkProject`, which validates them. */
export function readProjectConfig(file) {
  return JSON.parse(readText(file));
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
    const target = path.resolve(directory, withSlashes(reference.path));
    const isDirectory = statSync(target, { throwIfNoEntry: false })?.isDirectory();
    return isDirectory ? path.join(target, 'tsconfig.json') : target;
  });
}

async function readConfiguration(file) {
  const { compilerOptions = {}, files, include, exclude, references = [] } = await readLayers(file);
  const directory = path.dirname(file);
  const { default: picomatch } = await import('picomatch');
  const matcher = ({ base, globs }, options) => {
    const matchers = globs.map((glob) => pathMatcher(picomatch, base, withSlashes(glob), directory, options));
    return (target) => matchers.some((matches) => matches(target));
  };
  const everything = files === undefined ? { base: directory, globs: ['**/*'] } : { base: directory, globs: [] };
  const isIncluded = matcher(include ?? everything, {});
  const outputs = [compilerOptions.outDir, compilerOptions.declarationDir].filter(Boolean);
  const isExcluded = matcher(exclude ?? { base: directory, globs: outputs }, { dot: true, isTree: true });
  const isListed = matcher(files ?? { base: directory, globs: [] }, { dot: true });
  return {
    options: compilerOptions,
    directory,
    references,
    includes: (target) => isListed(target) || (isIncluded(target) && !isExcluded(target)),
  };
}

/** With `isTree`, a directory that the pattern matches stands for all it contains, even if the pattern has wildcards. */
function pathMatcher(picomatch, base, glob, configDirectory, { dot = false, isTree = false }) {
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
  const isDirectory = isTree || !/[*?]|\.[^./]+$/u.test(path.posix.basename(pattern));
  // Only `*`, `**` and `?` are special to TypeScript.
  pattern = pattern.replaceAll(/[!"$()+@[\]^{|}]/gu, String.raw`\$&`);
  const matches = picomatch(isDirectory ? [pattern, path.posix.join(pattern, '**/*')] : pattern, { dot });
  return (target) => matches(path.relative(directory, target).replaceAll(path.sep, '/'));
}

/** Merges a configuration over those it extends. Its paths stay relative to the file that has them. */
async function readLayers(file, ancestors = []) {
  if (ancestors.includes(file)) throw new Error(`${file}: Circular extends`);
  const { extends: bases = [], ...own } = checkShape(file, await tsconfigSchema(), await readJsonc(file));
  // An option that is null has its default instead of the inherited value.
  const options = Object.entries(own.compilerOptions ?? {}).map(([name, value]) => [name, value ?? undefined]);
  own.compilerOptions = Object.fromEntries(options);
  const layers = [];
  for (const base of [bases].flat()) {
    const { references, ...inherited } = await readLayers(resolveBase(base, file), [...ancestors, file]);
    layers.push(inherited);
  }
  const base = path.dirname(file);
  for (const name of ['files', 'include', 'exclude']) if (own[name]) own[name] = { base, globs: own[name] };
  const output = {};
  for (const name of ['outDir', 'declarationDir']) {
    const value = own.compilerOptions[name];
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

function resolveBase(name, file) {
  const base = withSlashes(name);
  const directory = path.dirname(file);
  const isPath = path.isAbsolute(base) || /^\.\.?(?:[/\\]|$)/u.test(base);
  const candidates = isPath ? configCandidates(path.resolve(directory, base)) : packageCandidates(base, file);
  const found = candidates.find(isFile);
  if (!found) throw new Error(`${file}: Cannot find the configuration ${name} to extend`);
  // The packages that a linked package depends on are next to its real directory.
  return realpathSync.native(found);
}

/** TypeScript takes backslashes for separators on every system. */
function withSlashes(file) {
  return file.replaceAll('\\', '/');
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
    const manifest = existsSync(manifestFile) ? JSON.parse(readText(manifestFile)) : {};
    if (manifest.exports !== undefined && manifest.exports !== null) {
      const exported = exportedPreset(path.join(root, name), manifest.exports, `.${base.slice(name.length)}`);
      return exported === undefined ? [] : [exported];
    }
    const isPreset = base === name && typeof manifest.tsconfig === 'string';
    const preset = isPreset ? packagedCandidates(path.join(root, name, manifest.tsconfig)) : [];
    return [...preset, ...packagedCandidates(path.join(root, base))];
  });
}

function packagedCandidates(target) {
  const [file, ...others] = configCandidates(target);
  return [besideScript(file), ...others];
}

/**
 * The JSON file that a package exports for a subpath. Unlike Node.js, TypeScript takes the first target that exists as a
 * JSON file, whatever the conditions before it name.
 */
function exportedPreset(directory, exported, subpath) {
  const isMap = !Array.isArray(exported) && Object.keys(exported).some((key) => key.startsWith('.'));
  const targets = isMap && typeof exported === 'object' ? exported : { '.': exported };
  if (Object.hasOwn(targets, subpath) && !/\*|\/$/u.test(subpath)) {
    return existingPreset(directory, targets[subpath], { rest: '' });
  }
  const matches = Object.keys(targets).flatMap((key) => {
    const star = key.indexOf('*');
    const start = star === -1 ? key : key.slice(0, star);
    const end = star === -1 ? '' : key.slice(star + 1);
    const isPattern = star === -1 ? key.endsWith('/') : !end.includes('*');
    if (!isPattern || !subpath.startsWith(start) || !subpath.endsWith(end)) return [];
    // TypeScript counts the wildcard, so it outranks a directory of the same length.
    const match = { rest: subpath.slice(start.length, subpath.length - end.length), isDirectory: star === -1 };
    return [{ key, length: star === -1 ? key.length : star + 1, match }];
  });
  const [best] = matches.toSorted(
    (a, b) => b.length - a.length || a.match.isDirectory - b.match.isDirectory || b.key.length - a.key.length
  );
  return best && existingPreset(directory, targets[best.key], best.match);
}

function existingPreset(directory, target, match) {
  if (typeof target === 'string') {
    const named = path.join(directory, match.isDirectory ? target + match.rest : target.replaceAll('*', match.rest));
    if (match.isDirectory && match.rest && !target.endsWith('/')) return;
    const file = besideScript(named);
    return target.startsWith('./') && file.endsWith('.json') && isFile(file) ? file : undefined;
  }
  const entries = Object.entries(target ?? {});
  const applicable = Array.isArray(target) ? entries : entries.filter(([condition]) => conditions.has(condition));
  for (const [, option] of applicable) {
    const found = existingPreset(directory, option, match);
    if (found !== undefined) return found;
  }
}

/** For a script in a package, TypeScript takes the JSON file next to it. */
function besideScript(file) {
  return file.replace(/(?:\.js|(?:\.d)?\.ts)$/u, '.json');
}

function packageRoots(directory) {
  const parent = path.dirname(directory);
  const modules = path.join(directory, 'node_modules');
  return parent === directory ? [modules] : [modules, ...packageRoots(parent)];
}

/** Like TypeScript, takes a path that it cannot look up for a missing one. */
function isFile(file) {
  try {
    return statSync(file).isFile();
  } catch {
    return false;
  }
}

async function tsconfigSchema() {
  const { z } = await import('zod');
  const flag = z.boolean().nullish();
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
        declarationDir: z.string().nullish(),
        isolatedModules: flag,
        lib: z.array(z.string()).nullish(),
        module: z.string().nullish(),
        moduleResolution: z.string().nullish(),
        outDir: z.string().nullish(),
        rewriteRelativeImportExtensions: flag,
        strict: flag,
        verbatimModuleSyntax: flag,
      })
      .optional(),
  });
}

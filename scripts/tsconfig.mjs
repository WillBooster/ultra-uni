import { existsSync, readFileSync, realpathSync, statSync } from 'node:fs';
import path from 'node:path';

import { exports as exportedFiles } from 'resolve.exports';

import { checkShape, nearestConfig, readJsonc } from './configFiles.mjs';

export const strictParts = [
  'noImplicitAny',
  'noImplicitThis',
  'strictBindCallApply',
  'strictNullChecks',
  'strictPropertyInitialization',
];

/**
 * Finds the options of `checkProject` that the TypeScript configuration of a file sets. That is the nearest
 * tsconfig.json or, if it does not include the file, the one among its references that does. Options that it leaves out
 * have the defaults of TypeScript.
 */
export function tsconfigs(rootOf) {
  const configs = new Map();
  const read = (file) => {
    if (!configs.has(file)) configs.set(file, readConfiguration(file));
    return configs.get(file);
  };
  const find = nearestConfig(['tsconfig.json'], rootOf);
  return async function optionsOf(target) {
    const file = find(path.dirname(target));
    if (file === undefined) return {};
    const config = (await including(file, target, read)) ?? (await read(file));
    return projectOptions(config.options);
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

/** The configuration that includes the target, among a file and those it references directly or indirectly. */
async function including(file, target, read, seen = new Set()) {
  if (seen.has(file) || !isFile(file)) return;
  seen.add(file);
  const config = await read(file);
  if (config.includes(target)) return config;
  for (const reference of config.references) {
    const directory = path.resolve(path.dirname(file), reference.path);
    const isDirectory = statSync(directory, { throwIfNoEntry: false })?.isDirectory();
    const found = await including(isDirectory ? path.join(directory, 'tsconfig.json') : directory, target, read, seen);
    if (found) return found;
  }
}

async function readConfiguration(file) {
  const { compilerOptions = {}, files, include, exclude, references = [] } = await readLayers(file);
  const directory = path.dirname(file);
  const { default: picomatch } = await import('picomatch');
  const matcher = ({ base, globs }, dot) => {
    const matchers = globs.map((glob) => pathMatcher(picomatch, base, glob, directory, dot));
    return (target) => matchers.some((matches) => matches(target));
  };
  const everything = files === undefined ? { base: directory, globs: ['**/*'] } : { base: directory, globs: [] };
  const isIncluded = matcher(include ?? everything, false);
  const isExcluded = matcher(exclude ?? { base: directory, globs: [] }, true);
  const isListed = matcher(files ?? { base: directory, globs: [] }, true);
  return {
    options: compilerOptions,
    references,
    includes: (target) => isListed(target) || (isIncluded(target) && !isExcluded(target)),
  };
}

function pathMatcher(picomatch, base, glob, configDirectory, dot) {
  const inConfig = glob.startsWith('${configDir}');
  let directory = inConfig ? configDirectory : base;
  let pattern = path.posix.normalize(inConfig ? `.${glob.slice('${configDir}'.length)}` : glob);
  if (path.isAbsolute(pattern)) {
    directory = path.parse(directory).root;
    pattern = pattern.slice(1);
  }
  for (; pattern.startsWith('../'); pattern = pattern.slice(3)) directory = path.dirname(directory);
  pattern = pattern.replace(/\/$/u, '');
  // A name without an extension or a wildcard is a directory with all it contains.
  const isDirectory = !/[*?]|\.[^./]+$/u.test(path.posix.basename(pattern));
  const options = { dot, nobrace: true, nobracket: true, noext: true, nonegate: true };
  const matches = picomatch(isDirectory ? [pattern, path.posix.join(pattern, '**/*')] : pattern, options);
  return (target) => matches(path.relative(directory, target).replaceAll(path.sep, '/'));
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
  const compilerOptions = Object.assign({}, ...layers.map((layer) => layer.compilerOptions), own.compilerOptions);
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
    const exported = presetsOf(manifest, base).map((target) => path.join(root, name, target));
    const isPreset = base === name && typeof manifest.tsconfig === 'string';
    const preset = isPreset ? configCandidates(path.join(root, name, manifest.tsconfig)) : [];
    return [...exported, ...preset, ...configCandidates(path.join(root, base))];
  });
}

/** The JSON files that a package exports for the path under the conditions with which TypeScript looks for them. */
function presetsOf(manifest, base) {
  try {
    const files = exportedFiles(manifest, base, { conditions: ['node', 'require', 'types'], unsafe: true }) ?? [];
    return files.filter((file) => file.endsWith('.json'));
  } catch {
    // The package does not export the path, so only its files can tell what it means.
    return [];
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
        isolatedModules: flag,
        lib: z.array(z.string()).optional(),
        module: z.string().optional(),
        moduleResolution: z.string().optional(),
        rewriteRelativeImportExtensions: flag,
        strict: flag,
        verbatimModuleSyntax: flag,
      })
      .optional(),
  });
}

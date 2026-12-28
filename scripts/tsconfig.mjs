import { existsSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';

import { checkShape, readJsonc } from './configFiles.mjs';

/** The options of `checkProject` that the nearest tsconfig.json sets. Those it leaves out keep their defaults. */
export async function tsconfigOptions(rootOf) {
  const file = findConfig(process.cwd(), rootOf);
  return file ? projectOptions(await readOptions(file)) : {};
}

/** Reads the options that a caller passes for `checkProject`, which validates them. */
export function readProjectConfig(file) {
  return JSON.parse(readFileSync(file, 'utf8'));
}

function findConfig(directory, rootOf) {
  const file = path.join(directory, 'tsconfig.json');
  if (existsSync(file)) return file;
  const parent = path.dirname(directory);
  return parent === directory || rootOf(directory) === directory ? undefined : findConfig(parent, rootOf);
}

function projectOptions(options) {
  const strictParts = ['noImplicitAny', 'strictNullChecks', 'strictPropertyInitialization'];
  const result = {
    // One switch covers these checks, so a project that turns any of them off must not see its errors.
    strict: strictParts.some((name) => options[name] === false) ? false : options.strict,
    browser: options.lib && options.lib.some((name) => /^dom$/iu.test(name)),
    moduleResolution: moduleResolution(options),
    allowImportingTsExtensions: options.allowImportingTsExtensions,
    isolatedModules: options.isolatedModules || options.verbatimModuleSyntax,
  };
  return Object.fromEntries(Object.entries(result).filter(([, value]) => value !== undefined));
}

function moduleResolution({ module, moduleResolution: resolution }) {
  const name = (resolution ?? module)?.toLowerCase();
  if (name === undefined) return;
  return name.startsWith('node') && name !== 'node' && name !== 'node10' ? 'nodenext' : 'bundler';
}

async function readOptions(file, ancestors = []) {
  if (ancestors.includes(file)) throw new Error(`${file}: Circular extends`);
  const config = checkShape(file, await tsconfigSchema(), await readJsonc(file));
  const layers = [];
  for (const base of [config.extends ?? []].flat()) {
    layers.push(await readOptions(resolveBase(base, file), [...ancestors, file]));
  }
  return Object.assign({}, ...layers, config.compilerOptions);
}

function resolveBase(base, file) {
  const directory = path.dirname(file);
  const isPath = path.isAbsolute(base) || /^\.\.?(?:[/\\]|$)/u.test(base);
  const roots = isPath ? [directory] : packageRoots(directory);
  for (const root of roots) {
    const target = path.resolve(root, base);
    for (const candidate of [target, `${target}.json`, path.join(target, 'tsconfig.json')]) {
      if (statSync(candidate, { throwIfNoEntry: false })?.isFile()) return candidate;
    }
  }
  throw new Error(`${file}: Cannot find the configuration ${base} to extend`);
}

function packageRoots(directory) {
  const parent = path.dirname(directory);
  const modules = path.join(directory, 'node_modules');
  return parent === directory ? [modules] : [modules, ...packageRoots(parent)];
}

async function tsconfigSchema() {
  const { z } = await import('zod');
  const flag = z.boolean().optional();
  return z.looseObject({
    extends: z.union([z.string(), z.array(z.string())]).optional(),
    compilerOptions: z
      .looseObject({
        allowImportingTsExtensions: flag,
        isolatedModules: flag,
        lib: z.array(z.string()).optional(),
        module: z.string().optional(),
        moduleResolution: z.string().optional(),
        noImplicitAny: flag,
        strict: flag,
        strictNullChecks: flag,
        strictPropertyInitialization: flag,
        verbatimModuleSyntax: flag,
      })
      .optional(),
  });
}

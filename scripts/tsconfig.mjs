import { createRequire } from 'node:module';
import path from 'node:path';

import { nearestConfig, readText } from './configFiles.mjs';

export const strictParts = [
  'noImplicitAny',
  'noImplicitThis',
  'strictBindCallApply',
  'strictNullChecks',
  'strictPropertyInitialization',
];

export function tsconfigs(rootOf) {
  const find = nearestConfig(['tsconfig.json'], rootOf);
  const configs = new Map();
  const extended = new Map();
  const read = (file, membership) => {
    const cached = configs.get(file);
    if (cached && (!membership || cached.files)) return cached;
    const config = readConfiguration(file, extended, membership);
    configs.set(file, config);
    return config;
  };
  return {
    optionsOf(target) {
      const file = find(path.dirname(target));
      if (file === undefined) return {};
      const nearest = read(file, false);
      if (nearest.references.length === 0) return nearest.options;
      return including(file, path.normalize(target), read, new Set()) ?? nearest.options;
    },
  };
}

export function readProjectConfig(file) {
  return JSON.parse(readText(file));
}

function including(file, target, read, seen) {
  if (seen.has(file)) return;
  seen.add(file);
  const config = read(file, true);
  if (config.files.has(target)) return config.options;
  for (const reference of config.references) {
    const options = including(reference, target, read, seen);
    if (options) return options;
  }
}

function readConfiguration(file, extended, membership) {
  const ts = createRequire(import.meta.url)('../dist/tsconfig.cjs');
  const fail = (diagnostic) => {
    const message = ts.flattenDiagnosticMessageText(diagnostic.messageText, '\n');
    throw new Error(`${diagnostic.file?.fileName ?? file}: ${message}`);
  };
  const host = {
    ...ts.sys,
    readFile: (name) => (ts.sys.fileExists(name) ? ts.sys.readFile(name) : undefined),
    readDirectory: membership ? ts.sys.readDirectory : () => [],
    onUnRecoverableConfigFileDiagnostic: fail,
  };
  const config = ts.getParsedCommandLineOfConfigFile(file, {}, host, extended);
  // Selection belongs to the CLI. A configuration with no inputs still supplies options.
  const error = config.errors.find(({ code }) => code !== 18_002 && code !== 18_003);
  if (error) fail(error);
  const references = (config.projectReferences ?? []).map(ts.resolveProjectReferencePath).filter(ts.sys.fileExists);
  return {
    options: projectOptions(ts, config.options),
    references,
    files: membership ? new Set(config.fileNames.map(path.normalize)) : undefined,
  };
}

function projectOptions(ts, options) {
  const resolution = ts.getEmitModuleResolutionKind(options);
  const node = resolution === ts.ModuleResolutionKind.Node16 || resolution === ts.ModuleResolutionKind.NodeNext;
  const result = {
    strict: options.strict,
    ...Object.fromEntries(strictParts.map((name) => [name, options[name]])),
    browser: options.lib?.includes('lib.dom.d.ts'),
    moduleResolution: node ? 'nodenext' : 'bundler',
    allowImportingTsExtensions: Boolean(options.allowImportingTsExtensions || options.rewriteRelativeImportExtensions),
    isolatedModules: options.isolatedModules || options.verbatimModuleSyntax,
  };
  return Object.fromEntries(Object.entries(result).filter(([, value]) => value !== undefined));
}

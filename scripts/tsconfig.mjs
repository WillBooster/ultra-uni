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

export function tsconfigs(rootOf, note) {
  const find = nearestConfig(['tsconfig.json'], rootOf);
  const configs = new Map();
  const extended = new Map();
  const reported = new Set();
  const report = (message) => {
    if (reported.has(message)) return;
    reported.add(message);
    note(message);
  };
  const read = (file, membership) => {
    const cached = configs.get(file);
    if (cached && (!membership || cached.includes)) return cached;
    const config = readConfiguration(file, extended, membership, report);
    configs.set(file, config);
    return config;
  };
  return {
    optionsOf(target) {
      const file = find(path.dirname(target));
      if (file === undefined) return {};
      const nearest = read(file, false);
      if (nearest.references.length === 0) return nearest.options;
      return including(file, target, read, new Set()) ?? nearest.options;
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
  if (config.includes(target)) return config.options;
  for (const reference of config.references) {
    const options = including(reference, target, read, seen);
    if (options) return options;
  }
}

function readConfiguration(file, extended, membership, note) {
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
  for (const diagnostic of config.errors) {
    // Selection belongs to the CLI. A configuration with no inputs still supplies options.
    if (diagnostic.code === 18_002 || diagnostic.code === 18_003) continue;
    // Newer compilers can accept more option names and values than the bundled parser.
    if (![5023, 5025, 6046].includes(diagnostic.code)) fail(diagnostic);
    note(unsupportedOption(file, diagnostic));
  }
  const references = (config.projectReferences ?? []).map(ts.resolveProjectReferencePath).filter(ts.sys.fileExists);
  return {
    options: projectOptions(ts, config.options),
    references,
    includes: membership ? membershipOf(ts, config.fileNames) : undefined,
  };
}

function membershipOf(ts, files) {
  const key = (file) => ts.canonicalFileName(path.normalize(file));
  const names = new Set(files.map(key));
  return (file) => names.has(key(file));
}

function unsupportedOption(config, { file, start, length, code }) {
  const name = path.relative('.', file?.fileName ?? config);
  const token = file?.text.slice(start, start + length);
  return `${name}: ultra-uni does not read ${token ?? 'this compiler option'} (TS${code})`;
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

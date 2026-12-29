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
  const reported = new Set();
  const report = (message) => {
    if (reported.has(message)) return;
    reported.add(message);
    note(message);
  };
  const read = configReader(report);
  return {
    optionsOf(target) {
      const file = find(path.dirname(target));
      if (file === undefined) return {};
      const nearest = read(file);
      if (nearest.references.length === 0) return nearest.options;
      return including(file, nearest.physical(target), read, new Set()) ?? nearest.options;
    },
  };
}

export function readProjectConfig(file) {
  return JSON.parse(readText(file));
}

function including(file, target, read, seen) {
  if (seen.has(file)) return;
  seen.add(file);
  const config = read(file);
  if (config.files().has(target)) return config.options;
  for (const reference of config.references) {
    const options = including(reference, target, read, seen);
    if (options) return options;
  }
}

function configReader(note) {
  const configs = new Map();
  const extended = new Map();
  return (file) => {
    if (!configs.has(file)) configs.set(file, readConfiguration(file, extended, note));
    return configs.get(file);
  };
}

function readConfiguration(file, extended, note) {
  const ts = createRequire(import.meta.url)('../dist/tsconfig.cjs');
  const fail = (diagnostic) => {
    const message = ts.flattenDiagnosticMessageText(diagnostic.messageText, '\n');
    throw new Error(`${diagnostic.file?.fileName ?? file}: ${message}`);
  };
  const physical = (name) => path.normalize(ts.sys.realpath(name));
  const host = {
    ...ts.sys,
    // An extended preset can be on a case-sensitive volume even when the project is not.
    useCaseSensitiveFileNames: true,
    readFile: (name) => (ts.sys.fileExists(name) ? ts.sys.readFile(name) : undefined),
    readDirectory: () => [],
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
  let files;
  return {
    options: projectOptions(ts, config.options),
    references,
    physical,
    files() {
      // A hook needs the directory scan only to choose between referenced projects.
      const { options } = config;
      const specs = options.configFile.configFileSpecs;
      const base = path.dirname(options.configFilePath);
      return (files ??= new Set(ts.getFileNamesFromConfigSpecs(specs, base, options, ts.sys).map(physical)));
    },
  };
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

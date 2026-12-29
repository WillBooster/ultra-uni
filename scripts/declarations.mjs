import { realpathSync } from 'node:fs';
import path from 'node:path';

import ts from '../dist/resolver.cjs';
import { checkResolved } from '../dist/ultra_uni.js';

const host = {
  ...ts.sys,
  readFile(file) {
    if (ts.sys.fileExists(file)) return ts.sys.readFile(file);
  },
};

export function checkInstalled(sources, project, lint, shared) {
  const options =
    project.moduleResolution === 'bundler'
      ? { moduleResolution: ts.ModuleResolutionKind.Bundler, module: ts.ModuleKind.Preserve }
      : { moduleResolution: ts.ModuleResolutionKind.NodeNext, module: ts.ModuleKind.NodeNext };
  const cache = ts.createModuleResolutionCache(process.cwd(), (name) => name, options);
  const files = Object.create(null);
  const imports = Object.create(null);
  const queue = new Map();
  for (const key of Object.keys(sources)) {
    if (path.basename(key) !== 'package.json') queue.set(path.resolve(key), key);
  }
  for (const [file, key] of queue) {
    imports[key] = resolveImports(file, sources[key] ?? files[key], { options, cache, queue, files });
  }
  return checkResolved(sources, shared ? { project, lint } : project, shared, { files, imports });
}

function resolveImports(file, source, { options, cache, queue, files }) {
  const ast = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true);
  ast.impliedNodeFormat = ts.getImpliedNodeFormatForFile(file, cache, host, options);
  const imports = Object.create(null);
  const names = dependencies(ast);
  for (const specifier of names) {
    const name = specifier.text;
    if (name.startsWith('node:')) continue;
    const mode = ts.getModeForUsageLocation(ast, specifier, options);
    const result = ts.resolveModuleName(name, file, options, host, cache, undefined, mode);
    imports[name] ??= enqueue(queue, files, result.resolvedModule);
  }
  const references = [...ast.typeReferenceDirectives];
  if (names.some(({ text }) => text.startsWith('node:'))) references.push({ fileName: 'node' });
  for (const ref of references) {
    const mode = ref.resolutionMode ?? ts.getDefaultResolutionModeForFileWorker(ast, options);
    const result = ts.resolveTypeReferenceDirective(ref.fileName, file, options, host, undefined, undefined, mode);
    enqueue(queue, files, result.resolvedTypeReferenceDirective);
  }
  for (const ref of ast.referencedFiles) {
    enqueue(queue, files, { resolvedFileName: path.resolve(path.dirname(file), ref.fileName) });
  }

  return imports;
}

function dependencies(ast) {
  const names = [];
  for (const statement of ast.statements) {
    if (!ts.isAnyImportOrReExport(statement)) continue;
    const name = ts.getExternalModuleName(statement);
    if (name && ts.isStringLiteralLike(name)) names.push(name);
  }
  ts.forEachDynamicImportOrRequireCall(ast, true, true, (_, name) => names.push(name));
  return names;
}

function enqueue(queue, files, result) {
  const file = result?.resolvedFileName;
  if (!file || !['.d.ts', '.d.mts', '.d.cts'].some((extension) => file.endsWith(extension))) return;
  if (!(result.originalPath ?? file).split(/[\\/]/u).includes('node_modules')) return;
  if (!host.fileExists(file)) return;
  const absolute = realpathSync.native(file);
  if (queue.has(absolute)) return queue.get(absolute);
  const source = host.readFile(absolute);
  if (source === undefined) return;
  files[absolute] = source;
  queue.set(absolute, absolute);
  return absolute;
}

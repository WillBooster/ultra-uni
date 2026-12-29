import { realpathSync } from 'node:fs';
import { isBuiltin } from 'node:module';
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
    if (path.basename(key) !== 'package.json') queue.set(path.resolve(key), { key });
  }
  for (const [file, { key, root }] of queue) {
    const enqueue = (result) => addDeclaration(result, queue, files, root);
    imports[key] = resolveImports(file, sources[key] ?? files[key], options, cache, enqueue);
  }
  return checkResolved(sources, shared ? { project, lint } : project, shared, { files, imports });
}

function resolveImports(file, source, options, cache, enqueue) {
  const ast = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true);
  ast.impliedNodeFormat = ts.getImpliedNodeFormatForFile(file, cache, host, options);
  const imports = Object.create(null);
  const names = dependencies(ast);
  for (const specifier of names) {
    const name = specifier.text;
    if (name.startsWith('node:')) continue;
    const mode = ts.getModeForUsageLocation(ast, specifier, options);
    const result = ts.resolveModuleName(name, file, options, host, cache, undefined, mode);
    imports[name] ??= enqueue(result.resolvedModule);
  }
  const references = [...ast.typeReferenceDirectives];
  if (names.some(({ text }) => needsNodeTypes(text, imports))) references.push({ fileName: 'node' });
  for (const ref of references) {
    const mode = ref.resolutionMode ?? ts.getDefaultResolutionModeForFileWorker(ast, options);
    const result = ts.resolveTypeReferenceDirective(ref.fileName, file, options, host, undefined, undefined, mode);
    enqueue(result.resolvedTypeReferenceDirective);
  }
  for (const ref of ast.referencedFiles) {
    enqueue({ resolvedFileName: path.resolve(path.dirname(file), ref.fileName) });
  }

  return imports;
}

function needsNodeTypes(name, imports) {
  return name.startsWith('node:') || (!imports[name] && isBuiltin(name) && isBuiltin(`node:${name}`));
}

function dependencies(ast) {
  const names = [];
  for (const statement of ast.statements) {
    if (ts.isModuleDeclaration(statement) && ts.isStringLiteralLike(statement.name)) {
      if (ts.isExternalModule(ast)) names.push(statement.name);
      else collectAmbientImports(statement, names);
    } else {
      const name = importName(statement);
      if (name) names.push(name);
    }
  }
  ts.forEachDynamicImportOrRequireCall(ast, true, true, (_, name) => names.push(name));
  return names;
}

function collectAmbientImports(statement, names) {
  for (const member of statement.body?.statements ?? []) {
    const name = importName(member);
    if (name && !ts.isExternalModuleNameRelative(name.text)) names.push(name);
  }
}

function importName(statement) {
  if (!ts.isAnyImportOrReExport(statement)) return;
  const name = ts.getExternalModuleName(statement);
  if (name && ts.isStringLiteralLike(name)) return name;
}

function addDeclaration(result, queue, files, root) {
  const file = result?.resolvedFileName;
  if (!file || !['.d.ts', '.d.mts', '.d.cts'].some((extension) => file.endsWith(extension))) return;
  if (!host.fileExists(file)) return;
  const absolute = realpathSync.native(file);
  const installed = ts.parseNodeModuleFromPath(result.originalPath ?? file);
  if (installed) root = realpathSync.native(installed);
  if (!root || !absolute.startsWith(root + path.sep)) return;
  if (queue.has(absolute)) return queue.get(absolute).key;
  const source = host.readFile(absolute);
  if (source === undefined) return;
  files[absolute] = source;
  queue.set(absolute, { key: absolute, root });
  return absolute;
}

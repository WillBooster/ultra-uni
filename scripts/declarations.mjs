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
    const enqueue = (result, specifier) => {
      const target = dependencyKey(result, specifier, { queue, files, root });
      return target && !path.isAbsolute(target) ? target.replaceAll(path.sep, '/') : target;
    };
    imports[key] = resolveImports(file, sources[key] ?? files[key], options, cache, enqueue);
  }
  return checkResolved(sources, shared ? { project, lint } : project, shared, { files, imports });
}

function resolveImports(file, source, options, cache, enqueue) {
  const format = ts.getImpliedNodeFormatForFile(file, cache, host, options);
  const { importedFiles, typeReferenceDirectives, referencedFiles, defaultMode, jsx } = referencesIn(
    file,
    source,
    format,
    options
  );
  const imports = Object.create(null);
  if (jsx) importedFiles.push({ fileName: 'react/jsx-runtime' });
  for (const { fileName: name, resolutionMode = defaultMode } of importedFiles) {
    if (name.startsWith('node:')) continue;
    const result = ts.resolveModuleName(name, file, options, host, cache, undefined, resolutionMode);
    imports[name] ??= enqueue(result.resolvedModule, name);
  }
  const references = [...typeReferenceDirectives];
  if (importedFiles.some(({ fileName }) => needsNodeTypes(fileName, imports))) references.push({ fileName: 'node' });
  for (const ref of references) {
    const mode = ref.resolutionMode ?? defaultMode;
    const result = ts.resolveTypeReferenceDirective(ref.fileName, file, options, host, undefined, undefined, mode);
    enqueue(result.resolvedTypeReferenceDirective);
  }
  for (const ref of referencedFiles) {
    enqueue({ resolvedFileName: path.resolve(path.dirname(file), ref.fileName) });
  }

  return imports;
}

function referencesIn(file, source, format, options) {
  try {
    const ast = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true);
    ast.impliedNodeFormat = format;
    return {
      importedFiles: dependencies(ast).map((name) => ({
        fileName: name.text,
        resolutionMode: ts.getModeForUsageLocation(ast, name, options),
      })),
      defaultMode: ts.getDefaultResolutionModeForFileWorker(ast, options),
      jsx: Boolean(ast.transformFlags & ts.TransformFlags.ContainsJsx),
      referencedFiles: ast.referencedFiles,
      typeReferenceDirectives: ast.typeReferenceDirectives,
    };
  } catch (error) {
    if (!(error instanceof RangeError && /stack/iu.test(error.message))) throw error;
    const defaultMode = options.module === ts.ModuleKind.Preserve ? ts.ModuleKind.ESNext : format;
    return {
      ...ts.preProcessFile(source, true, true),
      defaultMode,
      jsx: ['.tsx', '.jsx'].includes(path.extname(file).toLowerCase()),
    };
  }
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

function dependencyKey(result, specifier, { queue, files, root }) {
  const file = result?.resolvedFileName;
  if (!file || !host.fileExists(file)) return;
  const absolute = realpathSync.native(file);
  const existing = queue.get(absolute);
  if (existing?.root) return existing.key;
  const installed = ts.parseNodeModuleFromPath(result.originalPath ?? file);
  if (!installed && !root && specifier && ts.isExternalModuleNameRelative(specifier)) return;
  if (installed) root = realpathSync.native(installed);
  if (!root || !absolute.startsWith(root + path.sep)) return existing?.key;
  if (!['.d.ts', '.d.mts', '.d.cts'].some((extension) => file.endsWith(extension))) return existing?.key;
  if (existing) {
    // Reinsertion visits the selected source again if it was scanned before its package was linked.
    queue.delete(absolute);
    queue.set(absolute, { key: existing.key, root });
    return existing.key;
  }
  const source = host.readFile(absolute);
  if (source === undefined) return;
  files[absolute] = source;
  queue.set(absolute, { key: absolute, root });
  return absolute;
}

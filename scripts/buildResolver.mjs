import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { build } from 'rolldown';

/** TypeScript publishes its parser only inside the compiler and language service bundle. */
export async function buildResolver(distDir) {
  const input = fileURLToPath(import.meta.resolve('typescript6'));
  await build({
    input,
    platform: 'node',
    plugins: [{ name: 'resolution', transform: resolutionApi }],
    output: {
      file: path.join(distDir, 'resolver.cjs'),
      format: 'cjs',
      minify: true,
      banner:
        '/*! TypeScript 6.0.3, Copyright (c) Microsoft Corporation. Modified to include only the module resolution API. See typescript-LICENSE.txt and typescript-ThirdPartyNoticeText.txt. */',
    },
  });
}

function resolutionApi(source, id) {
  if (path.basename(id) !== 'typescript.js') return;
  // Unwrap the compiler and its helpers as an ES module. The language service registers handlers at load time,
  // which would otherwise keep the rest of the bundle reachable.
  const body = this.parse(source).body.at(-1).expression.callee.body.body;
  const declaration = (name) => body.find((item) => item.declarations?.[0].id.name === name);
  const helpers = source.slice(body[0].start, declaration('typescript_exports').start);
  const assignment = body.find((item) => item.expression?.left?.object?.name === 'module');
  const compiler = source.slice(assignment.end, declaration('ts_JsTyping_exports').start);
  const scanner = declaration('scanner');
  const preprocess = body.find((item) => item.id?.name === 'preProcessFile');
  return `${helpers}
${compiler}
${source.slice(scanner.start, scanner.end)}
${source.slice(preprocess.start, preprocess.end)}
export {
  createModuleResolutionCache, createSourceFile, forEachDynamicImportOrRequireCall, getExternalModuleName,
  getDefaultResolutionModeForFileWorker, getImpliedNodeFormatForFile, getModeForUsageLocation, isAnyImportOrReExport, isStringLiteralLike,
  isModuleDeclaration, isExternalModule, isExternalModuleNameRelative, ModuleKind, ModuleResolutionKind,
  parseNodeModuleFromPath, preProcessFile, resolveModuleName, resolveTypeReferenceDirective, ScriptTarget, sys, TransformFlags
};
`;
}

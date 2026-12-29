import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { build } from 'rolldown';

/** TypeScript publishes its parser only inside the compiler and language service bundle. */
export async function buildTsconfig(distDir) {
  const input = fileURLToPath(import.meta.resolve('typescript'));
  await build({
    input,
    platform: 'node',
    plugins: [{ name: 'tsconfig', transform: configurationApi }],
    output: {
      file: path.join(distDir, 'tsconfig.cjs'),
      format: 'cjs',
      minify: true,
      banner:
        '/*! TypeScript 6.0.3, Copyright (c) Microsoft Corporation. Modified to include only the configuration API. See typescript-LICENSE.txt and typescript-ThirdPartyNoticeText.txt. */',
    },
  });
}

function configurationApi(source, id) {
  if (path.basename(id) !== 'typescript.js') return;
  // Unwrap the compiler and its helpers as an ES module. The language service registers handlers at load time,
  // which would otherwise keep the rest of the bundle reachable.
  const body = this.parse(source).body.at(-1).expression.callee.body.body;
  const declaration = (name) => body.find((item) => item.declarations?.[0].id.name === name);
  const helpers = source.slice(body[0].start, declaration('typescript_exports').start);
  const assignment = body.find((item) => item.expression?.left?.object?.name === 'module');
  const compiler = source.slice(assignment.end, declaration('ts_JsTyping_exports').start);
  return `${helpers}
${compiler}
export const canonicalFileName = createGetCanonicalFileName(sys.useCaseSensitiveFileNames);
export { flattenDiagnosticMessageText, getEmitModuleResolutionKind, getParsedCommandLineOfConfigFile, ModuleResolutionKind, resolveProjectReferencePath, sys };
`;
}

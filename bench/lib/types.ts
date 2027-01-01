import assert from 'node:assert/strict';
import path from 'node:path';

import ts from 'typescript6';

/**
 * Compiles `usage` as if it were a file of `directory`. Type errors in the other files do not count, and every way to
 * declare the types that `usage` needs is accepted.
 */
export function checkUsage(directory: string, usage: string): void {
  const file = path.join(directory, 'usage.ts');
  const options: ts.CompilerOptions = {
    allowImportingTsExtensions: true,
    module: ts.ModuleKind.ESNext,
    moduleResolution: ts.ModuleResolutionKind.Bundler,
    noEmit: true,
    strict: true,
    target: ts.ScriptTarget.ESNext,
    types: [],
  };
  const host = ts.createCompilerHost(options);
  const { fileExists, getSourceFile, readFile } = host;
  host.fileExists = (name) => name === file || fileExists(name);
  host.readFile = (name) => (name === file ? usage : readFile(name));
  host.getSourceFile = (name, ...rest) =>
    name === file ? ts.createSourceFile(name, usage, ts.ScriptTarget.ESNext) : getSourceFile(name, ...rest);
  const program = ts.createProgram([file], options, host);
  const source = program.getSourceFile(file);
  const messages = [...program.getSyntacticDiagnostics(source), ...program.getSemanticDiagnostics(source)].map(
    ({ messageText }) => ts.flattenDiagnosticMessageText(messageText, '\n')
  );
  assert.deepEqual(messages, [], `This code must compile:\n${usage}`);
}

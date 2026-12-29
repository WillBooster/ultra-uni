import { digest } from './cleanFiles.mjs';
import { format, formatDocument, lint, lintAndFix } from './engine.mjs';
import { readSource, replaceFile } from './sourceFiles.mjs';

/**
 * Checks one file and writes its edits. Worker threads call this too, so it returns what to print instead of printing
 * in the order the threads finish.
 */
export function processFile({ file, language, options, cached, isStdin, readOnly }, mode) {
  try {
    const source = readSource(isStdin ? 0 : file);
    if (readOnly) return { status: 0, code: source, findings: [] };
    if (cached && digest(cached.prefix + source) === cached.fingerprint) {
      return { status: 0, code: mode.returnsCode ? source : undefined, findings: [] };
    }
    const result =
      mode.command === 'format' ? formatFile(language, source, options) : lintFile(language, source, options, mode);
    if (result.code !== source && mode.writes) replaceFile(file, source, result.code);
    return {
      ...result,
      code: mode.returnsCode || (mode.locatesFindings && result.findings.length > 0) ? result.code : undefined,
      changed: result.code !== source,
      fingerprint: cached && result.isClean ? digest(cached.prefix + result.code) : undefined,
    };
  } catch (error) {
    return { status: 2, error: `${file}: ${error.message}` };
  }
}

function formatFile(language, source, options) {
  const layout = options?.profile ? { profile: options.profile } : undefined;
  if (options?.conflicts) {
    const [code, languages] = formatDocument(language, source, layout);
    const part = languages.find((name) => options.conflicts[name]);
    if (part) {
      const kind = language === 'markdown' ? 'fence' : 'block';
      return { status: 0, code: source, conflict: `a ${part.toUpperCase()} ${kind} and ${options.conflicts[part]}` };
    }
    return { status: 0, code, isClean: code === source };
  }
  const code = format(language, source, layout);
  return { status: 0, code, isClean: code === source };
}

function lintFile(language, source, options, { writes, unsafe }) {
  const { code, diagnostics } = writes
    ? lintAndFix(language, source, { ...options, unsafe })
    : { code: source, diagnostics: lint(language, source, options) };
  return { status: 0, code, findings: diagnostics, isClean: diagnostics.length === 0 };
}

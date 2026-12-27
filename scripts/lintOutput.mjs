export function lintOutput(flags, count) {
  if (flags.format !== undefined && flags.format !== 'json') throw new Error('--format expects json');
  if (flags.format && flags.json) throw new Error('Choose one of --json and --format json');
  const limit = warningLimit(flags);
  let warnings = 0;
  let hasErrors = false;
  const report = reporter(flags, count);
  return {
    add(file, source, findings) {
      const emit = report.forFile(file, source, findings);
      for (const finding of findings) {
        const error = finding.severity === 'error';
        hasErrors ||= error;
        warnings += Number(!error);
        if (error || !flags.quiet) emit(finding);
      }
    },
    finish() {
      report.finish();
      return lintStatus(hasErrors, warnings, limit, flags.quiet);
    },
  };
}

function reporter(flags, count) {
  const diagnostics = [];
  return {
    forFile(file, source, findings) {
      if (flags.json) return (finding) => diagnostics.push({ file, ...finding });
      if (!flags.format) return (finding) => printDiagnostic(file, finding);
      const spans = byteSpans(source, findings);
      return (finding) => diagnostics.push(oxlintDiagnostic(file, finding, spans));
    },
    finish() {
      if (flags.format) console.log(JSON.stringify({ diagnostics, number_of_files: count }));
      else if (flags.json) console.log(JSON.stringify(diagnostics));
    },
  };
}

function byteSpans(source, findings) {
  const positions = findings.flatMap(({ start, end }) => [start, end]);
  const offsets = new Map();
  let line = 1;
  let lineStart = 0;
  let lineByte = 0;
  let index = 0;
  let offset = 0;
  for (const point of positions.toSorted((a, b) => a.line - b.line || a.column - b.column)) {
    if (line < point.line) {
      while (line < point.line) {
        lineStart = source.indexOf('\n', lineStart) + 1;
        line++;
      }
      offset += Buffer.byteLength(source.slice(index, lineStart));
      index = lineStart;
      lineByte = offset;
    }
    const next = lineStart + point.column - 1;
    offset += Buffer.byteLength(source.slice(index, next));
    index = next;
    offsets.set(point, { offset, line, column: offset - lineByte + 1 });
  }
  return offsets;
}

function oxlintDiagnostic(filename, finding, spans) {
  const { message, severity, rule, start, end } = finding;
  const span = spans.get(start);
  const length = spans.get(end).offset - span.offset;
  return {
    filename,
    message,
    severity,
    code: diagnosticCode(rule, finding.code),
    labels: [{ span: { ...span, length } }],
  };
}

function diagnosticCode(rule, code) {
  if (code) return `typescript(${code})`;
  const [plugin, name] = rule.split('/');
  if (name) return `${plugin}(${name})`;
  const common = [
    'bare-except',
    'duplicate-attribute',
    'duplicate-case',
    'duplicate-key',
    'empty-conditional',
    'syntax-error',
    'trailing-whitespace',
    'unreachable-code',
  ];
  return `${common.includes(rule) ? 'ultra-uni' : 'eslint'}(${rule})`;
}

function lintStatus(hasErrors, warnings, limit, quiet) {
  if (warnings <= limit) return hasErrors ? 1 : 0;
  if (quiet) console.error(`Warning limit exceeded (${warnings} > ${limit})`);
  return 1;
}

function warningLimit(flags) {
  const value = flags['max-warnings'];
  if (value === undefined) return flags['deny-warnings'] ? 0 : Infinity;
  if (flags['deny-warnings']) throw new Error('Choose one of --deny-warnings and --max-warnings');
  if (!/^\d+$/u.test(value) || !Number.isSafeInteger(Number(value))) {
    throw new Error('--max-warnings expects a nonnegative integer');
  }
  return Number(value);
}

function printDiagnostic(file, finding) {
  const { line, column } = finding.start;
  console.log(`${file}:${line}:${column} ${finding.severity} ${finding.rule ?? finding.code} ${finding.message}`);
}

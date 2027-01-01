const common = new Set([
  'bare-except',
  'bidirectional-unicode',
  'constant-assertion',
  'duplicate-attribute',
  'duplicate-case',
  'duplicate-key',
  'elided-code',
  'empty-conditional',
  'invisible-tag-characters',
  'mutable-argument-default',
  'no-focused-tests',
  'swallowed-error',
  'syntax-error',
  'trailing-whitespace',
  'undefined-name',
  'unreachable-code',
]);

export function oxlintDiagnostics(filename, source, findings) {
  if (findings.length === 0) return [];
  const spans = byteSpans(source, findings);
  return findings.map(({ message, severity, rule, code, start, end }) => {
    const span = spans.get(start);
    const length = spans.get(end).offset - span.offset;
    return {
      filename,
      message,
      severity,
      code: diagnosticCode(rule, code),
      labels: [{ span: { ...span, length } }],
    };
  });
}

function byteSpans(source, findings) {
  const positions = findings.flatMap(({ start, end }) => [start, end]);
  positions.sort((a, b) => a.line - b.line || a.column - b.column);
  const spans = new Map();
  let line = 1;
  let column = 1;
  let lineByte = 0;
  let index = 0;
  let offset = 0;
  for (const point of positions) {
    while (line !== point.line || column !== point.column) {
      if (index >= source.length) throw new RangeError('Diagnostic position outside source');
      const value = source.codePointAt(index);
      const units = value > 0xff_ff ? 2 : 1;
      index += units;
      offset += utf8Length(value);
      if (value === 10) {
        line++;
        column = 1;
        lineByte = offset;
      } else {
        column += units;
      }
    }
    spans.set(point, { offset, line, column: offset - lineByte + 1 });
  }
  return spans;
}

function utf8Length(value) {
  if (value < 0x80) return 1;
  if (value < 0x8_00) return 2;
  return value <= 0xff_ff ? 3 : 4;
}

function diagnosticCode(rule, code) {
  if (code) return `typescript(${code})`;
  const [plugin, name] = rule.split('/');
  if (name) return `${plugin}(${name})`;
  return `${common.has(rule) ? 'ultra-uni' : 'eslint'}(${rule})`;
}

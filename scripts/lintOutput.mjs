import { oxlintDiagnostics } from '../dist/oxlintDiagnostics.js';

export function lintOutput(flags, count) {
  if (flags.format !== undefined && flags.format !== 'json') throw new Error('--format expects json');
  if (flags.format && flags.json) throw new Error('Choose one of --json and --format json');
  const limit = warningLimit(flags);
  let warnings = 0;
  let hasErrors = false;
  const report = reporter(flags, count);
  return {
    add(file, source, findings) {
      if (flags.allow === 'all') {
        findings = findings.filter(({ rule }) => rule === undefined || rule === 'syntax-error');
      }
      for (const finding of findings) {
        if (finding.severity === 'error') hasErrors = true;
        else warnings++;
      }
      const visible = flags.quiet ? findings.filter((finding) => finding.severity === 'error') : findings;
      report.add(file, source, visible);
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
    add(file, source, visible) {
      if (flags.format) {
        for (const diagnostic of oxlintDiagnostics(file, source, visible)) diagnostics.push(diagnostic);
        return;
      }
      for (const finding of visible) {
        if (flags.json) diagnostics.push({ file, ...finding });
        else printDiagnostic(file, finding);
      }
    },
    finish() {
      if (flags.format) console.log(JSON.stringify({ diagnostics, number_of_files: count }));
      else if (flags.json) console.log(JSON.stringify(diagnostics));
    },
  };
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

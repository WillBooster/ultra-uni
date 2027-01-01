import { describeFindings, locateFindings } from './findings.mjs';

const defaultLimit = 200;

// code-gauge-allow functionCognitiveComplexity -- Two short methods share the collected findings; neither is complex alone.
export function lintOutput(flags) {
  const maxWarnings = flags.maxWarnings ?? (flags.denyWarnings ? 0 : Infinity);
  const errors = [];
  const warnings = [];
  return {
    add(file, source, findings) {
      if (flags.allow === 'all') {
        findings = findings.filter(({ rule }) => rule === undefined || rule === 'syntax-error');
      }
      for (const finding of locateFindings(file, source, findings)) {
        (finding.severity === 'error' ? errors : warnings).push(finding);
      }
    },
    finish() {
      const exceeded = warnings.length > maxWarnings;
      const visible = (flags.quiet ? [errors] : [errors, warnings]).flatMap((group) => group.toSorted(compareFiles));
      const totals = [...count(errors, 'error'), ...count(warnings, 'warning')];
      if (exceeded) totals.push(`over --max-warnings ${maxWarnings}`);
      if (flags.stdinFilepath === undefined) totals.push(...fixableCount(visible));
      if (visible.length > 0 || exceeded) printFindings(visible, flags.limit ?? defaultLimit, totals);
      return errors.length > 0 || exceeded ? 1 : 0;
    },
  };
}

function printFindings(visible, limit, totals) {
  const shown = visible.slice(0, limit);
  for (const [file, lines] of describeFindings(shown)) console.log([file, ...lines].join('\n'));
  const hidden = visible.length - shown.length;
  if (hidden > 0) totals.push(`${hidden} more with --limit ${visible.length}`);
  console.log(totals.join(', '));
}

function fixableCount(findings) {
  const fixable = findings.filter(({ fix }) => fix === 'safe').length;
  return fixable > 0 ? [`${fixable} fixable with --fix`] : [];
}

function compareFiles(a, b) {
  return a.file < b.file ? -1 : a.file > b.file ? 1 : 0;
}

function count({ length }, noun) {
  return length === 0 ? [] : [`${length} ${noun}${length === 1 ? '' : 's'}`];
}

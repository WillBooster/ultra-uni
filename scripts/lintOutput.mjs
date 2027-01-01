import { describeFindings, locateFindings } from './findings.mjs';

const defaultLimit = 200;

// code-gauge-allow functionCognitiveComplexity -- Two short methods share the collected findings; neither is complex alone.
export function lintOutput(flags) {
  const maxWarnings = flags.maxWarnings ?? (flags.denyWarnings ? 0 : Infinity);
  const limit = flags.limit ?? defaultLimit;
  const errors = severityGroup(limit);
  const warnings = severityGroup(flags.quiet ? 0 : limit);
  return {
    add(file, source, findings) {
      if (flags.allow === 'all') {
        findings = findings.filter(({ rule }) => rule === undefined || rule === 'syntax-error');
      }
      errors.add(
        file,
        source,
        findings.filter(({ severity }) => severity === 'error')
      );
      warnings.add(
        file,
        source,
        findings.filter(({ severity }) => severity !== 'error')
      );
    },
    finish() {
      const visible = flags.quiet ? [errors] : [errors, warnings];
      const shown = visible.flatMap((group) => group.first()).slice(0, limit);
      for (const [file, lines] of describeFindings(shown)) console.log([file, ...lines].join('\n'));
      const total = sum(visible, 'total');
      const exceeded = warnings.total > maxWarnings;
      const notes = [
        ...count(errors.total, 'error'),
        ...count(warnings.total, 'warning'),
        ...(exceeded ? [`over --max-warnings ${maxWarnings}`] : []),
        ...nextSteps(total, shown.length, flags.stdinFilepath === undefined ? sum(visible, 'fixable') : 0),
      ];
      if (total > 0 || exceeded) console.log(notes.join(', '));
      return errors.total > 0 || exceeded ? 1 : 0;
    },
  };
}

function nextSteps(total, shown, fixable) {
  return [
    ...(fixable > 0 ? [`${fixable} fixable with --fix`] : []),
    ...(total > shown ? [`${total - shown} more with --limit ${total}`] : []),
  ];
}

/** Count all findings of a severity but keep only the first ones in the order of their files. */
function severityGroup(limit) {
  let kept = [];
  const group = {
    total: 0,
    fixable: 0,
    add(file, source, findings) {
      group.total += findings.length;
      group.fixable += findings.filter(({ fix }) => fix === 'safe').length;
      for (const finding of locateFindings(file, source, findings.slice(0, limit))) kept.push(finding);
      if (kept.length > 2 * limit) kept = group.first();
    },
    first() {
      return kept.toSorted(compareFiles).slice(0, limit);
    },
  };
  return group;
}

function compareFiles(a, b) {
  return a.file < b.file ? -1 : a.file > b.file ? 1 : 0;
}

function sum(groups, field) {
  return groups.reduce((total, group) => total + group[field], 0);
}

function count(number, noun) {
  return number === 0 ? [] : [`${number} ${noun}${number === 1 ? '' : 's'}`];
}

export function createSummarizeFiles(detectMetricLanguage, measureSummary) {
  return function summarizeFiles(files) {
    const summary = createSummary();
    for (const entry of files) {
      if (!Array.isArray(entry) || entry.length !== 2) throw new TypeError('Expected a [path, source] pair');
      const [path, source] = entry;
      if (typeof path !== 'string' || typeof source !== 'string') {
        throw new TypeError('Expected string paths and sources');
      }
      const language = detectMetricLanguage(path);
      if (language) summary.add(path, measureSummary(language, source));
    }
    return summary.totals;
  };
}

export function createSummary() {
  const totals = {
    functionCount: 0,
    cyclomaticComplexity: 0,
    cognitiveComplexity: 0,
    ncss: 0,
    maxNestingDepth: 0,
    directivesIgnored: [],
  };
  return {
    totals,
    add(path, metrics) {
      totals.functionCount += metrics.functionCount;
      totals.cyclomaticComplexity += metrics.cyclomaticComplexity;
      totals.cognitiveComplexity += metrics.cognitiveComplexity;
      totals.ncss += metrics.ncss;
      totals.maxNestingDepth = Math.max(totals.maxNestingDepth, metrics.maxNestingDepth);
      if (metrics.directivesIgnored) totals.directivesIgnored.push(path);
    },
  };
}

export function packageName(target) {
  return '@willbooster/ultra-uni-' + target;
}

export function platform() {
  const base = process.platform + '-' + process.arch;
  if (process.platform === 'win32') return base + '-msvc';
  if (process.platform !== 'linux') return base;
  return base + (process.report.getReport().header.glibcVersionRuntime ? '-gnu' : '-musl');
}

export function nativeEngine(binding) {
  const text = (operation) => (language, source, options) =>
    binding.file(operation, language, source, JSON.stringify(options));
  const file = (operation) => {
    const read = text(operation);
    return (language, source, options) => JSON.parse(read(language, source, options));
  };
  const prepare = (extended) => (language, source) => {
    const [metrics, cloneData] = binding.prepareFile(language, source, extended);
    // Node cannot transfer the external ArrayBuffer owned by the addon to another worker.
    return { metrics: JSON.parse(metrics), cloneData: new Uint32Array(cloneData) };
  };
  const batch = (operation) => (files, options, declarations) => {
    const entries = projectFiles(files, operation === 'formatFiles' || operation === 'verifyFiles');
    return JSON.parse(binding.batch(operation, entries, JSON.stringify(options), JSON.stringify(declarations)));
  };
  const checkProject = batch('checkProject');
  const verifyFiles = batch('verifyFiles');
  return {
    supportedLanguages: binding.supportedLanguages,
    detectLanguage: (name) => binding.detectLanguage(name, false) ?? undefined,
    detectMetricLanguage: (name) => binding.detectLanguage(name, true) ?? undefined,
    syntaxTree: text('syntaxTree'),
    format: text('format'),
    fix: text('fix'),
    measure: file('measure'),
    measureSummary: file('measureSummary'),
    measureDetailed: file('measureDetailed'),
    measureExtended: file('measureExtended'),
    lint: file('lint'),
    lintAndFix: file('lintAndFix'),
    formatWithDiagnostics: file('formatWithDiagnostics'),
    prepareFile: prepare(false),
    prepareExtendedFile: prepare(true),
    findPreparedClones(files, options) {
      const entries = Object.entries(files);
      for (const [name] of entries) checkPath(name);
      return JSON.parse(binding.compare(entries, JSON.stringify(options)));
    },
    findClones: batch('findClones'),
    measureFiles: batch('measureFiles'),
    measureExtendedFiles: batch('measureExtendedFiles'),
    measureGauge: batch('measureGauge'),
    formatFiles: batch('formatFiles'),
    typeCheck: batch('typeCheck'),
    checkProject,
    verifyFiles,
    checkResolved: (files, options, shared, declarations) =>
      (shared ? verifyFiles : checkProject)(files, options, declarations),
  };
}

function projectFiles(files, returnsSource) {
  if (!files || typeof files !== 'object' || Array.isArray(files)) throw new Error('Expected a map of project files');
  return Object.keys(files).map((name) => {
    const source = files[name];
    if (typeof source !== 'string') throw new Error('Expected a string for each project file');
    checkPath(name);
    if (returnsSource && !source.isWellFormed()) throw new Error(name + ': Expected well-formed UTF-16 source');
    return [name, source];
  });
}

function checkPath(name) {
  if (!name.isWellFormed()) throw new Error('Expected a well-formed UTF-16 project path');
}

import { detectLanguage as detect, measureGauge, syntaxTree } from 'ultra-uni';

const extensions = new Map([
  ['javascript', 'js'],
  ['jsx', 'jsx'],
  ['typescript', 'ts'],
  ['tsx', 'tsx'],
  ['python', 'py'],
  ['go', 'go'],
  ['rust', 'rs'],
  ['java', 'java'],
  ['ruby', 'rb'],
  ['c', 'c'],
  ['cpp', 'cpp'],
  ['csharp', 'cs'],
  ['kotlin', 'kt'],
]);
const aliases = new Map([
  ...Array.from(extensions, ([language, extension]) => [extension, language]),
  ['mjs', 'javascript'],
  ['cjs', 'javascript'],
  ['c++', 'cpp'],
  ['cxx', 'cpp'],
  ['c#', 'csharp'],
  ['kts', 'kotlin'],
]);

export function detectLanguage(path) {
  const language = detect(path);
  if (language === 'javascript' && path.toLowerCase().endsWith('.jsx')) return 'jsx';
  return extensions.has(language) ? language : undefined;
}

export function measureCode(code, { language: name, includeSyntaxTree, duplication = {} }) {
  const language = aliases.get(name) ?? name;
  const extension = extensions.get(language);
  if (!extension) throw new Error(`Unsupported language: ${name}`);
  const path = `source.${extension}`;
  const { metrics, clones } = measureGauge(
    { [path]: code },
    {
      minTokens: threshold(duplication.minTokens, 40),
      maxGapTokens: threshold(duplication.maxGapTokens, 30),
      minSimilarity: threshold(duplication.minSimilarityPercent, 70, 100),
    }
  );
  const file = metrics[path];
  let maxCognitiveComplexity = 0;
  const functions = file.functions.map((fn, index) => {
    maxCognitiveComplexity = Math.max(maxCognitiveComplexity, fn.cognitiveComplexity);
    return functionMetrics(fn, file.functionExtras[index]);
  });
  return {
    language,
    ...(file.directivesIgnored && { directivesIgnored: true }),
    bytes: file.bytes,
    lines: file.lines,
    codeLineNumbers: file.codeLineNumbers,
    functions,
    cyclomaticComplexity: file.cyclomaticComplexity,
    cognitiveComplexity: file.cognitiveComplexity,
    maxCognitiveComplexity,
    nestingDepth: file.maxNestingDepth,
    ncssCount: file.ncss,
    duplication: duplicationMetrics(clones, file.codeLineNumbers),
    halstead: file.halstead,
    syntaxTree: includeSyntaxTree ? syntaxTree(language === 'jsx' ? 'javascript' : language, code) : undefined,
  };
}

function threshold(value, fallback, max = 0xff_ff_ff_ff) {
  if (value === undefined || Number.isNaN(value)) return fallback;
  return Number.isFinite(value) && value >= 0 && value <= max ? Math.trunc(value) : value;
}

function functionMetrics(fn, extras) {
  return {
    name: fn.name,
    containerName: fn.containerName,
    nodeType: fn.nodeType,
    startLine: fn.start.line,
    startColumn: fn.start.column - 1,
    endLine: fn.end.line,
    endColumn: fn.end.column - 1,
    cyclomaticComplexity: fn.cyclomaticComplexity,
    cognitiveComplexity: fn.cognitiveComplexity,
    cognitiveBlocks: fn.cognitiveBlocks.map(({ name, start, end, cognitiveComplexity }) => ({
      name,
      startLine: start.line,
      endLine: end.line,
      cognitiveComplexity,
    })),
    nestingDepth: fn.maxNestingDepth,
    ncss: fn.ncss,
    parameterCount: fn.parameterCount,
    halstead: extras.halstead,
    depDegree: extras.depDegree,
  };
}

function duplicationMetrics(groups, codeLines) {
  const code = groups.length > 0 ? new Set(codeLines) : undefined;
  const lines = new Set();
  let maxDuplicateBlockSize = 0;
  let duplicateBlockCount = 0;
  const duplicateBlockGroups = groups.map(({ copies }) => {
    duplicateBlockCount += copies.length - 1;
    return copies.map(({ start, end, lineNumbers: matched, tokens }) => {
      const lineNumbers = matched.filter((line) => code.has(line));
      for (const line of lineNumbers) lines.add(line);
      maxDuplicateBlockSize = Math.max(maxDuplicateBlockSize, tokens);
      return { startLine: start.line, endLine: end.line, lineNumbers, tokenCount: tokens };
    });
  });
  return {
    duplicateBlockCount,
    duplicateBlockGroupCount: groups.length,
    duplicateBlockGroups,
    duplicateLineCount: lines.size,
    duplicateLineNumbers: [...lines].toSorted((a, b) => a - b),
    duplicationRatio: codeLines.length > 0 ? lines.size / codeLines.length : 0,
    maxDuplicateBlockSize,
  };
}

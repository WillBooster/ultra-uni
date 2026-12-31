import type { DetailedFunctionMetrics, Halstead, Metrics } from 'ultra-uni';

export type SupportedLanguage =
  | 'c'
  | 'cpp'
  | 'csharp'
  | 'go'
  | 'java'
  | 'javascript'
  | 'jsx'
  | 'kotlin'
  | 'python'
  | 'ruby'
  | 'rust'
  | 'tsx'
  | 'typescript';

export type LanguageName = SupportedLanguage | (string & {});

export interface MeasureOptions {
  language: LanguageName;
  includeSyntaxTree?: boolean;
  duplication?: {
    minTokens?: number;
    maxGapTokens?: number;
    minSimilarityPercent?: number;
  };
}

export interface FunctionMetrics extends Pick<
  DetailedFunctionMetrics,
  'name' | 'containerName' | 'nodeType' | 'cyclomaticComplexity' | 'cognitiveComplexity' | 'parameterCount' | 'ncss'
> {
  startLine: number;
  startColumn: number;
  endLine: number;
  endColumn: number;
  cognitiveBlocks: { name?: string; startLine: number; endLine: number; cognitiveComplexity: number }[];
  nestingDepth: number;
  halstead: Halstead;
  depDegree: number;
}

export interface CodeMetrics {
  language: SupportedLanguage;
  directivesIgnored?: true;
  bytes: number;
  lines: Metrics['lines'];
  codeLineNumbers: number[];
  functions: FunctionMetrics[];
  cyclomaticComplexity: number;
  cognitiveComplexity: number;
  maxCognitiveComplexity: number;
  nestingDepth: number;
  ncssCount: number;
  duplication: {
    duplicateBlockCount: number;
    duplicateBlockGroupCount: number;
    duplicateBlockGroups: { startLine: number; endLine: number; lineNumbers: number[]; tokenCount: number }[][];
    duplicateLineCount: number;
    duplicateLineNumbers: number[];
    duplicationRatio: number;
    maxDuplicateBlockSize: number;
  };
  halstead: Halstead;
  syntaxTree?: string;
}

export function detectLanguage(path: string): SupportedLanguage | undefined;
export function measureCode(code: string, options: MeasureOptions): CodeMetrics;

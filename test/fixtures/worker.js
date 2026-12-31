import {
  checkProject,
  detectLanguage,
  fix,
  format,
  formatFiles,
  formatWithDiagnostics,
  lint,
  lintAndFix,
  measure,
  measureDetailed,
  measureExtended,
  measureExtendedFiles,
  measureFiles,
  measureSummary,
  oxlintDiagnostics,
  summarizeFiles,
  supportedLanguages,
  syntaxTree,
  typeCheck,
  verifyFiles,
} from '../../dist/workerd.js';

const operations = {
  detectLanguage,
  fix,
  format,
  formatWithDiagnostics,
  lint,
  lintAndFix,
  measure,
  measureDetailed,
  measureExtended,
  measureSummary,
  oxlintDiagnostics,
  syntaxTree,
};

export default {
  async fetch(request) {
    if (request.method === 'GET') return Response.json({ languages: supportedLanguages() });

    const { files, language, operation = 'syntaxTree', options, source } = await request.json();
    try {
      if (operation === 'typeCheck') return Response.json({ result: typeCheck(files, options) });
      if (operation === 'checkProject') return Response.json({ result: checkProject(files, options) });
      if (operation === 'verifyFiles') return Response.json({ result: verifyFiles(files, options) });
      if (operation === 'formatFiles') return Response.json({ result: formatFiles(files, options) });
      if (operation === 'measureExtendedFiles') return Response.json({ result: measureExtendedFiles(files, options) });
      if (operation === 'measureFiles') return Response.json({ result: measureFiles(files, options) });
      if (operation === 'summarizeFiles') return Response.json({ result: summarizeFiles(Object.entries(files)) });
      return Response.json({ result: operations[operation](language, source, options) });
    } catch (error) {
      return Response.json({ error: error.message }, { status: 400 });
    }
  },
};

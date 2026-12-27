import {
  checkProject,
  detectLanguage,
  fix,
  format,
  formatWithDiagnostics,
  lint,
  lintAndFix,
  measure,
  measureDetailed,
  measureSummary,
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
  measureSummary,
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
      return Response.json({ result: operations[operation](language, source, options) });
    } catch (error) {
      return Response.json({ error: error.message }, { status: 400 });
    }
  },
};

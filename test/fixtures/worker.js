import { detectLanguage, fix, format, lint, measure, supportedLanguages, syntaxTree } from '../../dist/workerd.js';

const operations = { detectLanguage, fix, format, lint, measure, syntaxTree };

export default {
  async fetch(request) {
    if (request.method === 'GET') return Response.json({ languages: supportedLanguages() });

    const { language, operation = 'syntaxTree', options, source } = await request.json();
    try {
      return Response.json({ result: operations[operation](language, source, options) });
    } catch (error) {
      return Response.json({ error: error.message }, { status: 400 });
    }
  },
};

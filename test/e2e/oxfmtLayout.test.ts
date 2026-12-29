import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';
import { z } from 'zod';

import { call } from '../helpers/worker';

const languages = new Map([
  ['.js', 'javascript'],
  ['.ts', 'typescript'],
  ['.tsx', 'tsx'],
]);

test.each([
  {
    layout: 'keeps a placeholder with a conditional on its own lines',
    file: 'hono-jsx-components.ts',
    lines: `        \`<template data-hono-target="E:\${index}">\${fallbackResString}</template><script\${
          nonce ? \` nonce="\${nonce}"\` : ''
        }>
`,
  },
  {
    layout: 'breaks a placeholder in an argument',
    file: 'excalidraw-ChatMessage.tsx',
    lines: `                          \`\${
                            import.meta.env.VITE_APP_PLUS_LP
                          }/plus?utm_source=excalidraw&utm_medium=app&utm_content=ttdChatBanner#excalidraw-redirect\`,
`,
  },
  {
    layout: 'breaks a member chain in a placeholder',
    file: 'svelte-process-messages.js',
    lines: `    const codes = \`[\\n\${Object.keys(category)
      .map((code) => \`\\t'\${code}'\`)
      .join(',\\n')}\\n]\`;
`,
  },
  {
    layout: 'has a template child on its own line',
    file: 'eagle-markdown-App.tsx',
    lines: `          <button className="btn btn-sm btn-outline" onClick={() => setFontSize(fontSize === 16 ? 20 : 16)}>
            {\`Font \${fontSize}px\`}
          </button>
`,
  },
  {
    layout: 'lets a string after a colon overflow',
    file: 'react-Environment.ts',
    lines: `            reason: \`Could not parse module type, the configured \\\`moduleTypeProvider\\\` function returned an invalid module description\`,
`,
  },
  {
    layout: 'lets a template after an operator overflow',
    file: 'babylon-nodeMaterialBlock.ts',
    lines: `            state._vertexState.compilationString += \`\${prefix}\${'v_' + connectedPoint.declarationVariableName} = \${connectedPoint.associatedVariableName};\\n\`;
`,
  },
  {
    layout: 'indents continued operands',
    file: 'konva-Canvas.ts',
    lines: `            err.message +
            ' For more info read https://konvajs.org/docs/posts/Tainted_Canvas.html.'
`,
  },
  {
    layout: 'indents continued operands in arguments',
    file: 'craft-ghPages.ts',
    lines: `              'Another push replaced these docs, so they are not live.'
`,
  },
  {
    layout: 'keeps an operand beside a closing parenthesis',
    file: 'tauri-dialog.ts',
    lines: `    })) === okLabel
`,
  },
  {
    layout: 'hugs a callback before a number',
    file: 'mantine-axe.tsx',
    lines: `  it('has no accessibility violations', async () => {
    for (const element of elements) {
      const { container } = await renderWithAct(element);
      const result = await Axe(container, config);
      expect(result).toHaveNoViolations();
    }
  }, 30000);
`,
  },
  {
    layout: 'breaks all arguments around a callback before a call',
    file: 'rxjs-buffer-time.ts',
    lines: `        creationTimer = globalThis.setInterval(
          () => {
            if (subscriber.active) {
              openContext();
            }
          },
          Math.max(0, creationInterval)
        );
`,
  },
  {
    layout: 'breaks all arguments around a callback before a template',
    file: 'cordis-reflect.ts',
    lines: `      () => {
        if (name in this.props) {
          throw new Error(\`property "\${name}" is already declared as \${this.props[name].type}\`);
        }
        this.props[name] = { type: 'accessor', ...options };
        return () => delete this.props[name];
      },
      \`ctx.accessor(\${JSON.stringify(name)})\`
`,
  },
  {
    layout: 'breaks all arguments with several callbacks',
    file: 'mermaid-d3-sankey.ts',
    lines: `    (node, x) => (node.depth = x),
    (node) => node.sourceLinks.map((l) => l.target)
`,
  },
  {
    layout: 'breaks a chain with several computed arguments',
    file: 'node10-util.js',
    lines: `  debugEnv = debugEnv
    .replace(/[|\\\\{}()[\\]^$+?.]/g, '\\\\$&')
    .replace(/\\*/g, '.*')
    .replace(/,/g, '$|^')
    .toUpperCase();
`,
  },
  {
    layout: 'breaks a chain with a function in it',
    file: 'undici-client-errors.js',
    lines: `  client
    .pipeline({ path: '/', method: 'GET', signal: {} }, () => {})
    .on('error', (err) => {
      p.strictEqual(ticked, true);
      p.ok(err instanceof errors.InvalidArgumentError);
    });
`,
  },
  {
    layout: 'has parentheses around a returned chain with comments',
    file: 'quill-clipboard.ts',
    lines: `      urlList
        .split(/\\r?\\n/)
        // Ignore all comments
        .filter((url) => url[0] !== '#')
        .join('\\n')
`,
  },
  {
    layout: 'indents an awaited call in parentheses',
    file: 'playwright-dependencies.ts',
    lines: `  const executablersOrLibraries = (
    await Promise.all(
      filePaths.map(async (filePath) => {
`,
  },
  {
    layout: 'has parentheses around type assertions in a conditional',
    file: 'hono-context.ts',
    lines: `        ? (new Response(text) as ReturnType<TextRespond>)
        : (this.#newResponse(text, arg, setDefaultContentType(TEXT_PLAIN, headers)) as ReturnType<TextRespond>);
`,
  },
  {
    layout: 'has parentheses around an assignment in a condition',
    file: 'd3-array-sum.js',
    lines: `      if ((value = +value)) {
`,
  },
  {
    layout: 'has parentheses around a returned assignment',
    file: 'codemirror5-methods.js',
    lines: `    return (lineObj = getLine(doc, l));
`,
  },
  {
    layout: 'has parentheses around a chained assignment',
    file: 'cordis-events.ts',
    lines: `    const hooks = (this._hooks[name] ||= []);
`,
  },
  {
    layout: 'has parentheses around a delegated value in a spread',
    file: 'trpc-og-cards.ts',
    lines: `    [...(yield* rendererFiles()), ...cloudModules.map((file) => path.join(www, file))]
`,
  },
  {
    layout: 'has parentheses around an asserted element',
    file: 'mantine-filter-tree-data-test.tsx',
    lines: `    const node: TreeNodeData = { label: (<span>icon</span>) as React.ReactNode, value: 'my-node' };
`,
  },
  {
    layout: 'keeps parameters on a line before an object return type',
    file: 'babylon-webgpuCacheSampler.ts',
    lines: `  private static _GetSamplerWrappingDescriptor(sampler: TextureSampler): {
`,
  },
  {
    layout: 'keeps an object parameter with its type on a line',
    file: 'lexical-ImageComponent.tsx',
    lines: `function ReturnFocusOnUnmount({ containerRef }: { containerRef: React.RefObject<HTMLDivElement | null> }) {
`,
  },
  {
    layout: 'keeps an object parameter before its broken default value',
    file: 'shadcn-ui-get-package-manager.ts',
    lines: `  { withFallback }: { withFallback?: boolean } = {
`,
  },
  {
    layout: 'has a parameter that declares a field on its own lines',
    file: 'trpc-requestManager.ts',
    lines: `  constructor(
    private readonly opts: {
      /**
       * Called when a deletion leaves no outgoing or pending request.
       */
      onIdle: () => void;
    }
  ) {}
`,
  },
  {
    layout: 'has parentheses around a sequence that is a statement',
    file: 'playwright-react-17.production.min.js',
    lines: `        ((m = null), (g = e), (H = !1));
`,
  },
  {
    layout: 'has the parameters of curried arrow functions on their own lines',
    file: 'hono-intrinsic-components.ts',
    lines: `) => HtmlEscapedCallback =
  (tagName, tag, props, precedence) =>
  ({ buffer, context }): undefined => {
    if (!buffer) {
      return;
`,
  },
  {
    layout: 'breaks a nested conditional without parentheses',
    file: 'hono-helper-html.ts',
    lines: `    ? 'callbacks' in buffer
      ? raw(resolveCallbackSync(raw(buffer[0], buffer.callbacks)))
      : raw(buffer[0])
`,
  },
  {
    layout: 'has a conditional type beside the equal sign',
    file: 'valtio-vanilla.ts',
    lines: `export type Snapshot<T> = T extends { $$valtioSnapshot: infer S }
  ? S
  : T extends SnapshotIgnore
    ? T
    : T extends object
      ? { readonly [K in keyof T]: Snapshot<T[K]> }
      : T;
`,
  },
  {
    layout: 'breaks a nested conditional type without parentheses',
    file: 'mantine-styles-api.types.ts',
    lines: `export type Attributes<Payload extends FactoryPayload> = Payload['stylesNames'] extends string
  ? Payload['compound'] extends true
    ? never
    : { [K in Payload['stylesNames']]?: Record<string, any> }
  : never;
`,
  },
  {
    layout: 'indents a union in a conditional type',
    file: 'mantine-styles-api.types.ts',
    lines: `    ?
        | StylesRecord<Payload['stylesNames'], DataType>
        | ((
            theme: MantineTheme,
            props: Payload['props'],
            ctx: Payload['ctx']
          ) => StylesRecord<Payload['stylesNames'], DataType>)
`,
  },
  {
    layout: 'has each member of a union with an object on its own line',
    file: 'drizzle-session.ts',
    lines: `    queryMetadata:
      | {
          type: 'select' | 'update' | 'delete' | 'insert';
          tables: string[];
        }
      | undefined,
`,
  },
  {
    layout: 'hugs an object in the union of a type argument',
    file: 'hono-jsx-streaming.ts',
    lines: `export const StreamingContext: JSXContext<{ scriptNonce: string } | null> = createContext<{
  scriptNonce: string;
} | null>(null);
`,
  },
  {
    layout: 'breaks a mapped key inside its brackets',
    file: 'better-auth-type.ts',
    lines: `        [
          key in Key as Field[key]['required'] extends false
            ? never
            : Field[key]['defaultValue'] extends string | number | boolean | Date
              ? never
              : Field[key]['input'] extends false
                ? never
                : key
        ]: InferDBFieldInput<Field[key]>;
`,
  },
  {
    layout: 'has a class after its broken type parameters',
    file: 'anthropic-sdk-error.ts',
    lines: `> extends AnthropicError {
`,
  },
  {
    layout: 'hugs the arguments of a called superclass',
    file: 't3code-ProviderCommitBatch.ts',
    lines: `export class CommitBatchError extends Schema.TaggedError<CommitBatchError>()('CommitBatchError', {
  cause: Schema.Defect(),
}) {}
`,
  },
  {
    layout: 'has the brace of an interface beside its last base',
    file: 'typescript-moduleNameResolver.ts',
    lines: `    PackageJsonInfoCache {
`,
  },
  {
    layout: 'keeps a decorator beside its member',
    file: 'jchat-image-viewer.component.ts',
    lines: `  @HostListener('window:resize', ['$event']) private onResize(event) {
`,
  },
  {
    layout: 'keeps an empty block open after another block',
    file: 'catchthecat-game.ts',
    lines: `    } finally {
    }
`,
  },
  {
    layout: 'breaks a block that only has a comment',
    file: 'core-js-replace-all.js',
    lines: `          } catch (error) {
            /* non-RegExp or Proxy without internal slot */
          }
`,
  },
  {
    layout: 'has an element in an attribute on its own lines',
    file: 'material-ui-Team.tsx',
    lines: `            title={
              <Typography variant="h2" id="muiers">
                Meet the <GradientText>MUIers</GradientText>
              </Typography>
            }
`,
  },
  {
    layout: 'keeps undefined beside the colon in an attribute',
    file: 'mantine-EmojiPickerSearch.tsx',
    lines: `            ) : undefined
`,
  },
  {
    layout: 'has parentheses around a mapped element after a comment',
    file: 'trpc-supported-by.tsx',
    lines: `          {partners.map((partner) => (
            // As tall as the "more" link, which a slow device can paint the
            // logos without: their line doesn't move when it's parsed.
            <a
`,
  },
  {
    layout: 'drops trailing zeros of numbers',
    file: 'katex-fontMetrics.ts',
    lines: `  slant: [0.25, 0.25, 0.25], // sigma1
  space: [0.0, 0.0, 0.0], // sigma2
  stretch: [0.0, 0.0, 0.0], // sigma3
  shrink: [0.0, 0.0, 0.0], // sigma4
`,
  },
  {
    layout: 'has parentheses around a queried owner',
    file: 'playwright-installSkills.ts',
    lines: `export type SkillName = (typeof allSkills)[number];
`,
  },
  {
    layout: 'has no parentheses around an asserted intersection',
    file: 'playwright-browserServerImpl.ts',
    lines: `    const browserServer = new EventEmitter() as BrowserServer & EventEmitter;
`,
  },
  {
    layout: 'keeps a parameter on a line before a long object in a result',
    file: 'playwright-config-utils.ts',
    lines: `export async function parseTraceRaw(file: string): Promise<{
`,
  },
  {
    layout: 'keeps a parameter on a line before a long object result of a function type',
    file: 'docusaurus-mdx-loader-options.ts',
    lines: `  createAssets?: (metadata: { filePath: string; frontMatter: { [key: string]: unknown } }) => {
    [key: string]: unknown;
  };
`,
  },
  {
    layout: 'sorts the flags of regular expressions',
    file: 'playwright-stringUtils.ts',
    lines: `  return s.replace(/[&<]/gu, (char) => (escaped as any)[char]);
`,
  },
  {
    layout: 'keeps escapes where the quotes stay',
    file: 'playwright-page-strict-spec.ts',
    lines: `  expect(error.message).toContain('<div class=\\"foo bar:0');
`,
  },
  {
    layout: 'has a comment on its own line above a controlled statement',
    file: 'playwright-socksProxy.ts',
    lines: `    if (code >= 48 && code <= 57)
      // 0..9
      return value + code;
`,
  },
  {
    layout: 'has a comment after the last statement of a case beside the case',
    file: 'eslint-no-unreachable-loop.js',
    lines: `        return node === parent.left;

      // no default
`,
  },
  {
    layout: 'has no trailing comma in a pattern with holes',
    file: 'eslint-update-rule-type-headers.js',
    lines: `  for (const [, { tsDocStart: insertStart, typeEnd: insertEnd }] of textPositionsMap) {
`,
  },
  {
    layout: 'drops the quotes of names with letters beyond ASCII',
    file: 'katex-fontMetrics.ts',
    lines: `  Å: 'A',
  Ð: 'D',
`,
  },
  {
    layout: 'keeps the blank line before a leading semicolon',
    file: 'vitest-transformHead.ts',
    lines: `  const home = pageData.relativePath === 'index.md';

  (home ? preconnectHomeLinks : preconnectLinks).forEach((link) => {
`,
  },
  {
    layout: 'fills the lines around inline tags',
    file: 'scira-page.tsx',
    lines: `                  The phrase <span className="font-semibold">{toolInvocation.args.text}</span> translates from{' '}
                  <span className="font-semibold">{result.detectedLanguage}</span> to{' '}
                  <span className="font-semibold">{toolInvocation.args.to}</span> as{' '}
                  <span className="font-semibold">{result.translatedText}</span> in{' '}
`,
  },
  {
    layout: 'keeps the blank line before a comment that precedes `else`',
    file: 'vscode-markdownRenderer.ts',
    lines: `      }

      // Contains the start of link text, and no following tokens contain the link target
      else if (lastLine.match(/(^|\\s)\\[\\w*[^\\]]*$/)) {
`,
  },
  {
    layout: 'leaves a comment beside the statement before `else`',
    file: 'typescript-moduleNameResolver.ts',
    lines: `      if (ownOptions) ownMap = getOrCreateMap(newOptions, /*create*/ true); // set new map for new options as ownMap
      else redirectsMap.set(newOptions, ownMap); // Use existing map if oldOptions = undefined
`,
  },
  {
    layout: 'puts the function type that an arrow function returns in parentheses',
    file: 'effect-modals.ts',
    lines: `export const hold = (element: Element): (() => void) => {
`,
  },
  {
    layout: 'leaves out the parentheses around a conditional type after `as`',
    file: 'drizzle-sql.ts',
    lines: `      query: query as TExisting extends true ? undefined : SQL,
`,
  },
])('$layout as oxfmt does: $file', async ({ file, lines }) => {
  expect(await format(file, 'oxfmt')).toContain(lines);
});

test('keeps the blank line before a leading semicolon in the default profile', async () => {
  expect(await format('vitest-transformHead.ts', 'default')).toContain(`"index.md";

  (home`);
});

async function format(file: string, profile: string): Promise<string> {
  const source = readFileSync(path.join(import.meta.dirname, '../fixtures/oss', file), 'utf8');
  const { body } = await call('format', languages.get(path.extname(file)) ?? '', source, { profile });
  return z.object({ result: z.string() }).parse(body).result;
}

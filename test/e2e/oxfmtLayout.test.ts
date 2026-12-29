import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';
import { z } from 'zod';

import { call } from '../helpers/worker';

const languages = new Map([
  ['.js', 'javascript'],
  ['.jsx', 'javascript'],
  ['.ts', 'typescript'],
  ['.tsx', 'tsx'],
]);

test.each([
  {
    layout: 'keeps a protected right operand beside its logical operator',
    file: 'interviewprep-branding.tsx',
    lines: `                {logoUrl && (
                  <img src={logoUrl} alt="Logo" className="h-8 w-8 object-contain" /> // eslint-disable-line @next/next/no-img-element
                )}
`,
  },
  {
    layout: 'wraps an interface before a qualified base type',
    file: 'azure-sdk-features-models.ts',
    lines: `export interface SubscriptionFeatureRegistrationsListAllBySubscriptionOptionalParams
  extends coreClient.OperationOptions {}
`,
  },
  {
    layout: 'preserves the line of a comment naming a skipped element',
    file: 'playwright-page-basic.spec.ts',
    lines: `  const [
    part1,
    /* part2 */,
    part3,
`,
  },
  {
    layout: 'breaks a named import beside a default import before the attribute',
    file: 'openui5-generate.ts',
    lines: `import vscodeHtmlData, {
  ValueSetValue,
} from '@vscode/web-custom-data/data/browsers.html-data.json' with { type: 'json' };
`,
  },
  {
    layout: 'separates a template tag from the language comment',
    file: 'storybook-outlineCSS.ts',
    lines: `  return dedent /* css */ \`
`,
  },
  {
    layout: 'keeps negated logical conditions with comments beside the statement',
    file: 'excalidraw-interactiveScene.ts',
    lines: `        if (!(
          // Elbow arrow elements cannot be selected when bound on either end
          isSingleLinearElementSelected &&
          isElbowArrow(element) &&
          (element.startBinding || element.endBinding)
        )) {
`,
  },
  {
    layout: 'wraps arguments before splitting a final callback pattern',
    file: 'playwright-screenshot.spec.ts',
    lines: `  browserTest(
    'SS-094 page screenshot should capture css transform with device pixels',
    async function ({ browser, browserName }) {
`,
  },
  {
    layout: 'keeps an indexed result with the last call in an assigned chain',
    file: 'openui5-NotificationListGroup.qunit.js',
    lines: `      sInvisibleACCTextRendered = this.notificationListGroup
        .getDomRef()
        .getElementsByClassName('sapUiInvisibleText')[3].innerText;
`,
  },
  {
    layout: 'keeps the arrow body beside its parameters across a line directive',
    file: 'compatible-comment.tsx',
    lines: `        {actions.map((action, index) => (
          <li key={\`action-\${index}\`}>{action}</li> // eslint-disable-line react/no-array-index-key
        ))}
`,
  },
  {
    layout: 'keeps an empty block on one line directly inside a function body',
    file: 'nodered-filesystem-index_spec.js',
    lines: `          getUserSettings: () => {
            {}
          },
`,
  },
  {
    layout: 'keeps a block comment that labels an else branch on its line',
    file: 'protobufjs-descriptor.js',
    lines: `    /* Types */ else if (this._nestedArray[i] instanceof Type)
      descriptor.nestedType.push(this._nestedArray[i].toDescriptor(edition));
`,
  },
  {
    layout: 'keeps a chain with a comment before its call beside the assignment operator',
    file: 'jquery-testinit.js',
    lines: `  excludedModulesPart = jQuery.fn.jquery

    // Take the flags out of the version string.
    // Example: "-deprecated,-deprecated/ajax-event-alias,-deprecated/event"
    .split(' ')[1];
`,
  },
  {
    layout: 'keeps the final operand comment inside the returned expression',
    file: 'jqueryui-droppable.js',
    lines: `              (x1 < l && x2 > r)) // Surrounded horizontally
          );
`,
  },
  {
    layout: 'keeps a mapped type key comment inside the brackets',
    file: 'novu-primitives.ts',
    lines: `        : k /* otherwise keep the key as-is */
  ]: Inp[k];
`,
  },
  {
    layout: 'keeps parentheses on the right of for-of across formatting passes',
    file: 'codemirror-domobserver.ts',
    lines: `      for (let dom of (this.scrollTargets = changed)) dom.addEventListener('scroll', this.onScroll);
`,
  },
  {
    layout: 'keeps an unbraced for body with several declarators together when it fits',
    file: 'google-prettify.js',
    lines: `      for (var d = void 0, f = a.firstChild; f; f = f.nextSibling)
        var c = f.nodeType, d = 1 === c ? (d ? a : f) : 3 === c ? (W.test(f.nodeValue) ? a : d) : d;
`,
  },
  {
    layout: 'keeps a returned sequence together when it fits between broken parentheses',
    file: 'marko-dom.js',
    lines: `    return (
      _attr_details_or_dialog_open(scope, nodeAccessor, nextAttrs.open, nextAttrs.openChange), /^open(?:Change)?$/
    );
`,
  },
  {
    layout: 'formats the body after a signature protected by a line directive',
    file: 'keplergl-gpu-utils.ts',
    lines: `    useBandStatistics,
  } = props;
`,
  },
  {
    layout: 'breaks a call before a callback following a spread when another argument has a comment',
    file: 'webpack-ModuleGraph.js',
    lines: `        return memCache.provide(
          /** @type {Dependency} */ (dependency),
          this._cacheStage,
          ...keys,
          () => fn(this, dependency, ...keys)
        );
`,
  },
  {
    layout: 'keeps a value beside the closing bracket of a multiline type assertion',
    file: 'nx-cypress-component-configuration.ts',
    lines: `    typeof import('@nx/cypress/internal')
  >require('@nx/cypress/internal');
`,
  },
  {
    layout: 'prints a trailing comma when a pattern with holes breaks after its last binding',
    file: 'nx-run-migration-process.js',
    lines: `    commitPrefix,
  ] = process.argv;
`,
  },
  {
    layout: 'keeps a short method chain with a cast inside an indexed argument on one line',
    file: 'webpack-CssIcssExportDependency.js',
    lines: `  const keywords = getCssData().getCssModulesKeywords().get(/** @type {string[]} */ (entry.value)[3]);
`,
  },
  {
    layout: 'keeps an initializer comment before the semicolon in a for loop',
    file: 'tailwindcss-css-parser.ts',
    lines: `  for (let i = 5 /* '@page'.length */; i < buffer.length; i++) {
`,
  },
  {
    layout: 'keeps the indentation of an immediately invoked function after a JSDoc typedef',
    file: 'vscode-webview-main.js',
    lines: ` * }} WebviewHost
 */

(function () {
  'use strict';
`,
  },
  {
    layout: 'breaks after a long field decorator before expanding its arguments',
    file: 'unraid-config.entity.ts',
    lines: `  @Field(() => String, { nullable: true, description: 'Cumulative CPU time consumed, in nanoseconds' })
  cpuUsageNs?: string;
`,
  },
  {
    layout: 'uses the display width of short regular expressions in a call chain',
    file: 'wekan-titleDueDate.js',
    lines: `  return String(text).replace(/[\u00A0\u202F\u2009]/g, ' ').replace(/[\u200E\u200F]/g, '').replace(/[’ʼ]/g, "'");
`,
  },
  {
    layout: 'keeps comments above nullable union operands',
    file: 'melonjs-animation.ts',
    lines: `  arg?:
    | AnimationOptionsInput
    // \`null\` is passed by the internal animation-chain call
    // (\`setCurrentAnimation(next, null, true)\`), so it must be accepted.
    | null
`,
  },
  {
    layout: 'keeps blank lines before comments that group export specifiers',
    file: 'sortable-entry-core.js',
    lines: `  Sortable,

  // Default
  AutoScroll,
  OnSpill,

  // Extra
`,
  },
  {
    layout: 'fits several numbers on a line when the last has a block comment',
    file: 'fabric-mergeClipPaths.spec.ts',
    lines: `      0.5877852522924731, 0.2696723314583158, -0.41255083562929973,
`,
  },
  {
    layout: 'keeps a comment in a chain of arrow functions aligned with the next parameter',
    file: 'webchat-autoInversion.ts',
    lines: `  // @ts-expect-error
  (upsertingNodeMap: Map<Identifier, SlantNode>) => {
    const state = getState();
`,
  },
  {
    layout: 'keeps the first call in a comma sequence at statement indentation',
    file: 'appsmith-ThemingPopup.tsx',
    lines: `    (updateGlobals({
      [key]: value,
    }),
`,
  },
  {
    layout: 'keeps the last operand comment inside a negated expression',
    file: 'cesium-isCI.js',
    lines: `  env.CI // GitHub CI
);
`,
  },
  {
    layout: 'joins export specifiers separated by blank lines',
    file: 'tinymce-UiControls.ts',
    lines: `export { setValue, setValueOn, getValue, sSetValueOn, sSetValue, cSetValue, cGetValue };
`,
  },
  {
    layout: 'ignores the width of a trailing line comment before else',
    file: 'ace-hash_handler.js',
    lines: `      if ((!hashId || hashId == 4) && keyString.length == 1) data.$keyChain = data.$keyChain.slice(0, -key.length - 1); // wait for input
`,
  },
  {
    layout: 'keeps a curried callback body inside the function with the typed parameter',
    file: 'insomnia-update-ruleset.tsx',
    lines: `    }) => {
      return submit(JSON.stringify({ rulesetContent }), {
`,
  },
  {
    layout: 'keeps a qualified type name together in an assertion',
    file: 'strapi-components.ts',
    lines: `      const dynamiczoneValues = data[
        attributeName as keyof TData
      ] as Modules.EntityService.Params.Attribute.GetValue<Schema.Attribute.DynamicZone>;
`,
  },
  {
    layout: 'wraps a broken union in parentheses within a multi-element tuple',
    file: 'strapi-index.ts',
    lines: `      (
        | Params.Populate.Fragment<Schema.Attribute.MorphTargets<Schema.AttributeByName<TContentTypeUID, TField>>>
        | Params.Populate.NestedParams<UID.Schema>
      ),
`,
  },
  {
    layout: 'keeps a multiline block comment before the next branch',
    file: 'babylon-renderTargetWrapper.ts',
    lines: `            } /*else if (texture.isCubeArray) {
                            targetTypes.push(Constants.TEXTURE_CUBE_MAP_ARRAY);
                            layerCounts.push(texture.depth);
                        }*/ else if (texture.is3D) {
`,
  },
  {
    layout: 'prints a single pair of parentheses around a type assertion in a condition',
    file: 'vscode-requestLoggerImpl.ts',
    lines: `    result.push(\`isModelLab       : \${(requestMetadata as { type: string; isModelLab?: boolean }) ? 'yes' : 'no'}\`);
`,
  },
  {
    layout: 'keeps line breaks in the receiver type of a function type',
    file: 'tiptap-Extendable.ts',
    lines: `  addStorage?: (this: {
    name: string;
    options: Options;
    parent: ParentConfig<Config>['addStorage'];
  }) => Storage;
`,
  },
  {
    layout: 'keeps a blank line between members of a destructured parameter',
    file: 'payload-findConverterForNode.ts',
    lines: `>({
  converters,

  node,
}: {
`,
  },
  {
    layout: 'keeps the arguments of a tag together before a multiline template',
    file: 'mattermost-themes-body.jsx',
    lines: `\${breakpoint('md', 'lg')\`
`,
  },
  {
    layout: 'keeps a trailing block comment outside nested parentheses',
    file: 'vscode-structure.ts',
    lines: `                    !source.substring(endIndex, nextSibling.startIndex).includes('\\n'))) /* on the same line */
`,
  },
  {
    layout: 'uses the stable parameter layout when an object breaks a return union',
    file: 'vscode-store.ts',
    lines: `export function readActiveRecord(
  value: unknown
):
  | { readonly version: string; readonly primaryPath: string; readonly manifestPath: string; readonly capiId?: string }
  | undefined {
`,
  },
  {
    layout: 'keeps a chain together when an object wraps inside a conditional result',
    file: 'vscode-chatModel.test.ts',
    lines: `            return restored.getRequests()[0].response!.response.value.map((part) =>
              part.kind === 'textEditGroup' || part.kind === 'notebookEditGroup'
                ? {
`,
  },
  {
    layout: 'keeps the line breaks inside a mapped parameter type',
    file: 'angular-form_group.ts',
    lines: `function validateFormGroupControls<TControl>(controls: {
  [K in keyof TControl]: AbstractControl<any, any>;
}) {
`,
  },
  {
    layout: 'keeps a line break after an explicit space before a single character',
    file: 'backstage-TitleFieldTemplate.tsx',
    lines: `            {' '}
            *
`,
  },
  {
    layout: 'breaks a chain ending in two adjacent object arguments',
    file: 'backstage-BitbucketCloudEntityProvider.ts',
    lines: `    const pages = this.client
      .withSignal(signal)
      .searchWorkspaceCode(
`,
  },
  {
    layout: 'keeps a line comment after the logical operator before a JSX callback',
    file: 'cal-diy-AvailableTimeSlots.tsx',
    lines: `        {isLoading && // Shows exact amount of days as skeleton.
          Array.from({ length: 1 + (extraDays ?? 0) }).map((_, i) => <AvailableTimesSkeleton key={i} />)}
`,
  },
  {
    layout: 'keeps class overload parameters beside the closing type bracket',
    file: 'tanstack-query-queryClient.ts',
    lines: `  >(options: EnsureQueryDataOptions<TQueryFnData, TError, TData, TQueryKey>): Promise<TData>;
`,
  },
  {
    layout: 'puts both object arguments on separate lines when the first is a JSDoc cast',
    file: 'svelte-legacy-server.js',
    lines: `    const munged = Object.defineProperties(
      /** @type {LegacyRenderResult & PromiseLike<LegacyRenderResult>} */ ({}),
      {
`,
  },
  {
    layout: 'indents a conditional inside a JSDoc cast',
    file: 'svelte-operations.js',
    lines: `    return /** @type {T extends keyof HTMLElementTagNameMap ? HTMLElementTagNameMap[T] : Element} */ (
      is ? document.createElement(tag, { is }) : document.createElement(tag)
    );
`,
  },
  {
    layout: 'indents a nullish coalescing expression inside a JSDoc cast',
    file: 'svelte-AssignmentExpression.js',
    lines: `  const expression = /** @type {Expression} */ (
    visit_assignment_expression(node, context, build_assignment) ?? context.next()
  );
`,
  },
  {
    layout: 'formats a statement while preserving separated fractional zeros',
    file: 'number-money-toClean.spec.ts',
    lines: `    const value = 1.000_000_000_000_00;
`,
  },
  {
    layout: 'keeps an inline language marker beside a multiline template',
    file: 'fluentui-switch.spec.ts',
    lines: `    await fastPage.setTemplate(/* html */ \`
      <form>
        <\${tagName} required></\${tagName}>
      </form>
    \`);
`,
  },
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
    lines: `
            err.message +
            ' For more info read https://konvajs.org/docs/posts/Tainted_Canvas.html.'
`,
  },
  {
    layout: 'indents continued operands in arguments',
    file: 'craft-ghPages.ts',
    lines: `
              'Another push replaced these docs, so they are not live.'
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
    lines: `    return (
      urlList
        .split(/\\r?\\n/)
        // Ignore all comments
        .filter((url) => url[0] !== '#')
        .join('\\n')
    );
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
    layout: 'keeps a trailing JSX space on the line of the last word',
    file: 'react-spring-HomeBlockSSR.tsx',
    lines: `          you.{' '}
        </p>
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
  {
    layout: 'leaves a comment beside the first result of a conditional',
    file: 'angularjs-Angular.js',
    lines: `    ? window.jQuery // use jQuery (if present)
    : !jqName
      ? undefined // use jqLite
      : window[jqName]; // use jQuery specified by \`ngJq\`
`,
  },
  {
    layout: 'leaves a comment beside `default:`',
    file: 'node10-util.js',
    lines: `          default: // any other character is not a correct placeholder
            continue;
`,
  },
  {
    layout: 'leaves a comment beside an empty `default:` at the end',
    file: 'vscode-mainThreadTunnelService.ts',
    lines: `          default: // Do nothing, the defaults for these settings should be used.
        }
`,
  },
  {
    layout: 'leaves comments in the holes of an array',
    file: 'playwright-installation-registry.ts',
    lines: `      let [/* empty */, userSuppliedPackageName, /* empty */, userSuppliedTarName] = url.pathname.split('/');
`,
  },
  {
    layout: 'puts a comment before a semicolon behind it',
    file: 'vscode-shellEnv.ts',
    lines: `          timeoutValue = clamp(configuredTimeoutValue, 1, 120) * 1000; /* convert from seconds */
`,
  },
  {
    layout: 'puts a comment at the end of parentheses behind them',
    file: 'vscode-textModelResolverService.ts',
    lines: `    | (ResourceModelCollection & ReferenceCollection<Promise<IResolvedTextEditorModel>>) /* TS Fail */
    | undefined = undefined;
`,
  },
  {
    layout: 'puts a comment behind a comma before it',
    file: 'nuxt-renderer-app.ts',
    lines: `    nuxt: undefined! /* NuxtApp */,
`,
  },
  {
    layout: 'starts the lines of a chain after a comment',
    file: 'vscode-standaloneQuickInputService.ts',
    lines: `    return (this.activeService as unknown as QuickInputController) /* TS fail */
      .pick(picks, options, token);
`,
  },
  {
    layout: 'gives the parameter of a decorator with a line of its own a line',
    file: 'nest-photo.service.ts',
    lines: `  constructor(
    @InjectRepository(Photo)
    private readonly photoRepository: MongoRepository<Photo>
  ) {}
`,
  },
  {
    layout: 'breaks the parameters of a signature with its type parameters',
    file: 'typescript-es5.d.ts',
    lines: `    U extends string | bigint | number | boolean | symbol,
  >(
    o: T
  ): Readonly<T>;
`,
  },
  {
    layout: 'indents a union after `extends`',
    file: 'definitely-typed-react-index.d.ts',
    lines: `    type LibraryManagedAttributes<C, P> = C extends
      | React.MemoExoticComponent<infer T>
      | React.LazyExoticComponent<infer T>
`,
  },
  {
    layout: 'starts a union beside the `?` of a conditional type',
    file: 'mantine-styles-api.types.ts',
    lines: `    ? | StylesRecord<Payload['stylesNames'], DataType>
      | ((
          theme: MantineTheme,
`,
  },
  {
    layout: 'leaves out the parentheses around a function type after `extends`',
    file: 'typescript-es5.d.ts',
    lines: 'F extends (value: infer V, ...args: infer _) => any',
  },
  {
    layout: 'leaves out the parentheses around an intersection in a tuple',
    file: 'drizzle-libsql-node.ts',
    lines: `        DrizzleConfig<TSchema> &
          (
`,
  },
  {
    layout: 'puts a conditional type in a constraint in parentheses',
    file: 'elysia-context.ts',
    lines: `          T extends (Code extends keyof Route['response']
            ? Route['response'][Code]
            : Code extends keyof StatusMap
              ? // @ts-ignore StatusMap[Code] always valid because Code generic check
                Route['response'][StatusMap[Code]]
`,
  },
  {
    layout: 'breaks before the constraint of an inferred type',
    file: 'supabase-js-rpc.ts',
    lines: `type FindMatchingFunctionByArgs<FnUnion, Args extends GenericFunction['Args']> = FnUnion extends infer Fn extends
  GenericFunction
`,
  },
  {
    layout: 'breaks the type parameters of an alias before its union',
    file: 'effect-AtomHttpApi.ts',
    lines: `type ErrorByMode<
  Error extends Schema.Constraint,
  Middleware,
  ResponseMode extends HttpApiEndpoint.ClientResponseMode,
> =
  | HttpApiMiddleware.Error<Middleware>
  | HttpApiMiddleware.ClientError<Middleware>
  | ([ResponseMode] extends ['response-only'] ? never : Error['Type']);
`,
  },
  {
    layout: 'prints `declare` before the other modifiers',
    file: 'vscode-dataTree.ts',
    lines: `  declare protected model: ObjectTreeModel<T, TFilterData>;
`,
  },
  {
    layout: 'gives several implemented interfaces lines of their own',
    file: 'vscode-fileUserDataProvider.ts',
    lines: `  implements
    IFileSystemProviderWithFileReadWriteCapability,
    IFileSystemProviderWithOpenReadWriteCloseCapability,
    IFileSystemProviderWithFileReadStreamCapability,
`,
  },
  {
    layout: 'puts the inner type assertion in parentheses',
    file: 'vscode-mouseEvent.ts',
    lines: `      const e1 = <IWebKitMouseWheelEvent>(<any>e);
`,
  },
  {
    layout: 'puts the value of a type assertion on a line in parentheses',
    file: 'vscode-mainThreadTreeViews.ts',
    lines: `    const viewDescriptor: ITreeViewDescriptor = <ITreeViewDescriptor>(
      Registry.as<IViewsRegistry>(Extensions.ViewsRegistry).getView(treeViewId)
    );
`,
  },
  {
    layout: 'starts an object that breaks beside its type assertion',
    file: 'vscode-allowedExtensionsService.test.ts',
    lines: `    const galleryExtension = <IGalleryExtension>Object.create({
      type: 'gallery',
      name,
`,
  },
  {
    layout: 'keeps the parameters on their line before the lines of a returned object',
    file: 'vscode-sessionBrowsersControl.test.ts',
    lines: `function sections(control: SessionBrowsersControl): readonly {
  readonly title: string;
  readonly entries: readonly { readonly label: string; readonly icon: string }[];
`,
  },
  {
    layout: 'keeps the parameters on their line before the lines of a returned union',
    file: 'vscode-sessionsGridContent.ts',
    lines: `  private _findTargetView(child: HTMLElement):
    | {
`,
  },
  {
    layout: 'leaves out the parentheses in `a && (b && c)`',
    file: 'typescript-moduleNameResolver.ts',
    lines: `    ModuleResolutionKind.Node16 <= moduleResolution &&
    moduleResolution <= ModuleResolutionKind.NodeNext
`,
  },
  {
    layout: 'puts the parentheses of `!` beside those of `if`',
    file: 'vscode-gitUtils.ts',
    lines: `    if (!(
      equalsIgnoreCase(repoUrl.scheme, 'ssh') ||
      equalsIgnoreCase(repoUrl.scheme, 'https') ||
      equalsIgnoreCase(repoUrl.scheme, 'http')
    )) {
`,
  },
  {
    layout: 'puts returned expressions on lines in parentheses',
    file: 'playwright-react-17.production.min.js',
    lines: `        return (
          (d = a),
          (f = f(d)),
          (a = '' === l ? '.' + N(d, 0) : l),
          Array.isArray(f)
            ? ((e = ''),
              null != a && (e = a.replace(ia, '$&/') + '/'),
              C(f, b, e, '', function (a) {
                return a;
              }))
            : null != f &&
              (M(f) &&
                (f = va(f, e + (!f.key || (d && d.key === f.key) ? '' : ('' + f.key).replace(ia, '$&/') + '/') + a)),
              b.push(f)),
          1
        );
`,
  },
  {
    layout: 'puts a list of expressions below the name that gets it',
    file: 'vue-apiSetupHelpers.spec.ts',
    lines: `          const msg =
            (([__temp, __restore] = withAsyncContext(
              () =>
                new Promise((r) => {
                  resolve = r;
                })
            )),
            (__temp = await __temp),
            __restore(),
            __temp);
`,
  },
  {
    layout: 'gives each target of a value a line',
    file: 'vscode-history.ts',
    lines: `    this.head =
      this.tail =
      this.cursor =
        {
          value: history[0],
          previous: undefined,
          next: undefined,
        };
`,
  },
  {
    layout: 'gives each target in a declaration a line',
    file: 'solid-graph.ts',
    lines: `  const newLink =
    (sub._depsTail =
    dep._subsTail =
      {
        _dep: dep,
`,
  },
  {
    layout: 'puts an element among expressions in parentheses',
    file: 'solid-record-writes.spec.tsx',
    lines: `    const dispose = hydrate(() => <Comp item={() => (mounted++, (<li>a</li>))} />, page.container);
`,
  },
  {
    layout: 'gives an awaited module in an awaited call lines of its own',
    file: 'vite-css-proxy-server.js',
    lines: `  const vite = await (
    await import('vite')
  ).createServer({
`,
  },
  {
    layout: 'keeps the arguments of a constructor together when calling its result',
    file: 'vue-global-index.ts',
    lines: "new Function('Vue', code)(runtimeDom)",
  },
  {
    layout: 'gives a function that imports a module a line of its own',
    file: 'nest-socket-module.ts',
    lines: `    const { IoAdapter } = await loadAdapter(
      '@nestjs/platform-socket.io',
      'WebSockets',
      () => import('@nestjs/platform-socket.io')
    );
`,
  },
  {
    layout: 'starts a template on the line below an arrow as in the source',
    file: 'effect-SqlEventJournalSharedTest.ts',
    lines: `    pg: () =>
      sql<{ n: number }>\`
`,
  },
  {
    layout: 'keeps an object beside the parentheses after a commented argument',
    file: 'pyright-vfs-factory.ts',
    lines: `    localCIFSCache = new TestFileSystem(/* ignoreCase */ true, {
      files,
      cwd,
`,
  },
  {
    layout: 'breaks the parameters of the function that a call takes before its chain',
    file: 'babylon-saveSnippetScript.test.ts',
    lines: `  const requestSpy = vi.spyOn(https, 'request').mockImplementation(((
    options: RequestOptions,
    callback: (response: IncomingMessage) => void
  ) => {
    const request = new EventEmitter() as EventEmitter & {
`,
  },
  {
    layout: 'keeps the parameter of a test callback on the opening line',
    file: 'fastify-handler-timeout.test.js',
    lines: `test('handlerTimeout discards the handler result while an async error handler produces the timeout response', async (t) => {
`,
  },
  {
    layout: 'puts an element with a type in parentheses once',
    file: 'solid-optimistic-retoggle.spec.tsx',
    lines: `      <section>
        <Loading>
          <For each={rows as any[]}>{(r) => <i>{show(r)}</i>}</For>
        </Loading>
      </section>
    ) as any;
`,
  },
  {
    layout: 'keeps the start of a chain on its line if an object breaks',
    file: 'vscode-sessionsServiceNavigationService.ts',
    lines: `    this.sessionsPartService.getSessionView(this.mainWindowHost.session.get()?.sessionId)?.selectWorkspace(folderUri, {
      providerId,
      selectionOrigin: WorkspaceSelectionOrigin.User,
`,
  },
  {
    layout: 'keeps the type of an imported module on its line',
    file: 'prisma-stale-contract.test.ts',
    lines: `import staleContractJson from './fixtures/emitted-before-capabilities-by-version/contract.json' with { type: 'json' };
`,
  },
])('$layout as oxfmt does: $file', async ({ file, lines }) => {
  expect(await format(file, 'oxfmt')).toContain(lines);
});

test.each(['default', 'oxfmt'])('formats around a trailing JSX line directive in %s', async (profile) => {
  const output = await format('gnomad-InlineList.tsx', profile);
  expect(output).toContain(`{displayedItems.map((item: any, index: any) => (
          <li key={index}>{item}</li> // eslint-disable-line react/no-array-index-key
        ))}`);
  expect(output).toContain('export default InlineList;');
});

test.each(['default', 'oxfmt'])('wraps JSX after a line directive only once in %s', async (profile) => {
  expect(await format('chroma-Radio.tsx', profile)).toContain(`    return (
      // eslint-disable-next-line jsx-a11y/no-static-element-interactions
      <div
`);
});

test('preserves JSX under a line directive while formatting the surrounding element', async () => {
  const output = await format('deeplbox-translation.tsx', 'oxfmt');
  expect(output).toContain('  return (\n    <Paper sx=');
  expect(output).toContain(`      {/* eslint-disable-next-line max-len */}
      {pairs.map((pair: PairType) => <Pair key={pair.id} source={pair.source} translation={pair.translation} />)}
      <Box
        sx={{
`);
});

test('keeps the explicit space after a button in a fragment', async () => {
  expect(await format('tanstack-query-playground.tsx', 'oxfmt')).toContain("Back</button>{' '}");
});

test('keeps inline spaces between elements as part of the text', async () => {
  expect(await format('scira-page.tsx', 'oxfmt')).toContain('</span> to <span className="font-semibold">');
});

test('keeps explicit and inline spaces as distinct children of translation components', async () => {
  const unlink = await format('actual-ConfirmUnlinkAccountModal.tsx', 'oxfmt');
  expect(unlink).toContain("unlink{' '}");
  const cleanup = await format('actual-CleanupAutomation.tsx', 'oxfmt');
  expect(cleanup).toContain('to <strong>send leftover</strong>');
  expect(cleanup).toContain('to <strong>receive leftover</strong>');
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

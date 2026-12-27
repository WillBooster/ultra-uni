import { expect, test } from 'vitest';

import { checkProject } from '../helpers/worker';

test('checks browser event fields and drawing arguments through inherited DOM members', async () => {
  const { body } = await checkProject({
    'screen.ts': `declare const key: KeyboardEvent;
declare const mouse: MouseEvent;
declare const context: CanvasRenderingContext2D;
key.preventDefault();
const keyName: string = key.key;
const wrongKey: number = key.key;
const wrongPosition: string = mouse.clientX;
context.fillStyle = '#fff';
context.fillRect(mouse.clientX, mouse.clientY, 2, 2);
context.fillRect(0, 0, 'bad', 2);
`,
  });
  expect(body).toMatchObject({
    result: {
      'screen.ts': [
        { code: 'TS2322', start: { line: 6 } },
        { code: 'TS2322', start: { line: 7 } },
        { code: 'TS2345', start: { line: 10 } },
      ],
    },
  });
});

test('infers event payloads and drawing context overloads from string keys', async () => {
  const { body } = await checkProject({
    'ui.ts': `window.addEventListener('keydown', event => {
  console.log(event.key)
  event.preventDefault()
  console.log(event.notAField)
})
window.addEventListener('click', (event) => {
  const wrong: string = event.clientX
})
const surface = document.createElement('canvas')
const ctx = surface.getContext('2d')
if (ctx) {
  ctx.fillRect(0,0,2,2)
  ctx.drawImage('oops',0,0)
}`,
  });
  expect(body).toMatchObject({
    result: {
      'ui.ts': [
        { code: 'TS2339', start: { line: 4 } },
        { code: 'TS2322', start: { line: 7 } },
        { code: 'TS2345', start: { line: 13 } },
      ],
    },
  });
});

test('a Window extension belongs only to the current project', async () => {
  const files = { 'ui.ts': 'const n: number = window.activeName' };
  const extended = await checkProject({ ...files, 'env.d.ts': 'interface Window { activeName: string }' });
  expect(extended.body).toMatchObject({ result: { 'ui.ts': [{ code: 'TS2322' }] } });
  const separate = await checkProject(files);
  expect(separate.body).toMatchObject({ result: { 'ui.ts': [{ code: 'TS2339' }] } });
});

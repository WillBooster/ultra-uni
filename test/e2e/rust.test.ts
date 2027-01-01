import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { format } from '../helpers/worker';

test('omits the comma after a Rust variadic function type parameter', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'jni-sys-lib.rs');
  expect(await format('rust', readFileSync(file, 'utf8'))).not.toContain('...,');
  const source =
    'type Report=unsafe extern "C" fn(context:*mut Context,category:Category,format:*const c_char,code:u32,...)->i32;';
  expect(await format('rust', source)).toBe(`type Report = unsafe extern "C" fn(
    context: *mut Context,
    category: Category,
    format: *const c_char,
    code: u32,
    ...
) -> i32;
`);
});

test('bounds retries when nested Rust attributes have both inline and indented layouts', async () => {
  const condition = 'not('.repeat(60) + 'unix' + ')'.repeat(60);
  const source = `#[cfg(${condition})]fn f(){}`;
  expect(await format('rust', source)).toContain('unix');
});

test('recovers a Rust function signature and iterator chain from cramped input', async () => {
  const source =
    "pub fn names<'a,T:AsRef<str>>(items:&'a [T],first:usize,take:usize,predicate:impl Fn(&str)->bool)->Vec<&'a str>{items.iter().map(|item|item.as_ref()).filter(|name|predicate(name)).skip(first).take(take).collect()}";
  const result = `pub fn names<'a, T: AsRef<str>>(
    items: &'a [T],
    first: usize,
    take: usize,
    predicate: impl Fn(&str) -> bool,
) -> Vec<&'a str> {
    items
        .iter()
        .map(|item| item.as_ref())
        .filter(|name| predicate(name))
        .skip(first)
        .take(take)
        .collect()
}
`;
  expect(await format('rust', source)).toBe(result);
  expect(await format('rust', result)).toBe(result);
});

test('breaks Rust code that is wider than 100 columns', async () => {
  const header = 'fn find(repository: &Repository, identifier: CustomerIdentifier, limit: usize) -> Vec<Orders> {';
  expect(await format('rust', `${header}}`)).toBe(`${header}}\n`);
  expect(await format('rust', `${header}}`.replace('Orders', 'GroupedOrders'))).toBe(`fn find(
    repository: &Repository,
    identifier: CustomerIdentifier,
    limit: usize,
) -> Vec<GroupedOrders> {}
`);
});

test('keeps Rust attributes with their items and guards with their match arms', async () => {
  const source =
    '#[derive(Clone,Copy)]enum ResultKind{Ok,Err(u32)}fn number(kind:ResultKind)->u32{match kind{ResultKind::Ok=>1,ResultKind::Err(n)if n>0=>n,_=>0}}';
  expect(await format('rust', source)).toBe(`#[derive(Clone, Copy)]
enum ResultKind {
    Ok,
    Err(u32),
}

fn number(kind: ResultKind) -> u32 {
    match kind {
        ResultKind::Ok => 1,
        ResultKind::Err(n) if n > 0 => n,
        _ => 0,
    }
}
`);
});

test('respects a skipped Rust statement when formatting its neighbors', async () => {
  const source = 'fn f(){let x=0;\n#[rustfmt::skip]\nlet keep   =  x+1; // aligned by hand\nconsume(keep,x);}';
  expect(await format('rust', source)).toBe(`fn f() {
    let x = 0;
    #[rustfmt::skip]
    let keep   =  x+1; // aligned by hand
    consume(keep, x);
}
`);
});

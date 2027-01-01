import { expect, test } from 'vitest';

import { call, format } from '../helpers/worker';

test('lays out nested GraphQL selections from compact and expanded input', async () => {
  const source =
    'query User($id:ID!,$full:Boolean=false){person:user(id:$id){name email@include(if:$full) ...Contact}}fragment Contact on User{phone}';
  const expected = `query User($id: ID!, $full: Boolean = false) {
  person: user(id: $id) {
    name
    email @include(if: $full)
    ...Contact
  }
}

fragment Contact on User {
  phone
}
`;
  expect(await format('graphql', source)).toBe(expected);
  expect(await format('graphql', expected)).toBe(expected);
});

test('reports GraphQL syntax errors and declines to format them', async () => {
  const source = 'query Broken { user(id:) }';
  expect(await call('lint', 'graphql', source)).toMatchObject({
    body: { result: [expect.objectContaining({ rule: 'syntax-error' })] },
  });
  expect(await call('format', 'graphql', source)).toMatchObject({ status: 400 });
});

test('separates GraphQL definitions and retains the value of block strings', async () => {
  const source = `"""Text
  with two trailing spaces  \n"""
type Order implements Node{id:ID! label(locale:String="en"):String!}
enum State{PENDING SHIPPED}
union Result=Order|Error`;
  const expected = `"""Text
  with two trailing spaces  \n"""
type Order implements Node {
  id: ID!
  label(locale: String = "en"): String!
}

enum State {
  PENDING
  SHIPPED
}

union Result = Order | Error
`;
  expect(await format('graphql', source)).toBe(expected);
  expect(await call('lint', 'graphql', expected)).toMatchObject({ body: { result: [] } });
});

test('keeps comments, imports and the fields targeted by line directives', async () => {
  const field =
    'users(first: 50, after: $cursor, orderBy: { field: CREATED_AT, direction: DESC }, status: [ACTIVE, PENDING])';
  const before = `#import "./User.graphql"
query Customers($cursor:String){
# eslint-disable-next-line @graphql-eslint/no-deprecated
${field}
total # visible
}`;
  const after = `#import "./User.graphql"
query Customers($cursor: String) {
  # eslint-disable-next-line @graphql-eslint/no-deprecated
  ${field}
  total # visible
}
`;
  expect(await format('graphql', before)).toBe(after);
  expect(await format('graphql', after)).toBe(after);
});

test('keeps selection, argument and value boundaries in GraphQL', async () => {
  const source =
    'query Orders{orders(filter:{status:[PENDING SHIPPED] price:{minimum:10 maximum:20} isPaid:true},sortBy:CREATED_AT,first:25){id}}';
  const output = `query Orders {
  orders(
    filter: { status: [PENDING, SHIPPED], price: { minimum: 10, maximum: 20 }, isPaid: true }
    sortBy: CREATED_AT
    first: 25
  ) {
    id
  }
}
`;
  expect(await format('graphql', source)).toBe(output);
  expect(await format('graphql', output)).toBe(output);
});

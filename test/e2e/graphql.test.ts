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

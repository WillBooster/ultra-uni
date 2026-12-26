import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { call, format as formatCode } from '../helpers/worker';

function format(source: string): Promise<unknown> {
  return formatCode('python', source);
}

const formatted = String.raw`#!/usr/bin/env python
"""Tools for orders."""

from shop.models import (
    Customer,
    Discount,
    Invoice,
    Order,
    Product,
    Refund,
    Shipment,
    Warehouse,
)

RATES = {"standard": 0.2, "reduced": 0.05}
PRIMES = [
    2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79,
    83, 89, 97,
]


@cache
def total[T](order: Order, *, rate: float = 0.2, **options: dict[str, T]) -> float:
    if order.empty:
        return 0
    elif (
        order.paid and not order.refunded
        or order.customer.is_important and order.discount is not None
    ):
        x = order.price * 2**3
        del x
    value = (
        client.orders.filter(customer=order.customer, status="open")
        .exclude(refunded=True)
        .order_by("-date")
        .first()
    )
    send([
        order.price * (1 + RATES[name])
        for name in sorted(RATES)
        if name not in options and RATES[name] > 0
    ])
    return order.price * (1 + rate), order.price


class Box:
    size = matrix[1:2, x + 1 :, ::2]

    async def load(self):
        async with (
            open_file(self.path, encoding="utf-8") as source,
            open_file(self.target, mode="w") as target,
        ):
            await target.write(await source.read())


match command.split():
    case ["go", ("north" | "south") as direction] if direction in exits:
        go(direction)
    case {"x": 0, **rest} | Point(x=0) | -1 | None:
        key = lambda item, *rest: (item.price, item.name)
    case str() | bytes() as text:
        del text
`;

test('formats Python the same however it was laid out', async () => {
  const lines = formatted.split('\n');
  const tabbed = lines.map((line) => line.replace(/^( {4})+/, (spaces) => '\t'.repeat(spaces.length / 4)));
  const spread = formatted
    .replaceAll(/([[{(,])(?=[^\s,)\]}])/g, '$1\r\n  ')
    .replaceAll('from shop.models', 'from shop . models');
  expect(await format(formatted)).toBe(formatted);
  expect(await format(tabbed.join('\n'))).toBe(formatted);
  expect(await format(spread)).toBe(formatted);
});

test('keeps every comment and the statements that comments protect', async () => {
  const source = `value = [ # opening
  1, # one
  # before two
  2 # two
  # last
]
call(1 if a else 2, # first
  b)
result = (first # why first
  + # why second
  second)
@decorator # why
# between
def f(a, # first
      b): # header
  # start
  if a: pass # yes
  # before else
  else: # no
    return (a # returned
    )
  # end
f = (lambda a, # odd
  b: a)
matrix = [ # fmt: skip
  1,0 ]
# fmt: off
table = [ 1,   2 ]
# fmt: on
`;
  expect(await format(source)).toBe(`value = [  # opening
    1,  # one
    # before two
    2,  # two
    # last
]
call(
    1 if a else 2,  # first
    b,
)
result = (
    first  # why first
    # why second
    + second
)


@decorator  # why
# between
def f(
    a,  # first
    b,
):  # header
    # start
    if a:
        pass  # yes
    # before else
    else:  # no
        return (
            a  # returned
        )
    # end


f = (lambda a, # odd
  b: a)
matrix = [ # fmt: skip
  1,0 ]
# fmt: off
table = [ 1,   2 ]
# fmt: on
`);
});

test('changes the spelling of Python strings but not their values', async () => {
  const source = String.raw`def f():
  '''Keeps "quotes".

    Indented.  '''
  x = [u'a', B"\xFF", Rb'\d', f'{a["k"]}', 'say "hi"', 'it\'s', ('a' 'b')]
def g():
  '''Splits on \n.
      As written.'''
`;
  expect(await format(source)).toBe(String.raw`def f():
    """Keeps "quotes".

    Indented.
    """
    x = [u"a", b"\xff", bR"\d", f'{a["k"]}', 'say "hi"', "it's", "ab"]


def g():
    """Splits on \n.
      As written."""
`);
});

test('keeps the expressions that Python 2 has in backticks', async () => {
  for (const source of ['x = `"""あ`\n', 'x = `1L` + `2L`\n']) {
    expect(await format(source)).toBe(source);
  }
});

test('adds no line breaks to a replacement field, which Python before 3.12 rejects', async () => {
  const source = `message = f"${'long '.repeat(16)}{table[True, [0, 1]]}"\n`;
  expect(await format(source)).toBe(source);
});

test('keeps the parentheses that hold comments in a return type', async () => {
  const source = `def load( path ) -> (
        # When it exists
        str
        # Otherwise
        |   None
):
  pass
`;
  expect(await format(source)).toBe(`def load(path) -> (
    # When it exists
    str
    # Otherwise
    | None
):
    pass
`);
});

test('keeps a block on the line of its header with `# fmt: skip`', async () => {
  expect(await format('if a :  b=1  # fmt: skip\nelif c :  d=1\nelse :  e=1; f=2  # fmt: skip\n')).toBe(
    'if a :  b=1  # fmt: skip\nelif c:\n    d = 1\nelse :  e=1; f=2  # fmt: skip\n'
  );
});

test('treats four spaces followed by a tab as eight columns in Python 2', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'django-humanize.py');
  const source = readFileSync(file, 'utf8');
  expect(await format(source)).toContain('        new_value = value / 1000000.0\n        return ngettext(');
  expect(await call('lint', 'python', source)).toMatchObject({
    body: { result: expect.not.arrayContaining([expect.objectContaining({ rule: 'unreachable-code' })]) },
  });
});

test('measures the entire Python function when indentation switches from tabs to spaces', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'pyes-aggs.py');
  expect(await call('measure', 'python', readFileSync(file, 'utf8'))).toMatchObject({
    body: {
      result: {
        functions: expect.arrayContaining([
          expect.objectContaining({ start: { line: 12, column: 5 }, end: { line: 49, column: 51 }, ncss: 8 }),
        ]),
      },
    },
  });
});

test('keeps a Python 2 print statement and its operand on the same line', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'django-sites-management.py');
  expect(await format(readFileSync(file, 'utf8'))).toContain('print "Creating example.com Site object"');
});

test('accepts Python 2 prints alongside redirected output', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'django-fastcgi.py');
  const output = await format(readFileSync(file, 'utf8'));
  expect(output).toContain('print FASTCGI_HELP');
  expect(output).toContain('except ImportError, e:');
  expect(output).toContain('print >> sys.stderr, "ERROR: %s" % e');
});

test('accepts consecutive Python 2 prints in a block', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'django-make-messages.py');
  expect(await format(readFileSync(file, 'utf8'))).toContain('print "and application) directory?"');
});

test('keeps Python 2 prints whose operands call methods', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'django-management.py');
  expect(await format(readFileSync(file, 'utf8'))).toContain('print style.ERROR(');
});

test('keeps separate Python 2 raise operands alongside prints', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'scons-install.py');
  expect(await format(readFileSync(file, 'utf8'))).toContain('raise CopytreeError, errors');
});

test('keeps the Python 2 inequality operator', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'django-basehttp.py');
  expect(await format(readFileSync(file, 'utf8'))).toContain('kv[0].lower() <> name');
});

test('retains tuple parameters in Python 2 functions', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'ipython-PyColorize.py');
  expect(await format(readFileSync(file, 'utf8'))).toContain('(srow,scol), (erow,ecol)');
});

test('retains a Python 2 lambda parameter that unpacks a pair', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'sympy-groebnertools.py');
  expect(await format(readFileSync(file, 'utf8'))).toContain('lambda (k, l): O_to(');
});

test('keeps Python 2 code valid', async () => {
  const items = "open('a-rather-long-name-of-a-file') as source, open('another-long-name-of-a-file', 'w') as target";
  expect(await format(`with ${items}:\n    print ('a') % 'b', 'c',\n    print 'd'\n`)).toBe(
    `with open("a-rather-long-name-of-a-file") as source, open(
    "another-long-name-of-a-file", "w"
) as target:
    print("a") % "b", "c",
    print "d"
`
  );
});

test('keeps code on the line of the comment that a checker reads there', async () => {
  const call = 'result = some_function_with_a_long_name(the_first_argument, the_second_argument, the_third)';
  const code = `${call}  # type: ignore[arg-type]\nif ${call.slice(9)}:  # noqa: E501\n    pass\n\n\n@${call.slice(9)}  # noqa: E501\ndef ${call.slice(9)}: ...  # type: ignore[override]\n`;
  expect(await format(code)).toBe(code);
  expect(await format(`${call}  # why\n`)).not.toContain(call);
});

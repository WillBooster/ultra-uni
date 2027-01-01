import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { format as formatSource } from '../helpers/worker';

function format(source: string): Promise<unknown> {
  return formatSource('csharp', source);
}

const formatted = `using System;
using System.Linq;

namespace Shop.Orders
{
    /// <summary>Orders.</summary>
    [Serializable]
    [Table("orders", Schema = "shop")]
    public sealed class OrderService<TKey, TValue> : Service<Order>, IDisposable
        where TKey : IComparable<TKey>, new()
        where TValue : class
    {
        private static readonly int[] Days = { 31, 28, 31, 30 };
        private static readonly int[,] Moves =
        {
            { 0, 1 },
            { 1, 0 },
        };

        [Inject]
        public IClock Clock { get; private set; } = SystemClock.Instance;
        public string Label => count > 0 ? "some" : "none";

        public int Count
        {
            get
            {
                return count;
            }
            set
            {
                Check(value);
                count = value;
            }
        }

        public OrderService(IClock clock)
            : base(clock) { }

        public async Task<IReadOnlyList<Order>> FindAsync(
            [FromRoute(Name = "customer")] long customer,
            [FromQuery] int size = 20,
            CancellationToken token = default
        )
        {
            var found = await repository.Orders
                .Where(order => order.Customer == customer && !order.IsCancelled)
                .OrderBy(order => order.Date)
                .Select(order => new { order.Date, Total = order.Price * order.Quantity })
                .ToListAsync(token);
            var names =
                from order in found
                join customer in customers on order.Customer equals customer.Id
                where customer.IsActive
                select customer.Name;
            var options = new JsonSerializerOptions
            {
                WriteIndented = true,
                Converters = { new DateConverter(), new PriceConverter() },
            };
            if (
                found.Count == 0
                && customer != Customers.Anonymous
                && (size > 0 || configuration.AllowsEmptyPages(customer))
            )
                throw new NotFoundException($"No orders of {customer,8:N0} were found.");
            else if (size == 1)
            {
                return found;
            }
            var amount =
                size < 10 ? "few"
                : size < 1000 ? "many orders of one customer"
                : "a number of orders that no customer has";
            using (var input = Open(name))
            using (var output = Create(name))
            {
                input.CopyTo(output);
            }
            for (int i = 0, j = size; i < j; i++, j--) { }
            foreach (var order in found)
                Process(order, new[] { this });
            executor.Submit(() =>
            {
                Log(found);
            });
            switch (size)
            {
                case 1:
                case 2:
                    break;
                default:
                    return null;
            }
            do
            {
                size--;
            }
            while (size > 0);
            return shape switch
            {
                Circle { Radius: > 1 and < 5 } => [],
                Square square when square.IsSmall => found,
                _ => throw new NotSupportedException(),
            };
        }
    }

    public readonly record struct Point(int X, int Y);

    enum Size
    {
        Small = 1,
        Large,
    }
}
`;

test('formats C# the same however it was laid out', async () => {
  expect(await format(formatted)).toBe(formatted);
  const withoutBlankLines = formatted.replaceAll(/\n+/g, '\n');
  const summary = '/// <summary>Orders.</summary>';
  for (const source of [
    formatted.replaceAll(/\s*\n\s*/g, ' ').replace(`${summary} `, `\n${summary}\n`),
    formatted.replaceAll(/\n *(?=\{)/g, ' ').replaceAll(/^ +/gm, '\t\t\t'),
  ]) {
    expect(((await format(source)) as string).replaceAll(/\n+/g, '\n')).toBe(withoutBlankLines);
  }
});

test('wraps a call in a conditional arm when layouts disagree outside the arm', async () => {
  const source = readFileSync(path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'nlog-MruCache.cs'), 'utf8');
  // The name makes the call wider than a line.
  expect(await format(source.replaceAll('maxCapacity', 'maximumCapacityOfTheCache'))).toContain(
    'new ConcurrentDictionary<TKey, MruCacheItem>(\n                concurrencyLevel: 1,\n                capacity: maximumCapacityOfTheCache / 4'
  );
});

test('lays out code around directives and keeps an arm that is not valid code', async () => {
  const source = `#define FIRST
#region Types
class A{
#if DEBUG
void F(int x){Log(x);}
#else
      void F(int x){ }
#endif
#pragma warning disable CS0168
int[] n={1,
#if WIDE
2,3,
#endif
4};

#endregion
#if !FIRST
  this is  not code
#endif
}`;
  const expected = `#define FIRST
#region Types
class A
{
#if DEBUG
    void F(int x)
    {
        Log(x);
    }
#else
    void F(int x) { }
#endif

#pragma warning disable CS0168
    int[] n =
    {
        1,
#if WIDE
        2,
        3,
#endif
        4
    };

    #endregion
#if !FIRST
  this is  not code
#endif
}
`;
  expect(await format(source)).toBe(expected);
  expect(await format(expected)).toBe(expected);
});

test('preserves indentation when the conditional starts with a parenthesis', async () => {
  const source = readFileSync(
    path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'aspnetcore-ValueController.cs'),
    'utf8'
  );
  expect(await format(source)).toContain('\n        #if(actions)\n');
});

test('reports a syntax error on a line starting with a multibyte token inside a region', async () => {
  const source = '#region R\nclass C { void M() {\né if (false) return;\n} }\n#endregion\n';
  expect(await format(source)).toEqual({ error: 'Cannot format code with syntax errors' });
});

test('preserves CRLF inside a reindented raw string', async () => {
  // PowerToys checks out *.cs as CRLF.
  const source = readFileSync(
    path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'powertoys-DocumentationGeneration.cs'),
    'utf8'
  ).replaceAll(/\r?\n/g, '\r\n');
  const result = await format(source);
  expect(result).toContain('\r\n            | Name | Type | Description | Available |\r\n');
  expect(result).toContain('\r\n            """;');
});

test('keeps the values of strings and every comment', async () => {
  const quotes = '"""';
  const source = `class A{
string v=@"a
  b"; // v
string r=${quotes}
  a
    b
  ${quotes};
string i=$"{ x }  {y,3:N0}"; /* i */
Dictionary<int,string> d=new(){{1,"${'d'.repeat(45)}"},{2,"${'e'.repeat(45)}"}};
void F(/* none */){G(1, // one
2);
// end
}}`;
  const expected = `class A
{
    string v = @"a
  b"; // v
    string r = ${quotes}
        a
          b
        ${quotes};
    string i = $"{ x }  {y,3:N0}"; /* i */
    Dictionary<int, string> d = new()
    {
        { 1, "${'d'.repeat(45)}" },
        { 2, "${'e'.repeat(45)}" },
    };

    void F(/* none */)
    {
        G(
            1, // one
            2
        );
        // end
    }
}
`;
  expect(await format(source)).toBe(expected);
  expect(await format(expected)).toBe(expected);
});

test('keeps a query on one line however many clauses it has', async () => {
  const source = `class A
{
    void F()
    {
        var q = from a in b where a.C orderby a.D select a.E;
    }
}
`;
  expect(await format(source)).toBe(source);
});

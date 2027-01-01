import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { call } from '../helpers/worker';

async function format(source: string): Promise<unknown> {
  const { body } = await call('format', 'java', source);
  return (body as { result?: string }).result ?? body;
}

function wrap(value: string): string {
  return `class A {\n    int x = ${value};\n}\n`;
}

const formatted = `package shop.orders;

import static java.util.stream.Collectors.toList;
import java.util.List;

/** Orders. */
@Entity
@Table(name = "orders", indexes = @Index(columnList = "customer"))
public final class OrderService<K extends Comparable<K> & Cloneable, V>
    extends AbstractService<OrderRepository, Customer>
    implements Service<Order>, AutoCloseable {

    static final int[] DAYS = {31, 28, 31, 30};
    static final int[][] MOVES = {
        {0, 1},
        {1, 0},
    };
    @Inject
    private Clock clock;
    private @Nullable String name;

    enum Size {
        SMALL(1),
        LARGE(2) {
            @Override
            int weight() {
                return 3;
            }
        };

        private final int factor;

        Size(int factor) {
            this.factor = factor;
        }
    }

    sealed interface Shape permits Circle, Square {}

    record Circle(double radius) implements Shape {
        Circle {
            if (radius < 0)
                throw new IllegalArgumentException("The radius must not be negative: " + radius);
        }
    }

    public OrderService(Clock clock) {}

    @Override
    public <T extends Order> List<T> find(
        @PathVariable("customer") long customer,
        @RequestParam(defaultValue = "20") int size
    ) throws NotFoundException {
        List<T> found = repository
            .stream()
            .filter(order -> order.getCustomer() == customer && !order.isCancelled())
            .map(order -> {
                order.touch(clock);
                return (T) order;
            })
            .collect(toList());
        executor.submit(() -> {
            log(found);
        });
        if (
            found.isEmpty()
            && customer != Customers.ANONYMOUS
            && (size > 0 || configuration.allowsEmptyPagesForThisKindOfCustomer(customer))
        ) {
            throw new NotFoundException(
                "No orders of " + customer + " were found, although the size is " + size + ".\\n"
                + "Try another customer."
            );
        } else if (size == 1) {
            return found;
        } else {
            size++;
        }
        String label = found.isEmpty() ? "none" : "some";
        String amount =
            size < 10 ? "few"
            : size < 1000 ? "many orders of one customer in this period"
            : "a number of orders that no customer has";
        for (int i = 0, j = size; i < j; i++, j--) {}
        outer:
        for (Order order : found)
            process(order);
        for (
            Map.Entry<Customer, List<Order>> entry : groupedOrdersOfEveryKnownCustomerInThisVeryLongPeriod.entrySet()
        ) {}
        for (
            Map.Entry<Customer, List<Order>> entry :
                groupedOrdersOfEveryKnownCustomerInThisVeryLongPeriod.withoutCancelledOrders().entrySet()
        ) {}
        try (Reader in = open(name); Writer out = create(name)) {
            in.transferTo(out);
        } catch (IOException | IllegalStateException e) {
            throw e;
        } catch (
            ArrayIndexOutOfBoundsException
            | ArrayStoreException
            | UnsupportedOperationException
            | IllegalArgumentException e
        ) {
            retry();
        } finally {
            close();
        }
        switch (size) {
            case 1, 2:
                break;
            default:
                return null;
        }
        return switch (shape) {
            case Circle(var radius) when radius > 1 -> List.of();
            case Square square -> {
                yield found;
            }
            default -> found;
        };
    }
}
`;

test('formats Java the same however it was laid out', async () => {
  expect(await format(formatted)).toBe(formatted);
  const withoutBlankLines = formatted.replaceAll(/\n+/g, '\n');
  for (const source of [
    formatted.replaceAll(/\s*\n\s*/g, ' '),
    formatted.replaceAll(/(?<=[;{}]) *(?=\n)/g, '\r\n').replaceAll(/^ +/gm, '\t\t\t'),
  ]) {
    expect(((await format(source)) as string).replaceAll(/\n+/g, '\n')).toBe(withoutBlankLines);
  }
});

test('keeps a trailing nullability qualifier with its field after another annotation', async () => {
  const result = await formatFixture('spring-framework-SetFactoryBean.java');
  expect(result).toContain('@SuppressWarnings("rawtypes")\n    @Nullable private Class<? extends Set> targetSetClass;');
});

test('keeps a constructor beside the lambda arrow when its arguments take several lines', async () => {
  const result = await formatFixture('guava-CollectCollectors.java');
  expect(result).toContain('() -> new EnumMapAccumulator<K, V>((v1, v2) -> {');
});

test('wraps long lambda parameter lists without explicit types', async () => {
  const result = await formatFixture('kafka-AsyncKafkaConsumerTest.java');
  expect(result).toContain('asyncConsumerMetrics\n            ) -> applicationEventHandler');
});

test('moves a lambda parameter list together when it fits below the assignment', async () => {
  const result = await formatFixture('vertx-DefaultConnectionPool.java');
  expect(result).toContain('SAME_EVENT_LOOP_SELECTOR =\n        (waiter, list) -> {');
});

test('breaks a long declaration at the outermost place that lets the rest fit', async () => {
  const expected = `class A {
    KeyValueMapper<String, GroupedOrdersOfOneCustomer, String> mapperOfGroupedOrders =
        (KeyValueMapper<String, GroupedOrdersOfOneCustomer, String>) (key, orders) -> String.format("%s", orders);
    SortedSetMultimap<Customer, OrderOfOneCustomer> subsetOfTheOrdersOfEveryCustomer =
        filter(createUnfiltered(contents), ORDERS_THAT_ARE_NOT_CANCELLED)
            .subSet(firstCustomer, isFirstInclusive, lastCustomer, isLastInclusive);
    UnregisterControllerResponse responseOfTheController =
        new UnregisterControllerRequest.Builder(new UnregisterControllerRequestData()).build(
            versionOfTheUnregisterControllerRequest
        );
    int result = connect(
        fileDescriptorOfTheSocket,
        useInternetProtocolVersion6(addressOfTheServer),
        addressOfTheServer,
        scopeIdentifier
    );
    Function<McpSchema.CreateMessageRequest, McpSchema.CreateMessageResult> samplingHandlerOfTheAsynchronousClient =
        llmRequest -> {
            return handle(llmRequest);
        };
    BiFunction<WaiterForAConnectionOfThePool, List<PooledConnectionOfOneServer>, PooledConnectionOfOneServer>
        SELECTOR_OF_THE_SAME_LOOP = (waiter, list) -> {
            return list.get(0);
        };
    boolean isStored = ordersOfEveryKnownCustomer.putIfAbsent(
        new Bytes("the key of an order".getBytes()),
        valueOfTheOrderInBytes
    ).isStored;
}
`;
  expect(await format(expected)).toBe(expected);
  expect(await format(expected.replaceAll(/\s*\n\s*/g, ' '))).toBe(expected);
});

test('keeps the type and name together before an overlong literal', async () => {
  const result = await formatFixture('commons-lang-DateUtilsTest.java');
  expect(result).toContain('final String outsideOfRangeAssertionMessage =\n            "DateUtils.setDays');
});

test('keeps a short return type beside a name that would move farther right on a new line', async () => {
  const result = await formatFixture('jenkins-HistoryPageFilterCaseSensitiveSearchTest.java');
  expect(result).toContain(
    'void should_skip_result_with_different_capitalization_when_case_sensitively_search_is_enabled_for_user()'
  );
});

test('wraps class type parameters when the class name leaves too little room', async () => {
  const result = await formatFixture('guava-Multimaps.java');
  expect(result).toContain(
    'class TransformedEntriesListMultimap<\n        K extends @Nullable Object,\n        V1 extends @Nullable Object'
  );
});

test('wraps long generic method headers after the type parameters', async () => {
  const result = await formatFixture('guava-Multimaps.java');
  expect(result).toContain(
    'V extends @Nullable Object>\n            SortedSetMultimap<K, V> synchronizedSortedSetMultimap('
  );
});

test('uses the space after the closing angle bracket of a multiline method header', async () => {
  const result = await formatFixture('guava-CollectCollectors.java');
  expect(result).toContain('M extends Multimap<K, V>\n    > Collector<T, ?, M> toMultimap(');
});

test('distinguishes a wrapped throws clause from the method body', async () => {
  const result = await formatFixture('kafka-StickyTaskAssignor.java');
  expect(result).toContain(
    'TopologyDescriber topologyDescriber)\n            throws TaskAssignorException {\n        return'
  );
});

test('counts a statically imported call as the first stage of a pipeline', async () => {
  const result = await formatFixture('langchain4j-ExpandingQueryTransformer.java');
  expect(result).toContain(
    'stream(queries.split("\\n"))\n            .filter(Utils::isNotNullOrBlank)\n            .collect(toList())'
  );
});

test('includes an unqualified empty call when wrapping a two-call chain', async () => {
  const result = await formatFixture('spring-framework-AbstractBindingResult.java');
  expect(result).toContain('getMessageCodesResolver()\n            .resolveMessageCodes(');
});

test('keeps a single call beside its receiver when only its argument needs to wrap', async () => {
  const result = await formatFixture('kafka-AsyncKafkaConsumerTest.java');
  expect(result).toContain('consumer.setRebalanceListener(\n            new CounterConsumerRebalanceListener(');
});

test('moves a builder call with its type when the pair does not fit after the assignment', async () => {
  const result = await formatFixture('spring-ai-AsyncMcpProgressMethodCallbackTests.java');
  expect(result).toContain('callback =\n            AsyncMcpProgressMethodCallback.builder()');
});

test('starts new lines for chained calls following a text block argument', async () => {
  const result = await formatFixture('spring-framework-JsonContentTests.java');
  expect(result).toContain('""")\n            .exchange()\n            .expectStatus()');
});

function formatFixture(file: string): Promise<unknown> {
  return format(readFileSync(path.join(import.meta.dirname, '..', 'fixtures', 'oss', file), 'utf8'));
}

test('indents a text block only as far as its value allows', async () => {
  const quotes = '"""';
  const source = `class A {
  String a = ${quotes}
      <p>
        \\${quotes}
      </p>  
      ${quotes};
  String b = f(${quotes}
\ta
    \tb${quotes}, 1);
  void c() { d(i, ${quotes}
  e
  ${quotes}.formatted(${'f'.repeat(50)}, ${'g'.repeat(60)}), ${quotes}
  h
  ${quotes}.formatted(${'j'.repeat(50)}, ${'k'.repeat(60)})); }
  @P(a = {${quotes}
  l
  ${quotes}, "m"}, b = 1) record N(@O // o
  int p, @Q(${quotes}
  n
  ${quotes}) int q) {}
  @Q(${quotes}
  c
  ${quotes}) String d = e ? ${quotes}
  f
  ${quotes} : ${quotes}
  g
    g${quotes}.h(${quotes}
  i
  ${quotes});
}
`;
  expect(await format(source)).toBe(`class A {
    String a = ${quotes}
        <p>
          \\${quotes}
        </p>
        ${quotes};
    String b = f(${quotes}
        a
           \tb${quotes}, 1);

    void c() {
        d(
            i,
            ${quotes}
            e
            ${quotes}.formatted(
                ${'f'.repeat(50)},
                ${'g'.repeat(60)}
            ),
            ${quotes}
            h
            ${quotes}.formatted(
                ${'j'.repeat(50)},
                ${'k'.repeat(60)}
            )
        );
    }

    @P(
        a = {
            ${quotes}
            l
            ${quotes},
            "m",
        },
        b = 1
    )
    record N(
        @O // o
        int p,
        @Q(${quotes}
            n
            ${quotes})
        int q
    ) {}

    @Q(${quotes}
        c
        ${quotes})
    String d = e
        ? ${quotes}
            f
            ${quotes}
        : ${quotes}
            g
              g${quotes}.h(${quotes}
            i
            ${quotes});
}
`);
});

test('preserves the first indentation inside a formatter-off region', async () => {
  const result = await formatFixture('spring-framework-TestContextManagerListenerExecutionOrderTests.java');
  expect(result).toContain('// @formatter:off\n\t\tassertThat(this.testContextManager.getTestExecutionListeners())');
});

test('keeps every comment and the code that a comment excludes', async () => {
  const source = `/* a */ class A // b
{ // c
int x = 1, /* d */ y; // e
// @formatter:off
int[]  m = { 1,0,
             0,1 };
// @formatter:on
// ultra-uni-ignore
int  z  = 1;
void e(@Alias("o") // o
@Name("p") int p, @Q("${'q'.repeat(50)}") @R final @S(1) @T String ${'r'.repeat(95)}) {}
void f(/* f */) { if (a) b(); // g
// h
else c(/* i */ 1, // j
2); /* k */
if (a) b();
else if (b) { }
// k2
else if (c) c(); // k3
switch (a) { default:
// m
}
switch (a) { default: ; // m2
}
int[] l = { 1, /*
*/
-1 };
switch (a) { default -> // n
b(); }
switch (a) { case 1: /* na */
// ultra-uni-ignore
case  2: b(); // nb
}
int[]  n = {
      // @formatter:off
      1,0
      // @formatter:on
}; }
@A(1) @B // o
String p = "${'p'.repeat(110)}".strip();
String q = this.${'q'.repeat(106)}.r(1);
String s = "a" + b // p
+ c;
enum E { C, D; // q
}
enum F {
// @formatter:off
G,  H;
// @formatter:on
int  i;
}
boolean g = h == 1 /* r */ ||
i == 2 || /* s */
i == 3;
@Nullable // t
String t;
int u, // u
v; // v
void w() {
do { x(); }
// w
while (y);
for (i = 0; i < j; i++, // x
j--) { } // y
// @formatter:off
a .b() // z
;
// @formatter:on
}
}
class B {
int  a;
void  f( ) {
// @formatter:off
x( ); }
int  b;
}
class  C { }
// l`;
  const expected = `/* a */ class A { // b
    // c
    int x = 1, /* d */ y; // e
    // @formatter:off
int[]  m = { 1,0,
             0,1 };
    // @formatter:on
    // ultra-uni-ignore
    int  z  = 1;

    void e(
        @Alias("o") // o
        @Name("p")
        int p,
        @Q("${'q'.repeat(50)}")
        @R
        final @S(1)
        @T String ${'r'.repeat(95)}
    ) {}

    void f(/* f */) {
        if (a)
            b(); // g
        // h
        else
            c(
                /* i */ 1, // j
                2
            ); /* k */
        if (a)
            b();
        else if (b) {}
        // k2
        else if (c)
            c(); // k3
        switch (a) {
            default:
                // m
        }
        switch (a) {
            default:
                ; // m2
        }
        int[] l = {
            1, /*
             */
            -1,
        };
        switch (a) {
            default ->
                // n
                b();
        }
        switch (a) {
            case 1: /* na */
            // ultra-uni-ignore
            case  2: b(); // nb
        }
        int[]  n = {
      // @formatter:off
      1,0
      // @formatter:on
};
    }

    @A(1)
    @B // o
    String p =
        "${'p'.repeat(110)}"
            .strip();
    String q =
        this.${'q'.repeat(106)}
            .r(1);
    String s =
        "a" + b // p
        + c;

    enum E {
        C,
        D, // q
    }

    enum F {
        // @formatter:off
G,  H;

        // @formatter:on
        int i;
    }

    boolean g = h == 1 /* r */ || i == 2 /* s */ || i == 3;
    @Nullable // t
    String t;
    int u, // u
        v; // v

    void w() {
        do {
            x();
        }
        // w
        while (y);
        for (
            i = 0;
            i < j;
            i++, // x
                j--
        ) {} // y
        // @formatter:off
a .b() // z
;
        // @formatter:on
    }
}

class B {
    int a;

    void  f( ) {
// @formatter:off
x( ); }
int  b;
}

class  C { }
// l
`;
  expect(await format(source)).toBe(expected);
  expect(await format(expected)).toBe(expected);
});

test('handles Java that is nested deeply or very long', async () => {
  // Beyond the depth that recursion can print, the layout stays.
  const nested = wrap(`${'('.repeat(20_000)}1${')'.repeat(20_000)}`);
  expect(await format(nested)).toBe(nested);
  const lambdas = await format(wrap(`${'f(a, x -> '.repeat(60)}1${')'.repeat(60)}`));
  expect(lambdas).toContain('f(a, x ->\n        f(a, x ->\n');
  expect(await format(wrap(`a${' + b'.repeat(20_000)}`))).toContain('\n        + b\n');
});

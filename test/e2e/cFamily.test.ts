import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { call } from '../helpers/worker';

async function format(language: string, source: string): Promise<unknown> {
  const { body } = await call('format', language, source);
  return (body as { result?: string }).result ?? body;
}

test.each([
  {
    title: 'C',
    language: 'c',
    source: `#include "z.h"
#include <a.h>
#define SQUARE(x) ((x)*(x))
#define SWAP(a,b) do{int t=a;a=b;\\
 b=t;}while(0)
#define PATH a/b  c
struct point{int x,y; // position
unsigned flags:3; /* bits */};
static const int primes[]={2,3,5,7,11,13,17,19,23,29,31,37,41,43,47,53,59,61,67,71,73,79,83,89,97,101,103,107,109,113};
static const struct option options[]={{"help",0,NULL,'h'},{"verbose",1,&verbose,1}};
int main(int argc,char**argv){
int i,*p=&i;
with_lock(p)
 i=0;
if(argc<2)return-1;else if(argc==3){i++;}else i=- -i;
switch(i){case 1:case 2:SWAP(i,*p);break;default:goto end;}
int sum=checksum_of_buffer(buffer_with_a_long_name,sizeof(buffer_with_a_long_name),INITIAL_SEED_OF_EVERY_CHECKSUM);
if((first_condition&&second_condition)||(third_condition&&!fourth_condition)||fifth_condition_with_a_longer_name>5){return(int)i;}
end:
return i*2+(a?b:c)/ *p;
}
`,
    formatted: `#include "z.h"
#include <a.h>
#define SQUARE(x) ((x) * (x))
#define SWAP(a, b) \\
  do { \\
    int t = a; \\
    a = b; \\
    b = t; \\
  } while (0)
#define PATH a/b  c
struct point {
  int x, y; // position
  unsigned flags : 3; /* bits */
};
static const int primes[] = {
  2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97, 101, 103, 107, 109,
  113
};
static const struct option options[] = {
  {"help", 0, NULL, 'h'},
  {"verbose", 1, &verbose, 1}
};
int main(int argc, char **argv) {
  int i, *p = &i;
  with_lock(p)
    i = 0;
  if (argc < 2)
    return -1;
  else if (argc == 3) {
    i++;
  } else
    i = - -i;
  switch (i) {
    case 1:
    case 2:
      SWAP(i, *p);
      break;
    default:
      goto end;
  }
  int sum = checksum_of_buffer(
    buffer_with_a_long_name,
    sizeof(buffer_with_a_long_name),
    INITIAL_SEED_OF_EVERY_CHECKSUM
  );
  if (
    (first_condition && second_condition) ||
    (third_condition && !fourth_condition) ||
    fifth_condition_with_a_longer_name > 5
  ) {
    return (int)i;
  }
end:
  return i * 2 + (a ? b : c) / *p;
}
`,
  },
  {
    title: 'C++',
    language: 'cpp',
    source: `namespace geometry{template<typename T,int N=3>class Shape:public Base<T>{public:Shape(int id,std::string name):id_(id),name_{std::move(name)}{}
int id()const{return id_;}
void stop(){LOCK(mutex_)
id_=0;}
Shape&operator=(const Shape&)=delete;
private:std::vector<std::vector<int> >grid_;std::map<int,std::set<T>>index_;};}
const char*text=R"(raw
   text)";
Processor::Processor(std::shared_ptr<Configuration>configuration,Logger&logger):configuration_(std::move(configuration)),logger_(logger){start();}
int main(){
for(const auto&[key,value]:table)cout<<key<<": "<<value<<endl;
std::cout<<"The first line of the output has "<<first_count<<" elements"<<std::endl<<"The second has "<<second_count<<std::endl;
std::sort(items.begin(),items.end(),[&](const Item&a,const Item&b){return a.score_of_the_item>b.score_of_the_item;});
auto total=orders.filter([](const Order&o){return o.paid;}).map([](const Order&o){return o.amount;}).reduce(0,std::plus<>());
using Slot=std::conditional_t<sizeof(Item)<24&&N>=8,Value<int>,Vector<std::set<int>>>;
bool ok=a<b&&c>d;x=a< ::b;
}
`,
    formatted: `namespace geometry {
template <typename T, int N = 3>
class Shape : public Base<T> {
public:
  Shape(int id, std::string name) : id_(id), name_{std::move(name)} {}
  int id() const { return id_; }
  void stop() {
    LOCK(mutex_)
    id_ = 0;
  }
  Shape &operator=(const Shape &) = delete;

private:
  std::vector<std::vector<int> > grid_;
  std::map<int, std::set<T>> index_;
};
}
const char *text = R"(raw
   text)";
Processor::Processor(std::shared_ptr<Configuration> configuration, Logger &logger)
  : configuration_(std::move(configuration)),
    logger_(logger) {
  start();
}

int main() {
  for (const auto &[key, value] : table)
    cout << key << ": " << value << endl;
  std::cout << "The first line of the output has " << first_count << " elements" << std::endl
    << "The second has " << second_count << std::endl;
  std::sort(items.begin(), items.end(), [&](const Item &a, const Item &b) {
    return a.score_of_the_item > b.score_of_the_item;
  });
  auto total = orders
    .filter([](const Order &o) { return o.paid; })
    .map([](const Order &o) { return o.amount; })
    .reduce(0, std::plus<>());
  using Slot = std::conditional_t<sizeof(Item) < 24 && N >= 8, Value<int>, Vector<std::set<int>>>;
  bool ok = a < b && c > d;
  x = a < ::b;
}
`,
  },
  {
    title: 'every arm of conditional directives that split statements',
    language: 'c',
    source: `#ifndef GUARD_H
#define GUARD_H
#ifdef OLD
int area(int width)
#else
int area(int width,int height)
#endif
{return width;}
#if defined(A)&&!defined(B)
int f(void){if(x){
#else
int f(void){if(y){
#endif
return 1;}
#ifdef C
else{return 2;}
#endif
return call(1,
#if D
2,
#endif
3);}
#if 0
it's not code   at all
#endif
#if STEP != 3
   Call step() 3 more   times
#endif
#endif // GUARD_H
`,
    formatted: `#ifndef GUARD_H
#define GUARD_H
#ifdef OLD
int area(int width)
#else
int area(int width, int height)
#endif
{
  return width;
}
#if defined(A) && !defined(B)
int f(void) {
  if (x) {
#else
int f(void) {
  if (y) {
#endif
    return 1;
  }
#ifdef C
  else {
    return 2;
  }
#endif
  return call(
    1,
#if D
    2,
#endif
    3
  );
}
#if 0
it's not code   at all
#endif
#if STEP != 3
   Call step() 3 more   times
#endif
#endif // GUARD_H
`,
  },
  {
    title: 'recent C++ and code with macros and comments in places that are easy to misread',
    language: 'cpp',
    source: `#define PUSH _Pragma("clang diagnostic push")
namespace app
{
#define ENTRY(id) { #id, id },
#define POINT(x) &(struct point){ x, 1 }
template<class T>concept Sized=requires(T v){{ T{v, 1} };{ v.size() } noexcept -> std::convertible_to<std::size_t>;};
struct Pool{void *operator new(size_t n);};
auto y=foo<a.b, c<T>>::value;
auto z=parse<options.strict>(y, 1);
PUSH
IGNORE("-Wall")

int run(){
if(done()) [[unlikely]] {stop();return 0;}
if(x)
{ // why
// The body starts here.
next();}
switch(y){case 1:{stop();}break;case 2:{stop();}[[fallthrough]];default:{}}
apply([](int) {});apply([] __device__(int &ref) { ref = 9; });
[this]<auto... I>(seq<I...>) {stop();}(all);
connection.on_close([&](std::shared_ptr<connection_interface> closed_connection, int /*code*/, std::string_view /*reason*/) {stop();next();});
out<<"a"<<std::endl<<"b"<<value_with_a_long_name<<std::endl<<"c"<<another_value_with_a_very_long_name_too;
}
}
`,
    formatted: `#define PUSH _Pragma("clang diagnostic push")
namespace app {
#define ENTRY(id) {#id, id},
#define POINT(x) &(struct point){x, 1}
template <class T>
concept Sized = requires(T v) {
  { T{v, 1} };
  { v.size() } noexcept -> std::convertible_to<std::size_t>;
};
struct Pool {
  void *operator new(size_t n);
};
auto y = foo<a.b, c<T>>::value;
auto z = parse<options.strict>(y, 1);
PUSH
IGNORE("-Wall")

int run() {
  if (done()) [[unlikely]] {
    stop();
    return 0;
  }
  if (x) { // why
    // The body starts here.
    next();
  }
  switch (y) {
    case 1: {
      stop();
    } break;
    case 2: {
      stop();
    } [[fallthrough]];
    default: {}
  }
  apply([](int) {});
  apply([] __device__(int &ref) { ref = 9; });
  [this]<auto... I>(seq<I...>) { stop(); }(all);
  connection.on_close(
    [&](std::shared_ptr<connection_interface> closed_connection, int /*code*/, std::string_view /*reason*/) {
      stop();
      next();
    }
  );
  out << "a" << std::endl
    << "b" << value_with_a_long_name << std::endl
    << "c" << another_value_with_a_very_long_name_too;
}
}
`,
  },
  {
    title: 'C++ code that can be a declaration or an expression',
    language: 'cpp',
    source: `import <boost/small_vector.hpp>;
#if HAS_INCLUDE(<filesystem>) && B
#endif
#define NAME(x) std::string_view{x}
template<class T>using V=Pick<sizeof(T)==4,int,Pick<sizeof(T)==8,long,void>>;
template<class T,EnableIf<is_a<T>()&&is_b<T>()>* =nullptr>void f(Pair<A,B> pair);
constexpr bool all=(true&&...&&is_c<T>::value);
using Large=std::enable_if_t<is_a<T>&&(sizeof(T)>4)>;
HOOK(int,run,(request*r,server*s))
template<class T>void f(T t)requires(sizeof(T)>1){{lock l(m);x();}y();}
void g(own<Config>&& =Config::make()){
check(low<value,value>high);
CHECK(events==std::vector<std::string>({"start_object()","key(pi)",
"number_float(3.141)","key(happy)",
"boolean(true)","key(name)"}));
out<<"a"<<
//b
"c";
}
`,
    formatted: `import <boost/small_vector.hpp>;
#if HAS_INCLUDE(<filesystem>) && B
#endif
#define NAME(x) std::string_view{x}
template <class T>
using V = Pick<sizeof(T) == 4, int, Pick<sizeof(T) == 8, long, void>>;
template <class T, EnableIf<is_a<T>() && is_b<T>()> * = nullptr>
void f(Pair<A, B> pair);
constexpr bool all = (true && ... && is_c<T>::value);
using Large = std::enable_if_t<is_a<T> && (sizeof(T) > 4)>;
HOOK(int, run, (request *r, server *s))
template <class T>
void f(T t) requires(sizeof(T) > 1) {
  {
    lock l(m);
    x();
  }
  y();
}

void g(own<Config> && = Config::make()) {
  check(low < value, value > high);
  CHECK(
    events ==
      std::vector<std::string>({
        "start_object()", "key(pi)",
        "number_float(3.141)", "key(happy)",
        "boolean(true)", "key(name)"
      })
  );
  out << "a"
    <<
    //b
    "c";
}
`,
  },
  {
    title: 'C macros in place of commas and statements',
    language: 'c',
    source: `#define LAST(a) g(a) \\

#define panic_on(a) ({if(a){halt(1);}})
static PyMethodDef methods[]={
MD5_COPY_METHODDEF
MD5_UPDATE_METHODDEF
{NULL,NULL},
// {"old", 1},
};
static PyObject*size(PyObject*Py_UNUSED(self),void*closure){
unsigned count=size_t&MASK;
typeof(*lines)*line;
if(a)
if(b)c();
else d();
else if(flags&MASK)e();
Py_BEGIN_ALLOW_THREADS
play(sound);
asm volatile("yield":::"memory");
asm("lock; cmpxchgl %2, %1\\n":"=q"(result_of_the_atomic_operation),"+m"(*pointer_to_value):"r"(new_value_of_the_pointer));
puts("relkind IN (" CppAsString2(RELKIND_RELATION) ", " CppAsString2(RELKIND_PARTITIONED_TABLE) ") ORDER BY relname DESC");
}
`,
    formatted: `#define LAST(a) g(a)

#define panic_on(a) \\
  ({ \\
    if (a) { \\
      halt(1); \\
    } \\
  })
static PyMethodDef methods[] = {
  MD5_COPY_METHODDEF
  MD5_UPDATE_METHODDEF
  {NULL, NULL},
  // {"old", 1},
};
static PyObject *size(PyObject *Py_UNUSED(self), void *closure) {
  unsigned count = size_t & MASK;
  typeof(*lines) *line;
  if (a)
    if (b)
      c();
    else
      d();
  else if (flags & MASK)
    e();
  Py_BEGIN_ALLOW_THREADS
  play(sound);
  asm volatile("yield" ::: "memory");
  asm(
    "lock; cmpxchgl %2, %1\\n"
    : "=q" (result_of_the_atomic_operation), "+m" (*pointer_to_value)
    : "r" (new_value_of_the_pointer)
  );
  puts(
    "relkind IN (" CppAsString2(RELKIND_RELATION) ", " CppAsString2(RELKIND_PARTITIONED_TABLE) ") ORDER BY relname DESC"
  );
}
`,
  },
])('lays out $title', async ({ language, source, formatted }) => {
  expect(await format(language, source)).toBe(formatted);
  expect(await format(language, source.replaceAll('\n', '\r\n').replace('raw\r\n', 'raw\n'))).toBe(formatted);
  expect(await format(language, formatted)).toBe(formatted);
});

test('keeps what a macro, a comment, or another language gives a meaning to its layout', async () => {
  const source = `#define VERSION 1.2-beta  3
#pragma  omp   parallel for
// clang-format off
int a[]={1,0,
         0,1};
// clang-format on
/* ultra-uni-ignore */
bool  b  =  c // why
  && d;
OPERATOR(->>, <=)
void f() {
  __asm {
     mov eax, 1
       int 3
  }
}
`;
  expect(await format('cpp', source)).toBe(source);
});

test('accepts successive loops in one variadic macro argument', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'ffmpeg-adpcm.c');
  expect(await format('c', readFileSync(file, 'utf8'))).toBeTypeOf('string');
});

test.each([
  ['a semicolon after a declaration', 'int main(void) {\n  int a = 5\n  return a;\n}\n'],
  ['a semicolon after a call', 'int main(void) {\n  puts("a")\n  return 0;\n}\n'],
  ['a value', 'int a = ;\n'],
  ['a brace', 'int main(void) {\n'],
  ['a semicolon after an assignment', 'void f(void) {\n  x = g(1)\n  y = 2;\n}\n'],
  ['a semicolon after a type', 'struct s {\n  int a;\n}\nint x;\n'],
  ['an operand', 'int x = (1 + );\n'],
  ['a semicolon after a cast', 'void f(void) {\n  x = (int)y\n  z = 1;\n}\n'],
  ['a semicolon in the braces of a condition', 'void f(void) {\n  if (a) { b() }\n}\n'],
  ['a semicolon before an unused value', 'void f(void) {\n  int n = 1\n  (void)x;\n}\n'],
  ['a semicolon before a type in capitals', 'void f(void) {\n  int n = 0\n  FILE *f;\n}\n'],
  ['a semicolon after an increment', 'void f(void) {\n  i++\n  j = 1;\n}\n'],
])('throws on C without %s', async (_, source) => {
  expect(await call('format', 'c', source)).toEqual({
    status: 400,
    body: { error: 'Cannot format code with syntax errors' },
  });
});

test.each([
  ['assembly before a brace', 'int f(int v) {\n  _asm mov eax, v\n  _asm bswap eax\n}\n'],
  [
    'an Objective-C class',
    '@interface Message () {\n @package\n  Storage *storage_;\n}\n- (void)merge:(Input *)input;\n@end\n',
  ],
  [
    'a namespace with an attribute',
    'namespace std VISIBILITY(default) {\ntemplate <typename T>\ninline typename enable_if<a, b>::type swap(T &x, T &y) {\n  x.swap(y);\n}\n}\n',
  ],
  ['a brace in the text for a macro', 'void f() {\n  SHADER(0, void main() {  );\n  SHADER(0, }              );\n}\n'],
])('accepts %s', async (_, source) => {
  expect(await call('format', 'cpp', source)).toEqual({ status: 200, body: { result: source } });
});

test('keeps code on the line of a comment for a linter', async () => {
  const source = `void f() {
  covered(first_argument_of_the_call, second_argument_of_the_call, third_argument_of_the_call, number_of_the_remaining_arguments_of_the_call); // NOLINT(readability)
  // NOLINTNEXTLINE
  covered(first_argument_of_the_call, second_argument_of_the_call, third_argument_of_the_call, number_of_the_remaining_arguments_of_the_call);
  other(first_argument_of_the_call, second_argument_of_the_call, third_argument_of_the_call, number_of_the_remaining_arguments_of_the_call);
}
`;
  const formatted = source.replace(
    / {2}other.*/,
    `  other(
    first_argument_of_the_call,
    second_argument_of_the_call,
    third_argument_of_the_call,
    number_of_the_remaining_arguments_of_the_call
  );`
  );
  expect(await call('format', 'cpp', source)).toEqual({ status: 200, body: { result: formatted } });
});

test('throws on an arm after #else', async () => {
  const source = '#if A\nint a;\n#else\nint b;\n#elif B\nint c;\n#endif\n';
  expect(await call('format', 'c', source)).toEqual({
    status: 400,
    body: { error: 'Unexpected #elif after #else' },
  });
});

test.each([
  ['parentheses', `int x = ${'('.repeat(5000)}1${')'.repeat(5000)};\n`],
  [
    'operators in nested parentheses',
    `int x = ${'(a || b && c | d ^ e & f == g < h << i + j * '.repeat(300)}1${')'.repeat(300)};\n`,
  ],
  ['blocks', `void f() {${'{'.repeat(5000)}${'}'.repeat(5000)}}\n`],
  ['else-if branches', `void f() {if (a) b();${'else if (a) b();'.repeat(5000)}}\n`],
  ['semicolons', `int x${';'.repeat(50_000)}\n`],
  ['comments on one line', `int x;${'/* a */'.repeat(20_000)}\n`],
])('formats thousands of %s', async (_, source) => {
  expect(await call('format', 'cpp', source)).toMatchObject({ status: 200 });
});

test.each(['int x =\n// todo', 'ptr->~', 'a.template', 'int x[] = {new <A, B>};', 'int x[] = {sizeof <A, B>};'])(
  'answers for the incomplete code %j',
  async (source) => {
    const { body } = await call('format', 'cpp', source);
    // The worker reports a trap as an error with another message.
    expect(body).toSatisfy(
      (answer: { error?: string; result?: string }) =>
        answer.result !== undefined || answer.error === 'Cannot format code with syntax errors'
    );
  }
);

test('keeps the carriage returns of a raw string', async () => {
  const source = 'const char *q = R"(a\r\nb)";\r\n';
  expect(await format('cpp', source)).toBe(source);
});

test('keeps a comment on two lines together before an access specifier', async () => {
  const source = readFileSync(path.join(import.meta.dirname, '../fixtures/oss/llvm-MachORelocation.h'), 'utf8');
  const formatted = await format('cpp', source);
  expect(formatted).toContain(`  int32_t r_value; // the value the item to be relocated is referring
                   // to.

public:`);
  expect(await format('cpp', String(formatted))).toBe(formatted);
});

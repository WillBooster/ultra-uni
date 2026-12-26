import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { call } from '../helpers/worker';

async function format(source: string): Promise<unknown> {
  const { body } = await call('format', 'go', source);
  return (body as { result?: string }).result ?? body;
}

// `gofmt` leaves every expected output here as it is.
const cramped = `package main
import ("os";"fmt"
"bufio")
type point struct{x,y int;name string "json:name" // shown
next *point}
const (a=1;long=2 /* two */
c=0XFF)
func add(a int,b int)int{return a+b}
func noop(){
}
func main(){

in:=bufio.NewScanner(os.Stdin);total:=0
for i:=0;i<10;i++{if in.Scan()&&i%2==0{total+=i*2+1}else{total--}}
switch{case total>3:

fmt.Println("big",total*(a+1),-total)
default: {fmt.Println("small")}

}
f:=func(){noop();noop()}
f()
m:=map[string]int{
"a":1,
"long key":2,// two
}
loop:for k,v:=range m{if v>1{break loop};_=k}
var p=&point{x:1,y:2};go p.move(1<<3|2,p.x*2)
}
func(p*point)move(dx,dy int)(err error){p.x+=dx;return}
`;
const spread = `package main

import (
	"bufio"
	"fmt"
	"os"
)

type point struct {
	x, y int
	name string "json:name" // shown
	next *point
}

const (
	a    = 1
	long = 2 /* two */
	c    = 0xFF
)

func add(a int, b int) int { return a + b }
func noop()                {}

func main() {
	in := bufio.NewScanner(os.Stdin)
	total := 0
	for i := 0; i < 10; i++ {
		if in.Scan() && i%2 == 0 {
			total += i*2 + 1
		} else {
			total--
		}
	}
	switch {
	case total > 3:
		fmt.Println("big", total*(a+1), -total)
	default:
		{
			fmt.Println("small")
		}
	}
	f := func() {
		noop()
		noop()
	}
	f()
	m := map[string]int{
		"a":        1,
		"long key": 2, // two
	}
loop:
	for k, v := range m {
		if v > 1 {
			break loop
		}
		_ = k
	}
	var p = &point{x: 1, y: 2}
	go p.move(1<<3|2, p.x*2)
}

func (p *point) move(dx, dy int) (err error) {
	p.x += dx
	return
}
`;
const documented = `//go:build linux
// +build linux

//Package p does things:
//   * one
//   * two
package p

/*
#include <stdio.h>


   int  twice(int x) { return x*2; }
*/
import "C"
import _ "embed"

//go:embed  data.txt
var data string

//  Twice   returns x*2.
//go:noinline
//nolint:all
func Twice(x int) int { return int(C.twice(C.int(x))) }

func ExampleTwice() {
fmt.Println(Twice(2)) /* a */ // b
  // Output:
  //   4
}
`;
const documentedLikeGofmt = `//go:build linux
// +build linux

// Package p does things:
//   - one
//   - two
package p

/*
#include <stdio.h>


   int  twice(int x) { return x*2; }
*/
import "C"
import _ "embed"

//go:embed  data.txt
var data string

// Twice   returns x*2.
//
//go:noinline
//nolint:all
func Twice(x int) int { return int(C.twice(C.int(x))) }

func ExampleTwice() {
	fmt.Println(Twice(2)) /* a */ // b
	// Output:
	//   4
}
`;
const wide = `package p

func (s *server) handleRequest(ctx context.Context, request *http.Request, writer http.ResponseWriter, options ...Option) (result *Response, err error) {
	if request.Method == http.MethodPost && request.ContentLength > maximumLength && !options.allowsLargeRequests() || request.Body == nil {
		return nil, fmt.Errorf("request %s from %s is too large: %d > %d", request.URL, request.RemoteAddr, request.ContentLength, maximumLength)
	}
	isAllowed := request.Method == http.MethodPost && request.ContentLength > maximumLength && !options.allowsLargeRequests()
	message := "the first part of a long message " + strconv.Itoa(request.ContentLength) + " and the second part of the message " + request.URL.String()
	users := query.Where("name = ?", request.FormValue("name")).Where("age > ?", minimumAge).OrderBy("created_at").Limit(pageSize)
	primes := []int{2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97, 101, 103, 107, 109, 113}
	group.Go(func(ctx context.Context) error { return s.store.Save(ctx, request.FormValue("name"), request.FormValue("address"), isAllowed) })
	x := "https://example.com/a/very/long/address/that/no/line/break/can/make/any/shorter/because/it/is/one/string/without/spaces"
	return s.respond(ctx, writer, &Response{Status: http.StatusOK, Message: message, Users: users, Primes: primes, X: x}) // a comment that is also long and does not count
	_ = client.Get(ctx, "/a/long/path/that/no/line/break/makes/shorter", anotherArgument, "https://example.com/users/profile") // see http://a.b
	_ = client.Get(ctx, "/a/long/path/that/no/line/break/makes/shorter", anotherArgument, "https://example.com/users/profile") //nolint:lll
}
`;
const broken = `package p

func (s *server) handleRequest(
	ctx context.Context,
	request *http.Request,
	writer http.ResponseWriter,
	options ...Option,
) (result *Response, err error) {
	if request.Method == http.MethodPost && request.ContentLength > maximumLength && !options.allowsLargeRequests() || request.Body == nil {
		return nil, fmt.Errorf(
			"request %s from %s is too large: %d > %d",
			request.URL,
			request.RemoteAddr,
			request.ContentLength,
			maximumLength,
		)
	}
	isAllowed := request.Method == http.MethodPost &&
		request.ContentLength > maximumLength &&
		!options.allowsLargeRequests()
	message := "the first part of a long message " + strconv.Itoa(request.ContentLength) +
		" and the second part of the message " + request.URL.String()
	users := query.Where("name = ?", request.FormValue("name")).
		Where("age > ?", minimumAge).
		OrderBy("created_at").
		Limit(pageSize)
	primes := []int{
		2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97, 101, 103, 107,
		109, 113,
	}
	group.Go(func(ctx context.Context) error {
		return s.store.Save(ctx, request.FormValue("name"), request.FormValue("address"), isAllowed)
	})
	x := "https://example.com/a/very/long/address/that/no/line/break/can/make/any/shorter/because/it/is/one/string/without/spaces"
	return s.respond(ctx, writer, &Response{
		Status:  http.StatusOK,
		Message: message,
		Users:   users,
		Primes:  primes,
		X:       x,
	}) // a comment that is also long and does not count
	_ = client.Get(
		ctx,
		"/a/long/path/that/no/line/break/makes/shorter",
		anotherArgument,
		"https://example.com/users/profile",
	) // see http://a.b
	_ = client.Get(ctx, "/a/long/path/that/no/line/break/makes/shorter", anotherArgument, "https://example.com/users/profile") //nolint:lll
}
`;

test.each([
  { name: 'cramped code', source: cramped, expected: spread },
  { name: 'comments, directives, and cgo', source: documented, expected: documentedLikeGofmt },
  { name: 'long lines', source: wide, expected: broken },
])('lays out $name', async ({ source, expected }) => {
  expect(await format(source)).toBe(expected);
  expect(await format(expected)).toBe(expected);
  expect(await format(`\uFEFF${source.replaceAll('\n', '\r\n')}`)).toBe(expected);
});

test('formats documentation above a declaration and leaves the inline comment alone', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'media-sort-search.go');
  const output = await format(readFileSync(file, 'utf8'));
  expect(output).toContain(
    '// lock protects the cache/inflight maps\nvar lock sync.Mutex\nvar cache = map[string]Result{} //TODO(jpillora)'
  );
});

test('gives the arrow of nested channels to the leftmost one', async () => {
  const types = [
    'chan<- chan error',
    'chan<- chan<- chan int',
    'chan (<-chan int)',
    'chan<- <-chan int',
    '<-chan chan<- int',
  ];
  const source = `package p\n\n${types.map((type) => `var c ${type}`).join('\n\n')}\n`;
  expect(await format(source)).toBe(source);
});

test('breaks a line whose lists are too long only together', async () => {
  const start = 'func fetch(sources []profileSource, tool plugin.ObjTool, transport http.RoundTripper';
  const end = ') (*profile.Profile, *profile.Profile, plugin.MappingSources, plugin.MappingSources, bool, error) {}';
  expect(await format(`package p\n\n${start}, fetcher plugin.Fetcher, ui plugin.UI${end}\n`)).toBe(`package p

func fetch(
\tsources []profileSource,
\ttool plugin.ObjTool,
\ttransport http.RoundTripper,
\tfetcher plugin.Fetcher,
\tui plugin.UI,
) (*profile.Profile, *profile.Profile, plugin.MappingSources, plugin.MappingSources, bool, error) {
}
`);
});

test('keeps the comment that names an argument beside it when the line breaks', async () => {
  const command = "append(ldArgs, '-dT', 'ld-script', '-o', outputPath)".replaceAll("'", '"');
  const source = `package p\n\nvar x = NewMappedFileRunner(ld, mappedInputs, path).Run( /* stdin= */ nil, /* args= */ ${command})\n`;
  expect(await format(source)).toBe(`package p

var x = NewMappedFileRunner(ld, mappedInputs, path).Run(
\t/* stdin= */ nil,
\t/* args= */ ${command},
)
`);

  const names = ['a', 'b'].map((name) => name.repeat(60));
  expect(await format(`package p\n\nvar x = f( /* a= */ ${names[0]} /* b= */, ${names[1]})\n`)).toBe(
    `package p\n\nvar x = f(\n\t/* a= */ ${names[0]},\n\t/* b= */ ${names[1]},\n)\n`
  );
});

test('fills each line of the values of a case', async () => {
  const values = Array.from({ length: 6 }, (_, index) => `ssa.OpAMD64MOVQstoreconst${index}`);
  const all = values.join(', ');
  const start = values.slice(0, 4).join(', ');
  const end = values.slice(4).join(', ');
  expect(await format(switchCase([all, all]))).toBe(switchCase([start, end, start, end]));
});

test('breaks a long declaration in a case', async () => {
  const names = ['a', 'b'].map((name) => name.repeat(60));
  const before = '1:\n\t\tx := f(';
  expect(await format(switchCase([`${before}${names.join(', ')})\n\tdefault`]))).toBe(
    switchCase([`${before}\n\t\t\t${names.join(',\n\t\t\t')},\n\t\t)\n\tdefault`])
  );
});

test.each(['//lint:ignore SA1019 no other way', '// #nosec G107'])('keeps the line below %s', async (comment) => {
  const argument = 'a'.repeat(120);
  const source = `package p\n\n${comment}\nfunc f() { g(); h() }\n\n${comment}\nvar x = f(${argument}, b)\n\nvar y = f(func() { g(); h() }) //nolint:errcheck // unused\n`;
  expect(await format(source)).toBe(source);
});

test('breaks the line below documentation with a colon in a word', async () => {
  const names = ['a', 'b'].map((name) => name.repeat(60));
  const before = 'package p\n\n// localhost:8080 or a host name.\nvar x = f(';
  expect(await format(`${before}${names.join(', ')})\n`)).toBe(`${before}\n\t${names.join(',\n\t')},\n)\n`);
});

test('breaks a long call after a short sum', async () => {
  const names = ['a', 'b'].map((name) => name.repeat(60));
  expect(await format(`package p\n\nvar x, y = a + 1, f(${names.join(', ')})\n`)).toBe(
    `package p\n\nvar x, y = a + 1, f(\n\t${names.join(',\n\t')},\n)\n`
  );
});

test('does not align columns that would fill the memory', async () => {
  const source = `package p\n\ntype T struct {\n\t${'F'.repeat(12_000)} int\n${'\t_ int\n'.repeat(12_000)}}\n`;
  expect(await format(source)).toBe(source);
});

test('does not indent lines that would fill the memory', async () => {
  const depth = 450;
  const source = `package p\n\nfunc f() {\n${'{'.repeat(depth)}\n${'x++\n'.repeat(12_000)}${'}'.repeat(depth)}\n}\n`;
  expect(await format(source)).toBe(source);
});

function switchCase(lines: string[]): string {
  return `package p\n\nfunc f() {\n\tswitch x {\n\tcase ${lines.join(',\n\t\t')}:\n\t}\n}\n`;
}

test('keeps line breaks that end a statement apart from those that do not', async () => {
  const source = 'package p\n\nfunc f() int {\n\tx := a.\n\t\tb(1,\n\t\t\t2)\n\tx\n\t-y\n\treturn\n\t1 +\n\t\tx\n}\n';
  expect(await format(source)).toBe(source);
});

test('refuses code with syntax errors', async () => {
  expect(await call('format', 'go', 'package p\n\nfunc f() { a( }\n')).toMatchObject({ status: 400 });
});

test.each([
  ['var x = ', '(', '1', ')'],
  ['var x = ', '[]T{', '1', '}'],
  ['var x = ', 'f(', '1', ')'],
  ['var x = ', 'func() { ', '', ' }()'],
  ['type T[P *', '(', 'A', ')'],
])('survives endless nesting in %s%s', { timeout: 60_000 }, async (start, open, content, close) => {
  const end = start.startsWith('type') ? ',] int' : '';
  const source = `package p\n\n${start}${open.repeat(20_000)}${content}${close.repeat(20_000)}${end}\n`;
  expect(await call('format', 'go', source)).toMatchObject({ status: 200 });
});

test('breaks long case lists and spaces long products of calls', { timeout: 60_000 }, async () => {
  const cases = `package p\n\nfunc f() { switch x { case ${'/*c*/1,'.repeat(65_536)}2: } }\n`;
  expect(await format(cases)).toContain(',\n\t\t/*c*/ 1');
  const product = `package p\n\nvar x = ${'f()*'.repeat(32_768)}1\n`;
  expect(await format(product)).toContain('f() * f() * f()');
});

test('takes linear time for long comments and constraints', { timeout: 60_000 }, async () => {
  for (const comment of [
    `//go:build ${'a || '.repeat(30_000)}b\n\n`,
    `${'// +build a\n'.repeat(30_000)}\n`,
    `// ${'word '.repeat(50_000)}end\n`,
    `// ${'http://a.b/('.repeat(20_000)}\n`,
  ]) {
    expect(await format(`${comment}package p\n`)).toBe(`${comment}package p\n`);
  }
  const line = `package p\n\nfunc f() { a(); b() }${' // a'.repeat(100_000)}\n`;
  expect(await format(line)).toBe(line.replace('{ a(); b() }', '{\n\ta()\n\tb()\n}'));
  expect(await format(`package p\n\nvar x = f(${'/*c*/a, '.repeat(50_000)}b)\n`)).toContain('/*c*/ a,\n');
  expect(await format(`package p\n\nvar x = ${'/*c*/a+'.repeat(50_000)}b\n`)).toContain('/*c*/ a +\n\t/*c*/ a');
});

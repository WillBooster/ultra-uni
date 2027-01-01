use crate::{lint, lint_source};

/// The lines on which `rule` reports `source`.
fn lines(language: &str, source: &str, rule: &str) -> Vec<u32> {
    lint_source(language, source, &lint::Options::default())
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic.rule == rule)
        .map(|diagnostic| diagnostic.start.line)
        .collect()
}

#[track_caller]
fn assert_lines(language: &str, source: &str, rule: &str, expected: &[u32]) {
    assert_eq!(
        lines(language, source, rule),
        expected,
        "{language}: {source}"
    );
}

const ELIDED: &str = "elided-code";
const SWALLOWED: &str = "swallowed-error";
const BIDI: &str = "bidirectional-unicode";

#[test]
fn reports_elisions_in_every_language_with_comments() {
    let slashes = "// ... existing code ...\n";
    for language in [
        "c",
        "cpp",
        "csharp",
        "dart",
        "dunlin",
        "go",
        "java",
        "javascript",
        "json5",
        "jsonc",
        "json",
        "kotlin",
        "less",
        "rust",
        "scss",
        "tsx",
        "typescript",
        "zig",
    ] {
        assert_lines(language, slashes, ELIDED, &[1]);
    }
    for language in ["graphql", "python", "ruby", "yaml"] {
        assert_lines(language, "# ... existing code ...\n", ELIDED, &[1]);
    }
    let page = "<p>\n<!-- ... rest of the content ... -->\n</p>\n";
    for language in ["html", "markdown", "php", "jsp"] {
        assert_lines(language, page, ELIDED, &[2]);
    }
    assert_lines(
        "vue",
        "<template>\n<!-- ... other elements ... -->\n</template>\n",
        ELIDED,
        &[2],
    );
    assert_lines("css", "/* ... existing styles ... */\n", ELIDED, &[1]);
    assert_lines(
        "haskell",
        "-- ... existing code ...\n{- ... other functions ... -}\n",
        ELIDED,
        &[1, 2],
    );
    assert_lines("php", "<?php\n# ... existing code ...\n", ELIDED, &[2]);
    assert_lines(
        "jsp",
        "<%-- ... existing code ... --%>\n<%\n// ... existing code ...\n%>",
        ELIDED,
        &[1, 3],
    );
}

const SUPPRESSED: &str =
    "// eslint-disable-next-line constant-assertion\nexpect(1).toBe(1);\nexpect(1).toBe(1);\n";

#[test]
fn reports_elisions_in_scripts_and_styles_of_markup() {
    let source = "<script>\n// ... existing code ...\ntry { a() } catch {}\n</script>\n<style>\n/* ... other styles ... */\n</style>\n";
    for language in ["html", "vue"] {
        assert_lines(language, source, ELIDED, &[2, 6]);
        assert_lines(language, source, "no-empty", &[3]);
        let source = format!("<script>\n{SUPPRESSED}</script>\n");
        assert_lines(language, &source, "constant-assertion", &[4]);
    }
    assert_lines("typescript", SUPPRESSED, "constant-assertion", &[3]);
}

#[test]
fn reports_the_ways_to_write_an_elision() {
    for text in [
        "... existing code",
        "…existing code…",
        "existing code...",
        "...rest of the code",
        "... rest of your component ...",
        "... (rest of the function unchanged)",
        "[rest of the file unchanged]",
        "rest of the code remains the same",
        "The rest of the implementation stays the same.",
        "Rest of your code here",
        "rest of the code",
        "Existing code remains unchanged",
        "Keep the rest of the code unchanged",
        "... keep existing code ...",
        "... other user routes ...",
        "... existing imports and setup ...",
        "... same as before ...",
        "... code omitted for brevity ...",
        "Other methods omitted for brevity",
        "... implementation ...",
        "... unchanged ...",
        "... other blob animations ...",
        "... rest of the code for account creation",
    ] {
        assert_lines("javascript", &format!("a();\n// {text}\n"), ELIDED, &[2]);
    }
    let nested = "function f() { /* ... existing code ... */ }\nconst a = {\n  b: 1, // ... other options\n};\nconst v = <p>{/* ... other items ... */}</p>;\n";
    assert_lines("tsx", nested, ELIDED, &[1, 3, 5]);
}

#[test]
fn accepts_prose_examples_and_plain_dots() {
    for source in [
        "// ...\n",
        "// ... and so on\n",
        "// Loading existing config...\n",
        "// Existing code\n",
        "// Handle the rest of the arguments\n",
        "// the other fields are required\n",
        "// Skip the header, then read\n// ... the rest of the code\n",
        "// Usage:\n//   // ... existing code ...\n",
        "/** ... existing code ... */\n",
        "/**\n * @example\n * // ... existing code ...\n */\n",
        "const prompt = `// ... existing code ...`;\n",
        "const text = '... existing code ...';\n",
        "call(args); // rest of the arguments\n",
        "call({ id: 1, /* ... rest of transfer ... */ });\n",
    ] {
        assert_lines("typescript", source, ELIDED, &[]);
    }
    assert_lines(
        "markdown",
        "```js\n// ... existing code ...\n```\n",
        ELIDED,
        &[],
    );
    assert_lines(
        "python",
        "def f():\n    \"\"\"\n    # ... existing code ...\n    \"\"\"\n    ...\n",
        ELIDED,
        &[],
    );
    assert_lines(
        "rust",
        "/// ... existing code ...\nfn f() {}\n",
        ELIDED,
        &[],
    );
}

#[test]
fn reports_handlers_that_discard_the_error() {
    for (language, source, expected) in [
        (
            "c",
            "void f() {\n  __try { a(); }\n  __except (1) {}\n}\n",
            &[3][..],
        ),
        (
            "cpp",
            "void f(std::exception_ptr b) {\n  c([](std::exception_ptr b) { try { a(); } catch (...) {} });\n  try { a(); } catch (const std::exception& e) {\n  }\n}\n",
            &[2, 3],
        ),
        (
            "csharp",
            "class A { void F() {\n  try { a(); } catch { }\n  try { a(); } catch (Exception e) {\n  }\n} }\n",
            &[2, 3],
        ),
        (
            "dart",
            "void f() {\n  try { a(); } catch (e) {}\n  try { a(); } on Exception {}\n}\n",
            &[2, 3],
        ),
        (
            "go",
            "package a\nfunc f() {\n  err := g()\n  if err != nil {\n  }\n  defer func() { recover() }()\n}\n",
            &[4, 6],
        ),
        (
            "haskell",
            "module A where\nf = g `catch` \\(_ :: SomeException) -> return ()\nh = handle (\\(SomeException _) -> pure ()) g\n",
            &[2, 3],
        ),
        (
            "java",
            "class A { void f() {\n  try { a(); } catch (IOException e) {}\n  try { a(); } catch (A | Exception e) { ; }\n} }\n",
            &[2, 3],
        ),
        (
            "jsp",
            "<p>\n<% try { a(); } catch (Exception e) {\n} %>\n<%! void f() {\n  try { a(); } catch (Exception e) {}\n} %>\n",
            &[2, 5],
        ),
        (
            "kotlin",
            "fun f() {\n  try { a() } catch (e: Exception) {}\n}\n",
            &[2],
        ),
        (
            "php",
            "<?php\ntry { a(); } catch (\\Exception $e) {}\n",
            &[2],
        ),
        (
            "python",
            "try:\n    a()\nexcept:\n    pass\ntry:\n    a()\nexcept (A, Exception) as e:\n    ...\n",
            &[3, 7],
        ),
        (
            "php",
            "<?php\ntry { a(); } catch (Exception $e) {}\ntry { a(); } catch (Exception $e) { b($e); }\n",
            &[2],
        ),
        (
            "ruby",
            "begin\n  a\nrescue => e\nend\ndef f\n  a\nrescue StandardError\nensure\n  b\nend\n",
            &[3, 7],
        ),
        (
            "rust",
            "fn f() {\n  if let Err(_) = a() {}\n  match a() { Ok(b) => c(b), Err(_) => {} }\n  match a() { Ok(b) => c(b), Err(_e) => () }\n}\n",
            &[2, 3, 4],
        ),
        (
            "zig",
            "fn f() void {\n  a() catch {};\n  a() catch |err| {};\n}\n",
            &[2, 3],
        ),
    ] {
        assert_lines(language, source, SWALLOWED, expected);
    }
    for language in ["javascript", "typescript", "tsx"] {
        let source = "try { a() } catch {}\ntry { a() } catch (e) {\n  ;\n} finally { b() }\ntry { const b = await a(); await c(b); d(b) } catch {}\nlet e;\ntry { e = JSON.parse(a) } catch {}\ntry { if (a) b() } catch {}\ntry { c[a] = b() } catch {}\nd(c);\ntry { f = b.f() } catch {}\nf = 1;\n";
        assert_lines(language, source, "no-empty", &[1, 2, 5, 7, 8, 9, 11]);
    }
}

#[test]
fn accepts_handlers_that_say_why_they_discard_the_error() {
    for (language, source) in [
        (
            "c",
            "void f() {\n  __try { a(); }\n  __except (1) { /* probing */ }\n  __try { a(); }\n  __except (EXCEPTION_CONTINUE_EXECUTION) {}\n  __try { a(); }\n  __except (b()) {}\n}\n",
        ),
        (
            "cpp",
            "void f() {\n  try { a(); } catch (const not_found&) {}\n  try { a(); } catch (...) { b(); }\n}\n",
        ),
        (
            "cpp",
            "void A::CloseQuietly(b* c) noexcept {\n  try { a(); } catch (...) {}\n  b([](int c) { try { a(); } catch (...) {} });\n}\nauto swallow = [](auto b) { try { a(); } catch (...) {} };\n",
        ),
        (
            "dart",
            "void closeQuietly() {\n  try { a(); } catch (e) {}\n}\nclass A {\n  void closeQuietly() {\n    try { a(); } catch (e) {}\n  }\n}\n",
        ),
        (
            "csharp",
            "class A { void F() {\n  try { a(); } catch (OperationCanceledException) {}\n  try { a(); } catch (Exception e) when (b) {}\n} }\n",
        ),
        (
            "dart",
            "void f() {\n  try { a(); } catch (_) {}\n  try { a(); } on FormatException catch (e) {}\n}\n",
        ),
        (
            "go",
            "package a\nfunc f() {\n  if err := g(); err != nil { // the file is gone\n  }\n  if x != nil {}\n}\n",
        ),
        (
            "java",
            "class A { void f() {\n  try { a(); } catch (Exception ignored) {}\n  try { a(); fail(); } catch (Exception e) {}\n  try { a(); } catch (NumberFormatException e) {}\n} }\n",
        ),
        (
            "jsp",
            "<% try { a(); } catch (Exception e) { %>\n<p>Failed</p>\n<% } %>\n",
        ),
        (
            "kotlin",
            "fun f() {\n  try { a() } catch (_: Exception) {}\n}\n",
        ),
        (
            "php",
            "<?php\nfunction f() {\n  try { a(); } catch (\\Exception $e) {}\n  return $e;\n}\n",
        ),
        (
            "python",
            "try:\n    a()\nexcept Exception:  # offline\n    pass\ntry:\n    a()\nexcept KeyError:\n    pass\n",
        ),
        (
            "python",
            "def f():\n    \"\"\"Best-effort cleanup.\"\"\"\n    try:\n        a()\n    except Exception:\n        pass\n",
        ),
        (
            "ruby",
            "begin\n  a\nrescue\n  # offline\nend\nbegin\n  require 'b'\nrescue LoadError\nend\n",
        ),
        (
            "php",
            "<?php\ntry {\n  a();\n} catch (\\B\\Exception\\NotFound $e) {\n}\n",
        ),
        (
            "ruby",
            "begin\n  a\nrescue => error\nend\nb(error)\nbegin\n  a\nrescue => @error\nend\n",
        ),
        (
            "ruby",
            "begin\n  a\nrescue B => e\n  begin\n    c\n  rescue\n  end\n  fail e\nend\n",
        ),
        (
            "ruby",
            "begin\n  transaction do\n    raise\n  end\nrescue\nend\nbegin\n  return a\nrescue\nend\nb\n",
        ),
        (
            "rust",
            "fn f() {\n  match a() { Ok(b) => c(b), Err(A::B) => d(), Err(_) => {} }\n  if let Err(A::B) = a() {}\n  match a() { Err(_) => {} _ => panic!(\"no error\") }\n}\n",
        ),
        (
            "zig",
            "fn f() void {\n  a() catch {}; // no terminal\n  _ = a() catch {};\n  defer a() catch {};\n  defer {\n    a() catch {};\n  }\n  if (b) {\n    a() catch {};\n    @panic(\"c\"); // d\n  }\n  a.writer.print(b) catch {};\n  unexpected(err) catch {};\n  a.deleteFile(b) catch {};\n  a.setColor(b) catch {};\n  stderr.flush() catch {};\n  io.sleep(1) catch {};\n  if (a()) |b| c(b) else |_| {}\n}\n",
        ),
    ] {
        assert_lines(language, source, SWALLOWED, &[]);
    }
    for source in [
        "try {\n  a();\n} catch (e) {\n  try {\n    close();\n  } catch {}\n  throw e;\n}\n",
        "let a = {};\ntry {\n  a = JSON.parse(b);\n} catch {}\nc(a);\n",
        "function a(b) {\n  if (b) {\n    try {\n      b = JSON.parse(b);\n    } catch {}\n    c(b);\n  }\n}\n",
        "try {\n  a.b = String(a.b);\n} catch {}\nc(a);\n",
        "try {\n  a.b = read();\n} catch {}\nc(a.b);\n",
        "let a = {};\ntry {\n  a = read();\n} catch {}\na = b(a);\n",
        "let a = false;\ntry {\n  b({ get c() { a = true } });\n} catch {}\nd(a);\n",
        "for (const a of b) {\n  try {\n    c(a);\n    return;\n  } catch {}\n}\nd();\n",
        "// Ignore errors.\ntry { a() } catch {}\ntry { b() } catch {}\ntry { c() } catch {}\n",
        "let a;\ntry {\n  const b = read();\n  if (b) {\n    a = b;\n  }\n} catch {}\nc(a);\n",
        "function a() {\n  try {\n    return new XMLHttpRequest();\n  } catch {}\n}\n",
        "const closeQuietly = () => {\n  try { a() } catch {}\n};\n",
        "exports.tryClose = function () {\n  try { a() } catch {}\n};\n",
        "const a = { closeQuietly: function () {\n  try { a() } catch {}\n} };\n",
        "class A {\n  closeQuietly = () => {\n    try { a() } catch {}\n  };\n}\n",
        "function closeQuietly(a) {\n  try {\n    a.close();\n  } catch {}\n}\n",
        "try {\n  a();\n  /*eslint no-empty:0*/\n} catch (e) {}\n",
        "for (const a of b) {\n  try {\n    c(a);\n  } catch {}\n} // ignore\n",
        "try { a() } catch { /* offline */ }\n",
        "try { a() } catch {} // offline\n",
        "// Ignore a missing file.\ntry { a() } catch {}\n",
        "try {\n  // This can throw in Safari.\n  a()\n} catch {}\n",
        "function f() { try { return a() } catch {}\n  return b;\n}\n",
        "for (const a of b) { try { return c(a) } catch {} }\n",
        "try { a(() => { throw b }) } catch {}\n",
        "if (a) {} else {}\n",
        "// eslint-disable-next-line no-empty\ntry { a() } catch {}\n",
        "a().catch(() => {});\n",
    ] {
        assert_lines("typescript", source, "no-empty", &[]);
        assert_lines("typescript", source, SWALLOWED, &[]);
    }
}

#[test]
fn accepts_handlers_in_loops_that_retry() {
    for (language, page, caught) in [
        (
            "c",
            "void f() { @ }",
            "__try { a(); d = 1; } __except (1) {}",
        ),
        (
            "cpp",
            "void f() { @ }",
            "try { a(); d = true; } catch (...) {}",
        ),
        (
            "csharp",
            "class A { void F() { @ } }",
            "try { a(); d = true; } catch (Exception e) {}",
        ),
        (
            "dart",
            "void f() { @ }",
            "try { a(); d = true; } catch (e) {}",
        ),
        (
            "java",
            "class A { void f() { @ } }",
            "try { a(); d = true; } catch (Exception e) {}",
        ),
        (
            "javascript",
            "function f() { @ }",
            "try { a(); d = true; } catch {}",
        ),
        (
            "jsp",
            "<% @ %>",
            "try { a(); d = true; } catch (Exception e) {}",
        ),
        (
            "kotlin",
            "fun f() { @ }",
            "try { a(); d = true } catch (e: Exception) {}",
        ),
        (
            "php",
            "<?php function f() { @ }",
            "try { a(); $d = true; } catch (Exception $e) {}",
        ),
        (
            "tsx",
            "function f() { @ }",
            "try { a(); d = true; } catch {}",
        ),
        (
            "typescript",
            "function f() { @ }",
            "try { a(); d = true; } catch {}",
        ),
    ] {
        let rule = if crate::js::supports(language) {
            "no-empty"
        } else {
            SWALLOWED
        };
        let name = if language == "php" { "$d" } else { "d" };
        for (code, expected) in [
            (format!("while (!{name}) {{ {caught} }}"), &[][..]),
            (format!("do {{ {caught} }} while (!{name});"), &[]),
            (format!("for (; !{name}; ) {{ {caught} }}"), &[]),
            (format!("for (; b(); c({name})) {{ {caught} }}"), &[]),
            (format!("while (b()) {{ {caught} }}"), &[1]),
        ] {
            // Kotlin has only loops over collections with this keyword.
            if language != "kotlin" || !code.starts_with("for") {
                assert_lines(language, &page.replace('@', &code), rule, expected);
            }
        }
    }
    let python = "def f():\n  d = False\n  while not d:\n    try:\n      a()\n      d = True\n    except Exception:\n      pass\n";
    assert_lines("python", python, SWALLOWED, &[]);
    for source in [
        "d = false\nuntil d\n  begin\n    a\n    d = true\n  rescue\n  end\nend\n",
        "d = false\nbegin\n  begin\n    a\n    d = true\n  rescue\n  end\nend while !d\n",
    ] {
        assert_lines("ruby", source, SWALLOWED, &[]);
    }
}

/// Without the limit, the time for code like this grows with the square of its depth or faster.
#[test]
fn skips_mistakes_in_very_deep_code() {
    for (mistake, rule) in [
        ("try { b() } catch {}", "no-empty"),
        ("// ... existing code ...", ELIDED),
    ] {
        let source = format!("if (a) {{\n{mistake}\n}} else ").repeat(1000) + "{}\n";
        let count = lines("javascript", &source, rule).len();
        assert!((10..=200).contains(&count), "{rule}: {count}");
    }
}

#[test]
fn reports_bidirectional_controls_in_every_language() {
    for language in crate::supported_languages() {
        let source = "a \u{202E} b\n";
        assert_lines(&language, source, BIDI, &[1]);
        assert_lines(&language, "a \u{2066}b\n", BIDI, &[1]);
    }
}

#[test]
fn reports_the_published_attacks() {
    for (language, source, expected) in [
        (
            "c",
            "/*\u{202E} } \u{2066}if (isAdmin)\u{2069} \u{2066} begin admins only */\nint a;\n",
            &[1][..],
        ),
        (
            "python",
            "def f():\n    ''' Subtract \u{2067}''' ;return\n",
            &[2],
        ),
        (
            "javascript",
            "if (level != \"user\u{202E} \u{2066}// Check if admin\u{2069} \u{2066}\") {\n}\n",
            &[1],
        ),
        (
            "javascript",
            "const a = '\u{2067}' + b + '\u{2069}';\n",
            &[1],
        ),
    ] {
        assert_lines(language, source, BIDI, expected);
    }
}

#[test]
fn reports_invisible_characters_in_markup_once() {
    for language in ["php", "jsp"] {
        let source =
            "<!-- a -->\n<p>a\u{202E}b</p>\n<script>\n// ... existing code ...\n</script>\n";
        assert_lines(language, source, BIDI, &[2]);
        assert_lines(language, source, ELIDED, &[4]);
        let source = "<!-- a -->\n<p>\u{E0041}b</p>\n";
        assert_lines(language, source, "invisible-tag-characters", &[2]);
    }
}

#[test]
fn reports_controls_around_tags_and_scripts_of_pages() {
    for (language, server) in [("php", "<?= $a ?>"), ("jsp", "<%= a %>")] {
        for markup in [
            "<OPENb>a</b>CLOSE",
            "OPEN<b>a</b>CLOSE",
            "<p>OPENa</p><p>bCLOSE</p>",
            "OPEN<script>f();</script>CLOSE",
            "<script>/*OPEN*/ f(); /*CLOSE*/</script>",
            "<script>/*OPEN*/ f(SERVER); /*CLOSE*/</script>",
            "<style>/*OPEN*/ a { color: red } /*CLOSE*/</style>",
            "<p title=\"SERVER\" OPENCLOSE>b</p>",
            "SERVER OPEN<b>a</b>CLOSE SERVER",
        ] {
            for comment in ["", "<!-- a -->"] {
                for (open, close) in [
                    ("\u{2066}", "\u{2069}"),
                    ("\u{202A}", "\u{202C}"),
                    ("\u{202E}", ""),
                ] {
                    let source = format!("{comment}\n<p>{server}</p>\n{markup}\n")
                        .replace("SERVER", server)
                        .replace("OPEN", open)
                        .replace("CLOSE", close);
                    assert_lines(language, &source, BIDI, &[3]);
                }
            }
        }
        for markup in [
            "<p>\u{2066}a\u{2069}</p>",
            "<script>f('\u{2066}a\u{2069}');</script>",
        ] {
            assert_lines(language, markup, BIDI, &[]);
        }
    }
    assert_lines("jsp", "<p>\u{2066}<%= a %>\u{2069}</p>", BIDI, &[]);
}

#[test]
fn accepts_right_to_left_text() {
    for (language, source) in [
        ("javascript", "const a = 'שלום\u{200F}'; // \u{200E}ok\n"),
        (
            "javascript",
            "const a = `\u{2068}${name}\u{2069} joined`;\n",
        ),
        ("python", "a = '\u{2067}שלום\u{2069}'\n"),
        ("json", "{ \"a\": \"\u{2067}שלום\u{2069}\" }\n"),
        ("yaml", "a: |\n  חדש: \u{202A}`/watch`\n"),
        (
            "json",
            "{ \"a\": \"\u{202B}{name}\u{202C} חדש\", \"b\": \"\u{202B}{name} חדש\" }\n",
        ),
        (
            "html",
            "<script>\nconst a = '\u{2067}שלום\u{2069}';\n</script>\n",
        ),
        ("json", "{ \"a\": \"\u{202E}אודות \u{202D}{domain}\" }\n"),
        (
            "typescript",
            "<?xml version=\"1.0\"?>\n<TS><b>\u{202B}שלום</b></TS>\n",
        ),
        ("markdown", "\u{2067}שלום\u{2069}\n"),
        ("html", "<p>\u{2067}שלום\u{2069}</p>\n"),
        ("text", "\u{2067}שלום\u{2069}\n"),
    ] {
        assert_lines(language, source, BIDI, &[]);
    }
}

#[test]
fn reports_hidden_tags_but_not_flags() {
    let rule = "invisible-tag-characters";
    for language in crate::supported_languages() {
        assert_lines(&language, "a \u{E0041}\u{E0042}\n", rule, &[1]);
    }
    let scotland = "// \u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}\n";
    assert_lines("javascript", scotland, rule, &[]);
}

#[test]
fn reports_tests_that_cannot_fail_or_stop_others() {
    let source = "it.only('a', () => {});\ntest.describe.only('a', async () => {});\nfit('a', () => {});\nexpect(true).toBe(true);\nexpect(1).toEqual(1);\n";
    assert_lines("typescript", source, "no-focused-tests", &[1, 2, 3]);
    assert_lines("typescript", source, "constant-assertion", &[4, 5]);
    let source = "pick.only('a', () => {});\nchart.fit('a', () => {});\nfit(model, () => {});\nexpect(a).toBe(true);\nexpect(true).toBe(a);\nexpect(true).not.toBe(false);\n";
    assert_lines("typescript", source, "no-focused-tests", &[]);
    assert_lines("typescript", source, "constant-assertion", &[]);
}

#[test]
fn a_missing_bracket_moves_no_mistake_of_another_configuration() {
    let rest = r#"  h();
}
#if A
void k() {
  try { g(); } catch (const std::exception& e) {
  }
}
#else
// 日本語
void k() {
  // ... existing code ...
  try { g(); } catch (const std::exception& e) {
#if DEBUG
    log(e, "日本語");
#endif
  }
}
#endif
"#;
    for brace in ["}", ""] {
        let source = format!("void f(int a) {{\n  if (a) {{\n    g();\n  {brace}\n{rest}");
        assert_lines("cpp", &source, SWALLOWED, &[9]);
        assert_lines("cpp", &source, ELIDED, &[15]);
    }
}

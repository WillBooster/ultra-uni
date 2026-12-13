## Notes

- The Rust toolchain (version, components, and targets) is pinned only in `rust-toolchain.toml`, which mise reads; do not add `rust` to `mise.toml`.

## Defect Scope

ultra-uni serves open-source code. The rules below cover defects in how it handles the source code it is given (a wrong metric, lint finding, or formatting result), which they call handling defects. Defects in its interface, configuration, or packaging are ordinary bugs that these rules leave alone.

- Any input is handled without crashing or failing to terminate.
- Apart from crashes and non-termination, a handling defect is in scope only when a real-world file reproduces it unmodified. The file must be published in a GitHub repository under an open-source license that permits keeping an unmodified copy here, such as MIT, BSD, or Apache-2.0. For a handling defect that no such file reproduces, do not change the code, add a test, comment in a review, or file an issue.
- Reports backed by such a file are welcome. When you suspect a handling defect, as an author or as a reviewer, search open-source repositories for a file that reproduces it, and report the defect with the file's repository, commit, path, line, and license. Code written to exercise a parser, compiler, or analyzer (its tests and conformance suites), documentation, and deliberately unusual fixtures are not real-world code.
- A reproducing file permits a fix; it does not require one.
- The change that fixes a handling defect adds the reproducing file, unmodified apart from the LF line endings Git gives it, to `test/fixtures/oss/` with, under `LICENSES/`, its license text and every notice that license requires a copy to keep, and with an entry in `manifest.json` naming the file and the repository, commit, and path it was copied from, and adds a test that runs ultra-uni on the file and asserts only the behavior that was wrong. A crash or non-termination that no such file reproduces is fixed with a test input written for it.
- In a review, raise an in-scope handling defect only when the reviewed change caused it, and file any other in-scope handling defect as a new issue.

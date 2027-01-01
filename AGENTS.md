## Project Information

- Name: `ultra-uni`
- Description: Linter, formatter and metrics for AI coding agents, in one package for many languages. Runs in Node.js, Bun, browsers and Cloudflare Workers.
- Package Manager: bun
- Purpose: AI coding agents finish correct edits with fewer retries and fewer tokens, in every language they work in.
- Goals (an earlier goal outweighs a later one when choosing between alternatives; goals never widen what a task requests):
  - Every finding is a real problem; a missed problem is better than a false one.
  - Every finding gives the location and the change needed to fix it without another lookup.
  - Mistakes typical of AI agents are caught in every supported language.
  - Output and formatted code cost few tokens and keep later edits small and unambiguous.
  - Runs wherever agents run, including Cloudflare Workers.
- The front matter of `README.md` also lists non-goals and milestones: read them before deciding what is in scope and before writing about what the project does or has achieved. Milestones are not yet reached: never present one as an existing feature or an achieved result (e.g., in announcements), and implement one only when a task requests it.
- This codebase is yours: how it's built is your call, and you'll keep building on it; what it's for is set by the Project Information above and the requester.

## General Instructions

- If on `main`, create a new branch; otherwise work on the current branch.
- Run `git` commands one at a time to avoid `index.lock` conflicts.
- Write every artifact in English, except text whose language is part of what the code handles (e.g., UI strings, test inputs).
- Investigate the root cause of an issue (including a test failure), e.g. via debug logs or screenshots, and fix it instead of working around it.
- Before raising a concern, a conditional ("if X, ..."), or a question to the user, settle its premise yourself from the code, documentation, issues, and primary sources, and cite that evidence. Decide what those cannot settle (e.g., between readings of the requester's intent, between designs, or whether to file an issue; not a fact the task needs, such as a contracted value) yourself by the Project Information above and the request, without taking on work or permissions the task did not give you, and proceed: the requester reviews the decision afterwards, so state what you chose, the alternative you rejected, and how to reverse it in your final response and, when the decision shaped a PR's change, in a `chosen` line of its Requirements section.
- Use any tool available, including logged-in CLIs (e.g., `railway`, `cf`). Ask the user only when you cannot proceed on your own (e.g., a login is required), and always before a hard-to-reverse action the user did not explicitly request on a deployed environment's resources you did not create in the task (e.g., deleting data, variables, volumes, or services).
- After making changes, run locally only `bun run verify` (type checking and linting; up to 10 minutes) and the relevant tests (e.g., `bun wb test test/unit/example.test.ts --grep 'case name'`); leave the full suite (`bun run verify-full`; up to 1 hour) to the PR's CI, or run it locally if PR CI does not. Fix errors your change caused, including CI failures, until they pass; report a failure that also occurs on the base branch or comes from infrastructure, with its evidence, instead of working around it.
  - Wait for a command to finish without restarting it, by completion notification or the longest permitted wait; no output does not mean it has stopped. If its output is not enough, read the log file it names before rerunning. If the environment kills long-running commands, run them detached with a saved log and exit status.
  - `verify` prints `code-gauge` violations without failing; follow the handling instructions printed after them.
- Once verified, commit and push to the current branch, and create a PR via `gh` if none exists for the branch, unless the user asked only for an investigation, an experiment, or a local change. Use Conventional Commits and create new commits instead of amending. End the commit message with a blank line followed by `Co-authored-by: WillBooster (AGENT_NAME) <agent@willbooster.com>`, replacing `AGENT_NAME` with your agent name (e.g., `Claude Code`), the only AI attribution to add.
- Base every PR body, also when updating one, on `.github/pull_request_template.md`, even when a skill or workflow supplies its own skeleton: keep the template's headings in order and follow its comments.
- Base each issue on the closest template under `.github/ISSUE_TEMPLATE/` (none for a question or note that fits no template) and follow its comments.
- In explanatory text (commit messages, PR bodies, documentation, code comments, etc.) other than the PR body's Requirements section, the front matter of `README.md`, and files that record history by design (e.g., a changelog), describe only the current implementation: name only identifiers, features, and concepts you confirm exist in the final diff or the current codebase, and mention a past state only where needed to understand the current design or when explicitly asked. Delete or rewrite such text that no longer matches, even in files you are not otherwise changing.
- Use heredoc for multi-line command input (e.g., `git commit -F -`, `gh pr create --body-file -`).
- Put temporary files in `.tmp`; use `/tmp` only for files that must live outside the repo.
- Before finishing, without asking, delete every temporary file, backup, and external resource (e.g., databases, deployed Workers, branches) you created for experiments or verification, after recording findings worth keeping in your final response or a file you keep. Keep one only when a next step the user requested needs it or it holds the only copy of pre-task data the task was not meant to discard (e.g., a backup a tool kept because restoring it conflicted), and then state in your final response why and the command that deletes it.
- `AGENTS.md` and `.gemini/styleguide.md` are generated by `wbfy`: edit agent instructions only in `AGENTS_EXTRA.md`, and the following only in the YAML front matter of `README.md`, from what the project's owners have stated, never inferred from the code: `purpose` (text: whose situation the project exists to change, and how), `goals` (list: the conditions under which the purpose is realized, highest priority first), `nonGoals` (list: what is deliberately left out), and `milestones` (list: the checkpoints on the way to the goals, each a capability to ship or a business result to reach that can be decided as reached or not, as a target without its current value, in the order to reach them; delete one once it is reached). Each list holds at most five items. When the repository ships several products with directions of their own, `products` maps each product's name to these keys for that product alone, with the same limits. This repository is public: write there only what may be public.

## Coding Style

- Use camelCase file names for JavaScript/TypeScript (PascalCase for React components).
- In code your change touches, eliminate redundancy without changing behavior.
- Place calling functions above the functions they call (top-down order), including functions assigned to a const unless referenced during module evaluation; place other variable and type declarations above their usage.
- Comments and JSDoc: every reader has the source, so write one only when a plausible edit would break something without that knowledge and no type check, lint rule, or test would catch it; first encode the knowledge in code (a name, a type, an `assert`, a test) and comment only what cannot be encoded: an odd-looking workaround, a dependency on a fact outside the repository, or a rejected alternative and why. Put a contract of the declared symbol in JSDoc and line-specific knowledge in an inline comment. Delete comments that fail this test in files you touch. Exception: the exported API of a package published to npm may carry JSDoc describing what it does and how to call it, because its users read it without the source.
- Never explain how WillBooster's in-house tools (e.g., `wb`, `wbfy`) work in code comments or documents outside the tool's own package, except in instructions for AI agents (e.g., do not note that `PORT` is unset because `wb` picks a free port).
- If lint errors or warnings cannot be fixed, use ignore comments with reasons (e.g., `// oxlint-disable-next-line <rule> -- <reason>`).
- Prefer `undefined` over `null` unless required by APIs or libraries.
- Validate JavaScript objects (e.g., parsed JSON, API responses) with `zod` whenever possible instead of hand-written checks or type assertions.
- Read structured text (e.g., JSON, YAML, TOML, Markdown, HTML, shell scripts) with a built-in or well-established parser, never with regular expressions or character scanning over its syntax; to edit it while keeping comments and formatting, locate the affected nodes or insertion points with a parser that reports source ranges (or use its editing API) and patch only that text.
- Build prompts as a single template literal instead of `join()` on a pre-computable array of strings.
- Assume all environment variables are defined; if validation is needed, `assert` them at startup to fail fast.
- Assume local tools such as `git`, `gh`, and `ghq` are installed and authenticated.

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

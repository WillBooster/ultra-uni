# Agent benchmark

This harness decides one question: do AI coding agents complete a fixed set of editing tasks at least as often, and with fewer total tokens, with ultra-uni as with `oxlint --format agent` and oxfmt?

It runs headless Claude Code sessions on the tasks under two conditions. They differ only in the installed tool, the two commands in the prompt and the format of the files at the start.

| Condition   | Lint                            | Format                             |
| ----------- | ------------------------------- | ---------------------------------- |
| `oxc`       | `npx oxlint --format agent src` | `npx oxfmt src`                    |
| `ultra-uni` | `npx ultra-uni lint src`        | `npx ultra-uni format --write src` |

`oxc` uses oxlint 1.99.0 and oxfmt 0.84.0, which were released together, with their default rules and style. `--ultra-uni <directory>` selects the build of ultra-uni, and `--ultra-uni-lint` and `--ultra-uni-format` change its commands.

## Commands

```sh
bun bench/main.ts build origin/main --out .tmp/ultra-uni
bun bench/main.ts validate --ultra-uni .tmp/ultra-uni
bun bench/main.ts isolation --ultra-uni .tmp/ultra-uni
bun bench/main.ts run --ultra-uni .tmp/ultra-uni --out .tmp/bench/decisive --max-total-usd 20
bun bench/main.ts report --out .tmp/bench/decisive
```

`build` compiles a commit from its own files and records the commit next to the result. `run` writes it to `settings.json`, refuses to run all tasks with a build whose commit is unknown or whose files have changed, and `report` gives no verdict on one.

`run` needs a logged-in `claude` and costs money. It starts no session whose budget of $0.50 could take the total above `--max-total-usd`, and counts a session that ended without reporting its cost, or whose record a killed run did not write, at that budget. Claude Code checks a budget after each response, so a session can exceed it by the cost of one response. `run` stops after three infrastructure errors of one session in a row, and running it again continues with the missing sessions. It refuses to mix sessions with different tasks, tools, limits or versions of Claude Code in one directory. `report` is free.

## Decision rule

The rule applies to one complete run of all tasks with 20 sessions per task and condition, 680 in total. `report` gives no verdict on any other number, and nobody looks at the comparison while the run is going on.

- **At least as often:** the lower bound of the difference in success rates, ultra-uni minus oxc, is above -5 percentage points. A smaller drop cannot be told from chance with this number of sessions.
- **Fewer tokens:** the upper bound of the token ratio, ultra-uni divided by oxc, is below 1.

Verdicts:

- ultra-uni loses if the upper bound of the difference in success rates is below 0, or the lower bound of the token ratio is above 1. This comes first: a small but certain drop in success is a loss even if both statements hold.
- Otherwise, ultra-uni reaches the milestone if both statements hold.
- Anything else is inconclusive, which means that the milestone is not reached.

In simulations of this rule, ultra-uni reaches the milestone in about 85% to 95% of runs if it saves 10% of the tokens, both success rates are 97%, the totals of equal sessions vary by 15% to 25%, and the saving varies by 10% between tasks. With 6 sessions instead of 20 it does so in fewer than half of them, mostly because of the success rate.

Definitions:

- Total tokens are input, cache read, cache write and output tokens of all models that a session used, unweighted. Failed sessions count in full.
- The success rate of a condition is its mean over tasks. The token ratio is the geometric mean over tasks of the ratio of mean totals, so a long task weighs as much as a short one.
- The bounds are the 5th and the 95th percentile of 10,000 bootstrap resamples that draw tasks and then sessions within each task and condition. Each bound alone has a nominal error rate of 5%. Resampling cannot show failures that did not occur: if every session succeeds, both bounds of the difference in success rates are 0, although a small difference can exist. A drop of 5 points would not stay hidden this way, because 340 sessions with a success rate of 95% all succeed with a probability of less than 1 in 10 million.
- A session that reaches the limit of turns, cost or time is not excluded. Its files are checked as they are, and its tokens count. At the time limit of 15 minutes Claude Code is interrupted, so that it reports its usage.
- A session that an API or network error ends, or that ends without a final report of its usage, is repeated up to twice in one call of `run`, whichever condition it has. Calling `run` again allows as many attempts again. `report` states how many there were.
- No task is changed or dropped after its sessions have been compared.

## Tasks

The tasks edit real files from repositories under the MIT or ISC license, which [`3rd-party/manifest.json`](3rd-party/manifest.json) lists. None of these repositories is a source of the fixtures in `test/fixtures/oss`, whose formatting and lint defects ultra-uni has already fixed.

- `feature`: adds behavior to a library, then lints and formats.
- `lint-repair`: repairs seeded defects, most of which are bugs. Both tools report every defect, so these tasks compare how the reports read and not which rules exist.
- `bracket-repair`: restores a deleted bracket.
- `multi-edit`: refactors and extends a file in steps and formats after each step.
- `no-advantage`: small edits and a bug that no linter reports, where the tools should not matter.

Hidden checks decide success. They run the edited code, and for repairs compare its results with those of the upstream file. Some also count syntax that the prompt asks to remove, compile code that uses the types the prompt asks for, or compare the syntax tree of a file with a restored bracket with that of the upstream file. Neither linter nor a model takes part. Unfinished lint or format work does not fail a session.

`validate` confirms for both conditions that each check fails on the starting state and passes on a reference solution, and that the check of a lint repair fails if any one defect is left. It prints how many lines the linter of each condition writes at the start and after the solution. Upstream code that a tool reported was rewritten, so the baseline finds nothing but the seeded defects. Findings that a newer ultra-uni adds there count against it.

## Isolation

- A session starts in a new Git repository outside this one. The tools are installed there, and the files already have the format of the condition.
- Claude Code runs in safe mode without settings files, memory files, hooks, skills, plugins or MCP servers, and has only the tools Bash, Edit, Read and Write. `run` stops if a session reports anything else.
- The sandbox of Claude Code denies commands the network and writes outside the session's directory. They cannot read this repository, the workspaces of other sessions or the home directory, whose package caches can hold the upstream files. Inside the sandbox every command is allowed.
- The checks import the edited code in a process without the network, writes, the environment or the home directory. This uses `sandbox-exec`, so the harness needs macOS.
- `isolation` runs sessions whose model is a local server with a script, which costs nothing. It fails if a request holds a line of a memory file, if a command or the Read tool gets out, if the commands of a condition do not run, or if code in a check gets out. Run it after an update of Claude Code.
- `report` warns about sessions whose transcript mentions this repository or that never ran the tools.
- The two sessions of a pair run next to each other in random order.

## Limits of the result

- It holds for one small model, for JavaScript and TypeScript, and for short tasks. There is no JSX.
- Agents are told to run the tools. Whether they would do so on their own is not measured.
- Cached tokens make up most of the total and cost less than others. The report lists the kinds and the cost separately, and they do not affect the verdict.

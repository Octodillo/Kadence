# How Kadence is developed

Kadence is built by AI coding agents, usually several working in parallel
on separate pull requests, with one maintainer who steps in for what an
agent cannot do (repository settings, releases, hands-on device checks).
These pages are the process that work follows. An agent working alone
follows the same process.

| Page | Covers |
| --- | --- |
| [pull-requests.md](pull-requests.md) | Branches, PR size, the independent review, merging, watching `main`, parallel work |
| [code-rules.md](code-rules.md) | Code quality, where logic goes, UI rules, messages and translation, file format changes |
| [building.md](building.md) | Building and testing with and without Qt, the container recipe, disk and cache pitfalls |
| [gotchas.md](gotchas.md) | QML, CXX-Qt, audio test and tooling pitfalls that have cost time before |
| [real-machine-tests.md](real-machine-tests.md) | Rules for tests on a person's own computer |

Start with [CLAUDE.md](../../CLAUDE.md) for the short version.

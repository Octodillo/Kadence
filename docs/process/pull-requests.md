# Pull requests, review and merging

`main` is protected: no direct pushes, no force pushes, a pull request for
every change, every review thread resolved, and four required checks
(below). The steps here are what gets a change through that honestly.

## Shape of a PR

- One subject per PR. A feature that needs a shared piece reshaped is two
  PRs: the cleanup first, then the feature on top of it.
- Tests come with the change. A bug fix has a test that failed before it.
- The title says what changed for the user or the code, not the task
  ("Transport keys: return on stop, go to end"); it becomes the squash
  commit on `main`.
- The description says what changed, why, what was decided along the way,
  how it was tested, and what was left out.
- Do not wait for a PR to merge before starting what depends on it: branch
  from the open PR and re-apply onto `main` after the squash merge
  (`git diff base..work | git apply --3way` is easier than merging the old
  branch history).

## The independent adversarial review

Every PR, docs included, is reviewed before merge by a reviewer that did
not write it: a separate agent with no access to the author's reasoning, or
`/code-review` at high effort. Give the reviewer the diff and the code, not
your conclusions, and ask it to find what is wrong. A read-through by the
author is not a review, however careful.

The review leaves an audit trail on the PR:

1. Post it as a formal GitHub review: a summary, and one inline comment
   per finding on the line it is about.
2. Check each finding against the code. Reviewers are sometimes wrong.
3. Reply to each comment with the commit that fixes it, or with why it is
   not a bug.
4. Resolve every thread. The branch ruleset refuses the merge otherwise.

With `gh`, where OWNER, REPO and N are the pull request's:

```sh
# review.json: {"commit_id": "<head sha>", "event": "COMMENT",
#   "body": "<summary>",
#   "comments": [{"path": "<file>", "line": <line>, "side": "RIGHT",
#                 "body": "<finding>"}]}
gh api -X POST repos/OWNER/REPO/pulls/N/reviews --input review.json
# the comments' ids, then one reply per finding
gh api repos/OWNER/REPO/pulls/N/comments --jq '.[] | "\(.id) \(.path):\(.line)"'
gh api -X POST repos/OWNER/REPO/pulls/N/comments/ID/replies -f body='Fixed in <sha>: ...'
# resolve: thread ids from the first call, one mutation per thread
gh api graphql -f query='{ repository(owner:"OWNER", name:"REPO") {
  pullRequest(number:N) { reviewThreads(first:100) { nodes {
    id isResolved comments(first:1) { nodes { databaseId } } } } } } }'
gh api graphql -f query='mutation {
  resolveReviewThread(input:{threadId:"THREAD_ID"}) { thread { isResolved } } }'
```

Things learned doing this:

- When the author and the reviewer post from the same GitHub account, the
  review has to be submitted as a comment review; approving or requesting
  changes on your own PR is refused.
- Inline comments must sit on a line inside a diff hunk. A pure rename has
  none: anchor the comment on another changed file and say so.
- GitHub's secondary rate limit trips after about five quick replies. Pace
  them, and retry after a few minutes.
- Fixes for findings go through the same checks as the rest; a large fix
  deserves a second look by a reviewer.
- The review runs on the branch before its PR opens (see
  [How often CI runs](#how-often-ci-runs)). Say in the review body which
  commit it read; a finding that is already fixed is posted on the line as
  it is now, and answered with the commit that fixed it.

## Required checks

| Check | What it runs |
| --- | --- |
| `fmt, clippy, tests (Ubuntu)` | rustfmt, the toolkit guard, clippy and tests for everything except `daw-app`, JACK tests on jackd and PipeWire, the translation template |
| `cargo deny (licenses, sources)` | Dependency licenses and sources |
| `Arch Linux` | The whole workspace with Qt: clippy, tests, the song smoke test, the install layout, screenshots |
| `KDE neon (Ubuntu 24.04)` | The workspace with Qt on the newest Plasma: clippy, tests, the install layout. No screenshots |

When the KDE neon archive is down, that job skips its steps and still
passes: a green neon check is not proof by itself, so look at the Arch job.

These names are in the branch ruleset. Renaming a job in
`.github/workflows/ci.yml` without the maintainer updating the ruleset in
the same change leaves every PR waiting forever on the old name.

The Install, Packaging, VST3 and Loom workflows run only when their paths
change and are not required, but a red one on your PR is yours to fix.

A new push to a PR cancels the run it outdates, so a cancelled run on an
old head is expected. Never skip, disable or loosen a test to get green.

## How often CI runs

A push to a PR usually starts seven jobs and about 45 minutes of runner
time, and the merge is then as far away as the Arch check, the longest
of the required ones, takes. Measured over one day of 32 merged PRs, more than half of all PR
runs were for a head that never merged, because the PR was opened first
and the review's fixes were pushed after. So:

- **Open the PR once the review's fixes are in.** Run the commands of
  [CLAUDE.md](../../CLAUDE.md) and the independent review on the local
  branch, fix what it found, then push, open the PR and post the review on
  it. One push, one CI run. A push to a branch without a PR starts no CI,
  so pushing early to keep work safe costs nothing.
- **Push fixes together.** If a PR does need another push, put every fix
  in it. Each push starts the checks again.
- **Package builds are for `main`.** The Arch, Fedora and Flatpak package
  jobs (`packaging.yml`) are uncached release builds, more than half of
  all runner time when every PR ran them. A PR runs them only when it
  changes what a package is made from besides the code: the recipes, the
  installed data, the build scripts, the dependencies (the exact paths are
  the workflow's `pull_request` filter). Code changes are packaged once
  they are on `main`.
- **Every code change is still built for release and installed** before it
  merges, by the from-source installs on KDE neon and Debian 13
  (`install.yml`, cached): Debian has the oldest Qt and has refused QML
  that newer ones load.
- On `main`, a package run that is waiting is replaced by the one for the
  next merge, so a cancelled Packaging run on `main` is expected, and a
  red one covers every merge since the last green one.

## Merging

1. The review is posted, every finding answered, every thread resolved.
2. The PR head is green.
3. If `main` moved since the branch was cut, merge `main` in locally and
   run the workspace build, tests and clippy on the result. Without Qt on
   the machine, do that in the container of [building.md](building.md).
   Push that merge only if GitHub reports a conflict, the local run
   needed a fix, or you could not run it locally: a push restarts CI, and
   the checks are not required to be up to date.
4. Squash merge.
5. Watch CI, Install and Packaging on `main` until a run that contains
   your merge has finished: your own, or for Packaging the later one that
   replaced it if yours was cancelled. If one goes red, fix it at once,
   ahead of other work: everyone else builds on it. A red Packaging run
   covers every merge since the last green one, and it is yours to check
   if your merge is among them.

`Cargo.lock` conflicts are common; regenerate the file instead of
resolving it by hand.

## Working in parallel

- Independent units of work run as separate PRs by separate agents. Do
  not pile unrelated changes into one branch.
- Two changes to the same hotspot must not run in parallel. The usual
  hotspots are the file format version (`SCHEMA_VERSION` and its
  migrations), large shared QML files, and `Cargo.lock`. Do them one after
  another.
- After a wave of merges, check `main` as a whole, and tell whoever has
  open work what merged underneath them.
- CI runners are shared and limited (about 20 jobs at once, and a push
  starts 5 to 12 depending on the paths it touches). More pushes than the
  queue can serve makes everything slower: see
  [How often CI runs](#how-often-ci-runs).
- Follow-ups you decide not to do in a PR become issues, so they are not
  lost.

## What an agent cannot do

Changing repository settings and rulesets, pushing tags, publishing
releases and deleting branches need the maintainer. Prepare the change,
say exactly what to click or run, and carry on with other work.
Publishing means a GitHub release. By the maintainer's decision Kadence
is not submitted to Flathub, app stores or distribution repositories for
now; the Flathub section of [packaging/README.md](../../packaging/README.md)
is reference for a later day, not a task.

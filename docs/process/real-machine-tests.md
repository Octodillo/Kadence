# Tests on a person's own computer

Most testing needs no real machine: CI and a container cover the code,
`KADENCE_AUDIO=stub` runs the app without an audio server, and
`ci/pipewire-jack-tests.sh` runs the JACK tests on a private PipeWire.
Some checks do need one: real audio hardware, a touchscreen, real
third-party plugins, how it feels. Those run on a maintainer's or
tester's machine, which is also the desktop they are using. These rules
come from things that went wrong there.

## Ask first, and take turns

- A session on someone's machine needs that person's consent, each time.
- One agent at a time. Finish, clean up, and say the machine is free.
- Check whether the person is running Kadence (`pgrep -a kadence`) before
  starting it; do not run a second one beside theirs.
- A real-machine check that cannot run now is queued and written down.
  It does not block the merge; a queue of more than three waiting
  checks stops new feature work until it is worked off.

## Never touch their working copy

The person builds and runs from their own clone. Do not change its
branch or its files: a checkout there has raced a running build before.

The one thing allowed there is what leaves the checkout alone: fetching,
and adding a worktree somewhere else.

```sh
git -C <their clone> fetch origin
git -C <their clone> worktree add --detach ~/.cache/kadence-<task>/wt <sha>
# build and test in the worktree, then:
git -C <their clone> worktree remove --force ~/.cache/kadence-<task>/wt
rm -rf ~/.cache/kadence-<task>
```

- Build with low priority and few jobs
  (`nice -n 19 ionice -c3 cargo build -j 2`), once per session, into a
  target directory of your own. A target directory kept between sessions
  to save rebuilding is the one thing that may stay; say where it is.
- Never commit or push from that machine. Fixes go through a PR like
  everything else, and the check is repeated on the merged commit.
- Say which commit was tested when reporting the result.

## Leave nothing behind

- Stop every process you started, by its id, before the session ends:
  the app, audio servers, and above all anything that injects input.
  Ending the session does not stop them, and an input injector that
  outlives its test types into whatever the person does next. Use a
  `trap` so cleanup runs on failure too.
- Prefer tests that drive the app from inside (`--smoke-test`,
  `--test-script`) to injecting keys or touches into the desktop. Set
  `KADENCE_AUDIO=stub` for them unless audio is what is being checked:
  without it they are silent but still open a client on the person's
  audio server.
- Ask before closing a Kadence the person has open: it may hold unsaved
  work. A rebuild does not change a window that is already open.
- Close every window you opened and delete your temporary files.
- Do not name scratch projects `*.kadence` in shared folders; they show
  up as the person's own projects.
- Give JACK clients a distinct name per test, so two never collide and
  yours cannot be mistaken for the person's.

## Sound

- Silent by default: the stub backend, or a null sink, with no automatic
  links to physical ports.
- Play through real outputs only when the check is about what is heard,
  and the person knows it will happen. Leave their sink and volume as
  you found them.
- Never link a capture port to a playback port of real hardware; that is
  a feedback loop in their room.

## What needs the person

Some checks need hands and ears: touch (reach, drag feel, pinch), real
controllers, latency by ear. Prepare the build, write the steps and what
to look for as a short list, and record their impressions on the issue or
PR the check belongs to.

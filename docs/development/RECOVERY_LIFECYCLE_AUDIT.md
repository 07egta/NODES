# Recovery lifecycle audit — normal exit, retained checkpoints and stale copies

Pinned starting main: `ce63f51c848f4d91eea199396165a292f2e11f2d`. Test-only proposal. No recovery storage,
schema, production policy, renderer, or CI workflow changes.

## Source-confirmed behavior on pinned main

- `src/app.rs:443–456`: startup without a successfully opened explicit
  file or screenshot discovers candidates; an explicitly opened valid work
  suppresses the prompt. Discovery does not itself write the source.
- `src/app.rs:788–821, 4302–4337`: manual save clears only the active
  slot on success. A dirty exit offers save/discard/back; discard does
  not clear already published snapshots.
- `src/app.rs:4339–4406`: selection loads a separate, dirty, pathless
  document. Skip preserves candidates. A failed decode keeps the current
  document. No automatic source overwrite.
- `src/app.rs:4463–4485, 4713–4722`: autosave is dirty-only, approximately
  every 20 seconds; an approved exit can still reach the periodic autosave
  boundary in the same update. No clean-shutdown marker or final-checkpoint
  guarantee in the pinned main.
- `src/persistence.rs:422–552`: session-unique directories, current and
  previous generations, legacy single-file discovery, newest-first sort.
  Dropping a slot does not delete it. Complete corrupt files remain
  discoverable; incomplete staging residue is not a candidate.
- `src/file_picker.rs:260–288, 632–645`: an existing save target requires
  explicit overwrite approval in the picker. **Pinned main still permits
  explicit overwrite after approval**; it does not enforce atomic no-clobber
  on first recovered save. It also does not identify the original source
  from recovery metadata or suppress old candidates by age.

## Fixture matrix

One parent test runs eight isolated test-binary subprocesses (write and
verify for each case). Profile environment variables are set only on the
child command. The actual NodesApp constructor discovers recovery paths in
each fresh process; no candidate-list injection or global env mutation.

| Case | Published data | Expected startup | Manual source |
| --- | --- | --- | --- |
| Saved normal departure | Two checkpoints, then click Save and proceed | No active-slot candidates | Version 20 |
| Discard normal departure | Two checkpoints, click Discard and proceed | Both retained | Version 0 |
| Abnormal process exit | Two checkpoints, exit code 73 without unwinding | Both retained | Version 0 |
| Old legacy candidate | Old same-name legacy plus current checkpoints, then save and exit | Legacy only | Version 20 |

For the stale case the genuine recovery dialog opens the old candidate;
ordinary Save opens a picker, not an in-place write. Exercise an existing
name, show the actual overwrite prompt, back out and close without writing,
then save under a new name via the real picker. Compare original and legacy
bytes before/after. The test does not approve a destructive overwrite.
The source and recovery data deliberately have the same display name and
different graph content. Explicit successful file launch bypasses discovery
in every case. Timestamp is set explicitly for the old legacy file; no
sleep-based timing.

The write children invoke the real periodic save method with an elapsed
timer, and the actual confirmation dialog with pointer clicks. The normal
child returns from the test after the app has approved closing, rather than
running the native event loop. The abnormal child exits after publication,
not mid-write. Recovery and save dialogs are rendered headlessly; no native
Windows UI or actual OS crash is claimed. Profile reads use the isolated
environment; no production user profile is targeted.

## Existing work / integration

- [#1146](https://github.com/07egta/NODES/pull/1146): strict first restored
  copy no-clobber, timestamp and integrity policy. Do not duplicate it.
- [#1475](https://github.com/07egta/NODES/pull/1475): stacked incompatible
  checkpoint cleanup safeguards; no cleanup policy change here.
- [#1921](https://github.com/07egta/NODES/pull/1921): mixed corrupt/completed
  subprocess checkpoints and real recovery dialog Skip/fallback using
  injected candidate list. This fixture instead exercises real startup
  discovery in a fresh profile, saved/discard lifecycle and first-save
  picker cancellation/copy.
- [#1802](https://github.com/07egta/NODES/pull/1802),
  [#1812](https://github.com/07egta/NODES/pull/1812): unexpected renderer
  shutdown checkpoint. No on_exit changes here.
- [#1830](https://github.com/07egta/NODES/pull/1830): general departure
  confirmation/picker ownership. Only recovery lifecycle assertions here.
- [#1832](https://github.com/07egta/NODES/pull/1832),
  [#1916](https://github.com/07egta/NODES/pull/1916),
  [#1561](https://github.com/07egta/NODES/pull/1561): separate save-copy,
  failure and resilience tests.

No dependency on unmerged branches; test module registration is the only
app.rs change. Search and PR review are a snapshot, not an exclusive lock.

## Reproduction / verification

```sh
cargo test --locked --bin NODES app::recovery_lifecycle_tests::recovery_lifecycle_across_processes -- --exact --nocapture
```

Inspect the exact PR head's Check workflow (Linux/Windows). Local Cargo and
rustfmt unavailable; direct GitHub git DNS resolution failed. The fixture
has not been run locally. CI queue is not a passing result.

Remaining limits: physical Windows GUI, power loss/mid-write crash,
latest edits before the periodic checkpoint, disk full, cross-process
save races and strict no-clobber on stock main are not proven here. Do not
merge or close the related issues based solely on this fixture.

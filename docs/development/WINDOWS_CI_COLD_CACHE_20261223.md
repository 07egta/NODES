# Windows CI cold-cache audit — 2026-12-23

## Scope and ownership

- Owner: ChatGPT root; workflow investigation and implementation: integration_audit agent.
- Base main: `a639c8749751fec658ff2d5ae2914b4efb43f5cf`.
- Branch: `fix/windows-ci-cold-cache-20261223`.
- Scope: `.github/workflows/windows.yml` and this record.
- Goal: let Windows correctness, release packaging and smoke gates complete on a cold cache, and prevent optional cache publication from reversing successful validation.
- No application behavior, dependency, artifact content or required gate is removed.

## Observed evidence

- PR #2272 Windows job `158034880674`, #2273 job `158041968697`, and #2463 job `157849733392` reached the 90-minute job limit during release compilation after their tests passed.
- Main Check run `51183330662`, Windows job `158122471325`, completed tests, release build, package and CLI gates, then was cancelled during the post-job cache archive at the same 90-minute limit.
- The relevant Windows cache restore logs reported a miss. A timed-out main cache save leaves later pull requests cold.
- These are historical run observations, not a successful validation of the proposed source.

## Planned change and verification

Keep the `windows` job, its `needs: linux`, source SHA checks, all tests, release build, package checks and uploads. Give a cold Windows build a bounded 180-minute job budget. Use restore-only cache action for all events; add a bounded, optional branch-only cache save after all artifact gates. Pull requests remain restore-only.

Check the workflow structure and preservation of every required command, run existing Python release helper tests, then verify the exact published head in GitHub Check. Windows runtime and a completed new Check remain unverified until actual results are recorded.

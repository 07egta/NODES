# PR integration audit / #1051

This is a coordination-only change (Refs #1051, #277). It never changes CAD feature code, existing project formats, or issue states.

## Initial inventory (2026-12-07 JST)

- Original plan: 144 open issues, 50 workstreams. Both paged issue-search results reported 144; the 144 issue IDs are recorded in `merge-audit-20261207.json`. The original ID list was not provided, so membership changes cannot be inferred from equal counts.
- Open PR search initially returned 293; a subsequent list had 296 rows; the saved later list has 303 unique PRs. The repository is active and API pagination is not transactional.
- 249 drafts, 54 non-drafts, 19 non-main bases; 115 parseable coordination declarations, 188 missing/unparseable. Three PRs declare a dependency on an open PR. Declaration scope is not the actual diff.
- Of the saved snapshot, 67 PR/head pairs had an observed Check run within the first 300 repository PR workflow runs: 51 incomplete, 16 concluded without success. Missing evidence is unknown. No acceptance or merge claim is made.

## Read-only workflow

From a trusted checkout, run:

```sh
python3 scripts/audit_merge_queue.py --self-test
python3 scripts/audit_merge_queue.py --repo 07egta/NODES --baseline 144 --output merge-audit.json
```

The Python standard-library helper is CI/maintenance tooling, following the existing Python GitHub Actions code; the Rust application and runtime dependencies are unchanged. It consumes existing nodes-coordination v1 and GitHub REST metadata. It checks actual file names including rename origins, scope, declared dependencies and their reachability from the captured main, topological order, possible cycles, shared paths, identical changed-file signatures (not semantic proof), draft/hold/review state, mergeability, latest associated Check, and candidate parent/tree evidence. A regular Check can be called exact only when the required Linux/Windows jobs passed and both candidate-SHA artifacts exist. Candidate-validation workflow proof remains in the existing queue; the audit is deliberately more conservative when only that proof exists. Child issue acceptance always needs human/independent evidence; a green Check is not feature completion.

The audit never issues write requests. It rereads main and the open PR inventory and fails closed on stale or incomplete evidence. GET budget defaults to 950 to bound GitHub Actions rate use; `--start` and `--count` can reduce the detail batch; any nonselected/failed entry is explicitly unknown, and incomplete or unstable results exit 2. Do not combine separate batch reports unless their main SHA, PR/head inventory, and collection boundaries are reconciled. File overlap is a warning, not a proven textual conflict; identical post-image signatures are possible duplicates only. Review actual patches, and keep earlier ownership or explicit dependencies; do not close another PR automatically.

The proposed `PR integration audit` workflow runs the helper's fixture tests on PRs, and permits a live GET-only audit by manual dispatch from main after this workflow is reviewed and merged. It retains the report even when incomplete. No PR code is executed in the privileged existing auto-merge workflow.

## Safe queue and recovery

The existing auto-merge workflow already validates the synthetic GitHub merge candidate using its exact base/head parents and Linux/Windows checks. Its previous direct REST merge could only atomically match the PR head, not the base; checking the base immediately before and inspecting after the merge cannot prevent a concurrent main change. The draft removes the direct merge write and reduces contents permission to read, while retaining isolated exact-candidate validation dispatch. It checks the latest successful main Check and candidate artifacts before a new candidate, checks scope and current review declaration (including 24-hour freshness), requires every declared dependency to be merged into main and reachable from current main, and stops the pass on failed candidate validation or base movement. Incomplete data or API errors cannot authorize merging.

This is an intentional **fail-closed operational change** proposed for owner review, not a live switch. Do not merge this infrastructure PR automatically. A GitHub-native protected merge queue requires repository eligibility and admin configuration; see [GitHub's merge queue documentation](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/managing-a-merge-queue). The repository is under a personal account and eligibility/configuration must not be assumed. If a native queue becomes available, configure required Check jobs on merge_group and verify the group SHA; until then the automation only reports exact candidate evidence and an operator must use protected integration without bypassing required checks. An atomic base lock or protected native queue is not claimed to have been installed. Recheck the candidate and all approvals immediately before any operator action.

For fmt/Clippy errors, use existing `.github/workflows/integration-recovery.yml` to export reviewable repair candidates for the specific source SHA. Review any changes with the feature owner; do not apply repairs from another SHA or use repair-tree success as a clean committed-source pass. Rerun Check against the new source and current candidate; required Rust commands are `cargo fmt --all -- --check`, `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo test --all-targets --locked`. Record exact SHA, workflow run/attempt, required jobs and result. A failure, skipped run, stale base, incomplete evidence or conflict blocks integration.

## Remaining acceptance

- Full actual diff/CI/acceptance review of all open PRs; the snapshot is a partial metadata audit.
- Execute the new workflow against the current complete open PR set; inspect budget/timeout and fix any unknown evidence.
- Exact target-SHA Rust checks and new Python workflow results.
- Review administrative integration rules and prove safe final merge, or leave it disabled. No direct merges, feature changes, or parent/child closures in this PR.

## Follow-up: bounded CI collection for hundreds of open PRs

The 2026-12-07 follow-up observed 352 open PRs. Three or more GETs per PR would require at least 1,056 requests before additional verification, exceeding the 950-request default. The read-only audit now fetches at most ten repository-wide pages of PR-triggered Actions runs once and indexes Check observations by exact PR number, head SHA and base ref; the privileged candidate queue retains its independent exact-head proof checks. This reduces the normal per-PR inventory cost to two GETs (detail and changed files), before extra file pages, dependency checks and candidate verification. Already-held PRs retain observed CI status without spending candidate proof calls. A CI window limit, changing run listing or failure is reported; absent CI is unknown, not failed or successful, and any missing head observation causes exit 2 even when all file lists were collected. A reported successful Check is not proof of current-main integration or feature acceptance. Older runs outside the window require targeted checks or a separate reviewed batch.

The new fixture exercises newest matching run selection, wrong head/base/workflow exclusion, bounded pages and API failure. The CI-only Python helper adds no runtime dependency. The live audit is still GET-only; do not automatically merge or close issues from its output.


## Second follow-up: exact-head fallback and review holds (2026-12-07 JST)

The separately saved `merge-audit-20261207-late.json` contains 376 unique open PR rows (321 drafts, 23 non-main targets, 161 valid declarations) and 1,000 recent PR workflow run observations: 12 reported Check successes, 51 pending, 119 completed non-success, 194 unknown. Main remained `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` at both boundaries. Open Issue search independently returned 144 (100+44). The listing was not transactional or individually verified; all rows are held, not accepted. 59 Issue IDs have more than one declared PR claim; these are coordination signals, not duplicates. Some depends_on numbers are Issue IDs, not PRs: require actual merged PR IDs and reachable merge SHAs before unblocking.

The helper now scans the Check workflow specifically instead of spending its initial run window on unrelated workflows. After actual file-list and dependency coverage, it spends remaining GET budget on exact-head Check lookups for missing observations, prioritizing non-drafts; incomplete, changed, capped or absent responses remain unknown. A later reported success cannot retroactively authorize a candidate. A prospective review candidate must have the coordination verified_sha equal to its current head, and its latest Check must be re-fetched with complete exact-head pagination before inspecting candidate evidence. Actual shared paths or duplicate file signatures impose review holds (not proven conflicts or semantic duplication); multiple declared Issue claims are reported separately. No product code is changed. The existing privileged queue remains a validation-only proposal; no direct merge is enabled.

To obtain a full read-only report before adoption, the audit workflow permits a one-branch, same-repository PR #1103 run in addition to the existing manual main run. It retains the existing read-only permissions and 950-request bound; the PR-specific condition is temporary and should be removed when the infrastructure change is accepted. A report is not a permission to merge; check all evidence, review the actual patches, and keep #1051 and #277 open until complete.


## Individual detail pass and queue hardening (2026-12-07 JST)

`merge-audit-individual-20261207.json` records 63 individual PR detail and changed-file requests, including all 55 non-drafts from the 376-PR snapshot and eight priority drafts. Every file list matched its reported changed_files count. A later listing matched the recorded head/base/draft/update time for 60 of 63 and all 55 non-drafts. The other three are explicitly stale. Among the non-drafts GitHub reported 47 dirty, three clean (#451, #819, #898), three unstable and two unknown; none has verified current-main integration or acceptance. Across the 60 matched rows, 29 actual shared file paths require review; no equal complete post-image signature was observed, which does not establish semantic non-duplication. For example, #480/#505/#525/#584/#594/#600/#609 touch src/gh_maths.rs, and #555/#556/#575 touch STEP geometry. Review those groups together; prioritize existing ownership and dependencies, not blanket closure. The later listing retained 376 open PRs but 18 heads changed relative to the saved metadata snapshot, so this is not an atomic current-state proof.

The proposed validation-only queue now also requires the coordination verified_sha to equal the actual PR head, rejects ambiguous declaration blocks and validates issue IDs and priority. It fails closed on incomplete or changing filtered Actions responses and uses (run ID, attempt) ordering. A targeted CI lookup error no longer discards observed file scope. The workflow tests the actual inline coordination guard with exact/stale SHA, duplicate block, and rename scope fixtures. The audit workflow adds only read permissions for checks/statuses and supersedes obsolete PR runs. No product implementation, live queue policy, existing feature PR, or issue state is changed.

Remaining: run the latest exact candidate Check (Linux and Windows fmt/check/strict Clippy/test), the audit self-tests and full live audit; independently review all remaining actual file lists, patches, declared dependencies and child issue acceptance. Earlier Check on head 1fa8a3fe242f181cbd44751b9d32a2aac83ad0fb had Linux formatting/check/strict Clippy success but test was cancelled and Windows was cancelled. Do not treat that as evidence for the new head.

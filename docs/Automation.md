# Scheduled development

GitHub's `te-king/folio` branch `automation/hourly` holds the work in progress.
Each run reads the latest commit and the checks for its exact SHA. The commit
message records the behaviour, checks, open risks and next task so a new
runner can continue without the previous conversation. Integration into
`main` is a separate review decision.

## Start in an empty workspace

```sh
git clone --single-branch --branch automation/hourly https://github.com/te-king/folio.git folio-hourly
cd folio-hourly
git status -sb
git log -3 --format=full
./scripts/setup-linux.sh
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
cargo test --locked -p folio-interaction --test typed
```

Use a new directory for each clean checkout. A dedicated, clean checkout
can also be reused after checking the remote URL and branch, fetching
`origin` and fast-forwarding to `origin/automation/hourly`. Confirm that
`HEAD` equals the fetched tip before editing. Preserve any local work.
Keep credentials, private data, toolchains and build caches out of commits.

## Finish one increment

1. Address failing checks first. Choose a useful workflow and define an
   observable result. Implement it with regression coverage and update
   affected examples and documentation.
2. Review the diff and surrounding design. Check ownership, privacy, input
   routing, failure paths and the cost of rendering. Fix the underlying
   issues, measure performance claims and repeat the relevant
   [checks](../CONTRIBUTING.md#check-changes).
3. Commit only the reviewed files. Include a brief handoff in the commit
   body. Fetch again and confirm that the remote tip is still the starting
   commit. If another run has advanced it, reconcile and retest before
   publishing. Never force the branch or discard someone else's work.

```sh
git push origin HEAD:refs/heads/automation/hourly
git ls-remote origin refs/heads/automation/hourly
```

Compare the remote hash with `git rev-parse HEAD`. Check the
[Workspace workflow](https://github.com/te-king/folio/actions/workflows/ci.yml?query=branch%3Aautomation%2Fhourly)
for that commit. Report pending checks as pending. A successful push alone
does not establish that the build passed.

## Runners with limited tools

If Git or a shell is unavailable, a connected GitHub client with write
access can read the branch by SHA and publish a single commit based on
that SHA. Preserve the base tree and file modes. Advance only
`automation/hourly` with an expected-head check and a fast-forward update.
Use the same review and testing requirements. GitHub Actions runs the
Linux checks on a push, including the real client and render tests.

If access is missing, report the missing capability. Leave a patch or
commit ID when possible. Do not silently restart from another branch.

# Carl's fork of ytm-rs

Branch `carl` on top of `upstream/main`. Fork code lives in `src/fork/` and
`locales/en-US/fork.ftl`; upstream files only get the hooks below. Keep this
list current: it is the merge checklist.

| Upstream file | Hook |
|---|---|
| src/main.rs | `mod fork;` |
| src/ui/mod.rs | `updatable()` returns false when `fork::NO_SELF_UPDATE` (kill switch, now false) |
| src/update.rs | `ALL_RELEASES`, `BY_TAG`, `RELEASES` use `crate::fork_repo!()` (the fork's repo) instead of grapedjuice/ytm-rs |
| .github/workflows/fork-release.yml | fork-only: daily rebase + release (not an upstream file) |

## How updates work

The in-app updater reads releases of `CarlosFares/ytm-rs` (`fork::REPO`), not upstream's.
`.github/workflows/fork-release.yml` runs daily (06:17 UTC), on demand, and on pushes to
`carl` that touch the app. It rebases `carl` on `upstream/main` (a conflict fails the job
and emails Carl; fix by rebasing by hand and pushing), runs clippy and tests, builds on
ubuntu-22.04, pushes the rebased branch, and publishes release `v<Cargo version>.<UTC
yyyymmddHHMM>` with the install and portable Linux tarballs. It does nothing if `carl` is
already what the newest fork release was built from. The newest 10 releases are kept.
That version sorts newer than every upstream release in `update::newer` and is not a
nightly. Only tarballs are built: deb/rpm/AppImage/pacman installs won't find an asset.
Needs the `FORK_DEPLOY_KEY` secret (write deploy key); the Last.fm secrets are optional.
To stop the app updating itself, set `fork::NO_SELF_UPDATE` to true.

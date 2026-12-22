# Contributing to Kastro

Kastro (`iberi22/midulive-AgentFirst-kastro`) is an independent Rust repository based on `midudev/midulive` (GPL-3.0-only; see [NOTICE.md](NOTICE.md)). The plan and phase checklist live in [TODO.md](TODO.md); agent rules are in [AGENTS.md](AGENTS.md).

## Build rule: cloud only

**Do not run Cargo builds on your machine.** All compilation, tests, clippy and formatting happen on GitHub Actions (`ubuntu-latest`, `windows-2025`; `macos-26` on manual dispatch only):

```powershell
git switch -c agent/<topic>
# ...edit without cargo...
git add -A; git commit -m "feat(scope): summary"
git push -u origin agent/<topic>
# the push already runs CI; follow it and download artifacts:
gh run list -R iberi22/midulive-AgentFirst-kastro --branch agent/<topic> --limit 1
gh run watch <run-id> -R iberi22/midulive-AgentFirst-kastro --exit-status
gh run download <run-id> -R iberi22/midulive-AgentFirst-kastro --pattern 'kastro-windows-*' -D dist\download
```

Formatting is remote and fast on Ubuntu: dispatch `fmt-fix.yml` (`gh workflow run fmt-fix.yml -R iberi22/midulive-AgentFirst-kastro -f branch=agent/<topic>`). The toolchain is pinned in [`rust-toolchain.toml`](rust-toolchain.toml).

## Branches, PRs and upstream radar

- Work on `agent/<topic>` branches and open PRs against `main`.
- `upstream-radar.yml` runs weekly in **read-only** mode to list new commits from `midudev/midulive` in a single tracking issue (`upstream-radar`). There is no automatic upstream merge; port useful portable fixes selectively via `git cherry-pick` on an `agent/cherry-pick-<topic>` branch.
- `ci-failure-issue.yml` maintains a single `ci-main` issue when `main` fails CI and closes it automatically once `main` is green again. Transient failures on `agent/*` branches do not open issues.

## Conventions

- Commits: Conventional Commits (`feat(agent): …`, `fix(windows): …`, `ci: …`).
- Code: keep all `unsafe` inside `crates/platform` (macOS) and `crates/platform-windows` (Windows); `src/` forbids unsafe code.
- Docs: English prose, ATX headings, relative links, tables for inventories, and no secrets in examples. Update [`docs/`](docs/), [`CHANGELOG.md`](CHANGELOG.md) and [TODO.md](TODO.md) with your change. UI strings ship in English/Spanish via `tr()`.
- Never commit or log stream keys, OAuth tokens, `service.json`, OBS profiles with credentials, or generated `config.json` backups.

## License

GPL-3.0-only with the upstream additional terms in [NOTICE.md](NOTICE.md) (credit *"Based on Midulive by midudev"*; see [TRADEMARKS.md](TRADEMARKS.md)). Do not change the license files.

# AGENTS.md

This file is for the coding agent working in this repo. Read it at the start of a session.

## What this repo is

**RAGite** is embeddable, CPU-friendly retrieval (RAG) as a SQLite extension. Spec and decisions: `SPEC.md`. User docs: `README.md`.

License: **MIT OR Apache-2.0** (dual, Rust convention; `LICENSE-MIT`, `LICENSE-APACHE`; `license = "MIT OR Apache-2.0"` in `Cargo.toml`). MIT copyright line: "ragite contributors"; keep it that way. Not PolyForm.

## How to work here

- Reference environment: `nix/reference-env` is Rust (rustc, cargo, clippy, rustfmt). `nix/sqlite` adds SQLite. `nix/bindings` adds Python, Node.js 24, Go and make for `make test`. `nix/coverage` adds cargo-llvm-cov on the rustup toolchain (the nixpkgs rustc crashes under coverage instrumentation). `nix/mutants` adds cargo-mutants, `nix/fuzz` adds nightly Rust and cargo-fuzz, `nix/bench` adds the Python benchmark harness. macOS and Windows parity jobs stay on those runners. Each `flake.lock` is committed and updated by Dependabot. A lock is a release input when CI builds a released artifact inside that environment and the artifact depends on it: here `nix/release/flake.lock`, because the release job builds `libragite.so` inside `nix/release`; it is listed in `crates/ragite-sqlite/release-inputs.txt`. Dependabot then updates it as `fix(deps):`, which cuts a patch release. All Nix shells are one Dependabot group, so every Nix bump is `fix(deps):`. Nix (capitalized) is the Nix package manager, not the German word "nix" ("nothing"): in repos with this reference environment, install and use Nix on the machine for local builds and tests. Downloading the environment's derivations into `/nix/store` via `nix develop` is expected and wanted for these local builds and tests.
- Rust edition 2024, `rust-version` 1.88. `crates/ragite-chunking` holds chunk types and cutters, `crates/ragite-embedding` the embedder contract and model descriptors, `crates/ragite` the shared engine (storage, search, format handling, the Rust API), `crates/ragite-models` the opt-in built-in models, and `crates/ragite-sqlite` the loadable extension. The built-in Model is `potion-multilingual-128M`, pinned and SHA-256-verified in `crates/ragite-models/build.rs` (downloaded from Hugging Face at build time; not kept in the repository), selected at build time. `bench/` is the manual Model benchmark. `tests/languages/` loads the extension from Python, Node, and Go 1.22.
- Tests: `make test` must pass before anything lands on `main`. Tests stay offline: no real accounts, tokens or live services.
- **Releases use release-plz, not `release.py`.** There is no `.github/release.json` and no `Release-As:` footer. Config: `release-plz.toml`. The crates stay `publish = false` (`git_only`): nothing goes to crates.io. After CI passes on a push to `main`, release-plz opens a release pull request that bumps the crate versions and writes the changelogs. Merging that pull request creates the tags and the GitHub Release, and attaches `libragite.so`, `LICENSE-MIT`, `LICENSE-APACHE`, and `THIRD_PARTY_NOTICES.md`. Bump rules are in Versions and releases below. Do not tag, bump versions, or create releases by hand.
- **release-plz only lists commits that touch a crate directory** (`crates/ragite-sqlite`). A change that affects the shipped extension from outside it (the release profile in the workspace `Cargo.toml`, the release build shell in `nix/release/`) must also run `make release-inputs` and commit the regenerated `crates/ragite-sqlite/release-inputs.txt`; CI fails otherwise, and the release pull request is not updated. (The built-in Model is defined inside `crates/ragite-models/build.rs`, which release-plz already sees, so a model change needs no release-inputs file.) Use `perf:` for size or speed changes (own changelog group) and `!` plus a `BREAKING CHANGE:` footer for anything that forces users to re-index or change code, in the PR that makes the change, not in a follow-up. Commit titles become the changelog lines verbatim, so write them as the change itself ("make X the default"), without repeating "breaking".

## Shared rules

### Commits and changes

- [Conventional Commits](https://www.conventionalcommits.org/) for every commit: `feat:`, `fix:`, `perf:`, `docs:`, `test:`, `refactor:`, `chore:`, `ci:`, `build:`, optional scope, `!` for breaking changes.
- **Trivial changes go straight to `main`:** typos, small docs fixes, obvious small bugs, housekeeping. Keep commits small and focused; pull before you commit.
- **Non-trivial findings become GitHub issues** (with the matching issue form): bugs you do not fix right away, design questions, anything that needs a decision. Do not hide them in a commit.
- **Never force-push**, never rewrite pushed history, never delete tags.
- **Branch cleanup:** a remote branch may be deleted only when its pull request is merged or closed and no open pull request uses it. The default branch, `gh-pages` and other deploy branches, protected or ruleset branches, and active release branches are never deleted. A branch with no pull request, or with commits that are not on `main`, is not deleted. Log every deleted branch with its last commit SHA so it can be restored.
- **No comments, reviews, label changes, closes or merges on other people's issues and PRs** unless the maintainer asked for it in the session. Exception: Dependabot PRs (see below). Opening issues for your own findings and closing them with your own commits (`Closes #n`) is fine.
- **Never write the skip-CI token** (the word `skip` and `ci` in square brackets, or any of its variants) in a commit message, not even quoted or explained: GitHub then skips CI for that push and no release is cut.

### Verify before claiming

- Run the command and cite its actual output; do not infer a result from reading code. For a bug fix, check that the test fails without the fix. State explicitly what could not be verified instead of implying it passed.
- After any push, run `git rev-list --count origin/<branch>..HEAD` and report the branch as pushed only when it prints `0`.
- Before `git reset --hard` or `git rebase`, record `git rev-parse HEAD`, so committed work is not lost.

### Pull request workflow

- **The `ready-for-qa` label is the only readiness signal.** Chat messages do not count. Before pushing further commits to a PR, remove `ready-for-qa`; add it back once the push is done and CI is green.
- **QA picks up `ready-for-qa` PRs on its own.** No ping is needed.
- **After a rebase, QA reviews only the delta** with `git range-diff`. When the rebase only resolved conflicts, say so in the PR.
- **Long-running jobs run in the background or at the end** of a work step. Terminate orphaned runs (cancelled work, superseded commits).
- **PRs that touch shared files** (`TESTSPEC.md`, `CONTRIBUTING.md`, `THIRD_PARTY_NOTICES.md`) are merged one at a time, smallest first. After each merge, update the other open PRs to `main` right away. Always base a new PR on the current `main`.

### Versions and releases

- SemVer. `ragite-sqlite` is tagged `ragite/vX.Y.Z`. The GitHub Release is named `RAGite X.Y.Z` (releases before 1.0 keep their name `ragite X.Y.Z`).
- `feat:` bumps minor. `fix:` and `perf:` bump patch. A breaking change (`feat!:`, `fix!:`, or a `BREAKING CHANGE:` footer) bumps major.
- A commit counts only when it touches `crates/ragite-sqlite`, or when `make release-inputs` updates a `release-inputs.txt` for an input outside that directory. A commit that counts bumps at least patch, whatever its type: a `docs:`, `test:`, `refactor:`, `chore:`, `ci:` or `build:` commit that counts also cuts a patch release and is listed under Other in the changelog (for example a `chore(deps):` Nix bump that updates `crates/ragite-sqlite/release-inputs.txt`, #122 and #133). A commit that does not count never bumps, whatever its type.
- Release-plz opens the release pull request after CI passes on `main`. Merging it tags and publishes. Do not tag, bump versions, or create releases by hand.
- **Only the owner approves and merges the release pull request** (this repo is past 1.0.0). When it is clean, Maintainer sets `ready-for-human` (not `ready-for-qa`) and informs the owner. See `docs/agents/team.md`.
- On a release pull request (`release-plz-*` branch) CI runs only `release-pr-check` (`.github/scripts/check-release-pr.sh`): the branch may change only the crate versions, `Cargo.lock`, and the changelogs, and they must agree. The full suite already ran on `main` and runs again on the push after the merge. Editing anything else in a release pull request fails the check.

### Dependabot

- `.github/dependabot.yml` opens the updates. Cargo (`/` and the fuzz workspace `/fuzz`, one group, so a crate in both locks is one PR) is `fix(deps):` and bumps patch, because the workspace crates are release paths; a bump that only touches `fuzz/Cargo.lock` changes no crate directory and cuts no release. The Nix shells (`nix/*`, one group) are `fix(deps):` and bump patch, because the bundled PR touches `nix/release/flake.lock`, a release input; Dependabot does not regenerate `crates/ragite-sqlite/release-inputs.txt`, so Maintainer commits it on the Dependabot branch (`make release-inputs`), or CI fails. The Go language tests (`/tests/languages/go`) and the bench pip dependencies (`/bench`) are `chore(deps):` and are not shipped. GitHub Actions are `ci(deps):`.
- **Never turn a dependency update into `feat!:`** or reword its title. A major update keeps the prefix from `.github/dependabot.yml`. If it forces a breaking change on users (for example a new minimum runtime), that is a separate, deliberate commit after the maintainer decides.
- Never merge a Dependabot PR on green CI alone. Dependabot PRs arrive with `ready-for-maintainer` (set by `.github/dependabot.yml`); Maintainer reviews the content and sets `ready-for-qa`; QA merges (squash, keep the Dependabot title). Decisions go to the owner with `ready-for-human`.
- No Dependabot PRs are handed on during a release. Release PRs from 1.0.0 on are merged only by the owner. Details: `docs/agents/team.md`.

### Third-party notices

- **Keep `THIRD_PARTY_NOTICES.md` current** (model: git-warden's). It lists everything the project contains, bundles or runs from others: compiled-in or installed dependencies with name, version and license taken from the real dependency metadata (`Cargo.lock` and `cargo metadata`, and `go.mod` for the language test), the license texts and NOTICE files they ask for, and external programs or images it runs but does not include. Never guess a license. Update it in the same commit as any dependency change (Dependabot included).
- **Ship it with the GitHub Release.** The release job uploads `THIRD_PARTY_NOTICES.md` next to `libragite.so`, `LICENSE-MIT`, and `LICENSE-APACHE`. Link it from the README's license section. This repo has no `package.json` and no Dockerfile.
- **The "How this project is built" README section** stays in the README, just before the license section; do not reword it.

### Secrets

- Never commit, print, log or paste tokens, API keys, credentials, `.env` files, session files or real service responses: not in code, tests, fixtures, issues, PRs or commit messages. Use synthetic fixtures.
- Security problems are reported privately (`SECURITY.md`). Do not discuss an unfixed vulnerability in a public issue.

### Contributions

- Outside pull requests are welcome under MIT OR Apache-2.0 (see `CONTRIBUTING.md` and `.github/pull_request_template.md`). The maintainer reviews and merges them (squash, Conventional Commit title).
- `CONTRIBUTING.md` holds **only content for outside people**: license, how to report, how to build and test. Internal working rules (this file) never go there.

### Website

- Site: <https://pihme.github.io/ragite/>, generated onto the `gh-pages` branch from outside this repo. Do not edit `gh-pages` by hand and never merge it into `main`.
- **Repo description = site tagline.** The hero tagline is the live GitHub repo description; change them together (the generator checks it).
- **Current status:** two link-free prose paragraphs, *what works* and *limits* (limits include the open issues, described in words, never as numbers or links). About 90–130 words each, plain English for someone who does not know the project, acronyms explained or avoided. No dates, SHAs or "as of" in the prose: metadata appears once, in the line `Last updated <date> · main@<sha>`. Only state what tests, CI, releases or the code show. The covered issues must match the open issues exactly.
- **Chronicles:** one paragraph per month, newest first, about 60–90 words, only the main milestones. Written as a modest medieval chronicler: the author is always *a humble brother* (or a monk of the order), never "the maker". Light archaic touch, plain verbs, no clock times, minimal dates, no superlatives or flourishes, facts only (never mention things that do not exist yet), one to three links to releases, commits or compares.
- **Jigsaw:** the project family lives in one central `family.json`. Each relation is described truthfully from both sides; a new project, a changed description or a changed relation means rebuilding all sites and the profile README.

## Do not invent

Decisions marked "Do not reopen" are in `SPEC.md`. Do not reopen them, and do not copy that list into this file.

## Agent skills

### Issue tracker

GitHub issues in `pihme/ragite`, via `gh`. See `docs/agents/issue-tracker.md`.

### Triage labels

Labels: `needs-triage`, `needs-info`, `needs-input`, `ready-for-maintainer`, `ready-for-development`, `ready-for-qa`, `ready-for-human`, `wontfix`, plus `bug` / `enhancement`. `ready-for-maintainer` is for Maintainer (website, docs fixes, smaller changes), `ready-for-development` is for Developer (larger feature and code work), and `ready-for-qa` is for QA. Team roles, labels, handover, merging and release mode: `docs/agents/team.md` (same in every repo; change it in presets first). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: decisions in `SPEC.md`, optional root `GLOSSARY.md`. See `docs/agents/domain.md`.

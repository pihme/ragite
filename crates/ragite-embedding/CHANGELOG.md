# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [2.0.0-rc.1](https://github.com/pihme/ragite/compare/ragite/v1.1.10...ragite/v2.0.0-rc.1) - 2026-12-26

Release candidate for 2.0.0. The five crates share one version and one release, linked to the `ragite` crate.

### Added

- report SQLite write contention so hosts can retry
- add docling-serve v1.43.0 fixtures and record the schema version
- [**breaking**] run the extension on the shared engine with opt-in models
- add built-in potion-multilingual-128M model ([#228](https://github.com/pihme/ragite/pull/228))
- add pre-ranking SQL candidate filters to Rust search ([#227](https://github.com/pihme/ragite/pull/227))
- add host chunking context, registry and title context ([#226](https://github.com/pihme/ragite/pull/226))
- add grouped document-level search surface ([#225](https://github.com/pihme/ragite/pull/225))
- host-owned Rust library stores and searches pre-cut chunks ([#224](https://github.com/pihme/ragite/pull/224))
- expand crate boundaries and embedding contracts ([#223](https://github.com/pihme/ragite/pull/223))

### Fixed

- repair the release pipeline after removing ragite-core
- *deps* bump the nix group across 8 directories with 2 updates ([#210](https://github.com/pihme/ragite/pull/210))
- *deps* bump the cargo-minor-and-patch group across 2 directories with 4 updates ([#209](https://github.com/pihme/ragite/pull/209))

### Other

- [**breaking**] remove ragite-core and migrate repository plumbing
- *deps* bump SonarSource/sonarqube-scan-action from 8.5.1 to 9.0.0 ([#208](https://github.com/pihme/ragite/pull/208))
- *deps* bump model2vec in /bench in the pip-minor-and-patch group ([#202](https://github.com/pihme/ragite/pull/202))
- *deps* bump cachix/install-nix-action ([#207](https://github.com/pihme/ragite/pull/207))
- align Hausteich requirements with RAGite shape
- clarify serialized SQLite writes and WAL readers
- record shape decisions, glossary and test cases
- add Hausteich requirements and second spec draft
- fall back to 7z when unzip is missing on Windows ([#211](https://github.com/pihme/ragite/pull/211))

### Breaking changes

- the ragite-core crate is removed; its chunking, embedding and fusion types now live in ragite-chunking, ragite-embedding and ragite.
- the extension no longer compiles a model by default and no longer contains potion-retrieval-32M. Tables created by earlier builds must be re-created and re-indexed.


# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [2.0.1](https://github.com/pihme/ragite/compare/ragite-models-v2.0.0...ragite-models-v2.0.1) - 2026-12-27

### Added

- add built-in potion-multilingual-128M model ([#228](https://github.com/pihme/ragite/pull/228))
- expand crate boundaries and embedding contracts ([#223](https://github.com/pihme/ragite/pull/223))

### Fixed

- *(models)* replace a cached model file without deleting it first ([#257](https://github.com/pihme/ragite/pull/257))
- *(models)* retry model downloads and use unique temporary files ([#251](https://github.com/pihme/ragite/pull/251))

### Other

- release 2.0.0 and re-enable release-plz ([#262](https://github.com/pihme/ragite/pull/262))
- release 2.0.0-rc.2 ([#259](https://github.com/pihme/ragite/pull/259))
- move model files out of Git LFS and fetch at build time ([#240](https://github.com/pihme/ragite/pull/240))
- release 2.0.0-rc.1 and pause release-plz

## [2.0.0](https://github.com/pihme/ragite/compare/ragite/v1.1.10...ragite/v2.0.0) - 2026-12-27

The five crates share one version and one release, linked to the `ragite` crate. This release contains the changes recorded under 2.0.0-rc.1 and 2.0.0-rc.2.

### Added

- *search* add search_documents_with_embedder ([#255](https://github.com/pihme/ragite/pull/255))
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

- *storage* drop a 1.1 table so it can be created again ([#258](https://github.com/pihme/ragite/pull/258))
- *models* replace a cached model file without deleting it first ([#257](https://github.com/pihme/ragite/pull/257))
- *storage* explain that a 1.1 database must be recreated for 2.0 ([#250](https://github.com/pihme/ragite/pull/250))
- *search* reject candidate filters that reuse engine parameters ([#253](https://github.com/pihme/ragite/pull/253))
- *models* retry model downloads and use unique temporary files ([#251](https://github.com/pihme/ragite/pull/251))
- repair the release pipeline after removing ragite-core
- *deps* bump the nix group across 8 directories with 2 updates ([#210](https://github.com/pihme/ragite/pull/210))
- *deps* bump the cargo-minor-and-patch group across 2 directories with 4 updates ([#209](https://github.com/pihme/ragite/pull/209))

### Other

- move model files out of Git LFS and fetch at build time ([#240](https://github.com/pihme/ragite/pull/240))
- single-source naming, ranking and SQL in the shared engine ([#242](https://github.com/pihme/ragite/pull/242))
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

## [2.0.0-rc.2](https://github.com/pihme/ragite/compare/ragite/v2.0.0-rc.1...ragite/v2.0.0-rc.2) - 2026-12-27

Release candidate for 2.0.0. The five crates share one version and one release, linked to the `ragite` crate.

### Added

- *search* add search_documents_with_embedder ([#255](https://github.com/pihme/ragite/pull/255))

### Fixed

- *storage* drop a 1.1 table so it can be created again ([#258](https://github.com/pihme/ragite/pull/258))
- *models* replace a cached model file without deleting it first ([#257](https://github.com/pihme/ragite/pull/257))
- *storage* explain that a 1.1 database must be recreated for 2.0 ([#250](https://github.com/pihme/ragite/pull/250))
- *search* reject candidate filters that reuse engine parameters ([#253](https://github.com/pihme/ragite/pull/253))
- *models* retry model downloads and use unique temporary files ([#251](https://github.com/pihme/ragite/pull/251))

### Other

- move model files out of Git LFS and fetch at build time ([#240](https://github.com/pihme/ragite/pull/240))
- single-source naming, ranking and SQL in the shared engine ([#242](https://github.com/pihme/ragite/pull/242))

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


# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [2.0.1](https://github.com/pihme/ragite/compare/ragite-sqlite-v2.0.0...ragite-sqlite-v2.0.1) - 2026-12-27

### Added

- report SQLite write contention so hosts can retry
- add docling-serve v1.43.0 fixtures and record the schema version
- [**breaking**] run the extension on the shared engine with opt-in models
- host-owned Rust library stores and searches pre-cut chunks ([#224](https://github.com/pihme/ragite/pull/224))
- expand crate boundaries and embedding contracts ([#223](https://github.com/pihme/ragite/pull/223))
- drop vector neighbors beyond a fixed cosine distance ([#116](https://github.com/pihme/ragite/pull/116))
- search each MATCH token instead of one exact phrase ([#113](https://github.com/pihme/ragite/pull/113))
- [**breaking**] default Model potion-retrieval-32M is breaking; tokenizers in LFS ([#34](https://github.com/pihme/ragite/pull/34))
- make potion-retrieval-32M the built-in default Model ([#32](https://github.com/pihme/ragite/pull/32))
- search documents with a SQLite virtual table ([#11](https://github.com/pihme/ragite/pull/11))

### Fixed

- *(storage)* drop a 1.1 table so it can be created again ([#258](https://github.com/pihme/ragite/pull/258))
- *(storage)* explain that a 1.1 database must be recreated for 2.0 ([#250](https://github.com/pihme/ragite/pull/250))
- *(deps)* bump the nix group across 8 directories with 2 updates ([#210](https://github.com/pihme/ragite/pull/210))
- *(deps)* bump the nix group across 8 directories with 2 updates ([#199](https://github.com/pihme/ragite/pull/199))
- *(deps)* bump the nix group across 8 directories with 2 updates ([#192](https://github.com/pihme/ragite/pull/192))
- *(deps)* bump the nix group across 8 directories with 2 updates ([#186](https://github.com/pihme/ragite/pull/186))
- *(deps)* bump the nix group across 8 directories with 2 updates ([#175](https://github.com/pihme/ragite/pull/175))
- *(deps)* bump the nix group across 8 directories with 2 updates ([#162](https://github.com/pihme/ragite/pull/162))
- *(deps)* bump the nix group across 8 directories with 2 updates ([#147](https://github.com/pihme/ragite/pull/147))
- *(deps)* bump model2vec-rs to 0.4.0 and the nix group, nix bumps use fix(deps) ([#139](https://github.com/pihme/ragite/pull/139))
- load and search on a read-only connection ([#130](https://github.com/pihme/ragite/pull/130))
- *(ci)* build the release library against glibc 2.34 ([#118](https://github.com/pihme/ragite/pull/118))
- name RAGite in error messages and docs before 1.0 ([#86](https://github.com/pihme/ragite/pull/86))
- apply = and IN before the fusion depth ([#57](https://github.com/pihme/ragite/pull/57))
- assemble the model weights on macOS and Windows ([#38](https://github.com/pihme/ragite/pull/38))
- store numeric SQL values as their text ([#18](https://github.com/pihme/ragite/pull/18))

### Other

- clean up SPEC.md for RAGite 2.0.0 and update references ([#266](https://github.com/pihme/ragite/pull/266))
- release 2.0.0 and re-enable release-plz ([#262](https://github.com/pihme/ragite/pull/262))
- release 2.0.0-rc.2 ([#259](https://github.com/pihme/ragite/pull/259))
- move model files out of Git LFS and fetch at build time ([#240](https://github.com/pihme/ragite/pull/240))
- single-source naming, ranking and SQL in the shared engine ([#242](https://github.com/pihme/ragite/pull/242))
- release 2.0.0-rc.1 and pause release-plz
- [**breaking**] remove ragite-core and migrate repository plumbing
- release v1.1.10 ([#200](https://github.com/pihme/ragite/pull/200))
- release v1.1.9 ([#193](https://github.com/pihme/ragite/pull/193))
- release v1.1.8 ([#188](https://github.com/pihme/ragite/pull/188))
- release v1.1.7 ([#176](https://github.com/pihme/ragite/pull/176))
- release v1.1.6 ([#164](https://github.com/pihme/ragite/pull/164))
- find the extension on Rust 1.100 build layout ([#163](https://github.com/pihme/ragite/pull/163))
- release v1.1.5 ([#148](https://github.com/pihme/ragite/pull/148))
- release v1.1.4 ([#140](https://github.com/pihme/ragite/pull/140))
- release v1.1.3 ([#137](https://github.com/pihme/ragite/pull/137))
- *(deps)* bump the nix group across 8 directories with 2 updates ([#133](https://github.com/pihme/ragite/pull/133))
- release v1.1.2 ([#129](https://github.com/pihme/ragite/pull/129))
- *(deps)* bump the nix group across 8 directories ([#122](https://github.com/pihme/ragite/pull/122))
- release v1.1.1 ([#123](https://github.com/pihme/ragite/pull/123))
- release v1.1.0 ([#114](https://github.com/pihme/ragite/pull/114))
- release v1.0.1 ([#90](https://github.com/pihme/ragite/pull/90))
- release v1.0.0 ([#87](https://github.com/pihme/ragite/pull/87))
- release v0.3.3 ([#64](https://github.com/pihme/ragite/pull/64))
- keep benchmark inputs out of the shell ([#75](https://github.com/pihme/ragite/pull/75))
- keep a Chunk's three tables behind one module ([#72](https://github.com/pihme/ragite/pull/72))
- give MATCH one Search module in ragite-sqlite ([#69](https://github.com/pihme/ragite/pull/69))
- recognize a Document table where the companion marker is written ([#70](https://github.com/pihme/ragite/pull/70))
- release v0.3.2 ([#61](https://github.com/pihme/ragite/pull/61))
- correct REQ-15 so LIMIT stays on the fused rows ([#59](https://github.com/pihme/ragite/pull/59))
- specify the sqlite-vec 0.1.9 surface ([#60](https://github.com/pihme/ragite/pull/60))
- release v0.3.1 ([#43](https://github.com/pihme/ragite/pull/43))
- address QA notes on the user guide and its block test ([#48](https://github.com/pihme/ragite/pull/48))
- add a user guide whose SQL examples run in CI ([#44](https://github.com/pihme/ragite/pull/44))
- gate the release PR on release-inputs and record Model changes in ragite-core ([#45](https://github.com/pihme/ragite/pull/45))
- list root release inputs and perf commits in the changelog ([#42](https://github.com/pihme/ragite/pull/42))
- working quickstart, setup prerequisites, and tests that keep them honest ([#41](https://github.com/pihme/ragite/pull/41))
- release v0.3.0 ([#37](https://github.com/pihme/ragite/pull/37))
- release v0.2.0 ([#20](https://github.com/pihme/ragite/pull/20))
- release v0.1.1 ([#17](https://github.com/pihme/ragite/pull/17))
- release v0.1.0 ([#14](https://github.com/pihme/ragite/pull/14))

### Performance

- look up a chunk by rowid ([#26](https://github.com/pihme/ragite/pull/26))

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

## [1.1.10](https://github.com/pihme/ragite/compare/ragite/v1.1.9...ragite/v1.1.10) - 2026-12-09

### Fixed

- *(deps)* bump the nix group across 8 directories with 2 updates ([#199](https://github.com/pihme/ragite/pull/199))
- *(deps)* bump model2vec-rs from 0.5.1 to 0.6.0 ([#198](https://github.com/pihme/ragite/pull/198))

## [1.1.9](https://github.com/pihme/ragite/compare/ragite/v1.1.8...ragite/v1.1.9) - 2026-12-02

### Fixed

- *(deps)* bump the nix group across 8 directories with 2 updates ([#192](https://github.com/pihme/ragite/pull/192))

## [1.1.8](https://github.com/pihme/ragite/compare/ragite/v1.1.7...ragite/v1.1.8) - 2026-11-25

### Fixed

- *(deps)* bump the nix group across 8 directories with 2 updates ([#186](https://github.com/pihme/ragite/pull/186))
- *(deps)* bump model2vec-rs from 0.4.0 to 0.5.0 ([#185](https://github.com/pihme/ragite/pull/185))

## [1.1.7](https://github.com/pihme/ragite/compare/ragite/v1.1.6...ragite/v1.1.7) - 2026-11-18

### Fixed

- *(deps)* bump the nix group across 8 directories with 2 updates ([#175](https://github.com/pihme/ragite/pull/175))

## [1.1.6](https://github.com/pihme/ragite/compare/ragite/v1.1.5...ragite/v1.1.6) - 2026-11-15

### Fixed

- *(deps)* bump the nix group across 8 directories with 2 updates ([#162](https://github.com/pihme/ragite/pull/162))

### Other

- find the extension on Rust 1.100 build layout ([#163](https://github.com/pihme/ragite/pull/163))

## [1.1.5](https://github.com/pihme/ragite/compare/ragite/v1.1.4...ragite/v1.1.5) - 2026-11-07

### Fixed

- *(deps)* bump the nix group across 8 directories with 2 updates ([#147](https://github.com/pihme/ragite/pull/147))

## [1.1.4](https://github.com/pihme/ragite/compare/ragite/v1.1.3...ragite/v1.1.4) - 2026-11-03

### Fixed

- *(deps)* bump model2vec-rs to 0.4.0 and the nix group, nix bumps use fix(deps) ([#139](https://github.com/pihme/ragite/pull/139))

## [1.1.3](https://github.com/pihme/ragite/compare/ragite/v1.1.2...ragite/v1.1.3) - 2026-11-02

### Other

- *(deps)* bump the nix group across 8 directories with 2 updates ([#133](https://github.com/pihme/ragite/pull/133))

## [1.1.2](https://github.com/pihme/ragite/compare/ragite/v1.1.1...ragite/v1.1.2) - 2026-10-28

### Fixed

- load and search on a read-only connection ([#130](https://github.com/pihme/ragite/pull/130))

### Other

- *(deps)* bump the nix group across 8 directories ([#122](https://github.com/pihme/ragite/pull/122))

## [1.1.1](https://github.com/pihme/ragite/compare/ragite/v1.1.0...ragite/v1.1.1) - 2026-10-28

### Fixed

- *(ci)* build the release library against glibc 2.34 ([#118](https://github.com/pihme/ragite/pull/118))

## [1.1.0](https://github.com/pihme/ragite/compare/ragite/v1.0.1...ragite/v1.1.0) - 2026-10-27

### Added

- drop vector neighbors beyond a fixed cosine distance ([#116](https://github.com/pihme/ragite/pull/116))
- search each MATCH token instead of one exact phrase ([#113](https://github.com/pihme/ragite/pull/113))
- split a long unit on a word boundary ([#112](https://github.com/pihme/ragite/pull/112))

## [1.0.1](https://github.com/pihme/ragite/compare/ragite/v1.0.0...ragite/v1.0.1) - 2026-10-19

### Fixed

- *(deps)* bump sha2 from 0.10.9 to 0.11.1 ([#78](https://github.com/pihme/ragite/pull/78))

## [1.0.0](https://github.com/pihme/ragite/compare/ragite/v0.3.3...ragite/v1.0.0) - 2026-10-18

### Fixed

- name RAGite in error messages and docs ([#86](https://github.com/pihme/ragite/pull/86))

## [0.3.3](https://github.com/pihme/ragite/compare/ragite/v0.3.2...ragite/v0.3.3) - 2026-10-18

### Other

- keep benchmark inputs out of the shell ([#75](https://github.com/pihme/ragite/pull/75))
- keep a Chunk's three tables behind one module ([#72](https://github.com/pihme/ragite/pull/72))
- give MATCH one Search module in ragite-sqlite ([#69](https://github.com/pihme/ragite/pull/69))
- recognize a Document table where the companion marker is written ([#70](https://github.com/pihme/ragite/pull/70))
- release v0.3.2 ([#62](https://github.com/pihme/ragite/pull/62))

## [0.3.2](https://github.com/pihme/ragite/compare/ragite/v0.3.1...ragite/v0.3.2) - 2026-10-18

### Fixed

- apply = and IN before the fusion depth ([#57](https://github.com/pihme/ragite/pull/57))

### Other

- correct REQ-15 so LIMIT stays on the fused rows ([#59](https://github.com/pihme/ragite/pull/59))
- specify the sqlite-vec 0.1.9 surface ([#60](https://github.com/pihme/ragite/pull/60))

## [0.3.1](https://github.com/pihme/ragite/compare/ragite/v0.3.0...ragite/v0.3.1) - 2026-10-18

### Other

- address QA notes on the user guide and its block test ([#48](https://github.com/pihme/ragite/pull/48))
- add a user guide whose SQL examples run in CI ([#44](https://github.com/pihme/ragite/pull/44))
- gate the release PR on release-inputs and record Model changes in ragite-core ([#45](https://github.com/pihme/ragite/pull/45))
- list root release inputs and perf commits in the changelog ([#42](https://github.com/pihme/ragite/pull/42))
- working quickstart, setup prerequisites, and tests that keep them honest ([#41](https://github.com/pihme/ragite/pull/41))

## [0.3.0](https://github.com/pihme/ragite/compare/ragite/v0.2.0...ragite/v0.3.0) - 2026-10-16

### Added

- [**breaking**] default Model potion-retrieval-32M is breaking; tokenizers in LFS ([#34](https://github.com/pihme/ragite/pull/34))

### Fixed

- assemble the model weights on macOS and Windows ([#38](https://github.com/pihme/ragite/pull/38))
- bound a Docling table by its cells ([#25](https://github.com/pihme/ragite/pull/25))

### Other

- look up a chunk by rowid ([#26](https://github.com/pihme/ragite/pull/26))
- lock the non-equivalent mutation survivors ([#33](https://github.com/pihme/ragite/pull/33))

## [0.2.0](https://github.com/pihme/ragite/compare/ragite/v0.1.1...ragite/v0.2.0) - 2026-10-15

### Added

- make potion-retrieval-32M the built-in default Model ([#32](https://github.com/pihme/ragite/pull/32))

### Fixed

- store numeric SQL values as their text ([#18](https://github.com/pihme/ragite/pull/18))

## [0.1.1](https://github.com/pihme/ragite/compare/ragite/v0.1.0...ragite/v0.1.1) - 2026-10-15

### Fixed

- build large provider Models without OOM in the benchmark ([#15](https://github.com/pihme/ragite/pull/15))

## [0.1.0](https://github.com/pihme/ragite/releases/tag/ragite/v0.1.0) - 2026-10-15

### Added

- search documents with a SQLite virtual table ([#11](https://github.com/pihme/ragite/pull/11))

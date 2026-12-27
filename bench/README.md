# Model benchmark

The benchmark measures the **SQLite loadable extension**: every parity, quality and cost step loads a built `libragite.so` into SQLite and drives it through SQL. It does not measure the Rust library directly; both share the same engine, chunkers and built-in model, so the model comparison carries over, but host-specific costs of the Rust library are not part of these numbers.

The built-in Model is `potion-multilingual-128M`. The REQ-130 migration removed the "link an arbitrary model at build time" path, so the benchmark now measures only the built-in model; `build_model.sh` builds it with `--features potion-multilingual-128M` and the weights are fetched and SHA-256-verified by `crates/ragite-models/build.rs`. The candidate table in SPEC.md section 8.1 records the set that was considered (REQ-92).

## 1. Preround (no compute)

`bench/preround/fetch_mteb.py` reads published scores from the data behind the MTEB leaderboard and writes [`preround/mteb_scores.md`](preround/mteb_scores.md) with source commit and date. Leaderboard scores are full-precision PyTorch runs, so they only pre-select; the finalists are measured again through RAGite.

The preround belonged to the original model selection. That selection is finished: the built-in Model is potion-multilingual-128M (see SPEC.md), and the earlier potion-retrieval-32M default and the other measured candidates were removed. The stored results of that selection are a historical pre-2.0 snapshot (see [RESULTS.md](RESULTS.md)).

## 2. Parity per finalist

`parity/check_parity.py` embeds 300 sentences through RAGite and through the upstream reference (model2vec, or sentence-transformers on PyTorch) and fails below cosine 0.99. The benchmark workflow runs it before every quality run, so a loading or quantisation bug never counts as a weak Model. (The cheap always-on version for the built-in Model is `tests/parity`, run in normal CI.)

## 3. Quality (GitHub Actions, manual)

Workflow **Model benchmark** (`.github/workflows/bench.yml`, `workflow_dispatch`), one Model per run. Datasets: MTEB SciFact, NFCorpus, FiQA2018 (English only), plus the own set in [`questions/`](questions/README.md). Metrics nDCG@10 and Recall@10, each `hybrid` (`MATCH`) and `vector` (KNN on `<name>_vec` only). Pin dataset revisions with `--revision` for the published run.

## 4. CPU costs (fixed machine)

`measure_costs.sh <libragite.so> <out.json>` on the designated 8-core machine, one model at a time and nothing else running: chunks/s while indexing, query latency p50/p95, peak RSS, binary size with the embedded Model, DB size.

## 5. Results

`pareto.py bench/results` writes `RESULTS.md`: commit(s), dataset ids and revisions, own-set sha256, the table, and the Pareto front (quality vs chunks/s and binary size). Pick the smallest Model close to the front.

## How to run

### Start a quality run (GitHub Actions)

Inputs of **Model benchmark**: `datasets` (space-separated MTEB ids, default SciFact, NFCorpus, FiQA), `max_docs` (corpus subsample for a dry run; empty = full). The model is always the built-in `potion-multilingual-128M`.

```sh
gh workflow run bench.yml -f datasets="mteb/scifact" -f max_docs=500   # dry run
gh run watch "$(gh run list -w bench.yml -L 1 --json databaseId -q '.[0].databaseId')"
gh run download <run-id> -n bench-potion-multilingual-128M -D bench/results
```

One Model per run; start the next when the previous one is done to keep CI minutes low. The parity step runs first and fails the run before any quality numbers are produced.

### Parity and costs locally

```sh
pip install --require-hashes --only-binary :all: -r bench/requirements.txt
ext=$(bench/build_model.sh)
python3 bench/parity/check_parity.py --extension "$ext" --hf minishlab/potion-multilingual-128M --kind model2vec
bench/measure_costs.sh "$ext" bench/results/costs/potion-multilingual-128M.json
```

The harness dependencies are locked. `requirements.in` lists the direct dependencies; `requirements.txt` is generated from it and pins every package, transitive ones included, with sha256 hashes. Install from the lock as above, never from `requirements.in`, so every run measures with the same versions. The lock is resolved for the workflow's environment: CPython 3.12 (the `nix/bench` shell) on Linux x86_64. On another platform, install from `requirements.in` instead; those numbers are not comparable with the published run.

To change a dependency, edit `requirements.in` and regenerate the lock with Python 3.12 on Linux x86_64 (pip-tools installed):

```sh
cd bench && pip-compile --allow-unsafe --generate-hashes --no-emit-index-url --strip-extras --output-file=requirements.txt requirements.in
```

Add `--upgrade` to move all pins to the newest allowed versions. Dependabot (pip, `/bench`) updates both files the same way.

Costs only mean something on a quiet machine, one Model at a time. Large Models (potion-multilingual-128M, 512 MB weights) need about 3 GB free RAM to build.

## Where results land and how to read them

- `bench/results/quality/<model>--<dataset>.json`: nDCG@10 and Recall@10 per mode (`hybrid`, `vector`), latency, chunks/s, dataset id and revision, commit.
- `bench/results/costs/<model>.json`: binary and DB size, peak RSS, chunks/s, query latency p50/p95, machine.
- `python3 bench/pareto.py bench/results` writes `bench/RESULTS.md`.

In the table, quality is the mean hybrid nDCG@10 over all datasets; the vector column shows what the embedding alone contributes (hybrid minus vector is what full-text search adds). A Model is on the **Pareto front** when no other Model is at least as good in quality and at least as cheap in chunks/s and binary size, and strictly better in one. Off-front Models are dominated; pick the smallest front Model whose quality is close to the best.

## Why those hybrid numbers are close to vector-only

In the stored results, hybrid and vector-only nDCG@10 are nearly equal, and Recall@10 on SciFact is identical. Those runs searched the whole query as one exact phrase. That was REQ-75 before it was reopened on 2026-10-27. Benchmark questions almost never occur verbatim in a document, so the full-text side rarely hit. The check below is on SciFact with potion-base-8M (300 queries, 23,246 Chunks, all in the FTS index). It measured that phrase rule, not the current search. A `MATCH` now keeps a chunk only when every `unicode61` token of the query is present (REQ-75). These numbers are not that behavior, and they are not a measurement of the shipped model.

| FTS query form | queries with FTS hits | FTS-only nDCG@10 | hybrid nDCG@10 / Recall@10 |
| --- | --- | --- | --- |
| exact phrase (historical REQ-75) | 1 / 300 | 0.0033 | 0.5255 / 0.6638 |
| OR of terms (plain BM25, for comparison) | 300 / 300 | 0.6093 | 0.6200 / 0.7799 |

Under the phrase rule, the full-text leg helped only for queries that quote document text verbatim. `MATCH` no longer searches that way. Do not read these rows as the AND-of-tokens behavior.

## Known gap

Only the built-in `potion-multilingual-128M` model can be benchmarked today. Measuring another candidate (Model2Vec or transformer) means adding a Cargo feature for it in `crates/ragite-models` and wiring it through `build.rs` first; there is no longer a "link an arbitrary model at build time" path (REQ-130).

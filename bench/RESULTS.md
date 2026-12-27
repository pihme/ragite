# Benchmark results

> **Historical pre-2.0 snapshot.** These numbers come from commit `e3ddacbf` (October 2026), before RAGite 2.0. They were measured with the SQLite loadable extension of that time, when `MATCH` searched the whole query as one exact phrase (the historical REQ-75 rule, see [README.md](README.md#why-those-hybrid-numbers-are-close-to-vector-only)), on English-only MTEB datasets (SciFact, NFCorpus, FiQA2018). Three of the four models in the table, `potion-retrieval-32M`, `potion-base-32M` and `potion-base-8M`, have since been removed. `potion-multilingual-128M` is not marked as Pareto here because, on these English-only datasets, other models scored higher.
>
> **Why 2.0.0 uses `potion-multilingual-128M`.** RAGite 2.0.0 ships `potion-multilingual-128M` as its built-in model because it covers 101 languages, including English, German, Spanish and Portuguese (REQ-114). The choice was not an optimization for English-only MTEB scores, so this table does not rank the 2.0.0 model against its alternatives for that goal. No 2.0.0 benchmark run has been recorded here; do not read these rows as 2.0.0 results. `pareto.py` rewrites this file from `bench/results`, so keep this note when regenerating it.

Commits: e3ddacbf9b4bc7f2e4a4f2ea7e90114fb7039300

Datasets:
- `{"id": "mteb/fiqa", "revision": "main", "skipped_empty_docs": 38}`
- `{"id": "mteb/nfcorpus", "revision": "main", "skipped_empty_docs": 0}`
- `{"id": "mteb/scifact", "revision": "main", "skipped_empty_docs": 0}`

| Model | nDCG@10 hybrid | nDCG@10 vector | Recall@10 hybrid | chunks/s | p50 ms | binary MB | DB MB | RSS MB | Pareto |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| potion-retrieval-32M@6fc8051fab2a1e0ee76689cf08c853792ac285e7 | 0.3759 | 0.3740 | 0.3864 | 4325.9 | 19.79 | 131.2 | 70.2 | 452.7 | yes |
| potion-base-32M@1e5a03f8eeb2c98b928fbbd846f22f816360919f | 0.3502 | 0.3439 | 0.3601 | 4303.7 | 19.35 | 131.2 | 70.2 | 452.6 | yes |
| potion-base-8M@bf8b056651a2c21b8d2565580b8569da283cab23 | 0.3309 | 0.3211 | 0.3413 | 5379.5 | 9.14 | 36.0 | 47.1 | 257.1 | yes |
| potion-multilingual-128M@73908c3438cf03b6a01bcb9611d62b23d0726f08 | 0.2767 | 0.2613 | 0.2928 | 2794.6 | 10.46 | 512.9 | 47.1 | 1774.6 |  |

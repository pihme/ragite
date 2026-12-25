# Docling fixtures from `docling-serve` v1.43.0

Real `DoclingDocument` JSON produced by `docling-serve` v1.43.0. Tests read
these files with `include_str!`; they are test inputs, not documentation
examples.

## Provenance

- **Generator:** `docling-serve` 1.43.0 (Git tag `v1.43.0`, commit
  `3f20a08e030e5ba8884988fcb5e0f6ff29f80818`), run locally on CPU.
- **Docling components pinned by that release:** `docling-slim` 2.159.0,
  `docling-core` 2.110.0, `docling-ibm-models` 4.0.5, `docling-parse` 7.29.1,
  `docling-jobkit` 3.11.0; `torch` 2.15.0+cpu, `torchvision` 0.29.2+cpu,
  `rapidocr` 3.10.1, `numpy` 2.4.6.
- **Schema:** `"schema_name": "DoclingDocument"`, `"version": "1.13.0"`, the
  native `CURRENT_VERSION` of `docling-core` 2.110.0.
- **Generated:** 2026-12-25, with the HTTP API
  `POST /v1/convert/file` and the response field `document.json_content`
  written verbatim to each file below. The command options were
  `to_formats=json`, `do_ocr=true`, `force_ocr=false`, `ocr_preset=auto`,
  `table_mode=accurate`, `table_cell_matching=true`,
  `do_table_structure=true`, `do_pdf_heading_hierarchy=false`,
  `include_images=false`, `include_page_images=false`, `abort_on_error=true`.

## Inputs

The inputs are small synthetic files written for this repository; no
third-party document or image is included.

| Input | sha256 | Fixture |
| --- | --- | --- |
| `text.pdf`, 2 pages, section headers and body text | `c04f57050ccfa8772b7ec1bd21750a45288066c22ef560afe8c9756aa6273689` | `text-pdf.docling.json` |
| `scanned.pdf`, 1 image-only page, RapidOCR | `b520cb2dd01c30e1761a5ba674b079e3ee12c6a8d5e3a7f46f83bd4e6b89fb1e` | `scanned-pdf.docling.json` |
| `headings_table.docx`, Title, Heading 1, Heading 2, 3x2 table | `c6d531cf5b77d0b8d5ce967c51b04fa2e00a72e23c060b28b4c8a4b7cd130860` | `docx-headings-table.docling.json` |

## Fixture files

| File | sha256 | Shape |
| --- | --- | --- |
| `text-pdf.docling.json` | `34c40db9bb22d1dfc498d04a5b1ad432bf4fb62b3ddb977b4f67e8bcfef2d6e2` | 9 text items on pages 1 and 2; four flat level-1 `section_header`s (`do_pdf_heading_hierarchy` is off) |
| `scanned-pdf.docling.json` | `3244c40c60ed001ece035bea25a40bdd2e30aedc7e4698d72abc67ec051d0a7d` | 1 OCR text item on page 1 |
| `docx-headings-table.docling.json` | `824d79fe48f902f657e8dbf01d02889b41dee04030d6d0b9d65d7d8e62d86dfa` | 8 text items (`title`, level-1 and level-2 `section_header`, paragraphs) and one 3x2 table; DOCX items carry no `prov`, so `pages` is empty |

The DOCX fixture has a nested body tree: the title owns the two top-level
sections, and the table sits between the paragraphs of `Measurements`. The PDF
fixtures have a flat body list.

## Re-running

The layout model is fetched from `docling-project/docling-layout-heron` at
Hugging Face revision `main`, which is not pinned by the release, so a re-run
is not bit-identical. Commit a regenerated JSON only after checking the
expected chunks in the tests. Nothing downloads models during `make test`;
these files are static inputs.

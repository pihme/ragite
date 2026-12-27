---
type: Fact
title: CI jobs required before ready-for-qa
description: "A normal pull request is ready for QA only after test, fresh-checkout, both parity legs, coverage, release-profile, and release-inputs succeed."
generated: { by: agent/cli, at: "2026-12-27T13:39:18Z" }
status: stable
---

Those job ids are test, fresh-checkout, parity-platform, coverage, release-profile, and release-inputs. parity-platform's display names are parity (macos-latest) and parity (windows-latest). Both legs count.

release-pr-check, release-plz-pr, and release-plz-release are skipped on a normal pull request.

A coverage failure whose log is only HTTP 403 from binaries.sonarsource.com is the scanner download, not a code defect. Rerun the failed jobs once. Do not change the repository to work around that 403.

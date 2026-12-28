---
name: Bug report
about: Report a reproducible parser or tooling problem
title: '[BUG] '
labels: bug
assignees: ''
---

For suspected security or data-integrity issues, follow SECURITY.md privately.
Keep licensed data and credentials out of reports.

**Expected and observed behavior**

Include the first differing byte offset or message sequence, tag and field if known.

**Minimal reproduction**

Provide a command, a synthetic frame or packet, and the relevant chunk boundaries.
For a callback failure, include the callback result and checkpoint before and after.

**Environment**

- OS and architecture
- Output of `rustc -Vv`
- Lunary version or Git revision and enabled features
- Entry point and validation policy
- Feed specification revision, if known

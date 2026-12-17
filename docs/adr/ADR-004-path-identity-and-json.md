---
id: ADR-004
title: "Windows path display, input normalization and item identity"
status: accepted
date: 2026-12-16
superseded_by: null
issues: []
scope: [windows-port, paths]
---

# ADR-004: Windows path display, input normalization and item identity

## Context
The JSON shapes in `src/model.rs` are a contract with the app (`app/Sources/Poo/Model.swift`), MCP and agents, and `SCHEMA` is currently `2`. Windows paths arrive with `/` or `\`, drive letters, case-insensitive volume semantics, environment tokens such as `%LOCALAPPDATA%`, and long-path forms, while item IDs must stay stable across scans and cleans. Users and agents still expect native absolute paths in output.

## Options considered
1. **Emit normalized lowercase POSIX-style paths everywhere:** Makes comparisons easy, but the app, CLI and agents expect native absolute Windows paths, and the JSON contract would change.
2. **Use raw input paths as identity:** Avoids normalization code, but case and separator variants produce duplicate items and unstable IDs, and unresolved environment tokens behave inconsistently.
3. **Separate display paths from normalized identity:** Keep native absolute paths in JSON, normalize internally per volume, derive stable IDs from the normalized canonical path, and use extended-length paths for filesystem calls.

## Decision
Emit native absolute display paths in JSON, accept both `/` and `\` as input, and compare paths by a case-insensitive normalized identity per volume. Derive stable item IDs from the normalized canonical path. Use extended-length (`\\?\`) paths internally so long trees work. Unresolved environment tokens do not match any item. JSON changes remain additive, so `SCHEMA` stays `2`.

## Consequences
- **Positive:** Existing consumers keep their contract, IDs stay stable across input spellings and case differences, and long paths work without changing the display format.
- **Negative / risks:** Every path comparison and ID producer must go through the volume-aware identity helper; displaying a native path while operating on an extended-length path requires care in error messages and tests.

## Verification and links
- **Code / contracts:** `src/model.rs` (`SCHEMA`, `Item.id`), `src/util.rs` (`expand`), `app/Sources/Poo/Model.swift`
- **Tests:** `tests/path_identity.rs` (planned)
- **Tracker:** none

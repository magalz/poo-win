---
id: ADR-003
title: "Optional os field on mods and rules"
status: accepted
date: 2026-12-16
superseded_by: null
issues: []
scope: [windows-port, rules]
---

# ADR-003: Optional os field on mods and rules

## Context
All built-in knowledge lives in `rules/core/*.toml`, including macOS-only rule files such as `macos-apps.toml` and `macos-browsers.toml`, and user mods may target one platform. Neither `ModFile` nor `RuleSpec` in `src/model.rs` has a platform selector, so catalog counts and item listings would otherwise include rules for the wrong OS. Existing user mods must continue to load unchanged.

## Options considered
1. **Separate Windows rule directories or config switch:** Splits the catalog by OS outside user mods, duplicates shared rules, and gives user mods no way to declare their platform.
2. **Platform checks scattered in rule matching code:** Keeps the TOML schema unchanged, but platform knowledge leaks into Rust code and each new rule must remember to gate itself.
3. **Optional `os` field on mods and rule files:** Rules stay declarative; absent or empty means all platforms, and more specific scope overrides broader scope.

## Decision
Add an optional `os` field with allowed values `macos`, `linux` and `windows`. Precedence is three levels: a rule's `os` overrides the file-level `os` in a non-manifest TOML file, which overrides the `mod.toml`-level `os`. Absent or empty means all platforms; a rule that omits `os` inherits the file-level or mod-level list, so per-file core rule groups can be scoped. The catalog filters by the current platform before counting or showing anything. An invalid value is a load error reported like other mod validation failures. Existing user mods remain compatible because the field is optional.

## Consequences
- **Positive:** Built-in macOS rules stop matching on Windows, shared rules need no duplication, and user mods stay portable.
- **Negative / risks:** Mod authors must validate new values on all platforms; catalog filtering order matters so counts and listings agree with the rules that can actually match.

## Verification and links
- **Code / contracts:** `src/model.rs` (`RuleSpec`, `ModFile`), `src/catalog.rs`, `rules/core/*.toml`, `docs/mods.md`
- **Tests:** `tests/rule_os.rs`, `tests/rule-fixtures/`, `cargo run -- mods validate --text`
- **Tracker:** none

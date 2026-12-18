# CLAUDE.md

## Architecture in seven lines

1. `milo-guards` is a set of guards for AI agents on your own machine: a Rust Cargo workspace in `crates/`. Each guard reads what an agent is about to do and says it is safe, or risky and why.
2. `core` (`milo-guards-core`) is what every guard shares: the `Paths` a command is judged against (cwd, home, workspace folders), the verdict types (`Assessment`, `Finding`, the `RuleName` trait with stable wire names), the path model (where a path lands), and a test kit behind the internal `__testing` feature.
3. `shell` (`milo-guards-shell`) is the shell guard, `judge(line, Shell, &Paths)`. It parses POSIX shell, PowerShell and cmd with tree-sitter, and judges programs, flags, operands and redirects, never the raw text. When a line gives an interpreter Python, JavaScript, Ruby or Perl inline, the shell reads that code with `code` (`milo-guards-code`). The `code` crate is a reader, not a guard: `read` returns the acts the code is certain to do, and `understand` returns whether all of it was read. Without the shell's `inline` feature (on by default), every inline line is unknown.
4. `guards` (`milo-guards`) is the one crate a caller depends on; it re-exports each guard and the `code` reader behind a feature; every guard but `secrets`, and the `code` reader, are on by default (`shell`, `file`, `url`, `script`, `code`).
5. Every guard keeps the contract: no I/O and no environment reads, deterministic, no policy, what cannot be read is risky, never panics. Enforced, and where: no I/O and no environment reads by `tools/repo-check/tests/contract/` (a scan of each crate's source and `build.rs`) and the `disallowed-*` lists in `clippy.toml`; never panics, and a line too long or too deep comes back risky, by each guard's `tests/robust.rs` (the shell's `tests/robust/`). Deterministic follows from no I/O, and `crates/guards/tests/promises.rs` also holds every entry point to the same answer twice. No policy has no test of its own: it follows from an API that only reports.
6. A guard depends only on `core`, its own parsers and the `code` reader, never on another guard, and `code` depends on no guard. The test `tools/repo-check/tests/contract/` checks this in every `Cargo.toml`, including renamed and path dependencies. Policy (what to do with a risky finding) is the caller's.
7. tree-sitter is held at 0.26 because callers that also link tree-sitter hold it there, and its `links` key allows one version per lockfile; `just verify` is the one gate, with the one Rust `rust-toolchain.toml` pins.

## Before you change code

- Read `GUIDELINES.md`: the rules, each with a link to its detail in `docs/design/`. Its rules win on any conflict.
- Read `CONTRIBUTING.md` before you run the gates or open a pull request: how to build, test and submit, and the only place the gates are described.

## Development rules: model roles

Each role in work on this repository runs on its own model, every one at high effort:

| Role | Model | Model ID |
|---|---|---|
| Main agent (supervisor) | Opus 5.5 | `claude-opus-5-5` |
| Planner and research | Fable 5.2 | `claude-fable-5-2` |
| Developer | Sonnet 5.5 | `claude-sonnet-5-5` |
| Reviewer | Opus 5.5 | `claude-opus-5-5` |
| Mechanical and simple tasks | Haiku 5.5 | `claude-haiku-5-5` |

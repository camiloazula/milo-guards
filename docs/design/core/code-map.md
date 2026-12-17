# Core: code map

Where each part of `milo-guards-core` lives in `crates/core/src`. What core
does, and why, is in [the design page](../core.md). Paths below are relative
to `crates/core/src`.

## A path's route

A guard builds one `Resolver` from the caller's `Paths`, then asks it where
each path lands. Each row names the file and the function to start reading
at.

| Step | Where | Start at |
| --- | --- | --- |
| Hold the caller's folders | `paths.rs` | `Paths` |
| Build the resolver, and the trees of links and mounts | `resolve/build.rs`, `resolve/land/build.rs` | `Resolver::new` |
| Take the question | `resolve/places.rs` | `place`, `place_into`, `place_name`, `places` |
| Read the path each way it can be meant | `resolve/places.rs` | `place_as`, `readings` |
| Follow named links and drive mounts | `resolve/land.rs`, `resolve/land/walk.rs`, `resolve/mount.rs` | `landings` in `resolve/places.rs` |
| Spell the location out, with `..` and drives | `resolve/judge.rs`, `resolve/windows.rs`, `resolve/device.rs` | `locate_dots` |
| Judge one location | `resolve/judge.rs` | `judge` |
| Name a secret, a startup file or a protected path | `resolve/named.rs`, `resolve/startup.rs`, `resolve/holds.rs` | `named_at` in `resolve/judge.rs` |
| Choose the most serious reading | `resolve/severity.rs` | `of` |
| Give the answer | `place.rs` | `Place` |

A wildcard in a path goes through `spelling/glob.rs`: what a pattern part can
match, and whether it can reach a secret (`resolve/picks.rs`,
`resolve/reaches.rs`).

## The modules

One line for each `mod` in `lib.rs`.

| Module | What it holds |
| --- | --- |
| `canonical` | Canonical equivalence of names: `é` as one character or as `e` and an accent. Its folder holds the Unicode tables. |
| `paths` | `Paths`, the folders a guard judges against, and what a caller adds to them: protected paths, secrets, links and drive mounts. |
| `place` | `Place`, where a path lands, and what touching it means. |
| `reasons` | The reasons and ways out that the shell guard and the script guard say in the same words. For the guards, not callers. |
| `resolve` | The `Resolver`: where a path lands, by its spelling alone. Most of the crate is in its folder. |
| `spelling` | Helpers for guards that take a path's spelling apart before the resolver, such as wildcard patterns. |
| `testing` | What a guard's tests share, behind the internal `__testing` feature: sample folders and a table check. |
| `verdict` | What a guard answers: `Assessment`, `Finding` and the `RuleName` trait. |

## Inside `resolve/`

| File | What it holds |
| --- | --- |
| `build.rs` | Building a resolver from the caller's folders. |
| `device.rs` | Devices and shares, and the parts of a relative path. |
| `holds.rs` | Whether a folder holds a protected path, and the workspace a path is in. |
| `judge.rs` | Judging one location: which place it is. |
| `kernel.rs` | The kernel's own paths and the repository's (`kernel`, `git`). |
| `land.rs`, and the folder `resolve/land/` | Where a path lands once the caller's named links are followed. |
| `matching.rs` | Matching names and patterns, with case and canonical folding. |
| `mount.rs` | Where a POSIX path lands once a named drive mount is followed. |
| `named.rs` | The protected and secret names a path spells. |
| `picks.rs` | What a pattern picks below a folder (`picks_secret`). |
| `places.rs` | The public questions, and the readings, cuts and landings of a path. |
| `queries.rs` | Yes-or-no questions about a path: links, shares, own names. |
| `reaches.rs` | Whether reading a path can reach a secret below it (`reaches_secret`). |
| `render.rs` | A path's key and absolute text, and where it is located. |
| `sensitive.rs` | Whether the working folder is clear, and which sensitive place a location is. |
| `severity.rs` | How serious a place is, to choose among a path's readings. |
| `startup.rs` | The files a tool runs on its own (`STARTUP`). |
| `tables.rs` | The data tables a path is looked up in. |
| `windows.rs` | Windows path syntax: drive letters, UNC and share roots. |
| `work.rs` | The work a walk through mounts and links may spend. |

## Where do I add…

- **A secret, sensitive file or system folder.** The tables in
  `resolve/tables.rs`: `POSIX_SECRETS`, `WINDOWS_SECRETS`, `SENSITIVE`,
  `POSIX_SYSTEM` and `WINDOWS_SYSTEM`. A file a tool runs on its own goes in
  `STARTUP`, in `resolve/startup.rs`. Add a case line to the case
  file of what it checks in `crates/core/tests/cases/`.
- **A new kind of place.** `Place` in `place.rs`, then `judge` in
  `resolve/judge.rs`, and its weight in `resolve/severity.rs`. A new variant
  is a change every guard sees: read [The path model](../core.md#the-path-model)
  first.
- **A reason both the shell and script guards say.** `reasons.rs`.

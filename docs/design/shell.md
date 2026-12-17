# Shell

`milo-guards-shell` judges a shell line before it runs. It reads POSIX shells
(`sh`, `bash`, `zsh` and the ones that share their syntax), PowerShell and
Windows `cmd`. Where each part lives in `crates/shell/src` is in the
[code map](shell/code-map.md).

```rust
judge(line, shell, &paths) -> Assessment
effect(line, shell, &paths) -> Effect
effect_paths(line, shell, &paths) -> Option<Vec<ReadPath>>
locate(line, shell, &paths) -> Vec<Located>
explain(line, shell, &paths) -> Explanation
```

The argument `shell` is a `Shell`: `Posix`, `PowerShell` or `Cmd`.
`Shell` is `#[non_exhaustive]`, since a shell with a grammar of its own may be added.
So a caller's `match` on it needs a fallback arm.
The argument `paths` comes from `Paths::new(cwd, home, workspaces)`.

The answer is `Safe`, or `Risky` with every finding.
A finding holds these:

- a rule;
- a reason a prompt can show;
- the argument it is about;
- where there is a real way out, what to do instead ([below](shell/rules.md#what-to-do-instead)).

The guard reads the line and never runs it.
It touches neither the file system nor the environment.

There are four more answers from the same split:

- `effect` says whether the line only reads. See [Reads only](shell/effect.md#reads-only).
- `effect_paths` lists the paths a reads-only line reads, so a caller that can look at the disk checks them. See [The paths a line reads](shell/effect.md#the-paths-a-line-reads).
- `explain` shows how a line was read, for a person debugging a verdict. See [Explaining a line](shell/effect.md#explaining-a-line).
- `locate` gives the findings of `judge` with where in the line each is. See [Where a finding is](shell/finding-ranges.md#where-a-finding-is).

The guard only reports. What to do about a finding is the caller's choice, and
nothing here knows about asking, refusing or modes. The types are core's; see
[Core](core.md).

## How it works

A line is judged in three steps.

1. **Split** the line into units, one for each program it runs.
2. **Detect**: rules read each unit and judge each path.
3. **Combine**: the line is safe only when no unit is risky. A risky line
   carries every finding.

The modules follow the steps:

| Module | What it does |
| --- | --- |
| `posix`, `powershell`, `cmd` | split a line with their grammar |
| `launch` | takes wrappers off, and reads scripts handed to shells |
| `unit` | holds the unit, and the helpers that read its arguments |
| `detect` | holds the rules |
| `variable_values` | keeps what a POSIX line sets its variables to, for the places bash reads a value again as code |
| `path` | the shell's side of the path model |
| `inline_code` | finds the code an interpreter is given inline, and turns what `milo-guards-code` reads in it into units |

For the last, see [Inline code](shell/inline-code.md#inline-code) and [Code](code.md).

## The pages

The rest of the design is in pages of its own, in `docs/design/shell/`.
[The code map](shell/code-map.md) says where each part lives in `crates/shell/src`.

- [Splitting](shell/splitting.md): how a line is split with each shell's grammar, hidden names and extended patterns.
- [Wrappers and scripts](shell/wrappers-and-scripts.md): wrappers, package runners, launchers, scripts handed to shells, and the limits of a line.
- [Actions that run later](shell/run-later.md): traps, aliases, functions and values read again as code.
- [Where a line is](shell/working-folder.md): how `cd` and the wrappers that change folder move the line.
- [The rules](shell/rules.md): the rules, what to do instead, stopping processes, git, `Invoke-Expression`, the firewall and the exhaustive rule enum.
- [Unpacking archives](shell/archives.md): writing, unpacking and removing archives, and the commands an archiver runs.
- [Machine settings on macOS and Linux](shell/machine-settings.md): security switches, the firewall, services and backups.
- [Values only known when they run](shell/unknown-values.md): what a value only known when it runs can hide, and what cannot be read at all.
- [Reading more than one unit at a time](shell/several-units.md): risks that only show when units are read together.
- [Paths](shell/paths.md): how a path is judged, programs that write the file they name, files a tool runs on its own, protected paths.
- [Inline code](shell/inline-code.md): Python, JavaScript, Ruby and Perl given to an interpreter inline.
- [Reading a key](shell/secrets.md): how a key is read, and the secrets that leave the machine.
- [Data in a database](shell/databases.md): `drop_data`: statements a database client is given.
- [Containers, clusters, infrastructure and the cloud](shell/resources.md): `destroy_resources`: containers, clusters, infrastructure as code and cloud CLIs.
- [Reads only](shell/effect.md): `effect` (reach, the paths a line reads, the readers) and `explain`.
- [The grammars beside the real shells](shell/grammars.md): the parsers' grammars set beside the shells they stand for.
- [Where a finding is](shell/finding-ranges.md): where a finding is in a line, and what a range covers.
- [Tests](shell/tests.md): the tests of the shell guard.

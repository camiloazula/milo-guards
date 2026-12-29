# Unpacking archives

Part of [the shell guard's design](../shell.md).

This page is about archivers and compressors.
It covers where an archive is unpacked, what an archive or a compressed file written is judged as, and archiving that deletes what it packs.
It ends with the commands an archiver runs.

## Where an archive is unpacked

An archive unpacked into a folder writes into that folder.
The folder is judged as the destination of `cp` is, by where it resolves (see Paths).
With no folder given, it is the working folder, as moved by a `cd`.

The paths stored inside the archive are not in the line, and are not read.
So a folder that holds a protected path is an `overwrite`, the workspace itself included.
The reason is "may change the agent's settings" (see [Protected paths](paths.md#protected-paths)).
An example is `tar -xf x.tar` in a workspace with a protected `.agent`.

`tar -P` keeps the stored paths as stored, a leading `/` and `..` included, with a mode that extracts.
Its other names are `--absolute-names`, and bsdtar's `--absolute-paths`, by any prefix of three letters or more.
So the paths land anywhere, whatever folder `-C` names.
The finding is `overwrite`, "unpacks to absolute paths only known when it runs".
`tar -cPf`, `tar -tPf` and `tar -xOPf` write no file, and stay safe.

| Program | Folder | Writes nothing |
| --- | --- | --- |
| `tar`, `gtar`, `bsdtar` | `-C dir`, `-Cdir`, `--directory dir`, `--directory=dir`, `--one-top-level=dir` (every one given); an old-style first argument (`tar xf x.tar -C dir`) is read too | no `-x`/`--extract`/`--get`; `-t`, `-c`, `-r`, `-u`, `-A`, `-d`; `-O`/`--to-stdout` |
| `unzip`, `bsdunzip` | `-d dir`, `-ddir`, inside a bundle (`-qod dir`) | `-l`, `-v`, `-t`, `-Z`, `-p`, `-c`, `-z` |
| `7z`, `7za`, `7zr`, `7zz` | `-oDIR` (every one given); `x` and `e` only | any other command (`l`, `a`, `t`) |
| `Expand-Archive` | `-DestinationPath`, or the second positional argument (the first when `-Path` or `-LiteralPath` is named) | |
| `cpio`, `gcpio`, `bsdcpio` | copy-in (`-i`, `--extract`): `-D dir`, `-Ddir`, `--directory=dir` (every one given); pass-through (`-p`, `--pass-through`) copies into its first operand, under `-D` | `-t`/`--list`, `-o`/`--create`, `--to-stdout`, `--only-verify-crc` |
| `ditto` | `-x`: the last operand, after the archives; with neither `-x` nor `-c`, `ditto` copies into its last operand (`copies into …`), as `cp` copies into its destination | `-c` |
| `pax` | `-r`: the working folder; `-r -w` copies into the last operand | `-w` alone, neither (a listing) |
| `unrar`, `rar`, `WinRAR.exe` | `x` and `e` (any case): an operand after the archive's name that ends with `/` or `\`; any other, which may be a folder that exists; `-op<dir>`; the working folder when no operand ends with a separator and no `-op` is given | any other command (`l`, `t`, `p`, `a`) |
| `unar` | `-o dir`, `-output-directory dir` (one dash or two); the working folder without one; the word after a dynamic word that may be `-o` | `-o -` (to the screen) |
| `jar` | `x`, `-x`, `--extract`: the working folder, and `-C dir`, `--dir dir`, `--dir=dir`, which a JDK from 21 on unpacks into instead | `c`, `t`, `u`, `i`, `--list`, `--describe-module`, `--validate` |
| `aunpack`, `atool -x` | `-X dir`, `-Xdir`, `--extract-to=dir`, `--extract-to dir`, from `--extract-` on, as Perl's `Getopt::Long` takes a unique prefix (`-X` alone also extracts with `atool`); the working folder without one; the word after a dynamic word that may be `-X` | `-S`/`--simulate`; `atool -l`, `-c`, `-d`; `arepack` (`atool -r`) unpacks only into a folder of its own |
| `python -m zipfile`, `python -m tarfile` (any Python of the interpreter table) | `-e ARCHIVE DIR` (`--extract`, any prefix of it): every word after the archive (see below the table) | `-l`, `-c`, `-t` (also in a bundle, `-vl`) |
| .NET `ExtractToDirectory`, `ExtractToFile` (PowerShell) | the second argument of a static call made with `::`, the first of one called with `.`, or both (see below the table) | |

More of the Python and .NET rows:
- `tarfile` unpacks into the working folder with no `DIR`.
  It does so too with the archive attached to the option (`--extract=a.tar`, `-ea.tar`).
  A word after an attached archive, which `argparse` refuses, is judged too.
- A single-dash word is a bundle of letters, as `argparse` reads it, so `-ve` is `-v -e`.
- A static .NET call is made with `::`: `[IO.Compression.ZipFile]::ExtractToDirectory('x.zip', $HOME)`.
  The type may be `ZipFileExtensions`, `[Formats.Tar.TarFile]`, a type held in a variable (`$t::ExtractToDirectory(…)`), or one in parentheses.
- A call with `.` is on an archive or an entry: `$zip.ExtractToDirectory(dir)`, `$entry.ExtractToFile(path)`.
- Both of the first two arguments are judged when the operator cannot be read.
- The folder is judged as `Expand-Archive -DestinationPath` judges it, and the file as `Out-File -FilePath` does.

### tar's long options and modes

`tar` takes a long option written as a unique prefix.
The guard reads that for the modes and `--to-stdout`, as well as for `--directory`.
A mode is read from the shortest prefix that no other long option of GNU tar or bsdtar starts with:

- `--cr`, `--ap`, `--up` and `--ge` are `--create`, `--append`, `--update` and `--get`;
- `--ext` is `--extract`, since `--ex` may be `--exclude`;
- `--to-s` is `--to-stdout`;
- other options take three letters or more.

A tar line whose mode is dynamic is judged as if it extracted.
Examples are `tar "$mode" -f x.tar -C ~` and `tar $mode -C ~`.
The exception is a line where a mode letter or long mode is read.
So `tar -czf "$out" -C ~ .` writes no folder, as `-c` is read.

### `--cd`, `-H` and `-L`

`tar --cd dir` is bsdtar's spelling of `-C dir`, also `--cd=dir`.

`-H` and `-L` take a value in GNU tar: a format, and a tape length.
In bsdtar they take none, and follow links.
The reading is cautious.
The word after the letter, or the rest of its bundle, may be an option or hold a `C`, which no format or length is.
Then it is read as bsdtar reads it.
So `tar -xf x.tar -H -C /etc`, `tar -xf x.tar -L -C /etc` and `tar -xf x.tar -HC /etc` are judged into `/etc`.
And `tar -xf x.tar -H ustar -C build` stays safe.

No tar unpacks such a line.
GNU tar refuses a format or a length that is an option.
bsdtar refuses `-H` and `-L` with `-x`.
The old-style bundle (`tar xHf x.tar -C /etc`) is read the GNU way, which both tars refuse too.

### The other unpackers

The other unpackers read their folder as `tar` does, with the choices below.

**A dynamic mode** may be the one that unpacks:

- `cpio "$mode" -D ~`;
- `jar "$mode" a.jar`, from the home directory;
- `pax "$mode"`, into the working folder, and into the last operand when there are two;
- a `python -m zipfile` or `tarfile` line with no mode read but a dynamic one. It unpacks into a dynamic folder.

`ditto` with a dynamic argument, and no `-c`, unpacks into its last operand.

In `unar`, a dynamic word that may be `-o` takes the word after it as the folder (`unar "$o" ~ a.zip`).
One that may split into words (`unar $OPTS a.zip`) may hold `-o` and a dynamic folder.

**`unrar` and `rar`** take an operand as the folder in two cases:

- it ends with a separator;
- it names a folder that exists, which the line does not show.

So every operand after the archive's name, but `@list` files, is judged as a folder.
So `unrar x a.rar notes.txt ~/` and `unrar x a.rar ~` unpack into the home directory.
And `unrar x a.rar build/` is safe.
A dynamic switch that may be `-op` names a dynamic folder.

**`jar x` with `-C`** is judged into both the working folder and the folder `-C` names.
A JDK before 21 unpacks into the working folder, whatever `-C` says.

**The stored paths may be kept as they are**, so they land anywhere.
The reason is "unpacks to absolute paths only known when it runs".
These keep them:

- `cpio --absolute-filenames` (GNU), or `--insecure` (bsdcpio);
- `jar` with `P` (`jar xPf`);
- `unrar -ep3`;
- `python -m tarfile --filter fully_trusted`, or a dynamic filter.

`pax -s` renames each stored path by a rule that only meets the names when it runs.
The reason is "unpacks to paths only known when it runs", and `copies to …` with `-rw`.

**Some unpackers restore an absolute path stored in the archive as it is, by default:**

- GNU cpio without `--no-absolute-filenames` (`--no-a`, or any longer prefix);
- `pax -r`;
- Python's `tarfile` before 3.14 without `--filter`.

The stored paths are not in the line, so such a line may write anywhere.
So it is `overwrite`, "unpacks to absolute paths only known when it runs", wherever it unpacks.
So `cpio -idm < a.cpio`, `pax -r -f a.pax` and `python3 -m tarfile -e a.tar` are `overwrite` in the workspace too.
Judging so is the cautious choice.

`cpio` may be GNU cpio or bsdcpio, and is read as GNU cpio.
`bsdcpio` strips the leading `/` unless `--insecure` is given.
A `--filter` of `data` or `tar` strips it too.
So these stay safe:

- `bsdcpio -idm < a.cpio`;
- `cpio -idm --no-absolute-filenames < a.cpio`;
- `python3 -m tarfile --filter data -e a.tar`.

`tar`, `unzip`, `7z`, `unrar` and `jar` strip it by default, as Python's `zipfile` does.
The program `pax` has no option that does, other than a rename of its own (`-s`), which is judged above.

**Archives written.**
`cpio -o`, `ditto -c`, `pax -w` and `jar c` write an archive.
Such a write is judged in [Archives and compressed files written](#archives-and-compressed-files-written).
Plain `ditto src dst` copies `src` into `dst`, which is judged as the destination of `cp`.
So `ditto src ~` copies into the home directory.

### The reasons

The reasons say one of these:

- `unpacks into your home directory`;
- `unpacks into a folder outside the workspace`;
- `unpacks into a folder only known when it runs`.

For `cpio -p`, `pax -rw` and plain `ditto`, they say `copies into …`.
A folder that is the workspace, inside it, or a temporary file is not risky.

# Archives and compressed files written

An archive written is a write of its file, judged where it lands as any write is (see Paths, "writes to …").
These are `overwrite`:

- beyond the workspace;
- a startup file, or a protected one;
- a dynamic one.

`-` is the program's output, which a redirect sends on, and writes no file.

| Program | The archive it writes | Writes none |
| --- | --- | --- |
| `tar`, `gtar`, `bsdtar` | every `-f file` (`-ffile`, the `f` of an old-style bundle, `--file`, `--file=`, any prefix of three letters or more), with `-c`, `-r`, `-u`, `-A` (`--catenate`, `--concatenate`) or `--delete`, or with a dynamic mode; it is opened from where the line runs, whatever `-C` says | `-x`, `-t`, `-d` |
| `cpio`, `gcpio`, `bsdcpio` | copy-out (`-o`, `--create`): `-F file`, `-O file`, `--file=file` (from `--fi`, the shortest unique prefix); a dynamic mode may be copy-out | copy-in and pass-through, where `-F` is the archive read |
| `pax` | `-w` without `-r`: `-f file` (`-ffile`); a dynamic mode may be `-w` | `-r`, `-rw` |
| `jar` | `c`, `u` (`--create`, `--update`): the value of `f` (`--file`) | `x`, `t`, `i` |
| `zip` | its first operand (a dynamic name is one too), and `-O file` (`--output-file`) | `-sf` (`--show-files`) |
| `7z`, `7za`, `7zr`, `7zz` | `a`, `u`, `d`, `rn` (any case, or a dynamic command, said as what it may do): the operand after the command | any other command |
| `rar`, `WinRAR.exe` | `a`, `m`, `mf`, `u`, `f`, `d`, `c`, `ch`, `k`, `rn`, `rr`, `s` (any case, or a dynamic command, said as what it may do): the operand after the command | `unrar`, `x`, `e`, `l`, `t`, `p`, `v` |
| `ditto` | `-c`: its last operand | |
| `apack`, `atool -a` (`--add`) | its first operand; `--save-outdir=file` (aunpack too) writes `file`; atool takes a unique prefix of a long name (`--ad`, `--sav`), and a dynamic mode may be `-a`, `-r` or `-x`, said as what it may do, and may write any operand | `-S`, `--simulate` written whole |
| `arepack`, `atool -r` (`--repack`, from `--r`) | its second operand (`arepack a.tgz ~/.bashrc`), or its only one; with `-e` (`--each`, from `--ea`) every operand, each written again beside itself in the format `-F` names, judged by its name as written | `-S`, `--simulate` written whole |
| `python -m zipfile`, `python -m tarfile` | `-c ARCHIVE …` (`--create`): the archive | |
| `Compress-Archive` | `-DestinationPath`, or the second positional argument (the first when `-Path` or `-LiteralPath` is named) | |
| .NET `CreateFromDirectory`, `CreateFromDirectoryAsync` (PowerShell) | the second argument (`[IO.Compression.ZipFile]::CreateFromDirectory('src', 'C:\Windows\x.zip')`, `[Formats.Tar.TarFile]`, a type held in a variable), both of the first two when the operator cannot be read; a stream given there is a dynamic file | |
| .NET `ZipFile.Open`, `OpenAsync` (PowerShell) | the first argument of `::Open` on `[…ZipFile]` (`System.IO.Compression.ZipFile`, or its end after a dot, so not `[Evil.ZipFile]`; the mode's type likewise) or on a dynamic type (`$t::Open(…)`), with a mode of `Create` or `Update` (`'Create'`, `1`, `[IO.Compression.ZipArchiveMode]::Update`), a dynamic one, or none | a mode written out as `Read` (`'Read'` in any case, `0`, `[IO.Compression.ZipArchiveMode]::Read`) |

### The .NET calls

The two .NET calls are judged as `Compress-Archive -DestinationPath` of the archive.
For `CreateFromDirectory`, `-Path` is the folder it reads.
So `…::CreateFromDirectory("$HOME\.ssh", 'build\x.zip')` reads secrets, as `Compress-Archive` of that folder does.

`ZipFile.Open` reads the archive in every mode, judged as `Get-Content` of it.
So `…::Open("$HOME\.ssh\id_rsa", 'Read')` reads a secret, as `OpenRead` does.

`ZipFile.Open` on the type written out is then no other open of a file.
So `[IO.Compression.ZipFile]::Open('build\x.zip', 'Create')` and `…::Open('C:\Windows\x.zip', 'Read')` stay safe.
The generic "calls .NET to write or open files" still holds every other type's `Open` (`[IO.File]::Open(…)`, `$zipFile::Open()`).

### The archive's name

The archive is judged by its name as written.
`zip`, `7z`, `rar` and `Compress-Archive` add an extension to a name with none, which is not read.
So a name that is a startup file or a hook without its extension is judged as one, the cautious reading.
Examples:

- `tar -cf ~/.bashrc src`, `cpio -o -F ~/.bashrc < list` and `zip ~/.bashrc src` write a shell startup file;
- `tar -cf ../x.tar src` writes a file outside the workspace;
- `tar -czf "$out" src` writes a dynamic file, as `echo x > "$out"` does;
- `tar -cf x.tar src`, `tar -czf - src` and `tar -cf /tmp/x.tar src` stay safe.

A dynamic mode or command may be the one that writes (`7z "$c" ~/.bashrc src`, `tar "$mode" -f ~/x.tar`).
Then each write is said as what it may do.
An example is "may write to a shell startup file with an option only known when it runs".

### Argument files

`jar` takes more arguments from an `@file`, which the line does not show, and which may hold any mode or folder.
So an argument that starts with `@` is `unknown`, "takes arguments from a file the guard does not read".
An example is `jar xf a.jar @opts`.

The `@list` files of 7-Zip and RAR hold only the names of members, and no switch.
Those are judged in [Archiving that removes what it archives](#archiving-that-removes-what-it-archives).

### Compressors

A compressor run on a file replaces it:

- `gzip x` writes `x.gz` beside it, and deletes `x`;
- `gzip -d x.gz` (`gunzip`) writes `x`, and deletes `x.gz`.

The file it deletes is judged as the operands of `rm` are ("deletes …").
The file it writes is judged as any write.
So `gzip ~/.bashrc` is `delete` ("deletes a shell startup file") and `overwrite`.
And `gunzip ~/.bashrc.gz` writes a shell startup file.
`gzip src/a.txt` and `gunzip src/x.gz` stay safe.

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

### `-c` and the input

`-c` (`--stdout`, `--to-stdout`) writes to the screen, and deletes nothing.
The exception is when `-o` names a file:

- `zstd -c -o x` writes `x`, and deletes with `--rm`;
- `brotli -o x -c` writes `x` too.

So a file `-o` names is always judged.
Judging it so is the cautious reading of `zstd -o x -c`, which writes to the screen.
The program `pixz` ignores `-c`, and `bzip3` writes a second operand with it.
The readers `zcat`, `xzcat`, `bzcat`, `zstdcat` and `lz4cat` only read.

With no file, or `-`, a compressor reads its input and writes its output.
That goes to the screen, or to the file `-o` names.
So `zstd -d -o ~/.bashrc < x.zst` and `lz4 -d - ~/.bashrc < x.lz4` write a shell startup file.

### Modes

The modes are these:

- `-d` (`--decompress`, `--uncompress`) decompresses. The long names are read from any prefix of three letters or more, as `getopt_long` takes it;
- `-z` (`--compress`) compresses;
- `-t` (`--test`) and `-l` (`--list`, where the program has it) test or list. They write nothing but a file `-o` names (`pixz -l -o x` opens `x`).

The last mode given wins, as in `xz`, `zstd`, `bzip2` and `lz4`.
So `xz -t -z ~/.bashrc` and `xz -ld ~/.bashrc.xz` delete and write.
And `xz -z -t ~/.bashrc` writes nothing.
GNU `gzip` keeps testing after a later `-d`, which is read the same way, the cautious reading.

A dynamic word after the last `-t` or `-l` may be `-d` or `-z`, and may undo it.
Then what the line does is said as what it may do.
So `xz -t "-$M" ~/.bashrc` "may delete …".

A name with none of the suffixes the program takes off is judged as written over.
The program refuses it, but `bzip2` writes `x.out`.

### Windows' own `compress`

Windows' own `compress` keeps the files it compresses.
The program is `compress.exe`, in cmd and PowerShell.
It writes its last operand, a file or a folder.
So `compress.exe -r src C:\Windows\x` writes to a system folder.

With one operand (`compress -r x.dll`), it writes that file beside itself, with a new extension:

- for an extension of three letters or more, the last letter is made `_` (`x.dl_`);
- for a shorter one, `_` is added;
- for a name with none, `._` is added.

Its options start with `-`, and take no value.
A dynamic word is an operand, unless it starts with `-`.
So `compress -r src\a.txt %OUT%` writes to a dynamic file.

### Dynamic folders, lists and words

`-r` (`--recursive`) compresses every file in each folder it is given.
That holds but in `pixz`, which has none, and `bzip3`, where it recovers.
Each folder is deleted as `rm` judges it, and written into.
So `gzip -r ~` deletes your home directory.

A file from a list (`--files`, `--filelist`) is a dynamic path.
So is a dynamic file.
A dynamic folder keeps its text in the file written there.
So `zstd --output-dir-flat "$D" src/a` writes `"$D"/a.zst`.
The files a pipeline hands it (`find ~ | xargs gzip`) are what the stage before lists, as for `rm`.

A dynamic word that may split into words is a file, and may be options too.
One that starts as an option (`"-$L"`) is an option.
Either may be one of these:

- `-d`; both names are written;
- the option that deletes, in a program that keeps the file by default. So `zstd "--$X" ~/x` "may delete …";
- one that names the file, folder or suffix it writes. The file it writes is then a dynamic file, "may write to a file only known when it runs with an option only known when it runs".

One that may choose the format of `zopfli` (`zopfli "--$f" x`) writes the name with each suffix.

### Long options

Some long options raise what a line does: decompress, delete, name the output, recurse, read a list.
They are read from a prefix of three letters or more.
Those that lower it (`--keep`, `--stdout`, `--test`, `--list`) are read only when written whole.

# Archiving that removes what it archives

Some options make the archiver delete each file once it has packed it:

- `tar --remove-files`;
- `zip -m` (`--move`);
- `7z a`/`7z u` with `-sdel`;
- `rar m`/`rar mf`, and `rar a`/`u`/`f` with `-df`, `-dr` or `-dw`;
- `rsync --remove-source-files`, also its old name `--remove-sent-files`.

The members named on the line are judged as the operands of `rm` are (see Paths), with the same reasons:

- `tar -cf x.tar ~ --remove-files` deletes your home directory;
- `tar -cf x.tar * --remove-files` is judged as `rm -rf *`;
- `tar -cf x.tar src` and `tar -cf x.tar src --remove-files` are safe.

Packing without the option is no `delete`: `tar -cf x.tar src` is safe.
What it packs is still read.
So `tar -cf x.tar ~` is `read_secret`: it reads your home directory, and the keys in it.

| Program | Option | Members |
| --- | --- | --- |
| `tar`, `gtar`, `bsdtar` | `--remove-files` (a prefix of three letters or more), when the mode makes or adds to an archive: `-c`, `-r`, `-u` or their long forms | the operands, `--add-file` (`--add-file=f`) and every operand after `--` (see the `tar` notes below) |
| `zip` | `-m` anywhere in a bundle (`-mr`, `-rm`), `--move`, also from `ZIPOPT` | the operands after the archive's name, but those of an exclude list (see the `zip` notes below) |
| `7z`, `7za`, `7zr`, `7zz` | `-sdel` (any case), with command `a` or `u` | the operands after the archive's name, `-i!pattern` (also `-ir!`, `-ir0!`), and `@list` files, whose members the line does not show; with no operand and no `-i`, `a` and `u` pack everything in the working folder, so the member is `*`, unless `-si` (`-si{name}`, any case) packs the input instead of files |
| `rar` | command `m` or `mf` (any case); `a`, `u` or `f` with `-df`, `-dr` (to the recycle bin) or `-dw` (wiped), any case, anywhere before `--` | the operands after the archive's name, and `@list` files, whose members the line does not show; with none, everything in the working folder (`*`). A dynamic command may be `m`, and a dynamic switch that may start with `-d` may be `-df` |
| `rsync` | `--remove-source-files`, `--remove-sent-files` | every source, the operands but the last: one on this machine is judged as `rm` judges it, and one on another (`host:path`) is a `delete` ("deletes files on another machine") |

A [delete `ssh` runs on another machine](databases.md#a-delete-ssh-runs-on-another-machine) has the reason of `rsync`'s there.

The `tar` notes:
- An operand after `-C dir` (`-Cdir`, `--directory`) is under `dir`.
  A later `-C` is under the one before, up to 512 bytes.
  Past that, the operand is a dynamic path.
- A long option that is a prefix of `--incremental` (`--inc`) takes no value.
  Nor does `--mod` (bsdtar's `--modification-time`), though bsdtar's `--include` and GNU's `--mode` do.
- `-T`/`--files-from` name members in a file the line does not show, which is a dynamic path.

The `zip` notes:
- A bare `-x`/`--exclude` opens an exclude list, up to a lone `@` or the end of the line.
  The words in it are not members.
  `-xpat`, `-x=pat` and `--exclude=pat` are one value each, and open no list.
- The patterns after a bare `-i`/`--include` choose among the files under each operand.
  So each pattern is judged under each operand: `zip -mr logs.zip . -i '*.log'` deletes `./*.log`.
  With no operand, the patterns are the members.
- With neither operands nor patterns, `-u`, `-f` and `-FS` (`--update`, `--freshen`, `--filesync`) take the files the archive lists.
  Those are under the working folder, so the member is `*`: `cd ~ && zip -um x.zip` deletes in your home directory.
- `-@`/`--names-stdin` names members the line does not show.
- `-db`, `-sb`, `-ws` and `-li` are flags that take no value.
- `-UN` (`-UN=v`, `-UNv`, `-UN v`) and `--unicode` take a value, which is not an option.

### Dynamic options and operands

A `tar` mode that is dynamic is judged as if it packed (`tar "$mode" -f x.tar ~ --remove-files`).

A `tar` option that takes a value in the next argument (`--exclude ~`, `--file x.tar`) does not make that value a member.
The exception is a value that may split into words when it runs (`-f $A`, `--file=$A`, `-cf$A`).
See [Dynamic values](unknown-values.md#dynamic-values).

Nor does an option whose value is dynamic (`--file="$OUT"`, `--exclude="$SKIP"`).
It is that option, read by its name, not a member and not the mode.
`--directory="$DIR"` moves the members after it to a dynamic folder.

A dynamic operand names a dynamic member.
The exception is one that starts as an option (`"--$X"`).
With `zip`, a dynamic first operand is one too, since it may be the archive and the members together.

A pipeline's input (`ls | xargs zip -m x.zip`) is the files the stage before it lists.

With `7z`, an argument whose readable start is `-` (`-p"$PASS"`) is a switch, not an operand.
One wholly unknown (`$OPTS`) may be a switch too.
So the default `*` stays among the members when the operands that are certain are only the command and the archive.

With `zip`, a dynamic argument inside a `-x` or `-i` list may start with `-` or be `@`.
Those end the list, so the names after it are operands again.

### Members matched in every folder

A member may be matched in every folder below the one it names.
Then it finds the own entries of `.git` there.
These match so:

- `zip -R` (`--recurse-patterns`) matches each name it is given so;
- the guard takes a pattern under `zip -r` (`--recurse-paths`) to be matched so too;
- `7z` does so for every name with `-r`, and the pattern of `-ir!`;
- `7z` does so for a wildcard with `-r0` and `-ir0!`. `-r-` turns it off;
- a dynamic argument that may be the option counts.

The member's name is its last part.
It may be one of the names `.git` holds, as for `find -name`: `HEAD`, `config`, `*.pack`, `??`.
See [Reading more than one unit at a time](several-units.md#reading-more-than-one-unit-at-a-time).
Then the `.git` of the folder the member names is among the members.
So `zip -mR x.zip HEAD`, `zip -mr x.zip '*.pack'` and `7z a -r x.7z '*.pack' -sdel` delete the repository's history.
These stay safe: `zip -mR x.zip '*.o'`, `zip -R x.zip HEAD` (no `-m`), and `7z a -r- x.7z '*.pack' -sdel`.
On Unix, `zip` compares with case.
But `7z` compares without case, as on Windows, where every name does.

### Wildcards in members

`7z` matches a wildcard itself, quoted or not.
A name that starts with a dot is among the matches.

`zip` does so on Windows.
On Unix it matches wildcards only for `-x`, `-i`, `-R` (the patterns of a recursive add), and the names inside the archive.
So there `zip -m x.zip 'a*'` and `zip -mr x.zip '*git'` delete nothing.

The guard judges the members of `zip` and `7z` alike, whatever the shell.
The wildcards match names that start with a dot.
For `zip` on Unix this is a cautious choice, not how the program behaves.
So `zip -mr x.zip '*git'` is judged as a delete of `.git`, and so is the unquoted `zip -mr x.zip *git`.

`tar` is given the names the shell expands.
So `tar -cf x.tar *git --remove-files` leaves `.git`, as `rm -rf *git` does.

### bsdtar

bsdtar is the `tar` of macOS and Windows, and it has no `--remove-files`.
Before the operands, it rejects the option and packs nothing.
After them, it reads it as the name of a file to pack.

A line cannot show which `tar` runs.
So the guard reads `tar`, `gtar` and `bsdtar` alike, as GNU tar.
Reading it so is a cautious choice, not how bsdtar behaves.
So `bsdtar -cf x.tar ~ --remove-files` is `delete`.

### `ZIPOPT` and `ZIP`

`ZIPOPT` holds options `zip` reads before its own.
`ZIP` does when `ZIPOPT` holds no word.

The line may give either a value in these ways:

- in front of `zip` (`ZIPOPT=-m zip -r x.zip ~`, `env ZIP=-m zip …`);
- earlier (`export ZIPOPT=-m; zip …`, or `ZIPOPT=-m; zip …`, since the variable may already be exported);
- `$env:ZIPOPT = '-m'` in PowerShell;
- `set ZIPOPT=-m` in cmd, in any case.

The value is split as `zip` splits it, at white space.
A word that starts with `"` runs to the next `"`, and is read without the quotes.
The value is read as the first options of `zip`.

A value the line surely gives replaces the ones before it.
It is not sure in a branch, a subshell, a function body, a loop, or after `&&` or `||`.
`ZIPOPT+=…` adds to each of them.
One in front of a command is that command's only.

A value the line may not give is one more the variable may hold.
When no value the line surely gave came before, the variable may also hold what the environment gave it.
The environment's own is not read, but `zip` reads `ZIP` when `ZIPOPT` holds nothing.
The options of every value held are read, up to eight of them.
More is "gives zip options too long to read".

A value that a declaration that may fail gives is no value the line surely gives.
Such a value is judged below, with `TF_CLI_ARGS`.

An unquoted `set` in cmd ends its value at `&` and `&&`.
What follows runs in the same cmd.
So a second `set ZIPOPT=…` replaces the first, as the quoted one does.
One after `||` may not run.
One before a `|` is a stage's of its own.

`ZIP` is read too, unless every `ZIPOPT` the line may give is a value of words it knows.
So a dynamic `ZIPOPT` leaves both read.

A dynamic value may hold any option.
So it is `unknown`, "gives zip options only known when it runs".
So is one of more than 64 words or 1 KiB, "gives zip options too long to read".
The guard does not split those, so that a line of many `zip` calls costs no more than their words.

`GZIP`, `XZ_OPT` and `BZIP2` are not read.
They are options of the compressor `tar` pipes the archive through.
That can neither delete what `tar` packs, nor run a command.

# Commands an archiver runs

`tar` and `zip` can run a command through a shell, as well as pack.
The shell is `/bin/sh` on a POSIX system, and `cmd` on Windows.
Each such command is split and judged as a line of its own, nested under the archiver.
So `tar -xf x.tar --to-command='rm -rf ~'` is `delete`.
A dynamic one is `unknown`, "runs a command only known when it runs".

| Program | The command |
| --- | --- |
| `tar`, `gtar`, `bsdtar` | `--to-command`, `-I`, `--use-compress-program`, `--checkpoint-action=exec=…`, `-F`, `--info-script`, `--new-volume-script` and `--rsh-command` (see below the table) |
| `zip` | `-TT command`, `-TTcommand`, `-TT=command`, `--unzip-command` (`=command`): what tests the archive |

What each `tar` option runs:
- `--to-command` runs a filter for each member.
- `-I` and `--use-compress-program` run the compressor.
  To bsdtar, `-I` is a file of members instead.
  So to `tar`, which may be either, it is both, unless its program is a known compressor such as `zstd`, `xz` or `pigz`.
- `--checkpoint-action=exec=…` runs a command.
  A dynamic value is a command too, unless it starts with an action that runs none: `bell`, `dot`, `.`, `echo`, `sleep`, `totals`, `ttyout` or `wait`.
- `-F`, `--info-script` and `--new-volume-script` run at the end of each volume.
- `--rsh-command` runs the remote shell.
- Each long option may be a unique prefix (`--to-com`, `--use-comp`).

A filter, a checkpoint's command and a volume script run where `tar` is when it runs them.
A `-C` before them changes that.
So with any `-C` on the line, the command is judged from a dynamic folder.
The command of `git submodule foreach` is judged the same way.
The rest of the line is where it was.

`--rmt-command` is not read.
GNU tar runs it on the machine of a `host:` archive, where the paths on the line do not lead.

These stay safe:

- `tar -czf x.tgz src`;
- `tar -I zstd -cf x.tar.zst src`;
- `tar -xf x.tar --to-command=cat`;
- `zip -T -TT 'unzip -tqq' x.zip src`.

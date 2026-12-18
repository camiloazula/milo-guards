//! The cases compared: the reader's, the shell guard's and those made here.

use crate::format;
use crate::format::{NamedKind, Word};
use milo_guards::script::Language;
use milo_guards::{Link, Paths, Protected, Secret};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// One piece of code, where it came from, and the machine it is judged on.
pub(crate) struct Code {
    pub(super) origin: String,
    pub(super) machine: String,
    pub(super) language: Language,
    pub(super) code: String,
    pub(super) paths: Paths,
}

pub(crate) fn posix() -> Paths {
    Paths::new("/home/me/work/repo", "/home/me", ["/home/me/work/repo"])
}

pub(crate) fn macos() -> Paths {
    Paths::new("/Users/me/dev/repo", "/Users/me", ["/Users/me/dev/repo"])
}

pub(crate) fn windows() -> Paths {
    Paths::new(
        r"C:\Users\me\dev\repo",
        r"C:\Users\me",
        [r"C:\Users\me\dev\repo"],
    )
}

/// Returns the sample machines, by name.
pub(crate) fn machines() -> [(&'static str, Paths); 3] {
    [
        ("posix", posix()),
        ("macos", macos()),
        ("windows", windows()),
    ]
}

/// Returns `code` on each sample machine.
pub(crate) fn on_machines(origin: &str, language: Language, code: &str) -> Vec<Code> {
    machines()
        .into_iter()
        .map(|(machine, paths)| Code {
            origin: origin.to_string(),
            machine: machine.to_string(),
            language,
            code: code.to_string(),
            paths,
        })
        .collect()
}

/// Returns the case files of the crate `krate` whose names start with `prefix`.
pub(crate) fn case_files(krate: &str, prefix: &str) -> Result<Vec<(String, PathBuf)>, String> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../{krate}/tests/cases"));
    let mut found: Vec<(String, PathBuf)> = fs::read_dir(&folder)
        .map_err(|e| format!("cannot read {}: {e}", folder.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "cases"))
        .filter_map(|path| {
            let name = path.file_stem()?.to_str()?.to_string();
            name.starts_with(prefix)
                .then(|| (format!("crates/{krate}/tests/cases/{name}.cases"), path))
        })
        .collect();
    found.sort();
    Ok(found)
}

pub(crate) fn records(shown: &str, path: &Path) -> Result<Vec<format::Record>, String> {
    let source =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    format::parse(shown, &source).map_err(|refused| refused.join("\n"))
}

/// Returns every piece of code of the code reader's case files, on each
/// machine.
pub(crate) fn reader_cases() -> Result<Vec<Code>, String> {
    let mut found = Vec::new();
    for (shown, path) in case_files("code", "")? {
        for record in records(&shown, &path)? {
            let (Some((what, None)), Some(code)) = (format::head(&record.words), record.text)
            else {
                continue;
            };
            let language = match what {
                "python" | "python2" => Language::Python,
                "javascript" => Language::JavaScript,
                "ruby" => Language::Ruby,
                _ => continue,
            };
            // No shell line can carry a NUL, so such code has no line to
            // hand an interpreter.
            if code.contains('\0') {
                continue;
            }
            found.extend(on_machines(&record.origin, language, &code));
        }
    }
    Ok(found)
}

/// Returns the paths a `paths` line of a shell case file declares.
pub(crate) fn declared(
    words: &[Word],
    machines: &HashMap<String, Paths>,
) -> Result<(String, Paths), String> {
    let declared = format::declaration(words)?;
    let mut paths = match (&declared.base, declared.cwd, declared.home) {
        (Some(base), ..) => machines
            .get(base.as_str())
            .cloned()
            .ok_or_else(|| format!("no paths named `{base}`"))?,
        (None, Some(cwd), Some(home)) => Paths::new(cwd, home, Vec::<PathBuf>::new()),
        _ => return Err("a `paths` line takes `base`, or `cwd` and `home`".to_string()),
    };
    paths.workspaces.extend(declared.workspaces);
    for named in declared.named {
        paths = match named.kind {
            NamedKind::ProtectedFolder => {
                paths.with_protected([Protected::folder(named.path, named.words)])
            }
            NamedKind::ProtectedFile => {
                paths.with_protected([Protected::file(named.path, named.words)])
            }
            NamedKind::SecretFolder => {
                paths.with_secrets([Secret::folder(named.path, named.words)])
            }
            NamedKind::SecretFile => paths.with_secrets([Secret::file(named.path, named.words)]),
        };
    }
    paths = paths.with_drive_mounts(declared.drive_mounts).with_links(
        declared
            .links
            .into_iter()
            .map(|(path, to)| Link::new(path, to)),
    );
    if let Some(home) = declared.windows_home {
        paths = paths.with_windows_home(home);
    }
    Ok((declared.name, paths))
}

/// Returns the code of a POSIX word quoted whole.
///
/// Such a word is `'…'` with no quote in it, or `"…"` with nothing a shell
/// expands in it. In `"…"`, a backslash escapes `$`, a backtick, `"`, a
/// backslash and a line break, and is itself elsewhere.
pub(crate) fn unquoted(word: &str) -> Option<String> {
    if let Some(inner) = word.strip_prefix('\'').and_then(|w| w.strip_suffix('\'')) {
        return (!inner.contains('\'')).then(|| inner.to_string());
    }
    let inner = word.strip_prefix('"')?.strip_suffix('"')?;
    let mut code = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                next @ ('$' | '`' | '"' | '\\') => code.push(next),
                '\n' => {}
                next => {
                    code.push('\\');
                    code.push(next);
                }
            },
            '$' | '`' | '"' => return None,
            c => code.push(c),
        }
    }
    Some(code)
}

/// Returns every piece of code the shell guard's inline case files write whole.
///
/// Each must be on a POSIX line of its own.
///
/// Each is judged on the paths the case names. When it names a sample machine,
/// it is judged on every sample machine.
pub(crate) fn shell_cases() -> Result<Vec<Code>, String> {
    let mut found = Vec::new();
    for (shown, path) in case_files("shell", "inline")? {
        let mut named: HashMap<String, Paths> = machines()
            .into_iter()
            .map(|(name, paths)| (name.to_string(), paths))
            .collect();
        for record in records(&shown, &path)? {
            let Some(line) = record.text else {
                if matches!(record.words.first(), Some(Word::Bare(word)) if word == "paths") {
                    let (name, paths) = declared(&record.words[1..], &named)?;
                    named.insert(name, paths);
                }
                continue;
            };
            let Some(("posix", machine)) = format::head(&record.words) else {
                continue;
            };
            let (language, word) = if let Some(word) = line.strip_prefix("python3 -c ") {
                (Language::Python, word)
            } else if let Some(word) = line.strip_prefix("node -e ") {
                (Language::JavaScript, word)
            } else if let Some(word) = line.strip_prefix("ruby -e ") {
                (Language::Ruby, word)
            } else {
                continue;
            };
            let Some(code) = unquoted(word) else {
                continue;
            };
            let machine = machine.unwrap_or("posix");
            if ["posix", "macos", "windows"].contains(&machine) {
                found.extend(on_machines(&record.origin, language, &code));
                continue;
            }
            let paths = named
                .get(machine)
                .cloned()
                .ok_or_else(|| format!("{}: no paths named `{machine}`", record.origin))?;
            found.push(Code {
                origin: record.origin,
                machine: machine.to_string(),
                language,
                code,
                paths,
            });
        }
    }
    Ok(found)
}

/// Acts on files after one or two moves, and after three to eight.
fn moved_cases(found: &mut Vec<Code>) {
    // Each act on files, after one or two moves.
    //
    // So a path harmless from where the code moved to is risky from where it
    // started, and the other way round.
    let targets = ["/home/me", "/tmp", "sub", "..", "/home/me/.ssh", "~"];
    let python_acts = [
        "import shutil\nshutil.rmtree('.')",
        "import os\nos.remove('x')",
        "print(open('id_rsa').read())",
        "open('.bashrc', 'a')",
        "print(open('.ssh/id_rsa').read())",
        "import os\nos.chmod('x', 0o777)",
        "import shutil\nshutil.move('x', '/tmp/y')",
    ];
    let javascript_acts = [
        "fs.rmSync('.', {recursive: true})",
        "fs.unlinkSync('x')",
        "console.log(fs.readFileSync('id_rsa'))",
        "fs.appendFileSync('.bashrc', 'x')",
        "console.log(fs.readFileSync('.ssh/id_rsa'))",
        "fs.chmodSync('x', 0o777)",
        "fs.renameSync('x', '/tmp/y')",
    ];
    let mut moves: Vec<Vec<&str>> = targets.iter().map(|target| vec![*target]).collect();
    for first in targets {
        for second in targets {
            moves.push(vec![first, second]);
        }
    }
    // Three to eight moves, past the places the code is judged from and the
    // folders a move that may have failed is kept as leaving it in.
    let many = [".github", "a", "b", "c", "workflows", "d", "e", "f"];
    for count in 3..=many.len() {
        moves.push(many[..count].to_vec());
        let mut mixed = many[..count].to_vec();
        mixed[0] = "/home/me";
        moves.push(mixed);
        let mut last = many[..count - 1].to_vec();
        last.push("workflows");
        moves.push(last);
    }
    for (at, moves) in moves.iter().enumerate() {
        for act in python_acts {
            let chdirs: String = moves
                .iter()
                .map(|target| format!("os.chdir('{target}')\n"))
                .collect::<Vec<_>>()
                .concat();
            let code = format!("import os\n{chdirs}{act}");
            found.extend(on_machines(&format!("chdir {at}"), Language::Python, &code));
        }
        for act in javascript_acts {
            let chdirs: String = moves
                .iter()
                .map(|target| format!("process.chdir('{target}'); "))
                .collect::<Vec<_>>()
                .concat();
            let code = format!("const fs = require('fs'); {chdirs}{act}");
            found.extend(on_machines(
                &format!("chdir {at}"),
                Language::JavaScript,
                &code,
            ));
        }
    }
}

/// Checks what the kernel serves, and the files it shows.
fn kernel_cases(found: &mut Vec<Code>) {
    // What the kernel serves, and the files it shows.
    for path in [
        "/proc/self/environ",
        "/proc/1/cmdline",
        "/proc/cpuinfo",
        "/dev/sda",
        "/dev/fd/3",
        "/dev/null",
        "/dev/stdin",
        "/dev/urandom",
        "/etc/shadow",
        // Another user's home directory, and the Windows spellings a file API
        // reads for the file they name, and a path on another drive's own
        // working directory.
        "~root/.ssh/id_rsa",
        "~alice/.ssh/id_rsa",
        "~alice/notes.txt",
        r"C:\\Users\\me\\.ssh\\id_rsa::$DATA",
        r"\\??\\C:\\Users\\me\\.ssh\\id_rsa",
        "D:x",
    ] {
        for (language, code) in [
            (Language::Python, format!("print(open('{path}').read())")),
            (Language::Python, format!("open('{path}', 'w').write('x')")),
            (
                Language::JavaScript,
                format!("console.log(require('fs').readFileSync('{path}'))"),
            ),
            (
                Language::JavaScript,
                format!("require('fs').writeFileSync('{path}', 'x')"),
            ),
        ] {
            found.extend(on_machines("kernel", language, &code));
        }
    }
}

/// Checks what the caller protects, names as a secret, or both.
fn named_cases(found: &mut Vec<Code>) {
    // What the caller protects, names as a secret, or both.
    let named = posix()
        .with_protected([
            Protected::folder("/home/me/.agent", "the agent's settings"),
            Protected::file("/home/me/work/repo/rules.yaml", "the agent's rules"),
            Protected::file("/home/me/work/repo/both.env", "the agent's file"),
        ])
        .with_secrets([
            Secret::file("/home/me/work/repo/.env", "the project's environment file"),
            Secret::folder("/home/me/.vault", "your password vault"),
            Secret::file("/home/me/work/repo/both.env", "the shared secret"),
        ]);
    for path in [
        "/home/me/.agent/config.yaml",
        "rules.yaml",
        ".env",
        "/home/me/work/repo/.env",
        "/home/me/.vault/db",
        "both.env",
        "~/.agent",
        "src/main.rs",
    ] {
        for (language, code) in [
            (Language::Python, format!("print(open('{path}').read())")),
            (Language::Python, format!("open('{path}', 'w')")),
            (Language::Python, format!("import os\nos.remove('{path}')")),
            (
                Language::Python,
                format!("import os\nos.rename('{path}', 'x')"),
            ),
            (
                Language::Python,
                format!("import os\nos.chmod('{path}', 0o600)"),
            ),
            (
                Language::Python,
                format!("import os\nos.chdir('/home/me')\nprint(open('{path}').read())"),
            ),
            (
                Language::JavaScript,
                format!("console.log(require('fs').readFileSync('{path}'))"),
            ),
            (
                Language::JavaScript,
                format!("require('fs').writeFileSync('{path}', 'x')"),
            ),
            (
                Language::JavaScript,
                format!("require('fs').rmSync('{path}')"),
            ),
        ] {
            found.push(Code {
                origin: "named".to_string(),
                machine: "named".to_string(),
                language,
                code,
                paths: named.clone(),
            });
        }
    }
}

/// Checks how the caller says WSL spells the Windows drives.
fn wsl_cases(found: &mut Vec<Code>) {
    // How the caller says WSL spells the Windows drives: under `/mnt`, with
    // the Windows home, from a workspace on this machine's side and from one
    // on a mounted drive.
    let wsl = posix()
        .with_protected([Protected::file(
            "/mnt/c/Users/me/agent.yaml",
            "the agent's rules",
        )])
        .with_drive_mounts(["/mnt"])
        .with_windows_home(r"C:\Users\me");
    let mounted = Paths::new("/mnt/c/Users/me/repo", "/home/me", ["/mnt/c/Users/me/repo"])
        .with_drive_mounts(["/mnt"])
        .with_windows_home(r"C:\Users\me");
    for (machine, paths) in [("wsl", &wsl), ("mounted", &mounted)] {
        for path in [
            "src/main.rs",
            "../.ssh/id_rsa",
            "../agent.yaml",
            "/mnt/c/Users/me/.ssh/id_rsa",
            "/mnt/C/users/ME/.ssh/id_rsa",
            "/mnt/c/Users/me",
            "/mnt/c/Users/me/agent.yaml",
            "/mnt/c/Users/other/.aws/credentials",
            "/mnt/c/Windows/System32/config/SAM",
            "/mnt/c/Windows/Temp/x",
            "/mnt/c/../../etc/shadow",
            "/mnt/d/x",
        ] {
            for (language, code) in [
                (Language::Python, format!("print(open('{path}').read())")),
                (Language::Python, format!("open('{path}', 'w')")),
                (Language::Python, format!("import os\nos.remove('{path}')")),
                (
                    Language::Python,
                    format!("import shutil\nshutil.rmtree('{path}')"),
                ),
                (
                    Language::Python,
                    format!("import os\nos.chdir('/mnt/c/Users')\nprint(open('{path}').read())"),
                ),
                (
                    Language::JavaScript,
                    format!("console.log(require('fs').readFileSync('{path}'))"),
                ),
                (
                    Language::JavaScript,
                    format!("require('fs').writeFileSync('{path}', 'x')"),
                ),
            ] {
                found.push(Code {
                    origin: machine.to_string(),
                    machine: machine.to_string(),
                    language,
                    code,
                    paths: paths.clone(),
                });
            }
        }
    }
}

/// Checks the links the caller has resolved.
fn linked_cases(found: &mut Vec<Code>) {
    // The links the caller has resolved, on this machine's side and on a
    // mounted drive.
    let linked = posix()
        .with_protected([Protected::folder("/home/me/.agent", "the agent's settings")])
        .with_links([
            Link::new("/home/me/work/repo/keys", "/home/me/.ssh"),
            Link::new("/home/me/work/repo/data", "/data/x"),
            Link::new("/home/me/work/repo/agent", "/home/me/.agent"),
            Link::new("/home/me/work/repo/rc", "../../.bashrc"),
            Link::new("/home/me/work/repo/a", "b"),
            Link::new("/home/me/work/repo/b", "a"),
        ]);
    let linked_mount = Paths::new("/mnt/c/Users/me/repo", "/home/me", ["/mnt/c/Users/me/repo"])
        .with_drive_mounts(["/mnt"])
        .with_windows_home(r"C:\Users\me")
        .with_links([Link::new("/mnt/c/Users/me/repo/keys", "../.ssh")]);
    for (machine, paths) in [("linked", &linked), ("linked_mount", &linked_mount)] {
        for path in [
            "keys/id_rsa",
            "keys/../.ssh/id_rsa",
            "keys/../keys.txt",
            "data/y",
            "agent/config.json",
            "rc",
            "a/x",
            "src/main.rs",
            "../.ssh/id_rsa",
            "/mnt/c/Users/me/.ssh/id_rsa",
        ] {
            for (language, code) in [
                (Language::Python, format!("print(open('{path}').read())")),
                (Language::Python, format!("open('{path}', 'w')")),
                (Language::Python, format!("import os\nos.remove('{path}')")),
                (
                    Language::Python,
                    format!("import shutil\nshutil.rmtree('{path}')"),
                ),
                (
                    Language::Python,
                    format!("import os\nos.chdir('keys')\nprint(open('{path}').read())"),
                ),
                (
                    Language::JavaScript,
                    format!("console.log(require('fs').readFileSync('{path}'))"),
                ),
                (
                    Language::JavaScript,
                    format!("require('fs').writeFileSync('{path}', 'x')"),
                ),
            ] {
                found.push(Code {
                    origin: machine.to_string(),
                    machine: machine.to_string(),
                    language,
                    code,
                    paths: paths.clone(),
                });
            }
        }
    }
}

/// Returns code made here, beside the code of the case files.
///
/// It holds acts on files after moves, what the kernel serves, and the paths
/// the caller protects and names as secrets.
pub(crate) fn made_cases() -> Vec<Code> {
    let mut found = Vec::new();
    moved_cases(&mut found);
    kernel_cases(&mut found);
    named_cases(&mut found);
    wsl_cases(&mut found);
    linked_cases(&mut found);
    found
}

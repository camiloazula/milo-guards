//! Ruby calls that open a file, and the mode they open it in.

use tree_sitter::Node;

use crate::parse_budget::Arg;
use crate::ruby_perl_shared::ScriptReader;
use crate::{mode, named_path, path, read_path, writes, Act, Parts};

use super::node_kinds;
use super::strings::key_name;
use super::Reader;

/// Which `open` a call is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Opener {
    /// `File.open` and `File.new`: the path is a file.
    File,
    /// `Kernel#open` and `URI.open`: a path that starts with `|` runs a
    /// command, and a URL is fetched.
    KernelOrUri,
}

/// Whether `text` starts with the scheme of a URL that `open` fetches.
fn is_url(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["http://", "https://", "ftp://"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
}

impl Reader<'_, '_> {
    /// Whether the options a read (`File.read`, `readlines`, `foreach`) is
    /// given open the file for writing, or may. Such options are a `mode` that
    /// is not a string of a mode that only reads (a number is flags), `flags`,
    /// `open_args`, or a hash only known when it runs. They count wherever they
    /// are given (`mode:`, `:mode =>`, `{mode: …}`).
    pub(super) fn opens_for_write(&mut self, args: &[Node<'_>]) -> bool {
        let mut pairs: Vec<Node<'_>> = Vec::new();
        for arg in args.iter().skip(1) {
            match arg.kind() {
                node_kinds::PAIR => pairs.push(*arg),
                node_kinds::HASH => {
                    let mut cursor = arg.walk();
                    for child in arg.named_children(&mut cursor) {
                        if child.kind() == node_kinds::PAIR {
                            pairs.push(child);
                        } else {
                            return true;
                        }
                    }
                }
                // A literal that is no hash is a length, an offset or a
                // separator; any other value may be the hash of a mode.
                node_kinds::STRING
                | node_kinds::INTEGER
                | node_kinds::NIL
                | node_kinds::BLOCK_ARGUMENT => {}
                _ => return true,
            }
        }
        pairs.into_iter().any(|pair| {
            let Some(key) = pair.child_by_field_name("key") else {
                return true;
            };
            match key_name(key, self.src) {
                "mode" => pair.child_by_field_name("value").is_none_or(|value| {
                    value.kind() != node_kinds::STRING
                        || self
                            .parts(value, 1)
                            .value()
                            .is_none_or(|text| writes(Some(&text)))
                }),
                "flags" | "open_args" => true,
                _ => false,
            }
        })
    }

    /// `open(path, mode)`: `File.open`, or `Kernel#open` and `URI.open`,
    /// which run a command when the path starts with `|`, and fetch a URL.
    pub(super) fn open(&mut self, call: Node<'_>, args: &[Node<'_>], opener: Opener) {
        let Some(first) = args.first() else {
            return;
        };
        let runs_or_fetches = opener == Opener::KernelOrUri;
        if self.piped(call, args, runs_or_fetches) {
            return;
        }
        let parts = self.parts(*first, 1);
        if runs_or_fetches && is_url(&parts.text) {
            return;
        }
        let mode_writes = self.open_mode_writes(args);
        let write = mode_writes || self.open_flags_write(args);
        let source = self.text(*first).to_string();
        if write {
            self.act(Act::Write(path(parts.value(), &source)));
        } else {
            self.act(Act::Read(read_path(parts, &source)));
        }
    }

    /// Whether the mode `open` is given, as the second argument or as
    /// `mode:`, may write. A mode only known when it runs, or flags, may.
    fn open_mode_writes(&mut self, args: &[Node<'_>]) -> bool {
        let given = args.iter().skip(1).find_map(|arg| match arg.kind() {
            node_kinds::PAIR => arg
                .child_by_field_name("key")
                .filter(|key| key_name(*key, self.src) == "mode")
                .and_then(|_| arg.child_by_field_name("value")),
            node_kinds::HASH | node_kinds::BLOCK_ARGUMENT => None,
            _ => Some(*arg),
        });
        match given {
            None => false,
            Some(given) => match self.parts(given, 1).value() {
                Some(text) => writes(Some(&text)),
                None => true,
            },
        }
    }

    /// Whether `open` is given `flags:` that may write, such as
    /// `File::TRUNC`: flags that are not only `RDONLY` may.
    fn open_flags_write(&self, args: &[Node<'_>]) -> bool {
        let mut pairs: Vec<Node<'_>> = Vec::new();
        for arg in args.iter().skip(1) {
            match arg.kind() {
                node_kinds::PAIR => pairs.push(*arg),
                node_kinds::HASH => {
                    let mut cursor = arg.walk();
                    pairs.extend(
                        arg.named_children(&mut cursor)
                            .filter(|n| n.kind() == node_kinds::PAIR),
                    );
                }
                _ => {}
            }
        }
        pairs.iter().any(|pair| {
            pair.child_by_field_name("key")
                .is_some_and(|key| key_name(key, self.src) == "flags")
                && pair.child_by_field_name("value").is_none_or(|value| {
                    !matches!(
                        self.text(value).trim_start_matches("::"),
                        "File::RDONLY" | "IO::RDONLY" | "0"
                    )
                })
        })
    }

    /// The mode `chmod` is given: octal for a number.
    pub(super) fn mode_of(&mut self, node: Node<'_>) -> Arg {
        let text = self.text(node).to_string();
        if node.kind() == node_kinds::INTEGER {
            if let Some(octal) = mode(&text) {
                return Arg::Known(octal);
            }
        }
        match self.parts(node, 1).value() {
            Some(value) => Arg::Known(value),
            None => Arg::Unknown(crate::shorten(&text)),
        }
    }

    /// A call of a `Pathname`'s method.
    pub(super) fn pathname_call(
        &mut self,
        call: Node<'_>,
        name: &str,
        parts: Parts,
        args: &[Node<'_>],
    ) {
        let source = self.text(call).to_string();
        match name {
            "delete" | "unlink" | "rmtree" | "rmdir" => {
                self.act(Act::Remove(path(parts.value(), &source)));
            }
            "write" | "binwrite" | "mkdir" | "mkpath" | "truncate" => {
                self.act(Act::Write(path(parts.value(), &source)));
            }
            "read" | "binread" | "readlines" | "each_line" => {
                self.act(Act::Read(read_path(parts, &source)));
            }
            "open" => {
                let write = args.first().is_some_and(|given| {
                    self.parts(*given, 1)
                        .value()
                        .is_none_or(|text| writes(Some(&text)))
                });
                if write {
                    self.act(Act::Write(path(parts.value(), &source)));
                } else {
                    self.act(Act::Read(read_path(parts, &source)));
                }
            }
            "rename" => {
                if let Some(to) = args.first() {
                    let to = self.arg(*to);
                    self.act(Act::Move {
                        from: path(parts.value(), &source),
                        to,
                    });
                }
            }
            "make_symlink" | "make_link" => {
                if let Some(target) = args.first() {
                    let target = self.arg(*target);
                    self.act(Act::Link {
                        target,
                        link: path(parts.value(), &source),
                    });
                }
            }
            "chmod" | "lchmod" => {
                if let Some(given) = args.first() {
                    let mode = self.mode_of(*given);
                    self.act(Act::Chmod {
                        path: path(parts.value(), &source),
                        mode,
                    });
                }
            }
            "chown" | "lchown" => self.act(Act::Chown(path(parts.value(), &source))),
            // What only works a path out, or asks what is there.
            "join" | "+" | "/" | "parent" | "dirname" | "basename" | "extname" | "to_s"
            | "to_path" | "expand_path" | "cleanpath" | "sub_ext" | "exist?" | "file?"
            | "directory?" | "absolute?" | "relative?" | "size" | "mtime" => {}
            _ => {
                // A path handed to a method the reader has no row for.
                if let Some(found) = parts.value().as_deref().and_then(named_path) {
                    self.act(Act::Opaque(found));
                }
            }
        }
    }
}

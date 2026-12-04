//! The counts taken before a script is parsed: shapes a grammar takes too
//! long over, or that are too deep to read whatever it makes of them, found
//! by counting bytes.
//!
//! Text the shell surely reads as a literal is not counted, since nothing in
//! it is a command: in a POSIX shell a single-quoted string (`'…'`, `$'…'`)
//! and the body of a here-document whose delimiter is quoted (`<<'EOF'`), or
//! is a plain name and whose body holds no `$(`, backquote or backslash, and
//! in either case does not start with a backslash (the bash grammar reads the
//! lines a body starts with, while they start with one, as code: see
//! [`Heredoc::literal`]), and ends at a line that is the delimiter and
//! nothing else (the grammar ends it at one that starts with it, after
//! the blanks at the start of the line, and reads the rest as code: see
//! [`Heredoc::body_end`]); in cmd a string
//! quoted on one line. Each is found
//! by a walk that keeps track of double quotes, escapes, comments and
//! brackets: a command substitution (`$( … )`), in a double-quoted string or
//! not, is walked as code up to the `)` that closes it, and a `<<` in
//! arithmetic (`(( … ))`, `$(( … ))`, `$[ … ]`) is a shift, not a
//! here-document. The walk stops skipping for
//! the rest of the text at anything it cannot follow for sure (a backquote
//! in double quotes, a quote or a here-document that is not closed, a
//! here-document delimiter with an expansion, a `case` inside brackets,
//! whose patterns close with a `)` that opened nothing): there it counts
//! everything, so a mistake can only count more. The walk is one pass over
//! the text.

use crate::unit::MAX_TREE_DEPTH;
use crate::Shell;

/// The most here-documents a POSIX script may start on one line before it is
/// not read: the bash grammar holds each until the line ends and takes time
/// that grows with the square of how many are waiting (a second, at the
/// length limit), and no real script starts this many on a line. Here-
/// documents on lines of their own that follow a command (`cat <<A` and a
/// line break, repeated) cost no more than the text does, and here-strings
/// (`<<<`) are not here-documents.
const MAX_HEREDOCS: usize = 256;

/// The most `&`, and the most `|`, a cmd line may hold before it is not
/// read: cmd's grammar nests a chain one level for each, so a line past
/// the depth the walk goes is unreadable whatever else it holds, and its
/// grammar takes time that grows with the square of the chain to find that
/// out (seconds, at the length limit).
const MAX_CMD_SEPARATORS: usize = MAX_TREE_DEPTH;

/// The most pipes (`|`, not `||`) one POSIX pipeline may hold outside
/// quotes before the line is not read: the bash grammar takes time and
/// memory that grow with the square of the stages of a pipeline that ends in
/// an error (`a|` repeated to the length limit takes 20 to 30 seconds in a
/// release build, and `\||`, which is the same pipeline, 4 GB), and no real
/// pipeline has this many stages. A pipeline ends at `;`, `&`, `&&`, `||` and
/// a line break that does not follow a `|`, each as an operator (the `;` and
/// `&` of `\;` and `\&` end nothing, and the `|` after a `\|` is a pipe, not
/// the second of a `||`; the `&` after a `\|`, `\<` or `\>` is no redirect, and a
/// line break after an even run of backslashes is a line break, not a joined
/// line), so a line
/// may hold many short ones (a script of 450 `grep x f | wc -l`); a list in
/// brackets (`( … )`, `$( … )`, `{ … }`) is part of the pipeline around it,
/// whose pipes it adds to. A `|` in a double-quoted string or a comment is
/// text (a table in a pull request's body) and is not counted.
const MAX_PIPES: usize = MAX_TREE_DEPTH;

/// The most pipes a POSIX line may hold in all, its scripts (`bash -c '…'`)
/// included, whatever pipelines they make. They are counted as [`MAX_PIPES`]
/// counts them, but for a `|` a backslash escapes (a word to the grammar) and
/// the body of a here-document past the lines the grammar reads as code (text
/// to it, which a table or a log written through `cat <<'EOF'` is full of).
/// Each stage is a command the line has to judge, and the grammar takes about
/// twice as long over a stage as over a command that ends in `;`, so a line
/// of pipelines each under [`MAX_PIPES`] still took just over a quarter of a
/// second at the length limit (`echo ` and `a|` three hundred times and `a;`,
/// repeated: 0.29 s; `a|` twenty times and `a&`, repeated: 0.27 s). With this
/// many, such a line takes under a fifth of a second; no real line has so
/// many (the most of the everyday ones is five, and a script of 450
/// `grep x f | wc -l` has 450).
const MAX_LINE_PIPES: usize = 4096;

/// Whether the grammar of `shell` would take too long over `text`, and why,
/// found by counting bytes without parsing, outside the literals the module
/// comment names:
///
/// - more brackets opened, with none closed in between, than a parse tree
///   is walked deep: the line is unreadable whatever the grammar makes of
///   it, and the grammars take seconds to find that out at the length limit
///   (see [`Openers`]);
/// - in cmd, more `&`, or more `|`, than [`MAX_CMD_SEPARATORS`] (`&&` and
///   `||` count once);
/// - in a POSIX shell, more here-documents started on one line (a `\` before
///   the line break continues it) than [`MAX_HEREDOCS`], and more pipes in
///   one pipeline, outside double quotes, than [`MAX_PIPES`], or more in
///   all than [`MAX_LINE_PIPES`]: `piped` is how many the line's scripts
///   read before this one held, and has this one's added.
pub(crate) fn too_tangled(text: &str, shell: Shell, piped: &mut usize) -> Option<&'static str> {
    let mut pipelines = Pipelines {
        command: true,
        total: *piped,
        ..Pipelines::default()
    };
    let found = count(text, shell, &mut pipelines);
    *piped = pipelines.total;
    found
}

/// [`too_tangled`] with the pipes of `pipelines` counted into it.
fn count(text: &str, shell: Shell, pipelines: &mut Pipelines) -> Option<&'static str> {
    let counted = match shell {
        Shell::Posix => posix(text.as_bytes()),
        Shell::Cmd => cmd(text.as_bytes()),
        Shell::PowerShell => Counted::raw(text.as_bytes()),
    };
    let bytes = counted.bytes.as_slice();
    let mut openers = Openers::default();
    let mut heredocs = 0_usize;
    let (mut ands, mut pipes) = (0_usize, 0_usize);
    // How many `<` in a row end just before `at`, and whether the `&` or `|`
    // just before it was the second of a pair.
    let (mut run, mut paired) = (0_usize, false);
    // A line break after the text settles a run of `<` at its end.
    for (at, byte) in bytes
        .iter()
        .copied()
        .chain(std::iter::once(b'\n'))
        .enumerate()
    {
        if shell == Shell::Posix
            && counted.code(at)
            && pipelines.too_many(bytes, at, !counted.body(at))
        {
            return Some("chains too many commands to read");
        }
        if byte == b'<' {
            run += 1;
            continue;
        }
        // `<<EOF` starts a here-document, `<<<` a here-string; more than
        // three in a row is noise, which counts.
        if shell == Shell::Posix && (run == 2 || run >= 4) {
            heredocs += 1;
            if heredocs > MAX_HEREDOCS {
                return Some("starts too many here-documents to read");
            }
        }
        run = 0;
        if openers.too_deep(bytes, at, shell) {
            return Some("nests too deeply to read");
        }
        match byte {
            b'\n' if at == 0 || bytes[at - 1] != b'\\' => heredocs = 0,
            b'&' | b'|' if shell == Shell::Cmd => {
                // The second of two the same is part of `&&` or `||`.
                let second = !paired && at >= 1 && bytes[at - 1] == byte;
                paired = second;
                if !second {
                    let count = if byte == b'&' { &mut ands } else { &mut pipes };
                    *count += 1;
                    if *count > MAX_CMD_SEPARATORS {
                        return Some("chains too many commands to read");
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// The brackets a script opens and has not closed, counted byte by byte,
/// each kind apart, so a closer counts off only the kind it closes: `(` in
/// every shell; `${` in a POSIX shell, where a `{` elsewhere is a word as
/// often as a group; `{` and `[` in PowerShell, which open a block, a hash
/// table, a variable's name (`${…}`), a type or an index. To find a line
/// of them unreadable, cmd's grammar takes time that grows with the square
/// of the depth, PowerShell's lexer reads on to the next `}` at each `${`,
/// and the grammars recover from an error at each, up to a second at the
/// length limit; the count reads the line once.
#[derive(Default)]
struct Openers {
    parens: usize,
    braces: usize,
    squares: usize,
}

impl Openers {
    /// Count the byte at `at`; whether more are open now than a parse tree
    /// is walked deep.
    fn too_deep(&mut self, bytes: &[u8], at: usize, shell: Shell) -> bool {
        let count = match bytes.get(at) {
            Some(b'(' | b')') => &mut self.parens,
            Some(b'{') if shell == Shell::PowerShell => &mut self.braces,
            Some(b'{') if shell == Shell::Posix && at > 0 && bytes[at - 1] == b'$' => {
                &mut self.braces
            }
            // Only a `${` is counted in a POSIX shell, but any `}` may
            // close it.
            Some(b'}') if shell != Shell::Cmd => &mut self.braces,
            Some(b'[' | b']') if shell == Shell::PowerShell => &mut self.squares,
            _ => return false,
        };
        if matches!(bytes.get(at), Some(b')' | b'}' | b']')) {
            *count = count.saturating_sub(1);
            return false;
        }
        *count += 1;
        self.parens + self.braces + self.squares > MAX_TREE_DEPTH
    }
}

/// The pipes of each POSIX pipeline, counted byte by byte over the code
/// (see [`MAX_PIPES`]).
#[derive(Default)]
struct Pipelines {
    /// The pipes of the pipeline the count is in.
    piped: usize,
    /// The pipes of the line so far, in this script and in the scripts read
    /// before it.
    total: usize,
    /// The pipes of the pipeline a separator just ended: a `|` right after
    /// it is an error the grammar reads as going on with that pipeline.
    held: Option<usize>,
    /// The brackets and compound commands open, innermost last, each with
    /// the pipes counted when it opened: a list in it ends a pipeline only
    /// back to there.
    open: Vec<(Group, usize)>,
    /// Whether a word that starts now is in command position, where a
    /// reserved word is one.
    command: bool,
    /// The last byte of code before this one that is not a blank.
    last: u8,
    /// Whether the next byte is escaped: a backslash that is not itself
    /// escaped comes right before it.
    escaping: bool,
    /// Whether the byte just before this one was escaped.
    after_escaped: bool,
}

/// A bracket or compound command a pipeline may go on around.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Paren,
    Brace,
    Test,
    If,
    Loop,
    Case,
}

impl Pipelines {
    /// Count the byte of code at `at`; whether the pipeline it is in now
    /// has too many pipes. A line break is the last byte.
    fn too_many(&mut self, bytes: &[u8], at: usize, counted: bool) -> bool {
        let byte = bytes.get(at).copied().unwrap_or(b'\n');
        // A byte a backslash escapes is part of a word whatever it is: a `;`
        // or `&` ends nothing, and a `|` is neither the first nor the second
        // of a `||` (so `\||` is two pipes, one of them escaped, as `\|`
        // alone is: it pipes nothing, but the count errs towards more).
        let escaped = self.escaping;
        self.escaping = !escaped && byte == b'\\';
        let before_escaped = std::mem::replace(&mut self.after_escaped, escaped);
        if matches!(byte, b' ' | b'\t') {
            return false;
        }
        let before = at.checked_sub(1).and_then(|at| bytes.get(at)).copied();
        let after = bytes.get(at + 1).copied();
        let last = std::mem::replace(&mut self.last, byte);
        let separator = match byte {
            // `||` is a list, not a pipe.
            b'|' if !escaped
                && (after == Some(b'|') || (before == Some(b'|') && !before_escaped)) =>
            {
                true
            }
            b'|' => {
                if let Some(held) = self.held.take() {
                    self.piped = self.piped.max(held);
                }
                self.piped += 1;
                // An escaped `|` is no pipe to the grammar, and the body of
                // a here-document is text to it: neither is work for the
                // line (the pipeline's count errs towards more).
                self.total += usize::from(counted && !escaped);
                self.command = true;
                return self.piped > MAX_PIPES || self.total > MAX_LINE_PIPES;
            }
            // `|&`, `>&`, `<&` and `&>` are not lists.
            b'&' => {
                let redirect = matches!(before, Some(b'|' | b'<' | b'>')) && !before_escaped;
                !escaped && !redirect && after != Some(b'>')
            }
            b';' => !escaped,
            // A line break after a `|` goes on with the pipeline, and one
            // that a backslash escapes (one after an odd run of them: after
            // `\\\\` it is not) joins the lines.
            b'\n' => last != b'|' && !escaped,
            _ => false,
        };
        if separator {
            let base = self.open.last().map_or(0, |(_, base)| *base);
            self.held = Some(self.held.map_or(self.piped, |held| held.max(self.piped)));
            self.piped = base;
            self.command = true;
            return false;
        }
        if matches!(byte, b'&' | b'\n' | b'<' | b'>') {
            return false;
        }
        self.held = None;
        match byte {
            b'(' => {
                self.opened(Group::Paren);
                self.command = true;
            }
            // In a `case`, a `)` that opened nothing ends a pattern.
            b')' if self.open.last().map(|(group, _)| *group) == Some(Group::Case) => {
                self.command = true;
            }
            b')' => {
                self.closed(Group::Paren);
                self.command = false;
            }
            _ if before.is_none_or(breaks_word) => {
                let word = &bytes[at..];
                let word = &word[..word
                    .iter()
                    .position(|byte| breaks_word(*byte))
                    .unwrap_or(word.len())];
                self.word(word);
            }
            _ => {}
        }
        false
    }

    /// Read a word, which may be a reserved one.
    fn word(&mut self, word: &[u8]) {
        let command = std::mem::replace(&mut self.command, false);
        if !command {
            if word == b"]]" {
                self.closed(Group::Test);
            }
            return;
        }
        match word {
            b"if" => self.opened(Group::If),
            b"while" | b"until" => self.opened(Group::Loop),
            b"for" | b"select" => {
                self.opened(Group::Loop);
                return;
            }
            b"case" => {
                self.opened(Group::Case);
                return;
            }
            b"{" => self.opened(Group::Brace),
            b"[[" => {
                self.opened(Group::Test);
                return;
            }
            b"then" | b"else" | b"elif" | b"do" | b"!" | b"time" => {}
            b"fi" => return self.closed(Group::If),
            b"done" => return self.closed(Group::Loop),
            b"esac" => return self.closed(Group::Case),
            b"}" => return self.closed(Group::Brace),
            _ => return,
        }
        self.command = true;
    }

    fn opened(&mut self, group: Group) {
        self.open.push((group, self.piped));
    }

    /// Close `group` if it is the innermost open; a word or bracket that
    /// closes another is an error, and closes nothing.
    fn closed(&mut self, group: Group) {
        if self.open.last().map(|(open, _)| *open) == Some(group) {
            self.open.pop();
        }
    }
}

/// A text as the counts read it.
struct Counted {
    /// The bytes counted: the text, with each literal skipped left as one
    /// `x` (so the words beside it stay apart), and each here-document body
    /// skipped left out.
    bytes: Vec<u8>,
    /// What each byte is.
    kinds: Vec<Kind>,
}

/// What a byte of a POSIX script is, to the count of pipes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Code,
    /// In the body of a here-document that is counted as code (see
    /// [`Heredoc::literal`]) past the lines the grammar reads as code, which
    /// it reads as the body: counted as code for a pipeline, but its pipes
    /// are no work for the grammar, so they are not counted for the line.
    Body,
    /// In a double-quoted string, where a `|` is text.
    Text,
    /// In a comment.
    Comment,
}

impl Counted {
    fn raw(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.to_vec(),
            kinds: vec![Kind::Code; bytes.len()],
        }
    }

    fn with_capacity(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
            kinds: Vec::with_capacity(capacity),
        }
    }

    fn push(&mut self, byte: u8, kind: Kind) {
        self.bytes.push(byte);
        self.kinds.push(kind);
    }

    fn extend(&mut self, bytes: &[u8], kind: Kind) {
        self.bytes.extend_from_slice(bytes);
        self.kinds.resize(self.bytes.len(), kind);
    }

    /// Whether the byte at `at` is code.
    fn code(&self, at: usize) -> bool {
        matches!(self.kinds.get(at), Some(Kind::Code | Kind::Body))
    }

    /// Whether the byte at `at` is the text of a here-document body counted
    /// as code (see [`Kind::Body`]).
    fn body(&self, at: usize) -> bool {
        self.kinds.get(at) == Some(&Kind::Body)
    }

    /// The body of a here-document counted as code, as the grammar reads it:
    /// the lines it reads as code are code, and the rest is [`Kind::Body`].
    fn heredoc_body(&mut self, body: &[u8]) {
        let code = code_lines(body);
        self.extend(&body[..code], Kind::Code);
        self.extend(&body[code..], Kind::Body);
    }

    /// Everything from `at` on counted, and the walk over: what comes next
    /// cannot be followed for sure.
    fn rest(mut self, bytes: &[u8], at: usize) -> Self {
        self.extend(bytes.get(at..).unwrap_or_default(), Kind::Code);
        self
    }
}

/// A bracket the POSIX walk is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bracket {
    /// `(`: a subshell, a function's `()`, a pattern.
    Plain,
    /// `$(`; `string` says it is in a double-quoted string, which goes on
    /// after the `)`.
    Substitution { string: bool },
    /// The outer `(` of `((` or `$((`.
    Arithmetic,
    /// `$[`, and a `[` in it.
    Square,
}

/// The brackets a POSIX walk is in, innermost last.
#[derive(Default)]
struct Brackets {
    open: Vec<Bracket>,
    /// How many of them are arithmetic, where `<<` is a shift.
    arithmetic: usize,
}

impl Brackets {
    fn push(&mut self, bracket: Bracket) {
        if matches!(bracket, Bracket::Arithmetic | Bracket::Square) {
            self.arithmetic += 1;
        }
        self.open.push(bracket);
    }

    /// Close the innermost bracket on `byte` (`)` or `]`), if it is one
    /// that byte closes.
    fn close(&mut self, byte: u8) -> Option<Bracket> {
        let last = *self.open.last()?;
        if (byte == b']') != (last == Bracket::Square) {
            return None;
        }
        self.open.pop();
        if matches!(last, Bracket::Arithmetic | Bracket::Square) {
            self.arithmetic -= 1;
        }
        Some(last)
    }

    /// Open `$(` at `at` (just past the `$`), or `$((`; `string` says it is
    /// in a double-quoted string. Where the walk goes on.
    fn substitution(
        &mut self,
        counted: &mut Counted,
        bytes: &[u8],
        at: usize,
        string: bool,
    ) -> usize {
        self.push(Bracket::Substitution { string });
        counted.push(b'(', Kind::Code);
        if bytes.get(at + 1) == Some(&b'(') {
            self.push(Bracket::Arithmetic);
            counted.push(b'(', Kind::Code);
            return at + 2;
        }
        at + 1
    }
}

/// What a POSIX script's counts read (see the module comment).
fn posix(bytes: &[u8]) -> Counted {
    let mut counted = Counted::with_capacity(bytes.len());
    let mut at = 0;
    let (mut double, mut comment, mut dollar) = (false, false, false);
    let mut waiting: Vec<Heredoc> = Vec::new();
    let mut brackets = Brackets::default();
    while let Some(&byte) = bytes.get(at) {
        if comment && byte != b'\n' {
            counted.push(byte, Kind::Comment);
            at += 1;
            continue;
        }
        comment = false;
        if double {
            match byte {
                b'\\' => {
                    counted.extend(bytes.get(at..at + 2).unwrap_or(&bytes[at..]), Kind::Text);
                    at += 2;
                }
                b'"' => {
                    counted.push(byte, Kind::Text);
                    double = false;
                    at += 1;
                }
                // A backquote's substitution in a string holds quotes and
                // backslashes of its own.
                b'`' => return counted.rest(bytes, at),
                // A `$(` in a string is code up to its `)`, and the string
                // goes on after it.
                b'$' if bytes.get(at + 1) == Some(&b'(') => {
                    counted.push(byte, Kind::Code);
                    at = brackets.substitution(&mut counted, bytes, at + 1, true);
                    double = false;
                }
                _ => {
                    counted.push(byte, Kind::Text);
                    at += 1;
                }
            }
            continue;
        }
        let after_dollar = std::mem::replace(&mut dollar, false);
        match byte {
            b'\\' => {
                counted.extend(bytes.get(at..at + 2).unwrap_or(&bytes[at..]), Kind::Code);
                at += 2;
            }
            b'\'' => match single_closed(bytes, at + 1, after_dollar) {
                Some(end) => {
                    counted.push(b'x', Kind::Code);
                    at = end + 1;
                }
                None => return counted.rest(bytes, at),
            },
            b'"' => {
                counted.push(byte, Kind::Text);
                double = true;
                at += 1;
            }
            b'#' if at == 0 || breaks_word(bytes[at - 1]) => {
                counted.push(byte, Kind::Comment);
                comment = true;
                at += 1;
            }
            b'(' if after_dollar => at = brackets.substitution(&mut counted, bytes, at, false),
            b'(' => {
                let arithmetic = bytes.get(at + 1) == Some(&b'(');
                brackets.push(if arithmetic {
                    Bracket::Arithmetic
                } else {
                    Bracket::Plain
                });
                counted.push(byte, Kind::Code);
                at += 1;
            }
            b'[' if after_dollar || brackets.open.last() == Some(&Bracket::Square) => {
                brackets.push(Bracket::Square);
                counted.push(byte, Kind::Code);
                at += 1;
            }
            b')' | b']' => {
                if brackets.close(byte) == Some(Bracket::Substitution { string: true }) {
                    double = true;
                }
                counted.push(byte, Kind::Code);
                at += 1;
            }
            // A `case` pattern closes with a `)` that opened nothing, which
            // in brackets would close the wrong one.
            b'c' if !brackets.open.is_empty()
                && (at == 0 || breaks_word(bytes[at - 1]))
                && bytes[at..].starts_with(b"case")
                && bytes.get(at + 4).is_none_or(|byte| breaks_word(*byte)) =>
            {
                return counted.rest(bytes, at);
            }
            b'<' => {
                let run = bytes[at..].iter().take_while(|byte| **byte == b'<').count();
                counted.extend(&bytes[at..at + run], Kind::Code);
                at += run;
                // In arithmetic, `<<` is a shift.
                if run == 2 && brackets.arithmetic == 0 {
                    let Some((heredoc, end)) = heredoc(bytes, at) else {
                        return counted.rest(bytes, at);
                    };
                    counted.extend(&bytes[at..end], Kind::Code);
                    at = end;
                    waiting.push(heredoc);
                }
            }
            b'\n' => {
                counted.push(byte, Kind::Code);
                at += 1;
                // The bodies of the here-documents the line started follow
                // it, in order.
                for heredoc in waiting.drain(..) {
                    let Some(close) = heredoc.body_end(bytes, at) else {
                        return counted.rest(bytes, at);
                    };
                    if !close.exact {
                        // The grammar ends the body at a line that starts
                        // with the delimiter after the blanks at the start
                        // of the line, and reads the rest of that line, and
                        // what follows, as code.
                        if !heredoc.literal(&bytes[at..close.line]) {
                            counted.heredoc_body(&bytes[at..close.line]);
                        }
                        return counted.rest(bytes, close.line);
                    }
                    if !heredoc.literal(&bytes[at..close.end]) {
                        counted.heredoc_body(&bytes[at..close.end]);
                    }
                    at = close.end;
                }
            }
            _ => {
                counted.push(byte, Kind::Code);
                dollar = byte == b'$';
                at += 1;
            }
        }
    }
    counted
}

/// How many bytes of the start of `body`, a here-document's body that is
/// counted as code, the grammar reads as code: the lines it starts with while
/// they start with a backslash (after any blank ones), which is all of `body`
/// when it cannot be told that the code stops there. A line that may go on
/// onto the next (an odd run of backslashes, or a `|`, `&&` or `||`, at its
/// end), start a quote, a substitution, a group or a here-document of its own
/// (`"`, `'`, a backquote, `(`, `<<`) holds code the lines after it may be
/// part of, so the whole body is code.
fn code_lines(body: &[u8]) -> usize {
    let blank = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c);
    let mut end = 0;
    for line in body.split_inclusive(|byte| *byte == b'\n') {
        let text = line.strip_suffix(b"\n").unwrap_or(line);
        let text = text.trim_ascii_end();
        let start = text.iter().position(|byte| !blank(byte));
        let Some(start) = start else {
            end += line.len();
            continue;
        };
        if text[start] != b'\\' {
            return end;
        }
        let slashes = text.iter().rev().take_while(|byte| **byte == b'\\').count();
        let goes_on = slashes % 2 == 1 || text.ends_with(b"|") || text.ends_with(b"&&");
        let opens = text
            .iter()
            .any(|byte| matches!(byte, b'"' | b'\'' | b'`' | b'('))
            || text.windows(2).any(|pair| pair == b"<<");
        if goes_on || opens {
            return body.len();
        }
        end += line.len();
    }
    body.len()
}

/// Where the single-quoted string whose text starts at `from` closes; `ansi`
/// says it is a `$'…'` string, in which a backslash escapes the next byte.
fn single_closed(bytes: &[u8], from: usize, ansi: bool) -> Option<usize> {
    let mut at = from;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\'' => return Some(at),
            b'\\' if ansi => at += 2,
            _ => at += 1,
        }
    }
    None
}

/// Whether `byte` ends a word, so a `#` after it starts a comment.
fn breaks_word(byte: u8) -> bool {
    matches!(
        byte,
        b' ' | b'\t' | b'\n' | b';' | b'&' | b'|' | b'(' | b')' | b'<' | b'>'
    )
}

/// A here-document a line started, waiting for its body.
struct Heredoc {
    /// The delimiter, its quotes taken off.
    word: Vec<u8>,
    /// Whether the delimiter was quoted, which makes the body a literal.
    quoted: bool,
    /// `<<-`: tabs before the closing delimiter are taken off.
    tabs: bool,
}

/// Where a here-document's body ends (see [`Heredoc::body_end`]).
struct Close {
    /// The start of the line that closes it.
    line: usize,
    /// Just past that line.
    end: usize,
    /// Whether the line is the delimiter and nothing else.
    exact: bool,
}

impl Heredoc {
    /// Where the body that starts at `from` ends; `None` when no line closes
    /// it. The grammar's scanner skips the whitespace at the start of every
    /// line (`while (iswspace(lexer->lookahead))`: a space, a tab, a vertical
    /// tab, a form feed, a `\r`), for every here-document and not only for
    /// `<<-`, and ends the body at the first line that then starts with the
    /// delimiter, whatever follows it on the line; it reads what follows as
    /// code. The shell ends a body only at a line that is the delimiter (after
    /// the tabs `<<-` takes off). So the first line that starts with it, after
    /// that whitespace, closes the body here; it is exact only when the shell
    /// would end the body there too, and any other is counted as code.
    fn body_end(&self, bytes: &[u8], from: usize) -> Option<Close> {
        let mut start = from;
        while start < bytes.len() {
            let end = bytes[start..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(bytes.len(), |at| start + at);
            let full = &bytes[start..end];
            let mut line = full;
            while self.tabs && line.first() == Some(&b'\t') {
                line = &line[1..];
            }
            let blanks = full
                .iter()
                .take_while(|byte| matches!(**byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c))
                .count();
            if full[blanks..].starts_with(&self.word) {
                return Some(Close {
                    line: start,
                    end: (end + 1).min(bytes.len()),
                    exact: line == self.word.as_slice(),
                });
            }
            start = end + 1;
        }
        None
    }

    /// Whether `body` (up to the line that closes it, see
    /// [`body_end`](Self::body_end)) is a literal to the shell: the delimiter
    /// was quoted, or is a plain name (not the operand of a shift in
    /// arithmetic) and the body expands nothing that runs and joins no
    /// lines.
    ///
    /// A body that starts with a backslash is not counted as one, whatever
    /// the shell does with it: the bash grammar reads the lines a body starts
    /// with as code while they start with a backslash (after any blank
    /// ones), a whole command line each, quotes and substitutions that span
    /// lines included, and takes memory and time that grow with the square of
    /// a pipeline in them that ends in an error. The first line that starts
    /// with anything else, and a later line that starts with a backslash,
    /// are body.
    fn literal(&self, body: &[u8]) -> bool {
        let first = body
            .iter()
            .find(|byte| !matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c));
        first != Some(&b'\\')
            && (self.quoted
                || (self
                    .word
                    .first()
                    .is_some_and(|first| first.is_ascii_alphabetic() || *first == b'_')
                    && self
                        .word
                        .iter()
                        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                    && !body.contains(&b'`')
                    && !body.contains(&b'\\')
                    && !body.windows(2).any(|pair| pair == b"$(")))
    }
}

/// The here-document whose delimiter follows `<<` at `at`, and where the
/// delimiter ends; `None` for one the walk cannot follow (no delimiter, or
/// one with an expansion in it).
fn heredoc(bytes: &[u8], mut at: usize) -> Option<(Heredoc, usize)> {
    let tabs = bytes.get(at) == Some(&b'-');
    at += usize::from(tabs);
    while matches!(bytes.get(at), Some(b' ' | b'\t')) {
        at += 1;
    }
    let (mut word, mut quoted) = (Vec::new(), false);
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\'' => {
                let end = single_closed(bytes, at + 1, false)?;
                word.extend_from_slice(&bytes[at + 1..end]);
                quoted = true;
                at = end + 1;
            }
            b'"' => {
                at += 1;
                loop {
                    match *bytes.get(at)? {
                        b'"' => break,
                        b'$' | b'`' => return None,
                        b'\\' => {
                            word.push(*bytes.get(at + 1)?);
                            at += 2;
                        }
                        other => {
                            word.push(other);
                            at += 1;
                        }
                    }
                }
                quoted = true;
                at += 1;
            }
            b'\\' => {
                word.push(*bytes.get(at + 1)?);
                quoted = true;
                at += 2;
            }
            b'$' | b'`' => return None,
            byte if breaks_word(byte) => break,
            byte => {
                word.push(byte);
                at += 1;
            }
        }
    }
    (!word.is_empty()).then_some((Heredoc { word, quoted, tabs }, at))
}

/// What a cmd script's counts read: a string closed on its line is a
/// literal; `^` escapes the byte after it, a `"` too.
fn cmd(bytes: &[u8]) -> Counted {
    let mut counted = Counted::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'^' => {
                counted.extend(bytes.get(at..at + 2).unwrap_or(&bytes[at..]), Kind::Code);
                at += 2;
            }
            b'"' => {
                let close = bytes[at + 1..]
                    .iter()
                    .position(|byte| matches!(byte, b'"' | b'\n'))
                    .map(|end| at + 1 + end)
                    .filter(|end| bytes[*end] == b'"');
                if let Some(end) = close {
                    counted.push(b'x', Kind::Code);
                    at = end + 1;
                } else {
                    counted.push(byte, Kind::Code);
                    at += 1;
                }
            }
            _ => {
                counted.push(byte, Kind::Code);
                at += 1;
            }
        }
    }
    counted
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, shell: Shell) -> String {
        let counted = match shell {
            Shell::Posix => posix(text.as_bytes()),
            _ => cmd(text.as_bytes()),
        };
        String::from_utf8_lossy(&counted.bytes).into_owned()
    }

    #[test]
    fn literals_are_skipped_and_what_cannot_be_followed_is_counted() {
        for (text, counted) in [
            ("echo 'a(b' c", "echo x c"),
            ("echo $'a\\'(' c", "echo $x c"),
            ("echo \\'(( c", "echo \\'(( c"),
            ("echo \"it's\" '('", "echo \"it's\" x"),
            ("echo 'open (", "echo 'open ("),
            // A comment's quote starts nothing.
            ("# it's\necho ((", "# it's\necho (("),
            ("a#'b' 'c'", "a#x x"),
            // Bodies: quoted, plain, and those that may run something.
            ("cat <<'E'\n(((\nE\necho", "cat <<'E'\necho"),
            ("cat <<\"E\" >x\n(((\nE\n", "cat <<\"E\" >x\n"),
            ("cat <<-\\E\n(\n\tE\n'('", "cat <<-\\E\nx"),
            ("cat <<E\na(b\nE\n", "cat <<E\n"),
            // A plain delimiter may start with an underscore and hold one.
            ("cat <<_E\na(b\n_E\n", "cat <<_E\n"),
            ("cat <<E_1\na(b\nE_1\n", "cat <<E_1\n"),
            ("cat <<E\n$(a)\nE\n", "cat <<E\n$(a)\nE\n"),
            ("cat <<E\na \\\nE\n", "cat <<E\na \\\nE\n"),
            ("cat <<'E'\n(\n", "cat <<'E'\n(\n"),
            ("echo $((1<<2))\n'('", "echo $((1<<2))\nx"),
            ("cat <<$x\n'('\n$x\n", "cat <<$x\n'('\n$x\n"),
            ("cat <<'A' <<B\na\nA\n(\nB\n'('", "cat <<'A' <<B\nx"),
            // A body that starts with a backslash (after blank lines) is
            // read by the grammar as code, so it is counted; one whose first
            // line is anything else is a literal, a later backslash or not.
            ("cat <<'E'\n\\x(\nE\necho", "cat <<'E'\n\\x(\nE\necho"),
            ("cat <<'E'\n \n\t\\x(\nE\n", "cat <<'E'\n \n\t\\x(\nE\n"),
            ("cat <<E\n\\x(\nE\n", "cat <<E\n\\x(\nE\n"),
            ("cat <<'E'\nq\n\\x(\nE\necho", "cat <<'E'\necho"),
            ("cat <<'E'\n (\n\\x\nE\necho", "cat <<'E'\necho"),
            // The grammar ends a body at a line that starts with the
            // delimiter after the blanks at the start of the line (for every
            // here-document, not only `<<-`), and reads the rest as code, so
            // the rest is counted, and all that follows it: the body before
            // it is a literal as before. A delimiter and a blank, a `\r` or
            // more is one, and so is one after blanks, the first or the last
            // of several here-documents and one in a substitution.
            ("cat <<'E'\nq(\nE x(\n'('", "cat <<'E'\nE x(\n'('"),
            ("cat <<'E'\nE(\n'('", "cat <<'E'\nE(\n'('"),
            ("cat <<'E'\nEOF\n'('", "cat <<'E'\nEOF\n'('"),
            ("cat <<E\nE\r\n'('", "cat <<E\nE\r\n'('"),
            ("cat <<-E\n\t\tE (\n'('", "cat <<-E\n\t\tE (\n'('"),
            ("cat <<'E'\n E(\n'('", "cat <<'E'\n E(\n'('"),
            (
                "cat <<E\n \t\x0b\x0cE (\n'('",
                "cat <<E\n \t\x0b\x0cE (\n'('",
            ),
            ("cat <<'E'\n x\n E\n'('", "cat <<'E'\n E\n'('"),
            (
                "cat <<'A' <<'B'\nA\nB x(\n'('",
                "cat <<'A' <<'B'\nB x(\n'('",
            ),
            (
                "cat <<'A' <<'B'\nA x\nB(\n'('",
                "cat <<'A' <<'B'\nA x\nB(\n'('",
            ),
            (
                "echo $(cat <<'E'\nE (\n) '('",
                "echo $(cat <<'E'\nE (\n) '('",
            ),
            // The exact line that comes first ends the body, and what
            // follows it is code as ever.
            ("cat <<'E'\n(\nE\nE(\n'('", "cat <<'E'\nE(\nx"),
            // A substitution is walked to its `)`, in a string or not; a
            // backquote in a string ends the walk.
            ("echo \"$(echo ')')\" '('", "echo \"$(echo x)\" x"),
            (
                "echo \"a $(b \"$(c)\" ')') d\" '('",
                "echo \"a $(b \"$(c)\" x) d\" x",
            ),
            (
                "git commit -m \"$(cat <<'EOF'\n| a | (b |\nEOF\n)\" '('",
                "git commit -m \"$(cat <<'EOF'\n)\" x",
            ),
            ("echo $(cat <<'E'\n(\nE\n) '('", "echo $(cat <<'E'\n) x"),
            ("echo \"$((1<<2))\" '('", "echo \"$((1<<2))\" x"),
            ("echo \"`a`\" '('", "echo \"`a`\" '('"),
            // A `case` in brackets ends the walk: its `)` opened nothing.
            (
                "x=\"$(case a in a) ;; esac)\" '('",
                "x=\"$(case a in a) ;; esac)\" '('",
            ),
            // In arithmetic, `<<` is a shift and starts no here-document.
            ("((x=1<<y))\n'('\ny\n", "((x=1<<y))\nx\ny\n"),
            ("echo $((1<<y))\n'('\ny\n", "echo $((1<<y))\nx\ny\n"),
            ("echo $[1<<y]\n'('\ny\n", "echo $[1<<y]\nx\ny\n"),
            ("echo $[a[1]<<y]\n'('\ny\n", "echo $[a[1]<<y]\nx\ny\n"),
            ("((x=1)); cat <<y\n'('\ny\n", "((x=1)); cat <<y\n"),
        ] {
            assert_eq!(read(text, Shell::Posix), counted, "{text:?}");
        }
        for (text, counted) in [
            ("echo \"a & b\" & c", "echo x & c"),
            ("echo ^\"a & b\" & c", "echo ^\"a & b\" & c"),
            ("echo \"a &\nb\"", "echo \"a &\nb\""),
        ] {
            assert_eq!(read(text, Shell::Cmd), counted, "{text:?}");
        }
    }

    #[test]
    fn a_pair_in_cmd_counts_once() {
        for separator in ["& ", "| ", "&& ", "|| "] {
            let line = |n| format!("echo {}", separator.repeat(n));
            assert!(
                too_tangled(&line(400), Shell::Cmd, &mut 0).is_none(),
                "{separator}"
            );
            assert!(
                too_tangled(&line(401), Shell::Cmd, &mut 0).is_some(),
                "{separator}"
            );
        }
    }

    #[test]
    fn a_pipe_in_double_quotes_is_text() {
        let pipes = |text: &str| too_tangled(text, Shell::Posix, &mut 0);
        assert!(pipes(&format!("echo \"{}\"", "| a ".repeat(1_000))).is_none());
        assert!(pipes(&format!("echo a # {}", "| a ".repeat(1_000))).is_none());
        assert!(pipes(&"a | ".repeat(401)).is_some());
        assert!(pipes(&"a | ".repeat(400)).is_none());
        assert!(pipes(&"a || ".repeat(1_000)).is_none());
    }

    #[test]
    fn a_here_document_body_past_its_code_lines_adds_no_pipes_to_the_line() {
        let total = |text: &str| {
            let mut piped = 0;
            let found = too_tangled(text, Shell::Posix, &mut piped);
            (found.is_some(), piped)
        };
        // The lines the grammar reads as code count, in a body that starts
        // with a backslash; the body after them does not, however many
        // pipes it holds, and the pipes of a pipeline in it count for the
        // pipeline as they did.
        assert_eq!(total("cat <<'E'\n\\a|b|c\n$|x|\nE\n"), (false, 2));
        assert_eq!(
            total("cat <<'E'\n\\a|b\n\\c|d\n$|x|\n\\e|f\nE\n"),
            (false, 2)
        );
        assert_eq!(total("cat <<'E'\n\\a|b\n$|x|\nE\na|b\n"), (false, 2));
        let body = format!("cat <<'E'\n\\a\n{}E\n", "x|y|z\n".repeat(5_000));
        assert!(!total(&body).0, "a table is no pipes");
        let body = format!("cat <<'E'\n\\a\nx\n{}E\n", "\\a|b\n".repeat(5_000));
        assert!(!total(&body).0, "the lines past the first are the body");
        let body = format!("cat <<'E'\n{}E\n", "\\a|b\n".repeat(5_000));
        assert!(total(&body).0, "lines that start with one are code");
        // An escaped `|` is a word, and the one after it a pipe.
        assert_eq!(total("a \\| b"), (false, 0));
        assert_eq!(total("a \\|| b"), (false, 1));
        assert!(!total(&"a \\| b;".repeat(5_000)).0);
    }

    #[test]
    fn the_lines_of_a_body_the_grammar_reads_as_code_stop_where_it_cannot_tell() {
        let lines = |body: &str| code_lines(body.as_bytes());
        assert_eq!(lines("\\a\n\\b\nx\n\\c\n"), 6);
        assert_eq!(lines("\n  \n\t\\a\r\nx\n"), 9);
        assert_eq!(lines("x\n\\a\n"), 0);
        assert_eq!(lines("\\a\n  \nx\n"), 6);
        assert_eq!(lines(""), 0);
        // A line that may go on, or open something that does, makes all of
        // the body code.
        for line in [
            "\\a\\", "\\a|", "\\a&&", "\\a \"", "\\a '", "\\a `", "\\a (", "\\a <<E",
        ] {
            let body = format!("{line}\nx\n");
            assert_eq!(lines(&body), body.len(), "{line:?}");
        }
        // An even run of backslashes, and a trailing blank, do not.
        for line in ["\\a\\\\", "\\a ", "\\a \r", "\\a&", "\\a||b", "\\a<b"] {
            let body = format!("{line}\nx\n");
            assert_eq!(lines(&body), line.len() + 1, "{line:?}");
        }
    }

    #[test]
    fn the_first_word_of_a_line_is_in_command_position() {
        // `case` opens its group, so the `)` that ends a pattern leaves the
        // next word in command position, and a `{` there opens a group that
        // a `;` in it ends the pipeline back to: the two pipes of the
        // pattern, not none.
        let pipes = |n: usize| {
            let line = format!("case x in a|b|c) {{ :; {}:; }}", ":|".repeat(n));
            too_tangled(&line, Shell::Posix, &mut 0).is_some()
        };
        assert!(!pipes(398));
        assert!(pipes(399));
    }

    #[test]
    fn an_escaped_operator_is_a_word_and_a_pipe_after_it_is_a_pipe() {
        let pipes = |text: &str| too_tangled(text, Shell::Posix, &mut 0).is_some();
        // `\||` is an escaped pipe, which counts as one as `\|` does, and
        // a pipe: not a `||`, which the grammar reads as a pipeline of this
        // many stages (4 GB at the length limit).
        for unit in ["\\||", "\\|\\||"] {
            let stages = if unit.len() == 3 { 100 } else { 67 };
            let line = |n: usize| format!("echo {}", unit.repeat(n));
            assert!(!pipes(&line(stages)), "{unit}");
            assert!(pipes(&line(stages * 2 + 2)), "{unit}");
            let body = |n: usize| format!("cat <<'E'\n{}\nE", unit.repeat(n));
            assert!(pipes(&body(stages * 2 + 2)), "{unit}");
            // Not at the start of the body: it is a literal.
            let later = format!("cat <<'E'\nq\n{}\nE", unit.repeat(500));
            assert!(!pipes(&later), "{unit}");
        }
        // A `;` or `&` that is escaped ends no pipeline, so the pipes
        // around it are one.
        for unit in ["\\;a|", "\\&a|", "\\;|", "\\&|"] {
            assert!(pipes(&format!("a{}", unit.repeat(401))), "{unit}");
            assert!(!pipes(&format!("a{}", unit.repeat(399))), "{unit}");
        }
        // An escaped backslash escapes nothing: `\\||` is a list, and
        // `\\;` ends the pipeline.
        for unit in ["a\\\\|| ", "a\\\\; a | "] {
            assert!(!pipes(&unit.repeat(1_000)), "{unit}");
        }
        // The word `a||` and a `||` after a blank are lists as before.
        assert!(!pipes(&"a || ".repeat(1_000)));
        assert!(!pipes(&"\\| ||".repeat(1_000)));
    }

    #[test]
    fn a_line_that_starts_with_the_delimiter_ends_the_body_and_the_rest_is_code() {
        let pipes = |text: &str| too_tangled(text, Shell::Posix, &mut 0).is_some();
        // The grammar ends a body at a line that starts with the delimiter
        // after the blanks at the start of the line (for every here-document,
        // not only `<<-`), and reads the rest of the line as code (4.9 s and
        // 4.5 GB at the length limit for `\||`, 11 s and 9 GB for `a|`, 14.6 s
        // and 6.7 GB after a blank), where the shell ends it only at the
        // delimiter alone: the count follows the grammar.
        for (head, tail) in [
            ("cat <<'E'\nE", "\nE"),
            ("cat <<'E'\nE ", "\nE"),
            ("cat <<'E'\nE\r", "\nE"),
            ("cat <<E\nE ", "\nE"),
            ("cat <<E >f\nE;", "\nE"),
            ("cat <<-E\n\t\tE ", "\nE"),
            ("cat <<'E'\n E", "\nE"),
            ("cat <<'E'\n E ", "\nE"),
            ("cat <<-'E'\n  E ", "\nE"),
            ("cat <<E\n\r\x0b\x0cE ", "\nE"),
            ("python3 <<'E'\n\tE ", "\nE"),
            ("python3 <<'E'\nE ", "\nE"),
            ("cat <<'A' <<'B'\nx\nA\nB ", "\nB"),
            ("cat <<'A' <<'B'\nA ", "\nB\nB"),
            ("echo \"$(cat <<'E'\nE ", "\nE\n)\""),
        ] {
            for unit in ["\\||", "\\;a|", "a|"] {
                let at = |n: usize| format!("{head}{}{tail}", unit.repeat(n));
                assert!(pipes(&at(401)), "{head:?} {unit}");
                assert!(!pipes(&at(100)), "{head:?} {unit}");
            }
        }
        // A line that does not start with it, after its blanks, is body, and
        // a body of text is a literal; so is the body before the line that
        // does.
        for (head, tail) in [
            ("cat <<'E'\nq", "\nE"),
            ("cat <<'E'\n x E", "\nE"),
            ("cat <<-'E'\n\tx E", "\nE"),
            ("cat <<'E'\n\tx E", "\nE"),
            ("cat <<'EE'\nE", "\nEE"),
            ("cat <<'A'\nq", "\nA\n(;) "),
        ] {
            let line = format!("{head}{}{tail}", "a|".repeat(1_000));
            assert!(!pipes(&line), "{head:?}");
        }
        let before = format!("cat <<'E'\n{}\nE \\|||\n", "a|".repeat(1_000));
        assert!(!pipes(&before));
        // The first line that starts with it is the end, as the grammar
        // reads it: what is after it is not a literal even if the exact
        // line comes later.
        let later = format!("cat <<'E'\nE {}\nE\n", "a|".repeat(401));
        assert!(pipes(&later));
    }

    #[test]
    fn a_line_break_ends_a_pipeline_after_an_escaped_backslash() {
        let pipes = |text: &str| too_tangled(text, Shell::Posix, &mut 0).is_some();
        // `\\` is a backslash and the line break after it is a line break
        // (a LaTeX row ends so): one after an odd run joins the lines.
        for (unit, joined) in [
            ("a | b \\\\\n", false),
            ("a | b \\\\\\\n", true),
            ("a | b \\\\\\\\\n", false),
            ("a | \\\\\n\\|b\\\\\n", false),
            ("a | b \\\n", true),
            ("\\|x\\| \\le \\|y\\| \\\\\n", false),
        ] {
            let line = |n: usize| unit.repeat(n);
            assert_eq!(pipes(&line(1_000)), joined, "{unit:?}");
            // The same in the body of a here-document, which is code when
            // it starts with a backslash.
            let body = format!("cat <<'E' > a.tex\n\\section{{A}}\n{}E\n", line(1_000));
            assert_eq!(pipes(&body), joined, "{unit:?}");
        }
        // The line break that ends a text is one whatever precedes it.
        assert!(!pipes("a | b \\"));
    }

    #[test]
    fn pipes_are_counted_in_each_pipeline() {
        let pipes = |text: &str| too_tangled(text, Shell::Posix, &mut 0).is_some();
        // A pipeline ends at a list's separators and a line break.
        for separator in ["; ", "& ", "&& ", "|| ", "\n"] {
            let line = format!("a{}", format!(" | a{separator}a").repeat(1_000));
            assert!(!pipes(&line), "{separator:?}");
        }
        // It goes on past a line break after a `|`, a backslash and line
        // break, `|&` and a redirect of a descriptor.
        for stage in [
            "a |\n",
            "a | # b\n",
            "a \\\n| ",
            "a |& ",
            "a 2>&1 | ",
            "a &>x | ",
            "a >&2 | ",
        ] {
            assert!(pipes(&stage.repeat(401)), "{stage:?}");
            assert!(!pipes(&stage.repeat(400)), "{stage:?}");
        }
        // A list in brackets ends a pipeline only inside them: what it
        // pipes adds to the pipeline around it.
        for stage in [
            "a | (b; c) | ",
            "a | { b; } | ",
            "a | $(b; c) | ",
            "a | (b | c; d) | ",
        ] {
            assert!(pipes(&stage.repeat(201)), "{stage:?}");
        }
        assert!(!pipes(&"(a | b; c | d); ".repeat(1_000)));
    }
}

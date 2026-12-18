//! Where a download tool saves what it fetches.
//!
//! It covers the files `curl`, `wget`, `aria2c` and the others write, what
//! `certutil` writes, and the addresses they fetch.

use super::expanded;
use super::tables::WGET_VALUES;
use crate::arg::{option_values, Arg};
use crate::powershell::Params;
use crate::Shell;

/// Returns the files `curl` or `wget` downloads into:
///
/// - `curl -o FILE`, also at the end of a bundle (`-fsSLo FILE`)
/// - `curl -O` and plain `wget`, which take the URL's last part
/// - `wget -O FILE` (`-qO FILE`) and `-P DIR`
pub(crate) fn downloads_to(key: &str, args: &[Arg]) -> Vec<Arg> {
    // curl's `--expand-output` is `--output`, its value as it is where it runs.
    let args = &expanded(key, args);
    let mut save = SaveTo {
        files: Vec::new(),
        remote: key == "wget",
        prefix: None,
        folder: None,
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if let Some(text) = arg.known() {
            save.option(key, text, &mut iter);
        }
    }
    let SaveTo {
        mut files,
        remote,
        prefix,
        folder,
    } = save;
    if remote {
        files.extend(remote_names(key, args, prefix.as_ref()));
    }
    files.retain(|file| file.known() != Some("-"));
    match folder {
        Some(folder) => in_folder(files, &folder),
        None => files,
    }
}

/// What [`downloads_to`] has read so far of where a download is saved.
struct SaveTo {
    /// The files named to save into.
    files: Vec<Arg>,
    /// Whether each address is saved under its own last part.
    remote: bool,
    /// The folder wget's `-P` names.
    prefix: Option<Arg>,
    /// The folder curl's `--output-dir` names.
    folder: Option<Arg>,
}

impl SaveTo {
    /// Reads one argument `text` of the program `key`.
    ///
    /// One that takes a value takes the next argument from `iter`.
    fn option(&mut self, key: &str, text: &str, iter: &mut std::slice::Iter<'_, Arg>) {
        match text {
            "--output" | "--output-document" => {
                self.files.extend(iter.next().cloned());
                self.remote = false;
            }
            "--remote-name" | "--remote-name-all" => self.remote = true,
            "-P" | "--directory-prefix" => self.prefix = iter.next().cloned(),
            // curl saves every file it names in this folder (`-o x`, `-O`).
            "--output-dir" if key == "curl" => {
                self.folder = iter.next().cloned();
            }
            _ => {
                if let Some(file) = text
                    .strip_prefix("--output=")
                    .or_else(|| text.strip_prefix("--output-document="))
                {
                    self.files.push(Arg::Known(file.to_string()));
                    self.remote = false;
                } else if let Some(dir) = text.strip_prefix("--directory-prefix=") {
                    self.prefix = Some(Arg::Known(dir.to_string()));
                } else if let Some(dir) =
                    text.strip_prefix("--output-dir=").filter(|_| key == "curl")
                {
                    self.folder = Some(Arg::Known(dir.to_string()));
                } else if let Some(bundle) = text
                    .strip_prefix('-')
                    .filter(|bundle| !bundle.starts_with('-'))
                {
                    self.bundle(key, bundle, iter);
                }
            }
        }
    }

    /// Reads a bundle of one-letter options, written after its dash.
    fn bundle(&mut self, key: &str, bundle: &str, iter: &mut std::slice::Iter<'_, Arg>) {
        // curl's short options that take no value: only after these does an
        // `o` or `O` in a bundle start an option, not a value's letters.
        const CURL_FLAGS: &str = "sSLfkviI#N46ORZjlnqgGaBp";
        let (output, remote_flag, flags) = if key == "curl" {
            ('o', 'O', CURL_FLAGS)
        } else {
            ('O', '\0', "qvnNcrkpSxdFmb4")
        };
        for (at, letter) in bundle.char_indices() {
            if letter == remote_flag {
                self.remote = true;
            } else if letter == 'P' && key == "wget" {
                let rest = &bundle[at + 1..];
                self.prefix = if rest.is_empty() {
                    iter.next().cloned()
                } else {
                    Some(Arg::Known(rest.to_string()))
                };
                break;
            } else if letter == output {
                let rest = &bundle[at + 1..];
                if rest.is_empty() {
                    self.files.extend(iter.next().cloned());
                } else {
                    self.files.push(Arg::Known(rest.to_string()));
                }
                self.remote = false;
                break;
            } else if !flags.contains(letter) {
                break;
            }
        }
    }
}

/// Returns what each address is saved as, in the folder `-P` names (`prefix`).
///
/// It is the address's last part, or `index.html` when it has none. A dynamic
/// address, or the addresses of a file `-i` reads, are saved as dynamic names.
/// The folder is written to.
fn remote_names(key: &str, args: &[Arg], prefix: Option<&Arg>) -> Vec<Arg> {
    let mut unnamed = key == "wget" && has_input_file(args);
    let mut names = Vec::new();
    for url in addresses(key, args) {
        match url {
            Some(url) => names.push(address_name(&url)),
            None => unnamed = true,
        }
    }
    let joined = |name: &str| match prefix {
        None => Arg::Known(name.to_string()),
        Some(dir) => match dir.known() {
            Some(dir) => Arg::Known(format!("{dir}/{name}")),
            None => Arg::Unknown(format!("{}/{name}", dir.text())),
        },
    };
    let mut files: Vec<Arg> = names.iter().map(|name| joined(name)).collect();
    if unnamed {
        if let Some(dir) = prefix {
            files.push(match dir.known() {
                Some(dir) => Arg::Known(format!("{dir}/")),
                None => Arg::Unknown(format!("{}/", dir.text())),
            });
        }
    }
    files
}

/// Returns the files put below the folder curl's `--output-dir` names.
///
/// Files given from the root or the home directory are left as they are.
fn in_folder(files: Vec<Arg>, folder: &Arg) -> Vec<Arg> {
    files
        .into_iter()
        .map(|file| match (folder.known(), file.known()) {
            (_, Some(name)) if name.starts_with(['/', '~']) => file,
            (Some(dir), Some(name)) => Arg::Known(format!("{dir}/{name}")),
            _ => Arg::Unknown(format!("{}/{}", folder.text(), file.text())),
        })
        .collect()
}

/// Whether `wget` is given a file of addresses (`-i`, `--input-file`).
fn has_input_file(args: &[Arg]) -> bool {
    !option_values(args, "i", &["input-file"], WGET_VALUES).is_empty()
}

/// Returns the addresses `wget`, or curl's `-O`, is given.
///
/// - Each word with a scheme.
/// - Each word that has none but is written as an address: a name with a
///   dot, a slash or a colon in it, which wget fetches over HTTP.
/// - As `None`, a dynamic one.
///
/// A word that is the value of an option that takes one is none.
fn addresses(key: &str, args: &[Arg]) -> Vec<Option<String>> {
    let mut found = Vec::new();
    let mut iter = args.iter();
    let mut options = true;
    while let Some(arg) = iter.next() {
        let Some(text) = arg.known() else {
            // A word that starts as an option is one. Any other is an address,
            // which is dynamic.
            let written = arg.text().trim_start_matches(['"', '\'']);
            if !written.starts_with('-') && !matches!(arg, Arg::Input | Arg::Null) {
                found.push(None);
            }
            continue;
        };
        if options && text == "--" {
            options = false;
            continue;
        }
        if options && text.starts_with('-') && text.len() > 1 {
            // The value of an option is not an address: the next word of
            // one that ends a cluster in a letter that takes one.
            if !text.starts_with("--") && key == "wget" {
                let bundle = &text[1..];
                if let Some((at, letter)) = bundle
                    .char_indices()
                    .find(|(_, letter)| WGET_VALUES.contains(*letter))
                {
                    if at + letter.len_utf8() == bundle.len() {
                        iter.next();
                    }
                }
            } else if text.starts_with("--") && !text.contains('=') && key == "wget" {
                let name = text.trim_start_matches('-');
                if WGET_VALUED_LONG
                    .iter()
                    .any(|long| long.starts_with(name) && !name.is_empty())
                {
                    iter.next();
                }
            }
            continue;
        }
        if text.contains("://") || (key == "wget" && text.contains(['.', '/', ':'])) {
            found.push(Some(text.to_string()));
        }
    }
    found
}

/// The long options of wget that take their value as the next word.
///
/// So the value is not read as an address. Each may be written as any start of
/// it that is no other option's.
const WGET_VALUED_LONG: [&str; 33] = [
    "output-document",
    "output-file",
    "append-output",
    "input-file",
    "directory-prefix",
    "user",
    "password",
    "http-user",
    "http-password",
    "ftp-user",
    "ftp-password",
    "proxy-user",
    "proxy-password",
    "header",
    "post-data",
    "post-file",
    "body-data",
    "body-file",
    "method",
    "timeout",
    "dns-timeout",
    "connect-timeout",
    "read-timeout",
    "tries",
    "wait",
    "waitretry",
    "limit-rate",
    "user-agent",
    "referer",
    "execute",
    "config",
    "level",
    "cut-dirs",
];

/// Returns the name a download of the address `url` is saved as.
///
/// It is the address's last part, or `index.html` when it has none.
fn address_name(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.trim_start_matches('/');
    let path = rest.split(['?', '#']).next().unwrap_or(rest);
    match path.split_once('/') {
        Some((_, path)) => path
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or("index.html")
            .to_string(),
        None => "index.html".to_string(),
    }
}

/// Returns the last part of a URL's path.
///
/// A download given no file saves to that name. It is `None` when the path ends
/// in `/` or names no file.
pub(super) fn remote_name(url: &str) -> Option<&str> {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && !name.contains(':'))
}

/// What a `certutil` line holds.
///
/// It holds its verb (the first of `-urlcache`, `-decode`, `-encode`,
/// `-decodehex` and `-encodehex`), and whether `-split` is given. It also
/// holds every option's name in lower case, and its operands. A verb or an
/// option is a dash and a name, in any case. The dash is `-`, `/` or a
/// Unicode dash (U+2010 to U+2015, U+2212), which certutil reads as `-`.
/// Every other word is an operand. So an option's value only adds a file
/// judged where it lands.
struct Certutil<'a> {
    verb: Option<String>,
    split: bool,
    options: Vec<String>,
    operands: Vec<&'a Arg>,
}

impl<'a> Certutil<'a> {
    fn read(args: &'a [Arg]) -> Self {
        let mut line = Self {
            verb: None,
            split: false,
            options: Vec::new(),
            operands: Vec::new(),
        };
        for arg in args {
            let name = arg.known().and_then(|text| {
                text.strip_prefix(|c: char| {
                    matches!(c, '-' | '/' | '\u{2010}'..='\u{2015}' | '\u{2212}')
                })
                .filter(|name| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric()))
            });
            let Some(name) = name else {
                line.operands.push(arg);
                continue;
            };
            let name = name.to_ascii_lowercase();
            if name == "split" {
                line.split = true;
            } else if line.verb.is_none()
                && matches!(
                    name.as_str(),
                    "urlcache" | "decode" | "encode" | "decodehex" | "encodehex"
                )
            {
                line.verb = Some(name.clone());
            }
            line.options.push(name);
        }
        line
    }
}

/// Returns the files `certutil` writes.
///
/// - `-urlcache` downloads its URL to each operand after it. With `-split`
///   and none, it downloads to the URL's name in the folder the line is in.
///   `-urlcache * delete` works on the cache, and writes no file.
/// - `-decode`, `-encode`, `-decodehex` and `-encodehex` write each operand
///   after the first.
pub(crate) fn certutil_writes(args: &[Arg]) -> Vec<Arg> {
    let line = Certutil::read(args);
    let Some((first, rest)) = line.operands.split_first() else {
        return Vec::new();
    };
    match line.verb.as_deref() {
        Some("urlcache") if first.known() == Some("*") => Vec::new(),
        // A dynamic URL saves to a dynamic name.
        Some("urlcache") if rest.is_empty() && line.split => match first.known() {
            Some(url) => {
                remote_name(url).map_or_else(Vec::new, |name| vec![Arg::Known(name.to_string())])
            }
            None => vec![(*first).clone()],
        },
        Some(_) => rest.iter().map(|&arg| arg.clone()).collect(),
        None => Vec::new(),
    }
}

/// Whether `certutil` changes the certificates the system trusts:
/// `-addstore` or `-delstore`.
pub(crate) fn certutil_trusts(args: &[Arg]) -> bool {
    Certutil::read(args)
        .options
        .iter()
        .any(|name| matches!(name.as_str(), "addstore" | "delstore"))
}

/// Returns the characters that separate the parts of a path in `shell`.
pub(crate) fn separators(shell: Shell) -> &'static [char] {
    if shell == Shell::Posix {
        &['/']
    } else {
        &['/', '\\']
    }
}

/// Returns the files a download tool other than curl and wget saves to.
///
/// - aria2c's `-o`, in its `-d` folder or in the working directory;
/// - `HTTPie`'s and xh's `-o` (`--output`) when it downloads;
/// - `bitsadmin /transfer`'s local name, the word after each URL;
/// - the `-Destination` of a `Start-BitsTransfer` that downloads, its
///   `-Source` an address.
pub(crate) fn saved_to(key: &str, args: &[Arg]) -> Vec<Arg> {
    match key {
        // Its `-d` folder, and in it its `-o` name, the names `-O` gives the
        // files of a torrent, or the last part of each address it fetches. Past
        // what the guard can name, the folder. And the files it logs to and
        // keeps state in.
        "aria2c" => aria2c_saved(args),
        // `-o` (`--output`), alone or in a cluster after `-d` (`-do f`).
        "http" | "https" | "xh" => option_values(args, "o", &["output"], "oaAps"),
        "bitsadmin" => {
            let transfer = args.iter().any(|arg| {
                arg.known()
                    .is_some_and(|text| text.eq_ignore_ascii_case("/transfer"))
            });
            if !transfer {
                return Vec::new();
            }
            args.windows(2)
                .filter(|pair| pair[0].known().is_some_and(|text| text.contains("://")))
                .map(|pair| pair[1].clone())
                .collect()
        }
        // A download: its source is an address, and it is no upload.
        "start-bitstransfer" => bits_transfer_saved(args),
        _ => Vec::new(),
    }
}

/// Returns the files aria2c saves to.
///
/// They are in its `-d` folder. In it, each is its `-o` name, the names `-O`
/// gives the files of a torrent, or the last part of each address.
fn aria2c_saved(args: &[Arg]) -> Vec<Arg> {
    let (dir, out, indexed) = super::aria2c_where(args);
    let mut names: Vec<Arg> = out.into_iter().chain(indexed).collect();
    if names.is_empty() {
        names.extend(
            args.iter()
                .filter_map(Arg::known)
                .filter(|text| text.contains("://"))
                .filter_map(remote_name)
                .map(|name| Arg::Known(name.to_string())),
        );
    }
    let mut files = match dir {
        Some(dir) if names.is_empty() => vec![match dir.known() {
            Some(dir) => Arg::Known(format!("{dir}/")),
            None => Arg::Unknown(format!("{}/", dir.text())),
        }],
        Some(dir) => names
            .iter()
            .map(|name| match (dir.known(), name.known()) {
                (Some(dir), Some(name)) => Arg::Known(format!("{dir}/{name}")),
                _ => Arg::Unknown(format!("{}/{}", dir.text(), name.text())),
            })
            .collect(),
        None => names,
    };
    files.extend(super::aria2c_logged_to(args));
    files
}

/// Returns the files a downloading `Start-BitsTransfer` saves to: its
/// `-Destination`, or its second positional argument.
fn bits_transfer_saved(args: &[Arg]) -> Vec<Arg> {
    let params = Params::read(args);
    let source = params
        .values(&["source"])
        .first()
        .copied()
        .or_else(|| params.positional.first().copied());
    let upload = params.values(&["transfertype"]).iter().any(|kind| {
        kind.known()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("upload"))
    });
    if upload
        || !source
            .and_then(Arg::known)
            .is_some_and(|text| text.contains("://"))
    {
        return Vec::new();
    }
    let mut files: Vec<Arg> = params
        .values(&["destination"])
        .into_iter()
        .cloned()
        .collect();
    if files.is_empty() {
        files.extend(params.positional.get(1).map(|arg| (*arg).clone()));
    }
    files
}

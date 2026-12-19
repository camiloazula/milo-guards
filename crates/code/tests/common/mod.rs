//! What the tests share: a short spelling of an act, and the case runner.
//!
//! The spelling is short and stable, so a case reads as the acts it expects.
//! The runner of the case files is `cases`.

#![allow(dead_code, unreachable_pub)]

pub mod cases;
pub mod shapes;

use milo_guards_code::{Act, Arg, Language};

/// Returns an argument as a case spells it.
///
/// It is the value when the code gives it, `?` when it is dynamic, and
/// `FOLDER*` for a path somewhere in a folder.
pub fn arg(arg: &Arg) -> String {
    match arg {
        Arg::Known(text) => text.clone(),
        Arg::Unknown(_) => "?".to_string(),
        Arg::Below { folder, .. } => format!("{folder}*"),
    }
}

/// Returns an act as a case spells it.
pub fn show(act: &Act) -> String {
    match act {
        Act::Remove(path) => format!("remove {}", arg(path)),
        Act::Write(path) => format!("write {}", arg(path)),
        Act::Read(path) => format!("read {}", arg(path)),
        Act::ReadTree(path) => format!("read-tree {}", arg(path)),
        Act::Opaque(path) => format!("opaque {}", arg(path)),
        Act::Move { from, to } => format!("move {} {}", arg(from), arg(to)),
        Act::Link { target, link } => format!("link {} {}", arg(target), arg(link)),
        Act::Chmod { path, mode } => format!("chmod {} {}", arg(mode), arg(path)),
        Act::Chown(path) => format!("chown {}", arg(path)),
        Act::Chdir(path) => format!("chdir {}", arg(path)),
        Act::In(dir, acts) => format!("in {} [{}]", arg(dir), shown(acts)),
        Act::Script(script) => format!("script {}", arg(script)),
        Act::Program(words) => format!(
            "run {}",
            words.iter().map(arg).collect::<Vec<_>>().join(" ")
        ),
        Act::Code(Language::Python, text) => format!("python {text}"),
        Act::Code(Language::JavaScript, text) => format!("javascript {text}"),
        Act::Code(Language::Ruby, text) => format!("ruby {text}"),
        Act::Code(Language::Perl, text) => format!("perl {text}"),
        Act::Unread(_) => "unread".to_string(),
        Act::Downloaded(_) => "downloaded".to_string(),
        Act::Loads(_) => "loads".to_string(),
        Act::Environment => "environment".to_string(),
        Act::Started(acts) => format!("started [{}]", shown(acts)),
    }
}

/// Acts as a case spells them, joined by `, `.
pub fn shown(acts: &[Act]) -> String {
    acts.iter().map(show).collect::<Vec<_>>().join(", ")
}

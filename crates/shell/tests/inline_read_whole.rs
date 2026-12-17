//! Whether inline code is read whole: the strict gate.
//!
//! Code is safe only when all of these hold:
//! - it is written whole after its flag;
//! - it runs straight through;
//! - it calls only what is on the list;
//! - nothing around the interpreter can change what it does.
//!
//! Such things around it are an option, an environment, a runner, the folder it
//! runs in, and an assignment or a name the line redefines earlier. What cannot
//! be read is unknown, and inline code is never reads-only.
//!
//! Inline Python looks in the folder it runs in first. `python3 -c` puts the
//! working folder at the front of its import path. So `import json` runs
//! `./json.py` if there is one, and so does every module `json` loads in turn.
//!
//! An import in `-c` code is read whole only for modules built into the
//! interpreter binary: `sys`, `errno`, `itertools`, `time`. The import system
//! finds those before it looks at the path. Any other import makes the code not
//! read whole, whatever the folder is.
//!
//! `python2`, and `python` where it is Python 2, has only `sys` and `errno`
//! built in. It has no `builtins` module at all: it is `__builtin__` there.
//!
//! The lines and their answers are in `tests/cases/inline_read_whole.cases`.

use crate::common;

#[test]
fn every_case_holds() {
    common::cases::check("inline_read_whole");
}

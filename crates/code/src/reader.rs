//! One reader for each language, behind one trait.

#[cfg(feature = "perl")]
use crate::perl;
#[cfg(feature = "ruby")]
use crate::ruby;
use crate::{javascript, pre_parse_scan, python, Budget, Language, Reading};

/// What the crate asks of the reader of one language.
pub(crate) trait LanguageReader {
    /// Returns the acts of `code`, before the environment they set is marked.
    fn read(&self, code: &str, budget: &Budget) -> Reading;

    /// Whether `code` parses whole.
    fn parses(&self, code: &str, budget: &Budget) -> bool;

    /// Whether `code` may hand a program it starts something to read.
    fn gives_input(&self, code: &str, budget: &Budget) -> bool;

    /// Whether `code` may hand a shell a list of words.
    fn gives_shell_a_list(&self, code: &str, budget: &Budget) -> bool;

    /// Returns why the grammar does not read `code` as the language does, if
    /// so.
    fn refusal(&self, code: &str) -> Option<&'static str>;
}

/// Returns the reader of `language`.
pub(crate) fn reader(language: Language) -> &'static dyn LanguageReader {
    match language {
        Language::Python => &Python,
        Language::JavaScript => &JavaScript,
        Language::Ruby => &Ruby,
        Language::Perl => &Perl,
    }
}

/// The Python reader.
struct Python;

impl LanguageReader for Python {
    fn read(&self, code: &str, budget: &Budget) -> Reading {
        python::read(code, budget)
    }

    fn parses(&self, code: &str, budget: &Budget) -> bool {
        python::parses(code, budget)
    }

    fn gives_input(&self, code: &str, budget: &Budget) -> bool {
        python::gives_input(code, budget)
    }

    fn gives_shell_a_list(&self, code: &str, budget: &Budget) -> bool {
        python::gives_shell_a_list(code, budget)
    }

    fn refusal(&self, _code: &str) -> Option<&'static str> {
        None
    }
}

/// The JavaScript reader.
struct JavaScript;

impl LanguageReader for JavaScript {
    fn read(&self, code: &str, budget: &Budget) -> Reading {
        javascript::read(code, budget)
    }

    fn parses(&self, code: &str, budget: &Budget) -> bool {
        javascript::parses(code, budget)
    }

    fn gives_input(&self, code: &str, budget: &Budget) -> bool {
        javascript::gives_input(code, budget)
    }

    fn gives_shell_a_list(&self, code: &str, budget: &Budget) -> bool {
        javascript::gives_shell_a_list(code, budget)
    }

    fn refusal(&self, code: &str) -> Option<&'static str> {
        pre_parse_scan::javascript_refusal(code)
    }
}

/// The Ruby reader.
#[cfg(feature = "ruby")]
struct Ruby;

#[cfg(feature = "ruby")]
impl LanguageReader for Ruby {
    fn read(&self, code: &str, budget: &Budget) -> Reading {
        ruby::read(code, budget)
    }

    fn parses(&self, code: &str, budget: &Budget) -> bool {
        ruby::parses(code, budget)
    }

    fn gives_input(&self, code: &str, budget: &Budget) -> bool {
        ruby::gives_input(code, budget)
    }

    fn gives_shell_a_list(&self, code: &str, budget: &Budget) -> bool {
        ruby::gives_shell_a_list(code, budget)
    }

    fn refusal(&self, code: &str) -> Option<&'static str> {
        pre_parse_scan::ruby_refusal(code)
    }
}

/// The Perl reader.
#[cfg(feature = "perl")]
struct Perl;

#[cfg(feature = "perl")]
impl LanguageReader for Perl {
    fn read(&self, code: &str, budget: &Budget) -> Reading {
        perl::read(code, budget)
    }

    fn parses(&self, code: &str, budget: &Budget) -> bool {
        perl::parses(code, budget)
    }

    fn gives_input(&self, code: &str, budget: &Budget) -> bool {
        perl::gives_input(code, budget)
    }

    fn gives_shell_a_list(&self, code: &str, budget: &Budget) -> bool {
        perl::gives_shell_a_list(code, budget)
    }

    fn refusal(&self, code: &str) -> Option<&'static str> {
        pre_parse_scan::perl_refusal(code)
    }
}

/// The reader of a language whose feature is off.
///
/// It reads nothing, parses nothing, and may give input and a list to a shell.
#[cfg(any(not(feature = "ruby"), not(feature = "perl")))]
struct Unavailable;

#[cfg(any(not(feature = "ruby"), not(feature = "perl")))]
impl LanguageReader for Unavailable {
    fn read(&self, code: &str, _budget: &Budget) -> Reading {
        let mut reading = Reading::default();
        reading.unread(code);
        reading
    }

    fn parses(&self, _code: &str, _budget: &Budget) -> bool {
        false
    }

    fn gives_input(&self, _code: &str, _budget: &Budget) -> bool {
        true
    }

    fn gives_shell_a_list(&self, _code: &str, _budget: &Budget) -> bool {
        true
    }

    fn refusal(&self, _code: &str) -> Option<&'static str> {
        None
    }
}

/// Ruby, without the `ruby` feature.
#[cfg(not(feature = "ruby"))]
use self::Unavailable as Ruby;

/// Perl, without the `perl` feature.
#[cfg(not(feature = "perl"))]
use self::Unavailable as Perl;

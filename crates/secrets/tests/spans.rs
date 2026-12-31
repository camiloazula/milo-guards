//! A span is offsets, on character boundaries, and covers exactly what was
//! found.
//!
//! Replacing every span leaves the rest of the text byte for byte as it was,
//! with multi-byte text around it. The plain texts are in
//! `tests/cases/spans.cases`.

use crate::common;

use common::{fill, pem, samples};
use milo_guards_secrets::{find, find_spans, Span};

#[test]
fn every_case() {
    common::cases::check("spans");
}

/// Returns `text` with every span replaced by `with`.
fn replaced(text: &str, spans: &[Span], with: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    for span in spans {
        out.push_str(&text[at..span.start]);
        out.push_str(with);
        at = span.end;
    }
    out.push_str(&text[at..]);
    out
}

#[test]
fn replacing_a_span_leaves_the_text_around_it_as_it_was() {
    for sample in samples() {
        for (front, back) in [
            ("", ""),
            ("é日本 ", " 😀ü"),
            ("\u{0}\u{7f}\n", "\r\n\u{200f}"),
            ("𝔘𝔫𝔦 ", " 𝔠𝔬𝔡𝔢"),
        ] {
            let text = format!("{front}{}{back}", sample.text());
            let spans = find_spans(&text);
            assert_eq!(spans.len(), 1, "{}: {text:?}", sample.reason);
            let span = spans[0];
            assert!(text.is_char_boundary(span.start), "{text:?}");
            assert!(text.is_char_boundary(span.end), "{text:?}");
            assert_eq!(&text[span.start..span.end], sample.secret, "{text:?}");
            assert_eq!(
                replaced(&text, &spans, "[hidden]"),
                format!("{front}{}[hidden]{}{back}", sample.before, sample.after),
                "{}",
                sample.reason
            );
        }
    }
}

#[test]
fn spans_are_in_order_apart_and_one_for_one_with_the_findings() {
    let text = format!(
        "é {} 日本 token=ghp_{} 😀 4111111111111111 u@acme.io 8.8.8.8 {}",
        pem("RSA PRIVATE KEY"),
        fill("FakeGitHub0", 36),
        pem("PRIVATE KEY"),
    );
    let spans = find_spans(&text);
    let assessment = find(&text);
    assert_eq!(spans.len(), assessment.findings().len());
    assert!(spans.len() >= 6, "{spans:?}");
    for (span, finding) in spans.iter().zip(assessment.findings()) {
        assert_eq!(span.rule, finding.rule);
        assert!(span.start < span.end && span.end <= text.len());
    }
    for pair in spans.windows(2) {
        assert!(pair[0].end <= pair[1].start, "{pair:?}");
    }
}

#[test]
fn a_secret_spelled_with_escapes_is_the_same_secret_and_its_span_is_the_whole_spelling() {
    let token = format!("ghp_{}", fill("FakeGitHub0", 36));
    let aws = ["AKIA", "FAKE2KEY3ID4TEST"].concat();
    for spelling in [
        token.replacen('_', "\\u005f", 1),
        token.replacen("gh", "%67%68", 1),
        token.replacen('p', "\\x70", 1),
        token.replacen('p', "&#112;", 1),
        token.replacen('p', "&#x70;", 1),
        aws.replacen('K', "\\u{4b}", 1),
        format!("{}\u{200b}{}", &token[..10], &token[10..]),
        format!("{}\u{feff}\u{ad}{}", &aws[..6], &aws[6..]),
    ] {
        let text = format!("é日 key={spelling} 😀");
        let spans = find_spans(&text);
        assert_eq!(spans.len(), 1, "{text:?}");
        let found = &text[spans[0].start..spans[0].end];
        assert_eq!(found, spelling.as_str(), "{text:?}");
        assert_eq!(replaced(&text, &spans, "[x]"), "é日 key=[x] 😀", "{text:?}");
    }
}

/// Returns `text` as the value of a string writes it.
fn in_a_string(text: &str) -> String {
    let written = text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    format!("{{\"text\":\"{written}\"}}")
}

/// Returns the text of a value that [`in_a_string`] wrote.
fn out_of_a_string(written: &str) -> String {
    let mut text = String::new();
    let mut chars = written.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => text.extend(chars.next().map(|c| match c {
                'n' => '\n',
                'r' => '\r',
                c => c,
            })),
            c => text.push(c),
        }
    }
    text
}

#[test]
fn a_text_in_a_string_of_lines_holds_the_values_it_holds_alone() {
    let values = |text: &str| -> Vec<String> {
        find_spans(text)
            .iter()
            .map(|span| text[span.start..span.end].to_string())
            .collect()
    };
    for text in [
        "let a = 1;\npassword = foo\nb2 = 13;\n",
        "fn f() {\n    let token = self.token;\n}\nv2();\n",
        "token = DEFAULT_TOKEN\nself.token = token\n",
        "password = fakePass0word1\nport = 5432\n",
        "x = 1\npass = fakePass0word1\npwd: hunter22\n",
        "password=changeme\npassword=fakePass0word1\n",
        "DB_PASSWORD=HUNTER_TWO\nX=1\n",
        "A=1\n  export DB_PASSWORD=HUNTER_TWO\n",
        "password=ab\\ncd12ef\npassword = C:\\new\\rdir9\n",
        "Server=db;Password=fakePass0word1;\nTimeout=30\n",
        "it is 5\" wide\nPASSWORD=ab\\ncd12ef\n",
        "let q = '\"';\npassword = C:\\new\\rdir9\n",
        "\"\"\"Doc.\npassword: ab\\ncd12ef\n\"\"\"\n",
        "const token = {\n  id: 1,\n  password: fakePass0word1,\n};\n",
        "token = {\r\n\r\n",
        "api_key = \"ab\npassword: hunter22\n",
        "token = \"\r\n\r\n",
        "password = 'fakePass0word1\nname = 'x'\n",
        "secret = '\r\nb = 1\r\npassword: fakePass0word1\r\nc = 'd'\r\n",
        "DB_PASSWORD='HUNTER_TWO\nX = '1'\n",
    ] {
        let once = in_a_string(text);
        let twice = in_a_string(&once);
        let alone = values(text);
        let read: Vec<String> = values(&once).iter().map(|v| out_of_a_string(v)).collect();
        assert_eq!(read, alone, "{once}");
        let read: Vec<String> = values(&twice)
            .iter()
            .map(|v| out_of_a_string(&out_of_a_string(v)))
            .collect();
        assert_eq!(read, alone, "{twice}");
    }
}

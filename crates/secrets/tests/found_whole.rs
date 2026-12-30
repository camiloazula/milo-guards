//! Every kind of key, in the dress it comes in, is found whole.
//!
//! Each byte of the secret is in a span.
//!
//! The tables hold:
//! - the keys of each provider and format;
//! - where the value of a name ends;
//! - spans that overlap and are merged into one;
//! - values that look like a stand-in but are real.
//!
//! The texts that hold no value shaped like a real key are in
//! `tests/cases/found_whole.cases`. What stays here builds such a value in
//! Rust, so that none sits in the repository.

use crate::common;

use common::{fill, nothing_wrong, p};
use milo_guards_secrets::find_spans;

#[test]
fn every_case() {
    common::cases::check("found_whole");
}

#[test]
fn a_mongodb_atlas_uri_is_found_whole() {
    // Its host is joined here, so that no Atlas connection string with a
    // password sits in the repository for a secret scanner to report.
    let host = ["cluster0", "fake", "mongodb", "net"].join(".");
    let text = format!("DATABASE_URL=mongodb+srv://fakeuser:F4kePass9@{host}/?retryWrites=true");
    let mut bad = Vec::new();
    p(&mut bad, "mongodb+srv", &text, "F4kePass9");
    nothing_wrong(&bad);
}

/// Returns a fake AWS access key id.
fn aws_id() -> String {
    format!("AKIA{}", "Q7FAKE2TESTK3YZW")
}

/// Returns a fake AWS secret access key.
fn aws_secret() -> String {
    fill("FakeSecretAccessKey9Test/+", 40)
}

/// Returns a fake GitHub token.
fn github_token() -> String {
    format!("ghp_{}", fill("FakeGitHubToken0123x", 36))
}

/// Returns a fake Anthropic key.
fn anthropic_key() -> String {
    format!("sk-ant-api03-{}", fill("FakeAnthropicKey_09-", 95))
}

/// Returns a fake JWT.
fn fake_jwt() -> String {
    format!(
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJmYWtlIn0.{}",
        fill("FakeSig_09-", 43)
    )
}

/// Returns the four body lines of a fake key.
fn key_body() -> Vec<String> {
    (0..4)
        .map(|n| fill(&format!("FakeKeyBody{n}+/"), 64))
        .collect()
}

/// Checks a private key in each PEM dress, a PGP, `PuTTY` and SSH2 key.
fn pem_keys(bad: &mut Vec<String>) {
    let body = key_body();
    // PEM
    for kind in [
        "RSA PRIVATE KEY",
        "EC PRIVATE KEY",
        "OPENSSH PRIVATE KEY",
        "ENCRYPTED PRIVATE KEY",
        "PRIVATE KEY",
        "DSA PRIVATE KEY",
    ] {
        let lf = format!(
            "-----BEGIN {kind}-----\n{}\n-----END {kind}-----",
            body.join("\n")
        );
        p(bad, &format!("pem lf {kind}"), &format!("x\n{lf}\ny"), &lf);
        let crlf = lf.replace('\n', "\r\n");
        p(
            bad,
            &format!("pem crlf {kind}"),
            &format!("x\r\n{crlf}\r\ny"),
            &crlf,
        );
    }
    let pgp = format!("-----BEGIN PGP PRIVATE KEY BLOCK-----\nVersion: GnuPG v2\nComment: Fake User <fake@example.org>\n\n{}\n=Ab3d\n-----END PGP PRIVATE KEY BLOCK-----", body.join("\n"));
    p(bad, "pgp with Comment <email>", &pgp, &pgp);
    let pgp2 = format!("-----BEGIN PGP PRIVATE KEY BLOCK-----\nVersion: GnuPG v2\n\n{}\n=Ab3d\n-----END PGP PRIVATE KEY BLOCK-----", body.join("\n"));
    p(bad, "pgp plain", &pgp2, &pgp2);
    let enc = format!("-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,0123456789ABCDEF0123456789ABCDEF\n\n{}\n-----END RSA PRIVATE KEY-----", body.join("\n"));
    p(bad, "pem legacy encrypted", &enc, &enc);
    let sa = format!("{{\"type\": \"service_account\", \"private_key\": \"-----BEGIN PRIVATE KEY-----\\n{}\\n-----END PRIVATE KEY-----\\n\", \"x\": 1}}", body.join("\\n"));
    let inner = sa
        .find("-----BEGIN")
        .zip(sa.find("-----END PRIVATE KEY-----"))
        .and_then(|(from, to)| sa.get(from..to + 25));
    match inner {
        Some(inner) => p(bad, "google SA json", &sa, inner),
        None => bad.push("google SA json: the sample holds no key".to_string()),
    }
    let py = format!("KEY = (\"-----BEGIN RSA PRIVATE KEY-----\\n\"\n       \"{}\\n\"\n       \"{}\\n\"\n       \"-----END RSA PRIVATE KEY-----\\n\")", body[0], body[1]);
    p(
        bad,
        "pem as concatenated py strings (body line 0)",
        &py,
        &body[0],
    );
    let dbl = format!("{{\"k\": \"{{\\\"private_key\\\": \\\"-----BEGIN PRIVATE KEY-----\\\\n{}\\\\n-----END PRIVATE KEY-----\\\"}}\"}}", body.join("\\\\n"));
    p(bad, "pem double-escaped json (body0)", &dbl, &body[0]);
    let putty = format!(
        "PuTTY-User-Key-File-3: ssh-ed25519\nEncryption: none\nPrivate-Lines: 1\n{}\n",
        body[0]
    );
    p(bad, "putty ppk private lines", &putty, &body[0]);
    let ssh2 = format!(
        "---- BEGIN SSH2 ENCRYPTED PRIVATE KEY ----\n{}\n---- END SSH2 ENCRYPTED PRIVATE KEY ----",
        body.join("\n")
    );
    p(bad, "ssh.com ssh2", &ssh2, &body[0]);
}

/// Checks an AWS key id and secret in each dress, and escaped.
fn aws_keys(bad: &mut Vec<String>) {
    let aws = aws_id();
    let awssec = aws_secret();
    let gh = github_token();
    // AWS
    for (l, t) in [
        ("start", format!("{aws} x")),
        ("end", format!("x {aws}")),
        ("json", format!("{{\"k\":\"{aws}\"}}")),
        ("eq", format!("K={aws}")),
        ("eq sp", format!("K = {aws}")),
        ("yaml", format!("k: {aws}")),
        ("export", format!("export AWS_ACCESS_KEY_ID={aws}")),
    ] {
        p(bad, &format!("aws id {l}"), &t, &aws);
    }
    for (l, t) in [
        (
            "aws secret named",
            format!("aws_secret_access_key = {awssec}"),
        ),
        (
            "aws secret env",
            format!("export AWS_SECRET_ACCESS_KEY={awssec}"),
        ),
        (
            "aws secret yaml",
            format!("AWS_SECRET_ACCESS_KEY: \"{awssec}\""),
        ),
        (
            "aws secret json camel",
            format!("{{\"SecretAccessKey\": \"{awssec}\"}}"),
        ),
        ("aws secret beside id csv", format!("{aws},{awssec}")),
        (
            "aws secret beside id ini",
            format!("[default]\naws_access_key_id={aws}\naws_secret_access_key={awssec}\n"),
        ),
    ] {
        p(bad, l, &t, &awssec);
    }
    // url-encoded / escapes
    let enc_aws = aws
        .chars()
        .map(|c| format!("%{:02X}", u32::from(c)))
        .collect::<Vec<_>>()
        .concat();
    p(
        bad,
        "aws fully %-encoded",
        &format!("k={enc_aws}"),
        &enc_aws,
    );
    let mixed = format!("{}%{:02x}{}", &aws[..10], aws.as_bytes()[10], &aws[11..]);
    p(bad, "aws one %-escape", &format!("k {mixed} x"), &mixed);
    let uenc = aws
        .chars()
        .map(|c| format!("\\u{:04x}", u32::from(c)))
        .collect::<Vec<_>>()
        .concat();
    p(bad, "aws \\u-encoded", &format!("\"{uenc}\""), &uenc);
    let zw = format!("{}\u{200b}{}", &gh[..10], &gh[10..]);
    p(bad, "gh zero-width", &format!("t {zw} t"), &zw);
}

/// Checks a GitHub, Anthropic and JWT token.
fn github_and_token_formats(bad: &mut Vec<String>) {
    let gh = github_token();
    let ant = anthropic_key();
    let jwt = fake_jwt();
    // github
    p(bad, "gh", &format!("token: {gh}"), &gh);
    p(
        bad,
        "gh fine-grained",
        &format!(
            "x github_pat_{}_{} y",
            fill("Fake22CharsAbcdefgh0123", 22),
            fill("Fake59Chars0123456789abcdefghij", 59)
        ),
        &format!(
            "github_pat_{}_{}",
            fill("Fake22CharsAbcdefgh0123", 22),
            fill("Fake59Chars0123456789abcdefghij", 59)
        ),
    );
    p(bad, "anthropic", &format!("ANTHROPIC_API_KEY={ant}"), &ant);
    p(bad, "jwt", &format!("Authorization: Bearer {jwt}"), &jwt);
    p(
        bad,
        "jwt in cookie",
        &format!("Cookie: session={jwt}; path=/"),
        &jwt,
    );
}

/// Checks Slack, Discord and Telegram tokens.
fn chat_tokens(bad: &mut Vec<String>) {
    // slack, discord, telegram
    let slackhook = format!(
        "https://hooks.slack.com/services/T0FAKE123/B0FAKE456/{}",
        fill("FakeHookSecret0123", 24)
    );
    p(
        bad,
        "slack webhook",
        &format!("url: {slackhook}"),
        &slackhook,
    );
    let discord_hook = format!(
        "https://discord.com/api/webhooks/123456789012345678/{}",
        fill("FakeDiscordHook_-09", 68)
    );
    p(
        bad,
        "discord webhook",
        &format!("url: {discord_hook}"),
        &fill("FakeDiscordHook_-09", 68),
    );
    let discord_tok = format!(
        "MTIzNDU2Nzg5MDEyMzQ1Njc4.GaBcDe.{}",
        fill("FakeDiscordTok_-9", 38)
    );
    p(
        bad,
        "discord bot token",
        &format!("DISCORD: {discord_tok}"),
        &discord_tok,
    );
    let tg = format!("123456789:AA{}", fill("FakeTgBotTok_-09", 33));
    p(bad, "telegram bot token", &format!("bot{tg}/getMe"), &tg);
    p(
        bad,
        "telegram bot token bare",
        &format!("TELEGRAM {tg}"),
        &tg,
    );
}

/// Checks an Azure storage key and SAS signature.
fn azure_keys(bad: &mut Vec<String>) {
    // azure
    let azk = format!("{}==", fill("FakeAzureStorageKey0123+/", 86));
    p(bad, "azure conn string", &format!("DefaultEndpointsProtocol=https;AccountName=fakeacct;AccountKey={azk};EndpointSuffix=core.windows.net"), &azk);
    let sas = format!(
        "sv=2022-11-02&ss=b&srt=sco&sp=rwdlac&se=2030-01-01T00:00:00Z&sig={}%3D",
        fill("FakeSasSig0123AbCd", 43)
    );
    p(
        bad,
        "azure SAS sig",
        &format!("https://fake.blob.core.windows.net/?{sas}"),
        &fill("FakeSasSig0123AbCd", 43),
    );
}

/// Checks basic and bearer headers, Docker and npm credentials.
fn authorization_headers(bad: &mut Vec<String>) {
    // headers
    let basic = "ZmFrZXVzZXI6ZmFrZXBhc3M5"; // fakeuser:fakepass9
    p(
        bad,
        "basic header",
        &format!("Authorization: Basic {basic}"),
        basic,
    );
    let bearer = fill("FakeOpaqueBearer9tok", 32);
    p(
        bad,
        "bearer opaque",
        &format!("Authorization: Bearer {bearer}"),
        &bearer,
    );
    p(
        bad,
        "docker auths",
        &format!("{{\"auths\": {{\"https://index.docker.io/v1/\": {{\"auth\": \"{basic}\"}}}}}}"),
        basic,
    );
    p(
        bad,
        "npmrc authToken",
        &format!(
            "//registry.npmjs.org/:_authToken={}",
            fill("F4keNpmTok3n-0123-abcd", 36)
        ),
        &fill("F4keNpmTok3n-0123-abcd", 36),
    );
}

/// Checks keys known by their prefix, and one beside multibyte text.
fn provider_prefixes(bad: &mut Vec<String>) {
    let gh = github_token();
    // provider prefixes
    for (l, key) in [
        (
            "stripe sk_live",
            format!("sk_live_{}", fill("F4keStripe0123", 24)),
        ),
        (
            "gitlab",
            format!("glpat-{}", fill("F4keGitlab_0123-xy", 20)),
        ),
        (
            "openai proj",
            format!("sk-proj-{}", fill("F4keOpenAi_0123-xy", 120)),
        ),
        (
            "openai old T3Blbk",
            format!(
                "sk-{}T3BlbkFJ{}",
                fill("F4keOpenAi0123", 20),
                fill("F4keOpenAi0123", 20)
            ),
        ),
        (
            "google key",
            format!("AIza{}", fill("F4keGoogle_0123-xy", 35)),
        ),
        (
            "age",
            format!(
                "AGE-SECRET-KEY-1{}",
                fill("QPZRY9X8GF2TVDW0S3JN54KHCE6MUA7L", 58)
            ),
        ),
    ] {
        p(bad, l, &key, &key);
    }
    // multibyte neighbours
    p(bad, "gh next to emoji", &format!("😀{gh}é\u{301}"), &gh);
    p(bad, "gh next to cjk", &format!("密钥{gh}已"), &gh);
}

#[test]
fn every_kind_of_key_in_every_dress_is_found_whole() {
    let mut bad = Vec::new();
    pem_keys(&mut bad);
    aws_keys(&mut bad);
    github_and_token_formats(&mut bad);
    chat_tokens(&mut bad);
    azure_keys(&mut bad);
    authorization_headers(&mut bad);
    provider_prefixes(&mut bad);
    nothing_wrong(&bad);
}

#[test]
fn the_body_of_a_key_is_found_whole() {
    let mut bad = Vec::new();
    p(&mut bad, "pgp comment email", &format!("-----BEGIN PGP PRIVATE KEY BLOCK-----\nVersion: GnuPG v2\nComment: Fake <fake@example.org>\n\n{}\n=Ab3d\n-----END PGP PRIVATE KEY BLOCK-----", fill("FakeKeyBody0+/", 256)), &fill("FakeKeyBody0+/", 256)[..64]);
    let b = fill("FakeKeyBody0+/", 64);
    p(
        &mut bad,
        "pem body line > 4096",
        &format!(
            "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----",
            fill("FakeKeyBody0+/", 6000)
        ),
        &fill("FakeKeyBody0+/", 6000),
    );
    p(&mut bad, "pem double escaped", &format!("{{\"k\": \"{{\\\"private_key\\\": \\\"-----BEGIN PRIVATE KEY-----\\\\n{b}\\\\n{b}\\\\n-----END PRIVATE KEY-----\\\"}}\"}}"), &b);
    nothing_wrong(&bad);
}

/// Checks that `block` is one span, from its first byte to its last.
fn one_span(bad: &mut Vec<String>, label: &str, block: &str) {
    let text = format!("x {block} y");
    let spans = find_spans(&text);
    let whole = spans.len() == 1 && text.get(spans[0].start..spans[0].end) == Some(block);
    if !whole {
        bad.push(format!("{label}: spans {spans:?} of {} bytes", text.len()));
    }
}

#[test]
fn a_key_with_carriage_returns_and_line_feeds_is_found_whole() {
    let mut bad = Vec::new();
    let body = key_body();
    // Real bytes, then as a string writes them, then a string in a string.
    for end in ["\r\n", "\\r\\n", "\\\\r\\\\n"] {
        let joined = body.join(end);
        for (label, armour) in [
            ("no armour", String::new()),
            (
                "legacy encrypted",
                format!("Proc-Type: 4,ENCRYPTED{end}DEK-Info: AES-128-CBC,0FADEBC1{end}{end}"),
            ),
            (
                "several armour lines",
                format!("Version: Fake 1{end}Comment: a (long) one{end}Charset: utf-8{end}{end}"),
            ),
        ] {
            let block = format!(
                "-----BEGIN PGP PRIVATE KEY BLOCK-----{end}{armour}{joined}{end}=Ab3d{end}-----END PGP PRIVATE KEY BLOCK-----"
            );
            one_span(&mut bad, &format!("{label} with {end:?}"), &block);
        }
        let putty = format!(
            "PuTTY-User-Key-File-3: ssh-ed25519{end}Private-Lines: 4{end}{joined}{end}Private-MAC: 00ff{end}"
        );
        for (n, line) in body.iter().enumerate() {
            p(
                &mut bad,
                &format!("putty line {n} with {end:?}"),
                &putty,
                line,
            );
        }
    }
    let continued = format!(
        "-----BEGIN RSA PRIVATE KEY-----\r\nComment: a long \\\r\n   line of armour\r\n\r\n{}\r\n-----END RSA PRIVATE KEY-----",
        body.join("\r\n")
    );
    one_span(&mut bad, "armour that continues", &continued);
    nothing_wrong(&bad);
}

#[test]
fn spans_that_overlap_are_merged_into_one_that_holds_each_secret_whole() {
    let mut bad = Vec::new();
    let aws = format!("AKIA{}", "Q7FAKE2TESTK3YZW");
    let gh = format!("ghp_{}", fill("FakeGitHubToken0123x", 36));
    let jwt = format!(
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJmYWtlIn0.{}",
        fill("FakeSig_09-", 43)
    );
    p(
        &mut bad,
        "aws inside longer password",
        &format!("password=Xy9!{aws}/tail9"),
        &format!("Xy9!{aws}/tail9"),
    );
    p(
        &mut bad,
        "gh then suffix in secret",
        &format!("secret=\"{gh}-extra-9\""),
        &format!("{gh}-extra-9"),
    );
    p(
        &mut bad,
        "chain gh + email + ip in pw",
        &format!("password=\"{gh}:me@fake.io:8.8.4.4\""),
        &format!("{gh}:me@fake.io:8.8.4.4"),
    );
    p(
        &mut bad,
        "jwt in url pw",
        &format!("https://u:{jwt}@h.fake.test/"),
        &jwt,
    );
    p(
        &mut bad,
        "two keys joined",
        &format!("token={aws}{}", &gh[..]),
        &format!("{aws}{gh}"),
    );
    p(
        &mut bad,
        "escaped key + generic",
        &format!("token=%41KIA{}/zz9", "Q7FAKE2TESTK3YZW"),
        &format!("%41KIA{}/zz9", "Q7FAKE2TESTK3YZW"),
    );
    nothing_wrong(&bad);
}

#[test]
fn a_provider_key_with_a_tail_of_low_variety_is_found_whole() {
    let mut bad = Vec::new();
    for (l, tail) in [
        ("ghp low variety tail", "ab12"),
        ("ghp 5 distinct tail", "abc12"),
        ("ghp 6 distinct tail", "abc123"),
    ] {
        let key = format!("ghp_{}{}", fill("Q7wE9rT2yU4iO6pA8sD0", 20), fill(tail, 16));
        p(&mut bad, l, &format!("x {key} y"), &key);
    }
    nothing_wrong(&bad);
}

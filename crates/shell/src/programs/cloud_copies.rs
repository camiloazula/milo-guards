//! How the cloud copy tools name a place.
//!
//! The forms are `rclone`'s `:local:` backend, the `file://` of `gsutil` and
//! `gcloud storage`, and gcloud's release track.

use crate::arg::Arg;

/// Returns how many words gcloud's release track takes.
///
/// It is one for `alpha`, `beta` or `preview` as the first operand of
/// `gcloud`, and none for any other word or program. The track stands before
/// the command group (`gcloud beta storage cp`) and changes nothing of what
/// the command does. A global option before it (`gcloud --project p alpha
/// storage`) is not an operand, so the track is still the first.
pub(crate) fn gcloud_track(key: &str, first: Option<&str>) -> usize {
    usize::from(key == "gcloud" && matches!(first, Some("alpha" | "beta" | "preview")))
}

/// Returns this machine's place that a copy tool's word names as a remote one.
///
/// The answer is that place. Two forms do this:
/// - rclone's `:local:PATH`, the `local` backend, with or without options
///   before the second colon. These may hold quoted colons
///   (`:local,copy_links:PATH`).
/// - the `file://PATH` of `gsutil` and `gcloud storage`, whose path is what
///   follows the scheme. A `localhost` host is this machine's.
///
/// It is `None` for any other word.
pub(crate) fn local_form(key: &str, arg: &Arg) -> Option<Arg> {
    let text = arg.known()?;
    let path = match key {
        "rclone" => {
            let spec = text.strip_prefix(':')?;
            let mut quote = None;
            let end = spec.char_indices().find_map(|(at, c)| match (quote, c) {
                (Some(open), c) if c == open => {
                    quote = None;
                    None
                }
                (Some(_), _) => None,
                (None, '\'' | '"') => {
                    quote = Some(c);
                    None
                }
                (None, ':') => Some(at),
                _ => None,
            })?;
            let backend = spec[..end].split(',').next().unwrap_or_default();
            backend
                .eq_ignore_ascii_case("local")
                .then(|| spec[end + 1..].to_string())?
        }
        "gsutil" | "gcloud" => {
            let path = text.get(7..).filter(|_| {
                text.get(..7)
                    .is_some_and(|s| s.eq_ignore_ascii_case("file://"))
            })?;
            path.strip_prefix("localhost")
                .filter(|rest| rest.starts_with('/'))
                .unwrap_or(path)
                .to_string()
        }
        _ => return None,
    };
    Some(Arg::Known(if path.is_empty() {
        ".".to_string()
    } else {
        path
    }))
}

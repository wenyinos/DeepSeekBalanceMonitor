//! The release page, asked whether a newer version exists.
//!
//! The program ships as .deb/.rpm/MSI packages with no update channel of its
//! own, so nothing else can tell a user that the build they are running has
//! been superseded — and a build can be separated from its fixes by a single
//! release, which is exactly how a stale install goes unnoticed for weeks. The
//! check is one request a day and it reports nothing when it fails: a check
//! nobody asked for has no business complaining about the network.

use std::io::Read;
use std::time::Duration;

use serde::Deserialize;

use crate::platforms::http_client;

/// The release page's own API, which answers with the newest published release.
const RELEASES_API: &str =
    "https://api.github.com/repos/wenyinos/DeepSeekBalanceMonitor/releases/latest";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

const MAX_RESPONSE_BYTES: u64 = 64 * 1024;

/// The newest published version, without its tag prefix.
///
/// `Ok(None)` is a release page that answered with something this build cannot
/// read as a version; `Err` is a check that could not be made at all.
pub fn latest_version(http_proxy: &str) -> Result<Option<String>, String> {
    let client = http_client(Duration::from_secs(10), http_proxy)?;
    let response = client
        .get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .header(
            "User-Agent",
            format!("{}/{}", crate::APP_NAME, crate::VERSION),
        )
        .send()
        .map_err(|error| error.to_string())?
        .error_for_status()
        .map_err(|error| error.to_string())?;

    if let Some(length) = response.content_length() {
        if length > MAX_RESPONSE_BYTES {
            return Err(format!(
                "release response is too large ({length} bytes, limit {MAX_RESPONSE_BYTES})"
            ));
        }
    }

    let mut body = String::new();
    let mut limited = response.take(MAX_RESPONSE_BYTES + 1);
    limited
        .read_to_string(&mut body)
        .map_err(|error| error.to_string())?;
    if body.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(format!(
            "release response is too large (limit {MAX_RESPONSE_BYTES} bytes)"
        ));
    }

    let release: Release = serde_json::from_str(&body).map_err(|error| error.to_string())?;
    Ok(version_of(&release.tag_name))
}

/// A tag read as a version, or nothing when it is not one.
fn version_of(tag: &str) -> Option<String> {
    let version = tag.trim().trim_start_matches('v');
    let looks_like_one = version.starts_with(|first: char| first.is_ascii_digit())
        && version.chars().any(|character| character == '.');
    looks_like_one.then(|| version.to_owned())
}

/// Whether `latest` is a later version than `current`.
///
/// Compared by SemVer precedence: numeric major/minor/patch, then a
/// pre-release sorts below the release it belongs to, and a build suffix after
/// `+` is ignored.
pub fn is_newer(latest: &str, current: &str) -> bool {
    let Some(latest) = Version::parse(latest) else {
        return false;
    };
    let Some(current) = Version::parse(current) else {
        return false;
    };
    latest.cmp(&current) == std::cmp::Ordering::Greater
}

#[derive(Debug)]
struct Version<'a> {
    numbers: [u64; 3],
    pre_release: Option<Vec<&'a str>>,
}

impl<'a> PartialEq for Version<'a> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == std::cmp::Ordering::Equal
    }
}

impl Eq for Version<'_> {}

impl<'a> Version<'a> {
    fn parse(text: &'a str) -> Option<Self> {
        let without_build = text.split_once('+').map_or(text, |(version, _)| version);
        let (core, pre_release) = without_build
            .split_once('-')
            .map_or((without_build, None), |(core, pre)| (core, Some(pre)));

        let mut numbers = [0u64; 3];
        let mut parts = core.split('.');
        for number in &mut numbers {
            let Some(part) = parts.next() else {
                break;
            };
            if part.is_empty() {
                return None;
            }
            *number = part.parse::<u64>().ok()?;
        }
        if parts.next().is_some() {
            return None;
        }

        let pre_release = pre_release.map(|pre| pre.split('.').collect::<Vec<_>>());
        Some(Self {
            numbers,
            pre_release,
        })
    }
}

impl Ord for Version<'_> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.numbers.cmp(&other.numbers).then_with(|| {
            compare_pre_release(self.pre_release.as_deref(), other.pre_release.as_deref())
        })
    }
}

impl PartialOrd for Version<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_pre_release(left: Option<&[&str]>, right: Option<&[&str]>) -> std::cmp::Ordering {
    match (left, right) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(left), Some(right)) => {
            for (left, right) in left.iter().zip(right.iter()) {
                let (left, right) = (*left, *right);
                let ordering = match (left.parse::<u64>(), right.parse::<u64>()) {
                    (Ok(left), Ok(right)) => left.cmp(&right),
                    (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                    (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                    (Err(_), Err(_)) => left.cmp(right),
                };
                if ordering != std::cmp::Ordering::Equal {
                    return ordering;
                }
            }
            left.len().cmp(&right.len())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_tag_as_a_version() {
        assert_eq!(version_of("v2.1.3"), Some("2.1.3".to_owned()));
        assert_eq!(version_of("2.1.3"), Some("2.1.3".to_owned()));
        assert_eq!(version_of(" nightly "), None);
        assert_eq!(version_of(""), None);
    }

    #[test]
    fn a_later_version_is_newer() {
        assert!(is_newer("2.1.3", "2.1.2"));
        assert!(is_newer("2.2.0", "2.1.9"));
        // Two digits are two digits: this is the comparison a string gets wrong.
        assert!(is_newer("2.1.10", "2.1.9"));
        assert!(is_newer("3", "2.9.9"));
    }

    #[test]
    fn the_same_or_an_older_version_is_not() {
        assert!(!is_newer("2.1.3", "2.1.3"));
        assert!(!is_newer("2.1.2", "2.1.3"));
        assert!(!is_newer("1.9.9", "2.0.0"));
        // A pre-release of a version is not that version.
        assert!(!is_newer("2.1.3-rc1", "2.1.3"));
        assert!(!is_newer("", "2.1.3"));
    }

    #[test]
    fn pre_release_and_build_metadata_follow_semver() {
        assert!(is_newer("2.1.3", "2.1.3-rc1"));
        assert!(is_newer("2.1.3-rc2", "2.1.3-rc1"));
        assert!(is_newer("2.1.3-rc.10", "2.1.3-rc.2"));
        assert!(is_newer("2.1.3-beta", "2.1.3-alpha"));
        assert!(!is_newer("2.1.3-rc1", "2.1.3-rc1"));
        assert!(!is_newer("2.1.3-alpha", "2.1.3-beta"));
        assert!(!is_newer("2.1.3+build.5", "2.1.3"));
        assert!(!is_newer("2.1.3", "2.1.3+build.5"));
        assert!(is_newer("2.1.4+build.1", "2.1.3+build.9"));
    }
}

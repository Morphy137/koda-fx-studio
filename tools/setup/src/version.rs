//! Comparing the installed version with the one the setup carries (`major.minor.patch`, with an
//! optional `-prerelease` that sorts before the release, as in SemVer).

use std::cmp::Ordering;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    core: [u64; 3],
    pre: Option<String>,
}

impl Version {
    /// Parses `1.2.3`, `1.2.3-beta.1` or `1.2.3+build` (build metadata is ignored). Missing
    /// minor or patch numbers count as zero.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.split_once('+').map_or(text, |(version, _)| version);
        let (core_text, pre) = match text.split_once('-') {
            Some((core, pre)) if !pre.is_empty() => (core, Some(pre.to_owned())),
            Some(_) => return None,
            None => (text, None),
        };
        let mut core = [0; 3];
        let mut parts = core_text.split('.');
        for (index, slot) in core.iter_mut().enumerate() {
            match parts.next() {
                Some(part) => *slot = part.parse().ok()?,
                None if index > 0 => break,
                None => return None,
            }
        }
        if parts.next().is_some() {
            return None;
        }
        Some(Self { core, pre })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core
            .cmp(&other.core)
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_prerelease(a, b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// SemVer rule: dot-separated identifiers, numeric ones compared as numbers and below text.
fn compare_prerelease(a: &str, b: &str) -> Ordering {
    let mut left = a.split('.');
    let mut right = b.split('.');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

/// What installing the carried version would do to the installed one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// Nothing is installed.
    Fresh,
    /// The carried version is newer.
    Upgrade,
    /// Same version: a repair.
    Same,
    /// The carried version is older.
    Downgrade,
    /// The installed version cannot be read; treated like an upgrade, which overwrites it.
    Unknown,
}

pub fn change(installed: Option<&str>, carried: &str) -> Change {
    let Some(installed) = installed else {
        return Change::Fresh;
    };
    match (Version::parse(installed), Version::parse(carried)) {
        (Some(installed), Some(carried)) => match carried.cmp(&installed) {
            Ordering::Greater => Change::Upgrade,
            Ordering::Equal => Change::Same,
            Ordering::Less => Change::Downgrade,
        },
        _ => Change::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn parses_core_prerelease_and_build() {
        assert_eq!(v("1.2.3"), v("1.2.3+abc"));
        assert_eq!(v("1"), v("1.0.0"));
        assert_eq!(v("1.4"), v("1.4.0"));
        assert!(Version::parse("").is_none());
        assert!(Version::parse("1.2.x").is_none());
        assert!(Version::parse("1.2.3.4").is_none());
        assert!(Version::parse("1.2.3-").is_none());
    }

    #[test]
    fn orders_like_semver() {
        assert!(v("0.1.0") < v("0.1.1"));
        assert!(v("0.9.9") < v("0.10.0"));
        assert!(v("1.0.0-alpha") < v("1.0.0"));
        assert!(v("1.0.0-alpha") < v("1.0.0-alpha.1"));
        assert!(v("1.0.0-alpha.2") < v("1.0.0-alpha.10"));
        assert!(v("1.0.0-1") < v("1.0.0-beta"));
        assert!(v("1.0.0-beta") < v("1.0.0-rc.1"));
    }

    #[test]
    fn classifies_the_change() {
        assert_eq!(change(None, "0.1.0"), Change::Fresh);
        assert_eq!(change(Some("0.1.0"), "0.2.0"), Change::Upgrade);
        assert_eq!(change(Some("0.1.0"), "0.1.0"), Change::Same);
        assert_eq!(change(Some("0.3.0"), "0.2.0"), Change::Downgrade);
        assert_eq!(change(Some("garbage"), "0.2.0"), Change::Unknown);
    }
}

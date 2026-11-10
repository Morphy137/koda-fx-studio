//! Selection of an endpoint by case-insensitive substring of its friendly name.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchError {
    NoMatch {
        needle: String,
        available: Vec<String>,
    },
    Ambiguous {
        needle: String,
        candidates: Vec<String>,
    },
}

impl fmt::Display for MatchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MatchError::NoMatch { needle, available } => {
                write!(formatter, "no device matches \"{needle}\"; available: ")?;
                write_quoted_list(formatter, available)
            }
            MatchError::Ambiguous { needle, candidates } => {
                write!(
                    formatter,
                    "\"{needle}\" matches several devices, be more specific: "
                )?;
                write_quoted_list(formatter, candidates)
            }
        }
    }
}

fn write_quoted_list(formatter: &mut fmt::Formatter<'_>, names: &[String]) -> fmt::Result {
    if names.is_empty() {
        return formatter.write_str("(none)");
    }
    let quoted: Vec<String> = names.iter().map(|name| format!("\"{name}\"")).collect();
    formatter.write_str(&quoted.join(", "))
}

/// Returns the index of the single name matching `needle`.
///
/// A name that equals the needle (ignoring case) wins over names that merely contain it.
pub fn select_unique(names: &[String], needle: &str) -> Result<usize, MatchError> {
    let needle_lower = needle.to_lowercase();
    let matches: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| name.to_lowercase().contains(&needle_lower))
        .map(|(index, _)| index)
        .collect();

    match matches.as_slice() {
        [] => Err(MatchError::NoMatch {
            needle: needle.to_owned(),
            available: names.to_vec(),
        }),
        [only] => Ok(*only),
        several => pick_exact_or_ambiguous(names, needle, several),
    }
}

fn pick_exact_or_ambiguous(
    names: &[String],
    needle: &str,
    matches: &[usize],
) -> Result<usize, MatchError> {
    let needle_lower = needle.to_lowercase();
    let exact: Vec<usize> = matches
        .iter()
        .copied()
        .filter(|&index| names[index].to_lowercase() == needle_lower)
        .collect();
    if let [only] = exact.as_slice() {
        return Ok(*only);
    }
    Err(MatchError::Ambiguous {
        needle: needle.to_owned(),
        candidates: matches.iter().map(|&index| names[index].clone()).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn matches_case_insensitive_substring() {
        let devices = names(&["Microphone (Fifine K688)", "Headphones (Realtek)"]);
        assert_eq!(select_unique(&devices, "fifine"), Ok(0));
        assert_eq!(select_unique(&devices, "REALTEK"), Ok(1));
    }

    #[test]
    fn reports_no_match_with_available_names() {
        let devices = names(&["A", "B"]);
        let error = select_unique(&devices, "zzz").unwrap_err();
        assert_eq!(
            error,
            MatchError::NoMatch {
                needle: "zzz".to_owned(),
                available: devices
            }
        );
        assert!(error.to_string().contains("\"A\", \"B\""));
    }

    #[test]
    fn reports_ambiguous_matches() {
        let devices = names(&[
            "CABLE Input (VB-Audio)",
            "CABLE In 16ch (VB-Audio)",
            "Other",
        ]);
        let error = select_unique(&devices, "cable").unwrap_err();
        assert!(
            matches!(error, MatchError::Ambiguous { ref candidates, .. } if candidates.len() == 2)
        );
    }

    #[test]
    fn exact_name_wins_over_partial_matches() {
        let devices = names(&["Speakers", "Speakers (USB)"]);
        assert_eq!(select_unique(&devices, "speakers"), Ok(0));
    }

    #[test]
    fn empty_device_list_gives_no_match() {
        let error = select_unique(&[], "x").unwrap_err();
        assert!(error.to_string().contains("(none)"));
    }
}

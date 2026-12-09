//! preseed — Debian preseed/answer-file model plus backend dispatch.
//!
//! Parses `debconf-set-selections` format files:
//! `owner question type value` (or `owner/question type value`),
//! `#` comments, `late_command`/`early_command` shell payloads.
#![forbid(unsafe_code)]
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, ExitStatus};

/// Locate a backend binary on PATH or in sbin dirs.
pub fn find_backend(name: &str) -> Option<String> {
    let mut cands = vec![name.to_string()];
    for d in [
        "/usr/sbin",
        "/sbin",
        "/usr/bin",
        "/usr/local/sbin",
        "/usr/local/bin",
    ] {
        cands.push(format!("{d}/{name}"));
    }
    cands.into_iter().find(|c| PathBuf::from(c).exists())
}

/// Run backend with args.
pub fn run_backend(name: &str, args: &[OsString]) -> std::io::Result<Option<ExitStatus>> {
    match find_backend(name) {
        Some(b) => Ok(Some(Command::new(b).args(args).status()?)),
        None => Ok(None),
    }
}

// ---------- preseed answer-file model ----------

/// One parsed answer line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreseedEntry {
    /// `d-i`, `tasksel`, `partman-auto`, or a package name.
    pub owner: String,
    /// Question key, e.g. `netcfg/choose_interface`.
    pub question: String,
    /// debconf type: `select`, `string`, `boolean`, `multiselect`, `text`, `password`.
    pub kind: String,
    /// Answer value (rest of line, may contain spaces).
    pub value: String,
}

/// Parse errors in a preseed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreseedError {
    /// Line has fewer than 4 fields and isn't a comment/blank.
    Malformed { line: usize, text: String },
    /// Question key contains characters outside `[a-zA-Z0-9_./-]`.
    BadQuestion { line: usize, question: String },
}

impl std::fmt::Display for PreseedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PreseedError::Malformed { line, text } => {
                write!(
                    f,
                    "line {line}: expected 'owner question type value': {text}"
                )
            }
            PreseedError::BadQuestion { line, question } => {
                write!(f, "line {line}: invalid question name '{question}'")
            }
        }
    }
}
impl std::error::Error for PreseedError {}

fn valid_question(q: &str) -> bool {
    !q.is_empty()
        && q.len() <= 256
        && q.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '/' | '.' | '-'))
}

/// Parse a preseed/answers file (debconf-set-selections format):
/// `owner question type value` — value is the remainder of the line
/// and may contain spaces. Blank lines and `#` comments are skipped.
/// Question keys may contain `/` (e.g. `netcfg/choose_interface`).
pub fn parse_preseed(text: &str) -> Result<Vec<PreseedEntry>, PreseedError> {
    let mut out = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // whitespace-skipping token scan (consecutive spaces collapse)
        fn tok<'a>(line: &'a str, pos: &mut usize) -> Option<(&'a str, usize)> {
            let bytes = line.as_bytes();
            while *pos < bytes.len() && bytes[*pos].is_ascii_whitespace() {
                *pos += 1;
            }
            let start = *pos;
            while *pos < bytes.len() && !bytes[*pos].is_ascii_whitespace() {
                *pos += 1;
            }
            (*pos > start).then_some((&line[start..*pos], *pos))
        }
        let mut pos = 0usize;
        let (owner, _o_end) = tok(line, &mut pos).ok_or(PreseedError::Malformed {
            line: line_no,
            text: line.to_string(),
        })?;
        let (question, _q_end) = tok(line, &mut pos).ok_or(PreseedError::Malformed {
            line: line_no,
            text: line.to_string(),
        })?;
        let (kind, k_end) = tok(line, &mut pos).ok_or(PreseedError::Malformed {
            line: line_no,
            text: line.to_string(),
        })?;
        let value = line[k_end..].trim();
        if !valid_question(question) {
            return Err(PreseedError::BadQuestion {
                line: line_no,
                question: question.to_string(),
            });
        }
        out.push(PreseedEntry {
            owner: owner.to_string(),
            question: question.to_string(),
            kind: kind.to_string(),
            value: value.to_string(),
        });
    }
    Ok(out)
}

/// An answer file: parsed entries plus lookup.
#[derive(Debug, Default)]
pub struct Preseed {
    entries: Vec<PreseedEntry>,
}

impl Preseed {
    pub fn parse(text: &str) -> Result<Self, PreseedError> {
        Ok(Self {
            entries: parse_preseed(text)?,
        })
    }

    pub fn entries(&self) -> &[PreseedEntry] {
        &self.entries
    }

    /// First answer for `owner`/`question`.
    pub fn get(&self, owner: &str, question: &str) -> Option<&PreseedEntry> {
        self.entries
            .iter()
            .find(|e| e.owner == owner && e.question == question)
    }

    /// All answers for an owner (e.g. every `d-i` entry).
    pub fn by_owner(&self, owner: &str) -> Vec<&PreseedEntry> {
        self.entries.iter().filter(|e| e.owner == owner).collect()
    }

    /// `preseed/early_command` and `preseed/late_command` shell payloads.
    pub fn commands(&self) -> Vec<&str> {
        ["preseed/early_command", "preseed/late_command"]
            .iter()
            .filter_map(|q| self.get("d-i", q).map(|e| e.value.as_str()))
            .collect()
    }

    /// Index answers as `owner/question` → value map (last wins).
    pub fn as_map(&self) -> BTreeMap<String, String> {
        self.entries
            .iter()
            .map(|e| (format!("{}/{}", e.owner, e.question), e.value.clone()))
            .collect()
    }

    /// Serialize back to preseed format.
    pub fn render(&self) -> String {
        let mut out = String::new();
        for e in &self.entries {
            out.push_str(&format!(
                "{} {} {} {}\n",
                e.owner, e.question, e.kind, e.value
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
# comment line
d-i debconf/priority select critical
d-i netcfg/choose_interface select auto
d-i preseed/late_command string in-target /usr/sbin/my-setup --go
tasksel tasksel/first multiselect standard, web-server
pkg mypkg/enable boolean true

";

    #[test]
    fn parse_sample() {
        let p = Preseed::parse(SAMPLE).unwrap();
        assert_eq!(p.entries().len(), 5);
        let e = p.get("d-i", "netcfg/choose_interface").unwrap();
        assert_eq!(e.kind, "select");
        assert_eq!(e.value, "auto");
        // value may contain spaces
        let late = p.get("d-i", "preseed/late_command").unwrap();
        assert!(late.value.contains("my-setup --go"));
    }

    #[test]
    fn by_owner_and_commands() {
        let p = Preseed::parse(SAMPLE).unwrap();
        assert_eq!(p.by_owner("d-i").len(), 3);
        let cmds = p.commands();
        assert_eq!(cmds.len(), 1);
        assert!(cmds[0].contains("in-target"));
    }

    #[test]
    fn malformed_rejected() {
        assert!(matches!(
            parse_preseed("d-i onlytwo"),
            Err(PreseedError::Malformed { line: 1, .. })
        ));
        assert!(matches!(
            parse_preseed("d-i bad!question select x"),
            Err(PreseedError::BadQuestion { line: 1, .. })
        ));
    }

    #[test]
    fn render_roundtrip() {
        let p = Preseed::parse(SAMPLE).unwrap();
        let text = p.render();
        let p2 = Preseed::parse(&text).unwrap();
        assert_eq!(p.entries(), p2.entries());
        assert_eq!(p.as_map().len(), 5);
    }

    #[test]
    fn dispatch_helpers_still_work() {
        // backend dispatch is additive; find_backend must not panic
        let _ = find_backend("definitely-not-a-real-binary-xyz");
    }
}

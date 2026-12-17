#![recursion_limit = "512"]
//! Parse course packages without executing course content.
//!
//! Use [parse_zip] for ZIP bytes or [parse_package] for decoded metadata.
//! Implement [FileAccess] for custom storage. Inspect [Report::failed] before
//! consuming metadata, since validation findings alone do not imply failure.
//!
//! ```
//! use elearning_parser::{Files, parse_package};
//!
//! let report = parse_package(&Files::new());
//! assert!(report.failed()); // No manifest in the package.
//! ```
use serde_json::{Value as V, json as j};
use std::collections::{BTreeMap, BTreeSet};
mod activities;
mod aicc;
mod cache;
pub use cache::{CacheStatistics, CachedFileAccess};
mod input;
mod interfaces;
mod registry;
pub use registry::{DetectorPlugin, ParserRegistry};
mod scorm;
mod validation;
mod xml;
#[cfg(not(target_arch = "wasm32"))]
pub use input::parse_path;
pub use input::{FileAccess, parse_access, parse_access_with_options, parse_zip};
use validation::*;
use xml::*;
/// Package-relative paths mapped to UTF-8 metadata.
pub type Files = BTreeMap<String, String>;
/// Summary (protocol 3) and complete result (protocol 4).
#[derive(Debug)]
pub struct Report {
    /// Compact metadata and diagnostic codes, or a failure.
    pub summary: V,
    /// Complete metadata and validation result, or a fatal error.
    pub full: V,
}
impl Report {
    /// Serialize the complete result using protocol 4 field order.
    pub fn full_json(&self) -> String {
        wire(&self.full)
    }
    /// Serialize the compact result using protocol 3 field order.
    pub fn summary_json(&self) -> String {
        wire(&self.summary)
    }
    /// Return true for fatal errors, independently of validation findings.
    pub fn failed(&self) -> bool {
        self.full.get("error").is_some()
    }
}
type Parsed = Result<Report, Failure>;
#[derive(Debug)]
struct Failure(&'static str, String, String);
fn bad() -> Failure {
    Failure("PARSE", String::new(), String::new())
}
fn unknown() -> Failure {
    Failure("DETECTION", String::new(), String::new())
}
fn missing(file: &str, prefix: &str, title: bool) -> Failure {
    Failure(
        "PARSE",
        file.into(),
        format!(
            "{prefix}_MISSING_{}",
            if title { "TITLE" } else { "LAUNCH_URL" }
        ),
    )
}
fn strv(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
fn arr(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn present(v: &V) -> bool {
    match v {
        V::Null => false,
        V::Bool(b) => *b,
        V::String(s) => !s.is_empty(),
        V::Array(a) => !a.is_empty(),
        V::Object(o) => !o.is_empty(),
        V::Number(n) => n.as_f64() != Some(0.),
    }
}
fn opt(s: &str) -> V {
    if s.is_empty() { V::Null } else { j!(s) }
}
fn obj() -> V {
    j!({})
}
fn enum_name(s: &str) -> String {
    let mut out = String::new();
    let mut lower = false;
    for c in s.chars() {
        if lower && c.is_ascii_uppercase() {
            out.push('_')
        }
        lower = c.is_ascii_lowercase();
        out.push(if c == ',' || c == ' ' {
            '_'
        } else {
            c.to_ascii_uppercase()
        })
    }
    out
}
fn marker(files: &Files) -> bool {
    files.contains_key("xAPI.js") || files.contains_key("sendStatement.js")
}
fn summary(
    kind: &str,
    file: &str,
    id: &str,
    title: &str,
    launch: &str,
    desc: &str,
    details: V,
) -> V {
    j!({
        "moduleType": kind,
        "edition": kind,
        "manifestFile": file,
        "identifier": id,
        "title": title,
        "launchUrl": launch,
        "description": opt(desc),
        "details": details,
        "version": null,
        "durationSeconds": 0,
        "xapiEnabled": true,
        "multipleLaunchableUnits": false,
        "diagnostics": [],
        "errors": [],
        "warnings": []
    })
}
fn finish(s: V, mut fields: V, issues: Vec<V>) -> Report {
    for k in ["moduleType", "manifestFile", "xapiEnabled"] {
        fields[k] = s[k].clone()
    }
    fields["moduleEditionType"] = s["edition"].clone();
    fields["sizeOnDisk"] = j!(-1);
    let validation = validation(issues);
    let mut full = j!({"valid":validation["valid"]});
    full["metadata"] = fields;
    full["validation"] = validation;
    Report { summary: s, full }
}
/// Per-parse limits and storage metadata. The default preserves protocol 4.
#[derive(Debug, Clone, Copy, Default)]
pub struct ParserOptions {
    /// Optional byte limit for SCORM, cmi5 and xAPI manifests. AICC files are exempt.
    /// With `None`, decoded files have no manifest cap. Built-in metadata reads via
    /// [parse_access_with_options] share 16 MiB across files. Custom detectors
    /// and parsers manage their own read limits.
    pub max_manifest_size: Option<usize>,
    /// For SCORM via [parse_access_with_options], request the provider's total
    /// byte count for `full.metadata.sizeOnDisk`. Decoded files ignore this flag.
    pub calculate_module_size: bool,
}

/// Identify the format without validating the course or reading external metadata.
pub fn detect_module_type(files: &Files) -> Option<&'static str> {
    if let Some(text) = files.get("imsmanifest.xml") {
        let (_, legacy, _) = scorm::header(text).ok()?;
        return Some(if legacy { "SCORM_12" } else { "SCORM_2004" });
    }
    if files.contains_key("cmi5.xml") {
        return Some("CMI5");
    }
    if aicc::has_signature(files.keys().map(String::as_str)) {
        return Some("AICC");
    }
    files.contains_key("tincan.xml").then_some("XAPI")
}

/// Parse already decoded package metadata.
pub fn parse_package(files: &Files) -> Report {
    parse_package_with_options(files, ParserOptions::default())
}
/// Parse decoded files with an optional manifest limit. Package size is unavailable.
pub fn parse_package_with_options(files: &Files, options: ParserOptions) -> Report {
    parse(files, "", options, true)
}

/// Serialize only metadata. Fatal errors retain the complete error response.
pub fn parse_only_json(files: &Files, options: ParserOptions) -> String {
    let report = parse(files, "", options, false);
    wire(report.full.get("metadata").unwrap_or(&report.full))
}

/// Serialize validation alone, retaining fatal errors.
pub fn validate_package_json(files: &Files, options: ParserOptions) -> String {
    let report = parse_package_with_options(files, options);
    if report.failed() {
        report.full_json()
    } else {
        wire(&report.full["validation"])
    }
}

fn parse(files: &Files, base: &str, options: ParserOptions, validate: bool) -> Report {
    let checked = |text: &str| {
        if options
            .max_manifest_size
            .is_some_and(|max| text.len() > max)
        {
            Err(bad())
        } else {
            Ok(())
        }
    };
    let result = if let Some(text) = files.get("imsmanifest.xml") {
        checked(text).and_then(|_| scorm::parse(files, text, validate))
    } else if let Some(text) = files.get("cmi5.xml") {
        checked(text).and_then(|_| activities::cmi(files, text))
    } else if let Some(name) = aicc::detect(files) {
        aicc::parse(files, name)
    } else if let Some(text) = files.get("tincan.xml") {
        checked(text).and_then(|_| activities::tincan(files, text))
    } else {
        Err(unknown())
    };
    result.unwrap_or_else(|e| fatal(e, base))
}
// Java sorts map keys by UTF-16 code unit and writes uppercase exponent markers.
fn wire(v: &V) -> String {
    fn write(v: &V, s: &mut String) {
        match v {
            V::Object(o) => {
                let mut keys: Vec<_> = o.keys().collect();
                keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
                s.push('{');
                for (i, k) in keys.iter().enumerate() {
                    if i > 0 {
                        s.push(',')
                    }
                    quote(k, s);
                    s.push(':');
                    write(&o[*k], s)
                }
                s.push('}')
            }
            V::Array(a) => {
                s.push('[');
                for (i, n) in a.iter().enumerate() {
                    if i > 0 {
                        s.push(',')
                    }
                    write(n, s)
                }
                s.push(']')
            }
            V::Number(n) => s.push_str(&n.to_string().replace('e', "E")),
            V::String(t) => quote(t, s),
            _ => s.push_str(&v.to_string()),
        }
    }
    fn quote(t: &str, s: &mut String) {
        let q = serde_json::to_string(t).unwrap();
        let mut chars = q.chars();
        while let Some(c) = chars.next() {
            s.push(c);
            if c == '\\'
                && let Some(n) = chars.next()
            {
                s.push(n);
                if n == 'u' {
                    s.extend(chars.by_ref().take(4).map(|x| x.to_ascii_uppercase()))
                }
            }
        }
    }
    let mut out = String::new();
    write(v, &mut out);
    out
}

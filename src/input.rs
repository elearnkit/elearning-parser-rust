use super::*;
use std::io::{self, Cursor, Read, Seek};
pub(super) const LIMIT: usize = 16 * 1024 * 1024;

/// A caller-owned package. All names use '/' and are relative to the package root.
pub trait FileAccess {
    fn root(&self) -> &str {
        ""
    }
    /// List files recursively. An empty directory selects the whole package.
    fn list_files(&self, directory: &str) -> io::Result<Vec<String>>;
    fn file_exists(&self, path: &str) -> io::Result<bool>;
    fn open(&mut self, path: &str) -> io::Result<Box<dyn Read + '_>>;
    fn full_path(&self, path: &str) -> String {
        if let Some(absolute) = path.strip_prefix('/') {
            return absolute.to_owned();
        }
        if self.root().is_empty() {
            path.into()
        } else {
            format!("{}/{path}", self.root())
        }
    }
    fn file_exists_batch(&self, paths: &[&str]) -> io::Result<BTreeMap<String, bool>> {
        paths
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|p| Ok((p.into(), self.file_exists(p)?)))
            .collect()
    }
    fn total_size(&self) -> Option<u64> {
        None
    }
    fn prefetch_common_files(&mut self) {}
    fn clear_caches(&mut self) {}
}

/// Read only selected metadata. Provider failures propagate as I/O errors.
pub fn parse_access(access: &mut (impl FileAccess + ?Sized)) -> io::Result<Report> {
    parse_access_with_options(access, ParserOptions::default())
}
pub fn parse_access_with_options(
    access: &mut (impl FileAccess + ?Sized),
    options: ParserOptions,
) -> io::Result<Report> {
    let names = access.list_files("")?;
    let mut report = inspect(names, access.root().to_owned(), options, |name, limit| {
        let mut bytes = Vec::new();
        access
            .open(name)?
            .take(limit as u64)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    })?;
    if options.calculate_module_size
        && report.summary["moduleType"]
            .as_str()
            .is_some_and(|k| k.starts_with("SCORM"))
        && let Some(size) = access.total_size()
    {
        report.full["metadata"]["sizeOnDisk"] = j!(size);
    }
    Ok(report)
}

fn inspect(
    names: Vec<String>,
    base: String,
    options: ParserOptions,
    mut read: impl FnMut(&str, usize) -> io::Result<Vec<u8>>,
) -> io::Result<Report> {
    let mut files = Files::new();
    let fail = || fatal(bad(), "");
    for name in names {
        if name.starts_with('/')
            || name.contains('\\')
            || name.split('/').any(|s| matches!(s, "" | "." | ".."))
        {
            continue;
        }
        let candidate = matches!(name.as_str(), "xAPI.js" | "sendStatement.js")
            || name.rsplit_once('.').is_some_and(|(_, e)| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "xml" | "crs" | "au" | "des" | "cst" | "ort" | "pre"
                )
            });
        if candidate && (files.len() >= 32768 || files.insert(name, String::new()).is_some()) {
            return Ok(fail());
        }
    }
    let mut left = LIMIT;
    let mut load = |path: &str| -> io::Result<Option<String>> {
        let limit = if matches!(path, "imsmanifest.xml" | "cmi5.xml" | "tincan.xml") {
            left.min(options.max_manifest_size.unwrap_or(left))
        } else {
            left
        };
        let bytes = read(path, limit + 1)?;
        if bytes.len() > limit {
            return Ok(None);
        }
        let Some(rest) = left.checked_sub(bytes.len()) else {
            return Ok(None);
        };
        left = rest;
        Ok(String::from_utf8(bytes)
            .ok()
            .map(|s| s.strip_prefix('\u{feff}').unwrap_or(&s).to_owned()))
    };
    let mut selected = BTreeSet::new();
    if files.contains_key("imsmanifest.xml") {
        let Some(text) = load("imsmanifest.xml")? else {
            return Ok(fail());
        };
        if let Some(root) = xml(&text) {
            for meta in root.descendants("metadata") {
                // Match the binding reader: last child wins, then attribute, without trimming.
                let location = meta
                    .kids
                    .iter()
                    .rev()
                    .find(|n| n.name.eq_ignore_ascii_case("location"))
                    .map(|n| n.text.as_str())
                    .or_else(|| {
                        meta.attrs
                            .iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case("location"))
                            .map(|(_, v)| v.as_str())
                    });
                if let Some(path) = location
                    && path.to_ascii_lowercase().ends_with(".xml")
                    && path != "imsmanifest.xml"
                    && files.contains_key(path)
                {
                    selected.insert(path.to_owned());
                }
            }
        }
        files.insert("imsmanifest.xml".into(), text);
    } else if files.contains_key("cmi5.xml") {
        selected.insert("cmi5.xml".into());
    } else if let Some(course) = aicc::detect(&files) {
        let stem = course[..course.len() - 4].to_lowercase();
        for path in files.keys() {
            if let Some((base, ext)) = path.to_lowercase().rsplit_once('.')
                && base == stem
                && matches!(ext, "au" | "crs" | "des" | "cst" | "pre" | "ort")
            {
                selected.insert(path.clone());
            }
        }
    } else if files.contains_key("tincan.xml") {
        selected.insert("tincan.xml".into());
    }
    for path in selected {
        let Some(text) = load(&path)? else {
            return Ok(fail());
        };
        files.insert(path, text);
    }
    Ok(parse(&files, &base, options, true))
}
fn archive(r: impl Read + Seek) -> Parsed {
    let mut z = zip::ZipArchive::new(r).map_err(|_| bad())?;
    if z.len() > 100000 {
        return Err(bad());
    }
    let mut names = z.file_names().filter(|s| !s.ends_with('/'));
    let prefix = names
        .next()
        .and_then(|s| s.split_once('/'))
        .map(|x| x.0)
        .filter(|s| !matches!(*s, "" | "." | ".."))
        .map(|s| format!("{s}/"))
        .filter(|p| names.all(|s| s.starts_with(p)))
        .unwrap_or_default();
    drop(names);
    let mut entries = BTreeMap::new();
    let mut names = Vec::new();
    for i in 0..z.len() {
        let entry = z.by_index_raw(i).map_err(|_| bad())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .strip_prefix(&prefix)
            .unwrap_or(entry.name())
            .to_owned();
        entries.insert(name.clone(), i);
        names.push(name);
    }
    inspect(
        names,
        prefix.trim_end_matches('/').into(),
        ParserOptions::default(),
        |name, limit| {
            let mut bytes = Vec::new();
            z.by_index(entries[name])?
                .take(limit as u64)
                .read_to_end(&mut bytes)?;
            Ok(bytes)
        },
    )
    .map_err(|_| bad())
}
/// Inspect an in-memory ZIP without extracting its contents.
pub fn parse_zip(data: &[u8]) -> Report {
    archive(Cursor::new(data)).unwrap_or_else(|e| fatal(e, ""))
}
/// Inspect a directory or ZIP. Filesystem errors are distinct from parse errors.
#[cfg(not(target_arch = "wasm32"))]
pub fn parse_path(path: impl AsRef<std::path::Path>) -> std::io::Result<Report> {
    use std::fs;
    let root = path.as_ref();
    if !root.is_dir() {
        return Ok(archive(fs::File::open(root)?).unwrap_or_else(|e| fatal(e, "")));
    }
    let mut dirs = vec![root.to_path_buf()];
    let mut paths = BTreeMap::new();
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let p = entry.path();
            let ty = entry.file_type()?;
            if ty.is_dir() {
                dirs.push(p);
                continue;
            }
            let name = p
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            if ty.is_file() {
                paths.insert(name, p);
            }
        }
    }
    inspect(
        paths.keys().cloned().collect(),
        root.to_string_lossy().into_owned(),
        ParserOptions::default(),
        |name, limit| {
            let mut bytes = Vec::new();
            fs::File::open(&paths[name])?
                .take(limit as u64)
                .read_to_end(&mut bytes)?;
            Ok(bytes)
        },
    )
}

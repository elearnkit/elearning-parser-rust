use super::*;
use std::io::{Cursor, Read, Seek};
const LIMIT: usize = 16 * 1024 * 1024;
fn include(name: &str) -> bool {
    matches!(name, "xAPI.js" | "sendStatement.js")
        || name.rsplit_once('.').is_some_and(|(_, ext)| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "xml" | "au" | "crs" | "des" | "cst" | "pre" | "ort"
            )
        })
}
fn add(files: &mut Files, name: &str, r: impl Read, left: &mut usize) -> Result<(), Failure> {
    if files.len() >= 32768 || files.contains_key(name) {
        return Err(bad());
    }
    let mut data = Vec::new();
    if !name.ends_with(".js") {
        r.take(*left as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| bad())?;
    }
    *left = left.checked_sub(data.len()).ok_or_else(bad)?;
    let text = match String::from_utf8(data) {
        Ok(text) => text,
        // Courses may include unrelated XML in other encodings. Keep the entry
        // present so an actual LOM reference still fails XML parsing.
        Err(_)
            if name
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("xml"))
                && !matches!(name, "imsmanifest.xml" | "cmi5.xml" | "tincan.xml") =>
        {
            String::new()
        }
        Err(_) => return Err(bad()),
    };
    files.insert(
        name.into(),
        text.strip_prefix('\u{feff}').unwrap_or(&text).into(),
    );
    Ok(())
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
    let mut f = Files::new();
    let mut left = LIMIT;
    for i in 0..z.len() {
        let path = z.by_index_raw(i).map_err(|_| bad())?.name().to_owned();
        let name = path.strip_prefix(&prefix).unwrap_or(&path);
        if include(name) {
            let entry = z.by_index(i).map_err(|_| bad())?;
            add(&mut f, name, entry, &mut left)?
        }
    }
    Ok(parse(&f, prefix.trim_end_matches('/')))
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
    let mut f = Files::new();
    let mut left = LIMIT;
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
            if ty.is_file()
                && include(&name)
                && let Err(e) = add(&mut f, &name, fs::File::open(p)?, &mut left)
            {
                return Ok(fatal(e, ""));
            }
        }
    }
    Ok(parse(&f, &root.to_string_lossy()))
}

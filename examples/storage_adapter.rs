use elearning_parser::{
    CachedFileAccess, FileAccess, ParserOptions, ParserRegistry, parse_access_with_options,
};
use std::{
    collections::BTreeMap,
    io::{self, Cursor, Read},
};

struct Storage {
    root: String,
    files: BTreeMap<String, Vec<u8>>,
    fail: Option<String>,
    reads: Vec<String>,
}

impl FileAccess for Storage {
    fn root(&self) -> &str {
        &self.root
    }
    fn list_files(&self, dir: &str) -> io::Result<Vec<String>> {
        Ok(self
            .files
            .keys()
            .filter(|k| dir.is_empty() || k.starts_with(&format!("{dir}/")))
            .cloned()
            .collect())
    }
    fn file_exists(&self, path: &str) -> io::Result<bool> {
        Ok(self.files.contains_key(path))
    }
    fn total_size(&self) -> Option<u64> {
        Some(self.files.values().map(|data| data.len() as u64).sum())
    }
    fn open(&mut self, path: &str) -> io::Result<Box<dyn Read + '_>> {
        self.reads.push(path.into());
        if self.fail.as_deref() == Some(path) {
            return Err(io::Error::other("storage unavailable"));
        }
        Ok(Box::new(Cursor::new(&self.files[path])))
    }
}

fn main() -> io::Result<()> {
    for line in io::stdin().lines() {
        let (root, files, fail, config) =
            serde_json::from_str::<(_, _, _, serde_json::Value)>(&line?)?;
        let options = ParserOptions {
            max_manifest_size: config["maxManifestSize"].as_u64().map(|n| n as usize),
            calculate_module_size: config["calculateModuleSize"].as_bool().unwrap_or(false),
        };
        let mut storage = Storage {
            root,
            files,
            fail,
            reads: vec![],
        };
        let wire = if config["cache"] == true {
            let mut cache = CachedFileAccess::new(&mut storage);
            let first = parse_access_with_options(&mut cache, options)?.full_json();
            let misses = cache.statistics().misses;
            assert_eq!(
                parse_access_with_options(&mut cache, options)?.full_json(),
                first
            );
            assert_eq!(cache.statistics().misses, misses);
            if config["clear"] == true {
                cache.clear_caches();
                assert_eq!(
                    parse_access_with_options(&mut cache, options)?.full_json(),
                    first
                );
            }
            Some(first)
        } else if config["registry"] == true {
            Some(ParserRegistry::default().parse_json(&mut storage, options)?)
        } else {
            parse_access_with_options(&mut storage, options)
                .ok()
                .map(|r| r.full_json())
        };
        println!("{}", serde_json::to_string(&(wire, storage.reads))?);
    }
    Ok(())
}

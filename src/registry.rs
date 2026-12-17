//! Instance-local format detection and parser registration.
use crate::{FileAccess, ParserOptions, input::LIMIT, parse_access_with_options, scorm};
use std::{
    cell::OnceCell,
    collections::BTreeMap,
    io::{self, Cursor, Read},
    sync::Arc,
};

type Detector = dyn Fn(&mut dyn FileAccess) -> io::Result<Option<String>> + Send + Sync;
type Parser = dyn Fn(&mut dyn FileAccess, ParserOptions) -> io::Result<String> + Send + Sync;

#[derive(Clone)]
/// Registration handle for one format detector.
pub struct DetectorPlugin {
    /// Display name of this detector.
    pub name: String,
    /// Higher priorities run first. Ties preserve registration order.
    pub priority: i32,
    detect: Option<Arc<Detector>>,
    token: Arc<()>,
}

/// Format detectors and parsers scoped to one registry. Use Default for built-ins.
pub struct ParserRegistry {
    plugins: Vec<DetectorPlugin>,
    parsers: BTreeMap<String, Option<Box<Parser>>>,
}

fn detection_error(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

impl Default for ParserRegistry {
    fn default() -> Self {
        let mut registry = Self {
            plugins: vec![DetectorPlugin {
                name: "SCORM".into(),
                priority: 100,
                detect: None,
                token: Arc::new(()),
            }],
            parsers: ["SCORM_12", "SCORM_2004", "CMI5", "AICC", "XAPI"]
                .into_iter()
                .map(|s| (s.into(), None))
                .collect(),
        };
        registry.register_detector("cmi5", 90, |access| {
            Ok(access
                .list_files("")?
                .iter()
                .any(|p| p == "cmi5.xml")
                .then(|| "CMI5".into()))
        });
        registry.register_detector("AICC", 80, |access| {
            let paths = access.list_files("")?;
            Ok(crate::aicc::has_signature(paths.iter().map(String::as_str)).then(|| "AICC".into()))
        });
        registry.register_detector("Tin Can", 40, |access| {
            Ok(access
                .list_files("")?
                .iter()
                .any(|p| p == "tincan.xml")
                .then(|| "XAPI".into()))
        });
        registry
    }
}

impl ParserRegistry {
    /// List detectors in execution order, highest priority first.
    pub fn plugins(&self) -> &[DetectorPlugin] {
        &self.plugins
    }

    /// Register a detector and return its handle for later removal.
    pub fn register_detector(
        &mut self,
        name: &str,
        priority: i32,
        detect: impl Fn(&mut dyn FileAccess) -> io::Result<Option<String>> + Send + Sync + 'static,
    ) -> DetectorPlugin {
        let plugin = DetectorPlugin {
            name: name.into(),
            priority,
            detect: Some(Arc::new(detect)),
            token: Arc::new(()),
        };
        self.plugins.push(plugin.clone());
        self.plugins.sort_by_key(|p| std::cmp::Reverse(p.priority));
        plugin
    }

    /// Remove a detector by handle and report whether it was registered.
    pub fn unregister_detector(&mut self, plugin: &DetectorPlugin) -> bool {
        let Some(i) = self
            .plugins
            .iter()
            .position(|p| Arc::ptr_eq(&p.token, &plugin.token))
        else {
            return false;
        };
        self.plugins.remove(i);
        true
    }

    /// Set or replace the parser for a detected format.
    pub fn register_parser(
        &mut self,
        kind: &str,
        parser: impl Fn(&mut dyn FileAccess, ParserOptions) -> io::Result<String>
        + Send
        + Sync
        + 'static,
    ) {
        self.parsers.insert(kind.into(), Some(Box::new(parser)));
    }

    /// Remove the parser for a format and report whether it was registered.
    pub fn unregister_parser(&mut self, kind: &str) -> bool {
        self.parsers.remove(kind).is_some()
    }

    fn select(&self, pkg: &mut Package<'_>, options: ParserOptions) -> io::Result<String> {
        for plugin in &self.plugins {
            let kind = match &plugin.detect {
                Some(detect) => detect(pkg)?,
                None => pkg.scorm(options)?,
            };
            if let Some(kind) = kind {
                return Ok(kind);
            }
        }
        Err(detection_error("No detector matched the package"))
    }

    /// Return the first matching format or fail if no detector matches.
    pub fn detect(
        &self,
        access: &mut dyn FileAccess,
        options: ParserOptions,
    ) -> io::Result<String> {
        self.select(&mut Package::new(access), options)
    }

    /// Detect the format and invoke its registered JSON parser.
    pub fn parse_json(
        &self,
        access: &mut dyn FileAccess,
        options: ParserOptions,
    ) -> io::Result<String> {
        let mut pkg = Package::new(access);
        let kind = self.select(&mut pkg, options)?;
        match self.parsers.get(&kind) {
            None => Err(detection_error(&format!("No parser registered for {kind}"))),
            Some(Some(parser)) => parser(pkg.source, options),
            Some(None) => {
                if kind.starts_with("SCORM_") && pkg.scorm(options)?.as_ref() != Some(&kind) {
                    return Err(detection_error(
                        "Selected SCORM type conflicts with manifest",
                    ));
                }
                pkg.selected = Some(kind);
                Ok(parse_access_with_options(&mut pkg, options)?.full_json())
            }
        }
    }
}

struct Package<'a> {
    source: &'a mut dyn FileAccess,
    names: OnceCell<Vec<String>>,
    manifest: Option<Vec<u8>>,
    edition: Option<String>,
    selected: Option<String>,
}

impl<'a> Package<'a> {
    fn new(source: &'a mut dyn FileAccess) -> Self {
        Self {
            source,
            names: OnceCell::new(),
            manifest: None,
            edition: None,
            selected: None,
        }
    }

    fn scorm(&mut self, options: ParserOptions) -> io::Result<Option<String>> {
        if self.edition.is_some() {
            return Ok(self.edition.clone());
        }
        if !self.list_files("")?.iter().any(|p| p == "imsmanifest.xml") {
            return Ok(None);
        }
        let limit = options.max_manifest_size.unwrap_or(LIMIT).min(LIMIT);
        let mut data = Vec::new();
        self.source
            .open("imsmanifest.xml")?
            .take(limit as u64 + 1)
            .read_to_end(&mut data)?;
        if data.len() > limit {
            return Err(detection_error("Manifest exceeds the configured limit"));
        }
        let text = std::str::from_utf8(&data).map_err(|_| detection_error("Invalid UTF-8"))?;
        let (_, legacy, _) = scorm::header(text.trim_start_matches('\u{feff}'))
            .map_err(|_| detection_error("Unrecognized SCORM manifest"))?;
        self.manifest = Some(data);
        self.edition = Some(if legacy { "SCORM_12" } else { "SCORM_2004" }.into());
        Ok(self.edition.clone())
    }
}

impl FileAccess for Package<'_> {
    fn root(&self) -> &str {
        self.source.root()
    }
    fn file_exists(&self, path: &str) -> io::Result<bool> {
        self.source.file_exists(path)
    }
    fn total_size(&self) -> Option<u64> {
        self.source.total_size()
    }
    fn open(&mut self, path: &str) -> io::Result<Box<dyn Read + '_>> {
        if path == "imsmanifest.xml"
            && let Some(data) = &self.manifest
        {
            return Ok(Box::new(Cursor::new(data)));
        }
        self.source.open(path)
    }
    fn list_files(&self, dir: &str) -> io::Result<Vec<String>> {
        if !dir.is_empty() {
            return self.source.list_files(dir);
        }
        if self.names.get().is_none() {
            let _ = self.names.set(self.source.list_files("")?);
        }
        let mut names = self.names.get().unwrap().clone();
        names.retain(|name| match self.selected.as_deref() {
            Some("AICC") => !name.to_ascii_lowercase().ends_with(".xml"),
            Some("CMI5") => matches!(name.as_str(), "cmi5.xml" | "xAPI.js" | "sendStatement.js"),
            Some("XAPI") => matches!(name.as_str(), "tincan.xml" | "xAPI.js" | "sendStatement.js"),
            _ => true,
        });
        Ok(names)
    }
}

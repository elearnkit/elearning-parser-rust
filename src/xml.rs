use super::*;
use regex::Regex;
use std::sync::LazyLock;
pub struct Node {
    pub name: String,
    pub ns: String,
    pub attrs: Files,
    pub kids: Vec<Node>,
    pub text: String,
    pub second: bool,
    pub scorm2004: bool,
}
impl Node {
    pub fn a(&self, k: &str) -> &str {
        self.attrs.get(k).map(String::as_str).unwrap_or("")
    }
    pub fn child(&self, k: &str) -> Option<&Self> {
        self.kids.iter().find(|x| x.name == k)
    }
    pub fn path(&self, p: &str) -> Option<&Self> {
        p.split('/').try_fold(self, |n, k| n.child(k))
    }
    pub fn val(&self, p: &str) -> &str {
        self.path(p).map_or("", |x| x.text.trim())
    }
    pub fn all(&self, k: &str) -> Vec<&Self> {
        self.kids.iter().filter(|x| x.name == k).collect()
    }
    pub fn descendants(&self, k: &str) -> Vec<&Self> {
        fn visit<'a>(n: &'a Node, k: &str, v: &mut Vec<&'a Node>) {
            for c in &n.kids {
                if c.name == k {
                    v.push(c)
                }
                visit(c, k, v)
            }
        }
        let mut v = vec![];
        visit(self, k, &mut v);
        v
    }
}
static ELEMENTS: LazyLock<BTreeMap<String, Files>> =
    LazyLock::new(|| serde_json::from_str(include_str!("elements.json")).unwrap());

// A different spelling restarts an XML collection. Tin Can activities accumulate.
fn bind_names(node: &mut Node) {
    let Some(names) = ELEMENTS.get(&node.name) else {
        return;
    };
    let mut last: BTreeMap<&str, Option<String>> = BTreeMap::new();
    node.kids.reverse();
    node.kids.retain_mut(|child| {
        if let Some(name) = names.get(&child.name.to_ascii_lowercase()) {
            if node.name != "activities" {
                let raw = last.entry(name).or_insert_with(|| Some(child.name.clone()));
                if raw.as_ref() != Some(&child.name) {
                    *raw = None;
                    return false;
                }
            }
            child.name.clone_from(name);
            bind_names(child)
        }
        true
    });
    node.kids.reverse()
}
pub fn xml(s: &str) -> Option<Node> {
    let doc = roxmltree::Document::parse_with_options(
        s,
        roxmltree::ParsingOptions {
            nodes_limit: 200000,
            ..Default::default()
        },
    )
    .ok()?;
    fn build(n: roxmltree::Node, depth: usize, ns: Option<&str>) -> Option<Node> {
        if depth > 100 {
            return None;
        }
        let uri = n.tag_name().namespace().unwrap_or("");
        let mut name = n.tag_name().name().to_owned();
        if name == "objectives" && uri.contains("/adlseq") {
            name = "adlObjectives".into()
        }
        // Java omits foreign cmi5 children, including arbitrary course extensions.
        if ns.is_some_and(|v| v != uri) {
            name.insert(0, '!')
        }
        Some(Node {
            name,
            ns: uri.into(),
            scorm2004: depth == 0
                && n.namespaces()
                    .any(|x| x.uri().ends_with("adlcp_v1p3") || x.uri().ends_with("adlcp_v1p2")),
            second: depth == 0
                && n.namespaces()
                    .any(|x| x.uri() == "http://www.adlnet.org/xsd/adlcp_v1p2"),
            attrs: n
                .attributes()
                .filter(|a| ns.is_none() || a.namespace().is_none() || a.namespace() == ns)
                .map(|a| (a.name().to_owned(), a.value().to_owned()))
                .collect(),
            text: n
                .children()
                .filter(|c| c.is_text())
                .filter_map(|c| c.text())
                .collect(),
            kids: n
                .children()
                .filter(|x| x.is_element())
                .map(|x| build(x, depth + 1, ns))
                .collect::<Option<_>>()?,
        })
    }
    let root = doc.root_element();
    let mut tree = build(
        root,
        0,
        (root
            .tag_name()
            .name()
            .eq_ignore_ascii_case("courseStructure"))
        .then_some(root.tag_name().namespace().unwrap_or("")),
    )?;
    if let Some(name) = ELEMENTS[""].get(&tree.name.to_ascii_lowercase()) {
        tree.name.clone_from(name);
        bind_names(&mut tree);
    }
    Some(tree)
}
pub fn external(s: &str) -> Option<Node> {
    xml(s).or_else(|| {
        let mut fixed = String::new();
        let mut rest = s;
        while let Some(i) = rest.find(['<', '&']) {
            fixed.push_str(&rest[..i]);
            rest = &rest[i..];
            if let Some((_, end)) = [("<![CDATA[", "]]>"), ("<!--", "-->"), ("<?", "?>")]
                .into_iter()
                .find(|(start, _)| rest.starts_with(start))
            {
                let split = rest.find(end)? + end.len();
                fixed.push_str(&rest[..split]);
                rest = &rest[split..];
                continue;
            }
            let ch = rest.as_bytes()[0];
            rest = &rest[1..];
            if ch == b'<' {
                fixed.push('<')
            } else if ["lt;", "gt;", "amp;", "quot;", "apos;", "#"]
                .iter()
                .any(|p| rest.starts_with(p))
            {
                fixed.push('&')
            } else {
                fixed.push_str("&amp;")
            }
        }
        fixed.push_str(rest);
        xml(&fixed)
    })
}
pub fn number(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|x| x.is_finite())
}
pub fn num(s: &str) -> V {
    serde_json::from_str(s).unwrap_or(V::Null)
}
// SCORM limit conditions use only the time component of an ISO period.
pub fn limit_seconds(s: &str) -> f64 {
    static PERIOD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^P(?:\d+Y)?(?:\d+M)?(?:\d+W)?(?:\d+D)?T").unwrap());
    if s.starts_with('P') && !s.contains('T') {
        return 0.;
    }
    seconds(&PERIOD.replace(s, "PT"))
}

pub fn seconds(s: &str) -> f64 {
    static TIME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^P(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:(\d+(?:\.\d+)?)S)?)?$").unwrap()
    });
    if s.contains(':') {
        return s
            .split(':')
            .fold(0., |x, v| x * 60. + number(v).unwrap_or(0.));
    }
    let Some(c) = TIME.captures(s) else { return 0. };
    [86400., 3600., 60., 1.]
        .iter()
        .enumerate()
        .map(|(i, m)| m * c.get(i + 1).and_then(|v| number(v.as_str())).unwrap_or(0.))
        .sum()
}
// Keep decimal precision and scale without converting the significand to a float.
fn parts(raw: &str) -> Result<(bool, String, i32), Failure> {
    let text = raw.trim();
    let negative = text.starts_with('-');
    let value = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (m, e) = value.split_once(['e', 'E']).unwrap_or((value, "0"));
    let (a, b) = m.split_once('.').unwrap_or((m, ""));
    let digits = format!("{a}{b}");
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return Err(bad());
    }
    let scale = (b.len() as i64)
        .checked_sub(e.parse::<i64>().map_err(|_| bad())?)
        .and_then(|x| i32::try_from(x).ok())
        .ok_or_else(bad)?;
    let d = digits.trim_start_matches('0');
    Ok((
        negative && !d.is_empty(),
        if d.is_empty() { "0".into() } else { d.into() },
        scale,
    ))
}
pub fn decimal(raw: &str, unit: bool) -> Result<String, Failure> {
    let (neg, d, scale) = parts(raw)?;
    let sign = if neg { "-" } else { "" };
    let exp = d.len() as i64 - 1 - i64::from(scale);
    if unit && d != "0" && (exp > 0 || exp == 0 && d.trim_end_matches('0') != "1") {
        return Err(bad());
    }
    let mut value = d;
    if scale < 0 || exp < -6 {
        if value.len() > 1 {
            value.insert(1, '.')
        }
        value.push_str(&format!("E{exp:+}"))
    } else if scale > 0 {
        let n = scale as usize;
        if n >= value.len() {
            value = format!("0.{}{}", "0".repeat(n - value.len()), value)
        } else {
            value.insert(value.len() - n, '.')
        }
    }
    Ok(format!("{sign}{value}"))
}
fn measure(raw: &str) -> Result<String, Failure> {
    decimal(raw, true)?;
    let (neg, d, s) = parts(raw)?;
    if d == "0" {
        return Ok("0.0000".into());
    }
    let offset = d.len() as i64 - i64::from(s) + 4;
    let mut n = 0;
    for k in 0..offset.max(0) {
        n = 10 * n + u32::from(d.as_bytes().get(k as usize).copied().unwrap_or(b'0') - b'0')
    }
    if offset >= 0
        && d.as_bytes()
            .get(offset as usize)
            .is_some_and(|&c| c >= b'5')
    {
        n += 1
    }
    Ok(format!(
        "{}{}.{:04}",
        if neg && n != 0 { "-" } else { "" },
        n / 10000,
        n % 10000
    ))
}
fn threshold(n: &Node, fourth: bool) -> Result<V, Failure> {
    let simple = !n.text.trim().is_empty()
        && !["minProgressMeasure", "progressWeight", "completedByMeasure"]
            .iter()
            .any(|k| n.attrs.contains_key(*k));
    let min = n.attrs.get("minProgressMeasure").map_or(
        if simple || !fourth {
            n.text.trim()
        } else {
            "1"
        },
        String::as_str,
    );
    let weight = decimal(
        n.attrs.get("progressWeight").map_or("1", String::as_str),
        true,
    )?;
    if weight.starts_with('-') {
        return Err(bad());
    }
    Ok(j!({
        "completedByMeasure": n.attrs.get("completedByMeasure").map_or(simple,|s| matches!(s.trim(),"true"|"1")),
        "minProgressMeasure": measure(if min.is_empty(){"1"}else{min})?,
        "progressWeight": weight
    }))
}
pub fn context(n: &Node, summary: bool) -> V {
    let mut out = obj();
    for c in &n.kids {
        let v = if c.kids.is_empty() {
            if summary {
                j!(c.text.trim())
            } else {
                j!(c.text)
            }
        } else {
            context(c, summary)
        };
        let slot = &mut out[&c.name];
        if summary || slot.is_null() {
            *slot = v
        } else if let Some(a) = slot.as_array_mut() {
            a.push(v)
        } else {
            *slot = j!([slot, v])
        }
    }
    out
}
fn lines(s: &str) -> String {
    s.trim()
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
}
static MODELS: LazyLock<V> =
    LazyLock::new(|| serde_json::from_str(include_str!("bindings.json")).unwrap());
pub struct Reader<'a> {
    pub files: &'a Files,
    pub locations: Option<&'a mut BTreeSet<String>>,
    pub fourth: bool,
    pub budget: usize,
}
impl<'a> Reader<'a> {
    pub fn new(files: &'a Files) -> Self {
        Self {
            files,
            fourth: false,
            budget: 1_000_000,
            locations: None,
        }
    }
    pub fn read(&mut self, n: &Node, kind: &str) -> Result<V, Failure> {
        match kind {
            "threshold" => {
                let mut value = threshold(n, self.fourth)?;
                if self.fourth {
                    value["authoredText"] = j!((!n.text.trim().is_empty()).then_some(&n.text));
                    value["authoredCompletedByMeasure"] = j!(n
                        .attrs
                        .get("completedByMeasure")
                        .map(|s| matches!(s.trim(), "true" | "1")));
                    value["authoredMinProgressMeasure"] = j!(n.attrs.get("minProgressMeasure"));
                    value["authoredProgressWeight"] = j!(n.attrs.get("progressWeight"));
                }
                return Ok(value);
            }
            "context" => return Ok(context(n, false)),
            "text" => return Ok(j!(n.text)),
            "single" | "langStrings" | "descriptions" => {
                let mut values = vec![];
                for c in &n.kids {
                    if kind != "single"
                        && !matches!(c.name.to_lowercase().as_str(), "string" | "langstring")
                    {
                        continue;
                    }
                    let v = if kind == "descriptions" {
                        c.text.trim().to_owned()
                    } else {
                        lines(&c.text)
                    };
                    values.push(j!({
                        "language": c.attrs.get("language").or_else(||c.attrs.get("lang")),
                        "value": if kind=="single"||!c.attrs.is_empty(){opt(&v)}else{j!(v)}
                    }));
                }
                return Ok(if kind == "single" {
                    j!({"langString":values.first()})
                } else {
                    j!({"langStrings":if values.is_empty(){V::Null}else{j!(values)}})
                });
            }
            "vocab" => return Ok(opt(n.kids.first().unwrap_or(n).text.as_str())),
            "vocabulary" if n.path("value/langstring").is_some() => {
                return Ok(j!({"source":"","value":if n.name=="role"{"unknown"}else{"UNKNOWN"}}));
            }
            _ => (),
        }
        let model = MODELS[kind].as_object().ok_or_else(bad)?;
        let mut out = obj();
        for (key, binding) in model {
            let name = strv(&binding[0]);
            let field = if matches!(kind, "educational" | "rights") && key == "descriptions" {
                "descriptions"
            } else {
                strv(&binding[1])
            };
            let field = match field.strip_prefix("fourth:") {
                Some(_) if !self.fourth => continue,
                Some(inner) => inner,
                None => field,
            };
            self.budget = self.budget.checked_sub(1).ok_or_else(bad)?;
            let name = match name.to_lowercase().as_str() {
                "metadataschema" if n.child("metadatascheme").is_some() => "metadatascheme",
                "duration" if kind == "time" && n.child("datetime").is_some() => "datetime",
                "appearance" if n.child("appearence").is_some() => "appearence",
                _ => name,
            };
            let matches: Vec<_> = if matches!(
                kind,
                "objectives" | "objective" | "organizations12" | "organizations2004"
            ) && name != "default"
            {
                // Objective members require exact case. Organization groups are already bound.
                n.all(name)
            } else {
                n.kids
                    .iter()
                    .filter(|c| c.name.eq_ignore_ascii_case(name))
                    .collect()
            };
            let attr = n
                .attrs
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str());
            let raw = if name == "#" {
                (!n.text.is_empty()).then_some(n.text.as_str())
            } else {
                matches.last().map(|c| c.text.as_str()).or(attr)
            };
            let mut v = binding[2].clone();
            if let Some(ty) = field.strip_prefix('*') {
                if !matches.is_empty() {
                    v = V::Array(
                        matches
                            .iter()
                            .map(|c| self.read(c, ty))
                            .collect::<Result<_, _>>()?,
                    )
                }
            } else if field == "decimal" {
                for s in attr
                    .into_iter()
                    .chain(matches.iter().map(|x| x.text.as_str()))
                {
                    v = if s.trim().is_empty() {
                        V::Null
                    } else {
                        num(&decimal(s, false)?)
                    }
                }
            } else if let Some(s) = raw {
                match field {
                    "text" => v = j!(s),
                    "bool" => {
                        v = j!(matches!(
                            s.trim().to_ascii_lowercase().as_str(),
                            "true" | "1"
                        ))
                    }
                    "float" => {
                        if let Some(f) = number(s) {
                            v = j!(f)
                        }
                    }
                    "int" => {
                        if let Ok(i) = s.trim().parse::<i64>() {
                            v = j!(i)
                        }
                    }
                    "duration" => {
                        let f = if kind == "limits" {
                            limit_seconds(s)
                        } else {
                            seconds(s)
                        };
                        v = if f == 0. {
                            j!(0.0)
                        } else {
                            num(&format!("{f:.9}"))
                        }
                    }
                    _ => {
                        if let Some(child) = matches.last() {
                            v = self.read(child, field)?
                        }
                    }
                }
            }
            if field == "duration" && v.is_null() && kind == "time" {
                v = j!(0.0)
            }
            if let Some(s) = v.as_str() {
                v = match key.as_str() {
                    "measureThreshold" => j!(measure(s).ok()),
                    "minimumPercent" => j!(decimal(s, false).ok()),
                    "targetObjectiveID" if self.fourth => {
                        static SPACE: LazyLock<Regex> =
                            LazyLock::new(|| Regex::new("(?i)%(20|09|0a|0d)").unwrap());
                        j!(SPACE
                            .replace_all(s, " ")
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" "))
                    }
                    "targetObjectiveID" => j!(percent_encoding::percent_decode_str(s)
                        .decode_utf8_lossy()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")),
                    "objectiveID" => j!(s.trim()),
                    "identifier" | "identifierref" | "default" if kind.ends_with("2004") => {
                        j!(s.trim())
                    }
                    "value" if kind == "localized" && n.name == "langstring" => j!(lines(s)),
                    _ => v,
                }
            }
            out[key] = v;
        }
        if matches!(kind, "metadata" | "componentMetadata") {
            let loc = strv(&out["location"]);
            if loc.to_lowercase().ends_with(".xml")
                && let Some(locations) = &mut self.locations
            {
                locations.insert(loc.to_owned());
            } else if loc.to_lowercase().ends_with(".xml")
                && let Some(s) = self.files.get(loc)
            {
                self.budget = self.budget.checked_sub(s.len() / 16).ok_or_else(bad)?;
                let lom = external(s).ok_or_else(bad)?;
                out["lom"] = self.read(&lom, "lom")?;
            }
        }
        if kind == "meta"
            && let Some(values) = out["contribute"].as_array_mut()
        {
            for c in values {
                if let Some(o) = c.as_object_mut() {
                    o.remove("centities");
                }
            }
        }
        Ok(out)
    }
}
pub fn walk<'a>(v: &'a V, key: &str) -> Vec<&'a V> {
    let mut out = vec![];
    for c in arr(v) {
        out.push(c);
        out.extend(walk(&c[key], key))
    }
    out
}

#[test]
fn rollup_budget_counts_only_enabled_bindings() {
    let files = Files::new();
    let node = xml("<rollupRule/>").unwrap();
    let mut reader = Reader::new(&files);
    reader.budget = 5;
    assert!(reader.read(&node, "rollup").is_ok());
    assert_eq!(reader.budget, 0);
}

#[test]
fn rollup_preserves_percent_scale_without_authored_fields() {
    let files = Files::new();
    let node = xml(r#"<rollupRule minimumPercent="-0.000"/>"#).unwrap();
    let rule = Reader::new(&files).read(&node, "rollup").unwrap();
    assert_eq!(rule["minimumPercent"], "0.000");
    assert!(rule.get("authoredMinimumPercent").is_none());
}

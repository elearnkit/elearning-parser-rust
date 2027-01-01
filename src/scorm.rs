use super::*;
const FILE: &str = "imsmanifest.xml";

fn is_fourth(legacy: bool, version: &str) -> bool {
    !legacy && !version.starts_with("1.2") && version.contains("4th")
}

/// Collect only paths consulted by the actual edition-specific bindings.
/// An empty source lets the reader visit metadata without loading its LOM.
pub(super) fn external_paths(text: &str) -> BTreeSet<String> {
    let mut locations = BTreeSet::new();
    if let Ok((root, legacy, version)) = header(text) {
        let empty = Files::new();
        let mut reader = Reader::new(&empty);
        reader.fourth = is_fourth(legacy, &version);
        reader.locations = Some(&mut locations);
        // The normal parse reports binding failures, including partial manifests.
        let _ = manifest(&mut reader, &root, legacy);
    }
    locations
}

fn manifest(reader: &mut Reader, root: &Node, legacy: bool) -> Result<V, Failure> {
    let mut m = obj();
    let edition = if legacy { "12" } else { "2004" };
    for k in ["identifier", "version"] {
        if let Some(v) = root.attrs.get(k) {
            m[k] = j!(v)
        }
    }
    for k in ["resources", "organizations", "metadata"] {
        if let Some(n) = root.child(k) {
            m[k] = reader.read(
                n,
                &if k == "metadata" {
                    k.into()
                } else {
                    format!("{k}{edition}")
                },
            )?
        } else if k != "metadata" {
            m[k] = V::Null
        }
    }
    if legacy {
        if !root.a("base").is_empty() {
            m["base"] = j!(root.a("base"))
        }
    } else {
        // Java binds literal prefix-named attributes here, excluding xmlns declarations.
        for k in ["adlcp", "adlnav", "adlseq", "imsss", "schemaLocation"] {
            if let Some(s) = root.attrs.get(k) {
                m[format!(
                    "{}:{k}",
                    if k == "schemaLocation" {
                        "xsi"
                    } else {
                        "xmlns"
                    }
                )] = j!(s)
            }
        }
        if let Some(n) = root.child("sequencingCollection") {
            m["sequencingCollection"] = reader.read(n, "sequenceCollection")?
        }
    }
    let mut subs = vec![];
    for n in root.all("manifest") {
        let mut sub = manifest(reader, n, legacy)?;
        if !legacy
            && present(&sub["organizations"]["organizationList"])
            && present(&sub["resources"])
        {
            sequencing(&mut sub, &[], "NONE", reader.fourth);
        }
        subs.push(sub)
    }
    if !subs.is_empty() {
        m["subManifests"] = j!(subs)
    }
    Ok(m)
}
fn level(root: &Node, count: usize) -> &'static str {
    let mut minimal = false;
    for seq in root.descendants("sequencing") {
        for n in &seq.kids {
            let flag = |k: &str, d| {
                n.attrs
                    .get(k)
                    .map_or(d, |v| matches!(v.trim(), "true" | "1"))
            };
            let full = match n.name.as_str() {
                "limitConditions" => {
                    number(n.a("attemptLimit")).unwrap_or_default() > 0.
                        || !n.a("beginTimeLimit").is_empty()
                        || !n.a("endTimeLimit").is_empty()
                        || n.attrs.values().any(|s| limit_seconds(s) > 0.)
                }
                "controlMode" => {
                    minimal = true;
                    flag("forwardOnly", false)
                        || [
                            "choice",
                            "choiceExit",
                            "useCurrentAttemptObjectiveInfo",
                            "useCurrentAttemptProgressInfo",
                        ]
                        .iter()
                        .any(|k| !flag(k, true))
                }
                "deliveryControls" => {
                    minimal = true;
                    !flag("tracked", true)
                        || flag("completionSetByContent", false)
                            != flag("objectiveSetByContent", false)
                }
                "randomizationControls" => {
                    number(n.a("selectCount")).unwrap_or_default() > 0.
                        || flag("reorderChildren", false)
                        || ["selectionTiming", "randomizationTiming"]
                            .iter()
                            .any(|k| !matches!(n.a(k), "" | "never"))
                }
                _ => true,
            };
            if full {
                return "FULL";
            }
        }
    }
    if count > 1 {
        "MULTI"
    } else if minimal {
        "MINIMAL"
    } else {
        "NONE"
    }
}
fn sequencing(m: &mut V, items: &[&V], level: &str, fourth: bool) -> V {
    let mut flags = BTreeSet::<String>::new();
    let mut ids = vec![];
    let mut seen = BTreeSet::new();
    for r in arr(&m["resources"]["resourceList"]) {
        if r["scormtype"] == "sco" && seen.insert(strv(&r["identifier"])) {
            ids.push(r["identifier"].clone())
        }
    }
    // Mirror Java HashSet bucket iteration, including capacity growth.
    let mut cap = 16;
    while ids.len() * 4 > cap * 3 {
        cap *= 2
    }
    ids.sort_by_key(|v| {
        let h = strv(v)
            .encode_utf16()
            .fold(0u32, |h, x| h.wrapping_mul(31).wrapping_add(x as u32));
        (h ^ (h >> 16)) as usize & (cap - 1)
    });
    if !ids.is_empty() {
        flags.insert("RESOURCE_SCO".into());
    }
    m["scoids"] = j!(ids);
    for k in ["imsss", "adlseq", "adlnav"] {
        if present(&m[format!("xmlns:{k}")]) {
            flags.insert(format!("{}_NAMESPACE", k.to_uppercase()));
        }
        if strv(&m["xsi:schemaLocation"]).to_lowercase().contains(k) {
            flags.insert(format!("SCHEMA_LOCATION_{}", k.to_uppercase()));
        }
    }
    let mut f = j!({
        "activityDeliveryControls": {},
        "deliveryControlOverrides": [],
        "controlModes": {},
        "completionThresholds": {},
        "hideLmsUi": {},
        "dataFromLms": {},
        "timeLimitActions": {},
        "hasSequencing": level=="FULL",
        "sequencingLevel": level
    });
    let defaults =
        j!({"tracked":true,"completionSetByContent":false,"objectiveSetByContent":false});
    let collection = arr(&m["sequencingCollection"]["sequencingList"]);
    let mut definitions = BTreeMap::new();
    for def in collection {
        if present(&def["id"]) {
            definitions.entry(strv(&def["id"])).or_insert(def);
        }
    }
    let mut seqs: Vec<_> = collection.iter().collect();
    if !collection.is_empty() {
        flags.extend([
            "SEQUENCING_COLLECTION".into(),
            "COLLECTION_SEQUENCING_DEFINITION".into(),
        ]);
    }
    let mut objectives = vec![];
    let mut known = BTreeSet::new();
    for o in arr(&m["organizations"]["organizationList"]) {
        if present(&o["sequencing"]) {
            flags.extend([
                "ORGANIZATION_SEQUENCING".into(),
                "ACTIVITY_SEQUENCING".into(),
            ]);
            seqs.push(&o["sequencing"])
        }
        for i in arr(&o["items"]) {
            for group in ["objectives", "adlObjectives"] {
                let g = &i["sequencing"][group];
                for entry in std::iter::once(&g["primaryObjective"]).chain(arr(&g["objectiveList"]))
                {
                    for mapping in arr(&entry["mapInfo"])
                        .iter()
                        .chain(arr(&entry["mapInfoList"]))
                    {
                        let id = strv(&mapping["targetObjectiveID"]);
                        if !id.is_empty() && known.insert(id) {
                            objectives.push(id.to_owned())
                        }
                    }
                }
            }
        }
    }
    for i in items {
        let k = strv(&i["identifier"]);
        let seq = &i["sequencing"];
        let nav = &i["presentation"]["navigationInterface"]["hideLMSUI"];
        let t = &i["completionThreshold"];
        for (yes, flag) in [
            (present(&i["items"]), "ITEM_HAS_CHILDREN"),
            (!present(&i["identifierref"]), "ITEM_NO_IDENTIFIER_REF"),
            (!present(&i["visible"]), "ITEM_IS_VISIBLE_FALSE"),
            (present(t), "COMPLETION_THRESHOLD"),
            (present(nav), "PRESENTATION_CONTROLS"),
            (present(seq), "ACTIVITY_SEQUENCING"),
        ] {
            if yes {
                flags.insert(flag.into());
            }
        }
        if present(seq) {
            seqs.push(seq)
        }
        if k.is_empty() {
            continue;
        }
        if present(t) {
            let mut v = j!({"completedByMeasure": t["completedByMeasure"]});
            for key in ["minProgressMeasure", "progressWeight"] {
                v[key] = num(strv(&t[key]))
            }
            f["completionThresholds"][k] = v
        }
        if present(nav) {
            f["hideLmsUi"][k] = j!(arr(nav)
                .iter()
                .map(|v| enum_name(strv(v)))
                .collect::<Vec<_>>())
        }
        if !i["dataFromLMS"].is_null() {
            f["dataFromLms"][k] = i["dataFromLMS"].clone()
        }
        if present(&i["timeLimitAction"]) {
            f["timeLimitActions"][k] = j!(enum_name(strv(&i["timeLimitAction"])))
        }
        if present(&seq["controlMode"]) {
            f["controlModes"][k] = seq["controlMode"].clone()
        }
        let declared = seq
            .get("deliveryControls")
            .filter(|x| present(x))
            .or_else(|| {
                definitions
                    .get(strv(&seq["idRef"]))
                    .map(|x| &x["deliveryControls"])
                    .filter(|x| present(x))
            });
        let d = declared.unwrap_or(&defaults);
        f["activityDeliveryControls"][k] = d.clone();
        if d != &defaults || fourth && declared.is_some() {
            f["deliveryControlOverrides"]
                .as_array_mut()
                .unwrap()
                .push(j!(k))
        }
    }
    for seq in seqs {
        for key in [
            "controlMode",
            "deliveryControls",
            "rollupRules",
            "sequencingRules",
            "objectives",
            "adlObjectives",
            "auxiliaryResources",
            "id",
            "idRef",
            "constrainChoiceConsiderations",
            "rollupConsiderations",
        ] {
            if present(&seq[key]) {
                let suffix = match key {
                    "sequencingRules" => "RULES".into(),
                    "idRef" => "IDREF".into(),
                    "constrainChoiceConsiderations" => "CONSTRAIN_CHOICE".into(),
                    _ => enum_name(key),
                };
                flags.insert(format!("SEQUENCING_{suffix}"));
            }
        }
        for (key, suffix) in [
            ("limitConditions", "LIMIT_CONDITIONS"),
            ("randomizationControls", "RANDOMIZATION"),
        ] {
            if seq[key].as_object().is_some_and(|o| {
                o.iter()
                    .any(|(k, v)| !k.starts_with("authored") && present(v) && v != "never")
            }) {
                flags.insert(format!("SEQUENCING_{suffix}"));
            }
        }
    }
    m["globalObjectiveIds"] = j!(objectives);
    f["sequencingIndicators"] = j!(flags);
    f
}
fn launch<'a>(org: &Node, rs: &BTreeMap<&str, &'a Node>) -> Option<&'a str> {
    let items = org.all("item");
    items
        .iter()
        .filter_map(|i| rs.get(i.a("identifierref")))
        .map(|r| r.a("href").trim())
        .find(|s| !s.is_empty())
        .or_else(|| items.iter().find_map(|i| launch(i, rs)))
}
fn normalize(n: &mut Node) {
    for key in ["identifier", "identifierref", "default"] {
        if let Some(v) = n.attrs.get_mut(key) {
            *v = v.trim().into()
        }
    }
    for c in &mut n.kids {
        normalize(c)
    }
}
// Validate before binding: a later XML sibling may shadow an invalid score.
fn validate_scores(n: &Node) -> Result<(), Failure> {
    if n.name.eq_ignore_ascii_case("ScormEnginePackageProperties") {
        for b in n
            .kids
            .iter()
            .filter(|x| x.name.eq_ignore_ascii_case("behavior"))
        {
            for (key, val) in b
                .attrs
                .iter()
                .chain(b.kids.iter().map(|x| (&x.name, &x.text)))
            {
                if key.eq_ignore_ascii_case("thresholdScoreForCompletion") && !val.trim().is_empty()
                {
                    decimal(val, false)?;
                }
            }
        }
    }
    for c in &n.kids {
        validate_scores(c)?
    }
    Ok(())
}
pub(super) fn header(text: &str) -> Result<(Node, bool, String), Failure> {
    let root = xml(text)
        .filter(|n| n.name == "manifest")
        .ok_or_else(unknown)?;
    let mut version = root.val("metadata/schemaversion").to_lowercase();
    if version.is_empty() {
        for m in root
            .child("organizations")
            .into_iter()
            .flat_map(|o| o.all("organization"))
            .filter_map(|o| o.child("metadata"))
        {
            if m.val("schema").eq_ignore_ascii_case("adl scorm") {
                version = m.val("schemaversion").to_lowercase();
                if !version.is_empty() {
                    break;
                }
            }
        }
    }
    let bound = root
        .child("metadata")
        .and_then(|m| {
            m.kids
                .iter()
                .rev()
                .find(|n| n.name.eq_ignore_ascii_case("schemaversion"))
        })
        .map(|n| n.text.trim().to_lowercase());
    if version.is_empty() && bound.is_some() {
        version = if root.scorm2004 {
            "2004".into()
        } else {
            "1.2".into()
        };
    }
    let legacy = version.starts_with("1.2");
    if !(legacy
        || version.starts_with("2004")
        || version.trim_start_matches("cam ").trim().starts_with("1.3")
        || version.is_empty() && root.second)
    {
        return Err(unknown());
    }
    Ok((root, legacy, bound.unwrap_or(version)))
}

pub fn parse(files: &Files, text: &str, validate: bool) -> Parsed {
    let (mut root, legacy, version) = header(text)?;
    if legacy {
        for n in root.descendants("maxtimeallowed") {
            let t = n.text.trim();
            if seconds(t) >= 9223372036854775808.
                || t.contains(':') && t.split(':').any(|x| number(x).is_none())
            {
                return Err(bad());
            }
        }
    }
    let prefix = if legacy { "SCORM12" } else { "SCORM2004" };
    let id = root.a("identifier").to_owned();
    if id.trim().is_empty() {
        return Err(bad());
    }
    validate_scores(&root)?;
    let mut reader = Reader::new(files);
    let fourth = is_fourth(legacy, &version);
    reader.fourth = fourth;
    let mut m = manifest(&mut reader, &root, legacy)?;
    if !legacy {
        for child in &mut root.kids {
            normalize(child);
        }
    }
    let loc = strv(&m["metadata"]["location"]);
    let ext = files
        .get(loc)
        .filter(|_| loc.to_lowercase().ends_with(".xml"))
        .map(|s| external(s).ok_or_else(bad))
        .transpose()?;
    let lom = ext.as_ref().or_else(|| root.path("metadata/lom"));
    let localized = |key: &str| {
        lom.and_then(|l| l.path(&format!("general/{key}")))
            .and_then(|n| {
                n.kids
                    .iter()
                    .find(|x| matches!(x.name.as_str(), "string" | "langstring"))
            })
            .map_or("", |x| x.text.trim())
    };
    let orgs = root
        .child("organizations")
        .map(|n| n.all("organization"))
        .unwrap_or_default();
    let default = root.child("organizations").map_or("", |n| n.a("default"));
    let selected_index = orgs
        .iter()
        .position(|o| !default.is_empty() && o.a("identifier") == default)
        .unwrap_or(0);
    let org = orgs.get(selected_index).copied();
    if !legacy && !default.is_empty() && org.is_some_and(|o| o.a("identifier").is_empty()) {
        return Err(bad());
    }
    let mut title = org.map_or("", |o| o.val("title"));
    if title.is_empty() {
        title = localized("title")
    }
    if title.is_empty() {
        return Err(missing(FILE, prefix, true));
    }
    let rs = root
        .child("resources")
        .map(|n| n.all("resource"))
        .unwrap_or_default();
    let mut map = BTreeMap::new();
    for r in &rs {
        for k in ["scormtype", "scormType"] {
            if !matches!(r.a(k), "" | "sco" | "asset") {
                return Err(bad());
            }
        }
        if !r.a("identifier").is_empty() {
            map.insert(r.a("identifier"), *r);
        }
    }
    let org = org.ok_or_else(|| missing(FILE, prefix, false))?;
    let url = launch(org, &map).ok_or_else(|| missing(FILE, prefix, false))?;
    let sco = |r: &Node| r.a("scormtype") == "sco" || r.a("scormType") == "sco";
    let count = rs.iter().filter(|r| sco(r)).count();
    let lvl = level(&root, count);
    let list = &m["organizations"]["organizationList"];
    let selected = arr(list).get(selected_index).ok_or_else(bad)?;
    let data = selected["items"].clone();
    let items = walk(&data, "items");
    let mut f = if legacy {
        let mut f = j!({"masteryScores":{},"prerequisites":{},"customData":{}});
        for i in &items {
            let k = strv(&i["identifier"]);
            if k.is_empty() {
                continue;
            }
            for (key, v) in [
                ("masteryScores", &i["masteryScore"]),
                ("customData", &i["dataFromLMS"]),
                ("prerequisites", &i["prerequisites"]["value"]),
            ] {
                if !(v.is_null() || key == "prerequisites" && !present(v)) {
                    f[key][k] = v.clone()
                }
            }
        }
        f
    } else {
        sequencing(&mut m, &items, lvl, fourth)
    };
    let mut details = if legacy {
        j!({"masteryScores":{},"prerequisites":{}})
    } else {
        j!({"completionThresholds":f["completionThresholds"],"sequencingLevel":lvl})
    };
    let mut refs = 0;
    for i in org.descendants("item") {
        if map.get(i.a("identifierref")).is_some_and(|r| sco(r)) {
            refs += 1
        }
        let k = i.a("identifier");
        if k.is_empty() {
            continue;
        }
        if legacy {
            if let Some(v) = number(i.val("masteryscore")).filter(|v| (0.0..=100.).contains(v)) {
                details["masteryScores"][k] = j!(v)
            }
            if !i.val("prerequisites").is_empty() {
                details["prerequisites"][k] = j!(i.val("prerequisites"))
            }
            for key in ["timelimitaction", "timeLimitAction"] {
                let v = i.val(key);
                if matches!(
                    v,
                    "exit,message" | "exit,no message" | "continue,message" | "continue,no message"
                ) {
                    details["timeLimitActions"][k] = j!(v)
                }
            }
        } else {
            if let Some(n) = i.path("sequencing/objectives/primaryObjective")
                && !n.a("objectiveID").is_empty()
            {
                details["primaryObjectives"][k] = j!(n.a("objectiveID"))
            }
            let actions: Vec<_> = i
                .path("sequencing/rollupRules")
                .into_iter()
                .flat_map(|n| n.descendants("rollupAction"))
                .map(|n| n.a("action"))
                .filter(|a| {
                    matches!(
                        *a,
                        "satisfied" | "notSatisfied" | "completed" | "incomplete"
                    )
                })
                .collect();
            if !actions.is_empty() {
                details["rollupActions"][k] = j!(actions)
            }
            let nav: Vec<_> = i
                .path("presentation/navigationInterface")
                .into_iter()
                .flat_map(|n| n.all("hideLMSUI"))
                .map(|n| n.text.trim())
                .filter(|v| {
                    matches!(
                        *v,
                        "continue"
                            | "previous"
                            | "exit"
                            | "exitAll"
                            | "abandon"
                            | "abandonAll"
                            | "suspendAll"
                    )
                })
                .collect();
            if !nav.is_empty() {
                details["hiddenNavigation"][k] = j!(nav)
            }
        }
    }
    let mut s = summary(
        if legacy { "SCORM_12" } else { "SCORM_2004" },
        FILE,
        &id,
        title,
        url,
        localized("description"),
        details,
    );
    if !legacy && version.starts_with("1.2") {
        s["edition"] = j!("SCORM_2004");
    } else if !legacy {
        let ed = if fourth {
            "4TH"
        } else if version.contains("3rd") {
            "3RD"
        } else {
            "2ND"
        };
        s["edition"] = j!(format!("SCORM_2004_{ed}_EDITION"))
    }
    s["version"] = j!(root.attrs.get("version"));
    let raw_duration = lom.map_or("", |n| n.val("technical/duration/duration"));
    let duration = seconds(raw_duration);
    if !duration.is_finite()
        || raw_duration.starts_with("-P")
        || raw_duration.starts_with("-p")
        || (raw_duration.starts_with('-') && raw_duration.contains(':'))
        || duration < 0.
    {
        return Err(bad());
    }
    s["durationSeconds"] = j!(duration);
    s["xapiEnabled"] = j!(marker(files));
    s["multipleLaunchableUnits"] = j!(if legacy { count > 1 } else { refs > 1 });
    let issues = if validate {
        scorm_issues(&root, &orgs, &rs, prefix, default)
    } else {
        vec![]
    };
    let mut codes: Vec<_> = issues
        .iter()
        .filter(|v| v["code"] != "SCORM12_NO_LAUNCHABLE_RESOURCE")
        .map(|v| (strv(&v["severity"]), strv(&v["code"])))
        .collect();
    codes.sort();
    for (severity, code) in codes {
        s[if severity == "ERROR" {
            "errors"
        } else {
            "warnings"
        }]
        .as_array_mut()
        .unwrap()
        .push(j!(code));
        s["diagnostics"]
            .as_array_mut()
            .unwrap()
            .push(j!({"severity":severity,"code":code,"location":FILE}))
    }
    f["manifest"] = m;
    Ok(finish(s, f, issues))
}

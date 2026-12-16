use super::*;
pub fn issue(code: &str, location: &str, message: &str, fix: &str) -> V {
    j!({
        "code": code,
        "location": location,
        "message": message,
        "suggestedFix": opt(fix),
        "severity": if code=="ORPHANED_RESOURCE"{"WARNING"}else{"ERROR"}
    })
}
pub fn validation(issues: Vec<V>) -> V {
    let (errors, warnings): (Vec<_>, Vec<_>) =
        issues.iter().partition(|i| i["severity"] == "ERROR");
    j!({"allIssues":issues,"errors":errors,"warnings":warnings,"valid":errors.is_empty()})
}
pub fn fatal(Failure(kind, file, code): Failure, base: &str) -> Report {
    let mut summary = j!({"error":kind,"errors":[],"warnings":[],"diagnostics":[]});
    let mut full = j!({"error":kind,"validation":null});
    if !code.is_empty() {
        let title = code.ends_with("_TITLE");
        let field = if title { "title" } else { "launch URL" };
        let mut location = file.as_str();
        let msg = if code.starts_with("SCORM12_") {
            format!(
                "SCORM 1.2 manifest at '{base}' is missing required {}",
                if title {
                    "<title> element"
                } else {
                    "launch URL in <resource> element"
                }
            )
        } else if code.starts_with("SCORM2004_") {
            format!(
                "SCORM 2004 manifest is missing a required {}",
                if title {
                    "<title> element"
                } else {
                    "<launchUrl> in <resource> element"
                }
            )
        } else if code.starts_with("AICC_") {
            // Protocol 4 preserves Java’s diagnostic verbatim, including the legacy section name.
            location = ".crs file";
            format!(
                "AICC module has empty or missing {field} in course file (expected in [Course_Data] section)"
            )
        } else {
            format!(
                "{} module missing required {field} field",
                if code.starts_with("CMI5_") {
                    "cmi5"
                } else {
                    "TinCan"
                }
            )
        };
        summary["errors"] = j!([code]);
        summary["diagnostics"] = j!([{"code":code,"severity":"ERROR","location":file}]);
        full["validation"] = validation(vec![issue(&code, location, &msg, "")])
    }
    Report { summary, full }
}
pub fn scorm_issues(
    root: &Node,
    orgs: &[&Node],
    rs: &[&Node],
    prefix: &str,
    default: &str,
) -> Vec<V> {
    let mut out = vec![];
    let legacy = prefix == "SCORM12";
    let mut paths = BTreeMap::new();
    let mut order = vec![];
    for (n, path) in std::iter::once((root, "manifest"))
        .chain(orgs.iter().map(|&o| (o, "organizations/organization")))
        .chain(rs.iter().map(|&r| (r, "resources/resource")))
    {
        let k = n.a("identifier");
        if k.is_empty() {
            continue;
        }
        let list = paths.entry(k).or_insert_with(Vec::new);
        if list.is_empty() {
            order.push(k)
        }
        list.push(if path == "manifest" {
            "manifest/@identifier".into()
        } else {
            format!("{path}[@identifier='{k}']")
        });
    }
    for k in order {
        let list = &paths[k];
        if list.len() > 1 {
            let p = list.join(", ");
            out.push(issue(
                "DUPLICATE_IDENTIFIER",
                &p,
                &format!(
                    "Identifier '{k}' is used {} times but must be unique",
                    list.len()
                ),
                &format!("Rename duplicate identifiers to be unique. Locations: {p}"),
            ))
        }
    }
    let refs: BTreeSet<_> = orgs
        .iter()
        .flat_map(|o| o.descendants("item"))
        .map(|i| i.a("identifierref"))
        .collect();
    let ids: BTreeSet<_> = rs.iter().map(|r| r.a("identifier")).collect();
    for r in rs {
        let k = r.a("identifier");
        if !k.is_empty() && !refs.contains(k) {
            out.push(issue(
                "ORPHANED_RESOURCE",
                &format!("resources/resource[@identifier='{k}']"),
                &format!("Resource '{k}' is not referenced by any item"),
                "Either reference this resource from an item or remove it to reduce package size",
            ))
        }
    }
    if !default.is_empty() && !orgs.iter().any(|o| o.a("identifier") == default) {
        let mut fix =
            "Ensure the default attribute references a valid organization identifier".to_string();
        if !legacy {
            fix += &format!(". Found: '{default}'")
        }
        out.push(issue(
            &format!("{prefix}_INVALID_DEFAULT_ORG"),
            "organizations/@default",
            &format!("Default organization '{default}' not found"),
            &fix,
        ))
    }
    for o in orgs {
        for i in o.descendants("item") {
            let k = i.a("identifierref");
            if !k.is_empty() && !ids.contains(k) {
                let mut fix =
                    "Ensure the identifierref attribute references a valid resource identifier"
                        .to_string();
                if !legacy {
                    fix += &format!(". Referenced: '{k}'")
                }
                out.push(issue(
                    &format!("{prefix}_MISSING_RESOURCE_REF"),
                    &format!(
                        "organization[@identifier='{}']/item[@identifier='{}']/@identifierref",
                        o.a("identifier"),
                        i.a("identifier")
                    ),
                    &format!("Item references non-existent resource '{k}'"),
                    &fix,
                ))
            }
        }
    }
    for r in rs {
        let k = r.a("identifier");
        if (r.a("scormtype") == "sco" || r.a("scormType") == "sco") && r.a("href").trim().is_empty()
        {
            out.push(issue(
                &format!("{prefix}_MISSING_LAUNCH_URL"),
                &format!("resource[@identifier='{k}']/@href"),
                &format!("Resource '{k}' is missing href attribute (launch URL)"),
                "Add an href attribute pointing to the SCO's launch file",
            ))
        }
    }
    if legacy {
        for o in orgs {
            let k = o.a("identifier");
            if o.descendants("item")
                .iter()
                .all(|i| i.a("identifierref").is_empty())
            {
                out.push(issue("SCORM12_NO_LAUNCHABLE_RESOURCE",&format!("organization[@identifier='{k}']"),&format!("Organization '{k}' has no launchable resources"),"Add at least one item with an identifierref attribute to reference a launchable resource"))
            }
        }
    }
    out
}

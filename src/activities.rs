use super::*;
pub fn cmi(files: &Files, s: &str) -> Parsed {
    let root = xml(s)
        .filter(|n| n.name == "courseStructure")
        .ok_or_else(bad)?;
    let c = root.child("course").ok_or_else(bad)?;
    let title = c.val("title/langstring");
    if title.is_empty() {
        return Err(missing("cmi5.xml", "CMI5", true));
    }
    let units = root.descendants("au");
    let url = units.first().map_or("", |u| u.val("url"));
    if url.is_empty() {
        return Err(missing("cmi5.xml", "CMI5", false));
    }
    if c.a("id").trim().is_empty() {
        return Err(bad());
    }
    let mut d = j!({
        "unitIds": [],
        "moveOn": {},
        "masteryScores": {},
        "courseContextTemplate": c.child("contextTemplate").map(|n|context(n,true)),
        "unitContextTemplates": {}
    });
    for u in units {
        let id = u.a("id");
        if id.trim().is_empty() {
            return Err(bad());
        }
        d["unitIds"].as_array_mut().unwrap().push(j!(id));
        match u.a("moveOn") {
            "Completed" | "Passed" | "NotApplicable" | "CompletedAndPassed"
            | "CompletedOrPassed" => d["moveOn"][id] = j!(enum_name(u.a("moveOn"))),
            _ => (),
        }
        if let Some(n) = number(u.a("masteryScore")).filter(|v| (0.0..=1.0).contains(v)) {
            d["masteryScores"][id] = j!(n)
        }
        if let Some(t) = u.child("contextTemplate") {
            d["unitContextTemplates"][id] = context(t, true)
        }
    }
    let manifest = Reader::new(files).read(&root, "cmi5")?;
    let mut f = j!({
        "assignableUnitIds": [],
        "assignableUnitUrls": [],
        "auDetails": {},
        "blockIds": arr(&manifest["blocks"]).iter().map(|b|&b["id"]).collect::<Vec<_>>(),
        "objectiveIds": arr(&manifest["objectives"]["objectives"]).iter().map(|o|&o["id"]).collect::<Vec<_>>(),
        "activityTypes": {},
        "courseContextTemplate": manifest["course"]["contextTemplate"],
        "assignableUnitContextTemplates": {},
        "entitlementKeys": {},
        "launchMethods": {},
        "launchParameters": {},
        "masteryScores": d["masteryScores"],
        "moveOnCriteria": d["moveOn"]
    });
    for group in std::iter::once(&manifest).chain(walk(&manifest["blocks"], "nestedBlocks")) {
        for u in arr(&group["assignableUnits"]) {
            let id = strv(&u["id"]);
            for (k, v) in [("assignableUnitIds", "id"), ("assignableUnitUrls", "url")] {
                f[k].as_array_mut().unwrap().push(u[v].clone())
            }
            f["auDetails"][id] = j!({
                "title": u["title"]["strings"][0]["value"],
                "description": u["description"]["strings"][0]["value"],
                "url": u["url"]
            });
            for (k, v) in [
                ("activityTypes", "activityType"),
                ("assignableUnitContextTemplates", "contextTemplate"),
                ("entitlementKeys", "entitlementKey"),
                ("launchMethods", "launchMethod"),
                ("launchParameters", "launchParameters"),
            ] {
                if !u[v].is_null() {
                    f[k][id] = if v == "launchMethod" {
                        j!(enum_name(strv(&u[v])))
                    } else {
                        u[v].clone()
                    }
                }
            }
        }
    }
    f["manifest"] = manifest;
    Ok(finish(
        summary(
            "CMI5",
            "cmi5.xml",
            c.a("id"),
            title,
            url,
            c.val("description/langstring"),
            d,
        ),
        f,
        vec![],
    ))
}
pub fn tincan(files: &Files, s: &str) -> Parsed {
    let root = xml(s).filter(|x| x.name == "tincan").ok_or_else(bad)?;
    let nodes = root.child("activities").ok_or_else(bad)?.all("activity");
    let a = nodes.first().ok_or_else(bad)?;
    let title = a.val("name");
    let url = a.val("launch");
    if title.is_empty() || url.is_empty() {
        return Err(missing("tincan.xml", "XAPI", title.is_empty()));
    }
    if a.a("type").trim().is_empty() || nodes.iter().any(|n| n.a("id").trim().is_empty()) {
        return Err(bad());
    }
    let mut reader = Reader::new(files);
    let mut acts = vec![];
    for node in &nodes {
        let mut v = reader.read(node, "activity")?;
        v["extensions"] = obj();
        const NS: &str = "https://elearnkit.dev/ns/tincan";
        for e in node
            .all("extensions")
            .iter()
            .filter(|p| p.ns == NS)
            .flat_map(|p| p.all("extension"))
            .filter(|x| x.ns == NS)
        {
            if !e.a("key").trim().is_empty() {
                v["extensions"][e.a("key").trim()] = j!(e.text.trim())
            }
        }
        acts.push(v)
    }
    let mut d = j!({"activityIds":nodes.iter().map(|x|x.a("id")).collect::<Vec<_>>(),"activityType":a.a("type")});
    if present(&acts[0]["extensions"]) {
        d["extensions"] = acts[0]["extensions"].clone()
    }
    let mut f =
        j!({"activityType":a.a("type"),"launchActivityId":a.a("id"),"launchActivityUrl":url});
    for (field, tag, key) in [
        ("localizedNames", "name", "names"),
        ("localizedDescriptions", "description", "descriptions"),
        ("localizedLaunches", "launch", "launches"),
    ] {
        f[field] = obj();
        for v in arr(&acts[0][key]) {
            let lang = strv(&v["lang"]);
            f[field][if lang.is_empty() { "und" } else { lang }] = v["value"].clone()
        }
        if tag == "name" || tag == "launch" && a.all(tag).len() > 1 {
            d[field] = obj();
            for c in a.all(tag) {
                let lang = c.a("lang").trim();
                d[field][if lang.is_empty() { "und" } else { lang }] = j!(c.text.trim())
            }
        }
    }
    f["manifest"] = j!({"activities":acts});
    Ok(finish(
        summary(
            "XAPI",
            "tincan.xml",
            a.a("id"),
            title,
            url,
            a.val("description"),
            d,
        ),
        f,
        vec![],
    ))
}

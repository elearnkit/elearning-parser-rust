use super::*;
use regex::Regex;
use std::sync::LazyLock;
pub fn has_signature<'a>(paths: impl Iterator<Item = &'a str>) -> bool {
    let (mut au, mut crs) = (false, false);
    for name in paths.filter(|path| !path.contains('/')) {
        if let Some((_, suffix)) = name.rsplit_once('.') {
            au |= suffix.eq_ignore_ascii_case("au");
            crs |= suffix.eq_ignore_ascii_case("crs");
        }
    }
    au && crs
}

pub fn detect(files: &Files) -> Option<&str> {
    let paths: BTreeMap<_, _> = files
        .keys()
        .filter(|k| !k.contains('/'))
        .map(|k| (k.to_lowercase(), k.as_str()))
        .collect();
    paths.iter().find_map(|(p, &name)| {
        let b = p.strip_suffix(".crs")?;
        ["au", "cst", "des"]
            .iter()
            .all(|e| paths.contains_key(&format!("{b}.{e}")))
            .then_some(name)
    })
}
fn project(row: &V, fields: &str) -> V {
    let mut out = obj();
    for k in fields.split_whitespace() {
        out[k] = row[k.to_lowercase()].clone()
    }
    out
}
fn table(s: &str, blank: &str) -> Result<Vec<V>, Failure> {
    // csv accepts an unterminated quoted field at EOF. Java rejects it.
    let mut quoted = false;
    let mut start = true;
    let mut bytes = s.bytes().peekable();
    while let Some(b) = bytes.next() {
        if quoted {
            if b == 34 {
                if bytes.peek() == Some(&34) {
                    bytes.next();
                } else {
                    if bytes.peek().is_some_and(|v| !matches!(*v, 44 | 10 | 13)) {
                        return Err(bad());
                    }
                    quoted = false
                }
            }
        } else {
            quoted = start && b == 34;
            start = matches!(b, 44 | 10 | 13)
        }
    }
    if quoted {
        return Err(bad());
    }
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(s.as_bytes());
    let headers = reader.headers().map_err(|_| bad())?.clone();
    let mut rows = vec![];
    for record in reader.records() {
        let r = record.map_err(|_| bad())?;
        if r.iter().all(str::is_empty) {
            continue;
        }
        let mut v = obj();
        let mut extra = obj();
        for (k, value) in headers.iter().zip(r.iter()) {
            let key = k.trim().to_lowercase();
            v[&key] = j!(value.trim());
            if blank == "block"
                && !matches!(
                    key.as_str(),
                    "block" | "member" | "attributes" | "prerequisites"
                )
            {
                extra[k.trim()] = j!(value.trim())
            }
        }
        if blank == "block" {
            v["_extra"] = extra
        }
        rows.push(v)
    }
    if !blank.is_empty() && s.replace("\r\n", "\n").ends_with("\n\n") {
        rows.push(j!({(blank):""}))
    }
    Ok(rows)
}
fn pairs(v: &V) -> V {
    let mut o = obj();
    for part in strv(v).split(';') {
        if let Some((k, v)) = part.split_once('=') {
            o[k] = j!(v)
        }
    }
    o
}
fn score(v: &V) -> V {
    j!(number(strv(v).trim_end_matches('%')).map(|n| if n > 1. { n / 100. } else { n }))
}
fn push(map: &mut V, k: &str, v: &str) {
    if map[k].is_null() {
        map[k] = j!([])
    }
    map[k].as_array_mut().unwrap().push(j!(v))
}
fn precedence(k: &str) -> usize {
    match k {
        "NOT" => 3,
        "AND" => 2,
        "OR" => 1,
        _ => 0,
    }
}
fn expression(raw: &str) -> Option<V> {
    static TOKEN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\*?[^\s()!&|*]+|[()!&|*]").unwrap());
    let mut tokens = vec![];
    let mut optional = vec![];
    let mut ids = vec![];
    let mut ops: Vec<&str> = vec![];
    let mut post = vec![];
    let mut expect = true;
    for m in TOKEN.find_iter(raw) {
        if tokens.len() > 4096 {
            return None;
        }
        let t = m.as_str();
        if t == "*" && raw[m.end()..].starts_with(char::is_whitespace) {
            continue;
        }
        let star = t.starts_with('*');
        let v = t.trim_start_matches('*');
        let v = match v.to_uppercase().as_str() {
            "&" | "AND" => "AND",
            "|" | "OR" => "OR",
            "!" | "NOT" => "NOT",
            _ => v,
        };
        if v.is_empty() || star && precedence(v) > 0 {
            return None;
        }
        let kind = match v {
            "(" | "NOT" if expect => {
                ops.push(v);
                if v == "(" { "LEFT_PAREN" } else { "OPERATOR" }
            }
            ")" if !expect => {
                loop {
                    let op = ops.pop()?;
                    if op == "(" {
                        break;
                    }
                    post.push(op)
                }
                "RIGHT_PAREN"
            }
            "AND" | "OR" if !expect => {
                while ops.last().is_some_and(|op| precedence(op) >= precedence(v)) {
                    post.push(ops.pop()?)
                }
                ops.push(v);
                expect = true;
                "OPERATOR"
            }
            "(" | ")" | "NOT" | "AND" | "OR" => return None,
            _ if expect => {
                if star && !optional.contains(&v) {
                    optional.push(v)
                }
                if !ids.contains(&v) {
                    ids.push(v)
                }
                post.push(v);
                expect = false;
                "IDENTIFIER"
            }
            _ => return None,
        };
        tokens.push(j!({"type":kind,"optional":star,"unary":v=="NOT","value":v}))
    }
    if expect || ops.contains(&"(") {
        return None;
    }
    post.extend(ops.into_iter().rev());
    let mut stack: Vec<(V, usize)> = vec![];
    let mut postfix = vec![];
    for v in post {
        let arity = match v {
            "NOT" => 1,
            "AND" | "OR" => 2,
            _ => 0,
        };
        let children = stack.split_off(stack.len().checked_sub(arity)?);
        let depth = children
            .iter()
            .map(|(_, d)| d + 1)
            .max()
            .unwrap_or_default();
        if depth > 48 {
            return None;
        }
        let kids: Vec<_> = children.into_iter().map(|(v, _)| v).collect();
        stack.push((
            j!({"type":if arity==0{"IDENTIFIER"}else{v},"value":v,"children":kids}),
            depth,
        ));
        postfix.push(j!({"type":if arity==0{"IDENTIFIER"}else{"OPERATOR"},"value":v,"unary":arity==1,"optional":optional.contains(&v)}))
    }
    Some(j!({
        "ast": stack.pop()?.0,
        "mandatory": optional.is_empty(),
        "optionalAuIds": optional,
        "postfixTokens": postfix,
        "referencedAuIds": ids,
        "rawExpression": raw,
        "tokens": tokens
    }))
}
fn values(v: &V, k: &str) -> Vec<V> {
    arr(v).iter().map(|x| x[k].clone()).collect()
}
fn relations(f: &mut V, pre: &[V], ort: &[V]) -> bool {
    let mut graph = obj();
    let mut assoc = obj();
    let mut objectives: Vec<V> = vec![];
    let mut index = BTreeMap::new();
    for r in pre {
        let link = |a: &str, b: &str| {
            if present(&r[a]) {
                strv(&r[a])
            } else {
                strv(&r[b])
            }
        };
        let src = link("source", "pre_from");
        let dst = link("target", "post_to");
        if !src.is_empty() && !dst.is_empty() {
            push(&mut graph, src, dst)
        }
    }
    for r in ort {
        let id = strv(&r["objective_id"]);
        if id.is_empty() {
            continue;
        }
        let idx = *index.entry(id).or_insert_with(|| {
            let sat = strv(&r["satisfied_by_measure"]).to_lowercase();
            objectives.push(j!({
                "id": id,
                "description": r["objective_description"],
                "associatedAuIds": [],
                "minNormalizedMeasure": score(&r["min_normalized_measure"]),
                "progressMeasureWeight": number(strv(&r["progress_measure_weight"])),
                "satisfiedByMeasure": (!sat.is_empty()).then_some(matches!(sat.as_str(),"true"|"yes"|"1")),
                "statusMap": pairs(&r["status_map"])
            }));
            objectives.len() - 1
        });
        let au = strv(&r["au_system_id"]);
        if !au.is_empty() {
            push(&mut objectives[idx], "associatedAuIds", au);
            push(&mut assoc, au, id)
        }
    }
    f["prerequisitesGraph"] = graph;
    f["objectivesByAu"] = assoc;
    f["objectiveIds"] = j!(objectives.iter().map(|v| &v["id"]).collect::<Vec<_>>());
    f["objectiveMetadata"] = j!(objectives);
    objectives
        .iter()
        .any(|v| present(&v["satisfiedByMeasure"]) || !v["progressMeasureWeight"].is_null())
}
pub fn parse(files: &Files, name: &str) -> Parsed {
    let source = &files[name];
    let base = name[..name.len() - 4].to_lowercase();
    let get = |e: &str| {
        files
            .iter()
            .find(|(p, _)| p.to_lowercase() == format!("{base}.{e}"))
            .map_or("", |(_, s)| s.as_str())
    };
    let mut course = obj();
    let mut behavior = obj();
    let mut desc = vec![];
    let mut section = String::new();
    for raw in source.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line.to_lowercase()
        } else if section == "[course_description]" {
            desc.push(raw)
        } else if let Some((k, v)) = line.split_once('=') {
            let dst = match section.as_str() {
                "[course]" => &mut course,
                "[course_behavior]" => &mut behavior,
                _ => continue,
            };
            dst[k.trim().to_lowercase()] = j!(v.trim())
        }
    }
    let title = strv(&course["course_title"]);
    if title.is_empty() {
        return Err(missing(name, "AICC", true));
    }
    let id = strv(&course["course_id"]);
    if id.is_empty() {
        return Err(bad());
    }
    let au = table(get("au"), "system_id")?;
    let des = table(get("des"), "system_id")?;
    let cst = table(get("cst"), "block")?;
    let pre = table(get("pre"), "")?;
    let ort = table(get("ort"), "")?;
    let root = cst
        .iter()
        .find(|r| strv(&r["block"]).eq_ignore_ascii_case("root"))
        .or_else(|| cst.first())
        .ok_or_else(bad)?;
    let member = &root["member"];
    let unit = au
        .iter()
        .find(|r| r["system_id"] == *member)
        .ok_or_else(bad)?;
    let ids: Vec<_> = au.iter().map(|r| strv(&r["system_id"])).collect();
    if ids.contains(&"") {
        return Err(bad());
    }
    let mut launch = strv(&unit["file_name"]).to_string();
    if launch.is_empty() {
        return Err(missing(name, "AICC", false));
    }
    if present(&unit["web_launch"]) {
        launch.push(if launch.contains('?') { '&' } else { '?' });
        launch += strv(&unit["web_launch"])
    }
    let fallback = desc.join("\n");
    let fallback = fallback.trim();
    let description = des
        .iter()
        .find(|r| r["system_id"] == *member)
        .map(|r| strv(&r["description"]))
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback);
    let crs = j!({"Course":project(&course,"Course_Creator Course_ID Course_Title Course_System Level Max_Fields_CST Max_Fields_ORT Total_AUs Total_Blocks Total_Complex_Obj Total_Objectives Version"),"Course_Behavior":project(&behavior,"Max_Normal Mastery_Score Max_Time_Allowed Time_Limit_Action"),"Course_Description":(!fallback.is_empty()).then(||format!("{fallback}{}","\n".repeat(source.lines().count().saturating_sub(source.trim_end().lines().count()))))});
    let descriptors: Vec<_> = des
        .iter()
        .map(|v| project(v, "System_ID Developer_ID Title Description"))
        .collect();
    let descriptor_index: BTreeMap<_, _> = descriptors
        .iter()
        .map(|v| (strv(&v["System_ID"]), v))
        .collect();
    let mut children = obj();
    let mut structures = vec![];
    let mut attrs = obj();
    let mut rules = vec![];
    let mut models = obj();
    for r in &cst {
        let k = strv(&r["member"]);
        let block = strv(&r["block"]);
        let raw = strv(&r["prerequisites"]);
        let a = strv(&r["attributes"]);
        if !k.is_empty() {
            if !a.is_empty() {
                attrs[k] = pairs(&r["attributes"]);
                if present(&attrs[k]["UR"]) {
                    push(&mut children, k, strv(&attrs[k]["UR"]))
                }
            }
            if !block.is_empty() && !block.eq_ignore_ascii_case("root") {
                push(&mut children, block, k)
            }
        }
        if !raw.is_empty() {
            if !ids.contains(&k) {
                return Err(bad());
            }
            let model = expression(raw).ok_or_else(bad)?;
            rules.push(j!({"unitId":k,"postfix":values(&model["postfixTokens"],"value"),"optional":model["optionalAuIds"]}));
            models[k] = model;
        }
        structures.push(j!({
            "block": r["block"],
            "member": r["member"],
            "prerequisites": opt(raw),
            "attributesRaw": opt(a),
            "additionalColumns": r.get("_extra").cloned().unwrap_or_else(obj)
        }))
    }
    let mut s = summary(
        "AICC",
        name,
        id,
        title,
        &launch,
        description,
        j!({"unitIds":ids,"prerequisites":rules}),
    );
    s["multipleLaunchableUnits"] = j!(ids.len() > 1);
    s["version"] = opt(strv(&course["version"]));
    s["xapiEnabled"] = j!(marker(files));
    let mut units = vec![];
    let mut parsed = vec![];
    let mut extended = false;
    for row in &au {
        let mut u = project(
            row,
            "AU_Password Command_Line Core_Vendor File_Name Mastery_Score Max_Score Max_Time_Allowed System_ID System_Vendor Time_Limit_Action Type web_launch",
        );
        let k = strv(&row["system_id"]);
        let a = &attrs[k];
        let model = &models[k];
        for (field, token) in [("Max_Time_Allowed", "MT"), ("Time_Limit_Action", "TL")] {
            if !a[token].is_null() {
                u[field] = a[token].clone()
            }
        }
        let mut mandatory = V::Null;
        for key in ["OPTIONAL", "MANDATORY"] {
            if !a[key].is_null() {
                mandatory = j!(matches!(
                    strv(&a[key]).to_lowercase().as_str(),
                    "true" | "yes" | "y" | "1"
                ) == (key == "MANDATORY"))
            }
        }
        let mut criteria = V::Null;
        if ["CA", "CL", "CR"].iter().any(|k| !a[*k].is_null()) {
            let mut extra = a.clone();
            for k in ["CA", "CL", "CR", "MT", "TL", "MANDATORY", "OPTIONAL"] {
                extra.as_object_mut().unwrap().remove(k);
            }
            criteria = j!({
                "completionAction": a["CA"],
                "completionLessonStatus": a["CL"],
                "completionResultStatus": a["CR"],
                "additionalRules": extra
            })
        }
        if !present(&u["Mastery_Score"]) && present(&behavior["mastery_score"]) {
            u["Mastery_Score"] = behavior["mastery_score"].clone()
        }
        u["Descriptor"] = descriptor_index
            .get(k)
            .copied()
            .cloned()
            .unwrap_or_default();
        u["Prerequisites"] = model["rawExpression"].clone();
        u["completionCriteria"] = criteria.clone();
        u["masteryScoreNormalized"] = score(&u["Mastery_Score"]);
        let time = strv(&u["Max_Time_Allowed"]);
        let sec = seconds(time);
        u["maxTimeAllowedNormalized"] = if time.is_empty()
            || sec.abs() >= 9223372036854775808.
            || time.contains(':')
                && (time.split(':').count() > 3 || time.split(':').any(|v| number(v).is_none()))
        {
            V::Null
        } else if sec == 0. {
            j!(0.)
        } else {
            num(&format!("{sec:.9}"))
        };
        u["timeLimitActionNormalized"] = if present(&u["Time_Limit_Action"]) {
            j!(strv(&u["Time_Limit_Action"]).split(',').collect::<Vec<_>>())
        } else {
            j!([])
        };
        u["prerequisiteModel"] = model.clone();
        u["prerequisitesMandatoryOverride"] = mandatory;
        u["prerequisiteOptionalAuIds"] = j!(arr(&model["optionalAuIds"]));
        u["prerequisiteReferencedAuIds"] = j!(arr(&model["referencedAuIds"]));
        u["prerequisitesMandatory"] = j!(model["mandatory"] == true);
        if present(model) {
            parsed.push(j!({
                "assignableUnitId": k,
                "expression": model,
                "completionCriteria": criteria,
                "rawExpression": model["rawExpression"],
                "mandatory": model["mandatory"],
                "optionalAuIds": model["optionalAuIds"],
                "referencedAuIds": model["referencedAuIds"],
                "tokens": values(&model["tokens"],"value"),
                "postfixTokens": values(&model["postfixTokens"],"value")
            }))
        }
        extended |= !u["masteryScoreNormalized"].is_null()
            || !u["maxTimeAllowedNormalized"].is_null()
            || present(&u["timeLimitActionNormalized"]);
        units.push(u)
    }
    let lvl = number(strv(&course["level"])).unwrap_or(1.);
    let mut f = j!({
        "manifest": {
            "course": crs,
            "assignableUnits": units,
            "descriptors": descriptors,
            "courseStructures": structures,
            "prerequisitesTable": pre,
            "objectivesRelationTable": ort,
            "launchUrl": launch
        },
        "assignableUnitChildren": children,
        "assignableUnitIds": ids,
        "assignableUnitNames": units.iter().map(|v|&v["File_Name"]).collect::<Vec<_>>(),
        "objectivesRelationCount": (!ort.is_empty()).then_some(ort.len()),
        "parsedPrerequisites": parsed,
        "prerequisitesEdgeCount": (!pre.is_empty()).then_some(pre.len()),
        "requiresLevel2": !pre.is_empty()||!parsed.is_empty()||extended||lvl>=2.,
        "requiresLevel3": !ort.is_empty()||lvl>=3.
    });
    let advanced = relations(&mut f, &pre, &ort);
    f["requiresLevel4"] = j!(advanced || lvl >= 4.);
    Ok(finish(s, f, vec![]))
}

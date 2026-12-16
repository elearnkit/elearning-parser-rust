use elearning_parser::{Files, parse_package, parse_path, parse_zip};
use std::io::{Cursor, Write};
fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
    for (name, text) in files {
        z.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(text.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}
const MANIFEST: &str = r#"<manifest identifier="m"><metadata><schemaversion>1.2</schemaversion></metadata><organizations><organization identifier="o"><title>Café</title><item identifier="a" identifierref="r"/></organization></organizations><resources><resource identifier="r" href="start.html" scormtype="sco"/></resources></manifest>"#;
#[test]
fn nested_zip() {
    let r = parse_zip(&zip(&[
        ("folder/imsmanifest.xml", MANIFEST),
        ("folder/xAPI.js", ""),
    ]));
    assert_eq!(r.summary["title"], "Café");
    assert_eq!(r.full["metadata"]["xapiEnabled"], true);
    assert_eq!(r.full["valid"], true)
}
#[test]
fn malformed_and_unknown() {
    assert_eq!(parse_zip(b"bad").full["error"], "PARSE");
    assert_eq!(parse_package(&Files::new()).summary["error"], "DETECTION");
    assert!(parse_path("missing-course.zip").is_err())
}
#[test]
fn summary_and_full_distinguish_validation() {
    let text = MANIFEST.replace(
        "</resources>",
        r#"<resource identifier="extra" href="a"/></resources>"#,
    );
    let r = parse_package(&Files::from([("imsmanifest.xml".into(), text)]));
    assert_eq!(r.summary["warnings"][0], "ORPHANED_RESOURCE");
    assert_eq!(r.full["validation"]["warnings"][0]["severity"], "WARNING");
    assert!(!r.failed())
}
#[test]
fn invalid_csv() {
    let r = parse_zip(&zip(&[
        ("c.crs", "[course]\ncourse_title=Navigation\ncourse_id=c"),
        ("c.au", "system_id,file_name\nu,index.html"),
        ("c.des", "system_id\nu"),
        ("c.cst", "block,member\nROOT,u"),
        ("c.pre", "source,target\nu,\"unclosed"),
    ]));
    assert_eq!(r.full["error"], "PARSE")
}
#[test]
fn repeated_invalid_score() {
    let text=MANIFEST.replace("</metadata>","<lom><technical><ScormEnginePackageProperties><behavior thresholdScoreForCompletion=\"NaN\"/><behavior thresholdScoreForCompletion=\"0.1\"/></ScormEnginePackageProperties></technical></lom></metadata>");
    assert!(parse_package(&Files::from([("imsmanifest.xml".into(), text)])).failed())
}
#[test]
fn cli_exit_status() {
    let file = std::env::temp_dir().join(format!("elk-{}.zip", std::process::id()));
    std::fs::write(&file, zip(&[("imsmanifest.xml", MANIFEST)])).unwrap();
    for summary in [true, false] {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_elearning-parser"));
        if summary {
            cmd.arg("--summary");
        }
        let output = cmd.arg(&file).output().unwrap();
        assert!(output.status.success());
        let r = parse_path(&file).unwrap();
        assert_eq!(
            String::from_utf8(output.stdout).unwrap().trim_end(),
            if summary {
                r.summary_json()
            } else {
                r.full_json()
            }
        );
    }
    std::fs::remove_file(file).unwrap()
}

#[test]
fn split_title_and_padded_default_match_java() {
    let xml=MANIFEST.replace("<organizations>","<organizations default=\"b\"><organization identifier=\"first\"><title>First<!-- split --> course</title><item identifier=\"i\" identifierref=\"r\"><masteryscore>77</masteryscore></item></organization>").replace("identifier=\"o\"","identifier=\" b \"");
    let r = parse_package(&Files::from([("imsmanifest.xml".into(), xml)]));
    assert_eq!(r.summary["title"], "First course");
    assert_eq!(r.summary["errors"][0], "SCORM12_INVALID_DEFAULT_ORG");
    assert_eq!(
        r.full["metadata"]["masteryScores"]["i"].as_f64(),
        Some(77.0)
    );
}
#[test]
fn invalid_duration_and_padded_external_reference() {
    let course = |extra: &str| {
        parse_package(&Files::from([("imsmanifest.xml".into(),MANIFEST.replace("</metadata>",&format!("{extra}</metadata>"))),("lom.xml".into(),"<lom><general><description><string>External</string></description></general></lom>".into())]))
    };
    assert_eq!(
        course("<lom><technical><duration><duration>-1:00</duration></duration></technical></lom>")
            .full["error"],
        "PARSE"
    );
    assert_eq!(
        course("<lom><technical><duration><duration>-PT1H</duration></duration></technical></lom>")
            .full["error"],
        "PARSE"
    );
    let r = course("<location> lom.xml </location>");
    assert!(r.summary["description"].is_null());
    assert!(r.full["metadata"]["manifest"]["metadata"]["lom"].is_null());
}
#[test]
fn csv_rejects_junk_after_closing_quote() {
    let r = parse_zip(&zip(&[
        ("c.crs", "[course]\ncourse_title=Navigation\ncourse_id=c"),
        ("c.au", "system_id,file_name\nu,index.html"),
        ("c.des", "system_id\nu"),
        ("c.cst", "block,member\nROOT,u"),
        ("c.pre", "source,target\nu,\"v\"x"),
    ]));
    assert_eq!(r.full["error"], "PARSE");
}

#[test]
fn organization_matching_is_case_sensitive_in_both_editions() {
    for edition in ["1.2", "2004 4th Edition"] {
        let text=MANIFEST.replace("1.2",edition).replace("<organizations>",r#"<organizations default="o"><Organization identifier="wrong"><title>Wrong</title><item identifier="x" identifierref="other"/></Organization>"#).replace("</resources>",r#"<resource identifier="other" href="wrong.html" scormtype="asset"/></resources>"#);
        let r = parse_package(&Files::from([("imsmanifest.xml".into(), text)]));
        assert_eq!(r.summary["title"], "Café");
        assert_eq!(r.summary["launchUrl"], "start.html");
        let orgs = r.full["metadata"]["manifest"]["organizations"]["organizationList"]
            .as_array()
            .unwrap();
        assert_eq!(orgs.len(), 1);
        assert_eq!(orgs[0]["items"][0]["identifier"], "a");
        assert_eq!(r.summary["warnings"][0], "ORPHANED_RESOURCE");
    }
}

#[test]
fn manifest_identifier_is_exact_in_2004() {
    let xml = MANIFEST
        .replace("1.2", "2004 2nd Edition")
        .replace("\"m\"", "\" o \"");
    let result = parse_package(&Files::from([("imsmanifest.xml".into(), xml)]));
    assert_eq!(result.full["metadata"]["manifest"]["identifier"], " o ");
    assert_eq!(result.summary["errors"], serde_json::json!([]));
    assert_eq!(result.full["validation"]["errors"], serde_json::json!([]));
}

#[test]
fn non_utf8_xml_only_matters_when_consumed() {
    let course = |manifest: &str| {
        let mut writer = zip::ZipWriter::new(Cursor::new(vec![]));
        for (path, bytes) in [
            ("imsmanifest.xml", manifest.as_bytes()),
            ("notes.xml", b"<notes>\xe9</notes>".as_slice()),
        ] {
            writer
                .start_file(path, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        parse_zip(&writer.finish().unwrap().into_inner())
    };
    let result = course(MANIFEST);
    assert_eq!(result.full["valid"], true);
    assert_eq!(result.summary["title"], "Café");
    let linked = MANIFEST.replace("</metadata>", "<location>notes.xml</location></metadata>");
    assert_eq!(course(&linked).full["error"], "PARSE");
}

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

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
fn unicode_package_folder_and_root_files() {
    let nested = parse_zip(&zip(&[
        ("課程/imsmanifest.xml", MANIFEST),
        ("課程/xAPI.js", ""),
    ]));
    assert_eq!(nested.summary["title"], "Café");
    assert_eq!(nested.full["metadata"]["xapiEnabled"], true);
    let mixed = parse_zip(&zip(&[
        ("assets/file.txt", ""),
        ("imsmanifest.xml", MANIFEST),
    ]));
    assert_eq!(mixed.summary["title"], "Café");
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
    for reference in [
        r#"<metadata location="notes.xml"/>"#,
        "<metadata><location>notes.xml</location></metadata>",
    ] {
        let ignored = MANIFEST.replace(
            "</manifest>",
            &format!("<extension>{reference}</extension></manifest>"),
        );
        assert_eq!(course(&ignored).full, result.full);
    }
    let linked = MANIFEST.replace("</metadata>", "<location>notes.xml</location></metadata>");
    assert_eq!(course(&linked).full["error"], "PARSE");
}

#[test]
fn custom_storage() {
    use elearning_parser::{FileAccess, parse_access};
    use std::io::{self, Read};
    struct Provider(usize);
    impl FileAccess for Provider {
        fn root(&self) -> &str {
            "bucket/course"
        }
        fn list_files(&self, _: &str) -> io::Result<Vec<String>> {
            Ok(vec!["imsmanifest.xml".into(), "unused.xml".into()])
        }
        fn file_exists(&self, name: &str) -> io::Result<bool> {
            Ok(matches!(name, "imsmanifest.xml" | "unused.xml"))
        }
        fn open(&mut self, name: &str) -> io::Result<Box<dyn Read + '_>> {
            assert_eq!(name, "imsmanifest.xml");
            self.0 += 1;
            if self.0 == 1 {
                Ok(Box::new(MANIFEST.as_bytes()))
            } else {
                Ok(Box::new(io::repeat(0)))
            }
        }
    }
    let mut access = Provider(0);
    assert_eq!(access.full_path("a"), "bucket/course/a");
    assert_eq!(access.full_path("/a"), "a");
    let batch = access
        .file_exists_batch(&["imsmanifest.xml", "missing"])
        .unwrap();
    assert!(batch["imsmanifest.xml"] && !batch["missing"]);
    assert_eq!(
        parse_access(&mut access).unwrap().full_json(),
        parse_package(&Files::from([("imsmanifest.xml".into(), MANIFEST.into())])).full_json()
    );
    assert!(parse_access(&mut access).unwrap().failed());
}

#[test]
fn independent_operations() {
    use elearning_parser::{
        ParserOptions, detect_module_type, parse_only_json, parse_package_with_options,
        validate_package_json,
    };
    let partial = Files::from([
        ("cmi5.xml".into(), "<broken".into()),
        ("tincan.xml".into(), "".into()),
    ]);
    assert_eq!(detect_module_type(&partial), Some("CMI5"));
    assert_eq!(
        detect_module_type(&Files::from([
            ("a.au".into(), "".into()),
            ("a.crs".into(), "".into())
        ])),
        Some("AICC")
    );
    assert_eq!(detect_module_type(&Files::new()), None);
    let files = Files::from([("imsmanifest.xml".into(), MANIFEST.into())]);
    let options = ParserOptions {
        max_manifest_size: Some(MANIFEST.len()),
        ..Default::default()
    };
    let full = parse_package_with_options(&files, options).full;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&parse_only_json(&files, options)).unwrap(),
        full["metadata"]
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&validate_package_json(&files, options)).unwrap(),
        full["validation"]
    );
    assert!(
        parse_package_with_options(
            &files,
            ParserOptions {
                max_manifest_size: Some(MANIFEST.len() - 1),
                ..options
            }
        )
        .failed()
    );
}

#[test]
fn registry_behavior() {
    use elearning_parser::{FileAccess, ParserOptions, ParserRegistry};
    use std::io::{self, Read};
    struct Access;
    impl FileAccess for Access {
        fn root(&self) -> &str {
            "store"
        }
        fn list_files(&self, _: &str) -> io::Result<Vec<String>> {
            Ok(vec!["cmi5.xml".into(), "tincan.xml".into()])
        }
        fn file_exists(&self, path: &str) -> io::Result<bool> {
            Ok(path == "custom")
        }
        fn open(&mut self, _: &str) -> io::Result<Box<dyn Read + '_>> {
            panic!("unnecessary open")
        }
    }
    let mut r = ParserRegistry::default();
    let mut a = Access;
    let opt = ParserOptions {
        max_manifest_size: Some(42),
        ..Default::default()
    };
    assert_eq!(
        r.plugins().iter().map(|p| p.priority).collect::<Vec<_>>(),
        [100, 90, 80, 40]
    );
    let first = r.register_detector("first", 101, |a| {
        Ok(a.file_exists("custom")?.then(|| "CUSTOM".into()))
    });
    let second = r.register_detector("second", 101, |_| Ok(Some("OTHER".into())));
    let skip = r.register_detector("skip", 102, |_| Ok(None));
    assert_eq!(r.detect(&mut a, opt).unwrap(), "CUSTOM");
    assert!(r.parse_json(&mut a, opt).is_err());
    r.register_parser("CUSTOM", |_, _| Ok("old".into()));
    r.register_parser("CUSTOM", |a, o| {
        Ok(serde_json::json!([a.root(), o.max_manifest_size]).to_string())
    });
    assert_eq!(r.parse_json(&mut a, opt).unwrap(), r#"["store",42]"#);
    assert!(r.unregister_parser("CUSTOM"));
    assert!(!r.unregister_parser("CUSTOM"));
    assert!(r.unregister_detector(&first));
    assert!(!r.unregister_detector(&first));
    assert_eq!(r.detect(&mut a, opt).unwrap(), "OTHER");
    r.unregister_detector(&second);
    r.unregister_detector(&skip);
    r.unregister_parser("CMI5");
    assert!(r.parse_json(&mut a, opt).is_err());
    let cmi = r.plugins()[1].clone();
    r.unregister_detector(&cmi);
    assert_eq!(r.detect(&mut a, opt).unwrap(), "XAPI");
    assert_eq!(
        ParserRegistry::default().detect(&mut a, opt).unwrap(),
        "CMI5"
    );
    for p in r.plugins().to_vec() {
        r.unregister_detector(&p);
    }
    assert!(r.detect(&mut a, opt).is_err());
    r.register_detector("broken", 200, |_| Err(io::Error::other("provider failure")));
    assert_eq!(
        r.detect(&mut a, opt).unwrap_err().to_string(),
        "provider failure"
    );
}

#[test]
fn bounded_cache() {
    use elearning_parser::{CachedFileAccess, FileAccess};
    use std::io::{self, Read};
    struct Store(u8);
    impl FileAccess for Store {
        fn list_files(&self, _: &str) -> io::Result<Vec<String>> {
            Ok(vec!["file".into()])
        }
        fn file_exists(&self, _: &str) -> io::Result<bool> {
            Ok(false)
        }
        fn open(&mut self, _: &str) -> io::Result<Box<dyn Read + '_>> {
            self.0 += 1;
            if self.0 == 1 {
                return Err(io::Error::other("read failed"));
            }
            Ok(Box::new(&b"abc"[..]))
        }
    }
    let mut source = Store(0);
    {
        let mut cache = CachedFileAccess::with_limits(&mut source, 2, 3);
        assert!(cache.open("file").is_err());
        cache.open("file").unwrap().read_exact(&mut [0; 1]).unwrap();
        for _ in 0..2 {
            assert_eq!(
                io::read_to_string(cache.open("file").unwrap()).unwrap(),
                "abc"
            );
        }
        assert!(!cache.file_exists("missing").unwrap());
        assert!(!cache.file_exists("missing").unwrap());
        assert_eq!(cache.statistics().hits, 2);
        cache.list_files("").unwrap();
        assert_eq!(cache.statistics().bytes, 0);
        cache.clear_caches();
        assert_eq!(cache.statistics().entries, 0);
    }
    assert_eq!(source.0, 3);
    let mut small = CachedFileAccess::with_limits(&mut source, 2, 2);
    assert_eq!(
        io::read_to_string(small.open("file").unwrap()).unwrap(),
        "abc"
    );
    assert_eq!(small.statistics().entries, 0);
}

#[test]
fn detection_respects_root_filenames() {
    use elearning_parser::detect_module_type;
    for name in ["IMSManifest.xml", "CMI5.XML", "TinCan.xml"] {
        let files = Files::from([(name.into(), MANIFEST.into())]);
        assert_eq!(detect_module_type(&files), None);
        assert_eq!(parse_package(&files).full["error"], "DETECTION");
    }
    let files = Files::from([
        ("tincan.xml".into(), String::new()),
        ("sub/m.au".into(), String::new()),
        ("sub/m.crs".into(), String::new()),
    ]);
    assert_eq!(detect_module_type(&files), Some("XAPI"));
}

#[test]
fn exact_external_location_in_root_and_component_metadata() {
    for (path, attr, child) in [
        ("lom.xml", r#"location="lom.xml""#, ""),
        (" lom.xml", r#"LOCATION=" lom.xml""#, ""),
        (
            " lom.xml",
            r#"location="ignored.xml""#,
            "<location> lom.xml</location>",
        ),
    ] {
        let component = MANIFEST.replace("1.2", "2004 4th Edition").replace(
            "<title>",
            &format!("<metadata {attr}>{child}</metadata><title>"),
        );
        let root = MANIFEST.replace("<metadata>", &format!("<metadata {attr}>{child}"));
        for manifest in [root, component] {
            let lom =
                "<lom><general><title><string>External title</string></title></general></lom>";
            let files = Files::from([
                ("imsmanifest.xml".into(), manifest.clone()),
                (path.into(), lom.into()),
            ]);
            let expected = parse_package(&files).full_json();
            assert!(expected.contains("External title"), "{expected}");
            let data = zip(&[
                ("imsmanifest.xml", &manifest),
                (path, lom),
                ("ignored.xml", "bad"),
            ]);
            assert_eq!(parse_zip(&data).full_json(), expected);
        }
    }
}

#[test]
fn fourth_edition_preserves_authored_attributes() {
    let source = r#"<manifest identifier="m" xmlns:imsss="http://www.imsglobal.org/xsd/imsss"
    xmlns:adlcp="http://www.adlnet.org/xsd/adlcp_v1p3">
  <metadata><schemaversion>2004 4th Edition</schemaversion></metadata>
  <organizations default="o"><organization identifier="o"><title>Demo</title>
    <item identifier="a" identifierref="r">
      <adlcp:data><adlcp:map targetID="notes" readSharedData="0"/></adlcp:data>
      <imsss:sequencing>
        <imsss:sequencingRules><imsss:preConditionRule>
          <imsss:ruleConditions><imsss:ruleCondition condition="always"/></imsss:ruleConditions>
          <imsss:ruleAction action="skip"/>
        </imsss:preConditionRule></imsss:sequencingRules>
        <imsss:limitConditions attemptAbsoluteDurationLimit="P1M"/>
      </imsss:sequencing>
    </item>
  </organization></organizations>
  <resources><resource identifier="r" href="start.html" adlcp:scormType="sco"/></resources>
</manifest>"#;
    let report = parse_package(&Files::from([("imsmanifest.xml".into(), source.into())]));
    let metadata = &report.full["metadata"];
    let item = &metadata["manifest"]["organizations"]["organizationList"][0]["items"][0];
    let map = &item["data"]["mapList"][0];
    assert_eq!(
        map.get("authoredWriteSharedData"),
        Some(&serde_json::Value::Null)
    );
    assert_eq!(map["effectiveWriteSharedData"], true);
    assert_eq!(map["authoredReadSharedData"], false);
    let seq = &item["sequencing"];
    let group = &seq["sequencingRules"]["preConditionRules"][0]["ruleConditions"];
    assert_eq!(
        group.get("authoredConditionCombination"),
        Some(&serde_json::Value::Null)
    );
    assert_eq!(group["effectiveConditionCombination"], "all");
    let limits = &seq["limitConditions"];
    assert_eq!(limits["authoredAttemptAbsoluteDurationLimit"], "P1M");
    assert_eq!(limits["attemptAbsoluteDurationLimit"], 0.0);
    assert!(!report.full_json().contains("SEQUENCING_LIMIT_CONDITIONS"));
}

#[test]
fn threshold_provenance_and_objective_families() {
    let source = r#"<manifest identifier="m" xmlns="http://www.imsglobal.org/xsd/imscp_v1p1"
    xmlns:imsss="http://www.imsglobal.org/xsd/imsss"
    xmlns:adlseq="http://www.adlnet.org/xsd/adlseq_v1p3"
    xmlns:adlcp="http://www.adlnet.org/xsd/adlcp_v1p3">
  <metadata><schemaversion>2004 4th Edition</schemaversion></metadata>
  <organizations default="o"><organization identifier="o"><title>Demo</title>
    <item identifier="a" identifierref="r">
      <adlcp:completionThreshold completedByMeasure="0" minProgressMeasure="0.50001"
          progressWeight="0.5000">0.9</adlcp:completionThreshold>
      <imsss:sequencing IDRef="s">
        <imsss:sequencingRules/>
        <imsss:objectives><imsss:primaryObjective objectiveID="p">
          <imsss:minNormalizedMeasure>-0.50000000000000001</imsss:minNormalizedMeasure>
          <imsss:mapInfo targetObjectiveID="urn:a%20b" readSatisfiedStatus="0"/>
        </imsss:primaryObjective></imsss:objectives>
        <adlseq:objectives><adlseq:objective objectiveID="p">
          <adlseq:mapInfo targetObjectiveID="urn:a%09b" writeRawScore="1"/>
        </adlseq:objective></adlseq:objectives>
      </imsss:sequencing>
    </item>
  </organization></organizations>
  <resources><resource identifier="r" type="webcontent" href="start.html" adlcp:scormType="sco"/></resources>
  <imsss:sequencingCollection><imsss:sequencing ID="s">
    <imsss:rollupRules objectiveMeasureWeight="0.50000000000000001"/>
  </imsss:sequencing></imsss:sequencingCollection>
</manifest>"#;
    let report = parse_package(&Files::from([("imsmanifest.xml".into(), source.into())]));
    let manifest = &report.full["metadata"]["manifest"];
    let item = &manifest["organizations"]["organizationList"][0]["items"][0];
    let threshold = &item["completionThreshold"];
    assert_eq!(threshold["authoredCompletedByMeasure"], false);
    assert_eq!(threshold["completedByMeasure"], false);
    assert_eq!(threshold["authoredMinProgressMeasure"], "0.50001");
    assert_eq!(threshold["authoredProgressWeight"], "0.5000");
    assert_eq!(threshold["authoredText"], "0.9");
    let seq = &item["sequencing"];
    assert!(seq["sequencingRules"].is_object());
    assert!(seq["rollupRules"].is_null());
    let definition = &manifest["sequencingCollection"]["sequencingList"][0];
    assert_eq!(
        definition["rollupRules"]["authoredObjectiveMeasureWeight"],
        "0.50000000000000001"
    );
    let primary = &seq["objectives"]["primaryObjective"];
    assert_eq!(
        primary["authoredMinNormalizedMeasure"],
        "-0.50000000000000001"
    );
    let base = &primary["mapInfo"][0];
    let adl = &seq["adlObjectives"]["objectiveList"][0]["mapInfoList"][0];
    assert_eq!(base["readSatisfiedStatus"], false);
    assert_eq!(adl["writeRawScore"], true);
    assert_ne!(
        base["authoredTargetObjectiveID"],
        adl["authoredTargetObjectiveID"]
    );
}

#[test]
fn fourth_edition_external_metadata_after_mixed_threshold() {
    let manifest = MANIFEST
        .replace("1.2", "2004 4th Edition")
        .replace("</metadata>", "<location>lom.xml</location></metadata>")
        .replace(
            r#"identifierref="r"/>"#,
            r#"identifierref="r"><completionThreshold completedByMeasure="false">ignored</completionThreshold></item>"#,
        );
    let lom = "<lom><general><title><string>External title</string></title></general></lom>";
    let expected = parse_package(&Files::from([
        ("imsmanifest.xml".into(), manifest.clone()),
        ("lom.xml".into(), lom.into()),
    ]))
    .full_json();
    assert!(expected.contains("External title"), "{expected}");
    let data = zip(&[("imsmanifest.xml", &manifest), ("lom.xml", lom)]);
    assert_eq!(parse_zip(&data).full_json(), expected);
}

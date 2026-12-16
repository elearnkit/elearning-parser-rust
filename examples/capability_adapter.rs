use elearning_parser::{Files, detect_module_type, parse_only_json, validate_package_json};
use std::io;

fn main() -> io::Result<()> {
    for line in io::stdin().lines() {
        let files: Files = serde_json::from_str(&line?)?;
        let result = (
            detect_module_type(&files),
            parse_only_json(&files, Default::default()),
            validate_package_json(&files, Default::default()),
        );
        println!("{}", serde_json::to_string(&result)?);
    }
    Ok(())
}

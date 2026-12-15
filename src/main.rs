use elearning_parser::parse_path;
use std::io::{self, BufRead, Write};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let usage = "Usage: elearning-parser [--summary] ZIP_OR_DIRECTORY";
    let (path, short) = match args.as_slice() {
        [a] if a == "--adapter" => {
            let mut out = io::stdout().lock();
            for line in io::stdin().lock().lines() {
                let r: serde_json::Value = serde_json::from_str(&line?)?;
                let v = parse_path(r["path"].as_str().ok_or("missing path")?)?;
                writeln!(
                    out,
                    "{}",
                    match r["protocol"].as_u64() {
                        Some(3) => v.summary_json(),
                        Some(4) => v.full_json(),
                        _ => return Err("unsupported protocol".into()),
                    }
                )?;
                out.flush()?;
            }
            return Ok(());
        }
        [a] if a == "--help" => {
            println!("{usage}");
            return Ok(());
        }
        [path] => (path, false),
        [a, path] if a == "--summary" => (path, true),
        _ => return Err(usage.into()),
    };
    let r = parse_path(path)?;
    println!(
        "{}",
        if short {
            r.summary_json()
        } else {
            r.full_json()
        }
    );
    if r.full["valid"] != true {
        std::process::exit(1)
    }
    Ok(())
}

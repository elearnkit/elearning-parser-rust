# eLearning Parser for Rust

Parse SCORM 1.2, SCORM 2004, AICC, cmi5 and Tin Can packages without running course code.
The Rust library, CLI, browser WebAssembly module and C ABI share one parser.

## Rust

```sh
cargo add elearning-parser
```

```rust
let report = elearning_parser::parse_path("course.zip")?;
println!("{}", report.full_json());
# Ok::<(), std::io::Error>(())
```

Use `parse_zip(&bytes)` for an in-memory ZIP, or `parse_package(&files)` for a map of
package-relative paths to UTF-8 metadata. Use `full_json()` for the complete JSON record
defined by the [shared specification](https://github.com/elearnkit/elearning-parser-spec),
including nested metadata and validation results. Keep the returned string for exact
comparisons because re-encoding can change decimal scale or key order.
`summary_json()` returns the smaller protocol 3 response.

For SCORM 2004 fourth edition, the full manifest adds nullable authored
attributes and effective values. Use `effectiveWriteSharedData` on each map,
`effectiveConditionCombination` on each condition group and
`authoredAttemptAbsoluteDurationLimit` on limit conditions. A null authored
value means omission. Missing keys indicate unavailable evidence. The original
fields retain legacy defaults and numeric seconds. Strict draft 8 consumers
can use the parser specification's `runner/draft8.py` filter.

Draft 10 adds nullable authored strings for the original threshold text,
decimal controls and objective map targets. The nullable boolean
`authoredCompletedByMeasure` distinguishes false from omission. Use
`authoredTargetObjectiveID` for exact identity. Only IMS maps supply
satisfaction and normalized measure. Only ADL maps supply completion, progress
and score fields. Keep local and referenced groups separate, including empty
objects. See the parser specification's `specification/contract.md` for the
field map and `runner/draft9.py` for the previous wire shape.

## CLI

Install with `cargo install elearning-parser --locked` or download the
[native archive](https://github.com/elearnkit/elearning-parser-rust/releases/latest).
Choose macOS arm64 for Apple Silicon, macOS x86_64 for Intel, Linux arm64 or x86_64 (glibc), or Windows x86_64 (MSVC). Verify the archive against `SHA256SUMS`.
Run `elearning-parser course.zip` or `elearning-parser --summary ./course`.
The CLI emits JSON and exits with status 1 for validation or parse failure.
Filesystem and usage errors go to stderr. The batch adapter emits one response per valid request, including parse failures.
Filesystem errors, malformed requests and unsupported protocols terminate the batch.

## Browser

Extract the web archive from the same release. Serve the page and pkg directory together over HTTP.
The file stays on the device.

```html
<input type="file" accept=".zip">
<pre></pre>
<script type="module">
  import init, { parseZip } from './pkg/elearning_parser.js';
  await init();
  document.querySelector('input').onchange = async event => {
    const file = event.target.files[0];
    if (file) document.querySelector('pre').textContent =
      parseZip(new Uint8Array(await file.arrayBuffer()), false);
  };
</script>
```

Pass true for the summary. Use a Web Worker for large packages.

## C and C++

Include [elearning_parser.h](include/elearning_parser.h) and link with
`-lelearning_parser`. Each native archive includes a header and static and shared libraries. Windows also includes the DLL import library.
On macOS link the dylib with an rpath such as `-Wl,-rpath,@executable_path`
when shipping the library beside the executable. The dylib is ad hoc signed.
Call `elk_parse_zip(data, length, 4)` with readable bytes and release the returned
UTF-8 JSON with `elk_free`. Protocol 3 requests a summary. Null indicates an ABI failure.
See [the consumer](tests/consumer.c).

## Limits and checks

ZIP input supports stored and deflated entries and a single common wrapper folder.
The file readers cap decoded metadata at 16 MiB and 32,768 entries. ZIPs may contain up to
100,000 entries. XML has depth and node limits. These are implementation limits.
No files are extracted or remote URLs fetched.

Run `cargo test --locked` and `./scripts/check-parser-spec.sh ../elearning-parser-spec`
after installing the specification's Python requirements. CI pins the
[shared contract](https://github.com/elearnkit/elearning-parser-spec/tree/18a0cb26541ab2b2a072f55dd43adff56cfa0acd).
On Linux run `./scripts/test-interfaces.sh ../elearning-parser-spec` with a C compiler,
the wasm32-unknown-unknown target, wasm-bindgen-cli 0.2.130, Node, Playwright 1.66.0 and Chromium.
The test selects each ZIP offline and compares both responses against the native CLI.

Apache-2.0. See LICENSE and NOTICE.

## Caller-provided storage

Implement `FileAccess` and pass a mutable borrow to `parse_access`. Return package-relative
names from `list_files("")` and a fresh reader from `open`. The result is an
`io::Result<Report>`. Call `full_json()` on the report for complete metadata and
validation. The [recording example](examples/storage_adapter.rs) uses in-memory bytes.

## Independent parser operations

Call `detect_module_type(&files)`, `parse_only_json(&files, options)` or
`validate_package_json(&files, options)`. The JSON functions preserve complete
fatal errors. `ParserOptions::default()` preserves existing behavior.
Use `max_manifest_size` for an XML manifest byte limit. For SCORM,
`parse_access_with_options` uses the provider's optional `total_size()` when
`calculate_module_size` is true. Unknown size remains -1.

## Custom detectors, parsers and caching

Create a `ParserRegistry` per application configuration. Higher priorities run
first. The default SCORM detector has priority 100. Return `Ok(None)` to decline.

```rust,ignore
use elearning_parser::{CachedFileAccess, FileAccess, ParserRegistry};

let mut registry = ParserRegistry::default();
let token = registry.register_detector("Vendor", 110, |files| {
    Ok(files.file_exists("vendor.json")?.then(|| "VENDOR".into()))
});
registry.register_parser("VENDOR", parse_vendor_json);
let mut cached = CachedFileAccess::new(&mut provider);
let json = registry.parse_json(&mut cached, Default::default())?;
registry.unregister_detector(&token);
registry.unregister_parser("VENDOR");
```

Here `provider` implements `FileAccess` and `parse_vendor_json(files, options)`
returns `io::Result<String>`. The cache holds up to 128 entries and 16 MiB
of body data by default. Inspect `cached.statistics()` and call
`cached.clear_caches()` when the package changes.

## Release provenance

For releases built with the attestation workflow, verify a downloaded CLI,
C library or WebAssembly archive with GitHub CLI before unpacking it.
The same command accepts the published `.crate` file from crates.io.

```sh
gh attestation verify elearning-parser-linux-x86_64.tar.gz --repo elearnkit/elearning-parser-rust
```

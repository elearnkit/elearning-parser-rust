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
package-relative paths to UTF-8 metadata. Use `full_json()` for Java-compatible wire
bytes, including decimal scale and nested validation. Re-encoding a JSON value may change them.
`summary_json()` returns the smaller protocol 3 response.

## CLI

Install with `cargo install elearning-parser --locked` or download the
[Linux x86-64 archive](https://github.com/elearnkit/elearning-parser-rust/releases/latest).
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
`-lelearning_parser`. The Linux archive contains both static and shared libraries.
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
[shared contract](https://github.com/elearnkit/elearning-parser-spec/tree/1900f5ac8ccf30513fb7605016f533f01ea55d19).
On Linux run `./scripts/test-interfaces.sh ../elearning-parser-spec` with a C compiler,
the wasm32-unknown-unknown target, wasm-bindgen-cli 0.2.130, Node, Playwright 1.66.0 and Chromium.
The test selects each ZIP offline and compares both responses against the native CLI.

Apache-2.0. See LICENSE and NOTICE.

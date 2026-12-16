import { chromium } from 'playwright';
import { readdirSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import assert from 'node:assert/strict';

const browser = await chromium.launch();
try {
  const page = await browser.newPage();
  const unexpected = [];
  await page.route('**/*', route => {
    switch (route.request().url()) {
      case 'https://test.invalid/':
        return route.fulfill({ contentType: 'text/html', body: '<input type="file" accept=".zip">' });
      case 'https://test.invalid/elearning_parser.js':
        return route.fulfill({ contentType: 'text/javascript', path: 'pkg/elearning_parser.js' });
      case 'https://test.invalid/elearning_parser_bg.wasm':
        return route.fulfill({ contentType: 'application/wasm', path: 'pkg/elearning_parser_bg.wasm' });
      default:
        unexpected.push(route.request().url());
        return route.abort();
    }
  });
  await page.goto('https://test.invalid/');
  await page.evaluate(async () => {
    const { default: init, parseZip } = await import('/elearning_parser.js');
    await init();
    document.querySelector('input').onchange = event => {
      window.result = event.target.files[0].arrayBuffer().then(buffer => {
        const bytes = new Uint8Array(buffer);
        return [parseZip(bytes, true), parseZip(bytes, false)];
      });
    };
  });
  await page.context().setOffline(true);
  const dir = process.argv[2];
  const files = readdirSync(dir).filter(s => s.endsWith('.zip'));
  assert(files.length);
  for (const file of files) {
    const path = dir + '/' + file;
    const input = [3, 4].map(protocol => JSON.stringify({ protocol, path }) + '\n').join('');
    const expected = execFileSync('target/release/elearning-parser', ['--adapter'], { input, encoding: 'utf8' });
    const c = execFileSync('target/consumer', [path], { encoding: 'utf8' });
    assert.equal(c, expected, file + ' C ABI');
    await page.locator('input').setInputFiles(path);
    const records = await page.evaluate(() => window.result);
    assert.equal(records.join('\n') + '\n', expected, file + ' WebAssembly');
  }
  assert.deepEqual(unexpected, []);
  console.log(files.length + ' archives matched the CLI in C and offline Chromium, both protocols.');
} finally {
  await browser.close();
}

'use strict';
// These fixtures exercise the shipped package verifier. Actual Babel lowering,
// ES5 parsing and platform assembly run in the admitted target package job.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const crypto = require('node:crypto');
const { verifyPackageScripts, POLICY, TOOLS, PLATFORMS } =
  require('../tools/transpile-common-scripts.cjs');
const sha = body => crypto.createHash('sha256').update(body).digest('hex');
const json = value => Buffer.from(JSON.stringify(value, null, 2) + '\n');
const STAGE = 'apps/bluefin-smarttv/tools/stage-common.cjs';
const JS = 'device-engine/bluefin-device-engine.js';

function fixture(t) {
  const base = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), 'bluefin-script-proof-'));
  t.after(() => fs.rmSync(base, { recursive: true, force: true }));
  const repo = path.join(base, 'repo'), engine = path.join(base, 'engine'), out = path.join(base, 'scripts');
  for (const root of [repo, engine, out]) fs.mkdirSync(root);
  const write = (root, name, value) => {
    const file = path.join(root, name);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, value);
  };
  const WEB = ['index.html', 'app.js', 'public.js', 'icon.png'];
  const stage = Buffer.from('const WEB = ' + JSON.stringify(WEB) + ';\n');
  write(repo, STAGE, stage);
  const lock = fs.readFileSync(path.join(__dirname, '../vega/package-lock.json'));
  assert.equal(sha(lock), TOOLS.packageLockSha256, 'The fixture must use the real reviewed lock.');
  write(repo, 'apps/bluefin-smarttv/vega/package-lock.json', lock);
  const hlsLicense=Buffer.from('Synthetic HLS license fixture.\n');
  write(repo, 'apps/bluefin-smarttv/vega/HLS-LICENSE.txt', hlsLicense);
  const source = new Map([
    ['apps/bluefin-smarttv/web/app.js', 'const app = () => "app";\n'],
    ['apps/bluefin-smarttv/web/public.js', 'const catalog = () => "public";\n'],
    ['apps/bluefin-smarttv/web/platform.js', 'const platform = () => "browser";\n'],
    ['apps/bluefin-smarttv/platforms/tizen/platform.js', 'const platform = () => "tizen";\n'],
    ['apps/bluefin-smarttv/vizio/platform.js', 'const platform = () => "vizio";\n'],
    ['apps/bluefin-universal/sports-discovery.js', 'const discovery = () => "sports";\n'],
    ['apps/bluefin-universal/media-worker.js', 'const worker = () => "media";\n'],
    ['apps/bluefin-universal/tv-account-platform.js', "export {stopMeshOutput} from './mesh-platform.js';\n"],
    ['apps/bluefin-universal/mesh-platform.js', 'export function stopMeshOutput() {}\n'],
  ]);
  for (const [name, value] of source) write(repo, name, value);
  const engineJs = Buffer.from('const engine = () => "device";\n');
  const wasm = Buffer.from([0, 97, 115, 109, 1, 0, 0, 0]);
  write(engine, 'bluefin-device-engine.js', engineJs);
  write(engine, 'bluefin_universal_bg.wasm', wasm);
  const sourceInputs = ['tv-account-platform.js', 'mesh-platform.js'].map(name => {
    const sourcePath = 'apps/bluefin-universal/' + name, body = Buffer.from(source.get(sourcePath));
    return {path: sourcePath, target: 'snippets/bluefin-universal-0123456789abcdef/' + name,
      bytes: body.length, sha256: sha(body)};
  });
  const original = {
    schema: 1, kind: 'bluefin-tv-device-engine', feature: 'tv-web-host', wasmBindgen: '0.2.126',
    tools: { metro: '0.83.8', babel: '7.29.13', hls: '1.7.4' }, format: 'classic',
    packageLockSha256:sha(lock),
    dependencies:[{name:'hls.js',version:'1.7.4',integrity:JSON.parse(lock).packages['node_modules/hls.js'].integrity,entry:'dist/hls.light.js',entrySha256:sha('fixture HLS source'),licenseSha256:sha(hlsLicense)}],
    requiredExports: ['webTVDeviceContext', 'webDeviceLinks', 'webDeviceLinkCheck', 'webDeviceLinkImage',
      'webDeviceLinkPageExit', 'webQrImage', 'webPeerAudioShare', 'webPeerAudioClose',
      'webPeerAudioCancelPending', 'webTVPeerAudioStream', 'webPeerAudioRegister',
      'webPeerAudioClear', 'webPeerAudioRenew','webTVAccount','webTVAccountStream','webTVAccountCancel'],
    inputs: [{ path: 'bluefin_universal.js', bytes: engineJs.length, sha256: sha(engineJs) },
      {path: sourceInputs[0].target, bytes: sourceInputs[0].bytes, sha256: sourceInputs[0].sha256}],
    sourceInputs,
    transformed: [{ path: 'bluefin_universal.js', sha256: sha(engineJs) },
      ...sourceInputs.map(row => ({path: row.target, sha256: row.sha256}))],
    explicitWasmLocatorReplacements: 1,
    files: [
      { path: 'bluefin-device-engine.js', sha256: sha(engineJs), bytes: engineJs.length },
      { path: 'bluefin_universal_bg.wasm', sha256: sha(wasm), bytes: wasm.length },
    ],
  };
  const originalBody = json(original);
  write(engine, 'device-engine.json', originalBody);
  const manifest = {
    schema: 1, kind: 'bluefin-common-tv-qualified-scripts',
    policy: JSON.parse(JSON.stringify(POLICY)), tools: { ...TOOLS },
    stageSourceSha256: sha(stage), originalEngineManifestSha256: sha(originalBody), platforms: {},
  };
  for (const platform of PLATFORMS) {
    const platformSource = platform === 'tizen' ? 'platforms/tizen/platform.js' :
      platform === 'vizio' ? 'vizio/platform.js' : 'web/platform.js';
    const mappings = [
      ['app.js', 'source', 'apps/bluefin-smarttv/web/app.js'],
      ['public.js', 'source', 'apps/bluefin-smarttv/web/public.js'],
      ['sports-discovery.js', 'source', 'apps/bluefin-universal/sports-discovery.js'],
      ['platform.js', 'source', 'apps/bluefin-smarttv/' + platformSource],
      ['media-worker.js', 'source', 'apps/bluefin-universal/media-worker.js'],
      [JS, 'device-engine', 'bluefin-device-engine.js'],
    ].sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0);
    const files = mappings.map(([name, inputKind, sourcePath]) => {
      const input = inputKind === 'source' ? Buffer.from(source.get(sourcePath)) : engineJs;
      const output = Buffer.from('var fixtureValue = ' + JSON.stringify(name) + ';\n');
      const outputPath = platform + '/' + name;
      write(out, outputPath, output);
      return { path: name, inputKind, sourcePath, sourceBytes: input.length, sourceSha256: sha(input),
        outputPath, bytes: output.length, sha256: sha(output) };
    });
    const transformed = JSON.parse(JSON.stringify(original));
    const engineRow = files.find(row => row.path === JS);
    transformed.files[0] = { path: 'bluefin-device-engine.js', sha256: engineRow.sha256, bytes: engineRow.bytes };
    transformed.syntaxTransform = {
      schema: 1, platform, originalManifestSha256: sha(originalBody),
      originalJavaScriptSha256: sha(engineJs), policySha256: sha(json(POLICY)),
    };
    const body = json(transformed), name = platform + '/device-engine/device-engine.json';
    write(out, name, body);
    manifest.platforms[platform] = {
      files, engineManifest: { path: name, bytes: body.length, sha256: sha(body) },
    };
  }
  const save = () => write(out, 'common-scripts.json', json(manifest));
  save();
  return { base, repo, engine, out, WEB, manifest, original, originalBody, write, save,
    verify: (platform = 'browser', web = WEB) => verifyPackageScripts(repo, engine, platform, out, web) };
}

test('qualified common scripts preserve all original WASM fields and return verified selected bytes', t => {
  const f = fixture(t);
  for (const platform of PLATFORMS) {
    const proof = f.verify(platform);
    assert.equal(proof.files.length, 6);
    assert.equal(proof.manifestSha256, sha(json(f.manifest)));
    assert.deepEqual(proof.files.map(row => row.path), f.manifest.platforms[platform].files.map(row => row.path));
    for (const file of proof.files) {
      assert.equal(file.bytes, file.body.length);
      assert.equal(file.sha256, sha(file.body));
    }
    const engine = JSON.parse(proof.engineManifest.body.toString());
    assert.deepEqual(engine.files[1], f.original.files[1]);
    assert.deepEqual(engine.requiredExports, f.original.requiredExports);
    assert.deepEqual(engine.inputs, f.original.inputs);
    assert.equal(engine.syntaxTransform.platform, platform);
    assert.equal(engine.syntaxTransform.originalManifestSha256, sha(f.originalBody));
  }
});
test('qualified common scripts reject stale account exports and changed HLS provenance', t => {
  for (const [mutate, expected] of [
    [value => { delete value.dependencies; }, /unexpected fields/],
    [value => { value.requiredExports = value.requiredExports.filter(name => name !== 'webTVAccountStream'); }, /Incomplete qualified engine inventory/],
    [value => { value.tools.hls = '1.7.3'; }, /Engine tools/],
    [value => { value.packageLockSha256 = 'a'.repeat(64); }, /engine npm lock/],
    [value => { value.dependencies[0].integrity = 'sha512-substituted'; }, /HLS dependency/],
    [value => { value.dependencies[0].entry = 'dist/unreviewed.js'; }, /HLS dependency/],
    [value => { value.dependencies[0].entrySha256 = ''; }, /HLS dependency/],
    [value => { value.dependencies[0].licenseSha256 = ''; }, /HLS dependency/],
    [value => { value.dependencies[0].extra = true; }, /unexpected fields/],
  ]) {
    const f = fixture(t);mutate(f.original);f.write(f.engine, 'device-engine.json', json(f.original));
    assert.throws(() => f.verify(), expected);
  }
});
test('qualified common scripts reject a changed served source', t => {
  const f = fixture(t);
  f.write(f.repo, 'apps/bluefin-smarttv/web/app.js', 'const changed = true;\n');
  assert.throws(() => f.verify(), /source changed/);
});
test('qualified common scripts reject stale or substituted repository companions', t => {
  for (const name of ['tv-account-platform.js', 'mesh-platform.js']) {
    const f = fixture(t);
    f.write(f.repo, 'apps/bluefin-universal/' + name, 'export const changed = true;\n');
    assert.throws(() => f.verify(), /repository companion source changed/);
  }
  for (const [mutate, expected] of [
    [value => { delete value.sourceInputs; }, /unexpected fields/],
    [value => { value.sourceInputs[1].path = 'apps/bluefin-universal/unreviewed.js'; }, /companion path/],
    [value => { value.sourceInputs[1].target = 'snippets/elsewhere/mesh-platform.js'; }, /companion target/],
    [value => { value.sourceInputs[1].extra = true; }, /unexpected fields/],
    [value => { value.inputs = value.inputs.filter(row => row.path === 'bluefin_universal.js'); }, /bound to its generated snippet/],
  ]) {
    const f = fixture(t); mutate(f.original); f.write(f.engine, 'device-engine.json', json(f.original));
    assert.throws(() => f.verify(), expected);
  }
});
test('qualified common scripts reject a missing served source', t => {
  const f = fixture(t);
  fs.unlinkSync(path.join(f.repo, 'apps/bluefin-universal/sports-discovery.js'));
  assert.throws(() => f.verify(), /ENOENT/);
});
test('qualified common scripts reject an extra stager-served source absent from the proof', t => {
  const f = fixture(t);
  f.write(f.repo, 'apps/bluefin-smarttv/web/new-view.js', 'var view = true;\n');
  assert.throws(() => f.verify('browser', [...f.WEB, 'new-view.js']), /inventory is incomplete/);
});
test('qualified common scripts reject an extra declared source row', t => {
  const f = fixture(t);
  f.manifest.platforms.browser.files.push({ ...f.manifest.platforms.browser.files[0] });
  f.save();
  assert.throws(() => f.verify(), /inventory is incomplete/);
});
test('qualified common scripts reject a changed transformed output', t => {
  const f = fixture(t);
  f.write(f.out, 'browser/public.js', 'var replaced = true;\n');
  assert.throws(() => f.verify(), /transformed script changed/);
});
test('qualified common scripts reject a missing transformed output', t => {
  const f = fixture(t);
  fs.unlinkSync(path.join(f.out, 'browser/public.js'));
  assert.throws(() => f.verify(), /ENOENT/);
});
test('qualified common scripts reject undeclared files and empty directories', t => {
  const f = fixture(t);
  f.write(f.out, 'unexpected.js', 'var extra = true;\n');
  assert.throws(() => f.verify(), /output files/);
  fs.unlinkSync(path.join(f.out, 'unexpected.js'));
  fs.mkdirSync(path.join(f.out, 'unused-directory'));
  assert.throws(() => f.verify(), /output directories/);
});
test('qualified common scripts check unselected platform outputs too', t => {
  const f = fixture(t);
  f.write(f.out, 'tizen/app.js', 'var unexpected = true;\n');
  assert.throws(() => f.verify('browser'), /transformed script changed/);
});
test('qualified common scripts reject a different original engine even when it is internally consistent', t => {
  const f = fixture(t);
  const changed = Buffer.from('var differentEngine = true;\n');
  f.write(f.engine, 'bluefin-device-engine.js', changed);
  f.original.files[0] = { path: 'bluefin-device-engine.js', sha256: sha(changed), bytes: changed.length };
  f.write(f.engine, 'device-engine.json', json(f.original));
  assert.throws(() => f.verify(), /another engine/);
});
test('qualified common scripts reject a rewritten WASM binding in the transformed engine manifest', t => {
  const f = fixture(t);
  const row = f.manifest.platforms.browser.engineManifest;
  const manifest = JSON.parse(fs.readFileSync(path.join(f.out, row.path), 'utf8'));
  manifest.files[1].sha256 = '0'.repeat(64);
  const body = json(manifest);
  f.write(f.out, row.path, body);
  row.bytes = body.length;
  row.sha256 = sha(body);
  f.save();
  assert.throws(() => f.verify(), /outside its script proof/);
});
test('qualified common scripts reject stager drift and weaker syntax policy', t => {
  const f = fixture(t);
  const stage = fs.readFileSync(path.join(f.repo, STAGE));
  f.write(f.repo, STAGE, Buffer.concat([stage, Buffer.from('// changed\n')]));
  assert.throws(() => f.verify(), /stager changed/);
  f.write(f.repo, STAGE, stage);
  f.manifest.policy.forceAllTransforms = false;
  f.save();
  assert.throws(() => f.verify(), /lowering policy/);
});
test('qualified common scripts reject changed lock and unexpected tool metadata', t => {
  const f = fixture(t), name = 'apps/bluefin-smarttv/vega/package-lock.json';
  const lock = fs.readFileSync(path.join(f.repo, name));
  f.write(f.repo, name, Buffer.concat([lock, Buffer.from('\n')]));
  assert.throws(() => f.verify(), /npm lock changed/);
  f.write(f.repo, name, lock);
  f.manifest.tools.unreviewedCompiler = '1.0.0';
  f.save();
  assert.throws(() => f.verify(), /lowering tools/);
});
test('qualified common scripts reject duplicate JSON keys and extra manifest fields', t => {
  const f = fixture(t);
  const raw = json(f.manifest).toString().replace('"schema": 1,', '"schema": 1, "schema": 1,');
  f.write(f.out, 'common-scripts.json', raw);
  assert.throws(() => f.verify(), /canonical package JSON/);
  f.manifest.extra = true;
  f.save();
  assert.throws(() => f.verify(), /unexpected fields/);
});
test('qualified common scripts reject source and output symlink substitution', t => {
  const f = fixture(t), source = path.join(f.repo, 'apps/bluefin-smarttv/web/app.js');
  const saved = fs.readFileSync(source), outside = path.join(f.base, 'outside.js');
  fs.writeFileSync(outside, saved);
  fs.unlinkSync(source);
  fs.symlinkSync(outside, source);
  assert.throws(() => f.verify(), /symlink/);
  fs.unlinkSync(source);
  fs.writeFileSync(source, saved);
  const output = path.join(f.out, 'browser/public.js');
  fs.writeFileSync(outside, fs.readFileSync(output));
  fs.unlinkSync(output);
  fs.symlinkSync(outside, output);
  assert.throws(() => f.verify(), /symlink/);
});
test('qualified common scripts reject redirected output paths and a wrong platform', t => {
  const f = fixture(t);
  assert.throws(() => f.verify('unknown'), /Unknown common-TV platform/);
  f.manifest.platforms.browser.files[0].outputPath = '../outside.js';
  f.save();
  assert.throws(() => f.verify(), /binding is invalid/);
});

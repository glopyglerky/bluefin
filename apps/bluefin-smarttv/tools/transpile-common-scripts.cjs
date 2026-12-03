#!/usr/bin/env node
'use strict';
// Build-only syntax lowering. The admitted job supplies the exact offline npm
// closure. This program neither fetches tools nor supplies runtime polyfills.
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { createRequire } = require('node:module');
const { REQUIRED: ENGINE_REQUIRED } = require('./bundle-device-engine.cjs');

const PLATFORMS = Object.freeze(['tizen', 'webos', 'vizio', 'browser']);
const POLICY = Object.freeze({
  targets: Object.freeze({ chrome: '56' }),
  forceAllTransforms: true,
  modules: false,
  useBuiltIns: false,
  babelrc: false,
  configFile: false,
  ignoreBrowserslistConfig: true,
});
const TOOLS = Object.freeze({
  babel: '7.29.13',
  presetEnv: '7.29.7',
  acorn: '8.19.0',
  packageLockSha256: '1ce287e10902059543f62e053bb88a17eb341f73744c8a2e37855070c825cfd3',
});
const TOOL_PACKAGES = Object.freeze([
  ['@babel/core', TOOLS.babel,
    'sha512-j1nvOQCZYSgp7HLmisnCXFTpVvFODiijQ9QHkORfGKWH6YDtskTEeCJS7eV545GZ9UBzrq0e2xsOd5QQ5PjIqw=='],
  ['@babel/preset-env', TOOLS.presetEnv,
    'sha512-GYzX36n1nsciIb0uyH0GHwxwtNwPQIcpxSeiVLDtG/B7jB5xXgchnmL1f/jCX5o+pwnaDBtO60ONSJhEBJfxYA=='],
  ['acorn', TOOLS.acorn,
    'sha512-oJlA3XiRm7Cyk6qFD2Jn8ak9B7jSy0qy00ADO3+8dpT0LSjFihQYv4C02LFCSYJV3Q37xYwwRy5m+IpIiUzqWw=='],
]);
const STAGE = 'apps/bluefin-smarttv/tools/stage-common.cjs';
const LOCK = 'apps/bluefin-smarttv/vega/package-lock.json';
const MAX_INPUT = 16 * 1024 * 1024;
const MAX_OUTPUT = 32 * 1024 * 1024;
const MAX_MANIFEST = 1024 * 1024;
const MAX_TOTAL = 256 * 1024 * 1024;
const MAX_SCRIPTS = 64;
const HASH = /^[0-9a-f]{64}$/;
const HLS_INTEGRITY = 'sha512-3GlxGdPvT2YHvQYOt+yOzT/DEior/qJVNIylHA77kgeoBTdQQqi70GwefNEUmHQeNGyjC8U62+bruqW/Tpm+tg==';
const ROW_KEYS = ['path', 'inputKind', 'sourcePath', 'sourceBytes', 'sourceSha256',
  'outputPath', 'bytes', 'sha256'];
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex');
const jsonBytes = value => Buffer.from(JSON.stringify(value, null, 2) + '\n');

function object(value, label) {
  if (!value || typeof value !== 'object' || Array.isArray(value) ||
      Object.getPrototypeOf(value) !== Object.prototype) throw Error(label + ' must be an object.');
  return value;
}
function exactKeys(value, keys, label) {
  object(value, label);
  const actual = Object.keys(value).sort(), expected = [...keys].sort();
  if (JSON.stringify(actual) !== JSON.stringify(expected)) throw Error(label + ' has unexpected fields.');
}
function canonicalValue(value) {
  if (Array.isArray(value)) return value.map(canonicalValue);
  if (value && typeof value === 'object') {
    const out = {};
    for (const key of Object.keys(value).sort()) {
      if (['__proto__', 'constructor', 'prototype'].includes(key)) throw Error('Unsafe JSON field.');
      out[key] = canonicalValue(value[key]);
    }
    return out;
  }
  return value;
}
function same(actual, expected, label) {
  if (JSON.stringify(canonicalValue(actual)) !== JSON.stringify(canonicalValue(expected)))
    throw Error(label + ' does not match its binding.');
}
function relative(value) {
  if (typeof value !== 'string' || value.length > 240 ||
      !/^[A-Za-z0-9@][A-Za-z0-9@._/-]*$/.test(value) ||
      value.split('/').some(part => !part || part === '.' || part === '..' || part.startsWith('.')) ||
      path.posix.normalize(value) !== value) throw Error('Unsafe relative package path.');
  return value;
}
function directory(value) {
  const full = path.resolve(value), stat = fs.lstatSync(full);
  if (!stat.isDirectory() || stat.isSymbolicLink() || fs.realpathSync(full) !== full)
    throw Error('Use canonical directories without symlinks.');
  return full;
}
function signature(stat) {
  return [stat.dev, stat.ino, stat.mode, stat.nlink, stat.size, stat.mtimeNs, stat.ctimeNs]
    .map(String).join(':');
}
function regular(root, name, limit) {
  const full = path.join(root, ...relative(name).split('/'));
  if (fs.realpathSync(full) !== full) throw Error('Package inputs must not traverse symlinks.');
  const fd = fs.openSync(full, fs.constants.O_RDONLY | fs.constants.O_NOFOLLOW);
  try {
    const before = fs.fstatSync(fd, { bigint: true });
    if (!before.isFile() || before.size < 0 || before.size > BigInt(limit))
      throw Error('Unexpected package file or size.');
    const body = Buffer.alloc(Number(before.size));
    let offset = 0;
    while (offset < body.length) {
      const count = fs.readSync(fd, body, offset, body.length - offset, offset);
      if (!count) throw Error('Package file was truncated.');
      offset += count;
    }
    if (fs.readSync(fd, Buffer.alloc(1), 0, 1, body.length) !== 0)
      throw Error('Package file grew while reading.');
    const after = fs.fstatSync(fd, { bigint: true });
    const current = fs.lstatSync(full, { bigint: true });
    if (signature(before) !== signature(after) || signature(before) !== signature(current) ||
        current.isSymbolicLink() || fs.realpathSync(full) !== full)
      throw Error('Package file changed while reading.');
    return body;
  } finally { fs.closeSync(fd); }
}
function utf8(body) {
  const text = body.toString('utf8');
  if (!Buffer.from(text, 'utf8').equals(body) || text.includes('\0'))
    throw Error('A script must contain valid UTF-8 without NUL.');
  return text;
}
function canonicalJson(body, label) {
  const value = JSON.parse(utf8(body));
  if (!jsonBytes(value).equals(body)) throw Error(label + ' must use canonical package JSON.');
  return value;
}
function boundedSize(value, limit, label) {
  if (!Number.isSafeInteger(value) || value < 0 || value > limit)
    throw Error(label + ' is outside its bound.');
}
function validateWeb(web) {
  if (!Array.isArray(web) || !web.length || web.length > 128) throw Error('Invalid stage WEB inventory.');
  for (const name of web) relative(name);
  if (new Set(web).size !== web.length || web.some(name => name.includes('/')))
    throw Error('The stage WEB inventory contains duplicate or nested entries.');
  return web;
}
function scriptMappings(web, platform) {
  validateWeb(web);
  if (!PLATFORMS.includes(platform)) throw Error('Unknown common-TV platform.');
  const mappings = web.filter(name => name.endsWith('.js')).map(name => ({
    path: name, inputKind: 'source', sourcePath: 'apps/bluefin-smarttv/web/' + name,
  }));
  const platformSource = platform === 'tizen' ? 'platforms/tizen/platform.js' :
    platform === 'vizio' ? 'vizio/platform.js' : 'web/platform.js';
  mappings.push(
    { path: 'sports-discovery.js', inputKind: 'source',
      sourcePath: 'apps/bluefin-universal/sports-discovery.js' },
    { path: 'platform.js', inputKind: 'source',
      sourcePath: 'apps/bluefin-smarttv/' + platformSource },
    { path: 'media-worker.js', inputKind: 'source',
      sourcePath: 'apps/bluefin-universal/media-worker.js' },
    { path: 'device-engine/bluefin-device-engine.js', inputKind: 'device-engine',
      sourcePath: 'bluefin-device-engine.js' },
  );
  if (mappings.length > MAX_SCRIPTS || new Set(mappings.map(row => row.path)).size !== mappings.length)
    throw Error('The served script inventory contains duplicate entries or exceeds its bound.');
  return mappings.sort((a, b) => a.path < b.path ? -1 : a.path > b.path ? 1 : 0);
}
function extractWeb(babel, stageSource) {
  const ast = babel.parseSync(utf8(stageSource), {
    sourceType: 'script', babelrc: false, configFile: false,
  });
  const declarations = ast.program.body.filter(node => node.type === 'VariableDeclaration')
    .flatMap(node => node.declarations.map(declaration => ({ kind: node.kind, declaration })))
    .filter(row => row.declaration.id.type === 'Identifier' && row.declaration.id.name === 'WEB');
  if (declarations.length !== 1 || declarations[0].kind !== 'const' ||
      declarations[0].declaration.init?.type !== 'ArrayExpression')
    throw Error('The stager must declare one literal top-level const WEB.');
  const elements = declarations[0].declaration.init.elements;
  if (elements.some(node => node?.type !== 'StringLiteral'))
    throw Error('The stage WEB inventory must contain only literal strings.');
  return validateWeb(elements.map(node => node.value));
}
function engineInput(engine, repo, sourceInput = regular) {
  const body = regular(engine, 'device-engine.json', MAX_MANIFEST);
  const manifest = canonicalJson(body, 'The original engine manifest');
  exactKeys(manifest, ['schema', 'kind', 'feature', 'wasmBindgen', 'tools', 'format',
    'packageLockSha256', 'dependencies', 'requiredExports', 'inputs', 'sourceInputs', 'transformed', 'explicitWasmLocatorReplacements', 'files'],
  'The original engine manifest');
  if (manifest.schema !== 1 || manifest.kind !== 'bluefin-tv-device-engine' ||
      manifest.feature !== 'tv-web-host' || manifest.wasmBindgen !== '0.2.126' ||
      manifest.format !== 'classic' || manifest.explicitWasmLocatorReplacements !== 1)
    throw Error('Use the qualified classic TV engine.');
  same(manifest.tools, { metro: '0.83.8', babel: TOOLS.babel, hls: '1.7.4' }, 'Engine tools');
  if (manifest.packageLockSha256 !== TOOLS.packageLockSha256)
    throw Error('The engine npm lock does not match its binding.');
  if (!Array.isArray(manifest.dependencies) || manifest.dependencies.length !== 1)
    throw Error('The engine HLS dependency inventory is invalid.');
  const dependency = manifest.dependencies[0];
  exactKeys(dependency, ['name', 'version', 'integrity', 'entry', 'entrySha256', 'licenseSha256'], 'The engine HLS dependency');
  if (dependency.name !== 'hls.js' || dependency.version !== '1.7.4' ||
      dependency.integrity !== HLS_INTEGRITY || dependency.entry !== 'dist/hls.light.js' ||
      !HASH.test(dependency.entrySha256) || !HASH.test(dependency.licenseSha256))
    throw Error('The engine HLS dependency does not match its binding.');
  if (!Array.isArray(manifest.requiredExports) || !manifest.requiredExports.length ||
      manifest.requiredExports.some(name => typeof name !== 'string' || !/^[A-Za-z][A-Za-z0-9]*$/.test(name)) ||
      new Set(manifest.requiredExports).size !== manifest.requiredExports.length ||
      ENGINE_REQUIRED.some(name => !manifest.requiredExports.includes(name)) ||
      !Array.isArray(manifest.inputs) || !manifest.inputs.length || manifest.inputs.length > 256 ||
      !Array.isArray(manifest.transformed) || !manifest.transformed.length ||
      manifest.transformed.length > 256 || !Array.isArray(manifest.files) || manifest.files.length !== 2)
    throw Error('Incomplete qualified engine inventory.');
  if (!Array.isArray(manifest.sourceInputs) || manifest.sourceInputs.length !== 2)
    throw Error('The engine repository companion inventory is invalid.');
  let snippetFolder;
  for (const [index, row] of manifest.sourceInputs.entries()) {
    exactKeys(row, ['path', 'target', 'bytes', 'sha256'], 'An engine repository companion');
    const name = index === 0 ? 'tv-account-platform.js' : 'mesh-platform.js';
    if (row.path !== 'apps/bluefin-universal/' + name || !HASH.test(row.sha256))
      throw Error('The engine repository companion path or hash is invalid.');
    if (index === 0) {
      if (typeof row.target !== 'string' || !/^snippets\/bluefin-universal-[a-f0-9]+\/tv-account-platform\.js$/.test(row.target))
        throw Error('The engine repository companion anchor is invalid.');
      snippetFolder = path.posix.dirname(row.target);
    }
    if (row.target !== snippetFolder + '/' + name)
      throw Error('The engine repository companion target changed.');
    boundedSize(row.bytes, MAX_MANIFEST, 'Repository companion bytes');
    const source = sourceInput(repo, row.path, MAX_MANIFEST);
    if (source.length !== row.bytes || sha(source) !== row.sha256)
      throw Error('The engine repository companion source changed.');
    const generated = manifest.inputs.filter(input => input?.path === row.target);
    if (generated.length > 1 || (index === 0 && generated.length !== 1) ||
        generated.some(input => input.sha256 !== row.sha256 || input.bytes !== row.bytes) ||
        manifest.transformed.filter(input => input?.path === row.target && HASH.test(input.sha256)).length !== 1)
      throw Error('The engine repository companion is not bound to its generated snippet.');
  }
  const names = ['bluefin-device-engine.js', 'bluefin_universal_bg.wasm'];
  const files = manifest.files.map((row, index) => {
    exactKeys(row, ['path', 'bytes', 'sha256'], 'An original engine file');
    if (row.path !== names[index] || !HASH.test(row.sha256)) throw Error('Unexpected original engine file.');
    boundedSize(row.bytes, index === 0 ? MAX_INPUT : 25 * 1024 * 1024, 'Engine bytes');
    const bytes = regular(engine, row.path, index === 0 ? MAX_INPUT : 25 * 1024 * 1024);
    if (bytes.length !== row.bytes || sha(bytes) !== row.sha256) throw Error('The original engine file changed.');
    return { ...row, body: bytes };
  });
  if (!files[1].body.subarray(0, 8).equals(Buffer.from([0, 97, 115, 109, 1, 0, 0, 0])))
    throw Error('The engine WASM header is invalid.');
  return { manifest, body, sha256: sha(body), files };
}
function transformedEngine(original, platform, script) {
  const value = JSON.parse(JSON.stringify(original.manifest));
  value.files[0] = { path: 'bluefin-device-engine.js', sha256: script.sha256, bytes: script.bytes };
  value.syntaxTransform = {
    schema: 1, platform, originalManifestSha256: original.sha256,
    originalJavaScriptSha256: original.files[0].sha256, policySha256: sha(jsonBytes(POLICY)),
  };
  return jsonBytes(value);
}
function inventory(root) {
  const files = [], directories = [];
  let visits = 0;
  function visit(folder, prefix) {
    if (++visits > 1024) throw Error('The transformed output inventory is too large.');
    for (const name of fs.readdirSync(folder).sort()) {
      const rel = relative(prefix ? prefix + '/' + name : name);
      const full = path.join(folder, name), stat = fs.lstatSync(full);
      if (stat.isSymbolicLink() || fs.realpathSync(full) !== full)
        throw Error('Transformed outputs must not contain symlinks.');
      if (stat.isDirectory()) { directories.push(rel); visit(full, rel); }
      else if (stat.isFile()) {
        if (files.length >= 512 || stat.size > MAX_OUTPUT) throw Error('Unexpected transformed output size.');
        files.push(rel);
      } else throw Error('Unexpected transformed output type.');
    }
  }
  visit(root, '');
  return { files: files.sort(), directories: directories.sort() };
}
function expectedDirectories(files) {
  const values = new Set();
  for (const name of files) {
    let current = path.posix.dirname(name);
    while (current !== '.') { values.add(current); current = path.posix.dirname(current); }
  }
  return [...values].sort();
}
function verifyPackageScripts(repo, engine, platform, qualifiedScripts, web) {
  repo = directory(repo); engine = directory(engine); qualifiedScripts = directory(qualifiedScripts);
  if (!PLATFORMS.includes(platform)) throw Error('Unknown common-TV platform.');
  const snapshot = new Map();
  function input(root, name, limit) {
    const key = root + '/' + name;
    const body = regular(root, name, limit), record = { root, name, limit, sha256: sha(body) };
    const old = snapshot.get(key);
    if (old && old.sha256 !== record.sha256) throw Error('A script input changed during validation.');
    snapshot.set(key, record);
    return body;
  }
  const manifestBody = input(qualifiedScripts, 'common-scripts.json', MAX_MANIFEST);
  const manifest = canonicalJson(manifestBody, 'The script manifest');
  exactKeys(manifest, ['schema', 'kind', 'policy', 'tools', 'stageSourceSha256',
    'originalEngineManifestSha256', 'platforms'], 'The script manifest');
  if (manifest.schema !== 1 || manifest.kind !== 'bluefin-common-tv-qualified-scripts')
    throw Error('Unqualified script manifest.');
  same(manifest.policy, POLICY, 'The lowering policy');
  same(manifest.tools, TOOLS, 'The lowering tools');
  if (sha(input(repo, LOCK, 4 * MAX_MANIFEST)) !== TOOLS.packageLockSha256)
    throw Error('The source npm lock changed.');
  if (!HASH.test(manifest.stageSourceSha256) ||
      sha(input(repo, STAGE, MAX_MANIFEST)) !== manifest.stageSourceSha256)
    throw Error('The package stager changed.');
  const original = engineInput(engine, repo, input);
  if (manifest.originalEngineManifestSha256 !== original.sha256)
    throw Error('The transformed scripts belong to another engine.');
  if (!input(engine, 'device-engine.json', MAX_MANIFEST).equals(original.body))
    throw Error('The original engine manifest changed during validation.');
  for (const row of original.files)
    if (!input(engine, row.path, row.path.endsWith('.wasm') ? 25 * 1024 * 1024 : MAX_INPUT).equals(row.body))
      throw Error('The original engine bytes changed during validation.');
  exactKeys(manifest.platforms, PLATFORMS, 'The platform inventory');
  const expectedFiles = ['common-scripts.json'];
  const selected = [];
  let selectedManifest, total = 0;
  for (const target of PLATFORMS) {
    const entry = manifest.platforms[target], mappings = scriptMappings(web, target);
    exactKeys(entry, ['files', 'engineManifest'], 'A platform entry');
    if (!Array.isArray(entry.files) || entry.files.length !== mappings.length)
      throw Error('The script inventory is incomplete.');
    for (let index = 0; index < mappings.length; index++) {
      const mapping = mappings[index], row = entry.files[index];
      exactKeys(row, ROW_KEYS, 'A script row');
      for (const key of ['path', 'inputKind', 'sourcePath'])
        if (row[key] !== mapping[key]) throw Error('The script mapping changed.');
      if (row.outputPath !== target + '/' + row.path || !HASH.test(row.sourceSha256) || !HASH.test(row.sha256))
        throw Error('The transformed script binding is invalid.');
      boundedSize(row.sourceBytes, MAX_INPUT, 'Source script bytes');
      boundedSize(row.bytes, MAX_OUTPUT, 'Transformed script bytes');
      const source = input(row.inputKind === 'source' ? repo : engine, row.sourcePath, MAX_INPUT);
      if (source.length !== row.sourceBytes || sha(source) !== row.sourceSha256)
        throw Error('A served script source changed.');
      const body = input(qualifiedScripts, row.outputPath, MAX_OUTPUT);
      utf8(body);
      if (body.length !== row.bytes || sha(body) !== row.sha256)
        throw Error('A transformed script changed.');
      total += body.length;
      if (total > MAX_TOTAL) throw Error('The transformed scripts exceed the package bound.');
      expectedFiles.push(row.outputPath);
      if (target === platform) selected.push({ path: row.path, bytes: row.bytes, sha256: row.sha256, body });
    }
    exactKeys(entry.engineManifest, ['path', 'bytes', 'sha256'], 'A transformed engine manifest row');
    const manifestPath = target + '/device-engine/device-engine.json';
    if (entry.engineManifest.path !== manifestPath || !HASH.test(entry.engineManifest.sha256))
      throw Error('The transformed engine manifest path changed.');
    boundedSize(entry.engineManifest.bytes, MAX_MANIFEST, 'Transformed engine manifest bytes');
    const body = input(qualifiedScripts, manifestPath, MAX_MANIFEST);
    const expected = transformedEngine(original, target,
      entry.files.find(row => row.path === 'device-engine/bluefin-device-engine.js'));
    if (!body.equals(expected) || body.length !== entry.engineManifest.bytes ||
        sha(body) !== entry.engineManifest.sha256)
      throw Error('The transformed engine manifest changed fields outside its script proof.');
    expectedFiles.push(manifestPath);
    if (target === platform) selectedManifest = {
      path: 'device-engine/device-engine.json', bytes: body.length, sha256: sha(body), body,
    };
  }
  const actual = inventory(qualifiedScripts);
  same(actual.files, expectedFiles.sort(), 'The transformed output files');
  same(actual.directories, expectedDirectories(expectedFiles), 'The transformed output directories');
  for (const record of snapshot.values())
    if (sha(regular(record.root, record.name, record.limit)) !== record.sha256)
      throw Error('A bound script input or output changed during validation.');
  return { manifestSha256: sha(manifestBody), files: selected, engineManifest: selectedManifest };
}
function loadTools(repo, nodeRoot) {
  const sourceLock = regular(repo, LOCK, 4 * MAX_MANIFEST);
  const runtimeLock = regular(nodeRoot, 'package-lock.json', 4 * MAX_MANIFEST);
  if (sha(sourceLock) !== TOOLS.packageLockSha256 || !sourceLock.equals(runtimeLock))
    throw Error('Use the exact source-bound offline npm closure.');
  const sourcePackage = regular(repo, 'apps/bluefin-smarttv/vega/package.json', MAX_MANIFEST);
  if (!sourcePackage.equals(regular(nodeRoot, 'package.json', MAX_MANIFEST)))
    throw Error('The npm package source changed.');
  const lock = JSON.parse(utf8(sourceLock));
  const modules = directory(path.join(nodeRoot, 'node_modules'));
  const runtime = createRequire(path.join(nodeRoot, 'package.json'));
  const resolved = [], installed = [];
  for (const [name, version, integrity] of TOOL_PACKAGES) {
    const record = lock.packages?.['node_modules/' + name];
    if (!record || record.version !== version || record.integrity !== integrity)
      throw Error('The compiler package identity differs from the reviewed lock.');
    const packagePath = runtime.resolve(name + '/package.json');
    const entry = runtime.resolve(name);
    for (const file of [packagePath, entry])
      if (!file.startsWith(modules + path.sep) || fs.realpathSync(file) !== file)
        throw Error('Compiler modules must come from the verified npm root.');
    const packageRelative = path.relative(modules, packagePath).split(path.sep).join('/');
    const entryRelative = path.relative(modules, entry).split(path.sep).join('/');
    const packageBody = regular(modules, packageRelative, MAX_MANIFEST);
    const entryBody = regular(modules, entryRelative, MAX_INPUT);
    const pkg = JSON.parse(utf8(packageBody));
    if (pkg.name !== name || pkg.version !== version) throw Error('Unexpected installed compiler package.');
    installed.push({ path: packageRelative, limit: MAX_MANIFEST, sha256: sha(packageBody) },
      { path: entryRelative, limit: MAX_INPUT, sha256: sha(entryBody) });
    resolved.push(entry);
  }
  const [babel, preset, acorn] = resolved.map(entry => runtime(entry));
  if (babel.version !== TOOLS.babel || acorn.version !== TOOLS.acorn)
    throw Error('The loaded compiler version changed.');
  const verifyInputs = () => {
    if (!regular(nodeRoot, 'package-lock.json', 4 * MAX_MANIFEST).equals(runtimeLock) ||
        !regular(nodeRoot, 'package.json', MAX_MANIFEST).equals(sourcePackage))
      throw Error('The compiler package inputs changed during lowering.');
    for (const row of installed)
      if (sha(regular(modules, row.path, row.limit)) !== row.sha256)
        throw Error('A loaded compiler entry changed during lowering.');
  };
  return { babel, preset: preset.default || preset, acorn, verifyInputs };
}
function lowerScript(tools, source, filename) {
  const result = tools.babel.transformSync(utf8(source), {
    filename, sourceType: 'script', babelrc: false, configFile: false,
    envName: 'production', ast: false, code: true, comments: true,
    compact: false, minified: false, sourceMaps: false,
    presets: [[tools.preset, {
      targets: POLICY.targets, forceAllTransforms: true, modules: false,
      useBuiltIns: false, ignoreBrowserslistConfig: true,
    }]],
  });
  if (!result || typeof result.code !== 'string') throw Error('The script compiler produced no code.');
  const body = Buffer.from(result.code + '\n');
  if (!body.length || body.length > MAX_OUTPUT) throw Error('The lowered script exceeds its bound.');
  tools.acorn.parse(utf8(body), { ecmaVersion: 5, sourceType: 'script', allowReserved: false });
  return body;
}
function transpile(repo, engine, nodeRoot, out) {
  repo = directory(repo); engine = directory(engine); nodeRoot = directory(nodeRoot);
  out = path.resolve(out);
  directory(path.dirname(out));
  try { fs.lstatSync(out); throw Error('The transformed output must be new.'); }
  catch (error) { if (error.code !== 'ENOENT') throw error; }
  if ([repo, engine, nodeRoot].some(root => out === root || out.startsWith(root + path.sep)))
    throw Error('Keep transformed outputs separate from all inputs.');
  const tools = loadTools(repo, nodeRoot);
  const stageSource = regular(repo, STAGE, MAX_MANIFEST);
  const web = extractWeb(tools.babel, stageSource);
  const original = engineInput(engine, repo);
  const manifest = {
    schema: 1, kind: 'bluefin-common-tv-qualified-scripts', policy: POLICY, tools: TOOLS,
    stageSourceSha256: sha(stageSource), originalEngineManifestSha256: original.sha256,
    platforms: {},
  };
  const outputs = [], cache = new Map();
  let total = 0;
  for (const platform of PLATFORMS) {
    const files = [];
    for (const mapping of scriptMappings(web, platform)) {
      const source = regular(mapping.inputKind === 'source' ? repo : engine, mapping.sourcePath, MAX_INPUT);
      const sourceSha256 = sha(source), key = mapping.inputKind + ':' + mapping.sourcePath;
      let cached = cache.get(key);
      if (cached && cached.sourceSha256 !== sourceSha256) throw Error('A script source changed while compiling.');
      if (!cached) {
        cached = { sourceSha256, body: lowerScript(tools, source, mapping.sourcePath) };
        cache.set(key, cached);
      }
      const body = cached.body, outputPath = platform + '/' + mapping.path;
      total += body.length;
      if (total > MAX_TOTAL) throw Error('The lowered scripts exceed the total output bound.');
      files.push({ ...mapping, sourceBytes: source.length, sourceSha256,
        outputPath, bytes: body.length, sha256: sha(body) });
      outputs.push({ path: outputPath, body });
    }
    const engineBody = transformedEngine(original, platform,
      files.find(row => row.path === 'device-engine/bluefin-device-engine.js'));
    const enginePath = platform + '/device-engine/device-engine.json';
    outputs.push({ path: enginePath, body: engineBody });
    manifest.platforms[platform] = {
      files, engineManifest: { path: enginePath, bytes: engineBody.length, sha256: sha(engineBody) },
    };
  }
  outputs.push({ path: 'common-scripts.json', body: jsonBytes(manifest) });
  if (outputs[outputs.length - 1].body.length > MAX_MANIFEST) throw Error('The script manifest exceeds its bound.');
  fs.mkdirSync(out, { mode: 0o700 });
  for (const file of outputs) {
    const target = path.join(out, ...relative(file.path).split('/'));
    fs.mkdirSync(path.dirname(target), { recursive: true, mode: 0o700 });
    fs.writeFileSync(target, file.body, { flag: 'wx', mode: 0o600 });
  }
  // Re-read every bound source and output before publishing a usable manifest.
  const verified = verifyPackageScripts(repo, engine, 'browser', out, web);
  if (!regular(repo, STAGE, MAX_MANIFEST).equals(stageSource) ||
      !regular(engine, 'device-engine.json', MAX_MANIFEST).equals(original.body))
    throw Error('Compiler inputs changed before completion.');
  tools.verifyInputs();
  return { schema: 1, kind: manifest.kind, manifestSha256: verified.manifestSha256,
    platforms: PLATFORMS, scriptCount: Object.values(manifest.platforms).reduce((n, row) => n + row.files.length, 0),
    runtimePolyfills: false };
}
module.exports = { transpile, verifyPackageScripts, extractWeb, lowerScript, POLICY, TOOLS, PLATFORMS };
if (require.main === module) {
  if (process.argv.length !== 6)
    throw Error('transpile-common-scripts <repo> <qualified-device-engine> <verified-vega-node-root> <new-output>');
  try { process.stdout.write(JSON.stringify(transpile(...process.argv.slice(2))) + '\n'); }
  catch (error) { process.stderr.write(error.stack + '\n'); process.exitCode = 1; }
}

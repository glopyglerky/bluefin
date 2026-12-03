'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),os=require('node:os'),crypto=require('node:crypto');
const {stage,WEB}=require('../tools/stage-common.cjs');
const sha=value=>crypto.createHash('sha256').update(value).digest('hex');
function fixture(t){
 const temp=fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()),'bluefin-tv-package-'));t.after(()=>fs.rmSync(temp,{recursive:true,force:true}));
 const repo=path.join(temp,'source'),engine=path.join(temp,'engine'),out=path.join(temp,'out'),wasm=path.join(temp,'policy.wasm');
 fs.mkdirSync(repo);fs.mkdirSync(engine);
 const write=(name,bytes)=>{const full=path.join(repo,name);fs.mkdirSync(path.dirname(full),{recursive:true});fs.writeFileSync(full,bytes);};
 for(const name of WEB)write('apps/bluefin-smarttv/web/'+name,'fixture '+name);
 write('apps/bluefin-smarttv/platforms/tizen/platform.js','native platform fixture');
 write('apps/bluefin-smarttv/platforms/tizen/config.xml','<widget/>');
 for(const name of ['bluefin-connect-light.svg','bluefin-connect-dark.svg'])write('apps/bluefin-universal/assets/'+name,'approved fixture bytes '+name);
 write('apps/bluefin-universal/media-worker.js','worker fixture');
 write('apps/bluefin-smarttv/vega/HLS-LICENSE.txt','retained HLS license fixture');
 write('apps/bluefin-universal/sports-discovery.js','shared sports discovery fixture');
 write('apps/bluefin-universal/mesh-policy.json','{"version":1,"enabled":false,"relays":[]}');
 const binary=Buffer.from([0,97,115,109,1,0,0,0]);fs.writeFileSync(wasm,binary);
 const files=[{path:'bluefin-device-engine.js',bytes:Buffer.from('classic fixture')},{path:'bluefin_universal_bg.wasm',bytes:binary}];
 for(const file of files)fs.writeFileSync(path.join(engine,file.path),file.bytes);
 const manifest={schema:1,kind:'bluefin-tv-device-engine',feature:'tv-web-host',format:'classic',
  tools:{hls:'1.7.4'},requiredExports:require('../tools/bundle-device-engine.cjs').REQUIRED,
  dependencies:[{name:'hls.js',version:'1.7.4',licenseSha256:sha('retained HLS license fixture')}],
  files:files.map(x=>({path:x.path,bytes:x.bytes.length,sha256:sha(x.bytes)}))};
 fs.writeFileSync(path.join(engine,'device-engine.json'),JSON.stringify(manifest));
 return {temp,repo,engine,out,wasm};
}
test('common-TV assembly includes the standalone engine, exact logos, media worker and Sports helper',t=>{
 const f=fixture(t),proof=stage(f.repo,f.wasm,f.engine,'tizen',f.out);
 for(const file of ['device-engine/bluefin-device-engine.js','device-engine/bluefin_universal_bg.wasm','device-links.js','peer-audio.js',proof.worker.path,'sports-presentation.js','sports-discovery.js','sports-discovery-ui.js','mesh-policy.json'])
  assert(proof.files.some(x=>x.path===file),file);
 for(const name of ['bluefin-connect-light.svg','bluefin-connect-dark.svg'])
  assert.deepEqual(fs.readFileSync(path.join(f.out,'assets',name)),fs.readFileSync(path.join(f.repo,'apps/bluefin-universal/assets',name)));
 assert.throws(()=>stage(f.repo,f.wasm,f.engine,'tizen',f.out),/new output/);
});
test('common-TV assembly refuses changed engine bytes before creating the output',t=>{
 const f=fixture(t);fs.appendFileSync(path.join(f.engine,'bluefin-device-engine.js'),'changed');
 assert.throws(()=>stage(f.repo,f.wasm,f.engine,'tizen',f.out),/artifact changed/);assert.equal(fs.existsSync(f.out),false);
});
test('common-TV assembly refuses incomplete source or symlinked engine input',t=>{
 for(const mode of ['missing','symlink']){
  const f=fixture(t);
  if(mode==='missing')fs.rmSync(path.join(f.repo,'apps/bluefin-smarttv/web/device-links.js'));
  else{const target=path.join(f.temp,'elsewhere');fs.renameSync(path.join(f.engine,'bluefin-device-engine.js'),target);fs.symlinkSync(target,path.join(f.engine,'bluefin-device-engine.js'));}
  assert.throws(()=>stage(f.repo,f.wasm,f.engine,'tizen',f.out));assert.equal(fs.existsSync(f.out),false);
 }
});

test('TV staging hashes actual worker bytes and rewrites all consumers with consistent engine receipts',t=>{
 const f=fixture(t),original=JSON.parse(fs.readFileSync(path.join(f.engine,'device-engine.json'),'utf8'));
 const consumer=Buffer.from("const expected=new URL('./media-worker.js',document.baseURI); const account='/media-worker.js';");
 fs.writeFileSync(path.join(f.engine,'bluefin-device-engine.js'),consumer);
 original.files[0].bytes=consumer.length;original.files[0].sha256=sha(consumer);fs.writeFileSync(path.join(f.engine,'device-engine.json'),JSON.stringify(original));
 fs.writeFileSync(path.join(f.repo,'apps/bluefin-smarttv/web/account-media.js'),consumer);
 const proof=stage(f.repo,f.wasm,f.engine,'tizen',f.out),worker=fs.readFileSync(path.join(f.out,proof.worker.path));
 assert.equal(proof.worker.path,'media-worker.'+sha(worker)+'.js');assert.equal(fs.existsSync(path.join(f.out,'media-worker.js')),false);
 for(const name of ['device-engine/bluefin-device-engine.js','account-media.js']){
  const source=fs.readFileSync(path.join(f.out,name),'utf8');assert.doesNotMatch(source,/media-worker\.js/);assert.match(source,new RegExp(proof.worker.sha256));
 }
 const served=JSON.parse(fs.readFileSync(path.join(f.out,'device-engine/device-engine.json'),'utf8'));
 assert.equal(served.files[0].sha256,sha(fs.readFileSync(path.join(f.out,'device-engine/bluefin-device-engine.js'))));
 assert.notEqual(proof.originalDeviceEngine,proof.deviceEngine);
 const out2=path.join(f.temp,'out2');fs.appendFileSync(path.join(f.repo,'apps/bluefin-universal/media-worker.js'),' second generation');
 const second=stage(f.repo,f.wasm,f.engine,'tizen',out2);assert.notEqual(second.worker.path,proof.worker.path);
 assert(fs.existsSync(path.join(f.out,proof.worker.path)),'The old immutable package remains available to its old pages');
});

test('TV assembly rejects an old account-less engine and a substituted HLS notice',t=>{
 for(const mode of ['old','license']){
  const f=fixture(t),file=path.join(f.engine,'device-engine.json'),manifest=JSON.parse(fs.readFileSync(file,'utf8'));
  if(mode==='old')manifest.requiredExports=manifest.requiredExports.filter(name=>name!=='webTVAccount');
  else manifest.dependencies[0].licenseSha256='0'.repeat(64);
  fs.writeFileSync(file,JSON.stringify(manifest));
  assert.throws(()=>stage(f.repo,f.wasm,f.engine,'tizen',f.out),/account\/media exports or original HLS license/);
  assert.equal(fs.existsSync(f.out),false);
 }
});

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
 for(const name of ['bluefin-connect-light.png','bluefin-connect-dark.png'])write('apps/bluefin-universal/assets/'+name,'approved fixture bytes '+name);
 write('apps/bluefin-universal/media-worker.js','worker fixture');
 write('apps/bluefin-universal/sports-discovery.js','shared sports discovery fixture');
 write('apps/bluefin-universal/mesh-policy.json','{"version":1,"enabled":false,"relays":[]}');
 const binary=Buffer.from([0,97,115,109,1,0,0,0]);fs.writeFileSync(wasm,binary);
 const files=[{path:'bluefin-device-engine.js',bytes:Buffer.from('classic fixture')},{path:'bluefin_universal_bg.wasm',bytes:binary}];
 for(const file of files)fs.writeFileSync(path.join(engine,file.path),file.bytes);
 const manifest={schema:1,kind:'bluefin-tv-device-engine',feature:'tv-web-host',format:'classic',
  files:files.map(x=>({path:x.path,bytes:x.bytes.length,sha256:sha(x.bytes)}))};
 fs.writeFileSync(path.join(engine,'device-engine.json'),JSON.stringify(manifest));
 return {temp,repo,engine,out,wasm};
}
test('common-TV assembly includes the standalone engine, exact logos, media worker and Sports helper',t=>{
 const f=fixture(t),proof=stage(f.repo,f.wasm,f.engine,'tizen',f.out);
 for(const file of ['device-engine/bluefin-device-engine.js','device-engine/bluefin_universal_bg.wasm','device-links.js','peer-audio.js','media-worker.js','sports-presentation.js','sports-discovery.js','sports-discovery-ui.js','mesh-policy.json'])
  assert(proof.files.some(x=>x.path===file),file);
 for(const name of ['bluefin-connect-light.png','bluefin-connect-dark.png'])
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

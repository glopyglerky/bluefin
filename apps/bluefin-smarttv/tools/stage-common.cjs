#!/usr/bin/env node
'use strict';
// Assemble a complete common-TV source tree from explicitly supplied artifacts.
// Packaging and device acceptance remain separate platform-qualified gates.
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto');
const {verifyPackageScripts}=require('./transpile-common-scripts.cjs');
const {REQUIRED}=require('./bundle-device-engine.cjs');
const WEB=['index.html','tv.css','app.js','policy.js','public.js','sports-presentation.js','sports-discovery-ui.js',
 'youtube-catalog.js','live-directory.js','public-service.json','icon.png',
 'device-engine.js','device-links.js','peer-audio.js','account-client.js','account-media.js','connected-device.js'];
const sha=bytes=>crypto.createHash('sha256').update(bytes).digest('hex');
function regular(file,limit=32*1024*1024){
 const absolute=path.resolve(file);if(fs.realpathSync(absolute)!==absolute)throw Error('Package inputs must not traverse symlinks.');
 const fd=fs.openSync(absolute,fs.constants.O_RDONLY|fs.constants.O_NOFOLLOW);
 try{const stat=fs.fstatSync(fd);if(!stat.isFile()||stat.size>limit)throw Error('Invalid package input.');
  const bytes=fs.readFileSync(fd);if(bytes.length!==stat.size)throw Error('Package input changed.');return bytes;
 }finally{fs.closeSync(fd);}
}
function stage(repo,policyWasm,engine,platform,out,qualifiedScripts){
 repo=path.resolve(repo);engine=path.resolve(engine);out=path.resolve(out);
 if(qualifiedScripts)qualifiedScripts=path.resolve(qualifiedScripts);
 if(!['tizen','webos','vizio','browser'].includes(platform))throw Error('Unknown common-TV platform.');
 for(const input of [repo,engine,path.dirname(out),...(qualifiedScripts?[qualifiedScripts]:[])])if(fs.realpathSync(input)!==input||!fs.statSync(input).isDirectory())throw Error('Use canonical package directories.');
 if(fs.existsSync(out)||out.startsWith(repo+path.sep)||out.startsWith(engine+path.sep)||(qualifiedScripts&&(out===qualifiedScripts||out.startsWith(qualifiedScripts+path.sep))))throw Error('Choose a new output directory outside source and engine inputs.');
 const root=path.join(repo,'apps/bluefin-smarttv'),universal=path.join(repo,'apps/bluefin-universal');
 const originalEngine=regular(path.join(engine,'device-engine.json'),1024*1024);
 const manifest=JSON.parse(originalEngine);
 const names=['bluefin-device-engine.js','bluefin_universal_bg.wasm'];
 if(manifest.schema!==1||manifest.kind!=='bluefin-tv-device-engine'||manifest.feature!=='tv-web-host'||manifest.format!=='classic'||
  !Array.isArray(manifest.files)||manifest.files.length!==2||manifest.files.some((x,i)=>x.path!==names[i]))throw Error('The TV engine is not a complete classic package.');
 const hlsLicense=regular(path.join(root,'vega/HLS-LICENSE.txt'),65536);
 const dependency=Array.isArray(manifest.dependencies)&&manifest.dependencies.find(value=>value.name==='hls.js');
 if(manifest.tools?.hls!=='1.7.4'||!Array.isArray(manifest.requiredExports)||REQUIRED.some(name=>!manifest.requiredExports.includes(name))||
   !dependency||dependency.version!=='1.7.4'||dependency.licenseSha256!==sha(hlsLicense))throw Error('The TV engine lacks the qualified account/media exports or original HLS license.');
 const lowered=qualifiedScripts?verifyPackageScripts(repo,engine,platform,qualifiedScripts,WEB):null;
 const scripts=new Map(lowered?lowered.files.map(file=>[file.path,file.body]):[]);
 function script(relative,original){
  if(!lowered)return original;
  if(!scripts.has(relative))throw Error('The qualified scripts omit a served JavaScript file.');
  return scripts.get(relative);
 }
 const worker=script('media-worker.js',regular(path.join(universal,'media-worker.js'),1024*1024));
 const workerName='media-worker.'+sha(worker)+'.js';
 function servedScript(relative,original){return Buffer.from(script(relative,original).toString('utf8').split('media-worker.js').join(workerName));}
 const files=[];
 function add(relative,bytes){
  if(files.some(x=>x.path===relative)||relative.split('/').some(x=>!x||x==='..'))throw Error('Duplicate or unsafe package path.');
  files.push({path:relative,bytes,sha256:sha(bytes)});
 }
 for(const name of WEB){const bytes=regular(path.join(root,'web',name));add(name,name.endsWith('.js')?servedScript(name,bytes):bytes);}
 add('sports-discovery.js',servedScript('sports-discovery.js',regular(path.join(universal,'sports-discovery.js'),1024*1024)));
 add('platform.js',servedScript('platform.js',regular(path.join(root,platform==='tizen'?'platforms/tizen/platform.js':platform==='vizio'?'vizio/platform.js':'web/platform.js'))));
 if(platform==='tizen')add('config.xml',regular(path.join(root,'platforms/tizen/config.xml')));
 if(platform==='webos')add('appinfo.json',regular(path.join(root,'platforms/webos/appinfo.json')));
 const wasm=regular(policyWasm);
 if(!wasm.subarray(0,8).equals(Buffer.from([0,97,115,109,1,0,0,0])))throw Error('Missing qualified portable TV WASM.');
 add('bluefin_tv_playback.wasm',wasm);
 for(const record of manifest.files){
  const bytes=regular(path.join(engine,record.path));
  if(bytes.length!==record.bytes||sha(bytes)!==record.sha256)throw Error('The qualified TV engine artifact changed.');
  add('device-engine/'+record.path,record.path.endsWith('.js')?servedScript('device-engine/'+record.path,bytes):bytes);
 }
 if(!regular(path.join(engine,'device-engine.json'),1024*1024).equals(originalEngine))throw Error('The original TV engine manifest changed during script verification.');
 const servedEngine=JSON.parse((lowered?lowered.engineManifest.body:originalEngine).toString('utf8'));
 for(const record of servedEngine.files){const served=files.find(file=>file.path==='device-engine/'+record.path);
  if(!served)throw Error('The served TV engine is incomplete.');record.bytes=served.bytes.length;record.sha256=served.sha256;}
 servedEngine.worker={path:workerName,sha256:sha(worker)};
 const packagedEngine=Buffer.from(JSON.stringify(servedEngine,null,2)+'\n');
 add('device-engine/device-engine.json',packagedEngine);
 for(const name of ['bluefin-connect-light.svg','bluefin-connect-dark.svg'])add('assets/'+name,regular(path.join(universal,'assets',name),2*1024*1024));
 add(workerName,worker);
 add('HLS-LICENSE.txt',hlsLicense);
 add('mesh-policy.json',regular(path.join(universal,'mesh-policy.json'),8192));
 // Copy the reviewed source policy exactly; the shared Rust parser admits its relays.
 fs.mkdirSync(out,{mode:0o700});
 for(const file of files){const target=path.join(out,...file.path.split('/'));fs.mkdirSync(path.dirname(target),{recursive:true,mode:0o700});fs.writeFileSync(target,file.bytes,{flag:'wx',mode:0o600});}
 const proof={schema:1,platform,kind:'common-tv-source-package',deviceEngine:sha(packagedEngine),worker:{path:workerName,sha256:sha(worker)},
  originalDeviceEngine:sha(originalEngine),scriptLowering:lowered?{manifestSha256:lowered.manifestSha256}:null,
  files:files.map(({path,bytes,sha256})=>({path,bytes:bytes.length,sha256})),
  acceptance:'Source/artifact assembly only; platform signing, installation and actual device behavior are separate.'};
 fs.writeFileSync(path.join(out,'PACKAGE-INPUTS.json'),JSON.stringify(proof,null,2)+'\n',{flag:'wx',mode:0o600});
 return proof;
}
module.exports={stage,WEB};
if(require.main===module){
 if(process.argv.length!==7&&process.argv.length!==8)throw Error('stage-common <repository> <qualified-policy-wasm> <qualified-device-engine> <tizen|webos|vizio|browser> <new-output> [qualified-scripts]');
 try{const result=stage(...process.argv.slice(2));process.stdout.write(JSON.stringify({platform:result.platform,files:result.files.length})+'\n');}
 catch(error){process.stderr.write(error.stack+'\n');process.exitCode=1;}
}

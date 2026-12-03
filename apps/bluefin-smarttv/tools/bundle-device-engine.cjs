#!/usr/bin/env node
'use strict';
// Build-only adapter for wasm-bindgen --target web output. All tools come from
// the already locked Vega npm closure; this program never installs or fetches.
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),vm=require('node:vm');
const {createRequire}=require('node:module');
const LIMIT=25*1024*1024,MAX_JS=16*1024*1024;
const REQUIRED=['webTVDeviceContext','webDeviceLinks','webDeviceLinkCheck','webDeviceLinkImage',
 'webDeviceLinkPageExit','webQrImage','webPeerAudioShare','webPeerAudioClose','webPeerAudioCancelPending',
 'webTVPeerAudioStream','webPeerAudioRegister','webPeerAudioClear','webPeerAudioRenew',
 'webTVAccount','webTVAccountStream','webTVAccountCancel'];
const sha=bytes=>crypto.createHash('sha256').update(bytes).digest('hex');
function directory(value){
 const full=path.resolve(value),info=fs.lstatSync(full);
 if(!info.isDirectory()||info.isSymbolicLink()||fs.realpathSync(full)!==full)throw Error('Use a real, canonical input directory.');
 return full;
}
function read(file,limit){
 const fd=fs.openSync(file,fs.constants.O_RDONLY|fs.constants.O_NOFOLLOW);
 try{const info=fs.fstatSync(fd);if(!info.isFile()||info.size>limit)throw Error('Unexpected engine file or size.');
  const bytes=fs.readFileSync(fd);const after=fs.fstatSync(fd);
  if(bytes.length!==info.size||after.size!==info.size||after.mtimeMs!==info.mtimeMs||after.ino!==info.ino)throw Error('Engine input changed while reading.');
  return bytes;
 }finally{fs.closeSync(fd);}
}
function inputs(root){
 const records=[];let total=0;
 function visit(folder){
  for(const name of fs.readdirSync(folder).sort()){
   const file=path.join(folder,name),rel=path.relative(root,file),info=fs.lstatSync(file);
   if(info.isSymbolicLink()||rel.split(path.sep).some(p=>!p||p==='..'||p.startsWith('.')))throw Error('Unsafe engine input path.');
   if(info.isDirectory()){visit(file);continue;}
   if(!info.isFile()||!/\.(js|wasm|ts|json)$/.test(name)||records.length>=256)throw Error('Unexpected wasm-bindgen output.');
   const bytes=read(file,name.endsWith('.wasm')?LIMIT:MAX_JS);total+=bytes.length;
   if(total>64*1024*1024)throw Error('Engine input budget exceeded.');
   records.push({path:rel.split(path.sep).join('/'),bytes,sha256:sha(bytes)});
  }
 }
 visit(root);return records;
}
function companionInputs(generated,sourceRoot){
 sourceRoot=directory(sourceRoot);
 const anchors=generated.filter(record=>/^snippets\/bluefin-universal-[a-f0-9]+\/tv-account-platform\.js$/.test(record.path));
 if(anchors.length!==1)throw Error('The qualified TV account snippet is missing or ambiguous.');
 const anchor=anchors[0],folder=path.posix.dirname(anchor.path),records=generated.slice(),sourceInputs=[];
 // wasm-bindgen copies explicitly declared snippets, not their own imports.
 // Admit this one fixed companion only, anchored to the copied account source.
 for(const name of ['tv-account-platform.js','mesh-platform.js']){
  const bytes=read(path.join(sourceRoot,name),1024*1024),target=path.posix.join(folder,name);
  const existing=records.find(record=>record.path===target);
  if(existing&&!existing.bytes.equals(bytes))throw Error('The qualified TV snippet differs from its repository source.');
  if(!existing)records.push({path:target,bytes,sha256:sha(bytes)});
  sourceInputs.push({path:'apps/bluefin-universal/'+name,target,sha256:sha(bytes),bytes:bytes.length});
 }
 if(records.reduce((total,record)=>total+record.bytes.length,0)>64*1024*1024)throw Error('Engine input budget exceeded.');
 return {records,sourceInputs};
}
function normalized(babel,source,filename,available){
 let replacements=0;
 const result=babel.transformSync(source,{
  filename,sourceType:'module',configFile:false,babelrc:false,ast:false,comments:true,compact:false,
  plugins:[({types:t})=>({visitor:{
   'ImportDeclaration|ExportNamedDeclaration|ExportAllDeclaration'(p){
    if(!p.node.source)return;
    const spec=p.node.source.value;
    if(typeof spec!=='string'||!/^\.{1,2}\//.test(spec)||spec.includes('\\')||spec.includes('?')||spec.includes('#'))throw Error('The device engine must contain only local static imports.');
    const resolved=path.posix.normalize(path.posix.join(path.posix.dirname(filename),spec));
    if(resolved.startsWith('../')||!available.has(resolved)||!resolved.endsWith('.js'))throw Error('An engine import is outside its admitted input set.');
   },
   MemberExpression(p){
    const n=p.node;
    if(n.object.type!=='MetaProperty')return;
    if(n.object.meta.name!=='import'||n.object.property.name!=='meta'||n.computed||!t.isIdentifier(n.property,{name:'url'}))throw Error('Unsupported generated module metadata.');
    // The application always supplies exact bounded WASM bytes. Leaving an
    // unusable default locator makes accidental implicit fetches fail closed.
    p.replaceWith(t.stringLiteral('bluefin-explicit-wasm-required:'));replacements++;
   },
   MetaProperty(){throw Error('Unsupported generated module metadata.');},
   Import(){throw Error('Dynamic imports are not allowed in the TV engine.');},
  }})]
 });
 return {code:result.code,replacements};
}
function assertClassic(babel,code){
 new vm.Script(code,{filename:'bluefin-device-engine.js'});
 const ast=babel.parseSync(code,{sourceType:'script',configFile:false,babelrc:false});
 babel.traverse(ast,{
  ImportDeclaration(){throw Error('The TV bundle still contains module imports.');},
  ExportNamedDeclaration(){throw Error('The TV bundle still contains module exports.');},
  ExportAllDeclaration(){throw Error('The TV bundle still contains module exports.');},
  ExportDefaultDeclaration(){throw Error('The TV bundle still contains module exports.');},
  MetaProperty(){throw Error('The TV bundle still depends on import.meta.');},
  Import(){throw Error('The TV bundle still has a dynamic module import.');},
 });
}
async function bundle(bindings,vegaDependencies,work,out){
 bindings=directory(bindings);vegaDependencies=directory(vegaDependencies);
 work=path.resolve(work);out=path.resolve(out);
 for(const destination of [work,out]){
  directory(path.dirname(destination));
  if(fs.existsSync(destination)||[bindings,vegaDependencies].some(root=>destination===root||destination.startsWith(root+path.sep)))throw Error('The engine output and work directories must be new and separate.');
 }
 if(work===out||work.startsWith(out+path.sep)||out.startsWith(work+path.sep))throw Error('Keep work and output separate.');
 const runtime=createRequire(path.join(vegaDependencies,'package.json'));
 for(const [name,version] of [['metro','0.83.8'],['metro-config','0.83.8'],['@babel/core','7.29.13'],['hls.js','1.7.4']])
  if(runtime(name+'/package.json').version!==version)throw Error('Use the exact locked Metro/Babel toolchain.');
 const babel=runtime('@babel/core'),Metro=runtime('metro'),configuration=runtime('metro-config');
 const lockBytes=read(path.join(vegaDependencies,'package-lock.json'),4*1024*1024);
 const lock=JSON.parse(lockBytes),hlsLock=lock.packages?.['node_modules/hls.js'];
 if(hlsLock?.version!=='1.7.4'||typeof hlsLock.integrity!=='string'||!hlsLock.integrity.startsWith('sha512-'))throw Error('Missing locked HLS dependency.');
 const hlsRoot=path.dirname(runtime.resolve('hls.js/package.json'));
 const hlsEntry=read(runtime.resolve('hls.js/dist/hls.light.js'),4*1024*1024),hlsLicense=read(path.join(hlsRoot,'LICENSE'),65536);
 const dependencies=[{name:'hls.js',version:'1.7.4',integrity:hlsLock.integrity,
  entry:'dist/hls.light.js',entrySha256:sha(hlsEntry),licenseSha256:sha(hlsLicense)}];
 const before=inputs(bindings),sourceRoot=directory(path.resolve(__dirname,'../../bluefin-universal'));
 const {records:admitted,sourceInputs}=companionInputs(before,sourceRoot),available=new Set(admitted.map(x=>x.path));
 const wasm=before.find(x=>x.path==='bluefin_universal_bg.wasm');
 if(!wasm||!available.has('bluefin_universal.js')||!wasm.bytes.subarray(0,8).equals(Buffer.from([0,97,115,109,1,0,0,0])))throw Error('Missing qualified TV WASM/bindings.');
 fs.mkdirSync(work,{mode:0o700});fs.mkdirSync(out,{mode:0o700});
 const transformed=[];let replacements=0;
 for(const record of admitted.filter(x=>x.path.endsWith('.js'))){
  const file=path.join(work,...record.path.split('/'));fs.mkdirSync(path.dirname(file),{recursive:true,mode:0o700});
  const result=normalized(babel,record.bytes.toString('utf8'),record.path,available);replacements+=result.replacements;
  fs.writeFileSync(file,result.code+'\n',{flag:'wx',mode:0o600});
  transformed.push({path:record.path,sha256:sha(Buffer.from(result.code+'\n'))});
 }
 if(replacements!==1)throw Error('The generated default WASM locator changed; review before packaging.');
 const entry="import * as api from './bluefin_universal.js';\nimport Hls from 'hls.js/dist/hls.light.js';\n"+
  "Object.defineProperty(globalThis,'BluefinTVHls',{value:Hls,writable:false,configurable:false});\n"+
  "if (Object.prototype.hasOwnProperty.call(globalThis,'BluefinTVDeviceEngineModule')) throw Error('The TV device engine is already installed.');\n"+
  "Object.defineProperty(globalThis,'BluefinTVDeviceEngineModule',{value:api,writable:false,configurable:false});\n";
 fs.writeFileSync(path.join(work,'entry.js'),entry,{flag:'wx',mode:0o600});
 fs.mkdirSync(path.join(work,'.metro-cache'),{mode:0o700});
 const defaults=await configuration.getDefaultConfig(work);
 const config=configuration.mergeConfig(defaults,{
  projectRoot:work,watchFolders:[work,vegaDependencies],maxWorkers:2,resetCache:true,
  cacheStores:[],fileMapCacheDirectory:path.join(work,'.metro-cache'),
  resolver:{sourceExts:['js'],assetExts:[],platforms:['web'],useWatchman:false,
   nodeModulesPaths:[path.join(vegaDependencies,'node_modules')]},
  transformer:{
   babelTransformerPath:runtime.resolve('metro-babel-transformer'),enableBabelRCLookup:false,
   getTransformOptions:async (...args)=>{
    const options=await defaults.transformer.getTransformOptions(...args);
    return {...options,transform:{...options.transform,experimentalImportSupport:true}};
   },
  },
  serializer:{getModulesRunBeforeMainModule:()=>[]},
 });
 const output=path.join(out,'bluefin-device-engine.js');
 await Metro.runBuild(config,{entry:'entry.js',out:output,platform:'web',dev:false,minify:false,sourceMap:false});
 const code=read(output,MAX_JS);assertClassic(babel,code.toString('utf8'));
 const after=inputs(bindings);
 if(JSON.stringify(before.map(({path,sha256})=>({path,sha256})))!==JSON.stringify(after.map(({path,sha256})=>({path,sha256}))))throw Error('The qualified engine input changed during bundling.');
 for(const record of sourceInputs)if(sha(read(path.join(sourceRoot,path.posix.basename(record.path)),1024*1024))!==record.sha256)
  throw Error('The qualified repository companion changed during bundling.');
 fs.writeFileSync(path.join(out,'bluefin_universal_bg.wasm'),wasm.bytes,{flag:'wx',mode:0o600});
 const manifest={schema:1,kind:'bluefin-tv-device-engine',feature:'tv-web-host',wasmBindgen:'0.2.126',
  tools:{metro:'0.83.8',babel:'7.29.13',hls:'1.7.4'},packageLockSha256:sha(lockBytes),dependencies,format:'classic',requiredExports:REQUIRED,
  inputs:before.map(({path,sha256,bytes})=>({path,sha256,bytes:bytes.length})),sourceInputs,
  transformed,explicitWasmLocatorReplacements:replacements,
  files:[{path:'bluefin-device-engine.js',sha256:sha(code),bytes:code.length},
   {path:'bluefin_universal_bg.wasm',sha256:wasm.sha256,bytes:wasm.bytes.length}]};
 fs.writeFileSync(path.join(out,'device-engine.json'),JSON.stringify(manifest,null,2)+'\n',{flag:'wx',mode:0o600});
 return manifest;
}
module.exports={normalized,assertClassic,companionInputs,bundle,REQUIRED};
if(require.main===module){
 if(process.argv.length!==6)throw Error('bundle-device-engine <qualified-bindings> <verified-vega-node-root> <new-work-dir> <new-output-dir>');
 bundle(...process.argv.slice(2)).then(value=>process.stdout.write(JSON.stringify({kind:value.kind,files:value.files})+'\n')).catch(error=>{process.stderr.write(error.stack+'\n');process.exitCode=1;});
}

#!/usr/bin/env node
'use strict';
// Build-only packaging. No network, Git lookup, application execution or
// credential access. The caller supplies admitted source and bindgen output.
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto');
const MAX_ASSET_BYTES=25*1024*1024;
const sha=bytes=>crypto.createHash('sha256').update(bytes).digest('hex');
function files(root,relative=''){
 const names=[];
 for(const entry of fs.readdirSync(path.join(root,relative),{withFileTypes:true}).sort((a,b)=>a.name.localeCompare(b.name,'en'))){
  const name=path.posix.join(relative,entry.name);
  if(entry.isSymbolicLink())throw Error('Static bundles cannot contain symbolic links.');
  if(entry.isDirectory())names.push(...files(root,name));
  else if(entry.isFile())names.push(name);
  else throw Error('Static bundles must contain only regular files and directories.');
 }
 return names;
}
function read(root,name){return fs.readFileSync(path.join(root,name));}
function write(root,name,value){
 const target=path.join(root,name);fs.mkdirSync(path.dirname(target),{recursive:true,mode:0o755});
 fs.writeFileSync(target,value,{mode:0o644});
}
function replace(source,from,to,label){
 if(!source.includes(from))throw Error('Missing expected '+label+' reference.');
 return source.split(from).join(to);
}
function hashed(name,bytes){
 const dot=name.lastIndexOf('.');return name.slice(0,dot)+'-'+sha(bytes)+name.slice(dot);
}
const installationChannels=new Map([
 ['appleStore',['App Store',/^https:\/\/apps\.apple\.com\/(?:[a-z]{2}\/)?app\/(?:[a-z0-9-]+\/)?id[0-9]+$/]],
 ['testFlight',['TestFlight beta',/^https:\/\/testflight\.apple\.com\/join\/[A-Za-z0-9]{8}$/]],
 ['googlePlay',['Google Play for Android and Google TV',/^https:\/\/play\.google\.com\/store\/apps\/details\?id=org\.bluefin\.android$/]],
 ['roku',['Add on Roku',/^https:\/\/my\.roku\.com\/account\/add\?channel=[A-Za-z0-9]{1,20}$/]],
]);
function installPage(app,stylesheet){
 const input=read(app,'install-channels.json');
 if(input.length>2048)throw Error('Installation channel configuration is too large.');
 const channels=JSON.parse(input.toString('utf8'));
 if(!channels||typeof channels!=='object'||Array.isArray(channels))throw Error('Invalid installation channel configuration.');
 for(const [key,value]of Object.entries(channels)){
  const channel=installationChannels.get(key);
  if(!channel||typeof value!=='string'||!channel[1].test(value)||new URL(value).href!==value)throw Error('Invalid Bluefin installation channel.');
 }
 const links=Array.from(installationChannels).flatMap(([key,[label]])=>{
  const url=Object.hasOwn(channels,key)?channels[key]:null;
  return url?['<li><a href="'+url+'" target="_blank" rel="noopener noreferrer">'+label+'</a></li>']:[];
 });
 const choices=links.length?'<ul>'+links.join('')+'</ul>':'<p>This page has no public native download. If you received a private TestFlight invitation, open it to install Bluefin. You can also use Bluefin in your browser.</p>';
 const template=read(app,'install.html').toString('utf8');
 return replace(replace(template,'./bluefin.css','./'+stylesheet,'install stylesheet'),
  '<!-- Bluefin installation channels -->',choices,'installation channels');
}
function inventory(output,details={}){
 const entries=files(output).filter(name=>name!=='asset-manifest.json').map(name=>{
  const bytes=read(output,name);
  if(bytes.length>MAX_ASSET_BYTES)throw Error('Static asset exceeds 25 MiB: '+name);
  return {path:name,bytes:bytes.length,sha256:sha(bytes)};
 });
 const value={version:1,entrypoint:'index.html',...details,assets:entries};
 write(output,'asset-manifest.json',JSON.stringify(value,null,2)+'\n');
 return value;
}
function packageWeb(engineInput,output,sourceRoot){
 const app=path.join(sourceRoot,'apps/bluefin-universal');
 if(fs.existsSync(output))throw Error('The bundle output must be a new directory.');
 const engineFiles=files(engineInput);
 if(!engineFiles.includes('bluefin_universal.js')||!engineFiles.includes('bluefin_universal_bg.wasm'))throw Error('The admitted bindgen output is incomplete.');
 const engineSource=read(engineInput,'bluefin_universal.js').toString('utf8');
 for(const name of ['webMeshCheckInvitation','webMeshBegin','webMeshResume','webMeshProceed','webMeshRequest','webMeshPlay','webMeshStop','webMeshLogout','webDeviceLinks','webPeerAudioShare','webPeerAudioClose','webPeerAudioRegister','webPeerAudioClear','webPeerAudioRenew','webPeerAudioCancelPending','webFreeBookPrepare','webFreeBookComplete','webPublicResourcePrepare','webPublicResourceComplete','webPublicYouTubePrepare','webPublicYouTubeComplete','webPublicYouTubeSourcePrepare','webPublicYouTubeSourceComplete']){
  if(!new RegExp('^export (?:async )?function '+name+'\\s*\\(','m').test(engineSource))throw Error('The admitted bindgen output is missing '+name+'.');
 }
 const wasm=read(engineInput,'bluefin_universal_bg.wasm');
 if(wasm.length<8||!wasm.subarray(0,4).equals(Buffer.from([0,97,115,109])))throw Error('The admitted Wasm artifact is invalid.');
 const css=read(app,'bluefin.css'),cssName=hashed('bluefin.css',css);
 const install=installPage(app,cssName);
 const icon=read(app,'assets/bluefin-app-512.png'),iconName=hashed('bluefin-app-512.png',icon);
 const webManifest=replace(read(app,'manifest.webmanifest').toString('utf8'),
  './assets/bluefin-app-512.png','./'+iconName,'web app icon');
 const webManifestName=hashed('manifest.webmanifest',Buffer.from(webManifest));
 function installationMetadata(html){
  return replace(replace(html,'./manifest.webmanifest','./'+webManifestName,'web app manifest'),
   './assets/bluefin-app-512.png','./'+iconName,'Apple touch icon');
 }
 fs.mkdirSync(output,{recursive:false,mode:0o755});
 const worker=read(app,'media-worker.js'),workerHash=sha(worker);
 const workerName=hashed('media-worker.js',worker),workerReference='./'+workerName;
 write(output,workerName,worker);
 const prepared=new Map();let workerConsumers=0;
 for(const name of engineFiles){
  let bytes=read(engineInput,name);
  if(name.endsWith('.js')){
   const text=bytes.toString('utf8');
   if(text.includes('./media-worker.js')){
    workerConsumers++;bytes=Buffer.from(text.split('./media-worker.js').join(workerReference));
   }
  }
  prepared.set(name,bytes);
 }
 if(workerConsumers===0)throw Error('The Rust bundle does not contain its media bridge.');
 const digest=crypto.createHash('sha256');
 for(const [name,bytes]of prepared){digest.update(name);digest.update('\0');digest.update(bytes);digest.update('\0');}
 const engine='engine-'+digest.digest('hex');
 for(const [name,bytes]of prepared)write(output,path.posix.join(engine,name),bytes);
 const vendor=path.join(app,'vendor'),hlsBytes=read(vendor,'hls.light.min.js');
 const hlsName='hls.light-'+sha(hlsBytes)+'.min.js';
 for(const name of files(vendor))write(output,'vendor/'+(name==='hls.light.min.js'?hlsName:name),read(vendor,name));
 let index=read(app,'index.html').toString('utf8');
 if(/<base(?:\s|>)/i.test(index))throw Error('The document base must remain at its deployment root.');
 write(output,cssName,css);
 index=replace(index,'./bluefin.css','./'+cssName,'stylesheet');
 const publicLive=read(app,'assets/public-live.json'),publicLiveName=hashed('public-live.json',publicLive);
 write(output,'assets/'+publicLiveName,publicLive);
 const scripts=['bootstrap.js','native-view.js','apple-music.js','music-services.js','music-library.js','free-libraries.js','device-links-view.js','public-youtube.js','sports-discovery.js'];
 if(fs.existsSync(path.join(app,'local-music.js')))scripts.push('local-music.js');
 if(fs.existsSync(path.join(app,'browse-window.js')))scripts.push('browse-window.js');
 for(const name of scripts){
  let text=read(app,name).toString('utf8');
  if(name==='native-view.js'){
   for(const logo of ['bluefin-connect-light.svg','bluefin-connect-dark.svg']){
    const image=read(app,'assets/'+logo),versionedLogo=hashed(logo,image);
    write(output,'assets/'+versionedLogo,image);
    text=replace(text,'./assets/'+logo,'./assets/'+versionedLogo,'Connect logo');
   }
  }
  if(name==='bootstrap.js'){
   text=replace(text,'./bluefin_universal.js','./'+engine+'/bluefin_universal.js','Rust engine');
   text=replace(text,'./media-worker.js',workerReference,'media worker');
  }
  if(name==='native-view.js'){text=replace(text,'./vendor/hls.light.min.js','./vendor/'+hlsName,'HLS decoder');
   text=replace(text,'./assets/public-live.json','./assets/'+publicLiveName,'free TV catalog');}
  const bytes=Buffer.from(text),versioned=hashed(name,bytes);
  write(output,versioned,bytes);
  index=replace(index,'./'+name,'./'+versioned,name);
 }
 const musicCss=read(app,'music-services.css'),musicCssName=hashed('music-services.css',musicCss);
 write(output,musicCssName,musicCss);
 index=replace(index,'./music-services.css','./'+musicCssName,'music services stylesheet');
 const libraryCss=read(app,'music-library.css'),libraryCssName=hashed('music-library.css',libraryCss);
 write(output,libraryCssName,libraryCss);
 index=replace(index,'./music-library.css','./'+libraryCssName,'music library stylesheet');
 const callbackScript=read(app,'spotify-callback.js'),callbackScriptName=hashed('spotify-callback.js',callbackScript);
 write(output,callbackScriptName,callbackScript);
 let callback=read(app,'spotify-callback.html').toString('utf8');
 callback=replace(callback,'./spotify-callback.js','./'+callbackScriptName,'Spotify callback script');
 callback=replace(callback,'./bluefin.css','./'+cssName,'callback stylesheet');
 callback=replace(callback,'./music-services.css','./'+musicCssName,'callback music stylesheet');
 callback=replace(callback,'./assets/bluefin-app-512.png','./'+iconName,'callback app icon');
 write(output,'spotify-callback.html',callback);
 for(const name of ['spotify-logo-black.png','spotify-logo-white.png'])write(output,'assets/providers/'+name,read(app,'assets/providers/'+name));
 write(output,'licenses/T3-Code-LS-LICENSE.txt',read(sourceRoot,'crates/bluefin-contract/third-party/T3-MIT-LICENSE.txt'));
 write(output,iconName,icon);
 write(output,webManifestName,webManifest);
 write(output,'index.html',installationMetadata(index));
 write(output,'install.html',installationMetadata(install));
 write(output,'mesh-policy.json',read(app,'mesh-policy.json'));
 write(output,'LICENSE',read(sourceRoot,'LICENSE'));
 // Deployment provenance and the exact corresponding-source archive are
 // supplied by the release owner from the admission receipt, never inferred.
 write(output,'SOURCE.txt','Bluefin corresponding source\n\nSource archive: ./bluefin-corresponding-source.tar.gz\nLicense: ./LICENSE\nAsset checksums: ./asset-manifest.json\n\nThe release provenance accompanying the archive identifies the admitted source revision.\n');
 return inventory(output,{engine,wasmSha256:sha(wasm),workerSha256:workerHash});
}
module.exports={packageWeb,inventory,MAX_ASSET_BYTES};
if(require.main===module){
 const [engine,output,sourceRoot,...extra]=process.argv.slice(2);
 if(extra.length||!engine||!output||!sourceRoot)throw Error('Usage: node scripts/package-bluefin-web.cjs <bindgen output> <new bundle output> <source root>');
 const value=packageWeb(path.resolve(engine),path.resolve(output),path.resolve(sourceRoot));
 process.stdout.write(JSON.stringify({engine:value.engine,wasmSha256:value.wasmSha256,
  assets:value.assets.length,maximumAssetBytes:Math.max(...value.assets.map(file=>file.bytes))})+'\n');
}

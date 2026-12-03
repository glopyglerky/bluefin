'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict');
const fs=require('node:fs'),os=require('node:os'),path=require('node:path'),crypto=require('node:crypto');
const {packageWeb,MAX_ASSET_BYTES}=require('../../../scripts/package-bluefin-web.cjs');
const connectLogos=['bluefin-connect-light.svg','bluefin-connect-dark.svg'];
function fixture(t){
 const root=fs.mkdtempSync(path.join(os.tmpdir(),'bluefin-package-'));t.after(()=>fs.rmSync(root,{recursive:true,force:true}));
 const source=path.join(root,'source'),app=path.join(source,'apps/bluefin-universal'),engine=path.join(root,'engine'),output=path.join(root,'bundle');
 fs.mkdirSync(path.join(app,'assets'),{recursive:true});
 const installMetadata='<link rel="manifest" href="./manifest.webmanifest"><link rel="apple-touch-icon" href="./assets/bluefin-app-512.png">';
 fs.copyFileSync(path.join(__dirname,'../assets/public-live.json'),path.join(app,'assets/public-live.json'));
 fs.copyFileSync(path.join(__dirname,'../manifest.webmanifest'),path.join(app,'manifest.webmanifest'));
 fs.copyFileSync(path.join(__dirname,'../assets/bluefin-app-512.png'),path.join(app,'assets/bluefin-app-512.png'));
 for(const logo of connectLogos)fs.copyFileSync(path.join(__dirname,'../assets',logo),path.join(app,'assets',logo));
 fs.mkdirSync(path.join(app,'vendor'),{recursive:true});fs.mkdirSync(path.join(engine,'snippets/bridge'),{recursive:true});
 fs.writeFileSync(path.join(app,'index.html'),installMetadata+'<link href="./bluefin.css"><link href="./music-services.css"><link href="./music-library.css"><script src="./bootstrap.js"></script><script src="./apple-music.js"></script><script src="./music-services.js"></script><script src="./music-library.js"></script><script src="./free-libraries.js"></script><script src="./device-links-view.js"></script><script src="./public-youtube.js"></script><script src="./sports-discovery.js"></script><script src="./native-view.js"></script>');
 fs.writeFileSync(path.join(app,'install.html'),installMetadata+'<meta name="referrer" content="no-referrer"><link href="./bluefin.css"><!-- Bluefin installation channels --><a href="./">Continue in the browser</a>');
 fs.writeFileSync(path.join(app,'install-channels.json'),'{}');
 fs.writeFileSync(path.join(app,'bluefin.css'),'body{color:#006e91}');
 fs.writeFileSync(path.join(app,'bootstrap.js'),"import('./bluefin_universal.js');new URL('./media-worker.js',document.baseURI);");
 fs.writeFileSync(path.join(app,'native-view.js'),"new URL('./vendor/hls.light.min.js',document.baseURI);new URL('./assets/public-live.json',document.baseURI);");
 fs.appendFileSync(path.join(app,'native-view.js'),JSON.stringify(connectLogos.map(logo=>'./assets/'+logo)));
 fs.writeFileSync(path.join(app,'apple-music.js'),"globalThis.BluefinAppleMusic={};");
 fs.writeFileSync(path.join(app,'music-services.js'),"globalThis.BluefinMusicServices={};");
 fs.writeFileSync(path.join(app,'music-library.js'),"globalThis.BluefinMusicLibrary={};");
 fs.writeFileSync(path.join(app,'device-links-view.js'),"globalThis.BluefinDeviceLinks={};");
 fs.writeFileSync(path.join(app,'public-youtube.js'),"globalThis.BluefinPublicYouTube={};");
 fs.writeFileSync(path.join(app,'sports-discovery.js'),"globalThis.BluefinSportsDiscovery={};");
 fs.writeFileSync(path.join(app,'free-libraries.js'),"globalThis.BluefinFreeLibraries={};");
 fs.writeFileSync(path.join(app,'music-library.css'),".unified-music-panel{color:inherit}");
 fs.writeFileSync(path.join(app,'music-services.css'),'.music-services-panel{color:inherit}');
 fs.copyFileSync(path.join(__dirname,'../spotify-callback.html'),path.join(app,'spotify-callback.html'));
 fs.copyFileSync(path.join(__dirname,'../spotify-callback.js'),path.join(app,'spotify-callback.js'));
 fs.mkdirSync(path.join(app,'assets/providers'),{recursive:true});
 for(const name of ['spotify-logo-black.png','spotify-logo-white.png'])fs.copyFileSync(path.join(__dirname,'../assets/providers',name),path.join(app,'assets/providers',name));

 fs.writeFileSync(path.join(app,'media-worker.js'),'self.addEventListener("fetch",()=>{});');
 fs.writeFileSync(path.join(app,'mesh-policy.json'),'{"version":1,"enabled":false,"relays":[]}');
 fs.writeFileSync(path.join(app,'vendor/hls.light.min.js'),'globalThis.Hls={};');
 fs.writeFileSync(path.join(app,'vendor/LICENSE'),'fixture decoder license');
 fs.writeFileSync(path.join(source,'LICENSE'),'fixture app license');
 const t3=path.join(source,'crates/bluefin-contract/third-party');fs.mkdirSync(t3,{recursive:true});
 fs.copyFileSync(path.join(__dirname,'../../../crates/bluefin-contract/third-party/T3-MIT-LICENSE.txt'),path.join(t3,'T3-MIT-LICENSE.txt'));
 fs.writeFileSync(path.join(engine,'bluefin_universal.js'),"import './snippets/bridge/mesh-platform.js';\n"+
  ['webMeshCheckInvitation','webMeshBegin','webMeshResume','webMeshProceed','webMeshRequest','webMeshPlay','webMeshStop','webMeshLogout','webDeviceLinks','webPeerAudioShare','webPeerAudioClose','webPeerAudioRegister','webPeerAudioClear','webPeerAudioRenew','webPeerAudioCancelPending','webFreeBookPrepare','webFreeBookComplete','webPublicResourcePrepare','webPublicResourceComplete','webPublicYouTubePrepare','webPublicYouTubeComplete','webPublicYouTubeSourcePrepare','webPublicYouTubeSourceComplete']
   .map(name=>'export function '+name+'() {}').join('\n'));
 fs.writeFileSync(path.join(engine,'bluefin_universal_bg.wasm'),Buffer.from([0,97,115,109,1,0,0,0]));
 fs.writeFileSync(path.join(engine,'snippets/bridge/mesh-platform.js'),"new URL('./media-worker.js',document.baseURI);");
 fs.writeFileSync(path.join(engine,'snippets/bridge/web-player.js'),"new URL('./media-worker.js',document.baseURI);");
 fs.writeFileSync(path.join(engine,'snippets/bridge/device-peer-media-platform.js'),"new URL('./media-worker.js',document.baseURI);");
 return {source,app,engine,output};
}
test('packaging pins the complete engine and every worker consumer while retaining document scope',t=>{
 const f=fixture(t),manifest=packageWeb(f.engine,f.output,f.source);
 const index=fs.readFileSync(path.join(f.output,'index.html'),'utf8');
 assert.match(index,/apple-music-[a-f0-9]{64}\.js/);
 assert(!index.includes('<base'));assert(!index.includes('./native-view.js'));assert.match(index,/native-view-[a-f0-9]{64}\.js/);
 const bootstrap=manifest.assets.find(file=>/^bootstrap-/.test(file.path));
 const boot=fs.readFileSync(path.join(f.output,bootstrap.path),'utf8');
 assert(boot.includes('./'+manifest.engine+'/bluefin_universal.js'));
 const reference='./media-worker-'+manifest.workerSha256+'.js';
 assert(boot.includes(reference));
 assert(!fs.existsSync(path.join(f.output,'media-worker.js')));
 for(const name of ['mesh-platform.js','web-player.js','device-peer-media-platform.js']){
  assert(fs.readFileSync(path.join(f.output,manifest.engine,'snippets/bridge',name),'utf8').includes(reference));
 }
 assert(!fs.existsSync(path.join(f.output,'bluefin_universal.js')));
 assert.equal(fs.readFileSync(path.join(f.output,'licenses/T3-Code-LS-LICENSE.txt'),'utf8'),fs.readFileSync(path.join(f.source,'crates/bluefin-contract/third-party/T3-MIT-LICENSE.txt'),'utf8'));
 for(const entry of manifest.assets){
  const bytes=fs.readFileSync(path.join(f.output,entry.path));
  assert.equal(bytes.length,entry.bytes);assert.equal(crypto.createHash('sha256').update(bytes).digest('hex'),entry.sha256);
 }
 const second=path.join(path.dirname(f.output),'second');
 assert.deepEqual(packageWeb(f.engine,second,f.source),manifest);
});
test('a bridge-only source change gets a different engine address even with the same Wasm',t=>{
 const f=fixture(t),first=packageWeb(f.engine,f.output,f.source);
 fs.appendFileSync(path.join(f.engine,'snippets/bridge/mesh-platform.js'),'\n// changed bridge\n');
 const second=packageWeb(f.engine,path.join(path.dirname(f.output),'second'),f.source);
 assert.equal(first.wasmSha256,second.wasmSha256);assert.notEqual(first.engine,second.engine);
});
test('worker updates have distinct immutable resource paths for open older pages',t=>{
 const f=fixture(t),first=packageWeb(f.engine,f.output,f.source);
 fs.appendFileSync(path.join(f.app,'media-worker.js'),'\n// next media release\n');
 const secondOutput=path.join(path.dirname(f.output),'second');
 const second=packageWeb(f.engine,secondOutput,f.source);
 function workerURL(manifest,output){
  const bootstrap=manifest.assets.find(file=>/^bootstrap-/.test(file.path));
  const boot=fs.readFileSync(path.join(output,bootstrap.path),'utf8');
  const reference=boot.match(/new URL\('([^']*media-worker[^']*)',document.baseURI\)/)?.[1];
  assert(reference,'The document must name its own media worker.');
  return new URL(reference,'https://client.example/');
 }
 const oldURL=workerURL(first,f.output),newURL=workerURL(second,secondOutput);
 assert.notEqual(oldURL.pathname,newURL.pathname,'A query parameter cannot pin a mutable worker resource.');
 assert.equal(oldURL.search,'');assert.equal(newURL.search,'');
 assert.equal(first.wasmSha256,second.wasmSha256);assert.notEqual(first.engine,second.engine);
 for(const [manifest,output,url]of [[first,f.output,oldURL],[second,secondOutput,newURL]]){
  const bytes=fs.readFileSync(path.join(output,url.pathname.slice(1)));
  assert.equal(crypto.createHash('sha256').update(bytes).digest('hex'),manifest.workerSha256);
 }
});
test('Connect resolves both exact palette logos from the packaged browser view',t=>{
 const f=fixture(t),manifest=packageWeb(f.engine,f.output,f.source);
 const view=manifest.assets.find(file=>/^native-view-/.test(file.path));
 const js=fs.readFileSync(path.join(f.output,view.path),'utf8');
 for(const logo of connectLogos){
  const source=fs.readFileSync(path.join(f.app,'assets',logo));
  const digest=crypto.createHash('sha256').update(source).digest('hex');
  const packaged='assets/'+logo.replace('.svg','-'+digest+'.svg');
  assert(js.includes('./'+packaged));
  assert(!js.includes('./assets/'+logo));
  assert(manifest.assets.some(file=>file.path===packaged&&file.sha256===digest));
  assert.deepEqual(fs.readFileSync(path.join(f.output,packaged)),source);
 }
});
test('packaging rejects oversized assets and filesystem links',t=>{
 const f=fixture(t);fs.writeFileSync(path.join(f.engine,'oversized.bin'),Buffer.alloc(MAX_ASSET_BYTES+1));
 assert.throws(()=>packageWeb(f.engine,f.output,f.source),/exceeds 25 MiB/);
 const g=fixture(t);fs.symlinkSync(path.join(g.source,'LICENSE'),path.join(g.engine,'linked-license'));
 assert.throws(()=>packageWeb(g.engine,g.output,g.source),/symbolic links/);
});
test('the install page offers only configured platform destinations and preserves browser access',t=>{
 const f=fixture(t);
 const channels={
  appleStore:'https://apps.apple.com/us/app/bluefin/id1234567890',
  testFlight:'https://testflight.apple.com/join/AbCd1234',
  googlePlay:'https://play.google.com/store/apps/details?id=org.bluefin.android',
  roku:'https://my.roku.com/account/add?channel=BluefinBeta',
 };
 fs.writeFileSync(path.join(f.app,'install-channels.json'),JSON.stringify(channels));
 const manifest=packageWeb(f.engine,f.output,f.source);
 const install=fs.readFileSync(path.join(f.output,'install.html'),'utf8');
 assert(manifest.assets.some(entry=>entry.path==='install.html'));
 assert.match(install,/bluefin-[a-f0-9]{64}\.css/);
 assert.match(install,/no-referrer/);
 assert.match(install,/Continue in the browser/);
 for(const url of Object.values(channels))assert(install.includes('href="'+url+'" target="_blank" rel="noopener noreferrer"'));
 const closed=fixture(t);
 packageWeb(closed.engine,closed.output,closed.source);
 assert(!fs.readFileSync(path.join(closed.output,'install.html'),'utf8').includes('https://'));
});
test('packaging rejects off-platform destinations and invitation data in an install URL',t=>{
 const f=fixture(t);
 for(const channels of [
  {testFlight:'https://testflight.apple.com.example/join/AbCd1234'},
  {testFlight:'https://testflight.apple.com/join/AbCd1234#bluefin-connect=example'},
  {appleStore:'https://apps.apple.com/us/app/bluefin/id1234567890?invitation=example'},
  {googlePlay:'https://play.google.com/store/apps/details?id=other.package'},
  {roku:'https://my.roku.com/account/add?channel=Bluefin&token=example'},
  {custom:'https://example.com/bluefin'},
 ]){
  fs.writeFileSync(path.join(f.app,'install-channels.json'),JSON.stringify(channels));
  assert.throws(()=>packageWeb(f.engine,f.output,f.source),/Invalid Bluefin installation channel/);
  assert(!fs.existsSync(f.output));
 }
});
test('installed web launches use the application root without carrying an invitation',t=>{
 const f=fixture(t),assets=packageWeb(f.engine,f.output,f.source).assets;
 const entry=assets.find(file=>/^manifest-[a-f0-9]{64}\.webmanifest$/.test(file.path));
 assert(entry);
 const manifest=JSON.parse(fs.readFileSync(path.join(f.output,entry.path),'utf8'));
 const base=new URL(entry.path,'https://bluefin.test/web/bluefin/');
 assert.equal(manifest.name,'Bluefin');
 assert.equal(manifest.display,'standalone');
 // An omitted id defaults to the resolved start URL. A relative id would
 // instead resolve against the origin and collide with other installed apps.
 assert(!Object.hasOwn(manifest,'id'));
 for(const field of ['start_url','scope']){
  assert.equal(new URL(manifest[field],base).href,'https://bluefin.test/web/bluefin/');
 }
 assert.equal(manifest.icons.length,1);
 const icon=manifest.icons[0],iconPath=new URL(icon.src,base).pathname.split('/').pop();
 assert.equal(icon.sizes,'512x512');
 assert.equal(icon.type,'image/png');
 assert.equal(icon.purpose,'any');
 const png=fs.readFileSync(path.join(f.output,iconPath));
 assert(png.subarray(0,8).equals(Buffer.from([137,80,78,71,13,10,26,10])));
 assert.equal(png.readUInt32BE(16),512);assert.equal(png.readUInt32BE(20),512);
 assert(assets.some(file=>file.path===iconPath));
 for(const file of ['index.html','install.html']){
  const html=fs.readFileSync(path.join(f.output,file),'utf8');
  assert(html.includes('href="./'+entry.path+'"'));
  assert(html.includes('href="./'+iconPath+'"'));
  assert(!html.includes('href="./assets/bluefin-app-512.png"'));
 }
});

test('music services and the registered callback are packaged with immutable script/style references',t=>{
 const f=fixture(t),manifest=packageWeb(f.engine,f.output,f.source);
 const index=fs.readFileSync(path.join(f.output,'index.html'),'utf8');
 assert.match(index,/music-services-[a-f0-9]{64}\.js/);
 assert.match(index,/music-services-[a-f0-9]{64}\.css/);
 assert.match(index,/music-library-[a-f0-9]{64}\.js/);
 assert.match(index,/free-libraries-[a-f0-9]{64}\.js/);
 assert.match(index,/music-library-[a-f0-9]{64}\.css/);
 const callback=fs.readFileSync(path.join(f.output,'spotify-callback.html'),'utf8');
 assert.match(callback,/spotify-callback-[a-f0-9]{64}\.js/);
 assert.match(callback,/music-services-[a-f0-9]{64}\.css/);
 assert.match(callback,/connect-src 'none'/);assert.match(callback,/no-referrer/);
 for(const name of ['spotify-logo-black.png','spotify-logo-white.png']){
  const asset='assets/providers/'+name;
  assert(manifest.assets.some(entry=>entry.path===asset));
  assert.deepEqual(fs.readFileSync(path.join(f.output,asset)),fs.readFileSync(path.join(f.app,asset)));
 }
});

test('packaging rejects a stale connection engine before publishing any bundle files',t=>{
 for(const name of ['webMeshCheckInvitation','webMeshRequest','webFreeBookPrepare','webFreeBookComplete','webPublicResourcePrepare','webPublicResourceComplete','webPublicYouTubePrepare','webPublicYouTubeComplete','webPublicYouTubeSourcePrepare','webPublicYouTubeSourceComplete']){
  const f=fixture(t),glue=path.join(f.engine,'bluefin_universal.js');
  fs.writeFileSync(glue,fs.readFileSync(glue,'utf8').replace('export function '+name+'() {}',''));
  assert.throws(()=>packageWeb(f.engine,f.output,f.source),new RegExp('missing '+name));
  assert(!fs.existsSync(f.output));
 }
});


test('release packaging binds the public channel catalog to the exact presentation generation',t=>{
 const f=fixture(t),manifest=packageWeb(f.engine,f.output,f.source);
 const asset=manifest.assets.find(row=>/^assets\/public-live-[a-f0-9]{64}\.json$/.test(row.path));assert(asset);
 assert.deepEqual(fs.readFileSync(path.join(f.output,asset.path)),fs.readFileSync(path.join(f.app,'assets/public-live.json')));
 const script=manifest.assets.find(row=>/^native-view-/.test(row.path));
 assert(fs.readFileSync(path.join(f.output,script.path),'utf8').includes('./'+asset.path));
});

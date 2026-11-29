// Executes the shipped progressive view with unavailable Wasm, IndexedDB and
// workers. Browser decoding/visual parity remain separate device checks.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const {webcrypto}=require('node:crypto');
const {File}=require('node:buffer');
const source=name=>fs.readFileSync(path.join(__dirname,'..',name),'utf8');
class Element{
 constructor(tag){this.tagName=tag.toUpperCase();this.children=[];this.dataset={};this.style={setProperty(name,value){this[name]=String(value);},getPropertyValue(name){return this[name]||'';}};this.attributes={};this.listeners={};this.value='';this.text='';this.className='';this.classList={add(){},remove(){},toggle(){}};}
 append(...values){this.children.push(...values);}
 prepend(...values){this.children.unshift(...values);}
 replaceChildren(...values){this.children=values;}
 setAttribute(k,v){this.attributes[k]=String(v);}
 getAttribute(k){return this.attributes[k]||null;}
 removeAttribute(k){delete this.attributes[k];if(k==='src')this.src='';}
 addEventListener(k,f){this.listeners[k]=f;}
 remove(){this.removed=true;}
 get lastChild(){return this.children.at(-1);}
 set textContent(v){this.text=String(v);this.children=[];}
 get textContent(){return this.text+this.children.map(c=>c.textContent||'').join(' ');}
}
function browserFailure(message){return Object.assign(Error(message),{bluefinBrowserCapability:true});}
function setup({unifiedMusic=false,meshFailure=false,leaseOrigin='',holdLogin=false,holdLease=false,cookieStatus=200,cookieMalformed=false,cookieCreateStatus=200,tvAdvertisement=true,nativeHls=true,audioPlayable=true,launchCode='',engine,apiResponse,appleMusicCreate,language="en-US",layout,clock=Date,timers={}}={}){
 const root=new Element('div'),video=new Element('video'),labels=new Map(),events={},documentEvents={},requests=[],pending={};
 Object.assign(video,{paused:true,duration:60,currentTime:0,src:'',
  pause(){this.paused=true;},load(){},play(){this.paused=false;this.playCalls=(this.playCalls||0)+1;return Promise.resolve();},canPlayType(type){return (type==='audio/mpeg'?audioPlayable:nativeHls)?'probably':'';}});
 labels.set('app',root);labels.set('media',video);
 const document={baseURI:'https://bluefin.test/web/bluefin/',body:new Element('body'),head:new Element('head'),activeElement:null,
  createTextNode:text=>{const node=new Element('text');node.textContent=text;return node;},createElement:tag=>new Element(tag),createElementNS:(_ns,tag)=>new Element(tag),createDocumentFragment:()=>new Element('fragment'),
  getElementById:id=>{if(!labels.has(id))labels.set(id,new Element('div'));return labels.get(id);},
  querySelectorAll:()=>[],addEventListener(name,fn){const previous=documentEvents[name];documentEvents[name]=(...args)=>{previous?.(...args);fn(...args);};}};
 const user='11111111111141118111111111111111',item={Id:'22222222222242228222222222222222',Name:'Original test tone',Type:'Audio'};
 const fetch=async(url,options={})=>{
  const u=new URL(url);requests.push({url:u.href,options});
  const custom=await apiResponse?.(u,options);if(custom!==undefined)return custom;
  let body;
  if(u.pathname==='/Bluefin/Web/v1'&&cookieStatus!==200)return new Response('{}',{status:cookieStatus});
  if(u.pathname==='/Bluefin/Web/v1/leases'&&cookieCreateStatus!==200)return new Response('{}',{status:cookieCreateStatus});
  if(u.pathname==='/Users/AuthenticateByName'&&holdLogin)await new Promise(resolve=>pending.login=resolve);
  if(u.pathname==='/Bluefin/Web/v1/leases'&&options.method==='POST'&&holdLease)await new Promise(resolve=>pending.lease=resolve);
  if(u.pathname==='/System/Info/Public')body={ServerName:'Bluefin'};
  else if(u.pathname==='/Bluefin/Accounts/Options')body={passkeys:true,quickConnect:true};
  else if(u.pathname==='/Users/AuthenticateByName')body={AccessToken:'synthetic-private-bearer',User:{Id:user,Name:'Listener'}};
  else if(u.pathname==='/Bluefin/YouTube/Prepare')body={schemaVersion:1,videoId:JSON.parse(options.body).videoId,availability:'ready',embeddable:true,madeForKids:false,checkedAt:Math.floor(Date.now()/1000),expiresAt:Math.floor(Date.now()/1000)+300};
  else if(u.pathname==='/Bluefin/Home/Recommendations')return new Response('{}',{status:404});
  else if(u.pathname==='/Movies/Recommendations')body=[];
  else if(u.pathname==='/Bluefin/Capabilities')body={protocolVersion:1,viewer:{userId:user},librarySearch:{version:1,explicitSort:true,sortBy:['SortName','DateCreated','PremiereDate'],sortOrder:['Ascending','Descending']}};
  else if(u.pathname==='/Bluefin/Accounts/Mesh/Invite'){const appearance=JSON.parse(options.body).appearance||'light';body={singleUse:true,intent:'login',code:'MC1-INVITATION',webLink:'https://bluefin.test/web/bluefin/#bluefin-connect=MC1-INVITATION',appearance,pngBase64:appearance==='dark'?'iVBORw0KGgpE':'iVBORw0KGgo=',alternatePngBase64:appearance==='dark'?'iVBORw0KGgo=':'iVBORw0KGgpE',handle:'a'.repeat(64),expiresAtUnixMs:clock.now()+600000};}
  else if(u.pathname==='/Bluefin/Web/v1')body={version:cookieMalformed?99:1,cookieMediaLease:true,expiresInSeconds:300,maxSessionSeconds:7200,idleSeconds:90};
  else if(u.pathname==='/Bluefin/Web/v1/leases')body={version:1,mediaUrl:leaseOrigin+'/Bluefin/Web/v1/media/'+'a'.repeat(64)+'/0',
   releaseUrl:'/Bluefin/Web/v1/leases/'+'a'.repeat(64),renewUrl:'/Bluefin/Web/v1/leases/'+'a'.repeat(64),
   expiresInSeconds:300,idleSeconds:90,playSessionId:'33333333333343338333333333333333'};
  else if(u.pathname==='/Bluefin/TV/v1')body={version:1,mediaLease:tvAdvertisement,absoluteSeconds:7200,idleSeconds:90};
  else if(u.pathname==='/Bluefin/TV/v1/leases'&&options.method==='POST')body={version:1,
   mediaUrl:'/Bluefin/TV/v1/media/'+'b'.repeat(64)+'/0',releaseUrl:'/Bluefin/TV/v1/leases/'+'b'.repeat(64),
   expiresInSeconds:7200,idleSeconds:90,playSessionId:'33333333333343338333333333333333'};
  else if(u.pathname.endsWith('/Views'))body={Items:[{...item,Type:'CollectionFolder',Name:'Music'}]};
  else if(u.pathname.endsWith('/Latest'))body=[item];
  else if(u.pathname.endsWith('/Resume')||u.pathname==='/Shows/NextUp')body={Items:[]};
  else body={Items:[item]};
  return new Response(JSON.stringify(body),{headers:{'Content-Type':'application/json'}});
 };
 const register=(name,fn)=>{const previous=events[name];events[name]=(...args)=>{previous?.(...args);fn(...args);};};
 const context=vm.createContext({document,location:new URL(document.baseURI),navigator:{language},
  crypto:webcrypto,URL,Uint8Array,Uint32Array,Blob,File,TextEncoder,TextDecoder,AbortController,Response,fetch,Date:clock,
  performance,queueMicrotask,setTimeout:timers.setTimeout||setTimeout,clearTimeout:timers.clearTimeout||clearTimeout,setInterval:()=>1,clearInterval(){},addEventListener:register,
   CustomEvent:class {constructor(type,options){this.type=type;this.detail=options.detail;}},dispatchEvent:event=>events[event.type]?.(event),
  isSecureContext:true,WebAssembly:undefined});
 if(layout){
  const observers=[];
  context.ResizeObserver=class {
   constructor(callback){this.callback=callback;this.targets=new Set();observers.push(this);}
   observe(element){this.targets.add(element);}
   disconnect(){this.targets.clear();}
  };
  layout.resizeElement=element=>{for(const observer of observers)if(observer.targets.has(element))observer.callback([{target:element}]);};
  const html=new Element('html');document.documentElement=html;
  html.style.removeProperty=function(name){delete this[name];};
  Object.defineProperty(context,'innerHeight',{get:()=>layout.height});
  context.matchMedia=query=>({matches:query==='(min-width: 900px)'&&layout.width>=900});
  context.getComputedStyle=()=>({fontSize:String(layout.fontSize||17)+'px'});
  root.clientWidth=layout.width;
  const elements=()=>{const found=[];const visit=e=>{if(!e?.children)return;found.push(e);for(const child of e.children)visit(child);};visit(root);return found;};
  const hasClass=(element,name)=>String(element.className||'').split(/\s+/).includes(name);
  const bounds=element=>{
   if(hasClass(element,'tabbar'))return {top:layout.height-layout.navHeight-12,bottom:layout.height-12,height:layout.navHeight,width:layout.width};
   if(hasClass(element,'mini-player')||hasClass(element,'apple-music-mini')){
    const bottom=layout.height-12-(layout.width<900?(parseFloat(html.style.getPropertyValue('--bluefin-measured-nav-height'))||68)+24:0);
    const height=hasClass(element,'apple-music-mini')?(layout.appleMiniHeight??layout.miniHeight):layout.miniHeight;
    return {top:bottom-height,bottom,height,width:layout.width};
   }
   return {top:0,bottom:0,height:0,width:layout.width};
  };
  const create=document.createElement;
  document.createElement=tag=>{const element=create(tag);element.getBoundingClientRect=()=>bounds(element);
   Object.defineProperty(element,'isConnected',{get:()=>elements().includes(element)});return element;};
  root.querySelectorAll=selector=>elements().filter(element=>selector.split(',').some(part=>part.startsWith('.')&&hasClass(element,part.slice(1))));
  root.querySelector=selector=>root.querySelectorAll(selector)[0]||null;
 }
 context.window=context;
  if(appleMusicCreate)context.BluefinAppleMusic={create:options=>appleMusicCreate(options,document)};
 context.takeBluefinLaunch=()=>{const code=launchCode;launchCode='';return code;};
 // Synthetic capsules isolate presentation behavior from the separately qualified Rust parser.
 context.BluefinRuntime={engine:engine?async()=>({webMeshCheckInvitation(){},...await engine()}):(async()=>{throw browserFailure(meshFailure?'Blocked optional engine':'Wasm unavailable');}),ready:()=>null,
  bounded:promise=>promise};
 Object.defineProperty(context,'indexedDB',{get(){throw Error('Default view touched IndexedDB');}});
 Object.defineProperty(context,'localStorage',{get(){throw Error('Default view touched localStorage');}});
 Object.defineProperty(context,'sessionStorage',{get(){throw Error('Default view touched sessionStorage');}});
 vm.runInContext(source('local-music.js'),context);
 vm.runInContext(source('browse-window.js'),context);
 if(unifiedMusic)vm.runInContext(source('music-library.js'),context);
 const script=source('native-view.js').replace(/\}\)\(\);\s*$/,'globalThis.contract={catalogRequest,providerRegistry,openPublicBrowse,searchPublicCatalog,openAppleMusicPage,openAccountConnection,youtubeVideoDestination,openYouTubePlayer,closeYouTubePlayer,offerRow,enterWatchRoom,leaveWatchRoom,perform,lookupSearchFacet,artworkSource,artKey,validateSingManifest,singPcm,singLyrics,prepareSing,activateSing,retireSing,runSing,seekLyric,sportsLogo,followSportsTeam,loadLyrics,pumpArtwork,clearImages,state,connect,signIn,navigate,openItem,beginMesh,play,signOut,stopPlayback,render,nativeLeasePath,tvLeasePath,leaseRequest,issueInvite,openLocalMusic,addLocalFiles,localItems,localOwner,loadRoute,reportProgress,playbackTimeline,seekPlayback,toggleShuffle,playShuffled,startSearch,openSearch,searchCall,loadMoreSearch,loadSearchFacets,recordHomeSearch,clearHomeSearchHistory,importInvitationImage:readInvitationImage};})();');
 vm.runInContext(script,context);
 return {context,ui:context.contract,root,video,requests,events,documentEvents,item,pending};
}
test('ordinary HTML controls and HTTPS library work without Wasm, storage, or workers',async()=>{
 const t=setup();assert.match(t.root.textContent,/Connect with QR and passkey/);assert.equal(t.requests.length,0);
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.navigate('Library');t.ui.render();
 assert.match(t.root.textContent,/Collections/);assert.match(t.root.textContent,/Music/);
 assert(!t.root.textContent.includes('synthetic-private-bearer'));
 assert(t.requests.every(r=>!r.url.includes('synthetic-private-bearer')));
 assert(t.requests.every(r=>r.options.redirect==='error'));
 await t.ui.signOut();assert.equal(t.ui.state.session,null);
});
test('blocked PQ capability never redeems a QR over HTTPS or signs in implicitly',async()=>{
 const t=setup({meshFailure:true});
 await assert.rejects(t.ui.beginMesh('MC1-EXAMPLE','',false),/Blocked optional engine/);
 assert.equal(t.requests.length,0);assert.equal(t.ui.state.session,null);
});
test('HTTPS origin and media lease escapes are rejected before playback',async()=>{
 const t=setup({leaseOrigin:'https://unrelated.test'});
 await assert.rejects(t.ui.connect('https://unrelated.test'),/trusted HTTPS Bluefin page/);
 assert.equal(t.requests.length,0);
 for(const raw of ['https://evil.test/Bluefin/Web/v1/media/'+'a'.repeat(64)+'/0',
  '/Bluefin/Web/v1/media/'+'a'.repeat(64)+'/0?token=x',
  '/Bluefin/Web/v1/media/'+'a'.repeat(64)+'/../0'])
  assert.throws(()=>t.ui.nativeLeasePath(raw,'media'));
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await assert.rejects(t.ui.play(t.item),/Invalid playback lease route/);
 assert.equal(t.video.src,'');
});
test('native media uses a scoped cookie route without a worker or bearer URL',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.play(t.item);assert.match(t.video.src,/^https:\/\/bluefin.test\/Bluefin\/Web\/v1\/media\/[a-f0-9]{64}\/0$/);
 assert(!t.video.src.includes('synthetic-private-bearer'));assert.equal(t.video.paused,false);
 await t.ui.signOut();assert.equal(t.video.src,'');assert(t.requests.some(r=>r.options.method==='DELETE'&&r.url.includes('/Bluefin/Web/v1/leases/')));
});
test('page retirement erases in-memory HTTP credentials and requests remote cleanup',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 t.events.pagehide();assert.equal(t.ui.state.session,null);assert.equal(t.video.src,'');
 assert(t.requests.some(r=>r.url.endsWith('/Sessions/Logout')&&r.options.keepalive===true));
});
test('mesh journal is temporary by default and enforces exact revision retry',async()=>{
 const events={},context=vm.createContext({crypto:webcrypto,TextEncoder,TextDecoder,Uint8Array,ArrayBuffer,URL,
  location:new URL('https://bluefin.test/web/bluefin/'),isSecureContext:true,navigator:{},
  document:{addEventListener:(n,f)=>events[n]=f},addEventListener(){},dispatchEvent(){},CustomEvent:class{},
  setTimeout,clearTimeout});
 Object.defineProperty(context,'indexedDB',{get(){throw Error('Protected storage blocked');}});
 const script=source('mesh-platform.js').replace(/\bexport /g,'')+'\nglobalThis.journal={loadMeshVault,saveMeshVault,selectMeshStorage,clearEphemeralMeshVault};';
 vm.runInContext(script,context);const j=context.journal;
 assert.deepEqual(JSON.parse(await j.loadMeshVault()),{revision:0,value:null});
 await j.saveMeshVault(0,'saved exact request');
 assert.deepEqual(JSON.parse(await j.loadMeshVault()),{revision:1,value:'saved exact request'});
 await assert.rejects(j.saveMeshVault(0,'different request'),/changed/);
 // A retirement based on an older Pairing read cannot erase a Finish that
 // another operation durably prepared before attempting transport.
 const beforeFinish=JSON.parse(await j.loadMeshVault());
 await j.saveMeshVault(beforeFinish.revision,'saved exact signed Finish');
 await assert.rejects(j.saveMeshVault(beforeFinish.revision,null),/changed/);
 assert.deepEqual(JSON.parse(await j.loadMeshVault()),{revision:2,value:'saved exact signed Finish'});
 await assert.rejects(j.selectMeshStorage(true),/already active/);
 j.clearEphemeralMeshVault();assert.equal(JSON.parse(await j.loadMeshVault()).value,null);
 await assert.rejects(j.selectMeshStorage(true),/Protected connection storage unavailable/);
});
test('tiny-Wasm denial does not import the optional Rust module',async()=>{
 const context=vm.createContext({isSecureContext:true,location:new URL('https://bluefin.test/'),WebAssembly:undefined,setTimeout,clearTimeout});
 context.window=context;vm.runInContext(source('bootstrap.js'),context);
 await assert.rejects(context.BluefinRuntime.engine(),/HTTPS library remains available/);
 assert.equal(context.BluefinRuntime.ready(),undefined);
});

async function until(check){for(let n=0;n<100;n++){if(check())return;await new Promise(setImmediate);}assert.fail('pending boundary was not reached');}
test('a login minted after pagehide is revoked instead of adopted',async()=>{
 const t=setup({holdLogin:true});await t.ui.connect('https://bluefin.test');
 const login=t.ui.signIn('Listener','example-password',false);const result=assert.rejects(login,/page or account changed/);
 await until(()=>t.pending.login);t.events.pagehide();t.pending.login();await result;
 assert.equal(t.ui.state.session,null);
 assert(t.requests.some(r=>r.url.endsWith('/Sessions/Logout')&&r.options.keepalive===true));
 assert(!t.root.textContent.includes('Original test tone'));
});
test('a delayed optional runtime cannot begin pairing after pagehide',async()=>{
 const t=setup();let resolve,begin=0,retire=0;
 t.context.BluefinRuntime.engine=()=>new Promise(r=>resolve=r);
 const attempt=t.ui.beginMesh('MC1-EXAMPLE','',false);const result=assert.rejects(attempt,/page or account changed/);
 await until(()=>resolve);t.events.pagehide();
 resolve({webMeshBegin(){begin++;return Promise.resolve('{"kind":"pairing"}');},webMeshPageExit(){retire++;}});
 await result;assert.equal(begin,0);assert.equal(retire,0);assert.equal(t.requests.length,0);
 assert.equal(t.ui.state.code,'');assert.equal(t.ui.state.capability,null);assert.equal(t.ui.state.session,null);
});
test('a late capability rejection cannot reopen its dialog after pagehide',async()=>{
 const t=setup({launchCode:'MC1-EXAMPLE'});let rejectEngine;
 t.context.BluefinRuntime.engine=()=>new Promise((_resolve,reject)=>{rejectEngine=reject;});
 const attempt=t.ui.beginMesh('MC1-EXAMPLE','',false);const result=assert.rejects(attempt,/Late engine failure/);
 await until(()=>rejectEngine);t.events.pagehide();rejectEngine(browserFailure('Late engine failure'));
 await result;assert.equal(t.ui.state.capability,null);assert.equal(t.ui.state.code,'');assert.equal(t.requests.length,0);
});
test('a Begin reply arriving after pagehide cannot restore the cleared pairing view',async()=>{
 let resolveBegin;const checked=[];
 const t=setup({launchCode:'MC1-EXAMPLE',engine:async()=>({
  webMeshCheckInvitation(code){checked.push(code);},
  webMeshBegin:()=>new Promise(resolve=>{resolveBegin=resolve;})
 })});
 const attempt=t.ui.beginMesh('MC1-EXAMPLE','',false);const result=assert.rejects(attempt,/page or account changed/);
 await until(()=>resolveBegin);assert.deepEqual(checked,['MC1-EXAMPLE']);t.events.pagehide();
 resolveBegin(JSON.stringify({kind:'pairing',needsBeginRetry:false}));await result;
 assert.equal(t.ui.state.pairing,null);assert.equal(t.ui.state.session,null);
 assert.equal(t.ui.state.code,'');assert.equal(t.requests.length,0);
});
test('pending mesh worker setup cannot start a retired player',async()=>{
 const t=setup();let resolve,plays=0,retire=0;
 const engine={webMeshPlay(){plays++;},webMeshControl(){},webMeshPageExit(){retire++;}};
 t.context.BluefinRuntime.engine=async()=>engine;t.context.BluefinRuntime.ready=()=>engine;
 t.context.BluefinRuntime.mediaWorker=()=>new Promise(r=>resolve=r);
 t.ui.state.session={handle:'bluefin-mesh-v1:'+'a'.repeat(64),user:'1'.repeat(32)};t.ui.state.mode='mesh';
 const playing=t.ui.play(t.item),result=assert.rejects(playing,/page or account changed/);
 await until(()=>resolve);t.events.pagehide();resolve();await result;
 assert.equal(plays,0);assert.equal(retire,1);assert.equal(t.video.src,'');
});
test('a late HTTP media lease is released without starting playback',async()=>{
 const t=setup({holdLease:true});await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 const playing=t.ui.play(t.item),result=assert.rejects(playing,/page or account changed/);
 await until(()=>t.pending.lease);t.events.pagehide();t.pending.lease();await result;
 assert.equal(t.video.src,'');assert.equal(t.video.playCalls||0,0);
 assert(t.requests.some(r=>r.options.method==='DELETE'&&r.options.keepalive===true&&r.url.includes('/Bluefin/Web/v1/leases/')));
});
test('a throwing decoder still loses its local source and playback state',async()=>{
 const t=setup();t.video.src='blob:synthetic';t.video.paused=false;
 t.ui.state.player={mode:'https',hls:{destroy(){throw Error('decoder failure');}}};
 await assert.rejects(t.ui.stopPlayback(),/decoder failure/);
 assert.equal(t.video.src,'');assert.equal(t.video.paused,true);assert.equal(t.ui.state.player,null);
});

test('only advertised cookie-capability absence selects the old per-item TV capability',async()=>{
 const t=setup({cookieStatus:404});await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.play(t.item);assert.equal(t.ui.state.player.lease.kind,'tv');
 assert.match(t.video.src,/^https:\/\/bluefin.test\/Bluefin\/TV\/v1\/media\/[a-f0-9]{64}\/0$/);
 assert(!t.video.src.includes('synthetic-private-bearer'));assert(!t.root.textContent.includes('b'.repeat(64)));
 await assert.rejects(t.ui.leaseRequest(t.ui.state.player.lease.releaseUrl,'POST',t.ui.state.session,false,'tv'),/Invalid playback lease operation/);
 await t.ui.signOut();
 assert(t.requests.some(r=>r.options.method==='DELETE'&&r.url.includes('/Bluefin/TV/v1/leases/')));
 assert(!t.requests.some(r=>r.options.method==='POST'&&r.url.includes('/Bluefin/TV/v1/leases/')));
});
test('permission failures and malformed cookie advertisements never select TV compatibility',async()=>{
 for(const settings of [{cookieStatus:401},{cookieStatus:403},{cookieStatus:503},{cookieMalformed:true},{cookieCreateStatus:403}]){
  const t=setup(settings);await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
  await assert.rejects(t.ui.play(t.item));assert.equal(t.video.src,'');
  assert(!t.requests.some(r=>new URL(r.url).pathname.startsWith('/Bluefin/TV/')));
 }
});
test('legacy compatibility requires its complete version and rejects secret-route escapes',async()=>{
 const t=setup({cookieStatus:404,tvAdvertisement:false});await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await assert.rejects(t.ui.play(t.item),/does not advertise/);
 assert(!t.requests.some(r=>r.options.method==='POST'&&new URL(r.url).pathname==='/Bluefin/TV/v1/leases'));
 const secret='b'.repeat(64);
 for(const raw of ['https://evil.test/Bluefin/TV/v1/media/'+secret+'/0','/Bluefin/TV/v1/media/'+secret+'/0?api_key=x',
 '/Bluefin/TV/v1/media/'+secret+'/%30','/Bluefin/TV/v1/media/'+secret+'/../0','/Bluefin/Web/v1/media/'+secret+'/0'])
  assert.throws(()=>t.ui.tvLeasePath(raw,'media',secret));
});

function findElement(root,predicate) {
 if(predicate(root))return root;
 for(const child of root.children||[]){const found=findElement(child,predicate);if(found)return found;}
 return null;
}
test('opening an invitation exposes installation without sending or persisting its code',()=>{
 const code='MC1-EXAMPLE',t=setup({launchCode:code});
 assert.equal(t.ui.state.sheet,'invite');
 assert.equal(t.ui.state.code,code);
 const sheet=findElement(t.root,e=>e.attributes.role==='dialog');
 assert(sheet);
 assert(!sheet.textContent.includes('Your account name'));
 const install=findElement(sheet,e=>e.tagName==='A'&&e.textContent==='Install Bluefin');
 assert.equal(install?.href,'https://bluefin.test/web/bluefin/install.html');
 assert.equal(install.target,'_blank');
 assert.equal(install.rel,'noopener noreferrer');
 assert.equal(t.requests.length,0);
});
test('QR capability failure offers optional site guidance before sending an invitation',async()=>{
 const code='MC1-EXAMPLE',t=setup({launchCode:code,meshFailure:true});
 assert.equal(t.requests.length,0);assert.equal(t.ui.state.sheet,'invite');
 assert.equal(t.ui.state.capability,null);
 await assert.rejects(t.ui.beginMesh(code,'',false),/Blocked optional engine/);
 t.ui.render();
 const dialog=findElement(t.root,e=>e.tagName==='DIALOG');
 assert(dialog);assert.equal(dialog.attributes['aria-modal'],'true');
 assert.equal(dialog.attributes['aria-labelledby'],'capability-title');
 assert.match(dialog.textContent,/cannot determine whether it is enabled/);
 assert.match(dialog.textContent,/has not sent your invitation/);
 assert.match(dialog.textContent,/reopen it after a reload/);
 assert.match(dialog.textContent,/Page Menu/);assert.match(dialog.textContent,/Website Settings/);
 assert.match(dialog.textContent,/reduces Lockdown Mode protection for that site/);
 assert.match(dialog.textContent,/Media and account services remain on/);
 assert(!dialog.textContent.includes('Lockdown Mode is enabled'));
 const native=findElement(dialog,e=>e.tagName==='A'&&e.href?.startsWith('bluefin:'));
 assert.equal(native.href,'bluefin://connect/'+code);
 const guidance=findElement(dialog,e=>e.tagName==='A'&&e.href?.startsWith('https://support.apple.com/'));
 assert.equal(guidance.href,'https://support.apple.com/en-us/105120');
 assert.equal(guidance.rel,'noopener noreferrer');
 assert.equal(t.requests.length,0);assert.equal(t.ui.state.session,null);
 let prevented=false;dialog.listeners.cancel({preventDefault(){prevented=true;}});
 assert(prevented);assert.equal(t.ui.state.capability,null);assert.equal(t.ui.state.code,code);
 assert.equal(t.ui.state.sheet,'invite');assert.equal(t.requests.length,0);
});
test('capability retry keeps the same invitation and invokes Rust only after explicit retry',async()=>{
 const code='MC1-EXAMPLE',attempts=[];let probes=0;
 const t=setup({launchCode:code,engine:async()=>{
  probes++;if(probes===1)throw browserFailure('Optional engine blocked');
  return {webMeshBegin:async(...args)=>{attempts.push(args);return JSON.stringify({kind:'pairing',needsBeginRetry:true});}};
 }});
 assert.equal(probes,0);assert.equal(attempts.length,0);
 await assert.rejects(t.ui.beginMesh(code,'Viewer',false),/Optional engine blocked/);
 t.ui.render();assert.equal(attempts.length,0);
 const retry=findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Try again');
 const operation=retry.listeners.click();
 assert.equal(t.ui.state.capability,null);
 assert(!t.root.textContent.includes('This attempt has not sent your invitation'));
 await operation;
 assert.equal(probes,2);assert.deepEqual(attempts,[[code,'Viewer',false]]);
 assert.equal(t.ui.state.capability,null);assert.equal(t.ui.state.pairing.needsBeginRetry,true);
 assert.equal(t.requests.length,0);
});
test('an invitation or account rejection after Rust starts does not suggest a browser exception',async()=>{
 const t=setup({engine:async()=>({webMeshBegin:async()=>{throw Error('Invitation was already used');}})});
 await assert.rejects(t.ui.beginMesh('MC1-EXAMPLE','',false),/Invitation was already used/);
 assert.equal(t.ui.state.capability,null);assert.equal(t.requests.length,0);
});
test('capability guidance warns against reloading after an earlier Begin reached Rust',async()=>{
 const t=setup({engine:async()=>({webMeshBegin:async()=>{throw Error('Connection interrupted');}})});
 await assert.rejects(t.ui.beginMesh('MC1-EXAMPLE','',false),/Connection interrupted/);
 t.context.BluefinRuntime.engine=async()=>{throw browserFailure('Optional engine blocked');};
 await assert.rejects(t.ui.beginMesh('MC1-EXAMPLE','',false),/Optional engine blocked/);
 assert.equal(t.ui.state.capability.beforeBegin,false);assert.equal(t.requests.length,0);
});
test('leaving the capability sheet for HTTPS sign-in does not redeem the invitation',async()=>{
 const t=setup({launchCode:'MC1-EXAMPLE',meshFailure:true});
 await assert.rejects(t.ui.beginMesh('MC1-EXAMPLE','',false),/Blocked optional engine/);
 t.ui.render();const choice=findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Use HTTPS sign-in');
 choice.listeners.click();
 assert.equal(t.ui.state.capability,null);assert.equal(t.ui.state.sheet,null);
 assert.equal(t.ui.state.phase,'connect');assert.equal(t.ui.state.session,null);
 assert.equal(t.requests.length,0);
});
test('blocked mesh media preserves its session and warns that claimed temporary keys cannot survive reload',async()=>{
 const t=setup(),session={handle:'bluefin-mesh-v1:'+'b'.repeat(64),user:'11111111111141118111111111111111',name:'Viewer'};
 t.ui.state.session=session;t.ui.state.mode='mesh';t.ui.state.phase='library';
 t.context.BluefinRuntime.mediaWorker=async()=>{throw browserFailure('Media worker unavailable');};
 await assert.rejects(t.ui.play(t.item),/Media worker unavailable/);
 t.ui.render();
 assert.equal(t.ui.state.session,session);assert.equal(t.ui.state.mode,'mesh');
 assert.equal(t.ui.state.capability.beforeBegin,false);
 const dialog=findElement(t.root,e=>e.tagName==='DIALOG');
 assert.match(dialog.textContent,/Encrypted playback is unavailable/);
 assert.match(dialog.textContent,/original QR cannot restore that key/);
 assert(!dialog.textContent.includes('has not sent your invitation'));
 assert.equal(t.requests.length,0);
});
test('account invitation creation supplies its explicit Login intent and renders the returned QR',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 try {
  t.ui.state.sheet='connections';await t.ui.issueInvite();t.ui.render();
  const request=t.requests.find(r=>new URL(r.url).pathname==='/Bluefin/Accounts/Mesh/Invite');
  assert(request);assert.equal(request.options.method,'POST');
  assert.deepEqual(JSON.parse(request.options.body),{intent:'login',lifetimeSeconds:600,appearance:'light',includeAlternatePng:true});
  assert.equal(t.ui.state.invitation.code,'MC1-INVITATION');
  assert(findElement(t.root,e=>e.tagName==='IMG'&&e.alt==='One-use Bluefin device invitation'));
  assert(!t.root.textContent.includes('synthetic-private-bearer'));
 } finally {await t.ui.signOut();}
});
function journalContext() {
 const context=vm.createContext({crypto:webcrypto,TextEncoder,TextDecoder,Uint8Array,ArrayBuffer,URL,
  location:new URL('https://bluefin.test/web/bluefin/'),isSecureContext:true,navigator:{},
  document:{addEventListener(){}},addEventListener(){},dispatchEvent(){},CustomEvent:class{},
  setTimeout,clearTimeout});
 vm.runInContext(source('mesh-platform.js').replace(/\bexport /g,'')+
  '\nglobalThis.journal={loadMeshVault,selectMeshStorage,meshRemembered};',context);
 return context;
}
test('missing and denied protected storage stay optional and report the same actionable error',async()=>{
 for(const kind of ['missing','getter','open']){
  const context=journalContext();
  if(kind==='getter')Object.defineProperty(context,'indexedDB',{get(){throw Error('SecurityError');}});
  if(kind==='open')context.indexedDB={open(){throw Error('SecurityError');}};
  const j=context.journal;
  assert.deepEqual(JSON.parse(await j.loadMeshVault()),{revision:0,value:null});
  await assert.rejects(j.selectMeshStorage(true),/Protected connection storage unavailable.*temporary connection/);
  assert.equal(j.meshRemembered(),false);
  assert.deepEqual(JSON.parse(await j.loadMeshVault()),{revision:0,value:null});
 }
});
test('a failed protected storage open can be retried after the user permits access',async()=>{
 const context=journalContext(),j=context.journal;let opens=0;
 context.indexedDB={open(){opens++;throw Error('SecurityError');}};
 await assert.rejects(j.selectMeshStorage(true),/Protected connection storage unavailable/);
 context.indexedDB={open(){opens++;const request={result:{close(){}}};setTimeout(()=>request.onsuccess(),0);return request;}};
 await j.selectMeshStorage(true);
 assert.equal(opens,2);assert.equal(j.meshRemembered(),true);
});

test('temporary local Files play and search without any account, storage, worker or network',async()=>{
 const t=setup();t.ui.openLocalMusic();
 await t.ui.addLocalFiles([new File([Buffer.from('ID3local fixture')],'private-original.mp3')]);
 assert.equal(t.ui.state.rows.length,1);assert.equal(t.requests.length,0);
 const track=t.ui.state.rows[0];assert.match(track.Id,/^local-file-/);
 await t.ui.play(track,[track],0);assert.equal(t.ui.state.player.mode,'local');assert.match(t.video.src,/^blob:/);
 assert.equal(t.requests.length,0);
 await t.ui.navigate('Search');assert.equal(t.requests.length,0);
 t.ui.state.localQuery='private';await t.ui.loadRoute();assert.equal(t.ui.state.rows.length,1);assert.equal(t.requests.length,0);
 await t.ui.startSearch('private',{scope:'music'});assert.equal(t.ui.state.route.kind,'local_search');
 assert.equal(t.ui.state.rows.length,1);assert.equal(t.requests.length,0);
 t.ui.state.expanded=true;t.ui.render();assert.match(t.root.textContent,/Local file/);
 assert.equal(t.requests.length,0);
 await t.ui.signOut();assert.equal(t.video.src,'');assert.equal(t.ui.state.local,false);assert.equal(t.ui.localItems().length,0);
 assert.equal(t.requests.length,0);
});
test('local Files can explicitly open public search without sending their local query',async()=>{
 const t=setup({apiResponse:url=>url.pathname==='/Bluefin/Catalog/Search'?jsonReply({results:[]}):undefined});
 t.ui.openLocalMusic();
 await t.ui.addLocalFiles([new File([Buffer.from('ID3local fixture')],'private-original.mp3')]);
 await t.ui.startSearch('private-original',{scope:'music'});
 assert.equal(t.ui.state.route.kind,'local_search');
 assert.equal(t.requests.length,0);
 t.ui.state.query='private-original';
 await t.ui.openSearch();
 assert.equal(t.ui.state.route.kind,'search');
 assert.equal(t.ui.state.query,'');
 assert.equal(t.requests.length,0);
 await t.ui.startSearch('public catalog fixture',{scope:'music'});
 assert(t.requests.some(entry=>{
  const url=new URL(entry.url);
  return url.pathname==='/Bluefin/Catalog/Search'&&url.searchParams.get('query')==='public catalog fixture';
 }));
 assert(!t.requests.some(entry=>entry.url.includes('private-original')));
 await t.ui.signOut();
});
test('replacing remote playback with a local File retires its remote lease before local playback',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.play(t.item);const before=t.requests.length;
 t.ui.openLocalMusic();await t.ui.addLocalFiles([new File([Buffer.from('ID3local fixture')],'never-upload-this-title.mp3')]);
 const track=t.ui.state.rows[0];await t.ui.play(track,[track],0);
 assert.equal(t.ui.state.player.mode,'local');assert.equal(t.requests.length,before+1);
 assert.equal(t.requests.at(-1).options.method,'DELETE');
 assert(!t.requests.some(request=>(request.options.body||'').includes('never-upload-this-title')));
 t.events.pagehide();assert.equal(t.video.src,'');assert.equal(t.ui.state.player,null);assert.equal(t.ui.state.session,null);
});
test('local source removal stops the shared player and prevents stale ID replay',async()=>{
 const t=setup();t.ui.openLocalMusic();
 await t.ui.addLocalFiles([new File([Buffer.from('ID3local fixture')],'remove-me.mp3')]);
 const track=t.ui.state.rows[0];await t.ui.play(track,[track],0);
 t.ui.localOwner().remove(track.Id);assert.equal(t.video.src,'');assert.equal(t.ui.state.player,null);
 await assert.rejects(t.ui.play(track,[track],0),/Choose this file again/);assert.equal(t.requests.length,0);
});
test('cropped MP3 resume progress, duration and seek add only the audio stream offset',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 const item={...t.item,RunTimeTicks:3600*10000000,UserData:{PlaybackPositionTicks:1800*10000000}};
 t.video.duration=1800;await t.ui.play(item);t.video.currentTime=12;
 await t.ui.reportProgress('progress');
 const body=JSON.parse(t.requests.findLast(request=>request.url.endsWith('/Sessions/Playing/Progress')).options.body);
 assert.equal(body.PositionTicks,1812*10000000);
 const timeline=t.ui.playbackTimeline();assert.equal(timeline.position,1812);assert.equal(timeline.duration,3600);assert.equal(timeline.minimum,1800);
 t.ui.seekPlayback(1820);assert.equal(t.video.currentTime,20);
 t.ui.seekPlayback(1700);assert.equal(t.video.currentTime,0);
 await t.ui.signOut();
});
test('turning shuffle off restores the original queue and keeps the current selection',async()=>{
 const t=setup();t.ui.openLocalMusic();
 await t.ui.addLocalFiles(['one','two','three'].map(name=>new File([Buffer.from('ID3'+name)],name+'.mp3')));
 const order=t.ui.state.rows.slice();await t.ui.play(order[1],order,1);
 t.ui.toggleShuffle();assert.equal(t.ui.state.queue[0].Id,order[1].Id);
 t.ui.toggleShuffle();assert.deepEqual(Array.from(t.ui.state.queue,item=>item.Id),Array.from(order,item=>item.Id));
 assert.equal(t.ui.state.queueIndex,1);assert.equal(t.requests.length,0);await t.ui.signOut();
});

test('new explicit playback resets shuffled queues when crossing local and server music',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 const remote=[t.item,{...t.item,Id:'44444444444444448444444444444444',Name:'Second server song'}];
 await t.ui.playShuffled(remote);assert.equal(t.ui.state.shuffle,true);
 t.ui.openLocalMusic();await t.ui.addLocalFiles([new File([Buffer.from('ID3local fixture')],'independent.mp3')]);
 const local=t.ui.state.rows[0];await t.ui.play(local,[local],0);
 assert.equal(t.ui.state.shuffle,false);assert.equal(t.ui.state.unshuffledQueue[0].Id,local.Id);
 t.ui.toggleShuffle();t.ui.toggleShuffle();assert.equal(t.ui.state.queue[0].Id,local.Id);
 await t.ui.playShuffled([local]);await t.ui.play(t.item,remote,0);
 assert.equal(t.ui.state.shuffle,false);assert(t.ui.state.unshuffledQueue.every(item=>!item.LocalSource));
 await t.ui.signOut();
});
test('a QR image finishing after page retirement cannot repopulate the invitation',async()=>{
 const t=setup();let resolve,parsed=0;
 t.context.BluefinRuntime.engine=async()=>({webMeshImage(){parsed++;return 'MC1-SECRET';}});
 t.ui.state.sheet='invite';
 const attempt=t.ui.importInvitationImage({size:20,arrayBuffer:()=>new Promise(r=>resolve=r)});
 const outcome=assert.rejects(attempt,/page or account changed/);await until(()=>resolve);
 t.events.pagehide();resolve(new ArrayBuffer(20));await outcome;
 assert.equal(parsed,0);assert.equal(t.ui.state.code,'');assert.equal(t.requests.length,0);
});

test('mesh-to-local replacement waits for its own Rust stop receipt before acquiring playback',async()=>{
 const t=setup();let acknowledge;
 t.context.BluefinRuntime.ready=()=>({webMeshStop:()=>new Promise(resolve=>acknowledge=resolve)});
 t.ui.openLocalMusic();await t.ui.addLocalFiles([new File([Buffer.from('ID3local fixture')],'after-mesh.mp3')]);
 const item=t.ui.state.rows[0];t.ui.state.player={mode:'mesh',handle:'bluefin-mesh-v1:'+'a'.repeat(64),item:t.item};
 t.video.src='/old-mesh';t.video.paused=false;
 const replacement=t.ui.play(item,[item],0);await until(()=>acknowledge);
 assert.equal(t.video.src,'');assert.equal(t.video.playCalls||0,0);assert.equal(t.ui.state.player,null);
 acknowledge();await replacement;assert.equal(t.ui.state.player.mode,'local');assert.match(t.video.src,/^blob:/);
 assert.equal(t.requests.length,0);await t.ui.signOut();
});
test('an unacknowledged mesh stop cannot be bypassed by a second local Play',async()=>{
 const t=setup();t.context.BluefinRuntime.ready=()=>({webMeshStop:async()=>{throw Error('retirement pending');}});
 t.ui.openLocalMusic();await t.ui.addLocalFiles([new File([Buffer.from('ID3local fixture')],'held-until-cleanup.mp3')]);
 const item=t.ui.state.rows[0];t.ui.state.player={mode:'mesh',handle:'bluefin-mesh-v1:'+'a'.repeat(64),item:t.item};
 await assert.rejects(t.ui.play(item,[item],0),/retirement pending/);
 await assert.rejects(t.ui.play(item,[item],0),/retirement pending/);
 assert.equal(t.video.src,'');assert.equal(t.video.playCalls||0,0);assert.equal(t.requests.length,0);t.events.pagehide();
});
test('local music exposes local search even when a server account is connected',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 t.ui.openLocalMusic();t.ui.render();assert.match(t.root.textContent,/Music on this device/);
 // Inspect the rendered control tree, not a CSS inference.
 function descendants(element){return [element,...element.children.flatMap(descendants)];}
 assert(descendants(t.root).some(element=>element.tagName==='INPUT'&&element.attributes['aria-label']==='Search music on this device'));
 const before=t.requests.length;t.ui.state.localQuery='local';t.ui.state.route={kind:'local_search'};await t.ui.loadRoute();
 assert.equal(t.requests.length,before);await t.ui.signOut();
});

test('forced MP3 HTTP leases use native audio even when HLS and MSE are unavailable',async()=>{
 const t=setup({nativeHls:false});await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.play(t.item);assert.equal(t.ui.state.player.mode,'https');assert.equal(t.ui.state.player.hls,undefined);
 assert.equal(t.context.document.head.children.length,0);assert.equal(t.video.paused,false);await t.ui.signOut();
 const unsupported=setup({nativeHls:false,audioPlayable:false});await unsupported.ui.connect('https://bluefin.test');await unsupported.ui.signIn('Listener','example-password',false);
 const before=unsupported.requests.length;await assert.rejects(unsupported.ui.play(unsupported.item),/MP3 audio/);
 assert.equal(unsupported.requests.length,before);assert.equal(unsupported.video.src,'');
});

test('full HLS video seeks to the bookmark and never reports a doubled or premature zero position',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 const item={...t.item,Type:'Movie',RunTimeTicks:3600*10000000,UserData:{PlaybackPositionTicks:1800*10000000}};
 t.video.duration=3600;await t.ui.play(item);
 assert.equal(t.ui.state.player.offset,0);
 assert(!t.requests.some(request=>request.url.endsWith('/Sessions/Playing')));
 t.video.listeners.loadedmetadata();assert.equal(t.video.currentTime,1800);
 t.video.currentTime=1812;await t.ui.reportProgress('progress');
 const body=JSON.parse(t.requests.findLast(request=>request.url.endsWith('/Sessions/Playing/Progress')).options.body);
 assert.equal(body.PositionTicks,1812*10000000);
 assert.equal(t.ui.playbackTimeline().duration,3600);assert.equal(t.ui.playbackTimeline().minimum,0);
 t.ui.seekPlayback(1700);assert.equal(t.video.currentTime,1700);
 await t.ui.signOut();
});

test('an out-of-range video bookmark restarts at zero with reporting enabled',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 const item={...t.item,Type:'Movie',RunTimeTicks:3600*10000000,UserData:{PlaybackPositionTicks:1800*10000000}};
 t.video.duration=900;await t.ui.play(item);t.video.listeners.loadedmetadata();
 assert.equal(t.video.currentTime,0);assert.equal(t.ui.state.player.resumeApplied,true);assert.equal(t.ui.state.player.reportingReady,true);
 assert.match(t.ui.state.notice,/Starting from the beginning/);await t.ui.reportProgress('progress');
 const body=JSON.parse(t.requests.findLast(request=>request.url.endsWith('/Sessions/Playing/Progress')).options.body);
 assert.equal(body.PositionTicks,0);await t.ui.signOut();
});
test('unsupported HTTPS live TV does not allocate a lease or stop current library playback',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.play(t.item);const before=t.requests.length,source=t.video.src,player=t.ui.state.player;
 await assert.rejects(t.ui.play({...t.item,Type:'TvChannel'}),/Live TV playback/);
 assert.equal(t.requests.length,before);assert.equal(t.video.src,source);assert.equal(t.ui.state.player,player);
 await t.ui.signOut();
});

function passkeyContext() {
 const calls=[],credential={id:'synthetic-credential',type:'public-key',response:{clientDataJSON:'e30'}};
 const context=vm.createContext({crypto:webcrypto,TextEncoder,TextDecoder,Uint8Array,ArrayBuffer,URL,
  atob:value=>Buffer.from(value,'base64').toString('binary'),
  btoa:value=>Buffer.from(value,'binary').toString('base64'),
  location:new URL('https://bluefin.test/web/bluefin/'),isSecureContext:true,
  PublicKeyCredential:class{},
  navigator:{credentials:{
   get:async options=>{calls.push({method:'get',options});return {toJSON:()=>credential};},
   create:async options=>{calls.push({method:'create',options});return {toJSON:()=>credential};}
  }},document:{addEventListener(){}},addEventListener(){},dispatchEvent(){},CustomEvent:class{},
  setTimeout,clearTimeout});
 context.window=context;
 vm.runInContext(source('mesh-platform.js').replace(/\bexport /g,'')+
  '\nglobalThis.passkeyAdapter=meshPasskey;',context);
 return {context,calls,credential};
}
test('same-origin Login accepts the server assertion kind and requests an existing passkey',async()=>{
 const t=passkeyContext();
 // Exact BeginResult passkey_options shape emitted by bluefin_mesh_accounts.
 const options={kind:'assertion',rpId:'bluefin.test',origin:'https://bluefin.test',
  publicKey:{challenge:'AQIDBA',timeout:60000,rpId:'bluefin.test',
   allowCredentials:[{type:'public-key',id:'BQYHCA'}],userVerification:'required'},
  browserUrl:'https://bluefin.test/Bluefin/Accounts/Mesh/Passkey#'+'a'.repeat(64)+'.'+'b'.repeat(64)};
 assert.deepEqual(JSON.parse(await t.context.passkeyAdapter(JSON.stringify(options))),t.credential);
 assert.equal(t.calls.length,1);assert.equal(t.calls[0].method,'get');
 const publicKey=t.calls[0].options.publicKey;
 assert.deepEqual(Array.from(publicKey.challenge),[1,2,3,4]);
 assert.deepEqual(Array.from(publicKey.allowCredentials[0].id),[5,6,7,8]);
 assert.equal(publicKey.rpId,'bluefin.test');assert.equal(publicKey.userVerification,'required');
});
test('same-origin registration uses creation options and decodes the server user and exclusion IDs',async()=>{
 const t=passkeyContext();
 const options={kind:'registration',rpId:'bluefin.test',origin:'https://bluefin.test',
  publicKey:{challenge:'AQIDBA',timeout:60000,rp:{id:'bluefin.test',name:'Bluefin'},
   user:{id:'BQYHCA',name:'Listener',displayName:'Listener'},
   pubKeyCredParams:[{type:'public-key',alg:-7}],
   authenticatorSelection:{residentKey:'required',userVerification:'required'},
   excludeCredentials:[{type:'public-key',id:'CQoL'}]},
  browserUrl:'https://bluefin.test/Bluefin/Accounts/Mesh/Passkey#'+'a'.repeat(64)+'.'+'b'.repeat(64)};
 await t.context.passkeyAdapter(JSON.stringify(options));
 assert.equal(t.calls.length,1);assert.equal(t.calls[0].method,'create');
 const publicKey=t.calls[0].options.publicKey;
 assert.deepEqual(Array.from(publicKey.challenge),[1,2,3,4]);
 assert.deepEqual(Array.from(publicKey.user.id),[5,6,7,8]);
 assert.deepEqual(Array.from(publicKey.excludeCredentials[0].id),[9,10,11]);
 assert.equal(publicKey.rp.id,'bluefin.test');
 assert.equal(publicKey.authenticatorSelection.userVerification,'required');
});
test('the passkey adapter rejects wrong-origin requests and unsupported kind aliases before WebAuthn',async()=>{
 const t=passkeyContext();
 for(const options of [
  {kind:'authentication',origin:'https://bluefin.test',publicKey:{}},
  {kind:'unknown',origin:'https://bluefin.test',publicKey:{}},
  {kind:'assertion',origin:'https://other.test',publicKey:{}},
  {kind:'registration',origin:'https://other.test',publicKey:{}}
 ])await assert.rejects(t.context.passkeyAdapter(JSON.stringify(options)),/paired server passkey page/);
 assert.equal(t.calls.length,0);
});

const jsonReply=(value,status=200)=>new Response(JSON.stringify(value),{status,headers:{'Content-Type':'application/json'}});
test('moonlit six primary categories keep utilities outside the category bar',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);t.ui.render();
 const nav=findElement(t.root,e=>e.tagName==='NAV');
 assert.deepEqual(nav.children.filter(e=>e.tagName==='BUTTON').map(e=>e.textContent.trim()),
  ['Home','Sports','TV Shows','Movies','Live TV','Music']);
 await t.ui.navigate('Movies');
 assert(t.requests.some(r=>new URL(r.url).searchParams.get('IncludeItemTypes')==='Movie'));
 await t.ui.navigate('TV Shows');
 assert(t.requests.some(r=>new URL(r.url).searchParams.get('IncludeItemTypes')==='Series'));
 await t.ui.openSearch();assert.equal(t.ui.state.route.filters.scope,'all');assert.equal(t.ui.state.tab,'TV Shows');
 t.ui.render();assert(findElement(t.root,e=>e.attributes['aria-label']==='Collections'));
});
test('moonlit refined search sends exact server filters again after duplicate rows',async()=>{
 const studio='44444444444444448444444444444444',collection='55555555555545558555555555555555';
 const a={Id:'66666666666646668666666666666666',Type:'Movie',Name:'First title'},b={Id:'77777777777747778777777777777777',Type:'Movie',Name:'Next title'};
 const t=setup({apiResponse:(u)=>{
  if(u.searchParams.get('SearchTerm')==='ocean'&&u.pathname.endsWith('/Items')){
   const start=Number(u.searchParams.get('StartIndex')||0);
   return jsonReply({Items:start===0?[a,a]:start===2?[b]:[],TotalRecordCount:3});
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch('ocean',{scope:'movies',studioID:studio,tag:'Service: Acme+',collectionID:collection});
 assert.deepEqual(Array.from(t.ui.state.search.pages[0].items,x=>x.Id),[a.Id]);
 await t.ui.loadMoreSearch('library');
 assert.deepEqual(Array.from(t.ui.state.search.pages[0].items,x=>x.Id),[a.Id,b.Id]);
 const searched=t.requests.filter(r=>new URL(r.url).searchParams.get('SearchTerm')==='ocean');
 assert.equal(searched.length,2);
 for(const r of searched){const q=new URL(r.url).searchParams;assert.equal(q.get('StudioIds'),studio);assert.equal(q.get('Tags'),'Service: Acme+');assert.equal(q.get('ParentId'),collection);assert.equal(q.get('IncludeItemTypes'),'Movie');}
 assert.equal(new URL(searched[1].url).searchParams.get('StartIndex'),'2');
});
test('moonlit home uses genuine recommendation rows and only 404 selects legacy fallback',async()=>{
 const title={Id:'66666666666646668666666666666666',Type:'Movie',Name:'From this account'};
 for(const status of [200,404,403]){
  const t=setup({apiResponse:u=>{
   if(u.pathname==='/Bluefin/Home/Recommendations')return jsonReply(status===200?{recommendations:[{id:'liked:one',title:'Because you like a favorite',reason:'liked',items:[title]}],searchHistorySupported:true,searchHistoryGeneration:0}:{},status);
   if(u.pathname==='/Movies/Recommendations')return jsonReply([{RecommendationType:'SimilarToLikedItem',BaselineItemName:'Favorite movie',Items:[title]}]);
  }});
  await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
  await until(()=>!t.ui.state.route.loading);
  const legacy=t.requests.filter(r=>new URL(r.url).pathname==='/Movies/Recommendations');
  assert.equal(legacy.length,status===404?1:0);
  assert.equal(t.ui.state.shelves.some(s=>s.items.some(i=>i.Id===title.Id)),status!==403);
  if(status===200){assert.equal(t.ui.state.featured.Id,title.Id);assert.equal(t.ui.state.homeHistory.generation,0);}
 }
});
test('moonlit search cancellation discards a delayed former route response',async()=>{
 let finish,heldSignal;
 const t=setup({apiResponse:async(u,o)=>{
  if(u.searchParams.get('SearchTerm')==='old'&&u.pathname.endsWith('/Items')){
   heldSignal=o.signal;await new Promise(r=>finish=r);
   return jsonReply({Items:[{Id:'66666666666646668666666666666666',Type:'Movie',Name:'Private old result'}],TotalRecordCount:1});
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 const pending=t.ui.startSearch('old',{scope:'movies'});await until(()=>finish);
 const next=t.ui.navigate('Music');assert.equal(heldSignal.aborted,true);
 finish();await Promise.all([pending,next]);t.ui.render();
 assert.equal(t.ui.state.route.kind,'music');assert(!t.root.textContent.includes('Private old result'));
});
test('moonlit all media includes server artists channels and programmes',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch('match',{scope:'all'});
 const searched=t.requests.filter(r=>new URL(r.url).searchParams.get('SearchTerm')==='match');
 assert(searched.some(r=>new URL(r.url).pathname==='/Artists'));
 assert(searched.some(r=>new URL(r.url).pathname==='/LiveTv/Channels'));
 assert(searched.some(r=>new URL(r.url).pathname==='/LiveTv/Programs'));
 assert.equal(t.requests.filter(r=>new URL(r.url).pathname==='/Bluefin/Home/Searches').length,0);
});

test('search publishes the playable library result while the guide is still loading',async()=>{
 const movie={Id:'66666666666646668666666666666666',Type:'Movie',Name:'Ocean Crossing'};
 let releaseGuide;
 const t=setup({apiResponse:async u=>{
  if(u.searchParams.get('SearchTerm')!=='ocean')return;
  if(u.pathname==='/LiveTv/Programs')await new Promise(resolve=>releaseGuide=resolve);
  return jsonReply({Items:u.pathname.endsWith('/Items')?[movie]:[],TotalRecordCount:u.pathname.endsWith('/Items')?1:0});
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 const search=t.ui.startSearch('ocean');
 try{
  const playResult=()=>findElement(t.root,e=>e.tagName==='BUTTON'&&e.attributes['aria-label']==='Play Ocean Crossing');
  await until(()=>releaseGuide&&playResult());
  assert.equal(t.ui.state.route.loading,true);
  assert.equal(findElement(t.root,e=>e.id==='bluefin-scope-all').attributes['aria-pressed'],'true');
  await playResult().listeners.click();
  const open=t.requests.find(r=>new URL(r.url).pathname==='/Bluefin/Web/v1/leases'&&r.options.method==='POST');
  assert.equal(JSON.parse(open.options.body).itemId,movie.Id);
  assert.equal(t.video.playCalls,1);
  assert.equal(t.ui.state.route.kind,'search');
 }finally{releaseGuide?.();await search;}
});

test('sports search opens the scheduled programme without tuning to a different broadcast',async()=>{
 const programme={Id:'77777777777747778777777777777777',Type:'LiveTvProgram',Name:'Cup Final',
  StartDate:'2099-01-01T20:00:00Z',EndDate:'2099-01-01T22:00:00Z',
  ChannelId:'66666666666646668666666666666666',ChannelName:'Arena TV'};
 const t=setup({apiResponse:u=>u.pathname==='/LiveTv/Programs'&&u.searchParams.get('IsSports')==='true'
  ?jsonReply({Items:[programme],TotalRecordCount:1}):undefined});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.openSearch();
 const input=findElement(t.root,e=>e.id==='bluefin-search');
 input.value='cup';input.oninput();
 await findElement(t.root,e=>e.id==='bluefin-scope-sports').listeners.click();
 const requests=t.requests.filter(r=>new URL(r.url).searchParams.get('SearchTerm')==='cup');
 assert.equal(requests.length,1);
 assert.equal(new URL(requests[0].url).searchParams.get('IsSports'),'true');
 const result=findElement(t.root,e=>e.dataset.focusKey==='guide-result|'+programme.Id);
 await result.listeners.click();
 assert.equal(t.ui.state.route.kind,'programme');
 assert.match(t.root.textContent,/Cup Final.+Arena TV/);
 assert(!t.root.textContent.includes('Watch live channel'));
 assert(!t.requests.some(r=>new URL(r.url).pathname.endsWith('/Items/'+programme.ChannelId)));
 assert(!t.requests.some(r=>new URL(r.url).pathname.endsWith('/leases')));
});

test('default public search discovers TV, movies, music, credited people, and dated sports without account credentials',async()=>{
 const statement=value=>({mainsnak:{datavalue:{value}}});
 const entity=(label,kind,extra={})=>({labels:{en:{value:label}},claims:{P31:[statement({id:kind})],...extra}});
 const t=setup({apiResponse:url=>{
  if(url.href.startsWith('https://api.tvmaze.com/search/shows'))return jsonReply([
   {show:{id:47,name:'Screen Fixture',url:'https://unrelated.test/title',premiered:'2025-04-01',
    image:{medium:'https://static.tvmaze.com/uploads/images/medium_portrait/2/47.png'},
    officialSite:'https://www.netflix.com/title/80057281'}},
   {show:{id:48,name:'No Poster',image:{medium:'https://unrelated.test/image.jpg'}}},
  ]);
  if(url.href.startsWith('https://api.tvmaze.com/search/people'))return jsonReply([{person:{id:73,name:'TV Crew Fixture'}}]);
  if(url.hostname==='www.wikidata.org'){
   if(url.searchParams.get('action')==='wbsearchentities')return jsonReply({search:[...['Q1','Q2','Q3','Q4','Q5'].map(id=>({id})),{id:'https://unrelated.test/'}]});
   assert.equal(url.searchParams.get('ids'),'Q1|Q2|Q3|Q4|Q5');
   return jsonReply({entities:{
    Q1:entity('Film Fixture','Q20650540'),Q2:entity('Album Fixture','Q482994'),
    Q3:entity('Person Fixture','Q5',{P106:['Q33999','Q2526255','Q28389'].map(id=>statement({id}))}),
    Q4:entity('Upcoming Cup Fixture','Q16510064',{P585:[statement({time:'+2030-04-02T00:00:00Z'})]}),
    Q5:entity('Not media','Q42'),
   }});
  }
 }});
 await findElement(t.root,e=>e.id==='bluefin-navigation-search').listeners.click();
 await t.ui.startSearch('fixture');
 assert.equal(t.requests.filter(request=>new URL(request.url).hostname!=='bluefin.test').length,4);
 assert.equal(t.requests.filter(request=>new URL(request.url).pathname==='/Bluefin/Catalog/Search').length,6);
 assert.equal(t.ui.state.session,null);
 assert.match(t.root.textContent,/Film Fixture.*Album Fixture.*Person Fixture.*Actor, Film director, Screenwriter.*Upcoming Cup Fixture.*2030-04-02/);
 assert.match(t.root.textContent,/TV Crew Fixture/);
 assert(!t.root.textContent.includes('Not media'));
 assert(findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.includes('Screen Fixture')));
 assert(findElement(t.root,e=>e.src==='https://static.tvmaze.com/uploads/images/medium_portrait/2/47.png'));
 assert.equal(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Open on Netflix').href,'https://www.netflix.com/title/80057281');
 assert(!findElement(t.root,e=>String(e.href).includes('/shows/47')));
 assert(!findElement(t.root,e=>String(e.src).includes('unrelated.test')));
 assert(t.requests.every(r=>r.options.headers===undefined&&r.options.credentials==='omit'&&r.options.referrerPolicy==='no-referrer'));
});

test('public film search uses a bounded close-match lookup when the exact catalog misses',async()=>{
 const t=setup({apiResponse:url=>{
  if(url.hostname==='api.tvmaze.com')return jsonReply([]);
  if(url.hostname!=='www.wikidata.org')return;
  const action=url.searchParams.get('action');
  if(action==='wbsearchentities')return jsonReply({search:[]});
  if(action==='query'){
   if(url.searchParams.get('srsearch').endsWith(' haswbstatement:P31=Q11424'))return jsonReply({query:{search:[]}});
   assert.equal(url.searchParams.get('srsearch'),'spirted~1 away~1');
   assert.equal(url.searchParams.get('srlimit'),'16');
   return jsonReply({query:{search:[{title:'Q155653'},{title:'https://unrelated.test/'}]}});
  }
  assert.equal(url.searchParams.get('ids'),'Q155653');
  return jsonReply({entities:{Q155653:{labels:{en:{value:'Spirited Away'}},claims:{P31:[
   {mainsnak:{datavalue:{value:{id:'Q20650540'}}}}
  ]}}}});
 }});
 await findElement(t.root,e=>e.id==='bluefin-navigation-search').listeners.click();
 await t.ui.startSearch('Spirted Away',{scope:'movies'});
 assert.match(t.root.textContent,/Spirited Away.*Anime film/);
 assert.equal(t.requests.filter(request=>new URL(request.url).hostname==='www.wikidata.org').length,4);
 assert(t.requests.every(r=>r.options.credentials==='omit'));
});

test('broad account search includes connected catalog and a close upcoming sports match, with a private library scope',async()=>{
 const t=setup({apiResponse:url=>{
  if(url.hostname==='api.tvmaze.com')return jsonReply([]);
  if(url.hostname==='www.wikidata.org')return jsonReply(url.searchParams.get('action')==='query'?{query:{search:[]}}:{search:[]});
  if(url.pathname==='/Bluefin/Web/Discovery/Search')return jsonReply({results:[url.searchParams.get('scope')==='music'
   ?{title:'Track from connected catalog',kind:'track'}:{title:'Film from connected catalog',kind:'movie'}]});
  if(url.pathname==='/sports/api/v1/home')return jsonReply({schema:1,presentation_only:true,local_broadcasts:[],
   games:[{event:{name:'Boston Celtics at Toronto',date:'2030-04-02T19:30:00Z',
    competitors:[{name:'Boston Celtics'},{name:'Toronto Raptors'}]}}]});
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch('celitcs');
 assert.match(t.root.textContent,/Boston Celtics at Toronto/);
 assert.match(t.root.textContent,/Film from connected catalog/);
 assert.match(t.root.textContent,/Track from connected catalog/);
 assert(t.requests.some(r=>new URL(r.url).pathname==='/Persons'&&new URL(r.url).searchParams.get('PersonTypes')==='Actor,Director,Writer,GuestStar'));
 const before=t.requests.length;
 await t.ui.startSearch('private title',{scope:'library'});
 assert(t.requests.slice(before).every(r=>new URL(r.url).hostname==='bluefin.test'&&!new URL(r.url).pathname.includes('/Discovery/Search')));
});

const claim=(value,rank='normal')=>({rank,mainsnak:{snaktype:'value',datavalue:{value}}});
test('public music uses the specialist catalog without a library and opens credit details from a stable identity',async()=>{
 const artist='a74b1b7f-71a5-4011-9441-d0b5e4122711',album='b168aa16-81a2-43cb-99de-54d940ab4541';
 const record=(kind,value,title,fields={})=>({id:{kind,value},title,...fields});
 const artistRecord=record('musicBrainzArtist',artist,'Radiohead');
 const cover='https://coverartarchive.org/release-group/'+album+'/front-250';
 const albumRecord=record('musicBrainzReleaseGroup',album,'OK Computer',{
  credits:[{id:artistRecord.id,name:'Radiohead',role:'Performer'}],
 });
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search'&&url.searchParams.get('kind')==='album'){
   const page=Number(url.searchParams.get('page'));
   return jsonReply(page===1?{results:[albumRecord],nextPage:2}:{results:[albumRecord],nextPage:null});
  }
  if(url.pathname==='/Bluefin/Catalog/Details/album/'+album)return jsonReply(albumRecord);
  if(url.pathname==='/Bluefin/Catalog/Details/artist/'+artist)return jsonReply(artistRecord);
 }});
 await t.ui.openSearch();await t.ui.startSearch('OK Computer',{scope:'music'});
 const albums=t.ui.state.search.catalogs.find(group=>group.title==='MusicBrainz albums');
 assert(albums.window,'catalog pages use a bounded range');
 await albums.window.request(albums.window.next);t.ui.render();
 const card=findElement(t.root,e=>String(e.dataset.focusKey).includes('musicBrainzReleaseGroup:'+album));
 assert(findElement(card,e=>e.src===cover));
 await card.listeners.click();
 assert.equal(t.ui.state.route.title,'OK Computer');
 const image=findElement(t.root,e=>e.src===cover);
 assert(image);
 assert.equal(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Cover Art Archive').href,
  'https://musicbrainz.org/release-group/'+album+'/cover-art');
 image.onerror();
 assert(!findElement(t.root,e=>e.src===cover));
 const credit=findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.includes('Radiohead'));
 await credit.listeners.click();
 assert.equal(t.ui.state.route.title,'Radiohead');
 assert.equal(t.ui.state.session,null);
 assert(t.requests.filter(request=>new URL(request.url).pathname.startsWith('/Bluefin/Catalog')).every(request=>request.options.credentials==='omit'));
});
test('typed regional offers use real countries, dynamic services, evidence and exact destinations',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Film Fixture',summary:'Plot',imdbId:'tt0120338'};
 const identity={kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]};
 const service=(id,name)=>({source:'tmdb',id,name,homeUrl:null,logoUrl:null});
 const observation={source:'tmdb-watch-page',status:'partial',observedAt:1700000000,scope:'regionalAvailability',
  coverage:'partial',catalogUrl:'https://www.themoviedb.org/movie/597/watch?locale=US',
  attributions:[{name:'JustWatch',url:'https://www.justwatch.com/us/movie/titanic'},{name:'TMDB',url:'https://www.themoviedb.org/movie/597'}]};
 const offer=(id,provider,accessType,destinations,extra={})=>({id,identity,country:'US',service:provider,accessType,
  rawAccessType:accessType,addon:null,destinations,price:null,quality:null,
  evidence:{source:'tmdb-watch-page',observedAt:1700000000,availableSince:null,expiresAt:null,expiresSoon:false,regionVerified:true},...extra});
 const netflix=offer('netflix',service('8','Netflix'),'subscription',[
  {kind:'title',url:'https://www.netflix.com/title/12345678'},{kind:'player',url:'https://www.netflix.com/watch/12345678'}]);
 netflix.price={amount:null,currency:'USD',formatted:null};
 const independent=offer('independent',service('new-provider','Independent Fixture'),'rent',[
  {kind:'player',url:'https://@'},{kind:'title',url:'https://independent.example/title/597'}],
  {price:{amount:'4.99',currency:'USD',formatted:null},quality:'4K'});
 const expired=offer('expired',service('expired','Expired Fixture'),'free',[{kind:'title',url:'https://independent.example/title/old'}],
  {evidence:{...netflix.evidence,expiresAt:1}});
 const unavailable=offer('summary',service('summary','Availability without link'),'free',[]);
 const future=offer('new',service('future','Future Service Fixture'),'other',[{kind:'title',url:'https://future.example/title/597'}],
  {rawAccessType:'membership-pass'});
 const countries=[{code:'US',name:'United States',services:[]},{code:'GB',name:'United Kingdom',services:[]}];
 let finishDetails;
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return new Promise(resolve=>{
   finishDetails=()=>resolve(jsonReply(movie));
  });
  if(url.pathname==='/Bluefin/Catalog/Providers'){
   assert.equal(url.searchParams.get('kind'),'movie');assert.equal(url.searchParams.get('source'),'tmdb');
   assert.equal(url.searchParams.get('id'),'movie/597');
   const country=url.searchParams.get('country');
   return jsonReply({schemaVersion:1,countries:country?[{code:country,name:country==='US'?'United States':'United Kingdom',
    services:[{service:service('registry-new','New Registry Service'),accessTypes:[],addons:[]}]}]:countries,
    sources:country?[]:[{source:'movieofthenight',status:'missingCredentials',coverage:'unknown',scope:'regionalAvailability',attributions:[]}]});
  }
  if(url.pathname==='/Bluefin/Catalog/Offers'){
   assert.equal(url.searchParams.get('kind'),'movie');assert.equal(url.searchParams.get('source'),'tmdb');
   assert.equal(url.searchParams.get('id'),'movie/597');
   const country=url.searchParams.get('country');
   const offers=country==='GB'?[]:country===null?[netflix,{...independent,id:'gb',country:'GB'}]:
    [netflix,independent,expired,unavailable,future,{...netflix,id:'wrong-country',country:'GB'},
     {...netflix,id:'wrong-title',identity:{kind:'movie',ids:[{source:'tmdb',id:'movie/598'}]}}];
   return jsonReply({schemaVersion:1,identity,country,offers,sources:[{...observation,status:country==='GB'?'noOffers':'partial'}]});
  }
 }});
 await t.ui.openSearch();await t.ui.startSearch('Film Fixture',{scope:'movies'});
 const detail=findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 try{
  await until(()=>finishDetails&&findElement(t.root,e=>e.href==='https://www.netflix.com/watch/12345678'));
 }finally{finishDetails?.();await detail;}
 assert.equal(t.ui.state.session,null);
 const initialLookups=t.requests.filter(row=>new URL(row.url).pathname==='/Bluefin/Catalog/Offers');
 assert.deepEqual(initialLookups.map(row=>new URL(row.url).searchParams.get('country')),['US']);
 let country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 assert.equal(country.value,'US');
 assert(t.root.textContent.includes('This source is not configured.'));
 assert(!t.root.textContent.includes('The country registry is temporarily unavailable.'));
 assert(findElement(t.root,e=>e.href==='https://www.netflix.com/watch/12345678'));
 assert(!findElement(t.root,e=>e.href==='https://www.netflix.com/title/12345678'));
 assert(findElement(t.root,e=>e.href==='https://independent.example/title/597'));
 assert(t.root.textContent.includes('Rent · 4K · 4.99 USD'));
 assert(!t.root.textContent.includes('Subscription · USD'));
 assert(t.root.textContent.includes('Checked '));assert(t.root.textContent.includes('Expired'));
 assert(!findElement(t.root,e=>e.href==='https://independent.example/title/old'));
 assert(t.root.textContent.includes('Availability without link'));
 assert(t.root.textContent.includes('Direct title link unavailable'));
 assert(t.root.textContent.includes('Future Service Fixture'));assert(t.root.textContent.includes('membership-pass'));
 assert(t.root.textContent.includes('Coverage is limited'));
 assert(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='JustWatch'));
 assert(t.root.textContent.includes('Offers with a different title or country were excluded.'));
 country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 assert.deepEqual(country.children.map(option=>option.value).sort(),['','GB','US']);
 const services=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-service');
 assert(services.children.some(option=>option.textContent==='New Registry Service'));
 services.value='tmdb:new-provider';await services.onchange();
 assert(findElement(t.root,e=>e.href==='https://independent.example/title/597'));
 assert(!findElement(t.root,e=>e.href==='https://www.netflix.com/watch/12345678'));
 country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 country.value='GB';await country.onchange();
 assert(t.root.textContent.includes('No offers were returned by these sources for this request.'));
 assert(!findElement(t.root,e=>e.href==='https://www.netflix.com/watch/12345678'));
 country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 country.value='';await country.onchange();
 const requested=t.requests.filter(row=>new URL(row.url).pathname==='/Bluefin/Catalog/Offers').map(row=>new URL(row.url));
 assert(requested.some(url=>!url.searchParams.has('country')));
 assert.equal(requested.at(-1).searchParams.get('country'),'GB');
 assert(t.root.textContent.includes('Checked 2 of 2 regions'));
 assert(t.root.textContent.includes('All reported regions.'));
 assert(t.root.textContent.includes('United States'));assert(t.root.textContent.includes('United Kingdom'));
 assert.equal(findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country').value,'');
 assert(t.requests.filter(row=>new URL(row.url).pathname.startsWith('/Bluefin/Catalog')).every(row=>row.options.credentials==='omit'));
});
test('failed regional sources do not claim there are no offers',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Film Fixture'};
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,
   countries:[{code:'US',name:'United States',services:[]}],sources:[]});
  if(url.pathname==='/Bluefin/Catalog/Offers')return jsonReply({schemaVersion:1,
   identity:{kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]},country:'US',offers:[],
   sources:[{source:'tmdb-watch-page',status:'unavailable',observedAt:1700000000,scope:'regionalAvailability',
    coverage:'unknown',catalogUrl:null,attributions:[]}]});
 }});
 await t.ui.openSearch();await t.ui.startSearch('Film Fixture',{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 const country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 country.value='US';await country.onchange();
 assert(t.root.textContent.includes('Availability could not be checked.'));
 assert(t.root.textContent.includes('This source is temporarily unavailable.'));
 assert(!t.root.textContent.includes('No offers were returned'));
});
test('MusicBrainz artists, release groups and recordings show linked access before pairing',async()=>{
 const cases=[['artist','musicBrainzArtist','artist'],['album','musicBrainzReleaseGroup','releaseGroup'],
  ['recording','musicBrainzRecording','recording']];
 for(const [detailKind,recordKind,offerKind]of cases){
  const id='a74b1b7f-71a5-4011-9441-d0b5e4122711',record={id:{kind:recordKind,value:id},title:'Music Fixture'};
  const destination=detailKind==='artist'?'https://artist-fixture.bandcamp.com/':detailKind==='recording'?'https://www.youtube.com/watch?v=exact-fixture':'https://new-music.example/'+detailKind+'/'+id;
  const t=setup({apiResponse:url=>{
   if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:url.searchParams.get('kind')===detailKind?[record]:[]});
   if(url.pathname==='/Bluefin/Catalog/Details/'+detailKind+'/'+id)return jsonReply(record);
   if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[{code:'US',name:'United States',services:[]}],sources:[]});
   if(url.pathname==='/Bluefin/Catalog/Offers'){
    assert.equal(url.searchParams.get('kind'),offerKind);assert.equal(url.searchParams.get('source'),'musicbrainz');
    assert.equal(url.searchParams.get('id'),id);
    const identity={kind:offerKind,ids:[{source:'musicbrainz',id}]};
    return jsonReply({schemaVersion:1,identity,country:url.searchParams.get('country'),offers:[{
     id:'music-link',identity,country:null,service:{source:'musicbrainz-url',id:'future-service',name:'New Music Service',homeUrl:null,logoUrl:null},
     accessType:'free',rawAccessType:'free streaming',addon:null,destinations:[{kind:'title',url:destination}],price:null,quality:null,
     evidence:{source:'musicbrainz',observedAt:1700000000,availableSince:null,expiresAt:null,expiresSoon:false,regionVerified:false}}],
     sources:[{source:'musicbrainz',status:'complete',scope:'linkedAccess',coverage:'partial',observedAt:1700000000,
      catalogUrl:null,attributions:[{name:'MusicBrainz',url:'https://musicbrainz.org/'+detailKind+'/'+id}]}]});
   }
  }});
  await t.ui.openSearch();await t.ui.startSearch('Music Fixture',{scope:'music'});
  await findElement(t.root,e=>String(e.dataset.focusKey).includes(recordKind+':'+id)).listeners.click();
  assert.equal(t.ui.state.session,null);
  assert(t.root.textContent.includes('Where to listen'));
  assert(findElement(t.root,e=>e.href===destination));
  assert(t.root.textContent.includes('Region not verified'));
  assert(t.root.textContent.includes('These catalog links do not establish regional availability.'));
 }
});
test('all-region enrichment has at most three requests and cancels when the country changes',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Film Fixture'};
 const identity={kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]};
 const names={US:'United States',GB:'United Kingdom',CA:'Canada',FR:'France',DE:'Germany',NZ:'New Zealand'};
 let hold=false,active=0,maximum=0;
 const pending=[];
 const response=country=>({schemaVersion:1,identity,country,offers:country?[{
  id:country,identity,country,service:{source:'tmdb',id:'regional',name:'Regional Fixture'},
  accessType:'ads',rawAccessType:'ads',addon:null,price:null,quality:null,
  destinations:[{kind:'title',url:'https://regional.example/title/597?country='+country}],
  evidence:{source:'tmdb-watch-page',observedAt:1700000000,regionVerified:true,availableSince:null,expiresAt:null,expiresSoon:false}}]:[],
  sources:[{source:'tmdb-watch-page',status:country?'complete':'partial',scope:'regionalAvailability',coverage:'partial',
   observedAt:1700000000,attributions:[]}]});
 const t=setup({apiResponse:(url,options)=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,
   countries:Object.entries(names).map(([code,name])=>({code,name,services:[]})),sources:[]});
  if(url.pathname==='/Bluefin/Catalog/Offers'){
   const country=url.searchParams.get('country');
   if(!hold||!country)return jsonReply(response(country));
   active++;maximum=Math.max(maximum,active);
   return new Promise((resolve,reject)=>{
    let settled=false;
    const finish=error=>{if(settled)return;settled=true;active--;options.signal.removeEventListener('abort',abort);
     if(error)reject(error);else resolve(jsonReply(response(country)));};
    const abort=()=>finish(Error('Cancelled fixture request'));
    options.signal.addEventListener('abort',abort,{once:true});
    pending.push({country,finish});
   });
  }
 }});
 await t.ui.openSearch();await t.ui.startSearch('Film Fixture',{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 hold=true;
 let country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 country.value='';const all=country.onchange();
 await until(()=>pending.length===3);
 assert.equal(maximum,3);
 assert(t.root.textContent.includes('Checked 0 of 6 regions'));
 hold=false;const before=t.requests.length;
 country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 country.value='NZ';await country.onchange();await all;
 for(const item of pending)item.finish();
 assert.equal(active,0);
 const later=t.requests.slice(before).filter(row=>new URL(row.url).pathname==='/Bluefin/Catalog/Offers');
 assert.deepEqual(later.map(row=>new URL(row.url).searchParams.get('country')),['NZ']);
 assert(findElement(t.root,e=>e.href==='https://regional.example/title/597?country=NZ'));
 assert(!findElement(t.root,e=>e.href==='https://regional.example/title/597?country=US'));
});
test('all-region lookups back off an HTTP 429 before retrying',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Film Fixture'};
 const identity={kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]};
 let allRequested=false,attempts=0;
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,
   countries:[{code:'US',name:'United States',services:[]}],sources:[]});
  if(url.pathname==='/Bluefin/Catalog/Offers'){
   const country=url.searchParams.get('country');
   if(!country)allRequested=true;
   else if(allRequested&&++attempts===1)return new Response('{}',{status:429,headers:{'Retry-After':'0'}});
   return jsonReply({schemaVersion:1,identity,country,offers:[],
    sources:[{source:'tmdb-watch-page',status:'noOffers',scope:'regionalAvailability',coverage:'partial',attributions:[]}]});
  }
 }});
 await t.ui.openSearch();await t.ui.startSearch('Film Fixture',{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 const country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 const started=Date.now();country.value='';const all=country.onchange();
 await until(()=>attempts===1);
 assert.equal(attempts,1);await all;
 assert.equal(attempts,2);assert(Date.now()-started>=1000);
 assert(t.root.textContent.includes('Checked 1 of 1 regions'));
});
test('a film result displays a licensed Commons poster and exact watch links before opening details',async()=>{
 const t=setup({apiResponse:u=>{
  if(u.hostname==='commons.wikimedia.org'){
   assert.equal(u.searchParams.get('titles'),'File:Film poster.png');
   return jsonReply({query:{pages:[{title:'File:Film poster.png',imageinfo:[{
    thumburl:'https://thumb.wikimedia.org/wikipedia/commons/thumb/0/00/Film_poster.png/250px-Film_poster.png?utm_source=commons.wikimedia.org',
    descriptionurl:'https://commons.wikimedia.org/wiki/File:Film_poster.png',
    extmetadata:{Artist:{value:'<a>Poster Artist</a>'},LicenseShortName:{value:'CC BY-SA 4.0'},
     LicenseUrl:{value:'https://creativecommons.org/licenses/by-sa/4.0/'}}
   }]}]}});
  }
  if(u.hostname!=='www.wikidata.org')return;
  if(u.searchParams.get('action')==='query')return jsonReply({query:{search:[{title:'Q184843'}]}});
  return jsonReply({entities:{Q184843:{labels:{en:{value:'Film Fixture'}},claims:{
   P3383:[claim('Film poster.png')],P18:[claim('Secondary artwork.jpg')],
   P1874:[claim('80112233'),claim('80112234')],P856:[claim('https://www.paramountplus.com/movies/fixture/'),
    claim('https://www.netflix.com/title/80112233/redirect'),claim('https://www.netflix.com')]
  }}}});
 }});
 await findElement(t.root,e=>e.id==='bluefin-navigation-search').listeners.click();
 await t.ui.startSearch('Film Fixture',{scope:'movies'});
 assert(findElement(t.root,e=>e.src==='https://thumb.wikimedia.org/wikipedia/commons/thumb/0/00/Film_poster.png/250px-Film_poster.png'));
 assert.equal(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Poster Artist').href,'https://commons.wikimedia.org/wiki/File:Film_poster.png');
 for(const href of ['https://www.netflix.com/watch/80112233','https://www.netflix.com/watch/80112234',
  'https://www.paramountplus.com/movies/fixture/'])assert(findElement(t.root,e=>e.href===href));
 assert(!findElement(t.root,e=>String(e.href).endsWith('/redirect')));
});
test('music scope includes solo musicians and keeps album, track and artist destinations distinct',async()=>{
 const ids=['Q100','Q200','Q300'];
 const t=setup({apiResponse:u=>{
  if(u.hostname!=='www.wikidata.org')return;
  if(u.searchParams.get('action')==='wbsearchentities')return jsonReply({search:ids.map(id=>({id}))});
  const make=(name,kind,extra)=>({labels:{en:{value:name}},claims:{P31:[claim({id:kind})],...extra}});
  return jsonReply({entities:{
   Q100:make('Solo Fixture','Q5',{P106:[claim({id:'Q177220'})],P1902:[claim('A'.repeat(22))]}),
   Q200:make('Album Fixture','Q482994',{P2205:[claim('B'.repeat(22))]}),
   Q300:make('Song Fixture','Q7366',{P2207:[claim('C'.repeat(22))]}),
  }});
 }});
 await t.ui.openSearch();await t.ui.startSearch('audio',{scope:'music'});
 for(const [id,name] of [['Q100','Solo Fixture'],['Q200','Album Fixture'],['Q300','Song Fixture']]){
  const result=findElement(t.root,e=>e.dataset.focusKey==='public-title|music|'+id);
  assert(result?.textContent.includes(name));
 }
 for(const [kind,id] of [['artist','A'],['album','B'],['track','C']])assert(findElement(t.root,e=>e.href==='https://open.spotify.com/'+kind+'/'+id.repeat(22)));
});
test('film selection stays in Bluefin and offers a direct player or exact provider title',async()=>{
 const t=setup({apiResponse:u=>{
  if(u.hostname!=='www.wikidata.org')return undefined;
  if(u.searchParams.get('action')==='wbsearchentities')return jsonReply({search:[]});
  if(u.searchParams.get('action')==='query')return jsonReply({query:{search:[
   {title:'Q184843'},{title:'Q184843'},{title:'File:Unrelated'}]}});
  return jsonReply({entities:{Q184843:{labels:{en:{value:'Blade Runner'}},
   descriptions:{en:{value:'1982 film directed by Ridley Scott'}},claims:{
   P1874:[claim('80234304')],
   P6466:[claim('e47078f3-1c0e-49a8-9da9-c571a7a20fec')],
   P13902:[claim('entity-f6174ebf-cb92-453c-a52b-62bb3576e402')],
   P11815:[claim('movies/psych-3-this-is-gus'),claim('tv/unrelated')],
   P13147:[claim('WwH_xKtpmHlHq2_4qrlBjfFDKIsgeI0e','deprecated')],
   P8298:[claim('movie/../../unrelated.test')],
   P9586:[claim('unused')]
  }}}});
 }});
 await findElement(t.root,e=>e.id==='bluefin-navigation-search').listeners.click();
 await t.ui.startSearch('Blade Runner',{scope:'movies'});
 assert.equal(t.ui.state.session,null);
 const selection=findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|Q184843');
 assert(selection);
 await selection.listeners.click();
 const lookups=t.requests.filter(r=>new URL(r.url).hostname==='www.wikidata.org');
 assert.equal(t.ui.state.route.kind,'public-detail');
 assert.match(t.root.textContent,/1982 film directed by Ridley Scott.*Where to watch/);
 assert(lookups.some(r=>new URL(r.url).searchParams.get('props')==='labels|descriptions|claims'));
 assert(lookups.every(r=>r.options.credentials==='omit'&&r.options.referrerPolicy==='no-referrer'));
 const link=label=>findElement(t.root,e=>e.tagName==='A'&&e.textContent===label)?.href;
 assert.equal(link('Open on Netflix'),'https://www.netflix.com/watch/80234304');
 assert.equal(link('Open on Disney+'),'https://www.disneyplus.com/browse/entity-f6174ebf-cb92-453c-a52b-62bb3576e402');
 assert.equal(link('Open on Hulu'),'https://www.hulu.com/movie/e47078f3-1c0e-49a8-9da9-c571a7a20fec');
 assert.equal(link('Open on Peacock'),'https://www.peacocktv.com/stream-movies/psych-3-this-is-gus');
 assert(!findElement(t.root,e=>String(e.href).includes('unrelated.test')||String(e.href).includes('apple.com')));
});

test('series lookup resolves an exact TVmaze identity and goes straight to the provider title',async()=>{
 const t=setup({apiResponse:u=>{
  if(u.hostname==='api.tvmaze.com'){
   if(u.pathname==='/shows/47')return jsonReply({id:47,summary:'<p>The series premise</p>',_embedded:{cast:[
    {person:{id:19,name:'Sample Actor'},character:{name:'Lead Character'}}]}});
   if(u.pathname.startsWith('/people/19/'))return jsonReply([{type:'Director',_embedded:{show:{id:47,name:'Example series'}}}]);
   return jsonReply([{show:{id:47,name:'Example series'}}]);
  }
  if(u.hostname==='www.wikidata.org'){
   if(u.searchParams.get('action')==='wbsearchentities')return jsonReply({search:[]});
   if(u.searchParams.get('action')==='query'){
    if(u.searchParams.get('srsearch')!=='haswbstatement:P8600=47')return jsonReply({query:{search:[]}});
    return jsonReply({query:{search:[{title:'Q1234'}]}});
   }
   return jsonReply({entities:{Q1234:{claims:{P1874:[claim('80057281')],P6467:[claim('e47078f3-1c0e-49a8-9da9-c571a7a20fec')]}}}});
  }
 }});
 await findElement(t.root,e=>e.id==='bluefin-navigation-search').listeners.click();
 await t.ui.startSearch('example',{scope:'tvShows'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|series|47').listeners.click();
 assert.equal(t.ui.state.route.kind,'public-detail');
 assert.match(t.root.textContent,/The series premise.*Where to watch.*Credits and related media.*Sample Actor.*Lead Character/);
 assert.equal(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Open on Netflix').href,'https://www.netflix.com/title/80057281');
 assert.equal(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Open on Hulu').href,
  'https://www.hulu.com/series/e47078f3-1c0e-49a8-9da9-c571a7a20fec');
 assert(!findElement(t.root,e=>String(e.href).includes('/watch/')));
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.includes('Sample Actor')).listeners.click();
 assert.equal(t.ui.state.route.title,'Sample Actor');
 assert.match(t.root.textContent,/Credits.*Example series.*Director/);
 await findElement(t.root,e=>e.dataset.focusKey==='back|Back').listeners.click();
 assert.equal(t.ui.state.route.title,'Example series');
});

test('public film offers in-app playback only for the exact authorized library title',async()=>{
 const t=setup({apiResponse:u=>{
  if(u.hostname==='www.wikidata.org'){
   if(u.searchParams.get('action')==='wbsearchentities')return jsonReply({search:[]});
  if(u.searchParams.get('action')==='query')return jsonReply({query:{search:[{title:'Q184843'}]}});
   return jsonReply({entities:{Q184843:{labels:{en:{value:'Blade Runner'}},claims:{P345:[claim('tt0083658')]}}}});
  }
  if(u.pathname.startsWith('/Users/')&&u.pathname.endsWith('/Items')&&u.searchParams.has('SearchTerm')){
   return jsonReply({Items:[
    {Id:'66666666666646668666666666666666',Name:'Blade Runner',Type:'Movie',ProviderIds:{Imdb:'tt0083658'}},
    {Id:'77777777777747778777777777777777',Name:'Blade Runner',Type:'Movie',ProviderIds:{Imdb:'tt1856101'}}
   ],TotalRecordCount:2});
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch('Blade Runner',{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|Q184843').listeners.click();
 assert(findElement(t.root,e=>e.dataset.focusKey==='film-play|66666666666646668666666666666666'));
 assert(!findElement(t.root,e=>e.dataset.focusKey==='film-play|77777777777747778777777777777777'));
 const search=t.requests.find(r=>new URL(r.url).searchParams.has('SearchTerm'));
 assert(new URL(search.url).searchParams.get('Fields').includes('ProviderIds'));
});

test('moonlit explicit search history uses the current account revision and survives a stale write rejection',async()=>{
 let rejectOld;
 const t=setup({apiResponse:async(u,o)=>{
  if(u.pathname==='/Bluefin/Home/Recommendations')return jsonReply({recommendations:[],searchHistorySupported:true,searchHistoryGeneration:3});
  if(u.pathname==='/Bluefin/Home/Searches'){
   if(o.method==='DELETE')return jsonReply({generation:4});
   await new Promise(resolve=>rejectOld=resolve);return jsonReply({},409);
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 const pending=t.ui.recordHomeSearch('ocean');await until(()=>rejectOld);
 const write=t.requests.find(r=>new URL(r.url).pathname==='/Bluefin/Home/Searches'&&r.options.method==='POST');
 const payload=JSON.parse(write.options.body);
 assert.equal(payload.query,'ocean');assert.equal(payload.generation,3);assert(!('userId' in payload));assert(payload.eventId);
 await t.ui.clearHomeSearchHistory();rejectOld();await pending;
 assert.equal(t.ui.state.homeHistory.generation,4);
});

test('artist results browse credited media and preserve the credit filter when paging',async()=>{
 const artist='77777777777747778777777777777777',t=setup({apiResponse:u=>u.searchParams.get('ArtistIds')===artist?jsonReply({Items:[{Id:'66666666666646668666666666666666',Type:'MusicAlbum',Name:'Credited album'}],TotalRecordCount:150}):undefined});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.openItem({Id:artist,Name:'Account artist',Type:'MusicArtist'});
 await t.ui.state.route.window.request(100);
 const requests=t.requests.map(request=>new URL(request.url)).filter(url=>url.searchParams.get('ArtistIds')===artist);
 assert.equal(requests.length,2);
 assert.equal(requests[0].searchParams.get('StartIndex'),'0');assert.equal(requests[1].searchParams.get('StartIndex'),'100');
 for(const url of requests){assert.equal(url.searchParams.get('IncludeItemTypes'),'MusicAlbum,Audio,MusicVideo');assert.equal(url.searchParams.has('ParentId'),false);}
});

test('artwork cache rotates offscreen entries instead of stopping permanently at 64 images',async()=>{
 const bytes=Uint8Array.from([255,216,255,217]),wanted='aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa';
 const t=setup({apiResponse:u=>u.pathname.includes('/Images/')?new Response(bytes,{headers:{'Content-Type':'image/jpeg'}}):undefined});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 for(let i=1;i<=64;i++)t.ui.state.images.set('p:'+i.toString(16).padStart(32,'0'),URL.createObjectURL(new Blob([bytes])));
 const target=new Element('div');target.dataset.artKey='p:'+wanted;target.dataset.artId=wanted;
 t.context.document.querySelectorAll=selector=>selector==='[data-art-key]'?[target]:[];
 t.ui.pumpArtwork();await until(()=>t.ui.state.images.has('p:'+wanted));
 assert.equal(t.ui.state.images.size,64);assert.equal(target.children[0].tagName,'IMG');
 const request=t.requests.find(request=>new URL(request.url).pathname.includes('/Images/'));
 assert(request.options.headers.Authorization.includes('synthetic-private-bearer'));assert(!request.url.includes('synthetic-private-bearer'));
 t.context.document.querySelectorAll=()=>[];t.ui.clearImages();
});
test('clearing account artwork aborts its HTTP request and rejects the late response',async()=>{
 let finish,signal;const t=setup({apiResponse:async(u,o)=>{if(u.pathname.includes('/Images/')){signal=o.signal;await new Promise(resolve=>finish=resolve);return new Response(Uint8Array.from([255,216,255,217]),{headers:{'Content-Type':'image/jpeg'}});}}});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 const target=new Element('div');target.dataset.artKey='p:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa';target.dataset.artId='aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa';
 t.context.document.querySelectorAll=selector=>selector==='[data-art-key]'?[target]:[];
 t.ui.pumpArtwork();await until(()=>finish);t.context.document.querySelectorAll=()=>[];t.ui.clearImages();assert.equal(signal.aborted,true);
 finish();await new Promise(resolve=>setTimeout(resolve,0));assert.equal(t.ui.state.images.size,0);assert.equal(target.children.length,0);
});

test('refinements stay lazy and publish studios while tags are still loading',async()=>{
 const studio='44444444444444448444444444444444';let finishTags;
 const t=setup({apiResponse:async u=>{
  if(u.pathname==='/Studios')return jsonReply({Items:[{Id:studio,Name:'Account studio',Type:'Studio'}],TotalRecordCount:1});
  if(u.pathname==='/Items/Filters2'){await new Promise(resolve=>finishTags=resolve);return jsonReply({Tags:['Service: Account']});}
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.openSearch();
 const isFacet=request=>{const url=new URL(request.url);return ['/Studios','/Items/Filters2'].includes(url.pathname)||url.searchParams.get('IncludeItemTypes')==='BoxSet';};
 assert.equal(t.requests.filter(isFacet).length,0);
 t.ui.state.route.refine=true;const loading=t.ui.loadSearchFacets();
 try{
  await until(()=>finishTags);
  assert.equal(t.requests.filter(isFacet).length,3);
  await until(()=>t.ui.state.facets.studios.length===1);
  assert.equal(t.ui.state.facets.loading,true);
  const studioMenu=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-studio');
  const tagInput=findElement(t.root,e=>e.tagName==='INPUT'&&e.id==='bluefin-tag-refinement');
  assert(studioMenu.children.some(option=>option.textContent==='Account studio'));
  assert.equal(studioMenu.disabled,false);assert.notEqual(tagInput.disabled,true);
  assert.equal(findElement(t.root,e=>e.tagName==='DATALIST'&&e.id==='bluefin-tag-options').children.length,0);
 }finally{finishTags?.();await loading;}
 assert.equal(t.ui.state.facets.loading,false);
 assert.notEqual(findElement(t.root,e=>e.tagName==='INPUT'&&e.id==='bluefin-tag-refinement').disabled,true);
 assert(findElement(t.root,e=>e.tagName==='DATALIST'&&e.id==='bluefin-tag-options').children.some(option=>option.value==='Service: Account'));
 await t.ui.loadSearchFacets();assert.equal(t.requests.filter(isFacet).length,3);
});

test('pending refinements survive a search route change and preserve selected filters',async()=>{
 const studio='44444444444444448444444444444444',releases=[],signals=[];
 const t=setup({apiResponse:async(u,options)=>{
  if(u.pathname==='/Studios')return jsonReply({Items:[{Id:studio,Name:'Account studio',Type:'Studio'}],TotalRecordCount:1});
  if(u.pathname==='/Items/Filters2'){signals.push(options.signal);await new Promise(resolve=>releases.push(resolve));return jsonReply({Tags:['Service: Account']});}
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.openSearch();
 t.ui.state.route.refine=true;const loading=t.ui.loadSearchFacets();
 try{
  await until(()=>releases.length===1);
  await t.ui.startSearch('ocean',{scope:'movies',studioID:studio,tag:'Service: Account'});
  assert.equal(signals[0].aborted,false);
  assert.equal(t.requests.filter(request=>new URL(request.url).pathname==='/Items/Filters2').length,1);
  const studioMenu=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-studio');
  const tagInput=findElement(t.root,e=>e.tagName==='INPUT'&&e.id==='bluefin-tag-refinement');
  assert.equal(studioMenu.value,studio);assert.equal(tagInput.value,'Service: Account');
  assert.equal(t.ui.state.route.filters.studioID,studio);assert.equal(t.ui.state.route.filters.tag,'Service: Account');
 }finally{for(const release of releases)release();await loading;await new Promise(setImmediate);}
 assert.equal(findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-studio').value,studio);
 assert.equal(findElement(t.root,e=>e.tagName==='INPUT'&&e.id==='bluefin-tag-refinement').value,'Service: Account');
 assert.equal(t.ui.state.facets.tags[0],'Service: Account');
});

test('signout aborts account refinement requests and late tags cannot enter the next account',async()=>{
 let finishOld,oldSignal,logins=0,tagCalls=0;
 const t=setup({apiResponse:async(u,options)=>{
  if(u.pathname==='/Users/AuthenticateByName'){logins++;return jsonReply({AccessToken:'synthetic-account-'+logins,User:{Id:logins===1?'11111111111141118111111111111111':'88888888888848888888888888888888',Name:'Listener'}});}
  if(u.pathname==='/Studios')return jsonReply({Items:[],TotalRecordCount:0});
  if(u.pathname==='/Items/Filters2'){
   if(++tagCalls===1){oldSignal=options.signal;await new Promise(resolve=>finishOld=resolve);return jsonReply({Tags:['Old account private tag']});}
   return jsonReply({Tags:['New account tag']});
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.openSearch();
 t.ui.state.route.refine=true;const loading=t.ui.loadSearchFacets();
 try{
  await until(()=>finishOld);await t.ui.signOut();assert.equal(oldSignal.aborted,true);assert.equal(t.ui.state.facets,null);
  await t.ui.signIn('Listener','example-password',false);await t.ui.openSearch();t.ui.state.route.refine=true;await t.ui.loadSearchFacets();
 }finally{finishOld?.();await loading;}
 t.ui.render();
 assert.deepEqual(Array.from(t.ui.state.facets.tags),['New account tag']);
 assert(!t.root.textContent.includes('Old account private tag'));
 const latest=t.requests.filter(request=>new URL(request.url).pathname==='/Items/Filters2').at(-1);
 assert.equal(new URL(latest.url).searchParams.get('UserId'),'88888888888848888888888888888888');
});


function lyricLine(root,index){return findElement(root,e=>e.dataset.lyricLine===String(index));}
function cueWords(line){return (line?.children||[]).filter(e=>e.dataset.lyricWord!==undefined);}
function lyricsResponse(lines,metadata={}){return new Response(JSON.stringify({Metadata:metadata,Lyrics:lines}),{headers:{'Content-Type':'application/json'}});}
async function openLyrics(t){
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.play(t.item);await until(()=>t.ui.state.player?.lyrics?.status!=='loading'&&!!t.ui.state.player?.lyrics);
 t.ui.state.expanded=true;t.ui.state.nowPanel='lyrics';t.ui.render();
}
test('server lyric ticks and real UTF-16 word cues follow the playing clock and offset',async()=>{
 const lines=[{Text:'Rise 🎵 together',Start:10000000,Cues:[
  {Position:0,EndPosition:4,Start:10000000,End:20000000},
  {Position:5,EndPosition:7,Start:20000000,End:30000000},
  {Position:8,EndPosition:16,Start:30000000,End:40000000}]},
  {Text:'The harbor wakes',Start:40000000}];
 const t=setup({apiResponse:u=>u.pathname.endsWith('/Lyrics')?lyricsResponse(lines,{Offset:10000000,IsSynced:true}):undefined});
 await openLyrics(t);
 const request=t.requests.find(r=>r.url.endsWith('/Lyrics'));
 assert(request.options.headers.Authorization.includes('synthetic-private-bearer'));
 assert(!request.url.includes('synthetic-private-bearer'));
 t.video.currentTime=1.9;t.video.listeners.timeupdate();
 assert.equal(lyricLine(t.root,0).getAttribute('aria-current'),null);
 t.video.currentTime=3.5;t.video.listeners.timeupdate();
 const first=lyricLine(t.root,0),words=cueWords(first);
 assert.equal(first.getAttribute('aria-current'),'true');
 assert.equal(words[1].textContent,'🎵');
 assert.equal(words[0].style.getPropertyValue('--word-progress'),'100%');
 assert.equal(words[1].style.getPropertyValue('--word-progress'),'50%');
 assert.equal(words[2].style.getPropertyValue('--word-progress'),'0%');
 t.video.currentTime=5;t.video.listeners.timeupdate();
 assert.equal(first.getAttribute('aria-current'),null);
 assert.equal(lyricLine(t.root,1).getAttribute('aria-current'),'true');
 t.video.paused=true;t.video.listeners.pause();
 assert.equal(lyricLine(t.root,1).getAttribute('aria-current'),'true');
 await t.ui.signOut();
});
test('clicking a timed line seeks the real player and resumes following the song',async()=>{
 const t=setup({apiResponse:u=>u.pathname.endsWith('/Lyrics')?lyricsResponse([
  {Text:'Along the quiet water',Start:10000000},{Text:'We find our way',Start:40000000}],{Offset:10000000}):undefined});
 await openLyrics(t);
 const scrolling=findElement(t.root,e=>e.className==='lyrics-scroll');
 scrolling.listeners.wheel();assert.equal(t.ui.state.player.lyrics.follow,false);
 const follow=findElement(t.root,e=>e.textContent==='Follow song'&&e.tagName==='BUTTON');assert.equal(follow.hidden,false);
 lyricLine(t.root,1).listeners.click();await until(()=>!t.ui.state.busy);
 assert.equal(t.video.currentTime,5);assert.equal(t.ui.state.player.lyrics.follow,true);
 assert.equal(lyricLine(t.root,1).getAttribute('aria-current'),'true');
 await t.ui.signOut();
});
test('untimed lyrics remain readable without invented synchronization or seek controls',async()=>{
 const t=setup({apiResponse:u=>u.pathname.endsWith('/Lyrics')?lyricsResponse([
  {Text:'An original unsynchronized line'},{Text:'A second original line'}],{IsSynced:true}):undefined});
 await openLyrics(t);
 assert.match(t.root.textContent,/Timing is not available/);
 assert.equal(lyricLine(t.root,0).tagName,'P');
 assert.equal(lyricLine(t.root,0).getAttribute('aria-current'),null);
 t.video.currentTime=35;t.video.listeners.timeupdate();
 assert.equal(lyricLine(t.root,0).getAttribute('aria-current'),null);
 await t.ui.signOut();
});
test('missing lyrics never interrupt playback or advertise karaoke',async()=>{
 const t=setup({apiResponse:u=>u.pathname.endsWith('/Lyrics')?new Response('{}',{status:404}):undefined});
 await openLyrics(t);
 assert.equal(t.ui.state.player.lyrics.status,'missing');assert.equal(t.video.paused,false);
 assert.match(t.root.textContent,/Lyrics aren’t available for this song/);
 assert(!/microphone|Sing ready|karaoke ready/i.test(t.root.textContent));
 await t.ui.signOut();
});
test('changing songs aborts and fences late lyrics while keeping Now Playing open',async()=>{
 let release,firstSignal;
 const t=setup({apiResponse:async(u,options)=>{
  if(!u.pathname.endsWith('/Lyrics'))return undefined;
  if(u.pathname.includes('22222222')){firstSignal=options.signal;await new Promise(resolve=>release=resolve);return lyricsResponse([{Text:'Old song must stay private',Start:0}]);}
  return lyricsResponse([{Text:'A new song in the harbor',Start:0}]);
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.play(t.item);await until(()=>release);
 t.ui.state.expanded=true;t.ui.state.nowPanel='lyrics';t.ui.render();
 const next={...t.item,Id:'44444444444444448444444444444444',Name:'Another original song'};
 await t.ui.play(next,[t.item,next],1);await until(()=>t.ui.state.player.lyrics?.status==='ready');
 assert.equal(firstSignal.aborted,true);assert.equal(t.ui.state.expanded,true);assert.equal(t.ui.state.nowPanel,'lyrics');
 release();await new Promise(setImmediate);t.ui.render();
 assert.match(t.root.textContent,/A new song in the harbor/);assert(!t.root.textContent.includes('Old song must stay private'));
 await t.ui.signOut();assert.equal(t.ui.state.player,null);
});
test('sign-out erases lyrics and aborts their optional request even if the response arrives late',async()=>{
 let release,signal;
 const t=setup({apiResponse:async(u,options)=>{
  if(!u.pathname.endsWith('/Lyrics'))return undefined;
  signal=options.signal;await new Promise(resolve=>release=resolve);return lyricsResponse([{Text:'Private words',Start:0}]);
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.play(t.item);await until(()=>release);
 const retired=t.ui.state.player;await t.ui.signOut();assert.equal(signal.aborted,true);
 const count=t.requests.length;await t.ui.loadLyrics(retired,true);assert.equal(t.requests.length,count);
 release();await new Promise(setImmediate);t.ui.render();
 assert.equal(t.ui.state.player,null);assert(!t.root.textContent.includes('Private words'));
});
test('malformed word ranges cannot split a surrogate pair or create fake timed words',async()=>{
 const t=setup({apiResponse:u=>u.pathname.endsWith('/Lyrics')?lyricsResponse([
  {Text:'A 🎵 rises',Start:0,Cues:[{Position:2,EndPosition:3,Start:0,End:10000000}]}]):undefined});
 await openLyrics(t);
 const line=lyricLine(t.root,0);assert.equal(line.textContent,'A 🎵 rises');assert.equal(cueWords(line).length,0);
 await t.ui.signOut();
});

test('tapping an earlier lyric renews a cropped audio lease at the requested line',async()=>{
 const t=setup({apiResponse:u=>u.pathname.endsWith('/Lyrics')?lyricsResponse([
  {Text:'Back to the opening shore',Start:100000000},{Text:'Farther along the tide',Start:18050000000}]):undefined});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 const resumed={...t.item,RunTimeTicks:36000000000,UserData:{PlaybackPositionTicks:18000000000}};
 await t.ui.play(resumed,[resumed]);await until(()=>t.ui.state.player.lyrics?.status==='ready');
 t.ui.state.expanded=true;t.ui.state.nowPanel='lyrics';t.ui.render();
 lyricLine(t.root,0).listeners.click();await until(()=>!t.ui.state.busy);
 const leases=t.requests.filter(r=>r.url.endsWith('/Bluefin/Web/v1/leases')&&r.options.method==='POST');
 assert.equal(JSON.parse(leases.at(-1).options.body).playback.startTicks,100000000);
 assert.equal(t.ui.state.player.offset,10);assert.equal(t.ui.state.expanded,true);assert.equal(t.ui.state.nowPanel,'lyrics');
 await t.ui.signOut();
});
test('lyrics use the authenticated mesh request and its owned audio clock without HTTP fallback',async()=>{
 const calls=[];let missing=false;
 const engine={webMeshRequest:async(...args)=>{calls.push(args);if(missing)throw 'The peer returned HTTP 404.';return JSON.stringify({Lyrics:[{Text:'At the start',Start:100000000},{Text:'At the next shore',Start:120000000},{Text:'Much later',Start:990000000}]});},webMeshStop:async()=>{},webMeshLogout:async()=>{}};
 const t=setup({engine:async()=>engine});t.context.BluefinRuntime.ready=()=>engine;
 Object.assign(t.ui.state,{phase:'library',mode:'mesh',session:{handle:'owned-preview-handle',user:'11111111111141118111111111111111'}});
 const player={mode:'mesh',handle:t.ui.state.session.handle,item:t.item,session:t.ui.state.session,offset:10,snapshot:{plan:{},position:99,duration:120}};
 t.ui.state.player=player;t.video.currentTime=2;t.video.__bluefinOutputOwner={revision:1};
 await t.ui.loadLyrics(player);t.ui.state.expanded=true;t.ui.state.nowPanel='lyrics';t.ui.render();
 assert.equal(calls[0][0],'owned-preview-handle');assert.equal(calls[0][1],'GET');assert.equal(calls[0][2],'Audio/'+t.item.Id+'/Lyrics');assert.equal(t.requests.length,0);
 assert.equal(lyricLine(t.root,1).getAttribute('aria-current'),'true');assert.equal(lyricLine(t.root,2).getAttribute('aria-current'),null);
 missing=true;await t.ui.loadLyrics(player,true);assert.equal(player.lyrics.status,'missing');assert.equal(t.requests.length,0);
 await t.ui.signOut();
});


function singFixture({onRequest,manifestChange}={}){
 const sourceId='99999999999949998999999999999999',bytes=new Uint8Array(16044),view=new DataView(bytes.buffer);
 const put=(at,text)=>{for(let i=0;i<text.length;i++)bytes[at+i]=text.charCodeAt(i);};
 put(0,'RIFF');view.setUint32(4,bytes.length-8,true);put(8,'WAVEfmt ');view.setUint32(16,16,true);view.setUint16(20,1,true);view.setUint16(22,1,true);view.setUint32(24,8000,true);view.setUint32(28,16000,true);view.setUint16(32,2,true);view.setUint16(34,16,true);put(36,'data');view.setUint32(40,16000,true);
 const hash=require('node:crypto').createHash('sha256').update(bytes).digest('hex');
 const manifest={itemId:'22222222222242228222222222222222',mediaSourceId:sourceId,revision:'a'.repeat(64),durationSeconds:1,timingKind:'none',accompaniment:{bytes:bytes.length,sha256:hash},leadVocal:{bytes:bytes.length,sha256:hash}};
 manifestChange?.(manifest);
 const contexts=[];
 class AudioContext{
  constructor(){this.currentTime=10;this.sampleRate=8000;this.state='suspended';this.sources=[];this.destination={};contexts.push(this);}
  async resume(){this.state='running';}
  async suspend(){this.state='suspended';}
  async close(){this.state='closed';}
  async decodeAudioData(buffer){const data=new DataView(buffer),channels=data.getUint16(22,true),sampleRate=data.getUint32(24,true),length=data.getUint32(40,true)/(channels*2);return {numberOfChannels:channels,sampleRate,length,duration:length/sampleRate};}
  createGain(){return {gain:{value:1,setTargetAtTime(value){this.value=value;}},connect(){},disconnect(){}};}
  createBufferSource(){const source={connect(){},disconnect(){},stop(){this.stopped=true;},start(when,position){this.started={when,position};}};this.sources.push(source);return source;}
 }
 const t=setup({apiResponse:async(u,o)=>{
  const custom=await onRequest?.(u,o,{manifest,bytes,sourceId});if(custom!==undefined)return custom;
  if(u.pathname==='/Bluefin/Capabilities')return jsonReply({protocolVersion:1,karaokePreparation:{enabled:true,supportsStemOnly:true,requiresSuppliedTiming:false}});
  if(u.pathname==='/Bluefin/Web/v1/leases'&&o.method==='POST')return jsonReply({version:1,mediaSourceId:sourceId,mediaUrl:'/Bluefin/Web/v1/media/'+'a'.repeat(64)+'/0',releaseUrl:'/Bluefin/Web/v1/leases/'+'a'.repeat(64),renewUrl:'/Bluefin/Web/v1/leases/'+'a'.repeat(64),expiresInSeconds:300,idleSeconds:90,playSessionId:'33333333333343338333333333333333'});
  if(u.pathname==='/Bluefin/Karaoke/'+manifest.itemId)return jsonReply(manifest);
  if(u.pathname.includes('/Stems/'))return new Response(bytes,{headers:{'Content-Type':'audio/wav'}});
  if(u.pathname.endsWith('/Lyrics'))return lyricsResponse([{Text:'An original line',Start:0},{Text:'A second line',Start:5000000}]);
 }});
 t.context.AudioContext=AudioContext;t.video.duration=1;
 return {...t,sourceId,bytes,manifest,contexts};
}
async function playSingFixture(t,item=t.item){
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.play(item);
 await until(()=>t.ui.state.player?.lyrics?.status==='ready');return t.ui.state.player;
}
test('Sing verifies the playing source and hashes before starting two stems on one clock',async()=>{
 const t=singFixture(),p=await playSingFixture(t,{...t.item,RunTimeTicks:10000000,UserData:{PlaybackPositionTicks:4000000}});
 t.video.duration=.6;t.video.currentTime=.1;await t.ui.prepareSing(p);
 assert.equal(p.sing.status,'ready');assert.equal(t.video.paused,false);assert.equal(p.sing.active,false);
 const lyrics=p.lyrics;await t.ui.activateSing(p);
 assert.equal(p.lyrics,lyrics);assert.equal(t.video.paused,true);
 const context=t.contexts[0],sources=context.sources;
 assert.equal(sources.length,2);assert.equal(sources[0].started.when,sources[1].started.when);assert.equal(sources[0].started.position,.5);
 context.currentTime+=.285;assert(Math.abs(t.ui.playbackTimeline().position-.75)<.00001);
 const leases=t.requests.filter(r=>new URL(r.url).pathname==='/Bluefin/Web/v1/leases'&&r.options.method==='POST').length;
 await t.ui.seekLyric(p,0);await until(()=>context.sources.length===4);
 assert.equal(t.ui.state.player,p);assert.equal(context.sources[2].started.position,0);
 assert.equal(t.requests.filter(r=>new URL(r.url).pathname==='/Bluefin/Web/v1/leases'&&r.options.method==='POST').length,leases);
 const stems=t.requests.filter(r=>r.url.includes('/Stems/'));
 assert.equal(stems.length,2);assert(stems.every(r=>new URL(r.url).searchParams.get('MediaSourceId')===t.sourceId));
 assert(stems.every(r=>r.options.headers.Authorization.includes('synthetic-private-bearer')&&!r.url.includes('synthetic-private-bearer')));
 await t.ui.signOut();assert.equal(context.state,'closed');assert.equal(t.ui.state.player,null);
});
test('Sing refuses a different edition or a missing playback source without disturbing the song',async()=>{
 for(const missing of [false,true]){
  const t=singFixture({manifestChange:value=>value.mediaSourceId='88888888888848888888888888888888'}),p=await playSingFixture(t);
  if(missing)delete p.lease.mediaSourceId;
  await t.ui.prepareSing(p);
  assert.equal(t.video.paused,false);assert(!p.sing?.active);assert.equal(t.requests.filter(r=>r.url.includes('/Stems/')).length,0);
  if(!missing)assert.match(p.sing.message,/playing version/);else assert.match(t.ui.state.error,/playing version/);
  await t.ui.signOut();
 }
});
test('a failed Sing hash leaves ordinary playback running and releases decoded audio resources',async()=>{
 const t=singFixture({onRequest:(u,_o,{bytes})=>{
  if(u.pathname.endsWith('/Stems/accompaniment')){const damaged=bytes.slice();damaged[100]^=1;return new Response(damaged);}
 }}),p=await playSingFixture(t);
 await t.ui.prepareSing(p);assert.equal(p.sing.status,'error');assert.match(p.sing.message,/verification/);
 assert.equal(t.video.paused,false);assert.equal(t.contexts[0].state,'closed');assert.equal(t.contexts[0].sources.length,0);
 await t.ui.signOut();
});
test('sign-out aborts Sing downloads and a late response cannot restore buffers or playback',async()=>{
 const releases=[],signals=[],t=singFixture({onRequest:async(u,o,{bytes})=>{
  if(u.pathname.includes('/Stems/')){signals.push(o.signal);await new Promise(resolve=>releases.push(resolve));return new Response(bytes);}
 }}),p=await playSingFixture(t);
 const loading=t.ui.prepareSing(p);await until(()=>releases.length===2);
 await t.ui.signOut();assert(signals.every(signal=>signal.aborted));assert.equal(t.contexts[0].state,'closed');
 releases.forEach(resolve=>resolve());await loading;
 assert.equal(t.ui.state.player,null);assert.equal(p.sing,null);assert.equal(t.contexts[0].sources.length,0);
});
test('failed automatic preparation is cancelled using its exact request and current source',async()=>{
 const t=singFixture({onRequest:(u,o,{manifest,sourceId})=>{
  if(u.pathname==='/Bluefin/Karaoke/'+manifest.itemId)return jsonReply({},404);
  if(u.pathname.endsWith('/Preparation')&&o.method==='POST'){const body=JSON.parse(o.body);assert.equal(body.mediaSourceId,sourceId);return jsonReply({itemId:manifest.itemId,jobId:body.requestId,mediaSourceId:sourceId,state:'failed',reason:'preparationFailed'});}
 }}),p=await playSingFixture(t);
 await t.ui.prepareSing(p);
 assert.equal(p.sing.status,'error');assert.equal(t.video.paused,false);
 const posted=t.requests.find(r=>r.url.endsWith('/Preparation')&&r.options.method==='POST'),request=JSON.parse(posted.options.body).requestId;
 assert.equal(t.requests.filter(r=>r.url.endsWith('/Preparation/'+request)&&r.options.method==='DELETE').length,1);
 await t.ui.signOut();assert.equal(t.requests.filter(r=>r.url.endsWith('/Preparation/'+request)&&r.options.method==='DELETE').length,1);
});
test('rapid Sing seeks cannot restart an obsolete audio position after a delayed resume',async()=>{
 const t=singFixture(),p=await playSingFixture(t);await t.ui.prepareSing(p);await t.ui.activateSing(p);
 const context=t.contexts[0],resumes=[];context.resume=()=>new Promise(resolve=>resumes.push(resolve));
 const old=t.ui.runSing(p,.2),latest=t.ui.runSing(p,.7);assert.equal(resumes.length,2);
 resumes[1]();await latest;resumes[0]();await old;
 assert.equal(context.sources.length,4);assert.equal(context.sources[2].started.position,.7);assert.equal(context.sources[3].started.position,.7);
 await t.ui.signOut();
});
test('Sing PCM and real token timing reject incompatible data and preserve exact token text',()=>{
 const t=singFixture();assert.equal(t.ui.singPcm(t.bytes,1).frames,8000);
 assert.throws(()=>t.ui.singPcm(t.bytes,.4),/duration/);
 const bad=t.bytes.slice();new DataView(bad.buffer).setUint16(22,3,true);assert.throws(()=>t.ui.singPcm(bad,1),/PCM/);
 const manifest={...t.manifest,timingKind:'word',timeline:{offsetSeconds:0,lines:[{id:'line',tokens:[{text:'Go ',start:0,end:.2},{text:'🎵',start:.2,end:.4}]}]}};
 const lyrics=t.ui.singLyrics(manifest);assert.equal(lyrics.lines[0].text,'Go 🎵');
 assert.equal(lyrics.lines[0].cues[1].from,3);assert.equal(lyrics.lines[0].cues[1].to,5);
 assert.throws(()=>t.ui.validateSingManifest({...t.manifest,timeline:manifest.timeline},t.item,t.sourceId),/Unexpected Sing timing/);
 assert.throws(()=>t.ui.singLyrics({...manifest,timeline:{...manifest.timeline,lines:[{id:'line',tokens:[{text:'Bad timing',start:.8,end:1.2}]}]}}),/token/);
});
const sportsPrefs=()=>({schema:1,sports:['ice_hockey'],leagues:['espn:nhl'],conferences:[],teams:[],players:[],all_conferences:true,all_teams:true,all_players:true,home:true,away:true,native_home:'home',auto_record:false,sports_only:false,completed:true});
function sportsFixtureEvent(){return {id:'401892781',league:'nhl',name:'Fixture Away at Fixture Home',date:'2026-11-27T20:00:00Z',status:{state:'post',detail:'Final',period:3,clock:'0:00'},home:{id:'1',name:'Fixture Home',shortName:'Home',abbreviation:'HOM',score:'3'},away:{id:'2',name:'Fixture Away',shortName:'Away',abbreviation:'AWY',score:'4'},stats:[],plays:[],broadcasts:[]};}
test('Sports scores do not depend on Live TV access and followed teams use fresh account CAS',async()=>{
 let revision=8,preferences=sportsPrefs();const event=sportsFixtureEvent();
 const t=setup({apiResponse:(u,o)=>{
  if(u.pathname==='/sports/api/v1/home')return jsonReply({},403);
  if(u.pathname==='/sports/api/v1/scoreboard')return jsonReply({schema:1,provider:'ESPN',league:'nhl',events:[event]});
  if(u.pathname==='/sports/api/v1/preferences'){
   if(o.method==='PUT'){assert.equal(o.headers['If-Match'],'"8"');assert(o.headers.Authorization.includes('synthetic-private-bearer'));preferences=JSON.parse(o.body);revision++;return jsonReply({version:revision,preferences});}
   return jsonReply({version:revision,preferences});
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.navigate('Sports');
 assert.equal(t.ui.state.route.board.events[0].home.score,'3');assert.match(t.root.textContent,/4 – 3/);
 await t.ui.followSportsTeam(event.home,'nhl');
 assert.deepEqual(preferences.teams,['espn:nhl:1']);assert.deepEqual(preferences.leagues,['espn:nhl']);assert.equal(preferences.native_home,'home');assert.equal(preferences.all_teams,false);
 assert.equal(t.ui.state.sportsPreferences.version,9);await t.ui.signOut();
});
test('a stale Sports preference write refetches without overwriting another device',async()=>{
 let reads=0,puts=0;const base=sportsPrefs(),latest={...sportsPrefs(),teams:['espn:nhl:2'],all_teams:false};
 const t=setup({apiResponse:(u,o)=>{
  if(u.pathname==='/sports/api/v1/preferences'){
   if(o.method==='PUT'){puts++;return jsonReply({},412);}
   reads++;return jsonReply({version:reads===1?4:5,preferences:reads===1?base:latest});
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await assert.rejects(t.ui.followSportsTeam({id:'1'},'nhl'),/another device/);
 assert.equal(puts,1);assert.equal(t.ui.state.sportsPreferences.version,5);assert.deepEqual(Array.from(t.ui.state.sportsPreferences.preferences.teams),['espn:nhl:2']);
 await t.ui.signOut();
});
test('Sports logos accept only the authenticated server asset path',()=>{
 const t=setup(),hash='a'.repeat(64);
 assert.equal(t.ui.sportsLogo({logo:'https://provider.invalid/logo.png'}).dataset.artKey,undefined);
 assert.equal(t.ui.sportsLogo({logo:'/sports/api/v1/logos/'+hash+'?token=secret'}).dataset.artKey,undefined);
 assert.equal(t.ui.sportsLogo({logo:'/sports/api/v1/logos/'+hash}).dataset.artKey,'sports:'+hash);
});
test('track artwork shares one authenticated Primary fetch across its poster and background',async()=>{
 const bytes=Uint8Array.from([255,216,255,217]);
 const t=setup({apiResponse:u=>u.pathname.includes('/Images/')?new Response(bytes,{headers:{'Content-Type':'image/jpeg'}}):undefined});
 const album='77777777777747778777777777777777',track={...t.item,AlbumId:album,AlbumPrimaryImageTag:'revision-one'};
 assert.equal(t.ui.artworkSource(track).item,album);assert.equal(t.ui.artworkSource(track).backdrop,false);
 assert.equal(t.ui.artKey(track),t.ui.artKey({...track,Id:'88888888888848888888888888888888'}));
 assert.notEqual(t.ui.artKey(track),t.ui.artKey({...track,AlbumPrimaryImageTag:'revision-two'}));
 assert.equal(t.ui.artworkSource({...track,ImageTags:{Primary:'track-art'}}).item,t.item.Id);
 assert.equal(t.ui.artKey(track,true),t.ui.artKey(track));
 assert.notEqual(t.ui.artKey({...track,BackdropImageTags:['revision-one']},true),t.ui.artKey(track));
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 const targets=[false,true].map(backdrop=>{
  const element=new Element('div'),source=t.ui.artworkSource(track,backdrop);
  element.dataset.artKey=t.ui.artKey(track,backdrop);element.dataset.artId=source.item;
  element.dataset.artBackdrop=String(source.backdrop);if(backdrop)element.dataset.backdrop='true';
  return element;
 });
 t.context.document.querySelectorAll=selector=>selector==='[data-art-key]'?targets:[];
 t.ui.pumpArtwork();await until(()=>t.ui.state.images.has(t.ui.artKey(track)));
 const requests=t.requests.filter(request=>new URL(request.url).pathname.includes('/Images/'));
 assert.equal(requests.length,1);assert.equal(new URL(requests[0].url).pathname,'/Items/'+album+'/Images/Primary');
 assert(requests[0].options.headers.Authorization.includes('synthetic-private-bearer'));
 assert.equal(targets[0].children[0].tagName,'IMG');
 assert(targets[1].style.backgroundImage.includes(targets[0].children[0].src));
 t.context.document.querySelectorAll=()=>[];t.ui.clearImages();await t.ui.signOut();
});


test('Home publishes available shelves while account recommendations are still loading',async()=>{
 let hold=false,release;const recommendation={Id:'66666666666646668666666666666666',Type:'Movie',Name:'Account recommendation'};
 const t=setup({apiResponse:async u=>{
  if(u.pathname==='/Bluefin/Home/Recommendations'){if(hold)await new Promise(resolve=>release=resolve);return jsonReply({recommendations:[{title:'Because you liked a favorite',items:[recommendation]}]});}
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 hold=true;const loading=t.ui.loadRoute();await until(()=>release);
 await until(()=>t.ui.state.shelves.some(shelf=>shelf.title==='Recently Added'));
 assert.equal(t.ui.state.route.loading,true);assert.match(t.root.textContent,/Original test tone/);
 release();await loading;assert.equal(t.ui.state.featured.Id,recommendation.Id);await t.ui.signOut();
});
test('studio lookup reaches names beyond the first page and fences an obsolete lookup',async()=>{
 const oldId='44444444444444448444444444444444',newId='55555555555545558555555555555555';let release,oldSignal;
 const t=setup({apiResponse:async(u,o)=>{
  if(u.pathname==='/Studios'){
   if(u.searchParams.get('SearchTerm')==='earlier'){oldSignal=o.signal;await new Promise(resolve=>release=resolve);return jsonReply({Items:[{Id:oldId,Name:'Earlier studio',Type:'Studio'}],TotalRecordCount:1});}
   if(u.searchParams.get('SearchTerm')==='beyond first page'){assert.equal(u.searchParams.get('UserId'),'11111111111141118111111111111111');return jsonReply({Items:[{Id:newId,Name:'Beyond first page',Type:'Studio'}],TotalRecordCount:1});}
   return jsonReply({Items:[],TotalRecordCount:300});
  }
  if(u.pathname==='/Items/Filters2')return jsonReply({Tags:[]});
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.openSearch();
 t.ui.state.route.refine=true;await t.ui.loadSearchFacets();
 const old=t.ui.lookupSearchFacet('studios','earlier');await until(()=>release);
 await t.ui.lookupSearchFacet('studios','beyond first page');assert.equal(oldSignal.aborted,true);
 release();await old;assert.equal(t.ui.state.facets.studios[0].id,newId);
 const select=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-studio');assert(select.children.some(e=>e.value===newId));
 await t.ui.signOut();
});
test('a custom service tag beyond initial suggestions can be applied exactly without an external search',async()=>{
 const tags=Array.from({length:700},(_,i)=>'Service '+String(i).padStart(3,'0'));
 const t=setup({apiResponse:u=>u.pathname==='/Items/Filters2'?jsonReply({Tags:tags}):undefined});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.openSearch();t.ui.state.route.refine=true;await t.ui.loadSearchFacets();
 const input=findElement(t.root,e=>e.id==='bluefin-tag-refinement');input.value='Service 699';input.oninput();
 const suggestions=findElement(t.root,e=>e.id==='bluefin-tag-options');assert(suggestions.children.some(option=>option.value==='Service 699'));
 const apply=findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Apply');apply.listeners.click();await until(()=>t.ui.state.route.filters.tag==='Service 699'&&!t.ui.state.route.loading);
 const request=t.requests.map(r=>new URL(r.url)).find(u=>u.searchParams.get('Tags')==='Service 699');assert(request);assert.equal(request.origin,'https://bluefin.test');
 assert(!t.requests.some(r=>new URL(r.url).hostname==='api.tvmaze.com'));await t.ui.signOut();
});


test('sign-in enables usable Home controls before a slow recommendation response completes',async()=>{
 let release,finished=false;const privatePick={Id:'66666666666646668666666666666666',Name:'Late account pick',Type:'Movie'};
 const t=setup({apiResponse:async u=>{
  if(u.pathname==='/Bluefin/Home/Recommendations'){await new Promise(resolve=>release=resolve);return jsonReply({recommendations:[{title:'Account picks',items:[privatePick]}]});}
 }});
 await t.ui.connect('https://bluefin.test');
 const signing=t.ui.perform(()=>t.ui.signIn('Listener','example-password',false)).then(()=>finished=true);
 try{
  await until(()=>release&&finished);
  assert.equal(t.ui.state.busy,false);assert.equal(t.ui.state.route.loading,true);
  const music=findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Music');assert.equal(music.disabled,false);
  await t.ui.navigate('Music');release();await new Promise(setImmediate);
  assert.equal(t.ui.state.route.kind,'music');assert(!t.root.textContent.includes('Late account pick'));assert.equal(t.ui.state.error,'');
 }finally{release?.();await signing;await t.ui.signOut();}
});
test('an empty Home still finishes sign-in without waiting for an impossible first shelf',async()=>{
 const t=setup({apiResponse:u=>{
  if(u.pathname==='/Bluefin/Home/Recommendations')return jsonReply({recommendations:[]});
  if(u.pathname.endsWith('/Latest'))return jsonReply([]);
  if(u.pathname.endsWith('/Resume')||u.pathname==='/Shows/NextUp')return jsonReply({Items:[]});
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.perform(()=>t.ui.signIn('Listener','example-password',false));
 assert(t.ui.state.session);assert.equal(t.ui.state.busy,false);assert.equal(t.ui.state.route.loading,false);assert.equal(t.ui.state.shelves.length,0);
 await t.ui.signOut();
});
test('Sing preparation is discarded if the player reports a different source during the download',async()=>{
 const releases=[],t=singFixture({onRequest:async(u,_o,{bytes})=>{
  if(u.pathname.includes('/Stems/')){await new Promise(resolve=>releases.push(resolve));return new Response(bytes);}
 }}),p=await playSingFixture(t);
 const loading=t.ui.prepareSing(p);await until(()=>releases.length===2);
 p.lease.mediaSourceId='88888888888848888888888888888888';releases.forEach(resolve=>resolve());await loading;
 assert.equal(p.sing.status,'error');assert.match(p.sing.message,/playing version changed/);
 assert.equal(p.sing.active,false);assert.equal(t.contexts[0].state,'closed');assert.equal(t.contexts[0].sources.length,0);assert.equal(t.video.paused,false);
 await t.ui.signOut();
});
test('an active Sing session stops without automatic replay if its negotiated source changes',async()=>{
 const t=singFixture(),p=await playSingFixture(t);await t.ui.prepareSing(p);
 const callbacks=[];t.context.setInterval=callback=>{callbacks.push(callback);return 1;};
 await t.ui.activateSing(p);const plays=t.video.playCalls;
 p.lease.mediaSourceId='88888888888848888888888888888888';callbacks.at(-1)();
 await until(()=>t.ui.state.player===null&&t.contexts[0].state==='closed');
 assert.equal(t.video.playCalls,plays);assert.match(t.ui.state.error,/playing version changed/);
 await t.ui.signOut();
});

test('watch together loads its own authorized video without starting it before the room',async()=>{
 const group='44444444444444448444444444444444',item='22222222222242228222222222222222',playlist='55555555555545558555555555555555';
 const anchor='2026-11-27T08:00:00.000Z';
 const timeline={GroupId:group,State:'Waiting',PositionTicks:0,AnchorTime:anchor,Item:{ItemId:item,PlaylistItemId:playlist}};
 const ops=[];
 const engine={
  async webRoomHttp(adapter,wire){
   const op=JSON.parse(wire);ops.push(op.kind);
   if(op.kind==='join'||op.kind==='current')return JSON.stringify(timeline);
   if(op.kind==='clock')return JSON.stringify({RequestReceptionTime:anchor,ResponseTransmissionTime:anchor});
   return 'null';
  },
  webRoomProjection(){return JSON.stringify({positionTicks:0,serverNowMs:Date.parse(anchor),paused:true,seek:false});}
 };
 const t=setup({engine:async()=>engine,apiResponse:(u)=>{
  if(u.pathname.endsWith('/Items/'+item))return new Response(JSON.stringify({Id:item,Name:'Original test film',Type:'Movie',RunTimeTicks:600000000}));
 }});
 t.context.BluefinRuntime.ready=()=>engine;
 await t.ui.connect('https://bluefin.test');
 await t.ui.signIn('Listener','example-password',false);
 try{
  await t.ui.enterWatchRoom({kind:'join',group});
  for(let i=0;i<30&&!t.ui.state.player;i++)await new Promise(resolve=>setTimeout(resolve,10));
  assert.equal(t.ui.state.player?.item.Id,item);
  assert.equal(t.video.paused,true);assert.equal(t.video.playCalls||0,0);
  assert(ops.includes('current'));
  assert(t.requests.some(record=>new URL(record.url).pathname.endsWith('/Items/'+item)));
  assert(t.requests.some(record=>new URL(record.url).pathname==='/Bluefin/Web/v1/leases'));
 }finally{await t.ui.leaveWatchRoom();}
 assert(ops.includes('leave'));
 assert.equal(t.ui.state.player,null);
});



test('film search resolves an exact identity and displays movie offers for the selected region',async()=>{
 const identity={kind:'movie',ids:[{source:'tmdb',id:'78'}]};
 const t=setup({apiResponse:u=>{
  if(u.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[]});
  if(u.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,
   countries:[{code:'US',name:'United States',services:[]},{code:'GB',name:'United Kingdom',services:[]}],sources:[]});
  if(u.pathname==='/Bluefin/Catalog/Offers'){
   assert.equal(u.searchParams.get('kind'),'movie');assert.equal(u.searchParams.get('source'),'tmdb');
   assert.equal(u.searchParams.get('id'),'78');
   const country=u.searchParams.get('country'),region=country||'US';
   const offer={id:'apple-'+region,identity,country:region,service:{source:'tmdb',id:'apple',name:'Apple TV'},
    accessType:'rent',rawAccessType:'rent',addon:null,quality:null,
    price:{amount:region==='US'?'5.99':'3.49',currency:region==='US'?'USD':'GBP'},
    destinations:[{kind:'title',url:'https://itunes.apple.com/'+region.toLowerCase()+'/movie/example/id1003'}],
    evidence:{source:'tmdb-watch-page',observedAt:1700000000,regionVerified:true}};
   return jsonReply({schemaVersion:1,identity,country,offers:[offer,{...offer,id:'different-film',
    identity:{kind:'movie',ids:[{source:'tmdb',id:'79'}]},
    destinations:[{kind:'title',url:'https://unrelated.test/movie/id1003'}]}],sources:[]});
  }
  if(u.hostname!=='www.wikidata.org')return undefined;
  if(u.searchParams.get('action')==='query')return jsonReply({query:{search:[
   {title:'Q184843'},{title:'Q184843'},{title:'Q1234567890123456789'},{title:'File:Unrelated'}]}});
  return jsonReply({entities:{Q184843:{labels:{en:{value:'Blade Runner'}},
   descriptions:{en:{value:'1982 film directed by Ridley Scott'}},claims:{P4947:[claim('78')],P345:[claim('tt0083658')]}}}});
 }});
 await t.ui.openSearch();await t.ui.startSearch('Blade Runner',{scope:'movies'});
 assert.equal(t.ui.state.session,null);
 const requests=t.requests.filter(r=>new URL(r.url).hostname==='www.wikidata.org');
 assert.equal(requests.length,2);
 assert(requests.every(r=>r.options.credentials==='omit'&&r.options.referrerPolicy==='no-referrer'&&
  Object.keys(r.options.headers).join(',')==='Api-User-Agent'));
 assert.equal(new URL(requests[0].url).searchParams.get('srsearch'),'Blade Runner haswbstatement:P31=Q11424');
 assert.equal(new URL(requests[1].url).searchParams.get('ids'),'Q184843');
 const selection=findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|Q184843');
 assert(selection);assert(selection.textContent.includes('1982 film directed by Ridley Scott'));
 assert.equal(t.requests.filter(r=>new URL(r.url).pathname==='/Bluefin/Catalog/Offers').length,0);
 await selection.listeners.click();
 let region=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 assert(region);region.value='US';await region.onchange();
 let offer=t.requests.filter(r=>new URL(r.url).pathname==='/Bluefin/Catalog/Offers').at(-1);
 assert.equal(new URL(offer.url).searchParams.get('id'),'78');
 assert.equal(new URL(offer.url).searchParams.get('country'),'US');assert.equal(offer.options.credentials,'omit');
 assert(t.root.textContent.includes('5.99 USD'));
 assert.equal(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Open on Apple TV').href,
  'https://itunes.apple.com/us/movie/example/id1003');
 assert(!findElement(t.root,e=>String(e.href).includes('unrelated.test')));
 region=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 region.value='GB';await region.onchange();
 assert(t.root.textContent.includes('3.49 GBP'));
 assert.equal(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Open on Apple TV').href,
  'https://itunes.apple.com/gb/movie/example/id1003');
 assert(!findElement(t.root,e=>String(e.href).includes('unrelated.test')));
});

test('connected Library only and custom refinements stay private while default search remains broad',async()=>{
 const t=setup({apiResponse:url=>url.hostname==='api.tvmaze.com'?jsonReply([]):
  url.hostname==='www.wikidata.org'?jsonReply({search:[],query:{search:[]}}):
  url.pathname==='/Bluefin/Catalog/Search'?jsonReply({results:[]}):undefined});
 await t.ui.openSearch();await t.ui.startSearch('stage',{scope:'publicTv'});
 assert.equal(t.ui.state.session,null);assert.equal(t.requests.filter(r=>new URL(r.url).hostname==='api.tvmaze.com').length,1);
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch('private library title',{scope:'library'});
 for(const scope of ['all','tvShows','movies','music'])await t.ui.startSearch('private category title',
  {scope,studioID:'88888888888848888888888888888888'});
 assert.equal(t.requests.filter(r=>new URL(r.url).hostname==='api.tvmaze.com').length,1);
 assert.equal(t.requests.filter(r=>new URL(r.url).hostname==='www.wikidata.org').length,0);
 assert.equal(t.requests.filter(r=>new URL(r.url).pathname==='/Bluefin/Catalog/Search').length,0);
 await t.ui.startSearch('stage',{scope:'publicTv'});
 const publicRequests=t.requests.filter(r=>new URL(r.url).hostname==='api.tvmaze.com');
 assert.equal(publicRequests.length,2);assert.equal(new URL(publicRequests[1].url).searchParams.get('q'),'stage');
 assert(publicRequests.every(r=>r.options.headers===undefined&&r.options.credentials==='omit'));
 const before=t.requests.length;await t.ui.startSearch('broad title');
 const broad=t.requests.slice(before),catalogs=broad.filter(r=>new URL(r.url).pathname==='/Bluefin/Catalog/Search');
 assert.equal(catalogs.length,6);assert(catalogs.every(r=>r.options.credentials==='same-origin'&&
  r.options.headers.Authorization.includes('synthetic-private-bearer')));
 assert(broad.some(r=>new URL(r.url).hostname==='api.tvmaze.com'));
 assert(broad.some(r=>new URL(r.url).hostname==='www.wikidata.org'));
 assert(broad.filter(r=>new URL(r.url).hostname!=='bluefin.test').every(r=>r.options.credentials==='omit'&&
  !Object.keys(r.options.headers||{}).some(key=>key.toLowerCase()==='authorization')));
 await t.ui.signOut();
});

test('public film availability offers in-app playback only for the exact authorized library title',async()=>{
 const t=setup({apiResponse:u=>{
  if(u.hostname==='www.wikidata.org'){
   if(u.searchParams.get('action')==='wbsearchentities')return jsonReply({search:[]});
  if(u.searchParams.get('action')==='query')return jsonReply({query:{search:[{title:'Q184843'}]}});
   return jsonReply({entities:{Q184843:{labels:{en:{value:'Blade Runner'}},claims:{P345:[claim('tt0083658')]}}}});
  }
  if(u.pathname.startsWith('/Users/')&&u.pathname.endsWith('/Items')&&u.searchParams.has('SearchTerm')){
   return jsonReply({Items:[
    {Id:'66666666666646668666666666666666',Name:'Blade Runner',Type:'Movie',ProviderIds:{Imdb:'tt0083658'}},
    {Id:'77777777777747778777777777777777',Name:'Blade Runner',Type:'Movie',ProviderIds:{Imdb:'tt1856101'}}
   ],TotalRecordCount:2});
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch('Blade Runner',{scope:'publicMovies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|Q184843').listeners.click();
 assert(findElement(t.root,e=>e.dataset.focusKey==='film-play|66666666666646668666666666666666'));
 assert(!findElement(t.root,e=>e.dataset.focusKey==='film-play|77777777777747778777777777777777'));
 const search=t.requests.find(r=>new URL(r.url).searchParams.has('SearchTerm'));
 assert(new URL(search.url).searchParams.get('Fields').includes('ProviderIds'));
});

test('an unspecified device region does not invent US or start an all-region crawl',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'No-region Fixture'};
 const identity={kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]};
 const t=setup({language:'en',apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,
   countries:[{code:'GB',name:'United Kingdom',services:[]}],sources:[]});
  if(url.pathname==='/Bluefin/Catalog/Offers')return jsonReply({schemaVersion:1,identity,
   country:url.searchParams.get('country'),offers:[],sources:[{source:'tmdb',status:'noOffers',coverage:'partial',scope:'regionalAvailability',attributions:[]}]});
 }});
 await t.ui.openSearch();await t.ui.startSearch('No-region Fixture',{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 assert(!t.requests.some(row=>new URL(row.url).pathname==='/Bluefin/Catalog/Offers'));
 assert(t.root.textContent.includes('Choose a region to check availability.'));
 const country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 assert.equal(country.value,'choose');
 country.value='GB';await country.onchange();
 const lookups=t.requests.filter(row=>new URL(row.url).pathname==='/Bluefin/Catalog/Offers');
 assert.deepEqual(lookups.map(row=>new URL(row.url).searchParams.get('country')),['GB']);
});

test('album offers preserve a verified edition identity and reject unrelated release offers',async()=>{
 const group='b168aa16-81a2-43cb-99de-54d940ab4541',release='f26f9a18-5422-4ed5-9af3-d5880b85a0eb';
 const record={id:{kind:'musicBrainzReleaseGroup',value:group},title:'Edition Fixture'};
 const identity={kind:'releaseGroup',ids:[{source:'musicbrainz',id:group}]};
 const edition=parent=>({kind:'release',ids:[{source:'musicbrainz',id:release},
  {source:'musicbrainz-release-group',id:parent}]});
 const row=(id,parent)=>({id,identity:edition(parent),country:null,service:{source:'musicbrainz-url',id:'bandcamp',name:'Bandcamp'},
  accessType:'buy',destinations:[{kind:'title',url:'https://artist-fixture.bandcamp.com/album/'+id}],
  evidence:{source:'musicbrainz',observedAt:1700000000,regionVerified:false}});
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:url.searchParams.get('kind')==='album'?[record]:[]});
  if(url.pathname==='/Bluefin/Catalog/Details/album/'+group)return jsonReply(record);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
  if(url.pathname==='/Bluefin/Catalog/Offers')return jsonReply({schemaVersion:1,identity,country:url.searchParams.get('country'),
   offers:[row('correct-edition',group),row('wrong-edition','11111111-1111-1111-1111-111111111111')],
   sources:[{source:'musicbrainz',status:'partial',scope:'linkedAccess',coverage:'partial',attributions:[]}]});
 }});
 await t.ui.openSearch();await t.ui.startSearch('Edition Fixture',{scope:'music'});
 await findElement(t.root,e=>String(e.dataset.focusKey).includes('musicBrainzReleaseGroup:'+group)).listeners.click();
 assert(findElement(t.root,e=>e.href==='https://artist-fixture.bandcamp.com/album/correct-edition'));
 assert(!findElement(t.root,e=>e.href==='https://artist-fixture.bandcamp.com/album/wrong-edition'));
 assert.equal(t.ui.state.route.offers.offers[0].identity.kind,'release');
 assert.equal(t.ui.state.route.offers.offers[0].identity.ids[0].id,release);
});

test('a long Retry-After stops all-region scheduling without an early retry',async(testContext)=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Pause Fixture'};
 const identity={kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]};
 let allRequested=false;const requested=[];
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,
   countries:['US','GB','CA','AU','DE'].map(code=>({code,name:code,services:[]})),sources:[]});
  if(url.pathname==='/Bluefin/Catalog/Offers'){
   const country=url.searchParams.get('country');
   if(!country)allRequested=true;
   else if(allRequested){
    requested.push(country);
    if(country==='US')return new Response('{}',{status:429,headers:{'Retry-After':'120'}});
   }
   return jsonReply({schemaVersion:1,identity,country,offers:[],sources:[
    {source:'tmdb-watch-page',status:'noOffers',scope:'regionalAvailability',coverage:'partial',attributions:[]}]});
  }
 }});
 testContext.after(()=>t.ui.signOut());
 await t.ui.openSearch();await t.ui.startSearch('Pause Fixture',{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 const country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 const started=Date.now();country.value='';await country.onchange();
 assert.equal(requested.filter(code=>code==='US').length,1);
 assert(requested.length<=3);
 assert(!requested.includes('AU')&&!requested.includes('DE'));
 assert(t.ui.state.route.offerProgress.retryAt>=started+119000);
 assert(t.root.textContent.includes('The source requested a longer pause.'));
 assert(t.root.textContent.includes('Retry after'));
});

test('a denied source stops scheduling remaining regions and does not report universal completion',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Denied Fixture'};
 const identity={kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]};
 let allRequested=false;const requested=[];
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,
   countries:['US','GB','CA','AU','DE'].map(code=>({code,name:code,services:[]})),sources:[]});
  if(url.pathname==='/Bluefin/Catalog/Offers'){
   const country=url.searchParams.get('country');if(!country)allRequested=true;
   if(allRequested&&country)requested.push(country);
   return jsonReply({schemaVersion:1,identity,country,offers:[],sources:[
    {source:'tmdb-watch-page',status:allRequested&&country==='US'?'denied':'noOffers',
     scope:'regionalAvailability',coverage:'partial',attributions:[]}]});
  }
 }});
 await t.ui.openSearch();await t.ui.startSearch('Denied Fixture',{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 const country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 country.value='';await country.onchange();
 assert(requested.length<=3);
 assert(!requested.includes('AU')&&!requested.includes('DE'));
 assert(t.ui.state.route.offerProgress.stopped);
 assert(t.root.textContent.includes('Remaining regions were not requested.'));
 assert(!t.root.textContent.includes('Checked 5 of 5 regions'));
});

test('failed country registries are retried and their failure remains visible',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Registry Fixture'};
 const identity={kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]};
 let countryLists=0;const lookups=[];
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers'){
   if(!url.searchParams.has('country')&&++countryLists===1)return jsonReply({schemaVersion:1,countries:[],
    sources:[{source:'tmdb',status:'unavailable',scope:'regionalAvailability',coverage:'unknown',attributions:[]}]});
   return jsonReply({schemaVersion:1,countries:[{code:'GB',name:'United Kingdom',services:[]}],sources:[]});
  }
  if(url.pathname==='/Bluefin/Catalog/Offers'){
   const country=url.searchParams.get('country');lookups.push(country);
   return jsonReply({schemaVersion:1,identity,country,offers:[],sources:[
    {source:'tmdb-watch-page',status:'noOffers',scope:'regionalAvailability',coverage:'partial',attributions:[]}]});
  }
 }});
 await t.ui.openSearch();await t.ui.startSearch('Registry Fixture',{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 assert(t.root.textContent.includes('The country registry is temporarily unavailable.'));
 const country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 country.value='';await country.onchange();
 assert.equal(countryLists,2);
 assert(lookups.includes('GB'));
 assert(t.root.textContent.includes('Checked 1 of 1 regions'));
});

test('exact offers appear before slow country metadata, including an iTunes Apple title',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Fast Offers Fixture'};
 const identity={kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]};
 const pending=[];
 const destination='https://tv.apple.com/us/movie/fixture/umc.cmc.actualfixture';
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers')return url.searchParams.has('country')?
    new Promise(resolve=>pending.push(resolve)):jsonReply({schemaVersion:1,
     countries:[{code:'US',name:'United States',services:[]}],sources:[]});
  if(url.pathname==='/Bluefin/Catalog/Offers')return jsonReply({schemaVersion:1,identity,country:'US',offers:[{
   id:'itunes-title',identity,country:'US',service:{source:'tmdb',id:'2',name:'iTunes'},
   accessType:'buy',destinations:[{kind:'title',url:destination}],
   evidence:{source:'tmdb-watch-page',observedAt:1700000000,regionVerified:true}}],
   sources:[{source:'tmdb-watch-page',status:'partial',scope:'regionalAvailability',coverage:'partial',attributions:[]}]});
 }});
 await t.ui.openSearch();await t.ui.startSearch('Fast Offers Fixture',{scope:'movies'});
 const opened=findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 try{
  await until(()=>!!findElement(t.root,e=>e.href===destination));
  assert.equal(pending.length,1);
  assert.equal(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Open on iTunes').href,destination);
 }finally{
  for(const finish of pending)finish(jsonReply({schemaVersion:1,countries:[{code:'US',name:'United States',services:[]}],sources:[]}));
  await opened;
 }
});

test('library alternate sort and watch filters reach every server range',async()=>{
 const t=setup({apiResponse:u=>u.pathname.endsWith('/Items')&&u.searchParams.has('SearchTerm')?jsonReply({Items:[{Id:'66666666666646668666666666666666',Type:'Movie',Name:'A movie'}],TotalRecordCount:120}):undefined});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch('ocean',{scope:'library',sort:'newest',played:'false',favorite:true,year:'2026'});
 await t.ui.loadMoreSearch('library');
 for(const r of t.requests.filter(r=>new URL(r.url).searchParams.has('SearchTerm'))){const q=new URL(r.url).searchParams;assert.equal(q.get('SearchOrder'),'SortBy');assert.equal(q.get('SortBy'),'PremiereDate');assert.equal(q.get('SortOrder'),'Descending');assert.equal(q.get('IsPlayed'),'false');assert.equal(q.get('IsFavorite'),'true');assert.equal(q.get('Years'),'2026');}
 await t.ui.startSearch('ocean',{scope:'library'});
 const q=new URL(t.requests.at(-1).url).searchParams;assert.equal(q.has('SortBy'),false);assert.equal(q.has('SearchOrder'),false);
});
test('home cards show series titles and series art without changing episode playback',async()=>{
 const episode={Id:'66666666666646668666666666666666',Type:'Episode',Name:'The Big Quiet',SeriesName:'The Adventures of Pete & Pete',SeriesId:'77777777777747778777777777777777',ParentIndexNumber:2,IndexNumber:4};
 const t=setup({apiResponse:u=>u.pathname.endsWith('/Resume')?jsonReply({Items:[episode]}):undefined});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);t.ui.render();
 const heading=findElement(t.root,e=>e.tagName==='H2'&&e.textContent==='The Adventures of Pete & Pete');assert(heading);
 assert.match(t.root.textContent,/S2 E4 · The Big Quiet/);
 const artwork=findElement(t.root,e=>e.dataset.artSources?.includes(episode.SeriesId));assert(artwork);assert(!artwork.dataset.artSources.includes(episode.Id));
 assert.equal(t.ui.state.featured.Id,episode.Id);
});
test('collections expose a bounded scroll region without page buttons',async()=>{
 const t=setup();await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.navigate('Movies');t.ui.render();
 assert(findElement(t.root,e=>e.className.includes('virtual-list')));assert(!t.root.textContent.includes('Next page'));assert(!t.root.textContent.includes('Previous page'));
});

test('mesh browsing serializes each sort/filter/range value for the Rust String-pair contract',async()=>{
 const requests=[],movie={Id:'66666666666646668666666666666666',Type:'Movie',Name:'Mesh movie'};
 const engine=async()=>({webMeshRequest:async(handle,method,path,serialized)=>{
  const query=JSON.parse(serialized);assert(query.every(pair=>pair.length===2&&pair.every(value=>typeof value==='string')));requests.push(new Map(query));
  return JSON.stringify({Items:[movie],TotalRecordCount:120});
 }});
 const t=setup({engine});t.ui.state.mode='mesh';t.ui.state.phase='library';t.ui.state.capabilities={librarySearch:{version:1,explicitSort:true,sortBy:['SortName','DateCreated','PremiereDate'],sortOrder:['Ascending','Descending']}};t.ui.state.session={user:'11111111111141118111111111111111',handle:'bluefin-mesh-v1:synthetic'};
 await t.ui.startSearch('ocean',{scope:'library',sort:'titleDesc',favorite:true,played:'false',year:'2026'});await t.ui.loadMoreSearch('library');
 assert.equal(requests.length,2);for(const q of requests){assert.equal(q.get('SearchOrder'),'SortBy');assert.equal(q.get('SortBy'),'SortName');assert.equal(q.get('SortOrder'),'Descending');assert.equal(q.get('IsFavorite'),'true');assert.equal(q.get('IsPlayed'),'false');assert.equal(q.get('Years'),'2026');}
 assert.equal(requests[0].get('StartIndex'),'0');assert.equal(requests[1].get('StartIndex'),'1');
});

test('an older server cannot silently claim explicit search sorting',async()=>{
 const t=setup({apiResponse:u=>u.pathname==='/Bluefin/Capabilities'?jsonReply({protocolVersion:1}):undefined});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.startSearch('ocean',{scope:'library',sort:'newest'});
 assert.equal(t.ui.state.route.filters.sort,'relevance');
 const q=new URL(t.requests.at(-1).url).searchParams;assert.equal(q.has('SortBy'),false);assert.equal(q.has('SearchOrder'),false);
 assert.match(t.root.textContent,/Other sort options need an updated server/);
});

test('connected virtual cards restore keyboard focus after redraw and closing a dialog',async()=>{
 const movies=[{Id:'66666666666646668666666666666666',Type:'Movie',Name:'First movie'},{Id:'77777777777747778777777777777777',Type:'Movie',Name:'Second movie'}];
 const t=setup({apiResponse:u=>u.pathname.endsWith('/Items')?jsonReply({Items:movies,TotalRecordCount:movies.length}):undefined}),document=t.context.document,create=document.createElement;
 const elements=()=>{const all=[];const visit=e=>{if(!e?.children)return;all.push(e);for(const child of e.children)visit(child);};visit(t.root);return all;};
 document.createElement=tag=>{
  const element=create(tag);
  Object.defineProperty(element,'isConnected',{get:()=>elements().includes(element)});
  element.focus=()=>{if(element.isConnected)document.activeElement=element;};
  return element;
 };
 document.querySelectorAll=selector=>selector==='[data-focus-key]'?elements().filter(e=>e.dataset.focusKey):[];
 document.querySelector=selector=>selector.startsWith('#')?elements().find(e=>e.id===selector.slice(1)):null;
 t.context.CSS={escape:value=>value};
 const replace=t.root.replaceChildren.bind(t.root);
 t.root.replaceChildren=(...children)=>{replace(...children);if(document.activeElement&&!elements().includes(document.activeElement))document.activeElement=null;};
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.navigate('Movies');t.ui.render();
 const card=findElement(t.root,e=>e.dataset.focusKey==='poster|'+movies[1].Id);
 assert(card,'visible virtual cards mount when the new document is attached');
 assert.equal(elements().filter(element=>element.dataset.focusKey===card.dataset.focusKey).length,1,'shelves and the virtual grid have distinct focus identities');
 assert(findElement(t.root,element=>element.className.includes('virtual-cell')&&findElement(element,child=>child===card)),'focus is on the virtual All grid rather than a repeated shelf title');
 card.focus();const key=card.dataset.focusKey;
 t.ui.render();assert.notEqual(document.activeElement,card);assert.equal(document.activeElement?.dataset.focusKey,key);
 t.ui.state.sheet='account';t.ui.render();assert.equal(document.activeElement?.id,'bluefin-dialog');
 t.ui.state.sheet=null;t.ui.render();assert.equal(document.activeElement?.dataset.focusKey,key);
});


test('missing primary art falls back to a title thumbnail without losing the authenticated cache',async()=>{
 const movie={Id:'66666666666646668666666666666666',Type:'Movie',Name:'Fallback artwork'};
 const bytes=Uint8Array.from([255,216,255,217]);
 const t=setup({apiResponse:url=>{
  if(url.pathname.endsWith('/Items'))return jsonReply({Items:[movie],TotalRecordCount:1});
  if(url.pathname==='/Items/'+movie.Id+'/Images/Primary')return new Response('',{status:404});
  if(url.pathname==='/Items/'+movie.Id+'/Images/Thumb')return new Response(bytes,{headers:{'Content-Type':'image/jpeg'}});
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.navigate('Movies');t.ui.render();
 const target=findElement(t.root,element=>element.dataset.artSources&&JSON.parse(element.dataset.artSources)[0]?.type==='Primary');
 assert(target);
 t.context.document.querySelectorAll=selector=>selector==='[data-art-key]'?[target]:[];
 t.ui.pumpArtwork();await until(()=>t.ui.state.images.has(target.dataset.artKey));
 const requests=t.requests.filter(request=>new URL(request.url).pathname.includes('/Images/'));
 assert.deepEqual(requests.map(request=>new URL(request.url).pathname),[
  '/Items/'+movie.Id+'/Images/Primary','/Items/'+movie.Id+'/Images/Thumb']);
 assert(requests.every(request=>request.options.headers.Authorization.includes('synthetic-private-bearer')));
 assert.equal(target.children[0].tagName,'IMG');
 t.ui.pumpArtwork();assert.equal(t.requests.filter(request=>new URL(request.url).pathname.includes('/Images/')).length,2);
 t.context.document.querySelectorAll=()=>[];t.ui.clearImages();await t.ui.signOut();
});

function youtubeAccount(t){
 if(!t.ui.state.session)t.ui.state.session={token:'synthetic-private-bearer',user:'11111111111141118111111111111111',name:'Listener'};
 t.ui.state.base=new URL('/',t.context.location).href;
}
async function openTestYouTube(t,...args){
 youtubeAccount(t);
 await t.ui.openYouTubePlayer(...args);
 const dialog=t.context.document.body.children.filter(e=>e.id==='bluefin-provider-player'&&!e.removed).at(-1);
 const consent=dialog&&findElement(dialog,e=>e.dataset.focusKey==='youtube-consent');
 if(consent)return consent.listeners.click();
}
function fakeYouTube(t){
 const players=[];
 t.context.YT={Player:function(frame,options){
  const player={frame,options,stops:0,destroys:0,pauses:0,
   stopVideo(){this.stops++;},destroy(){this.destroys++;},pauseVideo(){this.pauses++;}};
  players.push(player);return player;
 }};
 return players;
}
function youtubeOffer(url='https://www.youtube.com/watch?v=M7lc1UVf-VE&t=1m2s&feature=share',extra={}){
 return {id:'youtube-fixture',identity:{kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]},country:'US',
  service:{source:'tmdb',id:'youtube-fixture',name:'YouTube'},accessType:'free',rawAccessType:'free',
  destinations:[{kind:'player',url}],price:null,quality:'HD',
  evidence:{source:'tmdb-watch-page',observedAt:1700000000,regionVerified:true},...extra};
}
test('YouTube embedding accepts only an exact video on a known HTTPS YouTube host',()=>{
 const t=setup(),id='M7lc1UVf-VE';
 for(const url of [
  'https://www.youtube.com/watch?v='+id,'https://youtube.com/watch?v='+id,
  'https://m.youtube.com/watch?v='+id,
  'https://youtu.be/'+id,'https://www.youtube.com/shorts/'+id,
  'https://www.youtube.com/live/'+id,'https://www.youtube.com/embed/'+id,
 ])assert.equal(t.ui.youtubeVideoDestination(url)?.videoId,id,url);
 const source='https://youtu.be/'+id+'?t=1h2m3s&feature=share';
 assert.equal(t.ui.youtubeVideoDestination(source).url,source);
 assert.equal(t.ui.youtubeVideoDestination(source).start,3723);
 for(const url of [
  'https://music.youtube.com/watch?v='+id,'https://youtu.be/'+id+'?t=1&start=2','https://youtu.be/'+id+'?t=-1','https://youtu.be:443/'+id,
   'http://www.youtube.com/watch?v='+id,'https://youtube.com.evil.example/watch?v='+id,
  'https://www.youtube.com@evil.example/watch?v='+id,'https://evil.example@www.youtube.com/watch?v='+id,
  'https://www.youtube.com/watch?v='+id+'&v=AAAAAAAAAAA','https://www.youtube.com/watch?v=too-short',
  'https://www.youtube.com/playlist?list=PL123','https://www.youtube.com/@channel',
  'https://www.youtube.com/results?search_query=fixture','https://youtu.be/'+id+'/another',
  'https://youtu.be/'+id+'%2Fother','https://video.example/movie.mp4',
 ])assert.equal(t.ui.youtubeVideoDestination(url),null,url);
 assert.equal(t.requests.length,0);assert.equal(t.context.document.head.children.length,0);
});
test('offers keep exact external actions and load no YouTube resources before a play choice',()=>{
 const t=setup(),source='https://www.youtube.com/watch?v=M7lc1UVf-VE&feature=share';
 const row=t.ui.offerRow(youtubeOffer(source));
 assert(findElement(row,e=>e.tagName==='BUTTON'&&e.textContent.includes('Play in Bluefin')));
 assert(findElement(row,e=>e.tagName==='A'&&e.href===source));
 for(const offer of [
  youtubeOffer('https://www.netflix.com/watch/12345678?trackId=exact',{service:{source:'tmdb',id:'8',name:'Netflix'}}),
  youtubeOffer('https://www.youtube.com/playlist?list=PL123'),
  youtubeOffer(source,{accessType:'buy'}),youtubeOffer(source,{accessType:'rent'}),
  youtubeOffer(source,{accessType:'download'}),
 ]){
  const entry=t.ui.offerRow(offer);assert(!findElement(entry,e=>e.tagName==='BUTTON'));
  assert(findElement(entry,e=>e.tagName==='A'&&e.href===offer.destinations[0].url));
 }
 assert.equal(t.context.document.head.children.length,0);
 assert.equal(t.context.document.body.children.length,0);assert.equal(t.requests.length,0);
});
test('official YouTube player stays mounted through catalog renders and never uses a media lease',async()=>{
 const t=setup(),players=fakeYouTube(t),source='https://www.youtube.com/watch?v=M7lc1UVf-VE&t=62&feature=share';
 await openTestYouTube(t,source,'Public catalog video');
 try{
  assert.equal(players.length,1);
  const {frame,options}=players[0],url=new URL(frame.src);
  assert.equal(url.origin,'https://www.youtube.com');assert.equal(url.pathname,'/embed/M7lc1UVf-VE');
  assert.equal(url.searchParams.get('enablejsapi'),'1');assert.equal(url.searchParams.get('origin'),'https://bluefin.test');
  assert.equal(url.searchParams.get('controls'),'1');assert.equal(url.searchParams.get('autoplay'),'0');
  assert.equal(url.searchParams.get('playsinline'),'1');assert.equal(url.searchParams.get('start'),'62');
  assert.equal(frame.referrerPolicy,'strict-origin-when-cross-origin');assert.equal(frame.allowFullscreen,true);
  assert.equal(frame.title,'YouTube player: Public catalog video');
  const dialog=findElement(t.context.document.body,e=>e.id==='bluefin-provider-player');
  assert.equal(dialog.attributes['aria-modal'],'true');assert.equal(dialog.attributes['aria-labelledby'],'bluefin-youtube-title');
  assert.equal(dialog.attributes['aria-describedby'],'bluefin-youtube-status');
  options.events.onReady({target:players[0]});
  assert.match(dialog.textContent,/Use YouTube.*controls to play/);
  t.ui.render();t.ui.render();
  assert.equal(players.length,1);assert.equal(frame.removed,undefined);assert.equal(players[0].stops,0);
  assert(findElement(dialog,e=>e.tagName==='A'&&e.href===source));
  assert.equal(t.ui.state.player,null);assert.equal(t.video.src,'');assert.equal(t.video.playCalls,undefined);
  assert.equal(t.requests.length,1);
  t.context.document.hidden=true;t.documentEvents.visibilitychange();
  assert.equal(players[0].pauses,1);
  t.context.document.hidden=false;t.documentEvents.visibilitychange();
  assert.equal(players[0].pauses,1);
 }finally{t.ui.closeYouTubePlayer();}
 assert.equal(players[0].stops,1);assert.equal(players[0].destroys,1);
 assert.equal(players[0].frame.src,'about:blank');assert.equal(players[0].frame.removed,true);
});
test('YouTube denial and unavailable errors retire playback but keep the exact external fallback',async()=>{
 for(const code of [2,5,100,101,150,153]){
  const t=setup(),players=fakeYouTube(t),source='https://youtu.be/M7lc1UVf-VE?feature=share';
  await openTestYouTube(t,source,'Video');
  try{
   const player=players[0],dialog=findElement(t.context.document.body,e=>e.id==='bluefin-provider-player');
   player.options.events.onError({data:code,target:player});
   const status=findElement(dialog,e=>e.id==='bluefin-youtube-status'),message=status.textContent;
   assert.equal(status.attributes.role,'alert');assert.match(message,/Open (?:it|this video) on YouTube/);
   if(code===101||code===150)assert.match(message,/does not allow embedded playback/);
   if(code===100)assert.match(message,/unavailable or private/);
   if(code===153)assert.match(message,/could not verify/);
   assert.equal(player.stops,1);assert.equal(player.destroys,1);assert.equal(player.frame.removed,true);
   player.options.events.onReady({target:player});assert.equal(status.textContent,message);
   const fallback=findElement(dialog,e=>e.tagName==='A'&&e.href===source);
   assert(fallback);assert.equal(fallback.target,'_blank');assert.equal(fallback.rel,'noopener noreferrer');
   fallback.listeners.click();assert.equal(dialog.removed,true);
   assert.equal(t.video.src,'');assert.equal(t.requests.length,1);
  }finally{t.ui.closeYouTubePlayer();}
 }
});
test('closing a player while the official API loads cannot create a late iframe',async()=>{
 const t=setup(),pending=openTestYouTube(t,'https://youtu.be/M7lc1UVf-VE','Video');
 await until(()=>t.context.document.head.children.length===1);
 const script=t.context.document.head.children[0],dialog=findElement(t.context.document.body,e=>e.id==='bluefin-provider-player');
 assert.equal(script.src,'https://www.youtube.com/iframe_api');
 assert.equal(script.referrerPolicy,'strict-origin-when-cross-origin');
 t.ui.closeYouTubePlayer();assert.equal(dialog.removed,true);
 const players=fakeYouTube(t);t.context.onYouTubeIframeAPIReady();await pending;
 assert.equal(players.length,0);assert(!findElement(dialog,e=>e.tagName==='IFRAME'));
 assert.equal(t.video.src,'');assert.equal(t.requests.length,1);
});
test('YouTube script failure and player timeout leave the exact link usable',async()=>{
 const t=setup(),source='https://youtu.be/M7lc1UVf-VE?feature=share',pending=openTestYouTube(t,source,'Video');
 await until(()=>t.context.document.head.children.length===1);
 const script=t.context.document.head.children[0];script.onerror();await pending;
 let dialog=findElement(t.context.document.body,e=>e.id==='bluefin-provider-player');
 assert.match(dialog.textContent,/player could not load/);assert(findElement(dialog,e=>e.href===source));
 assert.equal(script.removed,true);t.ui.closeYouTubePlayer();
 const deadlines=new Map();let next=1;
 t.context.setTimeout=(callback,delay)=>{const id=next++;deadlines.set(id,{callback,delay});return id;};
 t.context.clearTimeout=id=>deadlines.delete(id);
 const players=fakeYouTube(t);await openTestYouTube(t,source,'Video');
 dialog=t.context.document.body.children.at(-1);
 const timeout=[...deadlines.values()].find(entry=>entry.delay===15000);assert(timeout);timeout.callback();
 assert.match(dialog.textContent,/did not become ready/);assert(findElement(dialog,e=>e.href===source));
 assert.equal(players[0].destroys,1);t.ui.closeYouTubePlayer();
});
test('navigation, Escape, account exit and page exit destroy the active YouTube player',async()=>{
 for(const exit of ['close','route','escape','signout','pagehide']){
  const t=setup(),players=fakeYouTube(t);
  await openTestYouTube(t,'https://youtu.be/M7lc1UVf-VE','Video');
  const player=players[0],dialog=t.context.document.body.children.at(-1);
  player.options.events.onReady({target:player});
  if(exit==='close')findElement(dialog,e=>e.tagName==='BUTTON').listeners.click();
  if(exit==='route'){t.ui.state.route={kind:'home'};await t.ui.loadRoute();t.ui.render();}
  if(exit==='escape'){let prevented=false;t.documentEvents.keydown({key:'Escape',preventDefault(){prevented=true;}});assert(prevented);}
  if(exit==='signout')await t.ui.signOut();
  if(exit==='pagehide')t.events.pagehide();
  assert.equal(player.stops,1,exit);assert.equal(player.destroys,1,exit);assert.equal(dialog.removed,true,exit);
  assert.equal(player.frame.src,'about:blank',exit);
  player.options.events.onReady({target:player});assert.equal(player.destroys,1,exit);
 }
});
test('file and null page origins keep the exact external offer without attempting an embed',async()=>{
 const t=setup(),source='https://youtu.be/M7lc1UVf-VE';
 for(const page of ['file:///bluefin/index.html','data:text/html,Bluefin']){
  t.context.location=new URL(page);
  const row=t.ui.offerRow(youtubeOffer(source));
  assert(!findElement(row,e=>e.tagName==='BUTTON'));assert(findElement(row,e=>e.tagName==='A'&&e.href===source));
  await t.ui.openYouTubePlayer(source,'Video');
 }
 assert.equal(t.context.document.head.children.length,0);assert.equal(t.context.document.body.children.length,0);
 t.context.location=new URL('https://bluefin.test/web/bluefin/');t.context.origin='null';
 assert(!findElement(t.ui.offerRow(youtubeOffer(source)),e=>e.tagName==='BUTTON'));
 await t.ui.openYouTubePlayer(source,'Video');
 assert.equal(t.context.document.body.children.length,0);
 assert.equal(t.requests.length,0);assert.equal(t.ui.state.player,null);
});
test('starting YouTube retires the existing library lease without using the provider URL as raw media',async()=>{
 const t=setup(),players=fakeYouTube(t);
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.play(t.item);
 const count=t.requests.filter(r=>r.options.method==='POST'&&new URL(r.url).pathname.endsWith('/leases')).length;
 assert.equal(count,1);
 await openTestYouTube(t,'https://youtu.be/M7lc1UVf-VE','Video');
 try{
  players[0].options.events.onReady({target:players[0]});
  assert.equal(t.video.src,'');assert.equal(t.ui.state.player,null);
  assert(t.requests.some(r=>r.options.method==='DELETE'&&new URL(r.url).pathname.includes('/leases/')));
  assert.equal(t.requests.filter(r=>r.options.method==='POST'&&new URL(r.url).pathname.endsWith('/leases')).length,count);
  assert(!t.requests.some(r=>r.url.includes('youtube.com')||r.url.includes('youtu.be')));
  assert(!players[0].frame.src.includes('synthetic-private-bearer'));
 }finally{t.ui.closeYouTubePlayer();await t.ui.signOut();}
});

test('YouTube offer action keeps keyboard focus inside the dialog and returns to its originating offer',async()=>{
 const record={id:{kind:'tmdbMovie',value:597},title:'Video Fixture'},offer=youtubeOffer();
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[record]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(record);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[{code:'US',name:'United States',services:[]}],sources:[]});
  if(url.pathname==='/Bluefin/Catalog/Offers')return jsonReply({schemaVersion:1,identity:offer.identity,country:'US',
   offers:[offer],sources:[{source:'tmdb-watch-page',status:'partial',scope:'regionalAvailability',coverage:'partial',attributions:[]}]});
 }});
 const document=t.context.document,create=document.createElement;
 const all=element=>element.removed?[]:[element,...element.children.flatMap(all)];
 document.createElement=tag=>{
  const element=create(tag);
  element.focus=()=>{document.activeElement=element;};
  element.contains=child=>all(element).includes(child);
  element.getClientRects=()=>element.removed?[]:[{}];
  element.querySelectorAll=()=>all(element).filter(e=>!e.disabled&&
   (['BUTTON','INPUT','SELECT','SUMMARY','IFRAME'].includes(e.tagName)||(e.tagName==='A'&&e.href)));
  return element;
 };
 document.querySelectorAll=selector=>selector==='[data-focus-key]'?all(t.root).filter(e=>e.dataset.focusKey):[];
 document.querySelector=selector=>[...all(t.root),...all(document.body)].find(e=>'#'+e.id===selector);
 t.context.CSS={escape:value=>value};
 const players=fakeYouTube(t);
 await t.ui.openSearch();await t.ui.startSearch('Video Fixture',{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 const country=findElement(t.root,e=>e.tagName==='SELECT'&&e.id==='search-offer-country');
 country.value='US';await country.onchange();
 const key='youtube-play|youtube-fixture',start=findElement(t.root,e=>e.dataset.focusKey===key);
 assert(start);youtubeAccount(t);start.focus();await start.listeners.click();
  await findElement(document.body.children.at(-1),e=>e.dataset.focusKey==='youtube-consent').listeners.click();
 try{
  assert.equal(players.length,1);players[0].options.events.onReady({target:players[0]});
  const dialog=findElement(document.body,e=>e.id==='bluefin-provider-player'),close=findElement(dialog,e=>e.tagName==='BUTTON');
  const fallback=findElement(dialog,e=>e.tagName==='A'&&e.href===offer.destinations[0].url);
  assert.equal(document.activeElement,close);
  fallback.focus();let prevented=false;
  t.documentEvents.keydown({key:'Tab',shiftKey:false,preventDefault(){prevented=true;}});
  assert(prevented);assert.equal(document.activeElement,close);
  t.documentEvents.keydown({key:'Tab',shiftKey:true,preventDefault(){}});
  assert.equal(document.activeElement,fallback);
  players[0].frame.focus();t.ui.render();assert.equal(document.activeElement,players[0].frame);
  close.listeners.click();
  assert.equal(document.activeElement.dataset.focusKey,key);
  assert.equal(players[0].destroys,1);
 }finally{t.ui.closeYouTubePlayer();}
});

test('HTTP application origins can embed the HTTPS YouTube player with their exact scheme and port',async()=>{
 const t=setup(),players=fakeYouTube(t),source='https://youtu.be/M7lc1UVf-VE';
 t.context.location=new URL('http://192.0.2.10:8096/web/bluefin/?view=public#detail');
 t.context.origin='http://192.0.2.10:8096';t.context.isSecureContext=false;
 const row=t.ui.offerRow(youtubeOffer(source));
 assert(findElement(row,e=>e.tagName==='BUTTON'&&e.textContent.includes('Play in Bluefin')));
 await openTestYouTube(t,source,'Video');
 try{
  assert.equal(players.length,1);players[0].options.events.onReady({target:players[0]});
  const url=new URL(players[0].frame.src);
  assert.equal(url.origin,'https://www.youtube.com');
  assert.equal(url.searchParams.get('origin'),'http://192.0.2.10:8096');
  assert.equal(players[0].frame.referrerPolicy,'strict-origin-when-cross-origin');
  assert(!players[0].frame.src.includes('view=public'));assert(!players[0].frame.src.includes('#detail'));
  assert.equal(t.requests.length,1);assert.equal(t.video.src,'');
 }finally{t.ui.closeYouTubePlayer();}
});


test('specialist movie detail offers Bluefin playback for an exact TMDB library identity',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Library match fixture'};
 const t=setup({language:'en',apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
  if(url.pathname.startsWith('/Users/')&&url.pathname.endsWith('/Items')&&url.searchParams.has('SearchTerm'))return jsonReply({Items:[
   {Id:'66666666666646668666666666666666',Name:movie.title,Type:'Movie',ProviderIds:{Tmdb:'597'}},
   {Id:'77777777777747778777777777777777',Name:movie.title,Type:'Movie',ProviderIds:{Tmdb:'598'}},
   {Id:'88888888888848888888888888888888',Name:movie.title,Type:'Series',ProviderIds:{Tmdb:'597'}}
  ],TotalRecordCount:3});
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch(movie.title,{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 const play=findElement(t.root,e=>e.dataset.focusKey==='film-play|66666666666646668666666666666666');
 assert(play,'An exact authorized TMDB movie copy should have Play in Bluefin');
 assert(!findElement(t.root,e=>e.dataset.focusKey==='film-play|77777777777747778777777777777777'));
 assert(!findElement(t.root,e=>e.dataset.focusKey==='film-play|88888888888848888888888888888888'));
 await play.listeners.click();
 assert.equal(t.video.paused,false);
 assert.match(t.video.src,/\/Bluefin\/Web\/v1\/media\//);
});


test('public title details find an authorized library movie outside the loaded search page',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Off-page movie fixture',imdbId:'tt0120338'};
 const copy={Id:'66666666666646668666666666666666',Name:movie.title,Type:'Movie',ProviderIds:{TMDB:'597',IMDb:'tt0120338'}};
 const t=setup({language:'en',apiResponse:(url,options)=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
  if(url.pathname.startsWith('/Users/')&&url.pathname.endsWith('/Items')){
   if(url.searchParams.has('AnyProviderIdEquals')){
    assert.deepEqual(url.searchParams.get('AnyProviderIdEquals').split(',').sort(),['Imdb.tt0120338','Tmdb.597']);
    assert.equal(url.searchParams.get('IncludeItemTypes'),'Movie');
    assert.equal(url.searchParams.get('Recursive'),'true');assert(!url.searchParams.has('SearchTerm'));
    assert.equal(url.searchParams.get('CollapseBoxSetItems'),'false');
    assert(url.searchParams.get('Fields').includes('ProviderIds'));
    assert(options.headers.Authorization||options.headers['X-Emby-Authorization']);
    return jsonReply({Items:[copy,{...copy,Id:'77777777777747778777777777777777',ProviderIds:{Tmdb:'597',Imdb:'tt9999999'}}],TotalRecordCount:2});
   }
   if(url.searchParams.has('SearchTerm'))return jsonReply({Items:Array.from({length:60},(_,index)=>({
    Id:'11111111-1111-4111-8111-'+(index+1).toString(16).padStart(12,'0'),Name:movie.title,Type:'Movie',
    ProviderIds:{Tmdb:String(1000+index)}})),TotalRecordCount:120});
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch(movie.title,{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 assert(t.requests.some(row=>new URL(row.url).searchParams.has('AnyProviderIdEquals')));
 const play=findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Play in Bluefin');assert(play);
 assert(!findElement(t.root,e=>e.dataset.focusKey==='film-play|77777777777747778777777777777777'));
 await play.listeners.click();assert.equal(t.video.paused,false);
 assert.match(t.video.src,/\/Bluefin\/Web\/v1\/media\//);
});

test('public series and music details open exact library collections and recordings in Bluefin',async()=>{
 const mbid='b168aa16-81a2-43cb-99de-54d940ab4541';
 for(const [catalogKind,refKind,scope,type,provider,value,target] of [
  ['tmdbSeries','series','tvShows','Series','Tmdb','597','collection'],
  ['musicBrainzArtist','artist','music','MusicArtist','MusicBrainzArtist',mbid,'collection'],
  ['musicBrainzReleaseGroup','album','music','MusicAlbum','MusicBrainzReleaseGroup',mbid,'collection'],
  ['musicBrainzRelease','release','music','MusicAlbum','MusicBrainzAlbum',mbid,'collection'],
  ['musicBrainzRecording','recording','music','Audio','MusicBrainzRecording',mbid,'play']]){
  const record={id:{kind:catalogKind,value:catalogKind.startsWith('tmdb')?Number(value):value},title:'Exact library '+type};
  const copy={Id:'66666666666646668666666666666666',Name:record.title,Type:type,ProviderIds:{[provider]:value}};
  const t=setup({language:'en',apiResponse:url=>{
   if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:url.searchParams.get('kind')===(refKind==='release'?'album':refKind)?[record]:[]});
   if(url.pathname==='/Bluefin/Catalog/Details/'+refKind+'/'+value)return jsonReply(record);
   if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
   if(url.pathname==='/Bluefin/Catalog/Offers')return jsonReply({schemaVersion:1,identity:{kind:refKind,ids:[]},country:null,offers:[],sources:[]});
   if(url.hostname==='api.tvmaze.com')return jsonReply([]);
   if(url.hostname==='www.wikidata.org')return jsonReply({search:[],query:{search:[]}});
   if(url.pathname.startsWith('/Users/')&&url.pathname.endsWith('/Items')){
    if(url.searchParams.has('AnyProviderIdEquals')){
     assert.equal(url.searchParams.get('AnyProviderIdEquals'),provider+'.'+value);
     assert.equal(url.searchParams.get('IncludeItemTypes'),type);
     return jsonReply({Items:[copy],TotalRecordCount:1});
    }
    return jsonReply({Items:[],TotalRecordCount:0});
   }
  }});
  await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
  await t.ui.startSearch(record.title,{scope});
  const selection=findElement(t.root,e=>e.dataset.focusKey==='public-title|'+(refKind==='series'?'series':'music')+'|'+catalogKind+':'+value);
  assert(selection,'Public result should remain inside Bluefin');await selection.listeners.click();
  const action=findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()===(target==='play'?'Play in Bluefin':'Open in Bluefin'));
  assert(action,'Exact '+type+' should offer its library action');await action.listeners.click();
  if(target==='play')assert.equal(t.video.paused,false);
  else{
   assert.equal(t.ui.state.route.kind,'collection');
   assert.equal(type==='MusicArtist'?t.ui.state.route.artist:t.ui.state.route.parent,copy.Id);
   assert.equal(t.video.paused,true);
  }
 }
});

test('a library identity lookup completing after sign-out cannot restore private title actions',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Private lookup fixture'};let finish;
 const copy={Id:'66666666666646668666666666666666',Name:movie.title,Type:'Movie',ProviderIds:{Tmdb:'597'}};
 const t=setup({language:'en',apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
  if(url.pathname.startsWith('/Users/')&&url.pathname.endsWith('/Items')){
   if(url.searchParams.has('AnyProviderIdEquals'))return new Promise(resolve=>finish=()=>resolve(jsonReply({Items:[copy],TotalRecordCount:1})));
   if(url.searchParams.has('SearchTerm'))return jsonReply({Items:[],TotalRecordCount:0});
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch(movie.title,{scope:'movies'});
 const opening=findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 const retired=assert.rejects(opening,/page or account changed|search or library view changed/);
 await until(()=>finish);await t.ui.signOut();t.ui.render();finish();await retired;
 assert.equal(t.ui.state.session,null);assert.equal(t.video.paused,true);
 assert(!t.root.textContent.includes('Play in Bluefin'));assert(!t.root.textContent.includes(copy.Name));
});


test('catalog detail identity enrichment finds an IMDb-only library copy without its TMDB id',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Enriched identity fixture'};let finish;
 const copy={Id:'66666666666646668666666666666666',Name:movie.title,Type:'Movie',ProviderIds:{Imdb:'tt0120338'}};
 const t=setup({language:'en',apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return new Promise(resolve=>finish=()=>resolve(jsonReply({...movie,imdbId:'tt0120338'})));
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
  if(url.pathname.startsWith('/Users/')&&url.pathname.endsWith('/Items')){
   const providerIds=url.searchParams.get('AnyProviderIdEquals');
   if(providerIds)return jsonReply({Items:providerIds.includes('Imdb.tt0120338')?[copy]:[],TotalRecordCount:providerIds.includes('Imdb.tt0120338')?1:0});
   if(url.searchParams.has('SearchTerm'))return jsonReply({Items:[],TotalRecordCount:0});
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch(movie.title,{scope:'movies'});
 const opening=findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 await until(()=>finish&&t.requests.some(row=>new URL(row.url).searchParams.get('AnyProviderIdEquals')==='Tmdb.597'));
 finish();await opening;
 assert(findElement(t.root,e=>e.dataset.focusKey==='film-play|66666666666646668666666666666666'));
 const lookups=t.requests.map(row=>new URL(row.url).searchParams.get('AnyProviderIdEquals')).filter(Boolean);
 assert.equal(lookups.length,2);assert(lookups[1].includes('Imdb.tt0120338'));
});


test('public library matching refuses conflicting identities and retains duplicate-equal evidence',async()=>{
 for(const [claims,allowed] of [[['tt0120338','tt9999999'],false],[['tt9999999'],false],[['tt0120338','tt0120338'],true]]){
  const show={id:44933,name:'Identity agreement fixture',externals:{imdb:'tt0120338'}};
  const copy={Id:'66666666666646668666666666666666',Name:show.name,Type:'Series',ProviderIds:{Imdb:'tt0120338'}};
  const t=setup({language:'en',apiResponse:url=>{
   if(url.hostname==='api.tvmaze.com')return jsonReply(url.pathname==='/search/shows'?[{show}]:{...show,_embedded:{cast:[]}});
   if(url.hostname==='www.wikidata.org')return jsonReply(url.searchParams.get('action')==='query'?{query:{search:[{title:'Q1'}]}}:
    {entities:{Q1:{claims:{P345:claims.map(claim)}}}});
   if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
   if(url.pathname==='/Bluefin/Catalog/Offers')return jsonReply({schemaVersion:1,
    identity:{kind:'series',ids:[{source:'imdb',id:'tt0120338'}]},country:null,offers:[],sources:[]});
   if(url.pathname.startsWith('/Users/')&&url.pathname.endsWith('/Items')&&url.searchParams.has('AnyProviderIdEquals')){
    assert.equal(url.searchParams.get('AnyProviderIdEquals'),'Imdb.tt0120338');
    return jsonReply({Items:[copy],TotalRecordCount:1});
   }
  }});
  await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
  await t.ui.startSearch(show.name,{scope:'publicTv'});
  await findElement(t.root,e=>e.dataset.focusKey==='public-title|series|44933').listeners.click();
  const lookups=t.requests.filter(row=>new URL(row.url).searchParams.has('AnyProviderIdEquals'));
  assert.equal(lookups.length,allowed?1:0);
  assert.equal(!!findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Open in Bluefin'),allowed);
 }
});

test('late conflicting detail identity removes a library action and retires its captured click',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Delayed identity conflict fixture'};
 const copy={Id:'66666666666646668666666666666666',Name:movie.title,Type:'Movie',ProviderIds:{Tmdb:'597',Imdb:'tt0120338'}};
 let finishDetails,finishLookup;
 const t=setup({language:'en',apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return new Promise(resolve=>finishDetails=()=>resolve(jsonReply({...movie,imdbId:'tt9999999'})));
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
  if(url.pathname.startsWith('/Users/')&&url.pathname.endsWith('/Items')){
   const ids=url.searchParams.get('AnyProviderIdEquals');
   if(ids==='Tmdb.597')return jsonReply({Items:[copy],TotalRecordCount:1});
   if(ids)return new Promise(resolve=>finishLookup=()=>resolve(jsonReply({Items:[copy],TotalRecordCount:1})));
   if(url.searchParams.has('SearchTerm'))return jsonReply({Items:[],TotalRecordCount:0});
  }
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch(movie.title,{scope:'movies'});
 const opening=findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 const ready=()=>findElement(t.root,e=>e.dataset.focusKey==='film-play|66666666666646668666666666666666');
 await until(()=>finishDetails&&ready());const previousButton=ready();
 finishDetails();await until(()=>finishLookup);
 assert(!ready(),'The conflicting copy must disappear while the refreshed lookup is still pending');
 await previousButton.listeners.click();
 assert.equal(t.video.playCalls||0,0);
 assert(!t.requests.some(row=>row.options.method==='POST'&&new URL(row.url).pathname==='/Bluefin/Web/v1/leases'));
 finishLookup();await opening;assert(!ready());
});


test('catalog identity validation rejects malformed values and preserves normalized IMDb IDs',async()=>{
 for(const [imdbId,valid] of [['not-an-imdb-id',false],['',false],[597,false],['TT0120338',true]]){
  const movie={id:{kind:'tmdbMovie',value:597},title:'Malformed identity fixture',imdbId};
  const t=setup({language:'en',apiResponse:url=>{
   if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
   if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
   if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
   if(url.pathname.startsWith('/Users/')&&url.pathname.endsWith('/Items'))return jsonReply({Items:[],TotalRecordCount:0});
  }});
  await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
  await t.ui.startSearch(movie.title,{scope:'movies'});
  await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
  assert.equal(t.ui.state.route.kind,'public-detail');
  const queries=t.requests.filter(row=>new URL(row.url).searchParams.has('AnyProviderIdEquals'));
  assert.equal(queries.length,valid?1:0);
  if(valid)assert(new URL(queries[0].url).searchParams.get('AnyProviderIdEquals').includes('Imdb.tt0120338'));
  assert(!findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Play in Bluefin'));
 }
});

test('invalid enriched identity clears old library pagination while retaining public details',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Invalid enrichment fixture'};let finish;
 const copy={Id:'66666666666646668666666666666666',Name:movie.title,Type:'Movie',ProviderIds:{Tmdb:'597'}};
 const t=setup({language:'en',apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return new Promise(resolve=>finish=()=>resolve(jsonReply({...movie,imdbId:'invalid'})));
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
  if(url.pathname.startsWith('/Users/')&&url.pathname.endsWith('/Items'))return jsonReply({
   Items:url.searchParams.has('AnyProviderIdEquals')?[copy]:[],TotalRecordCount:url.searchParams.has('AnyProviderIdEquals')?2:0});
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch(movie.title,{scope:'movies'});
 const opening=findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 await until(()=>finish&&findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Load more library copies'));
 finish();await opening;
 assert.equal(t.ui.state.route.kind,'public-detail');assert.equal(t.ui.state.route.libraryNext,null);
 assert.equal(t.ui.state.route.libraryLoading,false);assert.equal(t.ui.state.route.libraryMore,null);
 assert(!findElement(t.root,e=>e.tagName==='BUTTON'&&['Play in Bluefin','Load more library copies','Retry library lookup'].includes(e.textContent.trim())));
});

test('a server ignoring the exact library filter reports unsupported matching instead of absence',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Old server fixture'};
 const t=setup({language:'en',apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
  if(url.pathname.startsWith('/Users/')&&url.pathname.endsWith('/Items'))return jsonReply({Items:url.searchParams.has('AnyProviderIdEquals')?[
   {Id:'66666666666646668666666666666666',Name:movie.title,Type:'Movie',ProviderIds:{Tmdb:'598'}}]:[],TotalRecordCount:1});
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch(movie.title,{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 assert(t.root.textContent.includes('This server cannot match catalog titles to your library.'));
 assert(findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Retry library lookup'));
 assert(!findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Play in Bluefin'));
 assert.equal(t.ui.state.route.libraryNext,null);
});

test('catalog detail enrichment preserves initial identity constraints',async()=>{
 for(const [initial,detail,allowed] of [
  ['tt0120338',undefined,true],['tt0120338','TT0120338',true],
  ['tt0120338','tt9999999',false],['invalid',undefined,false],['invalid','tt0120338',false]
 ]){
  const initialValid=initial==='tt0120338';
  const movie={id:{kind:'tmdbMovie',value:597},title:'Identity constraint fixture',imdbId:initial};
  const response={id:movie.id,title:movie.title,...(detail===undefined?{}:{imdbId:detail})};
  const copy={Id:'66666666666646668666666666666666',Name:movie.title,Type:'Movie'};
  let finishDetails;
  const t=setup({language:'en',apiResponse:url=>{
   if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
   if(url.pathname==='/Bluefin/Catalog/Details/movie/597')return new Promise(resolve=>finishDetails=()=>resolve(jsonReply(response)));
   if(url.pathname==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,countries:[],sources:[]});
   if(url.pathname.startsWith('/Users/')&&url.pathname.endsWith('/Items')){
    const ids=url.searchParams.get('AnyProviderIdEquals');
    if(ids)return jsonReply({Items:[{...copy,ProviderIds:{Tmdb:'597',Imdb:ids.includes('Imdb.tt9999999')?'tt9999999':'tt0120338'}}],TotalRecordCount:1});
    if(url.searchParams.has('SearchTerm'))return jsonReply({Items:[],TotalRecordCount:0});
   }
  }});
  await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
  await t.ui.startSearch(movie.title,{scope:'movies'});
  const opening=findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
  const ready=()=>findElement(t.root,e=>e.dataset.focusKey==='film-play|66666666666646668666666666666666');
  await until(()=>finishDetails&&(!initialValid||ready()));const previous=ready();
  finishDetails();await opening;
  assert.equal(t.ui.state.route.kind,'public-detail');assert.equal(!!ready(),allowed);
  const lookups=t.requests.filter(row=>new URL(row.url).searchParams.has('AnyProviderIdEquals'));
  assert.equal(lookups.length,initialValid?1:0);
  if(initialValid)assert.equal(t.ui.state.route.item.imdbId,'tt0120338');
  if(!allowed&&previous){
   await previous.listeners.click();assert.equal(t.video.playCalls||0,0);
   assert(!t.requests.some(row=>row.options.method==='POST'&&new URL(row.url).pathname==='/Bluefin/Web/v1/leases'));
  }
 }
});
test('YouTube requires consent and a connected account before any eligibility or player request',async()=>{
 const t=setup(),players=fakeYouTube(t),source='https://youtu.be/M7lc1UVf-VE';
 await t.ui.openYouTubePlayer(source,'Video');
 let dialog=t.context.document.body.children.at(-1);
 assert.match(dialog.textContent,/Connect your Bluefin library/);
 assert(!findElement(dialog,e=>e.dataset.focusKey==='youtube-consent'));
 assert.equal(t.requests.length,0);assert.equal(players.length,0);t.ui.closeYouTubePlayer();
 youtubeAccount(t);await t.ui.openYouTubePlayer(source,'Video');
 dialog=t.context.document.body.children.at(-1);
 assert(findElement(dialog,e=>e.dataset.focusKey==='youtube-consent'));
 assert.match(dialog.textContent,/Made for Kids/);
 assert(findElement(dialog,e=>e.href==='https://www.youtube.com/t/terms'));
 assert(findElement(dialog,e=>e.href==='https://policies.google.com/privacy'));
 assert.equal(t.requests.length,0);assert.equal(players.length,0);
 t.ui.closeYouTubePlayer();
});
test('YouTube unknown, stale, mismatched and denied metadata keep external fallback without loading the SDK',async()=>{
 const now=Math.floor(Date.now()/1000),source='https://youtu.be/M7lc1UVf-VE';
 const valid={schemaVersion:1,videoId:'M7lc1UVf-VE',availability:'ready',embeddable:true,madeForKids:false,checkedAt:now,expiresAt:now+300};
 for(const change of [
  {availability:'notConfigured',madeForKids:null,embeddable:null,checkedAt:null,expiresAt:null},
  {availability:'notFound'}, {availability:'notEmbeddable',embeddable:false},
  {videoId:'AAAAAAAAAAA'}, {madeForKids:undefined}, {madeForKids:null},
  {checkedAt:now-301,expiresAt:now-1}, {checkedAt:now+60,expiresAt:now+300},
  {expiresAt:now+301}, {schemaVersion:2},
 ]){
  const t=setup({apiResponse:url=>url.pathname==='/Bluefin/YouTube/Prepare'?jsonReply({...valid,...change}):undefined});
  await openTestYouTube(t,source,'Video');
  const dialog=t.context.document.body.children.at(-1);
  assert(findElement(dialog,e=>e.href===source));
  assert.equal(t.context.document.head.children.length,0);
  assert(!findElement(dialog,e=>e.tagName==='IFRAME'));
  assert.match(dialog.textContent,/Open (?:this video|it) on YouTube/);
  assert.equal(t.requests.length,1);t.ui.closeYouTubePlayer();
 }
});
test('YouTube Made for Kids plays without Bluefin playback history or analytics',async()=>{
 const now=Math.floor(Date.now()/1000);
 const t=setup({apiResponse:url=>url.pathname==='/Bluefin/YouTube/Prepare'?jsonReply({
  schemaVersion:1,videoId:'M7lc1UVf-VE',availability:'ready',embeddable:true,madeForKids:true,checkedAt:now,expiresAt:now+300}):undefined});
 const players=fakeYouTube(t);
 await openTestYouTube(t,'https://youtu.be/M7lc1UVf-VE','Video');
 players[0].options.events.onReady();
 assert.equal(t.requests.length,1);
 const request=t.requests[0];
 assert.equal(new URL(request.url).pathname,'/Bluefin/YouTube/Prepare');
 assert.equal(request.options.method,'POST');
 assert.deepEqual(JSON.parse(request.options.body),{videoId:'M7lc1UVf-VE'});
 assert(request.options.headers.Authorization.includes('synthetic-private-bearer'));
 assert(!request.url.includes('synthetic-private-bearer'));
 assert(!players[0].frame.src.includes('synthetic-private-bearer'));
 assert.equal(players[0].options.events.onStateChange,undefined);
 assert(!players[0].frame.attributes.allow.includes('picture-in-picture'));
 t.ui.closeYouTubePlayer();
});
test('late YouTube eligibility cannot attach a player after close, account change, or another provider',async()=>{
 for(const exit of ['close','account','provider']){
  let release;
  const gate=new Promise(resolve=>release=resolve),now=Math.floor(Date.now()/1000);
  const t=setup({apiResponse:async url=>{
   if(url.pathname==='/Bluefin/YouTube/Prepare'){await gate;return jsonReply({schemaVersion:1,videoId:'M7lc1UVf-VE',
    availability:'ready',embeddable:true,madeForKids:false,checkedAt:now,expiresAt:now+300});}
  }}),players=fakeYouTube(t);
  const pending=openTestYouTube(t,'https://youtu.be/M7lc1UVf-VE','Video');
  await until(()=>t.requests.length===1);
  if(exit==='close')t.ui.closeYouTubePlayer();
  if(exit==='account'){t.ui.state.session={token:'new-fixture',user:'22222222222242228222222222222222'};t.ui.state.epoch++;t.ui.render();}
  if(exit==='provider')t.events['bluefin-external-playback']({detail:{provider:'appleMusic'}});
  release();await pending;
  assert.equal(players.length,0,exit);assert.equal(t.context.document.head.children.length,0,exit);
  t.ui.closeYouTubePlayer();
 }
});
test('another provider destroys YouTube output without resuming it automatically',async()=>{
 const t=setup(),players=fakeYouTube(t);
 await openTestYouTube(t,'https://youtu.be/M7lc1UVf-VE','Video');
 t.events['bluefin-external-playback']({detail:{provider:'appleMusic'}});
 assert.equal(players[0].destroys,1);assert.equal(players[0].frame.src,'about:blank');
 assert.equal(t.video.src,'');
});


test('first-run Home offers real public browsing and Connect without account or provider requests',()=>{
 const t=setup();
 assert.equal(t.ui.state.phase,'browse');assert.equal(t.ui.state.route.kind,'public_home');
 assert.equal(t.ui.state.session,null);assert.equal(t.requests.length,0);
 assert(findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Connect'));
 assert(findElement(t.root,e=>e.id==='bluefin-public-search'&&e.type==='search'));
 assert.match(t.root.textContent,/Search ideas/);assert.match(t.root.textContent,/Starting points for a public catalog search/);
 assert.match(t.root.textContent,/Open local music/);assert.match(t.root.textContent,/Install Bluefin/);
 assert(!/Continue Watching|Picked for You|Trending|Popular now/.test(t.root.textContent));
});
test('anonymous category navigation keeps public functions available and names live-TV prerequisites',async()=>{
 const t=setup();
 for(const title of ['Movies','TV Shows','Music','Sports']){
  await t.ui.navigate(title);t.ui.render();
  assert.equal(t.ui.state.route.kind,'public_category');assert.equal(t.ui.state.route.title,title);
  assert(findElement(t.root,e=>e.id==='bluefin-public-search'));assert.equal(t.ui.state.session,null);
 }
 await t.ui.navigate('Live TV');t.ui.render();
 assert.match(t.root.textContent,/Connect a Bluefin library to browse its live channels and program guide/);
 assert(!findElement(t.root,e=>e.id==='bluefin-public-search'));
 assert.equal(t.requests.length,0);
 await t.ui.navigate('Home');t.ui.render();assert.equal(t.ui.state.route.kind,'public_home');
});
test('the prominent Connect action opens existing trusted connection choices without signing in',async()=>{
 const t=setup();
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Connect').listeners.click();
 assert.equal(t.ui.state.phase,'connect');assert.equal(t.ui.state.session,null);assert.equal(t.requests.length,0);
 assert.match(t.root.textContent,/Connect with QR and passkey/);assert.match(t.root.textContent,/Server address/);
 assert(findElement(t.root,e=>e.tagName==='INPUT'&&e.type==='url'));
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Back to Home').listeners.click();
 assert.equal(t.ui.state.route.kind,'public_home');assert.equal(t.requests.length,0);
 await t.ui.navigate('Collections');t.ui.render();
 assert.equal(t.ui.state.phase,'connect');assert.equal(t.ui.state.session,null);assert.equal(t.requests.length,0);
});
test('a labeled Home search idea queries real public adapters without credentials and returns to Home',async()=>{
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[],nextPage:null});
  if(url.hostname==='www.wikidata.org')return jsonReply(url.searchParams.get('action')==='query'?{query:{search:[]}}:{search:[],entities:{}});
 }});
 await findElement(t.root,e=>e.getAttribute('aria-label')==='Search Movies for Arrival').listeners.click();
 assert.equal(t.ui.state.route.kind,'search');assert.equal(t.ui.state.route.query,'Arrival');
 assert.equal(t.ui.state.route.filters.scope,'movies');assert.equal(t.ui.state.session,null);
 assert(t.requests.some(r=>new URL(r.url).pathname==='/Bluefin/Catalog/Search'&&new URL(r.url).searchParams.get('query')==='Arrival'));
 assert(t.requests.every(r=>r.options.credentials==='omit'&&r.options.redirect==='error'&&!r.options.headers?.Authorization));
 assert(!t.requests.some(r=>/Users|Authenticate|Discovery|YouTube|AppleMusic/.test(new URL(r.url).pathname)));
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Back').listeners.click();
 assert.equal(t.ui.state.route.kind,'public_home');assert.equal(t.ui.state.phase,'browse');
});
test('public search from a category returns to that category and never loads private library rows',async()=>{
 const t=setup({apiResponse:url=>{
  if(url.pathname==='/Bluefin/Catalog/Search')return jsonReply({results:[],nextPage:null});
  if(url.hostname==='api.tvmaze.com')return jsonReply([]);
  if(url.hostname==='www.wikidata.org')return jsonReply({search:[],entities:{}});
 }});
 await t.ui.navigate('TV Shows');
 const input=findElement(t.root,e=>e.id==='bluefin-public-search');input.value='Blue Planet';
 const form=findElement(t.root,e=>e.tagName==='FORM'&&e.children.includes(input));
 form.onsubmit({preventDefault(){}});
 await until(()=>t.ui.state.route.kind==='search'&&!t.ui.state.route.loading);
 assert.equal(t.ui.state.route.filters.scope,'tvShows');assert.equal(t.ui.state.session,null);
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Back').listeners.click();
 assert.equal(t.ui.state.route.kind,'public_category');assert.equal(t.ui.state.route.title,'TV Shows');
 assert(!t.requests.some(r=>/\/Users\/|\/Items/.test(new URL(r.url).pathname)));
});
test('leaving a pending public search cannot replace Home with a late result',async()=>{
 let finish;
 const t=setup({apiResponse:async url=>{
  if(url.pathname==='/Bluefin/Catalog/Search'&&url.searchParams.get('kind')==='movie')return new Promise(resolve=>{finish=()=>resolve(jsonReply({results:[],nextPage:null}));});
  if(url.hostname==='www.wikidata.org')return jsonReply({search:[],entities:{}});
 }});
 const pending=t.ui.searchPublicCatalog('Arrival','movies');await until(()=>finish);
 await t.ui.navigate('Home');finish();await pending;t.ui.render();
 assert.equal(t.ui.state.route.kind,'public_home');assert.equal(t.ui.state.search,null);
 assert.equal(t.ui.state.session,null);assert.match(t.root.textContent,/Welcome to Bluefin/);
});
test('public navigation preserves the local music library and keeps its route account-free',async()=>{
 const t=setup();t.ui.openLocalMusic();
 await t.ui.addLocalFiles([new File(['ID3synthetic local bytes'],'First track.mp3',{type:'audio/mpeg'})]);
 const ids=t.ui.localItems().map(item=>item.Id);
 await t.ui.navigate('Home');t.ui.render();assert.equal(t.ui.state.route.kind,'public_home');
 assert.equal(t.ui.state.local,true);assert.deepEqual(t.ui.localItems().map(item=>item.Id),ids);
 await t.ui.navigate('Music');t.ui.render();
 assert.equal(t.ui.state.route.kind,'local_music');assert.match(t.root.textContent,/First track/);
 assert.equal(t.ui.state.session,null);assert.equal(t.requests.length,0);
});
test('Apple Music opens a full Music page through its explicit provider interface',async()=>{
 let hooks,prepares=0,renders=0,stops=0,playerFocus=0,playerScroll=0;
 const t=setup({appleMusicCreate:options=>{
  hooks=options;return {bind(){},prepare:async()=>{prepares++;},stop:async()=>{stops++;},disconnect:async()=>{},
   renderMini:()=>null,renderPanel:()=>{renders++;const panel=new Element('section');panel.className='apple-music-panel';panel.textContent='Apple Music library';
    const player=new Element('section');player.className='apple-music-player';player.focus=()=>{playerFocus++;};player.scrollIntoView=()=>{playerScroll++;};panel.append(player);return panel;}};
 }});
 await t.ui.navigate('Music');t.ui.render();
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.trim()==='Open Apple Music').listeners.click();
 assert.equal(t.ui.state.route.kind,'apple_music');assert.equal(t.ui.state.sheet,null);
 assert.equal(prepares,1);assert(renders>0);assert.equal(hooks.context().available,false);
 assert(findElement(t.root,e=>e.tagName==='MAIN'&&e.dataset.page==='apple_music'));
 assert(!findElement(t.root,e=>e.getAttribute('role')==='dialog'));
 assert.equal(t.requests.length,0);
 await t.ui.navigate('Home');await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 await t.ui.navigate('Music');t.ui.render();
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent.includes('Apple Music')).listeners.click();
 assert.equal(t.ui.state.route.kind,'apple_music');assert.equal(t.ui.state.sheet,null);assert.equal(prepares,2);
 assert.equal(hooks.context().available,true);
 await t.ui.navigate('Home');
 const stopsBefore=stops;
 t.root.querySelector=selector=>selector==='.apple-music-player'?findElement(t.root,e=>e.className==='apple-music-player'):null;
 await hooks.open();
 assert.equal(t.ui.state.route.kind,'apple_music');assert.equal(t.ui.state.sheet,null);
 assert.equal(prepares,3);assert.equal(stops,stopsBefore);
 assert.equal(playerFocus,1);assert.equal(playerScroll,1);
 assert(!findElement(t.root,e=>e.getAttribute('role')==='dialog'));
 const backCount=t.ui.state.back.length;
 await hooks.open();
 assert.equal(t.ui.state.back.length,backCount);assert.equal(stops,stopsBefore);
 assert.equal(playerFocus,2);assert.equal(playerScroll,2);
 assert.equal(t.ui.state.sheet,null);
});


test('browser chrome clearance follows enlarged text, playback, and viewport changes',async()=>{
 const layout={width:480,height:900,navHeight:88,miniHeight:60,fontSize:17};
 const t=setup({layout}),style=t.context.document.documentElement.style;
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);t.ui.render();
 assert.equal(style.getPropertyValue('--bluefin-measured-nav-height'),'88px');
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'124px');
 await t.ui.play(t.item);t.ui.render();
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'208px');
 layout.navHeight=136;layout.miniHeight=96;layout.fontSize=34;t.events.resize();
 assert.equal(style.getPropertyValue('--bluefin-measured-nav-height'),'136px');
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'292px');
 layout.width=1200;t.events.resize();
 assert.equal(style.getPropertyValue('--bluefin-measured-nav-height'),'');
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'132px');
 await t.ui.stopPlayback();t.ui.render();
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'24px');
});

test('browser virtual movie rows reserve more title space when platform text grows',async()=>{
 const layout={width:480,height:900,navHeight:88,miniHeight:60,fontSize:17};
 const movies=Array.from({length:8},(_,i)=>({Id:String(i+2).repeat(32),Type:'Movie',Name:'A long movie title '+i}));
 const t=setup({layout,apiResponse:u=>u.pathname.endsWith('/Items')?jsonReply({Items:movies,TotalRecordCount:movies.length}):undefined});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.navigate('Movies');t.ui.render();
 const before=findElement(t.root,e=>String(e.className).includes('virtual-canvas'));
 assert(before,'the actual movie route mounts its virtual grid');
 const originalHeight=parseFloat(before.style.height);
 layout.fontSize=34;t.ui.render();
 const after=findElement(t.root,e=>String(e.className).includes('virtual-canvas'));
 assert(parseFloat(after.style.height)>originalHeight,'larger platform text must receive additional row height');
});


test('browser chrome follows the visible Apple Music player and public navigation',async()=>{
 const layout={width:480,height:900,navHeight:88,miniHeight:60,appleMiniHeight:90,fontSize:17};
 let playing=false,hooks;
 const t=setup({layout,appleMusicCreate:(options,document)=>{
  hooks=options;
  return {bind(){},get hasPlayback(){return playing;},async stop(){playing=false;},
   async disconnect(){playing=false;},async destroy(){playing=false;},
   renderMini(){if(!playing)return null;const mini=document.createElement('section');mini.className='apple-music-mini';return mini;}};
 }});
 const style=t.context.document.documentElement.style;
 assert.equal(t.ui.state.session,null);
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'124px','public navigation reserves its measured height');
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 playing=true;hooks.changed();
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'238px');
 const appleMini=t.root.querySelector('.apple-music-mini');
 const hidden=t.context.document.createElement('section');hidden.className='mini-player';hidden.hidden=true;
 hidden.getBoundingClientRect=()=>({top:0,bottom:900,height:900,width:480});t.root.prepend(hidden);t.events.resize();
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'238px','a hidden first player must not determine clearance');
 layout.appleMiniHeight=140;layout.resizeElement(appleMini);
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'288px','Apple Music size changes are observed without a window resize');
 layout.navHeight=136;layout.fontSize=34;layout.resizeElement(t.root.querySelector('.tabbar'));
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'336px');
 playing=false;hooks.changed();
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'172px');
 layout.width=1200;t.events.resize();
 assert.equal(style.getPropertyValue('--bluefin-bottom-clearance'),'24px');
});

test('live guide clock updates visible elapsed time without replacing focused programmes and stops on retirement',async()=>{
 let now=Date.parse('2026-11-28T12:45:00Z');
 const channel={Id:'aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa',Type:'TvChannel',Name:'Fixture channel',ChannelNumber:'7'};
 const programmes=[
  {Id:'bbbbbbbbbbbb4bbb8bbbbbbbbbbbbbbb',Type:'LiveTvProgram',ChannelId:channel.Id,Name:'First programme',StartDate:'2026-11-28T12:00:00Z',EndDate:'2026-11-28T13:00:00Z'},
  {Id:'cccccccccccc4ccc8ccccccccccccccc',Type:'LiveTvProgram',ChannelId:channel.Id,Name:'Second programme',StartDate:'2026-11-28T13:00:00Z',EndDate:'2026-11-28T14:00:00Z'}
 ];
 const t=setup({apiResponse:u=>u.pathname==='/LiveTv/Channels'?jsonReply({Items:[channel],TotalRecordCount:1}):
  u.pathname==='/LiveTv/Programs'?jsonReply({Items:programmes,TotalRecordCount:2}):undefined});
 const document=t.context.document,create=document.createElement,intervals=new Map();let nextInterval=0;
 const descendants=root=>{const result=[];for(const child of root.children||[]){result.push(child,...descendants(child));}return result;};
 document.createElement=tag=>{
  const element=create(tag);
  Object.defineProperty(element,'isConnected',{get:()=>descendants(t.root).includes(element)});
  element.querySelectorAll=selector=>descendants(element).filter(child=>selector==='[data-guide-start]'?child.dataset.guideStart!==undefined:selector==='[data-focus-key]'?!!child.dataset.focusKey:false);
  element.focus=()=>{document.activeElement=element;};
  return element;
 };
 document.querySelectorAll=selector=>selector==='[data-focus-key]'?descendants(t.root).filter(e=>e.dataset.focusKey):[];
 t.context.CSS={escape:value=>value};
 t.context.Date=class extends Date{constructor(...args){super(...(args.length?args:[now]));}static now(){return now;}};
 t.context.setInterval=(callback,delay)=>{const id=++nextInterval;intervals.set(id,{callback,delay});return id;};
 t.context.clearInterval=id=>intervals.delete(id);
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.navigate('Live TV');t.ui.render();
 const grid=findElement(t.root,e=>e.className.includes('guide-scroll')),marker=findElement(grid,e=>e.className==='guide-current-time');
 const first=findElement(grid,e=>e.dataset.focusKey==='guide-program|'+programmes[0].Id),second=findElement(grid,e=>e.dataset.focusKey==='guide-program|'+programmes[1].Id);
 assert(first&&second&&marker);assert.match(marker.textContent,/Now /);
 assert.equal(grid.style.getPropertyValue('--guide-now-offset'),'60px');
 assert.equal(first.style.getPropertyValue('--guide-elapsed-percent'),'50%');
 assert.equal(second.style.getPropertyValue('--guide-elapsed-percent'),'0%');
 assert.equal(first.getAttribute('aria-current'),'time');first.focus();
 const timer=[...intervals.values()].find(x=>x.delay===30000);assert(timer);
 const requests=t.requests.length;
 now=Date.parse('2026-11-28T13:15:00Z');timer.callback();
 assert.equal(grid.style.getPropertyValue('--guide-now-offset'),'180px');
 assert.equal(first.style.getPropertyValue('--guide-elapsed-percent'),'100%');
 assert.equal(second.style.getPropertyValue('--guide-elapsed-percent'),'25%');
 assert.equal(second.getAttribute('aria-current'),'time');assert.equal(first.getAttribute('aria-current'),'false');
 assert.equal(document.activeElement,first);assert.equal(findElement(grid,e=>e.dataset.focusKey===first.dataset.focusKey),first);
 for(const [at,offset,fill]of [['2026-11-28T12:29:59Z','0px','0%'],['2026-11-28T15:30:01Z','720px','100%']]){
  now=Date.parse(at);timer.callback();assert.equal(marker.hidden,true);
  assert.equal(grid.style.getPropertyValue('--guide-now-offset'),offset);
  assert.equal(first.style.getPropertyValue('--guide-elapsed-percent'),fill);
 }
 assert.equal(t.requests.length,requests,'the guide clock does not fetch or change the visible time window');
 t.events.pagehide();assert.equal(intervals.size,0,'retired guide clocks cannot retain the view');
});

function qrAppearanceFixture(t,dark=false){
 const listeners=new Set(),query={matches:dark,addEventListener(kind,fn){assert.equal(kind,'change');listeners.add(fn);},removeEventListener(kind,fn){assert.equal(kind,'change');listeners.delete(fn);}};
 t.context.matchMedia=kind=>kind==='(prefers-color-scheme: dark)'?query:{matches:false};
 return {listeners,async set(value){query.matches=value;await Promise.all([...listeners].map(fn=>fn({matches:value})));}};
}
test('invitation QR switches both PNG fallback appearances without Wasm or issuing another capability',async()=>{
 const t=setup(),appearance=qrAppearanceFixture(t,true);
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 try{
  t.ui.state.sheet='connections';await t.ui.issueInvite();t.ui.render();
  await until(()=>t.ui.state.invitation.localUnavailable);
  const invite=t.ui.state.invitation,image=findElement(t.root,e=>e.tagName==='IMG'&&e.className==='qr');
  const large=findElement(t.root,e=>e.tagName==='IMG'&&e.className==='qr qr-large');
  const summary=findElement(t.root,e=>e.tagName==='SUMMARY'&&e.textContent==='Show larger QR code');
  assert(image&&large&&summary);assert.equal(image.src,'data:image/png;base64,iVBORw0KGgpE');
  t.context.document.activeElement=summary;
  await appearance.set(false);
  assert.equal(image.src,'data:image/png;base64,iVBORw0KGgo=');assert.equal(large.src,image.src);
  assert.equal(t.context.document.activeElement,summary);
  await appearance.set(true);assert.equal(image.src,'data:image/png;base64,iVBORw0KGgpE');
  assert.equal(t.ui.state.invitation,invite);assert.equal(invite.cache.size,2);
  assert(findElement(t.root,e=>e.download==='bluefin-invitation.svg').hidden);
  const requests=t.requests.filter(row=>new URL(row.url).pathname==='/Bluefin/Accounts/Mesh/Invite');
  assert.equal(requests.length,1);assert.deepEqual(JSON.parse(requests[0].options.body),{intent:'login',lifetimeSeconds:600,appearance:'dark',includeAlternatePng:true});
 }finally{await t.ui.signOut();assert.equal(appearance.listeners.size,0);}
});
test('local vector QR previews and original SVG PNG exports reuse the exact invitation across theme changes',async()=>{
 const calls=[],svg=mode=>'data:image/svg+xml;base64,'+Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"><title>'+mode+'</title></svg>').toString('base64');
 const t=setup({engine:async()=>({webQrImage(text,appearance,format){calls.push({text,appearance,format});assert.equal(format,'svg');return svg(appearance);}})});
 const appearance=qrAppearanceFixture(t),downloads=[],create=t.context.document.createElement;
 t.context.document.createElement=tag=>{const element=create(tag);if(tag==='a')element.click=()=>downloads.push({href:element.href,download:element.download});return element;};
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 try{
  t.ui.state.sheet='connections';await t.ui.issueInvite();t.ui.render();await until(()=>t.ui.state.invitation.image===svg('light'));
  const invite=t.ui.state.invitation,image=findElement(t.root,e=>e.tagName==='IMG'&&e.className==='qr');
  const large=findElement(t.root,e=>e.tagName==='IMG'&&e.className==='qr qr-large'),saveSvg=findElement(t.root,e=>e.download==='bluefin-invitation.svg');
  const summary=findElement(t.root,e=>e.dataset.focusKey==='invitation-qr-enlarge');t.context.document.activeElement=summary;
  await appearance.set(true);assert.equal(image.src,svg('dark'));assert.equal(large.src,image.src);assert.equal(saveSvg.href,image.src);
  assert.equal(t.context.document.activeElement,summary);assert.equal(saveSvg.hidden,false);
  await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Save PNG image').listeners.click();
  assert.deepEqual(downloads,[{href:'data:image/png;base64,iVBORw0KGgpE',download:'bluefin-invitation.png'}]);
  await appearance.set(false);await appearance.set(true);assert.equal(calls.length,2);assert.equal(invite.cache.size,4);
  assert(calls.every(call=>call.text===invite.webLink&&call.format==='svg'));
  assert.equal(t.requests.filter(row=>new URL(row.url).pathname==='/Bluefin/Accounts/Mesh/Invite').length,1);
  assert.equal(invite.code,'MC1-INVITATION');
 }finally{await t.ui.signOut();assert.equal(appearance.listeners.size,0);}
});
test('late local QR rendering cannot retain an image or appearance listener after page retirement',async()=>{
 let resolve,rendered=0;const t=setup({engine:()=>new Promise(done=>resolve=done)}),appearance=qrAppearanceFixture(t);
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 t.ui.state.sheet='connections';await t.ui.issueInvite();await until(()=>resolve);const invite=t.ui.state.invitation;
 t.events.pagehide();assert.equal(appearance.listeners.size,0);assert.equal(invite.cache.size,0);assert.equal(t.ui.state.invitation,null);
 resolve({webQrImage(){rendered++;return 'data:image/svg+xml;base64,PHN2Zy8+';}});
 await new Promise(setImmediate);await new Promise(setImmediate);
 assert.equal(rendered,0);assert.equal(t.ui.state.invitation,null);assert.match(t.root.textContent,/page is closed/);
});
test('browser refuses malformed alternate QR images before adopting an invitation',async()=>{
 for(const override of [{alternatePngBase64:undefined},{alternatePngBase64:'not base64'},{appearance:'dark'}]){
  const t=setup({apiResponse:url=>url.pathname==='/Bluefin/Accounts/Mesh/Invite'?jsonReply({singleUse:true,intent:'login',code:'MC1-INVITATION',webLink:'https://bluefin.test/web/bluefin/#bluefin-connect=MC1-INVITATION',appearance:'light',pngBase64:'iVBORw0KGgo=',alternatePngBase64:'iVBORw0KGgpE',handle:'a'.repeat(64),...override}):undefined});
  await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
  t.ui.state.sheet='connections';await assert.rejects(t.ui.issueInvite(),/invalid invitation|Invalid QR image/);assert.equal(t.ui.state.invitation,null);await t.ui.signOut();
 }
});

test('native QR sharing sends the original PNG bytes for the displayed invitation only',async()=>{
 const t=setup(),appearance=qrAppearanceFixture(t,true),shared=[];
 t.context.atob=value=>Buffer.from(value,'base64').toString('binary');
 t.context.navigator.canShare=value=>value.files.length===1;
 t.context.navigator.share=async value=>shared.push(value);
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 try{
  t.ui.state.sheet='connections';await t.ui.issueInvite();t.ui.render();
  await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Share QR image').listeners.click();
  assert.equal(shared.length,1);const file=shared[0].files[0];assert.equal(file.type,'image/png');assert.equal(file.name,'bluefin-invitation.png');
  assert.deepEqual(Buffer.from(await file.arrayBuffer()),Buffer.from('iVBORw0KGgpE','base64'));
  assert.equal(t.requests.filter(row=>new URL(row.url).pathname==='/Bluefin/Accounts/Mesh/Invite').length,1);
 }finally{await t.ui.signOut();assert.equal(appearance.listeners.size,0);}
});

test('mesh invitation transfers only its bounded descriptor into local vector rendering',async()=>{
 const calls=[],png='data:image/png;base64,iVBORw0KGgo=',svg='data:image/svg+xml;base64,PHN2Zy8+';
 const engine={webMeshRequest(_handle,method,path,_query,body){calls.push({method,path,body:JSON.parse(body)});return JSON.stringify({singleUse:true,intent:'login',code:'MC1-INVITATION',handle:'a'.repeat(64),pngBase64:'A'.repeat(100000),svg:'ignored server vector'});},
  webMeshInvitation(serialized,appearance){const value=JSON.parse(serialized);assert.deepEqual(Object.keys(value).sort(),['code','handle','intent','singleUse']);assert.equal(appearance,'dark');assert(serialized.length<1024);return JSON.stringify({code:value.code,handle:value.handle,webLink:'https://bluefin.test/web/bluefin/#bluefin-connect='+value.code,image:svg,expiresAtUnixMs:Date.now()+600000});},
  webQrImage(text,appearance,format){assert.equal(text,'https://bluefin.test/web/bluefin/#bluefin-connect=MC1-INVITATION');assert.equal(appearance,'dark');assert.equal(format,'png');return png;}};
 const t=setup({engine:async()=>engine}),appearance=qrAppearanceFixture(t,true),downloads=[],create=t.context.document.createElement;
 t.context.document.createElement=tag=>{const element=create(tag);if(tag==='a')element.click=()=>downloads.push({href:element.href,download:element.download});return element;};
 Object.assign(t.ui.state,{phase:'library',mode:'mesh',sheet:'connections',session:{handle:'bluefin-mesh-v1:'+'b'.repeat(64),user:'11111111111141118111111111111111'}});
 await t.ui.issueInvite();t.ui.render();assert.equal(t.ui.state.invitation.image,svg);
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Save PNG image').listeners.click();
 assert.deepEqual(downloads,[{href:png,download:'bluefin-invitation.png'}]);
 assert.equal(calls.length,1);assert.equal(calls[0].method,'POST');assert.equal(calls[0].path,'Bluefin/Accounts/Mesh/Invite');
 assert.deepEqual(calls[0].body,{intent:'login',lifetimeSeconds:600,appearance:'dark',includeAlternatePng:false,includeImages:false});
 t.events.pagehide();assert.equal(appearance.listeners.size,0);
});

test('Music keeps source browsing available when its local unified engine cannot load',async()=>{
 const t=setup({unifiedMusic:true});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);await t.ui.navigate('Music');
 await until(()=>t.root.textContent.includes('Local unified search is unavailable'));
 assert.match(t.root.textContent,/Browse sources/);assert.match(t.root.textContent,/Songs/);
 assert(!t.requests.some(row=>/MusicLibrary|MusicServices\/(?:Replace|Search|Recommend)/.test(row.url)));
});

test('an expired capsule fails Rust preflight before a device request or storage choice',async()=>{
 let begins=0,checked=[];
 const t=setup({launchCode:'MC1-EXPIRED',engine:async()=>({
  webMeshCheckInvitation(code){checked.push(code);throw Error('This connection code is invalid or expired. Ask the sender for a new invitation.');},
  webMeshBegin:async()=>{begins++;},
 })});
 await assert.rejects(t.ui.beginMesh('MC1-EXPIRED','',true),/Ask the sender for a new invitation/);t.ui.render();
 assert.deepEqual(checked,['MC1-EXPIRED']);assert.equal(begins,0);assert.equal(t.requests.length,0);
 assert.equal(t.ui.state.remember,false);assert.equal(t.ui.state.pairing,null);
 assert(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Install Bluefin'));
 assert.match(t.root.textContent,/ask the sender for a new invitation/);
});
test('an uncertain Begin hides app handoff until the saved-request owner confirms no request remains',async()=>{
 const t=setup({launchCode:'MC1-EXAMPLE',engine:async()=>({
  webMeshBegin:async()=>{throw Error('Connection interrupted');},
  webMeshResume:async()=>JSON.stringify({kind:'empty'}),
 })});
 await assert.rejects(t.ui.beginMesh('MC1-EXAMPLE','',false),/Connection interrupted/);t.ui.render();
 assert.match(t.root.textContent,/connection outcome is not confirmed/);
 assert(!findElement(t.root,e=>e.tagName==='A'&&(e.href?.startsWith('bluefin:')||e.textContent==='Install Bluefin')));
 assert(!findElement(t.root,e=>e.id==='bf-mesh-code'));
 const resume=findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Resume request in this tab');
 await resume.listeners.click();
 assert(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Install Bluefin'));
 assert.equal(t.requests.length,0);
});
test('a malformed resume response cannot reopen an uncertain invitation handoff',async()=>{
 const t=setup({launchCode:'MC1-EXAMPLE',engine:async()=>({
  webMeshBegin:async()=>{throw Error('Connection interrupted');},
  webMeshResume:async()=>JSON.stringify({kind:'unexpected'}),
 })});
 await assert.rejects(t.ui.beginMesh('MC1-EXAMPLE','',false),/Connection interrupted/);t.ui.render();
 const resume=findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Resume request in this tab');
 await resume.listeners.click();
 assert.match(t.root.textContent,/connection response is invalid/);
 assert(!findElement(t.root,e=>e.tagName==='A'&&(e.href?.startsWith('bluefin:')||e.textContent==='Install Bluefin')));
 assert.equal(t.requests.length,0);
});
function invitationClock(){
 let now=1800000000000,sequence=0;
 const pending=new Map();
 class Clock extends Date {static now(){return now;}}
 return {Clock,pending,setTimeout(task,delay){const id=++sequence;pending.set(id,{task,delay});return id;},
  clearTimeout(id){pending.delete(id);},advance(milliseconds){now+=milliseconds;},
  take(delay){const entry=[...pending].find(([,value])=>value.delay===delay);assert(entry,'expected invitation timer');pending.delete(entry[0]);return entry[1].task;}};
}
test('issuer expiry hides the QR even while a status request is unanswered and never reissues it',async()=>{
 const clock=invitationClock();let releaseStatus;
 const t=setup({clock:clock.Clock,timers:clock,apiResponse:async u=>{
  if(u.pathname.startsWith('/Bluefin/Accounts/Mesh/Invites/')){await new Promise(resolve=>releaseStatus=resolve);return jsonReply({state:'issued'});}
 }});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 t.ui.state.sheet='connections';await t.ui.issueInvite();t.ui.render();
 assert(findElement(t.root,e=>e.tagName==='IMG'&&e.alt==='One-use Bluefin device invitation'));
 const polling=clock.take(3000)();await until(()=>releaseStatus);
 clock.advance(600001);clock.take(600000)();
 assert.equal(t.ui.state.invitation,null);assert.match(t.root.textContent,/This invitation expired/);
 assert(!findElement(t.root,e=>e.tagName==='IMG'&&e.alt==='One-use Bluefin device invitation'));
 releaseStatus();await polling;
 assert.equal(t.ui.state.invitation,null);
 assert.equal(t.requests.filter(r=>new URL(r.url).pathname==='/Bluefin/Accounts/Mesh/Invite').length,1);
 await t.ui.signOut();
});
test('returning to a suspended page removes the expired invitation without a background timer',async()=>{
 const clock=invitationClock(),t=setup({clock:clock.Clock,timers:clock});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 t.ui.state.sheet='connections';await t.ui.issueInvite();t.ui.render();
 clock.advance(600001);t.documentEvents.visibilitychange();
 assert.equal(t.ui.state.invitation,null);
 assert(!findElement(t.root,e=>e.tagName==='IMG'&&e.alt==='One-use Bluefin device invitation'));
 assert.equal(t.requests.filter(r=>new URL(r.url).pathname==='/Bluefin/Accounts/Mesh/Invite').length,1);
 await t.ui.signOut();
});
test('an invitation without a valid expiry is never displayed',async()=>{
 const t=setup({apiResponse:u=>u.pathname==='/Bluefin/Accounts/Mesh/Invite'?jsonReply({
  singleUse:true,intent:'login',code:'MC1-INVITATION',webLink:'https://bluefin.test/web/bluefin/#bluefin-connect=MC1-INVITATION',
  appearance:'light',pngBase64:'iVBORw0KGgo=',alternatePngBase64:'iVBORw0KGgpE',handle:'a'.repeat(64),
 }):undefined});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 t.ui.state.sheet='connections';await assert.rejects(t.ui.issueInvite(),/no valid expiry/);
 assert.equal(t.ui.state.invitation,null);assert.equal(t.ui.state.inviteTimer,null);assert.equal(t.ui.state.inviteExpiryTimer,null);
 await t.ui.signOut();
});

test('an expiry outside the browser date range is rejected before rendering or scheduling',async()=>{
 const t=setup({apiResponse:u=>u.pathname==='/Bluefin/Accounts/Mesh/Invite'?jsonReply({
  singleUse:true,intent:'login',code:'MC1-INVITATION',webLink:'https://bluefin.test/web/bluefin/#bluefin-connect=MC1-INVITATION',
  appearance:'light',pngBase64:'iVBORw0KGgo=',alternatePngBase64:'iVBORw0KGgpE',handle:'a'.repeat(64),expiresAtUnixMs:Number.MAX_SAFE_INTEGER,
 }):undefined});
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 t.ui.state.sheet='connections';await assert.rejects(t.ui.issueInvite(),/no valid expiry/);
 t.ui.render();
 assert.equal(t.ui.state.invitation,null);assert.equal(t.ui.state.inviteTimer,null);assert.equal(t.ui.state.inviteExpiryTimer,null);
 assert(!findElement(t.root,e=>e.tagName==='IMG'&&e.alt==='One-use Bluefin device invitation'));
 await t.ui.signOut();
});

test('an empty reply with unknown fields cannot release an uncertain request owner',async()=>{
 const t=setup({launchCode:'MC1-EXAMPLE',engine:async()=>({
  webMeshBegin:async()=>{throw Error('Connection interrupted');},
  webMeshResume:async()=>JSON.stringify({kind:'empty',pending:true}),
 })});
 await assert.rejects(t.ui.beginMesh('MC1-EXAMPLE','',false),/Connection interrupted/);t.ui.render();
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Resume request in this tab').listeners.click();
 assert.match(t.root.textContent,/connection response is invalid/);
 assert(!findElement(t.root,e=>e.tagName==='A'&&(e.href?.startsWith('bluefin:')||e.textContent==='Install Bluefin')));
 assert(!findElement(t.root,e=>e.id==='bf-mesh-code'));
 assert.equal(t.requests.length,0);
});
test('closing a connection sheet fences a delayed empty reply from releasing its owner',async()=>{
 let releaseResume;
 const t=setup({launchCode:'MC1-EXAMPLE',engine:async()=>({
  webMeshBegin:async()=>{throw Error('Connection interrupted');},
  webMeshResume:()=>new Promise(resolve=>releaseResume=resolve),
 })});
 await assert.rejects(t.ui.beginMesh('MC1-EXAMPLE','',false),/Connection interrupted/);t.ui.render();
 const pending=findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Resume request in this tab').listeners.click();
 await until(()=>releaseResume);
 findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Done').listeners.click();
 releaseResume(JSON.stringify({kind:'empty'}));await pending;
 t.ui.state.sheet='invite';t.ui.render();
 assert.match(t.root.textContent,/connection outcome is not confirmed/);
 assert(!findElement(t.root,e=>e.tagName==='A'&&(e.href?.startsWith('bluefin:')||e.textContent==='Install Bluefin')));
 assert.equal(t.requests.length,0);
});
test('expiry retires every QR representation, appearance listener and timer',async()=>{
 const clock=invitationClock(),t=setup({clock:clock.Clock,timers:clock}),appearance=qrAppearanceFixture(t,true);
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 t.ui.state.sheet='connections';await t.ui.issueInvite();t.ui.render();
 await until(()=>t.ui.state.invitation.localUnavailable);
 const invite=t.ui.state.invitation;
 assert.equal(appearance.listeners.size,1);assert.equal(invite.cache.size,2);
 const deadline=findElement(t.root,e=>e.tagName==='TIME');
 assert.equal(deadline.dateTime,new Date(clock.Clock.now()+600000).toISOString());
 clock.advance(600001);t.documentEvents.visibilitychange();
 assert.equal(t.ui.state.invitation,null);assert.equal(appearance.listeners.size,0);
 assert.equal(invite.cache.size,0);assert.equal(invite.image,'');assert.equal(invite.code,'');assert.equal(invite.webLink,'');assert.equal(invite.handle,'');
 assert.equal(t.ui.state.inviteTimer,null);assert.equal(t.ui.state.inviteExpiryTimer,null);
 assert(!findElement(t.root,e=>e.tagName==='IMG'&&e.alt==='One-use Bluefin device invitation'));
 await t.ui.signOut();assert.equal(t.ui.state.inviteTimer,null);assert.equal(t.ui.state.inviteExpiryTimer,null);
});
test('local QR rendering that finishes after expiry cannot restore retired invitation data',async()=>{
 const clock=invitationClock();let resolve,rendered=0;
 const t=setup({clock:clock.Clock,timers:clock,engine:()=>new Promise(done=>resolve=done)}),appearance=qrAppearanceFixture(t);
 await t.ui.connect('https://bluefin.test');await t.ui.signIn('Listener','example-password',false);
 t.ui.state.sheet='connections';await t.ui.issueInvite();await until(()=>resolve);const invite=t.ui.state.invitation;
 clock.advance(600001);clock.take(600000)();
 resolve({webQrImage(){rendered++;return 'data:image/svg+xml;base64,PHN2Zy8+';}});
 await new Promise(setImmediate);await new Promise(setImmediate);
 assert.equal(rendered,0);assert.equal(t.ui.state.invitation,null);
 assert.equal(invite.cache.size,0);assert.equal(appearance.listeners.size,0);assert.equal(invite.code,'');
 await t.ui.signOut();assert.equal(t.ui.state.inviteTimer,null);assert.equal(t.ui.state.inviteExpiryTimer,null);
});

test('signed-in catalog search details offers and providers use the authenticated server base',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Authenticated catalog fixture'};
 const identity={kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]};
 const t=setup({apiResponse:(url,options)=>{
  const route=url.pathname.replace(/^\/instance/,'');
  if(url.hostname==='www.wikidata.org')return jsonReply({search:[],query:{search:[]},entities:{}});
  if(route==='/System/Info/Public')return jsonReply({ServerName:'Fixture instance'});
  if(route==='/Bluefin/Accounts/Options')return jsonReply({});
  if(route==='/Users/AuthenticateByName')return jsonReply({AccessToken:'synthetic-private-bearer',
   User:{Id:'11111111111141118111111111111111',Name:'Listener'}});
  if(route==='/Bluefin/Home/Recommendations')return jsonReply({recommendations:[]});
  if(route==='/Bluefin/Catalog/Search')return jsonReply({results:[movie]});
  if(route==='/Bluefin/Catalog/Details/movie/597')return jsonReply(movie);
  if(route==='/Bluefin/Catalog/Providers')return jsonReply({schemaVersion:1,
   countries:[{code:'US',name:'United States',services:[]}],sources:[]});
  if(route==='/Bluefin/Catalog/Offers')return jsonReply({schemaVersion:1,identity,country:url.searchParams.get('country'),
   offers:[],sources:[{source:'tmdb',status:'noOffers',scope:'regionalAvailability',coverage:'partial',attributions:[]}]});
 }});
 await t.ui.connect('https://bluefin.test/instance/');await t.ui.signIn('Listener','example-password',false);
 await t.ui.startSearch('Authenticated catalog fixture',{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 const catalog=t.requests.filter(row=>new URL(row.url).pathname.includes('/Bluefin/Catalog/'));
 assert.equal(catalog.length,5);
 for(const row of catalog){
  assert(new URL(row.url).pathname.startsWith('/instance/Bluefin/Catalog/'));
  assert.equal(row.options.credentials,'same-origin');assert.equal(row.options.cache,'no-store');
  assert(row.options.headers.Authorization.includes('synthetic-private-bearer'));
  assert(!row.url.includes('synthetic-private-bearer'));
 }
 assert.equal(t.ui.state.route.item.name,movie.title);
 await t.ui.catalogRequest('Bluefin/Catalog/Search',[['offset',0],['enabled',false],['groups',['US','GB']],['absent',null],['missing',undefined]],new AbortController().signal);
 const query=new URL(t.requests.at(-1).url).searchParams;
 assert.equal(query.get('offset'),'0');assert.equal(query.get('enabled'),'false');assert.equal(query.get('groups'),'US,GB');
 assert.equal(query.has('absent'),false);assert.equal(query.has('missing'),false);
 assert(t.requests.filter(row=>new URL(row.url).hostname!=='bluefin.test')
  .every(row=>row.options.credentials==='omit'&&!row.options.headers?.Authorization));
 await t.ui.signOut();
});

test('paired catalog search details offers and providers stay on the existing mesh transport',async()=>{
 const movie={id:{kind:'tmdbMovie',value:597},title:'Paired catalog fixture'};
 const identity={kind:'movie',ids:[{source:'tmdb',id:'movie/597'}]},calls=[];
 const handle='bluefin-mesh-v1:'+'c'.repeat(64);
 const engine={webMeshRequest:async(received,method,path,query)=>{
  calls.push({handle:received,method,path,query:JSON.parse(query)});
  const pairs=JSON.parse(query);assert(pairs.every(([key,value])=>typeof key==='string'&&typeof value==='string'));
  const values=new Map(pairs);let value={Items:[]};
  if(path==='Bluefin/Catalog/Search')value={results:[movie]};
  else if(path==='Bluefin/Catalog/Details/movie/597')value=movie;
  else if(path==='Bluefin/Catalog/Providers')value={schemaVersion:1,countries:[{code:'US',name:'United States',services:[]}],sources:[]};
  else if(path==='Bluefin/Catalog/Offers')value={schemaVersion:1,identity,country:values.get('country')||null,
   offers:[],sources:[{source:'tmdb',status:'noOffers',scope:'regionalAvailability',coverage:'partial',attributions:[]}]};
  else if(path==='Bluefin/Web/Discovery/Search')value={results:[]};
  return JSON.stringify(value);
 },webMeshLogout:async()=>{},webMeshStop:async()=>{}};
 const t=setup({engine:async()=>engine,apiResponse:url=>url.hostname==='www.wikidata.org'
  ?jsonReply({search:[],query:{search:[]},entities:{}}):undefined});
 t.ui.state.session={handle,user:'11111111111141118111111111111111',name:'Paired owner'};
 t.ui.state.mode='mesh';t.ui.state.base='https://paired-instance.test/';t.ui.state.phase='library';
 await t.ui.startSearch('Paired catalog fixture',{scope:'movies'});
 await findElement(t.root,e=>e.dataset.focusKey==='public-title|movie|tmdbMovie:597').listeners.click();
 const catalog=calls.filter(row=>row.path.startsWith('Bluefin/Catalog/'));
 assert.equal(catalog.length,5);assert(catalog.every(row=>row.handle===handle&&row.method==='GET'));
 assert.deepEqual([...new Set(catalog.map(row=>row.path))].sort(),
  ['Bluefin/Catalog/Details/movie/597','Bluefin/Catalog/Offers','Bluefin/Catalog/Providers','Bluefin/Catalog/Search']);
 assert(!t.requests.some(row=>new URL(row.url).pathname.includes('/Bluefin/Catalog/')));
 assert(!t.requests.some(row=>new URL(row.url).hostname==='paired-instance.test'));
 assert.equal(t.ui.state.route.item.name,movie.title);
 await t.ui.catalogRequest('Bluefin/Catalog/Search',[['offset',0],['enabled',false],['groups',['US','GB']],['absent',null],['missing',undefined]],new AbortController().signal);
 assert.deepEqual(calls.at(-1).query,[['offset','0'],['enabled','false'],['groups','US,GB']]);
 await t.ui.signOut();
});

test('paired catalog failures never retry anonymously while unpaired discovery stays public',async()=>{
 const routes=[
  ['Bluefin/Catalog/Search',[['kind','movie'],['query','fixture']]],
  ['Bluefin/Catalog/Details/movie/597',[]],
  ['Bluefin/Catalog/Offers',[['kind','movie'],['source','tmdb'],['id','movie/597'],['country','US']]],
  ['Bluefin/Catalog/Providers',[['country','US']]],
 ];
 for(const mode of ['https','mesh']){
  const calls=[],engine={webMeshRequest:async(...args)=>{calls.push(args);throw Error('The peer returned HTTP 403.');}};
  const t=setup({engine:async()=>engine,apiResponse:(_url,options)=>options.headers?.Authorization
   ?new Response('{}',{status:403,headers:{'Retry-After':'120'}}):jsonReply({results:[]})});
  t.ui.state.session={token:'synthetic-private-bearer',handle:'bluefin-mesh-v1:'+'d'.repeat(64),
   user:'11111111111141118111111111111111'};
  t.ui.state.mode=mode;
  for(const [path,query] of routes)await assert.rejects(t.ui.catalogRequest(path,query,new AbortController().signal),error=>{
   assert.match(error.message,/403|Account access was denied/);
   if(mode==='https'){assert.equal(error.status,403);assert.equal(error.retryAfterMs,120000);}
   return true;
  });
  if(mode==='mesh'){assert.equal(calls.length,4);assert.equal(t.requests.length,0);}
  else{assert.equal(t.requests.length,4);assert(t.requests.every(row=>row.options.credentials==='same-origin'&&row.options.headers.Authorization));}
  t.ui.state.session=null;t.ui.state.epoch++;t.ui.state.mode='https';
  const value=await t.ui.catalogRequest(routes[0][0],routes[0][1],new AbortController().signal);
  assert.deepEqual(Array.from(value.results),[]);
  const request=t.requests.at(-1);assert.equal(new URL(request.url).origin,'https://bluefin.test');
  assert.equal(request.options.credentials,'omit');assert.equal(request.options.headers,undefined);
 }
});

test('catalog registry cache is bound to account server and epoch and discards late account replies',async()=>{
 const identity={kind:'movie',source:'tmdb',id:'movie/597'},lateIdentity={...identity,id:'movie/598'};
 const accountA={token:'fixture-account-A',user:'11111111111141118111111111111111'};
 const accountB={token:'fixture-account-B',user:accountA.user};
 let requests=0,release,held=false;
 const t=setup({apiResponse:async(url,options)=>{
  if(!url.pathname.endsWith('/Bluefin/Catalog/Providers'))return;
  const serial=++requests,owner=options.headers.Authorization.includes('fixture-account-A')?'A':'B';
  if(url.searchParams.get('id')==='movie/598'&&owner==='A'&&!held){
   held=true;await new Promise(resolve=>release=resolve);
  }
  return jsonReply({schemaVersion:1,countries:[{code:'US',name:owner+' registry '+serial,services:[]}],sources:[]});
 }});
 const signal=new AbortController().signal;
 t.ui.state.session=accountA;
 const first=await t.ui.providerRegistry('',signal,identity);
 assert.equal(first.countries[0].name,'A registry 1');
 assert.equal(await t.ui.providerRegistry('',signal,identity),first);assert.equal(requests,1);
 t.ui.state.session=accountB;
 const second=await t.ui.providerRegistry('',signal,identity);
 assert.equal(second.countries[0].name,'B registry 2');assert.equal(requests,2);
 t.ui.state.base='https://bluefin.test/second/';
 await t.ui.providerRegistry('',signal,identity);assert.equal(requests,3);
 t.ui.state.epoch++;await t.ui.providerRegistry('',signal,identity);assert.equal(requests,4);
 t.ui.state.base='https://bluefin.test/';t.ui.state.session=accountA;
 const pending=t.ui.providerRegistry('',signal,lateIdentity);
 const retired=assert.rejects(pending,{name:'AbortError'});await until(()=>release);
 t.ui.state.session=accountB;
 const current=await t.ui.providerRegistry('',signal,lateIdentity);assert.equal(current.countries[0].name,'B registry 6');
 release();await retired;
 assert.equal(await t.ui.providerRegistry('',signal,lateIdentity),current);assert.equal(requests,6);
 t.ui.state.session=accountA;
 const fresh=await t.ui.providerRegistry('',signal,lateIdentity);
 assert.equal(fresh.countries[0].name,'A registry 7');assert.equal(requests,7);
 await t.ui.signOut();
});


test('regional retry wakes after its deadline and ignores retired route or account callbacks',async()=>{
 const t=setup(),wakes=[];let now=1700000000000;
 t.context.Date=class extends Date{static now(){return now;}};
 t.context.setTimeout=(callback,delay)=>{const timer={callback,delay};wakes.push(timer);return timer;};
 t.context.clearTimeout=timer=>{if(timer)timer.cleared=true;};
 const progress={stopped:true,completed:1,total:5,failed:1,retryAt:now+120000};
 const route={kind:'public-detail',title:'Retry fixture',item:{id:'tmdbMovie:597',
  catalogRef:{kind:'movie',value:'597'},kind:'movie',category:'movies',name:'Retry fixture',source:'TMDB'},
  offerCountry:'',offerAllExplicit:true,offerRequest:{},offerProgress:progress,
  offerCountries:[{code:'US',name:'United States'}],offers:{offers:[],sources:[]}};
 t.ui.state.phase='public-search';t.ui.state.route=route;t.ui.render();
 const retry=()=>findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Check regions again');
 assert.equal(retry().disabled,true);
 const first=wakes.at(-1);assert(first.delay>0&&first.delay<=60000);
 now=progress.retryAt+1;first.callback();assert.equal(retry().disabled,false);
 progress.retryAt=now+120000;t.ui.render();
 const formerRoute=wakes.at(-1),routeTree=t.root.children;
 t.ui.state.route={kind:'search',title:'Search'};formerRoute.callback();
 assert.equal(t.root.children,routeTree);
 t.ui.state.route=route;t.ui.render();
 const formerAccount=wakes.at(-1),accountTree=t.root.children;
 t.ui.state.session={token:'new-owner',user:'44444444444444448444444444444444'};t.ui.state.epoch++;
 formerAccount.callback();assert.equal(t.root.children,accountTree);
 t.ui.state.session=null;t.ui.render();const retiring=wakes.at(-1);
 await t.ui.signOut();assert.equal(retiring.cleared,true);
});


test('definitively expired saved pairing recovery reopens a fresh invitation without changing storage',async()=>{
 const begins=[];
 const t=setup({launchCode:'MC1-OLD',engine:async()=>({
  webMeshBegin:async(code,_name,remember)=>{begins.push({code,remember});return JSON.stringify({kind:'pairing',needsBeginRetry:true});},
  webMeshProceed:async()=>JSON.stringify({kind:'empty'}),
 })});
 await t.ui.beginMesh('MC1-OLD','',true);t.ui.render();
 assert(!findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Install Bluefin'));
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Resume connection').listeners.click();
 assert.equal(t.ui.state.pairing,null);assert.equal(t.ui.state.remember,true);
 assert(findElement(t.root,e=>e.id==='bf-mesh-code'));
 assert(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Install Bluefin'));
 assert.match(t.root.textContent,/fresh invitation from the sender/);
 await t.ui.beginMesh('MC1-NEW','',true);
 assert.deepEqual(begins,[{code:'MC1-OLD',remember:true},{code:'MC1-NEW',remember:true}]);
 assert.equal(t.requests.length,0);
});

test('restoring a definitively expired remembered pairing opens fresh controls in remembered storage',async()=>{
 const restores=[];
 const t=setup({launchCode:'MC1-NEW',engine:async()=>({
  webMeshResume:async remembered=>{restores.push(remembered);return JSON.stringify({kind:'empty'});},
 })});
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Restore a remembered device').listeners.click();
 assert.deepEqual(restores,[true]);assert.equal(t.ui.state.remember,true);
 assert.equal(t.ui.state.pairing,null);
 assert(findElement(t.root,e=>e.id==='bf-mesh-code'));
 assert(findElement(t.root,e=>e.tagName==='A'&&e.textContent==='Install Bluefin'));
 assert.equal(t.requests.length,0);
});

test('a refused expired-journal retirement preserves the request owner and recovery controls',async()=>{
 const t=setup({launchCode:'MC1-OLD',engine:async()=>({
  webMeshBegin:async()=>JSON.stringify({kind:'pairing',needsBeginRetry:true}),
  webMeshProceed:async()=>{throw Error('Connection changed in another tab or could not be saved. Resume the saved request.');},
 })});
 await t.ui.beginMesh('MC1-OLD','',false);t.ui.render();
 const owner=t.ui.state.pairing;
 await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Resume connection').listeners.click();
 assert.equal(t.ui.state.pairing,owner);
 assert.match(t.root.textContent,/Connection changed in another tab/);
 assert(findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Resume connection'));
 assert(!findElement(t.root,e=>e.id==='bf-mesh-code'));
 assert(!findElement(t.root,e=>e.tagName==='A'&&(e.href?.startsWith('bluefin:')||e.textContent==='Install Bluefin')));
 assert.equal(t.requests.length,0);
});

test('a retained Finish or approval request keeps ownership when resume does not report empty',async()=>{
 for(const awaitingApproval of [false,true]){
  let proceeds=0;
  const saved={kind:'pairing',needsBeginRetry:false,awaitingApproval};
  const t=setup({launchCode:'MC1-OLD',engine:async()=>({
   webMeshBegin:async()=>JSON.stringify(saved),
   webMeshResume:async()=>JSON.stringify(saved),
   webMeshProceed:async()=>{proceeds++;return JSON.stringify(saved);},
  })});
  await t.ui.beginMesh('MC1-OLD','',true);t.ui.render();
  await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent==='Resume request in this tab').listeners.click();
  await findElement(t.root,e=>e.tagName==='BUTTON'&&e.textContent===(awaitingApproval?'Check approval':'Verify and finish')).listeners.click();
  assert.equal(proceeds,1);assert.equal(t.ui.state.pairing.awaitingApproval,awaitingApproval);
  assert(!findElement(t.root,e=>e.id==='bf-mesh-code'));
  assert(!findElement(t.root,e=>e.tagName==='A'&&(e.href?.startsWith('bluefin:')||e.textContent==='Install Bluefin')));
  assert.equal(t.requests.length,0);
 }
});

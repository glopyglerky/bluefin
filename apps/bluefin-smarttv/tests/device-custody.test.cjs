'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm'),fs=require('node:fs'),path=require('node:path');
const {webcrypto}=require('node:crypto');
const host=fs.readFileSync(path.join(__dirname,'../../bluefin-universal/tv-device-links-platform.js'),'utf8');
function storage(){
 const buckets=new Map(),held=new Set();let opens=0;const calls=[];
 function bucket(name){if(!buckets.has(name))buckets.set(name,new Map());return buckets.get(name);}
 function database(name){const values=bucket(name);return {transaction(_store,mode){
  const copy=new Map(values),tx={error:null,aborted:false},writable=mode==='readwrite';
  let pending=0,scheduled=false;
  const finish=()=>{if(scheduled)return;scheduled=true;setImmediate(()=>{scheduled=false;if(pending||tx.aborted)return;
   if(writable){values.clear();for(const [k,v]of copy)values.set(k,v);}tx.oncomplete?.();});};
  const op=task=>{const r={};pending++;queueMicrotask(()=>{if(tx.aborted)return;try{r.result=task();r.onsuccess?.();}catch(error){r.error=error;r.onerror?.();tx.abort();}pending--;finish();});return r;};
  tx.abort=()=>{if(tx.aborted)return;tx.aborted=true;queueMicrotask(()=>tx.onabort?.());};
  tx.objectStore=()=>({get:key=>op(()=>copy.get(key)),add(value,key){return op(()=>{if(copy.has(key))throw Error('Exists');copy.set(key,value);});},
   put(value,key){return op(()=>copy.set(key,value));}});
  finish();return tx;
 },close(){}};}
 return {get values(){return bucket('bluefin-tv-device-links-v1');},bucket,calls,get opens(){return opens;},indexedDB:{open(name){opens++;const r={result:database(name)};queueMicrotask(()=>r.onsuccess?.());return r;}},
  locks:{request(name,options,fn){calls.push({name,options});if(held.has(name))return Promise.resolve().then(()=>fn(null));held.add(name);
   return Promise.resolve().then(()=>fn({name})).finally(()=>{held.delete(name);});}}};
}
function platform({store=storage(),url='file:///apps/BluefinTV1/res/wgt/index.html',kind='tizen',secure=false,base=url,crypto=webcrypto,locks=store.locks}={}){
 const app={appInfo:{id:'BluefinTV1.app',packageId:'BluefinTV1'}};
 const context=vm.createContext({URL,TextEncoder,TextDecoder,ArrayBuffer,Uint8Array,crypto,indexedDB:store.indexedDB,navigator:{locks},
  location:new URL(url),document:{baseURI:base},isSecureContext:secure,setTimeout,clearTimeout,
  ...(kind==='tizen'?{tizen:{application:{getCurrentApplication:()=>app}}}:{}),
  ...(kind==='webos'?{PalmSystem:{identifier:'org.bluefin.tv 321'},PalmServiceBridge:function(){}}:{})});
 vm.runInContext(host.replace(/\bexport /g,'')+'\nglobalThis.api={tvApplicationContext,tvDeviceContext,tvDeviceInvitationURL,openDeviceLinkVault,loadDeviceLinkVault,saveDeviceLinkVault,releaseDeviceLinkVault,readMeshPolicy};',context);
 return {api:context.api,context,store,app};
}
test('TV custody admits only the actual installed application or a trusted HTTPS origin',()=>{
 const t=platform();assert.equal(JSON.parse(t.api.tvDeviceContext()).kind,'tizen');
 assert.equal(t.api.tvDeviceInvitationURL('MC1-ABC'),'bluefin://connect/MC1-ABC');
 const lg=platform({kind:'webos',url:'file:///media/apps/usr/palm/applications/org.bluefin.tv/index.html'});
 assert.equal(JSON.parse(lg.api.tvDeviceContext()).appId,'org.bluefin.tv');
 const web=platform({url:'https://tv.example.test/bluefin/index.html',kind:'none',secure:true});
 assert.equal(web.api.tvDeviceInvitationURL('MC1-ABC'),'https://tv.example.test/bluefin/index.html#bluefin-connect=MC1-ABC');
 for(const options of [
  {url:'http://tv.example.test/index.html',secure:true},{kind:'none'},
  {url:'file://elsewhere/apps/index.html'},{base:'file:///unrelated/index.html'},
  {url:'file:///apps/BluefinTV1/res/wgt/other.html'},{url:'https://tv.example.test/index.html',secure:false},
  {url:'https://name:credential@tv.example.test/index.html',secure:true},
 ]){
  const p=platform(options);assert.throws(()=>p.api.tvDeviceContext());assert.equal(p.store.opens,0);
 }
 t.app.appInfo.id='unrelated.app';assert.throws(()=>t.api.tvDeviceContext(),/installed Bluefin/);
 lg.context.PalmSystem.identifier='org.unrelated.app 321';assert.throws(()=>lg.api.tvDeviceContext(),/installed Bluefin/);
});
test('TV ownership never falls back to an unprotected temporary identity',async()=>{
 for(const options of [{crypto:{}},{locks:undefined}]){
  const p=platform(options);if('locks'in options)p.context.navigator.locks=undefined;
  await assert.rejects(p.api.openDeviceLinkVault(true),/cannot protect/);assert.equal(p.store.opens,0);
 }
 const p=platform();await assert.rejects(p.api.openDeviceLinkVault(false),/persistent/);assert.equal(p.store.opens,0);
});
test('TV vault retains encrypted revisions and refuses a second live owner or stale compare-and-swap',async()=>{
 const shared=storage(),a=platform({store:shared}),b=platform({store:shared});
 assert.deepEqual(JSON.parse(await a.api.openDeviceLinkVault(true)),{revision:0,value:null});
 await a.api.saveDeviceLinkVault(0,'fixture journal one');
 const record=shared.values.get('record'),key=shared.values.get('key');
 assert.equal(key.extractable,false);assert.equal(key.algorithm.name,'AES-GCM');
 assert.equal(Buffer.from(record.bytes).includes(Buffer.from('fixture journal one')),false);
 await assert.rejects(b.api.openDeviceLinkVault(true),/already open/);
 assert.equal(shared.calls[1].options.ifAvailable,true);assert.equal(shared.calls[1].options.steal,undefined);
 await assert.rejects(a.api.saveDeviceLinkVault(0,'stale replacement'),/changed/);
 assert.deepEqual(JSON.parse(await a.api.loadDeviceLinkVault()),{revision:1,value:'fixture journal one'});
 a.api.releaseDeviceLinkVault();await new Promise(setImmediate);
 assert.deepEqual(JSON.parse(await b.api.openDeviceLinkVault(true)),{revision:1,value:'fixture journal one'});
 b.api.releaseDeviceLinkVault();await new Promise(setImmediate);
});
test('TV journal corruption and changed native caller fail closed without replacing the identity',async()=>{
 const p=platform();await p.api.openDeviceLinkVault(true);await p.api.saveDeviceLinkVault(0,'retained fixture');
 const record=p.store.values.get('record'),corrupt=new Uint8Array(record.bytes.slice(0));corrupt[0]^=1;record.bytes=corrupt.buffer;
 await assert.rejects(p.api.loadDeviceLinkVault());assert.equal(p.store.values.get('record'),record);
 p.app.appInfo.packageId='OtherPackage';await assert.rejects(p.api.saveDeviceLinkVault(1,'replacement'),/installed Bluefin/);
 assert.equal(p.store.values.get('record'),record);p.api.releaseDeviceLinkVault();
});
test('TV packaged relay policy refuses redirects and oversized local resources',async()=>{
 for(const kind of ['redirect','oversize','valid']){
  const p=platform();let requests=0;
  p.context.XMLHttpRequest=class{
   open(method,url){this.url=url;assert.equal(method,'GET');requests++;}
   send(body){assert.equal(body,null);queueMicrotask(()=>{
    this.status=0;this.responseURL=kind==='redirect'?'file:///other/mesh-policy.json':this.url;
    this.responseText=kind==='oversize'?'x'.repeat(8193):'{"version":1,"enabled":false,"relays":[]}';this.onload();
   });}abort(){this.onabort?.();}
  };
  if(kind==='valid')assert.equal(JSON.parse(await p.api.readMeshPolicy()).enabled,false);
  else await assert.rejects(p.api.readMeshPolicy(),/Invalid packaged/);
  assert.equal(requests,1);
 }
});

function accountPlatform(p){
 let source=fs.readFileSync(path.join(__dirname,'../../bluefin-universal/tv-account-platform.js'),'utf8');
 source=source.replace(/^import .*;$/gm,'').replace(/^export \{[^}]+\}(?: from '[^']+')?;/gm,'').replace(/\bexport /g,'');
 p.context.tvHost=p.api;
 return vm.runInContext('(function(){const tvApplicationContext=tvHost.tvApplicationContext,readMeshPolicy=tvHost.readMeshPolicy,retireOutput=()=>{};'+source+
   ';return {selectMeshStorage,loadMeshVault,saveMeshVault,loadOrCreateMeshInstallation,loadMeshApprovalOutbox,saveMeshApprovalOutbox,meshAccountRevision};})()',p.context);
}
test('TV account custody retains its installation key through signout and refuses concurrent owners',async()=>{
 const shared=storage(),a=platform({store:shared}),b=platform({store:shared}),account=accountPlatform(a),other=accountPlatform(b);
 await account.selectMeshStorage(true);assert.deepEqual(JSON.parse(await account.loadMeshVault()),{revision:0,value:null});
 assert.equal(await account.loadOrCreateMeshInstallation('fixture installation'),'fixture installation');
 await account.saveMeshVault(0,'fixture connection');await account.saveMeshVault(1,null);
 assert.equal(await account.loadOrCreateMeshInstallation('replacement candidate'),'fixture installation');
 await assert.rejects(other.selectMeshStorage(true),/already open/);
 const stored=shared.bucket('bluefin-tv-account-v1');assert.equal(stored.get('key').extractable,false);
 assert.equal(Buffer.from(stored.get('installation').bytes).includes(Buffer.from('fixture installation')),false);
 await assert.rejects(account.saveMeshVault(1,'stale account'),/changed/);
});
test('closing a standalone peer owner cannot release or invalidate the protected account owner',async()=>{
 const p=platform(),account=accountPlatform(p);
 await p.api.openDeviceLinkVault(true);await account.selectMeshStorage(true);
 await p.api.saveDeviceLinkVault(0,'peer journal');await account.saveMeshVault(0,'account journal');
 p.api.releaseDeviceLinkVault();await new Promise(setImmediate);
 assert.deepEqual(JSON.parse(await account.loadMeshVault()),{revision:1,value:'account journal'});
 assert.equal(p.store.values.get('record').revision,1);
 p.app.appInfo.id='another.app';await assert.rejects(account.saveMeshVault(1,'foreign update'),/installed Bluefin/);
});
test('TV account corruption, missing custody APIs and insecure callers never create fallback identities',async()=>{
 for(const options of [{url:'http://tv.invalid/index.html',kind:'none'},{kind:'none'},{crypto:{}}]){
  const p=platform(options),account=accountPlatform(p);await assert.rejects(account.selectMeshStorage(true));assert.equal(p.store.opens,0);
 }
 const p=platform(),account=accountPlatform(p);await account.selectMeshStorage(true);
 await account.loadOrCreateMeshInstallation('retained fixture');
 const record=p.store.bucket('bluefin-tv-account-v1').get('installation');new Uint8Array(record.bytes)[0]^=1;
 await assert.rejects(account.loadOrCreateMeshInstallation('must not replace'));
 assert.equal(p.store.bucket('bluefin-tv-account-v1').get('installation'),record);
});

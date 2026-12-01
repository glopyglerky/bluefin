'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),{webcrypto}=require('node:crypto');
const {Controller,Journal,configuration,spotifyPage,spotifyTrack}=require('../music-services.js');
const {callback}=require('../spotify-callback.js');
function deferred(){let resolve,reject;const promise=new Promise((a,b)=>{resolve=a;reject=b;});return {promise,resolve,reject};}
async function until(check){for(let i=0;i<100&&!check();i++)await Promise.resolve();assert(check(),'operation reached expected boundary');}
function storage(){const rows=new Map();return {getItem:key=>rows.has(key)?rows.get(key):null,setItem:(key,value)=>rows.set(key,value),removeItem:key=>rows.delete(key),rows};}
function locks(){let held=false;return {async request(_name,_options,run){if(held)return run(null);held=true;try{return await run({name:'fixture'});}finally{held=false;}}};}
function fixture(t,overrides={}){
 let context={key:'https:https://bluefin.test/:listener-a',epoch:1,available:true},appleGeneration=1;
 const persisted=storage(),mutations=[],received=[];
 const music={isAuthorized:true,api:{async music(path,query,options){
  if(options?.fetchOptions?.method==='POST'){
   const body=JSON.parse(options.fetchOptions.body),saved=model.journal.read().records;
   assert(saved.some(record=>record.pending),'the effect is durably fenced before the provider receives it');
   mutations.push({path,body});
   if(path==='/v1/me/library/playlists')return {data:{data:[{id:'p.fixture'}]}};
   received.push(...body.data.map(item=>item.id));return {data:{}};
  }
  if(path.endsWith('/tracks'))return {data:{data:received.map(id=>({type:'library-songs',id:'l.'+id,attributes:{playParams:{catalogId:id}}}))}};
  return {data:{data:[]}};
 }}};
 const apple={connected:true,ready:true,music,get generation(){return appleGeneration;}};
 const model=new Controller({
  origin:'https://bluefin.test',context:()=>context,crypto:webcrypto,storage:persisted,locks:locks(),changed:()=>{},apple:()=>apple,
  spotifyConfig:async()=>({spotify:{configured:true,clientId:'a'.repeat(32),redirectUri:'https://bluefin.test/web/spotify-callback.html'}}),
  fetch:async()=>new Response(JSON.stringify({items:[],next:null})),
  match:async request=>({kind:request.candidates.length===1?'matched':'unavailable',selectedId:request.candidates[0]?.id||null,candidateIds:request.candidates.map(row=>row.id),reason:'fixture'}),
  additions:async()=>({indices:[]}),
  ...overrides
 });
 model.bind();model.config={clientId:'a'.repeat(32),redirectUri:'https://bluefin.test/web/spotify-callback.html'};
 model.connected=true;model.account={id:'listener',name:'Listener'};model.tokens={accessToken:'fixture-access',refreshToken:'fixture-refresh',expiresAt:Date.now()+3600000};
 const candidate={id:'101',title:'A song',artists:['An artist'],playable:true,explicit:false};
 function preview(ids=['source-1','source-2']){
  model.preview={source:{id:'playlist1',title:'My playlist'},rows:ids.map(id=>({source:{id,title:'A song',artists:['An artist'],playable:true},candidates:[candidate],selectedId:candidate.id,kind:'matched'})),recordId:null,mode:'additions',visible:50,appleGeneration};
 }
 t.after(()=>model.destroy());
 return {model,music,apple,persisted,mutations,received,preview,setContext:value=>context=value,changeApple:()=>appleGeneration++};
}
test('Spotify configuration requires a public ID and exact same-origin HTTPS callback without extra data',()=>{
 const good={spotify:{configured:true,clientId:'a'.repeat(32),redirectUri:'https://bluefin.test/web/spotify-callback.html'}};
 assert.equal(configuration(good,'https://bluefin.test').redirectUri,good.spotify.redirectUri);
 for(const redirectUri of ['http://bluefin.test/web/spotify-callback.html','https://other.test/spotify-callback.html','https://bluefin.test/spotify-callback.html?code=x','https://u@bluefin.test/spotify-callback.html','https://bluefin.test/other.html']){
  assert.equal(configuration({spotify:{...good.spotify,redirectUri}},'https://bluefin.test'),null);
 }
 assert.equal(configuration({spotify:{configured:false}},'https://bluefin.test'),null);
});
test('native callback keeps the original registered return address and rejects ambiguous codes',()=>{
 const state='bluefin-native-'+'a'.repeat(64),url='https://bluefin.test/web/spotify-callback.html?code=example-code&state='+state;
 assert.equal(callback(url).returnURL,url);assert.equal(callback(url).native,true);
 assert.equal(callback(url+'&code=second'),null);assert.equal(callback(url+'&error=denied'),null);
 assert.equal(callback(url+'#fragment'),null);assert.equal(callback(url.replace('https:','http:')),null);
});
test('pagination never follows a provider token to another origin or another playlist',()=>{
 assert.equal(spotifyPage('https://api.spotify.com/v1/me/playlists?offset=50','/v1/me/playlists'),'https://api.spotify.com/v1/me/playlists?offset=50');
 for(const raw of ['https://evil.test/v1/me/playlists','https://api.spotify.com@evil.test/v1/me/playlists','https://api.spotify.com/v1/playlists/other/items','https://api.spotify.com/v1/me/playlists#token']){
  assert.equal(spotifyPage(raw,'/v1/me/playlists'),null);
 }
});
test('Spotify metadata preserves a repeated track and marks local/null items unavailable',()=>{
 const raw={type:'track',id:'song1',name:'A',artists:[{name:'B'}],explicit:true,duration_ms:1234,external_ids:{isrc:'US1234567890'}};
 assert.equal(spotifyTrack({item:raw}).id,'song1');assert.deepEqual(spotifyTrack({track:raw}),spotifyTrack({item:raw}));
 assert.equal(spotifyTrack({item:{...raw,is_local:true}}).playable,false);
 assert.equal(spotifyTrack({item:null},3).id,'unavailable:3');
});
test('OAuth completion does not show connected when the account is not allowlisted',async t=>{
 const f=fixture(t);f.model.connected=false;f.model.account=null;
 f.model.fetch=async url=>url.includes('/api/token')?new Response(JSON.stringify({access_token:'fixture-token',expires_in:3600,refresh_token:'fixture-refresh',scope:'playlist-read-private'})):new Response('{}',{status:403});
 await assert.rejects(f.model.finishOAuth('code',{generation:f.model.generation,verifier:'fixture'}),/not granted access/);
 assert.equal(f.model.connected,false);assert.equal(f.model.tokens,null);assert.deepEqual(f.model.rows,[]);
});
test('late OAuth tokens are discarded when the Bluefin account changes',async t=>{
 const response=deferred(),f=fixture(t);f.model.connected=false;f.model.tokens=null;
 f.model.fetch=()=>response.promise;
 const pending=f.model.finishOAuth('code',{generation:f.model.generation,verifier:'fixture'});
 f.setContext({key:'listener-b',epoch:2,available:true});f.model.bind();
 response.resolve(new Response(JSON.stringify({access_token:'old-token',expires_in:3600})));
 await assert.rejects(pending,error=>error.name==='AbortError');
 assert.equal(f.model.tokens,null);assert.equal(f.model.connected,false);
});
test('refresh preserves an existing refresh token when Spotify omits a replacement',async t=>{
 const f=fixture(t);
 f.model.fetch=async()=>new Response(JSON.stringify({access_token:'refreshed-token',expires_in:3600}));
 await f.model.refresh(f.model.generation);
 assert.equal(f.model.tokens.refreshToken,'fixture-refresh');assert.equal(f.model.tokens.accessToken,'refreshed-token');
});
test('Spotify quota errors are explicit and do not become an empty playlist',async t=>{
 const f=fixture(t);f.model.rows=[{id:'old',title:'Already loaded'}];
 f.model.fetch=async()=>new Response(JSON.stringify({error:{reason:'QUOTA_EXCEEDED'}}),{status:429,headers:{'Retry-After':'120'}});
 await assert.rejects(f.model.loadPlaylists(),error=>error.code==='quota');
 assert.equal(f.model.rows[0].id,'old');assert.equal(f.model.quotaExceeded,true);
});
test('blocked durable storage or missing Web Locks prevents any Apple library mutation',async t=>{
 const f=fixture(t);f.preview();f.model.journal.storage.setItem=()=>{throw Error('blocked');};
 await assert.rejects(f.model.copyReviewed(),/storage/);assert.equal(f.mutations.length,0);
 const g=fixture(t);g.preview();g.model.journal.locks=null;
 await assert.rejects(g.model.copyReviewed(),/coordinate/);assert.equal(g.mutations.length,0);
});
test('copy preserves repeated songs and only completes after reading the destination',async t=>{
 const f=fixture(t);f.preview(['same-source','same-source']);
 await f.model.copyReviewed();
 assert.deepEqual(f.received,['101','101']);
 const record=f.model.journal.read().records[0];
 assert.equal(record.status,'current');assert.deepEqual(record.baseline,['same-source','same-source']);assert.equal(record.pending,null);
 assert.equal(f.mutations.length,2);
 assert(!Array.from(f.persisted.rows.values()).some(value=>value.includes('fixture-access')||value.includes('fixture-refresh')));
});
test('unknown playlist creation is retained and cannot be retried as a fresh copy',async t=>{
 const f=fixture(t);f.preview();
 f.music.api.music=async()=>{throw Error('connection lost after write');};
 await assert.rejects(f.model.copyReviewed(),error=>error.code==='uncertain');
 const record=f.model.journal.read().records[0];
 assert.equal(record.pending.kind,'create');assert.equal(record.status,'uncertain');
 let calls=0;f.music.api.music=async()=>{calls++;return {data:{data:[{id:'p.unwanted'}]}};};
 await assert.rejects(f.model.copyReviewed(),/earlier copy/);assert.equal(calls,0);
});
test('an uncertain append is reconciled by observation, never blindly repeated',async t=>{
 const f=fixture(t);f.preview();
 const api=f.music.api.music;
 f.music.api.music=async(...args)=>{const result=await api(...args);if(args[0].endsWith('/tracks')&&args[2])throw Error('reply lost');return result;};
 await assert.rejects(f.model.copyReviewed(),error=>error.code==='uncertain');
 const record=f.model.journal.read().records[0];
 assert.equal(record.pending.kind,'append');assert.deepEqual(f.received,['101','101']);
 const mutations=f.mutations.length;
 await f.model.verify(record.id);
 const verified=f.model.journal.read().records[0];
 assert.equal(verified.status,'current');assert.equal(verified.pending,null);assert.equal(f.mutations.length,mutations);
 assert.deepEqual(verified.baseline,['source-1','source-2']);
});
test('an Apple account change after review prevents a destination write',async t=>{
 const f=fixture(t);f.preview();f.changeApple();
 await assert.rejects(f.model.copyReviewed(),/connection changed/);assert.equal(f.mutations.length,0);
});
test('account replacement during a create does not append to the old user library',async t=>{
 const f=fixture(t),created=deferred();f.preview();
 let calls=0;f.music.api.music=async()=>{calls++;return created.promise;};
 const pending=f.model.copyReviewed();await until(()=>calls===1);
 f.setContext({key:'listener-b',epoch:2,available:true});f.model.bind();
 created.resolve({data:{data:[{id:'p.old'}]}});
 await assert.rejects(pending);assert.equal(calls,1);assert.equal(f.model.preview,null);assert.deepEqual(f.model.records,[]);
});
test('matching strips Spotify attribution URL before the strict Rust request',async t=>{
 const f=fixture(t);let request;
 f.model.sourceTracks=async()=>[{id:'song1',title:'A',artists:['B'],playable:true,url:'https://open.spotify.com/track/song1'}];
 f.model.candidates=async()=>[{id:'101',title:'A',artists:['B'],playable:true}];
 f.model.options.match=async value=>{request=value;return {kind:'matched',selectedId:'101',candidateIds:['101'],reason:'fixture'};};
 await f.model.previewPlaylist({id:'playlist1',title:'List'});
 assert(!Object.hasOwn(request.source,'url'));assert.equal(f.model.preview.rows[0].source.url,'https://open.spotify.com/track/song1');
});
test('imported playlist copy does not require a Spotify connection',async t=>{
 const f=fixture(t);f.preview();f.model.connected=false;f.model.account=null;f.model.tokens=null;
 f.model.preview.source.provider='file';f.model.preview.mode='once';
 await f.model.copyReviewed();assert.equal(f.model.journal.read().records[0].source.provider,'file');assert.equal(f.received.length,2);
});
test('disconnect clears retained source metadata and stops checks while leaving destination songs alone',async t=>{
 const f=fixture(t);f.preview();await f.model.copyReviewed();const count=f.received.length;
 f.model.disconnect();
 assert.deepEqual(f.model.journal.read().records,[]);assert.equal(f.model.tokens,null);assert.equal(f.model.checkTimer,null);assert.equal(f.received.length,count);
});
test('a revision conflict prevents the stale writer from changing a retained fence',()=>{
 const local=storage(),journal=new Journal({storage:local,locks:locks(),key:'fixture'});
 const record={id:'operation',source:{provider:'spotify',accountId:'listener',playlistId:'list',name:'List'},mode:'once',status:'creating',sourceIds:[],writtenIds:[],baseline:[],targetCount:1,pending:{kind:'create'},destinationId:null};
 const revision=journal.save(record,0);assert.equal(revision,1);
 assert.throws(()=>journal.save({...record,pending:null},0),/another window/);
 assert.equal(journal.read().records[0].pending.kind,'create');
});

test('removed and local source songs remain unavailable without sending invalid tracks to Rust',async t=>{
 const f=fixture(t);let matched=0;
 f.model.sourceTracks=async()=>[spotifyTrack({item:null},0),{id:'song1',title:'A',artists:['B'],playable:true}];
 f.model.candidates=async()=>[{id:'101',title:'A',artists:['B'],playable:true}];
 f.model.options.match=async()=>{matched++;return {kind:'matched',selectedId:'101',candidateIds:['101'],reason:'fixture'};};
 await f.model.previewPlaylist({id:'playlist1',title:'List'});
 assert.equal(matched,1);assert.equal(f.model.preview.rows[0].kind,'unavailable');assert.equal(f.model.preview.rows[1].selectedId,'101');
});


test('missing Spotify availability remains unknown for explicit review',()=>{
 const raw={type:'track',id:'song1',name:'A',artists:[{name:'B'}]};
 assert.equal(spotifyTrack({item:raw}).playable,undefined);
 assert.equal(spotifyTrack({item:{...raw,is_playable:true}}).playable,true);
 assert.equal(spotifyTrack({item:{...raw,is_playable:false}}).playable,false);
 assert(!Object.hasOwn(JSON.parse(JSON.stringify(spotifyTrack({item:raw}))),'playable'));
});

'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),{webcrypto}=require('node:crypto');
const {Controller,personalObservation,appleObservation,applePage,sourceKey}=require('../music-library.js');
function deferred(){let resolve;const promise=new Promise(r=>resolve=r);return {promise,resolve};}
async function until(check){for(let i=0;i<100&&!check();i++)await Promise.resolve();assert(check(),'expected asynchronous boundary reached');}
function storage(){const rows=new Map();return {rows,getItem:key=>rows.get(key)||null,setItem:(key,value)=>rows.set(key,value),removeItem:key=>rows.delete(key)};}
function fixture(t,options={}){
 let context={key:'instance:server:listener-a',epoch:1,account:'listener-a',available:true};
 const records=[],calls=[],cleared=[],persisted=storage(),apple={connected:false,ready:false,generation:1,music:null};
 let revision=0,index=[];
 const engine={
  webMusicLibraryReplace(raw){const body=JSON.parse(raw);records.push(body);index=body.observations.map((item,i)=>({id:'entity:'+i,kind:item.kind,title:item.title,artists:item.artists,album:item.album,year:item.year,genres:item.genres,sources:[item.source],available:item.available}));return JSON.stringify({revision:String(++revision),total:index.length,counts:{artists:index.filter(v=>v.kind==='artist').length,albums:index.filter(v=>v.kind==='album').length,tracks:index.filter(v=>v.kind==='track').length,playlists:index.filter(v=>v.kind==='playlist').length},conflicts:[],excludedProviders:[]});},
  webMusicLibraryPage(raw){const body=JSON.parse(raw);calls.push({op:'Page',body});const rows=body.kind?index.filter(row=>row.kind===body.kind):index;return JSON.stringify({items:rows.slice(body.offset,body.offset+body.limit),total:rows.length,hasMore:body.offset+body.limit<rows.length});},
  webMusicLibrarySearch(raw){const body=JSON.parse(raw);calls.push({op:'Search',body});const rows=index.filter(row=>row.title.toLowerCase().includes(body.query.toLowerCase()));return JSON.stringify({items:rows.slice(body.offset,body.offset+body.limit),total:rows.length,hasMore:body.offset+body.limit<rows.length,needsInterpretation:false,interpreted:false});},
  webMusicLibraryRecommend(raw){const body=JSON.parse(raw);calls.push({op:'Recommend',body});return JSON.stringify({items:index.slice(0,1),reasons:index.slice(0,1).map(row=>({id:row.id,reason:'From your selected music'}))});},
  webMusicLibraryClear(raw){cleared.push(JSON.parse(raw));index=[];return '{}';}
 };
 const requests=[],model=new Controller({context:()=>context,engine:async()=>engine,crypto:webcrypto,storage:persisted,apple:()=>apple,changed:()=>{},
  personal:async request=>{requests.push(request);return {Items:request.kind==='track'?[{Id:'song1',Type:'Audio',Name:'First Song',Artists:['Artist'],Genres:['Jazz']}]:[],TotalRecordCount:request.kind==='track'?1:0};},
  openSource:async()=>{},...options});
 model.bind();t.after(()=>model.destroy());
 return {model,engine,records,calls,cleared,persisted,requests,apple,setContext:next=>context=next};
}
test('personal source identities are exact, typed and never inferred from artist names or Spotify IDs',()=>{
 const id='11111111-1111-4111-8111-111111111111';
 const row=personalObservation({Id:'recording1',Type:'Audio',Name:'Song',Artists:['Singer'],ProviderIds:{MusicBrainzRecording:id,MusicBrainzArtist:id,Spotify:'forbidden',AppleMusic:'12345'}},'listener');
 assert.equal(row.source.id,'Audio:recording1');
 assert.deepEqual(row.identities,[{namespace:'musicbrainzRecording',id},{namespace:'appleMusicCatalog',id:'12345'}]);
 assert(!JSON.stringify(row).includes('Spotify'));assert(!row.identities.some(item=>item.namespace==='musicbrainzArtist'));
 const artist=personalObservation({Id:'artist1',Type:'MusicArtist',Name:'Singer',Artists:['Singer']},'listener');
 assert.deepEqual(artist.identities,[]);assert.deepEqual(artist.artists,[]);
 assert.equal(personalObservation({Id:'p',Type:'Playlist',Name:'Videos',MediaType:'Video'},'listener'),null);
});
test('Apple library IDs and official catalog relationships stay distinct',()=>{
 const row=appleObservation({id:'i.abc',type:'library-songs',attributes:{name:'Song',artistName:'Artist',playParams:{id:'i.abc',kind:'song',isLibrary:true}},relationships:{catalog:{data:[{id:'123',type:'songs',attributes:{isrc:'USAAA2600001',genreNames:['Jazz']}}]}}},'apple-account');
 assert.equal(row.source.id,'library-songs:i.abc');assert.deepEqual(row.identities,[{namespace:'appleMusicCatalog',id:'123'}]);assert.equal(row.isrc,'USAAA2600001');
 assert.equal(appleObservation({id:'123',type:'songs',attributes:{name:'Catalog song'}},'account'),null);
 assert.equal(appleObservation({id:'123',type:'spotify',attributes:{name:'Forbidden'}},'account'),null);
});
test('Apple paging is pinned to its library resource without external credentials',()=>{
 assert.equal(applePage('/v1/me/library/songs?offset=100','track'),'/v1/me/library/songs?offset=100');
 for(const raw of ['https://evil.test/v1/me/library/songs','//evil.test/v1/me/library/songs','/v1/me/library/albums?offset=100','/v1/me/library/songs#code','/v1/catalog/us/search'])assert.equal(applePage(raw,'track'),null);
});
test('unavailable Wasm does not send library metadata to any fallback or start provider reads',async t=>{
 const f=fixture(t,{engine:async()=>{throw Error('blocked');}});
 await f.model.prepare();assert.match(f.model.unavailable,/Local unified search is unavailable/);assert.equal(f.requests.length,0);assert.equal(f.records.length,0);assert.equal(f.model.revision,null);
});
test('search uses the existing local Rust index without new source requests or invented AI intent',async t=>{
 const f=fixture(t);await f.model.prepare();const count=f.requests.length;
 f.model.search('First');assert.equal(f.model.items.length,1);assert.equal(f.requests.length,count);
 const request=f.calls.findLast(row=>row.op==='Search').body;
 assert.equal(request.query,'First');assert(!Object.hasOwn(request,'intent'));assert.equal(request.revision,f.model.revision);
 assert.equal(f.persisted.rows.size,0);
});
test('source pagination remains incomplete until every observed page is read',async t=>{
 const f=fixture(t,{personal:async({kind,offset})=>kind==='track'?{Items:Array.from({length:offset?1:100},(_,i)=>({Id:'song'+(offset+i),Type:'Audio',Name:'Song '+(offset+i),Artists:['Artist']})),TotalRecordCount:101}:{Items:[],TotalRecordCount:0}});
 await f.model.prepare();assert.equal(f.model.summary.total,100);assert.equal(f.model.incomplete,true);
 await f.model.loadMore();assert.equal(f.model.summary.total,101);assert.equal(f.model.incomplete,false);assert.equal(f.records.length,2);
 assert.equal(f.model.items.length,100);assert.equal(f.model.hasMore,true);f.model.moreResults();assert.equal(f.model.items.length,1);assert.equal(f.model.offset,100);f.model.previousResults();assert.equal(f.model.items.length,100);
});
test('partial source errors are shown instead of claiming an empty complete library',async t=>{
 const f=fixture(t,{personal:async({kind})=>{if(kind==='album')throw Error('access denied');return {Items:[],TotalRecordCount:0};}});
 await f.model.prepare();assert.equal(f.model.summary.total,0);assert.equal(f.model.incomplete,true);assert.match(f.model.sourceErrors.join(' '),/albums could not refresh/);
});
test('a malformed total or early empty page stays an explicit incomplete source',async t=>{
 const f=fixture(t,{personal:async()=>({Items:[],TotalRecordCount:10})});
 await f.model.prepare();assert.equal(f.model.sourceErrors.length,4);assert.equal(f.model.incomplete,true);
});
test('a late provider page cannot enter the new Bluefin account context',async t=>{
 const reply=deferred();let requested=false;
 const f=fixture(t,{personal:async({kind})=>{if(kind==='track'){requested=true;return reply.promise;}return {Items:[],TotalRecordCount:0};}});
 const work=f.model.prepare();await until(()=>requested);
 f.setContext({key:'instance:server:listener-b',epoch:2,account:'listener-b',available:true});f.model.bind();
 reply.resolve({Items:[{Id:'old',Type:'Audio',Name:'Private old song',Artists:['Old artist']}],TotalRecordCount:1});
 await assert.rejects(work,error=>error.name==='AbortError');assert.equal(f.model.observations.size,0);assert.equal(f.model.items.length,0);assert.equal(f.model.revision,null);
 assert(f.cleared.some(row=>row.context==='instance:server:listener-a'));
});
test('a new session epoch retires the same stable account cache',async t=>{
 const f=fixture(t);await f.model.prepare();
 f.setContext({key:'instance:server:listener-a',epoch:2,account:'listener-a',available:true});f.model.bind();
 assert.equal(f.model.revision,null);assert.equal(f.model.resources.size,0);assert.equal(f.model.query,'');
});
test('Apple disconnection clears its metadata and rejects an outstanding library page',async t=>{
 const reply=deferred();let requested=false;
 const f=fixture(t);f.apple.connected=f.apple.ready=true;f.apple.music={isAuthorized:true,api:{music:async path=>{if(path.endsWith('/songs')){requested=true;return reply.promise;}return {data:{data:[]}};}}};
 f.model.bind();const work=f.model.prepare();await until(()=>requested);
 f.apple.connected=false;f.apple.music.isAuthorized=false;f.apple.generation++;f.model.bind();
 reply.resolve({data:{data:[{id:'i.old',type:'library-songs',attributes:{name:'Old Apple song',artistName:'Artist',playParams:{id:'i.old'}}}]}});
 await assert.rejects(work,error=>error.name==='AbortError');assert.equal(f.model.resources.size,0);assert.equal(f.model.appleAccount,null);assert.equal(f.model.revision,null);
});
test('recommendation history is opt-in, contains choices only, and is deleted on disabling',async t=>{
 const f=fixture(t);await f.model.prepare();const entity=f.model.items[0];
 f.model.remember(entity);assert.equal(f.persisted.rows.size,0);assert.equal(f.model.signals.size,0);
 f.model.setHistory(true);f.model.remember(entity);f.model.remember(entity,true);
 const saved=JSON.parse(f.persisted.getItem(f.model.historyKey));assert.equal(saved.entries[0].selectedCount,1);assert.equal(saved.entries[0].liked,true);
 assert(!JSON.stringify(saved).includes('First Song'));assert(!JSON.stringify(saved).includes('Artist'));
 assert(f.calls.some(row=>row.op==='Recommend'&&row.body.signals.length===1));
 f.model.setHistory(false);assert.equal(f.persisted.getItem(f.model.historyKey),null);assert.equal(f.model.signals.size,0);assert.equal(f.model.recommended.length,0);
});
test('source opening uses the reviewed entity source and refuses stale source records',async t=>{
 const opened=[],f=fixture(t,{openSource:async(...args)=>opened.push(args)});await f.model.prepare();const entity=f.model.items[0],source=entity.sources[0];
 await f.model.open(entity,source);assert.equal(opened.length,1);assert.equal(opened[0][0].provider,'personalLibrary');assert.equal(opened[0][1].Id,'song1');
 f.model.resources.delete(sourceKey(source));await assert.rejects(f.model.open(entity,source),/Refresh this source/);assert.equal(opened.length,1);
});

test('selected local files enter the same index without invented artist or cross-service identity',async t=>{
 let local={catalogId:'device-library',items:[{id:'local:one',title:'My recording',durationSeconds:60}]};
 const f=fixture(t,{local:()=>local,personal:async()=>({Items:[],TotalRecordCount:0})});
 await f.model.prepare();const item=f.records.at(-1).observations[0];
 assert.equal(item.source.provider,'fileImport');assert.deepEqual(item.artists,[]);assert.deepEqual(item.identities,[]);assert.equal(item.durationMs,60000);
 local={catalogId:'device-library',items:[]};f.model.bind();assert.equal(f.model.revision,null);assert.equal(f.model.resources.size,0);
});

test('identity-bearing text is never truncated into a false duplicate',()=>{
 const row={Id:'one',Type:'Audio',Name:'A'.repeat(500),Artists:['B'.repeat(500)]};
 const value=personalObservation(row,'listener');
 assert.equal(value.title,row.Name);assert.equal(value.artists[0],row.Artists[0]);
 for(const changed of [
  {...row,Name:'界'.repeat(342)},
  {...row,Artists:['界'.repeat(171)]},
  {...row,Artists:Array.from({length:17},(_,i)=>'Artist '+i)},
  {...row,Name:'Same\nTitle'},
  {...row,RunTimeTicks:-1},
  {...row,ProviderIds:{ISRC:'malformed'}},
 ])assert.equal(personalObservation(changed,'listener'),null);
 assert.equal(appleObservation({id:'i.one',type:'library-songs',attributes:{name:'X'.repeat(1025),artistName:'Artist'}},'apple'),null);
});
test('release-track IDs never become recording identities',()=>{
 const track='11111111-1111-4111-8111-111111111111',recording='22222222-2222-4222-8222-222222222222';
 const source={Id:'one',Type:'Audio',Name:'Song',ProviderIds:{MusicBrainzTrack:track}};
 assert.deepEqual(personalObservation(source,'listener').identities,[]);
 assert.deepEqual(personalObservation({...source,ProviderIds:{MusicBrainzTrack:track,MusicBrainzRecording:recording}},'listener').identities,
  [{namespace:'musicbrainzRecording',id:recording}]);
});
test('visible music loads remaining pages progressively and stops when leaving the page',async t=>{
 const queued=[],canceled=new Set();
 const f=fixture(t,{
  schedule:task=>{const id=queued.length;queued.push(task);return id;},cancelSchedule:id=>canceled.add(id),
  personal:async({kind,offset})=>kind==='track'?{Items:Array.from({length:Math.min(100,201-offset)},(_,i)=>({Id:'song'+(offset+i),Type:'Audio',Name:'Song '+(offset+i)})),TotalRecordCount:201}:{Items:[],TotalRecordCount:0}
 });
 await f.model.prepare();assert.equal(f.model.summary.total,100);
 f.model.setActive(true);assert.equal(queued.length,1);
 await queued[0]();assert.equal(f.model.summary.total,200);assert.equal(queued.length,2);
 f.model.setActive(false);assert(canceled.has(1));
 const requests=f.requests.length;await queued[1]();assert.equal(f.requests.length,requests);assert.equal(f.model.summary.total,200);
 f.model.setActive(true);assert.equal(queued.length,3);await queued[2]();
 assert.equal(f.model.summary.total,201);assert.equal(f.model.incomplete,false);assert.equal(queued.length,3);
});
test('progressive loading pauses on source errors instead of retrying an unavailable provider',async t=>{
 const queued=[];
 const f=fixture(t,{schedule:task=>{queued.push(task);return queued.length;},cancelSchedule:()=>{},
  personal:async({kind})=>{if(kind==='album')throw Error('rate limited');return {Items:[],TotalRecordCount:0};}});
 f.model.setActive(true);await f.model.prepare();assert.equal(f.model.incomplete,true);assert.equal(queued.length,0);
 assert.match(f.model.sourceErrors.join(' '),/albums/);
});
test('leaving during a provider request fences its late snapshot without clearing cached search',async t=>{
 const later=deferred();let loading=false;
 const f=fixture(t,{personal:async({kind,offset})=>{
  if(kind!=='track')return {Items:[],TotalRecordCount:0};
  if(offset){loading=true;return later.promise;}
  return {Items:Array.from({length:100},(_,i)=>({Id:'song'+i,Type:'Audio',Name:'Song '+i})),TotalRecordCount:101};
 }});
 await f.model.prepare();const revision=f.model.revision;
 const pending=f.model.loadMore();await until(()=>loading);f.model.setActive(false);
 later.resolve({Items:[{Id:'late',Type:'Audio',Name:'Late Song'}],TotalRecordCount:101});
 await assert.rejects(pending,error=>error.name==='AbortError');
 assert.equal(f.model.revision,revision);f.model.search('Song 1');assert.equal(f.model.items.length,11);
 assert(!Array.from(f.model.resources.values()).some(value=>value.Id==='late'));
});
test('repeated provider item IDs remain incomplete instead of claiming all pages were read',async t=>{
 const f=fixture(t,{personal:async({kind,offset})=>kind==='track'?
  {Items:Array.from({length:100},(_,i)=>({Id:'same'+i,Type:'Audio',Name:'Song '+i})),TotalRecordCount:200}:{Items:[],TotalRecordCount:0}});
 await f.model.prepare();await f.model.loadMore();
 assert.equal(f.model.summary.total,100);assert.equal(f.model.incomplete,true);assert(f.model.sourceErrors.length>0);
});
test('all selected local files within the index bound enter the cache',async t=>{
 const f=fixture(t,{personal:async()=>({Items:[],TotalRecordCount:0}),
  local:()=>({catalogId:'local-account',items:Array.from({length:125},(_,i)=>({id:'local:'+i,title:'Recording '+i,durationSeconds:5}))})});
 await f.model.prepare();assert.equal(f.model.summary.total,125);assert.equal(f.model.incomplete,false);
});
test('the local activity map stays bounded in memory as well as on disk',async t=>{
 const f=fixture(t);await f.model.prepare();f.model.setHistory(true);
 for(let i=0;i<510;i++)f.model.remember({id:'entity:'+i});
 assert.equal(f.model.signals.size,500);
 assert.equal(JSON.parse(f.persisted.getItem(f.model.historyKey)).entries.length,500);
});

test('retired entity activity is pruned locally after a library refresh',async t=>{
 const f=fixture(t);await f.model.prepare();f.model.setHistory(true);
 f.model.remember({id:'retired-song'});
 f.engine.webMusicLibraryRecommend=()=>JSON.stringify({items:[],reasons:[],ignoredSignalIds:['retired-song']});
 f.model.recommend();
 assert.equal(f.model.signals.has('retired-song'),false);
 assert.deepEqual(JSON.parse(f.persisted.getItem(f.model.historyKey)).entries,[]);
 assert.equal(f.model.historyEnabled,true);
});

test('partial indexing retains history for source pages that have not arrived yet',async t=>{
 const f=fixture(t,{personal:async({kind,offset})=>kind==='track'?
  {Items:Array.from({length:offset?1:100},(_,i)=>({Id:'song'+(offset+i),Type:'Audio',Name:'Song '+(offset+i)})),TotalRecordCount:101}:{Items:[],TotalRecordCount:0}});
 await f.model.prepare();assert.equal(f.model.incomplete,true);
 f.engine.webMusicLibraryRecommend=()=>JSON.stringify({items:[],reasons:[],ignoredSignalIds:['future-song']});
 f.model.setHistory(true);f.model.remember({id:'future-song'});
 assert.equal(f.model.signals.has('future-song'),true);
 await f.model.loadMore();assert.equal(f.model.incomplete,false);
 assert.equal(f.model.signals.has('future-song'),false);
});


test('pausing before the first page prevents a render-triggered prepare from restarting loading',async t=>{
 const later=deferred();let requests=0;
 const f=fixture(t,{personal:async({kind})=>{requests++;return kind==='track'?later.promise:{Items:[],TotalRecordCount:0};}});
 const pending=f.model.prepare();await until(()=>requests===4);f.model.pauseAutomatic();
 await f.model.prepare();assert.equal(requests,4);assert.equal(f.model.revision,null);
 later.resolve({Items:[{Id:'one',Type:'Audio',Name:'Song'}],TotalRecordCount:1});
 await assert.rejects(pending,error=>error.name==='AbortError');
 await f.model.prepare();assert.equal(requests,4);
 await f.model.resumeAutomatic();assert.equal(f.model.summary.total,1);
});
test('a hidden document cannot restart first-page loading through prepare',async t=>{
 const previous=globalThis.document;
 t.after(()=>{if(previous===undefined)delete globalThis.document;else globalThis.document=previous;});
 const f=fixture(t);globalThis.document={visibilityState:'hidden'};
 await f.model.prepare();assert.equal(f.requests.length,0);assert.equal(f.model.revision,null);
 globalThis.document.visibilityState='visible';await f.model.prepare();assert.equal(f.model.summary.total,1);
});
test('skipped provider rows consume the finite source budget and remain visibly incomplete',async t=>{
 let requests=0;
 const f=fixture(t,{personal:async({kind,offset})=>{requests++;return kind==='track'?
  {Items:Array.from({length:100},(_,i)=>({Id:'bad'+(offset+i),Type:'Audio',Name:''})),TotalRecordCount:1000000}:{Items:[],TotalRecordCount:0};}});
 await f.model.prepare();for(let i=0;i<110&&!f.model.atLimit;i++)await f.model.loadMore();
 assert.equal(f.model.sourceRows,10000);assert.equal(f.model.skipped,10000);assert.equal(f.model.summary.total,0);
 assert.equal(f.model.atLimit,true);assert.equal(f.model.incomplete,true);assert.equal(f.model.sourceErrors.length,0);
 const stopped=requests;await f.model.loadMore();assert.equal(requests,stopped);
});
test('tiny provider pages also have a finite page budget',async t=>{
 let requests=0;
 const f=fixture(t,{personal:async({kind,offset})=>{requests++;return kind==='track'?
  {Items:[{Id:'bad'+offset,Type:'Audio',Name:''}],TotalRecordCount:1000000}:{Items:[],TotalRecordCount:0};}});
 await f.model.prepare();for(let i=0;i<410&&!f.model.atLimit;i++)await f.model.loadMore();
 assert.equal(f.model.sourcePages,400);assert.equal(requests,400);assert.equal(f.model.atLimit,true);assert.equal(f.model.incomplete,true);
 const stopped=requests;await f.model.loadMore();assert.equal(requests,stopped);
});
test('background batches preserve result pages and clamp only when the selected page disappears',async t=>{
 const f=fixture(t,{personal:async({kind,offset})=>kind==='track'?
  {Items:Array.from({length:Math.min(100,201-offset)},(_,i)=>({Id:'song'+(offset+i),Type:'Audio',Name:'Song '+(offset+i)})),TotalRecordCount:201}:{Items:[],TotalRecordCount:0}});
 await f.model.prepare();await f.model.loadMore();f.model.moreResults();assert.equal(f.model.offset,100);
 await f.model.loadMore();assert.equal(f.model.offset,100);assert.equal(f.model.items.length,100);assert.equal(f.model.total,201);
 const retained=new Map(Array.from(f.model.observations).slice(0,30));f.model.observations=retained;f.model.publish();
 assert.equal(f.model.offset,0);assert.equal(f.model.items.length,30);assert.equal(f.model.total,30);
});

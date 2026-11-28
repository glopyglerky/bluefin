'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict');
const {Controller,catalogReference,nextPage}=require('../apple-music.js');
function deferred(){let resolve,reject;const promise=new Promise((a,b)=>{resolve=a;reject=b;});return {promise,resolve,reject};}
async function until(check){for(let i=0;i<80&&!check();i++)await Promise.resolve();assert(check(),'operation reached expected boundary');}
function fixture(t){
 let context={key:'account-a',available:true},before=0;
 const events=[],handlers=new Map();
 const song={type:'songs',id:'123',attributes:{name:'Fixture song',artistName:'Fixture artist',playParams:{id:'123',kind:'song'}}};
 const music={
  isAuthorized:false,isPlaying:false,queue:[],
  async authorize(){events.push('authorize');this.isAuthorized=true;},
  async unauthorize(){events.push('unauthorize');this.isAuthorized=false;},
  async stop(){events.push('stop');this.isPlaying=false;},
  async setQueue(value){if(value.items?.length===0)throw Error('No playable items for queue');events.push('queue');this.queue=value;},
  async clearQueue(){events.push('clearQueue');this.queue={items:[]};},
  async play(){events.push('play');this.isPlaying=true;},
  async pause(){this.isPlaying=false;},
  async skipToNextItem(){},async skipToPreviousItem(){},async seekToTime(){},
  addEventListener(name,handler){handlers.set(name,handler);},
  removeEventListener(name){handlers.delete(name);},
  api:{async music(){return {data:{data:[song]}};}}
 };
 const sdk={async configure(){events.push('configure');return music;},getInstance:()=>music};
 const model=new Controller({
  context:()=>context,changed:()=>{},open:()=>{},loadSDK:async()=>sdk,
  token:async()=>({developerToken:'fixture.developer.token',expiresAt:Math.floor(Date.now()/1000)+86400}),
  beforePlay:async()=>{before++;events.push('beforePlay');},
  broadcast:async provider=>events.push(provider)
 });
 t.after(async()=>{await model.destroy().catch(()=>{});});
 return {model,music,sdk,song,events,handlers,setContext:value=>{context=value;},before:()=>before};
}
test('exact catalog links preserve song selection and reject purchase/impersonation/ambiguous IDs',()=>{
 assert.deepEqual(catalogReference('https://music.apple.com/us/album/name/123?i=456&l=en'),{kind:'song',id:'456'});
 assert.deepEqual(catalogReference('https://music.apple.com/us/playlist/name/pl.abc123'),{kind:'playlist',id:'pl.abc123'});
 assert.deepEqual(catalogReference('https://music.apple.com/album/123'),{kind:'album',id:'123'});
 for(const raw of ['https://itunes.apple.com/us/album/name/123','https://music.apple.com.evil.example/album/123',
  'http://music.apple.com/album/123','https://music.apple.com:443/album/123','https://music.apple.com/album/123#','https://user@music.apple.com/album/123','https://music.apple.com/album/000',
  'https://music.apple.com/album/123?i=456&i=789','https://music.apple.com/artist/name/123',
  'https://music.apple.com/playlist/pl.abc?i=123','https://music.apple.com/album/123#play']){
  assert.equal(catalogReference(raw),null,raw);
 }
});
test('pagination accepts only bounded Apple catalog/library paths',()=>{
 assert.equal(nextPage('/v1/catalog/us/search?offset=25'),'/v1/catalog/us/search?offset=25');
 assert.equal(nextPage('/v1/me/library/songs?offset=25'),'/v1/me/library/songs?offset=25');
 for(const raw of ['https://api.music.apple.com/v1/me/library/songs','//evil.example/v1/me/library/songs',
  '/v1/me/account','/v1/catalog/us/songs/123','/v1/me/library/songs#token'])assert.equal(nextPage(raw),null);
});
test('preparing the SDK never prompts or silently adopts a previous Apple account',async t=>{
 const f=fixture(t);f.music.isAuthorized=true;
 await f.model.prepare();
 assert.equal(f.model.ready,true);assert.equal(f.model.connected,false);
 assert.equal(f.music.isAuthorized,false);assert(!f.events.includes('authorize'));
 await f.model.connect();assert.equal(f.model.connected,true);
 assert.equal(f.events.filter(value=>value==='authorize').length,1);
});
test('late authorization cannot reconnect after Bluefin account replacement',async t=>{
 const f=fixture(t),authorization=deferred();
 await f.model.prepare();
 f.music.authorize=async()=>{f.events.push('authorize');await authorization.promise;f.music.isAuthorized=true;};
 const pending=f.model.connect();
 await until(()=>f.events.includes('authorize'));
 f.setContext({key:'account-b',available:true});f.model.bind();
 authorization.resolve();
 await assert.rejects(pending,error=>error.name==='AbortError');
 await f.model.work;
 assert.equal(f.model.connected,false);assert.equal(f.music.isAuthorized,false);assert.deepEqual(f.model.rows,[]);
});
test('a late catalog response is discarded after disconnect',async t=>{
 const f=fixture(t),response=deferred();
 await f.model.prepare();await f.model.connect();
 f.model.query='song';f.music.api.music=()=>response.promise;
 const pending=f.model.search();
 const disconnected=f.model.disconnect();
 response.resolve({data:{results:{songs:{data:[f.song]}}}});
 await pending;await disconnected;
 assert.deepEqual(f.model.rows,[]);assert.equal(f.model.connected,false);
});
test('stop drains a late play completion before another provider is admitted',async t=>{
 const f=fixture(t),play=deferred();
 await f.model.prepare();await f.model.connect();f.model.rows=[f.song];
 f.music.play=async()=>{f.events.push('play');await play.promise;f.music.isPlaying=true;};
 const pending=f.model.playItem(f.song);
 await until(()=>f.events.includes('play'));
 const retirement=f.model.stop();assert.equal(f.model.hasPlayback,false);
 play.resolve();await assert.rejects(pending,error=>error.name==='AbortError');await retirement;
 assert.equal(f.music.isPlaying,false);assert.deepEqual(f.music.queue,{items:[]});
 assert.equal(f.events.at(-2),'stop');assert.equal(f.events.at(-1),'clearQueue');
});
test('offer expiration during official lookup prevents playback and other-player retirement',async t=>{
 const f=fixture(t),response=deferred();let available=true;
 await f.model.prepare();await f.model.connect();
 f.music.api.music=()=>response.promise;
 const pending=f.model.playURL('https://music.apple.com/us/album/name/123',()=>available);
 await until(()=>f.model.busy);available=false;response.resolve({data:{data:[f.song]}});
 await assert.rejects(pending,error=>error.name==='AbortError');
 assert.equal(f.before(),0);assert(!f.events.includes('play'));
});
test('an unauthorized event clears private results and stops the provider queue',async t=>{
 const f=fixture(t);await f.model.prepare();await f.model.connect();
 f.model.rows=[f.song];f.model.hasPlayback=true;f.music.isPlaying=true;f.music.isAuthorized=false;
 f.handlers.get('authorizationStatusDidChange')();
 await f.model.work;
 assert.equal(f.model.connected,false);assert.equal(f.model.hasPlayback,false);assert.deepEqual(f.model.rows,[]);
 assert.equal(f.music.isPlaying,false);
});
test('late SDK configuration is cleaned up after the account leaves',async t=>{
 const f=fixture(t),configured=deferred();
 f.sdk.configure=async()=>{f.events.push('configure');await configured.promise;f.music.isAuthorized=true;return f.music;};
 const pending=f.model.prepare();await until(()=>f.events.includes('configure'));
 f.setContext({key:'signed-out',available:false});f.model.bind();configured.resolve();
 await assert.rejects(pending,error=>error.name==='AbortError');await f.model.work;
 assert.equal(f.music.isAuthorized,false);assert.equal(f.model.ready,false);
});

test('a deferred immediate stop is joined before another playback command starts',async t=>{
 const f=fixture(t),stopped=deferred();let stops=0,plays=0;
 await f.model.prepare();await f.model.connect();f.model.rows=[f.song];
 f.music.stop=async()=>{stops++;if(stops===1)await stopped.promise;f.music.isPlaying=false;};
 f.music.play=async()=>{plays++;f.music.isPlaying=true;};
 const retirement=f.model.stop();
 const next=f.model.playItem(f.song);
 await until(()=>stops===1);
 for(let i=0;i<10;i++)await Promise.resolve();
 assert.equal(plays,0);
 stopped.resolve();await retirement;await next;
 assert.equal(plays,1);assert.equal(f.music.isPlaying,true);
});
test('late immediate unauthorization finishes before another account configures or authorizes',async t=>{
 const f=fixture(t),unauthorized=deferred();let removals=0;
 await f.model.prepare();await f.model.connect();
 f.music.unauthorize=async()=>{removals++;if(removals===1)await unauthorized.promise;f.music.isAuthorized=false;};
 f.setContext({key:'account-b',available:true});f.model.bind();
 const next=f.model.prepare();
 await until(()=>removals===1);
 for(let i=0;i<10;i++)await Promise.resolve();
 assert.equal(f.events.filter(value=>value==='configure').length,1);
 unauthorized.resolve();await next;await f.model.connect();
 assert.equal(f.music.isAuthorized,true);assert.equal(f.model.connected,true);
});
test('cleanup still clears the queue and unauthorizes after stop rejects, and reports failure',async t=>{
 const f=fixture(t);await f.model.prepare();await f.model.connect();
 f.music.stop=async()=>{throw Error('fixture stop failure');};
 const before=f.events.filter(value=>value==='unauthorize').length;
 await assert.rejects(f.model.retire(),/cleanup could not be confirmed/);
 assert(f.events.includes('clearQueue'));
 assert(f.events.filter(value=>value==='unauthorize').length>=before+2);
 assert.equal(f.music.isAuthorized,false);
 await assert.rejects(f.model.prepare(),/cleanup could not be confirmed/);
});
test('a stale token-refresh failure does not issue cleanup against the replacement account',async t=>{
 const f=fixture(t),token=deferred();let requested=false;
 await f.model.prepare();await f.model.connect();
 f.model.adapter.token=()=>{requested=true;return token.promise;};
 const refreshing=f.model.refreshToken();
 await until(()=>requested);
 f.setContext({key:'account-b',available:true});f.model.bind();
 token.reject(Error('fixture old request failed'));
 await refreshing;await f.model.work;
 assert.equal(f.events.filter(value=>value==='stop').length,2,'only the immediate and final account retirement stops ran');
 assert.equal(f.model.problem,'');
});
test('queued UI actions and old failures cannot affect a replacement account',async t=>{
 const f=fixture(t);await f.model.prepare();await f.model.connect();
 let ran=false;
 f.model.invoke(()=>{ran=true;});
 f.setContext({key:'account-b',available:true});f.model.bind();
 for(let i=0;i<10;i++)await Promise.resolve();
 assert.equal(ran,false);
 const failed=deferred();let started=false;
 f.model.invoke(()=>{started=true;return failed.promise;});
 await until(()=>started);
 f.setContext({key:'account-c',available:true});f.model.bind();f.model.problem='Current account status';
 failed.reject(Error('old account failure'));
 for(let i=0;i<10;i++)await Promise.resolve();
 assert.equal(f.model.problem,'Current account status');
});
test('idle renewal adopts the newly configured SDK instance without using its destroyed predecessor',async t=>{
 const f=fixture(t);await f.model.prepare();await f.model.connect();
 const second={...f.music,queue:[],isAuthorized:true};
 let oldDestroyed=false;
 f.music.stop=async()=>{assert(!oldDestroyed,'the configured predecessor was already destroyed');};
 f.sdk.configure=async()=>{oldDestroyed=true;return second;};
 await f.model.refreshToken();
 assert.equal(f.model.music,second);assert.equal(f.model.ready,true);assert.equal(f.model.connected,true);
});
test('active queues are never reconfigured for token renewal and expiry preserves Pause and Stop',async t=>{
 const f=fixture(t);await f.model.prepare();await f.model.connect();
 f.model.hasPlayback=true;f.music.isPlaying=true;
 await f.model.refreshToken();
 assert.equal(f.events.filter(value=>value==='configure').length,1);
 assert.equal(f.music.isPlaying,true);
 f.model.expiry=Math.floor(Date.now()/1000)-1;
 await f.model.refreshToken();
 assert.equal(f.model.ready,false);assert.equal(f.model.hasPlayback,true);
 await f.model.control('pause');assert.equal(f.music.isPlaying,false);
 await f.model.stop();assert.equal(f.model.hasPlayback,false);assert.deepEqual(f.music.queue,{items:[]});
 assert.equal(f.events.filter(value=>value==='configure').length,1);
});

test('late provider errors from a detached SDK instance cannot stop another account',async t=>{
 const f=fixture(t);await f.model.prepare();await f.model.connect();
 const oldError=f.handlers.get('mediaPlaybackError'),oldDrm=f.handlers.get('drmUnsupported');
 f.setContext({key:'account-b',available:true});f.model.bind();await f.model.work;
 f.model.problem='Current account';f.model.hasPlayback=true;
 oldError();oldDrm();
 assert.equal(f.model.problem,'Current account');assert.equal(f.model.hasPlayback,true);
});

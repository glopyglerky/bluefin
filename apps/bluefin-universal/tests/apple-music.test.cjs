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
  async setQueue(value){events.push('queue');this.queue=value;},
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
  token:async()=>({developerToken:'fixture.developer.token',expiresAt:Math.floor(Date.now()/1000)+600}),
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
 assert.equal(f.events.at(-2),'stop');assert.equal(f.events.at(-1),'queue');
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

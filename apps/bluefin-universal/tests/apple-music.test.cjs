'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict');
const {Controller,catalogReference,nextPage}=require('../apple-music.js');
function deferred(){let resolve,reject;const promise=new Promise((a,b)=>{resolve=a;reject=b;});return {promise,resolve,reject};}
async function until(check){for(let i=0;i<80&&!check();i++)await Promise.resolve();assert(check(),'operation reached expected boundary');}
function fixture(t){
 let context={key:'account-a',available:true},before=0;
 const events=[],handlers=new Map(),calls=[],queues=[],appended=[];
 const song={type:'songs',id:'123',attributes:{name:'Fixture song',artistName:'Fixture artist',playParams:{id:'123',kind:'song'}}};
 const music={
  isAuthorized:false,isPlaying:false,queue:{items:[],position:0},shuffleMode:0,repeatMode:0,volume:1,
  async authorize(){events.push('authorize');this.isAuthorized=true;},
  async unauthorize(){events.push('unauthorize');this.isAuthorized=false;},
  async stop(){events.push('stop');this.isPlaying=false;},
  async setQueue(value){
   if(value.items?.length===0)throw Error('No playable items for queue');
   events.push('queue');queues.push(value);
   this.queue={items:expand(value.items),position:0};return this.queue;
  },
  async clearQueue(){events.push('clearQueue');this.queue={items:[]};},
  async play(){events.push('play');this.isPlaying=true;this.nowPlayingItem=this.queue.items[this.queue.position||0];},
  async changeToMediaAtIndex(index){this.queue.position=index;return this.play();},
  async playLater(value){appended.push(value);this.queue.items.push(...expand(value.items));return this.queue;},
  async playNext(value){this.queue.items.splice((this.queue.position||0)+1,0,...expand(value.items));return this.queue;},
  async pause(){this.isPlaying=false;},
  async skipToNextItem(){},async skipToPreviousItem(){},async seekToTime(){},
  addEventListener(name,handler){handlers.set(name,handler);},
  removeEventListener(name){handlers.delete(name);},
  api:{async music(path,query){calls.push({path,query});return {data:{data:[song]}};}}
 };
 // Match the provider's distinction: top-level resource descriptors are keyed by
 // ID, whereas a container's ordered tracks relationship retains occurrences.
 const expand=items=>[...new Map(items.map(item=>[item.id,item])).values()]
  .flatMap(item=>item.relationships?.tracks?.data||[item]);
 const sdk={async configure(){events.push('configure');return music;},getInstance:()=>music,
  PlayerShuffleMode:{off:0,songs:1},PlayerRepeatMode:{none:0,one:1,all:2}};
 const model=new Controller({
  context:()=>context,changed:()=>{},open:()=>{},loadSDK:async()=>sdk,
  token:async()=>({developerToken:'fixture.developer.token',expiresAt:Math.floor(Date.now()/1000)+86400}),
  beforePlay:async()=>{before++;events.push('beforePlay');},
  broadcast:async provider=>events.push(provider)
 });
 t.after(async()=>{await model.destroy().catch(()=>{});});
 return {model,music,sdk,song,events,handlers,calls,queues,appended,setContext:value=>{context=value;},before:()=>before};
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

function libraryItem(kind,id,name=id){
 const item={type:'library-'+kind,id,attributes:{name,artistName:'Fixture artist'}};
 if(kind!=='artists')item.attributes.playParams={id,kind:kind.slice(0,-1),isLibrary:true};
 return item;
}
function page(data,next){return {data:{data,...(next?{next}:{})}};}
function libraryAPI(f,collections={},relationships={}){
 f.music.api.music=async(path,query)=>{
  f.calls.push({path,query});
  if(Object.hasOwn(relationships,path)){
   const result=relationships[path];
   return typeof result==='function'?result(query):result;
  }
  const kind=path.match(/^\/v1\/me\/library\/(songs|albums|artists|playlists)$/)?.[1];
  if(kind)return page(collections[kind]||[]);
  throw Error('Unexpected fixture metadata request: '+path);
 };
}
function documentFixture(t){
 class Node{
  constructor(tag){this.tagName=tag.toUpperCase();this.children=[];this.attributes={};this._text='';}
  append(...children){this.children.push(...children);}
  setAttribute(key,value){this.attributes[key]=String(value);}
  getAttribute(key){return this.attributes[key]??null;}
  get childNodes(){return this.children;}
  set textContent(value){this._text=String(value);this.children=[];}
  get textContent(){return this._text+this.children.map(child=>child.textContent||'').join(' ');}
 }
 const previous=global.document;
 global.document={createElement:tag=>new Node(tag),querySelectorAll:()=>[],activeElement:null};
 t.after(()=>{if(previous===undefined)delete global.document;else global.document=previous;});
 const walk=node=>[node,...node.children.flatMap(walk)];
 return {walk,button:(root,label)=>walk(root).find(node=>node.tagName==='BUTTON'&&node.textContent===label)};
}
test('approval immediately loads all real library categories without a query or autoplay',async t=>{
 const f=fixture(t),collections={
  songs:[libraryItem('songs','i.song')],albums:[libraryItem('albums','l.album')],
  artists:[libraryItem('artists','r.artist')],playlists:[libraryItem('playlists','p.playlist')]
 };
 libraryAPI(f,collections);await f.model.prepare();await f.model.connect();
 assert.equal(f.model.query,'');assert.equal(f.model.source,'library');assert.equal(f.model.connected,true);
 for(const [kind,items]of Object.entries(collections)){
  assert.deepEqual(f.model.sections[kind].rows,items);
  assert.equal(f.model.sections[kind].loaded,true);assert.equal(f.model.sections[kind].loading,false);
 }
 assert.deepEqual(f.calls.map(call=>call.path).sort(),Object.keys(collections).map(kind=>'/v1/me/library/'+kind).sort());
 assert(f.calls.every(call=>call.query.limit===50&&!Object.hasOwn(call.query,'term')));
 assert.equal(f.before(),0);assert(!f.events.includes('play'));assert.equal(f.model.hasPlayback,false);
});
test('same-query refresh replaces in-flight requests without leaving a loading lock or late data',async t=>{
 const f=fixture(t),first=deferred(),old=libraryItem('songs','i.old'),fresh=libraryItem('songs','i.fresh');
 let requests=0;
 libraryAPI(f,{},{'/v1/me/library/songs':()=>++requests===1?first.promise:page([fresh])});
 await f.model.prepare();const connection=f.model.connect();
 await until(()=>requests===1&&f.model.sections.songs.loading);
 const refresh=f.model.search();await refresh;
 assert.deepEqual(f.model.rows,[fresh]);assert.equal(f.model.loading,false);
 first.resolve(page([old]));await connection;
 assert.deepEqual(f.model.rows,[fresh]);assert(Object.values(f.model.sections).every(section=>!section.loading));
});
test('a failed category retries independently while completed library data and the player remain intact',async t=>{
 const f=fixture(t),song=libraryItem('songs','i.keep'),album=libraryItem('albums','l.retry');
 let fail=true;
 libraryAPI(f,{songs:[song]},{'/v1/me/library/albums':()=>{if(fail)throw Error('fixture category failure');return page([album]);}});
 await f.model.prepare();await f.model.connect();await f.model.playItem(song);
 const queue=f.music.queue,stops=f.events.filter(event=>event==='stop').length,songRequests=f.calls.filter(call=>call.path==='/v1/me/library/songs').length;
 assert.match(f.model.sections.albums.error,/could not load/);assert.deepEqual(f.model.rows,[song]);
 fail=false;await f.model.retrySection('albums');
 assert.deepEqual(f.model.sections.albums.rows,[album]);assert.equal(f.model.sections.albums.error,'');
 assert.equal(f.music.queue,queue);assert.equal(f.music.isPlaying,true);assert.equal(f.model.hasPlayback,true);
 assert.equal(f.events.filter(event=>event==='stop').length,stops);
 assert.equal(f.calls.filter(call=>call.path==='/v1/me/library/songs').length,songRequests);
});
test('library paging passes the former 500-song boundary and a failed refresh keeps loaded music',async t=>{
 const f=fixture(t);let failRefresh=false;
 f.music.api.music=async(path,query)=>{
  f.calls.push({path,query});
  if(!path.startsWith('/v1/me/library/songs'))return page([]);
  const offset=Number(new URL(path,'https://api.music.apple.com').searchParams.get('offset')||0);
  if(failRefresh&&offset===0)throw Error('fixture offline');
  const rows=Array.from({length:50},(_,i)=>libraryItem('songs','i.'+(offset+i)));
  return page(rows,offset<500?'/v1/me/library/songs?offset='+(offset+50):null);
 };
 await f.model.prepare();await f.model.connect();
 for(let index=0;index<10;index++)await f.model.loadMore('songs');
 assert.equal(f.model.rows.length,550);assert.equal(f.model.rows[549].id,'i.549');assert.equal(f.model.next,null);
 failRefresh=true;await f.model.search();
 assert.equal(f.model.rows.length,550);assert.match(f.model.sections.songs.error,/could not load/);
});
test('library album playback preserves the provider resource and library track identity',async t=>{
 const f=fixture(t),album=libraryItem('albums','l.private'),song=libraryItem('songs','i.private');
 libraryAPI(f,{albums:[album]},{'/v1/me/library/albums/l.private/tracks':page([song])});
 await f.model.prepare();await f.model.connect();await f.model.openItem(album);await f.model.playCollection(album);
 const options=f.queues.at(-1),container=options.items[0];
 assert.equal(container.type,'library-albums');assert.equal(container.id,album.id);
 assert.equal(container.attributes.playParams,album.attributes.playParams);
 assert.deepEqual(container.relationships.tracks.data,[song]);assert.deepEqual(f.music.queue.items,[song]);
 assert(!('album'in options)&&!('song'in options)&&!('playlist'in options));
 assert(f.calls.some(call=>call.path==='/v1/me/library/albums/l.private/tracks'));
 assert(!f.calls.some(call=>call.path.startsWith('/v1/catalog/')));assert.equal(f.music.isPlaying,true);
});
test('library playlist playback preserves repeated occurrences and progressively appends the real container',async t=>{
 const f=fixture(t),playlist=libraryItem('playlists','p.private'),a=libraryItem('songs','i.a'),b=libraryItem('songs','i.b');
 const repeated={...a,attributes:{...a.attributes}},last={...a,attributes:{...a.attributes}},continuation='/v1/me/library/playlists/p.private/tracks?offset=3';
 libraryAPI(f,{playlists:[playlist]},{
  '/v1/me/library/playlists/p.private/tracks':page([a,b,repeated],continuation),
  [continuation]:page([last])
 });
 await f.model.prepare();await f.model.connect();await f.model.openItem(playlist);
 await f.model.playItem(repeated);await until(()=>!f.model.queueLoading&&f.music.queue.items.length===4);
 assert.equal(f.music.queue.position,2,'the selected duplicate is its actual occurrence');
 assert.deepEqual(f.music.queue.items.map(item=>item.id),['i.a','i.b','i.a','i.a']);
 assert.equal(f.queues[0].items[0].id,playlist.id);assert.equal(f.queues[0].items[0].type,'library-playlists');
 assert.equal(f.appended[0].items[0].id,playlist.id);
 assert.deepEqual(f.appended[0].items[0].relationships.tracks.data,[last]);
 assert.equal(f.model.queuePlan.next,null);
});
test('library artist and album details use their own relationships and retain back navigation',async t=>{
 const f=fixture(t),artist=libraryItem('artists','r.artist'),album=libraryItem('albums','l.artist-album'),song=libraryItem('songs','i.artist-song');
 libraryAPI(f,{artists:[artist]},{
  '/v1/me/library/artists/r.artist/albums':page([album]),
  '/v1/me/library/albums/l.artist-album/tracks':page([song])
 });
 await f.model.prepare();await f.model.connect();await f.model.openItem(artist);
 const artistDetail=f.model.detail;assert.deepEqual(artistDetail.page.rows,[album]);
 await f.model.openItem(album);assert.deepEqual(f.model.detail.page.rows,[song]);
 f.model.back();assert.equal(f.model.detail,artistDetail);assert.deepEqual(f.model.detail.page.rows,[album]);
 f.model.back();assert.equal(f.model.detail,null);assert.deepEqual(f.model.sections.artists.rows,[artist]);
});
test('account replacement rejects late detail data and erases the prior library and detail history',async t=>{
 const f=fixture(t),album=libraryItem('albums','l.old-account'),song=libraryItem('songs','i.old-account'),response=deferred();
 libraryAPI(f,{albums:[album]},{'/v1/me/library/albums/l.old-account/tracks':()=>response.promise});
 await f.model.prepare();await f.model.connect();const detail=f.model.openItem(album);
 await until(()=>f.model.detail?.page.loading);
 f.setContext({key:'replacement-account',available:true});f.model.bind();
 response.resolve(page([song]));await detail;await f.model.work;
 assert.equal(f.model.detail,null);assert.deepEqual(f.model.detailHistory,[]);
 assert(Object.values(f.model.sections).every(section=>section.rows.length===0));assert.equal(f.model.connected,false);
 assert.equal(f.music.isAuthorized,false);
});
test('the prepared Connect control opens authorization synchronously and rendering never starts provider work',async t=>{
 const f=fixture(t),dom=documentFixture(t);libraryAPI(f);
 await f.model.prepare();const calls=f.calls.length,configured=f.events.filter(event=>event==='configure').length;
 const first=f.model.renderPanel();f.model.renderPanel();
 assert.equal(f.calls.length,calls);assert.equal(f.events.filter(event=>event==='configure').length,configured);
 assert(!f.events.includes('authorize'));
 const connect=dom.button(first,'Connect Apple Music');assert(connect);connect.onclick();
 assert.equal(f.events.filter(event=>event==='authorize').length,1,'authorize runs in the click callback, before a microtask');
 await until(()=>Object.values(f.model.sections).every(section=>section.loaded)&&!f.model.busy);
 const panel=f.model.renderPanel();
 assert.match(panel.textContent,/Your library is empty here/);assert.match(panel.textContent,/Sync Library/);
 assert(dom.button(panel,'Browse Apple Music'));assert.equal(f.events.filter(event=>event==='authorize').length,1);
});
test('reopening the current prepared session preserves its library and playing queue without reauthorization',async t=>{
 const f=fixture(t),song=libraryItem('songs','i.restored');libraryAPI(f,{songs:[song]});
 await f.model.prepare();await f.model.connect();await f.model.playItem(song);
 const queue=f.music.queue,calls=f.calls.length,authorizations=f.events.filter(event=>event==='authorize').length,configurations=f.events.filter(event=>event==='configure').length;
 await f.model.prepare();
 assert.equal(f.music.queue,queue);assert.deepEqual(f.model.rows,[song]);assert.equal(f.music.isPlaying,true);
 assert.equal(f.calls.length,calls);assert.equal(f.events.filter(event=>event==='authorize').length,authorizations);
 assert.equal(f.events.filter(event=>event==='configure').length,configurations);
});
test('a failed replacement resumes a prior queue continuation after its stale response finishes',async t=>{
 const f=fixture(t),song=libraryItem('songs','i.playing'),later=libraryItem('songs','i.later'),oldPage=deferred(),choice=deferred();
 let continuationRequests=0,selecting=false;
 libraryAPI(f,{songs:[song]});await f.model.prepare();await f.model.connect();await f.model.playItem(song);
 const queue=f.music.queue,path='/v1/me/library/songs?offset=1';
 f.model.queuePlan={next:path,seen:new Set(['/v1/me/library/songs']),deduplicate:true,keys:new Set(['library-songs:i.playing']),container:null};
 f.music.api.music=async requested=>{
  assert.equal(requested,path);continuationRequests++;
  return continuationRequests===1?oldPage.promise:page([later]);
 };
 const loading=f.model.extendQueue(true);await until(()=>continuationRequests===1);
 const replacement=f.model.start(async()=>{selecting=true;await choice.promise;throw Error('fixture unavailable replacement');});
 const rejected=assert.rejects(replacement,/fixture unavailable replacement/);
 await until(()=>selecting);oldPage.resolve(page([libraryItem('songs','i.stale')]));await loading;
 choice.resolve();await rejected;await until(()=>continuationRequests===2&&!f.model.queueLoading);
 assert.equal(f.music.queue,queue);assert.deepEqual(queue.items.map(item=>item.id),['i.playing','i.later']);
 assert.equal(f.music.isPlaying,true);assert.equal(f.model.queuePlan.next,null);
});
test('retirement drains an in-flight queue append before clearing provider output',async t=>{
 const f=fixture(t),song=libraryItem('songs','i.start'),later=libraryItem('songs','i.append'),appending=deferred();let started=false;
 libraryAPI(f,{songs:[song]});await f.model.prepare();await f.model.connect();await f.model.playItem(song);
 const path='/v1/me/library/songs?offset=1';
 f.model.queuePlan={next:path,seen:new Set(['/v1/me/library/songs']),deduplicate:true,keys:new Set(['library-songs:i.start']),container:null};
 f.music.api.music=async()=>page([later]);
 const original=f.music.playLater;
 f.music.playLater=async value=>{started=true;await appending.promise;return original.call(f.music,value);};
 const loading=f.model.extendQueue(true);await until(()=>started);
 let retired=false;const retirement=f.model.stop().then(()=>{retired=true;});
 for(let i=0;i<10;i++)await Promise.resolve();assert.equal(retired,false);
 appending.resolve();await loading;await retirement;
 assert.deepEqual(f.music.queue,{items:[]});assert.equal(f.model.hasPlayback,false);assert.equal(f.model.queueLoading,false);
});
test('an empty or missing SDK queue cannot be reported as usable playback',async t=>{
 const f=fixture(t),song=libraryItem('songs','i.unavailable');libraryAPI(f,{songs:[song]});
 await f.model.prepare();await f.model.connect();
 f.music.setQueue=async()=>undefined;
 await assert.rejects(f.model.playItem(song),/did not create a playable queue/);
 assert.equal(f.model.hasPlayback,false);assert.equal(f.music.isPlaying,false);assert(!f.events.includes('play'));
});
test('unsafe library continuations remain explicit and never cause another provider request',async t=>{
 const f=fixture(t),song=libraryItem('songs','i.safe');
 libraryAPI(f,{},{'/v1/me/library/songs':page([song],'https://untrusted.example/collect')});
 await f.model.prepare();await f.model.connect();const calls=f.calls.length;
 assert.deepEqual(f.model.rows,[song]);assert.equal(f.model.next,null);assert.match(f.model.sections.songs.error,/safely/);
 await f.model.loadMore('songs');assert.equal(f.calls.length,calls);assert(!f.events.includes('play'));
});

test('library and catalog searches use documented limits, typed results and safe encoded continuations',async t=>{
 const f=fixture(t),first=libraryItem('songs','i.search-first'),second=libraryItem('songs','i.search-next');
 libraryAPI(f);await f.model.prepare();await f.model.connect();f.calls.length=0;
 const next='/v1/me/library/search?term=needle%20two&types=library-songs&offset=25';
 f.music.api.music=async(path,query)=>{
  f.calls.push({path,query});
  if(path===next)return {data:{results:{'library-songs':{data:[second]}}}};
  const type=query.types;
  return {data:{results:{[type]:{data:type==='library-songs'?[first]:type==='songs'?[f.song]:[],...(type==='library-songs'?{next}:{})}}}};
 };
 f.model.query='needle two';await f.model.search();
 assert.equal(f.calls.length,4);
 assert(f.calls.every(call=>call.path==='/v1/me/library/search'&&call.query.limit===25&&call.query.term==='needle two'));
 assert.deepEqual(f.calls.map(call=>call.query.types).sort(),['library-albums','library-artists','library-playlists','library-songs']);
 assert.equal(f.model.next,next);await f.model.loadMore('songs');assert.deepEqual(f.model.rows,[first,second]);
 f.model.source='catalog';await f.model.search();
 assert(f.calls.slice(-4).every(call=>call.path==='/v1/catalog/{{storefrontId}}/search'&&call.query.limit===25));
 assert.deepEqual(f.model.rows,[f.song]);
});

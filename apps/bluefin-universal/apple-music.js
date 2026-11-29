// Official MusicKit on the Web boundary. Apple owns account tokens and playback.
// Bluefin receives catalog metadata; it never extracts or forwards provider media.
(function (root) {
'use strict';
const SDK_URL='https://js-cdn.music.apple.com/musickit/v3/musickit.js';
const PAGE_SIZE=50;
const SEARCH_PAGE_SIZE=25;
const KINDS=['playlists','artists','albums','songs'];
const TITLES={playlists:'Playlists',artists:'Artists',albums:'Albums',songs:'Songs'};
const TYPES=Object.fromEntries(KINDS.map(kind=>[kind,[kind,'library-'+kind]]));
const TRACK_TYPES=['songs','library-songs','music-videos','library-music-videos'];
const SONG_TYPES=['songs','library-songs'];
function freshPage(){return {rows:[],next:null,loaded:false,loading:false,error:'',failedAppend:false,request:0,seen:new Set()};}
function resourceKind(item){return KINDS.find(kind=>TYPES[kind].includes(item?.type))||null;}
function validResource(item,types){
 return types.includes(item?.type)&&typeof item.id==='string'&&/^[A-Za-z0-9._-]{1,200}$/.test(item.id)&&
  item.attributes&&typeof item.attributes==='object'&&!Array.isArray(item.attributes);
}
function playable(item){return validResource(item,SONG_TYPES)&&!!item.attributes.playParams;}
function resourceKey(item){return item.type+':'+item.id;}
function queueItems(rows,container){
 // Preserve ordered repeated tracks by expanding one official container resource.
 // The SDK deduplicates top-level descriptors by ID before expanding relationships.
 return container?[{...container,relationships:{...container.relationships,tracks:{data:rows}}}]:rows;
}
function resourcePath(item){
 const kind=resourceKind(item);if(!kind||!validResource(item,TYPES[kind]))return null;
 return (item.type.startsWith('library-')?'/v1/me/library/':'/v1/catalog/{{storefrontId}}/')+kind+'/'+encodeURIComponent(item.id);
}
function publicMusicURL(item){
 try{const url=new URL(item?.attributes?.url);return url.protocol==='https:'&&url.hostname==='music.apple.com'&&!url.username&&!url.password&&!url.port&&!url.hash&&url.href.length<=4096?url.href:null;}catch(_){return null;}
}
function responsePage(data,types){
 if(!data||typeof data!=='object')throw new Error('Invalid Apple Music response.');
 if(Array.isArray(data.data))return data;
 if(!data.results||typeof data.results!=='object')throw new Error('Invalid Apple Music response.');
 const result=types.map(type=>data.results[type]).find(value=>value!==undefined);
 return Array.isArray(result)?result[0]||{data:[]}:result||{data:[]};
}
function applyPage(page,value,types,append=false,repeated=false){
 if(!Array.isArray(value?.data))throw new Error('Invalid Apple Music response.');
 const rows=value.data.filter(item=>validResource(item,types));
 const known=new Set((append?page.rows:[]).map(resourceKey));
 const added=repeated?rows:rows.filter(item=>{const key=resourceKey(item);if(known.has(key))return false;known.add(key);return true;});
 page.rows=(append?page.rows:[]).concat(added);
 const next=nextPage(value.next);
 page.next=next&&!page.seen.has(next)?next:null;
 page.loaded=true;page.error='';page.failedAppend=false;
 if(value.next&&!page.next)page.error='The next page could not be followed safely. Refresh this section to try again.';
}
let sdkPromise;
function quiet(operation){try{return Promise.resolve(operation()).catch(()=>{});}catch(_){return Promise.resolve();}}
async function clearPlayer(music,disconnect=false){
 if(!music)return;
 let failed=false;
 for(const action of ['stop','clearQueue',...(disconnect?['unauthorize']:[])]){
  try{await music[action]();}catch(_){failed=true;}
 }
 if(failed)throw new Error('Apple Music cleanup could not be confirmed.');
}
function canceled(){return Object.assign(new Error('The Apple Music account or player changed.'),{name:'AbortError'});}
function catalogReference(raw){
 try{
  if(typeof raw!=='string'||raw.length>4096||raw.includes('\\')||raw.includes('#'))return null;
  if(raw.match(/^https:\/\/([^/?#]+)/i)?.[1].toLowerCase()!=='music.apple.com')return null;
  const url=new URL(raw);
  if(url.protocol!=='https:'||url.hostname!=='music.apple.com'||url.username||url.password||url.port||url.hash)return null;
  const parts=url.pathname.split('/').slice(1);
  if(parts.some(part=>!part))return null;
  if(/^[a-z]{2}$/.test(parts[0]))parts.shift();
  if(parts.length<2||parts.length>3)return null;
  const kind=parts[0],id=parts.at(-1),songs=url.searchParams.getAll('i');
  const numeric=value=>/^[0-9]{1,20}$/.test(value)&&/[1-9]/.test(value);
  if(songs.length>1)return null;
  if(kind==='song'&&songs.length===0&&numeric(id))return {kind:'song',id};
  if(kind==='album'&&numeric(id)){
   if(songs.length)return numeric(songs[0])?{kind:'song',id:songs[0]}:null;
   return {kind:'album',id};
  }
  if(kind==='playlist'&&songs.length===0&&/^pl\.[A-Za-z0-9.-]{1,197}$/.test(id))return {kind:'playlist',id};
 }catch(_){}
 return null;
}
function nextPage(raw){
 try{
  if(typeof raw!=='string'||raw.length>4096||!raw.startsWith('/v1/')||raw.startsWith('//'))return null;
  const url=new URL(raw,'https://api.music.apple.com');
  if(url.origin!=='https://api.music.apple.com'||url.username||url.password||url.hash)return null;
  if(raw.includes('\\')||url.pathname.includes('%')||!/^\/v1\/(?:me\/library\/(?:search|(?:songs|albums|artists|playlists)(?:\/[A-Za-z0-9._-]{1,200}(?:\/(?:tracks|albums))?)?)|catalog\/[a-zA-Z0-9-]+\/(?:search|charts|(?:albums|playlists|artists)\/[A-Za-z0-9._-]{1,200}\/(?:tracks|albums)))$/.test(url.pathname))return null;
  return url.pathname+url.search;
 }catch(_){return null;}
}
function loadSDK(){
 if(root.MusicKit?.configure)return Promise.resolve(root.MusicKit);
 if(sdkPromise)return sdkPromise;
 sdkPromise=new Promise((resolve,reject)=>{
  const script=document.createElement('script');
  script.src=SDK_URL;script.async=true;
  let finished=false;
  const clean=()=>{clearTimeout(timer);document.removeEventListener('musickitloaded',ready);};
  const fail=()=>{if(finished)return;finished=true;clean();script.remove();sdkPromise=null;reject(new Error('Apple Music could not load in this browser.'));};
  const ready=()=>{if(!root.MusicKit?.configure)return fail();if(finished)return;finished=true;clean();resolve(root.MusicKit);};
  const timer=setTimeout(fail,20000);
  document.addEventListener('musickitloaded',ready,{once:true});
  script.onerror=fail;
  document.head.append(script);
 });
 return sdkPromise;
}
function element(tag,text,className){
 const value=document.createElement(tag);
 if(text!==undefined)value.textContent=String(text);
 if(className)value.className=className;
 return value;
}
function time(seconds){seconds=Math.max(0,Math.floor(Number(seconds)||0));return Math.floor(seconds/60)+':'+String(seconds%60).padStart(2,'0');}
function artwork(resource,size=96){
 try{
  const raw=resource?.attributes?.artwork?.url;
  if(typeof raw!=='string'||raw.length>4096)return null;
  const url=new URL(raw.replaceAll('{w}',String(size)).replaceAll('{h}',String(size)).replaceAll('{f}','jpg'));
  if(url.protocol!=='https:'||url.username||url.password||url.port||url.hash||!url.hostname.endsWith('.mzstatic.com'))return null;
  return url.href;
 }catch(_){return null;}
}
class Controller {
 constructor(adapter){
  this.adapter=adapter;this.generation=0;this.playbackGeneration=0;this.searchGeneration=0;
  this.boundKey=undefined;this.music=null;this.sdk=null;this.work=Promise.resolve();this.retirement=Promise.resolve();
  this.ready=false;this.connected=false;this.busy=false;this.loading=false;this.hasPlayback=false;
  this.query='';this.source='library';this.problem='';this.requested=null;
  this.sections=Object.fromEntries(KINDS.map(kind=>[kind,freshPage()]));
  this.category='';this.browseKey=null;this.detail=null;this.detailHistory=[];this.detailGeneration=0;
  this.queuePlan=null;this.queueLoading=false;this.queueProblem='';this.queueVisible=50;this.queueRequest=0;
  this.retiring=false;this.retirementSerial=0;this.retirementFailed=false;
  this.listeners=[];this.expiry=0;this.timer=null;this.notificationPending=false;
 }
 get rows(){return this.sections.songs.rows;}
 set rows(value){this.sections.songs.rows=value;}
 get next(){return this.sections.songs.next;}
 set next(value){this.sections.songs.next=value;}
 clearBrowse(){
  this.sections=Object.fromEntries(KINDS.map(kind=>[kind,freshPage()]));
  this.category='';this.browseKey=null;this.detail=null;this.detailHistory=[];
  this.detailGeneration++;this.loading=false;
 }
 browseCurrent(generation,request){
  this.assert(generation);
  if(request!==this.searchGeneration||!this.connected||!this.music?.isAuthorized)throw canceled();
 }
 known(item){
  return this.rows.includes(item)||KINDS.some(kind=>this.sections[kind].rows.includes(item))||
   [this.detail,...this.detailHistory].some(detail=>detail&&(detail.item===item||detail.page.rows.includes(item)));
 }
 context(){return this.adapter.context();}
 bind(){
  const context=this.context();
  if(context.key===this.boundKey)return;
  this.boundKey=context.key;
  this.retire().catch(()=>{});
 }
 current(generation){return generation===this.generation&&this.context().key===this.boundKey&&this.context().available;}
 assert(generation){if(!this.current(generation))throw canceled();}
 notify(){
  if(this.notificationPending)return;
  this.notificationPending=true;
  queueMicrotask(()=>{this.notificationPending=false;this.adapter.changed?.();});
 }
 schedule(operation){
  const result=this.work.catch(()=>{}).then(operation);
  this.work=result.catch(()=>{});
  return result;
 }
 async execute(operation,message){
  const generation=this.generation,retirement=this.retirement;
  if(this.busy)throw new Error('Wait for Apple Music to finish changing.');
  this.busy=true;this.problem='';this.notify();
  try{return await this.schedule(async()=>{await retirement;this.assert(generation);return operation(generation);});}
  catch(error){
   if(this.current(generation)&&error?.name!=='AbortError'){this.problem=message;this.notify();}
   throw error;
  }finally{if(this.current(generation)){this.busy=false;this.notify();}}
 }
 async configure(generation,initial){
  const config=await this.adapter.token();
  this.assert(generation);
  if(typeof config?.developerToken!=='string'||config.developerToken.length>4096||
     !Number.isSafeInteger(config.expiresAt)||config.expiresAt<=Date.now()/1000+30||
     config.expiresAt>Date.now()/1000+86460)throw new Error('Invalid Apple Music configuration.');
  const sdk=await (this.adapter.loadSDK||loadSDK)();
  this.assert(generation);
  const previous=this.music;
  this.removeListeners();
  const instance=await sdk.configure({developerToken:config.developerToken,app:{name:'Bluefin',build:'1.0'}});
  const music=instance||sdk.getInstance();
  // configure() has retired its previous instance. Publish the new cleanup
  // target even if this account left while configuration was in flight.
  this.music=music;
  if(!this.current(generation)){await clearPlayer(music,true);throw canceled();}
  if(!music||typeof music.authorize!=='function'||typeof music.setQueue!=='function'||typeof music.clearQueue!=='function')throw new Error('MusicKit is unavailable.');
  if(previous!==music)this.hasPlayback=false;
  this.sdk=sdk;
  // Never silently adopt an SDK token left behind by a different Bluefin account.
  if(initial){
   this.connected=false;this.clearBrowse();this.searchGeneration++;
   await music.unauthorize();
  }
  else if(this.connected&&!music.isAuthorized){this.connected=false;this.clearBrowse();this.hasPlayback=false;}
  this.assert(generation);
  this.installListeners();
  this.expiry=config.expiresAt;this.ready=true;
  clearTimeout(this.timer);
  this.timer=setTimeout(()=>this.refreshToken().catch(()=>{}),Math.max(30000,(config.expiresAt-Date.now()/1000-60)*1000));
 }
 async prepare(){
  this.bind();
  if(!this.context().available){this.problem=this.context().reason||'Sign in to Bluefin to connect Apple Music.';this.notify();return;}
  if(this.ready&&this.expiry>Date.now()/1000+60)return;
  if(this.hasPlayback){this.problem='This Apple Music session needs renewal. Pause or stop playback, then choose Renew Apple Music.';this.notify();return;}
  return this.execute(generation=>this.configure(generation,true),
   'Apple Music web playback is not set up on this server, or Apple could not be reached. Ask the server owner to configure MusicKit, then try again.');
 }
 async reconnect(){
  const generation=this.generation;
  await this.stop();this.assert(generation);
  return this.prepare();
 }
 async refreshToken(){
  const generation=this.generation;
  clearTimeout(this.timer);this.timer=null;
  if(!this.ready||!this.context().available)return;
  if(this.hasPlayback){
   if(this.expiry<=Date.now()/1000){
    this.ready=false;
    this.problem='This Apple Music session expired. Pause and Stop still work. Choose Renew Apple Music to continue.';
    this.notify();
   }else this.timer=setTimeout(()=>this.refreshToken().catch(()=>{}),Math.max(1000,(this.expiry-Date.now()/1000)*1000));
   return;
  }
  if(this.busy){this.timer=setTimeout(()=>this.refreshToken().catch(()=>{}),10000);return;}
  try{await this.execute(generation=>this.configure(generation,false),'Apple Music access could not be refreshed. Reopen Apple Music and try again.');}
  catch(error){if(this.current(generation)&&error?.name!=='AbortError'){this.ready=false;this.stop().catch(()=>{});}}
 }
 connect(){
  if(!this.ready||!this.context().available||this.busy||this.retiring||this.retirementFailed)
   return Promise.reject(new Error('Prepare Apple Music and wait for cleanup before connecting.'));
  const generation=this.generation,music=this.music,retirement=this.retirement;
  this.busy=true;this.problem='';this.notify();
  // Reserve the work barrier before opening Apple's window. authorize() itself
  // runs synchronously in the prepared Connect button's user-gesture callback.
  let resolveAuthorization,rejectAuthorization;
  const authorization=new Promise((resolve,reject)=>{resolveAuthorization=resolve;rejectAuthorization=reject;});
  const result=this.schedule(async()=>{
   await retirement;await authorization;this.assert(generation);
   if(this.music!==music||!music.isAuthorized)throw new Error('Apple Music authorization was not granted.');
   this.connected=true;this.clearBrowse();
  });
  try{Promise.resolve(music.authorize()).then(resolveAuthorization,rejectAuthorization);}
  catch(error){rejectAuthorization(error);}
  return result.catch(error=>{
   if(this.current(generation)&&error?.name!=='AbortError')this.problem='Apple Music was not connected. Complete Apple’s sign-in and permission prompt, then try again.';
   throw error;
  }).finally(()=>{if(this.current(generation)){this.busy=false;this.notify();}})
    .then(async()=>{this.assert(generation);await this.search();this.assert(generation);});
 }

 installListeners(){
  const music=this.music,generation=this.generation;
  const current=()=>this.music===music&&this.current(generation);
  const listen=(name,handler)=>{music.addEventListener(name,handler);this.listeners.push([music,name,handler]);};
  for(const name of ['playbackStateDidChange','nowPlayingItemDidChange','queueItemsDidChange','queuePositionDidChange','shuffleModeDidChange','repeatModeDidChange'])listen(name,()=>{
   if(current()&&this.connected){this.notify();this.extendQueue().catch(()=>{});}
  });
  for(const name of ['playbackTimeDidChange','playbackDurationDidChange'])listen(name,()=>{if(current())this.updateTime();});
  listen('authorizationStatusDidChange',()=>{
   if(!current()||music.isAuthorized||!this.connected)return;
   this.connected=false;this.clearBrowse();this.searchGeneration++;
   this.stop().catch(()=>{});this.problem='Apple Music permission changed. Connect again to continue.';this.notify();
  });
  listen('storefrontCountryCodeDidChange',()=>{
   if(!current())return;this.clearBrowse();this.searchGeneration++;
   if(this.hasPlayback)this.stop().catch(()=>{});
   this.notify();if(this.connected)this.search().catch(()=>{});
  });
  listen('drmUnsupported',()=>{
   if(!current())return;
   if(this.hasPlayback)this.stop().catch(()=>{});
   this.problem='This browser cannot play protected Apple Music content. Open Apple Music or use the native Bluefin app.';this.notify();
  });
  listen('mediaPlaybackError',()=>{
   if(!current())return;
   if(this.hasPlayback)this.stop().catch(()=>{});
   this.problem='Apple Music could not play this selection. Check your subscription, region and browser support, then choose Play again.';this.notify();
  });
 }
 removeListeners(){for(const [music,name,handler]of this.listeners)music.removeEventListener(name,handler);this.listeners=[];}
 async search(append=false){
  if(append)return this.loadMore(this.category||'songs');
  if(!this.connected||!this.music?.isAuthorized||!this.ready)return;
  const term=this.query.trim();
  if(term.length>512){this.problem='Use a shorter search.';this.notify();return;}
  const key=this.source+':'+term;
  if(key!==this.browseKey)this.clearBrowse();
  this.browseKey=key;this.detail=null;this.detailHistory=[];this.detailGeneration++;
  const request=++this.searchGeneration;
  // Replacing an identical query must invalidate its old in-flight page too.
  // Otherwise the previous request can leave a permanent loading flag behind.
  for(const page of Object.values(this.sections)){page.request++;page.loading=false;}
  this.loading=false;this.problem='';
  await Promise.all(KINDS.map(kind=>this.loadSection(kind,false,request)));
 }
 async loadSection(kind,append=false,request=this.searchGeneration){
  if(!KINDS.includes(kind)||!this.connected||!this.music?.isAuthorized||!this.ready)return;
  const generation=this.generation,page=this.sections[kind],source=this.source,term=this.query.trim();
  if(page.loading||(append&&!page.next))return;
  const pageRequest=++page.request,current=()=>{
   this.browseCurrent(generation,request);
   if(this.sections[kind]!==page||page.request!==pageRequest)throw canceled();
  };
  if(source==='catalog'&&!term&&kind==='artists'){
   page.loaded=true;page.error='';this.notify();return;
  }
  let path,query={},resultType=source==='library'?'library-'+kind:kind;
  if(append)path=page.next;
  else if(source==='library'&&!term){path='/v1/me/library/'+kind;query={limit:PAGE_SIZE};}
  else if(term){path=source==='library'?'/v1/me/library/search':'/v1/catalog/{{storefrontId}}/search';query={term,types:resultType,limit:SEARCH_PAGE_SIZE};}
  else{path='/v1/catalog/{{storefrontId}}/charts';query={types:kind,limit:PAGE_SIZE};}
  page.loading=true;page.error='';this.loading=true;this.notify();
  try{
   const response=await this.music.api.music(path,query);current();
   const value=responsePage(response?.data,[resultType,kind]);
   if(!append)page.seen=new Set();
   page.seen.add(path);
   applyPage(page,value,TYPES[kind],append);
  }catch(error){
   if(this.current(generation)&&request===this.searchGeneration&&this.sections[kind]===page&&page.request===pageRequest&&error?.name!=='AbortError'){
    page.error='These '+kind+' could not load. Check Apple Music and your connection, then retry this section.';
    page.loaded=true;page.failedAppend=append;
   }
  }finally{
   if(this.current(generation)&&request===this.searchGeneration&&this.sections[kind]===page&&page.request===pageRequest){
    page.loading=false;this.loading=KINDS.some(key=>this.sections[key].loading);this.notify();
   }
  }
 }
 loadMore(kind){return this.loadSection(kind,true);}
 retrySection(kind){return this.loadSection(kind,!!this.sections[kind]?.failedAppend);}
 showCategory(kind){
  if(kind&&!KINDS.includes(kind))return;
  this.category=kind;this.detail=null;this.detailHistory=[];this.detailGeneration++;this.notify();
 }
 async openItem(item){
  if(!this.known(item))throw canceled();
  const kind=resourceKind(item);
  if(!['albums','artists','playlists'].includes(kind))return;
  if(this.detail)this.detailHistory.push(this.detail);
  const detail={item,kind,page:freshPage(),relationship:kind==='artists'?'albums':'tracks'};
  this.detail=detail;this.detailGeneration++;this.notify();
  return this.loadDetail(false);
 }
 back(){
  this.detail=this.detailHistory.pop()||null;this.detailGeneration++;this.notify();
 }
 async loadDetail(append=false){
  const detail=this.detail;
  if(!detail||detail.page.loading||!this.connected||!this.music?.isAuthorized||!this.ready)return;
  const generation=this.generation,page=detail.page,request=++page.request;
  if(append&&!page.next)return;
  const path=append?page.next:resourcePath(detail.item)+'/'+detail.relationship;
  const current=()=>{
   this.assert(generation);
   if((this.detail!==detail&&!this.detailHistory.includes(detail))||page.request!==request||!this.connected||!this.music.isAuthorized)throw canceled();
  };
  page.loading=true;page.error='';this.notify();
  try{
   const response=await this.music.api.music(path,append?{}:{limit:PAGE_SIZE});current();
   if(!append)page.seen=new Set();
   page.seen.add(path);
   applyPage(page,response?.data,detail.kind==='artists'?TYPES.albums:TRACK_TYPES,append,detail.kind!=='artists');
  }catch(error){
   if(this.current(generation)&&(this.detail===detail||this.detailHistory.includes(detail))&&page.request===request&&error?.name!=='AbortError'){
    page.error='This '+(detail.kind==='artists'?'artist’s albums':'track list')+' could not load. The current player can continue while you retry.';
    page.loaded=true;page.failedAppend=append;
   }
  }finally{if(this.current(generation)&&(this.detail===detail||this.detailHistory.includes(detail))&&page.request===request){page.loading=false;this.notify();}}
 }

 selection(raw,canOpen=()=>true){
  const reference=catalogReference(raw);
  this.requested=reference?{raw,reference,canOpen}:null;
  return !!reference;
 }
 async playURL(raw,canOpen=()=>true){
  const reference=catalogReference(raw);
  if(!reference||!canOpen())throw new Error('This Apple Music offer is unavailable.');
  return this.start(async(generation,current)=>{
   const response=await this.music.api.music('/v1/catalog/{{storefrontId}}/'+({song:'songs',album:'albums',playlist:'playlists'}[reference.kind])+'/'+encodeURIComponent(reference.id));
   current();
   const item=response?.data?.data?.[0],kind=reference.kind+'s';
   if(!validResource(item,TYPES[kind])||!item.attributes.playParams)throw new Error('This item cannot be played in your storefront.');
   if(reference.kind==='song')return {options:{items:[item]}};
   return this.collectionSelection(item,null,false,current);
  },canOpen);
 }
 playItem(item){
  if(!this.known(item)||!playable(item))return Promise.reject(new Error('Choose a playable Apple Music song.'));
  const detail=this.detail;
  const page=detail?.page.rows.includes(item)&&detail.kind!=='artists'?detail.page:this.sections.songs;
  const container=detail&&page===detail.page?detail.item:null;
  return this.start(async()=>this.queueSelection(page,item,false,container));
 }
 playCollection(item,shuffle=false){
  if(!this.known(item)||!['albums','playlists'].includes(resourceKind(item)))return Promise.reject(canceled());
  const page=this.detail?.item===item&&this.detail.page.loaded?this.detail.page:null;
  return this.start(async(generation,current)=>this.collectionSelection(item,page,shuffle,current));
 }
 queueSelection(page,target=null,shuffle=false,container=null){
  const items=page.rows.filter(playable);
  if(!items.length)throw new Error('No playable songs are available in this selection.');
  let occurrence=0;
  if(target){
   const index=items.indexOf(target);
   if(index<0)throw new Error('The selected song is unavailable.');
   occurrence=items.slice(0,index).filter(item=>resourceKey(item)===resourceKey(target)).length;
  }
  return {
   options:{items:queueItems(items,container)},target,occurrence,shuffle,
   plan:page.next?{next:page.next,seen:new Set(page.seen),deduplicate:!container,keys:new Set(items.map(resourceKey)),container}:null
  };
 }
 async collectionSelection(item,existing,shuffle,current){
  const repeated=true;
  let page=existing;
  if(!page){
   page=freshPage();
   const path=resourcePath(item)+'/tracks';
   const response=await this.music.api.music(path,{limit:PAGE_SIZE});current();
   page.seen.add(path);applyPage(page,response?.data,TRACK_TYPES,false,repeated);
  }
  // Skip unavailable first pages without truncating a long playlist at 50 items.
  while(!page.rows.some(playable)&&page.next){
   const path=page.next,response=await this.music.api.music(path);current();
   page.seen.add(path);applyPage(page,response?.data,TRACK_TYPES,true,repeated);
  }
  return this.queueSelection(page,null,shuffle,item);
 }
 async start(selection,canOpen=()=>true){
  if(!this.connected||!this.music?.isAuthorized||!this.ready)throw new Error('Connect Apple Music first.');
  if(this.busy)throw new Error('Wait for Apple Music to finish changing.');
  const previousPlayback=this.playbackGeneration,playback=++this.playbackGeneration;
  // An old metadata page must not leave a loading lock behind when an attempted
  // replacement fails and the previous queue is kept.
  this.queueRequest++;this.queueLoading=false;
  let replacing=false;
  return this.execute(async generation=>{
   const current=()=>{
    this.assert(generation);
    if(playback!==this.playbackGeneration||!canOpen()||!this.music.isAuthorized)throw canceled();
   };
   const chosen=await selection(generation,current);current();
   const options=chosen.options||chosen;
   await this.adapter.beforePlay();current();
   await this.adapter.broadcast?.('appleMusic');current();
   replacing=true;
   const queue=await this.music.setQueue(options);current();
   if(!queue||!Array.isArray(queue.items)||!queue.items.length)throw new Error('MusicKit did not create a playable queue.');
   if(this.sdk?.PlayerShuffleMode)this.music.shuffleMode=chosen.shuffle?this.sdk.PlayerShuffleMode.songs:this.sdk.PlayerShuffleMode.off;
   this.queuePlan=chosen.plan||null;this.queueProblem='';this.queueVisible=50;this.queueRequest++;this.queueLoading=false;
   this.hasPlayback=true;this.notify();
   if(chosen.target){
    const matching=queue.items.map((item,index)=>({item,index})).filter(value=>
     value.item.id===chosen.target.id||value.item.attributes?.playParams?.id===chosen.target.id);
    const selected=matching[chosen.occurrence||0];
    if(!selected)throw new Error('The selected song is unavailable in this queue.');
    await this.music.changeToMediaAtIndex(selected.index);
   }else await this.music.play();
   current();
  },'Apple Music could not play this selection. Check your subscription and browser support, then press Play to retry.')
   .then(()=>{this.extendQueue().catch(()=>{});})
   .catch(async error=>{
    if(playback===this.playbackGeneration){
     if(replacing)await this.stop();
     else{this.playbackGeneration=previousPlayback;this.extendQueue().catch(()=>{});}
    }
    throw error;
   });
 }
 async extendQueue(force=false){
  const plan=this.queuePlan,items=this.music?.queue?.items;
  if(!plan?.next||this.queueLoading||this.busy||!this.ready||!this.connected||!this.music?.isAuthorized||!this.hasPlayback||!Array.isArray(items))return;
  const position=Math.max(0,Number(this.music.queue.position)||0);
  if(!force&&items.length-position>10)return;
  const generation=this.generation,playback=this.playbackGeneration,request=++this.queueRequest,path=plan.next;
  const current=()=>{
   this.assert(generation);
   if(playback!==this.playbackGeneration||this.queuePlan!==plan||request!==this.queueRequest||!this.hasPlayback||!this.music.isAuthorized)throw canceled();
  };
  this.queueLoading=true;this.queueProblem='';this.notify();
  let added=false;
  try{
   const response=await this.music.api.music(path);current();
   const value=responsePage(response?.data,['songs','library-songs']);
   if(!Array.isArray(value.data))throw new Error('Invalid queue page.');
   const seen=new Set(plan.keys);
   const rows=value.data.filter(playable).filter(item=>{
    if(!plan.deduplicate)return true;
    const key=resourceKey(item);if(seen.has(key))return false;seen.add(key);return true;
   });
   const next=nextPage(value.next);
   if(value.next&&(!next||plan.seen.has(next)||next===path))throw new Error('Invalid queue continuation.');
   if(rows.length){
    await this.schedule(async()=>{current();await this.music.playLater({items:queueItems(rows,plan.container)});current();});
    added=true;
   }
   current();rows.forEach(item=>plan.keys.add(resourceKey(item)));
   plan.seen.add(path);plan.next=next;
  }catch(error){
   if(this.current(generation)&&playback===this.playbackGeneration&&request===this.queueRequest&&error?.name!=='AbortError')
    this.queueProblem='More songs could not be added. The current queue can keep playing; choose Retry queue loading.';
  }finally{
   if(this.current(generation)&&playback===this.playbackGeneration&&request===this.queueRequest){
    this.queueLoading=false;this.notify();
    if(!added&&!this.queueProblem&&plan.next)queueMicrotask(()=>this.extendQueue().catch(()=>{}));
   }
  }
 }
 addToQueue(item,next=false){
  if(!this.known(item)||!playable(item)||!this.hasPlayback||!this.ready)return Promise.reject(canceled());
  const playback=this.playbackGeneration;
  return this.execute(async generation=>{
   if(playback!==this.playbackGeneration||!this.music.isAuthorized)throw canceled();
   await this.music[next?'playNext':'playLater']({items:[item]});
   this.assert(generation);
   if(playback!==this.playbackGeneration)throw canceled();
   this.notify();
  },'This song could not be added to the queue. Try again.');
 }
 async control(action,value){
  if(!this.music||!this.hasPlayback)return;
  if(action==='pause'){
   const generation=this.generation,music=this.music;
   return this.schedule(async()=>{this.assert(generation);await music.pause();this.assert(generation);});
  }
  if(!this.connected||!this.music.isAuthorized||!this.ready)return;
  const playback=this.playbackGeneration;
  return this.execute(async generation=>{
   const current=()=>{this.assert(generation);if(playback!==this.playbackGeneration||!this.music.isAuthorized)throw canceled();};
   current();
   if(action==='play'||action==='index'){
    if(action==='index'&&(!Number.isInteger(value?.index)||this.music.queue?.items?.[value.index]!==value.item))throw canceled();
    await this.adapter.beforePlay();current();
    await this.adapter.broadcast?.('appleMusic');current();
    if(action==='index')await this.music.changeToMediaAtIndex(value.index);
    else await this.music.play();
   }else if(action==='next')await this.music.skipToNextItem();
   else if(action==='previous')await this.music.skipToPreviousItem();
   else if(action==='seek'&&Number.isFinite(value))await this.music.seekToTime(Math.max(0,value));
   else if(action==='shuffle'&&this.sdk?.PlayerShuffleMode){
    const mode=this.sdk.PlayerShuffleMode;
    this.music.shuffleMode=this.music.shuffleMode===mode.songs?mode.off:mode.songs;
   }else if(action==='repeat'&&this.sdk?.PlayerRepeatMode){
    const mode=this.sdk.PlayerRepeatMode;
    this.music.repeatMode=this.music.repeatMode===mode.all?mode.one:this.music.repeatMode===mode.one?mode.none:mode.all;
   }else if(action==='volume'&&Number.isFinite(value))this.music.volume=Math.min(1,Math.max(0,value));
   current();this.notify();
  },'Apple Music could not complete that playback action. Please try again.');
 }
 ownRetirement(result){
  const serial=++this.retirementSerial;this.retiring=true;this.retirementFailed=false;this.retirement=result;
  result.then(()=>{
   if(serial===this.retirementSerial){this.retiring=false;this.retirementFailed=false;this.notify();}
  },()=>{
   if(serial===this.retirementSerial){
    this.retiring=false;this.retirementFailed=true;
    this.problem='Apple Music cleanup could not be confirmed. Reload this page before connecting or starting another player.';
    this.notify();
   }
  });
  return result;
 }

 stop(){
  this.playbackGeneration++;this.hasPlayback=false;this.queuePlan=null;this.queueRequest++;this.queueLoading=false;this.queueProblem='';this.notify();
  const music=this.music;
  const immediate=music?quiet(()=>music.stop()):Promise.resolve();
  // The immediate promise is also owned: it cannot outlive this retirement.
  this.ownRetirement(this.schedule(async()=>{await immediate;await clearPlayer(this.music||music);}));
  this.retirement.catch(()=>{});
  return this.retirement;
 }
 retire(){
  this.generation++;this.playbackGeneration++;this.searchGeneration++;
  clearTimeout(this.timer);this.timer=null;this.ready=false;this.connected=false;this.busy=false;this.loading=false;
  this.clearBrowse();this.query='';this.source='library';this.hasPlayback=false;this.requested=null;this.problem='';
  this.queuePlan=null;this.queueRequest++;this.queueLoading=false;this.queueProblem='';
  const music=this.music;this.removeListeners();
  const immediate=music?Promise.all([quiet(()=>music.stop()),quiet(()=>music.unauthorize())]):Promise.resolve();
  // Finish every old command, then clear any late playback or authorization.
  // A failed stop/queue clear still attempts unauthorize and rejects the barrier.
  this.ownRetirement(this.schedule(async()=>{await immediate;await clearPlayer(this.music||music,true);}));
  this.retirement.catch(()=>{});
  return this.retirement;
 }
 async disconnect(){
  const cleanup=this.retire(),generation=this.generation;this.notify();
  try{await cleanup;}
  catch(_){if(generation!==this.generation)return;this.problem='Apple Music stopped locally, but disconnect could not be confirmed. Reload before connecting again.';this.notify();}
 }
 destroy(){this.boundKey=undefined;return this.retire();}
 invoke(operation){
  const generation=this.generation;
  Promise.resolve().then(()=>{this.assert(generation);return operation();}).catch(error=>{
   if(this.current(generation)&&error?.name!=='AbortError'&&!this.problem){this.problem='Apple Music could not complete that action. Try again.';this.notify();}
  });
 }
 button(text,operation,className=''){
  const button=element('button',text,className);button.type='button';button.onclick=()=>this.invoke(operation);return button;
 }
 renderPanel(){
  const panel=element('section',undefined,'apple-music-panel');
  panel.setAttribute('aria-label','Apple Music');
  panel.append(element('p','Your library, albums, artists and playlists. Apple handles account authorization and streaming.','secondary'));
  const context=this.context();
  if(!context.available){
   panel.append(element('h2','Listen with Apple Music'),element('p',context.reason||'Connect and sign in to a Bluefin server to use Apple Music in this browser.','notice'));
   const link=element('a','Open Apple Music');link.href='https://music.apple.com/';link.target='_blank';link.rel='noopener noreferrer';panel.append(link);
   return panel;
  }
  const controls=element('div',undefined,'actions');
  if(!this.ready||this.expiry<=Date.now()/1000+60){
   const prepare=this.button(this.busy?'Preparing Apple Music…':this.expiry?'Renew Apple Music':'Prepare Apple Music',()=>this.reconnect(),'primary');
   prepare.disabled=this.busy||this.retiring;controls.append(prepare);
  }else if(!this.connected){
   const connect=this.button(this.busy?'Connecting…':'Connect Apple Music',()=>this.connect(),'primary');
   connect.disabled=this.busy||this.retiring||this.retirementFailed;
   // This one callback intentionally opens Apple's prepared authorization UI
   // directly in the click gesture; all subsequent work remains on its barrier.
   connect.onclick=()=>{
    const generation=this.generation;
    this.connect().catch(error=>{
     if(this.current(generation)&&error?.name!=='AbortError'&&!this.problem){this.problem='Apple Music could not connect. Try again.';this.notify();}
    });
   };
   controls.append(connect);
  }
  if(this.connected){
   controls.append(element('span','Apple Music permission approved','secondary'));
   controls.append(this.button('Disconnect',()=>this.disconnect(),'plain'));
  }else if(this.busy)controls.append(this.button('Cancel',()=>this.disconnect(),'plain'));
  panel.append(controls);
  if(this.problem){const status=element('p',this.problem,'notice');status.setAttribute('role','status');panel.append(status);}
  if(this.requested){
   const chosen=this.requested,section=element('section',undefined,'apple-music-selection');
   section.append(element('h3','Selected Apple Music title'));
   const play=this.button('Play in Bluefin',()=>this.playURL(chosen.raw,chosen.canOpen),'primary');
   play.disabled=!this.connected||!this.ready||this.busy||!chosen.canOpen();section.append(play);
   if(!this.connected)section.append(element('p','Connect Apple Music above, then play this title.','secondary'));
   const link=element('a','Open in Apple Music');link.href=chosen.raw;link.target='_blank';link.rel='noopener noreferrer';section.append(link);panel.append(section);
  }
  if(this.connected){
   if(this.detail)panel.append(this.renderDetail());
   else panel.append(this.renderBrowse());
  }else if(!this.busy){
   panel.append(element('h2','Your music, ready to explore'),
    element('p','Prepare Apple Music, then choose Connect Apple Music to approve access. Your real library loads after approval.','secondary'));
  }
  if(this.hasPlayback)panel.append(this.renderPlayer());
  panel.append(element('p','Account permission and playback availability are separate. Apple checks your subscription, region and browser when you play; previews may be offered when full playback is unavailable.','secondary'),
   element('p','Library information stays in this browser session. Disconnect stops playback and clears it.','secondary'));
  return panel;
 }
 renderBrowse(){
  const content=element('div'),form=element('form',undefined,'apple-music-search');
  const label=element('label','Browse'),select=element('select');
  for(const [value,name]of [['library','Your Library'],['catalog','Apple Music Catalog']]){
   const option=element('option',name);option.value=value;option.selected=this.source===value;select.append(option);
  }
  select.disabled=!this.ready;
  select.onchange=()=>{this.source=select.value;this.query='';this.search().catch(()=>{});};
  label.append(select);
  const search=element('input');search.type='search';search.placeholder=this.source==='library'?'Search your library':'Search Apple Music';
  search.setAttribute('aria-label',search.placeholder);search.maxLength=512;search.value=this.query;
  search.oninput=()=>{this.query=search.value;};
  const submit=element('button','Search');submit.type='submit';submit.disabled=this.loading||!this.ready;
  const refresh=this.button('Refresh',()=>this.search(),'plain');refresh.disabled=this.loading||!this.ready;
  form.onsubmit=event=>{event.preventDefault();this.search().catch(()=>{});};
  form.append(label,search,submit,refresh);content.append(form);
  const nav=element('nav',undefined,'apple-music-categories');nav.setAttribute('aria-label','Apple Music sections');
  for(const [kind,title]of [['',this.source==='library'?'Library':'Browse'],...KINDS.map(kind=>[kind,TITLES[kind]])]){
   const button=this.button(title,()=>this.showCategory(kind),this.category===kind?'active':'');
   button.setAttribute('aria-pressed',String(this.category===kind));if(this.category===kind)button.setAttribute('aria-current','page');nav.append(button);
  }
  content.append(nav);
  for(const kind of this.category?[this.category]:KINDS)content.append(this.renderSection(kind,!this.category));
  const allLoaded=KINDS.every(kind=>this.sections[kind].loaded&&!this.sections[kind].loading);
  const allEmpty=KINDS.every(kind=>!this.sections[kind].rows.length&&!this.sections[kind].error);
  if(allLoaded&&allEmpty&&this.source==='library'&&!this.query.trim()){
   const empty=element('section',undefined,'apple-music-section');
   empty.append(element('h3','Your library is empty here'),
    element('p','Check the Apple Music account and Sync Library setting in the Music app. You can browse the catalog while your library becomes available.','secondary'),
    this.button('Browse Apple Music',()=>{this.source='catalog';this.query='';return this.search();},'primary'));
   content.append(empty);
  }
  return content;
 }
 renderSection(kind,preview=false){
  const page=this.sections[kind],section=element('section',undefined,'apple-music-section');
  const heading=element('div',undefined,'apple-music-section-heading');heading.append(element('h3',TITLES[kind]));
  if(preview&&page.rows.length)heading.append(this.button('Show all',()=>this.showCategory(kind),'plain'));
  section.append(heading);
  if(page.rows.length){
   const shown=preview?page.rows.slice(0,kind==='songs'?8:12):page.rows;
   if(kind==='songs'){
    const list=element('div',undefined,'apple-music-results');list.setAttribute('role','list');
    shown.forEach(item=>list.append(this.renderItemRow(item)));section.append(list);
   }else{
    const grid=element('div',undefined,'apple-music-library-grid');
    shown.forEach(item=>grid.append(this.renderCard(item)));section.append(grid);
   }
  }
  if(page.loading){const status=element('p','Loading '+kind+'…','loading');status.setAttribute('role','status');section.append(status);}
  if(page.error){
   const status=element('p',page.error,'notice');status.setAttribute('role','status');section.append(status);
   const retry=this.button('Retry '+kind,()=>this.retrySection(kind));retry.disabled=page.loading||!this.ready;section.append(retry);
  }else if(page.loaded&&!page.rows.length&&!page.loading){
   const text=this.source==='catalog'&&!this.query.trim()&&kind==='artists'?'Search Apple Music to find artists.':
    'No '+kind+' to show'+(this.query.trim()?' for this search.':' yet.');
   section.append(element('p',text,'secondary'));
  }
  if(!preview&&page.next){
   const more=this.button('Load more '+kind,()=>this.loadMore(kind));more.disabled=page.loading||!this.ready;section.append(more);
  }
  if(!preview&&page.rows.length)section.append(element('p',page.rows.length+' '+kind+' loaded'+(page.next?' · More available':''),'secondary'));
  return section;
 }
 renderArtwork(item,size=160){
  const url=artwork(item,size);if(!url)return null;
  const image=element('img');image.src=url;image.alt='';image.loading='lazy';image.referrerPolicy='no-referrer';image.width=image.height=size;return image;
 }
 renderCard(item){
  const card=this.button('',()=>this.openItem(item),'apple-music-card');
  card.setAttribute('aria-label','Open '+(item.attributes.name||'Apple Music item'));
  const image=this.renderArtwork(item,240);if(image)card.append(image);
  else{const placeholder=element('span','♫','apple-music-placeholder');placeholder.setAttribute('aria-hidden','true');card.append(placeholder);}
  card.append(element('strong',item.attributes.name||TITLES[resourceKind(item)]||'Apple Music'),
   element('small',item.attributes.artistName||item.attributes.curatorName||(resourceKind(item)==='artists'?'Artist':'Apple Music'),'secondary'));
  return card;
 }
 renderItemRow(item){
  const row=element('div',undefined,'apple-music-item-row');row.setAttribute('role','listitem');
  const image=this.renderArtwork(item,96);if(image){image.width=image.height=54;row.append(image);}
  const isSong=SONG_TYPES.includes(item.type),kind=resourceKind(item),name=item.attributes.name||'Apple Music item';
  const info=element('div',undefined,'grow');info.append(element('strong',name),element('small',item.attributes.artistName||item.attributes.curatorName||TITLES[kind]||'Apple Music','secondary'));
  if(isSong||kind){
   const primary=this.button('',()=>isSong?this.playItem(item):this.openItem(item),'plain grow');
   primary.append(info);primary.setAttribute('aria-label',(isSong?'Play ':'Open ')+name);
   primary.disabled=isSong&&(!playable(item)||this.busy||!this.ready);row.append(primary);
  }else row.append(info);
  if(!playable(item)&&isSong)info.append(element('small','Unavailable for playback','secondary'));
  const actions=element('div',undefined,'actions');
  if(isSong){
   const play=this.button('Play',()=>this.playItem(item));play.disabled=!playable(item)||this.busy||!this.ready;actions.append(play);
   if(this.hasPlayback&&playable(item)){
    const menu=element('details',undefined,'apple-music-item-menu'),summary=element('summary','More');
    summary.setAttribute('aria-label','More options for '+name);
    const next=this.button('Play Next',()=>this.addToQueue(item,true)),last=this.button('Add to Queue',()=>this.addToQueue(item,false));
    next.disabled=last.disabled=this.busy||!this.ready;menu.append(summary,next,last);actions.append(menu);
   }
  }
  const url=publicMusicURL(item);
  if(url){const link=element('a','Open in Apple Music');link.href=url;link.target='_blank';link.rel='noopener noreferrer';actions.append(link);}
  if(!isSong&&!kind)info.append(element('small','Video entries open in Apple Music.','secondary'));
  if(actions.childNodes.length)row.append(actions);
  return row;
 }
 renderDetail(){
  const detail=this.detail,page=detail.page,item=detail.item,content=element('article',undefined,'apple-music-detail');
  content.append(this.button('Back',()=>this.back(),'plain'));
  const header=element('header',undefined,'apple-music-detail-header'),image=this.renderArtwork(item,320);
  if(image)header.append(image);
  const info=element('div',undefined,'grow');info.append(element('h2',item.attributes.name||TITLES[detail.kind]),
   element('p',item.attributes.artistName||item.attributes.curatorName||(detail.kind==='artists'?'Artist':'Apple Music'),'secondary'));
  const description=item.attributes.description?.standard||item.attributes.description?.short;
  if(typeof description==='string')info.append(element('p',description));
  const actions=element('div',undefined,'actions');
  if(detail.kind!=='artists'){
   const play=this.button('Play',()=>this.playCollection(item,false),'primary');
   const shuffle=this.button('Shuffle',()=>this.playCollection(item,true));
   play.disabled=this.busy||!this.ready;shuffle.disabled=play.disabled||!this.sdk?.PlayerShuffleMode;
   actions.append(play,shuffle);
  }
  const url=publicMusicURL(item);
  if(url){const link=element('a','Open in Apple Music');link.href=url;link.target='_blank';link.rel='noopener noreferrer';actions.append(link);}
  info.append(actions);header.append(info);content.append(header);
  content.append(element('h3',detail.kind==='artists'?'Albums':'Tracks'));
  if(detail.kind==='artists'){
   const grid=element('div',undefined,'apple-music-library-grid');page.rows.forEach(row=>grid.append(this.renderCard(row)));content.append(grid);
  }else{
   const list=element('div',undefined,'apple-music-results');list.setAttribute('role','list');
   page.rows.forEach(row=>list.append(this.renderItemRow(row)));content.append(list);
  }
  if(page.loading){const status=element('p','Loading '+detail.relationship+'…','loading');status.setAttribute('role','status');content.append(status);}
  if(page.error){
   const status=element('p',page.error,'notice');status.setAttribute('role','status');content.append(status);
   const retry=this.button('Retry',()=>this.loadDetail(page.failedAppend));retry.disabled=page.loading||!this.ready;content.append(retry);
  }else if(page.loaded&&!page.rows.length&&!page.loading)content.append(element('p','No '+detail.relationship+' are available here.','secondary'));
  if(page.next){const more=this.button('Load more '+detail.relationship,()=>this.loadDetail(true));more.disabled=page.loading||!this.ready;content.append(more);}
  return content;
 }
 renderPlayer(){
  const player=element('section',undefined,'apple-music-player'),item=this.music?.nowPlayingItem;
  const heading=element('div',undefined,'apple-music-now-playing'),image=this.renderArtwork(item,240);
  if(image)heading.append(image);
  const info=element('div',undefined,'grow');info.append(element('p','Now Playing','secondary'),
   element('h3',item?.attributes?.name||'Apple Music'),element('p',item?.attributes?.artistName||'','secondary'));
  heading.append(info);player.append(heading);
  const controls=element('div',undefined,'actions');
  for(const [label,action]of [['Previous','previous'],[this.music?.isPlaying?'Pause':'Play',this.music?.isPlaying?'pause':'play'],['Next','next']]){
   const button=this.button(label,()=>this.control(action));button.disabled=this.busy||(!this.ready&&action!=='pause');controls.append(button);
  }
  controls.append(this.button('Stop',()=>this.stop(),'plain'));
  if(this.sdk?.PlayerShuffleMode){
   const button=this.button('Shuffle',()=>this.control('shuffle'));
   button.setAttribute('aria-pressed',String(this.music.shuffleMode===this.sdk.PlayerShuffleMode.songs));button.disabled=this.busy||!this.ready;controls.append(button);
  }
  if(this.sdk?.PlayerRepeatMode){
   const mode=this.sdk.PlayerRepeatMode,label=this.music.repeatMode===mode.one?'One':this.music.repeatMode===mode.all?'All':'Off';
   const button=this.button('Repeat: '+label,()=>this.control('repeat'));button.disabled=this.busy||!this.ready;controls.append(button);
  }
  player.append(controls);
  const duration=Math.max(1,Number(this.music?.currentPlaybackDuration)||1),position=Math.max(0,Number(this.music?.currentPlaybackTime)||0);
  const seek=element('input');seek.type='range';seek.min='0';seek.max=String(duration);seek.step='1';seek.value=String(Math.min(duration,position));
  seek.setAttribute('data-apple-music-seek','');seek.setAttribute('aria-label','Apple Music playback position');seek.disabled=this.busy||!this.ready;
  seek.onchange=()=>this.invoke(()=>this.control('seek',Number(seek.value)));
  const clock=element('p',time(position)+' / '+time(duration),'secondary');clock.setAttribute('data-apple-music-time','');player.append(seek,clock);
  if(typeof this.music?.volume==='number'){
   const label=element('label','Volume'),volume=element('input');volume.type='range';volume.min='0';volume.max='1';volume.step='0.05';volume.value=String(this.music.volume);
   volume.setAttribute('aria-label','Apple Music volume');volume.onchange=()=>this.invoke(()=>this.control('volume',Number(volume.value)));label.append(volume);player.append(label);
  }
  if(this.queueLoading){const status=element('p','Adding more songs to the queue…','loading');status.setAttribute('role','status');player.append(status);}
  if(this.queueProblem){player.append(element('p',this.queueProblem,'notice'),this.button('Retry queue loading',()=>this.extendQueue(true)));}
  else if(this.queuePlan?.next)player.append(this.button('Load more into queue',()=>this.extendQueue(true),'plain'));
  const items=this.music?.queue?.items;
  if(Array.isArray(items)&&items.length){
   const start=Math.max(0,Number(this.music.queue.position)||0),list=element('div',undefined,'apple-music-queue');list.setAttribute('role','list');player.append(element('h3','Up Next'));
   items.slice(start,start+this.queueVisible).forEach((queued,offset)=>{
    const index=start+offset,row=element('div',undefined,'apple-music-item-row');row.setAttribute('role','listitem');
    if(index===start)row.setAttribute('aria-current','true');
    const button=this.button('',()=>this.control('index',{index,item:queued}),'plain grow');
    button.append(element('strong',queued.attributes?.name||'Apple Music'),element('small',queued.attributes?.artistName||'','secondary'));
    button.disabled=this.busy||!this.ready;row.append(button);list.append(row);
   });
   player.append(list);
   if(items.length>start+this.queueVisible)player.append(this.button('Show more queued songs',()=>{this.queueVisible+=50;this.notify();},'plain'));
  }
  return player;
 }

 renderMini(){
  if(!this.hasPlayback)return null;
  const mini=element('aside',undefined,'apple-music-mini');mini.setAttribute('aria-label','Apple Music Now Playing');
  const image=this.renderArtwork(this.music?.nowPlayingItem,96);if(image){image.width=image.height=44;mini.append(image);}
  mini.append(this.button(this.music?.nowPlayingItem?.attributes?.name||'Apple Music',()=>this.adapter.open(),'plain grow'));
  const pause=this.button(this.music?.isPlaying?'Pause':'Play',()=>this.control(this.music?.isPlaying?'pause':'play'));pause.disabled=this.busy||(!this.ready&&!this.music?.isPlaying);
  const next=this.button('Next',()=>this.control('next'));next.disabled=this.busy||!this.ready;
  mini.append(pause,next);return mini;
 }

 updateTime(){
  if(typeof document==='undefined')return;
  const duration=Math.max(1,Number(this.music?.currentPlaybackDuration)||1),position=Math.max(0,Number(this.music?.currentPlaybackTime)||0);
  for(const seek of document.querySelectorAll('[data-apple-music-seek]')){
   if(document.activeElement!==seek){seek.max=String(duration);seek.value=String(Math.min(duration,position));}
  }
  for(const clock of document.querySelectorAll('[data-apple-music-time]'))clock.textContent=time(position)+' / '+time(duration);
 }
}
const api={create:adapter=>new Controller(adapter),Controller,catalogReference,nextPage};
if(typeof module==='object'&&module.exports)module.exports=api;
else root.BluefinAppleMusic=Object.freeze(api);
})(typeof globalThis==='object'?globalThis:this);

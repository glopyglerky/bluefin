// Private, device-local library projection. Rust owns identity, search and ranking.
// Only explicitly supported library sources enter this index. No provider data is sent to AI.
(function(root){
'use strict';
const MAX_ITEMS=10000,MAX_BYTES=8*1024*1024,PAGE_SIZE=100,MAX_SOURCE_PAGES=400;
const KINDS=['track','album','artist','playlist'];
const APPLE={track:'songs',album:'albums',artist:'artists',playlist:'playlists'};
const PERSONAL={track:'Audio',album:'MusicAlbum',artist:'MusicArtist',playlist:'Playlist'};
const LABELS={track:'Songs',album:'Albums',artist:'Artists',playlist:'Playlists'};
const PROVIDERS={appleMusic:'Apple Music',personalLibrary:'Your server library',fileImport:'On this device'};
function canceled(){return Object.assign(Error('The library account or source changed.'),{name:'AbortError'});}
function clean(value,max=240){return typeof value==='string'?value.replace(/[\u0000-\u001f\u007f]/g,'').trim().slice(0,max):'';}
function validId(value){return typeof value==='string'&&/^[A-Za-z0-9._:-]{1,200}$/.test(value);}
function names(values){const seen=new Set();return (Array.isArray(values)?values:[]).map(value=>clean(value,120)).filter(value=>{const key=value.toLowerCase().replace(/\s+/g,' ');if(!value||seen.has(key))return false;seen.add(key);return true;}).slice(0,16);}
function isrc(value){const result=clean(value,20).replace(/-/g,'').toUpperCase();return /^[A-Z]{2}[A-Z0-9]{3}[0-9]{7}$/.test(result)?result:undefined;}
function year(value){const n=typeof value==='number'?value:Number(String(value||'').slice(0,4));return Number.isInteger(n)&&n>=1000&&n<=3000?n:undefined;}
function duration(value){return Number.isSafeInteger(value)&&value>0&&value<=86400000?value:undefined;}
function sourceKey(source){return JSON.stringify([source.provider,source.account,source.id]);}
function uuid(value){return typeof value==='string'&&/^[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$/i.test(value);}
// Identity-bearing text is validated without truncation or character deletion.
function exactText(value,limit,required=false){
 if(value===undefined||value===null){if(required)throw Error('Missing music metadata');return undefined;}
 if(typeof value!=='string'||/[\u0000-\u001f\u007f]/.test(value)||new TextEncoder().encode(value).length>limit)throw Error('Unsupported music metadata');
 const result=value.trim();if(!result){if(required)throw Error('Missing music metadata');return undefined;}return result;
}
function exactNames(value,limit=16,bytes=512){
 if(value===undefined||value===null)return [];
 if(!Array.isArray(value)||value.length>limit)throw Error('Unsupported music metadata');
 return value.map(item=>exactText(item,bytes,true));
}
function optionalYear(value){
 if(value===undefined||value===null||value==='')return undefined;
 const result=year(value);if(result===undefined)throw Error('Unsupported music year');return result;
}
function optionalDuration(value){
 if(value===undefined||value===null)return undefined;
 const result=duration(value);if(result===undefined)throw Error('Unsupported music duration');return result;
}
function optionalIsrc(value){
 if(value===undefined||value===null||value==='')return undefined;
 if(typeof value!=='string'||value.length>32)throw Error('Unsupported recording identity');
 const result=isrc(value);if(!result)throw Error('Unsupported recording identity');return result;
}
function personalObservation(item,account){
 try{
  const kind=Object.keys(PERSONAL).find(key=>PERSONAL[key]===item?.Type);
  if(!kind||!validId(item?.Id))return null;
  if(kind==='playlist'&&item.MediaType!=='Audio'&&item.PlaylistMediaType!=='Audio')return null;
  const ids=new Map(Object.entries(item.ProviderIds||{}).map(([key,value])=>[key.toLowerCase(),value])),identities=[];
  const permitted={artist:[['musicbrainzArtist',['musicbrainzartist']]],album:[['musicbrainzRelease',['musicbrainzalbum']],['musicbrainzReleaseGroup',['musicbrainzreleasegroup']]],track:[['musicbrainzRecording',['musicbrainzrecording']]],playlist:[]};
  for(const [namespace,keys]of permitted[kind]){
   const values=Array.from(new Set(keys.map(key=>ids.get(key)).filter(uuid).map(value=>value.toLowerCase())));
   if(values.length>1)return null;
   if(values.length&&values[0]!=='00000000-0000-0000-0000-000000000000')identities.push({namespace,id:values[0]});
  }
  const apple=ids.get('applemusic');
  if(typeof apple==='string'&&(kind==='playlist'?/^pl\.[A-Za-z0-9.-]{1,124}$/.test(apple):/^[1-9][0-9]{0,19}$/.test(apple)))identities.push({namespace:'appleMusicCatalog',id:apple});
  const observation={kind,source:{provider:'personalLibrary',account:exactText(account,512,true),id:item.Type+':'+item.Id},
   title:exactText(item.Name,1024,true),artists:kind==='artist'?[]:exactNames(item.Artists||(item.ArtistItems||[]).map(row=>row.Name)),
   identities,genres:exactNames(item.Genres,32,128),available:item.IsMissing!==true&&item.IsPlaceHolder!==true};
  if(kind==='track'){
   observation.album=exactText(item.Album,1024);observation.isrc=optionalIsrc(ids.get('isrc'));
   if(item.RunTimeTicks!==undefined&&item.RunTimeTicks!==null){
    const ticks=Number(item.RunTimeTicks);if(!Number.isSafeInteger(ticks)||ticks<=0)throw Error('Unsupported music duration');
    observation.durationMs=optionalDuration(Math.round(ticks/10000));
   }
   if(typeof item.IsExplicit==='boolean')observation.explicit=item.IsExplicit;
  }
  observation.year=optionalYear(item.ProductionYear);observation.version=exactText(item.VersionName,1024);
  return observation;
 }catch(_){return null;}
}
function appleObservation(item,account){
 try{
  const kind=Object.keys(APPLE).find(key=>'library-'+APPLE[key]===item?.type),a=item?.attributes;
  if(!kind||!validId(item?.id)||!a)return null;
  const catalog=(item.relationships?.catalog?.data||[]).find(row=>row.type===APPLE[kind]&&validId(row.id));
  const catalogId=catalog?.id||a.playParams?.catalogId||(kind==='playlist'?a.playParams?.globalId:null),identities=[];
  if(typeof catalogId==='string'&&(kind==='playlist'?/^pl\.[A-Za-z0-9.-]{1,124}$/.test(catalogId):/^[1-9][0-9]{0,19}$/.test(catalogId)))identities.push({namespace:'appleMusicCatalog',id:catalogId});
  const details=catalog?.attributes||{},artist=a.artistName||details.artistName;
  return {kind,source:{provider:'appleMusic',account:exactText(account,512,true),id:item.type+':'+item.id},
   title:exactText(a.name,1024,true),artists:kind==='artist'||!artist?[]:exactNames([artist]),
   album:kind==='track'?exactText(a.albumName||details.albumName,1024):undefined,identities,
   isrc:kind==='track'?optionalIsrc(a.isrc||details.isrc):undefined,durationMs:kind==='track'?optionalDuration(a.durationInMillis??details.durationInMillis):undefined,
   explicit:a.contentRating==='explicit'?true:a.contentRating==='clean'?false:undefined,year:optionalYear(a.releaseDate||details.releaseDate),
   genres:exactNames(a.genreNames||details.genreNames,32,128),available:kind==='artist'||!!a.playParams};
 }catch(_){return null;}
}
function fileObservation(item,account){
 try{
  if(!validId(item?.id))return null;
  return {kind:'track',source:{provider:'fileImport',account:exactText(account,512,true),id:item.id},title:exactText(item.title,1024,true),
   artists:[],identities:[],genres:[],durationMs:item.durationSeconds?optionalDuration(Math.round(Number(item.durationSeconds)*1000)):undefined,available:true};
 }catch(_){return null;}
}
function applePage(raw,kind){
 if(typeof raw!=='string'||raw.length>4096||!raw.startsWith('/v1/me/library/')||raw.includes('\\'))return null;
 try{const u=new URL(raw,'https://api.music.apple.com');return !u.hash&&!u.username&&!u.password&&u.origin==='https://api.music.apple.com'&&u.pathname==='/v1/me/library/'+APPLE[kind]?u.pathname+u.search:null;}catch(_){return null;}
}
function element(tag,text,className){const node=document.createElement(tag);if(text!==undefined)node.textContent=String(text);if(className)node.className=className;return node;}
function nowDay(){return Math.floor(Date.now()/86400000);}
class Controller{
 constructor(options){
  this.options=options;this.engine=null;this.contextKey=null;this.contextEpoch=null;this.generation=0;this.busy=false;this.destroyed=false;
  this.observations=new Map();this.resources=new Map();this.cursors=new Map();this.revision=null;this.summary=null;this.items=[];this.total=0;this.hasMore=false;
  this.query='';this.kind='';this.offset=0;this.expanded=null;this.problem='';this.unavailable='';this.sourceErrors=[];this.skipped=0;this.atLimit=false;
  this.historyEnabled=false;this.signals=new Map();this.recommended=[];this.reasons=new Map();this.notificationPending=false;this.appleMusic=null;this.appleGeneration=null;this.appleConnected=false;this.localLoaded=false;this.localOverflow=false;this.sourceRows=0;this.sourcePages=0;this.active=false;this.automaticPaused=false;this.loadTimer=null;
  this.listener=event=>{if(event.key===this.historyKey){this.loadHistory();this.recommend();this.notify();}};
  root.addEventListener?.('storage',this.listener);
  this.visibilityListener=()=>{if(root.document?.visibilityState==='hidden')this.suspendLoading();else {this.scheduleMore();this.notify();}};
  root.document?.addEventListener?.('visibilitychange',this.visibilityListener);
 }
 context(){return this.options.context();}
 notify(){if(this.notificationPending||this.destroyed)return;this.notificationPending=true;queueMicrotask(()=>{this.notificationPending=false;if(!this.destroyed)this.options.changed?.();});}
 current(generation){const context=this.context();return !this.destroyed&&generation===this.generation&&context.available&&context.key===this.contextKey&&context.epoch===this.contextEpoch;}
 assert(generation){if(!this.current(generation))throw canceled();}
 clearEngine(){if(this.engine&&this.contextKey){try{this.engine.webMusicLibraryClear(JSON.stringify({context:this.contextKey}));}catch(_){}}}
 cancelScheduled(){if(this.loadTimer!==null){(this.options.cancelSchedule||clearTimeout)(this.loadTimer);this.loadTimer=null;}}
 suspendLoading(){this.cancelScheduled();if(this.busy){this.generation++;this.controller?.abort();this.controller=null;this.busy=false;}}
 setActive(active){this.active=!!active;if(!this.active)this.suspendLoading();else this.scheduleMore();}
 scheduleMore(){
  if(!this.active||this.automaticPaused||this.busy||this.loadTimer!==null||!this.revision||!this.incomplete||this.atLimit||this.sourceErrors.length||this.problem||this.unavailable||root.document?.visibilityState==='hidden')return;
  this.loadTimer=(this.options.schedule||setTimeout)(async()=>{
   this.loadTimer=null;
   if(!this.active||this.automaticPaused||root.document?.visibilityState==='hidden')return;
   try{await this.loadMore();}catch(_){/* The current operation owns its visible error. */}
  },250);
 }
 pauseAutomatic(){this.automaticPaused=true;this.suspendLoading();this.notify();}
 resumeAutomatic(){this.automaticPaused=false;if(this.busy)return;return this.loadMore().catch(()=>{});}
 reset(){
  this.cancelScheduled();this.generation++;this.controller?.abort();this.controller=null;this.busy=false;this.clearEngine();this.localLoaded=false;this.localOverflow=false;this.sourceRows=0;this.sourcePages=0;
  this.observations.clear();this.resources.clear();this.cursors.clear();this.revision=null;this.summary=null;this.items=[];this.total=0;this.hasMore=false;
  this.offset=0;this.expanded=null;this.sourceErrors=[];this.skipped=0;this.atLimit=false;this.recommended=[];this.reasons.clear();this.problem='';
 }
 bind(){
  const context=this.context(),apple=this.options.apple?.(),connected=!!(apple?.connected&&apple?.ready&&apple?.music?.isAuthorized);
  const local=this.options.local?.(),localSignature=JSON.stringify([local?.catalogId,(local?.items||[]).map(item=>[item.id,item.title,item.durationSeconds])]);
  const localChanged=localSignature!==this.localSignature;
  const accountChanged=context.key!==this.contextKey||context.epoch!==this.contextEpoch;
  const appleChanged=connected!==this.appleConnected||apple?.generation!==this.appleGeneration||(connected&&apple.music!==this.appleMusic);
  if(accountChanged){
   this.reset();this.contextKey=context.key;this.contextEpoch=context.epoch;this.query='';this.kind='';this.unavailable='';
   this.historyKey='bluefin.music-library.history.v1:'+encodeURIComponent((this.options.instanceKey||'')+'|'+context.key);this.loadHistory();
  }else if(appleChanged){
   this.reset();
   // Opaque entity history from a retired provider cannot be attributed to its next account.
   this.eraseHistory(false);this.notify();
  }else if(localChanged){this.reset();this.notify();}
  this.localSignature=localSignature;this.localSnapshot=local;
  this.appleConnected=connected;this.appleGeneration=apple?.generation;this.appleMusic=connected?apple.music:null;
  if(accountChanged||appleChanged)this.appleAccount=connected?'apple-'+(this.options.crypto||root.crypto).randomUUID():null;
  if(!context.available&&this.revision)this.reset();
 }
 call(operation,body){
  if(!this.engine||typeof this.engine['webMusicLibrary'+operation]!=='function')throw Error('The local library engine is unavailable. Browse a source below.');
  const text=JSON.stringify(body);if(new TextEncoder().encode(text).length>MAX_BYTES)throw Error('This library batch exceeds the local index limit.');
  const result=this.engine['webMusicLibrary'+operation](text);
  return typeof result==='string'?JSON.parse(result):result;
 }
 async prepare(){
  this.bind();if(!this.context().available||this.busy||this.automaticPaused||root.document?.visibilityState==='hidden')return;
  if(this.revision)return;
  return this.loadMore();
 }
 async loadMore(refresh=false){
  this.bind();if(this.busy||!this.context().available)return;
  if(refresh){this.reset();this.automaticPaused=false;}
  const generation=this.generation;this.busy=true;this.problem='';this.sourceErrors=[];this.notify();
  const controller=this.controller=new AbortController();
  try{
   if(!this.engine){
    try{
     const engine=await this.options.engine();this.assert(generation);
     for(const name of ['Replace','Page','Search','Recommend','Clear'])if(typeof engine?.['webMusicLibrary'+name]!=='function')throw Error('Missing library engine');
     this.engine=engine;this.unavailable='';
    }catch(error){this.assert(generation);this.unavailable='Local unified search is unavailable in this browser. You can still browse each library below. No library data was sent to another server.';return;}
   }
   const local=this.localSnapshot;
   if(!this.localLoaded){
    this.localOverflow=(local?.items||[]).length>MAX_ITEMS;
    for(const resource of (local?.items||[]).slice(0,MAX_ITEMS)){
     const observation=fileObservation(resource,local.catalogId||'device');if(!observation){this.skipped++;continue;}
     const key=sourceKey(observation.source);this.observations.set(key,observation);this.resources.set(key,resource);
    }
    this.localLoaded=true;
   }
   const jobs=[];
   if(typeof this.options.personal==='function')for(const kind of KINDS)jobs.push({provider:'personalLibrary',kind});
   if(this.appleConnected)for(const kind of KINDS)jobs.push({provider:'appleMusic',kind});
   const remaining=Math.max(0,MAX_ITEMS-this.observations.size),unfinished=()=>jobs.some(job=>!this.cursors.get(job.provider+':'+job.kind)?.done);
   // Reserve a full bounded page for each request, including malformed or skipped metadata.
   const capacity=Math.min(Math.ceil(remaining/PAGE_SIZE),Math.floor((MAX_ITEMS-this.sourceRows)/PAGE_SIZE),MAX_SOURCE_PAGES-this.sourcePages);
   const active=jobs.filter(job=>!this.cursors.get(job.provider+':'+job.kind)?.done).slice(0,Math.max(0,capacity));
   if(!active.length){this.atLimit=this.localOverflow||unfinished();this.publish();return;}
   this.sourcePages+=active.length;
   const pages=await Promise.allSettled(active.map(job=>this.fetchPage(job,generation,controller.signal)));
   this.assert(generation);
   for(let i=0;i<pages.length;i++){
    const result=pages[i],job=active[i];
    if(result.status==='rejected'){
     if(result.reason?.name==='AbortError')throw result.reason;
     this.sourceErrors.push(PROVIDERS[job.provider]+' '+LABELS[job.kind].toLowerCase()+' could not refresh. Try loading more again.');continue;
    }
    const page=result.value;this.sourceRows+=page.rows.length+page.skipped;this.cursors.set(job.provider+':'+job.kind,page.cursor);
    for(const {observation,resource}of page.rows){
     const key=sourceKey(observation.source);if(this.observations.size>=MAX_ITEMS&&!this.observations.has(key)){this.atLimit=true;break;}
     this.observations.set(key,observation);this.resources.set(key,resource);
    }
    this.skipped+=page.skipped;
   }
   this.assert(generation);this.atLimit=this.localOverflow||unfinished()&&(this.observations.size>=MAX_ITEMS||MAX_ITEMS-this.sourceRows<PAGE_SIZE||this.sourcePages>=MAX_SOURCE_PAGES);this.publish();
  }catch(error){if(this.current(generation)&&error?.name!=='AbortError')this.problem=String(error.message||error);throw error;}
  finally{if(this.current(generation)){this.busy=false;this.controller=null;this.notify();this.scheduleMore();}}
 }
 async fetchPage(job,generation,signal){
  const key=job.provider+':'+job.kind,previous=this.cursors.get(key)||{offset:0,next:null,seen:[]};
  let raw,next=null,done=false,total=null;
  if(job.provider==='personalLibrary'){
   const reply=await this.options.personal({kind:job.kind,offset:previous.offset,limit:PAGE_SIZE,signal});this.assert(generation);
   if(!Array.isArray(reply?.Items)||reply.Items.length>PAGE_SIZE||!Number.isSafeInteger(reply.TotalRecordCount)||reply.TotalRecordCount<0)throw Error('The server returned an incomplete library page.');
   raw=reply.Items;total=reply.TotalRecordCount;
   if(!raw.length&&previous.offset<total)throw Error('The server did not return the expected library page.');
   done=previous.offset+raw.length>=total;
  }else{
   const apple=this.options.apple?.(),music=this.appleMusic,account=this.appleAccount;
   if(!this.appleConnected||apple?.generation!==this.appleGeneration||apple?.music!==music)throw canceled();
   const path=previous.next||'/v1/me/library/'+APPLE[job.kind],query=previous.next?{}:{limit:PAGE_SIZE,include:'catalog'};
   let timer;const timeout=new Promise((_,reject)=>{timer=setTimeout(()=>reject(Error('Apple Music did not respond in time.')),20000);});
   let reply;try{reply=await Promise.race([music.api.music(path,query),timeout]);}finally{clearTimeout(timer);}
   this.assert(generation);if(this.options.apple?.()?.music!==music||this.appleAccount!==account||!music.isAuthorized)throw canceled();
   const value=reply?.data;if(!Array.isArray(value?.data)||value.data.length>PAGE_SIZE)throw Error('Apple Music returned an incomplete library page.');
   raw=value.data;next=value.next?applePage(value.next,job.kind):null;
   if(value.next&&(!next||previous.seen.includes(next)))throw Error('Apple Music returned an unexpected library page.');
   done=!next;total=Number.isSafeInteger(value.meta?.total)?value.meta.total:null;
   if(next&&!raw.length)throw Error('Apple Music returned an empty page before the library finished.');
  }
  const rows=[],seenSources=new Set();let skipped=0;
  for(const resource of raw){
   const observation=job.provider==='personalLibrary'?personalObservation(resource,this.context().account):appleObservation(resource,this.appleAccount);
   if(!observation||observation.kind!==job.kind){skipped++;continue;}
   const source=sourceKey(observation.source);
   if(seenSources.has(source)||this.observations.has(source))throw Error('This source changed while its pages were loading. Refresh the library.');
   seenSources.add(source);rows.push({observation,resource});
  }
  return {rows,skipped,cursor:{offset:previous.offset+raw.length,next,done,total,seen:next?previous.seen.concat(next).slice(-200):previous.seen}};
 }
 publish(){
  let reply;try{reply=this.call('Replace',{context:this.contextKey,observations:Array.from(this.observations.values())});}
  catch(error){this.clearEngine();this.revision=null;this.summary=null;this.items=[];this.total=0;this.hasMore=false;throw error;}
  if(typeof reply?.revision!=='string'||!Number.isSafeInteger(reply.total)||!reply.counts||!Array.isArray(reply.conflicts))throw Error('The local library index returned an invalid revision.');
  this.revision=reply.revision;this.summary=reply;this.read();this.recommend();this.notify();
 }
 read(append=false){
  if(!this.revision)return;
  const body={context:this.contextKey,revision:this.revision,offset:this.offset,limit:PAGE_SIZE};
  const reply=this.query.trim()?this.call('Search',{...body,query:this.query.trim()}):this.call('Page',{...body,...(this.kind?{kind:this.kind}:{})});
  if(!Array.isArray(reply?.items)||reply.items.length>PAGE_SIZE||!Number.isSafeInteger(reply.total)||reply.total<0)throw Error('The local library returned invalid results.');
  if(this.offset>0&&this.offset>=reply.total){this.offset=Math.max(0,Math.floor((reply.total-1)/PAGE_SIZE)*PAGE_SIZE);return this.read(false);}
  this.items=append?this.items.concat(reply.items):reply.items;this.total=reply.total;this.hasMore=reply.hasMore===true;
  this.needsInterpretation=reply.needsInterpretation===true;
 }
 search(value){this.query=String(value).slice(0,512);this.offset=0;this.expanded=null;try{this.read();this.problem='';}catch(error){this.problem=error.message;}this.notify();}
 category(kind){if(kind!==''&&!KINDS.includes(kind))return;this.kind=kind;this.query='';this.offset=0;this.expanded=null;this.read();this.notify();}
 moreResults(){this.offset+=this.items.length;this.read();this.expanded=null;this.notify();}
 previousResults(){this.offset=Math.max(0,this.offset-PAGE_SIZE);this.read();this.expanded=null;this.notify();}
 get incomplete(){return !this.summary||this.atLimit||this.sourceErrors.length>0||Array.from(this.cursors.values()).some(cursor=>!cursor.done);}
 storage(){return this.options.storage===undefined?root.localStorage:this.options.storage;}
 loadHistory(){
  this.historyEnabled=false;this.signals.clear();
  try{
   const raw=this.storage()?.getItem(this.historyKey);if(!raw)return;
   if(raw.length>131072)return;const data=JSON.parse(raw);
   if(data?.enabled!==true||!Array.isArray(data.entries)||data.entries.length>500)return;
   for(const row of data.entries)if(validId(row?.id)&&Number.isSafeInteger(row.selectedCount)&&row.selectedCount>=0&&row.selectedCount<=1000000&&typeof row.liked==='boolean'&&(!row.lastSelectedDay||Number.isSafeInteger(row.lastSelectedDay)))this.signals.set(row.id,row);
   this.historyEnabled=true;
  }catch(_){}
 }
 saveHistory(){
  if(!this.historyEnabled)return;
  const entries=Array.from(this.signals.values()).sort((a,b)=>(b.lastSelectedDay||0)-(a.lastSelectedDay||0)).slice(0,500),value=JSON.stringify({enabled:true,entries});
  try{const storage=this.storage();if(!storage)throw Error();storage.setItem(this.historyKey,value);if(storage.getItem(this.historyKey)!==value)throw Error();this.signals=new Map(entries.map(row=>[row.id,row]));}
  catch(_){this.historyEnabled=false;this.signals.clear();throw Error('Local history could not be saved. Recommendations remain off.');}
 }
 eraseHistory(disable=true){
  this.signals.clear();this.recommended=[];this.reasons.clear();if(disable)this.historyEnabled=false;
  try{const storage=this.storage();storage?.removeItem(this.historyKey);if(storage?.getItem(this.historyKey))throw Error();if(this.historyEnabled)this.saveHistory();}
  catch(_){this.historyEnabled=false;this.problem='History stopped collecting, but saved history could not be removed. Clear storage for this Bluefin site.';}
 }
 setHistory(enabled){
  if(enabled){this.historyEnabled=true;try{this.saveHistory();}catch(error){this.problem=error.message;}}
  else this.eraseHistory();
  this.recommend();this.notify();
 }
 remember(entity,liked){
  if(!this.historyEnabled)return;
  const row=this.signals.get(entity.id)||{id:entity.id,selectedCount:0,liked:false};
  if(typeof liked==='boolean')row.liked=liked;
  else {row.selectedCount=Math.min(1000000,row.selectedCount+1);row.lastSelectedDay=nowDay();}
  this.signals.set(row.id,row);try{this.saveHistory();}catch(error){this.problem=error.message;}
  this.recommend();this.notify();
 }
 recommend(){
  this.recommended=[];this.reasons.clear();
  if(!this.revision||!this.historyEnabled||!this.signals.size)return;
  try{
   const reply=this.call('Recommend',{context:this.contextKey,revision:this.revision,signals:Array.from(this.signals.values()),nowDay:nowDay(),limit:8});
   if(Array.isArray(reply?.items)&&reply.items.length<=50)this.recommended=reply.items;
   for(const item of reply?.reasons||[])this.reasons.set(item.id,clean(item.reason,240));
   if(!this.incomplete&&this.skipped===0&&Array.isArray(reply?.ignoredSignalIds)){
    let changed=false;
    for(const id of reply.ignoredSignalIds)if(typeof id==='string'&&this.signals.delete(id))changed=true;
    if(changed)this.saveHistory();
   }
  }catch(error){this.problem=error.message;}
 }
 async open(entity,source){
  const generation=this.generation,key=sourceKey(source),resource=this.resources.get(key);
  this.assert(generation);
  if(!resource||!entity.sources.some(item=>sourceKey(item)===key))throw Error('Refresh this source before opening the item.');
  const available=this.observations.get(key)?.available;if(!available)throw Error('This source is unavailable.');
  this.remember(entity);
  await this.options.openSource(source,resource,entity,()=>this.current(generation)&&this.resources.get(key)===resource);
 }
 invoke(operation){Promise.resolve().then(operation).catch(error=>{if(!this.destroyed&&error?.name!=='AbortError'){this.problem=String(error.message||error);this.notify();}});}
 button(text,operation,className=''){const node=element('button',text,className);node.type='button';node.onclick=()=>this.invoke(operation);return node;}
 renderEntity(entity){
  const row=element('article',undefined,'unified-music-row'),copy=element('div',undefined,'grow'),sources=(entity.sources||[]).filter(source=>this.resources.has(sourceKey(source)));
  const choose=this.button(entity.title,()=>sources.length===1?this.open(entity,sources[0]):(this.expanded=this.expanded===entity.id?null:entity.id,this.notify()),'plain unified-music-title');
  choose.dataset.focusKey='unified-title:'+entity.id;choose.disabled=!sources.length||!entity.available;
  if(sources.length>1){choose.setAttribute('aria-expanded',String(this.expanded===entity.id));choose.setAttribute('aria-controls','unified-source-'+entity.id);}
  copy.append(choose,element('small',[entity.artists?.join(', '),entity.album,entity.year,entity.variant].filter(Boolean).join(' · '),'secondary'),
   element('small',Array.from(new Set(sources.map(source=>PROVIDERS[source.provider]))).join(' · ')||'Source unavailable','secondary'));
  row.append(copy);
  if(this.historyEnabled){const liked=this.signals.get(entity.id)?.liked===true,button=this.button(liked?'Liked':'Like',()=>this.remember(entity,!liked),'plain');button.setAttribute('aria-label',(liked?'Unlike ':'Like ')+entity.title);button.setAttribute('aria-pressed',String(liked));button.dataset.focusKey='unified-like:'+entity.id;row.append(button);}
  if(this.expanded===entity.id&&sources.length>1){
   const list=element('div',undefined,'unified-source-choices');list.id='unified-source-'+entity.id;
   for(const source of sources){const play=this.button(PROVIDERS[source.provider],()=>this.open(entity,source));play.disabled=!this.observations.get(sourceKey(source))?.available;list.append(play);}row.append(list);
  }
  return row;
 }
 renderPanel(){
  const panel=element('section',undefined,'unified-music-panel');panel.setAttribute('aria-label','Unified music library');
  const top=element('div',undefined,'unified-music-heading'),copy=element('div',undefined,'grow');
  copy.append(element('h2','Your music'),element('p','One library, with every source kept available.','secondary'));
  const services=this.button('Music services',()=>this.options.openServices?.());services.dataset.focusKey='unified-services';top.append(copy,services);panel.append(top);
  if(this.unavailable){panel.append(element('p',this.unavailable,'notice'),this.button('Retry local search',()=>this.loadMore()));return panel;}
  const form=element('form',undefined,'unified-music-search'),query=element('input');query.type='search';query.id='unified-music-query';query.maxLength=512;query.placeholder='Search your music';query.setAttribute('aria-label','Search loaded music on this device');query.value=this.query;
  query.oninput=()=>this.search(query.value);form.onsubmit=event=>{event.preventDefault();this.search(query.value);};form.append(query);panel.append(form);
  const categories=element('div',undefined,'unified-music-categories');categories.setAttribute('role','group');categories.setAttribute('aria-label','Library categories');
  for(const [value,label]of [['','All'],['artist','Artists'],['album','Albums'],['track','Songs'],['playlist','Playlists']]){const b=this.button(label,()=>this.category(value),'plain');b.setAttribute('aria-pressed',String(!this.query&&this.kind===value));b.dataset.focusKey='unified-category:'+value;categories.append(b);}panel.append(categories);
  if(this.summary){
   const counts=this.summary.counts;panel.append(element('p',counts.artists+' artists · '+counts.albums+' albums · '+counts.tracks+' songs · '+counts.playlists+' playlists','secondary'));
   if(this.historyEnabled&&!this.query&&this.recommended.length){const rec=element('section',undefined,'unified-music-recommendations');rec.append(element('h3','For you'));for(const entity of this.recommended){rec.append(this.renderEntity(entity));const reason=this.reasons.get(entity.id);if(reason)rec.append(element('p',reason,'secondary'));}panel.append(rec);}
   const list=element('div',undefined,'unified-music-results');list.setAttribute('aria-label',this.query?'Music search results':LABELS[this.kind]||'Loaded music');
   for(const entity of this.items)list.append(this.renderEntity(entity));panel.append(list);
   if(!this.items.length&&!this.busy)panel.append(element('p',this.query?'No matching music in the loaded library.':'No music in this category has loaded yet.','secondary'));
   if(this.total>PAGE_SIZE){const pages=element('nav',undefined,'actions');pages.setAttribute('aria-label','Music result pages');if(this.offset)pages.append(this.button('Previous',()=>this.previousResults()));pages.append(element('span',(this.offset+1)+'–'+(this.offset+this.items.length)+' of '+this.total,'secondary'));if(this.hasMore)pages.append(this.button('Next',()=>this.moreResults()));panel.append(pages);}
   if(this.needsInterpretation)panel.append(element('p','This browser uses direct library search. Try a song, artist, album or genre name.','secondary'));
  }
  const state=element('p',this.busy?'Loading library sources…':this.atLimit?'This device reached its source loading limit. Browse a source below to see more.':this.incomplete?'Search covers loaded music. More library items may be available.':'All available pages loaded for the connected sources.','secondary');state.setAttribute('role','status');panel.append(state);
  if(this.skipped)panel.append(element('p',this.skipped+' source items could not be indexed with reliable music metadata. They remain available in their original library.','secondary'));
  for(const error of this.sourceErrors)panel.append(element('p',error,'notice'));
  const actions=element('div',undefined,'actions'),refresh=this.button('Refresh library',()=>this.loadMore(true),'plain');
  if(this.incomplete&&!this.atLimit){const loading=this.busy||this.loadTimer!==null;const more=this.button(loading?'Pause loading':this.summary?'Load remaining library':'Load library',()=>loading?this.pauseAutomatic():this.resumeAutomatic());actions.append(more);}
  refresh.disabled=this.busy;actions.append(refresh);panel.append(actions);
  const privacy=element('details',undefined,'unified-music-preferences');privacy.append(element('summary','Local recommendations and privacy'));
  privacy.append(element('p','Search and library matching run on this device. Browser AI is unavailable; no library metadata is sent to a remote model.','secondary'));
  const label=element('label'),toggle=element('input');toggle.type='checkbox';toggle.checked=this.historyEnabled;toggle.onchange=()=>this.setHistory(toggle.checked);toggle.id='unified-history';label.append(toggle,document.createTextNode('Use my selections and likes for recommendations on this device'));privacy.append(label);
  privacy.append(element('p','Off by default. This records choices in this view, not listening time. Disabling deletes the local history.','secondary'));
  if(this.historyEnabled)privacy.append(this.button('Clear local history',()=>{this.eraseHistory(false);this.notify();},'plain'));
  panel.append(privacy);
  if(this.summary?.conflicts?.length){const details=element('details');details.append(element('summary',this.summary.conflicts.length+' recordings or editions kept separate'));for(const conflict of this.summary.conflicts.slice(0,12))details.append(element('p',clean(conflict.reason,512),'secondary'));panel.append(details);}
  if(this.problem){const status=element('p',this.problem,'notice');status.setAttribute('role','status');panel.append(status);}
  return panel;
 }
 destroy(){this.active=false;this.reset();this.destroyed=true;this.signals.clear();root.removeEventListener?.('storage',this.listener);root.document?.removeEventListener?.('visibilitychange',this.visibilityListener);}
}
const api={Controller,create:options=>new Controller(options),personalObservation,appleObservation,fileObservation,applePage,sourceKey,KINDS,MAX_ITEMS};
if(typeof module==='object'&&module.exports)module.exports=api;else root.BluefinMusicLibrary=Object.freeze(api);
})(typeof globalThis==='object'?globalThis:this);

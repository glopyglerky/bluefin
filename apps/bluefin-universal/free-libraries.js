// Public source preferences and bounded request lifetime. Source policy, provider
// URLs, parsing and playback plans are supplied by the portable Rust catalog.
(() => {
'use strict';
const KEY='bluefin.freeLibraries.v1',MAX_BODY=2097152,MAX_PLAYLIST=8388608,MAX_RESOURCE=12582912;
const clone=value=>JSON.parse(JSON.stringify(value));
const aborted=()=>Object.assign(Error('This library selection changed.'),{name:'AbortError'});
const defaults=()=>({enabled:true,sourceOverrides:{},country:null,removedItemIds:[],customSources:[]});
function publicURL(raw){
 if(typeof raw!=='string'||raw.length>8192||/[\u0000-\u0020\u007f\\]/.test(raw))return null;
 try{const url=new URL(raw);return url.protocol==='https:'&&!url.username&&!url.password?url.href:null;}catch{return null;}
}
function mediaURL(raw,baseURI=globalThis.document?.baseURI){
 const safe=publicURL(raw);if(!safe)return null;
 try{return !baseURI||new URL(safe).origin!==new URL(baseURI).origin?safe:null;}catch{return null;}
}
async function boundedText(response,signal,limit=MAX_BODY){
 if(!response.ok){const error=Error('This source could not respond (HTTP '+response.status+').');
  const raw=response.headers?.get('retry-after'),seconds=Number(raw),date=Date.parse(raw||'');
  error.retryAfterMs=Math.max(0,Math.min(900000,Number.isFinite(seconds)&&raw?seconds*1000:Number.isFinite(date)?date-Date.now():0));throw error;}
 if(Number(response.headers?.get('content-length'))>limit)throw Error('This source response is too large.');
 if(!response.body?.getReader){const text=await response.text();if(new TextEncoder().encode(text).length>limit)throw Error('This source response is too large.');return text;}
 const reader=response.body.getReader(),decoder=new TextDecoder('utf-8',{fatal:true}),parts=[];let size=0;
 try{for(;;){if(signal?.aborted)throw aborted();const {done,value}=await reader.read();if(done)break;size+=value.byteLength;
  if(size>limit)throw Error('This source response is too large.');parts.push(decoder.decode(value,{stream:true}));}
  parts.push(decoder.decode());return parts.join('');
 }finally{await reader.cancel().catch(()=>{});reader.releaseLock();}
}
function create(options={}){
 let preferences=defaults(),storage,storageNotice='',problem='',destroyed=false,revision=0,directory={sources:[],items:[]},refreshPromise=null,selectedItem=null;
 const pages=new Map(),seeds=new Map(),pending=new Map(),retryAt=new Map(),external=new Map();
 try{storage=options.storage===undefined?globalThis.localStorage:options.storage;}catch{storageNotice='Saved settings are unavailable. Changes last for this tab.';}
 try{
  const raw=storage?.getItem(KEY);
  if(raw){
   if(new TextEncoder().encode(raw).length>65536)throw Error('Preference limit');
   const saved=JSON.parse(raw);
   if(!saved||typeof saved!=='object'||Array.isArray(saved)||typeof saved.enabled!=='boolean'||
    !saved.sourceOverrides||typeof saved.sourceOverrides!=='object'||Array.isArray(saved.sourceOverrides)||
    Object.entries(saved.sourceOverrides).some(([key,value])=>!/^[a-z0-9-]{1,80}$/.test(key)||typeof value!=='boolean')||
    !Array.isArray(saved.removedItemIds)||saved.removedItemIds.length>2000||saved.removedItemIds.some(value=>typeof value!=='string'||value.length>320))throw Error('Invalid preferences');
   if(saved.customSources!==undefined&&(!Array.isArray(saved.customSources)||saved.customSources.length>32||saved.customSources.some(value=>!value||typeof value!=='object'||typeof value.url!=='string'||value.url.length>4096)))throw Error('Invalid saved sources');
   preferences={customSources:saved.customSources||[],enabled:saved.enabled,sourceOverrides:saved.sourceOverrides,country:typeof saved.country==='string'&&/^[A-Z]{2}$/.test(saved.country)?saved.country:null,removedItemIds:saved.removedItemIds};
  }else if(storage?.getItem('bluefin.samplePack.enabled')==='false')preferences.enabled=false;
 }catch{preferences.enabled=false;storageNotice='Saved library settings could not be read. Included libraries stay off until you enable them.';}
 const context=()=>options.context?.();
 const owner=()=>({context:context(),revision});
 function current(stamp,signal){
  const now=context(),before=stamp.context;
  if(destroyed||stamp.revision!==revision||signal?.aborted||before&&(!now||now.epoch!==before.epoch||now.session!==before.session||now.retired))throw aborted();
 }
 function eligible(item){return !item.allowedCountries?.length||!!preferences.country&&item.allowedCountries.includes(preferences.country);}
 function sourceEnabled(id){const source=directory.sources.find(source=>source.id===id);return !destroyed&&preferences.enabled&&!!source&&
  (Object.hasOwn(preferences.sourceOverrides,id)?preferences.sourceOverrides[id]===true:source.defaultEnabled===true)&&source.eligibility?.eligible===true;}
 const itemKey=item=>item.sourceId+'|'+item.id;
 function allowedItem(item){return !!item&&sourceEnabled(item.sourceId)&&eligible(item)&&!preferences.removedItemIds.includes(itemKey(item))&&!preferences.removedItemIds.includes(item.id);}
 function snapshot(){
  return {directory:{sources:directory.sources.map(source=>({...clone(source),name:source.title,enabled:sourceEnabled(source.id),eligible:source.eligibility?.eligible===true,countries:source.eligibility?.allowedCountries||[]})),
   items:[...seeds.values()].flat().filter(allowedItem).map(clone)},preferences:clone(preferences),revision,problem,storageNotice,pending:[...pending.keys()]};
 }
 function changed(){if(!destroyed)options.changed?.();}
 function save(){try{storage?.setItem(KEY,JSON.stringify(preferences));}catch{storageNotice='Saved settings are unavailable. Changes last for this tab.';}}
 function cancel(){revision++;for(const entry of pending.values())entry.controller.abort();pending.clear();refreshPromise=null;}
 function request(operation,sourceId,fields={}){
  if(operation==='freeLibrarySources')return {operation,country:preferences.country||'unselected'};
  const descriptor=external.get(sourceId);
  return {operation:descriptor?operation.replace('freeLibrary','externalSource'):operation,sourceId,
   ...(descriptor?{source:clone(descriptor)}:{}),country:preferences.country||'unselected',
   enabled:sourceEnabled(sourceId),freeLibrariesEnabled:preferences.enabled,...fields};
 }
 async function hostRead(input,signal,stamp,limit=MAX_BODY){
  let origin;try{origin=new URL(options.baseURI||globalThis.document?.baseURI);}catch{throw Error('This source needs this app’s HTTPS public service.');}
  if(origin.protocol!=='https:'||origin.username||origin.password||origin.origin==='null')throw Error('This source needs this app’s HTTPS public service.');
  current(stamp,signal);
  const response=await (options.fetch||fetch)(new URL('/Bluefin/Public/v1/read',origin.origin).href,{
   method:'POST',mode:'same-origin',credentials:'omit',redirect:'error',cache:'no-store',referrerPolicy:'no-referrer',signal,
   headers:{Accept:'application/json','Content-Type':'application/json'},body:JSON.stringify(input)
  });current(stamp,signal);
  if(response.redirected||(response.headers?.get('content-type')||'').split(';')[0].trim().toLowerCase()!=='application/json')throw Error('The public service returned an invalid response.');
  const body=await boundedText(response,signal,limit);current(stamp,signal);return body;
 }
 async function call(input,signal,stamp=owner(),localOnly=false){
  current(stamp,signal);
  const engine=await options.engine();current(stamp,signal);
  const externalOperation=input.operation.startsWith('externalSource'),prepare=externalOperation?'webExternalSourcePrepare':'webFreeLibraryPrepare',
   complete=externalOperation?'webExternalSourceComplete':'webFreeLibraryComplete';
  if(typeof engine?.[prepare]!=='function'||typeof engine?.[complete]!=='function')throw Error('The public library module is unavailable. Reload Bluefin to try again.');
  const encoded=JSON.stringify(input),prepared=JSON.parse(engine[prepare](encoded));current(stamp,signal);
  if(Object.hasOwn(prepared,'response'))return prepared.response;
  if(localOnly)return null;
  const url=publicURL(prepared.url);if(!url||prepared.sourceId!==input.sourceId||!(prepared.maxBytes===MAX_BODY||externalOperation&&input.source?.kind==='m3u'&&prepared.maxBytes===MAX_PLAYLIST))throw Error('Invalid public source request.');
  const wait=(retryAt.get(input.sourceId)||0)-Date.now();if(wait>0)throw Error('This source can retry in '+Math.ceil(wait/1000)+' seconds.');
  retryAt.set(input.sourceId,Date.now()+(input.sourceId==='librivox'?3000:250));
  let response;
  try{response=await (options.fetch||fetch)(url,{credentials:'omit',redirect:'error',cache:'no-store',referrerPolicy:'no-referrer',signal,
    headers:{Accept:externalOperation?'application/json,application/atom+xml,application/rss+xml,application/xml,text/xml,audio/x-mpegurl;q=0.9':input.sourceId==='dvids'?'application/rss+xml':'application/json'}});
   const body=await boundedText(response,signal,prepared.maxBytes);current(stamp,signal);
   const value=JSON.parse(engine[complete](encoded,body));current(stamp,signal);return value;
  }catch(error){
   current(stamp,signal);if(error.retryAfterMs)retryAt.set(input.sourceId,Date.now()+error.retryAfterMs);
   // A browser CORS/network rejection can use the same anonymous Rust host
   // operation. HTTP failures and parser/rights errors are not retried through another path.
   if(!response&&error?.name==='TypeError'){
    const value=JSON.parse(await hostRead(input,signal,stamp));current(stamp,signal);
    if(value?.schema!==1||value.sourceId!==input.sourceId)throw Error('The public source returned a different catalog.');
    return value;
   }
   throw error;
  }
 }
 function task(key,fn,parentSignal,deadlineMs=12000){
  pending.get(key)?.controller.abort();const controller=new AbortController(),stamp=owner();
  const abort=()=>controller.abort();parentSignal?.addEventListener('abort',abort,{once:true});
  if(parentSignal?.aborted)controller.abort();
  const entry={controller,promise:null},timer=setTimeout(abort,deadlineMs);pending.set(key,entry);
  entry.promise=(async()=>{try{return await fn(controller.signal,stamp);}finally{clearTimeout(timer);parentSignal?.removeEventListener('abort',abort);if(pending.get(key)===entry){pending.delete(key);changed();}}})();
  return entry.promise;
 }
 function items({sourceId,query='',types}={}){
  const term=String(query).normalize('NFKD').toLocaleLowerCase(),seen=new Set(),rows=[];
  for(const item of [...[...seeds.values()].flat(),...[...pages.values()].flatMap(page=>page.items),...(selectedItem?[selectedItem]:[])]){
   const key=itemKey(item);if(!allowedItem(item)||seen.has(key)||sourceId&&item.sourceId!==sourceId||types?.length&&!types.includes(item.kind))continue;
   if(term&&![item.title,item.creator,item.description].some(value=>String(value||'').normalize('NFKD').toLocaleLowerCase().includes(term)))continue;
   seen.add(key);rows.push(clone(item));
  }return rows;
 }
 async function refresh(){
  if(destroyed)throw aborted();if(refreshPromise)return refreshPromise;
  const work=task('directory',async(signal,stamp)=>{
   try{
    const value=await call(request('freeLibrarySources'),signal,stamp);
    if(value?.schema!==1||!Array.isArray(value.sources)||value.sources.length>128)throw Error('Invalid public library directory.');
    current(stamp,signal);directory={sources:value.sources,items:[]};seeds.clear();external.clear();problem='';
    for(const descriptor of preferences.customSources){
     try{
      const inspected=await call({operation:'externalSourceInspect',source:descriptor,country:preferences.country||'unselected'},signal,stamp);current(stamp,signal);
      if(inspected?.schema!==1||!inspected.source?.id||!inspected.descriptor||directory.sources.some(source=>source.id===inspected.source.id))throw Error('Invalid added source');
      external.set(inspected.source.id,inspected.descriptor);directory.sources.push(inspected.source);
     }catch(error){current(stamp,signal);problem='An added source could not be restored. Remove it in Libraries & sources or reload the current app.';}
    }
    changed();
    if(preferences.enabled)for(const source of directory.sources.filter(source=>sourceEnabled(source.id)&&!external.has(source.id))){
     const page=await call(request('freeLibraryBrowse',source.id),signal,stamp,true);current(stamp,signal);
     if(page){validatePage(page,source.id);seeds.set(source.id,page.items.slice(0,20));changed();}
    }
    return snapshot();
   }catch(error){current(stamp,signal);problem=String(error.message||error);changed();return snapshot();}
  }).finally(()=>{if(refreshPromise===work)refreshPromise=null;});refreshPromise=work;return work;
 }
 function validatePage(value,sourceId){
  if(value?.schema!==1||value.sourceId!==sourceId||!Array.isArray(value.items)||value.items.length>50||value.items.some(item=>item.sourceId!==sourceId)||
   value.nextCursor!=null&&(typeof value.nextCursor!=='string'||value.nextCursor.length>4096))throw Error('Invalid public library page.');
 }
 async function browse(sourceId,{cursor,query='',parentItemId,signal}={}){
  if(!sourceEnabled(sourceId))throw Error('Enable this library and choose an eligible region first.');
  const fields={};if(cursor)fields.cursor=cursor;if(query)fields.query=query;if(parentItemId&&!external.has(sourceId))fields.parentItemId=parentItemId;
  const key=JSON.stringify([sourceId,query,parentItemId||'',cursor||'']);
  return task('browse:'+key,async(signal,stamp)=>{
   const value=await call(request('freeLibraryBrowse',sourceId,fields),signal,stamp);current(stamp,signal);validatePage(value,sourceId);
   const result={...value,items:value.items.map(item=>allowedItem(item)?item:null)};
   pages.delete(key);pages.set(key,{...value,items:value.items});while(pages.size>4)pages.delete(pages.keys().next().value);
   changed();return clone(result);
  },signal,sourceId==='gutenberg'?40000:25000);
 }
 async function plan(sourceId,itemId,action='play',signal,catalogCursor){
  if(!sourceEnabled(sourceId)||(preferences.removedItemIds.includes(sourceId+'|'+itemId)||preferences.removedItemIds.includes(itemId)))throw Error('This title is not in an enabled free library.');
  return task('plan',async(signal,stamp)=>{
   const record=items({sourceId}).find(item=>item.id===itemId),fields={itemId,action};
   if(external.has(sourceId)&&(record?.catalogCursor||catalogCursor))fields.cursor=record?.catalogCursor||catalogCursor;
   const value=await call(request('freeLibraryPlan',sourceId,fields),signal,stamp);current(stamp,signal);
   if(value?.schema!==1||value.sourceId!==sourceId||value.itemId!==itemId||value.item?.id!==itemId||value.item.sourceId!==sourceId||
    !allowedItem(value.item)||!value.item.permittedActions?.includes(action)||!mediaURL(value.streamUrl,options.baseURI))throw Error('This title has no permitted playback plan.');
   selectedItem=value.item;return clone(value);
  },signal,sourceId==='gutenberg'?40000:25000);
 }

 async function chapterQueue(sourceId,{parentItemId,cursor,signal}={}){
  if(!sourceEnabled(sourceId))throw Error('Enable this audiobook library first.');
  if(!parentItemId&&!cursor)throw Error('Choose an audiobook before collecting its chapters.');
  const work=task('bookqueue:'+sourceId,async(signal,stamp)=>{
   const rows=[],ids=new Set(),cursors=new Set();let next=cursor||null;
   for(let pageNumber=0;pageNumber<128;pageNumber++){
    current(stamp,signal);if(!sourceEnabled(sourceId))throw aborted();
    const marker=next||'';if(cursors.has(marker))throw Error('This audiobook repeated a page.');cursors.add(marker);
    const wait=(retryAt.get(sourceId)||0)-Date.now();
    if(wait>5000)throw Error('This source is temporarily limiting requests. Try the audiobook again later.');
    if(wait>0)await new Promise((resolve,reject)=>{
     const onAbort=()=>{clearTimeout(timer);signal.removeEventListener('abort',onAbort);reject(aborted());};
     const timer=setTimeout(()=>{signal.removeEventListener('abort',onAbort);resolve();},wait);
     signal.addEventListener('abort',onAbort,{once:true});if(signal.aborted)onAbort();
    });
    current(stamp,signal);
    const page=await browse(sourceId,{parentItemId,cursor:next,signal});current(stamp,signal);
    for(const item of page.items){
     if(item===null)continue; // Explicitly hidden or region-ineligible chapters stay excluded.
     if(typeof item.id!=='string'||!item.id||ids.has(item.id)||item.hasChildren||
      !['audio','audiobook'].includes(item.kind)||!item.permittedActions?.includes('play'))throw Error('This audiobook has an invalid or repeated chapter.');
     ids.add(item.id);rows.push(item);if(rows.length>500)throw Error('This audiobook exceeds the supported 500-chapter queue.');
    }
    if(!page.nextCursor){if(!rows.length)throw Error('This audiobook has no available chapters.');return clone(rows);}
    if(!page.items.length)throw Error('This audiobook cannot continue its chapter list.');
    next=page.nextCursor;
   }
   throw Error('This audiobook exceeds the supported page limit.');
  },signal,60000);
  changed();return work;
 }
 async function readResource(sourceId,itemId,action='read',signal,catalogCursor){
  if(!sourceEnabled(sourceId)||preferences.removedItemIds.includes(sourceId+'|'+itemId)||preferences.removedItemIds.includes(itemId))throw Error('This resource is not in an enabled library.');
  return task('read-resource',async(signal,stamp)=>{
   const fields={itemId,action};
   if(external.has(sourceId)&&catalogCursor)fields.cursor=catalogCursor;
   const input=request('freeLibraryResource',sourceId,fields),encoded=JSON.stringify(input);
   const engine=await options.engine();current(stamp,signal);
   if(typeof engine?.webPublicResourcePrepare!=='function'||typeof engine?.webPublicResourceComplete!=='function')throw Error('The public resource reader is unavailable. Reload Bluefin to try again.');
   const selected=JSON.parse(engine.webPublicResourcePrepare(encoded));current(stamp,signal);
   if(selected?.schema!==1||selected.sourceId!==sourceId||selected.itemId!==itemId||selected.maxTextBytes!==4194304||
    selected.maxBinaryBytes!==8388608||selected.maxResponseBytes!==MAX_RESOURCE)throw Error('Invalid public resource selection.');
   const body=await hostRead(input,signal,stamp,MAX_RESOURCE);
   const value=JSON.parse(engine.webPublicResourceComplete(encoded,body));current(stamp,signal);
   if(value?.schema!==1||value.sourceId!==sourceId||value.itemId!==itemId||value.item?.sourceId!==sourceId||value.item.id!==itemId||
    !allowedItem(value.item)||!value.item.permittedActions?.includes(action)||!['text/plain','application/pdf','image/png','image/jpeg'].includes(value.mimeType)||
    !Number.isInteger(value.byteCount)||value.byteCount<1||!/^[0-9a-f]{64}$/.test(value.contentSha256||'')||
    (value.mimeType==='text/plain'?(typeof value.text!=='string'||new TextEncoder().encode(value.text).length!==value.byteCount||value.byteCount>4194304):
     (typeof value.base64!=='string'||value.byteCount>8388608)))throw Error('This resource no longer matches the selected item.');
   selectedItem=value.item;return clone(value);
  },signal,55000);
 }
 async function readBook(sourceId,itemId,signal){
  if(sourceId!=='gutenberg'||!['book-11','book-1342'].includes(itemId))return readResource(sourceId,itemId,'read',signal,items({sourceId}).find(item=>item.id===itemId)?.catalogCursor);
  if(!sourceEnabled(sourceId)||preferences.removedItemIds.includes(sourceId+'|'+itemId)||preferences.removedItemIds.includes(itemId))throw Error('This book is not in an enabled free library.');
  return task('read-book',async(signal,stamp)=>{
   const input=request('freeLibraryReadText',sourceId,{itemId}),encoded=JSON.stringify(input);
   const engine=await options.engine();current(stamp,signal);
   if(typeof engine?.webFreeBookPrepare!=='function'||typeof engine?.webFreeBookComplete!=='function')throw Error('The complete book reader is unavailable. Reload Bluefin to try again.');
   const selected=JSON.parse(engine.webFreeBookPrepare(encoded));current(stamp,signal);
   if(selected?.schema!==1||selected.sourceId!==sourceId||selected.itemId!==itemId||selected.mimeType!=='text/plain'||selected.maxBytes!==1048576||
    !Number.isInteger(selected.byteCount)||selected.byteCount<1||selected.byteCount>selected.maxBytes||!/^[0-9a-f]{64}$/.test(selected.contentSha256||''))throw Error('Invalid reviewed book selection.');
   let origin;try{origin=new URL(options.baseURI||globalThis.document?.baseURI);}catch{throw Error('The book reader needs this app’s HTTPS public service.');}
   if(origin.protocol!=='https:'||origin.username||origin.password||origin.origin==='null')throw Error('The book reader needs this app’s HTTPS public service.');
   const response=await (options.fetch||fetch)(new URL('/Bluefin/Public/v1/read',origin.origin).href,{
    method:'POST',mode:'same-origin',credentials:'omit',redirect:'error',cache:'no-store',referrerPolicy:'no-referrer',signal,
    headers:{Accept:'application/json','Content-Type':'application/json'},body:encoded
   });current(stamp,signal);
   const mime=(response.headers?.get('content-type')||'').split(';')[0].trim().toLowerCase();
   if(response.redirected||mime!=='application/json')throw Error('The book service returned an invalid response.');
   const body=await boundedText(response,signal,MAX_BODY);current(stamp,signal);
   const value=JSON.parse(engine.webFreeBookComplete(encoded,body));current(stamp,signal);
   if(value?.schema!==1||value.sourceId!==sourceId||value.itemId!==itemId||value.mimeType!=='text/plain'||typeof value.text!=='string'||
    value.byteCount!==selected.byteCount||value.contentSha256!==selected.contentSha256||new TextEncoder().encode(value.text).length!==selected.byteCount||
    value.item?.id!==itemId||value.item.sourceId!==sourceId||value.item.kind!=='book'||!allowedItem(value.item)||!value.item.permittedActions?.includes('read'))throw Error('This complete book no longer matches its reviewed selection.');
   selectedItem=value.item;return clone(value);
  },signal,20000);
 }
 async function addSource(input){
  const stamp=owner(),value=await task('add-source',(signal,currentStamp)=>call({operation:'externalSourceInspect',source:input,country:preferences.country||'unselected'},signal,currentStamp));
  current(stamp);
  if(value?.schema!==1||!value.source?.id||!value.descriptor)throw Error('This source could not be added.');
  await update(()=>{
   const previous=preferences.customSources.filter(descriptor=>descriptor.url!==value.descriptor.url||descriptor.kind!==value.descriptor.kind);
   if(previous.length>=32)throw Error('Remove an added source before adding another.');
   preferences.customSources=previous.concat([value.descriptor]);preferences.sourceOverrides[value.source.id]=true;
  });
  return clone(value.source);
 }
 function update(change){
  const saved=clone(preferences);try{change();if(new TextEncoder().encode(JSON.stringify(preferences)).length>65536)throw Error('Too many saved titles. Restore hidden titles first.');}
  catch(error){preferences=saved;throw error;}
  cancel();pages.clear();seeds.clear();selectedItem=null;problem='';save();changed();return refresh();
 }
 return Object.freeze({snapshot,refresh,items,browse,chapterQueue,plan,readBook,readResource,addSource,publicURL,mediaURL,sourceEnabled,allowedItem,
  descriptor:id=>external.has(id)?clone(external.get(id)):null,
  restored:descriptor=>[...external.values()].some(value=>value.url===descriptor.url&&value.kind===descriptor.kind),
  removeDescriptor:descriptor=>update(()=>{preferences.customSources=preferences.customSources.filter(value=>value.url!==descriptor.url||value.kind!==descriptor.kind);}),
  removeSource:id=>update(()=>{const selected=external.get(id);if(!selected)return;preferences.customSources=preferences.customSources.filter(value=>value.url!==selected.url||value.kind!==selected.kind);delete preferences.sourceOverrides[id];}),
  find:(sourceId,id)=>items({sourceId}).find(item=>item.id===id)||null,
  retain:item=>{if(!allowedItem(item))throw Error('This title is unavailable.');selectedItem=clone(item);},
  setEnabled:value=>update(()=>{preferences.enabled=value===true;}),
  setSource:(id,value)=>update(()=>{preferences.sourceOverrides[id]=value===true;}),
  setCountry:value=>update(()=>{const code=String(value||'').toUpperCase();if(code&&!/^[A-Z]{2}$/.test(code))throw Error('Choose a two-letter country code.');preferences.country=code||null;}),
  removeItem:(sourceId,id)=>update(()=>{const key=sourceId+'|'+id;if(!preferences.removedItemIds.includes(key))preferences.removedItemIds.push(key);}),
  restoreItems:()=>update(()=>{preferences.removedItemIds=[];}),
  cancelBrowse(){for(const [key,entry]of pending)if(key.startsWith('browse:')||key.startsWith('bookqueue:'))entry.controller.abort();},
  cancel,
  destroy(){cancel();destroyed=true;pages.clear();seeds.clear();selectedItem=null;}
 });
}

function publicStreamTarget(raw,selected){
 const safe=mediaURL(raw),initial=mediaURL(selected);if(!safe||!initial)throw Error('The public stream destination is invalid.');
 const url=new URL(safe),origin=new URL(initial);
 if(url.origin!==origin.origin||url.hash||url.port&&url.port!=='443'||!url.hostname.includes('.')||/^(?:\d+\.){3}\d+$/.test(url.hostname)||
  /(?:^|\.)(?:localhost|local|internal|lan|home|test|invalid)$/.test(url.hostname)||
  [...url.searchParams.keys()].some(key=>['token','access_token','auth','authorization','api_key','apikey','key','password','passwd','signature','sig','hdnea','hdnts'].includes(key.toLowerCase())))throw Error('The public stream left its admitted anonymous origin.');
 return url.href;
}
function publicManifest(text,selected){
 if(typeof text!=='string'||new TextEncoder().encode(text).length>2097152||!text.replace(/^\uFEFF/,'').trimStart().startsWith('#EXTM3U'))throw Error('The broadcaster returned an invalid playlist.');
 for(const raw of text.split(/\r?\n/)){
  const line=raw.trim();if(!line)continue;
  if(line.startsWith('#EXT-X-SESSION-KEY'))throw Error('This public route does not admit a protected stream.');
  if(line.startsWith('#EXT-X-KEY')){
   if(!/^#EXT-X-KEY:METHOD=NONE$/.test(line))throw Error('This public route does not admit a protected stream.');
  }
  if(!line.startsWith('#'))publicStreamTarget(new URL(line,selected).href,selected);
  else for(const match of line.matchAll(/(?:^|[,:])URI="([^"]+)"/g))publicStreamTarget(new URL(match[1],selected).href,selected);
 }
 return text;
}
// Extend the exact packaged Hls loader lifecycle, retaining its retry/timeout
// ownership while replacing XHR with an anonymous, redirect-rejecting fetch.
function publicHlsLoader(Base,options){
 if(typeof Base!=='function'||typeof Base.prototype.loadInternal!=='function'||typeof Base.prototype.abortInternal!=='function')throw Error('This adaptive decoder cannot enforce the public stream boundary.');
 return class extends Base{
  abortInternal(){
   clearTimeout(this.requestTimeout);clearTimeout(this.retryTimeout);this.publicRead=null;
   if(this.publicController){if(this.stats&&!this.stats.loading.end)this.stats.aborted=true;this.publicController.abort();this.publicController=null;}
  }
  resetInternalLoader(){this.publicResponse=null;}
  getNetworkDetails(){return this.publicResponse||null;}
  getCacheAge(){const age=this.publicResponse?.headers?.get('age');return age&&/^\d+(?:\.\d+)?$/.test(age)?Number(age):null;}
  getResponseHeader(name){return this.publicResponse?.headers?.get(name)||null;}
  loadInternal(){
   const context=this.context,config=this.config,stats=this.stats;if(!context||!config||!stats)return;
   const read=this.publicRead={},controller=this.publicController=new AbortController();
   stats.loading.first=0;stats.loaded=0;stats.aborted=false;
   const active=()=>{options.current();if(this.publicRead!==read||controller.signal.aborted||!this.callbacks)throw aborted();};
   const manifest=['manifest','level','audioTrack','subtitleTrack'].includes(context.type),limit=manifest?2097152:33554432;
   this.requestTimeout=setTimeout(()=>{if(this.publicRead===read)this.loadtimeout();},Math.min(10000,Math.max(1,config.loadPolicy?.maxLoadTimeMs||config.timeout||10000)));
   (async()=>{
    active();if(!manifest&&context.type!=='media-fragment'||manifest&&context.responseType==='arraybuffer')throw Error('This public adaptive resource is unsupported.');
    const url=options.target(context.url),headers={};let expectedRange=null;
    if(context.rangeEnd!==undefined&&context.rangeEnd!==0){
     if(manifest||!Number.isSafeInteger(context.rangeStart)||!Number.isSafeInteger(context.rangeEnd)||context.rangeStart<0||context.rangeEnd<=context.rangeStart||context.rangeEnd-context.rangeStart>limit)throw Error('Invalid public media range.');
     expectedRange=[context.rangeStart,context.rangeEnd-1];headers.Range='bytes='+expectedRange.join('-');
    }
    const response=await (options.fetch||fetch)(url,{method:'GET',mode:'cors',credentials:'omit',redirect:'error',cache:'no-store',referrerPolicy:'no-referrer',headers,signal:controller.signal});
    active();this.publicResponse=response;options.target(response.url||url);
    if(response.redirected||response.status!==(expectedRange?206:200))throw Error('The public media response is unavailable.');
    if(expectedRange){const range=/^bytes (\d+)-(\d+)\/(?:\d+|\*)$/.exec(response.headers.get('content-range')||'');if(!range||Number(range[1])!==expectedRange[0]||Number(range[2])!==expectedRange[1])throw Error('The public media range changed.');}
    const declared=Number(response.headers.get('content-length'));if(declared>limit)throw Error('The public media response is too large.');
    stats.loading.first=Math.max(performance.now(),stats.loading.start);stats.total=declared>0?declared:0;
    if(!response.body?.getReader)throw Error('This browser cannot bound the public media response.');
    const reader=response.body.getReader(),chunks=[];let count=0;
    try{for(;;){active();const result=await reader.read();active();if(result.done)break;count+=result.value.byteLength;if(count>limit)throw Error('The public media response is too large.');stats.loaded=count;chunks.push(result.value);}}
    finally{await reader.cancel().catch(()=>{});reader.releaseLock();}
    active();if(!count||expectedRange&&count!==expectedRange[1]-expectedRange[0]+1)throw Error('The public media response is incomplete.');
    const bytes=new Uint8Array(count);let offset=0;for(const chunk of chunks){bytes.set(chunk,offset);offset+=chunk.byteLength;}
    const data=manifest?new TextDecoder('utf-8',{fatal:true}).decode(bytes):bytes.buffer;
    if(manifest)publicManifest(data,url);
    active();stats.loading.end=Math.max(performance.now(),stats.loading.first);stats.total=count;
    stats.bwEstimate=8000*count/Math.max(1,stats.loading.end-stats.loading.first);stats.chunkCount++;
    clearTimeout(this.requestTimeout);this.callbacks.onSuccess({url,data,code:response.status},stats,context,response);
   })().catch(error=>{
    if(this.publicRead!==read||controller.signal.aborted||!this.callbacks)return;
    clearTimeout(this.requestTimeout);controller.abort();
    this.callbacks.onError({code:this.publicResponse?.status||0,text:error.message||'The public stream changed.'},context,this.publicResponse||null,stats);
   });
  }
 };
}
  function guidePrograms(value, ids) {
    if (!value || !Array.isArray(value.programs) || value.programs.length > 4096) throw Error('Invalid programme guide.');
    var rows = {};
    ids.forEach(function(id) { rows[id] = []; });
    value.programs.forEach(function(p) {
      if (!p || !Object.prototype.hasOwnProperty.call(rows, p.channelId) || typeof p.title !== 'string' || !p.title.trim() || p.title.length > 1024) return;
      var start = Date.parse(p.start), end = Date.parse(p.end);
      if (!Number.isFinite(start) || !Number.isFinite(end) || end <= start) return;
      rows[p.channelId].push({title:p.title.trim(),start:start,end:end,description:typeof p.description === 'string' ? p.description.slice(0,4096) : ''});
    });
    Object.keys(rows).forEach(function(id) { rows[id].sort(function(a,b) { return a.start - b.start || a.end - b.end; }); });
    return rows;
  }
  function nowNext(entries, now) {
    var present = null, next = null;
    (entries || []).forEach(function(p) {
      if (p.start <= now && now < p.end && (!present || present.start < p.start)) present = p;
      if (p.start > now && (!next || p.start < next.start)) next = p;
    });
    return {now:present,next:next};
  }
  function guideTime(ms) {
    return new Date(ms).toLocaleTimeString(undefined,{hour:'numeric',minute:'2-digit'});
  }

function directoryChannel(value){
 if(!value||!/^public-live-iptv-[a-f0-9]{24}$/.test(value.id||''))throw Error('Invalid public channel identity.');
 const text=(key,max)=>{const v=value[key];if(typeof v!=='string'||!v.trim()||v.length>max||/[\x00-\x1f\x7f]/.test(v))throw Error('Invalid public channel metadata.');return v;};
 const streamUrl=publicStreamTarget(text('streamUrl',3072),value.streamUrl);
 if(!new URL(streamUrl).pathname.toLowerCase().endsWith('.m3u8')||value.licenseUrl!=='https://github.com/iptv-org/iptv#legal'||
  !publicURL(value.sourceUrl)||!/^[A-Z]{2}$/.test(value.country||'')||!Array.isArray(value.categories)||value.categories.length>32||
  value.categories.some(c=>typeof c!=='string'||c.length>80||/[\x00-\x1f\x7f]/.test(c)))throw Error('Invalid public channel source.');
 return Object.freeze({id:value.id,name:text('name',256),description:text('description',4096),streamUrl,
  artworkUrl:value.artworkUrl && publicURL(value.artworkUrl) ? value.artworkUrl : null,sourceUrl:value.sourceUrl,licenseUrl:value.licenseUrl,credit:text('credit',4096),country:value.country,categories:[...value.categories]});
}
function createDirectory(options={}){
 const key='bluefin.publicLiveDirectory.v1',pending=new Map();let preferences={enabled:true,country:''},revision=0,destroyed=false,notice='';
 let storage;try{storage=options.storage===undefined?globalThis.localStorage:options.storage;}catch{notice='Channel settings apply for this tab only.';}
 try{const raw=storage?.getItem(key);
  if(raw){if(raw.length>1024)throw Error();const value=JSON.parse(raw);
   if(typeof value.enabled!=='boolean'||typeof value.country!=='string'||value.country&&!/^[A-Z]{2}$/.test(value.country))throw Error();
   preferences={enabled:value.enabled,country:value.country};}
 }catch{preferences.enabled=false;notice='Saved channel settings could not be read. Enable the directory to continue.';}
 const owner=()=>({revision,context:options.context?.()});
 function current(stamp,signal,requiresDirectory=true){
  const now=options.context?.(),old=stamp.context;
  if(destroyed||signal?.aborted||stamp.revision!==revision||options.enabled?.()===false||requiresDirectory&&!preferences.enabled||
   old&&(!now||old.epoch!==now.epoch||old.session!==now.session||now.retired))throw aborted();
 }
 function snapshot(){return {...preferences,revision,notice};}
 function cancel(){for(const controller of pending.values())controller.abort();pending.clear();}
 function update(change){change();revision++;cancel();try{storage?.setItem(key,JSON.stringify(preferences));notice='';}catch{notice='Channel settings apply for this tab only.';}options.changed?.();return snapshot();}
 async function read(operation,fields,parentSignal){
  const isGuide=operation==='publicLiveGuide',requiresDirectory=!isGuide||fields.channelIds.some(id=>id.startsWith('public-live-iptv-'));
  if(requiresDirectory&&!preferences.enabled||options.enabled?.()===false)throw Error('Enable this public channel directory first.');
  const stamp=owner(),controller=new AbortController(),identity=isGuide?'guide':operation==='publicLiveDirectoryPlan'?'plan':'browse';
  pending.get(identity)?.abort();pending.set(identity,controller);
  const abort=()=>controller.abort();parentSignal?.addEventListener('abort',abort,{once:true});if(parentSignal?.aborted)abort();
  const timer=setTimeout(abort,40000);
  try{
   current(stamp,controller.signal,requiresDirectory);let origin;
   try{origin=new URL(options.baseURI||globalThis.document?.baseURI);}catch{throw Error('This channel directory needs the app’s public service.');}
   if(origin.protocol!=='https:'||origin.username||origin.password)throw Error('This channel directory needs the app’s HTTPS public service.');
   const input=isGuide?{operation,channelIds:fields.channelIds}:{operation,providerId:'iptv-org',enabled:preferences.enabled,freeTVEnabled:options.enabled?.()!==false,country:preferences.country||'unselected',...fields};
   const response=await (options.fetch||fetch)(new URL('/Bluefin/Public/v1/read',origin.origin).href,{
    method:'POST',mode:'same-origin',credentials:'omit',redirect:'error',cache:'no-store',referrerPolicy:'no-referrer',signal:controller.signal,
    headers:{Accept:'application/json','Content-Type':'application/json'},body:JSON.stringify(input)});
   current(stamp,controller.signal,requiresDirectory);
   if(!response.ok||response.redirected||(response.headers?.get('content-type')||'').split(';')[0].trim().toLowerCase()!=='application/json')throw Error('The channel directory returned an invalid response.');
   const body=await boundedText(response,controller.signal);current(stamp,controller.signal,requiresDirectory);const value=JSON.parse(body);
   if(isGuide)return guidePrograms(value,fields.channelIds);
   if(operation==='publicLiveDirectoryPlan'){
    const channel=directoryChannel(value);if(channel.id!==fields.channelId||preferences.country&&channel.country!==preferences.country)throw Error('The selected channel changed.');return channel;
   }
   if(value?.schema!==1||value.providerId!=='iptv-org'||!Array.isArray(value.items)||value.items.length>40||
    !Number.isInteger(value.total)||value.total<0||value.total>50000||typeof value.notice!=='string'||value.notice.length>4096||
    value.sourceUrl!=='https://iptv-org.github.io/'||value.nextCursor!=null&&!/^iptv:\d{1,5}:[a-f0-9]{16}$/.test(value.nextCursor))throw Error('Invalid public channel page.');
   const items=value.items.map(directoryChannel),offset=fields.cursor?Number(fields.cursor.split(':')[1]):0,end=offset+items.length;
   if(offset>value.total||items.length!==Math.min(40,value.total-offset)||end<value.total&&(!value.nextCursor||Number(value.nextCursor.split(':')[1])!==end)||
    end===value.total&&value.nextCursor!==null)throw Error('The channel page range is invalid.');
   if(new Set(items.map(row=>row.id)).size!==items.length||preferences.country&&items.some(row=>row.country!==preferences.country))throw Error('The channel page no longer matches its selection.');
   return {...value,items};
  }finally{clearTimeout(timer);parentSignal?.removeEventListener('abort',abort);if(pending.get(identity)===controller)pending.delete(identity);}
 }
 async function guide(ids,signal){
  if(!ids.length || ids.length>40 || options.enabled?.()===false || ids.some(id=>!/^public-live-(?:ebs(?:plus)?|iptv-[a-f0-9]{24})$/.test(id)))throw Error('Invalid guide channels.');
  return read('publicLiveGuide',{channelIds:ids},signal);
 }
 return Object.freeze({snapshot,cancel,guide,
  browse:({query='',cursor,signal}={})=>{if(typeof query!=='string'||query.length>256||cursor!=null&&(typeof cursor!=='string'||cursor.length>96))return Promise.reject(Error('Invalid channel search.'));return read('publicLiveDirectoryBrowse',{...(query?{query}:{}),...(cursor?{cursor}:{})},signal);},
  plan:(channelId,signal)=>/^public-live-iptv-[a-f0-9]{24}$/.test(channelId||'')?read('publicLiveDirectoryPlan',{channelId},signal):Promise.reject(Error('Choose a public channel.')),
  setEnabled:value=>update(()=>{preferences.enabled=value===true;}),
  setCountry:value=>{const country=String(value||'').toUpperCase();if(country&&!/^[A-Z]{2}$/.test(country))throw Error('Choose a two-letter broadcaster country.');return update(()=>{preferences.country=country;});},
  destroy(){cancel();destroyed=true;}
 });
}

globalThis.BluefinFreeLibraries=Object.freeze({create,createDirectory,directoryChannel,guidePrograms,nowNext,guideTime,publicStreamTarget,publicManifest,publicHlsLoader,publicURL,mediaURL,boundedText,storageKey:KEY});
})();

import directory from './live-directory.cjs';
import {MAX_RESOURCE_RESPONSE,resourceRecord} from './resource-policy.mjs';
import youtube from './youtube-catalog.cjs';
import discovery from './sports-discovery-ui.cjs';
// Anonymous client for the shared Rust public-read service and its exact seed export.
// This module stores preferences and metadata, never account credentials or media leases.
export const leagues=[['nhl','NHL'],['nfl','NFL'],['nba','NBA'],['mlb','MLB'],['wnba','WNBA'],['epl','Premier League'],['mls','MLS']];
const KEY='bluefin.vega.public.v1',MAX=2097152;
const actions=new Set(['play','download','read','openSource','browse']);
const kinds=new Set(['rss','opds','peertube','catalog','website','youtube','m3u']);
const clone=value=>JSON.parse(JSON.stringify(value));
const abort=()=>Object.assign(Error('This public view was closed.'),{name:'AbortError'});
// The App owns the player. A publisher handoff must finish retiring that owner
// and recheck both selection authority and playback occurrence after the await.
export async function handoffAfterRetirement({url,stop,epoch,current,retirementFailed,open}){
  if(!current())throw abort();
  if(retirementFailed())throw Error('The previous player could not finish stopping. Reopen Bluefin.');
  const pending=stop(),owner=epoch();
  await pending;
  if(retirementFailed())throw Error('The previous player could not finish stopping. Reopen Bluefin.');
  if(epoch()!==owner||!current())throw abort();
  await open(url);
}
const id=value=>typeof value==='string'&&value.length>0&&value.length<=256&&!/[\u0000-\u001f]/.test(value);
function bytes(text){let count=0;for(let i=0;i<text.length;i++){const value=text.charCodeAt(i);count+=value<128?1:value<2048?2:3;if(value>=0xd800&&value<=0xdbff&&i+1<text.length){const next=text.charCodeAt(i+1);if(next>=0xdc00&&next<=0xdfff){count++;i++;}}}return count;}
export function publicURL(raw){
  if(typeof raw!=='string'||raw.length>4096||/[\u0000-\u0020\\]/.test(raw))throw Error('Use a public HTTPS address.');
  const url=new URL(raw),host=url.hostname.toLowerCase();
  if(url.protocol!=='https:'||url.username||url.password||url.hash||url.port&&url.port!=='443'||
    !host.includes('.')||['.local','.localhost','.internal','.invalid','.lan','.home','.onion'].some(suffix=>host.endsWith(suffix))||/^[\d.]+$/.test(host)||host.includes(':'))throw Error('Use a public HTTPS hostname.');
  for(const key of url.searchParams.keys())if(/^(token|access_token|auth|authorization|api_key|apikey|password|passwd|secret|key|hdnea|hdnts|signature|sig)$/i.test(key))throw Error('Public requests cannot carry credentials.');
  return url;
}
function defaults(){return {schema:1,enabled:true,country:'unselected',directoryCountry:'unselected',overrides:{},directoryEnabled:true,removed:[],custom:[],league:'nhl',following:[],followingTargets:[]};}
function country(value){return value==='unselected'||typeof value==='string'&&/^[A-Z]{2}$/.test(value);}
function descriptor(value){
  if(!value||!kinds.has(value.kind)||Object.keys(value).some(key=>!['kind','url','title'].includes(key)))throw Error('Invalid public source.');
  publicURL(value.url);if(value.title!==undefined&&(typeof value.title!=='string'||value.title.length>160))throw Error('Invalid source title.');
  return clone(value);
}
function sourceRecord(value){
  if(!value||!id(value.id)||typeof value.title!=='string'||value.title.length>1024||typeof value.defaultEnabled!=='boolean'||
    !Array.isArray(value.mediaTypes)||value.mediaTypes.length>16||!Array.isArray(value.permittedActions)||!value.permittedActions.every(v=>actions.has(v))||
    !value.eligibility||!['worldwide','countries','publisher'].includes(value.eligibility.kind)||
    !Array.isArray(value.eligibility.allowedCountries)||value.eligibility.allowedCountries.length>256||
    !value.eligibility.allowedCountries.every(v=>/^[A-Z]{2}$/.test(v)))throw Error('The source metadata is invalid.');
  return clone(value);
}
function preferences(value){
  if(value&&value.directoryEnabled===undefined)value={...value,directoryEnabled:true};
  if(value&&value.directoryCountry===undefined)value={...value,directoryCountry:'unselected'};
  if(value&&value.followingTargets===undefined)value={...value,followingTargets:[]};
  if(!value||value.schema!==1||typeof value.enabled!=='boolean'||typeof value.directoryEnabled!=='boolean'||!country(value.country)||!country(value.directoryCountry)||!value.overrides||
    typeof value.overrides!=='object'||Array.isArray(value.overrides)||Object.keys(value.overrides).length>128||
    Object.entries(value.overrides).some(([key,v])=>!id(key)||typeof v!=='boolean')||
    !Array.isArray(value.removed)||value.removed.length>2000||!value.removed.every(id)||
    !Array.isArray(value.custom)||value.custom.length>32||!leagues.some(([key])=>key===value.league))throw Error('Invalid saved source settings.');
  discovery.followedTargets(value);
  value.custom.forEach(entry=>{descriptor(entry.descriptor);sourceRecord(entry.source);if(!/^custom-[a-f0-9]{24}$/.test(entry.source.id))throw Error('Invalid source identity.');});
  return clone(value);
}
function itemRecord(value,sourceId){
  if(!value||value.sourceId!==sourceId||!id(value.id)||typeof value.title!=='string'||value.title.length>4096||
    typeof value.creator!=='string'||value.creator.length>4096||!['movie','episode','musicVideo','audio','audiobook','book','image','tvChannel'].includes(value.kind)||typeof value.hasChildren!=='boolean'||!Array.isArray(value.permittedActions)||
    !value.permittedActions.every(v=>actions.has(v))||!Array.isArray(value.allowedCountries)||
    value.allowedCountries.length>256||!value.allowedCountries.every(v=>/^[A-Z]{2}$/.test(v))||
    value.catalogCursor!=null&&(typeof value.catalogCursor!=='string'||value.catalogCursor.length>4096))throw Error('The source returned an invalid item.');
  publicURL(value.sourceUrl);
  if(value.artwork?.url)publicURL(value.artwork.url);
  return clone(value);
}
function pageRecord(value,sourceId){
  if(!value||value.schema!==1||value.sourceId!==sourceId||!Array.isArray(value.items)||value.items.length>50||
    value.nextCursor!=null&&(typeof value.nextCursor!=='string'||value.nextCursor.length>4096))throw Error('The source returned an invalid page.');
  if(new Set(value.items.map(item=>item.id)).size!==value.items.length)throw Error('The source repeated a title.');
  return {...clone(value),items:value.items.map(item=>itemRecord(item,sourceId))};
}
function seedRecord(value){
  if(!value||value.schema!==1||!Array.isArray(value.sources)||value.sources.length>128||
    !Array.isArray(value.pages)||value.pages.length>256||!Array.isArray(value.plans)||value.plans.length>1024||
    bytes(JSON.stringify(value))>MAX)throw Error('The packaged catalog is invalid.');
  value.sources.forEach(sourceRecord);
  value.pages.forEach(row=>pageRecord(row.response,row.sourceId));
  return clone(value);
}
export function bookSections(text){
  if(typeof text!=='string'||!text.length||bytes(text)>4*1048576)throw Error('The complete book text is invalid.');
  const pages=[];let start=0;
  while(start<text.length){let end=Math.min(start+12000,text.length);const last=text.charCodeAt(end-1);if(end<text.length&&last>=0xd800&&last<=0xdbff)end--;pages.push(text.slice(start,end));start=end;}
  return pages;
}
export function bookRecord(value,item){
  if(!value||Object.keys(value).sort().join(',')!==['schema','sourceId','itemId','mimeType','byteCount','contentSha256','item','text'].sort().join(',')||
    value.schema!==1||value.sourceId!=='gutenberg'||value.sourceId!==item.sourceId||value.itemId!==item.id||
    !['book-11','book-1342'].includes(value.itemId)||value.mimeType!=='text/plain'||!Number.isSafeInteger(value.byteCount)||
    value.byteCount<=0||value.byteCount>1048576||typeof value.contentSha256!=='string'||!/^[a-f0-9]{64}$/.test(value.contentSha256)||
    typeof value.text!=='string'||bytes(value.text)!==value.byteCount||value.text.includes('\0'))throw Error('The complete reviewed book response is invalid.');
  const canonical=itemRecord(value.item,item.sourceId);
  if(canonical.id!==item.id||canonical.kind!=='book'||canonical.hasChildren||!canonical.permittedActions.includes('read')||
    canonical.allowedCountries.length!==1||canonical.allowedCountries[0]!=='US')throw Error('The book identity or rights changed.');
  const number=item.id.slice(5),start='*** START OF THE PROJECT GUTENBERG EBOOK '+number+' ***',end='*** END OF THE PROJECT GUTENBERG EBOOK '+number+' ***';
  if(!value.text.includes(start)||value.text.lastIndexOf(end)<=value.text.indexOf(start)+start.length)throw Error('The service returned an incomplete book.');
  // The fixed shared Rust HTTP operation checks the reviewed edition's exact SHA256
  // and canonical metadata before returning this bounded anonymous response.
  return {...value,item:canonical};
}
export function createPublicClient(options){
  const seed=seedRecord(options.seed);let prefs=defaults(),generation=0,ready=false,notice='',blocked=0,scope=0,persistence=Promise.resolve(),initialization;
  const transport=options.fetch||globalThis.fetch,controllers=new Set(),listeners=new Set();
  const context=()=>options.context?options.context():null;
  const emit=()=>{for(const fn of listeners)fn();};
  const current=(own,account,signal)=>{if(own!==generation||account!==context()||signal?.aborted)throw abort();};
  function cancelReads(){generation++;for(const controller of controllers)controller.abort();}
  function cancel(){scope++;cancelReads();}
  function sources(){return [...seed.sources,...prefs.custom.map(row=>row.source)].map(source=>{
    const copy=clone(source),allowed=copy.eligibility.allowedCountries;
    copy.eligibility.eligible=!allowed.length||allowed.includes(prefs.country);
    if(!copy.eligibility.eligible)copy.eligibility.reason='Choose a supported content country in Libraries & sources.';
    return copy;
  });}
  function source(id){return sources().find(value=>value.id===id);}
  function enabled(id){const value=source(id);return !!(prefs.enabled&&value?.eligibility.eligible&&(Object.hasOwn(prefs.overrides,id)?prefs.overrides[id]:value.defaultEnabled));}
  function removed(item){return prefs.removed.includes(item.sourceId+'/'+item.id);}
  function visible(item){return !!(item&&enabled(item.sourceId)&&!removed(item)&&(!item.allowedCountries?.length||item.allowedCountries.includes(prefs.country)));}
  function init(){
    if (!initialization) initialization=(async()=>{
      try{const raw=await options.storage?.getItem(KEY);if(raw){if(bytes(raw)>65536)throw Error('limit');prefs=preferences(JSON.parse(raw));}}
      catch(_){prefs=defaults();prefs.enabled=false;notice='Saved source settings could not be read. Review and enable your sources again.';}
      ready=true;emit();
    })();
    return initialization;
  }
  function change(update,{sourceChange=true}={}){
    const account=context(),own=scope;
    const task=persistence.then(async()=>{
      await init();
      if(own!==scope||account!==context())throw abort();
      const next=clone(prefs);update(next);
      const validated=preferences(next),raw=JSON.stringify(validated);
      if(bytes(raw)>65536)throw Error('The saved source list is full.');
      try{
        if(!options.storage?.setItem)throw Error('Storage is unavailable.');
        await options.storage.setItem(KEY,raw);
      }catch(_){throw Error(sourceChange?'Could not save source settings. Try again.':'Could not save your Sports follows. Try again.');}
      if(sourceChange)cancelReads();
      prefs=validated;notice='';emit();
      if(sourceChange)options.changed?.();
    });
    persistence=task.catch(()=>{});
    return task;
  }
  function inputFor(sourceId,operation,extra={}){
    if(!ready||!enabled(sourceId))throw Error('This source is off or unavailable in your selected country.');
    const custom=prefs.custom.find(row=>row.source.id===sourceId);
    return {operation:(custom?'externalSource':'freeLibrary')+operation,sourceId,country:prefs.country,
      enabled:true,freeLibrariesEnabled:true,...(custom?{source:descriptor(custom.descriptor)}:{}),...extra};
  }
  function offline(input){
    if(input.operation==='freeLibrarySources')return {schema:1,sources:sources().filter(value=>!value.id.startsWith('custom-'))};
    if(input.operation==='freeLibraryBrowse'&&!input.query){
      const row=seed.pages.find(row=>row.sourceId===input.sourceId&&(row.parentItemId??null)===(input.parentItemId??null)&&(row.cursor??null)===(input.cursor??null));
      if(row)return clone(row.response);
    }
    if(input.operation==='freeLibraryPlan'){
      const row=seed.plans.find(row=>row.sourceId===input.sourceId&&row.itemId===input.itemId&&row.action===(input.action||'play'));
      if(row)return clone(row.response);
    }
    return null;
  }
  function endpoint(){
    if(options.configuration?.schema!==1||!options.configuration.base)throw Error('Online public browsing is unavailable in this package. Reviewed downloaded catalog entries remain available.');
    const url=publicURL(options.configuration.base);
    if(url.pathname!=='/'||url.search)throw Error('Invalid public service configuration.');
    return url.origin+'/Bluefin/Public/v1/read';
  }
  async function read(input,signal){
    const own=generation,account=context();current(own,account,signal);
    const resource=['freeLibraryResource','externalSourceResource'].includes(input.operation),limit=resource?MAX_RESOURCE_RESPONSE:MAX;
    const encoded=JSON.stringify(input);if(bytes(encoded)>16384)throw Error('The public request is too large.');
    const local=offline(input);if(local!==null){await Promise.resolve();current(own,account,signal);return local;}
    if(Date.now()<blocked)throw Error('Public browsing is waiting for the service retry delay.');
    if(controllers.size>=4)throw Error('Wait for the current public requests.');
    const url=endpoint(),controller=new AbortController();controllers.add(controller);
    const abortRequest=()=>controller.abort();signal?.addEventListener('abort',abortRequest,{once:true});
    let timer;
    const timed=new Promise((_,reject)=>{timer=setTimeout(()=>{controller.abort();reject(Error('The public source took too long to respond.'));},resource||input.operation==='freeLibraryReadText'?30000:input.sourceId==='gutenberg'||input.operation==='publicLiveGuide'?35000:15000);});
    const work=(async()=>{
      const response=await transport(url,{method:'POST',credentials:'omit',redirect:'error',referrerPolicy:'no-referrer',cache:'no-store',
        headers:{Accept:'application/json','Content-Type':'application/json'},body:encoded,signal:controller.signal});
      current(own,account,signal);
      if(response.redirected||response.url&&response.url!==url)throw Error('The public service redirected this request.');
      if(!response.ok){
        if(response.status===429||response.status===503){
          const hint=response.headers.get('retry-after'),seconds=/^\d+$/.test(hint||'')?Number(hint):Math.max(0,(Date.parse(hint)-Date.now())/1000);
          blocked=Date.now()+Math.min(900,Math.max(1,Number.isFinite(seconds)?seconds:30))*1000+Math.floor(Math.random()*500);
        }
        throw Error('The public source is unavailable ('+response.status+'). Retry or open its original page.');
      }
      if(Number(response.headers.get('content-length'))>limit)throw Error('The public response is too large.');
      let text='';
      if(response.body?.getReader&&typeof TextDecoder==='function'){
        const reader=response.body.getReader(),decoder=new TextDecoder('utf-8',{fatal:true});let size=0;
        while(true){const part=await reader.read();if(part.done)break;size+=part.value.byteLength;if(size>limit){await reader.cancel();throw Error('The public response is too large.');}text+=decoder.decode(part.value,{stream:true});current(own,account,signal);}
        text+=decoder.decode();
      }else{text=await response.text();if(text.length>limit||bytes(text)>limit)throw Error('The public response is too large.');}
      current(own,account,signal);return JSON.parse(text);
    })().finally(()=>controllers.delete(controller));
    try{return await Promise.race([work,timed]);}
    finally{clearTimeout(timer);controller.abort();signal?.removeEventListener('abort',abortRequest);}
  }
  async function browse(sourceId,extra={},signal){
    const page=pageRecord(await read(inputFor(sourceId,'Browse',extra),signal),sourceId);
    return page;
  }
  async function plan(item,action='play',signal){
    if(!visible(item)||!item.permittedActions.includes(action))throw Error('This action is unavailable for this item.');
    const input=inputFor(item.sourceId,'Plan',{itemId:item.id,action,...(item.catalogCursor?{cursor:item.catalogCursor}:{})});
    const value=await read(input,signal);
    if(!visible(item)||!value||value.schema!==1||value.sourceId!==item.sourceId||value.itemId!==item.id||
      value.item?.id!==item.id||value.item?.sourceId!==item.sourceId)throw Error('The selected item changed.');
    itemRecord(value.item,item.sourceId);publicURL(value.streamUrl);return value;
  }
  async function readBook(item,signal){
    if(!ready||prefs.country!=='US'||!visible(item)||item.sourceId!=='gutenberg'||item.kind!=='book'||
      !['book-11','book-1342'].includes(item.id)||!item.permittedActions.includes('read'))throw Error('This reviewed book is off or unavailable in your selected country.');
    const own=generation,account=context();
    const input={operation:'freeLibraryReadText',sourceId:'gutenberg',itemId:item.id,country:prefs.country,enabled:true,freeLibrariesEnabled:true};
    const value=bookRecord(await read(input,signal),item);
    current(own,account,signal);if(!visible(item)||prefs.country!=='US')throw abort();
    return value;
  }
  async function readResource(item,action=item.kind==='image'?'download':'read',signal){
    if(!visible(item)||item.hasChildren||!['book','image'].includes(item.kind)||!item.permittedActions.includes(action))throw Error('This complete resource is unavailable.');
    const own=generation,account=context(),input=inputFor(item.sourceId,'Resource',{itemId:item.id,action,...(item.catalogCursor?{cursor:item.catalogCursor}:{})});
    const value=resourceRecord(await read(input,signal),item,action,itemRecord);
    current(own,account,signal);if(!visible(value.item))throw abort();
    return value;
  }
  async function guide(channelIds,signal){
    if(!channelIds.length||channelIds.length>40||options.freeTVEnabled && !options.freeTVEnabled())return {};
    return directory.guidePrograms(await read({operation:'publicLiveGuide',channelIds},signal),channelIds);
  }
  function directoryAvailable(){return ready&&prefs.directoryEnabled&&(!options.freeTVEnabled||options.freeTVEnabled());}
  async function directoryBrowse(extra={},signal){
    if(!directoryAvailable())throw Error('This public channel directory is off.');
    if(Object.keys(extra).some(key=>!['query','cursor'].includes(key)))throw Error('Invalid public channel filter.');
    const input={operation:'publicLiveDirectoryBrowse',providerId:directory.provider,enabled:true,freeTVEnabled:true,country:prefs.directoryCountry,...extra};
    const value=directory.page(await read(input,signal),prefs.directoryCountry);
    if(!directoryAvailable())throw abort();return value;
  }
  async function directoryPlan(id,signal){
    if(!directoryAvailable()||!directory.id(id))throw Error('This public channel is unavailable.');
    const value=directory.channel(await read({operation:'publicLiveDirectoryPlan',providerId:directory.provider,enabled:true,freeTVEnabled:true,country:prefs.directoryCountry,channelId:id},signal),id);
    if(!directoryAvailable()||prefs.directoryCountry!=='unselected'&&value.country!==prefs.directoryCountry)throw abort();
    return value;
  }
  function youtubeScope(input,sourceId){
    const own=generation,account=context(),selected=youtube.prepare(input);
    const valid=()=>{
      if(!ready||own!==generation||account!==context()||!prefs.enabled)return false;
      if(!sourceId)return true;
      const saved=prefs.custom.find(row=>row.source.id===sourceId);
      if(!enabled(sourceId)||saved?.descriptor.kind!=='youtube')return false;
      try{return youtube.prepare(saved.descriptor.url).watchUrl===selected.watchUrl;}catch(_){return false;}
    };
    if(!valid())throw Error('Enable this YouTube source in Libraries & sources before browsing.');
    return {source:selected,current:valid};
  }
  function youtubeSource(sourceId){
    const saved=prefs.custom.find(row=>row.source.id===sourceId);
    return saved?.descriptor.kind==='youtube'?saved.descriptor.url:null;
  }
  async function youtubeBrowse(input,cursor,sourceId,signal){
    const scope=youtubeScope(input,sourceId);
    if(Date.now()<blocked)throw Error('Public browsing is waiting for the service retry delay.');
    if(controllers.size>=4)throw Error('Wait for the current public requests.');
    const base=endpoint().slice(0,-'/Bluefin/Public/v1/read'.length),controller=new AbortController();
    const cancel=()=>controller.abort();signal?.addEventListener('abort',cancel,{once:true});
    if(signal?.aborted)controller.abort();controllers.add(controller);
    try{return await youtube.read({fetch:transport,origin:base,source:scope.source,cursor,signal:controller.signal,current:scope.current});}
    catch(error){if(error.status===429||error.status===503)blocked=Date.now()+30000;throw error;}
    finally{controller.abort();controllers.delete(controller);signal?.removeEventListener('abort',cancel);}
  }
  async function chapters(book,signal){
    if(!visible(book)||!book.hasChildren||book.kind!=='audiobook')throw Error('This book is unavailable.');
    const rows=[],seen=new Set(),cursors=new Set();let cursor;
    for(let page=0;page<32;page++){
      if(!visible(book))throw abort();
      const extra=book.catalogCursor?{cursor:cursor||book.catalogCursor}:{parentItemId:book.id,...(cursor?{cursor}:{})};
      const result=await browse(book.sourceId,extra,signal);
      for(const item of result.items)if(!seen.has(item.id)&&visible(item)&&item.permittedActions.includes('play')&&!item.hasChildren&&['audio','audiobook'].includes(item.kind)){seen.add(item.id);rows.push(item);}
      if(rows.length>512)throw Error('This book exceeds the supported chapter count.');
      if(!result.nextCursor)return rows;
      if(cursors.has(result.nextCursor))throw Error('The source repeated a chapter page.');
      cursor=result.nextCursor;cursors.add(cursor);
    }
    throw Error('This book exceeds the supported chapter page count.');
  }
  async function addSource(raw){
    const value=await read({operation:'externalSourceInspect',source:descriptor(raw),country:prefs.country});
    if(value?.schema!==1||!value.descriptor||!value.source)throw Error('The source could not be inspected.');
    const saved={descriptor:descriptor(value.descriptor),source:sourceRecord(value.source)};
    if(!/^custom-[a-f0-9]{24}$/.test(saved.source.id))throw Error('Invalid source identity.');
    await change(next=>{const old=next.custom.findIndex(row=>row.source.id===saved.source.id);if(old>=0)next.custom[old]=saved;else{if(next.custom.length>=32)throw Error('The source list is full.');next.custom.push(saved);}next.overrides[saved.source.id]=true;});
    return saved.source;
  }
  function followsTarget(target){return discovery.follows(prefs,target);}
  function follows(team,league){
    try{return followsTarget(discovery.legacyTarget(league,team?.id));}
    catch(_){return false;}
  }
  function saveFollow(target,enabled){
    return change(next=>discovery.toggleFollow(next,target,enabled),{sourceChange:false});
  }
  async function follow(team,league){await saveFollow(discovery.legacyTarget(league,team?.id));}
  const sportDiscovery=(selection,signal)=>read(discovery.model.request(selection),signal);
  async function sports(operation,fields,signal){
    if(!['publicSportsScoreboard','publicSportsTeams','publicSportsEvent','publicSportsStandings'].includes(operation))throw Error('Invalid public sports operation.');
    const value=await read({operation,...fields},signal);
    if(value?.schema!==1||value.provider!=='ESPN'||value.league!==fields.league)throw Error('Invalid public sports response.');
    return value;
  }
  return {init,cancel,source,sources,enabled,visible,removed,browse,plan,readBook,readResource,guide,directoryAvailable,directoryBrowse,directoryPlan,chapters,addSource,sports,sportDiscovery,follow,follows,followsTarget,followTarget:saveFollow,followingTargets:()=>discovery.followedTargets(prefs),youtubeScope,youtubeSource,youtubeBrowse,
    get ready(){return ready;},get revision(){return generation;},get notice(){return notice;},
    preferences:()=>clone(prefs),subscribe:fn=>{listeners.add(fn);return()=>{listeners.delete(fn);};},
    setDirectory:value=>change(next=>{next.directoryEnabled=!!value;}),
    setMaster:value=>change(next=>{next.enabled=!!value;}),
    setCountry:value=>{if(!country(value))return Promise.reject(Error('Choose a two-letter country code.'));return change(next=>{next.country=value;});},
    setDirectoryCountry:value=>{if(!country(value))return Promise.reject(Error('Choose a two-letter broadcaster country code.'));return change(next=>{next.directoryCountry=value;});},
    setSource:(id,value)=>change(next=>{if(!source(id))throw Error('Unknown source.');next.overrides[id]=!!value;}),
    remove:item=>change(next=>{const key=item.sourceId+'/'+item.id;if(!id(key))throw Error('Invalid item.');if(!next.removed.includes(key))next.removed.push(key);}),
    restore:()=>change(next=>{next.removed=[];next.overrides={};}),
    removeSource:id=>change(next=>{next.custom=next.custom.filter(row=>row.source.id!==id);delete next.overrides[id];}),
    setLeague:async value=>{if(!leagues.some(([key])=>key===value))throw Error('Unknown league.');prefs.league=value;emit();await persist(JSON.stringify(prefs));}
  };
}
export function pageWindow(){
  return {pages:[],known:[{index:0,start:0,cursor:null,count:null}],frontier:0,terminal:null,endIndex:null,cursorRevision:0,retryIndex:0,continuePending:false,error:'',pending:false};
}
export function pagePoint(state,index){
  if(!Number.isInteger(index)||index<0||!state.known[index]||state.endIndex!==null&&index>state.endIndex)return null;
  while(index>0&&state.known[index].cursor===undefined)index--;
  return state.known[index].cursor===undefined?null:state.known[index];
}
export function followingPage(state,index){
  return state.endIndex!==null&&index>=state.endIndex?null:state.known[index+1]||null;
}
export function addPage(state,cursor,page){
  var entry=state.known.find(function(x){return x.cursor!==undefined&&x.cursor===cursor;});
  if(!entry||!Array.isArray(page.items)||page.items.length>50)throw Error('Invalid source page.');
  if(entry.count!==null&&entry.count!==page.items.length)throw Error('The source changed its page boundaries. Refresh this source.');
  var end=entry.start+page.items.length,next=page.nextCursor==null?null:page.nextCursor,successor=state.known[entry.index+1];
  if(end>100000)throw Error('The source exceeds the browse limit.');
  if(next!==null){
    if(typeof next!=='string'||!next||next.length>4096||state.known.some(function(x){return x.index!==entry.index+1&&x.cursor===next;}))throw Error('The source repeated its page cursor.');
    if(!successor&&state.known.length>=2048)throw Error('The source exceeds the page limit.');
    if(successor&&successor.start!==end)throw Error('The source changed its page boundaries. Refresh this source.');
  }else if(end<state.frontier)throw Error('The source ended before its existing titles. Refresh this source.');
  if(next!==null){
    if(successor){
      if(successor.cursor!==next){
        state.cursorRevision++;
        successor.cursor=next;
        state.known.forEach(function(point){if(point.index>successor.index)delete point.cursor;});
        if(state.retryIndex>=successor.index){state.retryIndex=successor.index;state.continuePending=false;state.error='';}
      }
    }else state.known.push({index:entry.index+1,start:end,cursor:next,count:null});
    if(state.endIndex===entry.index){state.endIndex=null;state.terminal=null;}
  }else{
    state.endIndex=entry.index;state.terminal=end;
    state.known.forEach(function(point){if(point.index>entry.index)delete point.cursor;});
  }
  entry.count=page.items.length;state.frontier=Math.max(state.frontier,end);
  state.pages=state.pages.filter(function(x){return x.index!==entry.index;});
  state.pages.push({index:entry.index,start:entry.start,cursor:cursor,items:page.items,next:null});
  state.pages.sort(function(a,b){return a.index-b.index;});
  state.pages.forEach(function(part){var after=followingPage(state,part.index);part.cursor=state.known[part.index].cursor;part.next=after&&after.cursor!==undefined?after.cursor:null;});
  var anchor=state.pages.findIndex(function(x){return x.index===entry.index;}),left=anchor,right=anchor;
  while(left>0&&state.pages[left-1].index+1===state.pages[left].index)left--;
  while(right+1<state.pages.length&&state.pages[right].index+1===state.pages[right+1].index)right++;
  state.pages=state.pages.slice(left,right+1);
  while(state.pages.length>4){if(entry.index===state.pages[0].index)state.pages.pop();else state.pages.shift();}
  return state;
}
export function loadCatalogPages(state,index,read,current,changed){
  var point=pagePoint(state,index),budget=0;
  if(!point)return Promise.reject(Error('This page is unavailable. Refresh the source.'));
  state.error='';state.continuePending=false;
  function step(){
    if(!current())return Promise.reject(abort());
    state.retryIndex=point.index;
    var revision=state.cursorRevision,cursor=point.cursor,at=point.index;
    return Promise.resolve().then(function(){if(!current())throw abort();return read(cursor);}).then(function(page){
      if(!current()||revision!==state.cursorRevision)throw abort();
      addPage(state,cursor,page);if(changed)changed(state);
      var following=followingPage(state,at);
      if(!following||page.items.length&&at>=index)return page;
      point=pagePoint(state,at<index?index:following.index);
      if(!point||point.index<=at)throw Error('This source cannot continue safely. Refresh it.');
      state.retryIndex=point.index;
      if(++budget>=5){state.continuePending=true;throw Error('Five source pages were read. Continue browsing to try the next unread page.');}
      return step();
    });
  }
  return step().catch(function(error){if(!current())throw abort();if(error.name!=='AbortError')state.error=error.message;throw error;});
}
export function catalogGeometry(state,rowHeight){
  if(!Number.isFinite(rowHeight)||rowHeight<=0||rowHeight>2000)throw Error('Invalid catalog row height.');
  const first=state.pages[0],last=state.pages.at(-1),start=first?.start||0,end=last?last.start+last.items.length:0;
  const total=state.terminal===null?state.frontier:state.terminal;
  return {start,end,leading:start*rowHeight,trailing:Math.max(0,total-end)*rowHeight};
}
export function publicMediaPlan(value){
  if(!value||value.schema!==1||!id(value.itemId)||value.item?.id!==value.itemId||value.item?.sourceId!==value.sourceId||
    value.item.hasChildren!==false||!['movie','episode','musicVideo','audio','audiobook','tvChannel'].includes(value.item.kind)||
    !value.item.permittedActions?.includes('play'))throw Error('The media plan is invalid. Select an individual playable title or audiobook chapter.');
  const url=publicURL(value.streamUrl),mime=String(value.mimeType||'').split(';')[0].trim().toLowerCase();
  if(['application/vnd.apple.mpegurl','application/x-mpegurl','audio/mpegurl','audio/x-mpegurl'].includes(mime)){
    if(!/\.m3u8$/i.test(url.pathname))throw Error('This public HLS address is unsupported. Open its original publisher.');
    return {kind:'hls',url:url.href};
  }
  if(!/^(audio|video)\//.test(mime)||/(mpegurl|dash\+xml)/i.test(mime)||/\.(m3u8|mpd)$/i.test(url.pathname))throw Error('Open this stream at its original publisher; this native path supports direct files and clear HLS.');
  return {kind:'file',url:url.href};
}
export function directMediaPlan(value){
  const plan=publicMediaPlan(value);
  if(plan.kind!=='file')throw Error('Use the adaptive player for this HLS stream.');
  return plan.url;
}

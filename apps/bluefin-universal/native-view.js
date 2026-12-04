// Native-style progressive presentation. Server/account/media authority stays
// in Rust. Optional Wasm supplies the strict PQ device protocol; this module
// never converts a paired connection into an HTTP bearer session.
(() => {
'use strict';
const app=document.getElementById('app'), media=document.getElementById('media');
const runtime=()=>window.BluefinRuntime;
const launched=globalThis.takeBluefinLaunch?.()||'';
const state={phase:'browse',base:hostedBase(),server:null,options:{},session:null,mode:'mesh',
  tab:'Home',route:{kind:'public_home'},rows:[],shelves:[],back:[],sheet:launched?'invite':null,
  code:launched,remember:false,pairing:null,pairingView:0,device:null,invitation:null,inviteView:0,inviteTimer:null,inviteExpiryTimer:null,
  busy:false,error:'',notice:'',epoch:0,capabilities:null,capability:null,player:null,expanded:false,nowPanel:'artwork',
  featured:null,homeHistory:null,facets:null,search:null,sportsPreferences:null,
  queue:[],unshuffledQueue:[],queueIndex:0,shuffle:false,repeat:'off',query:'',local:false,localQuery:'',localSnapshot:null,images:new Map(),imageEpoch:0};
let modalWasOpen=false,focusReturn=null,pageRetired=false,authTask=false,playbackGeneration=0,leaseRenew=null,progressTimer=null,meshPoll=null,hlsPromise,meshRetirement=null;
let renderedRoute=null,pendingRouteFocus=null;
let peerPreparation=null,peerRetirement=null;
const sportsFollowNames=new Map();
let discoveryVisualUpdates=[];
let meshBeginStarted=false,watchRoom=null,roomList=null,videoRoomActions=null;
let meshAuthentication=null;
let deviceApproval=null,deviceApprovalRevision=0,deviceApprovalExpiry=null;
let localLibrary=null,routeController=null,lyricsView=null,lyricsFrame=null;
let youtubePlayback=null,youtubeApiPromise=null,youtubeGeneration=0;
const publicYouTube=window.BluefinPublicYouTube?.create({engine:()=>runtime().engine(),origin:()=>youtubePageOrigin()});
const deviceLinks=window.BluefinDeviceLinks?.create({engine:()=>runtime().engine(),changed:()=>{if(!pageRetired&&state.sheet==='devices')render();},logo:connectLogo,playPeer:playPeerAudio,stopPeer:stopPeerAudio,beforeForgetPeer:async issuer=>{if(state.player?.mode==='peer'&&state.player.peerIssuer===issuer)await stopPlayback();},account:()=>{state.sheet='invite';state.error='';render();}});
let connectedDeviceLinks=null,connectedDeviceOwner=null;
function retireConnectedDevice(){const owner=connectedDeviceLinks;connectedDeviceLinks=null;connectedDeviceOwner=null;owner?.destroy();}
async function openConnectedDevice(){
 assertLive();
 if(state.mode!=='mesh'||!state.session?.handle)throw Error('Connect to a library through Bluefin Connect before managing its device.');
 if(!window.BluefinDeviceLinks?.createServer)throw Error('Reload Bluefin to load connected device controls.');
 retireConnectedDevice();const owner={epoch:state.epoch,session:state.session,handle:state.session.handle};connectedDeviceOwner=owner;
 const allowed=()=>!pageRetired&&connectedDeviceOwner===owner&&state.epoch===owner.epoch&&state.session===owner.session&&state.session?.handle===owner.handle&&state.mode==='mesh';
 const visible=()=>state.sheet==='connectedDevice'&&!state.expanded;
 connectedDeviceLinks=window.BluefinDeviceLinks.createServer({engine:()=>runtime().engine(),allowed,visible,logo:connectLogo,
  changed:()=>{if(allowed()&&visible())render();},request:async body=>{
   if(!allowed()||!visible())throw Error('The connected library changed. Open its device controls again.');
   const result=await api('Bluefin/Connect/Devices','POST',body);
   if(!allowed()||!visible())throw Error('The connected library changed during this request.');
   return result;
  }});
 state.sheet='connectedDevice';state.expanded=false;state.error='';state.notice='';render();
 await connectedDeviceLinks.act('status');
}
// The included collection and custom public feeds remain independent of accounts.
const freeLibraries=window.BluefinFreeLibraries?.create({
 engine:()=>runtime().engine(),
 context:()=>({epoch:state.epoch,session:state.session,retired:pageRetired}),
 changed:()=>{
  if(pageRetired)return;
  if(state.player?.mode==='free'&&!freeLibraries.allowedItem(state.player.freeItem))stopPlayback(false).catch(()=>{});
   if(youtubePlayback?.librarySelection&&(!freeLibraries.snapshot().preferences.enabled||youtubePlayback.publicSourceId&&!freeLibraries.sourceEnabled(youtubePlayback.publicSourceId)))closeYouTubePlayer(false);
  render();
 }
});
async function freeTask(task){
 if(pageRetired)return;const epoch=state.epoch;let route=state.route;state.error='';
 try{const work=task();route=state.route;await work;}catch(error){if(!pageRetired&&epoch===state.epoch&&route===state.route&&error.name!=='AbortError')state.error=String(error.message||error);}
 finally{if(!pageRetired&&epoch===state.epoch&&route===state.route)render();}
}
function freeAction(label,task,cls='',symbol){return button(label,()=>freeTask(task),cls,symbol);}
function freeTypes(scope){return scope==='Music'||scope==='music'?['audio','audiobook','radio']:scope==='Movies'||scope==='movies'||scope==='publicMovies'?['movie','video']:null;}
function freeLink(label,url,className=''){
 const safe=window.BluefinFreeLibraries?.publicURL(url);if(!safe)return node('span',label,className);
 const link=node('a',label,className);link.href=safe;link.target='_blank';link.rel='noopener noreferrer';link.referrerPolicy='no-referrer';return link;
}
function freeCredits(item){
 const credits=node('div',undefined,'free-credits');credits.append(node('p',item.attribution||[item.title,item.creator].filter(Boolean).join(' · ')));
 const links=node('div',undefined,'source-links');links.append(freeLink('Original source',item.sourceUrl));
 if(item.license?.url)links.append(freeLink(item.license?.name||'License',item.license?.url));else if(item.license?.name)links.append(node('span',item.license?.name));
 if(item.artwork){
  if(item.artwork.attribution)credits.append(node('p','Artwork: '+item.artwork.attribution));
  if(item.artwork.sourceUrl)links.append(freeLink('Artwork source',item.artwork.sourceUrl));
  if(item.artwork.licenseUrl)links.append(freeLink(item.artwork.licenseName||'Artwork license',item.artwork.licenseUrl));
 }
 credits.append(links);return credits;
}
function freeArtwork(element,item){
 const url=window.BluefinFreeLibraries?.mediaURL(item?.artwork?.url);if(!url)return;
 const image=node('img');image.alt='';image.crossOrigin='anonymous';image.referrerPolicy='no-referrer';image.loading='lazy';image.decoding='async';
 image.onerror=()=>image.remove();image.src=url;element.append(image);
}
function freeCard(item){
 const card=freeAction('',()=>openFreeItem(item.sourceId,item.id,item),'poster free-poster'+(['audio','audiobook','radio'].includes(item.kind)?' album':''));
 const art=node('div',undefined,'artwork'+(['audio','audiobook','radio'].includes(item.kind)?' square':' landscape'));
 art.append(icon(['audio','audiobook','radio'].includes(item.kind)?'music':'movies'));freeArtwork(art,item);
 const copy=node('span',undefined,'poster-copy');copy.append(node('strong',item.title),node('small',item.creator||item.sourceId),node('small',item.license?.name||'','free-license'));
 card.dataset.focusKey='free|'+item.sourceId+'|'+item.id;card.setAttribute('aria-label',item.title+', '+(item.creator||'')+', '+(item.license?.name||''));card.append(art,copy);return card;
}
function appendFreeShelves(main,scope='Home'){
 if(!freeLibraries)return;
 const snapshot=freeLibraries.snapshot();if(!snapshot.preferences.enabled)return;
 const sources=snapshot.directory.sources.filter(source=>source.enabled&&source.eligible);
 if(!sources.length)return;
 const section=node('section',undefined,'shelf free-library-shelf'),heading=node('div',undefined,'section-heading');
 heading.append(node('h2','Your library'),button('Browse library',()=>navigate('Library'),'plain'),freeAction('Libraries & sources',openFreeSources,'plain','library'));
 section.append(heading);
 const track=node('div',undefined,'shelf-track'),rows=freeLibraries.items({types:freeTypes(scope)});
 const entries=rows.map(item=>freeWork(item,sources.find(source=>source.id===item.sourceId)?.name||item.sourceId));
 for(const work of BluefinBrowse.rankedWorks(entries).slice(0,18))track.append(freeCard(work.first.item));
 section.append(track);main.append(section);
}
function freeWork(item,source){
 const key='free|'+item.sourceId+'|'+item.id,type=({tvShow:'series',audio:'recording'})[item.kind]||item.kind;
 const ids={};if(item.sourceUrl&&item.sourceUrl!==freeLibraries.descriptor(item.sourceId)?.url){
  ids['original:'+item.sourceUrl+'|'+item.title]=item.sourceUrl;
 }
 return {key,title:item.title,type,year:'',ids,item,source,priority:1,open:()=>openFreeItem(item.sourceId,item.id,item),card:()=>freeCard(item)};
}
async function openFreeSources(){
 if(!freeLibraries)throw Error('Reload Bluefin to load library settings.');
 assertLive();routeController?.abort();freeLibraries.cancelBrowse();
 if(state.route.kind!=='free_sources')state.back.push(state.route);
 state.phase=state.session||state.local?'library':'browse';state.route={kind:'free_sources'};state.sheet=null;state.expanded=false;state.error='';render();
 await freeLibraries.refresh();
}
async function freeBack(){
 routeController?.abort();freeLibraries?.cancelBrowse();state.route=state.back.pop()||{kind:state.session?'home':'public_home'};
 await loadRoute();render();
}
function freeSwitch(label,checked,change,id){
 const row=node('label',undefined,'free-switch'),copy=node('span',label,'grow'),input=node('input');input.type='checkbox';input.checked=checked;input.id=id;input.setAttribute('role','switch');
 input.onchange=()=>freeTask(()=>change(input.checked));row.append(copy,input);return row;
}
function freeSourceRow(source,snapshot){
 const row=node('article',undefined,'free-source-row');row.dataset.sourceId=source.id;
 const selected=Object.hasOwn(snapshot.preferences.sourceOverrides,source.id)?snapshot.preferences.sourceOverrides[source.id]===true:source.defaultEnabled===true;
 row.append(freeSwitch(source.name,selected,value=>freeLibraries.setSource(source.id,value),'free-source-'+source.id),node('p',source.description||'','secondary'));
 const info=[...(source.mediaTypes||[]).map(value=>({movie:'Movies',video:'Videos',audio:'Music',audiobook:'Audiobooks',book:'Books',image:'Images',tvChannel:'Live TV',radio:'Radio'})[value]||value)];
 if(source.countries?.length)info.push(source.countries.map(offerMarketName).join(', '));row.append(node('small',info.join(' · '),'secondary'));
 if(!source.eligible)row.append(node('p',snapshot.preferences.country?'This collection is not available for the selected region.':'Choose your region to include this collection.','secondary'));
 const actions=node('div',undefined,'actions');
 if(!['website','youtube'].includes(freeLibraries.descriptor(source.id)?.kind)&&source.mediaTypes?.length){const browse=freeAction('Browse',()=>openFreeSource(source.id),'','library');browse.disabled=!snapshot.preferences.enabled||!source.enabled||!source.eligible;actions.append(browse);}
 else if(freeLibraries.descriptor(source.id)?.kind==='youtube'){
  const play=freeAction('Open in Bluefin',()=>openYouTubeInput(freeLibraries.descriptor(source.id).url,source.name,source.id),'primary','play');
  play.disabled=!snapshot.preferences.enabled||!source.enabled||!source.eligible;actions.append(play);
 }else actions.append(node('span','Opens the provider website','secondary'));
 const descriptor=freeLibraries.descriptor(source.id);
 if(descriptor)actions.append(freeLink('Open source website',descriptor.url),freeAction('Remove source',()=>freeLibraries.removeSource(source.id),'plain danger'));
 row.append(actions);return row;
}
function librariesSourcesView(){
 const main=node('main',undefined,'app-main free-sources');main.id='content';main.dataset.page='free_sources';
 main.append(publicHeader('Libraries & sources',freeBack));
 if(!freeLibraries){main.append(empty('Library settings unavailable','Reload Bluefin to try again.'));return main;}
 const snapshot=freeLibraries.snapshot(),included=group('Included free libraries');
 included.append(freeSwitch('Show included free libraries',snapshot.preferences.enabled,value=>freeLibraries.setEnabled(value),'free-libraries-enabled'),
  node('p','Browse and play free media without an account. Media streams when you choose Play. Your servers, accounts and local files keep their own settings.','secondary'));
 const countries='AD AE AF AG AI AL AM AO AQ AR AS AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM BN BO BQ BR BS BT BV BW BY BZ CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX CY CZ DE DJ DK DM DO DZ EC EE EG EH ER ES ET FI FJ FK FM FO FR GA GB GD GE GF GG GH GI GL GM GN GP GQ GR GS GT GU GW GY HK HM HN HR HT HU ID IE IL IM IN IO IQ IR IS IT JE JM JO JP KE KG KH KI KM KN KP KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MF MG MH MK ML MM MN MO MP MQ MR MS MT MU MV MW MX MY MZ NA NC NE NF NG NI NL NO NP NR NU NZ OM PA PE PF PG PH PK PL PM PN PR PS PT PW PY QA RE RO RS RU RW SA SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ TC TD TF TG TH TJ TK TL TM TN TO TR TT TV TW TZ UA UG UM US UY UZ VA VC VE VG VI VN VU WF WS YE YT ZA ZM ZW'.split(' ').map(code=>[code,offerMarketName(code)]).sort((a,b)=>a[1].localeCompare(b[1]));
 included.append(searchChoice('Your region','free-library-country',snapshot.preferences.country||'',[['','Choose a region'],...countries],value=>freeTask(()=>freeLibraries.setCountry(value))));
 for(const source of snapshot.directory.sources.filter(source=>source.defaultEnabled&&!freeLibraries.descriptor(source.id)))included.append(freeSourceRow(source,snapshot));
 included.append(freeSwitch('Show free TV channels',freeTVEnabled(),setFreeTVEnabled,'free-tv-enabled'));
 if(publicDirectory){
  const settings=publicDirectory.snapshot();
  included.append(freeSwitch('Public channel directory',settings.enabled,value=>{publicDirectory.setEnabled(value);render();},'public-directory-enabled'),
   searchChoice('Broadcaster country','public-directory-country',settings.country,[['','All broadcaster countries'],...countries],value=>{publicDirectory.setCountry(value);render();}));
  if(settings.notice)included.append(node('p',settings.notice,'notice'));
 }main.append(included);
 const more=node('details',undefined,'group free-discovery');more.open=state.route.discover===true;const summary=node('summary','Browse more libraries');more.append(summary);
 more.ontoggle=()=>{state.route.discover=more.open;};
 for(const source of snapshot.directory.sources.filter(source=>!source.defaultEnabled&&!freeLibraries.descriptor(source.id)))more.append(freeSourceRow(source,snapshot));main.append(more);
 const youtube=group('YouTube');
 const ytForm=node('form'),[ytWrap,ytInput]=field('YouTube video, channel, handle or playlist','text',state.route.youtubeInput||'','public-youtube-input');
 ytInput.placeholder='YouTube link, @handle, channel, video or playlist ID';ytInput.required=true;ytInput.maxLength=2048;ytInput.oninput=()=>{state.route.youtubeInput=ytInput.value;};
 const ytOpen=node('button','Open YouTube','primary');ytOpen.type='submit';ytInput.disabled=!snapshot.preferences.enabled;ytOpen.disabled=!snapshot.preferences.enabled;ytForm.append(ytWrap,ytOpen);
 ytForm.onsubmit=event=>{event.preventDefault();freeTask(()=>openYouTubeInput(ytInput.value));};
 youtube.append(node('p','Browse public channels and playlists, then play videos with YouTube’s official player. No Bluefin account is needed.','secondary'),ytForm);main.append(youtube);
 const custom=group('Added libraries');
 for(const source of snapshot.directory.sources.filter(source=>!!freeLibraries.descriptor(source.id)))custom.append(freeSourceRow(source,snapshot));
 for(const descriptor of snapshot.preferences.customSources.filter(value=>!freeLibraries.restored(value))){
  const unavailable=node('article',undefined,'free-source-row');unavailable.append(node('h3',descriptor.title||'Added source'),node('p','This source could not be restored.','secondary'),
   freeAction('Remove unavailable source',()=>freeLibraries.removeDescriptor(descriptor),'danger'));custom.append(unavailable);
 }
 const form=node('form',undefined,'free-source-form');form.append(node('h3','Add a library'));
 const kind=node('select');kind.setAttribute('aria-label','Library format');kind.id='free-source-kind';
 for(const [value,label]of [['catalog','Bluefin public catalog'],['rss','Podcast or media RSS / Atom'],['opds','Book catalog (OPDS)'],['m3u','Public TV or radio playlist (M3U)'],['peertube','PeerTube instance'],['website','Website'],['youtube','YouTube channel or playlist']]){const option=node('option',label);option.value=value;kind.append(option);}
 kind.value=state.route.sourceKind||'catalog';kind.onchange=()=>{state.route.sourceKind=kind.value;url.type=kind.value==='youtube'?'text':'url';};
 const [urlWrap,url]=field('Library URL','url',state.route.sourceURL||'','free-source-url'),[nameWrap,name]=field('Name (optional)','text',state.route.sourceName||'','free-source-name');
 url.type=kind.value==='youtube'?'text':'url';url.placeholder='https://example.org/feed.xml';url.required=true;url.maxLength=4096;name.maxLength=120;url.oninput=()=>{state.route.sourceURL=url.value;};name.oninput=()=>{state.route.sourceName=name.value;};
 const submit=node('button','Add library','primary');submit.type='submit';submit.disabled=snapshot.pending.includes('add-source');
 form.append(kind,urlWrap,nameWrap,submit,node('p','Use a public HTTPS feed. Bluefin reads supported public catalogs without account credentials. Add authenticated media servers below.','secondary'));
 form.onsubmit=event=>{event.preventDefault();const input={kind:kind.value||'catalog',url:url.value.trim(),title:name.value.trim()},ownerRoute=state.route,ownerEpoch=state.epoch,ownerSession=state.session;freeTask(async()=>{if(input.kind==='youtube'){let identity;try{identity=await publicYouTube.prepareSource(input.url);}catch(_){identity=await publicYouTube.prepare(input.url);}input.url=identity.watchUrl;}if(pageRetired||state.route!==ownerRoute||state.epoch!==ownerEpoch||state.session!==ownerSession)throw aborted();const source=await freeLibraries.addSource(input);if(freeLibraries.sourceEnabled(source.id)&&!['website','youtube'].includes(freeLibraries.descriptor(source.id)?.kind))await openFreeSource(source.id);});};custom.append(form);main.append(custom);
 const own=group('Your servers and services');
 if(state.session)own.append(node('p',state.server||state.session.name||'Connected Bluefin server','secondary'),action('Manage server connection',()=>{state.sheet='connections';render();},'','qr'));
 else own.append(action('Connect a media server',openAccountConnection,'','library'));
 own.append(action('Connect with Bluefin',()=>{state.sheet='invite';state.error='';render();},'','qr'),action('Music services',openMusicServices,'','music'),action('On this device',openLocalMusic,'','download'));main.append(own);
 if(snapshot.preferences.removedItemIds.length)main.append(freeAction('Restore hidden free titles',()=>freeLibraries.restoreItems(),'plain'));
 if(snapshot.storageNotice)main.append(node('p',snapshot.storageNotice,'notice'));
 if(snapshot.problem)main.append(node('p',snapshot.problem,'secondary'));
 main.append(status());return main;
}

function youtubeSourceCurrent(route){
 const preferences=freeLibraries?.snapshot();
 return !!preferences?.preferences.enabled&&preferences.revision===route.sourceRevision&&
  (!route.publicSourceId||freeLibraries.sourceEnabled(route.publicSourceId));
}
async function openYouTubeInput(value,title='YouTube',publicSourceId=null){
 if(!publicYouTube)throw Error('Reload Bluefin to load YouTube.');
 const epoch=state.epoch,route=state.route,session=state.session,revision=freeLibraries?.snapshot().revision;
 let source;try{source=await publicYouTube.prepareSource(value);}catch(_){}
 if(pageRetired||epoch!==state.epoch||route!==state.route||session!==state.session||revision!==freeLibraries?.snapshot().revision)return;
 if(!source)return openYouTubePlayer(value,title,null,publicSourceId,true);
 const snapshot=freeLibraries?.snapshot();
 if(!snapshot?.preferences.enabled||publicSourceId&&!freeLibraries.sourceEnabled(publicSourceId))throw Error('Enable this library to browse YouTube.');
 routeController?.abort();freeLibraries.cancelBrowse();closeYouTubePlayer(false);
 if(route.kind!=='youtube_source')state.back.push(route);
 state.phase=state.session||state.local?'library':'browse';
 state.route={kind:'youtube_source',source,publicSourceId,title,sourceRevision:snapshot.revision,consent:false};
 state.sheet=null;state.expanded=false;state.error='';render();
}
function youtubeCatalogMessage(availability){
 return ({
  notConfigured:'YouTube catalogs are not configured on this installation. You can open the original source on YouTube.',
  notFound:'This public source is unavailable or could not be found on YouTube.',
  unavailable:'YouTube could not provide this catalog. Try again or open its original source.',
  cursorExpired:'This catalog page expired. Refresh the source to continue.'
 })[availability]||'This YouTube catalog page could not load.';
}
async function loadYouTubeSourceRoute(route,controller){
 if(!route.consent||route.invalidated||!youtubeSourceCurrent(route))return;
 const epoch=state.epoch,session=state.session;
 route.youtubeController=controller;
 const active=()=>!pageRetired&&state.route===route&&state.epoch===epoch&&state.session===session&&
  route.youtubeController===routeController&&!route.youtubeController.signal.aborted&&!route.invalidated&&youtubeSourceCurrent(route);
 if(route.window){scheduleVirtualViews();return;}
 const starts=new Map([[0,null]]);let frontier=0,terminal=null;
 route.window=window.BluefinBrowse.createWindow(async start=>{
  if(!active())throw aborted();
  if(!starts.has(start))throw Error('Refresh this YouTube source to reopen that page.');
  const page=await publicYouTube.browse(route.source,starts.get(start),route.youtubeController.signal);
  if(!active())throw aborted();
  route.availability=page.availability;
  if(page.availability!=='ready')throw Error(youtubeCatalogMessage(page.availability));
  const end=start+page.items.length;frontier=Math.max(frontier,end);
  if(page.nextCursor){
   if(!page.items.length||starts.size>=2048&&!starts.has(end))throw Error('This YouTube source cannot continue its catalog safely.');
   starts.set(end,page.nextCursor);
  }else terminal=terminal===null?end:Math.max(terminal,end);
  return {Items:page.items.map((item,index)=>({...item,id:'youtube:'+String(start+index)+':'+item.selection.id})),TotalRecordCount:terminal===null?Math.max(frontier,end+20):terminal};
 },{size:20,maxPages:4,current:active,
  pageStart:index=>[...starts.keys()].filter(start=>start<=index).sort((a,b)=>b-a)[0]||0,
  changed:model=>{model.known=terminal!==null;model.total=terminal??frontier;scheduleVirtualViews();}});
 route.loading=true;
 try{await route.window.request(0);}finally{if(active()){route.loading=false;render();}}
}
function youtubeSourceView(){
 const route=state.route,main=node('main',undefined,'app-main youtube-source');main.id='content';main.dataset.page='youtube_source';
 main.append(publicHeader(route.title||'YouTube',freeBack),node('h1',route.source.kind==='handle'?'@'+route.source.id:route.title||'YouTube source'));
 main.append(freeLink('Open original source on YouTube',route.source.watchUrl));
 if(route.invalidated||!youtubeSourceCurrent(route)){
  main.append(empty('Source settings changed','Reopen this source from Libraries & sources to use the current selection.'),
   freeAction('Libraries & sources',openFreeSources,'primary'));return main;
 }
 if(!route.consent){
  main.append(node('p','Browse this public channel or playlist in Bluefin using YouTube API Services. Browsing sends its public identity to Google through Bluefin’s metadata service, which keeps anonymous metadata for up to five minutes. No Bluefin account is needed.','secondary'),
   node('p','Videos open only after you choose one and continue with YouTube’s visible official player. Bluefin does not download YouTube media or add it to your watch history.','secondary'),
   freeLink('YouTube Terms of Service','https://www.youtube.com/t/terms'),
   freeLink('Google Privacy Policy','https://policies.google.com/privacy'),
   freeAction('Agree and browse YouTube',async()=>{if(state.route!==route||!youtubeSourceCurrent(route))throw aborted();route.consent=true;await loadRoute();},'primary'));
  return main;
 }
 const actions=node('div',undefined,'actions');
 actions.append(freeAction('Refresh YouTube source',async()=>{
  if(state.route!==route||!youtubeSourceCurrent(route))throw aborted();route.window?.stop();route.window=null;route.availability=null;await loadRoute();
 }));
 if(route.source.kind==='playlist')actions.append(freeAction('Play playlist',()=>openYouTubePlayer(route.source.watchUrl,route.title,null,route.publicSourceId,true),'primary','play'));
 main.append(actions);
 if(route.window)main.append(virtualList(route.window,{kind:'youtube',label:'YouTube videos',row:item=>{
  const row=node('article',undefined,'free-source-row youtube-source-row');row.dataset.videoId=item.selection.id;
  row.append(node('h3',item.title));
  const open=freeAction('Open video',()=>openYouTubePlayer(item.selection.watchUrl,item.title,null,route.publicSourceId,true),'primary','play');
  open.disabled=item.eligibility.availability!=='ready';open.setAttribute('aria-label','Open '+item.title+' with YouTube');
  const controls=node('div',undefined,'actions');controls.append(open,freeLink('Open on YouTube',item.selection.watchUrl));row.append(controls);
  if(item.eligibility.availability!=='ready')row.append(node('p',youtubeFallback(item.eligibility),'secondary'));
  return row;
 }}));
 if(route.availability&&route.availability!=='ready')main.append(node('p',youtubeCatalogMessage(route.availability),'notice'));
 if(route.window?.known&&route.window.total===0&&route.availability==='ready')main.append(node('p','No public videos are available in this source.','secondary'));
 if(route.window?.errors.size)main.append(freeAction('Retry YouTube page',()=>route.window.retry()));
 if(route.loading)main.append(node('p','Loading YouTube videos…','loading'));main.append(status());return main;
}

async function openFreeSource(sourceId,options={}){
 assertLive();routeController?.abort();freeLibraries.cancelBrowse();
 if(state.route.kind!=='free_browse'||state.route.sourceId!==sourceId||state.route.parentItemId!==options.parentItemId)state.back.push(state.route);
 state.phase=state.session||state.local?'library':'browse';state.route={kind:'free_browse',sourceId,query:'',...options};
 state.sheet=null;state.error='';render();await loadRoute();render();
}
async function openFreeItem(sourceId,itemId,selected){
 assertLive();const item=selected||freeLibraries?.find(sourceId,itemId);if(!freeLibraries?.allowedItem(item)||item.sourceId!==sourceId||item.id!==itemId)throw Error('This title is no longer in an enabled library.');
 freeLibraries.retain(item);routeController?.abort();state.back.push(state.route);state.route={kind:'free_detail',sourceId,itemId,item};
 state.phase=state.session||state.local?'library':'browse';state.sheet=null;state.error='';render();
}
function freeMediaItem(item){
 return {Id:'free:'+item.sourceId+':'+item.id,Name:item.title,Type:['audio','audiobook','radio'].includes(item.kind)?'Audio':item.kind==='tvChannel'?'TvChannel':'Movie',
  Artists:[item.creator].filter(Boolean),Overview:item.description,RunTimeTicks:(item.durationSeconds||0)*10000000,
  FreeLibrary:true,FreeSource:item.sourceId,FreeItem:item.id,...(item.catalogCursor?{FreeCatalogCursor:item.catalogCursor}:{})};
}
async function loadFreeRoute(route,controller){
 if(!freeLibraries)throw Error('The public library controls are unavailable.');
 if(route.kind==='free_sources'){await freeLibraries.refresh();return;}
 if(route.kind==='free_detail')return;
 const stamp=freeLibraries.snapshot().revision,epoch=state.epoch,session=state.session;
 route.freeController=controller;
 const active=()=>!pageRetired&&state.route===route&&state.epoch===epoch&&state.session===session&&
  route.freeController===routeController&&!route.freeController.signal.aborted&&freeLibraries.snapshot().revision===stamp;
 if(route.window&&route.freeStamp===stamp){scheduleVirtualViews();return;}
 const starts=new Map([[0,route.initialCursor||null]]),counts=new Map(),resumes=new Map();let frontier=0,terminal=null,cursorRevision=0;
 route.freeContinuations=new Set();
 route.freeStamp=stamp;route.window=window.BluefinBrowse.createWindow(async start=>{
  const signal=route.freeController.signal;if(!active()||signal.aborted)throw aborted();
  if(!starts.has(start))throw Error('This source page is no longer available. Refresh the collection.');
  const progress=resumes.get(start)||{cursor:starts.get(start),seen:new Set()},known=counts.get(start);
  let cursor=progress.cursor,page;const requestRevision=cursorRevision;route.freeContinuations.delete(start);
  for(let attempt=0;attempt<5;attempt++){
   if(progress.seen.has(cursor||'')||progress.seen.size>=2048)throw Error('This source repeated too many pages. Refresh the collection.');
   // Retain the unconsumed request before awaiting it. An HTTP failure or
   // provider backoff must retry this cursor, not the preceding empty pages.
   progress.cursor=cursor;resumes.set(start,progress);
   page=await freeLibraries.browse(route.sourceId,{cursor,query:route.query||'',parentItemId:route.parentItemId,signal});
   if(signal.aborted||!active()||cursorRevision!==requestRevision)throw aborted();
   if(known!==undefined&&known!==page.items.length)throw Error('This source page changed. Refresh the collection.');
   if(page.items.length||!page.nextCursor)break;
   progress.seen.add(cursor||'');cursor=page.nextCursor;progress.cursor=cursor;
   if(attempt===4){route.freeContinuations.add(start);throw Error('These source pages contain no available titles. Continue to the next page or refine the search.');}
  }
  if(known===undefined&&counts.size>=2048)throw Error('This collection reached its page limit. Refine the search.');
  const end=start+page.items.length,previousNext=starts.get(end);
  if(page.nextCursor){
   if(starts.size>=2048&&!starts.has(end)||[...starts].some(([at,value])=>at!==end&&value===page.nextCursor)||progress.seen.has(page.nextCursor))throw Error('This source cannot continue its catalog safely.');
   // A renewed opaque continuation changes only the cursor chain after this
   // page. Keep resident rows, known counts and the discovered terminal range.
   if(previousNext!==undefined&&previousNext!==page.nextCursor){
    cursorRevision++;
    for(const at of [...starts.keys()])if(at>=end){if(at>end)starts.delete(at);resumes.delete(at);route.freeContinuations.delete(at);route.window.errors.delete(at);}
   }
   starts.set(end,page.nextCursor);
   if(terminal===end)terminal=null;
  }else{
   if(end<frontier)throw Error('This source ended before its existing titles. Refresh the collection.');
   terminal=end;
  }
  starts.set(start,cursor);resumes.delete(start);counts.set(start,page.items.length);frontier=Math.max(frontier,end);
  return {Items:page.items,TotalRecordCount:terminal===null?Math.max(frontier,end+50):terminal};
 },{size:50,maxPages:4,current:active,
  pageStart:index=>[...starts.keys()].filter(start=>start<=index).sort((a,b)=>b-a)[0]||0,
  changed:model=>{model.known=terminal!==null;model.total=terminal??frontier;scheduleVirtualViews();}});
 const request=route.window.request;
 // Retained rows may be beyond a renewed cursor. Rebuild only the intervening
 // cursor chain, one request at a time, before reopening an unloaded range.
 route.window.request=start=>request(starts.has(start)?start:[...starts.keys()].filter(at=>at<=start).sort((a,b)=>b-a)[0]??0);
 route.loading=true;try{await route.window.request(0);}finally{if(active()){route.loading=false;render();}}
}
function retireFreeBook(){
 if(!freeBookRead)return;freeBookRead.controller.abort();if(freeBookRead.objectURL)URL.revokeObjectURL(freeBookRead.objectURL);requestControllers.delete(freeBookRead.controller);freeBookRead=null;
}
async function openFreeBook(item,action='read'){
 retireFreeBook();
 const entry={controller:new AbortController(),route:state.route,epoch:state.epoch,session:state.session,revision:freeLibraries.snapshot().revision,item,loading:true,result:null,view:null};
 freeBookRead=entry;requestControllers.add(entry.controller);render();
 const current=()=>{if(pageRetired||entry.controller.signal.aborted||freeBookRead!==entry||entry.route!==state.route||entry.epoch!==state.epoch||
  entry.session!==state.session||entry.revision!==freeLibraries.snapshot().revision||!freeLibraries.allowedItem(item))throw aborted();};
 try{
  const result=action==='read'&&item.sourceId==='gutenberg'&&['book-11','book-1342'].includes(item.id)?
   await freeLibraries.readBook(item.sourceId,item.id,entry.controller.signal):
   await freeLibraries.readResource(item.sourceId,item.id,action,entry.controller.signal,item.catalogCursor);
  current();entry.result=result;entry.loading=false;render();
  entry.view?.querySelector?.('.free-book-text')?.focus?.();
 }catch(error){if(freeBookRead===entry)retireFreeBook();throw error;}
 finally{requestControllers.delete(entry.controller);}
}
function freeBookReader(entry){
 if(entry.view)return entry.view;
 const section=node('section',undefined,'free-book-reader');section.setAttribute('aria-label','Book reader');
 if(entry.result.mimeType!=='text/plain'){
  const heading=node('div',undefined,'free-book-toolbar');heading.append(node('h2',entry.result.item.title),button('Close reader',()=>{retireFreeBook();render();},'plain','close'));
  const bytes=Uint8Array.from(atob(entry.result.base64),value=>value.charCodeAt(0));
  if(bytes.length!==entry.result.byteCount)throw Error('The complete resource changed before presentation.');
  entry.objectURL=URL.createObjectURL(new Blob([bytes],{type:entry.result.mimeType}));
  if(entry.result.mimeType==='application/pdf'){
   const frame=node('iframe');frame.title='Complete PDF: '+entry.result.item.title;frame.className='free-resource-pdf';
   frame.setAttribute('sandbox','');frame.setAttribute('referrerpolicy','no-referrer');frame.src=entry.objectURL;section.append(heading,frame);
   const link=node('a','Open PDF in system viewer');link.href=entry.objectURL;link.target='_blank';link.rel='noopener noreferrer';section.append(link);
  }else{
   const image=node('img');image.src=entry.objectURL;image.alt=entry.result.item.title;image.className='free-resource-image';section.append(heading,image);
  }
  if(entry.result.item.permittedActions?.includes('download')){
   const save=node('a','Save original file');save.href=entry.objectURL;save.download='Bluefin-'+entry.result.item.id.replace(/[^a-zA-Z0-9._-]/g,'_')+
    ({'application/pdf':'.pdf','image/png':'.png','image/jpeg':'.jpg'}[entry.result.mimeType]||'');section.append(save);
  }
  section.append(freeCredits(entry.result.item));entry.view=section;return section;
 }

 const heading=node('div',undefined,'free-book-toolbar'),title=node('h2',entry.result.item.title);
 const close=button('Close reader',()=>{retireFreeBook();render();},'plain','close');
 const smaller=button('Smaller text',()=>resize(-2),'plain'),larger=button('Larger text',()=>resize(2),'plain');
 heading.append(title,smaller,larger,close);
 const text=node('pre',entry.result.text,'free-book-text');text.id='free-book-text';text.tabIndex=0;text.setAttribute('role','region');text.setAttribute('aria-label','Complete text of '+entry.result.item.title);
 const progress=node('p','Beginning of book','secondary');progress.setAttribute('aria-live','off');
 let size=18;
 function resize(amount){size=Math.max(14,Math.min(32,size+amount));text.style.fontSize=size+'px';smaller.disabled=size<=14;larger.disabled=size>=32;}
 text.onscroll=()=>{const range=text.scrollHeight-text.clientHeight,percent=range>0?Math.round(100*text.scrollTop/range):100;progress.textContent=percent>=100?'End of book':percent+'% through book';};
 section.append(heading,progress,text,freeCredits(entry.result.item));entry.view=section;return section;
}

function freeBrowseView(){
 const main=node('main',undefined,'app-main free-browse');main.id='content';main.dataset.page=state.route.kind;
 const route=state.route,snapshot=freeLibraries.snapshot(),source=snapshot.directory.sources.find(value=>value.id===route.sourceId);
 main.append(publicHeader(route.title||source?.name||'Free library',freeBack));
 if(!snapshot.preferences.enabled||!source?.enabled||!source.eligible){main.append(empty('This library is turned off or unavailable here','Open Libraries & sources to change the selection.'),freeAction('Libraries & sources',openFreeSources,'primary'));return main;}
 if(route.kind==='free_detail'){
  const item=route.item;if(!freeLibraries.allowedItem(item)){main.append(empty('Title unavailable','This title is no longer in an enabled library.'));return main;}
  const summary=node('section',undefined,'album-header free-item-detail'),art=node('div',undefined,'artwork'+(['audio','audiobook'].includes(item.kind)?' square':' landscape'));
  art.append(icon(['audio','audiobook'].includes(item.kind)?'music':'movies'));freeArtwork(art,item);
  const copy=node('div',undefined,'album-heading');copy.append(node('h1',item.title),node('p',item.creator||'','secondary'),node('p',item.description||''));
  const actions=node('div',undefined,'actions');
  if(item.hasChildren&&item.kind==='audiobook'){
    const loading=snapshot.pending.some(key=>key.startsWith('bookqueue:'));
    const all=freeAction(loading?'Loading chapters…':'Play audiobook',()=>playFreeSelection(item),'primary','play');all.disabled=loading;actions.append(all);
    if(loading)actions.append(action('Cancel loading',()=>freeQueuePreparation?.controller.abort(),'plain'));
   }
   if(item.hasChildren)actions.append(freeAction(item.kind==='audiobook'?'Browse chapters':'Browse collection',()=>openFreeSource(item.sourceId,{...(freeLibraries.descriptor(item.sourceId)?{initialCursor:item.catalogCursor}:{parentItemId:item.id}),title:item.title}),'primary','library'));
  else if(item.permittedActions?.includes('play'))actions.append(freeAction('Play',()=>playFreeSelection(item),'primary','play'));
  if(item.permittedActions?.includes('read')||item.kind==='image'&&item.permittedActions?.includes('download')){
   const reading=freeBookRead?.route===route&&freeBookRead.item.id===item.id;
   if(reading&&freeBookRead.loading){const loading=button('Loading complete resource…',()=>{},'primary');loading.disabled=true;actions.append(loading,action('Cancel loading',()=>{retireFreeBook();render();},'plain'));}
   else if(!reading)actions.append(freeAction(item.kind==='image'?'View image':'Read book',()=>openFreeBook(item,item.kind==='image'?'download':'read'),'primary'));
  }
  if(item.permittedActions?.includes('download'))actions.append(freeAction('Prepare download',async()=>{
   const plan=await freeLibraries.plan(item.sourceId,item.id,'download');if(state.route!==route||!freeLibraries.allowedItem(item))throw aborted();route.download=plan.streamUrl;
  }));
  if(route.download&&freeLibraries.allowedItem(item)){const link=freeLink('Download from provider',route.download);link.download='';actions.append(link);}
  if(item.permittedActions?.includes('openSource'))actions.append(freeLink('Open original',item.sourceUrl));
  actions.append(freeAction('Hide title',()=>freeLibraries.removeItem(item.sourceId,item.id),'plain'));copy.append(actions,freeCredits(item));summary.append(art,copy);main.append(summary);
  if(freeBookRead?.route===route&&freeBookRead.result)main.append(freeBookReader(freeBookRead));
 }else{
  main.append(node('p',source.description||'','secondary'));
  if(source.supportsSearch&&!route.parentItemId){
   const form=node('form',undefined,'search-form'),input=node('input');input.type='search';input.value=route.query||'';input.placeholder='Search this library';input.setAttribute('aria-label','Search '+source.name);input.maxLength=160;
   const submit=node('button','Search','primary');submit.type='submit';form.append(input,submit);
   form.onsubmit=event=>{event.preventDefault();freeTask(async()=>{route.query=input.value.trim();route.window?.stop();route.window=null;await loadRoute();});};main.append(form);
  }
  if(route.window)main.append(virtualList(route.window,{row:freeCard,kind:'posters',label:source.name}));
  if(route.window?.errors.size)main.append(freeAction(route.freeContinuations?.size?'Continue source pages':'Retry source page',()=>route.window.retry()));
 }
 if(route.loading)main.append(node('p','Loading library…','loading'));main.append(status());return main;
}
async function playFreeSelection(item){
 ++freePlaybackAttempt;
 if(!freeLibraries?.allowedItem(item))throw Error('This title is no longer available.');
 freeQueuePreparation?.controller.abort();
 const entry={controller:new AbortController(),route:state.route,epoch:state.epoch,session:state.session,revision:freeLibraries.snapshot().revision};
 freeQueuePreparation=entry;requestControllers.add(entry.controller);
 const current=()=>{if(pageRetired||entry.controller.signal.aborted||entry.route!==state.route||entry.epoch!==state.epoch||entry.session!==state.session||
  entry.revision!==freeLibraries.snapshot().revision||!freeLibraries.allowedItem(item))throw aborted();};
 try{
  current();let entries=[item];
  const previous=[...state.back].reverse().find(route=>route.kind==='free_browse'&&route.sourceId===item.sourceId);
  const parentItemId=item.hasChildren&&item.kind==='audiobook'?item.id:previous?.parentItemId;
  const initialCursor=item.hasChildren&&item.kind==='audiobook'?item.catalogCursor:previous?.initialCursor;
  if(parentItemId||initialCursor&&['audio','audiobook'].includes(item.kind)){
   entries=await freeLibraries.chapterQueue(item.sourceId,{parentItemId,cursor:initialCursor,signal:entry.controller.signal});current();
  }else if(['audio','audiobook'].includes(item.kind)){
   const rows=previous?.window?.items?.().filter(row=>row&&row.sourceId===item.sourceId&&!row.hasChildren&&row.permittedActions?.includes('play'))||[];
   if(rows.some(row=>row.id===item.id)&&rows.length<=500)entries=rows;
  }
  const index=item.hasChildren?0:entries.findIndex(row=>row.id===item.id);
  if(index<0)throw Error('This chapter is no longer in the current audiobook.');
  current();if(freeQueuePreparation===entry)freeQueuePreparation=null;
  const queue=entries.map(freeMediaItem);return await playFree(queue[index],queue,index);
 }finally{
  if(freeQueuePreparation===entry)freeQueuePreparation=null;requestControllers.delete(entry.controller);entry.controller.abort();
 }
}
async function playFree(item,queue=[item],index=0){
 if(!queue.length||queue.length>512||!queue.every(row=>row?.FreeLibrary===true&&row.FreeSource===item.FreeSource)||!Number.isInteger(index)||index<0||index>=queue.length)throw Error('Choose a title from this free library.');
 const epoch=state.epoch,session=state.session,stamp=freeLibraries.snapshot().revision,attempt=++freePlaybackAttempt;
 let generation=playbackGeneration,admitted;
 const current=()=>{assertLive(epoch,session);if(attempt!==freePlaybackAttempt||generation!==playbackGeneration||stamp!==freeLibraries.snapshot().revision)throw aborted();};
 const controller=new AbortController();requestControllers.add(controller);
 try{
  current();const plan=await freeLibraries.plan(item.FreeSource,item.FreeItem,'play',controller.signal,item.FreeCatalogCursor);current();
  const selection=window.BluefinFreeLibraries.mediaURL(plan.streamUrl);if(!selection)throw Error('Invalid public playback destination.');
  if(watchRoom){await leaveWatchRoom();generation=playbackGeneration;current();}
  await beginExternalPlayback('bluefin');current();
  const stopping=stopPlayback();generation=playbackGeneration;await stopping;current();
  const record=freeMediaItem(plan.item);const selected=queue.map((row,at)=>at===index?record:row);installQueue(selected,index,null,false);
  const output={mode:'free',item:record,freeItem:plan.item,offset:0,generation,domOwner:Object.freeze({generation,kind:'free'})};
  admitted=output;state.player=output;media.__bluefinOutputOwner=output.domOwner;media.crossOrigin='anonymous';
  if(/mpegurl/i.test(plan.mimeType||'')||new URL(selection).pathname.toLowerCase().endsWith('.m3u8'))await attachPublicAdaptive(output,selection,current);
  else {media.src=selection;media.load();}
  current();
  media.play().catch(()=>{if(state.player===output&&!pageRetired)document.getElementById('media-status').textContent='Press Play to begin.';});
  state.expanded=false;state.nowPanel='artwork';
  document.body.classList.add(record.Type==='Audio'?'audio-playing':'video-playing','with-player');document.body.classList.remove(record.Type==='Audio'?'video-playing':'audio-playing');render();
 }catch(error){if(admitted&&state.player===admitted)await stopPlayback(false).catch(()=>{});throw error;}
 finally{requestControllers.delete(controller);controller.abort();}
}
let freePlaybackAttempt=0,freeQueuePreparation=null,freeBookRead=null;

// Each provider registers asynchronous retirement before another output starts.
async function beginExternalPlayback(provider){
 const pending=[];
 window.dispatchEvent(new CustomEvent('bluefin-external-playback',{detail:{
  provider,waitUntil:promise=>pending.push(Promise.resolve(promise))
 }}));
 await Promise.all(pending);
}
const appleMusic=window.BluefinAppleMusic?.create({
 context:()=>({key:String(state.epoch)+':'+state.mode+':'+(state.session?.user||''),
  available:!pageRetired&&!!state.session&&state.mode==='mesh'&&location.protocol==='https:',
  reason:!state.session?'Sign in to Bluefin to connect Apple Music.':
   'Connect your Bluefin library with its QR code to use Apple Music.'}),
 token:()=>api('Bluefin/AppleMusic/Token','POST',{}),
 changed:()=>{if(!pageRetired)render();},
 beforePlay:async()=>{if(watchRoom)await leaveWatchRoom();await stopPlayback();},
 broadcast:beginExternalPlayback,
 open:()=>openAppleMusicPage(true)
});
// Account identity survives a reload; epoch invalidates work from retired sessions.
let musicServicesLaunch=new URL(location.href).searchParams.get('music-services')==='1';
const musicServices=window.BluefinMusicServices?.create({
 context:()=>({key:state.mode+':'+state.base+':'+(state.session?.user||''),epoch:state.epoch,
  available:!pageRetired&&!!state.session&&state.mode==='mesh'&&location.protocol==='https:',
  isOwner:state.session?.isAdmin===true,
  reason:!state.session?'Sign in to Bluefin to connect music services.':'Connect your Bluefin library with its QR code to use music services.'}),
 instanceKey:new URL('.',document.baseURI).href,
 spotifyConfig:()=>api('Bluefin/MusicServices/Configuration'),
 apple:()=>appleMusic,
 match:request=>musicServicesOperation('Match',request),
 additions:request=>musicServicesOperation('Additions',request),
 importPlaylist:request=>musicServicesOperation('Import',request),
 changed:()=>{if(!pageRetired)render();},
 openApple:()=>openAppleMusic(),
 openLocal:()=>openLocalMusic()
});

const musicLibrary=window.BluefinMusicLibrary?.create({
 context:()=>({key:state.mode+':'+state.base+':'+(state.session?.user||''),epoch:state.epoch,account:state.session?.user||'',
  available:!pageRetired&&!!state.session}),
 instanceKey:new URL('.',document.baseURI).href,
 engine:()=>runtime().engine(),
 local:()=>state.localSnapshot,
 apple:()=>appleMusic,
 personal:async({kind,offset,limit,signal})=>{
  const user=state.session?.user;if(!user)throw aborted();
  const type={track:'Audio',album:'MusicAlbum',artist:'MusicArtist',playlist:'Playlist'}[kind];
  if(!type)throw Error('Unknown music category.');
  return api('Users/'+user+'/Items','GET',undefined,[['Recursive',true],['IncludeItemTypes',type],...(kind==='playlist'?[['MediaTypes','Audio']]:[]),
   ['Fields','ProviderIds,Genres,ProductionYear,Artists,Album,RunTimeTicks,UserData'],['SortBy','SortName'],['SortOrder','Ascending'],
   ['StartIndex',offset],['Limit',limit]],signal);
 },
 openSource:async(source,resource,entity,canOpen)=>{
  if(!canOpen())throw aborted();
  if(source.provider==='personalLibrary'){
   if(source.account!==state.session?.user||!uuid(resource.Id))throw aborted();
   if(entity.kind==='track')await play(resource,[resource],0);else await openItem(resource);
  }else if(source.provider==='appleMusic'){
   if(!appleMusic?.connected||!appleMusic.ready||!canOpen())throw aborted();
   if(entity.kind==='track')await appleMusic.start(async()=>({items:[resource]}),canOpen);
   else {
    const raw=resource.attributes?.url||resource.relationships?.catalog?.data?.[0]?.attributes?.url;
    if(raw&&window.BluefinAppleMusic?.catalogReference(raw))await openAppleMusic(raw,canOpen);
    else {appleMusic.source='library';appleMusic.query=entity.title;state.sheet='appleMusic';state.expanded=false;render();await appleMusic.search();}
   }
  }else if(source.provider==='fileImport')await playLocal(localItem(resource));
  else throw Error('This music source cannot open here.');
 },
 openServices:()=>openMusicServices(),
 changed:()=>{if(!pageRetired)render();}
});

async function musicServicesOperation(operation,request){
 const epoch=state.epoch,session=state.session;
 assertLive(epoch,session);
 const engine=runtime()?.ready?.(),name='webMusicServices'+operation;
 const value=typeof engine?.[name]==='function'?JSON.parse(engine[name](JSON.stringify(request))):
  await api('Bluefin/MusicServices/'+operation,'POST',request);
 assertLive(epoch,session);return value;
}
async function openMusicServices(){
 if(!musicServices)throw Error('Reload Bluefin to load music service controls.');
 musicServices.bind();state.sheet='musicServices';state.expanded=false;render();
 await musicServices.prepare();
}
window.addEventListener('bluefin-external-playback',event=>{
 if(event.detail?.provider==='appleMusic'||!appleMusic)return;
 const retirement=appleMusic.stop();
 if(typeof event.detail?.waitUntil==='function')event.detail.waitUntil(retirement);
 else retirement.catch(()=>{});
});
async function openAppleMusic(raw=null,canOpen=()=>true){
 if(!appleMusic)throw Error('Reload Bluefin to load Apple Music controls.');
 appleMusic.bind();
 if(raw&&appleMusic.connected&&appleMusic.ready){await appleMusic.playURL(raw,canOpen);return;}
 if(raw&&!appleMusic.selection(raw,canOpen))throw Error('Choose an Apple Music song, album or playlist.');
 state.sheet='appleMusic';state.expanded=false;render();
 await appleMusic.prepare().catch(()=>{});
}
const categories=[['Home','home'],['Sports','sports'],['TV Shows','shows'],['Movies','movies'],['Live TV','live'],['Music','music']];
const searchScopes=[['all','All',null],['library','Library only',null],['movies','Movies','Movie'],['tvShows','TV Shows','Series,Season,Episode'],['music','Music','Audio,MusicAlbum,MusicArtist,MusicVideo,Playlist'],['people','People',null],['sports','Sports',null],['liveTv','Live TV','TvChannel,LiveTvProgram'],['publicTv','Public TV catalog (TVmaze)',null],['publicMovies','Public film catalog','Movie']];
function aborted(){return Object.assign(Error('The search or library view changed.'),{name:'AbortError'});}
function notFound(error){return error?.status===404||/\bHTTP 404\b/.test(String(error?.message||error||''));}

function isLocalItem(item){return item?.LocalSource===true&&globalThis.BluefinLocalMusic?.isLocalId(item.Id)===true;}
function localItem(record){return {Id:record.id,Name:record.title,Type:'Audio',LocalSource:true,Source:record.source,
 Artists:['On this device'],Album:record.format.toUpperCase(),RunTimeTicks:record.durationSeconds?Math.floor(record.durationSeconds*10000000):0};}
function localItems(){return (state.localSnapshot?.items||[]).map(localItem);}
function localOwner(){
 assertLive();
 if(!localLibrary){
  if(!globalThis.BluefinLocalMusic)throw Error('The local music controls did not load. Reload this page.');
  localLibrary=globalThis.BluefinLocalMusic.create({onChange:snapshot=>{
   if(pageRetired)return;state.localSnapshot=snapshot;
   if(state.player?.mode==='local'){
    const records=new Map(snapshot.items.map(record=>[record.id,localItem(record)]));
    state.queue=snapshot.queue.items.map(id=>records.get(id)).filter(Boolean);state.queueIndex=snapshot.queue.currentIndex||0;
    state.unshuffledQueue=state.unshuffledQueue.filter(item=>records.has(item.Id));
    if(records.has(state.player.item.Id))state.player.item=records.get(state.player.item.Id);
   }
   if(state.route.kind==='local_music')state.rows=snapshot.items.map(localItem);
   else if(state.route.kind==='local_search')state.rows=snapshot.items.filter(item=>item.title.toLowerCase().includes(state.localQuery.trim().toLowerCase())).map(localItem);
   render();
  }});
 }
 return localLibrary;
}
function openLocalMusic(){
 assertLive();localOwner();state.local=true;state.phase='library';state.tab='Music';
 state.route={kind:'local_music'};state.back=[];state.sheet=null;state.rows=localItems();state.shelves=[];
 state.notice='Files stay in this tab. They are never uploaded.';render();
}
async function addLocalFiles(files){
 const epoch=state.epoch,owner=localOwner();assertLive(epoch);
 await owner.addFiles(files);assertLive(epoch);
 state.rows=state.route.kind==='local_search'?owner.search(state.localQuery).map(localItem):localItems();
 state.notice='Music opened in this tab. Reloading or closing the page releases it.';
}
function localPicker(){
 const label=node('label','Import music','file-action'),input=node('input');
 input.type='file';input.accept='.mp3,.aac,.m4a,.flac,.wav,.aif,.aiff,audio/mpeg,audio/aac,audio/mp4,audio/flac,audio/wav,audio/aiff';
 input.multiple=true;input.disabled=state.busy;input.className='visually-hidden';input.setAttribute('aria-label','Import music');
 input.onchange=()=>{const selected=Array.from(input.files||[]);input.value='';if(selected.length)perform(()=>addLocalFiles(selected));};
 label.append(input);return label;
}
async function openAccountConnection(){
 await stopPlayback();assertLive();routeController?.abort();clearTimeout(sportsRefreshTimer);
 state.local=false;state.phase='connect';state.route={kind:'home'};state.rows=[];state.shelves=[];state.featured=null;
 state.back=[];state.search=null;state.query='';state.sheet='invite';state.error='';state.notice='';render();
}
function localMusicView(main){
 main.append(node('h2','Music on this device'),node('p','Temporary files · never uploaded','secondary'));
 if(state.route.kind==='local_music'||state.route.kind==='local_search'){
  const form=node('form',undefined,'search-form'),input=node('input');input.type='search';input.value=state.localQuery;
  input.placeholder='Search music on this device';input.setAttribute('aria-label','Search music on this device');
  const submit=node('button','Search','primary');form.append(input,submit);
  form.onsubmit=event=>{event.preventDefault();perform(async()=>{
   state.localQuery=input.value;state.rows=localOwner().search(state.localQuery).map(localItem);state.route={kind:'local_search'};
  });};main.append(form);
 }
 const actions=node('div',undefined,'actions');actions.append(localPicker(),action('Apple Music',openAppleMusicPage,'','music'));
 if(state.rows.length)actions.append(action('Play',()=>playLocal(state.rows[0],state.rows,0),'primary','play'),
  action('Shuffle',()=>playShuffled(state.rows),'','shuffle'));
 main.append(actions);
 const list=node('div',undefined,'group');
 for(const item of state.rows){
  const entry=node('div',undefined,'local-track');entry.append(row(item));
  const remove=action('Remove',()=>localOwner().remove(item.Id),'plain');remove.setAttribute('aria-label','Remove '+item.Name+' from this tab');
  entry.append(remove);list.append(entry);
 }
 main.append(list);
 if(!state.rows.length)main.append(empty(state.route.kind==='local_search'?'No matching music':'Open your music',
  'Choose up to 20 MP3, AAC, M4A, FLAC, WAV, or AIFF files. Files remain on your device; this tab keeps permission only while it stays open.'));
 main.append(node('p','Selected files are separate from server libraries, streaming subscriptions, storage donation and content-sharing grants.','secondary'));
}
function installQueue(queue,index,original,preserve){
 state.queue=queue.slice(0,512);state.queueIndex=index;
 if(original){state.unshuffledQueue=original.slice(0,512);state.shuffle=true;}
 else if(!preserve){state.unshuffledQueue=state.queue.slice();state.shuffle=false;}
}
async function playShuffled(items){
 const original=items.slice(0,512);if(!original.length)return;
 const order=shuffled(original);await play(order[0],order,0,original);
}
function syncLocalQueue(){
 if(state.player?.mode==='local')localOwner().setQueue({items:state.queue.map(item=>item.Id),
  currentIndex:state.queue.length?state.queueIndex:null,repeatMode:state.repeat,shuffled:state.shuffle});
}
async function playLocal(item,queue=[item],index=0,original=null){
 const epoch=state.epoch;assertLive(epoch);const owner=localOwner(),preserve=queue===state.queue&&state.player?.mode==='local',presentation={expanded:state.expanded,panel:state.nowPanel};
 if(!isLocalItem(item)||!queue.length||queue.length>512||!queue.every(isLocalItem)||!Number.isInteger(index)||index<0||index>=queue.length)throw Error('Choose a track from this tab’s local music.');
 await beginExternalPlayback('bluefin');await stopPlayback();assertLive(epoch);const generation=playbackGeneration;
 const current=()=>{assertLive(epoch);if(generation!==playbackGeneration)throw Error('Playback was canceled.');};
 const source=owner.acquireSource(item.Id);
 try{
  current();if(!media.canPlayType(source.mimeType))throw Error('This browser cannot play this audio format. Choose another file or use the installed app.');
  installQueue(queue,index,original,preserve);
  state.player={mode:'local',item,source,offset:0,generation,domOwner:Object.freeze({generation,kind:'local'})};
  media.__bluefinOutputOwner=state.player.domOwner;
  source.signal.addEventListener('abort',()=>{
   if(state.player?.source!==source)return;
   stopPlayback(false).catch(()=>{}).finally(()=>{if(!pageRetired)render();});
  },{once:true});
  syncLocalQueue();current();media.src=source.url;media.load();
  media.play().catch(()=>{if(!pageRetired&&state.player?.source===source)document.getElementById('media-status').textContent='Press Play to begin.';});
  state.expanded=presentation.expanded;state.nowPanel=presentation.panel;loadLyrics(state.player);
   document.body.classList.add('audio-playing','with-player');document.body.classList.remove('video-playing');render();
 }catch(error){
  if(state.player?.source===source){const previous=state.player;state.player=null;clearOutput(previous);}
  else source.release();
  throw error;
 }
}
function playbackTimeline(){
 const p=state.player,offset=Number.isFinite(p?.offset)?p.offset:0;
 if(p?.sing?.active)return {position:singPosition(p.sing),duration:p.sing.duration,minimum:0};
 if(p?.mode==='mesh'&&p.snapshot)return {position:p.snapshot.position||0,duration:p.snapshot.duration||0,minimum:offset};
 const position=offset+(Number.isFinite(media.currentTime)?media.currentTime:0);
 const duration=Number.isFinite(media.duration)&&media.duration>0?offset+media.duration:0;
 return {position,duration,minimum:offset};
}
function seekPlayback(position){
 if(watchRoom){perform(()=>roomControl({kind:'seek',positionTicks:roomTicks(position)}));return;}
 const p=state.player;if(!p||!Number.isFinite(position)||p.item.Type==='TvChannel')return;
 if(p.sing?.active){runSing(p,position,p.sing.paused).catch(error=>{state.error=String(error.message||error);render();});return;}
 if(p.mode==='mesh')runtime()?.ready()?.webMeshControl(p.handle,'seek',position);
 else media.currentTime=Math.max(0,position-(p.offset||0));
 updatePlayback();
}
function toggleShuffle(){
 const current=state.queue[state.queueIndex];
 if(!state.shuffle){state.unshuffledQueue=state.queue.slice();state.queue=current?[current,...shuffled(state.queue.filter((_,index)=>index!==state.queueIndex))]:[];state.queueIndex=0;state.shuffle=true;}
 else{state.queue=state.unshuffledQueue.slice();state.queueIndex=Math.max(0,state.queue.findIndex(item=>item.Id===current?.Id));state.shuffle=false;}
 syncLocalQueue();render();
}

const artworkPending=new Map(),artworkMissing=new Map(),artworkRetries=new Map(),imageSizes=new Map(),imageControllers=new Set(),requestControllers=new Set();let artworkActive=0,artworkScrollTimer,artworkRetryTimer;
function assertLive(epoch=state.epoch,session){if(pageRetired||epoch!==state.epoch||(session!==undefined&&session!==state.session))throw Error('This page or account changed. Resume the current connection.');}
function clearSearchFacets(){
 const facets=state.facets;facets?.controller?.abort();
 for(const controller of Object.values(facets?.lookupControllers||{}))controller.abort();
 for(const timer of Object.values(facets?.lookupTimers||{}))clearTimeout(timer);
 state.facets=null;
}
function clearPrivateView(){clearCatalogRetry();providerRegistryCache.clear();closeYouTubePlayer(false);clearTimeout(sportsRefreshTimer);state.sportsPreferences=null;routeController?.abort();routeController=null;state.featured=null;state.homeHistory=null;clearSearchFacets();state.search=null;state.rows=[];state.shelves=[];state.back=[];state.query='';state.route={kind:'home'};state.queue=[];state.unshuffledQueue=[];state.queueIndex=0;state.shuffle=false;state.local=false;state.localQuery='';state.localSnapshot=null;state.repeat='off';state.nowPanel='artwork';state.capabilities=null;state.capability=null;state.code='';state.pairing=null;state.device=null;retireInvitation();}
const paths={
 artist:'M8 11a4 4 0 1 0 8 0 4 4 0 1 0-8 0M4 22v-2a8 8 0 0 1 16 0v2M9 2l3 2 3-2',album:'M4 8h16v13H4zM6 5h12M8 2h8',star:'m12 3 3 6 7 1-5 5 1 7-6-3-6 3 1-7-5-5 7-1z',genres:'M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z',mic:'M9 4a3 3 0 0 1 6 0v8a3 3 0 0 1-6 0V4M6 10v2a6 6 0 0 0 12 0v-2M12 18v4M8 22h8',close:'m5 5 14 14M19 5 5 19',filter:'M3 6h18M6 12h12M9 18h6',
 waves:'M3 6c3-3 6 3 9 0s6 3 9 0M3 12c3-3 6 3 9 0s6 3 9 0M3 18c3-3 6 3 9 0s6 3 9 0',
 sports:'M4 4h16v16H4zM4 12h16M12 4v16M9 12a3 3 0 1 0 6 0 3 3 0 1 0-6 0',
 shows:'M3 6h18v14H3zM8 2l4 4 4-4',movies:'M3 4h18v16H3zM7 4v16M17 4v16M3 9h4m-4 6h4M17 9h4m-4 6h4',
 home:'M3 10 12 3l9 7M5 9v12h5v-7h4v7h5V9',
 library:'M4 7h14v14H4zM7 3h14v14',
 music:'M9 18V5l11-2v13M9 9l11-2M9 18c0 3-6 4-6 1s6-4 6-1M20 16c0 3-6 4-6 1s6-4 6-1',
 search:'M16 16l5 5M18 10a8 8 0 1 1-16 0 8 8 0 1 1 16 0',
 live:'M5 4a12 12 0 0 0 0 16M19 4a12 12 0 0 1 0 16M8 7a7 7 0 0 0 0 10M16 7a7 7 0 0 1 0 10M12 12h.01',
 account:'M20 12a8 8 0 1 1-16 0 8 8 0 1 1 16 0M15 9a3 3 0 1 1-6 0 3 3 0 1 1 6 0M6 17c2-4 10-4 12 0',
 play:'M7 4v16l13-8z',pause:'M8 4v16M16 4v16',
 next:'M4 5v14l11-7zM18 5v14',previous:'M20 5v14L9 12zM6 5v14',
 back:'m15 4-8 8 8 8',down:'m4 8 8 8 8-8',chevron:'m9 5 7 7-7 7',
 shuffle:'M3 6h3c5 0 7 12 12 12h3M3 18h3c5 0 7-12 12-12h3M18 3l3 3-3 3M18 15l3 3-3 3',
 repeat:'M4 8a4 4 0 0 1 4-4h12l-3-3M20 16a4 4 0 0 1-4 4H4l3 3M20 4l-3 3M4 20l3-3',
 lyrics:'M4 4h16v13H9l-5 4V4M8 8h8M8 12h6',airplay:'M3 16V4h18v12M12 14l6 7H6z',
 queue:'M4 5h16M4 12h16M4 19h10',download:'M12 3v12m-5-5 5 5 5-5M4 17v4h16v-4',
 qr:'M3 3h6v6H3zM15 3h6v6h-6zM3 15h6v6H3zM15 15h3v3h3v3h-6z',info:'M12 11v6M12 7h.01M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0'
};
function node(tag,text,cls){const e=document.createElement(tag);if(text!==undefined)e.textContent=text;if(cls)e.className=cls;return e;}
function icon(name){const e=document.createElementNS('http://www.w3.org/2000/svg','svg');e.setAttribute('viewBox',name==='waves'?'200 210 610 640':'0 0 24 24');e.setAttribute('aria-hidden','true');const p=document.createElementNS(e.namespaceURI,'path');p.setAttribute('d',name==='waves'?"M225 604C388 534 410 344 620 239C580 399 670 554 790 604C560 554 420 687 225 604Z":paths[name]||paths.music);e.append(p);if(name==='waves'){e.setAttribute('class','brand-mark');p.setAttribute('class','brand-fin');const w=document.createElementNS(e.namespaceURI,'path');w.setAttribute('class','brand-waves');w.setAttribute('d',"M235 724C430 789 575 644 790 712M235 784C430 849 575 704 790 772");e.append(w);}return e;}
function button(label,action,cls='',symbol){const b=node('button',undefined,cls);b.type='button';b.dataset.focusKey=(symbol||'')+'|'+label;if(symbol)b.append(icon(symbol));if(label)b.append(node('span',label));b.addEventListener('click',action);return b;}
function action(label,task,cls='',symbol){
 const b=button(label,()=>perform(task),cls,symbol);
 // perform() fences duplicate activation. Keep the busy control focusable
 // across redraws instead of asking the browser to focus a disabled button.
 b.disabled=false;if(state.busy)b.setAttribute('aria-disabled','true');return b;
}
function field(label,type,value='',name=''){const wrap=node('div'),id='bf-'+name,lab=node('label',label),input=node('input');lab.htmlFor=id;input.id=id;input.name=name;input.type=type;input.value=value;input.autocomplete=type==='password'?'current-password':'off';wrap.append(lab,input);return [wrap,input];}
function group(title){const g=node('section',undefined,'group');if(title)g.append(node('h2',title));return g;}
function status(){const e=node('p',state.error||state.notice,'page-status'+(state.error?' error':''));e.setAttribute('role',state.error?'alert':'status');return e;}
function hostedBase(){const u=new URL(location.href);u.search='';u.hash='';const match=u.pathname.match(/^(.*)\/web\/(?:bluefin\/)?(?:index\.html)?$/);u.pathname=match?(match[1]||'')+'/':'/';return u.href;}
function validateBase(raw){const url=new URL(raw.includes('://')?raw:'https://'+raw);if(url.protocol!=='https:'||url.username||url.password||url.search||url.hash||url.origin!==location.origin)throw Error('Open that server’s trusted HTTPS Bluefin page to sign in. This page connects to '+location.host+'.');if(!url.pathname.endsWith('/'))url.pathname+='/';return url.href;}
function uuid(value){return typeof value==='string'&&/^(?:[a-f0-9]{32}|[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12})$/i.test(value)&&!/^0{32}$/.test(value.replaceAll('-',''));}
function id(value){if(!uuid(value))throw Error('The server returned an invalid item.');return value.replaceAll('-','').toLowerCase();}
const deviceId=(()=>{try{return crypto.randomUUID();}catch(_){return Array.from(crypto.getRandomValues(new Uint8Array(16)),v=>v.toString(16).padStart(2,'0')).join('');}})();
function authorization(token=''){if(typeof token!=='string'||token.length>4096||/["\\\x00-\x1f\x7f]/.test(token)||token.startsWith('bluefin-mesh-'))throw Error('Invalid HTTPS account credential.');return 'MediaBrowser Client="Bluefin Web", Device="Browser", DeviceId="'+deviceId+'", Version="1.0"'+(token?', Token="'+token+'"':'');}
function endpoint(path,query=[],base=state.base){if(typeof path!=='string'||path.startsWith('/')||path.includes('..')||/[\\#%\x00-\x20]/.test(path))throw Error('Invalid API route.');const u=new URL(path,base);if(u.origin!==location.origin)throw Error('The HTTPS account must stay on this origin.');for(const [key,value]of query)u.searchParams.set(key,String(value));return u;}
async function readJson(response,limit=4*1024*1024){if(!response.body)return null;const reader=response.body.getReader(),chunks=[];let size=0;try{for(;;){const {done,value}=await reader.read();if(done)break;size+=value.length;if(size>limit)throw Error('The server response exceeded the browser limit.');chunks.push(value);}}catch(e){await reader.cancel().catch(()=>{});throw e;}if(!size)return null;const bytes=new Uint8Array(size);let at=0;for(const part of chunks){bytes.set(part,at);at+=part.length;}return JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(bytes));}
async function http(path,method='GET',body,query=[],session=state.session,keepalive=false,captureReply=false,base=state.base,signal){
 if(!keepalive)assertLive();if(signal?.aborted)throw aborted();
 const url=endpoint(path,query,base),controller=new AbortController(),timer=setTimeout(()=>controller.abort(),18000);
 const cancel=()=>controller.abort();signal?.addEventListener('abort',cancel,{once:true});
 if(!keepalive)requestControllers.add(controller);
 const headers={Authorization:authorization(session?.token||'')};if(body!==undefined)headers['Content-Type']='application/json';
 try{
  const response=await fetch(url,{method,headers,body:body===undefined?undefined:JSON.stringify(body),
   credentials:'same-origin',redirect:'error',cache:'no-store',referrerPolicy:'no-referrer',signal:controller.signal,keepalive});
  if(!response.ok){const error=Error(response.status===401||response.status===403?'Account access was denied. Sign in again.':'The server returned HTTP '+response.status+'.');error.status=response.status;error.retryAfterMs=catalogRetryDelay(response);throw error;}
  const value=await readJson(response);
  if(!keepalive&&!captureReply)assertLive();
  return value;
 }catch(e){if(e.name==='AbortError'&&!signal?.aborted)throw Error('The server did not respond in time or the page was closed.');throw e;}
 finally{signal?.removeEventListener('abort',cancel);requestControllers.delete(controller);clearTimeout(timer);}
}
async function retireLateAccount(session,base){
 await http('Sessions/Logout','POST',undefined,[],session,true,true,base).catch(()=>{});
}
async function api(path,method='GET',body,query=[],signal){
 const epoch=state.epoch,session=state.session,mode=state.mode,base=state.base;assertLive(epoch,session);if(signal?.aborted)throw aborted();
 query=query.filter(([,value])=>value!==null&&value!==undefined).map(([key,value])=>[String(key),String(value)]);
 let value;
 if(mode==='mesh'){
  if(!session?.handle)throw Error('Resume the encrypted device connection.');
  const engine=await runtime().engine();assertLive(epoch,session);
  value=JSON.parse(await engine.webMeshRequest(session.handle,method,path,JSON.stringify(query.map(([key,value])=>[key,String(value)])),body===undefined?undefined:JSON.stringify(body)));
 }else value=await http(path,method,body,query,session,false,false,base,signal);
 assertLive(epoch,session);if(signal?.aborted)throw aborted();return value;
}
function items(value){const list=Array.isArray(value)?value:value?.Items;if(!Array.isArray(list)||list.length>200)throw Error('The server returned an invalid library list.');return list.filter(item=>uuid(item.Id)).map(item=>({...item,Name:String(item.Name||'Untitled').slice(0,4096),Overview:String(item.Overview||'').slice(0,65536)}));}
function mediaTitle(item){return BluefinBrowse.title(item);}
function subtitle(item){return BluefinBrowse.subtitle(item);}
async function perform(task){
 if(pageRetired||state.busy)return;state.busy=true;state.error='';state.notice='';render();
 try{await task();}catch(e){if(!pageRetired&&!state.capability&&e.name!=='AbortError')state.error=String(e.message||e);}
 finally{if(!pageRetired){state.busy=false;render();}}
}
const legacyAccountMessage='Use Bluefin Connect with a QR image or connection code. Server-address sign-in is no longer supported.';
async function connect(){throw Error(legacyAccountMessage);}
function account(value){const token=value?.AccessToken,user=value?.User?.Id;if(!uuid(user)||!token)throw Error('The server returned an invalid account.');authorization(token);return {token,user:id(user),name:String(value.User.Name||'Your account'),isAdmin:value.User.Policy?.IsAdministrator===true};}
async function accept(value,mode,epoch=state.epoch){
 assertLive(epoch);
 if(mode!=='mesh'||!value||typeof value!=='object'||value.token!==undefined||
  !/^bluefin-mesh-v1:[a-f0-9]{64}$/.test(value.handle||'')||!uuid(value.user))throw Error(legacyAccountMessage);
 return installAccountView(value,'mesh',epoch);
}
// Only accept() installs a shipped account. Retired HTTPS protocol tests seed
// this private presentation seam from an unbundled fixture.
async function installAccountView(value,mode,epoch=state.epoch){
 assertLive(epoch);retireConnectedDevice();clearDeviceApproval();state.epoch++;const accepted=state.epoch;clearCatalogRetry();providerRegistryCache.clear();
 state.featured=null;state.homeHistory=null;clearSearchFacets();state.search=null;state.session=value;state.mode=mode;state.phase='library';state.sheet=null;state.capability=null;state.device=null;
 appleMusic?.bind();musicServices?.bind();musicLibrary?.bind();
 state.pairing=null;retireInvitation();state.code='';state.tab='Home';state.back=[];state.route={kind:'home'};
 // Home does not need the optional search sort and Sing capabilities.
 state.capabilities=null;
 api('Bluefin/Capabilities').then(capabilities=>{
  if(pageRetired||accepted!==state.epoch||value!==state.session)return;
  state.capabilities=capabilities;
  if(state.route.kind==='search'||state.player)render();
 },()=>{});
 const route=state.route;let markUsable;
 const usable=new Promise(resolve=>{markUsable=resolve;});
 const loading=loadRoute(markUsable);
 loading.catch(error=>{
  if(!pageRetired&&accepted===state.epoch&&value===state.session&&route===state.route&&error.name!=='AbortError'){state.error=String(error.message||error);render();}
 });
 await Promise.race([usable,loading]);assertLive(accepted,value);
 if(musicServicesLaunch){musicServicesLaunch=false;try{const target=new URL(location.href);target.searchParams.delete('music-services');history.replaceState(null,'',target.href);}catch(_){}await openMusicServices();}
}
async function signIn(){throw Error(legacyAccountMessage);}
function startPasskey(){state.sheet='invite';state.notice='';state.error='';render();}
async function startQuick(){throw Error(legacyAccountMessage);}
async function finishDevice(){throw Error(legacyAccountMessage);}
async function cancelDevice(){state.device=null;await openAccountConnection();}

async function meshProgress(serialized,epoch,view,engine){
 const value=JSON.parse(serialized);
 if(value.kind==='connected'){
  if(!/^bluefin-mesh-v1:[a-f0-9]{64}$/.test(value.handle)||!uuid(value.user))throw Error('Invalid device connection.');
  if(pageRetired||epoch!==state.epoch||view!==state.pairingView){
   if(pageRetired)engine.webMeshPageExit();
   await engine.webMeshSuspend(value.handle).catch(()=>{});
   if(!pageRetired){state.pairing=null;state.notice='The connection is saved in this tab. Open Connect Bluefin and resume it.';}
   return;
  }
  state.base=value.origin;state.notice='';await accept({handle:value.handle,user:id(value.user),name:'Your account'},'mesh',epoch);
 }else{
  assertLive(epoch);if(view!==state.pairingView)throw Error('The connection screen was closed.');
  if(value.kind==='pairing'){meshBeginStarted=true;state.pairing=value;state.code='';}
  else if(value.kind==='empty'&&(Object.keys(value).length===1||
   Object.keys(value).length===2&&['account_unavailable','claim_expired'].includes(value.reason))){
   meshBeginStarted=false;state.pairing=null;
   state.notice=value.reason==='account_unavailable'
    ?'This account no longer permits this connection. Ask its administrator for access before using a new code.'
    :value.reason==='claim_expired'
     ?'This invitation expired before the connection completed. Scan or paste a fresh invitation.'
     :'No saved connection is available. Scan or paste a fresh invitation from the sender.';
  }
  else throw Error('The connection response is invalid. Resume the saved request.');
 }
}
// One Connect action owns the saved key-bound request and presentation.
function reserveMeshAuthentication(epoch,view){
 if(meshAuthentication)throw Error('A connection is still finishing. Resume it when the current request settles.');
 const owner={epoch,view,engine:null,cancelled:false};
 owner.cancel=()=>{
  if(owner.cancelled)return;
  owner.cancelled=true;
  owner.engine?.webMeshCancelPasskey?.();
 };
 owner.release=()=>{if(meshAuthentication===owner)meshAuthentication=null;};
 meshAuthentication=owner;
 return owner;
}
function requireMeshAuthentication(owner){
 assertLive(owner.epoch);
 if(owner.cancelled||owner.view!==state.pairingView||meshAuthentication!==owner)
  throw Error('The connection screen was closed. Resume the saved request.');
}

let approvalRequestTimer=null, approvalRequestOwner=null, approvalRequestSerial=0;
let invitationDeliveryTimer=null, invitationDeliveryEngine=null;
function stopApprovalRequest(){
 clearTimeout(approvalRequestTimer);approvalRequestTimer=null;approvalRequestSerial++;
 approvalRequestOwner?.engine?.webMeshApprovalSuspend?.();approvalRequestOwner=null;
 state.approvalRequest=null;
}
function validateApprovalPreview(value){
 if(!value||typeof value.code!=='string'||value.code.length>2048||!/^BR2-[A-Z0-9-]+$/.test(value.code)||
  !['waiting','persisted','acknowledged','expired','cancelled','connected'].includes(value.state)||
  !Number.isSafeInteger(value.expiresAtUnixMs)||typeof value.enrollmentReady!=='boolean')
  throw Error('The saved device request is invalid.');
 value.image=qrImageData(value.image,'svg');return value;
}
function scheduleApprovalRequest(owner){
 clearTimeout(approvalRequestTimer);
 if(!owner||pageRetired||state.epoch!==owner.epoch||state.pairingView!==owner.view||state.sheet!=='invite')return;
 approvalRequestTimer=setTimeout(async()=>{
  if(state.busy||meshAuthentication){scheduleApprovalRequest(owner);return;}
  try{await perform(()=>pollApprovalRequest(owner));}catch(_){}
 },800);
}
async function pollApprovalRequest(requestOwner){
 const {engine,epoch,view,serial}=requestOwner;
 if(pageRetired||serial!==approvalRequestSerial||state.sheet!=='invite'||view!==state.pairingView)return;
 const owner=reserveMeshAuthentication(epoch,view);owner.engine=engine;
 try{
  const value=validateApprovalPreview(JSON.parse(await engine.webMeshApprovalStatus()));requireMeshAuthentication(owner);
  if(serial!==approvalRequestSerial)throw aborted();
  state.approvalRequest=value;
  if(value.enrollmentReady){
   clearTimeout(approvalRequestTimer);approvalRequestTimer=null;state.approvalRequest=null;
   await meshProgress(await engine.webMeshResume(false),epoch,view,engine);
   await finishMeshAuthentication(engine,owner,{resume:true});
  }else if(!['expired','cancelled'].includes(value.state))scheduleApprovalRequest(requestOwner);
  render();
 }finally{owner.release();}
}
async function requestAccess(){
 const epoch=state.epoch,view=state.pairingView,owner=reserveMeshAuthentication(epoch,view);
 try{
  const engine=await meshEngine(()=>requestAccess(),canReloadBeforeMeshBegin(),false,view);
  owner.engine=engine;requireMeshAuthentication(owner);
  if(typeof engine.webMeshRequestAccess!=='function')throw Error('Reload Bluefin to request device access.');
  const value=validateApprovalPreview(JSON.parse(await engine.webMeshRequestAccess(state.remember)));requireMeshAuthentication(owner);
  meshBeginStarted=true;state.approvalRequest=value;state.pairing={kind:'pairing',awaitingDeviceApproval:true};
  const requestOwner={epoch,view,engine,serial:++approvalRequestSerial};approvalRequestOwner=requestOwner;
  scheduleApprovalRequest(requestOwner);render();
 }finally{owner.release();}
}
async function restoreApprovalRequest(engine,owner){
 const value=validateApprovalPreview(JSON.parse(await engine.webMeshApprovalStatus()));requireMeshAuthentication(owner);
 state.approvalRequest=value;
 const requestOwner={epoch:owner.epoch,view:owner.view,engine,serial:++approvalRequestSerial};approvalRequestOwner=requestOwner;
 if(value.enrollmentReady){
  state.approvalRequest=null;
  await meshProgress(await engine.webMeshResume(false),owner.epoch,owner.view,engine);
  return finishMeshAuthentication(engine,owner,{resume:true});
 }
 if(!['expired','cancelled'].includes(value.state))scheduleApprovalRequest(requestOwner);
}
async function discardMesh(){
 const epoch=state.epoch,view=state.pairingView,owner=reserveMeshAuthentication(epoch,view);
 try{
  const engine=await meshEngine(()=>discardMesh(),false,false,view);owner.engine=engine;requireMeshAuthentication(owner);
  if(typeof engine.webMeshDiscard!=='function')throw Error('Reload Bluefin to discard a saved request.');
  const result=await engine.webMeshDiscard();requireMeshAuthentication(owner);
  stopApprovalRequest();
  await meshProgress(result,epoch,view,engine);
 }finally{owner.release();}
}
async function deliverInvitation(invite,request){
 if(!currentInvitation(invite)||!request.automaticReturn)return;
 try{
  const engine=await runtime().engine();if(!currentInvitation(invite))throw aborted();
  if(typeof engine.webMeshApprovalDeliver!=='function')throw Error('Reload Bluefin to deliver this approval.');
  invitationDeliveryEngine=engine;
  const receipt=JSON.parse(await engine.webMeshApprovalDeliver(request.code,invite.code));
  if(!currentInvitation(invite))return;
  if(!['pending','persisted','acknowledged'].includes(receipt.state)||
    !['requestHash','deliveryId','approvalHash'].every(key=>/^[a-f0-9]{64}$/.test(receipt[key]||'')))
   throw Error('The approval return receipt is invalid.');
  invite.deliveryState=receipt.state;
  state.notice=receipt.state==='pending'?'Waiting for the receiving app to save your approval.':'The receiving Bluefin app saved your approval and is connecting.';
  if(receipt.state==='pending')invitationDeliveryTimer=setTimeout(()=>deliverInvitation(invite,request),800);
  render();
 }catch(error){
  if(!currentInvitation(invite))return;
  invite.deliveryState='unconfirmed';state.notice='Automatic delivery is unconfirmed. Keep the receiving app open and retry this approval.';render();
 }
}

async function finishMeshAuthentication(engine,owner,{resume=false,password}={}){
 const pairing=state.pairing;
 if(!pairing)return;
 requireMeshAuthentication(owner);
 if(pairing.awaitingDeviceApproval){await restoreApprovalRequest(engine,owner);return;}
 if(pairing.externalUrl||pairing.needsFreshCode||(!pairing.deviceEnrollment&&!pairing.needsFinishRetry&&!pairing.awaitingApproval)){
  state.notice='Ask a connected Bluefin app for a fresh Bluefin Connect code. This saved legacy attempt is kept until you discard it.';return;
 }
 if(pairing.needsBeginRetry&&!resume)return;
 if(pairing.awaitingApproval&&!resume)return;
 state.notice=pairing.awaitingApproval?'Checking account approval…':'Connecting securely to Bluefin…';
 // Rust enrolls the persisted installation key through the pinned PQ channel.
 // Only an already-saved legacy Finish may replay its original proof.
 await meshProgress(await engine.webMeshProceed(password),owner.epoch,owner.view,engine);
}
async function beginMesh(code,name,remember){
 const epoch=state.epoch,view=state.pairingView;assertLive(epoch);
 const owner=reserveMeshAuthentication(epoch,view);
 try{
  state.code=code;
  const engine=await meshEngine(()=>beginMesh(code,name,remember),canReloadBeforeMeshBegin(),false,view);
  owner.engine=engine;requireMeshAuthentication(owner);
  if(deviceLinks&&typeof engine.webDeviceLinkCheck==='function'){
   let standalone=false;try{engine.webDeviceLinkCheck(code);standalone=true;}catch(_){}
   if(standalone){state.sheet='devices';deviceLinks.open(code,remember);render();await deviceLinks.act('claim',{code});return;}
  }
  engine.webMeshCheckInvitation(code);
  state.remember=remember;meshBeginStarted=true;
  await meshProgress(await engine.webMeshBegin(code,name,remember),epoch,view,engine);
  await finishMeshAuthentication(engine,owner);
 }finally{owner.release();}
}
async function resumeMesh(remembered){
 const epoch=state.epoch,view=state.pairingView;assertLive(epoch);
 const owner=reserveMeshAuthentication(epoch,view);
 try{
  const engine=await meshEngine(()=>resumeMesh(remembered),false,false,view);
  owner.engine=engine;requireMeshAuthentication(owner);
  if(remembered)state.remember=true;
  await meshProgress(await engine.webMeshResume(remembered),epoch,view,engine);
  await finishMeshAuthentication(engine,owner,{resume:true});
 }finally{owner.release();}
}
async function continueMesh(password){
 const epoch=state.epoch,view=state.pairingView;assertLive(epoch);
 if(password!==undefined&&(typeof password!=='string'||new TextEncoder().encode(password).byteLength>512))
  throw Error('The account password is too long.');
 const owner=reserveMeshAuthentication(epoch,view);
 try{
  // Never retain an account password in the module-download retry callback.
  const engine=await meshEngine(()=>continueMesh(),false,false,view);
  owner.engine=engine;requireMeshAuthentication(owner);
  await meshProgress(await engine.webMeshResume(false),epoch,view,engine);
  await finishMeshAuthentication(engine,owner,{resume:true,password});
 }finally{password=undefined;owner.release();}
}

function closeSheet(){if(state.sheet==='invite'){stopApprovalRequest();meshAuthentication?.cancel();state.pairingView++;}retireConnectedDevice();clearDeviceApproval();state.capability=null;state.sheet=null;state.expanded=false;retireInvitation();render();}

function canReloadBeforeMeshBegin(){return !meshBeginStarted&&!state.pairing&&!state.session;}
function showCapability(error,retry,beforeBegin=false,mediaOnly=false) {
  if(pageRetired)return;
  state.capability={reason:String(error.message||error),retry,beforeBegin,mediaOnly};
  state.error='';
}
async function meshEngine(retry,beforeBegin=false,mediaOnly=false,view=state.pairingView) {
  const epoch=state.epoch;assertLive(epoch);let engine;
  try {engine=await runtime().engine();}
  catch(error) {
    if(!pageRetired&&epoch===state.epoch&&view===state.pairingView&&error.bluefinBrowserCapability)
      showCapability(error,retry,beforeBegin,mediaOnly);
    throw error;
  }
  assertLive(epoch);return engine;
}
function validInvitation(code=state.code) {
  return typeof code==='string'&&/^MC1-[A-Z0-9-]+$/i.test(code)&&code.length<=2048;
}
function dismissCapability() {
  if(state.busy)return;
  state.capability=null;state.error='';render();
  document.getElementById(state.sheet==='invite'?'bf-mesh-code':'content')?.focus?.();
}
function leaveCapability() {
  if(state.busy)return;
  state.capability=null;state.error='';state.sheet=null;
  if(!state.session){state.phase='browse';state.route={kind:'public_home'};}
  render();
}
function capabilitySheet() {
  const help=state.capability,dialog=node('dialog',undefined,'capability-dialog');
  dialog.setAttribute('role','dialog');dialog.setAttribute('aria-modal','true');
  dialog.setAttribute('aria-labelledby','capability-title');
  dialog.setAttribute('aria-describedby','capability-description');
  const mark=node('div',undefined,'capability-mark');mark.append(icon('info'));
  const title=node('h2',help.mediaOnly?'Encrypted playback is unavailable':'Enable this browser connection');
  title.id='capability-title';
  const description=node('p',help.mediaOnly
    ?'This browser could not start the encrypted media bridge. Your paired connection has not been changed.'
    :'Bluefin could not start its encrypted connection code in this browser. The rest of the page remains available.');
  description.id='capability-description';
  dialog.append(mark,title,description,node('p',
    'Lockdown Mode can limit required browser features. Bluefin cannot determine whether it is enabled.',
    'secondary'));
  if(help.beforeBegin)dialog.append(node('p',
    'This attempt has not sent your invitation. Keep the original QR code or invitation link so you can reopen it after a reload.',
    'secondary'));
  else dialog.append(node('p',
    'If pairing already began, keep this tab open. Reloading a temporary connection can erase its key; the original QR cannot restore that key. Use a new invitation if needed, or restore a device you chose to remember.',
    'secondary'));
  const actions=node('div',undefined,'capability-actions');
  const retry=action('Try again',async()=>{const retry=state.capability?.retry;state.capability=null;render();if(retry)await retry();},'primary');
  retry.autofocus=true;actions.append(retry);
  if(help.beforeBegin&&canReloadBeforeMeshBegin()&&validInvitation()) {
    const native=node('a','Open in Bluefin','capability-link');
    native.href='bluefin://connect/'+state.code;actions.append(native,installationLink());
  }
  const leave=button(state.session?'Return to library':'Return to Home',leaveCapability),
    dismiss=button('Not now',dismissCapability,'plain');
  leave.disabled=dismiss.disabled=state.busy;actions.append(leave,dismiss);
  dialog.append(actions);
  const guide=node('details',undefined,'capability-guide');
  guide.append(node('summary','Safari: allow only this website (optional)'),
    node('p','Only change this setting if you trust '+location.host+'. Excluding a site reduces Lockdown Mode protection for that site.'),
    node('h3','iPhone or iPad'),
    node('p','In Safari, open the Page Menu, choose Website Settings, then turn off Lockdown Mode for this website.'),
    node('h3','Mac'),
    node('p','In Safari, choose Settings for '+location.host+' from the Safari menu, then deselect Enable Lockdown Mode.'),
    node('p','These controls appear only when Lockdown Mode is on. Safari may reload the page. Before pairing begins, reopen the original QR code or invitation link after a reload. Bluefin removes invitation codes from the address bar.'),
    node('p','Return to this page and try again. Bluefin cannot change this Safari setting for you.'));
  const support=node('a','Apple’s Lockdown Mode instructions');
  support.href='https://support.apple.com/en-us/105120';support.target='_blank';support.rel='noopener noreferrer';
  guide.append(support);dialog.append(guide);
  const detail=node('details',undefined,'capability-guide');
  detail.append(node('summary','Connection details'),node('p',help.reason,'secondary'),
    node('p','The browser runs Bluefin’s connection code locally. Media and account services remain on the Bluefin devices or servers you connect to.','secondary'));
  dialog.append(detail);
  dialog.addEventListener('cancel',event=>{event.preventDefault();dismissCapability();});
  dialog.addEventListener('keydown',event=>{
    if(event.key==='Escape'){event.preventDefault();dismissCapability();return;}
    if(event.key==='Tab'&&typeof dialog.showModal!=='function') {
      const controls=Array.from(dialog.querySelectorAll('button:not(:disabled),a[href],summary'))
        .filter(control=>!control.getClientRects||control.getClientRects().length>0);
      if(!controls.length){event.preventDefault();return;}
      const first=controls[0],last=controls[controls.length-1],active=document.activeElement;
      if(event.shiftKey&&(active===first||!dialog.contains(active))){event.preventDefault();last.focus();}
      else if(!event.shiftKey&&(active===last||!dialog.contains(active))){event.preventDefault();first.focus();}
    }
  });
  return dialog;
}
async function readInvitationImage(file,selection={epoch:state.epoch,view:state.pairingView,session:state.session,remember:state.remember}) {
  const {epoch,view,session,remember}=selection;
  const current=()=>{
   assertLive(epoch,session);
   if(view!==state.pairingView||state.sheet!=='invite')throw Error('The connection screen was closed.');
   if(meshBeginStarted||state.pairing||meshAuthentication)throw Error('Resume the saved connection before importing another invitation.');
  };
  current();if(file.size<=0||file.size>8*1024*1024)throw Error('Choose a PNG or JPEG smaller than 8 MiB.');
  const engine=await meshEngine(()=>readInvitationImage(file,selection),canReloadBeforeMeshBegin(),false,view);current();
  const bytes=new Uint8Array(await file.arrayBuffer());current();
  if(deviceLinks&&typeof engine.webDeviceLinkImage==='function'){
   let standalone;try{standalone=engine.webDeviceLinkImage(bytes);}catch(_){}
   if(standalone){current();state.sheet='devices';deviceLinks.open(standalone,remember);render();await deviceLinks.act('claim',{code:standalone});return;}
  }
  const code=engine.webMeshImage(bytes);current();
  await beginMesh(code,'',remember);
}

function hasSearchFacets(filters){return !!(filters.studioID||filters.tag||filters.collectionID||filters.played||filters.favorite||filters.year);}
const librarySearchSorts=[['relevance','Relevance'],['titleAsc','Title A–Z'],['titleDesc','Title Z–A'],['added','Recently added'],['newest','Release date: newest'],['oldest','Release date: oldest']];
const librarySortColumns={titleAsc:['SortName','Ascending'],titleDesc:['SortName','Descending'],added:['DateCreated','Descending'],newest:['PremiereDate','Descending'],oldest:['PremiereDate','Ascending']};
const libraryMediaTypes=[['all','All media'],['movies','Movies'],['series','TV series'],['episodes','Episodes'],['music','Music']];
function canSearchSort(key){
 if(key==='relevance')return true;const capability=state.capabilities?.librarySearch,sort=librarySortColumns[key];
 return !!(sort&&capability?.version===1&&capability.explicitSort===true&&capability.sortBy?.includes(sort[0])&&capability.sortOrder?.includes(sort[1]));
}
function cleanSearchFilters(value={}) {
 const scope=searchScopes.some(([key])=>key===value.scope)?value.scope:'all';
 if(['sports','publicTv','publicMovies','people'].includes(scope))return {scope,studioID:'',tag:'',collectionID:'',sort:'relevance',played:'',favorite:false,year:'',mediaType:'all'};
 return {scope,studioID:uuid(value.studioID)?id(value.studioID):'',tag:typeof value.tag==='string'?value.tag.slice(0,512):'',
  collectionID:uuid(value.collectionID)?id(value.collectionID):'',sort:scope==='library'&&canSearchSort(value.sort)?value.sort:'relevance',
  mediaType:scope==='library'&&libraryMediaTypes.some(([key])=>key===value.mediaType)?value.mediaType:'all',
  played:['true','false'].includes(value.played)?value.played:'',favorite:value.favorite===true,year:/^\d{4}$/.test(String(value.year||''))?String(value.year):''};
}
function explicitSearchSort(filters,query){
 const sort=canSearchSort(filters.sort)?librarySortColumns[filters.sort]:null;
 if(sort)query.push(['SearchOrder','SortBy'],['SortBy',sort[0]],['SortOrder',sort[1]]);
}
function searchLanes(filters){
 if(filters.scope==='publicTv')return [];
 if(filters.scope==='publicMovies')return ['library'];
 if(filters.scope==='library')return ['library'];
 if(hasSearchFacets(filters))return ['library'];
 if(filters.scope==='sports')return ['programmes'];
 if(filters.scope==='people')return ['people'];
 if(filters.scope==='liveTv')return ['programmes','channels'];
 const lanes=['library'];if(['all','music'].includes(filters.scope))lanes.push('artists');
 if(filters.scope==='all')lanes.push('people','programmes','channels');return lanes;
}
function searchCall(lane,route,start=0){
 const filters=cleanSearchFilters(route.filters),query=[['UserId',state.session.user],['Limit',60],['StartIndex',start]];
 if(route.query)query.push(['SearchTerm',route.titleQuery||route.query]);
 let path;
 if(lane==='library'){
  path='Users/'+state.session.user+'/Items';query.push(['Recursive',true],['Fields','Overview,PrimaryImageAspectRatio,ProviderIds']);
  const type=route.kind==='library'?'Movie,Series,BoxSet,Book,MusicAlbum,Playlist,Video':filters.scope==='library'?({movies:'Movie',series:'Series',episodes:'Episode',music:'Audio,MusicAlbum,MusicArtist,MusicVideo,Playlist'}[filters.mediaType]):searchScopes.find(([key])=>key===filters.scope)?.[2];if(type)query.push(['IncludeItemTypes',type]);
  if(filters.studioID)query.push(['StudioIds',filters.studioID]);if(filters.tag)query.push(['Tags',filters.tag]);
  if(filters.collectionID)query.push(['ParentId',filters.collectionID]);
   explicitSearchSort(filters,query);if(filters.played)query.push(['IsPlayed',filters.played]);if(filters.favorite)query.push(['IsFavorite',true]);if(filters.year)query.push(['Years',filters.year]);
 }else if(lane==='artists'){path='Artists';query.push(['Recursive',true]);}
 else if(lane==='people'){path='Persons';query.push(['PersonTypes','Actor,Director,Writer,GuestStar']);}
 else if(lane==='programmes'){
  path='LiveTv/Programs';query.push(['MinEndDate',route.liveAfter]);
  if(filters.scope==='sports')query.push(['IsSports',true]);
 }
 else path='LiveTv/Channels';
 return {path,query};
}
function appendSearchPage(page,value){
 const entries=items(value),seen=new Set(page.items.map(item=>id(item.Id)));
 for(const item of entries)if(!seen.has(id(item.Id))){seen.add(id(item.Id));page.items.push(item);}
 page.next+=(Array.isArray(value)?value:value.Items).length;
 page.total=entries.length?Math.max(page.next,Number(value.TotalRecordCount)||page.next):page.next;
}
const virtualViews=new Set();
let virtualFrame=null;
function findFocus(hint){
 if(hint?.id)return document.querySelector?.('#'+CSS.escape(hint.id));
 return hint?.key?[...document.querySelectorAll('[data-focus-key]')].find(e=>e.dataset.focusKey===hint.key):null;
}
function keepRouteFocus(){
 const pending=pendingRouteFocus;
 if(pending&&(pageRetired||pending.route!==state.route||document.activeElement!==pending.anchor||
   (globalThis.scrollY||0)!==pending.scrollY))pendingRouteFocus=null;
 return pendingRouteFocus;
}
function restoreDeferredRouteFocus(){
 const pending=keepRouteFocus();if(!pending)return;
 const target=findFocus(pending.hint);
 if(target&&!target.disabled&&!target.inert){pendingRouteFocus=null;target.focus?.({preventScroll:true});}
}
function updateVirtualViews(){virtualFrame=null;for(const view of virtualViews)view.update();restoreDeferredRouteFocus();pumpArtwork();}
function scheduleVirtualViews(){
 if(virtualFrame!==null)return;
 const schedule=globalThis.requestAnimationFrame||((fn)=>setTimeout(fn,16));
 virtualFrame=schedule(updateVirtualViews);
}
function disposeVirtualViews(){for(const view of virtualViews)view.dispose();virtualViews.clear();}
addEventListener('scroll',scheduleVirtualViews,{passive:true,capture:true});
addEventListener('resize',scheduleVirtualViews,{passive:true});
document.addEventListener('visibilitychange',scheduleVirtualViews);
function virtualList(model,{row=poster,kind='posters',local=false,wide=0,label='Results',header=null}={}){
 const outer=node('div',undefined,'virtual-list'+(local?' local-scroll':'')+(wide?' guide-scroll':''));
 outer.setAttribute('role','region');outer.setAttribute('aria-label',label);outer.tabIndex=0;
 const canvas=node('div',undefined,'virtual-canvas'),message=node('div',undefined,'virtual-status');message.setAttribute('role','status');
 if(header)outer.append(header);outer.append(canvas,message);
 let signature='',disposed=false,restored=false;
 const view={dispose(){disposed=true;},update(){
  if(disposed||outer.isConnected===false)return;
  const width=Number(outer.clientWidth)||640;
  const viewport=local?(Number(outer.clientHeight)||600):(globalThis.innerHeight||900);
  const posters=kind==='posters'||kind==='public-posters',gap=posters?16:0,columns=posters?Math.max(2,Math.min(5,Math.floor((width+gap)/170))):1;
  const cellWidth=(width-gap*(columns-1))/columns;
  const rootFont=parseFloat(globalThis.getComputedStyle?.(document.documentElement)?.fontSize)||17;
  const textScale=Math.max(0.5,rootFont/17);
  const rowHeight=kind==='guide'?Math.ceil(84*textScale):kind==='rows'?Math.ceil(82*textScale):kind==='sports'?Math.ceil(172*textScale):kind==='channels'?Math.ceil(340*textScale):kind==='youtube'?Math.ceil(224*textScale):
   Math.ceil(cellWidth*1.5+(kind==='public-posters'?260:122)*textScale);
  const count=model.count(),rows=Math.ceil(count/columns);
  canvas.style.height=(rows*(rowHeight+gap))+'px';if(wide)canvas.style.width=wide+'px';
  const rect=outer.getBoundingClientRect?.()||{top:0,bottom:600};
  if(local&&!restored){outer.scrollTop=model.scrollTop||0;restored=true;}
  const top=local?(outer.scrollTop||0):Math.max(0,-rect.top);
  if(local)model.scrollTop=top;
  if(rect.top>(globalThis.innerHeight||900)+500||rect.bottom< -500){canvas.replaceChildren();signature='';return;}
  const first=Math.max(0,Math.floor(top/(rowHeight+gap))-2),last=Math.min(rows,Math.ceil((top+viewport)/(rowHeight+gap))+2);
  const start=first*columns,end=Math.min(count,last*columns),next=[start,end,columns,rowHeight,model.revision].join(':');
  if(next!==signature){
   const children=[],seen=new Set(),focused=document.activeElement?.dataset?.focusKey;
   for(let index=start;index<end;index++){
    const item=model.at(index),slot=node('div',undefined,'virtual-cell');
    slot.style.position='absolute';slot.style.top=(Math.floor(index/columns)*(rowHeight+gap))+'px';
    slot.style.left=((index%columns)*(cellWidth+gap))+'px';slot.style.width=(wide||cellWidth)+'px';slot.style.height=rowHeight+'px';
    slot.setAttribute('aria-posinset',String(index+1));if(model.known)slot.setAttribute('aria-setsize',String(model.total));
    const key=item?.Id||item?.id;
    if(item&&(!key||!seen.has(key))){if(key)seen.add(key);slot.append(row(item,index));}
    else if(!item){if(!model.contains(index))slot.append(node('span','Loading…','result-placeholder'));slot.setAttribute('aria-hidden','true');}
    children.push(slot);
   }
   canvas.replaceChildren(...children);signature=next;
   if(focused)[...(canvas.querySelectorAll?.('[data-focus-key]')||[])].find(element=>element.dataset.focusKey===focused)?.focus?.({preventScroll:true});
  }
  if(model.errors.size)message.replaceChildren(node('span',[...model.errors.values()][0]),button('Retry',()=>model.retry()));
  else message.textContent=model.pending.size?'Loading…':model.known&&model.total===0?'No matching results':'';
  if(outer.getBoundingClientRect)model.ensure(start,end);
 }};
 virtualViews.add(view);view.update();return outer;
}
function safeBrowsePage(value){
 const source=Array.isArray(value)?value:value.Items||[];
 return {...(Array.isArray(value)?{}:value),Items:source.map(item=>uuid(item?.Id)?{...item,Name:String(item.Name||'Untitled').slice(0,4096),SeriesName:typeof item.SeriesName==='string'?item.SeriesName.slice(0,4096):undefined,Overview:String(item.Overview||'').slice(0,65536)}:null)};
}
function rememberBrowsePosition(){
 const route=state.route;route.savedScrollY=globalThis.scrollY||0;
 const active=document.activeElement;route.savedFocus={id:active?.id,key:active?.dataset?.focusKey};
 if(route.window)route.resumeStart=route.window.desired?.[0]||0;
 if(state.search?.route===route)route.searchScroll=Object.fromEntries(state.search.pages.map(page=>[page.lane,page.window?.scrollTop||0]));
}
function collectionCall(route,start,size=60){
 const query=[['Limit',size],['StartIndex',start],['Recursive',true],['Fields','Overview,PrimaryImageAspectRatio,ProviderIds'],['SortBy',route.type==='Audio'&&route.parent?'ParentIndexNumber,IndexNumber,SortName':'SortName']];
 if(route.type)query.push(['IncludeItemTypes',route.type]);if(route.parent)query.push(['ParentId',route.parent]);if(route.artist)query.push(['ArtistIds',route.artist]);
 if(route.favorite)query.push(['IsFavorite',true]);if(route.genre)query.push(['GenreIds',route.genre]);
 return query;
}

async function loadCollectionWindow(route,get,current,signal,user){
 route.window=BluefinBrowse.createWindow(async(start,size)=>safeBrowsePage(await get('Users/'+user+'/Items',collectionCall(route,start,size))),
  {current:()=>state.route===route&&!signal.aborted,changed:window=>{state.rows=window.items();route.total=window.total;scheduleVirtualViews();}});
 if(route.total>0){route.window.total=route.total;route.window.known=true;}
 const resume=Math.floor((route.resumeStart||0)/route.window.size)*route.window.size;route.window.desired=[resume,resume+route.window.size];
 await route.window.request(resume);current();state.rows=route.window.items();route.total=route.window.total;route.restoreScroll=route.savedScrollY!==undefined;
}

function catalogRetryDelay(response){
 const after=response.headers.get('Retry-After'),seconds=Number(after);
 const delay=after?(Number.isFinite(seconds)?seconds*1000:Date.parse(after)-Date.now()):0;
 return Number.isFinite(delay)?Math.max(0,delay):0;
}
function catalogOwner(){return {epoch:state.epoch,session:state.session,mode:state.mode,base:state.base};}
function catalogCurrent(owner,signal){
 return !pageRetired&&!signal?.aborted&&owner.epoch===state.epoch&&owner.session===state.session&&
  owner.mode===state.mode&&owner.base===state.base;
}
function assertCatalogOwner(owner,signal){if(!catalogCurrent(owner,signal))throw aborted();}
async function catalogRequest(path,query,signal,limit=1024*1024,timeoutMs=6000){
 const owner=catalogOwner();assertCatalogOwner(owner,signal);
 if(!/^Bluefin\/Catalog\/(?:Search|Offers|Providers|Details\/(?:movie|series|person|artist|album|release|recording|work)\/[A-Za-z0-9-]+)$/.test(path))throw Error('Invalid catalog route.');
 let value;
 try{
  if(owner.session)value=await api(path,'GET',undefined,query,signal);
  else{
   const url=new URL('/'+path,document.baseURI);
   for(const [key,item] of query)url.searchParams.set(key,String(item));
   value=await publicCatalogJson(url,signal,limit,undefined,timeoutMs);
  }
 }catch(error){assertCatalogOwner(owner,signal);throw error;}
 assertCatalogOwner(owner,signal);return value;
}
const catalogSearchDeadlines=new WeakMap();
async function publicCatalogJson(url,signal,limit=1024*1024,headers,timeoutMs=6000){
 timeoutMs=Math.max(timeoutMs,catalogSearchDeadlines.get(signal)||0);
 let timedOut=false;
 const controller=new AbortController(),timeout=setTimeout(()=>{timedOut=true;controller.abort();},timeoutMs);
 const stop=()=>controller.abort();
 signal.addEventListener('abort',stop,{once:true});
 try{
  if(signal.aborted)throw aborted();
  const response=await fetch(url,{credentials:'omit',redirect:'error',referrerPolicy:'no-referrer',signal:controller.signal,headers});
  if(!response.ok){
   const failure=Error('Catalog unavailable');failure.status=response.status;
   failure.retryAfterMs=catalogRetryDelay(response);
   throw failure;
  }
  const value=await readJson(response,limit);
  if(signal.aborted)throw aborted();
  if(timedOut)throw Object.assign(Error('Catalog request timed out.'),{name:'TimeoutError'});
  return value;
 }catch(error){
  if(signal.aborted)throw aborted();
  if(timedOut)throw Object.assign(Error('Catalog request timed out.'),{name:'TimeoutError'});
  throw error;
 }finally{clearTimeout(timeout);signal.removeEventListener('abort',stop);}
}
async function tvmazeSearch(term,category,signal){
 const show=category==='shows',url=new URL('https://api.tvmaze.com/search/'+category);
 url.searchParams.set('q',term);
 const rows=await publicCatalogJson(url,signal);
 if(!Array.isArray(rows))throw Error('Invalid catalog response');
 const titles=[],seen=new Set();
 for(const row of rows){
  const item=row?.[show?'show':'person'];
  if(!Number.isSafeInteger(item?.id)||item.id<=0||seen.has(item.id)||typeof item.name!=='string'||!item.name.trim()||item.name.length>256)continue;
  seen.add(item.id);
  const art=tvmazeArtwork(item);
  const year=typeof item.premiered==='string'&&/^\d{4}-/.test(item.premiered)?item.premiered.slice(0,4):'';
  const source={name:item.name,art,year,source:'TVmaze'};
  const official=show&&officialProviderLink(item.officialSite);
  titles.push(show?{...source,kind:'series',id:String(item.id),imdbId:item.externals?.imdb,
    firstLinks:official?[official]:[]}:
   {...source,tvmazePersonId:item.id});
  if(titles.length===20)break;
 }
 return titles;
}
const specialistKinds={
 tmdbMovie:['movie','movies','movie'],tmdbSeries:['series','tvShows','series'],tmdbPerson:['person','people',null],
 musicBrainzArtist:['artist','music',null],musicBrainzReleaseGroup:['album','music',null],musicBrainzRecording:['recording','music',null],
 musicBrainzRelease:['release','music',null],musicBrainzWork:['work','music',null],
};
function specialistRecord(record){
 const {id, title}=record||{},kind=specialistKinds[id?.kind];
 if(!kind||typeof title!=='string'||!title.trim()||title.length>256)return null;
 const value=String(id.value);
 if(!(id.kind.startsWith('tmdb')?/^[1-9][0-9]{0,14}$/:uuidText).test(value))return null;
 const source=id.kind.startsWith('tmdb')?'TMDB':'MusicBrainz';
 const imdbId=normalizeLibraryProviderId('Imdb',record.imdbId);
 const image=record.artwork?.url,creditUrl=record.artwork?.sourceUrl;
 let assets=typeof image==='string'&&/^https:\/\/(?:image\.tmdb\.org\/t\/p\/w342\/|coverartarchive\.org\/release(?:-group)?\/)/.test(image)&&
  typeof creditUrl==='string'&&/^https:\/\/(?:www\.themoviedb\.org|musicbrainz\.org)\//.test(creditUrl)?
  {art:image,credit:catalogText(record.artwork.credit,120)||source,creditUrl}:{};
 if(!assets.art&&id.kind==='musicBrainzReleaseGroup'){
  assets={art:'https://coverartarchive.org/release-group/'+value+'/front-250',
   credit:'Cover Art Archive',creditUrl:'https://musicbrainz.org/release-group/'+value+'/cover-art'};
 }
 return {catalogRef:{kind:kind[0],value},id:id.kind+':'+value,category:kind[1],kind:kind[2],name:title,
  artist:kind[0]==='artist',source,year:Number.isInteger(record.year)?String(record.year):'',
  description:catalogText(record.summary,4000),imdbId,
  identityUnavailable:record.imdbId!==undefined&&record.imdbId!==null&&!imdbId,...assets};
}
async function specialistSearch(kind,query,signal,page=1){
 // Validation can remove an entire provider page. Follow its cursor instead of
 // presenting a false end of results, with a bound for broken upstream catalogs.
 for(let skipped=0;skipped<5;skipped++){
  const data=await catalogRequest('Bluefin/Catalog/Search',Object.entries({kind,query,page}),signal);
  if(!Array.isArray(data?.results))throw Error('Invalid specialist catalog response');
  const items=data.results.slice(0,20).map(specialistRecord).filter(Boolean);
  const next=Number.isSafeInteger(data.nextPage)&&data.nextPage===page+1?data.nextPage:null;
  if(items.length||!next)return {items,next};
  page=next;
 }
 throw Error('This catalog returned no usable entries. Try again.');
}
function wikidataJSON(params,signal){
 const url=new URL('https://www.wikidata.org/w/api.php');
 for(const [key,value] of Object.entries({format:'json',formatversion:'2',origin:'*',...params}))url.searchParams.set(key,value);
 return publicCatalogJson(url,signal,1024*1024,{'Api-User-Agent':'Bluefin (https://github.com/glopyglerky/bluefin)'});
}
async function publicFilmSearch(term,signal){
 // Only this adapter supplies a Wikidata predicate. User text is a literal title hint.
 const hint=term.replace(/[^\p{L}\p{N}\p{M}]+/gu,' ').trim();
 if(!hint)return [];
 const results=await wikidataJSON({action:'query',list:'search',srnamespace:'0',srlimit:'12',
  srprop:'',srsearch:hint+' haswbstatement:P31=Q11424'},signal);
 if(!Array.isArray(results?.query?.search))throw Error('Invalid film search response');
 const ids=[...new Set(results.query.search.map(item=>item?.title).filter(id=>typeof id==='string'&&/^Q[1-9][0-9]{0,14}$/.test(id)))].slice(0,12);
 if(!ids.length)return [];
 const language=(globalThis.navigator?.language||'en').toLowerCase();
 const primary=/^[a-z]{2,3}/.exec(language)?.[0]||'en';
 const details=await wikidataJSON({action:'wbgetentities',ids:ids.join('|'),props:'labels|descriptions|claims',
  languages:primary==='en'?'en':primary+'|en'},signal);
 if(!details?.entities||details.error)throw Error('Invalid film catalog response');
 const titles=[];
 for(const id of ids){
  const entity=details.entities[id];
  const label=field=>entity?.[field]?.[primary]?.value||entity?.[field]?.en?.value;
  const name=label('labels'),description=label('descriptions');
  if(typeof name!=='string'||!name.trim()||name.length>256)continue;
  titles.push({id,name,kind:'movie',category:'movies',source:'Wikidata',description:typeof description==='string'?description.slice(0,180):'',
   ...wikidataTitleAssets(entity?.claims,'movie')});
 }
 return titles;
}
const wikidataKinds=new Map([
 ['Q11424',['movies','Movie']],['Q20650540',['movies','Anime film']],['Q202866',['movies','Animated film']],['Q5398426',['tvShows','TV show']],
 ['Q482994',['music','Album']],['Q134556',['music','Single']],['Q7366',['music','Song']],['Q215380',['music','Musical group']],
 ['Q16510064',['sports','Sporting event']],['Q13406554',['sports','Sports competition']],
]);
const wikidataRoles=new Map([['Q33999','Actor'],['Q2526255','Film director'],['Q28389','Screenwriter'],['Q36180','Writer']]);
const musicRoles=new Set(['Q639669','Q177220','Q753110','Q36834']);
function wikidataValues(item,property){
 const claims=item?.claims?.[property];
 return Array.isArray(claims)?claims.slice(0,32).filter(claim=>claim?.rank!=='deprecated').map(claim=>claim?.mainsnak?.datavalue?.value):[];
}
function wikidataRequest(query){
 const url=new URL('https://www.wikidata.org/w/api.php');
 for(const [name,value] of Object.entries({format:'json',origin:'*',...query}))url.searchParams.set(name,value);
 return url;
}
async function wikidataSearch(term,scope,signal){
 const hits=await publicCatalogJson(wikidataRequest({action:'wbsearchentities',search:term,language:'en',uselang:'en',limit:16,type:'item'}),signal);
 if(!Array.isArray(hits?.search))throw Error('Invalid public index response');
 const entityId=id=>typeof id==='string'&&/^Q[1-9][0-9]{0,15}$/.test(id);
 let ids=hits.search.slice(0,16).map(item=>item?.id).filter(entityId);
 if(!ids.length){
  const words=searchableWords(term).slice(0,8);
  if(!words.length)return [];
  const fuzzy=words.map(word=>word.length>=4?word+'~1':word).join(' ');
  const matches=await publicCatalogJson(wikidataRequest({action:'query',list:'search',srsearch:fuzzy,srnamespace:0,srlimit:16,srprop:''}),signal);
  if(!Array.isArray(matches?.query?.search))throw Error('Invalid public index response');
  ids=matches.query.search.slice(0,16).map(match=>match?.title).filter(entityId);
 }
 ids=[...new Set(ids)];
 if(!ids.length)return [];
 const details=await publicCatalogJson(wikidataRequest({action:'wbgetentities',ids:ids.join('|'),props:'labels|claims',languages:'en',languagefallback:1}),signal,2*1024*1024);
 if(!details?.entities||typeof details.entities!=='object')throw Error('Invalid public index entry');
 const results=[];
 for(const id of ids){
  const item=details.entities[id],label=item?.labels?.en?.value;
  if(typeof label!=='string'||!label.trim()||label.length>256)continue;
  const typeIds=wikidataValues(item,'P31').map(value=>value?.id);
  const kinds=typeIds.map(type=>wikidataKinds.get(type)).filter(Boolean);
  if(typeIds.includes('Q5')){
   const occupations=wikidataValues(item,'P106').map(value=>value?.id);
   const roles=[...new Set(occupations.map(id=>wikidataRoles.get(id)).filter(Boolean))];
   if(roles.length)kinds.push(['people',roles.join(', ')]);
   if(occupations.some(id=>musicRoles.has(id)))kinds.push(['music','Artist']);
  }
  const kind=kinds.find(kind=>scope==='all'||scope===kind[0]);
  if(!kind)continue;
  const dates=kind[0]==='sports'?['P585','P580']:['P577'];
  const published=dates.flatMap(property=>wikidataValues(item,property)).map(value=>value?.time).find(time=>typeof time==='string'&&/^\+\d{4}-\d{2}-\d{2}T/.test(time));
  const playable=kind[0]==='movies'?'movie':kind[0]==='tvShows'?'series':null;
  results.push({id,name:label,category:kind[0],source:kind[1]+' · Wikidata',...wikidataTitleAssets(item?.claims,playable,kind[0]),kind:playable,
                artist:kind[0]==='music'&&['Artist','Musical group'].includes(kind[1]),
                year:published?.slice(1,kind[0]==='sports'?11:5)||''});
 }
 return results;
}
const discoveryKinds={movie:'Movie',series:'TV show',person:'Person',artist:'Artist',album:'Album',track:'Track'};
function connectedDiscoveryRows(value){
 if(!Array.isArray(value?.results))throw Error('Invalid discovery response');
 return value.results.slice(0,30).filter(item=>item&&Object.hasOwn(discoveryKinds,item.kind)&&typeof item.title==='string'&&item.title.trim())
  .map(item=>({name:item.title.slice(0,256),year:typeof item.year==='string'?item.year.slice(0,20):'',
             description:catalogText(item.overview,1800),discoveryKind:item.kind,availability:['requested','available','partiallyAvailable'].includes(item.availability)?item.availability:'',
             discoveryTmdbId:Number.isSafeInteger(item.tmdbId)&&item.tmdbId>0?String(item.tmdbId):null,source:discoveryKinds[item.kind],
             discoveryId:uuid(item.id)?item.id:null,
             requestActions:(Array.isArray(item.actions)?item.actions:[]).filter(action=>uuid(action?.id)&&catalogText(action.label)).slice(0,8)}));
}
function searchableWords(value){return String(value||'').normalize('NFKD').toLowerCase().replace(/\p{M}/gu,'').match(/[\p{L}\p{N}]+/gu)||[];}
function closeWord(left,right){
 if(right.startsWith(left))return true;
 if(left.length<4||right.length<4||Math.abs(left.length-right.length)>1)return false;
 const a=Array.from(left.slice(0,40)),b=Array.from(right.slice(0,40));
 let at=0;while(at<a.length&&a[at]===b[at])at++;
 if(a.length!==b.length)return (a.length>b.length?a:b).slice(at+1).join('')===(a.length>b.length?b:a).slice(at).join('');
 if(a.slice(at+1).join('')===b.slice(at+1).join(''))return true;
 return a[at]===b[at+1]&&a[at+1]===b[at]&&a.slice(at+2).join('')===b.slice(at+2).join('');
}
function sportsTitle(game){return String(game.event?.name||game.title||game.native_title||'Sports broadcast').slice(0,256);}
function sportsMatch(game,query){
 const event=game.event||{},teams=Array.isArray(event.competitors)?event.competitors.slice(0,4):[];
 const haystack=searchableWords([sportsTitle(game),event.league_name,game.channel_name,...teams.map(team=>team?.name||team?.short_name||team?.abbreviation)].join(' ')).slice(0,70);
 return searchableWords(query).slice(0,12).every(word=>haystack.some(label=>closeWord(word,label)));
}
async function loadSearch(route,get,current,signal){
 const search=state.search={route,pages:[],problems:[],catalogs:[],sports:[]};
 if(!route.query&&route.filters.scope==='all'&&!hasSearchFacets(route.filters)){
  if(state.session&&!route.publicCatalog){search.browseMusic=state.tab==='Music';try{const value=await get(search.browseMusic?'MusicGenres':'Genres',[['UserId',state.session.user],['Recursive',true],['Limit',24]]);current();search.browse=items(value);render();}catch(error){current();}}
  return;
 }
 const scope=route.filters.scope,facets=hasSearchFacets(route.filters);
 const names={library:'Your library',artists:'Artists',people:'People in your library',programmes:scope==='sports'?'Sports broadcasts':'On now and upcoming',channels:'Channels'};
 search.pages=state.session&&!route.publicCatalog?searchLanes(route.filters).map(lane=>{
  const page={lane,title:names[lane],items:[],loaded:new Map(),next:0,total:0,loading:true};
  page.window=BluefinBrowse.createWindow(async(start,size)=>{const call=searchCall(lane,route,start);return safeBrowsePage(await get(call.path,call.query));},
   {current:()=>state.route===route&&state.search===search&&!signal.aborted,changed:window=>{
    page.items=window.items();for(const item of page.items)page.loaded.set(id(item.Id),item);page.next=window.next;page.total=window.total;page.loading=window.pending.size>0;
    state.rows=search.pages.flatMap(value=>value.items);scheduleVirtualViews();
   }});
  page.window.scrollTop=route.searchScroll?.[lane]||0;
  return page;
 }):[];
 const lookups=search.pages.map(async page=>{
  try{await page.window.request(0);current();}
  catch(error){current();if(error.name!=='AbortError')search.problems.push(page.title+': '+String(error.message||error));}
  page.loading=false;
  state.rows=search.pages.flatMap(page=>page.items);
  render();
 });
 const term=Array.from(route.titleQuery||route.query).slice(0,160).join('');
 if(freeLibraries&&!facets&&((term&&['all','movies','tvShows','music','library'].includes(scope))||route.kind==='library')){
  lookups.push((async()=>{
   const directory=await freeLibraries.refresh();current();
   const sources=directory.directory.sources.filter(source=>source.enabled&&source.eligible&&
    !['website','youtube'].includes(freeLibraries.descriptor(source.id)?.kind));
   search.feedPages=[];
   let index=0;
   async function nextSource(){
    while(index<sources.length){
     current();const source=sources[index++];
     const feed={source,items:[],cursor:null,loading:false,error:'',revision:directory.revision};
     search.feedPages.push(feed);
     feed.load=async()=>{
      current();if(feed.loading||freeLibraries.snapshot().revision!==feed.revision)return;
      feed.loading=true;feed.error='';
      try{
       const serverQuery=source.supportsSearch===false?'':term;
       const result=await freeLibraries.browse(source.id,{query:serverQuery,cursor:feed.cursor,signal});current();
       if(freeLibraries.snapshot().revision!==feed.revision)return;
       const words=searchableWords(term);
       const matches=item=>serverQuery||words.every(word=>searchableWords([item.title,item.creator,item.description].join(' ')).some(token=>token.startsWith(word)));
       feed.items.push(...result.items.filter(item=>item&&matches(item)));feed.cursor=result.nextCursor||null;
      }catch(error){current();feed.error=String(error.message||error);}
      finally{feed.loading=false;if(state.search===search)render();}
     };
     await feed.load();
    }
   }
   await Promise.all(Array.from({length:Math.min(sources.length,4)},nextSource));
  })());
 }
 function catalog(title,load,optional=false){
  const group={title,loading:false,items:[],unavailable:false,optional};
  search.catalogs.push(group);
  let running=false;
  const run=async()=>{
   current();
   if(running||group.retryAt>Date.now())return;
   const timeoutRetry=group.problem?.kind==='timeout';
   const controller=new AbortController(),stop=()=>controller.abort();
   signal.addEventListener('abort',stop,{once:true});
   if(timeoutRetry)catalogSearchDeadlines.set(controller.signal,6000*4);
   running=true;group.loading=true;group.unavailable=false;group.problem=null;render();
   try{
    const result=await load(1,controller.signal);current();
    const rows=Array.isArray(result)?result:result.items;
    if(!Array.isArray(result)){group.next=result.next;group.loadPage=page=>load(page,signal);}
    group.scrollTop=group.window?.scrollTop||0;group.window?.stop();group.window=null;group.loaded=new Map();group.items=rows;group.loading=false;
    group.retryShown=document.activeElement?.dataset?.focusKey==='catalog-retry|'+group.title;render();
    await attachCommonsArtwork(rows,controller.signal);current();
   }
   catch(error){
    current();group.unavailable=true;group.problem=catalogSearchProblem(error);
    group.retryAt=Date.now()+Math.max(0,Number(error.retryAfterMs)||0);
   }finally{
    running=false;signal.removeEventListener('abort',stop);catalogSearchDeadlines.delete(controller.signal);
   }
   group.loading=false;render();
  };
  group.retry=()=>run().catch(error=>{if(error.name!=='AbortError')throw error;});
  lookups.push(run());
 }
 if(term.length>=2&&!facets){
  const specialist=(label,kind,scopes)=>{
   if(scopes.includes(scope))catalog(label,(page,requestSignal)=>specialistSearch(kind,term,requestSignal,page),true);
  };
  specialist('TMDB movies','movie',['all','movies','publicMovies']);
  specialist('TMDB television','series',['all','tvShows']);
  specialist('TMDB people','person',['all','people']);
  specialist('MusicBrainz artists','artist',['all','music']);
  specialist('MusicBrainz albums','album',['all','music']);
  specialist('MusicBrainz recordings','recording',['all','music']);
  if(['all','tvShows','publicTv'].includes(scope))catalog('Public TV titles',(_page,requestSignal)=>tvmazeSearch(term,'shows',requestSignal));
  if(['all','people'].includes(scope))catalog('Public TV people',(_page,requestSignal)=>tvmazeSearch(term,'people',requestSignal));
  if(['movies','publicMovies'].includes(scope))catalog('Film catalog',async(_page,requestSignal)=>{
   const films=await publicFilmSearch(term,requestSignal);
   return films.length?films:wikidataSearch(term,'movies',requestSignal);
  });
  else if(['all','tvShows','music','people','sports'].includes(scope))catalog('Public media index',(_page,requestSignal)=>wikidataSearch(term,scope,requestSignal));
  if(state.session&&['all','movies','tvShows'].includes(scope))catalog('Connected movie and TV catalog',async()=>{
   const page=await get('Bluefin/Web/Discovery/Search',[['query',term],['scope',scope]]);
   return connectedDiscoveryRows(page);
  },true);
  if(state.session&&['all','music'].includes(scope))catalog('Connected music catalog',async()=>{
   const page=await get('Bluefin/Web/Discovery/Search',[['query',term],['scope','music']]);
   return connectedDiscoveryRows(page);
  },true);
 }
 if(state.session&&!facets&&['all','sports'].includes(scope)){
  lookups.push((async()=>{
   try{
    const feed=await get('sports/api/v1/home');current();
    if(feed?.schema!==1||feed.presentation_only!==true||!Array.isArray(feed.games)||!Array.isArray(feed.local_broadcasts)||feed.games.length+feed.local_broadcasts.length>400)return;
    search.sports=feed.games.concat(feed.local_broadcasts).filter(game=>game&&sportsMatch(game,term)).slice(0,24);render();
   }catch(_){current();}
  })());
 }
 await Promise.all(lookups);
}
async function startSearch(query,filters={},record=false,publicCatalog=state.route.kind==='search'&&state.route.publicCatalog===true){
 if(!state.session&&state.local&&!publicCatalog){
  state.localQuery=String(query).trim();state.route={kind:'local_search',title:'Search'};state.back=[];
  await loadRoute();render();return;
 }
 const previous=state.route,route={kind:'search',title:'Search',publicCatalog,query:String(query).trim().slice(0,256),
  filters:cleanSearchFilters(filters),refine:previous.kind==='search'&&previous.refine,liveAfter:new Date().toISOString()};
 if(['all','movies','tvShows'].includes(route.filters.scope)&&!hasSearchFacets(route.filters)){
  const suffix=route.query.match(/^(.+?)\s+(?:\(((?:18|19|20)\d{2})\)|((?:18|19|20)\d{2}))$/);
  const year=suffix?.[2]||suffix?.[3];
  if(year&&Number(year)<=new Date().getFullYear()+2){
   route.titleQuery=suffix[1].trim();route.resultYear=year;route.literalYearTitle=!!suffix[3];
  }
 }
 state.query=route.query;state.route=route;state.error='';
 const search=loadRoute();render();
 if(route.refine&&state.session&&!['sports','publicTv','publicMovies','people'].includes(route.filters.scope)&&(!state.facets||state.facets.loading))loadSearchFacets().catch(()=>{});
 if(record&&!['publicTv','publicMovies'].includes(route.filters.scope))recordHomeSearch(route.query).catch(()=>{});
 try{await search;}catch(error){if(route===state.route&&error.name!=='AbortError')state.error=String(error.message||error);}
 finally{if(route===state.route)render();}
}
async function openSearch(){
 if(state.route.kind==='search'){
  document.getElementById('bluefin-search')?.focus?.();
  return;
 }
 if(!state.session&&!state.local)state.phase='public-search';
 state.back.push({...state.route});
 const localOnly=!state.session&&state.local;
 const pending=startSearch('',{scope:'all'},false,localOnly);
 window.scrollTo?.(0,0);
 document.getElementById('bluefin-search')?.focus?.({preventScroll:true});
 await pending;
}
async function loadMoreSearch(lane){
 const page=state.search?.pages.find(value=>value.lane===lane);
 if(!page||page.loading||page.next>=page.total)return;
 await page.window.request(page.next);
 if(state.search?.pages.includes(page))render();
}
async function loadSearchFacets(){
 const epoch=state.epoch,session=state.session;if(!session)return;
 if(state.facets?.epoch===epoch&&state.facets.session===session&&!state.facets.controller.signal.aborted)return state.facets.promise;
 clearSearchFacets();
 const controller=new AbortController();
 const facets=state.facets={epoch,session,controller,studios:[],tags:[],collections:[],pending:new Set(['studios','tags','collections']),loading:true,problems:[],truncated:false,queries:{},lookupControllers:{},lookupTimers:{},lookupBusy:new Set(),lookupProblems:{},lookupTruncated:{}};
 const current=()=>!pageRetired&&epoch===state.epoch&&session===state.session&&facets===state.facets&&!controller.signal.aborted;
 const publish=()=>{if(current()&&state.route.kind==='search'&&state.route.refine)render();};
 publish();
 const calls=[
  ['studios','Studios',[['UserId',session.user],['Recursive',true],['Limit',200]]],
  ['tags','Items/Filters2',[['UserId',session.user]]],
  ['collections','Users/'+session.user+'/Items',[['Recursive',true],['IncludeItemTypes','BoxSet'],['Limit',200]]]];
 facets.promise=Promise.all(calls.map(async([kind,path,query])=>{
  try{
   const value=await api(path,'GET',undefined,query,controller.signal);if(!current())return;
   let values,truncated;
   if(kind==='tags'){
    if(!Array.isArray(value?.Tags))throw Error('The server returned invalid tags.');
    values=[...new Set(value.Tags.filter(tag=>typeof tag==='string'&&tag.length<=512))].slice(0,8192);truncated=value.Tags.length>8192;
   }else{
    values=items(value).map(item=>({id:id(item.Id),name:item.Name}));truncated=Number(value.TotalRecordCount)>values.length;
   }
   if(!facets.queries[kind])facets[kind]=values;facets.truncated||=truncated;
  }catch(error){if(current()&&error.name!=='AbortError')facets.problems.push(String(error.message||error));}
  finally{if(current()){facets.pending.delete(kind);facets.loading=facets.pending.size>0;publish();}}
 }));
 await facets.promise;
}
async function homeRecommendations(get,user){
 let value;
 try{
  value=await get('Bluefin/Home/Recommendations');
  if(!Array.isArray(value?.recommendations)||value.recommendations.length>12)throw Error('The server returned invalid Home recommendations.');
  return {shelves:value.recommendations.map(row=>({title:String(row.title||'Recommended for you').slice(0,256),reason:row.reason,items:items(row.items).slice(0,18)})),
   history:value.searchHistorySupported===true&&Number.isSafeInteger(value.searchHistoryGeneration)&&value.searchHistoryGeneration>=0?{generation:value.searchHistoryGeneration}:null};
 }catch(error){if(!notFound(error))throw error;}
 value=await get('Movies/Recommendations',[['UserId',user],['CategoryLimit',4],['ItemLimit',12],['Fields','Overview,PrimaryImageAspectRatio']]);
 if(!Array.isArray(value)||value.length>12)throw Error('The server returned invalid recommendations.');
 const labels={SimilarToRecentlyPlayed:'Because you watched',SimilarToLikedItem:'Because you like',
  HasDirectorFromRecentlyPlayed:'More from',HasActorFromRecentlyPlayed:'More with',HasLikedDirector:'From a director you like:',HasLikedActor:'With an actor you like:'};
 return {shelves:value.filter(row=>labels[row.RecommendationType]).map(row=>({
  title:labels[row.RecommendationType]+' '+String(row.BaselineItemName||'a favorite').slice(0,128),
  reason:row.RecommendationType.includes('Liked')?'liked':'watched',items:items(row.Items).slice(0,18)})),history:null};
}
async function recordHomeSearch(query,selectedItem){
 const epoch=state.epoch,session=state.session,history=state.homeHistory;
 const term=String(query||'').trim().replace(/\s+/g,' ');
 if(!session||!history||term.length<2||term.length>128||/[\x00-\x1f\x7f]/.test(term))return;
 const payload={eventId:crypto.randomUUID(),query:term,generation:history.generation,occurredAtUnixMs:Date.now()};
 if(selectedItem&&uuid(selectedItem.Id))payload.selectedItemId=id(selectedItem.Id);
 try{await api('Bluefin/Home/Searches','POST',payload);assertLive(epoch,session);}
 catch(error){if(epoch===state.epoch&&session===state.session&&state.homeHistory===history&&error.status===409)state.homeHistory=null;}
}
async function clearHomeSearchHistory(){
 const epoch=state.epoch,session=state.session,history=state.homeHistory;if(!history)return;
 const value=await api('Bluefin/Home/Searches','DELETE',{generation:history.generation});assertLive(epoch,session);
 if(!Number.isSafeInteger(value?.generation))throw Error('The server returned an invalid history revision.');
 state.homeHistory={generation:value.generation};state.shelves=state.shelves.filter(shelf=>shelf.reason!=='search');
 state.featured=state.shelves.find(shelf=>shelf.items.length)?.items[0]||null;
 state.notice='Search history cleared for this account.';
}
function libraryOfferReference(item){
 const ids=new Map(Object.entries(item.ProviderIds||{}).map(([key,value])=>[key.toLowerCase(),value]));
 if(item.Type==='Movie'||item.Type==='Series'){
  const kind=item.Type==='Movie'?'movie':'series',tmdb=ids.get('tmdb'),imdb=ids.get('imdb');
  if(typeof tmdb==='string'&&/^[1-9][0-9]{0,11}$/.test(tmdb))return {kind,source:'tmdb',id:tmdb};
  if(typeof imdb==='string'&&filmId.test(imdb))return {kind,source:'imdb',id:imdb};
 }
 const keys={
  MusicArtist:[['artist','musicbrainzartist']],
  MusicAlbum:[['releaseGroup','musicbrainzreleasegroup'],['release','musicbrainzalbum']],
  Audio:[['recording','musicbrainzrecording']],
 }[item.Type];
 for(const [kind,key] of keys||[]){
  const value=ids.get(key);
  if(typeof value==='string'&&uuidText.test(value)&&uuid(value))return {kind,source:'musicbrainz',id:value.toLowerCase()};
 }
 return null;
}
async function loadRoute(onUsable){
 closeYouTubePlayer(false);
 const epoch=state.epoch,session=state.session,route=state.route,user=session?.user;assertLive(epoch,session);
 clearCatalogRetry();clearTimeout(sportsRefreshTimer);routeController?.abort();const controller=routeController=new AbortController();
 const current=()=>{if(pageRetired||epoch!==state.epoch||session!==state.session||route!==state.route||controller!==routeController||controller.signal.aborted)throw aborted();};
 const get=(path,query=[])=>api(path,'GET',undefined,query,controller.signal);
 if(route.kind==='local_music'||route.kind==='local_search'){state.rows=route.kind==='local_search'?localOwner().search(state.localQuery).map(localItem):localItems();state.shelves=[];return;}
 if(route.kind==='youtube_source')return loadYouTubeSourceRoute(route,controller);
 if(route.kind.startsWith('free_'))return loadFreeRoute(route,controller);
 if(!user&&route.kind==='public_category'&&route.title==='Live TV')return loadPublicLive(route,controller.signal,current);
 if(['home','music','catalog'].includes(route.kind))freeLibraries?.refresh().catch(()=>{});
 if(!user&&!['library','search','public-detail','sports','sports_detail','sports_discovery'].includes(route.kind))return;
 state.rows=[];state.shelves=[];state.featured=null;state.error='';route.loading=true;
 if(route.kind!=='search')state.search=null;
 const publish=()=>{current();render();if(typeof onUsable==='function'&&(state.featured||state.rows.length||state.shelves.some(shelf=>shelf.items.length)))onUsable();};
 try{
  if(route.kind==='home'){
   const values=[null,null,null,null];
   const show=()=>{
    current();const resume=values[0]||[],next=values[1]||[],latest=values[2]||[],recommended=values[3]?.shelves||[];
    state.homeHistory=values[3]?.history||null;
    state.shelves=[{title:'Continue Watching',items:resume},{title:'Up Next',items:next},...recommended,{title:'Recently Added',items:latest}].filter(shelf=>shelf.items.length);
    // Publish useful rows immediately, then preserve the account's recommendation priority.
    state.featured = resume[0]||recommended.find(shelf=>shelf.items.length)?.items[0]||next[0]||latest[0]||null;
    if(state.featured)route.publicHome=false;
    publish();
   };
   const requests=[
    get('Users/'+user+'/Items/Resume',[['Limit',12],['Fields','Overview']]).then(items),
    get('Shows/NextUp',[['UserId',user],['Limit',12],['Fields','Overview']]).then(items),
    get('Users/'+user+'/Items/Latest',[['Limit',18],['Fields','Overview']]).then(items),
    homeRecommendations(get,user)];
   const results=await Promise.allSettled(requests.map((request,index)=>request.then(value=>{current();values[index]=value;show();})));current();
   route.publicHome=!state.featured;
   route.libraryUnavailable=results.slice(0,3).every(result=>result.status==='rejected');
   if(!route.publicHome&&results.slice(0,3).some(result=>result.status==='rejected'))state.notice='Some Home sections could not refresh.';
  }else if(route.kind==='library'){
   route.filters=cleanSearchFilters({scope:'library'});route.query='';route.liveAfter=new Date().toISOString();
   await loadSearch(route,get,current,controller.signal);
  }
  else if(route.kind==='music'){
   const q=[['Limit',18],['Recursive',true],['IncludeItemTypes','MusicAlbum'],['Fields','Overview,PrimaryImageAspectRatio'],['SortBy','DateCreated'],['SortOrder','Descending']];
   const values=[[],[]],labels=['Recently Added','Favorite Albums'];
   const results=await Promise.allSettled([q,[...q,['IsFavorite',true]]].map((query,index)=>get('Users/'+user+'/Items',query).then(value=>{
    current();values[index]=items(value);state.shelves=values.map((entries,index)=>({title:labels[index],items:entries})).filter(shelf=>shelf.items.length);publish();
   })));current();if(results.every(result=>result.status==='rejected'))throw Error('Your music library could not load. Try again.');
  }else if(route.kind==='catalog'){
   const base=[['Recursive',true],['IncludeItemTypes',route.type],['Fields','Overview,PrimaryImageAspectRatio']];
   const tasks=[
    get('Users/'+user+'/Items',[...base,['Limit',16],['SortBy','DateCreated'],['SortOrder','Descending']]).then(value=>{current();route.recent=items(value);state.featured ||= route.recent[0]||null;publish();}),
    get('Users/'+user+'/Items',[...base,['Limit',16],['IsFavorite',true]]).then(value=>{current();route.favorites=items(value);publish();}),
    loadCollectionWindow(route,get,current,controller.signal,user).then(()=>publish())
   ];
   const results=await Promise.allSettled(tasks);current();
   if(results[2].status==='rejected')throw Error('This library could not load. Try again.');
  }else if(route.kind==='genres'){state.rows=items(await get('MusicGenres',[['UserId',user],['Recursive',true],['Limit',200]]));current();}
  else if(route.kind==='live'){await Promise.all([loadPublicLive(route,controller.signal,current),loadLiveGuide(route,get,current,controller.signal,user)]);}
  else if(route.kind==='sports'){await loadSports(route,get,current,controller.signal);
  }else if(route.kind==='sports_detail'){await loadSportsDetail(route,get,current,controller.signal);
 }else if(route.kind==='sports_discovery'){await loadSportsDiscovery(route,controller,current);
  }else if(route.kind==='search'){route.filters=cleanSearchFilters(route.filters);route.query=route.query??state.query;route.liveAfter??=new Date().toISOString();await loadSearch(route,get,current,controller.signal);}
  else if(route.kind==='collection'){
   await loadCollectionWindow(route,get,current,controller.signal,user);
  }else if(route.kind==='public-detail'){
  await loadPublicDetail(route,controller.signal,current);
 }else if(route.kind==='detail'){
   const value=await get('Users/'+user+'/Items/'+id(route.item.Id));current();if(!uuid(value.Id))throw Error('The item is no longer available.');route.item=value;route.offerRef=libraryOfferReference(value);
   const availability=route.offerRef?loadRegionalOffers(route,route.offerCountry??defaultCountry(),controller.signal):null;
   if(route.fromSearch){
    const key=value.Type==='MusicArtist'?'ArtistIds':value.Type==='Person'?'PersonIds':'ParentId';
    const type=({MusicArtist:'MusicAlbum,Audio',Person:'Movie,Series,Episode',MusicAlbum:'Audio',Series:'Episode',Season:'Episode',Playlist:'Audio'})[value.Type];
    if(type){
     const results=await get('Users/'+user+'/Items',[[key,id(value.Id)],['Recursive',true],['IncludeItemTypes',type],['Limit',48]]).then(items).catch(()=>[]);
     current();route.related=results;
    }
   }
   await availability;
  }
 }finally{
  if(controller===routeController){
   route.loading=false;
   // This render commits field motion after route and page updates have settled.
   if(route.kind==='sports_discovery'&&!state.busy&&!controller.signal.aborted&&state.route===route)render();
  }
 }
}
async function navigate(tab){
 if(tab==='Search'){
  if(!state.session&&state.local){state.route={kind:'local_search',title:'Search'};state.back=[];return loadRoute();}
  return openSearch();
 }
 if(tab==='Library'||tab==='Collections'){
  if(!state.session&&!freeLibraries?.snapshot().directory.sources.some(source=>source.enabled))return openAccountConnection();
  state.phase='library';state.route={kind:'library',title:'Library'};state.back=[];await loadRoute();render();return;
 }
 state.tab=tab;state.back=[];
 if(!state.session){
  if(state.local&&tab==='Music'){state.phase='library';state.route={kind:'local_music',title:'Music'};return loadRoute();}
  return openPublicBrowse(tab);
 }
 if(tab==='Movies'||tab==='TV Shows')state.route={kind:'catalog',title:tab,type:tab==='Movies'?'Movie':'Series',start:0,recent:[],favorites:[]};
 else state.route={kind:({Home:'home',Sports:'sports',Music:'music','Live TV':'live'})[tab]||'home'};
 await loadRoute();
}
async function openCollection(title,type,parent,artist,options={}){rememberBrowsePosition();state.back.push({...state.route});state.route={kind:'collection',title,type,parent,artist,start:0,...options};await loadRoute();}
async function openItem(item,recordSelection=true){
 rememberBrowsePosition();
 if(recordSelection&&state.route.kind==='search')recordHomeSearch(state.route.query,item).catch(()=>{});
 if(['Program','LiveTvProgram'].includes(item.Type)){
  if(!uuid(item.ChannelId))throw Error('This programme has no available channel.');
  const channel=await api('Users/'+state.session.user+'/Items/'+id(item.ChannelId));
  if(!uuid(channel?.Id)||!['TvChannel','LiveTvChannel'].includes(channel.Type))throw Error('This channel is no longer available.');
  return openItem({...channel,Type:'TvChannel'},false);
 }
 if(item.Type==='LiveTvChannel')item={...item,Type:'TvChannel'};
 if(item.Type==='TvChannel'&&state.mode!=='mesh'){state.back.push({...state.route});state.route={kind:'detail',item};return;}
 if(isLocalItem(item)){const queue=localItems();return playLocal(item,queue,queue.findIndex(track=>track.Id===item.Id));}
 if(item.Type==='Audio')return play(item,[item],0);
 if(item.Type==='MusicArtist')return openCollection(item.Name,'MusicAlbum,Audio,MusicVideo',null,id(item.Id),{headerItem:item});
 if(['MusicAlbum','Playlist','Series','Season','CollectionFolder','Folder','BoxSet'].includes(item.Type)||item.IsFolder){
  const type=['Series','Season'].includes(item.Type)?'Episode':['MusicAlbum','Playlist'].includes(item.Type)?'Audio':null;
  return openCollection(item.Name,type,id(item.Id),null,{headerItem:item});
 }
 state.back.push({...state.route});state.route={kind:'detail',item};await loadRoute();
}
function artworkSource(item,backdrop=false){
 const tag=value=>typeof value==='string'&&value.length<=256?value:'';
 const own=id(item.Id);
 if(backdrop){
  if(Array.isArray(item.BackdropImageTags)&&item.BackdropImageTags.length)return {item:own,backdrop:true,tag:tag(item.BackdropImageTags[0])};
  if(uuid(item.ParentBackdropItemId)&&Array.isArray(item.ParentBackdropImageTags)&&item.ParentBackdropImageTags.length)return {item:id(item.ParentBackdropItemId),backdrop:true,tag:tag(item.ParentBackdropImageTags[0])};
 }
 if(item.ImageTags?.Primary)return {item:own,backdrop:false,tag:tag(item.ImageTags.Primary)};
 if(uuid(item.AlbumId)&&item.AlbumPrimaryImageTag)return {item:id(item.AlbumId),backdrop:false,tag:tag(item.AlbumPrimaryImageTag)};
 if(uuid(item.ParentPrimaryImageItemId)&&item.ParentPrimaryImageTag)return {item:id(item.ParentPrimaryImageItemId),backdrop:false,tag:tag(item.ParentPrimaryImageTag)};
 // Some older servers omit image tags. Keep their authenticated image lookup.
 return {item:own,backdrop,tag:''};
}
function artworkSources(item,backdrop=false,landscape=false){
 if(item.Type==='Episode')return BluefinBrowse.artwork(item,backdrop||landscape);
 const preferred=artworkSource(item,backdrop),sources=BluefinBrowse.artwork({...item,Id:preferred.item},preferred.backdrop||landscape);
 if(!preferred.tag)return sources;
 const type=preferred.backdrop?'Backdrop':'Primary';
 return [{id:preferred.item,type,tag:preferred.tag},...sources.filter(source=>source.type!==type)];
}
function artKey(item,backdrop=false,landscape=false){
 return artworkSources(item,backdrop,landscape).map(source=>source.id+':'+source.type+(source.tag?':'+source.tag:'')).join('|');
}
function resetArtwork(element){
 const progress=element.querySelector?.('.poster-progress');
 element.replaceChildren(icon(element.dataset.artSymbol||'library'));if(progress)element.append(progress);
}
function applyArtwork(element,url,backdrop=false){
 if(backdrop){
  const classes=element.className.split(/\s+/),overlay=classes.includes('hero')?'linear-gradient(180deg,rgba(6,23,39,0),rgba(6,23,39,.15) 35%,rgba(6,23,39,.94)),':classes.includes('browse-tile')?'linear-gradient(transparent,rgba(6,23,39,.65)),':'';
  element.style.backgroundImage=overlay+'url("'+url+'")';element.style.backgroundSize='cover';element.style.backgroundPosition='center';element.classList.add('has-artwork');return;
 }
 const progress=element.querySelector?.('.poster-progress'),image=node('img');image.alt='';image.src=url;image.loading='eager';image.decoding='async';
 image.onerror=()=>resetArtwork(element);
 element.replaceChildren(image);if(progress)element.append(progress);
}
function bindArtwork(element,item,backdrop=false,landscape=false){
 if(isLocalItem(item)||item?.PeerSource)return;
 if(item.FreeLibrary){const record=state.player?.item===item?state.player.freeItem:freeLibraries?.find(item.FreeSource,item.FreeItem);if(record)freeArtwork(element,record);return;}
 const sources=artworkSources(item,backdrop,landscape);if(!sources.length)return;
 const key=artKey(item,backdrop,landscape);
 element.dataset.artKey=key;element.dataset.artId=sources[0].id;element.dataset.artSources=JSON.stringify(sources);
 element.dataset.artBackdrop=String(sources[0].type==='Backdrop');
 element.dataset.artSymbol=['Audio','MusicAlbum','MusicArtist','Playlist'].includes(item.Type)?'music':'library';
 if(backdrop)element.dataset.backdrop='true';
 const cached=state.images.get(key);if(cached)applyArtwork(element,cached,backdrop);
}
function cover(item,square=false,landscape=false){const d=node('div',undefined,'artwork'+(square?' square':'')+(landscape?' landscape':''));d.append(icon(item.Type==='Audio'||item.Type==='MusicAlbum'?'music':'library'));bindArtwork(d,item,false,landscape);return d;}
async function imageBytes(item,type,session,mode){
 const backdrop=type==='Backdrop';
 if(mode==='mesh')return (await runtime().engine()).webMeshArtwork(session.handle,item,backdrop);
 const url=endpoint('Items/'+item+'/Images/'+type,[['maxWidth',type==='Primary'?400:1000],['quality',80]]);

 const controller=new AbortController(),timer=setTimeout(()=>controller.abort(),8000);imageControllers.add(controller);
 try{const response=await fetch(url,{headers:{Authorization:authorization(session.token)},credentials:'omit',redirect:'error',cache:'no-store',referrerPolicy:'no-referrer',signal:controller.signal});
 if(!response.ok)throw Object.assign(Error('Artwork unavailable'),{status:response.status});
 if(!['image/jpeg','image/png','image/webp'].includes((response.headers.get('Content-Type')||'').split(';')[0].trim()))throw Error('Artwork unavailable');
 const reader=response.body.getReader(),parts=[];let total=0;try{for(;;){const {done,value}=await reader.read();if(done)break;total+=value.length;if(total>2*1024*1024)throw Error('Artwork limit');parts.push(value);}}catch(e){await reader.cancel().catch(()=>{});throw e;}
 const bytes=new Uint8Array(total);let at=0;for(const part of parts){bytes.set(part,at);at+=part.length;}return bytes;
 }finally{clearTimeout(timer);imageControllers.delete(controller);}
}
async function authenticatedBytes(path,query,session,signal,limit,expected,timeout=20000){
 const controller=new AbortController(),cancel=()=>controller.abort(),timer=setTimeout(cancel,timeout);requestControllers.add(controller);signal?.addEventListener('abort',cancel,{once:true});if(signal?.aborted)controller.abort();
 try{
  const response=await fetch(endpoint(path,query),{headers:{Authorization:authorization(session.token)},credentials:'omit',redirect:'error',cache:'no-store',referrerPolicy:'no-referrer',signal:controller.signal});
  if(!response.ok)throw Object.assign(Error('The server returned HTTP '+response.status+'.'),{status:response.status});
  if(!response.body)throw Error('The media response was empty.');
  const reader=response.body.getReader(),parts=expected?null:[],bytes=expected?new Uint8Array(expected):null;let total=0;
  try{for(;;){const {done,value}=await reader.read();if(done)break;if(total+value.length>limit||(expected&&total+value.length>expected))throw Error('The media response exceeded its size limit.');if(bytes)bytes.set(value,total);else parts.push(value);total+=value.length;}}
  catch(error){await reader.cancel().catch(()=>{});throw error;}
  if(expected&&total!==expected)throw Error('The media response was incomplete.');
  if(bytes)return bytes;const result=new Uint8Array(total);let offset=0;for(const part of parts){result.set(part,offset);offset+=part.length;}return result;
 }finally{clearTimeout(timer);requestControllers.delete(controller);signal?.removeEventListener('abort',cancel);}
}
async function sportsLogoBytes(asset,session,mode){
 if(!/^[a-f0-9]{64}$/.test(asset))throw Error('Invalid team artwork.');
 if(mode==='mesh'){const engine=await runtime().engine();if(typeof engine.webMeshSportsLogo!=='function')throw Error('Reload Bluefin to load team logos.');return engine.webMeshSportsLogo(session.handle,asset);}
 return authenticatedBytes('sports/api/v1/logos/'+asset,[],session,undefined,2*1024*1024,undefined,8000);
}
function imageType(bytes){if(bytes.length>2&&bytes[0]===255&&bytes[1]===216&&bytes[2]===255)return 'image/jpeg';
 if(bytes.length>8&&[137,80,78,71,13,10,26,10].every((v,i)=>bytes[i]===v))return 'image/png';
 if(bytes.length>12&&String.fromCharCode(...bytes.slice(0,4))==='RIFF'&&String.fromCharCode(...bytes.slice(8,12))==='WEBP')return 'image/webp';
 throw Error('Unsupported artwork format');}
function visibleArtwork(){
 return Array.from(document.querySelectorAll('[data-art-key]')).filter(element=>{
  if(typeof element.getBoundingClientRect!=='function')return true;
  const rect=element.getBoundingClientRect();return rect.bottom>=-200&&rect.top<=(globalThis.innerHeight||1080)+200&&rect.right>=0&&rect.left<=(globalThis.innerWidth||1920);
 });
}
function releaseArtwork(key){
 const url=state.images.get(key);if(url)URL.revokeObjectURL(url);state.images.delete(key);imageSizes.delete(key);
 for(const target of document.querySelectorAll('[data-art-key]'))if(target.dataset.artKey===key){
  if(target.dataset.backdrop==='true')target.style.backgroundImage='';
  else resetArtwork(target);
 }
}
function pumpArtwork(){if(!state.session)return;const epoch=state.imageEpoch,session=state.session,mode=state.mode;
 const elements=visibleArtwork(),visible=new Set(elements.map(element=>element.dataset.artKey));
 // Release decoded offscreen artwork; its bounded blob may be reused on return.
 for(const target of document.querySelectorAll('[data-art-key]'))if(!visible.has(target.dataset.artKey)){
  if(target.dataset.backdrop==='true')target.style.backgroundImage='';
  else if(target.querySelector?.('img'))resetArtwork(target);
 }
 for(const element of elements){
  const key=element.dataset.artKey;
  if(state.images.has(key)){if(element.dataset.backdrop==='true'||!element.querySelector?.('img'))applyArtwork(element,state.images.get(key),element.dataset.backdrop==='true');continue;}
  if(artworkActive>=(mode==='mesh'?2:4))break;
  if(artworkPending.has(key)||(artworkMissing.get(key)||0)>Date.now())continue;
  artworkMissing.delete(key);
  while(state.images.size+artworkPending.size>=64){
   const evict=Array.from(state.images.keys()).find(candidate=>!visible.has(candidate));if(evict===undefined)break;releaseArtwork(evict);
  }
  if(state.images.size+artworkPending.size>=64)break;
  artworkPending.set(key,epoch);artworkActive++;
  const sources=element.dataset.artSources?JSON.parse(element.dataset.artSources):[{id:element.dataset.artId,
   type:(element.dataset.artBackdrop===undefined?element.dataset.backdrop==='true':element.dataset.artBackdrop==='true')?'Backdrop':'Primary'}];
  (async()=>{
   if(element.dataset.sportsLogo)return sportsLogoBytes(element.dataset.sportsLogo,session,mode);
   let failure;
   for(const source of sources){
    if(mode==='mesh'&&source.type==='Thumb')continue;
    try{return await imageBytes(source.id,source.type,session,mode);}
    catch(error){if(epoch!==state.imageEpoch||session!==state.session)throw error;failure=error;}
   }
   throw failure||Error('Artwork unavailable');
  })().then(bytes=>{
   if(epoch!==state.imageEpoch||session!==state.session)return;
   let used=[...imageSizes.values()].reduce((a,b)=>a+b,0);
   while(used+bytes.byteLength>16*1024*1024){
    const evict=[...state.images.keys()].find(candidate=>!visible.has(candidate));if(evict===undefined)break;
    used-=imageSizes.get(evict)||0;releaseArtwork(evict);
   }
   if(used+bytes.byteLength>16*1024*1024)throw Error('Artwork cache limit');
   const url=URL.createObjectURL(new Blob([bytes],{type:imageType(bytes)}));
   state.images.set(key,url);imageSizes.set(key,bytes.byteLength);artworkRetries.delete(key);
   for(const target of document.querySelectorAll('[data-art-key]'))if(target.dataset.artKey===key)applyArtwork(target,url,target.dataset.backdrop==='true');
  }).catch(error=>{if(epoch===state.imageEpoch&&session===state.session){
   if(artworkMissing.size>=256){const oldest=artworkMissing.keys().next().value;artworkMissing.delete(oldest);artworkRetries.delete(oldest);}
   const attempts=(artworkRetries.get(key)||0)+1;artworkRetries.set(key,error.status===404?3:attempts);
   artworkMissing.set(key,Date.now()+(error.status===404||attempts>=3?300000:5000*attempts));
  }})
   .finally(()=>{artworkActive--;if(artworkPending.get(key)===epoch)artworkPending.delete(key);pumpArtwork();});
 }
 clearTimeout(artworkRetryTimer);
 const retry=elements.map(element=>element.dataset.artKey).filter(key=>(artworkRetries.get(key)||0)<3).map(key=>artworkMissing.get(key)).filter(value=>value>Date.now());
 if(retry.length)artworkRetryTimer=setTimeout(pumpArtwork,Math.max(50,Math.min(...retry)-Date.now()+20));
}
addEventListener('scroll',()=>{clearTimeout(artworkScrollTimer);artworkScrollTimer=setTimeout(pumpArtwork,60);},{passive:true,capture:true});
addEventListener('resize',pumpArtwork,{passive:true});
addEventListener('online',()=>{artworkMissing.clear();artworkRetries.clear();pumpArtwork();});

function poster(item,shape='poster',open=()=>openItem(item)){
 if(typeof shape==='function'){open=shape;shape='poster';}
 const square=['Audio','MusicAlbum','MusicArtist','Playlist'].includes(item.Type),wide=!square&&shape==='landscape';
 const b=button('',()=>perform(open),'poster'+(square?' album':'')+(wide?' landscape':'')+(item.Type==='MusicArtist'?' artist':''));
 const art=node('div',undefined,'artwork'+(square?' square':wide?' landscape':''));
 art.append(icon(square?'music':item.Type==='Series'?'shows':'movies'));bindArtwork(art,item,false,wide);
 const copy=node('span',undefined,'poster-copy');copy.append(node('strong',mediaTitle(item)));
 const detail=subtitle(item);
 if(detail)copy.append(node('small',detail));
 const duration=Number(item.RunTimeTicks),position=Number(item.UserData?.PlaybackPositionTicks);
 const progress=duration>0&&position>0?Math.min(100,Math.max(0,100*position/duration)):0;
 if(progress>0){const track=node('span',undefined,'poster-progress'),fill=node('span');fill.style.width=progress+'%';track.append(fill);track.setAttribute('role','progressbar');track.setAttribute('aria-label','Watched');track.setAttribute('aria-valuemin','0');track.setAttribute('aria-valuemax','100');track.setAttribute('aria-valuenow',String(Math.round(progress)));art.append(track);}
 b.setAttribute('aria-label',[mediaTitle(item),detail,progress>0?Math.round(progress)+' percent watched':''].filter(Boolean).join(', '));
 b.dataset.focusKey='poster|'+id(item.Id);b.append(art,copy);return b;
}
function shelf(title,entries,shape='landscape'){
 if(!entries.length)return document.createDocumentFragment();
 const s=node('section',undefined,'shelf'),heading=node('div',undefined,'section-heading');heading.append(node('h2',title));s.append(heading);
 const track=node('div',undefined,'shelf-track');track.setAttribute('aria-label',title);
 for(const item of entries.slice(0,18)){const card=poster(item,shape);card.dataset.focusKey='shelf|'+encodeURIComponent(title)+'|'+id(item.Id);track.append(card);}s.append(track);return s;
}
function row(item,select=()=>openItem(item),detail=subtitle(item)){
 const audio=item.Type==='Audio',b=button('',()=>perform(select),'list-row'+(audio?' song':''));
 b.dataset.focusKey='row|'+item.Id;if(audio)b.append(cover(item,true));else b.append(icon(item.CollectionType==='music'?'music':'library'));
 const text=node('span',undefined,'grow');text.append(node('strong',mediaTitle(item)));if(detail)text.append(node('small',detail));b.append(text);
 if(audio&&item.RunTimeTicks>0)b.append(node('small',time(item.RunTimeTicks/10000000),'track-duration'));else b.append(icon('chevron'));return b;
}
async function loadLiveGuide(route,get,current,signal,user){
 route.guideStart??=Math.floor(Date.now()/1800000)*1800000;route.guideHours??=3;
 const beginning=route.guideStart,end=beginning+route.guideHours*3600000;
 route.window=BluefinBrowse.createWindow(async(start,size)=>{
  const value=await get('LiveTv/Channels',[['UserId',user],['StartIndex',start],['Limit',size],['Fields','CurrentProgram']]);current();
  const channels=items(value);if(!channels.length)return value;
  const programs=[],ids=channels.map(channel=>id(channel.Id)).join(',');
  let offset=0,total=1;
  while(offset<total&&offset<2048){
   const result=await get('LiveTv/Programs',[['UserId',user],['ChannelIds',ids],['MinEndDate',new Date(beginning).toISOString()],['MaxStartDate',new Date(end).toISOString()],['StartIndex',offset],['Limit',200]]);
   current();const batch=items(result);programs.push(...batch);offset+=(result.Items||[]).length;
   total=Number(result.TotalRecordCount)||offset;if(!batch.length)break;
  }
  return {...value,Items:channels.map(channel=>({...channel,_guide:programs.filter(program=>uuid(program.ChannelId)&&id(program.ChannelId)===id(channel.Id)).sort((a,b)=>Date.parse(a.StartDate)-Date.parse(b.StartDate))}))};
 },{size:24,maxPages:3,current:()=>state.route===route&&!signal.aborted,changed:window=>{state.rows=window.items();scheduleVirtualViews();}});
 await route.window.request(0);current();state.rows=route.window.items();
}
function liveGuideView(main,route){
 const controls=node('div',undefined,'guide-controls'),start=route.guideStart||Date.now(),end=start+(route.guideHours||3)*3600000;
 const reload=async value=>{route.guideStart=value;await loadRoute();};
 controls.append(action('Earlier',()=>reload(start-3*3600000),'plain','back'),action('Now',()=>reload(Math.floor(Date.now()/1800000)*1800000)),
  action('Later',()=>reload(start+3*3600000),'plain','chevron'));
 const day=node('input');day.type='date';day.setAttribute('aria-label','Guide date');
 const date=new Date(start);day.value=[date.getFullYear(),String(date.getMonth()+1).padStart(2,'0'),String(date.getDate()).padStart(2,'0')].join('-');
 day.onchange=()=>{if(/^\d{4}-\d{2}-\d{2}$/.test(day.value))perform(()=>reload(new Date(day.value+'T00:00:00').valueOf()));};
 controls.append(day);main.append(controls,node('p',new Date(start).toLocaleDateString(undefined,{weekday:'long',month:'long',day:'numeric'}),'secondary'));
 if(!route.window)return;
 const channelWidth=132,scale=4,timeline=(end-start)/60000*scale,width=channelWidth+timeline;
 const header=node('div',undefined,'guide-time-header');header.style.width=width+'px';
 const channelLabel=node('strong','Channel','guide-channel-heading');channelLabel.style.width=channelWidth+'px';header.append(channelLabel);
 const past=node('div',undefined,'guide-header-elapsed');past.style.left=channelWidth+'px';past.setAttribute('aria-hidden','true');header.append(past);
 for(let minute=0;minute<(end-start)/60000;minute+=30){
  const label=node('span',new Date(start+minute*60000).toLocaleTimeString(undefined,{hour:'numeric',minute:'2-digit'}));label.style.left=(channelWidth+minute*scale)+'px';label.style.width=30*scale+'px';header.append(label);
 }
 const current=node('div',undefined,'guide-current-time'),nowLabel=node('span',undefined,'guide-now-label');
 current.append(nowLabel);header.append(current);
 const makeRow=channel=>{
  const line=node('div',undefined,'guide-channel-row');line.style.width=width+'px';
  const tune=button('',()=>perform(()=>openItem({...channel,Type:'TvChannel'})),'guide-channel');
  tune.style.width=channelWidth+'px';tune.dataset.focusKey='guide-channel|'+id(channel.Id);
  tune.append(cover(channel,true),node('span',[channel.ChannelNumber,channel.Name].filter(Boolean).join(' · ')));line.append(tune);
  const track=node('div',undefined,'guide-program-track');track.style.left=channelWidth+'px';track.style.width=timeline+'px';
  let visible=0;
  for(const item of channel._guide||[]){
   const from=Math.max(start,Date.parse(item.StartDate)),to=Math.min(end,Date.parse(item.EndDate));if(!Number.isFinite(from)||!Number.isFinite(to)||to<=from)continue;
   const cell=button('',()=>perform(()=>selectGuideResult(item)),'guide-program');
   cell.style.left=((from-start)/60000*scale)+'px';cell.style.width=Math.max(1,(to-from)/60000*scale)+'px';
   cell.dataset.guideStart=String(from);cell.dataset.guideEnd=String(to);
   cell.dataset.focusKey='guide-program|'+id(item.Id);cell.append(node('strong',mediaTitle(item)));if(subtitle(item))cell.append(node('small',subtitle(item)));
   cell.setAttribute('aria-label',[mediaTitle(item),subtitle(item),new Date(item.StartDate).toLocaleTimeString(undefined,{hour:'numeric',minute:'2-digit'}),channel.Name].filter(Boolean).join(', '));
   track.append(cell);visible++;
  }
  if(!visible)track.append(node('span','No guide information','guide-unavailable'));
  line.append(track);return line;
 };
 const grid=virtualList(route.window,{row:makeRow,kind:'guide',local:true,wide:width,label:'Channel and program guide',header});
 let disposed=false,timer=null;
 const clock={dispose(){disposed=true;clearInterval(timer);},update(){
  if(disposed||pageRetired||grid.isConnected===false||document.visibilityState==='hidden')return;
  const now=Date.now(),within=now>=start&&now<end;
  const elapsed=Math.max(0,Math.min(end-start,now-start))/60000*scale;
  grid.style.setProperty('--guide-now-offset',elapsed+'px');
  current.hidden=!within;current.style.left=(channelWidth+elapsed)+'px';current.classList.toggle('at-end',timeline-elapsed<120);
  nowLabel.textContent='Now '+new Date(now).toLocaleTimeString(undefined,{hour:'numeric',minute:'2-digit'});
  for(const cell of grid.querySelectorAll?.('[data-guide-start]')||[]){
   const from=Number(cell.dataset.guideStart),to=Number(cell.dataset.guideEnd);
   const fraction=Math.max(0,Math.min(1,(now-from)/(to-from))),onNow=now>=from&&now<to;
   cell.style.setProperty('--guide-elapsed-percent',(fraction*100)+'%');
   cell.classList.toggle('on-now',onNow);cell.setAttribute('aria-current',onNow?'time':'false');
  }
 }};
 main.append(grid);virtualViews.add(clock);clock.update();timer=setInterval(()=>clock.update(),30000);
}
function programmeTime(item){
 const date=new Date(item.StartDate||'');
 return Number.isFinite(date.valueOf())?date.toLocaleString():'';
}
function selectGuideResult(item){
 rememberBrowsePosition();
 if(!['Program','LiveTvProgram'].includes(item.Type))return openItem(item);
 recordHomeSearch(state.route.query,item).catch(()=>{});
 routeController?.abort();
 state.back.push({...state.route});
 state.route={kind:'programme',title:item.Name,item};
}
function programmeView(main,item){
 main.append(node('p',[programmeTime(item),item.ChannelName].filter(Boolean).join(' · '),'secondary'));
 if(item.Overview)main.append(node('p',item.Overview));
 const now=Date.now(),start=Date.parse(item.StartDate),end=Date.parse(item.EndDate);
 if(state.mode==='mesh'&&uuid(item.ChannelId)&&start<=now&&now<end){
  main.append(action('Watch live channel',async()=>{
   if(Date.now()>=end)throw Error('This programme has ended.');
   const channel=await api('Users/'+state.session.user+'/Items/'+id(item.ChannelId));
   if(!uuid(channel?.Id)||id(channel.Id)!==id(item.ChannelId)||!['TvChannel','LiveTvChannel'].includes(channel.Type))throw Error('This channel is no longer available.');
   return play({...channel,Type:'TvChannel'});
  },'primary','play'));
 }
}
function empty(title,message){const d=node('section',undefined,'empty-state');d.append(icon('library'),node('h2',title),node('p',message,'secondary'));return d;}
function toolbar(title,back=false){
 const d=node('header',undefined,'toolbar page-header');
 if(back)d.append(action('Back',async()=>{state.route=state.back.pop()||{kind:'home'};await loadRoute();},'plain back-button','back'));
 else d.append(node('h1',title));
 const utilities=node('div',undefined,'utility-actions');
 const search=button('',()=>openSearch(),'round-control','search');search.setAttribute('aria-label','Search all media');
 utilities.append(search);
 if(state.session){const collections=action('',()=>navigate('Collections'),'round-control','library');collections.setAttribute('aria-label','Collections');utilities.append(collections);if(state.route.kind==='home')utilities.append(connectButton());}
 else utilities.append(connectButton());
 if(freeLibraries){const sources=freeAction('',openFreeSources,'round-control','library');sources.setAttribute('aria-label','Libraries & sources');utilities.append(sources);}
 if(state.session||state.local){const account=button('',()=>{state.sheet='account';render();},'round-control account-control','account');account.setAttribute('aria-label','Account and settings');utilities.append(account);}
 d.append(utilities);return d;
}
function installationLink(){
 if(!canReloadBeforeMeshBegin())return node('p','A connection may already have started in this tab. Resume it here before switching apps or installing Bluefin.','secondary');
 const link=node('a','Install Bluefin','capability-link');
 link.href=new URL('./install.html',document.baseURI).href;
 link.target='_blank';
 link.rel='noopener noreferrer';
 return link;
}
function sourceFooter(){const p=node('p',undefined,'source-links');for(const [label,file]of[['Source code','SOURCE.txt'],['License','LICENSE']]){const link=node('a',label);link.href=new URL('./'+file,document.baseURI).href;link.target='_blank';link.rel='noopener noreferrer';p.append(link);}return p;}
// Public navigation does not establish an account or request private library data.
const publicCategories=[
 {title:'Movies',scope:'movies',symbol:'movies',summary:'Find films, credits and official places to watch.',ideas:['Arrival','Spirited Away','Dune']},
 {title:'TV Shows',scope:'tvShows',symbol:'shows',summary:'Explore series, cast and episode information.',ideas:['Blue Planet','Severance','Doctor Who']},
 {title:'Music',scope:'music',symbol:'music',summary:'Discover artists, albums and recordings.',ideas:['Miles Davis','Björk','Stevie Wonder']},
 {title:'Sports',scope:'sports',symbol:'sports',summary:'Find information about sporting events and competitions.',ideas:['Olympic Games','World Cup','Wimbledon']}
];
function openBluefinConnect(){
 state.sheet='devices';state.error='';deviceLinks?.open();render();
}
function connectButton(){
 const connect=action('Connect',openBluefinConnect,'primary connect-button','qr');
 connect.setAttribute('aria-label','Connect');return connect;
}
function publicHeader(title,back){
 const header=node('header',undefined,'toolbar page-header public-header'),heading=node('div',undefined,'public-heading');
 if(back)heading.append(action('Back',back,'plain back-button','back'));
 const connection=state.session?action('Connections',openBluefinConnect,'','qr'):connectButton();
 heading.append(node('h1',title));
 const controls=node('div',undefined,'utility-actions');
 if(freeLibraries&&state.route.kind!=='free_sources')controls.append(freeAction('Libraries & sources',openFreeSources,'plain','library'));
 controls.append(connection);
 if(['public_home','public_category'].includes(state.route.kind)){
  const search=button('',openSearch,'round-control public-compact-search','search');search.setAttribute('aria-label','Search all media');
  controls.append(search);
 }
 header.append(heading,controls);return header;
}
let freeTVPreference,publicLiveAttempt=0;
const publicDirectory=window.BluefinFreeLibraries?.createDirectory({
 baseURI:document.baseURI,enabled:()=>freeTVEnabled(),
 context:()=>({epoch:state.epoch,session:state.session,retired:pageRetired}),
 changed:()=>{
  if(pageRetired)return;
  if(state.player?.mode==='publicLive'&&state.player.directoryRevision!==undefined&&
   state.player.directoryRevision!==publicDirectory.snapshot().revision)stopPlayback().catch(()=>{});
  state.route?.directoryWindow?.stop();if(state.route)state.route.directoryWindow=null;
  render();
 }
});
function freeTVEnabled(){
 if(freeTVPreference===undefined){try{freeTVPreference=localStorage.getItem('bluefin.freeTV.enabled')!=='false';}catch(_){freeTVPreference=true;}}
 return freeTVPreference;
}
async function setFreeTVEnabled(value){
 freeTVPreference=value===true;publicDirectory?.cancel();try{localStorage.setItem('bluefin.freeTV.enabled',String(freeTVPreference));}catch(_){}
 if(!freeTVPreference&&state.player?.mode==='publicLive')await stopPlayback();
 if(state.route.kind==='live')await loadRoute();else if(state.tab==='Live TV')await openPublicBrowse('Live TV');
}
function publicLiveRecord(value){
 const slug={'public-live-ebs':'ebs','public-live-ebsplus':'ebsplus'}[value?.id];
 const text=(key,limit)=>{const field=value?.[key];if(typeof field!=='string'||!field.trim()||field.length>limit||/[\x00-\x1f\x7f]/.test(field))throw Error('Invalid free TV metadata.');return field;};
 if(!slug||value.streamUrl!=='https://streams.prd.commavservices.eu/live/'+slug+'/index.m3u8')throw Error('This free TV channel is unavailable.');
 const reference=key=>{const raw=text(key,2048),url=new URL(raw);if(url.protocol!=='https:'||url.hostname!=='audiovisual.ec.europa.eu'||url.port&&url.port!=='443'||url.username||url.password||url.search||url.hash)throw Error('Invalid free TV source.');return raw;};
 return Object.freeze({id:value.id,name:text('name',128),description:text('description',2048),streamUrl:value.streamUrl,
  artworkUrl:value.artworkUrl&&window.BluefinFreeLibraries?.publicURL(value.artworkUrl)?value.artworkUrl:null,sourceUrl:reference('sourceUrl'),licenseUrl:reference('licenseUrl'),credit:text('credit',2048)});
}
async function readPublicLiveCatalog(signal){
 const engine=runtime()?.ready?.();
 const value=typeof engine?.webPublicLiveChannels==='function'?JSON.parse(engine.webPublicLiveChannels()):
  await publicCatalogJson(new URL('./assets/public-live.json',document.baseURI).href,signal,32768);
 if(!Array.isArray(value)||!value.length||value.length>32)throw Error('The free TV catalog is unavailable.');
 const rows=value.map(publicLiveRecord);if(new Set(rows.map(row=>row.id)).size!==rows.length)throw Error('Duplicate free TV channel.');return rows;
}
async function loadPublicLive(route,signal,current){
 route.publicLive=[];route.publicLiveError='';route.publicLiveLoading=freeTVEnabled();
 if(!freeTVEnabled())return;
 try{const rows=await readPublicLiveCatalog(signal);current();route.publicLive=rows;}
 catch(error){current();route.publicLiveError='Free channels could not load. Try again.';}
 finally{if(!signal.aborted){route.publicLiveLoading=false;render();}}
 if(publicDirectory?.snapshot().enabled){try{await loadPublicDirectory(route,signal,current);}catch(error){current();route.directoryError=error.message||'The public directory is unavailable.';render();}}
}
async function loadPublicDirectory(route,signal,current){
 if(!publicDirectory||!publicDirectory.snapshot().enabled||!freeTVEnabled())return;
 const scope=publicDirectory.snapshot().revision;
 if(route.directoryWindow&&route.directoryRevision===scope)return;
 route.directoryWindow?.stop();route.directoryRevision=scope;route.directoryError='';
 const starts=new Map([[0,null]]),counts=new Map();let expectedTotal=null;
 const active=()=>!signal.aborted&&!pageRetired&&state.route===route&&freeTVEnabled()&&
  publicDirectory.snapshot().enabled&&publicDirectory.snapshot().revision===scope;
 route.directoryWindow=window.BluefinBrowse.createWindow(async start=>{
  current();if(!active()||!starts.has(start))throw aborted();
  const page=await publicDirectory.browse({query:route.directoryQuery||'',cursor:starts.get(start),signal});current();if(!active())throw aborted();
  const count=counts.get(start),end=start+page.items.length;
  if(count!==undefined&&count!==page.items.length||expectedTotal!==null&&expectedTotal!==page.total)throw Error('The channel directory changed. Refresh channels.');
  if(count===undefined){
   counts.set(start,page.items.length);expectedTotal=page.total;
   if(page.nextCursor){if(!page.items.length||starts.size>=2048||[...starts.values()].includes(page.nextCursor))throw Error('The channel directory repeated a page.');starts.set(end,page.nextCursor);}
  }
  route.directoryNotice=page.notice;
  return {Items:page.items,TotalRecordCount:page.total};
 },{size:40,maxPages:4,current:active,
  pageStart:index=>[...starts.keys()].filter(start=>start<=index).sort((a,b)=>b-a)[0]||0,
  changed:()=>scheduleVirtualViews()});
 await route.directoryWindow.request(0);if(active())render();
}
function publicDirectoryCard(channel){
 const card=node('section',undefined,'public-guide-row'),station=node('div',undefined,'public-guide-station');
 const words=channel.name.trim().split(/\s+/);
 const mark=node('span',(words.length===1?channel.name.slice(0,3):words.slice(0,3).map(word=>word[0]).join('')).toUpperCase(),'public-guide-mark');
 mark.setAttribute('aria-hidden','true');
 if(channel.artworkUrl){
  const img=node('img');img.alt='';img.loading='lazy';img.referrerPolicy='no-referrer';img.onload=()=>mark.classList.add('has-image');
  img.onerror=()=>{img.remove();mark.classList.remove('has-image');};img.src=channel.artworkUrl;mark.append(img);
 }
 station.append(mark,node('h3',channel.name),node('p',channel.description,'secondary'),action('Watch '+channel.name,()=>playPublicLive(channel.id),'primary','play'));
 const listings=node('div','Programme listings unavailable','public-guide-listings');listings.dataset.publicGuide=channel.id;
 const sources=node('details',undefined,'public-guide-source');sources.append(node('summary','Channel source'),node('small',channel.credit,'secondary'),freeLink('Broadcaster',channel.sourceUrl),freeLink('License and use terms',channel.licenseUrl));
 card.append(station,listings,sources);return card;
}
function watchPublicGuide(section,route){
 if(!publicDirectory?.guide)return;
 const cache=route.guideProgramCache??=new Map();let pending=false,visible=true,request=null;
 const clock={dispose(){visible=false;clearInterval(timer);request?.abort();},update(){
  if(!visible||!freeTVEnabled()||pageRetired||section.isConnected===false||document.visibilityState==='hidden')return;
  const now=Date.now(),needs=new Set();
  for(const cell of section.querySelectorAll?.('[data-public-guide]')||[]){
   const id=cell.dataset.publicGuide,row=cache.get(id);
   if(!row||row.refresh<=now)needs.add(id);
   const pair=window.BluefinFreeLibraries.nowNext(row?.programs,now),stamp=JSON.stringify([pair.now,pair.next]);
   if(stamp===cell.dataset.publicGuideStamp)continue;
   cell.dataset.publicGuideStamp=stamp;cell.replaceChildren();
   for(const [label,p] of [['Now',pair.now],['Next',pair.next]]){
    const slot=node('div',undefined,'public-guide-slot');slot.append(node('small',label+(p?' · '+window.BluefinFreeLibraries.guideTime(p.start):''),'secondary'),node('strong',p?.title||'No listing'));
    if(p?.description)slot.append(node('span',p.description,'secondary'));cell.append(slot);
   }
  }
  if(!needs.size||pending)return;
  const ids=[...needs].slice(0,40);pending=true;request=new AbortController();
  const timeout=setTimeout(()=>request?.abort(),35000);
  publicDirectory.guide(ids,request.signal).then(rows=>{
   if(visible)for(const id of ids)cache.set(id,{programs:rows[id]||[],refresh:Date.now()+300000});
  }).catch(()=>{
   if(visible)for(const id of ids)cache.set(id,{programs:cache.get(id)?.programs||[],refresh:Date.now()+120000});
  }).finally(()=>{
   clearTimeout(timeout);pending=false;request=null;
   while(cache.size>256)cache.delete(cache.keys().next().value);
   if(visible)scheduleVirtualViews();
  });
 }};
 const timer=setInterval(()=>clock.update(),30000);virtualViews.add(clock);scheduleVirtualViews();
}
function publicLiveView(main,route){
 const section=node('section',undefined,'public-section public-live-channels');section.append(node('h2','Free TV'),
  node('p','Watch public channels without connecting a library. Programmes and audio languages follow the broadcaster’s schedule.','secondary'));
 section.append(action(freeTVEnabled()?'Hide free channels':'Show free channels',()=>setFreeTVEnabled(!freeTVEnabled())));
 if(route.publicLiveLoading)section.append(node('p','Loading free channels…','loading'));
 for(const channel of route.publicLive||[])if(freeTVEnabled())section.append(publicDirectoryCard(channel));
 if(route.publicLiveError)section.append(node('p',route.publicLiveError,'secondary'),action('Try free channels again',()=>state.session?loadRoute():openPublicBrowse('Live TV')));
 if(publicDirectory){
  const preferences=publicDirectory.snapshot(),directory=node('section',undefined,'public-section public-channel-directory');directory.append(node('h2','Public channel directory'));
  directory.append(freeSwitch('Show public channel directory',preferences.enabled,value=>{publicDirectory.setEnabled(value);if(value)state.session?loadRoute():openPublicBrowse('Live TV');},'live-public-directory'));
  if(preferences.enabled&&freeTVEnabled()){
   const form=node('form',undefined,'search-form'),query=node('input');query.type='search';query.value=route.directoryQuery||'';query.placeholder='Search channels and categories';query.maxLength=256;query.setAttribute('aria-label','Search public channels');
   const submit=node('button','Search','primary');submit.type='submit';form.append(query,submit);
   form.onsubmit=event=>{event.preventDefault();route.directoryQuery=query.value.trim();route.directoryWindow?.stop();route.directoryWindow=null;freeTask(()=>loadRoute());};directory.append(form);
   directory.append(node('p',route.directoryNotice||'Links from IPTV.org. Broadcast rights remain with each broadcaster; availability and regional restrictions apply.','secondary'));
   if(route.directoryWindow)directory.append(virtualList(route.directoryWindow,{row:publicDirectoryCard,kind:'channels',label:'Public channels'}));
   if(route.directoryError||route.directoryWindow?.errors.size)directory.append(node('p',route.directoryError||'These channels could not load. The directory may have changed.','secondary'),
    action('Refresh channels',()=>{route.directoryWindow?.stop();route.directoryWindow=null;route.directoryError='';return loadRoute();}));
  }
  if(preferences.notice)directory.append(node('p',preferences.notice,'notice'));section.append(directory);
 }
 main.append(section);watchPublicGuide(section,route);
}
function publicLiveTarget(raw){
 const url=new URL(raw);if(url.protocol!=='https:'||url.hostname!=='streams.prd.commavservices.eu'||url.port&&url.port!=='443'||url.username||url.password||url.hash||url.search)throw Error('The free TV stream left its broadcaster.');return url.href;
}
async function attachPublicAdaptive(output,selection,current,fixed=false){
 const Hls=await hlsSupport(!fixed);current();
 const target=raw=>fixed?publicLiveTarget(raw):window.BluefinFreeLibraries.publicStreamTarget(raw,selection);
 if(Hls){
  const Loader=window.BluefinFreeLibraries.publicHlsLoader(Hls.DefaultConfig?.loader,{current,target});
  const hls=new Hls({loader:Loader,enableWorker:false,progressive:false,maxBufferLength:20,maxMaxBufferLength:40,backBufferLength:10,maxBufferSize:32*1024*1024,
   manifestLoadingTimeOut:10000,fragLoadingTimeOut:10000,manifestLoadingMaxRetry:1,fragLoadingMaxRetry:1});
  output.hls=hls;hls.on(Hls.Events.ERROR,(_event,data)=>{if(data.fatal&&state.player===output){stopPlayback(false).catch(()=>{});state.error='The public stream could not play. Retry or open the original broadcaster.';render();}});
  hls.loadSource(target(selection));hls.attachMedia(media);
 }else if(fixed){media.src=target(selection);media.load();}
 else throw Error('This browser needs its adaptive media support to play this public stream. Open the original broadcaster.');
}
async function playPublicLive(channelId){
 const directory=/^public-live-iptv-[a-f0-9]{24}$/.test(channelId||'');
 if(typeof channelId!=='string'||!directory&&!['public-live-ebs','public-live-ebsplus'].includes(channelId))throw Error('Choose a released free TV channel.');
 const epoch=state.epoch,session=state.session,attempt=++publicLiveAttempt,directoryRevision=directory?publicDirectory?.snapshot().revision:undefined;let generation=playbackGeneration;
 const current=()=>{assertLive(epoch,session);if(attempt!==publicLiveAttempt||generation!==playbackGeneration||!freeTVEnabled()||
  directory&&(!publicDirectory?.snapshot().enabled||publicDirectory.snapshot().revision!==directoryRevision))throw aborted();};
 const controller=new AbortController();requestControllers.add(controller);let admitted;
 try{
  current();let channel;
  if(directory)channel=await publicDirectory.plan(channelId,controller.signal);
  else {const channels=await readPublicLiveCatalog(controller.signal);channel=channels.find(row=>row.id===channelId);}
  current();if(!channel)throw Error('This free TV channel is unavailable.');
  if(watchRoom){await leaveWatchRoom();generation=playbackGeneration;current();}
  await beginExternalPlayback('bluefin');current();
  const stopping=stopPlayback();generation=playbackGeneration;await stopping;current();
  const item={Id:channel.id,Name:channel.name,Type:'TvChannel',Overview:channel.description};
  state.queue=[];state.unshuffledQueue=[];state.queueIndex=0;
  const output={mode:'publicLive',item,channel,directoryRevision,offset:0,generation,domOwner:Object.freeze({generation,kind:'publicLive'})};
  admitted=output;state.player=output;media.__bluefinOutputOwner=output.domOwner;media.crossOrigin='anonymous';
  await attachPublicAdaptive(output,channel.streamUrl,current,!directory);
  current();state.expanded=false;document.body.classList.remove('audio-playing');document.body.classList.add('video-playing','with-player');
  media.play().catch(()=>{if(state.player===output&&!pageRetired)document.getElementById('media-status').textContent='Press Play to begin.';});render();
 }catch(error){if(admitted&&state.player===admitted)await stopPlayback(false).catch(()=>{});throw error;}
 finally{requestControllers.delete(controller);controller.abort();}
}

function openPublicBrowse(tab='Home'){
 assertLive();routeController?.abort();clearTimeout(sportsRefreshTimer);
 state.phase='browse';state.tab=categories.some(([title])=>title===tab)?tab:'Home';
 state.route=state.tab==='Home'?{kind:'public_home'}:state.tab==='Sports'?{kind:'sports',title:'Sports'}:{kind:'public_category',title:state.tab};
 state.back=[];state.rows=[];state.shelves=[];state.featured=null;state.search=null;state.query='';state.error='';state.notice='';
 render();
 if(state.tab==='Sports'||state.tab==='Live TV')return loadRoute();
}
async function searchPublicCatalog(query='',scope='all'){
 assertLive();
 if(!state.session&&!state.local)state.phase='public-search';
 if(state.route.kind!=='search')state.back.push({...state.route});
 return startSearch(query,{scope},false,true);
}
function publicSearchForm(scope='all'){
 const form=node('form',undefined,'search-form public-search-form'),input=node('input');
 form.setAttribute('role','search');input.type='search';input.id='bluefin-public-search';input.maxLength=160;
 input.placeholder=scope==='music'?'Artists, albums or songs':scope==='movies'?'Movie title':scope==='tvShows'?'TV show title':scope==='sports'?'Sporting event or competition':'Movies, shows, music and more';
 input.setAttribute('aria-label','Search public catalogs');
 const submit=node('button','Search','primary');submit.type='submit';
 form.append(icon('search'),input,submit);
 form.onsubmit=event=>{event.preventDefault();searchPublicCatalog(input.value,scope);};
 return form;
}
function searchLanding(main,form){
 main.classList.add('search-landing');
 const hero=node('section',undefined,'search-landing-hero'),copy=node('div',undefined,'search-landing-copy'),mark=icon('waves');
 mark.setAttribute('class','search-landing-mark');mark.setAttribute('aria-hidden','true');
 copy.append(node('p','Welcome to Bluefin','public-eyebrow'),node('h2','Find something worth watching. Or listening to.'),
  node('p','Explore public catalogs, find official services and bring your own library into Bluefin.','secondary'),form);
 hero.append(copy,mark);main.append(hero);
 const section=node('section',undefined,'public-section');section.append(node('h2','Explore'));
 const grid=node('div',undefined,'public-category-grid');
 for(const entry of publicCategories){
  const tile=action('',()=>openPublicBrowse(entry.title),'public-category-card',entry.symbol);tile.setAttribute('aria-label',entry.title);
  const description=node('span',undefined,'grow');description.append(node('strong',entry.title),node('small',entry.summary));tile.append(description,icon('chevron'));grid.append(tile);
 }
 section.append(grid);main.append(section);
}
function publicSearchIdeas(main,category){
 const section=node('section',undefined,'public-section search-ideas');
 section.append(node('h2','Search ideas'),node('p','Starting points for a public catalog search.','secondary'));
 const ideas=node('div',undefined,'search-idea-list');
 for(const entry of category?[category]:publicCategories.slice(0,3)){
  for(const query of category?entry.ideas:entry.ideas.slice(0,2)){
   const choice=button(query,()=>searchPublicCatalog(query,entry.scope),'search-idea','search');
   choice.setAttribute('aria-label','Search '+entry.title+' for '+query);ideas.append(choice);
  }
 }
 section.append(ideas);main.append(section);
}
function gettingStarted(main){
 const section=node('section',undefined,'public-section getting-started');
 section.append(node('h2','Make Bluefin yours'));
 const grid=node('div',undefined,'getting-started-grid');
 const connection=node('article',undefined,'getting-started-card');
 connection.append(icon('qr'),node('h3','Connect your library'),node('p','Use a Bluefin QR image or connection code to bring in your movies, shows, music and channels.','secondary'),
  connectButton(),action('Connect with Bluefin',()=>{state.sheet='invite';state.error='';render();},'plain'));
 const music=node('article',undefined,'getting-started-card');
 music.append(icon('music'),node('h3','Listen on this device'),node('p','Open your own audio files now. They stay in this tab and are never uploaded.','secondary'),
  action('Open local music',openLocalMusic,'','music'));
 const install=node('article',undefined,'getting-started-card');
 install.append(icon('download'),node('h3','Take Bluefin with you'),node('p','Find the Bluefin app for your device and continue with its native controls.','secondary'),installationLink());
 if(!state.session)grid.append(connection);
 grid.append(music,install);section.append(grid);main.append(section);
}
function publicMusicSources(main){
 const section=node('section',undefined,'public-section');
 section.append(node('h2','Your music'));
 const grid=node('div',undefined,'getting-started-grid music-source-grid');
 const device=node('article',undefined,'getting-started-card');
 device.append(icon('download'),node('h3','On this device'),node('p','Play audio files you choose. No account is required.','secondary'),action('Open local music',openLocalMusic,'','music'));
 const apple=node('article',undefined,'getting-started-card');
 apple.append(icon('music'),node('h3','Apple Music'),node('p','Browse your Apple Music library and play with an active subscription. On the web, first connect to a Bluefin server with Apple Music enabled.','secondary'),
  action('Open Apple Music',openAppleMusicPage,'','music'));
 grid.append(device,apple);section.append(grid);main.append(section);
}
function publicFeaturedTitles(main){
 const movies=[
  [603,'The Matrix',1999,'tt0133093','dXNAPwY7VrqMAo51EKhhCJfaGb5.jpg'],
  [129,'Spirited Away',2001,'tt0245429','jUo8cNmU400WtZiJss45HNXlQ2e.jpg'],
 ].map(([id,title,year,imdbId,image])=>specialistRecord({id:{kind:'tmdbMovie',value:id},title,year,imdbId,
  artwork:{url:'https://image.tmdb.org/t/p/w342/'+image,credit:'TMDB',sourceUrl:'https://www.themoviedb.org/movie/'+id}}));
 const shows=[
  ['768','Planet Earth','2006','tt0795176','6/15320.jpg'],
  ['526','The Office','2005','tt0386676','481/1204342.jpg'],
 ].map(([id,name,year,imdbId,image])=>({id,kind:'series',category:'tvShows',name,year,imdbId,source:'TVmaze',
  art:'https://static.tvmaze.com/uploads/images/medium_portrait/'+image}));
 for(const [heading,titles] of [['Movies',movies],['TV Shows',shows]]){
  const section=node('section',undefined,'public-section');
  const shelf=node('div',undefined,'catalog-grid public-home-posters');
  for(const title of titles){
   const open=button('',()=>openPublicTitle(title),'public-title-open');
   open.dataset.focusKey='home-title|'+title.kind+'|'+title.id;
   open.append(publicArt(title),node('strong',title.name),node('small',title.year));
   shelf.append(open);
  }
  section.append(node('h2',heading),shelf);main.append(section);
 }
}
function publicBrowseView(){
 const main=node('main',undefined,'app-main public-browse');main.id='content';
 const home=state.route.kind!=='public_category',category=publicCategories.find(entry=>entry.title===state.route.title);
 main.dataset.page=home?'public_home':'public_category';main.append(publicHeader(home?'Home':state.route.title||'Explore'));
 if(home){
  appendFreeShelves(main);
  publicFeaturedTitles(main);
  publicSearchIdeas(main);gettingStarted(main);
  if(state.route.libraryUnavailable){
   const recovery=node('section',undefined,'public-section');
   recovery.append(node('p','Your library is unavailable.','secondary'),action('Retry library',loadRoute));
   main.append(recovery);
  }
 }else if(category){
  const introduction=node('section',undefined,'public-category-intro');
  introduction.append(node('p',category.summary,'public-introduction'),publicSearchForm(category.scope));
  if(category.scope==='sports')introduction.append(node('p','Public search provides information. Connect a library for its sports coverage and channel guide.','secondary'));
  else introduction.append(node('p','Catalog information is available without an account. Playback depends on the service, your subscription and regional availability.','secondary'));
  main.append(introduction);
  if(['music','movies'].includes(category.scope))appendFreeShelves(main,category.scope);
   if(category.scope==='music')publicMusicSources(main);
  publicSearchIdeas(main,category);
  if(category.scope!=='music'){
   const connection=node('section',undefined,'public-connect-banner'),copy=node('div');
   copy.append(node('h2','Have a library?'),node('p','Connect to browse and play the '+(category.scope==='sports'?'sports coverage':category.title.toLowerCase())+' available to your account.','secondary'));
   connection.append(icon('library'),copy,connectButton());main.append(connection);
  }
 }else{
  publicLiveView(main,state.route);
  const guide=node('section',undefined,'public-live-intro');
  guide.append(icon('live'),node('h2','Your channels, in Bluefin'),node('p','Connect a Bluefin library to browse its live channels and program guide. Live playback needs a paired connection and an available channel.','secondary'),connectButton(),
   action('Explore TV shows',()=>navigate('TV Shows'),'','shows'));main.append(guide);
 }
 main.append(status(),sourceFooter());return main;
}
async function openAppleMusicPage(showPlayer=false){
 if(!appleMusic)throw Error('Reload Bluefin to load Apple Music controls.');
 assertLive();routeController?.abort();appleMusic.bind();if(!state.session&&!state.local)state.phase='browse';
 if(state.route.kind!=='apple_music')state.back.push({...state.route});
 state.tab='Music';state.route={kind:'apple_music',title:'Apple Music'};state.sheet=null;state.expanded=false;
 const route=state.route;render();
 await appleMusic.prepare().catch(()=>{});
 if(showPlayer&&!pageRetired&&state.route===route){
  const player=app.querySelector?.('.apple-music-player');
  if(player){player.tabIndex=-1;player.setAttribute('aria-label','Apple Music Now Playing');player.focus?.({preventScroll:true});player.scrollIntoView?.({block:'start'});}
 }
}
function appleMusicPage(){
 const main=node('main',undefined,'app-main apple-music-page');main.id='content';main.dataset.page='apple_music';
 const back=async()=>{state.route=state.back.pop()||{kind:state.session?'music':'public_category',title:'Music'};await loadRoute();render();};
 main.append(state.session?toolbar('Apple Music',true):publicHeader('Apple Music',back));
 if(state.session)main.append(node('h1','Apple Music'));
 if(appleMusic)main.append(appleMusic.renderPanel());
 else main.append(empty('Apple Music controls could not load','Reload this page to try again.'));
 main.append(status());return main;
}
function connectLogo(){
 const picture=node('picture',undefined,'connect-logo'),dark=node('source'),light=node('img');
 dark.media='(prefers-color-scheme: dark)';dark.srcset='./assets/bluefin-connect-dark.svg';
 light.src='./assets/bluefin-connect-light.svg';light.alt='';light.width=610;light.height=610;
 picture.append(dark,light);return picture;
}
function welcome(){const main=node('main',undefined,'app-main connection-screen');main.id='content';
 const header=node('header',undefined,'toolbar page-header');header.append(action('Back to Home',()=>openPublicBrowse('Home'),'plain','back'));main.append(header);
 const mark=node('div',undefined,'wordmark');if(state.phase!=='connect')mark.append(icon('waves'));mark.append(node('h1','Connect'));main.append(mark);
 const stack=node('section',undefined,'account-stack');
 stack.append(button('Link this Bluefin to another device',openBluefinConnect,'primary'),
  button('Connect with Bluefin',()=>{state.sheet='invite';state.error='';render();},'primary'),
  node('p','Scan your NAS QR code, import its QR image, or paste a connection code. Bluefin uses this app’s built-in device key.','secondary'));
 const libraries=node('div',undefined,'actions');
 if(freeLibraries)libraries.append(freeAction('Add a library',openFreeSources,'plain','library'));
 libraries.append(action('Open local music',openLocalMusic,'plain','music'));stack.append(libraries);
 stack.append(installationLink());
 if(state.busy)stack.append(node('p','Connecting…','loading'));stack.append(status());main.append(stack,sourceFooter());return main;}
function searchChoice(label,key,value,choices,changed,loading=false){
 const wrap=node('div'),name='search-'+key,lab=node('label',label),select=node('select');
 lab.htmlFor=name;select.id=name;select.setAttribute('aria-label',label);
 for(const [id,title]of choices){const option=node('option',title);option.value=id;select.append(option);}
 if(value&&!choices.some(([id])=>id===value)){const selected=node('option',label==='Tag'?value:'Selected '+label.toLowerCase());selected.value=value;select.append(selected);}
 select.disabled=loading;select.setAttribute('aria-busy',String(loading));
 select.value=value||'';select.onchange=()=>changed(select.value);wrap.append(lab,select);return wrap;
}
function searchPoster(item){
 const card=node('article',undefined,'search-poster');
 const details=poster(item,async()=>{
  recordHomeSearch(state.route.query,item).catch(()=>{});
  state.back.push({...state.route});state.route={kind:'detail',item,fromSearch:true};await loadRoute();
 });
 details.dataset.focusKey='search-details|'+id(item.Id);
 card.append(details);
 if(!['Movie','Episode','Audio'].includes(item.Type))return card;
 const verb=resumeTicks(item)>0?'Resume':'Play';
 const playResult=action(verb,()=>{
  recordHomeSearch(state.route.query,item).catch(()=>{});
  return play(item);
 },'search-play','play');
 playResult.setAttribute('aria-label',verb+' '+item.Name);
 playResult.dataset.focusKey='search-play|'+id(item.Id);
 card.append(playResult);
 return card;
}
const filmId=/^tt[0-9]{7,12}$/;
const entityId=/^Q[1-9][0-9]{0,14}$/;
const uuidText=/^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i;
function officialProviderLink(value){
 if(typeof value!=='string'||value.length>512||!/^https:\/\/[a-z0-9.]+\/[a-z0-9_/-]+\/?$/i.test(value))return null;
 let url;
 try{url=new URL(value);}catch{return null;}
 const {hostname,pathname}=url,path=pathname.replace(/\/$/,'');
 const rules=[
  ['Netflix','www.netflix.com',/^\/(?:title|watch)\/[0-9]{6,8}$/],
  ['Disney+','www.disneyplus.com',/^\/(?:browse\/(?:entity|page)-[0-9a-f-]{36}|(?:movies|series)\/[a-z0-9-]+\/[a-z0-9]{12})$/i],
  ['Hulu','www.hulu.com',/^\/(?:movie|series|watch)\/(?:[a-z0-9-]+-)?[0-9a-f-]{36}$/i],
  ['Paramount+','www.paramountplus.com',/^\/(?:shows\/(?:video\/[A-Za-z0-9_-]{8,80}|[a-z0-9-]+)|movies\/[a-z0-9-]+)$/],
  ['Peacock','www.peacocktv.com',/^\/stream-(?:movies|tv)\/[a-z0-9-]+$/],
  ['Prime Video','www.amazon.com',/^\/gp\/video\/detail\/B[0-9A-Z]{9}$/],
  ['Prime Video','www.primevideo.com',/^\/(?:detail|gp\/video\/detail)\/[A-Z0-9]{10,32}$/],
  ['HBO Max','www.hbomax.com',/^\/(?:movie|show)\/[0-9a-f-]{36}$/i],
  ['Tubi','tubitv.com',/^\/(?:movies|series)\/[1-9][0-9]{0,11}(?:\/[a-z0-9-]+)?$/],
  ['ESPN','www.espn.com',/^\/watch\/player\/_\/id\/[0-9a-f-]{36}$/i],
  ['Crunchyroll','www.crunchyroll.com',/^\/(?:series|watch)\/[A-Z0-9]{9}(?:\/[a-z0-9-]+)?$/],
 ];
 const rule=rules.find(([,host,valid])=>hostname===host&&valid.test(path));
 if(!rule)return null;
 return {provider:rule[0],url:value,kind:/\/(?:watch|player|video)\//.test(path)&&rule[0]!=='Prime Video'?'player':'title'};
}
function wikidataTitleAssets(claims,kind,category){
 const filename=name=>name.length<=224&&/\.(?:jpe?g|png|webp)$/i.test(name)&&!/[|:\/\\#<>\[\]{}\x00-\x1f\x7f]/.test(name);
 const artworkFile=(kind==='movie'&&statedIdentifiers(claims,'P3383',filename)[0])||statedIdentifiers(claims,'P18',filename)[0];
 const links=kind?directProviderLinks(claims,kind):statedIdentifiers(claims,'P856',value=>!!officialProviderLink(value)).map(officialProviderLink);
 if(category==='music')for(const [property,path] of [['P1902','artist'],['P2205','album'],['P2207','track']]){
  for(const id of statedIdentifiers(claims,property,/^[a-zA-Z0-9]{22}$/)){
   links.push({provider:'Spotify',url:'https://open.spotify.com/'+path+'/'+id,kind:path==='artist'?'title':'audio'});
  }
 }
 return {artworkFile,firstLinks:links,imdbId:statedIdentifiers(claims,'P345',filmId)[0]};
}
async function attachCommonsArtwork(rows,signal){
 const files=[...new Set(rows.map(row=>row.artworkFile).filter(Boolean))].slice(0,16);
 if(!files.length)return;
 const url=new URL('https://commons.wikimedia.org/w/api.php');
 for(const [key,value] of Object.entries({action:'query',format:'json',formatversion:'2',origin:'*',prop:'imageinfo',
  iiprop:'url|extmetadata',iiurlwidth:'240',iiextmetadatafilter:'Artist|LicenseShortName|LicenseUrl|Attribution',
  titles:files.map(file=>'File:'+file).join('|')}))url.searchParams.set(key,value);
 const key=name=>name.replaceAll('_',' ').normalize('NFC').toLowerCase();
 const assets=new Map();
 try{
  const data=await publicCatalogJson(url,signal,1024*1024);
  for(const page of data?.query?.pages||[]){
   const image=page?.imageinfo?.[0],metadata=image?.extmetadata;
   const author=metadata?.Attribution?.value||metadata?.Artist?.value;
   const credit=typeof author==='string'?author.replace(/<[^>]*>/g,'').trim().slice(0,180):'';
   const license=metadata?.LicenseShortName?.value,licenseUrl=metadata?.LicenseUrl?.value;
   if(typeof page.title!=='string'||!page.title.startsWith('File:')||
    !/^https:\/\/(?:upload|thumb)\.wikimedia\.org\/wikipedia\/commons\/(?:thumb\/)?/.test(image?.thumburl||'')||
    !/^https:\/\/commons\.wikimedia\.org\/wiki\/File:/.test(image?.descriptionurl||''))continue;
   if(!/^(?:Public domain|CC0)$/.test(license||'')&&(!credit||!/^https?:\/\/creativecommons\.org\/licenses\/by(?:-sa)?\/[1-4]\.0\/$/.test(licenseUrl||'')))continue;
   const thumbnail=new URL(image.thumburl);thumbnail.search='';thumbnail.hash='';
   assets.set(key(page.title.slice(5)),{art:thumbnail.href,credit:credit||license,creditUrl:image.descriptionurl,
    licenseUrl:typeof licenseUrl==='string'&&licenseUrl.startsWith('https://creativecommons.org/')?licenseUrl:null,license});
  }
 }catch{return;}
 for(const row of rows){
  if(!row.art&&row.artworkFile)Object.assign(row,assets.get(key(row.artworkFile)));
 }
}
function statedIdentifiers(claims,property,valid){
 const rows=claims?.[property];
 if(!Array.isArray(rows))return [];
 return [...new Set(rows.filter(row=>row?.rank!=='deprecated'&&row?.mainsnak?.snaktype==='value')
  .map(row=>row.mainsnak.datavalue?.value).filter(id=>typeof id==='string'&&(typeof valid==='function'?valid(id):valid.test(id))))].slice(0,6);
}
function directProviderLinks(claims,kind){
 const movie=kind==='movie';
 const rules=[
  ['Netflix','P1874',/^[0-9]{6,8}$/,movie?'https://www.netflix.com/watch/':'https://www.netflix.com/title/',movie],
  ['Disney+','P13902',/^(?:entity|page)-[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i,'https://www.disneyplus.com/browse/'],
  ['Disney+',movie?'P7595':'P7596',/^[0-9A-Za-z]{12}$/,movie?'https://www.disneyplus.com/movies/wd/':'https://www.disneyplus.com/series/wp/'],
  ['Hulu',movie?'P6466':'P6467',uuidText,movie?'https://www.hulu.com/movie/':'https://www.hulu.com/series/'],
  ['Paramount+','P13147',/^[A-Za-z0-9_-]{8,80}$/,'https://www.paramountplus.com/shows/video/',true],
  ['Peacock','P11815',/^(?:movies|tv)\/[a-z0-9]+(?:-[a-z0-9]+)*$/,'https://www.peacocktv.com/stream-'],
  ['Prime Video','P8055',/^B[0-9A-Z]{9}$/,'https://www.amazon.com/gp/video/detail/'],
  ['HBO Max','P8298',/^(?:movie|show)\/[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i,'https://www.hbomax.com/'],
  ['Tubi',movie?'P7760':'P7761',/^[1-9][0-9]{0,11}$/,movie?'https://tubitv.com/movies/':'https://tubitv.com/series/'],
 ];
 const sources=[];
 for(const [provider,property,valid,prefix,player] of rules){
  for(const id of statedIdentifiers(claims,property,valid)){
   if(property==='P11815'&&!id.startsWith(movie?'movies/':'tv/')||property==='P8298'&&!id.startsWith(movie?'movie/':'show/'))continue;
   const suffix=provider==='Paramount+'?'/':'';
   sources.push({provider,url:prefix+id+suffix,kind:player?'player':'title'});
  }
 }
 for(const value of statedIdentifiers(claims,'P856',value=>!!officialProviderLink(value)))sources.push(officialProviderLink(value));
 return mergeProviderLinks(sources);
}
function mergeProviderLinks(...groups){
 const seen=new Set();
 return groups.flat().filter(({url})=>!seen.has(url)&&seen.add(url));
}
async function directCatalogIdentity(item,signal){
 if(entityId.test(item.id))return item.id;
 const find=async(property,value)=>{
  const data=await wikidataJSON({action:'query',list:'search',srnamespace:'0',srlimit:'3',srprop:'',
   srsearch:'haswbstatement:'+property+'='+value},signal);
  if(!Array.isArray(data?.query?.search))throw Error('Catalog identity unavailable');
  const ids=[...new Set(data.query.search.map(row=>row?.title).filter(id=>typeof id==='string'&&entityId.test(id)))];
  return ids.length===1?ids[0]:null;
 };
 const exact=await find('P8600',item.id);
 if(exact||typeof item.imdbId!=='string'||!filmId.test(item.imdbId))return exact;
 return find('P345',item.imdbId);
}
function catalogText(value,limit=500){
 return typeof value==='string'?value.replace(/<[^>]*>/g,' ').replace(/\s+/g,' ').trim().slice(0,limit):'';
}
function tvmazeArtwork(item){
 const raw=item?.image?.medium;
 return typeof raw==='string'&&raw.length<=1024&&/^https:\/\/static\.tvmaze\.com\/uploads\/images\/medium_portrait\/[0-9]+\/[0-9]+\.(?:jpg|jpeg|png|webp)$/i.test(raw)?raw:null;
}
function tvmazeDetail(url,signal){return publicCatalogJson('https://api.tvmaze.com/'+url,signal);}
const relationLabels={P161:'Cast',P57:'Direction',P58:'Writing',P175:'Performers',P361:'Part of',P527:'Includes',P86:'Music by',P136:'Genre'};
function entityCredits(entity){
 return Object.entries(relationLabels).flatMap(([property,role])=>wikidataValues(entity,property)
  .map(value=>value?.id).filter(value=>typeof value==='string'&&entityId.test(value)).slice(0,8)
  .map(id=>({id,role})));
}
async function relatedEntities(item,entity,signal){
 let credits=entityCredits(entity);
 if(item.category==='people'||item.artist){
  const roles=item.artist?[['P175','Performer'],['P86','Composer'],['P676','Lyricist']]:
   [['P161','Cast'],['P57','Direction'],['P58','Writing'],['P175','Performer']];
  const lists=await Promise.allSettled(roles.map(async([property,role])=>{
   const result=await wikidataJSON({action:'query',list:'search',srnamespace:'0',srlimit:'6',srprop:'',srsearch:'haswbstatement:'+property+'='+item.id},signal);
   return (result?.query?.search||[]).map(row=>row?.title).filter(id=>typeof id==='string'&&entityId.test(id)).slice(0,6).map(id=>({id,role}));
  }));
  credits=credits.concat(lists.flatMap(result=>result.status==='fulfilled'?result.value:[]));
 }
 const ids=[...new Set(credits.map(credit=>credit.id))].slice(0,30);
 if(!ids.length)return [];
 const result=await wikidataJSON({action:'wbgetentities',ids:ids.join('|'),props:'labels|descriptions',languages:'en'},signal);
 return credits.filter((credit,index)=>ids.includes(credit.id)&&credits.findIndex(other=>other.id===credit.id&&other.role===credit.role)===index)
  .map(({id,role})=>({id,role,name:catalogText(result?.entities?.[id]?.labels?.en?.value,256),
   description:catalogText(result?.entities?.[id]?.descriptions?.en?.value),category:item.category==='people'||item.artist?null:
    ['Cast','Direction','Writing','Performers','Music by'].includes(role)?'people':null})).filter(credit=>credit.name);
}
async function loadPublicDetail(route,signal,current){
 const {item}=route;
 if(item.catalogRef){
  const {kind,value}=item.catalogRef;
  const availability=catalogOfferIdentity(item)
   ?loadRegionalOffers(route,route.offerCountry??(item.kind?defaultCountry():''),signal):null;
  const initialIds=JSON.stringify(catalogLibraryIdentity(item)?.ids);
  const library=loadPublicLibrary(route,signal,current);
  const details=(async()=>{
   try{
    const response=await catalogRequest('Bluefin/Catalog/Details/'+kind+'/'+value,[],signal);current();
    const details=specialistRecord(response);
    if(!details||details.id!==item.id)throw Error('Invalid catalog identity');
    details.identityUnavailable=!!(item.identityUnavailable||details.identityUnavailable||
     (item.imdbId&&details.imdbId&&item.imdbId!==details.imdbId));
    if(item.imdbId)details.imdbId=item.imdbId;
    for(const [key,value] of Object.entries(details))if(value!==null&&value!=='')item[key]=value;
    if(catalogLibraryIdentity(item))route.owned=(route.owned||[]).filter(media=>catalogLibraryMatch(item,media));
    else clearPublicLibraryLookup(route);render();
    route.credits=(Array.isArray(response.credits)?response.credits:[]).slice(0,36).flatMap(credit=>{
     const related=specialistRecord({id:credit.id,title:credit.name});
     return related?[{...related,role:catalogText(credit.role,120)}]:[];
    });
   }catch{current();route.detailUnavailable=true;}
  })();
  const matches=Promise.all([details,library]).then(async()=>{
   current();if(JSON.stringify(catalogLibraryIdentity(item)?.ids)!==initialIds)await loadPublicLibrary(route,signal,current);
  });
  await Promise.all([matches,availability]);current();
  return;
 }
 const jobs=[];
 if(item.tvmazePersonId){
  const person='people/'+item.tvmazePersonId;
  jobs.push((async()=>{
   const lists=await Promise.allSettled(['castcredits','crewcredits'].map(kind=>tvmazeDetail(person+'/'+kind+'?embed=show',signal)));
   current();
   route.credits=lists.flatMap((result,index)=>result.status==='fulfilled'&&Array.isArray(result.value)?result.value.slice(0,12).flatMap(row=>{
    const show=row?._embedded?.show;
    if(!Number.isSafeInteger(show?.id)||show.id<=0||!catalogText(show.name))return [];
    const link=officialProviderLink(show.officialSite);
    return [{name:catalogText(show.name,256),role:index?catalogText(row.type,90)||'Crew':'Cast',kind:'series',id:String(show.id),
      imdbId:show.externals?.imdb,art:tvmazeArtwork(show),firstLinks:link?[link]:[],source:'TVmaze'}];
   }):[]);
  })());
 }else if(item.kind==='series'&&!entityId.test(item.id)){
  jobs.push((async()=>{
   const show=await tvmazeDetail('shows/'+item.id+'?embed=cast',signal);current();
   if(String(show?.id)!==item.id)return;
   item.description=catalogText(show.summary,1800);item.art||=tvmazeArtwork(show);
   if(Array.isArray(show.genres))item.fact=show.genres.slice(0,8).map(value=>catalogText(value,80)).filter(Boolean).join(' · ');
   route.credits=(Array.isArray(show?._embedded?.cast)?show._embedded.cast:[]).slice(0,20).flatMap(row=>{
    const person=row?.person;
    return Number.isSafeInteger(person?.id)&&person.id>0&&catalogText(person.name)?[{name:catalogText(person.name,256),role:catalogText(row?.character?.name,120)||'Cast',
     tvmazePersonId:person.id,art:tvmazeArtwork(person),source:'TVmaze'}]:[];
   });
   const link=officialProviderLink(show.officialSite);
   if(link)item.firstLinks=mergeProviderLinks(item.firstLinks||[],[link]);
  })());
 }
 if(entityId.test(item.id)||item.kind==='series'){
  jobs.push((async()=>{
   const key=await directCatalogIdentity(item,signal);current();
   if(!key)return;
   const response=await wikidataJSON({action:'wbgetentities',ids:key,props:'labels|descriptions|claims',languages:'en'},signal);current();
   const entity=response?.entities?.[key];
   if(!entity?.claims)return;
   if(!item.kind){
    const media=wikidataValues(entity,'P31').map(value=>wikidataKinds.get(value?.id)).find(Boolean);
    item.category||=media?.[0];
    item.kind=item.category==='movies'?'movie':item.category==='tvShows'?'series':null;
   }
   const assets=wikidataTitleAssets(entity.claims,item.kind,item.category);
   item.description||=catalogText(entity?.descriptions?.en?.value,1800);
   item.artworkFile||=assets.artworkFile;
   const tmdb=item.kind&&statedIdentifiers(entity.claims,item.kind==='movie'?'P4947':'P4983',/^[1-9][0-9]{0,14}$/)[0];
   if(tmdb)item.offerRef={kind:item.kind,source:'tmdb',id:tmdb};
   else if(item.category==='music'){
    for(const [kind,property] of [['recording','P4404'],['release','P5813'],['releaseGroup','P436'],['artist','P434']]){
     const musicId=statedIdentifiers(entity.claims,property,uuidText)[0];
     if(musicId){item.offerRef={kind,source:'musicbrainz',id:musicId};break;}
    }
   }
   item.sources={links:mergeProviderLinks(assets.firstLinks,item.firstLinks||[]),imdbIds:statedIdentifiers(entity.claims,'P345',filmId)};
   render();
   const [credits]=await Promise.allSettled([item.tvmazePersonId||item.kind==='series'&&!entityId.test(item.id)?[]:relatedEntities(item,entity,signal),
    item.art?null:attachCommonsArtwork([item],signal)]);
   current();
   if(credits.status==='fulfilled'&&credits.value.length)route.credits=credits.value;
  })());
 }
 const results=await Promise.allSettled(jobs);current();
 if(results.length&&results.every(result=>result.status==='rejected'))route.detailUnavailable=true;
 if(!item.offerRef&&item.kind&&filmId.test(item.imdbId||''))item.offerRef={kind:item.kind,source:'imdb',id:item.imdbId};
 await Promise.all([catalogOfferIdentity(item)?loadRegionalOffers(route,route.offerCountry??defaultCountry(),signal):null,
  loadPublicLibrary(route,signal,current)]);current();
}
function defaultCountry(){
 try{
  const region=new Intl.Locale(globalThis.navigator?.language||'und').region;
  return /^[A-Z]{2}$/.test(region)?region:'';
 }catch{return '';}
}
function catalogOfferIdentity(item){
 const ref=item?.catalogRef;if(!ref)return item?.offerRef||null;
 const video={movie:'movie',series:'tv'}[ref.kind];
 if(video)return {kind:ref.kind,source:'tmdb',id:video+'/'+ref.value};
 const music={artist:'artist',album:'releaseGroup',release:'release',recording:'recording',work:'work'}[ref.kind];
 return music?{kind:music,source:'musicbrainz',id:String(ref.value)}:null;
}
const providerRegistryCache=new Map();
let offerRetryTimer=null;
function clearCatalogRetry(){clearTimeout(offerRetryTimer);offerRetryTimer=null;}
async function providerRegistry(country,signal,identity){
 const owner=catalogOwner();assertCatalogOwner(owner,signal);
 const key=JSON.stringify([owner.epoch,owner.mode,owner.base,owner.session?.user||null,country||'*',identity]);
 const cached=providerRegistryCache.get(key);
 if(cached&&cached.session===owner.session&&cached.expires>Date.now())return cached.value;
 const query=Object.entries(identity||{});if(country)query.push(['country',country]);
 const value=await catalogRequest('Bluefin/Catalog/Providers',query,signal,4*1024*1024,25000);
 assertCatalogOwner(owner,signal);
 if(value.schemaVersion!==1||!Array.isArray(value.countries))throw Error('Invalid provider registry');
 const clean={...value,countries:value.countries.filter(row=>/^[A-Z]{2}$/.test(row?.code)&&typeof row.name==='string')};
 if(providerRegistryCache.size>=160)providerRegistryCache.delete(providerRegistryCache.keys().next().value);
 const failed=Array.isArray(clean.sources)&&clean.sources.some(source=>!['complete','partial','noOffers'].includes(source?.status));
 if(!failed)providerRegistryCache.set(key,{value:clean,session:owner.session,expires:Date.now()+300000});
 return clean;
}
function matchesOfferIdentity(value,identity){
 const ids=Array.isArray(value?.ids)?value.ids.filter(id=>typeof id?.source==='string'&&id.source.toLowerCase()===identity.source):[];
 return value?.kind===identity.kind&&ids.length===1&&ids[0].id===identity.id;
}
function matchesOfferSubject(value,identity){
 if(matchesOfferIdentity(value,identity))return true;
 if(identity.kind!=='releaseGroup'||identity.source!=='musicbrainz'||value?.kind!=='release'||!Array.isArray(value.ids))return false;
 const releases=value.ids.filter(id=>typeof id?.source==='string'&&id.source.toLowerCase()==='musicbrainz');
 const parents=value.ids.filter(id=>typeof id?.source==='string'&&id.source.toLowerCase()==='musicbrainz-release-group');
 return releases.length===1&&typeof releases[0].id==='string'&&uuidText.test(releases[0].id)&&
  parents.length===1&&parents[0].id===identity.id;
}
function validateOfferResponse(value,identity,country){
 if(value?.schemaVersion!==1||value.country!==(country||null)||!matchesOfferIdentity(value.identity,identity)||
    !Array.isArray(value.offers)||!Array.isArray(value.sources)){
  const error=Error('Invalid availability response');error.catalogStatus='invalidResponse';throw error;
 }
 const offers=value.offers.filter(row=>matchesOfferSubject(row?.identity,identity)&&
  (row.country===null||/^[A-Z]{2}$/.test(row.country))&&
  (!country||row.country===country||row.country===null&&row.evidence?.regionVerified===false));
 return {...value,offers,filtered:offers.length!==value.offers.length};
}
async function fetchCatalogOffers(identity,country,signal){
 const query=Object.entries(identity);if(country)query.push(['country',country]);
 return validateOfferResponse(await catalogRequest('Bluefin/Catalog/Offers',query,signal,4*1024*1024,25000),identity,country);
}
function offerWait(delay,signal){
 if(signal.aborted)return Promise.reject(aborted());
 return new Promise((resolve,reject)=>{
  const stop=()=>{clearTimeout(timer);signal.removeEventListener('abort',stop);reject(aborted());};
  const timer=setTimeout(()=>{signal.removeEventListener('abort',stop);resolve();},Math.max(0,delay));
  signal.addEventListener('abort',stop,{once:true});
 });
}
async function enrichAllOfferRegions(route,identity,signal,current){
 const codes=[...new Set((route.offerCountries||[]).map(row=>row.code).filter(code=>/^[A-Z]{2}$/.test(code)))];
 if(!codes.length){
  route.offerProgress={completed:0,total:0,failed:0,registryUnavailable:true};render();return;
 }
 const progress=route.offerProgress={completed:0,total:codes.length,failed:0,stopped:false};
 render();
 const baseSources=route.offers.sources||[],sourcesByCountry=new Map();
 let next=0,pauseUntil=0;
 const transient=new Set(['denied','rateLimited','unavailable','invalidResponse','identityMismatch']);
 async function worker(){
  while(current()&&!progress.stopped){
   const code=codes[next++];if(!code)return;
   let value=null,error=null;
   for(let attempt=0;attempt<3&&current()&&!progress.stopped;attempt++){
    while(pauseUntil>Date.now()&&!progress.stopped)await offerWait(pauseUntil-Date.now(),signal);
    if(progress.stopped)return;
    try{
     value=await fetchCatalogOffers(identity,code,signal);error=null;
     if(!value.sources.some(source=>source?.status==='rateLimited')||attempt===2)break;
    }catch(cause){
     if(signal.aborted)return;
     error=cause;if(cause?.status!==429||attempt===2)break;
    }
    const backoff=Math.max(error?.retryAfterMs||0,1500*2**attempt);
    if(backoff>30000){
     progress.stopped=true;progress.retryAt=Date.now()+backoff;
     progress.stopReason='The source requested a longer pause. Remaining regions were not requested.';
     break;
    }
    pauseUntil=Math.max(pauseUntil,Date.now()+backoff);
   }
   if(!current())return;
   if(value){
    if(value.sources.some(source=>['complete','partial','noOffers'].includes(source?.status))){
     const incomplete=value.filtered||value.sources.some(source=>transient.has(source?.status));
     if(!incomplete)route.offers.offers=route.offers.offers.filter(offer=>offer.country!==code);
     const merged=new Map(route.offers.offers.map(offer=>[offer.id,offer]));
     for(const offer of value.offers)merged.set(offer.id,offer);
     route.offers.offers=[...merged.values()];
    }
    route.offers.filtered||=value.filtered;
    sourcesByCountry.set(code,value.sources.map(source=>({...source,uiCountry:code})));
    if(value.sources.some(source=>transient.has(source?.status))){
     progress.failed++;progress.stopped=true;
     progress.stopReason||='A source could not be checked. Remaining regions were not requested.';
    }
   }else if(error){
    progress.failed++;progress.stopped=true;
    progress.stopReason||='A source could not be checked. Remaining regions were not requested.';
    sourcesByCountry.set(code,[{source:'catalog',status:error.status===429?'rateLimited':error.catalogStatus||'unavailable',
     scope:'regionalAvailability',coverage:'unknown',observedAt:Math.floor(Date.now()/1000),attributions:[],uiCountry:code}]);
   }else return;
   progress.completed++;
   route.offers.sources=[...(progress.completed<progress.total||progress.failed?baseSources:[]),...[...sourcesByCountry.values()].flat()];
   render();
  }
 }
 await Promise.allSettled(Array.from({length:Math.min(3,codes.length)},()=>worker()));
 if(current())render();
}
function routeOfferIdentity(route){return route.offerRef||catalogOfferIdentity(route.item);}
async function loadRegionalOffers(route,country,parentSignal=routeController?.signal){
 const identity=routeOfferIdentity(route),owner=catalogOwner();
 clearCatalogRetry();
 country=typeof country==='string'?country.toUpperCase():'';
 if(!identity||!parentSignal||parentSignal.aborted||(country&&!/^[A-Z]{2}$/.test(country)))return;
 route.offerController?.abort();
 const controller=new AbortController(),signal=controller.signal,request={};
 const stop=()=>controller.abort();parentSignal.addEventListener('abort',stop,{once:true});
 route.offerController=controller;route.offerRequest=request;route.offerProgress=null;
 const current=()=>catalogCurrent(owner,signal)&&state.route===route&&route.offerRequest===request;
 if(route.offerCountry!==country)route.offerService='';
 route.offerCountry=country;route.offers={loading:true};render();
 try{
  const awaitingCountry=!country&&identity.source==='tmdb'&&!route.offerAllExplicit;
  const offersTask=(awaitingCountry?Promise.resolve({awaitingCountry:true,offers:[],sources:[]}):
   fetchCatalogOffers(identity,country,signal)).then(value=>{
    if(current()){route.offers=value;render();}return value;
   },error=>{if(current()){route.offers={unavailable:true};render();}throw error;});
  const [offers,countries,providers]=await Promise.allSettled([
   offersTask,providerRegistry('',signal,identity),
   country?providerRegistry(country,signal,identity):Promise.resolve(null),
  ]);
  if(!current())return;
  if(countries.status==='fulfilled'){
   route.offerCountries=countries.value.countries;
   route.offerRegistrySources=Array.isArray(countries.value.sources)?countries.value.sources:[];
   route.offerRegistryUnavailable=!route.offerCountries.length&&
    route.offerRegistrySources.some(source=>!['complete','partial','noOffers'].includes(source?.status));
  }else{
   route.offerRegistryUnavailable=true;
   route.offerRegistrySources=[{source:'catalog',status:'unavailable',scope:'regionalAvailability',coverage:'unknown',attributions:[]}];
  }
  route.offerProviders=providers.status==='fulfilled'?providers.value?.countries||[]:[];
  if(offers.status==='fulfilled')route.offers=offers.value;
  else route.offers={unavailable:true};
  // Full regional video lookups run only after the user explicitly selects All.
  // Music's all-region result retains source links with unknown territory.
  if(!country&&identity.source==='tmdb'&&route.offerAllExplicit){
   if(route.offers.unavailable)route.offers={schemaVersion:1,identity:{kind:identity.kind,ids:[{source:identity.source,id:identity.id}]},
    country:null,offers:[],sources:[{source:'catalog',status:'unavailable',scope:'regionalAvailability',coverage:'unknown',attributions:[]}]};
   render();await enrichAllOfferRegions(route,identity,signal,current);
  }
  if(current())render();
 }finally{parentSignal.removeEventListener('abort',stop);}
}
const offerAccessLabels=new Map([['free','Free'],['ads','With ads'],['subscription','Subscription'],
 ['rent','Rent'],['buy','Buy'],['download','Download'],['addon','Add-on']]);
function offerMarketName(country){
 const code=String(country||'').toUpperCase();
 if(!/^[A-Z]{2}$/.test(code))return '';
 return typeof Intl.DisplayNames==='function'?new Intl.DisplayNames(undefined,{type:'region',fallback:'code'}).of(code):code;
}
function publicOfferUrl(value){
 if(typeof value!=='string'||value.length>8192||/[\s\u0000-\u001f\u007f]/.test(value))return null;
 try{
  const target=new URL(value),host=target.hostname.toLowerCase().replace(/\.$/,'');
  if(target.protocol!=='https:'||target.username||target.password||(target.port&&target.port!=='443')||
     !host.includes('.')||/(^|\.)(localhost|local|internal|home|lan|invalid)$/.test(host)||
     /^(?:0|10|127)\./.test(host)||/^192\.168\./.test(host)||/^169\.254\./.test(host)||
     /^172\.(?:1[6-9]|2[0-9]|3[01])\./.test(host)||host.startsWith('['))return null;
  target.hash='';return target.href;
 }catch{return null;}
}
function offerTarget(value,provider='',allowArtistRoot=false){
 const safe=publicOfferUrl(value);if(!safe)return null;
 const target=new URL(safe),host=target.hostname.toLowerCase().replace(/\.$/,'');
 if(/(^|\.)(justwatch\.com|themoviedb\.org)$/.test(host))return null;
 if(host==='tv.apple.com'&&!/(apple|itunes)/i.test(provider))return null;
 let parts;
 try{parts=target.pathname.split('/').filter(Boolean).map(part=>decodeURIComponent(part).toLowerCase());}catch{return null;}
 if(parts.some(part=>['search','results','login','signin','sign-in','signup','sign-up','redirect','click','subscribe','register'].includes(part)))return null;
 if([...target.searchParams.keys()].some(key=>['search','search_query','searchquery','searchterm','search_term','query','keyword','keywords','q'].includes(key.toLowerCase())))return null;
 if(!parts.length)return allowArtistRoot&&!target.search?safe:null;
 const meaningful=parts.filter(part=>!/^[a-z]{2}(?:-[a-z]{2})?$/.test(part));
 const queryTitle=meaningful.length===1&&meaningful[0]==='watch'&&
  [...target.searchParams].some(([key,value])=>['v','id','video_id','videoid','movieid','assetid','contentid'].includes(key.toLowerCase())&&value.trim());
 if(!meaningful.length||!queryTitle&&meaningful.length===1&&['home','browse','movies','movie','tv','shows','series','watch','welcome','stream','all','account'].includes(meaningful[0]))return null;
 return safe;
}
// Provider pages never enter the library media/lease pipeline. This adapter
// presents only a validated video through YouTube's official embedded player.
function youtubeVideoDestination(value){
 if(typeof value!=='string'||value.length>2048||!/^https:\/\//.test(value)||/[\\%#\x00-\x20\x7f-\uffff]/.test(value))return null;
 const safe=offerTarget(value,'YouTube');if(!safe)return null;
 const exact=value.slice(8).split('/')[0],url=new URL(safe),host=url.hostname.toLowerCase();
 if(exact!==host)return null;
 const seen=new Set();for(const key of url.searchParams.keys()){if(seen.has(key))return null;seen.add(key);}
 let videoId='';
 if(['youtube.com','www.youtube.com','m.youtube.com'].includes(host)){
  if(url.pathname==='/watch'&&url.searchParams.getAll('v').length===1)videoId=url.searchParams.get('v');
  else{if(url.searchParams.has('v'))return null;const match=url.pathname.match(/^\/(?:shorts|live|embed)\/([A-Za-z0-9_-]{11})\/?$/);if(match)videoId=match[1];}
 }else if(host==='youtu.be'){
  if(url.searchParams.has('v'))return null;const match=url.pathname.match(/^\/([A-Za-z0-9_-]{11})\/?$/);if(match)videoId=match[1];
 }
 if(!/^[A-Za-z0-9_-]{11}$/.test(videoId)||url.searchParams.has('start')&&url.searchParams.has('t'))return null;
 const rawStart=url.searchParams.get('start')??url.searchParams.get('t');
 let start=0;
 if(rawStart!==null){
  if(!rawStart||rawStart.length>32)return null;
  const seconds=rawStart.match(/^(?:(\d+)h)?(?:(\d+)m)?(?:(\d+)s)?$/);
  if(!/^\d+$/.test(rawStart)&&!seconds)return null;
  start=/^\d+$/.test(rawStart)?Number(rawStart):Number(seconds[1]||0)*3600+Number(seconds[2]||0)*60+Number(seconds[3]||0);
  if(!Number.isSafeInteger(start)||start<0||start>2147483647)return null;
 }
 return {url:safe,videoId,start};
}
function youtubeAdmission(value,videoId){
 const now=Math.floor(Date.now()/1000);
 return value?.schemaVersion===1&&value.videoId===videoId&&value.availability==='ready'&&value.embeddable===true&&
  typeof value.madeForKids==='boolean'&&Number.isSafeInteger(value.checkedAt)&&Number.isSafeInteger(value.expiresAt)&&
  value.checkedAt>=0&&value.checkedAt<=now+30&&value.expiresAt>now&&value.expiresAt>value.checkedAt&&value.expiresAt-value.checkedAt<=300;
}
function youtubeFallback(value){
 if(value?.availability==='notConfigured')return 'The in-app YouTube player is unavailable on this Bluefin server. Open this video on YouTube.';
 if(value?.availability==='notEmbeddable')return 'This video’s owner does not allow embedded playback. Open it on YouTube.';
 if(value?.availability==='notFound')return 'This video is unavailable or private. Open it on YouTube to check access.';
 if(value?.availability==='playlistTooLarge')return 'This playlist exceeds the checked playback limit. Open it on YouTube or select an individual video.';
 return 'This video’s playback status could not be verified. Open it on YouTube.';
}
function youtubePageOrigin(){
 try{const page=new URL(location.href);return ['http:','https:'].includes(page.protocol)&&!page.username&&!page.password&&page.origin!=='null'&&window.origin!=='null'?page.origin:null;}
 catch{return null;}
}
function youtubeApi(){
 if(typeof window.YT?.Player==='function')return Promise.resolve(window.YT);
 if(!youtubeApiPromise){
  youtubeApiPromise=new Promise((resolve,reject)=>{
   const script=node('script'),previous=window.onYouTubeIframeAPIReady;
   let settled=false,timer;
   const finish=error=>{
    if(settled)return;settled=true;clearTimeout(timer);
    script.onerror=null;
    if(window.onYouTubeIframeAPIReady===ready){
     if(previous===undefined)delete window.onYouTubeIframeAPIReady;else window.onYouTubeIframeAPIReady=previous;
    }
    if(error){script.remove();reject(error);}else resolve(window.YT);
   };
   const ready=()=>{
    try{if(typeof previous==='function')previous();}catch(_){}
    finish(typeof window.YT?.Player==='function'?null:Error('YouTube’s player could not start. Open this video on YouTube.'));
   };
   window.onYouTubeIframeAPIReady=ready;
   script.src='https://www.youtube.com/iframe_api';script.async=true;
   // Keep the page-wide no-referrer policy; only the official player receives
   // the origin it requires. The page path, query and invitation are not sent.
   script.referrerPolicy='strict-origin-when-cross-origin';
   script.onerror=()=>finish(Error('YouTube’s player could not load. Open this video on YouTube.'));
   timer=setTimeout(()=>finish(Error('YouTube’s player did not load in time. Open this video on YouTube.')),10000);
   try{document.head.append(script);}catch(error){finish(error);}
  }).catch(error=>{youtubeApiPromise=null;throw error;});
 }
 return youtubeApiPromise;
}
function retireYouTubeOutput(player){
 if(!player)return;
 player.controller?.abort();
 clearTimeout(player.timer);player.timer=null;
 try{player.api?.stopVideo?.();}catch(_){}
 try{player.api?.destroy?.();}catch(_){}
 player.api=null;
 if(player.frame){try{player.frame.src='about:blank';player.frame.remove();}catch(_){}player.frame=null;}
}
function closeYouTubePlayer(refresh=true){
 const player=youtubePlayback;youtubePlayback=null;youtubeGeneration++;
 if(player){
  retireYouTubeOutput(player);
  try{player.dialog.close?.();}catch(_){}
  player.dialog.remove();
 }
 if(refresh&&!pageRetired)render();
}
function youtubePlayerError(code){
 if(code===101||code===150)return 'This video’s owner does not allow embedded playback. Open it on YouTube.';
 if(code===100)return 'This video is unavailable or private. Open it on YouTube to check access.';
 if(code===153)return 'YouTube could not verify this embedding page. Open this video on YouTube.';
 return 'YouTube could not play this video here. Open it on YouTube.';
}
async function openYouTubePlayer(value,title,returnFocusKey,publicSourceId=null,forcePublic=false){
 const origin=youtubePageOrigin();if(!origin)return;
 const epoch=state.epoch,route=state.route,session=state.session,selectionGeneration=++youtubeGeneration;assertLive(epoch);
 const librarySelection=forcePublic||!!publicSourceId,sourceCurrent=()=>!librarySelection||!!freeLibraries?.snapshot().preferences.enabled&&(!publicSourceId||freeLibraries.sourceEnabled(publicSourceId));
 const anonymous=!session||librarySelection;
 if(!sourceCurrent())throw Error('Enable this library to open its YouTube player.');
 if(anonymous&&!publicYouTube)throw Error('Reload Bluefin to load YouTube playback.');
 const selection=anonymous?await publicYouTube.prepare(value):null;
 if(pageRetired||epoch!==state.epoch||route!==state.route||session!==state.session||selectionGeneration!==youtubeGeneration)return;
 if(!sourceCurrent())return;
 const destination=selection?{url:selection.watchUrl,videoId:selection.kind==='video'?selection.id:null,start:selection.startSeconds}:youtubeVideoDestination(value);
 if(!destination)return;
 const stopping=stopPlayback(),generation=youtubeGeneration;
 await stopping;
 if(pageRetired||epoch!==state.epoch||route!==state.route||session!==state.session||generation!==youtubeGeneration||!sourceCurrent())return;
 const dialog=node('dialog',undefined,'youtube-dialog'),heading=node('h2',catalogText(title,256)||'YouTube video');
 dialog.id='bluefin-provider-player';dialog.tabIndex=-1;
 dialog.setAttribute('role','dialog');dialog.setAttribute('aria-modal','true');
 heading.id='bluefin-youtube-title';dialog.setAttribute('aria-labelledby',heading.id);
 const toolbar=node('div',undefined,'toolbar'),done=button('Close player',()=>closeYouTubePlayer(),'plain');
 toolbar.append(heading,done);
 const slot=node('div',undefined,'youtube-player-slot'),message=node('p','YouTube provides this video through its official player. Continue to accept YouTube’s Terms of Service and the Bluefin YouTube privacy notice below.','secondary');
 message.id='bluefin-youtube-status';message.setAttribute('role','status');message.setAttribute('aria-live','polite');
 dialog.setAttribute('aria-describedby',message.id);
 const privacy=node('details'),summary=node('summary','Bluefin YouTube privacy notice');
 privacy.append(summary,node('p','Bluefin uses YouTube API Services. When you continue, Bluefin’s public metadata service sends the selected video or playlist IDs to Google to check playback eligibility and keeps only their status in memory for up to five minutes. The server does not link that metadata cache to your account.'),
  node('p','YouTube’s player connects directly to Google and may receive your IP address, app or page identity, device information and cookies under Google’s Privacy Policy. Bluefin does not collect YouTube playback events, add these videos to your watch history, store Google credentials, or download their media. This applies to every video, including videos marked Made for Kids. Close the player to stop playback; external YouTube links use YouTube’s own service.'));
 const policies=node('p');
 for(const [label,href]of [['YouTube Terms of Service','https://www.youtube.com/t/terms'],['Google Privacy Policy','https://policies.google.com/privacy']]){
  const link=node('a',label);link.href=href;link.target='_blank';link.rel='noopener noreferrer';policies.append(link,node('span',' '));
 }
 privacy.append(policies);
 const fallback=node('a','Open on YouTube');fallback.href=destination.url;fallback.target='_blank';fallback.rel='noopener noreferrer';
 fallback.addEventListener('click',()=>closeYouTubePlayer());
 const actions=node('div',undefined,'actions');
 const player=youtubePlayback={dialog,slot,message,destination,selection,publicSourceId,librarySelection,route,epoch,session,api:null,frame:null,timer:null,failed:false,controller:new AbortController(),loading:false};
 const current=()=>!pageRetired&&!player.failed&&youtubePlayback===player&&epoch===state.epoch&&route===state.route&&session===state.session&&sourceCurrent();
 const fail=text=>{
  if(!current())return;
  player.failed=true;retireYouTubeOutput(player);message.textContent=text;message.setAttribute('role','alert');
 };
 const consent=button('Agree and continue with YouTube',async()=>{
  if(!current()||player.loading)return;
  player.loading=true;consent.disabled=true;message.textContent='Checking this video’s playback availability…';
  try{
   const eligibility=selection?await publicYouTube.eligibility(selection,player.controller.signal):await api('Bluefin/YouTube/Prepare','POST',{videoId:destination.videoId},[],player.controller.signal);
   if(!current())return;
   const admitted=()=>selection?publicYouTube.allowed(selection,eligibility):youtubeAdmission(eligibility,destination.videoId);
   if(!admitted()){fail(youtubeFallback(eligibility));return;}
   // No Bluefin analytics or history are collected for any embedded player,
   // including madeForKids=true. The provider owns media, ads and controls.
   if(document.hidden){fail('Return to this page and reopen the player to watch.');return;}
   await beginExternalPlayback('youtube');
   if(!current())return;
   if(document.hidden){fail('Return to this page and reopen the player to watch.');return;}
   message.textContent='Loading YouTube’s player…';
   const yt=await youtubeApi();if(!current())return;
   if(!admitted()||document.hidden){fail('Playback eligibility expired. Reopen the player or open this video on YouTube.');return;}
   const frame=node('iframe');frame.id='bluefin-youtube-frame';frame.title='YouTube player: '+(catalogText(title,256)||'Video');
   frame.width='960';frame.height='540';frame.allowFullscreen=true;
   frame.setAttribute('allow','encrypted-media; fullscreen');
   frame.referrerPolicy='strict-origin-when-cross-origin';
   const embed=new URL((selection?'https://www.youtube-nocookie.com/embed/':'https://www.youtube.com/embed/')+(selection?eligibility.videos[0].videoId:destination.videoId));
   for(const [key,value]of Object.entries({enablejsapi:'1',origin,playsinline:'1',controls:'1',autoplay:'0'}))embed.searchParams.set(key,value);
   if(destination.start)embed.searchParams.set('start',String(destination.start));
   frame.src=embed.href;player.frame=frame;slot.append(frame);consent.remove();privacy.open=false;
   player.timer=setTimeout(()=>fail('YouTube’s player did not become ready. Open this video on YouTube.'),15000);
   const instance=new yt.Player(frame,{
    events:{
     onReady:event=>{if(current()){
       if(!admitted()||document.hidden){fail('Playback eligibility expired. Reopen the player or open this video on YouTube.');return;}
       clearTimeout(player.timer);player.timer=null;
       if(selection?.kind==='playlist'){
        if(typeof event.target?.cuePlaylist!=='function'){fail('YouTube’s playlist controls are unavailable. Open this playlist on YouTube.');return;}
        // Cue the exact checked sequence. Never load a mutable provider playlist
        // or start playback before the viewer presses YouTube's own Play control.
        event.target.cuePlaylist(eligibility.videos.map(video=>video.videoId),0,selection.startSeconds||0);
       }
       message.textContent='Use YouTube’s controls to play.';
      }},
     onStateChange:event=>{
      if(!selection||!current()||![1,2,3,5].includes(event.data))return;
      // A related-video choice is a new selection. Inspect only the official
      // content identity locally; retain and transmit no playback events.
      let identity;try{identity=youtubeVideoDestination(event.target?.getVideoUrl?.());}catch(_){}
      if(identity&&!eligibility.videos.some(video=>video.videoId===identity.videoId)||
       !identity&&event.data===1)fail('Choose this video in Bluefin to check its playback availability, or continue on YouTube.');
     },
     onError:event=>fail(youtubePlayerError(event.data)),
     onAutoplayBlocked:()=>{if(current())message.textContent='Press Play in YouTube’s controls to begin.';},
    },
   });
   if(current())player.api=instance;else{try{instance.stopVideo?.();}catch(_){}try{instance.destroy?.();}catch(_){}}
  }catch(error){if(current())fail('This video’s player could not load or its availability could not be verified. Open this video on YouTube.');}
 });
 consent.dataset.focusKey='youtube-consent';actions.append(consent);
 actions.append(fallback);dialog.append(toolbar,slot,message,privacy,actions);
 dialog.addEventListener('cancel',event=>{event.preventDefault();closeYouTubePlayer();});
 dialog.addEventListener('close',()=>{if(youtubePlayback===player)closeYouTubePlayer();});
 document.body.append(dialog);render();if(returnFocusKey)focusReturn={key:returnFocusKey};
 try{if(typeof dialog.showModal==='function')dialog.showModal();else dialog.setAttribute('open','');}catch(_){dialog.setAttribute('open','');}
 done.focus?.({preventScroll:true});
}
function serviceKey(service){
 return typeof service?.source==='string'&&typeof service?.id==='string'&&service.source&&service.id?
  encodeURIComponent(service.source)+':'+encodeURIComponent(service.id):null;
}
function offerDate(seconds){
 if(!Number.isSafeInteger(seconds)||seconds<=0)return null;
 const date=new Date(seconds*1000);return Number.isNaN(date.valueOf())?null:date;
}
function offerRow(row){
 const provider=catalogText(row?.service?.name,160);
 if(!provider||!serviceKey(row.service))return null;
 const entry=node('div',undefined,'offer-row'),evidence=row.evidence||{},now=Date.now()/1000;
 const access=offerAccessLabels.get(row.accessType)||catalogText(row.rawAccessType||row.accessType,80);
 const amount=catalogText(row.price?.amount,64),validAmount=amount&&Number.isFinite(Number(amount))&&Number(amount)>=0;
 const price=row.price&&typeof row.price==='object'?
  catalogText(row.price.formatted,120)||(validAmount?[amount,catalogText(row.price.currency,12)].filter(Boolean).join(' '):''):'';
 const facts=[access,row.addon?.name?'Requires '+catalogText(row.addon.name,120):'',catalogText(row.quality,60),price];
 const checked=offerDate(evidence.observedAt);
 if(checked)facts.push('Checked '+checked.toLocaleString());
 const expired=Number.isFinite(evidence.expiresAt)&&evidence.expiresAt>0&&evidence.expiresAt<=now;
 const future=Number.isFinite(evidence.availableSince)&&evidence.availableSince>now;
 if(expired)facts.push('Expired');else if(future)facts.push('Not yet available');else if(evidence.expiresSoon)facts.push('Leaving soon');
 if(row.country===null||evidence.regionVerified!==true)facts.push('Region not verified');
 const priority=row.accessType==='download'?['download','title','player']:['player','title','download'];
 const destinations=Array.isArray(row.destinations)?row.destinations:[];
 let destination=null;
 if(!expired&&!future)for(const kind of priority){
  for(const item of destinations)if(item?.kind===kind){
   const artistRoot=row.identity?.kind==='artist'&&row.evidence?.source==='musicbrainz'&&
    row.evidence?.regionVerified===false&&row.country===null;
   const url=offerTarget(item.url,provider,artistRoot);if(url){destination={kind,url};break;}
  }
  if(destination)break;
 }
 if(destination){
  if(/^apple\s+music$/i.test(provider)&&!['buy','rent','download'].includes(row.accessType)&&
     window.BluefinAppleMusic?.catalogReference(destination.url)){
   const canOpen=()=>{const now=Date.now()/1000;return !(Number.isFinite(evidence.expiresAt)&&evidence.expiresAt>0&&evidence.expiresAt<=now)&&!(Number.isFinite(evidence.availableSince)&&evidence.availableSince>now);};
   const listen=action('Play in Bluefin',()=>openAppleMusic(destination.url,canOpen),'primary','play');
   listen.dataset.focusKey='apple-music-play|'+row.id;entry.append(listen);
  }
  const embedded=destination.kind!=='download'&&!['buy','rent','download'].includes(row.accessType)&&youtubeVideoDestination(destination.url);
  if(embedded&&youtubePageOrigin()){
   const playHere=action('Play in Bluefin',()=>openYouTubePlayer(destination.url,state.route.title||state.route.item?.Name,'youtube-play|'+row.id),'primary','play');
   playHere.dataset.focusKey='youtube-play|'+row.id;playHere.setAttribute('aria-label','Play with YouTube in Bluefin');entry.append(playHere);
  }
  const link=node('a','Open on '+provider);
  link.href=destination.url;link.rel='noopener noreferrer';entry.append(link);
 }else{
  entry.append(node('strong',provider));
  if(!expired&&!future)facts.push('Direct title link unavailable');
 }
 if(facts.some(Boolean))entry.append(node('small',facts.filter(Boolean).join(' · '),'secondary'));
 return entry;
}
function catalogSourceName(source){
 const names={'tmdb':'TMDB','tmdb-watch-page':'TMDB / JustWatch','musicbrainz':'MusicBrainz',
  'itunes':'iTunes Store','apple':'Apple Music','movie-of-the-night':'Streaming Availability',
  'catalog':'Catalog','tvmaze':'TVmaze','wikidata':'Wikidata'};
 const key=String(source||'').toLowerCase();
 return Object.prototype.hasOwnProperty.call(names,key)?names[key]:'Custom source';
}
function offerSourceNotes(content,sources){
 const statuses={
  partial:'Some details or direct title links are unavailable.',
  noOffers:'This source returned no offers for this request.',
  missingCredentials:'This source is not configured.',
  denied:'This source could not be accessed.',
  rateLimited:'This source is temporarily busy.',
  unavailable:'This source is temporarily unavailable.',
  notFound:'This source did not find this title.',
  identityMismatch:'This source returned a different title; its offers are hidden.',
  invalidResponse:'This source returned an unreadable response.',
  unsupportedIdentity:'This source does not cover this media type.',
  unsupportedCountry:'This source does not cover this country.',
 };
 const groups=new Map();
 for(const source of sources||[]){
  if(!source||typeof source!=='object')continue;
  const credits=Array.isArray(source.attributions)?source.attributions:[];
  const key=JSON.stringify([source.source,source.status,source.scope,source.coverage,credits.map(credit=>credit?.name)]);
  const group=groups.get(key)||{source,credits,regions:new Set()};
  if(/^[A-Z]{2}$/.test(source.uiCountry))group.regions.add(source.uiCountry);
  groups.set(key,group);
 }
 for(const {source,credits,regions}of groups.values()){
  const line=node('p',undefined,'secondary');
  let credited=false;
  for(const credit of credits){
   const label=catalogText(credit?.name,120),url=publicOfferUrl(credit?.url);if(!label||!url)continue;
   if(credited)line.append(node('span',' · '));
   const link=node('a',label);link.href=url;link.rel='noopener noreferrer';line.append(link);credited=true;
  }
  if(!credited){
   line.append(node('strong',catalogSourceName(source.source)));
   credited=true;
  }
  if(regions.size)line.append(node('span',' · '+(regions.size<=3?[...regions].map(offerMarketName).join(', '):regions.size+' regions')));
  const note=statuses[source.status]||(source.status==='complete'?'':'Source status is unavailable.');
  const coverage=source.scope==='linkedAccess'?'These catalog links do not establish regional availability.':
   source.coverage==='partial'?'Coverage is limited to what this source reports.':
   source.coverage==='unknown'?'Coverage is not established.':'';
  if(note||coverage)line.append(node('span',(credited?' — ':'')+[note,coverage].filter(Boolean).join(' ')));
  if(line.children.length)content.append(line);
 }
}
function offersView(route){
 clearCatalogRetry();
 const content=node('div',undefined,'provider-actions'),result=route.offers;
 const country=route.offerCountry??defaultCountry(),countries=new Map();
 for(const row of route.offerCountries||[])countries.set(row.code,catalogText(row.name,120)||offerMarketName(row.code));
 for(const offer of result?.offers||[])if(offer.country)countries.set(offer.country,countries.get(offer.country)||offerMarketName(offer.country));
 if(country&&!countries.has(country))countries.set(country,offerMarketName(country));
 const waiting=!country&&routeOfferIdentity(route)?.source==='tmdb'&&!route.offerAllExplicit;
 const choices=[...(waiting?[['choose','Choose a region']]:[]),['','All reported regions'],...[...countries].sort((a,b)=>a[1].localeCompare(b[1]))];
 content.append(searchChoice('Country','offer-country',waiting?'choose':country,choices,selected=>{
  if(selected==='choose')return;
  route.offerAllExplicit=!selected;return loadRegionalOffers(route,selected);
 }));
 if(waiting)content.append(node('p','Choose a region to check availability.','secondary'));
 else if(!country)content.append(node('p',routeOfferIdentity(route)?.source==='tmdb'?
  'All reported regions. Each region is checked separately; coverage remains limited to the sources.':
  'All reported access links. Regional availability may be unverified.','secondary'));
 const progress=route.offerProgress;
 if(route.offerAllExplicit&&!country&&(progress?.stopped||progress?.registryUnavailable)&&!result?.loading){
  const retry=button('Check regions again',()=>{if(!(progress.retryAt>Date.now()))return loadRegionalOffers(route,'');});
  retry.disabled=progress.retryAt>Date.now();content.append(retry);
  if(retry.disabled){
   const owner=catalogOwner(),request=route.offerRequest;
   const timer=setTimeout(()=>{
    if(offerRetryTimer!==timer)return;offerRetryTimer=null;
    if(catalogCurrent(owner)&&state.route===route&&route.offerRequest===request&&route.offerProgress===progress)render();
   },Math.min(60000,Math.max(1,progress.retryAt-Date.now()+1)));
   offerRetryTimer=timer;
  }
 }
 if(progress){
  const text=progress.registryUnavailable?'The country list is unavailable; this remains a partial summary.':
   (progress.stopped?'Stopped after ':'Checked ')+progress.completed+' of '+progress.total+' regions'+
   (progress.failed?' · Some sources could not be checked in '+progress.failed+' regions':'')+'.';
  content.append(node('p',text,'secondary'));
  if(progress.stopReason)content.append(node('p',progress.stopReason,'secondary'));
  if(progress.retryAt)content.append(node('p','Retry after '+new Date(progress.retryAt).toLocaleString()+'.','secondary'));
  if(!progress.registryUnavailable&&!progress.stopped&&progress.completed<progress.total)content.append(action('Stop checking regions',()=>{
   route.offerController?.abort();progress.stopped=true;render();
  }));
 }
 if(route.offerRegistryUnavailable)content.append(node('p','The country registry is temporarily unavailable.','secondary'));
 if(result?.loading||!result){content.append(node('p','Checking availability…','loading'));return content;}
 if(result.awaitingCountry)return content;
 if(result.unavailable){
  content.append(node('p','Regional availability is unavailable.','secondary'),button('Retry availability',()=>loadRegionalOffers(route,country)));
  return content;
 }
 const services=new Map();
 for(const offer of result.offers){const key=serviceKey(offer.service);if(key)services.set(key,catalogText(offer.service.name,160));}
 for(const region of route.offerProviders||[])for(const record of Array.isArray(region.services)?region.services:[]){
  const key=serviceKey(record.service),name=catalogText(record.service?.name,160);
  if(key&&name&&!services.has(key))services.set(key,name);
 }
 if(services.size)content.append(searchChoice('Service','offer-service',route.offerService||'',
  [['','All services'],...[...services].sort((a,b)=>a[1].localeCompare(b[1]))],
  selected=>{route.offerService=selected;render();}));
 const markets=new Map();
 for(const offer of result.offers){
  if(route.offerService&&serviceKey(offer.service)!==route.offerService)continue;
  const key=offer.country||'',rows=markets.get(key)||[];rows.push(offer);markets.set(key,rows);
 }
 let shown=0;
 for(const [market,offers] of [...markets].sort((a,b)=>(offerMarketName(a[0])||'~').localeCompare(offerMarketName(b[0])||'~'))){
  const group=node('section',undefined,'offer-market'),rows=offers.map(offerRow).filter(Boolean);
  if(!rows.length)continue;
  shown+=rows.length;
  group.append(node('h3',market?countries.get(market)||offerMarketName(market):'Region not verified'),...rows);content.append(group);
 }
 if(!shown){
  const known=result.sources.some(source=>['complete','partial','noOffers'].includes(source?.status));
  content.append(node('p',route.offerService?'No offers match this service filter.':
   known?'No offers were returned by these sources for this request.':'Availability could not be checked.','secondary'));
 }
 if(result.filtered)content.append(node('p','Offers with a different title or country were excluded.','secondary'));
 offerSourceNotes(content,[...result.sources,...(route.offerRegistrySources||[])]);
 return content;
}
async function openPublicTitle(item){
 const owned=state.search?.pages.find(page=>page.lane==='library')?.items||state.route.owned||[];
 const catalogOnly=state.route.publicCatalog||state.route.libraryUnavailable||state.route.kind.startsWith('public_');
 state.back.push({...state.route});state.route={kind:'public-detail',title:item.name,item:{...item},owned,catalogOnly};
 const loading=loadRoute();render();await loading;render();
}
async function backFromPublicTitle(){state.route=state.back.pop()||{kind:'search'};await loadRoute();render();}
function catalogLibraryIdentity(item){
 if(item.identityUnavailable)return null;
 const ref=item.catalogRef||item.offerRef,kind=ref?.kind||item.kind;
 const type={movie:'Movie',series:'Series',artist:'MusicArtist',album:'MusicAlbum',releaseGroup:'MusicAlbum',release:'MusicAlbum',recording:'Audio'}[kind];
 if(!type)return null;
 const ids=[];let ambiguous=false,invalid=false;
 const add=(key,raw)=>{
  if(raw===undefined||raw===null)return;
  const value=normalizeLibraryProviderId(key,raw);if(!value){invalid=true;return;}
  const previous=ids.find(([name])=>name===key);
  if(previous&&previous[1]!==value)ambiguous=true;
  else if(!previous)ids.push([key,value]);
 };
 if(type==='Movie'||type==='Series'){
  if(item.catalogRef&&item.catalogRef.kind===kind)add('Tmdb',item.catalogRef.value);
  if(item.offerRef?.kind===kind){
   if(item.offerRef.source==='tmdb')add('Tmdb',String(item.offerRef.id).replace(kind==='movie'?/^movie\//:/^tv\//,''));
   if(item.offerRef.source==='imdb')add('Imdb',item.offerRef.id);
  }
  for(const value of [...(item.sources?.imdbIds||[]),...(item.imdbId?[item.imdbId]:[])])add('Imdb',value);
 }else{
  const provider={artist:'MusicBrainzArtist',album:'MusicBrainzReleaseGroup',releaseGroup:'MusicBrainzReleaseGroup',release:'MusicBrainzAlbum',recording:'MusicBrainzRecording'}[kind];
  if(item.catalogRef)add(provider,item.catalogRef.value);
  else if(ref?.source==='musicbrainz')add(provider,ref.id);
 }
 return !ambiguous&&!invalid&&ids.length?{type,ids:ids.slice(0,8)}:null;
}
function normalizeLibraryProviderId(key,raw){
 if(typeof raw!=='string'||raw!==raw.trim())return null;
 const value=raw.toLowerCase();
 if(key.toLowerCase()==='tmdb')return /^[1-9][0-9]{0,14}$/.test(value)?value:null;
 if(key.toLowerCase()==='imdb')return filmId.test(value)?value:null;
 return uuidText.test(value)&&uuid(value)?value:null;
}
function classifyCatalogLibraryMatch(item,media){
 const identity=catalogLibraryIdentity(item);
 if(!identity||media.Type!==identity.type||!uuid(media.Id))return 'unrelated';
 const providers=Object.entries(media.ProviderIds||{});if(providers.length>64)return 'unrelated';
 let matched=false,conflict=false;
 for(const [key,raw] of providers){
  const expected=identity.ids.filter(([name])=>name.toLowerCase()===key.toLowerCase());
  if(!expected.length)continue;
  const value=normalizeLibraryProviderId(key,raw);
  if(!value||!expected.some(([,id])=>id===value))conflict=true;
  else matched=true;
 }
 return !matched?'unrelated':conflict?'conflict':'exact';
}
function catalogLibraryMatch(item,media){return classifyCatalogLibraryMatch(item,media)==='exact';}
function clearPublicLibraryLookup(route){
 route.owned=[];route.libraryLoading=false;route.libraryUnavailable=false;route.libraryProblem='';
 route.libraryNext=null;route.libraryMore=null;
}
async function loadPublicLibrary(route,signal,current,start=0){
 const session=state.session,identity=catalogLibraryIdentity(route.item);current();
 if(route.catalogOnly)return;
 if(!session||!identity){clearPublicLibraryLookup(route);render();return;}
 route.libraryLoading=true;route.libraryUnavailable=false;route.libraryProblem='';
 const query=[['Recursive',true],['IncludeItemTypes',identity.type],['CollapseBoxSetItems',false],
  ['AnyProviderIdEquals',identity.ids.map(([key,value])=>key+'.'+value).join(',')],
  ['Fields','Overview,PrimaryImageAspectRatio,ProviderIds'],['StartIndex',start],['Limit',60]];
 try{
  const result=await api('Users/'+session.user+'/Items','GET',undefined,query,signal);current();
  if(!catalogLibraryIdentity(route.item)){clearPublicLibraryLookup(route);return;}
  const received=items(result),copies=new Map(),count=Array.isArray(result)?result.length:result.Items.length;
  if(received.length!==count||received.some(media=>classifyCatalogLibraryMatch(route.item,media)==='unrelated'))
   throw Object.assign(Error('The server did not honor the exact library identity filter.'),{bluefinLibraryMatchUnsupported:true});
  for(const media of [...(route.owned||[]),...received])if(catalogLibraryMatch(route.item,media))copies.set(id(media.Id),media);
  route.owned=[...copies.values()];
  const next=start+count,total=Number.isSafeInteger(result?.TotalRecordCount)?result.TotalRecordCount:null;
  route.libraryNext=count&&(total===null?count===60:next<total)?next:null;
  route.libraryMore=()=>loadPublicLibrary(route,signal,current,route.libraryNext||0);
 }catch(error){
  current();route.libraryUnavailable=true;route.libraryNext=null;route.libraryMore=null;
  route.libraryProblem=error.bluefinLibraryMatchUnsupported?'This server cannot match catalog titles to your library.':'Your library could not be checked.';
 }finally{
  if(state.route===route&&state.session===session&&!signal.aborted){route.libraryLoading=false;render();}
 }
}
function publicTitleActions(item,library=[],catalogLinks=true,showStatus=false){
 const actions=node('div',undefined,'provider-actions'),status=item.sources;
 const owned=library.filter(value=>catalogLibraryMatch(item,value));
 for(const media of owned){
  const playable=media.Type==='Movie'||media.Type==='Audio',epoch=state.epoch,session=state.session,route=state.route;
  const caption=playable?(resumeTicks(media)>0?'Resume in Bluefin':'Play in Bluefin'):'Open in Bluefin';
  const start=action(caption,()=>{
   assertLive(epoch,session);if(state.route!==route)throw aborted();
   if(!catalogLibraryMatch(item,media))throw Error('This library copy no longer matches the selected title.');
   return playable?play(media):openItem(media,false);
  },'primary',playable?'play':'library');
  start.dataset.focusKey=(media.Type==='Movie'?'film-play|':'library-open|')+id(media.Id);
  actions.append(start);
 }
 const links=catalogLinks?mergeProviderLinks(status?.links||[],item.firstLinks||[]):[];
 for(const source of links){
  const link=node('a','Open on '+source.provider);
  link.href=source.url;link.rel='noopener noreferrer';link.className='provider-link';actions.append(link);
 }
 if(!links.length&&!owned.length&&showStatus)actions.append(node('p','No direct provider destinations found.','secondary'));
 return actions;
}
function catalogResult(item){
 const card=node('article',undefined,'public-title'),open=button('',()=>openPublicTitle(item),'public-title-open');
 open.dataset.focusKey='public-title|'+(item.kind||item.category||item.source)+'|'+(item.id||item.tvmazePersonId||item.discoveryId||item.name);
 // Card descriptors include public occupations and genres; source observations are labeled separately.
 open.append(publicArt(item),node('strong',item.name),node('small',[item.year,item.description,item.source].filter(Boolean).join(' · ')));
 card.append(open);if(item.credit)card.append(publicArtCredit(item));if(item.kind||item.firstLinks?.length)card.append(publicTitleActions(item));
 return card;
}
function catalogSearchProblem(error){
 if(error.name==='TimeoutError')return {message:'This catalog took too long to respond. Retry this source with more time.',retry:true,kind:'timeout'};
 if(error.status===429)return {message:'This catalog is busy. Try this source again shortly.',retry:true};
 if(error.status===401||error.status===403)return {message:'This catalog denied access. Check your connection or account access.',retry:false};
 if(error.status===404||error.status===410)return {message:'This catalog is not supported at this address.',retry:false};
 if(error.status===400||error.status===422)return {message:'This catalog could not accept this search. Change the query and search again.',retry:false};
 return {message:'This catalog could not respond. Check your connection and retry this source.',retry:true};
}
function catalogResults(catalog,statusOnly=false){
 const section=node('section',undefined,'search-results');section.append(node('h2',catalog.title));
 if(catalog.loading){const progress=node('p','Searching catalog…','loading');progress.setAttribute('role','status');section.append(progress);}
 else if(catalog.unavailable)section.append(node('p',catalog.problem?.message||'This catalog could not respond.','secondary'));
 if(!catalog.items.length&&!catalog.loading&&!catalog.unavailable)section.append(node('p','No matches in this catalog.','secondary'));
 else if(catalog.items.length){
  if(!catalog.window){
   // Specialist pages contain up to 20 records before validation. A short
   // visible page does not reduce the capacity needed by later pages.
   const route=state.route,size=catalog.loadPage?20:Math.max(1,catalog.items.length),pageNumbers=new Map([[0,1]]);
   if(catalog.next)pageNumbers.set(catalog.items.length,catalog.next);
   const first=catalog.items.slice();let initial=first,finalTotal=catalog.next?null:first.length;
   catalog.window=BluefinBrowse.createWindow(async start=>{
    let result;
    if(start===0&&initial){result={items:initial,next:catalog.next};initial=null;}
    else if(catalog.loadPage&&pageNumbers.has(start))result=await catalog.loadPage(pageNumbers.get(start));
    else result={items:[],next:null};
    const end=start+result.items.length;
    if(result.next)pageNumbers.set(end,result.next);
    else finalTotal=end;
    // Revisiting an evicted page must preserve the range already discovered.
    // Once the final page is known, earlier continuations cannot extend it.
    return {Items:result.items,TotalRecordCount:finalTotal??Math.max(catalog.window.total,end+size)};
   },{size,maxPages:4,current:()=>state.route===route,
    pageStart:index=>Math.max(...[...pageNumbers.keys()].filter(start=>start<=index)),
    changed:window=>{catalog.items=window.items();scheduleVirtualViews();}});
   catalog.window.scrollTop=catalog.scrollTop||0;
   catalog.window.pages.set(0,{items:first,raw:first.length});catalog.window.next=first.length;
   catalog.window.total=first.length+(catalog.next?size:0);catalog.window.known=true;initial=null;
  }
  if(!statusOnly)section.append(virtualList(catalog.window,{row:catalogResult,kind:'public-posters',local:true,label:catalog.title}));
 }
 if(catalog.retry&&(catalog.problem?catalog.problem.retry:catalog.retryShown)){
  catalog.retryShown=true;
  const retry=button(catalog.unavailable||catalog.loading?'Retry '+catalog.title:'Search '+catalog.title+' again',()=>catalog.retry());
  retry.dataset.focusKey='catalog-retry|'+catalog.title;
  // run() guards duplicate requests; keep this logical focus target available.
  retry.disabled=false;if(catalog.loading){retry.setAttribute('aria-disabled','true');retry.setAttribute('aria-busy','true');}
  section.append(retry);
  if(catalog.retryAt>Date.now())section.append(node('p','Retry after '+new Date(catalog.retryAt).toLocaleString()+'.','secondary'));
 }
 return section;
}
function publicArt(item){
 const art=node('div',undefined,'artwork');
 const artIcon=item.kind==='movie'?'movies':item.category==='music'?'music':item.category==='sports'?'sports':item.category==='people'||item.tvmazePersonId?'account':'shows';
 if(item.art){const image=node('img');image.alt='';image.loading='lazy';image.referrerPolicy='no-referrer';image.onerror=()=>art.replaceChildren(icon(artIcon));image.src=item.art;art.append(image);}
 else art.append(icon(artIcon));
 return art;
}
function publicArtCredit(item){
 const attribution=node('small',undefined,'secondary');
 const credit=node('a',item.credit);credit.href=item.creditUrl;credit.rel='noopener noreferrer';attribution.append(credit);
 if(item.licenseUrl){const license=node('a',item.license);license.href=item.licenseUrl;license.rel='noopener noreferrer';attribution.append(node('span',' · '),license);}
 return attribution;
}
function publicTitleDetail(main,route){
 const {item}=route,header=node('section',undefined,'catalog-detail');
 const picture=node('div');picture.append(publicArt(item));if(item.credit)picture.append(publicArtCredit(item));
 const info=node('div');info.append(node('p',[item.year,item.source].filter(Boolean).join(' · '),'secondary'));
 if(item.description)info.append(node('p',item.description));
 if(item.fact)info.append(node('p',item.fact,'secondary'));
 header.append(picture,info);main.append(header);
 if(catalogOfferIdentity(item)||item.kind||item.firstLinks?.length){
  const availability=node('section',undefined,'detail-availability');
  availability.append(node('h2',item.category==='music'?'Where to listen':'Where to watch'),
   publicTitleActions(item,route.owned,false));
  if(route.libraryLoading)availability.append(node('p','Checking your library…','loading'));
  if(route.libraryUnavailable)availability.append(node('p',route.libraryProblem||'Your library could not be checked.','secondary'),action('Retry library lookup',()=>loadRoute()));
  else if(route.libraryNext!==null&&route.libraryNext!==undefined)availability.append(action('Load more library copies',route.libraryMore));
  if(catalogOfferIdentity(item))availability.append(offersView(route));
  else availability.append(node('p','Regional availability is unknown for this title.','secondary'));
  main.append(availability);
  const links=mergeProviderLinks(item.sources?.links||[],item.firstLinks||[]);
  if(links.length){
   const destinations=node('section',undefined,'detail-availability');
   destinations.append(node('h2','Catalog links'),publicTitleActions({firstLinks:links}));
   main.append(destinations);
  }
 }
 if(state.session&&item.requestActions?.length)main.append(discoveryRequests(route));
 if(route.credits?.length){
  const credits=group(item.artist?'Discography and credits':item.tvmazePersonId||item.category==='people'?'Credits':'Credits and related media');
  for(const credit of route.credits){
   const entry=button('',()=>openPublicTitle(credit),'list-row');
   const label=node('span',undefined,'grow');label.append(node('strong',credit.name),node('small',credit.role));
   entry.append(label,icon('chevron'));credits.append(entry);
  }
  main.append(credits);
 }
 if(route.loading)main.append(node('p','Loading details…','loading'));
 else if(route.detailUnavailable)main.append(node('p','Additional catalog details are temporarily unavailable.','secondary'));
}
function discoveryRequests(route){
 const section=group('Connected sources');
 for(const option of route.item.requestActions){
  section.append(action(catalogText(option.label,120),async()=>{
   const details=await api('Bluefin/Web/Discovery/Actions/'+id(option.id));
   if(state.route!==route||id(details?.id)!==id(option.id))return;
   route.requestForm=details;
  }));
 }
 if(route.requestReceipt)section.append(node('p',catalogText(route.requestReceipt,500)));
 const form=route.requestForm;
 if(!form)return section;
 const selection=[];
 section.append(node('p',catalogText(form.notice)));
 for(const option of (Array.isArray(form.choices)?form.choices:[]).slice(0,80)){
  if(typeof option?.id!=='string'||option.id.length>128||!catalogText(option.label))continue;
  const label=node('label',undefined,'check'),check=node('input');check.type='checkbox';
  label.append(check,node('span',catalogText(option.label,120)));section.append(label);selection.push([option.id,check]);
 }
 const permit=node('label',undefined,'check'),checked=node('input');checked.type='checkbox';
 permit.append(checked,node('span','I’m authorized to request this title.'));section.append(permit);
 section.append(action('Submit request',async()=>{
  const selections=selection.filter(([,check])=>check.checked).map(([option])=>option);
  if(!checked.checked||form.requiresSelection&&!selections.length){state.error='Confirm authorized use and select any required options.';return;}
  const result=await api('Bluefin/Web/Discovery/Requests','POST',{actionId:form.id,selections,authorizedUseConfirmed:true});
  if(state.route!==route)return;
  route.requestReceipt=catalogText(result?.message,500)||'Request submitted.';route.requestForm=null;
 },'primary'));
 return section;
}
function publicSearchView(){
 const main=node('main',undefined,'app-main search-screen');main.id='content';
 if(state.route.kind==='public-detail'){
  main.append(publicHeader(state.route.title,backFromPublicTitle));publicTitleDetail(main,state.route);return main;
 }
 main.append(publicHeader('Search',()=>{
  routeController?.abort();const previous=state.back.pop();
  if(previous&&['public_home','public_category'].includes(previous.kind)){state.route=previous;state.phase='browse';state.search=null;state.query='';render();}
  else openPublicBrowse(state.tab);
 }));
 searchView(main);main.append(status());return main;
}
function searchBrowse(main,search){
 const genres=search?.browse?.length?node('section',undefined,'browse-section'):null;
 if(genres)genres.append(node('h2',search.browseMusic?'Browse Music':'Genres'),genreGrid(search.browse,search.browseMusic));
 if(genres&&search.browseMusic)main.append(genres);
 const section=node('section',undefined,'browse-section');section.append(node('h2','Browse Categories'));
 const grid=node('div',undefined,'browse-grid'),types=[['movies','Movies','movies'],['tvShows','TV Shows','shows'],['music','Music','music'],['sports','Sports','sports'],['liveTv','Live TV','live']];
 types.forEach(([scope,label,symbol],index)=>{const tile=button(label,()=>!state.session&&scope==='liveTv'?openPublicBrowse('Live TV'):startSearch('',{scope}),'browse-tile',symbol);tile.dataset.tone=String(index);grid.append(tile);});
 section.append(grid);main.append(section);
 if(genres&&!search.browseMusic)main.append(genres);
}
function facetLookup(kind,facets){
 const input=node('input');input.type='search';input.id='bluefin-find-'+kind;input.maxLength=128;
 const label=kind==='studios'?'Find a studio':'Find a collection';input.placeholder=label;input.setAttribute('aria-label',label);
 input.value=facets?.queries?.[kind]||'';input.className='facet-lookup';
 input.oninput=()=>{
  if(!facets||facets!==state.facets)return;
  facets.queries[kind]=input.value;clearTimeout(facets.lookupTimers[kind]);
  facets.lookupTimers[kind]=setTimeout(()=>lookupSearchFacet(kind,input.value).catch(()=>{}),250);
 };
 return input;
}
async function lookupSearchFacet(kind,query){
 if(!['studios','collections'].includes(kind))return;
 const facets=state.facets,session=state.session,epoch=state.epoch;if(!facets||!session)return;
 query=String(query).trim().slice(0,128);facets.queries[kind]=query;
 facets.lookupControllers[kind]?.abort();const controller=facets.lookupControllers[kind]=new AbortController();
 const current=()=>!pageRetired&&epoch===state.epoch&&session===state.session&&facets===state.facets&&facets.lookupControllers[kind]===controller&&!controller.signal.aborted;
 facets.lookupBusy.add(kind);delete facets.lookupProblems[kind];
 if(state.route.kind==='search'&&state.route.refine)render();
 const path=kind==='studios'?'Studios':'Users/'+session.user+'/Items',params=[['UserId',session.user],['Recursive',true],['Limit',200]];
 if(kind==='collections')params.push(['IncludeItemTypes','BoxSet']);if(query)params.push(['SearchTerm',query]);
 try{
  const value=await api(path,'GET',undefined,params,controller.signal);if(!current())return;
  facets[kind]=items(value).map(item=>({id:id(item.Id),name:item.Name}));
  facets.lookupTruncated[kind]=Number(value.TotalRecordCount)>facets[kind].length;
 }catch(error){if(current()&&error.name!=='AbortError')facets.lookupProblems[kind]=String(error.message||error);}
 finally{if(current()){facets.lookupBusy.delete(kind);if(state.route.kind==='search'&&state.route.refine)render();}}
}

function tagRefinement(route,filters,facets){
 const wrap=node('div'),label=node('label','Service or custom group');label.htmlFor='bluefin-tag-refinement';wrap.append(label);
 const controls=node('div',undefined,'tag-lookup'),input=node('input'),suggestions=node('datalist');input.id='bluefin-tag-refinement';input.type='text';input.maxLength=512;input.placeholder='Search your server tags';input.value=route.tagDraft??filters.tag;input.setAttribute('list','bluefin-tag-options');suggestions.id='bluefin-tag-options';
 const suggest=()=>{const query=input.value.trim().toLocaleLowerCase();suggestions.replaceChildren();for(const name of (facets?.tags||[]).filter(name=>!query||name.toLocaleLowerCase().includes(query)).slice(0,128)){const option=node('option');option.value=name;suggestions.append(option);}};
 input.oninput=()=>{route.tagDraft=input.value;suggest();};suggest();
 const apply=button('Apply',()=>startSearch(state.query,{...filters,tag:input.value.trim()}));controls.append(input,apply);wrap.append(controls,suggestions);return wrap;
}
function combinedResults(main,search){
 const route=search.route,scope=route.filters.scope,entries=[],seen=new Set();
 const add=entry=>{if(!seen.has(entry.key)){seen.add(entry.key);entries.push(entry);}};
 const providers=(media)=>{
  const ids={};
  for(const [key,value] of Object.entries(media.ProviderIds||{})){
   const name=key.toLowerCase();
   if(!['imdb','tmdb','tvdb','musicbrainzartist','musicbrainzrecording','musicbrainzreleasegroup','musicbrainzalbum'].includes(name))continue;
   const valid=name==='tvdb'?(/^[1-9][0-9]{0,14}$/.test(String(value))?String(value):null):normalizeLibraryProviderId(key,value);
   if(valid)ids[name]=valid;
  }
  return ids;
 };
 for(const page of search.pages)for(const media of page.loaded.values()){
  const key='library|'+id(media.Id),type=({MusicArtist:'artist',MusicAlbum:'album',Audio:'recording'})[media.Type]||String(media.Type).toLowerCase();
  const open=()=>openItem(media),guide=['programmes','channels'].includes(page.lane);
  add({key,type,title:media.Name,year:String(media.ProductionYear||''),source:page.title,priority:0,ids:providers(media),open:guide?()=>selectGuideResult(media):open,
   card:()=>{if(!guide)return searchPoster(media);const entry=row(media,()=>selectGuideResult(media),[subtitle(media),programmeTime(media),media.ChannelName].filter(Boolean).join(' · '));
    entry.dataset.focusKey='guide-result|'+id(media.Id);return entry;}});
 }
 const status=node('details',undefined,'search-sources');status.open=!!route.sourcesOpen;
 status.ontoggle=()=>{route.sourcesOpen=status.open;};status.append(node('summary','Search sources'));
 const more=[];
 for(const page of search.pages){
  if(page.next<page.total)more.push([page.title,()=>loadMoreSearch(page.lane)]);
  if(page.window.errors.size)status.append(node('p',page.title+' · '+[...page.window.errors.values()][0]),button('Retry '+page.title,async()=>{await page.window.retry();render();}));
 }
 for(const group of search.catalogs){
  const diagnostic=catalogResults(group,true);status.append(diagnostic);
  if(group.window?.next<group.window?.total)more.push([group.title,async()=>{await group.window.request(group.window.next);render();}]);
  if(group.window?.errors.size)status.append(node('p',[...group.window.errors.values()][0]),button('Retry '+group.title,async()=>{await group.window.retry();render();}));
  for(const item of group.items)group.loaded.set(item.id||item.discoveryId||item.tvmazePersonId||item.name,item);
  let providerRank=0;
  for(const item of group.loaded?.values()||[]){
   const identity=catalogLibraryIdentity(item),ids=Object.fromEntries((identity?.ids||[]).map(([key,v])=>[key.toLowerCase(),v]));
   if(item.source==='TVmaze'&&item.kind==='series')ids.tvmaze=item.id;
   if(item.discoveryTmdbId&&['movie','series'].includes(item.discoveryKind))ids.tmdb=item.discoveryTmdbId;
   if(entityId.test(item.id||''))ids.wikidata=item.id;
   const key=group.title+'|'+(item.id||item.discoveryId||item.tvmazePersonId||item.name);
   const type=item.catalogRef?.kind||item.kind||item.discoveryKind||(item.tvmazePersonId?'person':item.category)||'unknown';
   add({key,title:item.name,type,year:item.year||'',providerRank:providerRank++,ids,ambiguous:item.identityUnavailable,source:group.title,
    focusKey:'public-title|'+(item.kind||item.category||item.source)+'|'+(item.id||item.tvmazePersonId||item.discoveryId||item.name),
    queued:['requested','partiallyAvailable'].includes(item.availability),priority:item.requestActions?.length?2:3,open:()=>openPublicTitle(item),card:year=>catalogResult({...item,year:item.year||year})});
  }
 }
 const revision=freeLibraries?.snapshot().revision;
 const kinds=scope==='movies'?['movie','video']:scope==='tvShows'?['series','episode','tvShow']:scope==='music'?['audio','audiobook','radio']:null;
 const includeFree=(item,source)=>{
  if(!freeLibraries.allowedItem(item)||kinds&&!kinds.includes(item.kind))return;
  add(freeWork(item,source));
 };
 for(const feed of search.feedPages||[]){
  if(feed.revision!==revision||!freeLibraries.sourceEnabled(feed.source.id))continue;
  for(const item of feed.items)includeFree(item,feed.source.name);
  if(feed.cursor&&!feed.error)more.push([feed.source.name,feed.load]);
  if(feed.error)status.append(node('p',feed.source.name+' · '+feed.error),button('Retry '+feed.source.name,feed.load));
 }
 if(!hasSearchFacets(route.filters)&&['movies','tvShows','music','all','library'].includes(scope)){
  const snapshot=freeLibraries?.snapshot();
  if(snapshot?.preferences.enabled)for(const item of freeLibraries.items({query:route.titleQuery||route.query,types:kinds})){
   includeFree(item,snapshot.directory.sources.find(source=>source.id===item.sourceId)?.name||item.sourceId);
  }
 }
 const sort=route.resultSort||(route.kind==='library'?'titleAsc':'relevance');
 const ranked=BluefinBrowse.rankedWorks(entries,route.titleQuery||route.query,sort);
 const literal=route.literalYearTitle?searchableWords(route.query).join(' '):'';
 const works=route.resultYear?ranked.filter(work=>work.year===route.resultYear||literal&&searchableWords(work.title).join(' ')===literal):ranked;
 const years=[...new Set(ranked.map(work=>work.year).filter(year=>/^\d{4}$/.test(year)))].sort().reverse();
 if(years.length||route.resultYear){
  main.append(searchChoice('Release year','combined-year',route.resultYear||'',[['','All years'],...years.map(year=>[year,year])],value=>{route.resultYear=value;route.literalYearTitle=false;route.combinedWindow=null;render();}));
 }
 if(works.length){
  main.append(searchChoice('Sort results','combined-sort',sort,[['relevance','Best match'],['titleAsc','Title A–Z'],['titleDesc','Title Z–A'],['newest','Newest first']],value=>{route.resultSort=value;route.combinedWindow=null;render();}));
  const model={known:true,total:works.length,revision:0,pending:new Map(),errors:new Map(),count:()=>works.length,contains:index=>index<works.length,at:index=>works[index],ensure(){},retry(){},scrollTop:route.combinedWindow?.scrollTop||0};
  route.combinedWindow=model;
  main.append(virtualList(model,{local:true,label:'Results',kind:'public-posters',row:work=>{
   const first=work.first,card=first.card(work.year);
   if(work.entries.length===1)return card;
   const wrap=node('article',undefined,'search-poster'),alternates=node('details');alternates.append(node('summary',work.entries.length+' sources'));
   for(const entry of work.entries){
    const alternate=button(entry.source,entry.open,'list-row');alternate.dataset.focusKey=entry.focusKey||entry.key;
    alternates.append(alternate);
   }
   wrap.append(card,alternates);return wrap;
  }}));
 }
 if(more.length)main.append(button('Load more results',async()=>{await Promise.allSettled(more.map(([,load])=>load()));if(state.search===search)render();}));
 if(search.catalogs.length||search.feedPages?.some(feed=>feed.error)||search.pages.some(page=>page.window.errors.size))main.append(status);
 if(!works.length&&!route.loading&&!search.problems.length)main.append(empty('No matching titles','Try another title or change your filters.'));
 for(const problem of search.problems)main.append(node('p',problem,'error'));
}
function searchView(main){
 const route=state.route,filters=cleanSearchFilters(route.filters);
 const searched=route.query||filters.scope!=='all'||hasSearchFacets(filters);
 const form=node('form',undefined,searched?'search-form':'search-form public-search-form'),input=node('input');
 form.setAttribute('role','search');
 input.id='bluefin-search';input.type='search';input.placeholder=!searched?'Movies, shows, music and more':filters.scope==='publicTv'?'TV show title':filters.scope==='publicMovies'?'Movie title':'Titles, songs, people, or teams';input.value=state.query;
 input.setAttribute('aria-label',filters.scope==='library'||hasSearchFacets(filters)?'Search connected media':'Search media');input.maxLength=256;
 input.oninput=()=>{state.query=input.value;};
 const submit=node('button','Search','primary');
 submit.type='submit';submit.id='bluefin-search-submit';
 form.append(icon('search'),input,submit);
 form.onsubmit=event=>{event.preventDefault();startSearch(input.value,filters,true);};
 if(searched)main.append(form);else searchLanding(main,form);
 if(searched&&filters.scope==='all')main.append(node('p',state.session?'Searches your connected sources.':'Searches public film, TV and music catalogs. Each result shows its source.','secondary'));
 if(state.session&&filters.scope==='publicTv')main.append(node('p','Searches the public TVmaze catalog.','secondary'));
 if(state.session&&filters.scope==='publicMovies')main.append(node('p','Searches the public Wikidata film catalog.','secondary'));
 const search=state.search;
 const tools=node('div',undefined,'search-tools'),scopes=node('div',undefined,'search-scopes');
 scopes.setAttribute('role','group');scopes.setAttribute('aria-label','Media type');
 for(const [scope,label] of searchScopes){
  if(!state.session&&['library','liveTv','publicMovies'].includes(scope))continue;
  const select=button(label,()=>startSearch(state.query,{...filters,scope}));
  select.id='bluefin-scope-'+scope;
  select.setAttribute('aria-pressed',String(scope===filters.scope));
  scopes.append(select);
 }
 tools.append(scopes);
 const refine=button('Filters',()=>{
  route.refine=!route.refine;render();if(route.refine)loadSearchFacets().catch(error=>{state.error=String(error.message||error);render();});
 },'search-filter');
 refine.setAttribute('aria-expanded',String(!!route.refine));
 if(state.session&&!['sports','publicTv','publicMovies','people'].includes(filters.scope))tools.append(refine);
 main.append(tools);
 if(state.local&&route.query&&['all','music'].includes(filters.scope)){
  const matches=localOwner().search(route.query).map(localItem);
  if(matches.length){
   const section=group('On this device');
   for(const item of matches){
    section.append(button(item.Name,()=>{
     state.back.push({...route});state.route={kind:'detail',item};
     routeController?.abort();
     render();
    },'list-row'));
   }
   main.append(section);
  }
 }
 if(state.session&&filters.scope==='library'){
  const sorting=node('div',undefined,'library-sort');
  sorting.append(searchChoice('Sort your library','sort',filters.sort,librarySearchSorts.filter(([key])=>canSearchSort(key)),sort=>startSearch(state.query,{...filters,sort})));
  if(!librarySearchSorts.some(([key])=>key!=='relevance'&&canSearchSort(key)))sorting.append(node('small','This server supports relevance order for search. Other sort options need an updated server.','secondary'));
  main.append(sorting);
 }
 const pooled=!!route.query&&!hasSearchFacets(filters)&&['all','movies','tvShows','music','people'].includes(filters.scope);
 if(!state.session){
  if(pooled&&search?.route===route){combinedResults(main,search);return;}
  for(const group of search?.catalogs||[])main.append(catalogResults(group));
  return;
 }
 if(route.refine&&!['sports','publicTv','publicMovies','people'].includes(filters.scope)){
  const panel=node('section',undefined,'search-refinements'),facets=state.facets;
  if(filters.scope==='library')panel.append(searchChoice('Media type','media-type',filters.mediaType,libraryMediaTypes,mediaType=>startSearch(state.query,{...filters,mediaType})));
  panel.append(searchChoice('Watch status','played',filters.played,[['','Any watch status'],['false','Unwatched'],['true','Watched']],played=>startSearch(state.query,{...filters,played})));
  panel.append(searchChoice('Favorites','favorite',filters.favorite?'true':'',[['','All titles'],['true','Favorites only']],value=>startSearch(state.query,{...filters,favorite:value==='true'})));
  const yearLabel=node('label','Release year'),yearInput=node('input');yearInput.type='number';yearInput.min='1800';yearInput.max='2200';yearInput.placeholder='Any year';yearInput.value=filters.year;yearInput.setAttribute('aria-label','Release year');
  yearInput.onchange=()=>startSearch(state.query,{...filters,year:yearInput.value});yearLabel.append(yearInput);panel.append(yearLabel);
  const studio=node('div');studio.append(facetLookup('studios',facets),searchChoice('Studio','studio',filters.studioID,[['','All studios'],...(facets?.studios||[]).map(value=>[value.id,value.name])],
   studioID=>startSearch(state.query,{...filters,studioID}),facets?.pending?.has('studios')||facets?.lookupBusy?.has('studios')||false));panel.append(studio);
  panel.append(tagRefinement(route,filters,facets));
  const collection=node('div');collection.append(facetLookup('collections',facets),searchChoice('Collection','collection',filters.collectionID,[['','All collections'],...(facets?.collections||[]).map(value=>[value.id,value.name])],
   collectionID=>startSearch(state.query,{...filters,collectionID}),facets?.pending?.has('collections')||facets?.lookupBusy?.has('collections')||false));panel.append(collection);
  main.append(panel);
  if(facets?.loading)main.append(node('p','Loading '+[...facets.pending].join(', ')+'…','loading'));
  if(facets?.truncated||Object.values(facets?.lookupTruncated||{}).some(Boolean))main.append(node('p','Use a studio or collection name to narrow more matches.','secondary'));
  for(const problem of Object.values(facets?.lookupProblems||{}))main.append(node('p',problem,'error'));
  if(facets?.problems.length){main.append(node('p',facets.problems.join(' '),'error'),button('Reload refinements',()=>{clearSearchFacets();loadSearchFacets();}));}
 }
 if(hasSearchFacets(filters))main.append(node('p','Filtering your library. The live guide is searched when these refinements are cleared.','secondary'),
  button('Clear refinements',()=>startSearch(state.query,{scope:filters.scope}),'plain'));
 if(pooled&&search?.route===route){
  combinedResults(main,search);
  if(search.sports?.length){main.append(node('h2','Sports events'));appendSportsCards(main,search.sports);}
  return;
 }
 if(filters.scope==='publicTv'){for(const group of search?.catalogs||[])main.append(catalogResults(group));return;}
 if(search?.route===route)for(const page of search.pages){
  if(!page.items.length&&!page.window.errors.size)continue;
  const section=node('section',undefined,'search-results');section.append(node('h2',page.title));
  const guide=['channels','programmes'].includes(page.lane);
  const makeRow=item=>{
   if(!guide)return searchPoster(item);
   const result=row(item,()=>selectGuideResult(item),[subtitle(item),programmeTime(item),item.ChannelName].filter(Boolean).join(' · '));
   result.dataset.focusKey='guide-result|'+id(item.Id);return result;
  };
  section.append(virtualList(page.window,{row:makeRow,kind:guide?'rows':'posters',local:true,label:page.title}));
  main.append(section);
 }
 if(search?.route===route){
  for(const group of search.catalogs||[])if(!group.optional||group.items.length||group.loading||group.unavailable)main.append(catalogResults(group));
  if(search.sports?.length){main.append(node('h2','Sports events'));appendSportsCards(main,search.sports);}
 }
 for(const problem of search?.problems||[])main.append(node('p',problem,'error'));
 if(!route.loading&&!search?.pages.some(page=>page.items.length)){
  if(!searched)searchBrowse(main,search);
  else if(!search?.problems.length&&!search?.catalogs?.some(group=>group.items.length)&&!search?.sports?.length)main.append(empty('No matches in connected resources','Try a different title or clear your filters.'));
 }
}
function appendSportsCards(main,games){
 if(games.length){
  const grid=node('div',undefined,'sports-grid');
  for(const game of games){
   const card=node('section',undefined,'sports-card'),event=game.event||{};
   card.append(node('small',String(event.league_name||game.kind||'Sports').slice(0,128)),
    node('h2',String(event.name||game.title||game.native_title||'Sports broadcast').slice(0,256)));
   for(const team of (Array.isArray(event.competitors)?event.competitors:[]).slice(0,4)){
    const score=node('div',undefined,'score-row');score.append(node('span',String(team.short_name||team.name||team.abbreviation||'').slice(0,128)),
     node('strong',String(team.score||'').slice(0,24)));card.append(score);
   }
   const start=new Date(game.native_start||game.start||event.date),time=Number.isNaN(start.valueOf())?'':start.toLocaleString();
   if(event.detail||time)card.append(node('p',String(event.detail||time).slice(0,256),'secondary'));
   if(uuid(game.channel_id))card.append(action(game.channel_name?'Open '+String(game.channel_name).slice(0,128):'Open channel',
    ()=>openItem({Id:game.channel_id,Name:game.channel_name||'Live TV',Type:'TvChannel'}),'','live'));
   grid.append(card);
  }
  main.append(grid);
 }
}

let activeSportsDiscovery=null;
function discoveryCaption(input){
 return input.operation==='publicSportsDirectory'?(input.sport?'Competitions':'Explore sports'):
  input.operation==='publicSportsCompetition'?'Events':
  input.operation==='publicSportsEventContests'?'Matches and sessions':'Participants';
}
async function openSportsDiscovery(input={operation:'publicSportsDirectory'},title='Explore sports'){
 const module=window.BluefinSportsDiscovery;if(!module)throw Error('Reload Bluefin to explore sports.');
 input=module.request(input);rememberBrowsePosition();
 const previous={...state.route};delete previous.window;delete previous.discoveryTransport;delete previous.discoveryVisualHistory;
 state.back.push(previous);state.tab='Sports';
 state.route={kind:'sports_discovery',title,discoveryInput:input};
 await loadRoute();
}
async function loadSportsDiscovery(route,controller,current){
 const module=window.BluefinSportsDiscovery;if(!module)throw Error('Reload Bluefin to explore sports.');
 const epoch=state.epoch,session=state.session,input=module.request(route.discoveryInput);
 const same=route.window&&JSON.stringify(route.window.request)===JSON.stringify(input);
 if(!same){route.window?.stop();route.window=null;}
 route.discoveryTransport={current,controller};
 if(!route.window)route.window=module.create(input,{
  current:()=>!pageRetired&&state.route===route&&state.epoch===epoch&&state.session===session,
  read:(selection,signal)=>{const binding=route.discoveryTransport;binding.current();return publicSportsRead(selection,signal,binding.current);},
  changed:()=>{if(state.route===route&&!pageRetired)render();}
 });
 const model=route.window;activeSportsDiscovery=model;
 controller.signal.addEventListener('abort',()=>model.pause(),{once:true});
 model.resume();current();
 const desired=Math.max(0,model.desired[0]||0);
 const start=[...model.starts.keys()].filter(at=>at<=desired).sort((a,b)=>b-a)[0]??0;
 const preferences=(async()=>{
  try{
   const value=session?validSportsPreferences(await api('sports/api/v1/preferences')):localSportsPreferences();
   current();state.sportsPreferences=value;route.followError='';render();
  }catch(error){current();route.followError='Following could not refresh. Select Follow to retry.';render();}
 })();
 await Promise.all([model.requestPage(start),preferences]);current();
 if(input.date===sportsDay()||model.latest?.event?.status?.state==='in'||model.latest?.contest?.status?.state==='in')scheduleSportsRefresh(route);
}

function rememberSportsFollowName(target,name,competition){
 const module=window.BluefinSportsDiscovery,key=module.followKey(target);
 const label=value=>typeof value==='string'&&value.length>0&&new TextEncoder().encode(value).length<=256&&!/[\u0000-\u001f\u007f-\u009f]/.test(value);
 if(!label(name)||!label(competition))return;
 sportsFollowNames.delete(key);sportsFollowNames.set(key,{name,competition});
 while(sportsFollowNames.size>256)sportsFollowNames.delete(sportsFollowNames.keys().next().value);
}

function applyDiscoveryVisualUpdates(){
 const updates=discoveryVisualUpdates;discoveryVisualUpdates=[];for(const update of updates)update();
}

function sportsDiscoveryTarget(route,participant,member=null){
 const module=window.BluefinSportsDiscovery;module.participant(participant);
 return module.followTarget({competitionId:route.discoveryInput.competitionId,participantKind:member?'athlete':participant.kind,participantId:member?member.id:participant.id});
}
async function writeSportsFollow(target,enabled,current=()=>{}){
 const module=window.BluefinSportsDiscovery,epoch=state.epoch,session=state.session;
 target=module.followTarget(target);current();
 const saved=session?validSportsPreferences(await api('sports/api/v1/preferences')):(state.sportsPreferences||localSportsPreferences());
 assertLive(epoch,session);current();
 const preferences=module.editFollow(saved.preferences,target,enabled);
 try{
  const result=await saveSportsPreferences({version:saved.version,preferences});
  assertLive(epoch,session);current();state.sportsPreferences=result;
 }catch(error){
  assertLive(epoch,session);current();
  if(error.status===412||/HTTP 412/.test(String(error.message||error))){
   const latest=validSportsPreferences(await api('sports/api/v1/preferences'));
   assertLive(epoch,session);current();state.sportsPreferences=latest;
   throw Error('Your follows changed on another device. Review them and tap Follow again.');
  }
  throw error;
 }
}
async function followDiscoveryParticipant(route,participant,member=null){
 const module=window.BluefinSportsDiscovery,target=sportsDiscoveryTarget(route,participant,member);
 const current=()=>{
  if(pageRetired||state.route!==route||route.participantId!==participant.id)throw Object.assign(Error('This participant view changed.'),{name:'AbortError'});
  const selected=route.window?.items().find(row=>row.id===participant.id&&row.kind===participant.kind);
  if(!selected||member&&!selected.members?.some(row=>row.id===member.id))throw Object.assign(Error('Return to the selected participant page to follow it.'),{name:'AbortError'});
 };
 current();const enabled=!module.followed(state.sportsPreferences?.preferences,target);
 await writeSportsFollow(target,enabled,current);
}
function discoveryFollowButton(route,participant,member=null){
 const target=sportsDiscoveryTarget(route,participant,member),name=member?.name||participant.name;
 const competition=route.window?.latest?.competition;
 if(competition)rememberSportsFollowName(target,name,competition.nameStatus==='publisherName'?competition.name:competition.id);
 const follows=window.BluefinSportsDiscovery.followed(state.sportsPreferences?.preferences,target);
 const control=action((follows?'Unfollow ':'Follow ')+name,()=>followDiscoveryParticipant(route,participant,member),'team-follow','star');
 control.dataset.focusKey='sports-follow|'+window.BluefinSportsDiscovery.followKey(target);
 control.setAttribute('aria-pressed',String(follows));return control;
}
function discoveryFollowingView(route){
 const module=window.BluefinSportsDiscovery,targets=module.followedTargets(state.sportsPreferences?.preferences);
 if(!targets.length)return null;
 const section=node('section',undefined,'sports-detail-card');
 section.append(node('h2','Following'),node('p',state.session?'Saved with this account.':'Saved on this device.','secondary'));
 const date=node('input');date.type='date';date.value=route.discoveryFollowingDate||sportsDay();
 date.setAttribute('aria-label','Following date');date.dataset.focusKey='sports-following-date';
 date.addEventListener('change',()=>perform(async()=>{if(state.route!==route)return;route.discoveryFollowingDate=module.day(date.value);render();}));
 section.append(date);
 const list={count:()=>targets.length,known:true,total:targets.length,at:index=>targets[index],contains:index=>index<targets.length,
  errors:new Map(),pending:new Map(),revision:0,ensure(){},retry(){},scrollTop:route.discoveryFollowingScroll?.scrollTop||0};
 section.append(virtualList(list,{kind:'sports',local:true,label:'Followed participants',row:target=>{
  const key=module.followKey(target),observed=sportsFollowNames.get(key);
  const label=observed?.name||target.participantKind+' '+target.participantId;
  const competition=observed?.competition||target.competitionId;
  const row=node('div',undefined,'sports-discovery-row');
  row.append(node('strong',label),node('small',competition));
  const controls=node('div',undefined,'actions');
  const open=action('Open competition',()=>{if(state.route!==route)return;return openSportsDiscovery({operation:'publicSportsCompetition',
   competitionId:target.competitionId,date:module.day(route.discoveryFollowingDate||sportsDay())},competition);});
  open.dataset.focusKey='sports-following|'+key+'|open';
  const remove=action('Unfollow '+label,()=>writeSportsFollow(target,false,()=>{
   if(pageRetired||state.route!==route)throw Object.assign(Error('This Sports view changed.'),{name:'AbortError'});
  }));
  remove.dataset.focusKey='sports-following|'+key+'|remove';controls.append(open,remove);row.append(controls);return row;
 }}));
 route.discoveryFollowingScroll=list;return section;
}

function discoveryVisual(input,envelope,saved=false){
 const visual=window.BluefinSportsDiscovery.visualState(input,envelope);if(!visual)return null;
 const route=state.route,epoch=state.epoch,session=state.session,changes=[];
 const key=JSON.stringify([input.competitionId,input.date,input.eventId,input.contestId,input.participantIds||null,input.detail===true]);
 const history=route.kind==='sports_discovery'?(route.discoveryVisualHistory??=new Map()):null;
 const previous=history?.get(key),observed=Date.parse(envelope.fetchedAt);
 const animate=!saved&&previous?.epoch===epoch&&previous?.session===session&&previous.observed<=observed;
 const changed=(element,frames)=>{if(animate)changes.push({element,frames});};
 const box=node('section',undefined,'sports-discovery-visual');box.setAttribute('aria-label',saved?'Saved reported game state':'Reported live game state');
 box.append(node('h3',saved?'Saved reported field state':'Reported live game state'),node('p',visual.status,'secondary'));
 if(visual.field){
  const field=visual.field,line=node('div',undefined,'sports-reported-field');line.setAttribute('role','img');
  line.setAttribute('aria-label','Ball '+field.yardsToEndzone+' yards from scoring end zone'+(field.firstDown!=null?'; first-down line '+field.firstDown+' yards from scoring end zone':''));
  for(const amount of [0,25,50,75,100]){const tick=node('span',String(100-amount),'sports-field-tick');tick.style.left=amount+'%';line.append(tick);}
  const marker=node('span','Ball','sports-field-marker');marker.style.left=(100-field.yardsToEndzone)+'%';marker.dataset.yards=String(field.yardsToEndzone);line.append(marker);
  if(previous?.visual.field&&previous.visual.field.yardsToEndzone!==field.yardsToEndzone)changed(marker,[{left:(100-previous.visual.field.yardsToEndzone)+'%'},{left:(100-field.yardsToEndzone)+'%'}]);
  if(field.firstDown!=null){const first=node('span','First down','sports-field-first-down');first.style.left=(100-field.firstDown)+'%';first.dataset.yards=String(field.firstDown);line.append(first);
   if(previous?.visual.field?.firstDown!=null&&previous.visual.field.firstDown!==field.firstDown)changed(first,[{left:(100-previous.visual.field.firstDown)+'%'},{left:(100-field.firstDown)+'%'}]);}
  box.append(line,node('p',field.downAndDistance||'Distance to scoring end zone reported by the provider.'));
 }
 if(visual.baseball){
  const data=visual.baseball,diamond=node('div',undefined,'sports-reported-bases');diamond.setAttribute('role','group');diamond.setAttribute('aria-label','Reported base occupancy');
  for(let index=0;index<3;index++){
   const occupancy=data.bases[index],label=['First','Second','Third'][index]+' base';
   const entry=node('div',undefined,'sports-reported-base base-'+(index+1));entry.dataset.occupancy=occupancy===null?'unknown':occupancy?'occupied':'empty';
   entry.setAttribute('aria-label',label+': '+(occupancy===null?'not reported':occupancy?'occupied':'empty'));
   const mark=node('span',occupancy===null?'?':'','base-diamond');
   entry.append(mark,node('span',label));diamond.append(entry);
   if(previous?.visual.baseball&&previous.visual.baseball.bases[index]!==occupancy)changed(mark,[{opacity:0.35},{opacity:1}]);
  }
  box.append(diamond);
  const counts=[];
  if(data.inning!=null)counts.push((data.half?data.half+' of ':'')+'inning '+data.inning);
  for(const field of ['balls','strikes','outs'])if(data[field]!=null)counts.push(field+': '+data[field]);
  if(counts.length)box.append(node('p',counts.join(' · ')));
 }
 if(history&&!saved&&!state.busy&&!route.loading&&!route.window?.pending.size&&!route.window?.refreshing)discoveryVisualUpdates.push(()=>{
  if(pageRetired||state.route!==route||state.epoch!==epoch||state.session!==session||box.isConnected===false)return;
  if(previous&&previous.observed>observed)return;
  history.delete(key);history.set(key,{visual,observed,epoch,session});while(history.size>2)history.delete(history.keys().next().value);
  let motion=false;try{motion=typeof window.matchMedia==='function'&&!window.matchMedia('(prefers-reduced-motion: reduce)').matches;}catch(_){}
  if(motion)for(const {element,frames}of changes)if(typeof element.animate==='function')try{element.animate(frames,{duration:220,easing:'ease-out'});}catch(_){}
 });
 return box;
}

function discoveryParticipantDetails(participant,route){
 const module=window.BluefinSportsDiscovery;module.participant(participant);
 const box=node('section',undefined,'sports-detail-card');
 box.append(node('h2',participant.name),discoveryFollowButton(route,participant));
 if(participant.score!=null)box.append(node('p','Score: '+participant.score));
 if(participant.side)box.append(node('p',participant.side==='home'?'Home':'Away','secondary'));
 if(participant.winner===true)box.append(node('p','Winner'));
 if(participant.members?.length){box.append(node('h3','Roster'));for(const member of participant.members){box.append(node('p',member.name));if(member.id)box.append(discoveryFollowButton(route,participant,member));}}
 if(participant.metrics?.length){
  const table=node('dl',undefined,'sports-discovery-metrics');
  for(const metric of participant.metrics){table.append(node('dt',metric.label),node('dd',metric.value));}box.append(table);
 }
 const addSegments=(values,target)=>{
  for(const score of values){
   const entry=node('li'),label=score.label||(score.period!=null?'Period '+score.period:'Reported score');
   entry.append(node('span',label+': '+score.value+(score.tiebreak!=null?' · Tiebreak '+score.tiebreak:'')));
   if(score.children?.length){const nested=node('ul');addSegments(score.children,nested);entry.append(nested);}target.append(entry);
  }
 };
 if(participant.segments?.length){box.append(node('h3','Score breakdown'));const list=node('ul');addSegments(participant.segments,list);box.append(list);}
 if(!participant.metrics?.length&&!participant.segments?.length)box.append(node('p','The provider has not reported detailed statistics for this participant.','secondary'));
 return box;
}
function discoveryCoverage(value,input,event){
 const module=window.BluefinSportsDiscovery,report=module.coverage(value,input,event);
 if(!report)return null;
 const box=node('section',undefined,'sports-detail-card');box.append(node('h2','Reported event coverage'));
 box.append(node('p','These are listings for the parent event. They do not establish which sessions are carried or access in your region.','secondary'));
 for(const offer of report.offers){
  const entry=node('article'),link=node('a','Open provider listing');link.href=offer.sourceUrl;link.target='_blank';link.rel='noopener noreferrer';link.referrerPolicy='no-referrer';
  link.dataset.focusKey='sports-listing|'+input.eventId+'|'+offer.id;
  entry.append(node('h3',offer.broadcaster+' · '+offer.medium));
  const labels=[offer.market,offer.reportedCountry?'Reported region: '+offer.reportedCountry:null,offer.language,'Access and territory unverified'].filter(Boolean);
  entry.append(node('p',labels.join(' · '),'secondary'),link);box.append(entry);
 }
 if(!report.offers.length)box.append(node('p','No broadcast listings were reported for this event.'));
 box.append(node('small','Observed '+new Date(report.observedAt).toLocaleString()));return box;
}

function discoverySummaryView(route,model){
 const base=model.latest?.contest;if(!base?.detailCapabilities)return null;
 const box=node('section',undefined,'sports-detail-card'),caps=base.detailCapabilities;
 if(!caps.summary){
  if(caps.plays==='unsupported')box.append(node('p','This contest format does not provide the detailed play feed in Bluefin. Participant results and reported statistics remain available.','secondary'));
  return box;
 }
 box.append(node('h2','Game details'));
 const actions=node('div',undefined,'actions');
 if(model.detailLoading)actions.append(button('Cancel details',()=>model.cancelDetail()));
 else actions.append(action(model.detail?'Refresh details':model.detailError?'Retry details':'Load details',()=>model.loadDetail(),'primary'));
 box.append(actions);
 if(model.detailError)box.append(node('p',model.detailError+' The current contest results remain above.','error'));
 if(model.detailLoading)box.append(node('p','Loading the provider’s exact game summary…','loading'));
 const envelope=model.detail;
 if(!envelope)return box;
 const game=envelope.contest,team=id=>game.participants.find(row=>row.id===id)?.name||id;
 box.append(node('small',(model.detailStale?'Saved summary · ':'Summary · ')+new Date(envelope.fetchedAt).toLocaleString()));
 const table=(title,rows)=>{
  if(!rows?.length)return;
  const section=node('section'),grid=node('table',undefined,'sports-discovery-stats'),head=node('tr');
  head.append(node('th','Statistic'),node('th',game.participants[0].name),node('th',game.participants[1].name));grid.append(head);
  for(const row of rows){const line=node('tr');line.append(node('th',row.label),node('td',row.home??'Not reported'),node('td',row.away??'Not reported'));grid.append(line);}
  section.append(node('h3',title),grid);box.append(section);
 };
 const visual=discoveryVisual({...route.discoveryInput,detail:true},envelope,model.detailStale);if(visual)box.append(visual);
 const report=game.reportedState,reported=[];
 if(report?.possessionTeamId)reported.push('Possession: '+team(report.possessionTeamId));
 if(game.football){
  const field=game.football;reported.push(field.downAndDistance,'Yards to end zone: '+field.yardsToEndzone);
  if(field.firstDown)reported.push('First down: '+field.firstDown.yardsToGain+' yards to gain · '+field.firstDown.yardsToEndzone+' yards to end zone');
 }
 if(report?.baseball){
  const ball=report.baseball;
  if(ball.inning!=null)reported.push((ball.half?ball.half[0].toUpperCase()+ball.half.slice(1)+' of ':'')+'inning '+ball.inning);
  for(const key of ['balls','strikes','outs'])if(ball[key]!=null)reported.push(key[0].toUpperCase()+key.slice(1)+': '+ball[key]);
  for(const [key,label]of [['onFirst','First base'],['onSecond','Second base'],['onThird','Third base']])if(typeof ball[key]==='boolean')reported.push(label+': '+(ball[key]?'occupied':'empty'));
 }
 if(reported.length)box.append(node('p',reported.join(' · '),'sports-status-detail'));
 table('Reported state',report?.metrics);table('Statistics',game.stats);
 if(!game.stats.length)box.append(node('p','Statistics have not been reported in this summary.','secondary'));
 if(game.latestPlay)box.append(node('h3','Latest play'),node('p',game.latestPlay.text));
 const filters=node('div',undefined,'sports-controls');
 if(game.drives.length){
  const select=node('select');select.setAttribute('aria-label','Drive filter');select.dataset.focusKey='sports-discovery-drives';
  for(const [value,label]of [['all','All drives'],['scoring','Scoring drives']]){const option=node('option',label);option.value=value;select.append(option);}
  select.value=route.discoveryDriveFilter||'all';select.addEventListener('change',()=>{route.discoveryDriveFilter=select.value;route.discoveryDriveId=null;render();});filters.append(select);
  const drives=game.drives.filter(drive=>select.value!=='scoring'||drive.scoring===true);
  for(const drive of drives){
   const label=[drive.teamId?team(drive.teamId):null,drive.description||drive.result||'Reported drive'].filter(Boolean).join(' · ');
   const control=button(label,()=>{route.discoveryDriveId=drive.id;render();},'plain');
   control.dataset.focusKey='sports-discovery-drive|'+game.id+'|'+drive.id;filters.append(control);
  }
  if(!drives.length)filters.append(node('p','No scoring drives were reported.'));
  if(route.discoveryDriveId)filters.append(button('Show all selected drives',()=>{route.discoveryDriveId=null;render();}));
 }
 box.append(filters);
 let plays=game.plays;
 if(route.discoveryDriveId){const selected=game.drives.find(drive=>drive.id===route.discoveryDriveId);if(selected){const ids=new Set(selected.playIds);plays=plays.filter(play=>ids.has(play.id));}else route.discoveryDriveId=null;}
 else if(route.discoveryDriveFilter==='scoring'&&game.drives.length){const ids=new Set(game.drives.filter(drive=>drive.scoring===true).flatMap(drive=>drive.playIds));plays=plays.filter(play=>ids.has(play.id));}
 box.append(node('h3','Play by play'));
 if(plays.length){
  const list={count:()=>plays.length,known:true,total:plays.length,at:index=>plays[index],contains:index=>index<plays.length,
   errors:new Map(),pending:new Map(),revision:0,ensure(){},retry(){},scrollTop:route.discoveryPlaysModel?.scrollTop||0};
  box.append(virtualList(list,{kind:'sports',local:true,label:'Reported plays',row:play=>{
   const entry=button('',()=>{route.discoveryPlayId=play.id;render();},'sports-discovery-row');entry.dataset.focusKey='sports-discovery-play|'+game.id+'|'+play.id;
   entry.append(node('strong',play.text),node('small',[play.period!=null?'Period '+play.period:null,play.clock,play.scoring?'Scoring play':null,play.teamId?team(play.teamId):null].filter(Boolean).join(' · ')));
   if(play.homeScore!=null||play.awayScore!=null)entry.append(node('small',game.participants[0].name+' '+(play.homeScore??'not reported')+' · '+game.participants[1].name+' '+(play.awayScore??'not reported')));
   return entry;
  }}));
  route.discoveryPlaysModel=list;
  const selected=game.plays.find(play=>play.id===route.discoveryPlayId);
  if(selected){const detail=node('section',undefined,'sports-detail-card');detail.append(node('h3','Selected play'),node('p',selected.text),button('Close selected play',()=>{route.discoveryPlayId=null;render();}));box.append(detail);}
 }else box.append(node('p',game.plays.length?'No retained plays match the selected drive.':'Play-by-play has not been reported in this summary.','secondary'));
 return box;
}

function sportsDiscoveryView(main){
 const module=window.BluefinSportsDiscovery,route=state.route,model=route.window,input=route.discoveryInput;
 if(!module||!model){main.append(node('p','Loading sports discovery…','loading'));return;}
 const value=model.latest;
 const controls=node('div',undefined,'sports-controls');
 controls.append(action('Refresh',()=>model.refresh(),'plain','refresh'));
 if(model.pending.size||model.refreshing)controls.append(button('Cancel loading',()=>{clearTimeout(sportsRefreshTimer);model.pause();}));
 else if(model.paused)controls.append(action('Resume loading',()=>model.refreshPending?model.retryRefresh():loadRoute()));
 if(model.refreshing)main.append(node('p','Refreshing the current selection. Saved results remain available.','loading'));
 if(model.refreshError){main.append(node('p',model.refreshError,'error'));controls.append(action(/five empty/.test(model.refreshError)?'Continue refresh':'Retry refresh',()=>model.retryRefresh()));}
 if(route.followError)main.append(node('p',route.followError,'notice'));
 if(input.operation==='publicSportsDirectory'&&!input.sport){const follows=discoveryFollowingView(route);if(follows)main.append(follows);}
 if(input.date){
  const date=node('input');date.type='date';date.value=input.date;date.setAttribute('aria-label','Sports date');date.dataset.focusKey='sports-discovery-date';
  date.addEventListener('change',()=>perform(()=>openSportsDiscovery({...input,date:module.day(date.value)},route.title)));
  controls.append(date);
 }
 main.append(controls);
 if(value?.competition)main.append(node('h2',value.competition.name));
 if(value?.event){main.append(node('h2',value.event.name),node('p',module.statusText(value.event.status),'secondary'));}
 if(value?.contest){
  const contest=value.contest;main.append(node('h3',contest.name||'Contest'),node('p',module.statusText(contest.status)));
  if(contest.grouping?.name)main.append(node('p',contest.grouping.name,'secondary'));
  if(contest.round)main.append(node('p',contest.round,'secondary'));
  if(contest.kind==='leaderboard')main.append(node('p','Participant order follows the provider. A reported position is shown only when present in its statistics.','secondary'));
  if(contest.status.state==='in'){
   const reported=contest.state||{},details=[];
   if(reported.possessionParticipantId){const participant=model.items().find(row=>row.id===reported.possessionParticipantId);if(participant)details.push('Possession: '+participant.name);}
   if(reported.downAndDistance)details.push(reported.downAndDistance);
   if(reported.yardsToEndzone!=null)details.push('Yards to end zone: '+reported.yardsToEndzone);
   for(const key of ['balls','strikes','outs'])if(reported[key]!=null)details.push(key[0].toUpperCase()+key.slice(1)+': '+reported[key]);
   for(const [key,label]of [['onFirst','First base'],['onSecond','Second base'],['onThird','Third base']])if(typeof reported[key]==='boolean')details.push(label+': '+(reported[key]?'occupied':'empty'));
   if(details.length)main.append(node('p',details.join(' · '),'sports-status-detail'));
  }
 }
 if(value?.contest){const visual=discoveryVisual(input,value,model.paused||model.stale);if(visual)main.append(visual);}
 if(model.paused||model.stale)main.append(node('p','Saved results. Refresh to check the current provider response.','notice'));
 const availability=value?.availability;
 if(availability==='unsupported')main.append(empty('This event format is not available','The provider returned records that Bluefin cannot identify safely. This does not mean no events are taking place.'));
 else if(availability==='partial')main.append(node('p','Some provider records are unsupported. The identifiable events are shown below.','notice'));
 if(value?.unsupportedRecords>0)main.append(node('p',value.unsupportedRecords+' provider records did not include a usable identity.','secondary'));
 const rows=virtualList(model,{kind:'sports',label:discoveryCaption(input),row:row=>{
  const selected=module.selection(input,row);
  const entry=selected?action('',()=>openSportsDiscovery(selected,model.name(row)),'sports-discovery-row'):
   button('',()=>{route.participantId=row.id;render();},'sports-discovery-row');
  entry.dataset.focusKey='sports-discovery|'+input.operation+'|'+(input.competitionId||input.sport||'sports')+'|'+(input.eventId||'')+'|'+(input.contestId||'')+'|'+row.id;
  entry.append(node('strong',model.name(row)));
  if(row.nameStatus&&model.nameStatus(row)==='providerKey')entry.append(node('small','Provider key · name unavailable'));
  if(row.kind)entry.append(node('small',({teamMatch:'Team match',athleteMatch:'Athlete match',leaderboard:'Leaderboard',tournament:'Tournament or multiple sessions',unsupported:'Unsupported format',team:'Team',athlete:'Athlete',roster:'Roster'})[row.kind]||row.kind));
  if(row.status)entry.append(node('small',module.statusText(row.status)));
  if(row.score!=null)entry.append(node('strong',row.score));
  if(row.participants?.length)entry.append(node('small',row.participants.map(p=>p.name+(p.score!=null?' '+p.score:'')).join(' · ')));
  if(row.contestCount!=null&&row.kind==='tournament')entry.append(node('small',row.contestCount+' reported contests'));
  return entry;
 }});
 main.append(rows);
 if(model.known&&model.total===0&&!model.errors.size&&availability!=='unsupported')main.append(empty('No results reported',input.date?'Choose another date or competition.':'The provider has no entries for this selection.'));
 const summary=discoverySummaryView(route,model);if(summary)main.append(summary);
 if(route.participantId){
  const selected=model.items().find(row=>row.id===route.participantId);
  if(selected)main.append(discoveryParticipantDetails(selected,route),button('Close participant details',()=>{route.participantId=null;render();}));
  else main.append(node('p','Return to this participant in the list to view its current details.','secondary'));
 }
 if(value?.coverage){const box=discoveryCoverage(value.coverage,input,value.event);if(box)main.append(box);}
 if(value)main.append(node('p','ESPN · Updated '+new Date(value.fetchedAt).toLocaleString(),'sports-attribution'));
}

const sportsLeagues=[['nhl','NHL'],['nfl','NFL'],['nba','NBA'],['mlb','MLB'],['wnba','WNBA'],['epl','Premier League'],['mls','MLS']];
let sportsRefreshTimer=null;
function sportsDay(offset=0){const date=new Date();date.setDate(date.getDate()+offset);return date.getFullYear()+'-'+String(date.getMonth()+1).padStart(2,'0')+'-'+String(date.getDate()).padStart(2,'0');}
function sportsDateLabel(value){const date=new Date(value+'T12:00:00');return Number.isFinite(date.valueOf())?date.toLocaleDateString(undefined,{weekday:'short',month:'short',day:'numeric'}):value;}
function sportsEnvelope(value,key,league){
 if(value?.schema!==1||value.provider!=='ESPN'||value.league!==league)throw Error('The server returned invalid sports information.');
 if(key==='event'){if(!value.event||!/^[0-9]{1,20}$/.test(value.event.id))throw Error('The game could not be loaded.');}
 else if(!Array.isArray(value[key])||value[key].length>400)throw Error('The server returned too much sports information.');
 return value;
}
function validSportsPreferences(value){
 if(!Number.isSafeInteger(value?.version)||value.version<0||value.preferences?.schema!==1||!['sports','leagues','conferences','teams','players'].every(key=>Array.isArray(value.preferences[key])&&value.preferences[key].length<=256&&value.preferences[key].every(id=>typeof id==='string'&&id.length<=128)))throw Error('Your Sports preferences could not be read.');
 if(value.preferences.followTargets!==undefined){if(!window.BluefinSportsDiscovery)throw Error('Reload Bluefin to read followed participants.');window.BluefinSportsDiscovery.validateFollowTargets(value.preferences.followTargets);}
 if(window.BluefinSportsDiscovery&&window.BluefinSportsDiscovery.followCount(value.preferences)>256)throw Error('Choose at most 256 followed participants.');
 return value;
}
let publicSportsBlockedUntil=0;
async function publicSportsRead(input,signal,current){
 current();if(Date.now()<publicSportsBlockedUntil)throw Error('The score provider is busy. Try again after its retry delay.');
 const engine=await runtime().engine();current();
 if(typeof engine.webPublicSportsPrepare!=='function'||typeof engine.webPublicSportsComplete!=='function')throw Error('Reload Bluefin to load public scores.');
 const request=JSON.stringify(input),prepared=JSON.parse(engine.webPublicSportsPrepare(request));
 const url=new URL(prepared.url);
 if(window.BluefinSportsDiscovery?.OPS.has(input.operation))window.BluefinSportsDiscovery.preparedURL(input,prepared);
 else if(url.origin!=='https://site.api.espn.com'||!url.pathname.startsWith('/apis/')||url.username||url.password||url.hash||prepared.maxBytes!==2097152)throw Error('Invalid public score route.');
 let body;
 try{body=await publicCatalogJson(url,signal,prepared.maxBytes,{'Accept':'application/json'},8000);}
 catch(error){current();if([429,503].includes(error.status))publicSportsBlockedUntil=Date.now()+Math.min(900000,Math.max(1000,error.retryAfterMs||60000))+Math.floor(Math.random()*250);throw error;}
 current();const result=JSON.parse(engine.webPublicSportsComplete(request,JSON.stringify(body)));current();return result;
}
function localSportsPreferences(){
 const empty={version:0,preferences:{schema:1,sports:[],leagues:[],conferences:[],teams:[],players:[],all_conferences:true,all_teams:true,all_players:true,home:true,away:true,native_home:true,auto_record:false,sports_only:false,completed:true}};
 try{const raw=localStorage.getItem('bluefin.sports.preferences.v1');if(raw&&raw.length<=60000)return validSportsPreferences(JSON.parse(raw));}catch(_){}
 return empty;
}
async function sportsProviderFallback(path,query,input,get,signal,current,key){
 if(state.session){try{const value=await get(path,query);current();return sportsEnvelope(value,key,input.league);}catch(error){current();if(error.name==='AbortError')throw error;}}
 return publicSportsRead(input,signal,current);
}
async function loadSports(route,get,current,signal){
 route.league=sportsLeagues.some(([key])=>key===route.league)?route.league:'nhl';route.date ||= sportsDay();
 route.boardLoading=true;route.boardError='';route.guideError='';route.sports=[];
 const board=sportsProviderFallback('sports/api/v1/scoreboard',[['league',route.league],['date',route.date]],
  {operation:'publicSportsScoreboard',league:route.league,date:route.date},get,signal,current,'events').then(value=>{
  current();route.board=sportsEnvelope(value,'events',route.league);route.boardLoading=false;render();
 },error=>{current();route.boardLoading=false;route.boardError=String(error.message||error);render();});
 const preferences=state.session?get('sports/api/v1/preferences').then(value=>{current();state.sportsPreferences=validSportsPreferences(value);render();},()=>{current();}):Promise.resolve().then(()=>{current();state.sportsPreferences=localSportsPreferences();});
 const guide=state.session?get('sports/api/v1/home').then(feed=>{
  current();if(feed?.schema===1&&Array.isArray(feed.local_broadcasts)&&feed.local_broadcasts.length<=400)route.sports=feed.local_broadcasts;
 },error=>{current();if(![403,404].includes(error.status))route.guideError='Your local broadcasts could not refresh.';}):Promise.resolve();
 await Promise.all([board,preferences,guide]);current();
 if(route.date===sportsDay()||route.board?.events.some(event=>event.status?.state==='in'))scheduleSportsRefresh(route);
}
function scheduleSportsRefresh(route){
 clearTimeout(sportsRefreshTimer);
 sportsRefreshTimer=setTimeout(()=>{
  if(pageRetired||state.route!==route)return;
  if(document.hidden||state.busy||route.loading){scheduleSportsRefresh(route);return;}
  loadRoute().then(()=>{
   if(state.route===route&&route.kind!=='sports_discovery')render();
  },error=>{
   if(state.route!==route||error.name==='AbortError')return;
   state.error=String(error.message||error);render();
  });
 },30000);
}
async function loadSportsDetail(route,get,current,signal){
 const event=route.event,selection={id:event.id,league:route.league,name:event.name,shortName:event.shortName??null,date:event.date??null,
  homeId:String(event.home?.id||''),awayId:String(event.away?.id||''),venue:event.venue??null,broadcasts:event.broadcasts||[]};
 const tasks=[
  sportsProviderFallback('sports/api/v1/events/'+route.league+'/'+event.id,[],{operation:'publicSportsEvent',league:route.league,event:selection},get,signal,current,'event')
   .then(value=>{current();const detail=sportsEnvelope(value,'event',route.league);
    if(detail.event.id!==event.id||detail.event.league!==route.league||String(detail.event.home?.id)!==selection.homeId||String(detail.event.away?.id)!==selection.awayId)throw Error('The provider returned a different game.');
    const presentation=sportsDetailPresentation(detail);route.event=detail.event;route.sportsDetail=detail;route.sportsPresentation=presentation;
    route.players=sportsGamePlayers(detail,route.league);route.detailError='';render();},error=>{current();route.detailError=String(error.message||error);}),
  sportsProviderFallback('sports/api/v1/standings/'+route.league,[],{operation:'publicSportsStandings',league:route.league},get,signal,current,'groups')
   .then(value=>{current();route.standings=sportsEnvelope(value,'groups',route.league);render();},error=>{current();route.standingsError=String(error.message||error);})
 ];
 await Promise.all(tasks);current();if(route.event.status?.state==='in')scheduleSportsRefresh(route);
}
async function openSportsEvent(event,league){if(!/^[0-9]{1,20}$/.test(event?.id)||!sportsLeagues.some(([key])=>key===league))throw Error('Invalid game.');state.back.push({...state.route});state.route={kind:'sports_detail',title:'Game',league,event,detailTab:'stats',keyPlays:true,playLimit:60};await loadRoute();}
function sportsTeamName(team){return String(team?.shortName||team?.name||team?.abbreviation||'Team').slice(0,128);}
function sportsTeamKey(team,league){return 'espn:'+league+':'+team.id;}
function sportsFollowed(team,league){const module=window.BluefinSportsDiscovery;if(module){const target=module.legacyFollowTarget(sportsTeamKey(team,league));if(target)return module.followed(state.sportsPreferences?.preferences,target);}const teams=state.sportsPreferences?.preferences?.teams||[];return teams.includes(sportsTeamKey(team,league))||teams.includes(String(team.id));}
async function saveSportsPreferences(value){
 const epoch=state.epoch,session=state.session,mode=state.mode;
 validSportsPreferences(value);if(!Number.isSafeInteger(value.version+1))throw Error('The Sports preference revision is too large.');if(new TextEncoder().encode(JSON.stringify(value.preferences)).length>60000)throw Error('Choose fewer followed participants.');if(!session){
  const result={version:value.version+1,preferences:value.preferences},encoded=JSON.stringify(result);
  if(new TextEncoder().encode(encoded).length>60000)throw Error('Choose fewer followed participants.');
  assertLive(epoch,session);
  try{
   localStorage.setItem('bluefin.sports.preferences.v1',encoded);
   if(localStorage.getItem('bluefin.sports.preferences.v1')!==encoded)throw Error('The saved preferences did not match.');
  }catch(_){throw Error('Following could not be saved on this device. The previous selection is still shown.');}
  return result;
 }const body=JSON.stringify(value.preferences);if(new TextEncoder().encode(body).length>60000)throw Error('Choose fewer teams.');
 let result;
 if(mode==='mesh'){
  const engine=await runtime().engine();assertLive(epoch,session);
  if(typeof engine.webMeshSportsPreferences!=='function')throw Error('Reload Bluefin to update your teams over this connection.');
  result=JSON.parse(await engine.webMeshSportsPreferences(session.handle,String(value.version),body));
 }else{
  const controller=new AbortController(),timer=setTimeout(()=>controller.abort(),10000);requestControllers.add(controller);
  try{
   const response=await fetch(endpoint('sports/api/v1/preferences'),{method:'PUT',headers:{Authorization:authorization(session.token),'Content-Type':'application/json','If-Match':'"'+value.version+'"'},body,credentials:'omit',redirect:'error',cache:'no-store',referrerPolicy:'no-referrer',signal:controller.signal});
   if(!response.ok)throw Object.assign(Error('The server returned HTTP '+response.status+'.'),{status:response.status});
   result=await readJson(response,65536);
  }finally{clearTimeout(timer);requestControllers.delete(controller);}
 }
 assertLive(epoch,session);return validSportsPreferences(result);
}
async function followSportsTeam(team,league){
 if(!/^[0-9]{1,20}$/.test(String(team?.id||''))||!sportsLeagues.some(([key])=>key===league))throw Error('This team cannot be followed.');
 const module=window.BluefinSportsDiscovery;if(!module)throw Error('Reload Bluefin to update followed participants.');
 const target=module.legacyFollowTarget(sportsTeamKey(team,league)),route=state.route;
 const enabled=!module.followed(state.sportsPreferences?.preferences,target);
 await writeSportsFollow(target,enabled,()=>{if(pageRetired||state.route!==route)throw Object.assign(Error('This Sports view changed.'),{name:'AbortError'});});
}
function sportsGamePlayers(detail,league){
 const teamIDs=new Set([detail.event.home?.id,detail.event.away?.id]);
 if(!Array.isArray(detail.players)||detail.players.length>256)return [];
 const players=[],ids=new Set();
 for(const player of detail.players){
  if(typeof player?.id!=='string'||!/^[0-9]{1,20}$/.test(player.id)||ids.has(player.id)||typeof player.name!=='string'||!player.name||player.name.length>160||!teamIDs.has(player.teamId)||player.followKey!=='espn:'+league+':'+player.id)continue;
  players.push(player);ids.add(player.id);
 }
 return players;
}
async function followSportsPlayer(route,player){
 const epoch=state.epoch,session=state.session;
 const saved=session?validSportsPreferences(await api('sports/api/v1/preferences')):(state.sportsPreferences||localSportsPreferences());
 assertLive(epoch,session);
 if(state.route!==route||!route.players?.some(item=>item.followKey===player.followKey))return;
 const preferences={...saved.preferences},players=new Set(preferences.players);
 if(!players.delete(player.followKey))players.add(player.followKey);
 preferences.players=[...players];
 state.sportsPreferences=await saveSportsPreferences({version:saved.version,preferences});
}
function sportsPlayers(route){
 const group=node('section',undefined,'sports-game-info'), followKeys=state.sportsPreferences?.preferences?.players||[];
 group.append(node('h2','Players in this game'));
 for(const player of route.players||[]){
  const row=node('div',undefined,'sports-status-detail');
  row.append(node('strong',player.name));
  const action=button(followKeys.includes(player.followKey)?'Following':'Follow',()=>perform(()=>followSportsPlayer(route,player)));
  action.setAttribute('aria-label',(followKeys.includes(player.followKey)?'Unfollow ':'Follow ')+player.name);
  row.append(action);group.append(row);
 }
 if(!route.players?.length)group.append(node('p','No player information was reported for this game.'));
 return group;
}
function sportsLogo(team){
 const logo=node('span',undefined,'team-logo'),match=typeof team?.logo==='string'&&team.logo.match(/^\/sports\/api\/v1\/logos\/([a-f0-9]{64})$/);
 logo.append(node('span',String(team?.abbreviation||'').slice(0,6)));
 if(!match&&typeof team?.logo==='string'&&/^https:\/\/a\.espncdn\.com\/i\/teamlogos\/[a-zA-Z0-9/_-]+\.png$/.test(team.logo)){const image=node('img');image.alt='';image.crossOrigin='anonymous';image.referrerPolicy='no-referrer';image.loading='lazy';image.src=team.logo;logo.append(image);}
 if(match){logo.dataset.artKey='sports:'+match[1];logo.dataset.sportsLogo=match[1];logo.dataset.artSymbol='sports';const cached=state.images.get(logo.dataset.artKey);if(cached)applyArtwork(logo,cached);}
 return logo;
}
function sportsTeamView(team,league,compact=false){
 const box=node('div',undefined,'sports-team'+(compact?' compact':''));
 box.append(sportsLogo(team));const name=node('strong',sportsTeamName(team));box.append(name);
 if(team?.record)box.append(node('small',String(team.record).slice(0,32)));
 if(sportsFollowed(team||{},league)){const favorite=node('span','★','team-followed');favorite.setAttribute('aria-label','Following');box.append(favorite);}
 return box;
}
function sportsGameCard(event,league){
 const card=button('',()=>perform(()=>openSportsEvent(event,league)),'sports-game');
 const home=event.home||{},away=event.away||{},status=event.status||{};
 const heading=node('div',undefined,'sports-game-heading');heading.append(node('small',league.toUpperCase()),node('span',status.state==='in'?'LIVE':String(status.detail||''),'game-state'+(status.state==='in'?' is-live':'')));card.append(heading);
 const match=node('div',undefined,'sports-match'),score=node('div',undefined,'sports-score');
 if(status.state==='pre'){
  const date=event.date?new Date(event.date):new Date(NaN);score.append(node('strong',Number.isFinite(date.valueOf())?date.toLocaleTimeString(undefined,{hour:'numeric',minute:'2-digit'}):'Scheduled'),node('small',Number.isFinite(date.valueOf())?date.toLocaleDateString(undefined,{month:'short',day:'numeric'}):''));
 }else score.append(node('strong',String(away.score??'–')+' – '+String(home.score??'–')),node('small',String(status.clock||status.detail||'')));
 match.append(sportsTeamView(away,league,true),score,sportsTeamView(home,league,true));card.append(match);
 if(event.broadcasts?.length)card.append(node('small',event.broadcasts.slice(0,4).join(' · '),'sports-broadcasts'));
 return card;
}
function sportsView(main){
 const route=state.route,league=route.league||'nhl';
 main.append(action('Explore sports',()=>openSportsDiscovery(),'primary','sports'));
 const controls=node('div',undefined,'sports-controls'),leagues=node('div',undefined,'sports-leagues');
 leagues.setAttribute('aria-label','League');
 for(const [key,label]of sportsLeagues){const choice=action(label,async()=>{route.league=key;route.board=null;await loadRoute();});choice.setAttribute('aria-pressed',String(key===league));leagues.append(choice);}
 controls.append(leagues);main.append(controls);
 const panel=node('section',undefined,'sports-board'),tabs=node('div',undefined,'sports-segmented');tabs.setAttribute('aria-label','Game day');
 for(const [label,offset]of[['Yesterday',-1],['Today',0],['Upcoming',1]]){const choice=action(label,async()=>{route.date=sportsDay(offset);route.board=null;await loadRoute();});choice.setAttribute('aria-pressed',String(offset===1?route.date>sportsDay():route.date===sportsDay(offset)));tabs.append(choice);}
 panel.append(tabs);
 const heading=node('div',undefined,'sports-date-heading'),previous=action('',async()=>{const d=new Date(route.date+'T12:00:00');d.setDate(d.getDate()-1);route.date=d.getFullYear()+'-'+String(d.getMonth()+1).padStart(2,'0')+'-'+String(d.getDate()).padStart(2,'0');route.board=null;await loadRoute();},'plain','back');previous.setAttribute('aria-label','Previous day');
 const next=action('',async()=>{const d=new Date(route.date+'T12:00:00');d.setDate(d.getDate()+1);route.date=d.getFullYear()+'-'+String(d.getMonth()+1).padStart(2,'0')+'-'+String(d.getDate()).padStart(2,'0');route.board=null;await loadRoute();},'plain','chevron');next.setAttribute('aria-label','Next day');
 heading.append(previous,node('h2',sportsDateLabel(route.date||sportsDay())),next);panel.append(heading);
 const events=route.board?.events||[],following=events.filter(event=>sportsFollowed(event.home||{},league)||sportsFollowed(event.away||{},league)),rest=events.filter(event=>!following.includes(event));
 for(const [title,games]of[['My Teams',following],['All Games',rest]]){
  if(!games.length)continue;const group=node('section',undefined,'sports-day-group');group.append(node('h3',title));
  for(const event of games)group.append(sportsGameCard(event,league));panel.append(group);
 }
 if(route.boardLoading&&!events.length)panel.append(node('p','Loading games…','loading'));
 else if(route.boardError)panel.append(node('p',route.boardError,'error'),action('Try again',loadRoute,'plain'));
 else if(!events.length)panel.append(empty('No games on this day','Choose another date or league.'));
 if(route.board)panel.append(node('p',(route.board.stale?'Last available scores':'Scores')+' · '+route.board.provider,'sports-attribution'));
 main.append(panel);
 if(route.sports?.length){
  const guide=node('section',undefined,'sports-local');guide.append(node('h2','From Your Live TV'));
  for(const game of route.sports.slice(0,12)){const entry=action(String(game.native_title||'Sports broadcast').slice(0,256),()=>openItem({Id:game.channel_id,Name:game.channel_name||'Live TV',Type:'TvChannel'}),'local-broadcast','live');entry.append(node('small',[game.channel_name,game.native_start?new Date(game.native_start).toLocaleString():null].filter(Boolean).join(' · ')));guide.append(entry);}main.append(guide);
 }
 if(route.guideError)main.append(node('p',route.guideError,'secondary'));
}
function sportsStats(event){
 const panel=node('section',undefined,'sports-detail-card');panel.append(node('h2','Team Stats'));
 const stats=Array.isArray(event.stats)?event.stats.slice(0,60):[];
 if(!stats.length){panel.append(node('p','Team statistics are not available for this game yet.','secondary'));return panel;}
 for(const stat of stats){
  const row=node('div',undefined,'sports-stat'),labels=node('div',undefined,'sports-stat-labels');
  labels.append(node('strong',String(stat.away??'–')),node('span',String(stat.label||stat.name||'').slice(0,128)),node('strong',String(stat.home??'–')));row.append(labels);
  const a=Number.parseFloat(stat.away),h=Number.parseFloat(stat.home);
  if(Number.isFinite(a)&&Number.isFinite(h)&&a>=0&&h>=0&&a+h>0){const bars=node('div',undefined,'sports-stat-bars'),away=node('span'),home=node('span');away.style.width=(a/(a+h)*100)+'%';home.style.width=(h/(a+h)*100)+'%';bars.append(away,home);row.append(bars);}
  panel.append(row);
 }return panel;
}
function sportsPlays(route){
 const panel=node('section',undefined,'sports-plays'),tabs=node('div',undefined,'sports-segmented');
 for(const [label,key]of[['All Plays',false],['Key Plays',true]]){const choice=button(label,()=>{route.keyPlays=key;route.playLimit=60;render();});choice.setAttribute('aria-pressed',String(route.keyPlays===key));tabs.append(choice);}
 panel.append(tabs);const plays=(Array.isArray(route.event.plays)?route.event.plays:[]).filter(play=>!route.keyPlays||play.scoring).slice().reverse();let period=null;
 if(!plays.length)panel.append(empty('No plays to show',route.keyPlays?'Scoring plays will appear here when they are available.':'Play-by-play is not available for this game yet.'));
 for(const play of plays.slice(0,route.playLimit||60)){
  if(play.period!==period){period=play.period;if(period!=null)panel.append(node('h3','Period '+period,'sports-period'));}
  const card=node('article',undefined,'sports-play-card');card.append(node('p',String(play.text||'').slice(0,1024)));const detail=node('div',undefined,'sports-play-meta');detail.append(node('span',String(play.clock||'')),node('span',String(play.awayScore??'–')+' · '+String(play.homeScore??'–')));card.append(detail);panel.append(card);
 }
 if(plays.length>(route.playLimit||60))panel.append(button('More plays',()=>{route.playLimit=(route.playLimit||60)+60;render();}));return panel;
}
function sportsStandings(route){
 const panel=node('section',undefined,'sports-standings');
 if(!route.standings){panel.append(node('p',route.standingsError||'Loading standings…',route.standingsError?'error':'loading'));return panel;}
 const columns=route.league==='nhl'?[['gamesPlayed','GP'],['wins','W'],['losses','L'],['overtimeLosses','OTL'],['points','PTS']]:['epl','mls'].includes(route.league)?[['gamesPlayed','P'],['wins','W'],['ties','D'],['losses','L'],['points','PTS']]:route.league==='nfl'?[['wins','W'],['losses','L'],['ties','T'],['winPercent','PCT']]:[['wins','W'],['losses','L'],['winPercent','PCT'],['gamesBehind','GB']];
 for(const group of route.standings.groups){
  const card=node('section',undefined,'sports-detail-card');card.append(node('h2',String(group.name||'Standings').slice(0,128)));
  const table=node('table',undefined,'standings-table'),head=node('thead'),heading=node('tr');heading.append(node('th','Team'));for(const [,label]of columns)heading.append(node('th',label));head.append(heading);table.append(head);
  const body=node('tbody');for(const entry of (group.entries||[]).slice(0,64)){
   const row=node('tr'),team=node('td'),label=node('span',sportsTeamName(entry.team));team.append(node('span',entry.rank==null?'':String(entry.rank),'standing-rank'),sportsLogo(entry.team),label);if(sportsFollowed(entry.team||{},route.league))team.append(node('span','★','standing-followed'));row.append(team);
   for(const [key]of columns)row.append(node('td',String(entry.stats?.[key]??'–')));body.append(row);
  }table.append(body);card.append(table);panel.append(card);
 }return panel;
}
function sportsDetailPresentation(detail){
 const event=detail.event,league=detail.league,rows=[],offers=[];
 const sport={nhl:'hockey',nfl:'football',nba:'basketball',mlb:'baseball',wnba:'basketball',epl:'soccer',mls:'soccer'}[league];
 const text=(value,max=512)=>{if(typeof value!=='string'||!value.trim()||new TextEncoder().encode(value).length>max||/[\x00-\x1f\x7f]/.test(value))throw Error('The provider returned invalid game information.');return value;};
 const optional=(object,key,max=512)=>object?.[key]==null?null:text(object[key],max);
 const number=(object,key,min,max)=>{const n=object?.[key];if(n==null)return null;if(!Number.isInteger(n)||n<min||n>max)throw Error('The provider returned invalid game counts.');return n;};
 const team=id=>{if(id===event.home?.id)return sportsTeamName(event.home);if(id===event.away?.id)return sportsTeamName(event.away);throw Error('The provider returned a different team.');};
 const eventPhase=['pre','in','post'].includes(event.status?.state)?event.status.state:'unknown';
 const progression=detail.progression;
 if(progression?.periods!=null){
  if(!Array.isArray(progression.periods)||progression.periods.length>50)throw Error('The provider returned too many periods.');
  progression.periods.forEach((period,index)=>rows.push(['Period '+(index+1),sportsTeamName(event.away)+': '+(optional(period,'away',64)??'Not reported')+' · '+sportsTeamName(event.home)+': '+(optional(period,'home',64)??'Not reported')]));
 }
 const football=progression?.football;
 if(football){
  if(sport!=='football'||eventPhase!=='in')throw Error('The provider returned non-current football state.');
  rows.push(['Possession',team(football.possessionTeamId)],['Down and distance',text(football.downAndDistance,256)]);
  const ball=number(football,'yardsToEndzone',0,100);if(ball!=null)rows.push(['Ball',ball+' yards to the end zone']);
  if(football.firstDown){const gain=number(football.firstDown,'yardsToGain',0,100),line=number(football.firstDown,'yardsToEndzone',0,100);if(gain!=null&&line!=null)rows.push(['First-down line',gain+' yards to gain · '+line+' yards to the end zone']);}
 }
 const state=progression?.state;
 if(state){
  if(state.sport!==sport||state.phase!==eventPhase)throw Error('The provider returned invalid game state.');
  rows.push(['Game state',({pre:'Before the game',in:'In progress',post:'Completed',unknown:'Not reported'})[state.phase]]);
  if(state.possessionTeamId!=null){if(state.phase!=='in')throw Error('Possession is not current outside a live game.');const name=team(state.possessionTeamId);if(!rows.some(([label])=>label==='Possession'))rows.push(['Possession',name]);}
  const latest=state.latestPlay;
  if(latest!=null){
   const last=Array.isArray(event.plays)?event.plays.at(-1):null;
   if(!/^[0-9]{1,20}$/.test(latest.id)||!last||typeof latest.scoring!=='boolean'||
    ['id','text','period','clock','homeScore','awayScore','scoring','teamId'].some(key=>(latest[key]??null)!==(last[key]??null)))throw Error('The reported latest play differs from this event.');
   if(latest.teamId!=null)team(latest.teamId);number(latest,'period',0,50);optional(latest,'clock',64);optional(latest,'homeScore',64);optional(latest,'awayScore',64);
   rows.push(['Latest reported play',text(latest.text,2048)]);
  }
  if(state.metrics!=null){if(!Array.isArray(state.metrics)||state.metrics.length>6)throw Error('Too many reported game metrics.');
   for(const metric of state.metrics){const away=optional(metric,'away'),home=optional(metric,'home');if(away!=null||home!=null)rows.push([text(metric.label),sportsTeamName(event.away)+': '+(away??'Not reported')+' · '+sportsTeamName(event.home)+': '+(home??'Not reported')]);}}
  const baseball=state.baseball;
  if(baseball){
   if(sport!=='baseball'||!/^[0-9]{1,20}$/.test(baseball.playId)||latest==null||baseball.playId!==latest.id)throw Error('Invalid reported baseball state.');
   const inning=number(baseball,'inning',1,50),half=optional(baseball,'half',16);if(half!=null&&!['top','bottom'].includes(half))throw Error('Invalid reported inning.');
   if(inning!=null||half!=null)rows.push(['Inning',[half==null?null:half[0].toUpperCase()+half.slice(1),inning].filter(x=>x!=null).join(' ')]);
   for(const [key,label,max]of[['balls','Balls',4],['strikes','Strikes',3],['outs','Outs',3]]){const count=number(baseball,key,0,max);if(count!=null)rows.push([label,String(count)]);}
   for(const [key,label]of[['onFirst','First base'],['onSecond','Second base'],['onThird','Third base']])if(baseball[key]!=null){if(typeof baseball[key]!=='boolean')throw Error('Invalid reported base state.');rows.push([label,baseball[key]?'Occupied':'Empty']);}
  }
 }
 let observedAt=null;const coverage=detail.coverage;
 if(coverage){
  const selected=coverage.event,path={nhl:'hockey/nhl',nfl:'football/nfl',nba:'basketball/nba',mlb:'baseball/mlb',wnba:'basketball/wnba',epl:'soccer/eng.1',mls:'soccer/usa.1'}[league];
  if(selected?.providerId!=='espn'||selected.league!==league||selected.id!==event.id||selected.homeId!==event.home?.id||selected.awayId!==event.away?.id||
   coverage.sourceUrl!=='https://site.api.espn.com/apis/site/v2/sports/'+path+'/summary?event='+event.id)throw Error('The coverage belongs to a different game.');
  observedAt=text(coverage.observedAt,64);if(!Number.isFinite(Date.parse(observedAt)))throw Error('Invalid coverage observation.');
  if(!Array.isArray(coverage.offers)||coverage.offers.length>32)throw Error('Too many reported coverage listings.');
  const link='https://www.espn.com/'+(sport==='soccer'?'soccer/match':league+'/game')+'/_/gameId/'+event.id;
  for(const offer of coverage.offers){
   if(offer.sourceUrl!==link||offer.territory!=='unverified'||offer.carriage!=='providerListing'||offer.entitlement!=='unknown'||offer.playback!=='sourceOnly'||!['television','radio','online','unknown'].includes(offer.medium))throw Error('Invalid provider coverage listing.');
   const note=[optional(offer,'market',256),optional(offer,'reportedCountry',128)?.replace(/^/,'Reported region: '),optional(offer,'language',128),'Access and territory unverified'].filter(Boolean).join(' · ');
   offers.push({broadcaster:text(offer.broadcaster,256),medium:offer.medium,note,url:link});
  }
 }
 return {rows,offers,observedAt};
}
function sportsReportedDetail(route){
 const panel=node('section',undefined,'sports-detail-card'),detail=route.sportsDetail,presentation=route.sportsPresentation;
 if(!detail||!presentation)return panel;
 if(detail.fetchedAt)panel.append(node('p','ESPN · updated '+String(detail.fetchedAt)+(detail.stale?' · saved response':''),'secondary'));
 if(presentation.rows.length){panel.append(node('h2','Reported game state'));const list=node('dl');for(const [label,value]of presentation.rows)list.append(node('dt',label),node('dd',value));panel.append(list);}
 if(presentation.offers.length){
  panel.append(node('h2','Reported coverage'),node('p','Provider listings do not establish a playable stream or subscription access.','secondary'));
  if(presentation.observedAt)panel.append(node('small','ESPN · '+presentation.observedAt));
  for(const offer of presentation.offers){const row=node('div',undefined,'sports-detail-card');row.append(node('strong',offer.broadcaster+' · '+offer.medium),node('p',offer.note,'secondary'));
   const link=node('a','Open provider listing');link.href=offer.url;link.target='_blank';link.rel='noopener noreferrer';row.append(link);panel.append(row);}
 }
 return panel;
}
function sportsDetailView(main){
 const route=state.route,event=route.event,league=route.league,home=event.home||{},away=event.away||{};
 const header=node('section',undefined,'sports-game-detail');
 header.style.setProperty('--away-color','#8289A5');header.style.setProperty('--home-color','#8289A5');
 header.append(node('p',league.toUpperCase(),'sports-league-label'));
 const score=node('div',undefined,'sports-detail-score');
 for(const [team,side]of[[away,'away'],[home,'home']]){
  const block=node('div',undefined,'sports-detail-team '+side);
  if(event.status?.state!=='pre')block.append(node('strong',String(team.score??'–'),'large-score'));
  block.append(sportsTeamView(team,league));
  const follow=action(sportsFollowed(team,league)?'Following':'Follow',()=>followSportsTeam(team,league),'team-follow','star');follow.setAttribute('aria-pressed',String(sportsFollowed(team,league)));block.append(follow);score.append(block);
 }
 const middle=node('div',undefined,'sports-game-state');middle.append(node('strong',String(event.status?.detail||'')));if(event.status?.state==='pre'&&event.date){const date=new Date(event.date);middle.append(node('span',date.toLocaleTimeString(undefined,{hour:'numeric',minute:'2-digit'})),node('small',date.toLocaleDateString()));}else if(event.status?.clock)middle.append(node('small',event.status.clock));score.append(middle);header.append(score);
 if(event.broadcasts?.length)header.append(node('p','Coverage: '+event.broadcasts.join(' · '),'sports-broadcasts'));
 main.append(header);
 main.append(sportsReportedDetail(route));
 const tabs=node('div',undefined,'sports-detail-tabs');tabs.setAttribute('aria-label','Game information');
 for(const [key,label]of[['stats','Stats'],['plays','Play-by-Play'],['players','Players'],['standings','Standings']]){if(key==='players'&&!route.players?.length&&route.detailTab!==key)continue;const tab=button(label,()=>{route.detailTab=key;render();});tab.setAttribute('aria-pressed',String(route.detailTab===key));tabs.append(tab);}main.append(tabs);
 if(route.detailError)main.append(node('p',route.detailError,'error'));
 main.append(route.detailTab==='plays'?sportsPlays(route):route.detailTab==='standings'?sportsStandings(route):route.detailTab==='players'?sportsPlayers(route):sportsStats(event));
 const info=node('section',undefined,'sports-game-info');info.append(node('h2','Game Information'));if(event.date)info.append(node('p',new Date(event.date).toLocaleString()));if(event.venue)info.append(node('p',event.venue));if(event.broadcasts?.length)info.append(node('p',event.broadcasts.join(' · ')));info.append(node('small','Scores and game information · ESPN'));main.append(info);
}
function featureView(item,eyebrow){
 const hero=node('section',undefined,'hero featured'),copy=node('div',undefined,'hero-copy');bindArtwork(hero,item,true);
 const kind={Movie:'Movie',Series:'TV Show',Episode:'Episode',Audio:'Song',MusicAlbum:'Album'}[item.Type]||'Your Library';
 copy.append(node('p',eyebrow||kind,'hero-eyebrow'),node('h2',mediaTitle(item)));
 const detail=subtitle(item);if(detail)copy.append(node('p',detail,'hero-meta'));
 const meta=[item.ProductionYear,item.OfficialRating,item.RunTimeTicks>0?Math.round(item.RunTimeTicks/600000000)+' min':null].filter(Boolean).join(' · ');
 if(meta)copy.append(node('p',meta,'hero-meta'));
 if(item.Overview)copy.append(node('p',item.Overview,'hero-overview'));
 const controls=node('div',undefined,'actions');
 const playable=['Movie','Episode','MusicVideo','Audio'].includes(item.Type)||(item.Type==='TvChannel'&&state.mode==='mesh');
 if(playable)controls.append(action(isLocalItem(item)?'Play in Bluefin':resumeTicks(item)>0?'Resume':'Play',()=>isLocalItem(item)?playLocal(item):play(item,[item],0),'primary','play'));
 else if(item.Type!=='TvChannel')controls.append(action(item.Type==='Series'?'View Episodes':'Open',()=>openItem(item),'primary','play'));
 if(state.route.kind!=='detail'&&['Movie','Episode','MusicVideo','Audio','TvChannel'].includes(item.Type))controls.append(action('Details',()=>openItem(item),'hero-secondary','info'));
 copy.append(controls);hero.append(copy);return hero;
}
function genreGrid(entries,music=false){
 const grid=node('div',undefined,'browse-grid');
 entries.forEach((item,index)=>{
  const tile=action(item.Name,()=>openCollection(item.Name,music?'MusicAlbum,Audio':null,null,null,{genre:id(item.Id)}),'browse-tile','music');
  tile.style.setProperty('--tile-tone',String(index%6));tile.dataset.tone=String(index%6);
  if(item.ImageTags?.Primary||item.BackdropImageTags?.length)bindArtwork(tile,item,true);
  grid.append(tile);
 });return grid;
}
function musicLibraryView(main){
 if(musicLibrary)main.append(musicLibrary.renderPanel());
 else {
 const service=node('section',undefined,'music-service-banner'),copy=node('div');
 copy.append(node('h2','Apple Music'),node('p',appleMusic?.connected?'Open your songs, albums, artists and playlists.':'Connect Apple Music to browse your library and play with an active subscription.','secondary'));
 service.append(icon('music'),copy,action('Open Apple Music',openAppleMusicPage,'primary','music'));main.append(service,node('h2','Bluefin library'));
 }
 const browse=node('div',undefined,'music-browse');
 const entries=[
  ...(musicLibrary?[['Apple Music','music',openAppleMusicPage]]:[]),
  ['Playlists','queue',()=>openCollection('Playlists','Playlist')],
  ['Artists','artist',()=>openCollection('Artists','MusicArtist')],
  ['Albums','album',()=>openCollection('Albums','MusicAlbum')],
  ['Songs','music',()=>openCollection('Songs','Audio')],
  ['Favorites','star',()=>openCollection('Favorites','MusicAlbum,Audio',null,null,{favorite:true})],
  ['Music Videos','shows',()=>openCollection('Music Videos','MusicVideo')],
  ['Genres','genres',async()=>{state.back.push({...state.route});state.route={kind:'genres',title:'Genres'};await loadRoute();}],
  ['Music services','music',()=>openMusicServices()],
  ['On This Device','download',openLocalMusic]
 ];
 for(const [name,symbol,task]of entries){
  const entry=action(name,task,'library-link',symbol),chevron=icon('chevron');chevron.setAttribute('class','chevron');entry.append(chevron);browse.append(entry);
 }
 if(musicLibrary){const sources=node('details',undefined,'music-source-browser');sources.append(node('summary','Browse sources'),browse);main.append(sources);}else main.append(browse);
 for(const section of state.shelves)main.append(shelf(section.title,section.items,'square'));
 if(!musicLibrary&&!state.shelves.some(section=>section.items.length)&&!state.route.loading)main.append(empty('Your music, together','Albums from your connected library appear here. Open Songs to browse individual tracks.'));
}
function pagination(main,route){
 if(!route.total)return;
 const nav=node('nav',undefined,'pagination');nav.setAttribute('aria-label','Library pages');
 if(route.start>0)nav.append(action('Previous',async()=>{route.start=Math.max(0,route.start-100);await loadRoute();},'plain','back'));
 nav.append(node('span',(route.start||0)+1+'–'+Math.min((route.start||0)+state.rows.length,route.total)+' of '+route.total,'secondary'));
 if((route.start||0)+state.rows.length<route.total)nav.append(action('Next',async()=>{route.start=(route.start||0)+100;await loadRoute();},'plain','chevron'));
 main.append(nav);
}
function collectionView(main,route){
 const audio=route.type==='Audio',header=route.headerItem;
 if(header&&['MusicAlbum','Playlist','MusicArtist'].includes(header.Type)){
  const summary=node('section',undefined,'album-header'),art=cover(header,true),copy=node('div',undefined,'album-heading');
  copy.append(node('h2',header.Name),node('p',subtitle(header),'secondary'));
  if(header.Overview)copy.append(node('p',header.Overview,'album-description'));
  if(audio&&state.rows.length){const controls=node('div',undefined,'actions');controls.append(action('Play',()=>play(state.rows[0],state.rows,0),'primary','play'),action('Shuffle',()=>playShuffled(state.rows),'','shuffle'));copy.append(controls);}
  summary.append(art,copy);main.append(summary);
 }else if(audio&&state.rows.length){const controls=node('div',undefined,'actions music-actions');controls.append(action('Play',()=>play(state.rows[0],state.rows,0),'primary','play'),action('Shuffle',()=>playShuffled(state.rows),'','shuffle'));main.append(controls);}
 if(route.window){
  const makeRow=(item,index)=>{
   if(!audio)return poster(item,route.type==='Episode'?'landscape':'poster');
   const entry=row(item,()=>play(item,state.rows,state.rows.findIndex(track=>track.Id===item.Id)));
   if(header){entry.classList.add('album-track');entry.prepend(node('span',String(item.IndexNumber||index+1),'track-number'));}
   return entry;
  };
  const list=virtualList(route.window,{kind:audio?'rows':'posters',row:makeRow,label:route.title||'Library'});
  if(audio)list.classList.add('track-list');main.append(list);
 }
 if(!state.rows.length&&!route.loading&&!route.window?.errors.size)main.append(empty('No items to show','Try another collection or refresh your library.'));
}
function libraryView(){
 const main=node('main',undefined,'app-main');main.id='content';
 const route=state.route,title=route.kind==='music'?'Music':route.title||(route.kind==='detail'?route.item.Name:state.tab);
 main.dataset.page=route.kind;main.append(toolbar(title,state.back.length>0));
 if(state.back.length&&!['detail','sports_detail'].includes(route.kind))main.append(node('h1',title));
 if(route.kind==='search')main.classList.add('search-screen');
 if(route.kind==='local_music'||route.kind==='local_search')localMusicView(main);
 else if(route.kind==='local_connect'){main.append(empty('Connect to your live TV','Use a Bluefin QR image or connection code to access your channels.'),action('Connect account',openAccountConnection,'primary'));}
 else if(route.kind==='home'){
  if(state.featured)main.append(featureView(state.featured,resumeTicks(state.featured)>0?'Continue Watching':'Picked for You'));
  for(const section of state.shelves)main.append(shelf(section.title,section.items));
  if(!state.featured&&!route.loading)main.append(empty('Browse your library','Open Collections to see your libraries.'));
 }else if(route.kind==='catalog'){
  if(state.featured&&(route.start||0)===0)main.append(featureView(state.featured,'Recently Added'));
  if(route.favorites?.length&&(route.start||0)===0)main.append(shelf('Your Favorites',route.favorites));
  if(route.recent?.length&&(route.start||0)===0)main.append(shelf('New to Your Library',route.recent));
  const section=node('section',undefined,'catalog-section');section.append(node('h2','All '+route.title));
  if(route.window)section.append(virtualList(route.window,{row:item=>poster(item),label:'All '+route.title}));main.append(section);
 }else if(route.kind==='sports')sportsView(main);
 else if(route.kind==='sports_detail')sportsDetailView(main);
 else if(route.kind==='sports_discovery')sportsDiscoveryView(main);
 else if(route.kind==='library'){
  main.append(freeAction('Libraries & sources',openFreeSources,'plain','library'));
  if(state.search?.route===route)combinedResults(main,state.search);
 }else if(route.kind==='music'){musicLibraryView(main);if(musicLibrary&&!musicLibrary.revision&&!musicLibrary.busy&&!musicLibrary.unavailable&&!musicLibrary.problem)queueMicrotask(()=>musicLibrary.prepare().catch(()=>{}));}
 else if(route.kind==='genres'){main.append(genreGrid(state.rows,true));if(!state.rows.length&&!route.loading)main.append(empty('No genres yet','Genres appear when music in your library includes genre metadata.'));}
 else if(route.kind==='search')searchView(main);
 else if(route.kind==='public-detail')publicTitleDetail(main,route);
 else if(route.kind==='programme')programmeView(main,route.item);
 else if(route.kind==='collection'){
   collectionView(main,route);
  }else if(route.kind==='live'){
   publicLiveView(main,route);
   if(state.mode!=='mesh')main.append(node('p','Browse your channels. Use the paired Bluefin app to play live TV.','secondary'));
   liveGuideView(main,route);
  }else if(route.kind==='detail'){
  const item=route.item;main.append(featureView(item));
  if(item.Type==='TvChannel'&&state.mode!=='mesh')main.append(node('p','Use the paired Bluefin app to play this live channel.','secondary'));
  const information=node('section',undefined,'detail-information');information.append(node('h2','About'),node('p',item.Overview||'No description is available for this title.'));
  if(item.Genres?.length)information.append(node('p',item.Genres.join(' · '),'secondary'));main.append(information);
  if(route.offerRef){const availability=node('section',undefined,'detail-availability');availability.append(node('h2',['Audio','MusicArtist','MusicAlbum'].includes(item.Type)?'Where to listen':'Where to watch'),offersView(route));main.append(availability);}
  if(route.related?.length)main.append(shelf(item.Type==='Person'?'Credits':'Related media',route.related));
 }
 if(route.loading&&!state.rows.length&&!state.shelves.length&&!state.featured){const skeleton=node('div',undefined,'loading-skeleton');skeleton.setAttribute('aria-hidden','true');for(let i=0;i<4;i++)skeleton.append(node('div'));main.append(skeleton);}
 if(route.kind==='home')appendFreeShelves(main);else if(route.kind==='music')appendFreeShelves(main,'Music');else if(route.kind==='catalog'&&route.title==='Movies')appendFreeShelves(main,'Movies');
 if(state.busy||route.loading&&route.kind!=='public-detail')main.append(node('p',route.kind==='search'?'Searching your account…':'Loading your library…','loading'));
 main.append(status());if(state.error)main.append(action('Try again',loadRoute));return main;
}
function tabbar(){
 const nav=node('nav',undefined,'tabbar');nav.setAttribute('aria-label','Categories');
 const brand=node('div',undefined,'nav-brand');brand.append(icon('waves'),node('strong','Bluefin'));nav.append(brand);
 const searching=['search','local_search'].includes(state.route.kind),connecting=!state.session&&!state.local&&!['browse','public-search'].includes(state.phase);
 for(const [title,symbol]of categories){
  const entry=action(title,()=>navigate(title),'',symbol);
  entry.setAttribute('aria-current',!searching&&!connecting&&state.tab===title?'page':'false');
  nav.append(entry);
  if(title==='Home'){
   const group=node('div',undefined,'rail-search'),search=button('Search',()=>openSearch(),'','search');
   search.id='bluefin-navigation-search';search.setAttribute('aria-current',searching?'page':'false');
   group.append(search);nav.append(group);
  }
 }
 if(!state.session){const connect=connectButton();connect.classList.add('nav-connect');nav.append(connect);}
 return nav;
}
function sheet(){if(state.expanded)return nowPlaying();const outer=node('section',undefined,'sheet');outer.setAttribute('role','dialog');outer.setAttribute('aria-modal','true');outer.id='bluefin-dialog';outer.tabIndex=-1;const title=state.sheet==='connectedDevice'?'Connected library device':state.sheet==='devices'?'Connect Bluefin':state.sheet==='invite'?'Connect a library account':state.sheet==='connections'?'Connections':state.sheet==='watchRoom'?'Watch together':state.sheet==='appleMusic'?'Apple Music':state.sheet==='musicServices'?'Music services':'Account and settings';outer.setAttribute('aria-label',title);const inner=node('div',undefined,'sheet-inner'),bar=node('div',undefined,'toolbar');bar.append(node('h2',title),button('Done',closeSheet,'plain'));inner.append(bar);
 if(state.sheet==='devices'){
  inner.append(deviceLinks?deviceLinks.view():node('p','Standalone device controls could not load. Reload Bluefin.'));
  if(state.mode==='mesh'&&state.session?.handle){const remote=group('Connected library device');remote.append(node('p','Manage the connected library’s own device links, file grants and notification groups. Administrator access is required.','secondary'),action('Manage connected library device',openConnectedDevice,'','qr'));inner.append(remote);}
 }
 else if(state.sheet==='connectedDevice')inner.append(connectedDeviceLinks?connectedDeviceLinks.view():node('p','Open these controls from the current encrypted library connection.','notice'));
  else if(state.sheet==='invite'){const g=group(state.pairing?'Saved connection':'Connect with an invitation');if(state.approvalRequest){
   const request=state.approvalRequest;
   g.append(node('p',request.state==='expired'?'This request expired. Discard it and request access again.':'On a connected Bluefin app, open Connections and approve this request. Approval returns automatically.'));
   if(request.state!=='expired'){const image=node('img');image.src=request.image;image.alt='Bluefin device approval request';g.append(image);const code=node('textarea');code.value=request.code;code.readOnly=true;g.append(code);}
   g.append(action('Discard device request',()=>discardMesh(),'plain'));
  }else if(state.pairing){
   g.append(node('p',state.remember?'This request is saved on this device.':'This request stays in this tab. Keep it open until your connection is complete.'));
   if(state.pairing.awaitingApproval)g.append(node('p','Your request is waiting for administrator approval.'));
   if(state.pairing.needsFreshCode)g.append(node('p','Ask a connected Bluefin app for a fresh Bluefin Connect code. The old saved request has not been replaced.'));
   else g.append(action(state.pairing.awaitingApproval?'Check approval':'Resume connection',()=>continueMesh(),'primary'));
   g.append(action('Discard saved request',()=>discardMesh(),'plain'));

  }
 else {
  if(meshBeginStarted)g.append(node('p','The connection outcome is not confirmed. Keep this tab open and use Resume request in this tab. Bluefin will reuse the saved device and request.'));
  else {
  g.append(node('p','Scan a Bluefin Connect QR code or paste its code. You can also request approval from a connected Bluefin app.'),
   node('p','Need to install Bluefin first? Keep the original QR code and scan it again after installing. If it expires or was already used, ask the sender for a new invitation.','secondary'));
  const form=node('form');
  const [wrap,input]=field('Connection code','password',state.code,'mesh-code');
  input.autocomplete='off';input.spellcheck=false;input.maxLength=3072;
  input.oninput=()=>{state.code=input.value;};
  const remember=node('label',undefined,'check'),checkbox=node('input');
  checkbox.type='checkbox';checkbox.checked=state.remember;
  checkbox.onchange=()=>{state.remember=checkbox.checked;};
  remember.append(checkbox,node('span','Remember this device in protected browser storage'));
  const connect=node('button','Connect securely','primary');
  connect.disabled=state.busy;
  form.append(wrap,remember,node('p','Temporary by default. Closing this tab removes its connection key. Use Sign out to request immediate remote revocation.','secondary'),connect);
  form.onsubmit=event=>{
   event.preventDefault();
   const code=input.value.trim(),keep=checkbox.checked;
   input.value='';
   perform(()=>beginMesh(code,'',keep));
  };
  g.append(form,action('Request access from a connected app',()=>requestAccess(),'plain'));
  for(const [label,capture] of [['Open QR image or screenshot',false],['Take a photo of a QR code',true]]){
   const prompt=node('label',label),fileInput=node('input');
   const epoch=state.epoch,view=state.pairingView,session=state.session;
   fileInput.type='file';fileInput.accept='image/png,image/jpeg';fileInput.disabled=state.busy;
   if(capture)fileInput.setAttribute('capture','environment');
   fileInput.onchange=()=>{
    const file=fileInput.files?.[0],remember=state.remember;
    fileInput.value='';
    if(file)return perform(()=>readInvitationImage(file,{epoch,view,session,remember}));
   };
   prompt.append(fileInput);g.append(prompt);
  }
  if(validInvitation()){
   const native=node('a','Open in the installed Bluefin app');
   native.href='bluefin://connect/'+state.code;
   g.append(native);
  }
  }
 }
 if(!state.pairing)g.append(installationLink());
 g.append(action('Resume request in this tab',()=>resumeMesh(false)),action('Restore a remembered device',()=>resumeMesh(true)));inner.append(g,node('p','The QR verifies a device connection. Your browser still uses its normal trusted HTTPS certificate.','secondary'));
 }else if(state.sheet==='account'){const g=group(state.session?.name||'Music on this device');g.append(node('p',!state.session?'Temporary local music · no account connected':state.mode==='mesh'?'Connected through the encrypted Bluefin mesh':'Reconnect this library with Bluefin Connect'));if(state.session)g.append(button('Connections',()=>{state.sheet='connections';render();},'','qr'),action('Watch together',openWatchRoom));else g.append(action('Connect account',openAccountConnection,'','qr'));g.append(action(state.session?'Sign out':'Close local library',signOut,'danger'));inner.append(g);}
 else if(state.sheet==='appleMusic'){if(appleMusic)inner.append(appleMusic.renderPanel());}
 else if(state.sheet==='musicServices'){if(musicServices)inner.append(musicServices.renderPanel());}
 else if(state.sheet==='watchRoom'){inner.append(watchRoomSheet());}
 else if(state.sheet==='connections'){
  const device=group('This device');device.append(node('p',state.mode==='mesh'?'Connected through the encrypted Bluefin mesh':'Reconnect this library with Bluefin Connect'));
  if(state.mode==='mesh')device.append(node('p',state.remember?'Your connection key is saved in protected storage on this browser.':'Your connection key exists only in this tab.','secondary'));
  const g=group('Connect another device to your account');
  if(state.invitation)g.append(invitationView(state.invitation));
  else{
   const artwork=node('div',undefined,'connect-artwork');
   const issue=button('',()=>perform(issueInvite),'connect-issue');
   issue.setAttribute('aria-label','Create one-use invitation');issue.setAttribute('aria-disabled',String(state.busy));
   issue.id='bluefin-connect-emblem';issue.append(connectLogo());
   artwork.append(issue);g.append(artwork,node('p',state.busy?'Creating a one-use code…':'Select the Bluefin fin to create a 30-minute device connection code.','secondary'),deviceApprovalView());
   const fingerprint=node('input');
   fingerprint.type='text';fingerprint.maxLength=64;fingerprint.autocomplete='off';
   fingerprint.setAttribute('aria-label','Receiving device fingerprint');
   fingerprint.placeholder='Receiving device fingerprint';fingerprint.disabled=state.busy;
   const approve=button('Create device approval',()=>perform(()=>issueInvite(fingerprint.value.trim().toLowerCase())));
   approve.disabled=true;
   fingerprint.oninput=()=>{approve.disabled=!/^[a-f0-9]{64}$/i.test(fingerprint.value.trim());};
   g.append(fingerprint,approve);
  }
  if(state.invitation?.approvalRequest){g.append(node('p',state.invitation.deliveryState==='pending'?'Waiting for the receiving app to save approval.':'Approval is returning directly to the receiving app.'),button('Retry automatic delivery',()=>deliverInvitation(state.invitation,state.invitation.approvalRequest),'plain'));}
  g.append(node('p',state.invitation?.intent==='device_approval'?'This invitation works only on the device you approved.':'Use a device request to approve your other Bluefin app, or share a one-use code for your account.','secondary'),
   node('p','Sharing a library with another person requires a separate grant to that person’s own account. A device invitation does not authorize shared storage or onward sharing.','secondary'));
  if(freeLibraries)device.append(freeAction('Add a library',async()=>{closeSheet();await openFreeSources();},'plain','library'));
  inner.append(g,device);
  if(state.mode==='mesh'&&state.session?.handle){const remote=group('Connected library device');remote.append(node('p','Manage the connected library’s own linked devices and explicit sharing permissions through this encrypted account. Administrator access is required.','secondary'),action('Manage connected library device',openConnectedDevice,'','qr'));inner.append(remote);}
 }
 if(state.sheet==='account'&&state.session){const service=group('Music services');service.append(action('Manage music services',()=>openMusicServices(),'','music'));inner.append(service);const home=group('Home personalization');home.append(node('p','Your viewing progress and favorites shape Home on your account’s server.','secondary'));if(state.homeHistory)home.append(node('p','Submitted searches and selected results also help. History stays with this account for up to 90 days, with at most 64 recent events.','secondary'),action('Clear search history',clearHomeSearchHistory,'danger'));inner.append(home);}if(state.sheet==='account')inner.append(freeAction('Libraries & sources',openFreeSources,'','library'),sourceFooter());if(state.busy)inner.append(node('p','Connecting…','loading'));inner.append(status());outer.append(inner);return outer;}
async function copy(value){try{await navigator.clipboard.writeText(value);state.notice='Copied.';}catch(_){state.error='Copy was not available. Open the manual code and select it.';}render();}
function qrAppearance(){try{return globalThis.matchMedia?.('(prefers-color-scheme: dark)').matches?'dark':'light';}catch(_){return 'light';}}
function currentInvitation(invite){return !pageRetired&&state.sheet==='connections'&&state.invitation===invite&&state.epoch===invite.epoch&&Date.now()<invite.expiresAtUnixMs;}
function clearInviteTimers(){clearTimeout(state.inviteTimer);clearTimeout(state.inviteExpiryTimer);state.inviteTimer=null;state.inviteExpiryTimer=null;}
function expireInvitation(){
 if(!state.invitation||Date.now()<state.invitation.expiresAtUnixMs)return false;
 retireInvitation();
 state.notice='This invitation expired. Create a new invitation when the other device has finished installing Bluefin.';
 return true;
}
function retireInvitation(){
 clearTimeout(invitationDeliveryTimer);invitationDeliveryTimer=null;
 invitationDeliveryEngine?.webMeshCancelPasskey?.();invitationDeliveryEngine=null;
 const invite=state.invitation;state.invitation=null;state.inviteView++;clearInviteTimers();
 if(!invite)return;
 if(invite.query?.removeEventListener)invite.query.removeEventListener('change',invite.changed);
 else invite.query?.removeListener?.(invite.changed);
 invite.cache?.clear();invite.view=null;invite.query=null;invite.changed=null;
 invite.image='';invite.code='';invite.webLink='';invite.handle='';
}
function qrImageData(value,format){
 const prefix=format==='svg'?'data:image/svg+xml;base64,':'data:image/png;base64,';
 if(typeof value!=='string'||!value.startsWith(prefix)||value.length>1400040||(value.length-prefix.length)%4!==0||
  !/^[A-Za-z0-9+/]+={0,2}$/.test(value.slice(prefix.length)))throw Error('Invalid QR image.');
 return value;
}
function invitationImage(invite,appearance,format){
 if(!currentInvitation(invite))return Promise.reject(aborted());
 const key=appearance+':'+format,cached=invite.cache.get(key);if(cached)return Promise.resolve(cached);
 if(invite.localUnavailable)return Promise.reject(Error('Local QR rendering is unavailable.'));
 const pending=Promise.resolve().then(()=>runtime().engine()).then(engine=>{
  if(!currentInvitation(invite))throw aborted();
  if(typeof engine.webQrImage!=='function')throw Error('Local QR rendering is unavailable.');
  const image=qrImageData(engine.webQrImage(invite.webLink,appearance,format),format);
  if(!currentInvitation(invite))throw aborted();invite.cache.set(key,image);return image;
 }).catch(error=>{if(invite.cache.get(key)===pending)invite.cache.delete(key);throw error;});
 invite.cache.set(key,pending);return pending;
}
function applyInvitationImage(invite){
 if(!currentInvitation(invite))return;
 const appearance=invite.appearance,svg=invite.cache.get(appearance+':svg'),png=invite.cache.get(appearance+':png');
 const image=!invite.svgUnsupported&&typeof svg==='string'?svg:typeof png==='string'?png:'';
 if(image)invite.image=image;
 const view=invite.view;if(!view)return;
 if(image&&view.image.src!==image)view.image.src=image;
 view.svg.hidden=typeof svg!=='string';if(!view.svg.hidden)view.svg.href=svg;
 view.message.textContent=invite.imageError||'';
}
function refreshInvitationAppearance(invite){
 if(!currentInvitation(invite))return Promise.resolve();
 const appearance=invite.query?(invite.query.matches?'dark':'light'):qrAppearance();
 const generation=++invite.generation;invite.appearance=appearance;invite.imageError='';applyInvitationImage(invite);
 const format=invite.svgUnsupported?'png':'svg';
 return invitationImage(invite,appearance,format).then(()=>{
  if(currentInvitation(invite)&&generation===invite.generation)applyInvitationImage(invite);
 }).catch(error=>{
  if(!currentInvitation(invite)||generation!==invite.generation)return;
  if(format==='svg')invite.localUnavailable=true;
  if(typeof invite.cache.get(appearance+':png')!=='string')invite.imageError='QR image unavailable. Copy the invitation instead.';
  applyInvitationImage(invite);
 });
}
function watchInvitationAppearance(invite){
 try{invite.query=globalThis.matchMedia?.('(prefers-color-scheme: dark)');}catch(_){}
 invite.changed=()=>refreshInvitationAppearance(invite);
 if(invite.query?.addEventListener)invite.query.addEventListener('change',invite.changed);
 else invite.query?.addListener?.(invite.changed);
 return refreshInvitationAppearance(invite);
}
async function exportInvitationImage(invite,format,share=false){
 try{
  const appearance=invite.appearance,image=await invitationImage(invite,appearance,format);
  if(!currentInvitation(invite))return;
  const name='bluefin-invitation.'+format;
  if(share){
   const bytes=Uint8Array.from(atob(image.slice(image.indexOf(',')+1)),value=>value.charCodeAt(0));
   const file=new File([bytes],name,{type:'image/png'});
   if(!navigator.canShare?.({files:[file]}))throw Error('Save the PNG image to share it from this device.');
   await navigator.share({files:[file],title:'Bluefin invitation'});
  }else{
   const save=node('a');save.href=image;save.download=name;document.body.append(save);save.click();save.remove();
  }
 }catch(error){if(currentInvitation(invite)&&error.name!=='AbortError'){invite.imageError=String(error.message||error);applyInvitationImage(invite);}}
}
function invitationView(invite){
 const content=node('div',undefined,'invitation-images');
 const artwork=node('div',undefined,'connect-artwork'),image=node('img',undefined,'qr qr-large');
 image.id='bluefin-connect-emblem';image.tabIndex=-1;
 image.src=invite.image;image.alt='One-use Bluefin device invitation';
 image.onerror=()=>{if(currentInvitation(invite)&&image.src.startsWith('data:image/svg+xml;')){invite.svgUnsupported=true;refreshInvitationAppearance(invite);}};
 const deadline=node('time',new Date(invite.expiresAtUnixMs).toLocaleTimeString());deadline.dateTime=new Date(invite.expiresAtUnixMs).toISOString();
 const expiry=node('p','Expires at ','secondary');expiry.append(deadline);
 artwork.append(image);content.append(artwork,expiry,node('p','Install Bluefin on the other device before connecting. If this code expires during installation, create a new invitation when that device is ready.','secondary'),node('p','Every copy is the same invitation. Once claimed, no copy can connect another device.','secondary'));
 const actions=node('div',undefined,'actions');
 actions.append(button('Copy invitation',()=>copy(invite.webLink)),button('Copy connection code',()=>copy(invite.code)));
 const svg=node('a','Save SVG image');svg.download='bluefin-invitation.svg';svg.dataset.focusKey='invitation-qr-svg';
 actions.append(svg,button('Save PNG image',()=>exportInvitationImage(invite,'png')));
 if(typeof navigator.share==='function'&&typeof navigator.canShare==='function')actions.append(button('Share QR image',()=>exportInvitationImage(invite,'png',true)));
 const message=node('p','', 'page-status');message.setAttribute('role','status');
 const manual=node('details');manual.append(node('summary','Manual connection code'),node('p',invite.code,'code'));
 content.append(actions,message,manual);invite.view={image,svg,message};applyInvitationImage(invite);return content;
}
function clearDeviceApproval(){deviceApprovalRevision++;clearTimeout(deviceApprovalExpiry);deviceApprovalExpiry=null;deviceApproval=null;}
function currentDeviceApproval(request){return !!request&&!pageRetired&&state.sheet==='connections'&&request.epoch===state.epoch&&request.session===state.session&&request.revision===deviceApprovalRevision&&request.expiresAtUnixMs>Date.now();}
async function reviewDeviceApproval(code,file,selection={epoch:state.epoch,session:state.session,revision:deviceApprovalRevision}){
 const {epoch,session,revision}=selection;
 const selected=()=>{assertLive(epoch,session);if(state.sheet!=='connections'||revision!==deviceApprovalRevision)throw aborted();};
 selected();clearDeviceApproval();retireInvitation();const view=deviceApprovalRevision;
 const current=()=>{assertLive(epoch,session);if(state.sheet!=='connections'||view!==deviceApprovalRevision)throw aborted();};
 const engine=await runtime().engine();current();
 let result;
 if(file){
  if(!file.size||file.size>8*1024*1024||!['image/png','image/jpeg'].includes(file.type))throw Error('Choose a PNG or JPEG request image up to 8 MB.');
  const bytes=new Uint8Array(await file.arrayBuffer());current();
  if(typeof engine.webDeviceApprovalRequestImage!=='function')throw Error('Reload Bluefin to import a device request.');
  result=JSON.parse(engine.webDeviceApprovalRequestImage(bytes));
 }else{
  if(typeof code!=='string'||!code.trim()||code.length>2048)throw Error('Paste the Bluefin request shown on the receiving device.');
  if(typeof engine.webDeviceApprovalRequestDecode!=='function')throw Error('Reload Bluefin to import a device request.');
  result=JSON.parse(engine.webDeviceApprovalRequestDecode(code));
 }
 current();
 if(result.intent!=='device_request'||!['bluefin/device-approval-request/1','bluefin/device-approval-request/2'].includes(result.service)||result.singleUse!==false||
  typeof result.code!=='string'||result.code.length>2048||!/^BR[12]-[A-Z0-9-]+$/.test(result.code)||
  (result.service==='bluefin/device-approval-request/2')!==(result.automaticReturn===true)||
  typeof result.deviceLabel!=='string'||!result.deviceLabel||result.deviceLabel.length>128||
  !Number.isSafeInteger(result.expiresAtUnixMs)||result.expiresAtUnixMs<=Date.now()||result.expiresAtUnixMs>Date.now()+330000)throw Error('The device request is invalid or expired. Ask the device for a new one.');
 const request={...result,epoch,session,revision:view};deviceApproval=request;
 deviceApprovalExpiry=setTimeout(()=>{if(deviceApproval===request){clearDeviceApproval();if(!pageRetired&&state.epoch===epoch&&state.sheet==='connections'){state.notice='This device request expired. Ask the device for a new one.';render();}}},result.expiresAtUnixMs-Date.now());
 render();
}
async function resumeApprovalDelivery(){
 const epoch=state.epoch,session=state.session;assertLive(epoch,session);
 if(state.sheet!=='connections'||!session)throw aborted();
 const engine=await runtime().engine();assertLive(epoch,session);
 if(typeof engine.webMeshApprovalDeliveryResume!=='function')throw Error('Reload Bluefin to resume approval delivery.');
 if(state.mode!=='mesh')throw Error('Resume your built-in-key Bluefin account before returning a device approval.');
 const receipt=JSON.parse(await engine.webMeshApprovalDeliveryResume());assertLive(epoch,session);
 if(state.sheet!=='connections')throw aborted();
 if(!['empty','expired','pending','persisted','acknowledged'].includes(receipt.state))throw Error('Invalid saved approval receipt.');
 state.notice=receipt.state==='empty'?'No saved approval delivery.':receipt.state==='expired'?'The saved approval expired. Ask the other device for a new request.':receipt.state==='pending'?'The other device has not saved the approval yet. Resume delivery while its Connect screen is open.':'The other device saved its approval. It will finish connecting automatically.';
 render();
}
function deviceApprovalView(){
 const panel=node('section',undefined,'device-approval');
 panel.append(button('Resume approval delivery',()=>perform(resumeApprovalDelivery),'plain'));
 if(currentDeviceApproval(deviceApproval)){
  const request=deviceApproval;
  panel.append(node('h3','Connect '+request.deviceLabel+'?'),node('p','Approve only a device you recognize. Its name is supplied by the requesting device.'),
   button('Approve device',()=>perform(async()=>{if(!currentDeviceApproval(request))throw Error('Import a current device request.');await issueInvite(request.code);if(deviceApproval===request)clearDeviceApproval();}),'primary'),
   button('Cancel request',()=>{clearDeviceApproval();render();},'plain'));
 }else{
  panel.append(node('p','On the other Bluefin app, open Connect and choose Request access. Import its QR image or paste its request here.'));
  const selection={epoch:state.epoch,session:state.session,revision:deviceApprovalRevision};
  const form=node('form'),[label,input]=field('Bluefin request code','text','','device-request-code');
  input.autocomplete='off';input.spellcheck=false;input.maxLength=2048;
  const submit=node('button','Review device request');submit.disabled=state.busy;
  form.append(label,submit);form.onsubmit=event=>{event.preventDefault();const code=input.value;input.value='';return perform(()=>reviewDeviceApproval(code,undefined,selection));};panel.append(form);
  for(const [text,capture]of[['Scan request QR',true],['Open request image',false]]){
   const label=node('label',text),input=node('input');input.type='file';input.accept='image/png,image/jpeg';input.disabled=state.busy;if(capture)input.setAttribute('capture','environment');
   input.onchange=()=>{const file=input.files?.[0];input.value='';if(file)return perform(()=>reviewDeviceApproval(undefined,file,selection));};label.append(input);panel.append(label);
  }
 }
 return panel;
}
async function issueInvite(deviceRequest){
 if(state.sheet!=='connections'||!state.session)throw Error('Connect to a library before creating an invitation.');
 const approval=deviceRequest?deviceApproval:null;
 if(approval?.automaticReturn&&state.mode!=='mesh')throw Error('Resume your built-in-key Bluefin account before returning a device approval.');
 if(deviceRequest&&(!currentDeviceApproval(approval)||approval.code!==deviceRequest))throw Error('Review the receiving device request before approving it.');
 const epoch=state.epoch,session=state.session,mode=state.mode;
 retireInvitation();
 const view=state.inviteView;
 let approvedIssued=false;
 const current=()=>{if(view!==state.inviteView||state.sheet!=='connections'||(!approvedIssued&&approval&&(!currentDeviceApproval(approval)||deviceApproval!==approval)))throw aborted();assertLive(epoch,session);};
 const appearance=qrAppearance();
 const intent=deviceRequest?'device_approval':'device_connect';
 const request={intent,lifetimeSeconds:300,appearance,includeAlternatePng:mode!=='mesh'};
 if(deviceRequest)request.deviceRequest=deviceRequest;
 if(mode==='mesh')request.includeImages=false;
 const response=await api('Bluefin/Accounts/Mesh/Invite','POST',request);current();
 let result;
 if(mode==='mesh'){
  const engine=await runtime().engine();current();
  const descriptor={code:response.code,singleUse:response.singleUse,intent:response.intent,handle:response.handle};
  const renderInvitation=deviceRequest?engine.webMeshApprovedInvitation:engine.webMeshInvitation;
  if(typeof renderInvitation!=='function')throw Error('Reload Bluefin to create this device invitation.');
  result=JSON.parse(renderInvitation(JSON.stringify(descriptor),appearance));
  result.image=qrImageData(result.image,'svg');
 }
 else{
  const code=response.code,png=response.pngBase64,hasWebLink=response.webLink!==undefined;
  const nativeLink='bluefin://connect/'+code;
  const link=new URL(hasWebLink?response.webLink:response.nativeLink);
  const validLaunch=hasWebLink
   ?link.origin===location.origin&&link.protocol==='https:'&&!link.username&&!link.password&&!link.search&&link.hash==='#bluefin-connect='+code
   :response.nativeLink===nativeLink&&response.link===nativeLink&&link.href===nativeLink;
  if(response.singleUse!==true||response.intent!==intent||!/^MC1-[A-Z0-9-]+$/i.test(code||'')||code.length>2048||!validLaunch||
   response.appearance!==appearance||typeof png!=='string'||typeof response.alternatePngBase64!=='string'||!/^[a-f0-9]{64}$/.test(response.handle||''))throw Error('The server returned an invalid invitation.');
  const image=qrImageData('data:image/png;base64,'+png,'png');
  qrImageData('data:image/png;base64,'+response.alternatePngBase64,'png');
  result={webLink:link.href,code,image,handle:response.handle,expiresAtUnixMs:response.expiresAtUnixMs};
 }
 if(!Number.isSafeInteger(result.expiresAtUnixMs)||result.expiresAtUnixMs<=Date.now()||!Number.isFinite(new Date(result.expiresAtUnixMs).getTime()))throw Error('This invitation is already expired or has no valid expiry. Create a new invitation when the other device is ready.');
 if(approval&&result.expiresAtUnixMs>approval.expiresAtUnixMs)throw Error('The server returned an invitation beyond the approved request deadline.');
 current();Object.assign(result,{epoch,appearance,intent,generation:0,cache:new Map(),localUnavailable:false,svgUnsupported:false,approvalRequest:approval?.automaticReturn?approval:null});state.invitation=result;approvedIssued=true;
 if(mode==='mesh')result.cache.set(appearance+':svg',result.image);
 else{
  result.cache.set(appearance+':png',result.image);
  result.cache.set((appearance==='dark'?'light':'dark')+':png','data:image/png;base64,'+response.alternatePngBase64);
 }
 watchInvitationAppearance(result);
 if(approval?.automaticReturn)await deliverInvitation(result,approval);
 const expire=()=>{
  if(pageRetired||epoch!==state.epoch||state.sheet!=='connections'||state.invitation!==result)return;
  if(expireInvitation()){render();return;}
  state.inviteExpiryTimer=setTimeout(expire,Math.min(result.expiresAtUnixMs-Date.now(),2147483647));
 };
 expire();if(state.invitation!==result)return;
 const poll=async()=>{
  if(pageRetired||epoch!==state.epoch||state.sheet!=='connections'||state.invitation!==result)return;
  try{const value=await api('Bluefin/Accounts/Mesh/Invites/'+result.handle);current();if(state.invitation!==result)return;
   if(value.state!=='issued'){retireInvitation();state.notice=value.state==='used'?'Invitation used. Select the Bluefin fin for a new code.':'This invitation is no longer available. Create a new invitation when the other device is ready.';render();return;}}
  catch(_){if(pageRetired||epoch!==state.epoch||state.invitation!==result)return;retireInvitation();state.notice='The invitation status could not be confirmed. Create a fresh invitation when the other device is ready.';render();return;}
  state.inviteTimer=setTimeout(poll,3000);
 };
 state.inviteTimer=setTimeout(poll,3000);
}
function shuffled(items){const values=items.slice();for(let i=values.length-1;i>0;i--){const draw=new Uint32Array(1);crypto.getRandomValues(draw);const j=draw[0]%(i+1);[values[i],values[j]]=[values[j],values[i]];}return values;}
function time(value){if(!Number.isFinite(value)||value<0)value=0;return Math.floor(value/60)+':'+String(Math.floor(value%60)).padStart(2,'0');}
function nativeLeasePath(raw,kind,idValue){if(typeof raw!=='string'||raw.length>256||!raw.startsWith('/Bluefin/Web/v1/')||raw.includes('%')||raw.includes('?')||raw.includes('#')||raw.includes('\\')||raw.includes('..'))throw Error('Invalid playback lease route.');const u=new URL(raw,location.origin);if(u.origin!==location.origin||u.username||u.password||u.hash||u.search)throw Error('Invalid playback lease origin.');const pattern=kind==='media'?/^\/Bluefin\/Web\/v1\/media\/([a-f0-9]{64})\/[0-9]+$/:/^\/Bluefin\/Web\/v1\/leases\/([a-f0-9]{64})$/;const match=u.pathname.match(pattern);if(!match||(idValue&&match[1]!==idValue))throw Error('Invalid playback lease scope.');return {url:u.href,id:match[1]};}
// The cookie adapter exposes a public route ID. The old TV adapter exposes a
// secret per-item capability. Keep their validation and lifetimes distinct.
function tvLeasePath(raw,resource,idValue){
 if(typeof raw!=='string'||raw.length>256||!raw.startsWith('/Bluefin/TV/v1/')||/[?#%\\]/.test(raw)||raw.includes('..'))throw Error('Invalid TV playback capability.');
 const u=new URL(raw,location.origin);
 const pattern=resource==='media'?/^\/Bluefin\/TV\/v1\/media\/([a-f0-9]{64})\/[0-9]+$/:/^\/Bluefin\/TV\/v1\/leases\/([a-f0-9]{64})$/;
 const match=u.pathname.match(pattern);
 if(u.origin!==location.origin||u.username||u.password||u.hash||u.search||!match||(idValue&&match[1]!==idValue))throw Error('Invalid TV playback scope.');
 return {url:u.href,id:match[1]};
}
function mediaLeasePath(kind,raw,resource,idValue){
 if(kind==='cookie')return nativeLeasePath(raw,resource,idValue);
 if(kind==='tv')return tvLeasePath(raw,resource,idValue);
 throw Error('Unknown playback lease type.');
}
async function httpsMediaPolicy(session,base,epoch){
 assertLive(epoch,session);
 try{
  const value=await http('Bluefin/Web/v1','GET',undefined,[],session,false,false,base);assertLive(epoch,session);
  if(value?.version!==1||value.cookieMediaLease!==true||value.expiresInSeconds!==300||value.maxSessionSeconds!==7200||value.idleSeconds!==90)throw Error('The server returned an unsupported browser playback capability.');
  return {kind:'cookie',create:'Bluefin/Web/v1/leases'};
 }catch(error){
  // Absence is the only compatibility selector. Auth failures, malformed
  // advertisements, timeouts and failed creations never choose another path.
  if(![404,405,501].includes(error.status))throw error;
 }
 assertLive(epoch,session);
 const value=await http('Bluefin/TV/v1','GET',undefined,[],session,false,false,base);assertLive(epoch,session);
 if(value?.version!==1||value.mediaLease!==true||value.absoluteSeconds!==7200||value.idleSeconds!==90)throw Error('This server does not advertise a supported browser media capability.');
 return {kind:'tv',create:'Bluefin/TV/v1/leases'};
}
function releaseLease(lease,session,keepalive=false){return leaseRequest(lease.releaseUrl,'DELETE',session,keepalive,lease.kind);}
async function leaseRequest(raw,method,session=state.session,keepalive=false,kind='cookie'){
 if(!keepalive)assertLive();
 if(!['DELETE','POST','HEAD'].includes(method)||(kind==='tv'&&method==='POST')||(kind==='cookie'&&method==='HEAD'))throw Error('Invalid playback lease operation.');
 const path=mediaLeasePath(kind,raw,method==='HEAD'?'media':'lease');
 const controller=new AbortController(),timer=setTimeout(()=>controller.abort(),10000);
 if(!keepalive)requestControllers.add(controller);
 try{const response=await fetch(path.url,{method,headers:{Authorization:authorization(session?.token||''),'Content-Type':'application/json'},
  body:method==='POST'?'{}':undefined,credentials:'same-origin',redirect:'error',cache:'no-store',referrerPolicy:'no-referrer',signal:controller.signal,keepalive});
  if(!response.ok)throw Error('Playback cleanup or renewal was not acknowledged.');
  return await readJson(response,8192);
 }finally{requestControllers.delete(controller);clearTimeout(timer);}
}
async function hlsSupport(forceManaged=false){
 if(!forceManaged&&media.canPlayType('application/vnd.apple.mpegurl'))return null;
 if(!hlsPromise)hlsPromise=runtime().bounded(new Promise((resolve,reject)=>{
  const script=node('script');script.src=new URL('./vendor/hls.light.min.js',document.baseURI).href;
  script.onload=()=>globalThis.Hls?.isSupported()?resolve(globalThis.Hls):reject(Error('This browser cannot decode the available HLS profile.'));
  script.onerror=()=>reject(Error('The installed HLS decoder could not load.'));document.head.append(script);
 }),6000,'The installed HLS decoder did not load in time.').catch(error=>{hlsPromise=null;throw error;});
 return hlsPromise;
}
async function retirePeerAudio(previous){
 if(!previous?.peerHandle)return;
 const pending=(async()=>{
  const tasks=[previous.peerEngine.webPeerAudioClose(previous.peerHandle)];
  if(previous.peerGeneration)tasks.push(previous.peerEngine.webPeerAudioClear(previous.peerGeneration));
  const results=await Promise.allSettled(tasks),failed=results.find(value=>value.status==='rejected');
  if(failed)throw failed.reason;
 })();
 peerRetirement=pending;
 await pending;if(peerRetirement===pending)peerRetirement=null;
}
async function stopPeerAudio(handle){
 if(state.player?.mode==='peer'&&(!handle||state.player.peerHandle===handle))return stopPlayback();
 if(typeof handle!=='string')return;
 const engine=await runtime().engine();await engine.webPeerAudioClose(handle);
 if(peerRetirement)await peerRetirement;
}
async function playPeerAudio(code,remember){
 const epoch=state.epoch,session=state.session;assertLive(epoch,session);
 if(watchRoom)await leaveWatchRoom();
 await beginExternalPlayback('bluefin');await stopPlayback();assertLive(epoch,session);
 const generation=playbackGeneration,engine=await runtime().engine();assertLive(epoch,session);
 if(generation!==playbackGeneration)throw Error('Shared song playback was canceled.');
 if(!['webPeerAudioRegister','webPeerAudioClose','webPeerAudioClear','webPeerAudioRenew'].every(name=>typeof engine[name]==='function'))throw Error('Reload Bluefin to load shared audio playback.');
 const preparation={done:null,finish:null};preparation.done=new Promise(resolve=>{preparation.finish=resolve;});peerPreparation=preparation;
 let output=null,admitted=false;
 const current=()=>{assertLive(epoch,session);if(generation!==playbackGeneration)throw Error('Shared song playback was canceled.');};
 try{
  await runtime().mediaWorker();current();
  const result=JSON.parse(await engine.webDeviceLinks(JSON.stringify({operation:'peerOpen',code}),remember));
  if(typeof result?.handle!=='string'||!/^bluefin-peer-v1:[a-f0-9]{64}$/.test(result.handle)||typeof result.item?.title!=='string'||result.item.title.length>512||!Number.isSafeInteger(result.item.byteLength)||result.item.byteLength<1||result.item.byteLength>2*1024*1024*1024||!/^[a-f0-9]{64}$/.test(result.item.id)||!/^[a-f0-9]{64}$/.test(result.issuer))throw Error('Invalid shared song response.');
  output={mode:'peer',peerHandle:result.handle,peerEngine:engine,peerIssuer:result.issuer,peerGeneration:null,
   item:{Id:result.item.id,Name:result.item.title,Type:'Audio',PeerSource:true,Artists:['Linked device']},offset:0,domOwner:{}};current();
  const registered=JSON.parse(await engine.webPeerAudioRegister(result.handle));
  if(typeof registered?.generation!=='string'||!/^[a-f0-9]{32}$/.test(registered.generation)||registered.route!==new URL('./bluefin-media/',document.baseURI).pathname+registered.generation+'/0')throw Error('Invalid shared audio worker route.');
  output.peerGeneration=registered.generation;current();
  state.queue=[];state.unshuffledQueue=[];state.queueIndex=0;state.shuffle=false;state.repeat='off';state.player=output;admitted=true;
  media.__bluefinOutputOwner=output.domOwner;media.removeAttribute('crossorigin');media.src=registered.route;media.load();
  state.sheet=null;state.expanded=true;state.nowPanel='artwork';document.body.classList.add('audio-playing','with-player');render();
  leaseRenew=setInterval(()=>{
   if(pageRetired||state.player!==output)return;
   engine.webPeerAudioRenew(output.peerGeneration).catch(()=>{if(state.player===output)stopPlayback(false).catch(()=>{});});
  },20000);
  if(peerPreparation===preparation)peerPreparation=null;preparation.finish();
  try{await media.play();}catch(_){if(state.player===output){state.notice='Press Play to start the shared song.';render();}}
 }catch(error){
  if(admitted&&state.player===output){state.player=null;clearOutput(output);}
  if(output)await retirePeerAudio(output);
  throw error;
 }finally{
  if(peerPreparation===preparation)peerPreparation=null;preparation.finish();
 }
}
function clearOutput(previous){
 let failure;
 // Pause and remove the source before asking any decoder to dispose itself.
 try{media.pause();}catch(error){failure=error;}
 try{media.removeAttribute('src');}catch(error){failure=failure||error;}
  try{media.removeAttribute('crossorigin');}catch(error){failure=failure||error;}
 try{media.load();}catch(error){failure=failure||error;}
 try{previous?.hls?.destroy();}catch(error){failure=failure||error;}
 try{previous?.source?.release();}catch(error){failure=failure||error;}
 if(previous?.domOwner&&media.__bluefinOutputOwner===previous.domOwner)delete media.__bluefinOutputOwner;
 document.body.classList.remove('audio-playing','video-playing','with-player');
 return failure;
}
async function stopPlayback(remote=true){
 runtime()?.ready()?.webPeerAudioCancelPending?.();
 const preparingPeer=peerPreparation;
 freeQueuePreparation?.controller.abort();freeQueuePreparation=null;
 closeYouTubePlayer(false);
 const previous=state.player;state.player=null;state.expanded=false;state.nowPanel='artwork';retireLyrics(previous);
 clearInterval(leaseRenew);clearInterval(progressTimer);clearInterval(meshPoll);
 leaseRenew=progressTimer=meshPoll=null;playbackGeneration++;
 let failure=clearOutput(previous);
 try{await retireSing(previous);}catch(error){failure=failure||error;}
 try{
  if(preparingPeer)await preparingPeer.done;
  if(previous?.mode==='peer')await retirePeerAudio(previous);
  if(peerRetirement)await peerRetirement;
 }catch(error){failure=failure||error;}
 try{
  if(previous?.mode==='mesh'){
   const engine=runtime()?.ready();
   const pending=Promise.resolve().then(()=>{if(typeof engine?.webMeshStop!=='function')throw Error('The playback retirement module is unavailable. Reload before starting another source.');return engine.webMeshStop(previous.handle);});
   meshRetirement=pending;await pending;if(meshRetirement===pending)meshRetirement=null;
  }else{
   if(meshRetirement)await meshRetirement;
   if(previous?.lease&&remote)await releaseLease(previous.lease,previous.session);
  }
 }catch(error){failure=failure||error;}
 document.getElementById('media-status').textContent='';
 if(failure)throw failure;
}
function resumeTicks(item){
 const value=item.UserData?.PlaybackPositionTicks,duration=item.RunTimeTicks;
 return Number.isSafeInteger(value)&&value>0&&Number.isSafeInteger(duration)&&value<duration?value:0;
}
async function play(item,queue=[item],index=0,original=null,room=null){
  if(item?.Type==='TvChannel'&&typeof item.Id==='string'&&item.Id.startsWith('public-live-'))return playPublicLive(item.Id);
 if(watchRoom&&watchRoom!==room)await leaveWatchRoom();
 if(item.FreeLibrary)return playFree(item,queue,index);
 if(isLocalItem(item))return playLocal(item,queue,index,original);
 const epoch=state.epoch,session=state.session,mode=state.mode,base=state.base,preserve=queue===state.queue&&state.player?.mode===state.mode,presentation={expanded:state.expanded,panel:state.nowPanel};assertLive(epoch,session);
 if(!session)throw Error('Sign in to play your library.');
 if(mode!=='mesh'&&item.Type==='TvChannel')throw Error('Live TV playback is not yet available on this server’s web connection.');
 if(!['Audio','Movie','Episode','MusicVideo','TvChannel'].includes(item.Type))return openItem(item);
 await beginExternalPlayback('bluefin');await stopPlayback();assertLive(epoch,session);
 const generation=playbackGeneration;
 const current=()=>{assertLive(epoch,session);if(generation!==playbackGeneration)throw Error('Playback was canceled.');};
 installQueue(queue,index,original,preserve);
 if(mode==='mesh'){
  await hlsSupport();current();
  try{await runtime().mediaWorker();}catch(error){
   current();
   if(error.bluefinBrowserCapability)showCapability(error,()=>play(item,queue,index),false,true);
   throw error;
  }current();
  const engine=await meshEngine(()=>play(item,queue,index),false,true);current();
  engine.webMeshPlay(session.handle,JSON.stringify(item),!!room);current();
  state.player={mode:'mesh',handle:session.handle,item,session,offset:0,snapshot:null};
  meshPoll=setInterval(()=>{
   if(pageRetired||generation!==playbackGeneration||session!==state.session)return;
   try{const sample=JSON.parse(engine.webMeshPlayback(session.handle));if(state.player?.handle===session.handle){state.player.snapshot=sample;state.player.offset=Number.isFinite(sample?.plan?.offset)?sample.plan.offset:0;}if(sample?.message)document.getElementById('media-status').textContent=sample.message;updatePlayback();}
   catch(_){if(generation===playbackGeneration)stopPlayback(false).catch(()=>{});}
  },500);
 }else{
  if(item.Type==='Audio'&&!media.canPlayType('audio/mpeg'))throw Error('This browser cannot play the server’s MP3 audio profile.');
  const Hls=item.Type==='Audio'?null:await hlsSupport();current();
  const policy=await httpsMediaPolicy(session,base,epoch);current();
  const wire=await http(policy.create,'POST',{version:1,itemId:id(item.Id),
   playback:{kind:item.Type==='Audio'?'audio':'video',maxBitrate:8000000,startTicks:resumeTicks(item)}},[],session,false,true,base);
  const lease={...wire,kind:policy.kind};
  let route;
  try{
   route=mediaLeasePath(lease.kind,lease.mediaUrl,'media');mediaLeasePath(lease.kind,lease.releaseUrl,'lease',route.id);
   if(lease.version!==1||!uuid(lease.playSessionId)||lease.idleSeconds!==90)throw Error('Invalid playback lease.');
   if(lease.kind==='cookie'){nativeLeasePath(lease.renewUrl,'lease',route.id);if(lease.expiresInSeconds!==300)throw Error('Invalid browser lease lifetime.');}
   else if(lease.expiresInSeconds!==7200||lease.renewUrl!==undefined)throw Error('Invalid TV capability lifetime.');
  }catch(error){if(typeof lease?.releaseUrl==='string')await releaseLease(lease,session,true).catch(()=>{});throw error;}
  if(pageRetired||epoch!==state.epoch||session!==state.session||generation!==playbackGeneration){
   await releaseLease(lease,session,true).catch(()=>{});current();
  }
  state.player={mode:'https',item,lease,session,offset:item.Type==='Audio'?resumeTicks(item)/10000000:0,
   resumePosition:resumeTicks(item)/10000000,resumeApplied:item.Type==='Audio',reportingReady:item.Type==='Audio'||resumeTicks(item)===0,domOwner:Object.freeze({generation,kind:'https'})};
  media.__bluefinOutputOwner=state.player.domOwner;
  if(Hls){
   const hls=new Hls({enableWorker:false,startPosition:state.player.resumePosition,maxBufferLength:20,maxMaxBufferLength:40,backBufferLength:10,maxBufferSize:32*1024*1024,
    manifestLoadingTimeOut:10000,fragLoadingTimeOut:10000,fragLoadingMaxRetry:1,manifestLoadingMaxRetry:1,
    xhrSetup(xhr,url){const target=new URL(url,location.origin);if(target.origin!==location.origin||target.search||target.hash||target.username||target.password)throw Error('Media left its lease origin.');mediaLeasePath(lease.kind,target.pathname,'media',route.id);}});
   state.player.hls=hls;hls.on(Hls.Events.ERROR,(_event,data)=>{
    if(data.fatal&&!pageRetired&&generation===playbackGeneration){stopPlayback().catch(()=>{});state.error='The media decoder could not play this title.';render();}
   });hls.loadSource(route.url);hls.attachMedia(media);
  }else{media.src=route.url;media.load();}
  leaseRenew=setInterval(async()=>{
   if(pageRetired||generation!==playbackGeneration||session!==state.session)return;
   try{if(lease.kind==='cookie')await leaseRequest(lease.renewUrl,'POST',session);else if(!playbackPaused())await leaseRequest(lease.mediaUrl,'HEAD',session,false,'tv');}
   catch(_){if(pageRetired||generation!==playbackGeneration||session!==state.session)return;
    await stopPlayback(false).catch(()=>{});state.error='Playback stopped because its access lease could not be renewed.';render();}
  },60000);
  progressTimer=setInterval(()=>{if(!pageRetired&&generation===playbackGeneration)reportProgress('progress').catch(()=>{});},10000);
  reportProgress('started').catch(()=>{});current();
  if(!room)media.play().catch(()=>{if(!pageRetired&&generation===playbackGeneration)document.getElementById('media-status').textContent='Press Play to begin.';});
 }
 current();state.expanded=item.Type==='Audio'&&presentation.expanded;state.nowPanel=presentation.panel;loadLyrics(state.player);
  document.body.classList.toggle('audio-playing',item.Type==='Audio');
 document.body.classList.toggle('video-playing',item.Type!=='Audio');document.body.classList.add('with-player');render();
}
async function reportProgress(phase){const p=state.player;if(!p||p.mode!=='https'||p.session!==state.session||!p.reportingReady)return;await api('Sessions/Playing'+(phase==='started'?'':phase==='stopped'?'/Stopped':'/Progress'),'POST',{ItemId:p.item.Id,PlaySessionId:p.lease.playSessionId,PositionTicks:Math.floor(playbackTimeline().position*10000000),IsPaused:playbackPaused(),CanSeek:p.item.Type!=='TvChannel',PlayMethod:'Transcode'});}
async function skip(forward,automatic=false){if(watchRoom)return;if(!state.player||!state.queue.length)return;let next=state.queueIndex+(forward?1:-1);if(automatic&&state.repeat==='one')next=state.queueIndex;if(next>=state.queue.length){if(state.repeat!=='all')return stopPlayback();next=0;}if(next<0){if(state.repeat!=='all')next=0;else next=state.queue.length-1;}await play(state.queue[next],state.queue,next);}
function toggle(){if(watchRoom){perform(()=>roomControl({kind:media.paused?'resume':'pause'}));return;}const player=state.player;if(player?.sing?.active){runSing(player,singPosition(player.sing),!player.sing.paused).catch(error=>{state.error=String(error.message||error);render();});return;}if(media.paused)media.play().catch(()=>{state.error='Press Play in the media controls.';render();});else media.pause();updatePlayback();}

// The DOM only adapts the current decoder and browser clock. The Rust client
// owns room RPCs and projects the authoritative timeline onto this clock.
function roomTicks(seconds){return Math.floor(Math.max(0,Math.min(Number.MAX_SAFE_INTEGER/1e7,seconds))*1e7);}
function localRoomClock(){return Math.floor(performance.now());}
async function roomRequest(operation,session=state.session,epoch=state.epoch){
 assertLive(epoch,session);if(!session)throw Error('Sign in to watch together.');
 const engine=await runtime().engine();assertLive(epoch,session);
 const request=JSON.stringify(operation);
 const response=state.mode==='mesh'
  ?await engine.webMeshRoom(session.handle,request)
  :await engine.webRoomHttp(async(method,path,body)=>{
    assertLive(epoch,session);return JSON.stringify(await api(path,method,body===undefined?undefined:JSON.parse(body)));
   },request);
 assertLive(epoch,session);return JSON.parse(response);
}
async function openWatchRoom(){
 state.sheet='watchRoom';state.expanded=false;roomList=null;render();
 roomList=await roomRequest({kind:'list'});
}
function retireWatchRoom(){
 const room=watchRoom;if(!room)return;
 watchRoom=null;clearTimeout(room.timer);clearTimeout(room.deadline);media.pause();media.controls=room.controls;media.preload=room.preload;
 return room;
}
async function leaveWatchRoom(localOnly=false){
 const room=retireWatchRoom();if(!room)return;
 const remote=localOnly?Promise.resolve():roomRequest({kind:'leave',group:room.id},room.session,room.epoch);
 try{await Promise.all([stopPlayback(),remote]);}finally{render();}
}
function roomIsCurrent(room){return !!room&&watchRoom===room&&!pageRetired&&room.epoch===state.epoch&&room.session===state.session;}
async function enterWatchRoom(operation){
 if(watchRoom)await leaveWatchRoom();
 const session=state.session,epoch=state.epoch;
 const reply=await roomRequest(operation,session,epoch);
 if(!uuid(reply?.GroupId))throw Error('Room admission was not confirmed.');
 await stopPlayback();assertLive(epoch,session);
 const room={id:id(reply.GroupId),epoch,session,controls:media.controls,preload:media.preload,clock:null,item:null,
  occurrence:null,waiting:null,buffering:false,timer:null,deadline:null,needsGesture:false,target:null};
 watchRoom=room;media.controls=false;media.preload='auto';state.sheet=null;render();followWatchRoom(room);
}
async function roomControl(operation){
 const room=watchRoom;if(!roomIsCurrent(room))return;
 await roomRequest({...operation,group:room.id},room.session,room.epoch);
}
function failWatchRoom(room){
 if(!roomIsCurrent(room))return;
 leaveWatchRoom(true).catch(()=>{});
 state.error='Watch together stopped because the room or its playback became unavailable.';render();
}
async function followWatchRoom(room){
 if(!roomIsCurrent(room))return;
 clearTimeout(room.deadline);
 room.deadline=setTimeout(()=>failWatchRoom(room),7000);
 let delay=400;
 try{
  if(!room.clock||localRoomClock()-room.clock.localReceived>8000){
   const localSent=localRoomClock(),response=await roomRequest({kind:'clock'},room.session,room.epoch);
   room.clock={localSent,localReceived:localRoomClock(),serverReceived:Date.parse(response.RequestReceptionTime),serverSent:Date.parse(response.ResponseTransmissionTime)};
  }
  const timeline=await roomRequest({kind:'current'},room.session,room.epoch);
  if(!roomIsCurrent(room))return;
  if(!uuid(timeline?.GroupId)||id(timeline.GroupId)!==room.id)throw Error('Room access was lost.');
  if(!timeline.Item){if(state.player)await stopPlayback();room.item=room.occurrence=null;return;}
  const itemId=id(timeline.Item.ItemId),occurrence=id(timeline.Item.PlaylistItemId);
  if(room.occurrence!==occurrence){
   const item=await api('Users/'+room.session.user+'/Items/'+itemId);
   if(!roomIsCurrent(room))return;
   if(!uuid(item?.Id)||id(item.Id)!==itemId||!['Movie','Episode'].includes(item.Type))
    throw Error('This room does not have a supported video you can access.');
   room.item=itemId;room.occurrence=occurrence;room.waiting=null;room.buffering=false;
   await play({...item,UserData:{...item.UserData,PlaybackPositionTicks:timeline.PositionTicks}},undefined,0,null,room);
   if(!roomIsCurrent(room))return;media.controls=false;return;
  }
  const player=state.player;
  if(!player||id(player.item.Id)!==room.item)throw Error('The room player changed.');
  if(player.mode==='mesh'&&!player.snapshot?.plan)return;
  const outputTime=playbackTimeline(),localPosition=()=>outputTime.minimum+media.currentTime,engine=runtime().ready();
  const target=JSON.parse(engine.webRoomProjection(JSON.stringify({...room.clock,localNow:localRoomClock(),
   anchorMs:Date.parse(timeline.AnchorTime),playing:timeline.State==='Playing',positionTicks:timeline.PositionTicks,
   playerTicks:roomTicks(localPosition())})));
  room.target=target;
  if(target.paused||timeline.State==='Idle'){if(!media.paused)media.pause();room.needsGesture=false;}
  if(timeline.State==='Idle')return;
  if(target.seek&&media.readyState>=1&&!media.seeking)
   media.currentTime=Math.max(0,target.positionTicks/1e7-outputTime.minimum);
  if(!target.paused&&media.paused&&media.readyState>=3&&!room.needsGesture)
   await playRoomOutput(room);
  if(!roomIsCurrent(room))return;
  const ready=media.readyState>=3&&!media.seeking&&Math.abs(localPosition()-target.positionTicks/1e7)<0.45;
  const report={group:room.id,playlistItem:occurrence,positionTicks:roomTicks(localPosition()),
   when:new Date(target.serverNowMs).toISOString(),playing:!media.paused};
  const waiting=occurrence+'/'+timeline.AnchorTime+'/'+timeline.PositionTicks;
  if(timeline.State!=='Waiting')room.waiting=null;
  if(ready&&((timeline.State==='Waiting'&&room.waiting!==waiting)||room.buffering)){
   room.waiting=waiting;room.buffering=false;
   await roomRequest({kind:'ready',...report},room.session,room.epoch);
  }else if(!ready&&!room.buffering&&!target.paused&&media.readyState<3){
   room.buffering=true;await roomRequest({kind:'buffering',...report},room.session,room.epoch);
  }
  if(timeline.State==='Playing'&&target.paused)
   delay=Math.max(30,Math.min(delay,Date.parse(timeline.AnchorTime)-target.serverNowMs));
 }catch(_){failWatchRoom(room);}
 finally{
  clearTimeout(room.deadline);
  if(roomIsCurrent(room))room.timer=setTimeout(()=>followWatchRoom(room),delay);
 }
}
async function playRoomOutput(room){
 if(!roomIsCurrent(room)||!room.target||room.target.paused)return;
 try{await media.play();room.needsGesture=false;}catch(_){room.needsGesture=true;}
 if(roomIsCurrent(room))updateWatchRoomControls();
}
function watchRoomSheet(){
 const panel=group('Playback rooms');
 if(watchRoom){
  panel.append(button('Copy room code',()=>copy(watchRoom.id)),action('Leave room',()=>leaveWatchRoom()));
  if(state.player){
   const [wrap,input]=field('Seek to seconds','number',String(Math.floor(playbackTimeline().position)),'watch-room-seek');
   input.min='0';input.required=true;
   const seek=node('form');const submit=node('button','Seek together');submit.disabled=state.busy;
   seek.append(wrap,submit);
   seek.onsubmit=event=>{event.preventDefault();const position=input.valueAsNumber;if(Number.isFinite(position))
    perform(()=>roomControl({kind:'seek',positionTicks:roomTicks(position)}));};
   panel.append(seek);
  }

  return panel;
 }
 if(roomList)for(const entry of roomList){if(uuid(entry.GroupId))panel.append(action(entry.GroupName||'Playback room',()=>enterWatchRoom({kind:'join',group:id(entry.GroupId)})));}
 const [wrap,input]=field('Room code','text','','watch-room-code');
 const form=node('form');const join=node('button','Join room');join.disabled=state.busy;input.maxLength=36;input.required=true;
 form.append(wrap,join);
 form.onsubmit=event=>{event.preventDefault();perform(()=>enterWatchRoom({kind:'join',group:id(input.value.trim())}));};
 panel.append(form);
 const item=state.player?.item;
 if(item&&['Movie','Episode'].includes(item.Type))
  panel.append(action('Start a room with this video',()=>enterWatchRoom({kind:'create',name:Array.from(item.Name||'Watch together').slice(0,100).join(''),item:id(item.Id),
   positionTicks:roomTicks(playbackTimeline().position)}),'primary'));
 return panel;
}
function updateWatchRoomControls(){
 if(!videoRoomActions)return;
 if(!state.session||state.player?.mode==='publicLive'){videoRoomActions.replaceChildren();return;}
 if(!watchRoom){videoRoomActions.replaceChildren(action('Watch together',openWatchRoom,'plain'));return;}
 const room=watchRoom;
 videoRoomActions.replaceChildren(action('Room controls',openWatchRoom,'plain'),
  action('Pause for everyone',()=>roomControl({kind:'pause'}),'plain'),
  action('Resume for everyone',()=>roomControl({kind:'resume'}),'plain'));
 if(room.needsGesture)videoRoomActions.append(button('Enable playback',()=>playRoomOutput(room),'plain'));
}

// Lyrics use the authenticated library route and the current media clock. Word
// timing is rendered only when the server supplies real, valid UTF-16 cues.
function playbackPaused(){const player=state.player;return player?.sing?.active?player.sing.paused:player?.mode==='mesh'&&player.snapshot?player.snapshot.paused!==false:media.paused;}
function singSupported(player){return !['local','free','peer'].includes(player?.mode)&&player?.item.Type==='Audio'&&(state.capabilities?.karaokePreparation?.enabled===true||!!player.sing);}
function validateSingManifest(value,item,sourceId){
 const hash=value=>typeof value==='string'&&/^[a-f0-9]{64}$/.test(value);
 if(!value||!uuid(value.itemId)||id(value.itemId)!==id(item.Id)||!hash(value.revision)||!Number.isFinite(value.durationSeconds)||value.durationSeconds<=0||value.durationSeconds>14400)throw Error('Invalid Sing package.');
 if(!uuid(sourceId)||!uuid(value.mediaSourceId)||id(value.mediaSourceId)!==id(sourceId))throw Error('Sing audio does not match the playing version.');
 for(const role of['accompaniment','leadVocal'])if(!hash(value[role]?.sha256)||!Number.isSafeInteger(value[role]?.bytes)||value[role].bytes<46||value[role].bytes>64*1024*1024)throw Error('Invalid Sing stem.');
 if(value.timingKind==='none'){if(value.timeline!=null)throw Error('Unexpected Sing timing.');}
 else if(![undefined,'word','syllable'].includes(value.timingKind)||!value.timeline)throw Error('Invalid Sing timing.');
 return value;
}
function singPcm(bytes,duration){
 if(!(bytes instanceof Uint8Array)||bytes.length<46||bytes.length>64*1024*1024)throw Error('Invalid Sing audio.');
 const view=new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength),text=(start,end)=>String.fromCharCode(...bytes.slice(start,end)),rate=view.getUint32(24,true),channels=view.getUint16(22,true),size=view.getUint32(40,true);
 if(text(0,4)!=='RIFF'||text(8,16)!=='WAVEfmt '||text(36,40)!=='data'||view.getUint32(16,true)!==16||view.getUint16(20,true)!==1||![1,2].includes(channels)||rate<8000||rate>192000||view.getUint16(34,true)!==16||view.getUint16(32,true)!==channels*2||view.getUint32(28,true)!==rate*channels*2||size+44!==bytes.length||view.getUint32(4,true)+8!==bytes.length||size%(channels*2)!==0)throw Error('Sing audio is not supported PCM.');
 const frames=size/(channels*2);if(Math.abs(frames/rate-duration)>.05)throw Error('Sing audio does not match the song duration.');return {rate,channels,frames};
}
function singLyrics(manifest){
 if(manifest.timingKind==='none')return null;
 const timeline=manifest.timeline;
 if(!Number.isFinite(timeline?.offsetSeconds)||!Array.isArray(timeline.lines)||!timeline.lines.length||timeline.lines.length>4096)throw Error('Invalid Sing lyrics.');
 let lastStart=-1,totalTokens=0;const ids=new Set();
 const lines=timeline.lines.map(line=>{
  if(typeof line.id!=='string'||!line.id||line.id.length>128||ids.has(line.id)||!Array.isArray(line.tokens)||!line.tokens.length||line.tokens.length>1000||(totalTokens+=line.tokens.length)>16384)throw Error('Invalid Sing lyric line.');
  ids.add(line.id);let text='',end=0;const cues=[];
  for(const token of line.tokens){
   if(typeof token.text!=='string'||!token.text||token.text.length>4096||!Number.isFinite(token.start)||!Number.isFinite(token.end)||token.start<end||token.end<=token.start||token.end+timeline.offsetSeconds>manifest.durationSeconds+.05)throw Error('Invalid Sing lyric token.');
   const from=text.length;text+=token.text;cues.push({Position:from,EndPosition:text.length,Start:Math.round(token.start*10000000),End:Math.round(token.end*10000000)});end=token.end;
  }
  if(line.tokens[0].start<lastStart)throw Error('Sing lyric lines are out of order.');lastStart=line.tokens[0].start;
  return {Text:text,Start:cues[0].Start,Cues:cues};
 });
 return {...normalizeLyrics({Metadata:{Offset:Math.round(timeline.offsetSeconds*10000000)},Lyrics:lines}),status:'ready',follow:true,controller:new AbortController()};
}
async function singStem(player,sing,manifest,role){
 const stem=manifest[role==='lead-vocal'?'leadVocal':'accompaniment'],query=manifest.mediaSourceId?[['MediaSourceId',manifest.mediaSourceId]]:[];
 let bytes;
 if(player.mode==='mesh'){
  const engine=await runtime().engine();sing.current();
  if(typeof engine.webMeshKaraokeStem!=='function')throw Error('Reload Bluefin to use Sing over this connection.');
  bytes=await engine.webMeshKaraokeStem(player.handle,id(player.item.Id),manifest.mediaSourceId||undefined,manifest.revision,role,stem.bytes);
 }else bytes=await authenticatedBytes('Bluefin/Karaoke/'+id(player.item.Id)+'/'+manifest.revision+'/Stems/'+role,query,player.session,sing.controller.signal,64*1024*1024,stem.bytes,60000);
 sing.current();if(!(bytes instanceof Uint8Array))bytes=new Uint8Array(bytes);
 if(bytes.byteLength!==stem.bytes)throw Error('The Sing download was incomplete.');
 const digest=new Uint8Array(await crypto.subtle.digest('SHA-256',bytes)),actual=Array.from(digest,value=>value.toString(16).padStart(2,'0')).join('');sing.current();
 if(actual!==stem.sha256)throw Error('The Sing download did not pass verification. Try again.');return bytes;
}
function singDelay(ms,signal){return new Promise((resolve,reject)=>{const cancel=()=>{clearTimeout(timer);reject(aborted());};const timer=setTimeout(()=>{signal.removeEventListener('abort',cancel);resolve();},ms);signal.addEventListener('abort',cancel,{once:true});if(signal.aborted)cancel();});}
async function prepareSing(player){
 if(state.player!==player||!singSupported(player)||['loading','queued','preparing','ready'].includes(player.sing?.status))return;
 const selection=player.mode==='mesh'?player.snapshot?.mediaSourceId:player.lease?.mediaSourceId;
 if(!uuid(selection)){state.error='This server must identify the playing version before Sing can start. Refresh Bluefin and try again.';render();return;}
 if(player.sing)await retireSing(player);if(state.player!==player)return;
 const Context=globalThis.AudioContext||globalThis.webkitAudioContext;
 if(!Context||!crypto.subtle){state.error='This browser cannot start the Sing audio engine.';render();return;}
 const epoch=state.epoch,session=state.session,generation=playbackGeneration;
 const sing=player.sing={status:'loading',active:false,paused:true,position:0,vocalLevel:.15,controller:new AbortController(),context:new Context({latencyHint:'interactive'}),base:state.base,requestId:null,transportRevision:0,buffers:null};
 sing.current=()=>{
  if(pageRetired||state.player!==player||player.sing!==sing||epoch!==state.epoch||session!==state.session||generation!==playbackGeneration||sing.controller.signal.aborted)throw aborted();
  const activeSource=player.mode==='mesh'?player.snapshot?.mediaSourceId:player.lease?.mediaSourceId;
  if(!uuid(activeSource)||id(activeSource)!==id(selection))throw Error('The playing version changed. Start Sing again.');
 };
 render();
 try{
  await sing.context.resume();sing.current();await sing.context.suspend();sing.current();
  let manifest;const query=[['MediaSourceId',id(selection)]];
  try{manifest=await api('Bluefin/Karaoke/'+id(player.item.Id),'GET',undefined,query,sing.controller.signal);}
  catch(error){
   sing.current();if(!notFound(error))throw error;
   if(state.capabilities?.karaokePreparation?.enabled!==true)throw Error('Sing is not available for this song.');
   sing.requestId=crypto.randomUUID();let status=await api('Bluefin/Karaoke/'+id(player.item.Id)+'/Preparation','POST',{requestId:sing.requestId,...(selection?{mediaSourceId:selection}:{})},[],sing.controller.signal);
   const deadline=Date.now()+15*60*1000;
   for(;;){
    sing.current();
    if(!uuid(status?.itemId)||id(status.itemId)!==id(player.item.Id)||!uuid(status?.jobId)||id(status.jobId)!==id(sing.requestId)||!['queued','preparing','ready','unavailable','failed','cancelling','cancelled'].includes(status.state))throw Error('Invalid Sing preparation response.');
    if(status.state==='ready'){
     sing.preparationFinished=true;
     if(!uuid(status.mediaSourceId)||id(status.mediaSourceId)!==id(selection))throw Error('Sing preparation selected a different version of this song.');
     break;
    }
    if(!['queued','preparing'].includes(status.state))throw Error(({durationUnsupported:'This song is too long for automatic Sing preparation.',unsupportedSource:'Sing is unavailable for this version of the song.',busy:'The server is preparing another song. Try again shortly.',timingRequired:'This server needs supplied Sing timing for this song.'})[status.reason]||'Sing preparation could not finish. Your song can keep playing.');
    sing.status=status.state;render();if(Date.now()>deadline)throw Error('Sing preparation is taking too long. Try again.');
    await singDelay(Math.min(10000,Math.max(1000,Number(status.retryAfterMilliseconds)||2000)),sing.controller.signal);sing.current();
    status=await api('Bluefin/Karaoke/'+id(player.item.Id)+'/Preparation/'+sing.requestId,'GET',undefined,[],sing.controller.signal);
   }
   sing.current();
   manifest=await api('Bluefin/Karaoke/'+id(player.item.Id),'GET',undefined,query,sing.controller.signal);
  }
  sing.current();sing.manifest=validateSingManifest(manifest,player.item,selection);sing.preparedLyrics=singLyrics(manifest);sing.status='loading';render();
  const files=await Promise.all(['accompaniment','lead-vocal'].map(role=>singStem(player,sing,manifest,role)));sing.current();
  const formats=files.map(bytes=>singPcm(bytes,manifest.durationSeconds));
  if(formats[0].rate!==formats[1].rate||formats[0].channels!==formats[1].channels||formats[0].frames!==formats[1].frames)throw Error('The Sing tracks are not synchronized.');
  if(manifest.durationSeconds*sing.context.sampleRate*formats[0].channels*4*2>256*1024*1024)throw Error('This Sing package is too large for browser playback. Open it in the Bluefin app.');
  const buffers=await Promise.all(files.map(bytes=>sing.context.decodeAudioData(bytes.buffer)));sing.current();
  if(buffers.some(buffer=>buffer.numberOfChannels!==formats[0].channels||Math.abs(buffer.duration-manifest.durationSeconds)>.05)||buffers[0].length!==buffers[1].length||buffers[0].sampleRate!==buffers[1].sampleRate)throw Error('The Sing audio clocks do not match.');
  sing.buffers=buffers;sing.duration=buffers[0].duration;sing.status='ready';render();
 }catch(error){
  if(player.sing===sing&&state.player===player&&!sing.controller.signal.aborted){sing.status='error';sing.message=String(error.message||error);await disposeSingAudio(sing);render();await cancelSingPreparation(player,sing);}
 }
}
function singPosition(sing){return Math.min(sing.duration||0,Math.max(0,sing.position+(sing.paused?0:Math.max(0,sing.context.currentTime-sing.startedAt))));}
function stopSingNodes(sing){sing.transportRevision++;for(const source of sing.nodes||[]){source.onended=null;try{source.stop();}catch(_){}source.disconnect();}sing.nodes=[];}
async function runSing(player,position,paused=false){
 const sing=player.sing;if(!sing?.active||!sing.buffers)return;
 sing.current();sing.position=Math.max(0,Math.min(sing.duration,position));sing.paused=true;stopSingNodes(sing);
 const revision=sing.transportRevision;
 if(paused){await sing.context.suspend();updatePlayback();return;}
 await sing.context.resume();sing.current();if(revision!==sing.transportRevision)return;
 const when=sing.context.currentTime+.035;
 const vocal=sing.vocalGain=sing.context.createGain(),backing=sing.context.createGain();vocal.gain.value=sing.vocalLevel;backing.gain.value=1;vocal.connect(sing.context.destination);backing.connect(sing.context.destination);
 sing.gains?.forEach(gain=>gain.disconnect());sing.gains=[backing,vocal];
 sing.nodes=sing.buffers.map((buffer,index)=>{const source=sing.context.createBufferSource();source.buffer=buffer;source.connect(index?vocal:backing);return source;});
 sing.nodes[0].onended=()=>{if(state.player!==player||player.sing!==sing||revision!==sing.transportRevision||sing.paused)return;sing.position=sing.duration;sing.paused=true;updatePlayback();skip(true,true).catch(error=>{state.error=String(error.message||error);render();});};
 sing.startedAt=when;sing.paused=false;for(const source of sing.nodes)source.start(when,sing.position);updatePlayback();
}
async function activateSing(player){
 const sing=player.sing;if(state.player!==player||sing?.status!=='ready')return;
 const position=playbackTimeline().position;sing.current();
 if(player.mode==='mesh')runtime().ready().webMeshControl(player.handle,'pause',1);else media.pause();
 sing.active=true;sing.originalLyrics=player.lyrics;if(sing.preparedLyrics)player.lyrics=sing.preparedLyrics;
 state.nowPanel='lyrics';state.expanded=true;
 try{await runSing(player,position);sing.current();}
 catch(error){
  if(state.player===player&&player.sing===sing){sing.active=false;player.lyrics=sing.originalLyrics;sing.status='error';sing.message=String(error.message||error);await disposeSingAudio(sing);render();}
  throw error;
 }
 sing.timer=setInterval(()=>{
  if(state.player!==player||player.sing!==sing)return;
  try{sing.current();if(!document.hidden)updatePlayback();}
  catch(error){stopPlayback().catch(()=>{});state.error=String(error.message||error);render();}
 },250);render();
}
async function disposeSingAudio(sing){stopSingNodes(sing);clearInterval(sing.timer);sing.gains?.forEach(gain=>gain.disconnect());sing.gains=[];sing.buffers=null;try{await sing.context.close();}catch(_){}}
async function cancelSingPreparation(player,sing){
 if(!sing.requestId||sing.preparationFinished||sing.preparationCancelled)return;
 sing.preparationCancelled=true;
 const path='Bluefin/Karaoke/'+id(player.item.Id)+'/Preparation/'+sing.requestId;
 try{if(player.mode==='mesh'){const engine=await runtime().engine();await engine.webMeshRequest(player.handle,'DELETE',path,'[]',undefined);}
 else await http(path,'DELETE',undefined,[],player.session,true,true,sing.base);}catch(_){}
}
async function retireSing(player){
 const sing=player?.sing;if(!sing)return;sing.controller.abort();sing.active=false;await disposeSingAudio(sing);
 await cancelSingPreparation(player,sing);
 if(player.sing===sing)player.sing=null;
}
async function leaveSing(player){
 const sing=player.sing;if(!sing)return;const position=sing.active?singPosition(sing):null,paused=sing.paused,lyrics=sing.originalLyrics;
 await retireSing(player);if(state.player!==player)return;if(lyrics)player.lyrics=lyrics;
 if(position!==null){
  if(player.mode==='https'&&position<(player.offset||0)){
   const item={...player.item,UserData:{...player.item.UserData,PlaybackPositionTicks:Math.floor(position*10000000)}};await play(item,state.queue,state.queueIndex);if(paused)media.pause();
  }else{seekPlayback(position);if(player.mode==='mesh')runtime().ready().webMeshControl(player.handle,'pause',paused?1:0);else if(!paused)await media.play();}
 }
 render();
}
function singControls(player){
 const sing=player.sing;if(!sing)return document.createDocumentFragment();
 const panel=node('section',undefined,'sing-controls');
 if(sing.active){
  const label=node('label','Lead vocal'),value=node('span',Math.round(sing.vocalLevel*100)+'%');label.htmlFor='bluefin-vocal-level';label.append(value);
  const range=node('input');range.id='bluefin-vocal-level';range.type='range';range.min='0';range.max='1';range.step='.01';range.value=String(sing.vocalLevel);range.setAttribute('aria-label','Lead vocal level');
  range.oninput=()=>{if(player.sing!==sing)return;sing.vocalLevel=Number(range.value);value.textContent=Math.round(sing.vocalLevel*100)+'%';if(sing.vocalGain)sing.vocalGain.gain.setTargetAtTime(sing.vocalLevel,sing.context.currentTime,.015);};
  panel.append(label,range);
 }else{
  const message=sing.status==='ready'?'Ready to sing':sing.status==='queued'?'Waiting to prepare this song…':sing.status==='preparing'?'Preparing vocals on your server…':sing.status==='error'?sing.message:'Loading Sing audio…';panel.append(node('p',message,'sing-status'));
  if(sing.status==='ready')panel.append(button('Start Sing',()=>activateSing(player).catch(error=>{state.error=String(error.message||error);render();}),'primary','mic'));
  else if(sing.status!=='error')panel.append(button('Cancel',()=>leaveSing(player),'plain'));
 }
 return panel;
}

function normalizeLyrics(value){
 if(!value||!Array.isArray(value.Lyrics)||value.Lyrics.length>4096)throw Error('Invalid lyrics.');
 const offset=value.Metadata?.Offset??0;if(!Number.isSafeInteger(offset))throw Error('Invalid lyric offset.');
 let characters=0,cueCount=0;
 const tick=value=>Number.isSafeInteger(value)?value/10000000:null;
 const boundary=(text,index)=>index===0||index===text.length||!(text.charCodeAt(index-1)>=0xd800&&text.charCodeAt(index-1)<=0xdbff&&text.charCodeAt(index)>=0xdc00&&text.charCodeAt(index)<=0xdfff);
 const lines=value.Lyrics.map(raw=>{
  if(typeof raw?.Text!=='string'||raw.Text.length>8192||(characters+=raw.Text.length)>262144)throw Error('Invalid lyric text.');
  const line={text:raw.Text,start:tick(raw.Start),cues:[]};
  if(Array.isArray(raw.Cues)&&raw.Cues.length&&line.start!==null){
   if((cueCount+=raw.Cues.length)>16384)throw Error('Too many lyric cues.');
   let endPosition=0,lastStart=-Infinity,valid=true;
   for(const cue of raw.Cues){
    const start=tick(cue?.Start),end=cue?.End==null?null:tick(cue.End),from=cue?.Position,to=cue?.EndPosition;
    if(!Number.isInteger(from)||!Number.isInteger(to)||from<endPosition||to<=from||to>line.text.length||!boundary(line.text,from)||!boundary(line.text,to)||start===null||start<lastStart||(cue?.End!=null&&(end===null||end<start))){valid=false;break;}
    line.cues.push({from,to,start,end});endPosition=to;lastStart=start;
   }
   if(!valid)line.cues=[];
  }
  return line;
 });
 const timed=lines.map((line,index)=>({index,start:line.start})).filter(line=>line.start!==null).sort((a,b)=>a.start-b.start||a.index-b.index);
 return {lines,timed,offset:offset/10000000};
}
function retireLyrics(player){
 if(player?.lyrics){player.lyrics.controller?.abort();player.lyrics.lines=[];player.lyrics.timed=[];player.lyrics.status='retired';player.lyrics=null;}
 lyricsView=null;
 if(lyricsFrame!==null){globalThis.cancelAnimationFrame?.(lyricsFrame);lyricsFrame=null;}
}
async function loadLyrics(player,force=false){
 if(pageRetired||state.player!==player||!player||player.item.Type!=='Audio'||(!force&&player.lyrics))return;
 player.lyrics?.controller?.abort();
 const epoch=state.epoch,generation=playbackGeneration,session=state.session;
 const lyrics={status:['local','free','peer'].includes(player.mode)?'local':'loading',lines:[],timed:[],offset:0,follow:true,controller:new AbortController()};
 player.lyrics=lyrics;
 if(['local','free','peer'].includes(player.mode))return;
 const current=()=>!pageRetired&&state.player===player&&player.lyrics===lyrics&&state.epoch===epoch&&state.session===session&&generation===playbackGeneration&&!lyrics.controller.signal.aborted;
 try{
  const reply=await api('Audio/'+id(player.item.Id)+'/Lyrics','GET',undefined,[],lyrics.controller.signal);
  if(!current())return;
  Object.assign(lyrics,normalizeLyrics(reply));lyrics.status=lyrics.lines.some(line=>line.text.trim())?'ready':'missing';
 }catch(error){
  if(!current())return;
  lyrics.status=notFound(error)?'missing':'error';
 }
 if(current()&&state.expanded&&state.nowPanel==='lyrics')render();
}
function lyricsPosition(){
 const p=state.player;if(p?.sing?.active)return playbackTimeline().position;
 // The mesh decoder owns this same media element. Read its exact clock once
 // the current plan is ready instead of animating between periodic snapshots.
 if(p?.mode==='mesh'&&p.snapshot?.plan&&media.__bluefinOutputOwner&&Number.isFinite(media.currentTime))return (p.offset||0)+media.currentTime;
 return playbackTimeline().position;
}
function activeLyric(lyrics,position){
 const time=position-lyrics.offset;let lo=0,hi=lyrics.timed.length;
 while(lo<hi){const mid=(lo+hi)>>1;if(lyrics.timed[mid].start<=time)lo=mid+1;else hi=mid;}
 return lo?lyrics.timed[lo-1].index:-1;
}
function updateLyrics(force=false){
 const view=lyricsView,p=state.player,lyrics=p?.lyrics;
 if(!view||view.player!==p||!state.expanded||state.nowPanel!=='lyrics'||lyrics?.status!=='ready'||!lyrics.timed.length)return;
 const position=lyricsPosition(),index=activeLyric(lyrics,position),changed=index!==view.active;
 if(changed){
  if(view.active>=0)view.lines[view.active]?.element.removeAttribute('aria-current');
  view.active=index;
  if(index>=0)view.lines[index]?.element.setAttribute('aria-current','true');
 }
 if(index>=0){
  const line=view.lines[index],time=position-lyrics.offset;
  for(const word of line.words){
   const progress=time<word.cue.start?0:word.cue.end!==null&&word.cue.end>word.cue.start?Math.round(Math.min(1,Math.max(0,(time-word.cue.start)/(word.cue.end-word.cue.start)))*1000)/10:100;
   if(word.progress!==progress){word.element.style.setProperty('--word-progress',progress+'%');word.progress=progress;}
  }
  if((changed||force)&&lyrics.follow&&Number.isFinite(line.element.offsetTop)){
   const top=Math.max(0,line.element.offsetTop-view.scroll.clientHeight*.4+line.element.clientHeight*.5);
   const reduced=globalThis.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
   view.scroll.scrollTo?.({top,behavior:force||reduced?'auto':'smooth'});
  }
 }
 view.follow.hidden=lyrics.follow;
}
function syncLyricsAnimation(){
 const active=()=>!pageRetired&&document.visibilityState!=='hidden'&&state.expanded&&state.nowPanel==='lyrics'&&lyricsView?.player===state.player&&state.player?.lyrics?.status==='ready'&&state.player.lyrics.timed.length>0&&!playbackPaused();
 if(!active()){if(lyricsFrame!==null)globalThis.cancelAnimationFrame?.(lyricsFrame);lyricsFrame=null;return;}
 if(lyricsFrame!==null||typeof globalThis.requestAnimationFrame!=='function')return;
 const frame=()=>{lyricsFrame=null;if(!active())return;updateLyrics();lyricsFrame=globalThis.requestAnimationFrame(frame);};
 lyricsFrame=globalThis.requestAnimationFrame(frame);
}
async function seekLyric(player,index){
 if(state.player!==player)return;
 const lyrics=player.lyrics,line=lyrics?.lines[index];if(line?.start==null)return;
 const position=Math.max(0,line.start+lyrics.offset);lyrics.follow=true;
 // A resumed audio lease starts at an offset. Earlier lyrics require a fresh
 // scoped lease so tapping a line always seeks to that line, not the old start.
 if(!player.sing?.active&&player.mode==='https'&&position<(player.offset||0)){
  const item={...player.item,UserData:{...player.item.UserData,PlaybackPositionTicks:Math.floor(position*10000000)}};
  await play(item,state.queue,state.queueIndex);
 }else seekPlayback(position);
 updateLyrics(true);
}
function lyricPanel(player){
 const panel=node('section',undefined,'now-panel');panel.id='now-playing-panel';panel.setAttribute('aria-label','Lyrics');
 const lyrics=player.lyrics,heading=node('div',undefined,'now-panel-heading');heading.append(node('h2','Lyrics'));
 const follow=button('Follow song',()=>{if(state.player===player&&player.lyrics){player.lyrics.follow=true;updateLyrics(true);}},'plain');follow.hidden=lyrics?.follow!==false;heading.append(follow);panel.append(heading);
 if(!lyrics||lyrics.status!=='ready'){
  const message=node('div',undefined,'lyrics-message');
  if(!lyrics||lyrics.status==='loading'){message.append(node('p','Loading lyrics…'));message.setAttribute('role','status');}
  else if(lyrics.status==='local')message.append(node('h2','Lyrics aren’t available for this file'),node('p','Open a song from your server library to use its lyrics.'));
  else if(lyrics.status==='missing')message.append(node('h2','Lyrics aren’t available for this song'),node('p','You can keep listening or choose another song.'));
  else{message.append(node('h2','Lyrics couldn’t be loaded'),node('p','Your song can keep playing.'),button('Try again',()=>{loadLyrics(player,true);render();}));}
  panel.append(message);return panel;
 }
 if(!lyrics.timed.length)panel.append(node('p','Timing is not available for these lyrics.','secondary'));
 const scroll=node('div',undefined,'lyrics-scroll');scroll.tabIndex=0;scroll.setAttribute('aria-label','Song lyrics');
 const view={player,scroll,follow,lines:[],active:-1};lyricsView=view;
 const browsing=()=>{if(state.player!==player)return;lyrics.follow=false;follow.hidden=false;};
 scroll.addEventListener('wheel',browsing,{passive:true});scroll.addEventListener('touchstart',browsing,{passive:true});
 scroll.addEventListener('pointerdown',browsing,{passive:true});
 scroll.addEventListener('keydown',event=>{if(['ArrowUp','ArrowDown','PageUp','PageDown','Home','End'].includes(event.key))browsing();});
 lyrics.lines.forEach((line,index)=>{
  const element=line.start===null?node('p',line.text,'lyric-line untimed'):button('',()=>perform(()=>seekLyric(player,index)),'lyric-line');
  element.dataset.lyricLine=String(index);const words=[];
  if(line.start!==null){
   element.setAttribute('aria-label','Seek to '+time(Math.max(0,line.start+lyrics.offset))+': '+line.text);
   if(line.cues.length){
    let at=0;
    for(const cue of line.cues){
     if(cue.from>at)element.append(node('span',line.text.slice(at,cue.from)));
     const word=node('span',line.text.slice(cue.from,cue.to),'lyric-word');word.dataset.lyricWord='';element.append(word);words.push({element:word,cue,progress:null});at=cue.to;
    }
    if(at<line.text.length)element.append(node('span',line.text.slice(at)));
   }else element.textContent=line.text;
  }
  view.lines.push({element,words});scroll.append(element);
 });
 panel.append(scroll);return panel;
}
function queuePanel(){
 const panel=node('section',undefined,'now-panel');panel.id='now-playing-panel';panel.setAttribute('aria-label','Playing next');
 const heading=node('div',undefined,'now-panel-heading');heading.append(node('h2','Playing next'));panel.append(heading);
 const scroll=node('div',undefined,'queue-scroll'),next=state.queue.slice(state.queueIndex+1);
 if(!next.length)scroll.append(node('p',state.repeat==='all'?'Your queue will repeat.':'You’re at the end of the queue.','secondary'));
 next.forEach((track,index)=>{
  const entry=action('',()=>play(track,state.queue,state.queueIndex+index+1),'queue-track');
  const label=node('span',undefined,'grow');label.append(node('strong',track.Name),node('small',subtitle(track)));entry.append(cover(track,true),label);scroll.append(entry);
 });
 panel.append(scroll);return panel;
}
function miniPlayer(){
 const p=state.player;if(!p||p.item.Type!=='Audio')return document.createDocumentFragment();
 const e=node('section',undefined,'mini-player');e.setAttribute('aria-label','Now playing');e.append(cover(p.item,true));
 const title=button('',()=>{state.expanded=true;render();},'grow');title.setAttribute('aria-label','Open Now Playing for '+p.item.Name);title.append(node('strong',p.item.Name),node('small',p.item.AlbumArtist||p.item.Artists?.join(', ')||subtitle(p.item)));e.append(title);
 const playButton=button('',toggle,'plain',playbackPaused()?'play':'pause');playButton.setAttribute('aria-label',playbackPaused()?'Play':'Pause');playButton.dataset.playToggle='';e.append(playButton);
 const next=action('',()=>skip(true),'plain','next');next.setAttribute('aria-label','Next track');next.disabled=state.busy||(state.repeat!=='all'&&state.queueIndex+1>=state.queue.length);e.append(next);return e;
}
function bindNowPlayingCollapse(sheet,player,collapse){
 const epoch=state.epoch;let gesture=null;
 const current=()=>!pageRetired&&state.epoch===epoch&&state.player===player&&state.expanded&&sheet.isConnected!==false;
 const reset=()=>{gesture=null;sheet.style.transform='';};
 const control=target=>{
  for(let element=target;element&&element!==sheet;element=element.parentElement){
   if(['INPUT','TEXTAREA','SELECT'].includes(element.tagName)||element.isContentEditable||
    element.getAttribute?.('role')==='slider')return true;
  }return false;
 };
 function begin(point,target,kind){
  reset();if(!current()||control(target)||!Number.isFinite(point?.clientX)||!Number.isFinite(point?.clientY))return;
  gesture={x:point.clientX,y:point.clientY,id:point.identifier??point.pointerId,kind,dragging:false};
 }
 function move(point,event){
  if(!gesture||!current()||!point){reset();return;}
  const dx=point.clientX-gesture.x,dy=point.clientY-gesture.y;
  if(!Number.isFinite(dx)||!Number.isFinite(dy)||dy< -12||Math.abs(dx)>12&&Math.abs(dx)>Math.abs(dy)*1.25){reset();return;}
  if(dy>12&&dy>Math.abs(dx)*1.25){
   gesture.dragging=true;if(event.cancelable)event.preventDefault();
   sheet.style.transform='translateY('+Math.min(dy,240)+'px)';
   if(gesture.kind==='pointer')try{sheet.setPointerCapture?.(gesture.id);}catch(_){}
  }
 }
 function finish(point,event){
  if(!gesture)return;const entry=gesture,valid=current();
  const dx=Number(point?.clientX)-entry.x,dy=Number(point?.clientY)-entry.y;
  reset();
  if(entry.kind==='pointer')try{sheet.releasePointerCapture?.(entry.id);}catch(_){}
  if(entry.dragging){if(event.cancelable)event.preventDefault();event.stopPropagation?.();}
  if(valid&&entry.dragging&&dy>=72&&dy>Math.abs(dx)*1.25)collapse();
 }
 // Touch listeners prevent only a downward dismissal. Upward scrolling, pinch,
 // taps and range controls retain their normal browser behavior.
 sheet.addEventListener('touchstart',event=>{
  if(event.touches?.length!==1){reset();return;}begin(event.touches[0],event.target,'touch');
 },{passive:true});
 sheet.addEventListener('touchmove',event=>{
  if(gesture?.kind!=='touch')return;
  if(event.touches?.length!==1){reset();return;}
  move([...event.touches].find(point=>point.identifier===gesture.id),event);
 },{passive:false});
 sheet.addEventListener('touchend',event=>{
  if(gesture?.kind==='touch')finish([...event.changedTouches].find(point=>point.identifier===gesture.id),event);
 },{passive:false});
 sheet.addEventListener('touchcancel',reset,{passive:true});
 // Mouse/pen dragging offers the same action on desktop; touch events own
 // mobile gestures so their scrolling decision is not duplicated.
 sheet.addEventListener('pointerdown',event=>{
  if(event.pointerType==='touch'||event.button!==0||event.isPrimary===false)return;begin(event,event.target,'pointer');
 });
 sheet.addEventListener('pointermove',event=>{if(gesture?.kind==='pointer'&&event.pointerId===gesture.id)move(event,event);});
 sheet.addEventListener('pointerup',event=>{if(gesture?.kind==='pointer'&&event.pointerId===gesture.id)finish(event,event);});
 sheet.addEventListener('pointercancel',reset);
}
function nowPlaying(){
 const player=state.player;if(!player){state.expanded=false;return document.createDocumentFragment();}
 const sheet=node('section',undefined,'sheet now-playing-sheet');sheet.setAttribute('role','dialog');sheet.setAttribute('aria-modal','true');sheet.setAttribute('aria-label','Now Playing');sheet.id='bluefin-dialog';sheet.tabIndex=-1;
 const ambience=node('div',undefined,'now-ambience');ambience.setAttribute('aria-hidden','true');bindArtwork(ambience,player.item);
 const inner=node('div',undefined,'now-playing'),bar=node('div',undefined,'toolbar');
 const collapse=()=>{if(state.player===player&&state.expanded&&!pageRetired){state.expanded=false;render();}};
 bindNowPlayingCollapse(sheet,player,collapse);
 const close=button('',collapse,'plain','down');close.setAttribute('aria-label','Close Now Playing');
 bar.append(close,node('span',player.sing?.active?'BLUEFIN SING':'NOW PLAYING','now-caption'),action('Stop',()=>stopPlayback(),'plain'));inner.append(bar);
 const layout=node('div',undefined,'now-layout'),primary=node('div',undefined,'now-primary'),stage=node('div',undefined,'now-stage'),art=node('div',undefined,'now-art');
 layout.dataset.panel=state.nowPanel;
 if(state.nowPanel==='artwork')art.id='now-playing-panel';
 art.append(icon('music'));bindArtwork(art,player.item);stage.append(art);primary.append(stage);
 const controls=node('div',undefined,'now-controls'),title=node('div',undefined,'now-track-title');
 title.append(node('h1',player.item.Name),node('p',player.item.AlbumArtist||player.item.Artists?.join(', ')||''));controls.append(title);
 if(player.mode==='free')controls.append(freeCredits(player.freeItem));
 if(player.mode==='peer')controls.append(node('p','Shared by a directly linked device','now-source'));
 if(player.mode==='local')controls.append(node('p','Local file'+(player.item.Album?' · '+player.item.Album:''),'now-source'));
 const timeline=playbackTimeline(),seek=node('input');seek.type='range';seek.min=String(timeline.minimum);seek.max=String(Math.max(timeline.duration,timeline.minimum+1));seek.step='.1';seek.value=String(timeline.position);seek.disabled=timeline.duration<=0;
 seek.setAttribute('aria-label','Playback position');seek.dataset.seek='';seek.oninput=()=>seekPlayback(Number(seek.value));
 const times=node('div',undefined,'time-row'),position=node('span',time(timeline.position)),remaining=node('span','−'+time(timeline.duration-timeline.position));position.dataset.position='';remaining.dataset.remaining='';times.append(position,remaining);controls.append(seek,times);
 const transport=node('div',undefined,'transport'),shuffle=button('',toggleShuffle,state.shuffle?'on':'','shuffle');shuffle.setAttribute('aria-label','Shuffle');shuffle.setAttribute('aria-pressed',String(state.shuffle));shuffle.disabled=state.queue.length<2;
 const previous=action('',()=>skip(false),'','previous');previous.setAttribute('aria-label','Previous track');previous.disabled=player.mode==='peer';
 const toggleButton=button('',toggle,'main-play',playbackPaused()?'play':'pause');toggleButton.dataset.playToggle='';toggleButton.setAttribute('aria-label',playbackPaused()?'Play':'Pause');
 const next=action('',()=>skip(true),'','next');next.setAttribute('aria-label','Next track');next.disabled=state.busy||(state.repeat!=='all'&&state.queueIndex+1>=state.queue.length);
 const repeat=button('',()=>{state.repeat=({off:'all',all:'one',one:'off'})[state.repeat];syncLocalQueue();render();},state.repeat==='off'?'':'on','repeat');repeat.setAttribute('aria-label','Repeat: '+state.repeat);repeat.setAttribute('aria-pressed',String(state.repeat!=='off'));repeat.disabled=player.mode==='peer';
 transport.append(shuffle,previous,toggleButton,next,repeat);controls.append(transport);
 const options=node('div',undefined,'player-options');
 for(const [label,panel,symbol]of(player.mode==='peer'?[]:player.mode==='free'?[['Queue','queue','queue']]:[['Lyrics','lyrics','lyrics'],['Queue','queue','queue']])){
  const choice=button(label,()=>{state.nowPanel=state.nowPanel===panel?'artwork':panel;render();},'',symbol);choice.setAttribute('aria-pressed',String(state.nowPanel===panel));choice.setAttribute('aria-controls','now-playing-panel');options.append(choice);
 }
 if(singSupported(player)){
  const sing=button('Sing',()=>{
   const task=player.sing?.active?leaveSing(player):player.sing?.status==='ready'?activateSing(player):prepareSing(player);
   Promise.resolve(task).catch(error=>{if(state.player===player){state.error=String(error.message||error);render();}});
  },'','mic');
  sing.setAttribute('aria-pressed',String(!!player.sing?.active));sing.disabled=['loading','queued','preparing'].includes(player.sing?.status);options.append(sing);
 }
 if(typeof media.webkitShowPlaybackTargetPicker==='function'&&!player.sing?.active){const output=button('AirPlay',()=>media.webkitShowPlaybackTargetPicker(),'','airplay');output.setAttribute('aria-label','Choose AirPlay speakers');options.append(output);}
 controls.append(options,singControls(player));primary.append(controls);layout.append(primary);
 if(state.nowPanel==='lyrics'||state.nowPanel==='queue'){const secondary=node('div',undefined,'now-secondary');secondary.append(state.nowPanel==='lyrics'?lyricPanel(player):queuePanel());layout.append(secondary);}
 inner.append(layout,status());sheet.append(ambience,inner);return sheet;
}
function updatePlayback(){
 const timeline=playbackTimeline();
 for(const b of document.querySelectorAll('[data-play-toggle]')){b.replaceChildren(icon(playbackPaused()?'play':'pause'));b.setAttribute('aria-label',playbackPaused()?'Play':'Pause');}
 for(const e of document.querySelectorAll('[data-position]'))e.textContent=time(timeline.position);
 for(const e of document.querySelectorAll('[data-remaining]'))e.textContent='−'+time(timeline.duration-timeline.position);
 for(const e of document.querySelectorAll('[data-seek]')){e.min=String(timeline.minimum);e.max=String(Math.max(timeline.duration,timeline.minimum+1));e.disabled=!timeline.duration;if(document.activeElement!==e)e.value=String(timeline.position);}
 updateLyrics();syncLyricsAnimation();
}
async function signOut(){
 retireConnectedDevice();
 clearDeviceApproval();
 meshAuthentication?.cancel();
 musicLibrary?.reset();
 musicServices?.disconnect();
 appleMusic?.disconnect().catch(()=>{});
 const session=state.session,mode=state.mode,base=state.base;retireWatchRoom();state.epoch++;state.pairingView++;
 clearInviteTimers();state.sheet=null;state.phase='browse';state.session=null;clearPrivateView();state.tab='Home';state.route={kind:'public_home'};clearImages();
 let cleanup;
 try{await stopPlayback();}catch(error){cleanup=error;}
 try{localLibrary?.clear();}catch(error){cleanup=cleanup||error;}
 state.localSnapshot=null;
 try{if(session){if(mode==='mesh'){await(await runtime().engine()).webMeshLogout(session.handle);meshRetirement=null;}
  else await http('Sessions/Logout','POST',undefined,[],session,false,true,base);}}
 catch(error){cleanup=error;}
 if(pageRetired)return;
 state.mode='mesh';state.base=hostedBase();state.server=null;state.options={};state.remember=false;
 if(cleanup)throw Error('Signed out in this tab. Remote cleanup is not confirmed; '+String(cleanup.message||cleanup));
 if(session&&mode==='mesh')meshBeginStarted=false;
}
function clearImages(){state.imageEpoch++;clearTimeout(artworkScrollTimer);clearTimeout(artworkRetryTimer);for(const controller of imageControllers)controller.abort();imageControllers.clear();artworkPending.clear();artworkMissing.clear();artworkRetries.clear();for(const url of state.images.values())URL.revokeObjectURL(url);state.images.clear();imageSizes.clear();}
// Measure actual chrome after text scaling, viewport changes and playback changes.
// Only padding/position depend on these values, so observing chrome cannot grow it.
let bottomChromeObserver=null;
function updateBottomChromeInsets(){
 const style=document.documentElement?.style;
 if(typeof style?.setProperty!=='function'||pageRetired)return;
 const nav=app.querySelector?.('.tabbar');
 const minis=[...(app.querySelectorAll?.('.mini-player,.apple-music-mini')||[])];
 const compact=!globalThis.matchMedia?.('(orientation: landscape)').matches;
 const viewport=Number(globalThis.innerHeight)||Number(document.documentElement.clientHeight)||0;
 if(!viewport)return;
 const set=(name,value)=>{if(style.getPropertyValue?.(name)!==value)style.setProperty(name,value);};
 if(compact&&nav){
  set('--bluefin-measured-nav-height',Math.ceil(nav.getBoundingClientRect().height)+'px');
 }else{style.removeProperty?.('--bluefin-measured-nav-height');}
 // Read the mini player after updating its offset above the measured tab bar.
 let top=viewport;
 for(const element of [compact?nav:null,...minis]){
  if(!element||element.hidden||element.isConnected===false)continue;
  const rect=element.getBoundingClientRect();
  if(rect.height>0&&rect.bottom>0&&rect.top<viewport)top=Math.min(top,rect.top);
 }
 set('--bluefin-bottom-clearance',Math.ceil(Math.max(0,viewport-top)+24)+'px');
 scheduleVirtualViews();
}
function observeBottomChrome(){
 bottomChromeObserver?.disconnect();
 if(typeof globalThis.ResizeObserver==='function'){
  bottomChromeObserver??=new ResizeObserver(updateBottomChromeInsets);
  for(const element of app.querySelectorAll?.('.tabbar,.mini-player,.apple-music-mini')||[])bottomChromeObserver.observe(element);
 }
 updateBottomChromeInsets();
}
addEventListener('resize',updateBottomChromeInsets,{passive:true});
function render(){
 if(connectedDeviceLinks&&(state.sheet!=='connectedDevice'||state.expanded))retireConnectedDevice();
 discoveryVisualUpdates=[];
 if(activeSportsDiscovery&&activeSportsDiscovery!==state.route.window){const previous=activeSportsDiscovery;activeSportsDiscovery=null;previous.stop();}
 if(state.route.kind==='youtube_source'&&!state.route.invalidated&&!youtubeSourceCurrent(state.route)){
  state.route.invalidated=true;state.route.youtubeController?.abort();state.route.window?.stop();state.route.window=null;
 }
 if(freeBookRead&&(pageRetired||freeBookRead.route!==state.route||freeBookRead.epoch!==state.epoch||freeBookRead.session!==state.session||
  freeBookRead.revision!==freeLibraries?.snapshot().revision||!freeLibraries.allowedItem(freeBookRead.item)))retireFreeBook();
 if(freeQueuePreparation&&(pageRetired||freeQueuePreparation.route!==state.route||freeQueuePreparation.epoch!==state.epoch||
  freeQueuePreparation.session!==state.session||freeQueuePreparation.revision!==freeLibraries?.snapshot().revision)){
  freeQueuePreparation.controller.abort();freeQueuePreparation=null;
 }
 musicLibrary?.setActive(!pageRetired&&state.route.kind==='music'&&!!state.session);
 if(pageRetired)return;
 expireInvitation();
 appleMusic?.bind();musicServices?.bind();musicLibrary?.bind();
 if(youtubePlayback&&(youtubePlayback.route!==state.route||youtubePlayback.epoch!==state.epoch||state.capability||state.sheet||state.expanded))closeYouTubePlayer(false);
 updateWatchRoomControls();
 disposeVirtualViews();
 lyricsView=null;
 const active=document.activeElement,activeId=active?.id,activeKey=active?.dataset?.focusKey;
 const routeChanged=renderedRoute!==null&&renderedRoute!==state.route;
 const selection=active?.tagName==='INPUT'&&['search','text','password'].includes(active.type)?[active.selectionStart,active.selectionEnd,active.selectionDirection]:null;
 const videoModal=!state.capability&&!!state.player&&state.player.item.Type!=='Audio'&&!state.sheet&&!state.expanded;
 const modal=!!state.capability||!!state.sheet||state.expanded||videoModal||!!youtubePlayback;
 if(modal)pendingRouteFocus=null;else keepRouteFocus();
 if(modal&&!modalWasOpen)focusReturn={id:activeId,key:activeKey};
 document.body.classList.toggle('signed-in',!!state.session||state.local);
 document.body.classList.toggle('with-navigation',true);
 document.body.classList.toggle('with-apple-music',!!appleMusic?.hasPlayback);
 const fragment=document.createDocumentFragment();
 const connecting=!state.session&&!state.local&&!['browse','public-search'].includes(state.phase);
 const main=state.route.kind==='library'?libraryView():state.route.kind==='youtube_source'?youtubeSourceView():state.route.kind==='free_sources'?librariesSourcesView():['free_browse','free_detail'].includes(state.route.kind)?freeBrowseView():connecting?welcome():state.route.kind==='apple_music'?appleMusicPage():
  ['public_home','public_category'].includes(state.route.kind)||state.route.kind==='home'&&state.route.publicHome?publicBrowseView():
  state.session||state.local||['sports','sports_detail','sports_discovery'].includes(state.route.kind)?libraryView():state.phase==='public-search'||state.route.kind==='public-detail'?publicSearchView():publicBrowseView();
 main.tabIndex=-1;
 if(modal){main.inert=true;main.setAttribute('aria-hidden','true');}fragment.append(main);
 const nav=tabbar();if(modal){nav.inert=true;nav.setAttribute('aria-hidden','true');}fragment.append(nav);
 if(state.session||state.local||['free','peer'].includes(state.player?.mode)){const mini=miniPlayer();if(modal){mini.inert=true;mini.setAttribute('aria-hidden','true');}fragment.append(mini);}
 const appleMini=appleMusic?.renderMini();if(appleMini){if(modal){appleMini.inert=true;appleMini.setAttribute('aria-hidden','true');}fragment.append(appleMini);}
 if(state.sheet||state.expanded){
  const sheetRoot=sheet();
  if(state.capability){sheetRoot.inert=true;sheetRoot.setAttribute('aria-hidden','true');}
  fragment.append(sheetRoot);
 }
 const help=state.capability?capabilitySheet():null;
 if(help)fragment.append(help);
 app.replaceChildren(fragment);
 applyDiscoveryVisualUpdates();
 const credits=document.getElementById('free-video-credits');if(credits){credits.replaceChildren();if(state.player?.mode==='free'&&state.player.item.Type!=='Audio')credits.append(freeCredits(state.player.freeItem));}
 observeBottomChrome();
 for(const view of virtualViews)view.update();
 const restoreRouteScroll=!modal&&(routeChanged||state.route.restoreScroll);
 if(restoreRouteScroll){
  // Establish the canvas height, then mount the restored viewport before
  // looking for its saved focus target.
  window.scrollTo?.(0,state.route.savedScrollY||0);
  for(const view of virtualViews)view.update();
 }
 if(help){
  if(typeof help.showModal==='function')help.showModal();
  else{help.setAttribute('open','');help.querySelector?.('button')?.focus?.();}
 }
 const host=document.getElementById('media-host');host.inert=!videoModal;host.setAttribute('aria-hidden',String(!videoModal));
 if(videoModal){host.setAttribute('role','dialog');host.setAttribute('aria-modal','true');host.setAttribute('aria-label',state.player.item.Name);host.tabIndex=-1;}
 else{host.removeAttribute('role');host.removeAttribute('aria-modal');}
 const restoreHint=(routeChanged||state.route.restoreScroll)&&state.route.savedFocus;
 let focus;
 if(modal&&!modalWasOpen)focus=youtubePlayback?.dialog||(videoModal?host:document.querySelector?.('#bluefin-dialog'));
 else if(!modal&&modalWasOpen){focus=findFocus(focusReturn);focusReturn=null;}
 else focus=findFocus(restoreHint||{id:activeId,key:activeKey});
 // A detail/Explore action can disappear on the destination. Give keyboard
 // and screen-reader users the new content, not the document's body.
 if(!modal&&!focus&&routeChanged)focus=main;
 modalWasOpen=modal;
 if(!help&&focus&&!focus.inert){
  focus.focus?.({preventScroll:true});
  if(selection&&focus.id===activeId&&selection[0]!==null)focus.setSelectionRange?.(...selection);
 }
 // A page boundary can still be loading. Restore once only while the user
 // remains on this route, at this scroll position, focused on our fallback.
 if(!modal&&focus===main){
  if(restoreHint&&(restoreHint.id||restoreHint.key)&&!findFocus(restoreHint))
   pendingRouteFocus={route:state.route,hint:restoreHint,anchor:main,scrollY:globalThis.scrollY||0};
  else if(pendingRouteFocus)pendingRouteFocus.anchor=main;
 }else pendingRouteFocus=null;
 if(restoreRouteScroll)state.route.restoreScroll=false;
 renderedRoute=state.route;
 restoreDeferredRouteFocus();
 scheduleVirtualViews();pumpArtwork();updateLyrics(true);syncLyricsAnimation();
}
let meshRecoveryNotice='';
window.addEventListener('bluefin-mesh-status',event=>{
 const detail=event.detail;
 if(pageRetired||state.mode!=='mesh'||!state.session||state.session.handle!==detail?.handle)return;
 if(detail.state==='healthy'){
  if(state.notice===meshRecoveryNotice)state.notice='';
  meshRecoveryNotice='';
 }else if(detail.state==='offline'||detail.state==='reconnecting'){
  meshRecoveryNotice=detail.state==='offline'?'Waiting for internet to reconnect to your NAS.':'Reconnecting to your NAS…';
  state.notice=meshRecoveryNotice;
 }else if(detail.state==='blocked'){
  if(state.notice===meshRecoveryNotice)state.notice='';
  meshRecoveryNotice='';
  state.error='The secure NAS connection needs verification. Resume your saved connection.';
 }else return;
 render();
});
window.addEventListener('bluefin-external-playback',event=>{if(event.detail?.provider!=='youtube')closeYouTubePlayer();});
document.addEventListener('visibilitychange',()=>{if(expireInvitation())render();if(document.hidden){try{youtubePlayback?.api?.pauseVideo?.();}catch(_){}}updateLyrics(true);syncLyricsAnimation();});
document.addEventListener('keydown',event=>{
 if(state.capability)return;
 const dialog=youtubePlayback?.dialog||document.querySelector?.('#bluefin-dialog')||
  (state.player?.item.Type!=='Audio'&&state.player?document.getElementById('media-host'):null);
 if(!dialog)return;
 if(event.key==='Escape'){event.preventDefault();if(youtubePlayback)closeYouTubePlayer();else if(state.sheet||state.expanded)closeSheet();else perform(()=>stopPlayback());return;}
 if(event.key!=='Tab')return;
 const controls=[...dialog.querySelectorAll('button:not([disabled]),a[href],input:not([disabled]),select:not([disabled]),summary,video[controls],iframe')]
  .filter(e=>!e.hidden&&e.getAttribute('aria-hidden')!=='true'&&e.getClientRects().length);
 if(!controls.length){event.preventDefault();dialog.focus();return;}
 const first=controls[0],last=controls[controls.length-1];
 if(!dialog.contains(document.activeElement)||document.activeElement===dialog){event.preventDefault();(event.shiftKey?last:first).focus();}
 else if(event.shiftKey&&document.activeElement===first){event.preventDefault();last.focus();}
 else if(!event.shiftKey&&document.activeElement===last){event.preventDefault();first.focus();}
});

media.addEventListener('play',()=>{
 const p=state.player;
 if(!pageRetired&&p?.mode==='https'&&p.lease.kind==='tv'&&p.pausedAt&&Date.now()-p.pausedAt>70000){
  const position=Math.floor(((p.offset||0)+(media.currentTime||0))*10000000);
  const item={...p.item,UserData:{...p.item.UserData,PlaybackPositionTicks:position}};
  p.pausedAt=null;media.pause();perform(()=>play(item,state.queue,state.queueIndex));return;
 }
 if(p)p.pausedAt=null;updatePlayback();
});
media.addEventListener('pause',()=>{if(state.player)state.player.pausedAt=Date.now();updatePlayback();});
media.addEventListener('timeupdate',updatePlayback);
function applyMediaMetadata(){
 const p=state.player;if(pageRetired||!p)return;
 if(p.mode==='local'&&p.generation===playbackGeneration&&(media.currentSrc||media.src)===p.source.url)p.source.metadata(media.duration);
 else if(p.mode==='https'&&media.__bluefinOutputOwner===p.domOwner&&p.item.Type!=='Audio'&&!p.resumeApplied&&Number.isFinite(media.duration)&&media.duration>0){
  const target=p.resumePosition||0;
  if(target>0){
   const restart=target>=media.duration;
   try{media.currentTime=restart?0:target;p.resumeApplied=true;p.reportingReady=true;if(restart){p.resumePosition=0;state.notice='The saved position is beyond this version. Starting from the beginning.';document.getElementById('media-status').textContent=state.notice;render();}reportProgress('started').catch(()=>{});}catch(_){/* Retry when metadata becomes seekable. */}
  }else if(target===0){p.resumeApplied=true;p.reportingReady=true;}
 }
 updatePlayback();
}
media.addEventListener('loadedmetadata',applyMediaMetadata);
media.addEventListener('durationchange',applyMediaMetadata);
media.addEventListener('canplay',applyMediaMetadata);
media.addEventListener('encrypted',()=>{if(!['local','peer'].includes(state.player?.mode)||pageRetired)return;stopPlayback(false).catch(()=>{});state.error='This file is protected. Play it through its licensed provider or choose an unprotected local file.';render();});
media.addEventListener('ended',()=>{if(pageRetired||!state.player||state.player.sing?.active||!media.ended)return;if(state.player.mode==='peer'){stopPlayback(false).catch(()=>{}).finally(render);return;}perform(async()=>{await reportProgress('stopped').catch(()=>{});await skip(true,true);});});
media.addEventListener('error',()=>{if(pageRetired||state.player?.sing?.active||!media.getAttribute('src'))return;if(state.player?.mode==='peer'){stopPlayback(false).catch(()=>{});state.error='The song owner stopped sharing or disconnected.';}else if(state.player?.mode==='local'){stopPlayback(false).catch(()=>{});state.error='This local file could not play. Its format may be unsupported or protected. Choose another file.';}else state.error='This media could not play. Try another title or refresh your library.';render();});
document.addEventListener('visibilitychange',()=>{
 if(state.route.kind!=='sports_discovery'||pageRetired)return;
 clearTimeout(sportsRefreshTimer);
 if(document.hidden)state.route.window?.pause();
 else loadRoute().catch(error=>{if(error.name!=='AbortError')state.error=String(error.message||error);}).finally(render);
});
window.addEventListener('pagehide',()=>{
 discoveryVisualUpdates=[];
 activeSportsDiscovery?.stop();activeSportsDiscovery=null;clearTimeout(sportsRefreshTimer);
 meshAuthentication?.cancel();
 retireFreeBook();
 deviceLinks?.destroy();
 retireConnectedDevice();
 freeLibraries?.destroy();
 publicDirectory?.destroy();
 musicLibrary?.destroy();
 musicServices?.destroy();
 appleMusic?.destroy().catch(()=>{});
 if(pageRetired)return;
 closeYouTubePlayer(false);
 const p=state.player,session=state.session,mode=state.mode,base=state.base;
 retireWatchRoom();pageRetired=true;state.epoch++;state.pairingView++;playbackGeneration++;
 for(const controller of requestControllers)controller.abort();requestControllers.clear();
 clearInviteTimers();clearInterval(leaseRenew);clearInterval(progressTimer);clearInterval(meshPoll);
 disposeVirtualViews();
 state.player=null;retireLyrics(p);clearOutput(p);retireSing(p).catch(()=>{});
 if(p?.mode==='peer')retirePeerAudio(p).catch(()=>{});
 try{runtime()?.ready()?.webMeshPageExit();}catch(_){}
 if(mode!=='mesh'){
  if(p?.lease)releaseLease(p.lease,p.session,true).catch(()=>{});
  if(session)http('Sessions/Logout','POST',undefined,[],session,true,true,base).catch(()=>{});
 }
 state.session=null;clearPrivateView();clearImages();
 bottomChromeObserver?.disconnect();
 app.replaceChildren(node('p','This browser page is closed. Reopen Bluefin to connect.','notice'));
});
window.addEventListener('pageshow',event=>{if(event.persisted)location.reload();});
const videoBar=node('div',undefined,'video-toolbar');
videoRoomActions=node('div',undefined,'utility-actions');
videoBar.append(button('Done',()=>perform(async()=>{if(watchRoom)await leaveWatchRoom();else await stopPlayback();}),'plain'),videoRoomActions,
 button('Full screen',()=>{if(media.requestFullscreen)media.requestFullscreen().catch(()=>{});else if(media.webkitEnterFullscreen)media.webkitEnterFullscreen();},'plain'));
document.getElementById('media-host').append(videoBar);
const freeVideoCredits=node('div',undefined,'free-video-credits');freeVideoCredits.id='free-video-credits';document.getElementById('media-host').append(freeVideoCredits);
document.getElementById('startup-status')?.remove();
render();
freeLibraries?.refresh().catch(()=>{});
})();

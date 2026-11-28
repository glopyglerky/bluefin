// Official MusicKit on the Web boundary. Apple owns account tokens and playback.
// Bluefin receives catalog metadata; it never extracts or forwards provider media.
(function (root) {
'use strict';
const SDK_URL='https://js-cdn.music.apple.com/musickit/v3/musickit.js';
const MAX_ROWS=500;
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
  if(!/^\/v1\/(?:me\/library(?:\/|$)|catalog\/[a-zA-Z0-9-]+\/search$)/.test(url.pathname))return null;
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
function artwork(resource){
 try{
  const raw=resource?.attributes?.artwork?.url;
  if(typeof raw!=='string'||raw.length>4096)return null;
  const url=new URL(raw.replaceAll('{w}','96').replaceAll('{h}','96').replaceAll('{f}','jpg'));
  if(url.protocol!=='https:'||url.username||url.password||url.port||url.hash||!url.hostname.endsWith('.mzstatic.com'))return null;
  return url.href;
 }catch(_){return null;}
}
class Controller {
 constructor(adapter){
  this.adapter=adapter;this.generation=0;this.playbackGeneration=0;this.searchGeneration=0;
  this.boundKey=undefined;this.music=null;this.sdk=null;this.work=Promise.resolve();this.retirement=Promise.resolve();
  this.ready=false;this.connected=false;this.busy=false;this.loading=false;this.hasPlayback=false;
  this.query='';this.source='catalog';this.rows=[];this.next=null;this.problem='';this.requested=null;
  this.listeners=[];this.expiry=0;this.timer=null;this.notificationPending=false;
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
   this.connected=false;this.rows=[];this.next=null;this.searchGeneration++;
   await music.unauthorize();
  }
  else if(this.connected&&!music.isAuthorized){this.connected=false;this.rows=[];this.next=null;this.hasPlayback=false;}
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
 async connect(){
  if(!this.ready||!this.context().available)throw new Error('Prepare Apple Music first.');
  return this.execute(async generation=>{
   // Invoked by the Connect button while the browser still has a user gesture.
   await this.music.authorize();
   this.assert(generation);
   if(!this.music.isAuthorized)throw new Error('Apple Music authorization was not granted.');
   this.connected=true;this.rows=[];this.next=null;
  },'Apple Music was not connected. Complete Apple’s sign-in and permission prompt, then try again.');
 }
 installListeners(){
  const music=this.music,generation=this.generation;
  const current=()=>this.music===music&&this.current(generation);
  const listen=(name,handler)=>{music.addEventListener(name,handler);this.listeners.push([music,name,handler]);};
  for(const name of ['playbackStateDidChange','nowPlayingItemDidChange','queueItemsDidChange'])listen(name,()=>{
   if(current()&&this.connected)this.notify();
  });
  for(const name of ['playbackTimeDidChange','playbackDurationDidChange'])listen(name,()=>{if(current())this.updateTime();});
  listen('authorizationStatusDidChange',()=>{
   if(!current()||music.isAuthorized||!this.connected)return;
   this.connected=false;this.rows=[];this.next=null;this.searchGeneration++;
   this.stop().catch(()=>{});this.problem='Apple Music permission changed. Connect again to continue.';this.notify();
  });
  listen('storefrontCountryCodeDidChange',()=>{if(!current())return;this.rows=[];this.next=null;this.searchGeneration++;this.notify();});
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
  if(!this.connected||!this.music?.isAuthorized||!this.ready)return;
  const generation=this.generation,request=++this.searchGeneration;
  const term=this.query.trim();
  if(term.length>512){this.problem='Use a shorter search.';this.notify();return;}
  if(!append){this.rows=[];this.next=null;}
  if(this.source==='catalog'&&!term){this.loading=false;this.notify();return;}
  if(append&&!this.next)return;
  const path=append?this.next:this.source==='catalog'?'/v1/catalog/{{storefrontId}}/search':
   term?'/v1/me/library/search':'/v1/me/library/songs';
  const query=append?{}:this.source==='catalog'?{term,types:'songs',limit:25}:
   term?{term,types:'library-songs',limit:25}:{limit:25};
  const current=()=>{this.assert(generation);if(request!==this.searchGeneration||!this.connected)throw canceled();};
  this.loading=true;this.problem='';this.notify();
  try{
   const response=await this.music.api.music(path,query);current();
   const data=response?.data;
   const page=data?.results?.songs||data?.results?.['library-songs']||data;
   if(!Array.isArray(page?.data))throw new Error('Invalid catalog response.');
   const known=new Set(this.rows.map(row=>row.type+':'+row.id));
   const added=page.data.filter(row=>{
    if(!['songs','library-songs'].includes(row?.type)||typeof row.id!=='string'||row.id.length>200||!row.attributes)return false;
    const key=row.type+':'+row.id;if(known.has(key))return false;known.add(key);return true;
   });
   this.rows=(append?this.rows:[]).concat(added).slice(0,MAX_ROWS);
   this.next=this.rows.length<MAX_ROWS?nextPage(page.next):null;
  }catch(error){
   if(this.current(generation)&&request===this.searchGeneration&&error?.name!=='AbortError')this.problem='Apple Music could not load these songs. Check your connection and try again.';
  }finally{if(this.current(generation)&&request===this.searchGeneration){this.loading=false;this.notify();}}
 }
 selection(raw,canOpen=()=>true){
  const reference=catalogReference(raw);
  this.requested=reference?{raw,reference,canOpen}:null;
  return !!reference;
 }
 async playURL(raw,canOpen=()=>true){
  const reference=catalogReference(raw);
  if(!reference||!canOpen())throw new Error('This Apple Music offer is unavailable.');
  return this.start(async generation=>{
   const response=await this.music.api.music('/v1/catalog/{{storefrontId}}/'+({song:'songs',album:'albums',playlist:'playlists'}[reference.kind])+'/'+encodeURIComponent(reference.id));
   this.assert(generation);
   const item=response?.data?.data?.[0];
   if(!item?.attributes?.playParams)throw new Error('This item cannot be played in your storefront.');
   return {[reference.kind]:reference.id};
  },canOpen);
 }
 playItem(item){
  if(!this.rows.includes(item)||!item.attributes?.playParams)return Promise.reject(new Error('Choose a playable Apple Music song.'));
  return this.start(async()=>({items:[item]}));
 }
 async start(selection,canOpen=()=>true){
  if(!this.connected||!this.music?.isAuthorized||!this.ready)throw new Error('Connect Apple Music first.');
  const playback=++this.playbackGeneration;
  return this.execute(async generation=>{
   const options=await selection(generation);
   this.assert(generation);
   if(playback!==this.playbackGeneration||!canOpen()||!this.music.isAuthorized)throw canceled();
   await this.adapter.beforePlay();
   this.assert(generation);
   if(playback!==this.playbackGeneration||!canOpen()||!this.music.isAuthorized)throw canceled();
   await this.adapter.broadcast?.('appleMusic');
   this.assert(generation);
   if(playback!==this.playbackGeneration||!canOpen()||!this.music.isAuthorized)throw canceled();
   await this.music.setQueue(options);
   this.assert(generation);
   if(playback!==this.playbackGeneration||!canOpen()||!this.music.isAuthorized)throw canceled();
   this.hasPlayback=true;this.notify();
   await this.music.play();
   this.assert(generation);
   if(playback!==this.playbackGeneration)throw canceled();
  },'Apple Music could not play this selection. Check your subscription and browser support, then press Play to retry.');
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
   if(playback!==this.playbackGeneration)throw canceled();
   if(action==='play'){
    await this.adapter.beforePlay();this.assert(generation);
    if(playback!==this.playbackGeneration)throw canceled();
    await this.adapter.broadcast?.('appleMusic');this.assert(generation);
    if(playback!==this.playbackGeneration||!this.music.isAuthorized)throw canceled();
    await this.music.play();
   }else if(action==='pause')await this.music.pause();
   else if(action==='next')await this.music.skipToNextItem();
   else if(action==='previous')await this.music.skipToPreviousItem();
   else if(action==='seek'&&Number.isFinite(value))await this.music.seekToTime(Math.max(0,value));
   this.assert(generation);
  },'Apple Music could not complete that playback action. Please try again.');
 }
 stop(){
  this.playbackGeneration++;this.hasPlayback=false;this.notify();
  const music=this.music;
  const immediate=music?quiet(()=>music.stop()):Promise.resolve();
  // The immediate promise is also owned: it cannot outlive this retirement.
  this.retirement=this.schedule(async()=>{await immediate;await clearPlayer(this.music||music);});
  this.retirement.catch(()=>{});
  return this.retirement;
 }
 retire(){
  this.generation++;this.playbackGeneration++;this.searchGeneration++;
  clearTimeout(this.timer);this.timer=null;this.ready=false;this.connected=false;this.busy=false;this.loading=false;
  this.rows=[];this.next=null;this.query='';this.source='catalog';this.hasPlayback=false;this.requested=null;this.problem='';
  const music=this.music;this.removeListeners();
  const immediate=music?Promise.all([quiet(()=>music.stop()),quiet(()=>music.unauthorize())]):Promise.resolve();
  // Finish every old command, then clear any late playback or authorization.
  // A failed stop/queue clear still attempts unauthorize and rejects the barrier.
  this.retirement=this.schedule(async()=>{await immediate;await clearPlayer(this.music||music,true);});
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
  panel.append(element('p','Listen in Bluefin with your Apple Music account. Apple handles sign-in and playback.','secondary'));
  const context=this.context();
  if(!context.available){panel.append(element('p',context.reason||'Sign in to Bluefin to connect Apple Music.'));return panel;}
  const controls=element('div',undefined,'actions');
  if(!this.ready||this.expiry<=Date.now()/1000+60)controls.append(this.button(this.busy?'Preparing Apple Music…':this.expiry?'Renew Apple Music':'Prepare Apple Music',()=>this.reconnect()));
  else if(!this.connected)controls.append(this.button(this.busy?'Connecting…':'Connect Apple Music',()=>this.connect(),'primary'));
  else{controls.append(element('span','Connected to Apple Music','secondary'),this.button('Disconnect',()=>this.disconnect(),'plain'));}
  if(this.busy)for(const button of controls.querySelectorAll('button'))button.disabled=true;
  panel.append(controls);
  if(this.problem){const status=element('p',this.problem,'notice');status.setAttribute('role','status');panel.append(status);}
  if(this.requested){
   const chosen=this.requested;
   const section=element('div',undefined,'apple-music-selection');
   section.append(element('h3','Selected Apple Music title'));
   const play=this.button('Play in Bluefin',()=>this.playURL(chosen.raw,chosen.canOpen),'primary');
   play.disabled=!this.connected||!this.ready||this.busy||!chosen.canOpen();
   section.append(play);
   if(!this.connected)section.append(element('p','Connect Apple Music above, then play this title.','secondary'));
   const link=element('a','Open in Apple Music');link.href=chosen.raw;link.target='_blank';link.rel='noopener noreferrer';section.append(link);panel.append(section);
  }
  if(this.connected){
   const form=element('form',undefined,'apple-music-search');
   const label=element('label','Source'),select=element('select');select.id='apple-music-source';
   for(const [value,name]of [['catalog','Apple Music catalog'],['library','Your Apple Music library']]){const option=element('option',name);option.value=value;option.selected=this.source===value;select.append(option);}
   select.onchange=()=>{this.source=select.value;this.search(false);};label.append(select);
   const search=element('input');search.type='search';search.id='apple-music-query';search.placeholder=this.source==='catalog'?'Search Apple Music':'Search your Apple Music library';search.setAttribute('aria-label',search.placeholder);
   search.maxLength=512;search.value=this.query;search.oninput=()=>{this.query=search.value;};
   const submit=element('button','Search');submit.type='submit';submit.disabled=this.loading;
   form.onsubmit=event=>{event.preventDefault();this.search(false);};form.append(label,search,submit);panel.append(form);
   const list=element('div',undefined,'apple-music-results');list.setAttribute('role','list');
   for(const item of this.rows){
    const row=element('div',undefined,'apple-music-row');row.setAttribute('role','listitem');
    const imageURL=artwork(item);
    if(imageURL){const image=element('img');image.src=imageURL;image.alt='';image.loading='lazy';image.referrerPolicy='no-referrer';image.width=image.height=54;row.append(image);}
    const info=element('div',undefined,'grow');info.append(element('strong',item.attributes.name||'Song'),element('small',item.attributes.artistName||'Apple Music','secondary'));
    const play=this.button('Play',()=>this.playItem(item));play.setAttribute('aria-label','Play '+(item.attributes.name||'song'));play.disabled=this.busy||!this.ready||!item.attributes.playParams;
    row.append(info,play);list.append(row);
   }
   panel.append(list);
   if(this.loading)panel.append(element('p','Loading Apple Music…','loading'));
   else if(this.next)panel.append(this.button('Load more songs',()=>this.search(true)));
   else if(!this.rows.length)panel.append(element('p',this.source==='catalog'&&!this.query.trim()?'Search for a song or artist to start listening.':'No songs loaded. Search again or choose your library.','secondary'));
  }
  if(this.hasPlayback)panel.append(this.renderPlayer());
  panel.append(element('p','An eligible Apple Music subscription is needed for full songs. Apple may offer previews when full playback is unavailable.','secondary'),
   element('p','Disconnect stops playback and clears your Apple Music results from this Bluefin session.','secondary'));
  return panel;
 }
 renderPlayer(){
  const player=element('section',undefined,'apple-music-player'),item=this.music?.nowPlayingItem;
  player.append(element('h3',item?.attributes?.name||'Apple Music'),element('p',item?.attributes?.artistName||'','secondary'));
  const controls=element('div',undefined,'actions');
  for(const [label,action]of [['Previous','previous'],[this.music?.isPlaying?'Pause':'Play',this.music?.isPlaying?'pause':'play'],['Next','next']]){
   const button=this.button(label,()=>this.control(action));button.disabled=this.busy||(!this.ready&&action!=='pause');controls.append(button);
  }
  controls.append(this.button('Stop',()=>this.stop(),'plain'));player.append(controls);
  const seek=element('input');seek.id='apple-music-seek';seek.type='range';seek.min='0';seek.max=String(Math.max(1,this.music?.currentPlaybackDuration||1));seek.step='1';seek.value=String(this.music?.currentPlaybackTime||0);seek.setAttribute('aria-label','Apple Music playback position');
  seek.onchange=()=>this.invoke(()=>this.control('seek',Number(seek.value)));
  const clock=element('p',undefined,'secondary');clock.id='apple-music-time';player.append(seek,clock);queueMicrotask(()=>this.updateTime());return player;
 }
 renderMini(){
  if(!this.hasPlayback)return null;
  const mini=element('aside',undefined,'apple-music-mini');mini.setAttribute('aria-label','Apple Music Now Playing');
  mini.append(this.button(this.music?.nowPlayingItem?.attributes?.name||'Apple Music',()=>this.adapter.open(),'plain grow'),
   element('span','Apple Music','secondary'));
  const pause=this.button(this.music?.isPlaying?'Pause':'Play',()=>this.control(this.music?.isPlaying?'pause':'play'));pause.disabled=this.busy||(!this.ready&&!this.music?.isPlaying);
  mini.append(pause,this.button('Stop',()=>this.stop(),'plain'));return mini;
 }
 updateTime(){
  if(typeof document==='undefined')return;
  const seek=document.getElementById('apple-music-seek'),clock=document.getElementById('apple-music-time');
  const duration=Math.max(1,Number(this.music?.currentPlaybackDuration)||1),position=Math.max(0,Number(this.music?.currentPlaybackTime)||0);
  if(seek&&document.activeElement!==seek){seek.max=String(duration);seek.value=String(Math.min(duration,position));}
  if(clock)clock.textContent=time(position)+' / '+time(duration);
 }
}
const api={create:adapter=>new Controller(adapter),Controller,catalogReference,nextPage};
if(typeof module==='object'&&module.exports)module.exports=api;
else root.BluefinAppleMusic=Object.freeze(api);
})(typeof globalThis==='object'?globalThis:this);

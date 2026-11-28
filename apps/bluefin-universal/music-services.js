// Music account and playlist-transfer controls. Provider audio never crosses this boundary.
(function(root){
'use strict';
const API='https://api.spotify.com/v1',TOKEN='https://accounts.spotify.com/api/token';
const MAX_TRACKS=10000,MAX_BYTES=2*1024*1024;
const SERVICES=Object.freeze([
 {id:'appleMusic',name:'Apple Music',detail:'Your library and playlists',url:'https://music.apple.com/'},
 {id:'spotify',name:'Spotify',detail:'Connect to copy playlists and saved songs',url:'https://open.spotify.com/'},
 {id:'local',name:'Local music',detail:'Music files on this device'},
 {id:'youtube',name:'YouTube',detail:'Open YouTube. Playlist linking is not available here.',url:'https://www.youtube.com/'},
 {id:'youtubeMusic',name:'YouTube Music',detail:'Open YouTube Music. Library linking is not available here.',url:'https://music.youtube.com/'},
 {id:'tidal',name:'TIDAL',detail:'Open TIDAL. Library linking is not available here.',url:'https://tidal.com/'},
 {id:'amazonMusic',name:'Amazon Music',detail:'Open Amazon Music. Library linking is not available here.',url:'https://music.amazon.com/'},
 {id:'deezer',name:'Deezer',detail:'Open Deezer. Library linking is not available here.',url:'https://www.deezer.com/'},
 {id:'qobuz',name:'Qobuz',detail:'Open Qobuz. Library linking is not available here.',url:'https://www.qobuz.com/'}
]);
function abort(){return Object.assign(new Error('The music account changed.'),{name:'AbortError'});}
function problem(message,code){return Object.assign(new Error(message),{code});}
function clean(value,max=512){return typeof value==='string'?value.replace(/[\u0000-\u001f\u007f]/g,'').slice(0,max):'';}
function validId(value){return typeof value==='string'&&/^[a-zA-Z0-9._:-]{1,200}$/.test(value);}
function random(crypto=root.crypto){const bytes=new Uint8Array(32);crypto.getRandomValues(bytes);return Array.from(bytes,v=>v.toString(16).padStart(2,'0')).join('');}
async function challenge(verifier,crypto=root.crypto){const result=await crypto.subtle.digest('SHA-256',new TextEncoder().encode(verifier));let raw='';for(const byte of new Uint8Array(result))raw+=String.fromCharCode(byte);return root.btoa(raw).replace(/\+/g,'-').replace(/\//g,'_').replace(/=+$/,'');}
function configuration(value,origin){
 const item=value?.spotify||value;
 if(!item?.configured||typeof item.clientId!=='string'||!/^[a-fA-F0-9]{32}$/.test(item.clientId))return null;
 try{
  const url=new URL(item.redirectUri);
  if(url.protocol!=='https:'||url.origin!==origin||url.username||url.password||url.search||url.hash||!url.pathname.endsWith('/spotify-callback.html'))return null;
  return {clientId:item.clientId,redirectUri:url.href};
 }catch(_){return null;}
}
function spotifyPage(raw,initialPath){
 try{
  if(typeof raw!=='string'||raw.length>4096||raw.includes('#')||raw.includes('\\'))return null;
  const url=new URL(raw,API+'/');
  if(url.origin!=='https://api.spotify.com'||url.username||url.password||url.hash)return null;
  if(!/^\/v1\/(?:me\/(?:playlists|tracks)|playlists\/[a-zA-Z0-9]{1,100}\/items)$/.test(url.pathname))return null;
  if(initialPath&&url.pathname!==initialPath)return null;
  return url.href;
 }catch(_){return null;}
}
function applePage(raw,playlistId){
 try{
  if(typeof raw!=='string'||raw.length>4096||!raw.startsWith('/v1/me/library/playlists/')||raw.includes('\\'))return null;
  const url=new URL(raw,'https://api.music.apple.com');
  if(url.origin!=='https://api.music.apple.com'||url.hash||url.username||url.password||url.pathname!=='/v1/me/library/playlists/'+playlistId+'/tracks')return null;
  return url.pathname+url.search;
 }catch(_){return null;}
}
function spotifyTrack(row,index=0){
 const item=row?.item??row?.track??row;
 if(!item||item.type!=='track'||item.is_local||!validId(item.id))return {id:'unavailable:'+index,title:'Unavailable song',artists:[],playable:false};
 return {id:item.id,title:clean(item.name)||'Untitled song',artists:(Array.isArray(item.artists)?item.artists:[]).slice(0,12).map(a=>clean(a.name,200)).filter(Boolean),
  isrc:clean(item.external_ids?.isrc,32)||undefined,durationMs:Number.isSafeInteger(item.duration_ms)&&item.duration_ms>0?item.duration_ms:undefined,
  explicit:typeof item.explicit==='boolean'?item.explicit:undefined,playable:typeof item.is_playable==='boolean'?item.is_playable:undefined,url:'https://open.spotify.com/track/'+item.id};
}
function appleTrack(item){
 if(!item||item.type!=='songs'||!validId(item.id)||!item.attributes)return null;
 const a=item.attributes;
 return {id:item.id,title:clean(a.name)||'Untitled song',artists:[clean(a.artistName,200)].filter(Boolean),isrc:clean(a.isrc,32)||undefined,
  durationMs:Number.isSafeInteger(a.durationInMillis)&&a.durationInMillis>0?a.durationInMillis:undefined,
  explicit:a.contentRating==='explicit'?true:a.contentRating==='clean'?false:undefined,playable:!!a.playParams};
}
function playlist(item,accountId){
 if(!item||!validId(item.id))return null;
 const items=item.items||item.tracks;
 return {id:item.id,title:clean(item.name)||'Untitled playlist',owner:clean(item.owner?.id,200),snapshot:clean(item.snapshot_id,200),
  readable:item.owner?.id===accountId||item.collaborative===true||!!items,
  count:Number.isSafeInteger(items?.total)?items.total:null,url:'https://open.spotify.com/playlist/'+item.id};
}
function arrayEqual(a,b){return a.length===b.length&&a.every((id,index)=>id===b[index]);}
function element(tag,text,className){const node=document.createElement(tag);if(text!==undefined)node.textContent=String(text);if(className)node.className=className;return node;}
function link(label,url){const node=element('a',label);node.href=url;node.target='_blank';node.rel='noopener noreferrer';return node;}
function spotifyLogo(){
 const picture=element('picture',undefined,'music-provider-logo'),dark=element('source'),img=element('img');
 dark.media='(prefers-color-scheme: dark)';dark.srcset='./assets/providers/spotify-logo-white.png';
 img.src='./assets/providers/spotify-logo-black.png';img.alt='Spotify';img.width=104;img.height=31;
 picture.append(dark,img);return picture;
}
function validateRecord(record){
 return record&&validId(record.id)&&['spotify','file'].includes(record.source?.provider)&&validId(record.source?.accountId)&&validId(record.source?.playlistId)&&
  ['once','additions'].includes(record.mode)&&['prepared','creating','copying','finishing','current','partial','uncertain'].includes(record.status)&&
  Array.isArray(record.sourceIds)&&record.sourceIds.length<=MAX_TRACKS&&record.sourceIds.every(validId)&&
  Array.isArray(record.writtenIds)&&record.writtenIds.length<=MAX_TRACKS&&record.writtenIds.every(validId)&&
  Array.isArray(record.baseline)&&record.baseline.length<=MAX_TRACKS&&record.baseline.every(validId)&&
  (!record.destinationId||validId(record.destinationId))&&Number.isSafeInteger(record.targetCount)&&record.targetCount>=0&&record.targetCount<=MAX_TRACKS&&
  (!record.pending||record.pending.kind==='create'||(record.pending.kind==='append'&&['ids','sourceIds','before'].every(key=>Array.isArray(record.pending[key])&&record.pending[key].length<=MAX_TRACKS&&record.pending[key].every(validId))));
}
class Journal {
 constructor({storage,locks,key}){this.storage=storage;this.locks=locks;this.key='bluefin.music-services.v1:'+encodeURIComponent(key);this.lockName=this.key;}
 read(){
  const raw=this.storage.getItem(this.key);
  if(raw===null)return {version:1,revision:0,records:[]};
  if(raw.length>MAX_BYTES)throw problem('Saved playlist transfers need attention. Disconnect Spotify to clear them.','journal');
  let data;try{data=JSON.parse(raw);}catch(_){throw problem('Saved playlist transfers could not be read. Disconnect Spotify to clear them.','journal');}
  if(data?.version!==1||!Number.isSafeInteger(data.revision)||data.revision<0||!Array.isArray(data.records)||data.records.length>64||!data.records.every(validateRecord))throw problem('Saved playlist transfers could not be read. Disconnect Spotify to clear them.','journal');
  return data;
 }
 probe(){
  if(!this.locks?.request)throw problem('This browser cannot safely coordinate playlist changes. Use a current browser or the Bluefin app.','journal');
  const key=this.key+':probe',value='available';
  try{this.storage.setItem(key,value);if(this.storage.getItem(key)!==value)throw Error();this.storage.removeItem(key);this.read();}
  catch(error){if(error?.code==='journal')throw error;throw problem('Allow storage for this Bluefin site before copying playlists. No library changes were made.','journal');}
  return true;
 }
 save(record,revision){
  if(!validateRecord(record))throw problem('The playlist transfer could not be saved safely.','journal');
  const previous=this.read();
  if(previous.revision!==revision)throw problem('This playlist transfer changed in another window. Reopen Music services.','journal-conflict');
  const records=previous.records.filter(item=>item.id!==record.id);
  records.push(record);
  if(records.length>64)throw problem('There are too many retained transfers. Disconnect Spotify to clear them.','journal');
  const data={version:1,revision:revision+1,records},raw=JSON.stringify(data);
  if(raw.length>MAX_BYTES)throw problem('There is not enough room to save this playlist transfer.','journal');
  try{this.storage.setItem(this.key,raw);if(this.storage.getItem(this.key)!==raw)throw Error();}
  catch(_){throw problem('The playlist transfer could not be saved. Check site storage before continuing.','journal');}
  return data.revision;
 }
 clear(){this.storage.removeItem(this.key);if(this.storage.getItem(this.key)!==null)throw problem('Saved music data could not be cleared. Clear this site’s storage before connecting again.','journal');}
 exclusive(run){
  this.probe();
  return this.locks.request(this.lockName,{ifAvailable:true},lock=>{
   if(!lock)throw problem('A playlist transfer is already running in another Bluefin window.','journal-conflict');
   return run();
  });
 }
}
class Controller {
 constructor(options){
  this.options=options;this.generation=0;this.boundKey=undefined;this.controller=new AbortController();
  this.config=null;this.configLoaded=false;this.connected=false;this.account=null;this.tokens=null;this.refreshing=null;this.oauth=null;
  this.rows=[];this.next=null;this.selection=null;this.preview=null;this.records=[];this.problem='';this.notice='';this.busy=false;this.progress='';
  this.page='home';this.filter='';this.journal=null;this.journalError='';this.lastRead=0;this.retryAt=0;this.quotaExceeded=false;this.writing=false;this.destroyed=false;this.checkTimer=null;this.additionCounts=new Map();
  this.origin=options.origin||root.location?.origin||'';this.boundEpoch=undefined;
  this.fetch=options.fetch||root.fetch?.bind(root);
  this.crypto=options.crypto||root.crypto;
  this.onMessage=event=>this.receiveOAuth(event);
  this.onStorage=event=>{if(this.journal&&event.key===this.journal.key){this.generation++;this.controller.abort();this.controller=new AbortController();this.cancelOAuth();this.refreshing=null;this.writing=false;this.busy=false;this.preview=null;this.loadRecords();this.problem='Music services changed in another window. Review the current state before continuing.';this.notify();}};
  this.onForeground=()=>this.scheduleChecks(1000);
  root.addEventListener?.('message',this.onMessage);root.addEventListener?.('storage',this.onStorage);root.addEventListener?.('focus',this.onForeground);
 }
 context(){return this.options.context();}
 notify(){if(!this.destroyed)this.options.changed?.();}
 current(generation){return !this.destroyed&&generation===this.generation&&this.context().key===this.boundKey&&this.context().epoch===this.boundEpoch&&this.context().available;}
 assert(generation){if(!this.current(generation))throw abort();}
 clearMemory(){
  clearTimeout(this.checkTimer);this.checkTimer=null;this.additionCounts.clear();this.controller.abort();this.controller=new AbortController();this.cancelOAuth();this.tokens=null;this.refreshing=null;this.connected=false;this.account=null;
  this.rows=[];this.next=null;this.selection=null;this.preview=null;this.records=[];this.lastRead=0;this.retryAt=0;this.quotaExceeded=false;this.busy=false;this.writing=false;this.problem='';this.notice='';this.progress='';
 }
 bind(){
  const context=this.context();
  if(context.key===this.boundKey&&context.epoch===this.boundEpoch)return;
  const old=this.journal,changedAccount=context.key!==this.boundKey;
  this.generation++;this.clearMemory();this.boundKey=context.key;this.boundEpoch=context.epoch;this.config=null;this.configLoaded=false;this.page='home';this.journalError='';
  if(old&&changedAccount)try{old.clear();}catch(_){}
  this.journal=null;
  if(context.available){
   try{
    this.journal=this.options.journal?.(context)||new Journal({storage:this.options.storage||root.localStorage,locks:this.options.locks||root.navigator?.locks,
     key:(this.options.instanceKey||this.origin)+'\n'+String(context.key)});
    this.loadRecords();this.journal.probe();
   }catch(error){this.journalError=error?.code?error.message:'Allow storage for this Bluefin site before copying playlists.';}
  }
 }
 loadRecords(){try{this.records=this.journal?.read().records||[];}catch(error){this.records=[];this.journalError=error.message;}}
 async prepare(){
  this.bind();if(!this.context().available||this.configLoaded)return;
  const generation=this.generation;
  try{const raw=await this.options.spotifyConfig();this.assert(generation);this.config=configuration(raw,this.origin);this.configLoaded=true;}
  catch(error){if(error?.name==='AbortError')return;this.assert(generation);this.configLoaded=true;this.config=null;}
  this.notify();
 }
 async run(operation){
  this.bind();const generation=this.generation;
  if(!this.context().available)throw problem(this.context().reason||'Sign in to Bluefin to connect music services.','account');
  if(this.busy)throw problem('Wait for the current music action to finish.','busy');
  this.busy=true;this.problem='';this.notice='';this.notify();
  try{return await operation(generation);}
  catch(error){if(this.current(generation)&&error?.name!=='AbortError'){this.problem=error?.code?error.message:'The music service could not complete that action. Try again.';this.notify();}throw error;}
  finally{if(this.current(generation)){this.busy=false;this.progress='';this.notify();}}
 }
 invoke(operation){const generation=this.generation;Promise.resolve().then(()=>{this.assert(generation);return operation();}).catch(error=>{if(this.current(generation)&&error?.name!=='AbortError'&&!this.problem){this.problem=error?.code?error.message:'The music service could not complete that action. Try again.';this.notify();}});}
 async request(url,init,generation,timeout=20000){
  this.assert(generation);
  const controller=new AbortController(),parent=this.controller.signal;
  const cancel=()=>controller.abort();parent.addEventListener('abort',cancel,{once:true});
  const timer=setTimeout(cancel,timeout);
  try{
   const response=await this.fetch(url,{...init,signal:controller.signal,redirect:'error',credentials:'omit',referrerPolicy:'no-referrer'});
   this.assert(generation);return response;
  }catch(error){this.assert(generation);throw problem('The music service did not respond. Check your connection and try again.','network');}
  finally{clearTimeout(timer);parent.removeEventListener('abort',cancel);}
 }
 async tokenRequest(values,generation){
  const response=await this.request(TOKEN,{method:'POST',headers:{'Content-Type':'application/x-www-form-urlencoded'},body:new URLSearchParams(values)},generation);
  if(!response.ok)throw problem('Spotify access expired or was declined. Connect Spotify again.','authorization');
  const data=await response.json();this.assert(generation);
  if(typeof data.access_token!=='string'||data.access_token.length>8192||data.access_token.length<8||!Number.isFinite(data.expires_in)||data.expires_in<1)throw problem('Spotify returned an incomplete authorization. Connect again.','authorization');
  return {accessToken:data.access_token,refreshToken:typeof data.refresh_token==='string'&&data.refresh_token.length<=8192?data.refresh_token:undefined,expiresAt:Date.now()+data.expires_in*1000,scope:typeof data.scope==='string'?data.scope:''};
 }
 async refresh(generation){
  if(this.refreshing)return this.refreshing;
  if(!this.tokens?.refreshToken||!this.config)throw problem('Connect Spotify again to continue.','authorization');
  const refreshToken=this.tokens.refreshToken;
  const task=this.tokenRequest({grant_type:'refresh_token',refresh_token:refreshToken,client_id:this.config.clientId},generation).then(tokens=>{
   this.assert(generation);this.tokens={...tokens,refreshToken:tokens.refreshToken||refreshToken};return this.tokens;
  }).catch(error=>{if(this.current(generation)){this.tokens=null;this.connected=false;this.rows=[];this.preview=null;}throw error;});
  this.refreshing=task;
  try{return await task;}finally{if(this.refreshing===task)this.refreshing=null;}
 }
 async spotify(path,generation,retry=true){
  if(this.quotaExceeded)throw problem('Spotify’s connection quota has been reached. Try again later.','quota');
  if(this.retryAt>Date.now())throw problem('Spotify asked Bluefin to wait. Try again in a few minutes.','rate');
  if(!this.tokens)throw problem('Connect Spotify to continue.','authorization');
  if(this.tokens.expiresAt<Date.now()+30000)await this.refresh(generation);
  this.assert(generation);
  const url=path.startsWith('https://')?path:API+path;
  if(url!=='https://api.spotify.com/v1/me'&&!spotifyPage(url))throw problem('Spotify returned an unexpected page address.','response');
  const response=await this.request(url,{headers:{Authorization:'Bearer '+this.tokens.accessToken}},generation);
  if(response.status===401&&retry){await this.refresh(generation);return this.spotify(path,generation,false);}
  if(response.status===401){this.tokens=null;this.connected=false;throw problem('Spotify access expired. Connect again.','authorization');}
  if(response.status===403)throw problem('Spotify has not granted access to this account or playlist. The server owner may need to allow your Spotify account.','forbidden');
  if(response.status===429){
   let data;try{data=await response.json();}catch(_){}
   this.assert(generation);this.quotaExceeded=data?.error?.reason==='QUOTA_EXCEEDED';
   const delay=Number(response.headers.get('Retry-After'));
   this.retryAt=Date.now()+Math.max(1,Math.min(Number.isFinite(delay)&&delay>0?delay:60,86400))*1000;
   throw problem(this.quotaExceeded?'Spotify’s connection quota has been reached. Try again later.':'Spotify asked Bluefin to wait. Try again in a few minutes.',this.quotaExceeded?'quota':'rate');
  }
  if(!response.ok)throw problem('Spotify could not load this library. Try again.','provider');
  const data=await response.json();this.assert(generation);return data;
 }
 cancelOAuth(){
  const pending=this.oauth;if(!pending)return;this.oauth=null;clearTimeout(pending.timer);clearInterval(pending.poll);
  try{pending.popup?.close();}catch(_){}
  pending.reject?.(abort());
 }
 async connectSpotify(){
  this.bind();
  if(!this.config)throw problem('Spotify is not set up for this Bluefin server yet.','configuration');
  if(this.busy)throw problem('Wait for the current music action to finish.','busy');
  const popup=(this.options.openPopup||((...args)=>root.open(...args)))('','bluefin-spotify-connect','popup=yes,width=520,height=720');
  if(!popup)throw problem('Allow this Spotify sign-in window, then choose Connect again.','popup');
  return this.run(async generation=>{
   const verifier=random(this.crypto),state='bluefin-browser-'+random(this.crypto);
   const hash=await challenge(verifier,this.crypto);this.assert(generation);
   const url=new URL('https://accounts.spotify.com/authorize');
   for(const [key,value]of Object.entries({client_id:this.config.clientId,response_type:'code',redirect_uri:this.config.redirectUri,scope:'playlist-read-private playlist-read-collaborative user-library-read',code_challenge_method:'S256',code_challenge:hash,state}))url.searchParams.set(key,value);
   return new Promise((resolve,reject)=>{
    const pending={popup,verifier,state,generation,resolve,reject,used:false};
    pending.timer=setTimeout(()=>{if(this.oauth!==pending)return;this.oauth=null;clearInterval(pending.poll);try{popup.close();}catch(_){}reject(problem('Spotify sign-in timed out. Connect again.','authorization'));},300000);
    pending.poll=setInterval(()=>{if(this.oauth===pending&&popup.closed){this.oauth=null;clearTimeout(pending.timer);clearInterval(pending.poll);reject(problem('Spotify sign-in was closed. Connect again when ready.','authorization'));}},500);
    this.oauth=pending;
    try{popup.location.replace(url.href);}catch(error){this.cancelOAuth();}
   });
  }).catch(error=>{try{popup.close();}catch(_){}throw error;});
 }
 receiveOAuth(event){
  const pending=this.oauth,data=event?.data;
  if(!pending||pending.used||event.origin!==this.origin||event.source!==pending.popup||data?.type!=='bluefin-spotify-callback'||data.state!==pending.state)return;
  if(!this.current(pending.generation)){this.cancelOAuth();return;}
  pending.used=true;this.oauth=null;clearTimeout(pending.timer);clearInterval(pending.poll);
  try{pending.popup.postMessage({type:'bluefin-spotify-accepted',state:pending.state},this.origin);pending.popup.close();}catch(_){}
  if(data.error){pending.reject(problem('Spotify permission was not granted. You can connect again at any time.','authorization'));return;}
  if(typeof data.code!=='string'||data.code.length>4096||!data.code){pending.reject(problem('Spotify did not return a valid sign-in. Connect again.','authorization'));return;}
  this.finishOAuth(data.code,pending).then(pending.resolve,pending.reject);
 }
 async finishOAuth(code,pending){
  const generation=pending.generation;this.assert(generation);
  const tokens=await this.tokenRequest({grant_type:'authorization_code',code,redirect_uri:this.config.redirectUri,client_id:this.config.clientId,code_verifier:pending.verifier},generation);
  this.assert(generation);
  if(tokens.scope&&!tokens.scope.split(' ').includes('playlist-read-private'))throw problem('Spotify playlist permission was not granted. Connect again.','authorization');
  this.tokens=tokens;
  try{
   const profile=await this.spotify('/me',generation);
   if(!validId(profile.id))throw problem('Spotify could not verify this account. Connect again.','response');
   this.assert(generation);this.account={id:profile.id,name:clean(profile.display_name)||'Spotify account'};this.connected=true;this.page='spotify';this.lastRead=Date.now();
   await this.loadPlaylistsPage(false,generation);this.scheduleChecks(1000);
  }catch(error){if(this.current(generation)&&!this.connected){this.tokens=null;this.account=null;this.rows=[];}throw error;}
 }
 async loadPlaylistsPage(append,generation){
  const url=append?this.next:'/me/playlists?limit=50';
  if(!url)return;
  const data=await this.spotify(url,generation);
  if(!Array.isArray(data.items))throw problem('Spotify returned an incomplete playlist list. Try again.','response');
  const rows=data.items.map(value=>playlist(value,this.account.id)).filter(Boolean),known=new Set((append?this.rows:[]).map(row=>row.id));
  this.rows=(append?this.rows:[]).concat(rows.filter(row=>{if(known.has(row.id))return false;known.add(row.id);return true;}));
  if(this.rows.length>MAX_TRACKS)throw problem('This library is too large to load in one session.','limit');
  this.next=data.next?spotifyPage(data.next,'/v1/me/playlists'):null;
  if(data.next&&!this.next)throw problem('Spotify returned an unexpected library page.','response');
  this.lastRead=Date.now();this.notify();
 }
 loadPlaylists(append=false){return this.run(generation=>this.loadPlaylistsPage(append,generation));}
 async sourceTracks(source,generation,quiet=false){
  let path=source.id==='saved'?'/me/tracks?limit=50':'/playlists/'+encodeURIComponent(source.id)+'/items?limit=50';
  const expected=new URL(API+path).pathname,seen=new Set(),rows=[];
  while(path){
   const url=path.startsWith('https://')?path:API+path;
   if(seen.has(url))throw problem('Spotify returned a repeating playlist page. No songs were copied.','response');
   seen.add(url);const data=await this.spotify(path,generation);
   if(!Array.isArray(data.items))throw problem('Spotify returned an incomplete playlist. No songs were copied.','response');
   for(const row of data.items)rows.push(spotifyTrack(row,rows.length));
   if(rows.length>MAX_TRACKS)throw problem('Choose a playlist with no more than 10,000 songs.','limit');
   path=data.next?spotifyPage(data.next,expected):null;
   if(data.next&&!path)throw problem('Spotify returned an unexpected playlist page. No songs were copied.','response');
   if(!quiet){this.progress='Reading '+rows.length+' songs';this.notify();}
  }
  return rows;
 }
 apple(generation){
  this.assert(generation);
  const apple=this.options.apple?.();
  if(!apple?.connected||!apple.ready||!apple.music?.isAuthorized)throw problem('Connect Apple Music before copying this playlist.','apple-authorization');
  return apple.music;
 }
 async appleRequest(path,parameters,generation,requestOptions){
  const music=this.apple(generation);
  let timer;
  const timeout=new Promise((_,reject)=>{timer=setTimeout(()=>reject(problem('Apple Music did not confirm that request. Check the transfer status before continuing.','apple-timeout')),30000);});
  let response;try{response=await Promise.race([music.api.music(path,parameters||{},requestOptions),timeout]);}finally{clearTimeout(timer);}
  this.assert(generation);
  if(this.apple(generation)!==music)throw abort();
  return response?.data;
 }
 async candidates(source,generation){
  if(!source.playable)return [];
  let rows=[];
  if(source.isrc){
   const response=await this.appleRequest('/v1/catalog/{{storefrontId}}/songs',{'filter[isrc]':source.isrc},generation);
   rows=Array.isArray(response?.data)?response.data:[];
  }
  if(!rows.length){
   const response=await this.appleRequest('/v1/catalog/{{storefrontId}}/search',{term:(source.title+' '+source.artists.join(' ')).slice(0,512),types:'songs',limit:5},generation);
   rows=response?.results?.songs?.data||[];
  }
  const seen=new Set();
  return rows.slice(0,25).map(appleTrack).filter(item=>item&&!seen.has(item.id)&&seen.add(item.id));
 }
 async buildPreview(source,generation,record=null){
  if(typeof this.options.match!=='function')throw problem('Playlist matching is not available on this server yet.','matching');
  this.apple(generation);
  const all=source.provider==='file'?source.tracks:await this.sourceTracks(source,generation);
  let indices=all.map((_,i)=>i);
  if(record){
   if(record.source.accountId!==this.account.id||!['current','partial'].includes(record.status)||record.pending)throw problem('Review the previous transfer before checking additions.','journal');
   if(typeof this.options.additions!=='function')throw problem('Checking playlist additions is not available yet.','matching');
   const result=await this.options.additions({previous:record.baseline,current:all.map(item=>item.id)});
   this.assert(generation);
   if(!Array.isArray(result?.indices)||result.indices.some(index=>!Number.isInteger(index)||index<0||index>=all.length)||new Set(result.indices).size!==result.indices.length)throw problem('Playlist changes could not be compared safely.','matching');
   indices=result.indices;
  }
  if(!indices.length){this.preview=null;this.notice=record?'No new songs found. Source removals and reordering are not copied.':'This playlist contains no songs.';return;}
  const result=[],cache=new Map();
  for(const index of indices){
   const track=all[index];let matched=cache.get(track.id);
   if(!matched&&(!track.playable||!track.artists?.length)){
    matched={candidates:[],decision:{kind:'unavailable',selectedId:null,candidateIds:[],reason:'The source did not provide a song that can be copied.'}};cache.set(track.id,matched);
   }
   if(!matched){
    const candidates=await this.candidates(track,generation);
    const {url:attributionURL,...matchingTrack}=track;
    const decision=await this.options.match({source:matchingTrack,candidates});this.assert(generation);
    if(!decision||!['matched','review','unavailable'].includes(decision.kind)||!Array.isArray(decision.candidateIds)||decision.candidateIds.some(id=>!candidates.some(item=>item.id===id)))throw problem('A song match could not be verified safely.','matching');
    if(decision.kind==='matched'&&!candidates.some(item=>item.id===decision.selectedId&&item.playable))throw problem('A song match could not be verified safely.','matching');
    matched={candidates,decision};cache.set(track.id,matched);
   }
   result.push({source:track,candidates:matched.candidates,kind:matched.decision.kind,selectedId:matched.decision.kind==='matched'?matched.decision.selectedId:null});
   this.progress='Matching '+result.length+' of '+indices.length+' songs';if(result.length%5===0)this.notify();
  }
  this.assert(generation);
  this.selection=source;this.preview={source,rows:result,recordId:record?.id||null,mode:record?'additions':'once',visible:50,appleGeneration:this.options.apple?.()?.generation};
  this.page='review';this.notify();
 }
 async importFile(file){
  return this.run(async generation=>{
   if(!file||file.size>1024*1024)throw problem('Choose a CSV or JSON playlist file smaller than 1 MB.','import');
   const format=/\.csv$/i.test(file.name)?'csv':/\.json$/i.test(file.name)?'json':null;
   if(!format||typeof this.options.importPlaylist!=='function')throw problem('Choose a supported CSV or JSON playlist file.','import');
   const text=await file.text();this.assert(generation);
   if(new TextEncoder().encode(text).length>1024*1024)throw problem('Choose a playlist file smaller than 1 MB.','import');
   const result=await this.options.importPlaylist({format,text});this.assert(generation);
   if(!Array.isArray(result?.tracks)||result.tracks.length>5000)throw problem('The playlist file could not be read.','import');
   const tracks=result.tracks.map((track,index)=>({...track,id:validId(track.id)?track.id:'file:'+index,playable:track.playable!==false}));
   await this.buildPreview({provider:'file',id:random(this.crypto),title:clean(result.name,256)||clean(file.name,256)||'Imported playlist',tracks},generation);
  });
 }
 previewPlaylist(source){return this.run(generation=>this.buildPreview(source,generation));}
 checkAdditions(record){return this.run(generation=>this.buildPreview({id:record.source.playlistId,title:record.source.name,readable:true},generation,record));}
 choice(index,id){
  const row=this.preview?.rows[index];
  if(!row)return;
  if(id!==''&&!row.candidates.some(item=>item.id===id&&item.playable))return;
  row.selectedId=id||null;
  if(typeof document!=='undefined'){
   const summary=document.getElementById('music-review-summary'),copy=document.getElementById('music-review-copy');
   const matched=this.preview.rows.filter(item=>item.selectedId).length,review=this.preview.rows.filter(item=>!item.selectedId&&item.candidates.length).length,missing=this.preview.rows.filter(item=>!item.candidates.length).length;
   if(summary)summary.textContent=matched+' selected · '+review+' need review · '+missing+' unavailable';
   if(copy)copy.disabled=this.busy||!matched||!!this.journalError;
  }
 }
 async appleWrite(path,body,generation){
  // A provider mutation is fenced in the journal before this function is called.
  return this.appleRequest(path,{},generation,{fetchOptions:{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)}});
 }
 async copyReviewed(){
  return this.run(async generation=>{
   if(!this.preview||(this.preview.source.provider!=='file'&&(!this.connected||!this.account)))throw problem('Review a playlist before copying.','review');
   this.apple(generation);
   if(this.preview.appleGeneration!==this.options.apple?.()?.generation)throw problem('The Apple Music connection changed. Review the playlist again.','apple-authorization');
   if(!this.journal)throw problem(this.journalError||'Allow site storage before copying playlists.','journal');
   const preview=this.preview,selected=preview.rows.filter(row=>row.selectedId);
   if(!selected.length)throw problem('Select at least one matching song to copy.','review');
   for(const row of selected)if(!row.candidates.some(item=>item.id===row.selectedId&&item.playable))throw problem('Review the selected song matches again.','review');
   const destinationIds=selected.map(row=>row.selectedId),sourceIds=selected.map(row=>row.source.id),accountId=preview.source.provider==='file'?'device':this.account.id;
   return this.journal.exclusive(async()=>{
    this.assert(generation);
    let snapshot=this.journal.read(),revision=snapshot.revision;
    let record=preview.recordId?snapshot.records.find(item=>item.id===preview.recordId):null;
    if(preview.recordId&&(!record||record.source.accountId!==accountId||!['current','partial'].includes(record.status)||record.pending))throw problem('The existing playlist transfer needs review before more songs can be added.','journal');
    if(!record){
     if(snapshot.records.some(item=>item.source.accountId===accountId&&item.source.playlistId===preview.source.id&&item.status!=='current'))throw problem('An earlier copy of this playlist still needs review. Check its status before creating another.','journal');
     record={id:random(this.crypto),source:{provider:preview.source.provider==='file'?'file':'spotify',accountId,playlistId:preview.source.id,name:preview.source.title},destinationId:null,
      mode:preview.mode,status:'prepared',sourceIds:[],writtenIds:[],baseline:[],targetCount:destinationIds.length,pending:null,updatedAt:Date.now()};
    }
    else{record=JSON.parse(JSON.stringify(record));record.targetCount=record.writtenIds.length+destinationIds.length;}
    const save=()=>{this.assert(generation);record.updatedAt=Date.now();revision=this.journal.save(record,revision);this.loadRecords();this.notify();};
    if(preview.recordId){
     const actual=await this.destinationTracks(record.destinationId,generation);
     if(!actual||!arrayEqual(actual,record.writtenIds))throw problem('The Apple Music playlist changed. Check it before adding more songs. No changes were made.','destination-changed');
    }
    this.writing=true;
    try{
     if(!record.destinationId){
      record.status='creating';record.pending={kind:'create',at:Date.now()};save();
      let result;try{result=await this.appleWrite('/v1/me/library/playlists',{attributes:{name:clean(preview.source.title,256)||'Spotify playlist',description:preview.source.provider==='file'?'Imported with Bluefin.':'Copied from Spotify with Bluefin.'}},generation);}
      catch(error){record.status='uncertain';try{save();}catch(_){}throw problem('Apple Music may have created the playlist. Check your Apple Music library before starting another copy. Bluefin will not repeat this request.','uncertain');}
      const id=result?.data?.[0]?.id;
      if(!validId(id)){record.status='uncertain';save();throw problem('Apple Music may have created the playlist, but did not return its identity. Check your library.','uncertain');}
      record.destinationId=id;record.status='copying';record.pending=null;save();
     }
     for(let offset=0;offset<destinationIds.length;offset+=100){
      this.assert(generation);this.apple(generation);
      const batch=destinationIds.slice(offset,offset+100),batchSources=sourceIds.slice(offset,offset+100);
      record.pending={kind:'append',ids:batch,sourceIds:batchSources,before:record.writtenIds.slice(),at:Date.now()};record.status='copying';save();
      try{await this.appleWrite('/v1/me/library/playlists/'+record.destinationId+'/tracks',{data:batch.map(id=>({id,type:'songs'}))},generation);}
      catch(error){record.status='uncertain';try{save();}catch(_){}throw problem('Apple Music may have received those songs. Check the transfer status before continuing. Bluefin will not add the same batch again.','uncertain');}
      record.writtenIds.push(...batch);record.sourceIds.push(...batchSources);record.baseline.push(...batchSources);record.pending=null;save();
      this.progress='Sent '+Math.min(offset+100,destinationIds.length)+' of '+destinationIds.length+' songs';this.notify();
     }
     record.status='finishing';record.pending=null;save();this.scheduleChecks(180000);
     this.preview=null;this.page='home';
     await this.verifyRecord(record,generation,save);this.scheduleChecks(180000);
     this.notice=record.status==='current'?'Playlist copied to Apple Music.': 'Apple Music accepted your songs. Check the transfer status when the library has finished updating.';
    }finally{if(this.current(generation))this.writing=false;}
   });
  });
 }
 async destinationTracks(id,generation){
  let path='/v1/me/library/playlists/'+id+'/tracks',query={limit:100,include:'catalog'},seen=new Set(),ids=[];
  while(path){
   if(seen.has(path))throw problem('Apple Music returned a repeating playlist page.','response');
   seen.add(path);
   const response=await this.appleRequest(path,query,generation);query={};
   if(!Array.isArray(response?.data))throw problem('Apple Music has not returned the playlist contents yet.','response');
   for(const item of response.data){
    const id=item?.type==='songs'?item.id:item?.attributes?.playParams?.catalogId||item?.relationships?.catalog?.data?.[0]?.id;
    if(!validId(id))return null;
    ids.push(id);
   }
   if(ids.length>MAX_TRACKS)throw problem('This Apple Music playlist is too large to verify in one session.','limit');
   path=response.next?applePage(response.next,id):null;
   if(response.next&&!path)throw problem('Apple Music returned an unexpected playlist page.','response');
  }
  return ids;
 }
 async verifyRecord(record,generation,save){
  if(!record.destinationId)return;
  const actual=await this.destinationTracks(record.destinationId,generation);
  if(!actual)return;
  if(record.pending?.kind==='append'){
   const expected=record.pending.before.concat(record.pending.ids);
   if(arrayEqual(actual,expected)){
    record.writtenIds=expected;record.sourceIds.push(...record.pending.sourceIds);record.baseline.push(...record.pending.sourceIds);record.pending=null;record.status='finishing';save();
   }
  }
  if(!record.pending&&arrayEqual(actual,record.writtenIds)){record.status=record.writtenIds.length>=record.targetCount?'current':'partial';save();}
 }
 verify(id){
  return this.run(generation=>this.journal.exclusive(async()=>{
   this.assert(generation);const snapshot=this.journal.read();let revision=snapshot.revision,record=snapshot.records.find(item=>item.id===id);
   if(!record||(record.source.provider==='spotify'&&record.source.accountId!==this.account?.id))throw problem('Connect the Spotify account that owns this transfer.','account');
   if(!record.destinationId)throw problem('The playlist creation result is uncertain. Check Apple Music. Bluefin will not create it again automatically.','uncertain');
   record=JSON.parse(JSON.stringify(record));
   await this.verifyRecord(record,generation,()=>{this.assert(generation);revision=this.journal.save(record,revision);this.loadRecords();});
   this.notice=record.status==='current'?'The copied songs are present in Apple Music.':record.status==='partial'?'The songs already sent are present. Review the remaining songs before continuing.':'Apple Music has not confirmed the expected contents. No songs were added again.';
  }));
 }
 scheduleChecks(delay=180000){
  clearTimeout(this.checkTimer);
  if(this.destroyed||!this.connected||!this.records.some(record=>record.mode==='additions'&&record.status==='current'))return;
  this.checkTimer=setTimeout(()=>this.foregroundCheck().catch(()=>{}).finally(()=>this.scheduleChecks()),delay);
 }
 async foregroundCheck(){
  if(this.busy||this.destroyed||!this.connected||root.document?.visibilityState==='hidden'||this.quotaExceeded||this.retryAt>Date.now())return;
  const generation=this.generation,eligible=this.records.filter(record=>record.mode==='additions'&&record.status==='current'&&record.source.accountId===this.account?.id);
  if(!eligible.length||typeof this.options.additions!=='function')return;
  const record=eligible[this.checkCursor=(this.checkCursor||0)%eligible.length];this.checkCursor++;
  try{
   const tracks=await this.sourceTracks({id:record.source.playlistId},generation,true);this.assert(generation);
   const result=await this.options.additions({previous:record.baseline,current:tracks.map(track=>track.id)});this.assert(generation);
   if(!Array.isArray(result?.indices)||result.indices.some(index=>!Number.isInteger(index)||index<0||index>=tracks.length))return;
   this.additionCounts.set(record.id,result.indices.length);this.notify();
  }catch(error){if(this.current(generation)&&error?.code){this.problem=error.message;this.notify();}}
 }
 disconnect(){
  this.generation++;this.clearMemory();this.page='home';
  try{this.journal?.clear();this.journalError='';this.notice='Spotify disconnected. Saved Spotify data and transfer records were cleared. Your Apple Music playlists remain in your library.';}
  catch(error){this.journalError=error.message;this.problem=error.message;}
  this.notify();
 }
 destroy(){this.destroyed=true;this.generation++;this.clearMemory();root.removeEventListener?.('message',this.onMessage);root.removeEventListener?.('storage',this.onStorage);root.removeEventListener?.('focus',this.onForeground);}
 button(text,operation,className=''){
  const button=element('button',text,className);button.type='button';button.dataset.focusKey='music-services:'+this.page+':'+text;button.disabled=this.busy;button.onclick=()=>this.invoke(operation);return button;
 }
 renderService(service){
  const row=element('div',undefined,'music-service-row'),copy=element('div',undefined,'grow');
  copy.append(element('strong',service.name),element('small',service.detail,'secondary'));row.append(copy);
  if(service.id==='appleMusic')row.append(this.button(this.options.apple?.()?.connected?'Open':'Connect',()=>this.options.openApple?.()));
  else if(service.id==='spotify'){
   if(this.connected)row.append(this.button('Playlists',()=>{this.page='spotify';this.notify();}));
   else if(this.config)row.append(this.button('Connect',()=>this.connectSpotify(),'primary'));
   else row.append(element('span',this.configLoaded?'Not set up':'Checking availability','secondary'));
  }else if(service.id==='local')row.append(this.button('Open',()=>this.options.openLocal?.()));
  else row.append(link('Open',service.url));
  return row;
 }
 renderHome(panel){
  const apple=this.options.apple?.();
  panel.append(element('p','Keep your music accounts together. Copy playlists between supported services and review every song before it is added.','secondary'));
  const list=element('div',undefined,'music-services-list');
  if(apple?.connected)list.append(this.renderService(SERVICES[0]));
  if(this.connected){
   const spotify={...SERVICES[1],detail:this.account.name+' · '+(this.lastRead?'Library checked '+new Date(this.lastRead).toLocaleTimeString([], {hour:'numeric',minute:'2-digit'}):'Connected')};
   list.append(this.renderService(spotify));
  }
  if(!apple?.connected&&!this.connected)panel.append(element('p','Add a service to see your library and move your playlists.','music-services-empty'));
  panel.append(list,this.button('Add music service',()=>{this.page='add';this.filter='';this.notify();},'primary'));
  if(this.options.importPlaylist){
   const label=element('label','Import playlist file','music-file-import'),file=element('input');file.type='file';file.accept='.csv,.json,text/csv,application/json';file.setAttribute('aria-label','Import CSV or JSON playlist');file.disabled=this.busy;file.onchange=()=>{const chosen=file.files?.[0];file.value='';if(chosen)this.invoke(()=>this.importFile(chosen));};label.append(file);panel.append(label,element('p','Import a CSV with title and artist columns, or a JSON playlist. Files stay in this session; selected matches are copied to Apple Music.','secondary'));
  }
  if(this.records.length){
   const section=element('section',undefined,'music-transfer-list');section.append(element('h3','Playlist transfers'));
   for(const record of this.records){
    const row=element('div',undefined,'music-service-row'),copy=element('div',undefined,'grow');
    const status=record.status==='current'?'Copied':record.status==='finishing'?'Waiting for Apple Music':record.status==='uncertain'||record.pending?'Needs review':'Partly copied';
    copy.append(element('strong',record.source.name),element('small',(record.source.provider==='file'?'Playlist file':'Spotify')+' → Apple Music · '+status,'secondary'));
    if(record.mode==='additions')copy.append(element('small','Checks for additions while Bluefin is open. Review before copying; removals and order are unchanged.','secondary'));
    row.append(copy);
    const count=this.additionCounts.get(record.id);
    if(Number.isInteger(count)&&count>0)copy.append(element('small',count+' new songs to review','secondary'));
    const action=record.source.provider==='spotify'&&((record.status==='current'&&record.mode==='additions')||record.status==='partial')?this.button(record.status==='partial'?'Review remaining':count?'Review additions':'Check additions',()=>this.checkAdditions(record)):this.button('Check status',()=>this.verify(record.id));
    action.disabled=this.busy||(record.source.provider==='spotify'&&!this.connected);row.append(action);section.append(row);
   }
   panel.append(section);
  }
 }
 renderPicker(panel){
  panel.append(this.button('Back',()=>{this.page='home';this.notify();},'plain'),element('h3','Add music service'));
  const search=element('input');search.id='music-services-filter';search.type='search';search.placeholder='Find a music service';search.setAttribute('aria-label','Find a music service');search.value=this.filter;
  const list=element('div',undefined,'music-services-list');
  const update=()=>{list.replaceChildren();for(const service of SERVICES.filter(item=>item.name.toLowerCase().includes(this.filter.toLowerCase())))list.append(this.renderService(service));};
  search.oninput=()=>{this.filter=search.value;update();};panel.append(search,list);update();
  if(this.configLoaded&&!this.config){
   const note=element('p',this.context().isOwner?'Spotify needs to be configured for this Bluefin server.':'Spotify is not set up for this Bluefin server yet. Ask the server owner.','secondary');panel.append(note);
   if(this.context().isOwner){
    const details=element('details'),summary=element('summary','Spotify setup');details.append(summary,element('p','Register a Spotify developer application, allow the intended accounts, and configure its public client ID and this server’s exact HTTPS callback. Development access is limited by Spotify. No client secret belongs in this browser.','secondary'));
    if(this.options.setupSpotify)details.append(this.button('Open server setup',()=>this.options.setupSpotify()));panel.append(details);
   }
  }
 }
 renderSpotify(panel){
  panel.append(this.button('Back',()=>{this.page='home';this.notify();},'plain'),element('h3','Your Spotify playlists'),spotifyLogo(),element('p',this.account?.name||'','secondary'));
  const actions=element('div',undefined,'music-services-actions');
  actions.append(this.button('Refresh',()=>this.loadPlaylists()),this.button('Disconnect Spotify',()=>this.disconnect(),'plain'));panel.append(actions);
  panel.append(element('p','Choose your own or a collaborative playlist to copy into Apple Music. Spotify audio stays in Spotify.','secondary'));
  if(!this.options.apple?.()?.connected)panel.append(this.button('Connect Apple Music',()=>this.options.openApple?.(),'primary'));
  const list=element('div',undefined,'music-services-list');
  const saved=element('div',undefined,'music-service-row');saved.append(element('strong','Liked songs','grow'),this.button('Review songs',()=>this.previewPlaylist({id:'saved',title:'Liked songs',readable:true})));list.append(saved);
  for(const item of this.rows){
   const row=element('div',undefined,'music-service-row'),copy=element('div',undefined,'grow');
   copy.append(element('strong',item.title),element('small',item.readable?(item.count===null?'Spotify playlist':item.count+' songs'):'Spotify has not granted access to this playlist','secondary'),link('View on Spotify',item.url));
   const choose=this.button('Review',()=>this.previewPlaylist(item));choose.dataset.focusKey='music-playlist:'+item.id;choose.disabled=this.busy||!item.readable;row.append(copy,choose);list.append(row);
  }
  panel.append(list);
  if(this.next)panel.append(this.button('Load more playlists',()=>this.loadPlaylists(true)));
  panel.append(link('Spotify account permissions','https://www.spotify.com/account/apps/'));
 }
 renderReview(panel){
  const preview=this.preview;
  if(!preview)return;
  panel.append(this.button('Back to playlists',()=>{this.preview=null;this.page=this.connected?'spotify':'home';this.notify();},'plain'),element('h3',preview.source.title));
  const matched=preview.rows.filter(row=>row.selectedId).length,review=preview.rows.filter(row=>!row.selectedId&&row.candidates.length).length,missing=preview.rows.filter(row=>!row.candidates.length).length;
  if(preview.source.provider!=='file')panel.append(spotifyLogo());
  const summary=element('p',matched+' selected · '+review+' need review · '+missing+' unavailable','secondary');summary.id='music-review-summary';panel.append(summary,element('p','Copy to Apple Music. Songs without a selected match will be skipped.','secondary'));
  const list=element('div',undefined,'music-review-list');
  preview.rows.slice(0,preview.visible).forEach((row,index)=>{
   const item=element('div',undefined,'music-review-row'),copy=element('div');
   copy.append(element('strong',row.source.title),element('small',row.source.artists.join(', '),'secondary'));
   if(row.source.url)copy.append(link('View on Spotify',row.source.url));
   const select=element('select');select.id='music-services-match-'+index;select.setAttribute('aria-label','Apple Music match for '+row.source.title);
   const skip=element('option',row.candidates.length?'Skip this song':'No available match');skip.value='';select.append(skip);
   for(const candidate of row.candidates){
    const option=element('option',candidate.title+' · '+candidate.artists.join(', ')+(candidate.explicit===true?' · Explicit':''));
    option.value=candidate.id;option.disabled=!candidate.playable;option.selected=candidate.id===row.selectedId;select.append(option);
   }
   select.value=row.selectedId||'';select.disabled=this.busy;select.onchange=()=>this.choice(index,select.value);
   item.append(copy,select);list.append(item);
  });
  panel.append(list);
  if(preview.visible<preview.rows.length)panel.append(this.button('Show more songs',()=>{preview.visible+=50;this.notify();}));
  if(!preview.recordId&&preview.source.provider!=='file'){
   const label=element('label',undefined,'check'),check=element('input');check.type='checkbox';check.checked=preview.mode==='additions';check.onchange=()=>{preview.mode=check.checked?'additions':'once';};
   label.append(check,element('span','Check for new songs automatically while Bluefin is open. Review additions before copying.'));panel.append(label);
  }
  panel.append(element('p','Playlist removals and reordering are not copied. Existing Apple Music playlists are left as they are.','secondary'));
  if(this.journalError)panel.append(element('p',this.journalError,'notice'));
  const copy=this.button(preview.recordId?'Copy selected additions':'Create Apple Music playlist',()=>this.copyReviewed(),'primary');copy.id='music-review-copy';copy.disabled=this.busy||!matched||!!this.journalError;panel.append(copy);
 }
 renderPanel(){
  this.bind();
  const panel=element('section',undefined,'music-services-panel');panel.setAttribute('aria-label','Music services');
  if(!this.context().available){panel.append(element('p',this.context().reason||'Sign in to Bluefin to connect music services.'));return panel;}
  if(this.page==='add')this.renderPicker(panel);else if(this.page==='spotify'&&this.connected)this.renderSpotify(panel);else if(this.page==='review'&&this.preview)this.renderReview(panel);else this.renderHome(panel);
  const status=element('p',this.progress||this.problem||this.notice,'music-services-status'+(this.problem?' error':' secondary'));status.setAttribute('role','status');status.setAttribute('aria-live','polite');panel.append(status);
  if(this.busy){const cancel=this.button('Cancel',()=>{});cancel.disabled=false;cancel.onclick=()=>{if(this.writing){this.notice='The current library request must finish before it can be safely stopped.';this.notify();return;}this.generation++;this.controller.abort();this.controller=new AbortController();this.cancelOAuth();this.busy=false;this.progress='';this.notify();};panel.append(cancel);}
  return panel;
 }
}
const api={Controller,Journal,configuration,spotifyPage,applePage,spotifyTrack,appleTrack,playlist,SERVICES,create:options=>new Controller(options)};
if(typeof module==='object'&&module.exports)module.exports=api;else root.BluefinMusicServices=Object.freeze(api);
})(typeof globalThis==='object'?globalThis:this);

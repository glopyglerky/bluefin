// TV remote controls for the unchanged standalone Rust device-link/2 owner.
// No account QR, provider URL, or transitive peer permission is accepted.
(()=>{'use strict';
const peerId=/^[0-9a-f]{64}$/;
function validate(value){
 if(!value||value.schema!==1||!Array.isArray(value.peers)||value.peers.length>64||
  value.peers.some(peer=>!peerId.test(peer.id)||!peerId.test(peer.certificate)||typeof peer.label!=='string'||peer.label.length>80)||
  new Set(value.peers.map(peer=>peer.id)).size!==value.peers.length)throw Error('Invalid linked-device response');
 if(value.pending&&(!['preparing','confirming','acknowledging'].includes(value.pending.phase)||!Number.isSafeInteger(value.pending.expiresAtUnixMs)))throw Error('Invalid saved device claim');
 if(value.invitation){const invite=value.invitation,url=new URL(invite.webLink);
  if(invite.singleUse!==true||typeof invite.code!=='string'||invite.code.length>3072||!/^MC1-[A-Z0-9-]+$/i.test(invite.code)||
   !(location.protocol==='file:'&&url.protocol==='bluefin:'&&url.hostname==='connect'&&url.pathname==='/'+invite.code&&!url.hash&&!url.search&&!url.username&&!url.password||location.protocol==='https:'&&url.origin===location.origin&&url.protocol==='https:'&&!url.username&&!url.password&&!url.search&&url.hash==='#bluefin-connect='+invite.code)||
   !Number.isSafeInteger(invite.expiresAtUnixMs))throw Error('Invalid standalone invitation');
 }
 if(value.resources){
  const shared=value.resources.shared,playing=value.resources.playing;
  const item=record=>record&&typeof record.title==='string'&&record.title.length<=512&&peerId.test(record.id)&&Number.isSafeInteger(record.byteLength)&&record.byteLength>0&&record.byteLength<=2*1024*1024*1024;
  if(shared&&(!/^[a-f0-9]{32}$/.test(shared.id)||!peerId.test(shared.recipient)||!item(shared.item)||typeof shared.code!=='string'||!shared.code.startsWith('BFM1-')||shared.code.length>8192||!Number.isSafeInteger(shared.expiresAtUnixMs)))throw Error('Invalid shared song grant');
  if(playing&&(!/^bluefin-peer-v1:[a-f0-9]{64}$/.test(playing.handle)||!peerId.test(playing.issuer)||!item(playing.item)))throw Error('Invalid shared song owner');
 }
 return value;
}
function create({engine,changed,logo,account,playPeer,stopPeer,beforeForgetPeer}){
 let state=null,busy=false,remember=true,code='',problem='',notice='',timer=null,closed=false,api=null,qr='',qrKey='',revision=0,automatic=false;
 let selectedFile=null,recipient='',songCode='',songPreview=null,suspended=false,suspension=null,touched=false;
 let visible=true,presentation=0,leaving=null,leaveError='',idleWaiters=[],needsBackgroundCleanup=false;
 const idle=()=>busy?new Promise(resolve=>idleWaiters.push(resolve)):Promise.resolve();
 const finish=()=>{busy=false;const waiters=idleWaiters;idleWaiters=[];for(const resolve of waiters)resolve();};
 const hideInvitation=()=>{qr='';qrKey='';if(state)state={...state,invitation:null};};
 let appearance;try{appearance=globalThis.matchMedia?.('(prefers-color-scheme: dark)');}catch(_){}
 const current=()=>!closed;
 const signal=(force=false)=>{if(current()&&(force||visible&&!suspended))changed?.();};
 function schedule(){clearTimeout(timer);timer=null;if(closed||busy||suspended||!visible||leaving||leaveError)return;
  if(state?.invitation||state?.issuing||state?.resources?.shared||automatic&&state?.pending)timer=setTimeout(()=>{
   timer=null;act(state?.pending&&automatic?'resume':'status',{},true).catch(()=>{});
  },1000);
 }
 async function image(){
  const invite=visible&&!suspended&&!leaving&&!leaveError?state?.invitation:null;if(!invite){qr='';qrKey='';return;}
  const theme=appearance?.matches?'dark':'light',key=invite.code+'|'+theme;
  if(qrKey===key&&qr)return;const owner=revision;
  const result=api.webQrImage(invite.webLink,theme,'svg');
  if(typeof result!=='string'||result.length>1400040||!/^data:image\/svg\+xml;base64,[A-Za-z0-9+/]+={0,2}$/.test(result))throw Error('QR image unavailable. Copy the manual code.');
  if(!closed&&owner===revision&&state?.invitation?.code===invite.code){qr=result;qrKey=key;}
 }
 async function act(operation,fields={},poll=false){
  if(closed||busy||suspended||!visible||leaving||leaveError)return;const display=presentation,active=()=>current()&&visible&&!suspended&&display===presentation;busy=true;clearTimeout(timer);problem='';if(!poll)notice='';signal();
  try{
   api ||= await engine();if(!active())return;
   if(typeof api.webDeviceLinks!=='function')throw Error('Reload Bluefin to load standalone device linking.');
   touched=true;const result=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation,...fields}),remember)));
   if(!active())return;const old=state;state=result;remember=result.remembered===true;revision++;
   if(operation==='claim'||operation==='resume')automatic=!!state.pending;
   if(old?.invitation&&!state.invitation&&state.peers.length>=(old.peers.length||0))notice='This code has been used or retired. Select the fin when you are ready for another device.';
   if(old?.pending&&!state.pending)notice='Devices linked. Choose a resource separately when you want to share it.';
   if(operation==='claim')code='';
   try{await image();}catch(error){problem=String(error.message||error);}
  }catch(error){if(active()){
   problem=String(error.message||error);automatic=false;
   // A transport error may follow a durable claim write. Read the local owner
   // to expose Resume without sending another claim or inventing a new request.
   if(operation!=='status'&&api?.webDeviceLinks)try{
    const recovered=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'status'}),remember)));
    if(active()){state=recovered;remember=recovered.remembered===true;revision++;await image();}
   }catch(_){}
  }}
  finally{finish();signal();schedule();}
 }
 async function resourceAction(operation){
  if(closed||busy||suspended||!visible||leaving||leaveError)return;const display=presentation,active=()=>current()&&visible&&!suspended&&display===presentation;busy=true;problem='';notice='';clearTimeout(timer);signal();
  try{
   api ||= await engine();if(!active())return;
   touched=true;
   if(operation==='share'){
    if(!selectedFile||!state?.peers.some(peer=>peer.id===recipient))throw Error('Choose a local audio file and an already linked recipient.');
    const shared=validate(JSON.parse(await api.webPeerAudioShare(recipient,selectedFile,remember)));selectedFile=null;if(!active())return;state=shared;
    notice='This song is shared only with the selected linked device. Keep this page open.';
   }else if(operation==='preview'){
    const result=JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'peerPreview',code:songCode}),remember));
    if(!peerId.test(result?.issuer)||!state?.peers.some(peer=>peer.id===result.issuer)||typeof result.item?.title!=='string'||result.item.title.length>512)throw Error('Invalid shared song preview.');
    songPreview={...result,code:songCode};
   }else if(operation==='play'){
    if(!songPreview||songPreview.code!==songCode||typeof playPeer!=='function')throw Error('Preview the song and its linked sender first.');
    await playPeer(songCode,remember);
   }else if(operation==='stop'){
    if(typeof stopPeer!=='function')throw Error('Reload Bluefin to stop this song.');
    await stopPeer(state?.resources?.playing?.handle);
   }
   if(!active())return;
   const fresh=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'status'}),remember)));if(!active())return;state=fresh;revision++;
  }catch(error){if(active())problem=String(error.message||error);}
  finally{finish();signal();schedule();}
 }
 function themeChanged(){if(closed||!visible||suspended||leaving||leaveError)return;qrKey='';Promise.resolve().then(image).catch(error=>{problem=String(error.message||error);}).finally(signal);}
 appearance?.addEventListener?.('change',themeChanged);
 const node=(tag,text,cls='')=>{const e=document.createElement(tag);if(text!==undefined)e.textContent=text;if(cls)e.className=cls;return e;};
 const button=(label,task,cls='')=>{const e=node('button',label,cls);e.type='button';e.disabled=busy;e.onclick=()=>Promise.resolve(task()).catch(error=>{problem=String(error.message||error);signal();});return e;};
 function view(){
  const result=node('section',undefined,'device-links');result.dataset.deviceLinks='standalone';
  if(!visible||suspended||leaving||leaveError){
   result.append(node('p',leaveError||problem||(suspended?'Connect is paused while Bluefin is in the background.':leaving?'Closing this one-use code…':'This code is closed.'),leaveError?'error':'notice'));
   if(leaveError)result.append(button('Retry closing code',()=>leave(),'primary'));
   return result;
  }
  const group=node('section',undefined,'group');group.append(node('h3','Link this Bluefin'),node('p','Connect this installation directly to another Bluefin device. Each device keeps its own library and accounts.','secondary'));
  if(state?.invitation&&Date.now()<state.invitation.expiresAtUnixMs){
   const invite=state.invitation,art=node('img',undefined,'qr qr-large');art.id='bluefin-device-qr';art.alt='One-use Bluefin device link';if(qr)art.src=qr;
   group.append(art,node('p','Keep this page open while the other device scans. Expires '+new Date(invite.expiresAtUnixMs).toLocaleTimeString()+'.','secondary'));
   group.append(...(navigator.clipboard?.writeText?[button('Copy invitation',()=>navigator.clipboard.writeText(invite.webLink))]:[]),button('Close this code',()=>act('retire'),'plain'));
   const manual=node('details');manual.open=!navigator.clipboard?.writeText;manual.append(node('summary','Manual connection code'),node('p',invite.code,'code'));group.append(manual);
  }else{
   const fin=button('',()=>act('issue'),'connect-issue');fin.id='bluefin-device-fin';fin.setAttribute('aria-label','Create one-use device link');fin.append(logo());
   group.append(fin,node('p',busy?'Finishing the device operation…':'Select the Bluefin fin to create a one-use device code.','secondary'));
  }
  if(!state)group.append(node('p','This TV keeps its device identity and linked peers in protected application storage.','secondary'),button('Show linked devices',()=>act('status'),'plain'));
  else group.append(node('p','This installation is saved in protected application storage.','secondary'));
  result.append(group);
  if(state?.pending){const pending=node('section',undefined,'group');pending.append(node('h3','Saved device claim'),node('p','The same installation and request are retained until the outcome is known.','secondary'),button('Resume device link',()=>act('resume'),'primary'));
   if(Date.now()>=state.pending.expiresAtUnixMs)pending.append(button('Clear expired request',()=>act('clearExpired'),'plain'));result.append(pending);
  }else{
   const receive=node('section',undefined,'group');receive.append(node('h3','Scan or enter another device’s code'));
   const form=node('form'),label=node('label','Device connection code'),input=node('input');input.id='bluefin-device-code';input.type='password';input.autocomplete='off';input.spellcheck=false;input.maxLength=3072;input.value=code;label.htmlFor=input.id;input.oninput=()=>{code=input.value;};
   const submit=node('button','Link devices','primary');submit.type='submit';submit.disabled=busy;form.append(label,input,submit);
   form.onsubmit=event=>{event.preventDefault();const value=input.value.trim();input.value='';act('claim',{code:value});};receive.append(form);
   for(const [label,capture]of [['Open QR image or screenshot',false],['Scan with camera',true]]){
    const prompt=node('label',label),file=node('input');file.type='file';file.accept='image/png,image/jpeg';if(capture)file.setAttribute('capture','environment');file.disabled=busy;
    file.onchange=async()=>{const picked=file.files?.[0];file.value='';if(!picked||busy)return;
     try{if(!picked.size||picked.size>8*1024*1024)throw Error('Choose a PNG or JPEG smaller than 8 MiB.');api ||= await engine();const bytes=new Uint8Array(await picked.arrayBuffer());if(!current())return;const decoded=api.webDeviceLinkImage(bytes);await act('claim',{code:decoded});}
     catch(error){if(current()){problem=String(error.message||error);signal();}}};prompt.append(file);receive.append(prompt);
   }
   result.append(receive);
  }
  if(state){const peers=node('section',undefined,'group');peers.append(node('h3','Linked devices'));
   if(!state.peers.length)peers.append(node('p','No device is linked yet.','secondary'));
   for(const peer of state.peers){const row=node('article',undefined,'connection-peer'),remove=button('Remove link',async()=>{await beforeForgetPeer?.(peer.id);await act('forget',{id:peer.id});},'plain');remove.dataset.deviceFocus='peer|'+peer.id+'|forget';row.append(node('strong',peer.label),node('p',peer.id,'code'),remove);peers.append(row);}result.append(peers);
  }
  if(state?.peers.length){
   const songs=node('section',undefined,'group');songs.append(node('h3','Share a selected song'));
   const shared=state.resources?.shared;
   if(shared){
    songs.append(node('strong',shared.item.title),node('p','Recipient '+shared.recipient,'code'),node('p','Expires '+new Date(shared.expiresAtUnixMs).toLocaleTimeString()+'.','secondary'),
     ...(navigator.clipboard?.writeText?[button('Copy song grant',()=>navigator.clipboard.writeText(shared.code))]:[node('p',shared.code,'code')]),button('Stop sharing',()=>act('peerRevoke',{id:shared.id}),'plain'));
   }else{
    const label=node('label','Recipient'),select=node('select');select.id='bluefin-peer-recipient';label.htmlFor=select.id;
    if(!state.peers.some(peer=>peer.id===recipient))recipient=state.peers[0].id;
    for(const peer of state.peers){const option=node('option',peer.label);option.value=peer.id;option.selected=peer.id===recipient;select.append(option);}
    select.value=recipient;select.disabled=busy;select.onchange=()=>{recipient=select.value;};
    const fileLabel=node('label','Choose owned audio'),file=node('input');file.type='file';file.accept='audio/*,.mp3,.aac,.m4a,.flac,.wav,.aif,.aiff';file.disabled=busy;
    file.onchange=()=>{selectedFile=file.files?.[0]||null;file.value='';signal();};fileLabel.append(file);
    songs.append(label,select,fileLabel,node('p',selectedFile?.name||'Select a local file to share with this one recipient.','secondary'),button('Share selected song',()=>resourceAction('share'),'primary'));
    if(busy){const cancel=node('button','Cancel file preparation','plain');cancel.type='button';cancel.onclick=()=>{api?.webPeerAudioCancelPending?.();selectedFile=null;};songs.append(cancel);}
   }
   result.append(songs);
   const receive=node('section',undefined,'group');receive.append(node('h3','Open a shared song'));
   const label=node('label','Song grant from a linked device'),input=node('input');input.id='bluefin-peer-song-code';label.htmlFor=input.id;input.type='password';input.autocomplete='off';input.spellcheck=false;input.maxLength=8192;input.value=songCode;input.disabled=busy;
   input.oninput=()=>{songCode=input.value.trim();songPreview=null;};
   receive.append(label,input,button('Preview shared song',()=>resourceAction('preview')));
   if(songPreview){receive.append(node('strong',songPreview.item.title),node('p','Sender '+songPreview.issuer,'code'),button('Play shared song',()=>resourceAction('play'),'primary'));}
   if(state.resources?.playing)receive.append(node('p','Playing '+state.resources.playing.item.title),button('Stop shared song',()=>resourceAction('stop'),'plain'));
   result.append(receive);
  }
  result.append(node('p','A device link does not share a server account, files, provider streams, or another device’s permissions. Each resource requires its owner’s separate grant.','secondary'),button('Connect a library account',account,'plain'));
  if(busy)result.append(node('p','Connecting…','loading'));
  if(notice){const n=node('p',notice,'notice');n.setAttribute('role','status');result.append(n);}
  if(problem){const n=node('p',problem,'error');n.setAttribute('role','alert');result.append(n);}
  result.querySelectorAll('button,input,select,summary').forEach((control,index)=>{
   if(!control.dataset.deviceFocus)control.dataset.deviceFocus=control.id||control.textContent.trim().slice(0,80)+'|'+index;
  });
  return result;
 }
 async function retireIssuer(){
  let value=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'retire'}),true)));
  for(let attempt=0;attempt<48;attempt++){
   if(closed)return value;
   if(value.issuing===false&&!value.invitation&&value.hostState==null)return value;
   await new Promise(resolve=>setTimeout(resolve,250));
   if(closed)return value;
   value=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'status'}),true)));
  }
  if(value.issuing===false&&!value.invitation&&value.hostState==null)return value;
  throw Error('The linked device has not acknowledged closing this code. Retry closing it.');
 }
 async function retireBackgroundResources(){
  const owned=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'status'}),true)));
  if(owned.resources?.playing&&stopPeer)await stopPeer(owned.resources.playing.handle);
  if(owned.resources?.shared)await api.webDeviceLinks(JSON.stringify({operation:'peerRevoke',id:owned.resources.shared.id}),true);
  return retireIssuer();
 }
 async function leave(){
  if(closed)return;
  visible=false;presentation++;automatic=false;clearTimeout(timer);timer=null;hideInvitation();signal(true);
  if(leaving)return leaving;
  const precedingSuspension=suspension;
  leaving=(async()=>{
   if(precedingSuspension)try{await precedingSuspension;}catch(_){}
   await idle();if(closed)return;
   if(!api||!touched){needsBackgroundCleanup=false;leaveError='';return;}
   busy=true;
   try{
    const result=needsBackgroundCleanup?await retireBackgroundResources():await retireIssuer();
    if(closed)return;needsBackgroundCleanup=false;state=result;remember=result.remembered===true;revision++;hideInvitation();leaveError='';problem='';
   }catch(error){leaveError='The one-use code could not close. Retry closing it before reopening Connect.';problem=String(error.message||error);throw error;}
   finally{finish();signal(true);}
  })().finally(()=>{leaving=null;signal(true);});
  return leaving;
 }
 async function suspend(){
  if(closed)return;needsBackgroundCleanup=true;suspended=true;presentation++;automatic=false;clearTimeout(timer);timer=null;hideInvitation();signal(true);
  api?.webPeerAudioCancelPending?.();
  if(suspension)return suspension;
  suspension=(async()=>{
   if(leaving)try{await leaving;}catch(_){}
   await idle();
   if(closed)return;if(!api||!touched){needsBackgroundCleanup=false;return;}
   busy=true;
   try{
    state=await retireBackgroundResources();needsBackgroundCleanup=false;revision++;hideInvitation();leaveError='';problem='';
   }catch(error){leaveError='Connect cleanup could not finish. Retry closing the code before reopening Connect.';problem=String(error.message||error);throw error;}
   finally{finish();signal(true);}
  })().finally(()=>{suspension=null;});return suspension;
 }
 return {view,act,snapshot:()=>state,leave,suspend,
 async resume(){let failure;try{if(suspension)await suspension;}catch(error){failure=error;}if(closed)return;suspended=false;if(failure){signal(true);throw failure;}if(visible&&!leaveError)await act('status');else signal(true);},
 async open(value){
  const display=++presentation;
  if(leaving)await leaving;if(suspension)await suspension;
  if(closed||display!==presentation)return;
  if(leaveError)throw Error(leaveError);
  if(suspended||document.hidden)return;
  visible=true;if(value)code=value;remember=true;signal();schedule();
 },
 destroy(){closed=true;visible=false;presentation++;revision++;clearTimeout(timer);appearance?.removeEventListener?.('change',themeChanged);hideInvitation();code='';songCode='';songPreview=null;selectedFile=null;api?.webPeerAudioCancelPending?.();if(api?.webDeviceLinkPageExit)return Promise.resolve(api.webDeviceLinkPageExit());return Promise.resolve();}};

}
globalThis.BluefinTVDeviceLinks={create,validate};
})();

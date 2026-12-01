// Native DOM controls for the standalone Rust device-link owner.
(()=>{'use strict';
const peerId=/^[0-9a-f]{64}$/;
function validate(value){
 if(!value||value.schema!==1||!Array.isArray(value.peers)||value.peers.length>64||
  value.peers.some(peer=>!peerId.test(peer.id)||!peerId.test(peer.certificate)||typeof peer.label!=='string'||peer.label.length>80)||
  new Set(value.peers.map(peer=>peer.id)).size!==value.peers.length)throw Error('Invalid linked-device response');
 if(value.pending&&(!['preparing','confirming','acknowledging'].includes(value.pending.phase)||!Number.isSafeInteger(value.pending.expiresAtUnixMs)))throw Error('Invalid saved device claim');
 if(value.invitation){const invite=value.invitation,url=new URL(invite.webLink);
  if(invite.singleUse!==true||typeof invite.code!=='string'||invite.code.length>3072||!/^MC1-[A-Z0-9-]+$/i.test(invite.code)||
   url.origin!==location.origin||url.protocol!=='https:'||url.username||url.password||url.search||url.hash!=='#bluefin-connect='+invite.code||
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
 let selectedFile=null,recipient='',songCode='',songPreview=null;
 let appearance;try{appearance=globalThis.matchMedia?.('(prefers-color-scheme: dark)');}catch(_){}
 const current=()=>!closed;
 const signal=()=>{if(current())changed?.();};
 function schedule(){clearTimeout(timer);timer=null;if(closed||busy)return;
  if(state?.invitation||state?.issuing||state?.resources?.shared||automatic&&state?.pending)timer=setTimeout(()=>{
   timer=null;act(state?.pending&&automatic?'resume':'status',{},true).catch(()=>{});
  },1000);
 }
 async function image(){
  const invite=state?.invitation;if(!invite){qr='';qrKey='';return;}
  const theme=appearance?.matches?'dark':'light',key=invite.code+'|'+theme;
  if(qrKey===key&&qr)return;const owner=revision;
  const result=api.webQrImage(invite.webLink,theme,'svg');
  if(typeof result!=='string'||result.length>1400040||!/^data:image\/svg\+xml;base64,[A-Za-z0-9+/]+={0,2}$/.test(result))throw Error('QR image unavailable. Copy the manual code.');
  if(!closed&&owner===revision&&state?.invitation?.code===invite.code){qr=result;qrKey=key;}
 }
 async function act(operation,fields={},poll=false){
  if(closed||busy)return;busy=true;clearTimeout(timer);problem='';if(!poll)notice='';signal();
  try{
   api ||= await engine();if(!current())return;
   if(typeof api.webDeviceLinks!=='function')throw Error('Reload Bluefin to load standalone device linking.');
   const result=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation,...fields}),remember)));
   if(!current())return;const old=state;state=result;remember=result.remembered===true;revision++;
   if(operation==='claim'||operation==='resume')automatic=!!state.pending;
   if(old?.invitation&&!state.invitation&&state.peers.length>=(old.peers.length||0))notice='This code has been used or retired. Select the fin when you are ready for another device.';
   if(old?.pending&&!state.pending)notice='Devices linked. Choose a resource separately when you want to share it.';
   if(operation==='claim')code='';
   try{await image();}catch(error){problem=String(error.message||error);}
  }catch(error){if(current()){
   problem=String(error.message||error);automatic=false;
   // A transport error may follow a durable claim write. Read the local owner
   // to expose Resume without sending another claim or inventing a new request.
   if(operation!=='status'&&api?.webDeviceLinks)try{
    const recovered=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'status'}),remember)));
    if(current()){state=recovered;remember=recovered.remembered===true;revision++;await image();}
   }catch(_){}
  }}
  finally{busy=false;signal();schedule();}
 }
 async function resourceAction(operation){
  if(closed||busy)return;busy=true;problem='';notice='';clearTimeout(timer);signal();
  try{
   api ||= await engine();if(!current())return;
   if(operation==='share'){
    if(!selectedFile||!state?.peers.some(peer=>peer.id===recipient))throw Error('Choose a local audio file and an already linked recipient.');
    state=validate(JSON.parse(await api.webPeerAudioShare(recipient,selectedFile,remember)));selectedFile=null;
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
   if(!current())return;
   state=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'status'}),remember)));revision++;
  }catch(error){if(current())problem=String(error.message||error);}
  finally{busy=false;signal();schedule();}
 }
 function themeChanged(){if(closed)return;qrKey='';Promise.resolve().then(image).catch(error=>{problem=String(error.message||error);}).finally(signal);}
 appearance?.addEventListener?.('change',themeChanged);
 const node=(tag,text,cls='')=>{const e=document.createElement(tag);if(text!==undefined)e.textContent=text;if(cls)e.className=cls;return e;};
 const button=(label,task,cls='')=>{const e=node('button',label,cls);e.type='button';e.disabled=busy;e.onclick=()=>Promise.resolve(task()).catch(error=>{problem=String(error.message||error);signal();});return e;};
 function view(){
  const result=node('section',undefined,'device-links');result.dataset.deviceLinks='standalone';
  const group=node('section',undefined,'group');group.append(node('h3','Link this Bluefin'),node('p','Connect this installation directly to another Bluefin device. Each device keeps its own library and accounts.','secondary'));
  if(state?.invitation&&Date.now()<state.invitation.expiresAtUnixMs){
   const invite=state.invitation,art=node('img',undefined,'qr qr-large');art.id='bluefin-device-qr';art.alt='One-use Bluefin device link';if(qr)art.src=qr;
   group.append(art,node('p','Keep this page open while the other device scans. Expires '+new Date(invite.expiresAtUnixMs).toLocaleTimeString()+'.','secondary'));
   group.append(button('Copy invitation',()=>navigator.clipboard.writeText(invite.webLink)),button('Close this code',()=>act('retire'),'plain'));
   const manual=node('details');manual.append(node('summary','Manual connection code'),node('p',invite.code,'code'));group.append(manual);
  }else{
   const fin=button('',()=>act('issue'),'connect-issue');fin.id='bluefin-device-fin';fin.setAttribute('aria-label','Create one-use device link');fin.append(logo());
   group.append(fin,node('p',busy?'Finishing the device operation…':'Select the Bluefin fin to create a one-use device code.','secondary'));
  }
  if(!state){const label=node('label',undefined,'check'),check=node('input');check.type='checkbox';check.checked=remember;
   check.onchange=()=>{remember=check.checked;};label.append(check,node('span','Remember this installation in protected browser storage'));group.append(label,button('Show linked devices',()=>act('status'),'plain'));
  }else group.append(node('p',remember?'This installation is saved in protected browser storage.':'This temporary installation lasts for this tab.','secondary'));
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
   for(const peer of state.peers){const row=node('article',undefined,'connection-peer');row.append(node('strong',peer.label),node('p',peer.id,'code'),button('Remove link',async()=>{await beforeForgetPeer?.(peer.id);await act('forget',{id:peer.id});},'plain'));peers.append(row);}result.append(peers);
  }
  if(state?.peers.length){
   const songs=node('section',undefined,'group');songs.append(node('h3','Share a selected song'));
   const shared=state.resources?.shared;
   if(shared){
    songs.append(node('strong',shared.item.title),node('p','Recipient '+shared.recipient,'code'),node('p','Expires '+new Date(shared.expiresAtUnixMs).toLocaleTimeString()+'.','secondary'),
     button('Copy song grant',()=>navigator.clipboard.writeText(shared.code)),button('Stop sharing',()=>act('peerRevoke',{id:shared.id}),'plain'));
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
  return result;
 }
 return {view,act,snapshot:()=>state,open(value,choice){if(value)code=value;if(!state&&typeof choice==='boolean')remember=choice;signal();schedule();},destroy(){closed=true;revision++;clearTimeout(timer);appearance?.removeEventListener?.('change',themeChanged);qr='';qrKey='';code='';songCode='';songPreview=null;selectedFile=null;api?.webPeerAudioCancelPending?.();if(api?.webDeviceLinkPageExit)Promise.resolve(api.webDeviceLinkPageExit()).catch(()=>{});}};
}
globalThis.BluefinDeviceLinks={create,validate};
})();

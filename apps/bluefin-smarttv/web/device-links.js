// TV remote controls for the unchanged standalone Rust device-link/2 owner.
// No account QR, provider URL, or transitive peer permission is accepted.
(()=>{'use strict';
const codeWindows=[[900,'15 minutes'],[1800,'30 minutes'],[3600,'1 hour'],[7200,'2 hours']];
const peerId=/^[0-9a-f]{64}$/;
const bytesId=value=>Array.isArray(value)&&value.length===32&&value.every(byte=>Number.isInteger(byte)&&byte>=0&&byte<=255);
const hexId=value=>value.map(byte=>byte.toString(16).padStart(2,'0')).join('');
function validateProtocols(value,peers){
 const bounded=(items,max,test)=>Array.isArray(items)&&items.length<=max&&items.every(test);
 const count=value=>Number.isSafeInteger(value)&&value>=0;
 const label=value=>typeof value==='string'&&value.length>0&&value.length<=160;
 const saved=new Set(peers.map(peer=>peer.id));
 if(!value||['running','starting','paused','receiving','refresh_required'].some(key=>typeof value[key]!=='boolean')||
  !count(value.received_bytes)||value.received_bytes>4*1024*1024||typeof value.error!=='string'||value.error.length>4096||
  value.max_import_bytes!==32768||!bounded(value.groups,32,group=>group&&peerId.test(group.topic)&&group.code==='BFG1-'+group.topic&&label(group.label)&&bounded(group.peers,64,peer=>saved.has(peer))&&new Set(group.peers).size===group.peers.length)||
  !bounded(value.imports,128,item=>item&&peerId.test(item.hash)&&label(item.label)&&count(item.bytes)&&item.bytes>0&&item.bytes<=value.max_import_bytes)||
  !bounded(value.shares,1024,share=>share&&peerId.test(share.grant)&&peerId.test(share.peer)&&saved.has(share.peer)&&label(share.label)&&count(share.bytes)&&share.bytes<=4*1024*1024&&count(share.expires_ms)&&typeof share.code==='string'&&share.code.startsWith('BFB1-')&&share.code.length<=8192)||
  !bounded(value.events,256,item=>item&&count(item.sequence)&&item.event&&typeof item.event.kind==='string'))throw Error('Invalid device network response');
 if(new Set(value.groups.map(group=>group.topic)).size!==value.groups.length||new Set(value.imports.map(item=>item.hash)).size!==value.imports.length||new Set(value.shares.map(share=>share.grant)).size!==value.shares.length)throw Error('Duplicate device network entry');
 if(value.status&&!bounded(value.status.peers,64,item=>item&&bytesId(item.route?.peer?.endpoint_id)&&bytesId(item.route?.peer?.certificate_sha256)&&saved.has(hexId(item.route.peer.endpoint_id))&&['idle','connecting','connected','retrying'].includes(item.phase)&&count(item.observed_ms)&&(item.last_error===null||typeof item.last_error==='string'&&item.last_error.length<=4096)))throw Error('Invalid network connection state');
 const received=value.received;
 if(received&&(!peerId.test(received.hash)||!saved.has(received.sender)||!count(received.bytes)||received.bytes>4*1024*1024||typeof received.data!=='string'||received.data.length!==Math.ceil(received.bytes/3)*4||!/^[A-Za-z0-9+/]*={0,2}$/.test(received.data)||(received.data.endsWith('==')?2:received.data.endsWith('=')?1:0)!==(3-received.bytes%3)%3))throw Error('Invalid received file');
 return value;
}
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
  if(!Array.isArray(shared)||shared.length>64||new Set(shared.map(grant=>grant.id)).size!==shared.length||shared.some(grant=>!/^[a-f0-9]{32}$/.test(grant.id)||!peerId.test(grant.recipient)||!item(grant.item)||typeof grant.code!=='string'||!grant.code.startsWith('BFM1-')||grant.code.length>8192||!Number.isSafeInteger(grant.expiresAtUnixMs)))throw Error('Invalid shared song grant');
  if(playing&&(!/^bluefin-peer-v1:[a-f0-9]{64}$/.test(playing.handle)||!peerId.test(playing.issuer)||!item(playing.item)))throw Error('Invalid shared song owner');
 }
 if(value.protocols)validateProtocols(value.protocols,value.peers);
 return value;
}
function create({engine,changed,logo,account,playPeer,stopPeer,beforeForgetPeer}){
 let state=null,busy=false,remember=true,code='',problem='',notice='',timer=null,closed=false,api=null,qr='',qrKey='',revision=0,automatic=false;
 let lifetimeSeconds=1800;
 let selectedFile=null,recipient='',songCode='',songPreview=null,suspended=false,suspension=null,touched=false;
 let protocolFile=null,blobHash='',blobRecipient='',blobCode='',groupLabel='',groupCode='',groupPeers=new Set(),networkChanged=false;
 const downloads=new Set();
 let visible=true,presentation=0,lifecycle=0,leaving=null,leaveError='',idleWaiters=[],needsBackgroundCleanup=false;
 const idle=()=>busy?new Promise(resolve=>idleWaiters.push(resolve)):Promise.resolve();
 const finish=()=>{busy=false;const waiters=idleWaiters;idleWaiters=[];for(const resolve of waiters)resolve();};
 const hideInvitation=()=>{qr='';qrKey='';if(state)state={...state,invitation:null};};
 let appearance;try{appearance=globalThis.matchMedia?.('(prefers-color-scheme: dark)');}catch(_){}
 const current=()=>!closed;
 const signal=(force=false)=>{if(current()&&(force||visible&&!suspended))changed?.();};
 function schedule(){clearTimeout(timer);timer=null;if(closed||busy||suspended||leaving||leaveError)return;
  if(!visible){if(state?.protocols)timer=setTimeout(()=>{timer=null;refreshHidden().catch(()=>{});},1000);return;}
  if(state?.invitation||state?.issuing||state?.resources?.shared?.length||state?.protocols||automatic&&state?.pending)timer=setTimeout(()=>{
   timer=null;const active=document.activeElement;
   if(['INPUT','SELECT','TEXTAREA'].includes(active?.tagName)&&active.closest?.('[data-device-links]')){schedule();return;}
   if(networkChanged&&state?.protocols?.running){networkChanged=false;act('protocols',{command:{action:'networkChanged'}},true).catch(()=>{});}
   else act(state?.pending&&automatic?'resume':'status',{},true).catch(()=>{});
  },1000);
 }
 async function refreshHidden(){
  if(closed||visible||busy||suspended||leaving||leaveError||!api||!state?.protocols)return;
  busy=true;
  try{
   const operation=networkChanged&&state.protocols.running?'protocols':'status';
   if(operation==='protocols')networkChanged=false;
   const next=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation,...(operation==='protocols'?{command:{action:'networkChanged'}}:{})}),remember)));
   if(current()&&!suspended){state=next;revision++;hideInvitation();}
  }catch(error){if(current())problem=String(error.message||error);}
  finally{finish();signal();schedule();}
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
   const requestFields=typeof fields==='function'?await fields():fields;if(!active())return;
   api ||= await engine();if(!active())return;
   if(typeof api.webDeviceLinks!=='function')throw Error('Reload Bluefin to load standalone device linking.');
   touched=true;const result=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation,...requestFields}),remember)));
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
 function onNetworkChanged(){if(closed||!state)return;networkChanged=true;schedule();}
 globalThis.addEventListener?.('online',onNetworkChanged);
 const node=(tag,text,cls='')=>{const e=document.createElement(tag);if(text!==undefined)e.textContent=text;if(cls)e.className=cls;return e;};
 const button=(label,task,cls='')=>{const e=node('button',label,cls);e.type='button';e.disabled=busy;e.onclick=()=>Promise.resolve(task()).catch(error=>{problem=String(error.message||error);signal();});return e;};
 const protocolAction=(action,fields={})=>act('protocols',{command:{action,...fields}});
 const protocolButton=(label,task,key,cls='')=>{const control=button(label,task,cls);control.dataset.focusKey='protocol|'+key;control.dataset.deviceFocus=control.dataset.focusKey;return control;};
 const protocolCode=(label,code,key)=>navigator.clipboard?.writeText?[protocolButton(label,()=>navigator.clipboard.writeText(code),key+'|copy')]:[node('p',code,'code')];
 function saveReceived(){
  const received=state?.protocols?.received;if(!received)throw Error('Receive a file before saving it.');
  const decoded=atob(received.data),bytes=Uint8Array.from(decoded,character=>character.charCodeAt(0));
  if(bytes.length!==received.bytes)throw Error('Invalid received file size.');
  const url=URL.createObjectURL(new Blob([bytes],{type:'application/octet-stream'}));downloads.add(url);
  const link=node('a');link.href=url;link.download='bluefin-'+received.hash+'.bin';document.body.append(link);link.click();link.remove();
  setTimeout(()=>{URL.revokeObjectURL(url);downloads.delete(url);},1000);
 }
 function protocolsView(){
  const protocol=state?.protocols;if(!protocol)return null;
  const result=node('section',undefined,'device-protocols'),network=node('section',undefined,'group');network.append(node('h3','Device network'));
  network.append(node('p',protocol.paused?'File sharing and group notifications are paused.':protocol.starting?'Starting file sharing and group notifications…':protocol.running?'File sharing and group notifications are available while this installation is active.':'Waiting for an available network route. Saved devices and groups are retained.','secondary'));
  network.append(button(protocol.paused?'Resume files and notifications':'Pause files and notifications',()=>protocolAction(protocol.paused?'resume':'pause'),'plain'),button('Retry network',()=>protocolAction(protocol.running?'networkChanged':'refresh'),'plain'));
  network.append(node('p','Pausing closes current file grants and clears temporary files. Saved device links and group membership remain.','secondary'));
  const phases={idle:'No recent connection',connecting:'Connecting',connected:'Connected at last check',retrying:'Reconnecting'};
  for(const peer of state.peers){const observed=protocol.status?.peers.find(item=>hexId(item.route.peer.endpoint_id)===peer.id),row=node('article',undefined,'connection-peer');
   row.append(node('strong',peer.label),node('p',protocol.paused?'Paused':observed?phases[observed.phase]:'Waiting for a route','secondary'));
   if(observed?.observed_ms)row.append(node('p','Last checked '+new Date(observed.observed_ms).toLocaleTimeString()+'.','secondary'));
   if(observed?.last_error)row.append(node('p',observed.last_error,'secondary'));network.append(row);
  }
  if(protocol.error){const error=node('p',protocol.error,'error');error.setAttribute('role','status');network.append(error);}
  if(protocol.refresh_required)network.append(node('p','A linked device reported a change. Open the relevant shared file or library to load its current state.','notice'));
  result.append(network);
  const groups=node('section',undefined,'group');groups.append(node('h3','Notification groups'),node('p','Choose which linked devices can exchange change notices in each group. Each device approves its own group members.','secondary'));
  for(const group of protocol.groups){const row=node('article',undefined,'connection-peer');row.dataset.topic=group.topic;
   row.append(node('strong',group.label),node('p',group.peers.map(id=>state.peers.find(peer=>peer.id===id)?.label||id).join(', ')||'No members selected.','secondary'),
    ...protocolCode('Copy group code',group.code,group.topic),protocolButton('Edit group members',()=>{groupLabel=group.label;groupCode=group.code;groupPeers=new Set(group.peers);signal();},group.topic+'|edit','plain'),
    protocolButton('Send change notice',()=>protocolAction('notify',{topic:group.topic,change:'catalog'}),group.topic+'|notify','plain'),protocolButton('Leave group',()=>protocolAction('groupLeave',{topic:group.topic}),group.topic+'|leave','plain'));
   groups.append(row);
  }
  if(state.peers.length){
   const form=node('form'),nameLabel=node('label','Group name'),name=node('input');name.id='bluefin-notification-name';nameLabel.htmlFor=name.id;name.maxLength=160;name.value=groupLabel;name.disabled=busy;name.oninput=()=>{groupLabel=name.value;};
   const codeLabel=node('label','Existing group code (optional)'),input=node('input');input.id='bluefin-notification-code';codeLabel.htmlFor=input.id;input.type='password';input.autocomplete='off';input.maxLength=69;input.value=groupCode;input.disabled=busy;input.oninput=()=>{groupCode=input.value.trim();};
   form.append(nameLabel,name,codeLabel,input,node('p','Leave the code empty to create a group. Paste a group’s code to join it or update its approved members.','secondary'));
   groupPeers=new Set([...groupPeers].filter(id=>state.peers.some(peer=>peer.id===id)));
   const members=node('fieldset');members.append(node('legend','Approved members'));
   for(const peer of state.peers){const label=node('label',undefined,'check'),check=node('input');check.type='checkbox';check.value=peer.id;check.checked=groupPeers.has(peer.id);check.disabled=busy;check.onchange=()=>{if(check.checked)groupPeers.add(peer.id);else groupPeers.delete(peer.id);};label.append(check,node('span',peer.label));members.append(label);}
   const submit=node('button','Save notification group','primary');submit.type='submit';submit.disabled=busy;form.append(members,submit);
   form.onsubmit=event=>{event.preventDefault();protocolAction(groupCode?'groupJoin':'groupCreate',{label:groupLabel.trim(),peers:[...groupPeers],...(groupCode?{code:groupCode}:{})});};groups.append(form);
  }else groups.append(node('p','Link a device to create or join a notification group.','secondary'));
  result.append(groups);
  const files=node('section',undefined,'group');files.append(node('h3','Share a file'),node('p','Import an owned file up to 32 KiB, then issue a separate grant for each linked recipient. Imports remain temporary on the owning installation.','secondary'));
  const fileLabel=node('label','Choose a file'),file=node('input');file.type='file';file.id='bluefin-blob-file';file.disabled=busy;file.onchange=()=>{protocolFile=file.files?.[0]||null;file.value='';signal();};fileLabel.append(file);files.append(fileLabel,node('p',protocolFile?.name||'No file selected.','secondary'));
  files.append(button('Import selected file',()=>act('protocols',async()=>{
   const picked=protocolFile;if(!picked||!picked.size||picked.size>protocol.max_import_bytes)throw Error('Choose a nonempty file no larger than 32 KiB.');
   const bytes=new Uint8Array(await picked.arrayBuffer());if(bytes.length!==picked.size)throw Error('The selected file changed while reading it.');
   return {command:{action:'import',label:picked.name,data:btoa(String.fromCharCode(...bytes))}};
  }),'primary'));
  if(protocol.imports.length&&state.peers.length){
   const sourceLabel=node('label','Imported file'),source=node('select');source.id='bluefin-blob-source';sourceLabel.htmlFor=source.id;
   if(!protocol.imports.some(item=>item.hash===blobHash))blobHash=protocol.imports[0].hash;
   for(const item of protocol.imports){const option=node('option',item.label+' ('+item.bytes+' bytes)');option.value=item.hash;option.selected=item.hash===blobHash;source.append(option);}source.value=blobHash;source.disabled=busy;source.onchange=()=>{blobHash=source.value;};
   const recipientLabel=node('label','File recipient'),recipient=node('select');recipient.id='bluefin-blob-recipient';recipientLabel.htmlFor=recipient.id;const placeholder=node('option','Choose a linked device');placeholder.value='';recipient.append(placeholder);
   if(!state.peers.some(peer=>peer.id===blobRecipient))blobRecipient='';
   for(const peer of state.peers){const option=node('option',peer.label);option.value=peer.id;option.selected=peer.id===blobRecipient;recipient.append(option);}recipient.value=blobRecipient;recipient.disabled=busy;recipient.onchange=()=>{blobRecipient=recipient.value;};
   files.append(sourceLabel,source,recipientLabel,recipient,button('Share file with recipient',()=>protocolAction('share',{hash:blobHash,peer:blobRecipient}),'primary'));
  }
  for(const share of protocol.shares){const row=node('article',undefined,'connection-peer');row.dataset.fileGrant=share.grant;
   row.append(node('strong',share.label),node('p','Recipient: '+(state.peers.find(peer=>peer.id===share.peer)?.label||share.peer)),node('p',share.bytes+' bytes · Expires '+new Date(share.expires_ms).toLocaleTimeString()+'.','secondary'),
    ...protocolCode('Copy file grant',share.code,share.grant),protocolButton('Revoke file grant',()=>protocolAction('revoke',{grant:share.grant}),share.grant+'|revoke','plain'));files.append(row);
  }
  result.append(files);
  const receive=node('section',undefined,'group');receive.append(node('h3','Receive a shared file'),node('p','Paste a file grant from a linked sender. Downloads are verified and limited to 4 MiB.','secondary'));
  const codeLabel=node('label','File grant'),input=node('input');input.id='bluefin-blob-code';codeLabel.htmlFor=input.id;input.type='password';input.autocomplete='off';input.spellcheck=false;input.maxLength=8192;input.value=blobCode;input.disabled=busy;input.oninput=()=>{blobCode=input.value.trim();};receive.append(codeLabel,input);
  if(protocol.receiving)receive.append(node('p','Received '+protocol.received_bytes+' verified bytes.','secondary'),button('Cancel file receive',()=>protocolAction('cancelReceive'),'plain'));
  else receive.append(button('Receive file',()=>protocolAction('receive',{code:blobCode}),'primary'));
  if(protocol.received){const received=protocol.received;receive.append(node('strong','Verified file · '+received.bytes+' bytes'),node('p','Sender: '+(state.peers.find(peer=>peer.id===received.sender)?.label||received.sender)),node('p',received.hash,'code'),button('Save received file',saveReceived,'primary'),button('Clear received file',()=>protocolAction('clearReceived'),'plain'));}
  result.append(receive);return result;
 }
 function view(){
  const result=node('section',undefined,'device-links');result.dataset.deviceLinks='standalone';
  if(!visible||suspended||leaving||leaveError){
   result.append(node('p',leaveError||problem||(suspended?'Connect is paused while Bluefin is in the background.':leaving?'Closing this one-use code…':'This code is closed.'),leaveError?'error':'notice'));
   if(leaveError)result.append(button('Retry closing code',()=>leave(),'primary'));
   return result;
  }
  const group=node('section',undefined,'group');group.append(node('h3','Link this Bluefin'),node('p','Connect this installation directly to another Bluefin device. Each device keeps its own library and accounts.','secondary'));
  const artwork=node('div',undefined,'connect-artwork'),artLabel=node('p','','connect-artwork-label');artLabel.setAttribute('role','status');group.append(artwork,artLabel);
  if(state?.invitation&&Date.now()<state.invitation.expiresAtUnixMs){
   const invite=state.invitation,art=node('img',undefined,'qr qr-large');art.id='bluefin-device-qr';art.alt='One-use Bluefin device link';if(qr)art.src=qr;
   artwork.append(qr?art:logo());artLabel.textContent=qr?'Scan this QR code':'Preparing connection code';
   group.append(node('p','Keep this page open while the other device scans. Expires '+new Date(invite.expiresAtUnixMs).toLocaleTimeString()+'.','secondary'));
   group.append(...(navigator.clipboard?.writeText?[button('Copy invitation',()=>navigator.clipboard.writeText(invite.webLink))]:[]),button('Close this code',()=>act('retire'),'plain'));
   const manual=node('details');manual.open=!navigator.clipboard?.writeText;manual.append(node('summary','Manual connection code'),node('p',invite.code,'code'));group.append(manual);
  }else{
   const label=node('label','Codes expire after'),duration=node('select');
   duration.id='bluefin-device-code-window';label.htmlFor=duration.id;
   for(const [seconds,title] of codeWindows){
    const option=node('option',title);option.value=String(seconds);duration.append(option);
   }
   duration.value=String(lifetimeSeconds);duration.disabled=busy;
   duration.onchange=()=>{
    const chosen=Number(duration.value);
    if(codeWindows.some(([seconds])=>seconds===chosen))lifetimeSeconds=chosen;
   };
   group.append(label,duration);
   const fin=button('',()=>act('issue',{lifetimeSeconds}),'connect-issue');fin.id='bluefin-device-fin';fin.setAttribute('aria-label','Create one-use device link');fin.append(logo());
   artwork.append(fin);artLabel.textContent=busy?'Preparing connection code':'Show my code';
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
   for(const shared of state.resources?.shared??[]){
    songs.append(node('strong',shared.item.title),node('p','Recipient '+shared.recipient,'code'),node('p','Expires '+new Date(shared.expiresAtUnixMs).toLocaleTimeString()+'.','secondary'),
     ...(navigator.clipboard?.writeText?[button('Copy song grant',()=>navigator.clipboard.writeText(shared.code))]:[node('p',shared.code,'code')]),button('Stop sharing',()=>act('peerRevoke',{id:shared.id}),'plain'));
   }
   {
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
  const protocols=protocolsView();if(protocols)result.append(protocols);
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
  let owned=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'status'}),true)));
  if(owned.protocols&&!owned.protocolsSuspended)owned=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'protocolsSuspend'}),true)));
  if(owned.resources?.playing&&stopPeer)await stopPeer(owned.resources.playing.handle);
  for(const shared of owned.resources?.shared??[])await api.webDeviceLinks(JSON.stringify({operation:'peerRevoke',id:shared.id}),true);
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
  })().finally(()=>{leaving=null;signal(true);schedule();});
  return leaving;
 }
 async function suspend(){
  if(closed)return;lifecycle++;needsBackgroundCleanup=true;suspended=true;presentation++;automatic=false;clearTimeout(timer);timer=null;hideInvitation();signal(true);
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
 async resume(){
  const generation=lifecycle;
  let failure;try{if(suspension)await suspension;}catch(error){failure=error;}
  if(closed||generation!==lifecycle)return;if(failure){signal(true);throw failure;}
  await idle();if(closed||generation!==lifecycle)return;
  if(state?.protocolsSuspended&&api){busy=true;try{const next=validate(JSON.parse(await api.webDeviceLinks(JSON.stringify({operation:'protocolsResume'}),true)));if(current()&&generation===lifecycle){state=next;revision++;}}finally{finish();}}
  if(closed||generation!==lifecycle)return;suspended=false;networkChanged=true;if(visible&&!leaveError)await act('status');else{signal(true);schedule();}
 },
 async open(value){
  const display=++presentation;
  if(leaving)await leaving;if(suspension)await suspension;await idle();
  if(closed||display!==presentation)return;
  if(leaveError)throw Error(leaveError);
  if(suspended||document.hidden)return;
  visible=true;if(value)code=value;remember=true;signal();schedule();
 },
 destroy(){closed=true;visible=false;lifecycle++;presentation++;revision++;clearTimeout(timer);appearance?.removeEventListener?.('change',themeChanged);globalThis.removeEventListener?.('online',onNetworkChanged);for(const url of downloads)URL.revokeObjectURL(url);downloads.clear();hideInvitation();code='';songCode='';songPreview=null;selectedFile=null;protocolFile=null;blobCode='';groupCode='';groupPeers.clear();api?.webPeerAudioCancelPending?.();if(api?.webDeviceLinkPageExit)return Promise.resolve(api.webDeviceLinkPageExit());return Promise.resolve();}};

}
globalThis.BluefinTVDeviceLinks={create,validate};
})();

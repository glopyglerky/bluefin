'use strict';
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');

// Run the production controller. The Rust boundary is explicit: these tests
// verify user selection, request ownership and lifecycle, not network delivery.
const source=fs.readFileSync(path.join(__dirname,'../device-links-view.js'),'utf8');
const tvSource=fs.readFileSync(path.join(__dirname,'../../bluefin-smarttv/web/device-links.js'),'utf8');
const id=byte=>byte.repeat(64);
const peers=['a','b','c'].map((byte,index)=>({id:id(byte),certificate:id(String(index+1)),label:'Device '+(index+1)}));
const grants=peers.slice(0,2).map((peer,index)=>({grant:id(String(index+4)),code:'BFB1-GRANT'+index,label:'Owned file',peer:peer.id,bytes:4,expires_ms:Date.now()+60000}));
const protocols=()=>({running:true,starting:false,paused:false,receiving:false,received_bytes:0,error:'',status:null,groups:[],imports:[{hash:id('d'),label:'Owned file',bytes:4}],shares:structuredClone(grants),received:null,max_import_bytes:32768,refresh_required:false,events:[]});
class Element{
 constructor(tag){this.tagName=tag.toUpperCase();this.children=[];this.dataset={};this.attributes={};this.value='';this.text='';this.disabled=false;}
 append(...children){for(const child of children){this.children.push(child);child.parentNode=this;}}
 set textContent(value){this.text=String(value);this.children=[];}
 get textContent(){return this.text+this.children.map(child=>child.textContent||'').join(' ');}
 setAttribute(name,value){this.attributes[name]=String(value);}
 click(){this.clicked=true;this.onclick?.();}
 remove(){this.removed=true;}
 querySelectorAll(selector){const tags=selector.split(',').map(tag=>tag.toUpperCase());return this.children.flatMap(child=>[...(tags.includes(child.tagName)?[child]:[]),...child.querySelectorAll(selector)]);}
 closest(selector){if(selector==='[data-device-links]'){for(let value=this;value;value=value.parentNode)if(value.dataset.deviceLinks)return value;}return null;}
}

test('TV and browser use the same bounded protocol validator and management controls',()=>{
 for(const [start,end]of [['const peerId=','function validate(value)'],[' const protocolAction=',' function view(){']]){
  assert.equal(tvSource.slice(tvSource.indexOf(start),tvSource.indexOf(end)),source.slice(source.indexOf(start),source.indexOf(end)));
 }
});

test('TV keeps protocol ownership while navigating and suspends only for application backgrounding',async()=>{
 const t=fixture('tv');t.state.protocols.groups=[{topic:id('e'),code:'BFG1-'+id('e'),label:'House',peers:[peers[0].id,peers[1].id]}];
 await t.owner.act('status');await t.owner.leave();
 assert.equal(t.state.protocols.running,true);assert.equal(t.state.protocols.shares.length,2);assert.equal(t.calls.some(call=>call.operation==='protocolsSuspend'),false);
 await t.nextTimer();assert.equal(t.calls.at(-1).operation,'status');assert.equal(t.calls.some(call=>call.closed),false);
 await t.owner.suspend();assert.equal(t.state.protocolsSuspended,true);assert.equal(t.state.protocols.running,false);assert.equal(t.state.protocols.paused,false);assert.equal(t.state.protocols.groups.length,1);assert.equal(t.timers.size,0);
 await t.owner.resume();assert.equal(t.state.protocolsSuspended,false);assert.equal(t.state.protocols.running,true);assert.equal(t.state.protocols.paused,false);assert.equal(t.calls.some(call=>call.closed),false);
 assert.equal(t.calls.some(call=>['issue','claim','resume'].includes(call.operation)),false);await t.owner.destroy();
});

test('TV without clipboard still exposes exact group and recipient-bound file codes',async()=>{
 const t=fixture('tv');delete t.context.navigator.clipboard;
 t.state.protocols.groups=[{topic:id('e'),code:'BFG1-'+id('e'),label:'House',peers:[peers[0].id]}];
 await t.owner.act('status');const view=t.owner.view();assert(view.textContent.includes('BFG1-'+id('e')));assert(view.textContent.includes(grants[0].code));await t.owner.destroy();
});
function walk(element){return [element,...element.children.flatMap(walk)];}
function find(root,predicate){const found=walk(root).find(predicate);assert(found,'Expected UI control');return found;}
const input=(root,id)=>find(root,item=>item.id===id);
const button=(root,label)=>find(root,item=>item.tagName==='BUTTON'&&item.textContent===label);
const tick=()=>new Promise(setImmediate);
for(const platform of ['browser','tv','connected library']){
 test(platform+' uses the selected lifetime when it issues a device code',async()=>{
  const t=platform==='connected library'?serverFixture():fixture(platform);
  const initial=t.owner.view();
  const durationID=platform==='connected library'?'bluefin-library-device-code-window':'bluefin-device-code-window';
  const window=input(initial,durationID);
  assert.equal(window.value,'1800');
  assert.deepEqual(window.children.map(option=>[option.value,option.textContent]),[
   ['900','15 minutes'],['1800','30 minutes'],['3600','1 hour'],['7200','2 hours'],
  ]);
  window.value='7200';window.onchange();
  const updated=t.owner.view();
  assert.equal(input(updated,durationID).value,'7200');
  input(updated,'bluefin-device-fin').click();
  await tick();
  const request=t.calls.find(call=>(call.operation||call.action)==='issue');
  assert.equal(request?.lifetimeSeconds,7200);
  await t.owner.destroy();
 });
}
function fixture(variant='browser'){
 const calls=[],timers=new Map(),windowEvents=new Map(),documentEvents=new Map(),copied=[],urls=[],revoked=[];let clock=0,resumeBarrier;
 let state={schema:1,remembered:true,issuing:false,peers:structuredClone(peers),pending:null,resources:{shared:[],playing:null},protocols:protocols()};
 const document={body:new Element('body'),activeElement:null,visibilityState:'visible',createElement:tag=>new Element(tag),addEventListener:(name,fn)=>documentEvents.set(name,fn),removeEventListener:name=>documentEvents.delete(name)};
 class LocalURL extends URL{static createObjectURL(blob){urls.push(blob);return 'blob:test-'+urls.length;}static revokeObjectURL(url){revoked.push(url);}}
 const context=vm.createContext({URL:LocalURL,Date,Map,Set,Uint8Array,Blob,TextEncoder,location:new URL('https://bluefin.test/web/bluefin/'),document,navigator:{clipboard:{writeText:async text=>copied.push(text)}},
  atob:value=>Buffer.from(value,'base64').toString('binary'),btoa:value=>Buffer.from(value,'binary').toString('base64'),
  setTimeout(fn){const id=++clock;timers.set(id,fn);return id;},clearTimeout:id=>timers.delete(id),
  addEventListener:(name,fn)=>windowEvents.set(name,fn),removeEventListener:name=>windowEvents.delete(name)});
 const api={async webDeviceLinks(raw){const request=JSON.parse(raw);calls.push(request);const command=request.command;
  if(request.operation==='protocolsSuspend'){state.protocolsSuspended=true;state.protocols.running=false;state.protocols.shares=[];}
  if(request.operation==='protocolsResume'){if(resumeBarrier)await resumeBarrier;state.protocolsSuspended=false;state.protocols.running=!state.protocols.paused;}
  if(request.operation==='protocols'){
   if(command.action==='revoke')state.protocols.shares=state.protocols.shares.filter(item=>item.grant!==command.grant);
   if(command.action==='groupCreate')state.protocols.groups.push({topic:id('e'),code:'BFG1-'+id('e'),label:command.label,peers:command.peers});
   if(command.action==='groupJoin')state.protocols.groups=state.protocols.groups.map(group=>group.code===command.code?{...group,label:command.label,peers:command.peers}:group);
   if(command.action==='receive')state.protocols.receiving=true;
   if(command.action==='cancelReceive')state.protocols.receiving=false;
   if(command.action==='clearReceived')state.protocols.received=null;
  }
  return JSON.stringify(state);
 },webQrImage:()=> 'data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=',async webDeviceLinkPageExit(){calls.push({closed:true});}};
 vm.runInContext(variant==='tv'?tvSource:source,context);
 const owner=context[variant==='tv'?'BluefinTVDeviceLinks':'BluefinDeviceLinks'].create({engine:async()=>api,changed(){},logo:()=>new Element('svg'),account(){}});
 return {owner,api,context,calls,timers,windowEvents,documentEvents,document,copied,urls,revoked,get state(){return state;},set(value){state=value;},holdResume(value){resumeBarrier=value;},async nextTimer(){const entry=timers.entries().next().value;assert(entry,'Expected scheduled poll');timers.delete(entry[0]);entry[1]();await tick();}};
}

function serverFixture(respond){
 const t=fixture();t.owner.destroy();t.calls.length=0;
 const calls=[];let allowed=true,visible=true;
 const state={state:'linked',peers:peers.map(peer=>({endpoint_id:[...Buffer.from(peer.id,'hex')],certificate_sha256:[...Buffer.from(peer.certificate,'hex')]})),issuing:false,pendingPhase:null,canCancelPending:false,expiresAtUnixMs:null,error:null,protocols:protocols()};
 const owner=t.context.BluefinDeviceLinks.createServer({engine:async()=>t.api,allowed:()=>allowed,visible:()=>visible,changed(){},logo:()=>new Element('svg'),
  request:async body=>{calls.push(structuredClone(body));return respond?respond(body,state):structuredClone(state);}});
 return {...t,owner,calls,state,localCalls:t.calls,allow:value=>{allowed=value;},show:value=>{visible=value;}};
}

test('connected library controls use their server owner and explicit commands without creating a local device',async()=>{
 const t=serverFixture();assert.equal(t.calls.length,0);await t.owner.act('status');let view=t.owner.view();
 assert.equal(view.dataset.deviceLinks,'connected-library');assert.match(view.textContent,/current encrypted account connection/);assert.match(view.textContent,/Administrator access/);
 assert(!/Remember this browser|Share a selected song|Connect a library account/.test(view.textContent));assert.equal(t.localCalls.length,0);
 const name=input(view,'bluefin-notification-name');name.value='Library group';name.oninput();
 const member=find(view,item=>item.type==='checkbox'&&item.value===peers[1].id);member.checked=true;member.onchange();
 name.parentNode.onsubmit({preventDefault(){}});await tick();
 assert.deepEqual(t.calls.at(-1),{action:'protocols',command:{action:'groupCreate',label:'Library group',peers:[peers[1].id]}});
 view=t.owner.view();const recipient=input(view,'bluefin-blob-recipient');assert.equal(recipient.value,'');recipient.value=peers[2].id;recipient.onchange();
 await button(view,'Share file with recipient').onclick();assert.deepEqual(t.calls.at(-1),{action:'protocols',command:{action:'share',hash:id('d'),peer:peers[2].id}});
 await button(find(t.owner.view(),item=>item.dataset.fileGrant===grants[0].grant),'Revoke file grant').onclick();
 assert.deepEqual(t.calls.at(-1),{action:'protocols',command:{action:'revoke',grant:grants[0].grant}});
 await t.owner.act('forget',{id:peers[2].id});assert.deepEqual(t.calls.at(-1),{action:'remove',endpoint:[...Buffer.from(peers[2].id,'hex')]});
 const count=t.calls.length;t.owner.destroy();assert.equal(t.calls.length,count);assert.equal(t.localCalls.length,0);assert.equal(t.timers.size,0);assert.equal(t.owner.snapshot(),null);
});

test('connected library pairing preserves the server code and only cancels an explicitly unconfirmed request',async()=>{
 const t=serverFixture();Object.assign(t.state,{state:'waiting',issuing:true,code:'MC1-LIBRARY',expiresAtUnixMs:Date.now()+60000});
 await t.owner.act('issue');assert.deepEqual(t.calls.at(-1),{action:'issue'});const view=t.owner.view();assert.match(view.textContent,/remains active on the library device/);
 await button(view,'Copy invitation').onclick();assert.deepEqual(t.copied,['https://bluefin.test/web/bluefin/#bluefin-connect=MC1-LIBRARY']);
 await button(view,'Close this code').onclick();assert.deepEqual(t.calls.at(-1),{action:'close'});
 Object.assign(t.state,{state:'linking',issuing:false,code:null,pendingPhase:'preparing',canCancelPending:true});
 await t.owner.act('claim',{code:'MC1-OTHER'});assert.deepEqual(t.calls.at(-1),{action:'claim',code:'MC1-OTHER'});
 await button(t.owner.view(),'Cancel unconfirmed request').onclick();assert.deepEqual(t.calls.at(-1),{action:'cancelPending'});
 Object.assign(t.state,{pendingPhase:'acknowledging',canCancelPending:false,expiresAtUnixMs:Date.now()-1});await t.owner.act('status');
 assert(!/Cancel unconfirmed|Clear expired/.test(t.owner.view().textContent));assert.match(t.owner.view().textContent,/Resume device link/);t.owner.destroy();
});

test('connected library polling stops for held data and editing, and browser network hints do not alter the server route',async()=>{
 const t=serverFixture();await t.owner.act('status');t.windowEvents.get('online')();await t.nextTimer();
 assert.deepEqual(t.calls.at(-1),{action:'status'});assert(!t.calls.some(call=>call.command?.action==='networkChanged'));
 t.document.activeElement=input(t.owner.view(),'bluefin-notification-name');const count=t.calls.length;await t.nextTimer();assert.equal(t.calls.length,count);
 t.document.activeElement=null;t.state.protocols.received={hash:id('d'),sender:peers[0].id,bytes:4,data:'AAH+/w=='};await t.owner.act('status');
 assert.equal(t.timers.size,0);assert.match(t.owner.view().textContent,/Automatic refresh is paused/);await button(t.owner.view(),'Refresh connected device').onclick();assert.equal(t.calls.at(-1).action,'status');assert.equal(t.timers.size,0);
 t.state.protocols.received=null;await t.owner.act('status');assert.equal(t.timers.size,1);t.show(false);await t.nextTimer();assert.equal(t.timers.size,0);t.owner.destroy();
});

test('connected library import is bounded and a late file read cannot cross a closed or replaced account owner',async()=>{
 for(const change of ['closed','replaced']){
  const t=serverFixture();await t.owner.act('status');let release;const bytes=new Promise(resolve=>{release=resolve;});
  const file=input(t.owner.view(),'bluefin-blob-file');file.files=[{name:'private.bin',size:4,arrayBuffer:()=>bytes}];file.onchange();
  const work=button(t.owner.view(),'Import selected file').onclick();await tick();assert.equal(t.calls.length,1);
  if(change==='closed')t.owner.destroy();else t.allow(false);
  release(Uint8Array.from([0,1,254,255]).buffer);await work;
  assert.equal(t.calls.length,1);assert.equal(t.localCalls.length,0);assert.equal(t.timers.size,0);t.owner.destroy();
 }
 const t=serverFixture();await t.owner.act('status');const file=input(t.owner.view(),'bluefin-blob-file');
 file.files=[{name:'maximum.bin',size:32768,arrayBuffer:async()=>new Uint8Array(32768).buffer}];file.onchange();await button(t.owner.view(),'Import selected file').onclick();
 assert.deepEqual(t.calls.at(-1),{action:'protocols',command:{action:'import',label:'maximum.bin',data:Buffer.alloc(32768).toString('base64')}});
 assert(Buffer.byteLength(JSON.stringify(t.calls.at(-1)))<60000);t.owner.destroy();
});

test('connected library rejects malformed server authority and preserves an access error without local fallback',async()=>{
 for(const mutate of [
  value=>{value.peers[0].endpoint_id=[0];},value=>{value.peers.push(value.peers[0]);},
  value=>{value.state='signedIn';},value=>{value.canCancelPending=true;value.pendingPhase='acknowledging';},
  value=>{value.issuing=true;value.code='MC1-WRONG-STATE';value.expiresAtUnixMs=Date.now()+60000;},
  value=>{value.protocols.groups=[{topic:id('e'),code:'BFG1-'+id('e'),label:'Group',peers:[id('f')]}];}
 ]){
  const t=serverFixture();mutate(t.state);await t.owner.act('status');assert.equal(t.owner.snapshot(),null);assert.match(t.owner.view().textContent,/invalid|Invalid/);assert.equal(t.localCalls.length,0);t.owner.destroy();
 }
 const denied=serverFixture(()=>{throw Error('The peer returned HTTP 403. Administrator access is required.');});await denied.owner.act('status');
 assert.match(denied.owner.view().textContent,/403.*Administrator/);assert.equal(denied.calls.length,1);assert.equal(denied.localCalls.length,0);assert.equal(denied.timers.size,0);denied.owner.destroy();
 const strict=serverFixture();await strict.owner.act('status',{accessToken:'not-admitted'});assert.equal(strict.calls.length,0);assert.match(strict.owner.view().textContent,/Invalid connected device command/);strict.owner.destroy();
});

test('a delayed TV foreground receipt cannot undo a newer application suspension',async()=>{
 const t=fixture('tv');await t.owner.act('status');await t.owner.suspend();let release;
 t.holdResume(new Promise(resolve=>{release=resolve;}));const waking=t.owner.resume();await tick();
 assert.equal(t.calls.at(-1).operation,'protocolsResume');const sleeping=t.owner.suspend();release();await Promise.all([waking,sleeping]);
 assert.equal(t.state.protocolsSuspended,true);assert.equal(t.state.protocols.running,false);assert.equal(t.state.protocols.paused,false);assert.equal(t.timers.size,0);
 assert.match(t.owner.view().textContent,/background/);await t.owner.destroy();
});

for(const variant of ['browser','tv']){
test(variant+': notification members are explicitly selected and edits replace only the chosen group roster',async()=>{
 const t=fixture(variant);await t.owner.act('status');let view=t.owner.view();
 const name=input(view,'bluefin-notification-name');name.value='House devices';name.oninput();
 const checkboxes=walk(view).filter(item=>item.type==='checkbox'&&peers.some(peer=>peer.id===item.value));assert.equal(checkboxes.length,3);
 for(const checkbox of checkboxes){assert.equal(checkbox.checked,false);if(checkbox.value!==peers[2].id){checkbox.checked=true;checkbox.onchange();}}
 const form=name.parentNode;form.onsubmit({preventDefault(){}});await tick();
 assert.deepEqual(t.calls.at(-1),{operation:'protocols',command:{action:'groupCreate',label:'House devices',peers:[peers[0].id,peers[1].id]}});
 view=t.owner.view();await button(view,'Edit group members').onclick();view=t.owner.view();
 const remove=find(view,item=>item.type==='checkbox'&&item.value===peers[1].id);remove.checked=false;remove.onchange();
 input(view,'bluefin-notification-name').parentNode.onsubmit({preventDefault(){}});await tick();
 assert.deepEqual(t.calls.at(-1),{operation:'protocols',command:{action:'groupJoin',label:'House devices',peers:[peers[0].id],code:'BFG1-'+id('e')}});
 assert.equal(t.state.protocols.shares.length,2);t.owner.destroy();
});

test(variant+': sharing and revocation address one recipient and grant while sibling grants remain',async()=>{
 const t=fixture(variant);await t.owner.act('status');let view=t.owner.view();
 const recipient=input(view,'bluefin-blob-recipient');assert.equal(recipient.value,'');recipient.value=peers[2].id;recipient.onchange();
 await button(view,'Share file with recipient').onclick();assert.deepEqual(t.calls.at(-1),{operation:'protocols',command:{action:'share',hash:id('d'),peer:peers[2].id}});
 view=t.owner.view();const row=find(view,item=>item.dataset.fileGrant===grants[0].grant);
 await button(row,'Revoke file grant').onclick();assert.deepEqual(t.calls.at(-1),{operation:'protocols',command:{action:'revoke',grant:grants[0].grant}});
 assert.deepEqual(t.state.protocols.shares,[grants[1]]);assert.match(t.owner.view().textContent,/Device 2/);t.owner.destroy();
});

test(variant+': local file import is bounded before reading and sends exact selected bytes only on action',async()=>{
 const t=fixture(variant);await t.owner.act('status');let view=t.owner.view(),read=0;
 let file=input(view,'bluefin-blob-file');file.files=[{name:'four.bin',size:4,async arrayBuffer(){read++;return Uint8Array.from([0,1,254,255]).buffer;}}];file.onchange();
 assert.equal(read,0);assert.equal(t.calls.length,1);view=t.owner.view();await button(view,'Import selected file').onclick();
 assert.equal(read,1);assert.deepEqual(t.calls.at(-1),{operation:'protocols',command:{action:'import',label:'four.bin',data:'AAH+/w=='}});
 view=t.owner.view();file=input(view,'bluefin-blob-file');file.files=[{name:'oversize.bin',size:32769,arrayBuffer(){throw Error('Oversized source must not be read');}}];file.onchange();
 const prior=t.calls.filter(call=>call.command?.action==='import').length;await button(t.owner.view(),'Import selected file').onclick();
 assert.equal(t.calls.filter(call=>call.command?.action==='import').length,prior);assert.match(t.owner.view().textContent,/no larger than 32 KiB/);t.owner.destroy();
});

test(variant+': received data is saved only by a user action, and cancellation and clearing are scoped',async()=>{
 const t=fixture(variant);await t.owner.act('status');let view=t.owner.view();
 const grant=input(view,'bluefin-blob-code');grant.value='BFB1-EXPLICIT';grant.oninput();await button(view,'Receive file').onclick();
 assert.deepEqual(t.calls.at(-1),{operation:'protocols',command:{action:'receive',code:'BFB1-EXPLICIT'}});
 await button(t.owner.view(),'Cancel file receive').onclick();assert.equal(t.state.protocols.receiving,false);
 t.state.protocols.received={hash:id('d'),sender:peers[0].id,data:'AAH+/w==',bytes:4};await t.owner.act('status');view=t.owner.view();assert.equal(t.urls.length,0);
 await button(view,'Save received file').onclick();assert.equal(t.urls.length,1);assert.deepEqual([...new Uint8Array(await t.urls[0].arrayBuffer())],[0,1,254,255]);
 const link=t.document.body.children.at(-1);assert.equal(link.download,'bluefin-'+id('d')+'.bin');assert.equal(link.clicked,true);assert.equal(link.removed,true);
 await button(t.owner.view(),'Clear received file').onclick();assert.equal(t.state.protocols.received,null);assert.equal(t.state.protocols.shares.length,2);
 t.owner.destroy();assert.equal(t.revoked.includes('blob:test-1'),true);
});

test(variant+': network hints are coalesced only for an opened owner and typing is not interrupted by a poll',async()=>{
 const t=fixture(variant);t.windowEvents.get('online')();assert.equal(t.calls.length,0);assert.equal(t.timers.size,0);
 await t.owner.act('status');t.windowEvents.get('online')();t.windowEvents.get('online')();await t.nextTimer();
 assert.equal(t.calls.filter(call=>call.command?.action==='networkChanged').length,1);assert.equal(t.calls.some(call=>['claim','issue','resume'].includes(call.operation)),false);
 const view=t.owner.view();t.document.activeElement=input(view,'bluefin-notification-name');const count=t.calls.length;await t.nextTimer();assert.equal(t.calls.length,count);
 t.document.activeElement=null;await t.nextTimer();assert.equal(t.calls.at(-1).operation,'status');
 t.owner.destroy();assert.equal(t.windowEvents.has('online'),false);assert.equal(t.documentEvents.has('visibilitychange'),false);assert.equal(t.timers.size,0);
});

test(variant+': network response rejects unpaired recipients, unknown group members and mismatched file bounds',()=>{
 const t=fixture(variant),validate=t.context[variant==='tv'?'BluefinTVDeviceLinks':'BluefinDeviceLinks'].validate;assert.equal(validate(t.state),t.state);
 for(const mutate of [
  value=>{value.protocols.groups=[{topic:id('e'),code:'BFG1-'+id('e'),label:'Group',peers:[id('f')]}];},
  value=>{value.protocols.shares[0].peer=id('f');},
  value=>{value.protocols.received={hash:id('d'),sender:peers[0].id,bytes:5,data:'AAH+/w=='};},
  value=>{value.protocols.received_bytes=4*1024*1024+1;}
 ]){const value=structuredClone(t.state);mutate(value);assert.throws(()=>validate(value),/Invalid/);}
 const value=structuredClone(t.state);value.protocols.received={hash:id('d'),sender:peers[0].id,bytes:4*1024*1024,data:Buffer.alloc(4*1024*1024).toString('base64')};assert.equal(validate(value),value);t.owner.destroy();
});

}


test('browser connect discloses receive and management without creating a device',async()=>{
 const t=fixture();let view=t.owner.view();
 assert.equal(t.calls.length,0);
 const receive=input(view,'bluefin-device-receive'),management=input(view,'bluefin-device-management');
 assert.equal(receive.tagName,'DETAILS');assert.equal(receive.open,false);assert.equal(management.open,false);
 assert.equal(input(view,'bluefin-device-receive-toggle').tagName,'SUMMARY');
 assert.equal(input(view,'bluefin-device-fin').attributes['aria-label'],'Show my code');
 assert(button(view,'Connect a library account'));
 const remember=input(view,'bluefin-device-remember');remember.checked=false;remember.onchange();
 receive.open=true;management.open=true;
 const code=input(view,'bluefin-device-code');code.value='MC1-DRAFT';code.oninput();
 t.owner.open(undefined,true);view=t.owner.view();
 assert.equal(input(view,'bluefin-device-remember').checked,false);
 assert.equal(input(view,'bluefin-device-receive').open,true);assert.equal(input(view,'bluefin-device-management').open,true);
 assert.equal(input(view,'bluefin-device-code').value,'MC1-DRAFT');assert.equal(t.calls.length,0);
 input(view,'bluefin-device-receive').open=false;
 assert.equal(input(t.owner.view(),'bluefin-device-receive').open,false);
 t.owner.destroy();
});

test('browser connect retains failed input and exposes saved request recovery outside disclosure',async()=>{
 const t=fixture();let fail=true;
 t.api.webDeviceLinks=async raw=>{const request=JSON.parse(raw);t.calls.push(request);if(request.operation==='claim'&&fail)throw Error('Synthetic offline');return JSON.stringify(t.state);};
 let view=t.owner.view();input(view,'bluefin-device-receive').open=true;
 let code=input(view,'bluefin-device-code');code.value='MC1-RETRY';code.oninput();code.parentNode.onsubmit({preventDefault(){}});await tick();
 view=t.owner.view();assert.equal(input(view,'bluefin-device-code').value,'MC1-RETRY');assert.equal(input(view,'bluefin-device-receive').open,true);assert.match(view.textContent,/Synthetic offline/);
 t.state.pending={phase:'confirming',expiresAtUnixMs:Date.now()-1};await t.owner.act('status');view=t.owner.view();
 assert.equal(button(view,'Resume device link').parentNode.tagName,'SECTION');assert(button(view,'Clear expired request'));
 assert(!walk(view).some(item=>item.id==='bluefin-device-code'));
 t.state.pending=null;fail=false;await t.owner.act('status');view=t.owner.view();
 assert.equal(input(view,'bluefin-device-code').value,'MC1-RETRY');assert.equal(input(view,'bluefin-device-receive').open,true);
 await t.owner.act('claim',{code:'MC1-RETRY'});assert.equal(input(t.owner.view(),'bluefin-device-code').value,'');
 t.owner.destroy();
});

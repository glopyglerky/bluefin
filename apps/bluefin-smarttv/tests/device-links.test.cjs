'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm'),fs=require('node:fs'),path=require('node:path');
const source=fs.readFileSync(path.join(__dirname,'../web/device-links.js'),'utf8');
class Element{
 constructor(tag){this.tagName=tag.toUpperCase();this.children=[];this.dataset={};this.attributes={};this.text='';this.disabled=false;this.value='';}
 append(...children){for(const child of children){this.children.push(child);child.parentNode=this;}}
 set textContent(value){this.text=String(value);this.children=[];}get textContent(){return this.text+this.children.map(c=>c.textContent||'').join(' ');}
 setAttribute(k,v){this.attributes[k]=v;}querySelectorAll(selector){const tags=selector.split(',').map(x=>x.toUpperCase());return this.children.flatMap(c=>[...(tags.includes(c.tagName)?[c]:[]),...c.querySelectorAll(selector)]);}
}
function fixture(){
 const calls=[],timers=new Map();let index=0,reply,qrCalls=[],state={schema:1,remembered:true,issuing:false,peers:[],pending:null,resources:{shared:[],playing:null}};
 const context=vm.createContext({URL,Date,Map,Set,Uint8Array,location:new URL('file:///apps/bluefin/index.html'),navigator:{},
  setTimeout(fn){const id=++index;timers.set(id,fn);return id;},clearTimeout(id){timers.delete(id);},
  document:{createElement:tag=>new Element(tag)},});
 const api={async webDeviceLinks(raw,remember){const request=JSON.parse(raw);calls.push({request,remember});if(reply)return reply(request);return JSON.stringify(state);},
  webQrImage(code,theme,format){qrCalls.push({code,theme,format});return 'data:image/svg+xml;base64,PHN2Zy8+';},
  webPeerAudioCancelPending(){},async webDeviceLinkPageExit(){calls.push({closed:true});}};
 vm.runInContext(source,context);
 const owner=context.BluefinTVDeviceLinks.create({engine:async()=>api,logo:()=>new Element('picture'),account(){calls.push({account:true});},changed(){}});
 return {owner,calls,context,timers,qrCalls,set(value){state=value;},get state(){return state;},reply(fn){reply=fn;}};
}
const invite=n=>({code:'MC1-'+n,webLink:'bluefin://connect/MC1-'+n,expiresAtUnixMs:Date.now()+60000,singleUse:true});
test('TV fin shows the original QR once, returns to the logo when used, and issues a fresh code only on the next action',async()=>{
 const t=fixture();let issue=0;
 t.reply(request=>{
  if(request.operation==='issue')t.set({...t.state,issuing:true,invitation:invite('CODE'+ ++issue)});
  return JSON.stringify(t.state);
 });
 await t.owner.act('issue');assert.match(t.owner.view().textContent,/Keep this page open/);assert.equal(t.qrCalls.length,1);
 await t.owner.act('status');assert.equal(issue,1);assert.equal(t.qrCalls.length,1);
 t.set({...t.state,issuing:false,invitation:null,peers:[{id:'a'.repeat(64),certificate:'b'.repeat(64),label:'Linked device'}]});
 await t.owner.act('status');
 assert(t.owner.view().querySelectorAll('button').some(x=>x.id==='bluefin-device-fin'));
 assert.equal(issue,1);await t.owner.act('issue');assert.equal(issue,2);
 assert(t.calls.filter(x=>x.request).every(x=>x.remember===true));
 await t.owner.destroy();assert.equal(t.timers.size,0);
});
test('TV uncertain claims retain the same saved request and never replace it with another issue',async()=>{
 const t=fixture();t.reply(request=>{
  if(request.operation==='claim'){t.set({...t.state,pending:{phase:'confirming',expiresAtUnixMs:Date.now()+60000}});throw Error('Uncertain transport result');}
  if(request.operation==='resume')t.set({...t.state,pending:null,peers:[{id:'a'.repeat(64),certificate:'b'.repeat(64),label:'Peer'}]});
  return JSON.stringify(t.state);
 });
 await t.owner.act('claim',{code:'MC1-UNCERTAIN'});
 assert.match(t.owner.view().textContent,/Resume device link/);
 assert.equal(t.calls.filter(x=>x.request?.operation==='claim').length,1);
 assert.equal(t.calls.some(x=>x.request?.operation==='issue'),false);
 await t.owner.act('resume');assert.equal(t.owner.snapshot().pending,null);
 await t.owner.destroy();
});
test('TV suspension seals the current invitation and preserves a pending journal without automatic claim replay',async()=>{
 const t=fixture();t.set({...t.state,invitation:invite('OLD'),pending:{phase:'acknowledging',expiresAtUnixMs:Date.now()+60000}});
 t.reply(request=>{if(request.operation==='retire')t.set({...t.state,issuing:false,invitation:null});return JSON.stringify(t.state);});
 await t.owner.act('status');await t.owner.suspend();
 assert.equal(t.owner.snapshot().pending.phase,'acknowledging');assert.equal(t.timers.size,0);
 await t.owner.act('issue');assert.equal(t.calls.some(x=>x.request?.operation==='issue'),false);
 await t.owner.resume();assert.equal(t.calls.some(x=>x.request?.operation==='resume'),false);
 await t.owner.destroy();
});
test('TV invitation rendering refuses an account URL or a different packaged scheme authority',()=>{
 const t=fixture(),valid={...t.state,invitation:invite('EXACT')};
 assert.equal(t.context.BluefinTVDeviceLinks.validate(valid),valid);
 for(const webLink of ['http://example.test/#bluefin-connect=MC1-EXACT','bluefin://elsewhere/MC1-EXACT','bluefin://connect/MC1-OTHER','file:///apps/index.html#bluefin-connect=MC1-EXACT']){
  assert.throws(()=>t.context.BluefinTVDeviceLinks.validate({...valid,invitation:{...valid.invitation,webLink}}),/Invalid standalone/);
 }
});

const tick=()=>new Promise(setImmediate);
test('leaving during an in-flight issue hides presentation and retires that exact issuer before a rapid reopen',async()=>{
 const t=fixture();let finishIssue;const issued=new Promise(resolve=>{finishIssue=resolve;});
 t.reply(async request=>{
  if(request.operation==='issue'){await issued;t.set({...t.state,issuing:true,invitation:invite('LATE')});}
  if(request.operation==='retire')t.set({...t.state,issuing:false,invitation:null});
  return JSON.stringify(t.state);
 });
 const creating=t.owner.act('issue');await tick();
 const leaving=t.owner.leave(),reopening=t.owner.open();let left=false;leaving.then(()=>{left=true;});
 assert.equal(t.owner.view().querySelectorAll('img').length,0);assert.equal(t.timers.size,0);
 await tick();assert.equal(left,false);
 finishIssue();await Promise.all([creating,leaving,reopening]);
 assert.equal(t.owner.snapshot().invitation,null);assert.equal(t.qrCalls.length,0);
 assert.deepEqual(t.calls.filter(x=>x.request).map(x=>x.request.operation),['issue','retire']);
 await t.owner.act('status');assert.equal(t.calls.filter(x=>x.request?.operation==='issue').length,1);
 await t.owner.destroy();
});
test('panel navigation preserves the saved claim and explicit shared resource while retiring only the invitation',async()=>{
 const t=fixture(),shared={id:'c'.repeat(32),recipient:'a'.repeat(64),item:{id:'d'.repeat(64),title:'Owned song',byteLength:512},code:'BFM1-EXACT',expiresAtUnixMs:Date.now()+60000};
 t.set({...t.state,pending:{phase:'acknowledging',expiresAtUnixMs:Date.now()+60000},resources:{shared:[shared],playing:null}});
 await t.owner.act('status');await t.owner.leave();
 assert.equal(t.owner.snapshot().pending.phase,'acknowledging');assert.equal(t.owner.snapshot().resources.shared[0].id,shared.id);
 assert.deepEqual(t.calls.filter(x=>x.request).map(x=>x.request.operation),['status','retire']);
 assert.equal(t.timers.size,0);await t.owner.open();await t.owner.act('status');
 assert.equal(t.calls.some(x=>['issue','resume','peerRevoke','peerClose'].includes(x.request?.operation)),false);
 await t.owner.destroy();
});
test('a sealed issuer keeps navigation pending until the shared owner acknowledges final retirement',async()=>{
 const t=fixture();let closing=false,receipt=false;
 t.reply(request=>{
  if(request.operation==='retire')closing=true;
  t.set({...t.state,issuing:closing&&!receipt,invitation:null,...(closing&&!receipt?{hostState:'waitingForReceipt'}:{hostState:undefined})});
  return JSON.stringify(t.state);
 });
 await t.owner.act('status');
 let done=false;const leaving=t.owner.leave().then(()=>{done=true;});
 await tick();assert.equal(done,false);assert.equal(t.owner.view().querySelectorAll('img').length,0);
 receipt=true;
 const timer=t.timers.entries().next().value;assert(timer);t.timers.delete(timer[0]);timer[1]();
 await leaving;assert.equal(done,true);assert.equal(t.owner.snapshot().issuing,false);
 assert.deepEqual(t.calls.filter(x=>x.request).map(x=>x.request.operation),['status','retire','status']);
 await t.owner.destroy();
});
test('failed retirement remains visible and blocks all new issues until an explicit closing retry succeeds',async()=>{
 const t=fixture();let allowed=false;
 t.reply(request=>{if(request.operation==='retire'&&!allowed)throw Error('Receipt transport failed');return JSON.stringify(t.state);});
 await t.owner.act('status');await assert.rejects(t.owner.leave(),/Receipt/);
 assert.match(t.owner.view().textContent,/Retry closing/);await assert.rejects(t.owner.open(),/Retry closing/);
 await t.owner.act('issue');assert.equal(t.calls.some(x=>x.request?.operation==='issue'),false);
 allowed=true;await t.owner.leave();await t.owner.open();await t.owner.act('status');
 assert.equal(t.calls.some(x=>x.request?.operation==='issue'),false);await t.owner.destroy();
});
test('peer removal remote focus is keyed to the exact fingerprint across status reordering',async()=>{
 const t=fixture(),first={id:'a'.repeat(64),certificate:'c'.repeat(64),label:'Phone'},second={id:'b'.repeat(64),certificate:'d'.repeat(64),label:'TV'};
 t.set({...t.state,peers:[first,second]});await t.owner.act('status');
 const before=t.owner.view().querySelectorAll('button').filter(x=>x.textContent==='Remove link').map(x=>x.dataset.deviceFocus);
 t.set({...t.state,peers:[second,first]});await t.owner.act('status');
 const after=t.owner.view().querySelectorAll('button').filter(x=>x.textContent==='Remove link').map(x=>x.dataset.deviceFocus);
 assert.deepEqual(before,['peer|'+first.id+'|forget','peer|'+second.id+'|forget']);assert.deepEqual(after,[before[1],before[0]]);
 await t.owner.destroy();
});

test('a failed background revoke cannot be cleared by panel navigation without retrying the same resource cleanup',async()=>{
 const t=fixture(),shared={id:'c'.repeat(32),recipient:'a'.repeat(64),item:{id:'d'.repeat(64),title:'Owned song',byteLength:512},code:'BFM1-EXACT',expiresAtUnixMs:Date.now()+60000};
 let allowed=false;
 t.set({...t.state,resources:{shared:[shared],playing:null}});
 t.reply(request=>{
  if(request.operation==='peerRevoke'){
   if(!allowed)throw Error('Resource retirement pending');
   t.set({...t.state,resources:{shared:[],playing:null}});
  }
  return JSON.stringify(t.state);
 });
 await t.owner.act('status');await assert.rejects(t.owner.suspend(),/Resource retirement/);
 await t.owner.resume();await assert.rejects(t.owner.leave(),/Resource retirement/);
 assert.equal(t.calls.some(x=>x.request?.operation==='issue'),false);
 allowed=true;await t.owner.leave();await t.owner.open();await t.owner.act('status');
 assert.equal(t.owner.snapshot().resources.shared.length,0);
 assert.equal(t.calls.filter(x=>x.request?.operation==='peerRevoke').length,3);
 await t.owner.destroy();
});

test('several peer shares remain individually manageable while another file can be selected',async()=>{
 const t=fixture(),peers=['a','b'].map(value=>({id:value.repeat(64),certificate:'e'.repeat(64),label:'Device '+value}));
 const grants=peers.map((peer,index)=>({id:String(index+1).repeat(32),recipient:peer.id,
  item:{id:'d'.repeat(64),title:'Song '+index,byteLength:512},code:'BFM1-GRANT'+index,expiresAtUnixMs:Date.now()+60000}));
 t.set({...t.state,peers,resources:{shared:grants,playing:null}});
 t.reply(request=>{
  if(request.operation==='peerRevoke')t.set({...t.state,resources:{...t.state.resources,
   shared:t.state.resources.shared.filter(grant=>grant.id!==request.id)}});
  return JSON.stringify(t.state);
 });
 await t.owner.act('status');
 const controls=t.owner.view().querySelectorAll('button');
 assert.equal(controls.filter(button=>button.textContent==='Stop sharing').length,2);
 assert(controls.some(button=>button.textContent==='Share selected song'));
 await controls.find(button=>button.textContent==='Stop sharing').onclick();
 assert.equal(t.owner.snapshot().resources.shared.length,1);
 assert.equal(t.owner.snapshot().resources.shared[0].recipient,peers[1].id);
 assert.equal(t.calls.filter(call=>call.request?.operation==='peerRevoke').length,1);
 await t.owner.destroy();
});

test('shared resource lists reject duplicate grants and excessive entries',()=>{
 const t=fixture(),grant={id:'c'.repeat(32),recipient:'a'.repeat(64),
  item:{id:'d'.repeat(64),title:'Song',byteLength:512},code:'BFM1-GRANT',expiresAtUnixMs:Date.now()+60000};
 for(const shared of [[grant,grant],Array.from({length:65},(_,index)=>({...grant,id:index.toString(16).padStart(32,'0')}))]){
  assert.throws(()=>t.context.BluefinTVDeviceLinks.validate({...t.state,resources:{shared,playing:null}}),/Invalid shared song grant/);
 }
});

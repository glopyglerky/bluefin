'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm'),fs=require('node:fs'),path=require('node:path');
const app=fs.readFileSync(path.join(__dirname,'../web/app.js'),'utf8');
const view=fs.readFileSync(path.join(__dirname,'../web/device-links.js'),'utf8');
const tick=()=>new Promise(setImmediate);
async function until(check){for(let i=0;i<100;i++){if(check())return;await tick();}throw Error('Expected TV UI transition.');}
function fixture(options={}){
 let document,issue=0,peerActive=false,stopBarrier=null,issueBarrier=null,savedAccount=null,engineLoads=0;const nodes=new Map(),requests=[],calls=[],timers=new Map(),events={},listeners={};
 const owner={kind:'connected',handle:'bluefin-mesh-v1:'+'a'.repeat(64),user:'a'.repeat(32)};
 let journal={schema:1,remembered:true,issuing:false,peers:[],pending:null,resources:{shared:[],playing:null}};let serial=0;
 class Element{
  constructor(tag){this.tagName=tag.toUpperCase();this.children=[];this.dataset={};this.style={};this.attributes={};this.value='';this.text='';this.disabled=false;this.hidden=false;
   this.classList={add(){},remove(){},toggle(){}};}
  appendChild(child){if(child.parentNode)child.remove();this.children.push(child);child.parentNode=this;return child;}append(...xs){for(const x of xs)this.appendChild(x);}
  set textContent(x){this.text=String(x);this.children=[];}get textContent(){return this.text+this.children.map(x=>x.textContent||'').join(' ');}
  get firstChild(){return this.children[0];}get lastChild(){return this.children.at(-1);}
  setAttribute(k,v){this.attributes[k]=String(v);}removeAttribute(k){delete this.attributes[k];}getAttribute(k){return this.attributes[k];}
  addEventListener(){}removeEventListener(){}focus(){document.activeElement=this;}scrollIntoView(){}
  contains(x){return this===x||this.children.some(c=>c.contains(x));}
  remove(){if(this.parentNode)this.parentNode.children=this.parentNode.children.filter(x=>x!==this);this.parentNode=null;}
  querySelectorAll(selector){const matches=element=>selector.split(',').some(q=>q==='[data-device-focus]'?element.dataset.deviceFocus!==undefined:
   q[0]==='.'?element.className===q.slice(1):q[0]==='#'?element.id===q.slice(1):element.tagName===q.toUpperCase());
   return this.children.flatMap(c=>[...(matches(c)?[c]:[]),...c.querySelectorAll(selector)]);}
  querySelector(q){return this.querySelectorAll(q)[0]||null;}
 }
 const node=id=>{if(!nodes.has(id)){const value=new Element('div');value.id=id;nodes.set(id,value);}return nodes.get(id);};
 document={hidden:!!options.hidden,baseURI:'https://tv.example.test/app/index.html',body:new Element('body'),activeElement:new Element('button'),
  getElementById:node,createElement:tag=>new Element(tag),createDocumentFragment:()=>new Element('fragment'),
  querySelector:()=>new Element('button'),querySelectorAll:()=>[],addEventListener:(name,fn)=>{listeners[name]=fn;}};
 const panel=new Element('section');panel.className='signin';node('content').appendChild(panel);document.body.appendChild(node('content'));
 const context=vm.createContext({URL,Response,AbortController,Uint8Array,Map,Set,document,location:new URL(document.baseURI),
  setTimeout(fn){const id=++serial;timers.set(id,fn);return id;},clearTimeout(id){timers.delete(id);},setInterval(){},clearInterval(){},
  localStorage:{getItem(){throw Error('Unavailable');}},navigator:{},getComputedStyle:()=>({visibility:'visible'}),
  fetch:async()=>{throw Error('The account fixture must not open an HTTP connection.');}});
 context.window=context;context.scrollY=0;context.scrollTo=()=>{};context.addEventListener=(name,fn)=>{events[name]=fn;};
 context.BluefinPolicy={load:()=>options.policyReady||Promise.resolve(),apply:input=>input.op==='publicLive'?[]:{}};
 context.BluefinPlatform={name:'Fixture TV',init(){},stop(){calls.push({platformStop:true});},position:()=>({position:0,duration:0}),exit(){}};
 context.BluefinPublic={create:()=>({cancel(){},client:{cancel(){}},open(kind,host){calls.push({publicOpen:kind});host.appendChild(new Element('p'));return Promise.resolve();}})};
 const api={async webDeviceLinks(raw){const request=JSON.parse(raw);calls.push(request);
   if(request.operation==='issue'&&issueBarrier)await issueBarrier;
   if(request.operation==='issue')journal={...journal,issuing:true,invitation:{code:'MC1-CODE'+ ++issue,webLink:document.baseURI+'#bluefin-connect=MC1-CODE'+issue,singleUse:true,expiresAtUnixMs:Date.now()+60000}};
   if(request.operation==='retire')journal={...journal,issuing:false,invitation:null};return JSON.stringify(journal);},
  webQrImage:()=> 'data:image/svg+xml;base64,PHN2Zy8+',webPeerAudioCancelPending(){},
  async webDeviceLinkPageExit(){calls.push({pageExit:true});},
  async webTVAccount(raw){
   const command=JSON.parse(raw);calls.push({account:command});let value=null;
   if(command.op==='begin')value=savedAccount=owner;
   else if(command.op==='resume')value=savedAccount||{kind:'empty'};
   else if(command.op==='discard'||command.op==='logout'){savedAccount=null;value={kind:'empty'};}
   else if(command.op==='request'){
    assert.equal(command.handle,savedAccount?.handle);requests.push(command);
    value=command.path==='Bluefin/TV/v1'?{version:1,mediaLease:true}:command.path.includes('Recommendations')?{recommendations:[]}:{Items:[]};
   }
   return JSON.stringify(value);
  },webTVAccountCancel(){calls.push({cancelAccountJobs:true});}};
 vm.runInContext(fs.readFileSync(path.join(__dirname,'../web/account-client.js'),'utf8'),context);
 context.BluefinTVDeviceEngine={load:async()=>{engineLoads++;await options.engineReady;return api;}};vm.runInContext(view,context);
 context.BluefinTVPeerAudio={create:()=>({
  async play(_code,current){assert(current());peerActive=true;return {item:{title:'Shared fixture song'},issuer:'a'.repeat(64)};},
  async stop(){calls.push({peerStop:true});if(stopBarrier)await stopBarrier;peerActive=false;},
  active:()=>peerActive,position:()=>({position:4,duration:120}),tracks:()=>[],pause(){},seek(){},
 })};
 const hook="globalThis.testTV={show,connect:connectionScreen,playPeer:playPeerSong,connectAccount:async code=>acceptAccount(await accountClient.begin(code)),stop,account:()=>token,view:()=>viewName};}());";
 assert(app.match(/\}\(\)\);\s*$/));vm.runInContext(app.replace(/\}\(\)\);\s*$/,hook),context);
 return {context,document,nodes,requests,calls,timers,events,listeners,panel,owner,
  journal:()=>journal,setJournal:value=>{journal=value;},blockStop:value=>{stopBarrier=value;},blockIssue:value=>{issueBarrier=value;},get issues(){return issue;},get engineLoads(){return engineLoads;}};
}
test('delayed TV startup does not resume a library after the page is hidden or retired',async()=>{
 for(const state of ['hidden','pagehide','initially-hidden']){
  let ready;const policyReady=new Promise(resolve=>{ready=resolve;});
  const t=fixture({policyReady,hidden:state==='initially-hidden'});
  if(state==='hidden'){t.document.hidden=true;t.listeners.visibilitychange();}
  if(state==='pagehide')t.events.pagehide();
  ready();await tick();await tick();
  assert.equal(t.calls.filter(call=>call.account?.op==='resume').length,0,state);
  assert.equal(t.requests.length,0,state);assert.equal(t.context.testTV.account(),'');
  if(state!=='pagehide'){
   t.document.hidden=false;t.listeners.visibilitychange();
   await until(()=>t.calls.some(call=>call.account?.op==='resume'));
   assert.equal(t.calls.filter(call=>call.account?.op==='resume').length,1);
  }
 }
});
test('a suspended lazy engine load cannot reopen the native account when it completes',async()=>{
 let ready;const engineReady=new Promise(resolve=>{ready=resolve;});
 const t=fixture({engineReady});await until(()=>t.engineLoads>0);
 t.document.hidden=true;t.listeners.visibilitychange();ready();
 await until(()=>t.calls.some(call=>call.account?.op==='suspend'));await tick();
 assert.equal(t.calls.filter(call=>call.account?.op==='resume').length,0);
 assert.equal(t.requests.length,0);assert.equal(t.context.testTV.account(),'');
 t.document.hidden=false;t.listeners.visibilitychange();
 await until(()=>t.calls.some(call=>call.account?.op==='resume'));
 assert.equal(t.calls.filter(call=>call.account?.op==='resume').length,1);
});
test('account publication after decoder retirement cannot revive a suspended owner',async()=>{
 const t=fixture();await tick();await t.context.testTV.playPeer('BFM1-fixture');
 let release;t.blockStop(new Promise(resolve=>{release=resolve;}));
 const stopped=t.calls.filter(call=>call.peerStop).length;
 const connecting=t.context.testTV.connectAccount('MC1-DELAYED-PUBLICATION');
 await until(()=>t.calls.filter(call=>call.peerStop).length>stopped);
 t.document.hidden=true;t.listeners.visibilitychange();
 await until(()=>t.calls.some(call=>call.account?.op==='suspend'));release();await connecting;await tick();
 assert.equal(t.context.testTV.account(),'');assert.equal(t.requests.length,0);
});
test('TV main fin issues the standalone QR without account traffic and manual account setup remains separate',async()=>{
 const t=fixture();await tick();t.nodes.get('deviceConnect').onclick();
 await until(()=>t.issues===1&&t.nodes.get('content').querySelector('#bluefin-device-qr'));
 assert.equal(t.context.testTV.view(),'connect');assert.equal(t.requests.length,0);
 const account=t.nodes.get('content').querySelectorAll('button').find(x=>x.textContent==='Connect a library account');assert(account);await account.onclick();
 assert.equal(t.context.testTV.view(),'account');assert(t.nodes.get('content').contains(t.panel));assert.equal(t.issues,1);assert.equal(t.requests.length,0);
 t.events.pagehide();await tick();
});
test('TV consumed invitation returns to the fin and waits for the next explicit logo action',async()=>{
 const t=fixture();await tick();t.nodes.get('deviceConnect').onclick();await until(()=>t.issues===1&&!t.nodes.get('content').textContent.includes('Connecting…'));
 t.setJournal({...t.journal(),issuing:false,invitation:null,peers:[{id:'a'.repeat(64),certificate:'b'.repeat(64),label:'Linked phone'}]});
 await t.context.testTV.connect();assert(t.nodes.get('content').querySelector('#bluefin-device-fin'));assert.equal(t.issues,1);
 t.nodes.get('deviceConnect').onclick();await until(()=>t.issues===2);assert.equal(t.requests.length,0);t.events.pagehide();await tick();
});
test('TV account activation waits for peer playback retirement before publishing the captured owner',async()=>{
 const t=fixture();await tick();await t.context.testTV.playPeer('BFM1-fixture');let release;
 t.blockStop(new Promise(resolve=>{release=resolve;}));
 const signing=t.context.testTV.connectAccount('MC1-COMPLETE-FIXTURE-CODE');
 await tick();assert.equal(t.context.testTV.account(),'');assert.equal(t.requests.length,0);
 release();await signing;assert.equal(t.context.testTV.account(),t.owner.handle);
 assert(t.requests.length>0);assert(t.requests.every(command=>command.handle===t.owner.handle));
 assert.deepEqual(t.calls.find(call=>call.account?.op==='begin').account,{op:'begin',code:'MC1-COMPLETE-FIXTURE-CODE'});
 assert(t.requests.every(command=>!('url'in command)&&!('token'in command)&&!('Authorization'in command)));
 t.blockStop(null);t.events.pagehide();await tick();
});
test('TV background retirement ends the displayed invitation without silently issuing on return',async()=>{
 const t=fixture();await tick();t.nodes.get('deviceConnect').onclick();await until(()=>t.issues===1&&!t.nodes.get('content').textContent.includes('Connecting…'));
 t.document.hidden=true;t.listeners.visibilitychange();assert.equal(t.nodes.get('content').querySelector('#bluefin-device-qr'),null);await until(()=>t.calls.some(x=>x.operation==='retire'));
 t.document.hidden=false;t.listeners.visibilitychange();await tick();assert.equal(t.issues,1);assert.equal(t.journal().invitation,null);
 t.events.pagehide();await tick();assert(t.calls.some(x=>x.pageExit));assert.equal(t.requests.length,0);
});

test('actual TV navigation waits for late issue retirement and a newer Connect intent wins without reissue',async()=>{
 const t=fixture();await tick();let resolveIssue;const barrier=new Promise(resolve=>{resolveIssue=resolve;});
 t.blockIssue(barrier);
 t.nodes.get('deviceConnect').onclick();await until(()=>t.calls.some(x=>x.operation==='issue'));
 const leaving=t.context.testTV.show('home');await tick();
 assert.equal(t.nodes.get('content').querySelector('#bluefin-device-qr'),null);
 const reopened=t.context.testTV.show('connect');resolveIssue();await Promise.all([leaving,reopened]);
 assert.equal(t.context.testTV.view(),'connect');assert.equal(t.issues,1);assert.equal(t.journal().invitation,null);
 assert.equal(t.calls.filter(x=>x.operation==='retire').length,1);
 assert(t.nodes.get('content').querySelector('#bluefin-device-fin'));
 t.events.pagehide();await tick();
});
test('Home navigation retires the displayed code without stopping an explicitly playing peer resource',async()=>{
 const t=fixture();await tick();await t.context.testTV.playPeer('BFM1-fixture');
 await t.context.testTV.show('connect');await t.context.testTV.connect();
 const stopped=t.calls.filter(x=>x.peerStop).length;
 await t.context.testTV.show('home');
 assert.equal(t.calls.filter(x=>x.peerStop).length,stopped);assert.equal(t.context.testTV.view(),'home');
 assert(t.calls.some(x=>x.operation==='retire'));
 t.events.pagehide();await tick();
});

test('signed-in Free TV keeps its public channel route while retiring a visible Connect invitation',async()=>{
 const t=fixture();await tick();
 await t.context.testTV.connectAccount('MC1-LIBRARY-FIXTURE-CODE');
 t.nodes.get('deviceConnect').onclick();await until(()=>t.issues===1&&t.nodes.get('content').querySelector('#bluefin-device-qr'));
 const requested=t.requests.length;
 t.nodes.get('freeTV').onclick();
 assert.equal(t.nodes.get('content').querySelector('#bluefin-device-qr'),null);
 await until(()=>t.context.testTV.view()==='freeTV'&&t.calls.some(x=>x.publicOpen==='directory'));
 assert.equal(t.context.testTV.account(),t.owner.handle);
 assert.match(t.nodes.get('content').textContent,/Public channels play directly from the broadcaster/);
 assert.equal(t.requests.length,requested);
 assert.equal(t.calls.filter(x=>x.operation==='retire').length,1);
 t.events.pagehide();await tick();
});

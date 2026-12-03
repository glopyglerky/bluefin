import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import {readFileSync} from 'node:fs';

const source=readFileSync(new URL('../src/handlers/bluefin_account_web/settings.js',import.meta.url),'utf8');
const code='BR1-EXAMPLE';
function element(){return {hidden:true,disabled:false,value:'',checked:false,textContent:'',handlers:new Map(),children:[],
 addEventListener(name,handler){this.handlers.set(name,handler);},
 append(...items){this.children.push(...items);},replaceChildren(...items){this.children=items;},
 removeAttribute(name){delete this[name];},setAttribute(name,value){this[name]=value;}};}
async function page({preview,request}={}){
 const ids=['login','settings','status','mesh','logout','connection','connection-code','connection-image','save-image','connection-status','connection-window',
 'connection-details','signup-requests','login-code','signup-code','refresh-requests','copy-code','device-request','device-request-code','device-request-image',
 'device-request-preview','device-request-name','device-request-expiry','approve-device','cancel-device-request'];
 const nodes=Object.fromEntries(ids.map(id=>[id,element()]));
 nodes['connection-window'].value='1800';
 const fields={username:element(),password:element(),allowSignups:element(),meshSignupApproval:element()};
 for(const name of ['login','settings']){
  nodes[name].elements={namedItem:key=>fields[key]};nodes[name].querySelector=()=>element();
  nodes[name].reset=()=>{fields.username.value='';fields.password.value='';};
 }
 let now=2_000_000,session=0,timer=0;
 const timers=new Map(),calls=[],revoked=[];
 const DefaultDate=Date;
 class Clock extends DefaultDate {constructor(...args){super(...(args.length?args:[now]));}static now(){return now;}}
 class PageURL extends URL {static createObjectURL(){return 'blob:fixture/'+(++timer);}static revokeObjectURL(value){revoked.push(value);}}
 const context=vm.createContext({document:{querySelector:value=>nodes[value.slice(1)],createElement:()=>element()},
  location:{protocol:'https:',pathname:'/Bluefin/Accounts/Admin'},crypto:{randomUUID:()=> 'fixture-browser',getRandomValues:value=>{for(let i=0;i<value.length;i++)value[i]=(i+session)%256;return value;}},
  Date:Clock,URL:PageURL,Blob,Uint8Array,atob,console,
  setTimeout(fn,delay){const id=++timer;timers.set(id,{fn,at:now+delay});return id;},clearTimeout(id){timers.delete(id);},
  navigator:{clipboard:{writeText:async()=>{}}},
  fetch:async(url,init)=>{
   const body=init.body===undefined?undefined:typeof init.body==='string'?JSON.parse(init.body):init.body;
   const call={url,body,authorization:init.headers.Authorization};calls.push(call);
   let result=request?await request(call):undefined;
   if(result===undefined){
    if(url.endsWith('/Users/AuthenticateByName'))result={AccessToken:'fixture-session-'+(++session)};
    else if(url.endsWith('/Bluefin/Accounts/Settings'))result={allowSignups:true,meshSignupApproval:'manual'};
    else if(url.endsWith('/Mesh/Requests'))result=[];
    else if(url.endsWith('/DeviceRequest/Preview')||url.endsWith('/DeviceRequest/Image'))result=preview??{
     code,deviceLabel:'Living Room TV',expiresAtUnixMs:now+300000,intent:'device_request',service:'bluefin/device-approval-request/1',singleUse:false};
    else if(url.endsWith('/Mesh/Invite'))result={code:'MC1-EXAMPLE',singleUse:true,intent:body.intent,handle:'a'.repeat(64),expiresAtUnixMs:now+240000,pngBase64:'iVBORw0KGgo=',approvalHash:'b'.repeat(64)};
    else if(url.endsWith('/DeviceRequest/Deliver'))result={requestHash:'c'.repeat(64),deliveryId:body.deliveryId,approvalHash:'b'.repeat(64),state:'persisted'};
     else if(url.endsWith('/Sessions/Logout'))return {ok:true,status:204};
    else result={state:'issued'};
   }
   if(result?.httpStatus)return {ok:false,status:result.httpStatus,json:async()=>result};
   return {ok:true,status:200,json:async()=>result};
  }});
 vm.runInContext(source,context,{filename:'settings.js'});
 const click=async id=>{await nodes[id].handlers.get('click')?.();await settle();};
 const submit=async(id,value)=>{
  if(id==='device-request')nodes['device-request-code'].value=value;
  await nodes[id].handlers.get('submit')({preventDefault(){}});await settle();
 };
 async function settle(){for(let i=0;i<3;i++)await new Promise(setImmediate);}
 fields.username.value='fixture-admin';fields.password.value='fixture-password';await submit('login');
 return {nodes,calls,click,submit,settle,timers,revoked,
  async image(file){await nodes['device-request-image'].handlers.get('change')({target:{files:[file]}});await settle();},
  advance(milliseconds){now+=milliseconds;},
  async runTimer(delay){
   const item=[...timers].find(([,value])=>value.at===now+delay);
   assert.ok(item,'expected scheduled timer at delay '+delay);
   const [id,value]=item;timers.delete(id);now=value.at;await value.fn();await settle();
  },
  deliveries(){return calls.filter(call=>call.url.endsWith('/DeviceRequest/Deliver'));},
  invitations(){return calls.filter(call=>call.url.endsWith('/Mesh/Invite'));}};
}

test('import previews a named device and only an explicit approval issues its bound code',async()=>{
 const p=await page();await p.submit('device-request',code);
 assert.equal(p.invitations().length,0);
 assert.equal(p.nodes['device-request-preview'].hidden,false);
 assert.equal(p.nodes['device-request-name'].textContent,'Connect Living Room TV?');
 await p.click('approve-device');
 assert.equal(p.invitations().length,1);
 assert.deepEqual(JSON.parse(JSON.stringify(p.invitations()[0].body)),{intent:'device_approval',lifetimeSeconds:300,deviceRequest:code});
 assert.equal(p.nodes.connection.hidden,false);
 assert.equal(p.nodes['device-request-preview'].hidden,true);
 assert.match(p.nodes['connection-status'].textContent,/device you approved/);
 assert.equal(p.invitations()[0].body.deviceFingerprint,undefined);
 await [...p.timers.values()].find(timer=>timer.at===2_002_000).fn();
 assert.equal(p.nodes.connection.hidden,false,'status polling survives retirement of the request preview');
});

test('uploading a QR image uses the shared server decoder and still requires approval',async()=>{
 const p=await page();
 const bytes=new Uint8Array([137,80,78,71]);
 await p.image({size:bytes.length,type:'image/png',arrayBuffer:async()=>bytes.buffer});
 assert.equal(p.invitations().length,0);
 assert.equal(p.calls.filter(call=>call.url.endsWith('/DeviceRequest/Image')).length,1);
 assert.equal(p.nodes['device-request-preview'].hidden,false);
 await p.click('cancel-device-request');await p.click('approve-device');
 assert.equal(p.invitations().length,0);
});

test('expiration prevents approval even when a suspended page has not run its timer',async()=>{
 const p=await page();await p.submit('device-request',code);p.advance(300001);
 await p.click('approve-device');
 assert.equal(p.invitations().length,0);
 assert.equal(p.nodes['device-request-preview'].hidden,true);
 assert.match(p.nodes.status.textContent,/expired/);
});

test('small request clock skew is tolerated within the maximum approval duration',async()=>{
 const p=await page({preview:{code,deviceLabel:'Phone',expiresAtUnixMs:9230000,intent:'device_request',service:'bluefin/device-approval-request/1',singleUse:false}});
 await p.submit('device-request',code);assert.equal(p.nodes['device-request-preview'].hidden,false);
 await p.click('approve-device');assert.equal(p.invitations().length,1);
 assert.equal(p.invitations()[0].body.lifetimeSeconds,7200);
});

test('logout during image reading cannot preview or approve under a replacement account',async()=>{
 const p=await page();let resolve;
 const reading=p.image({size:4,type:'image/png',arrayBuffer:()=>new Promise(done=>{resolve=done;})});
 await p.settle();await p.click('logout');resolve(new Uint8Array([1,2,3,4]).buffer);await reading;
 await p.click('approve-device');
 assert.equal(p.calls.filter(call=>call.url.endsWith('/DeviceRequest/Image')).length,0);
 assert.equal(p.invitations().length,0);
 assert.equal(p.nodes['device-request-preview'].hidden,true);
});

test('late preview and issuance replies cannot reopen a signed-out account',async()=>{
 for(const suffix of ['/DeviceRequest/Preview','/Mesh/Invite']){
  let resolve;
  const p=await page({request:call=>call.url.endsWith(suffix)?new Promise(done=>{resolve=done;}):undefined});
  let flight;
  if(suffix.endsWith('Preview'))flight=p.submit('device-request',code);
  else{await p.submit('device-request',code);flight=p.click('approve-device');}
  await p.settle();await p.click('logout');
  resolve(suffix.endsWith('Preview')?{code,deviceLabel:'Late TV',expiresAtUnixMs:2300000,intent:'device_request',service:'bluefin/device-approval-request/1',singleUse:false}:
   {code:'MC1-EXAMPLE',singleUse:true,intent:'device_approval',handle:'a'.repeat(64),expiresAtUnixMs:2200000,pngBase64:'iVBORw0KGgo='});
  await flight;
  assert.equal(p.nodes['device-request-preview'].hidden,true);
  assert.equal(p.nodes.connection.hidden,true);
  assert.equal(p.nodes['connection-code'].value,'');
 }
});

test('invalid preview responses never enable an approval or inject device markup',async()=>{
 for(const preview of [
  {code:'https://example.invalid',deviceLabel:'TV',expiresAtUnixMs:2200000,intent:'device_request',service:'bluefin/device-approval-request/1',singleUse:false},
  {code,deviceLabel:'TV',expiresAtUnixMs:9230001,intent:'device_request',service:'bluefin/device-approval-request/1',singleUse:false},
  {code,deviceLabel:'TV',expiresAtUnixMs:2200000,intent:'device_approval',service:'bluefin/connect/1',singleUse:true},
 ]){
  const p=await page({preview});await p.submit('device-request',code);await p.click('approve-device');
  assert.equal(p.nodes['device-request-preview'].hidden,true);assert.equal(p.invitations().length,0);
 }
 const p=await page({preview:{code,deviceLabel:'<img src=x onerror=alert(1)>',expiresAtUnixMs:2200000,intent:'device_request',service:'bluefin/device-approval-request/1',singleUse:false}});
 await p.submit('device-request',code);
 assert.equal(p.nodes['device-request-name'].textContent,'Connect <img src=x onerror=alert(1)>?');
 assert.equal(p.nodes['device-request-name'].children.length,0);
});

test('duplicate approval clicks share one in-flight request and never make a second grant',async()=>{
 let resolve;const p=await page({request:call=>call.url.endsWith('/Mesh/Invite')?new Promise(done=>{resolve=done;}):undefined});
 await p.submit('device-request',code);const first=p.click('approve-device');await p.settle();await p.click('approve-device');
 assert.equal(p.invitations().length,1);
 resolve({code:'MC1-EXAMPLE',singleUse:true,intent:'device_approval',handle:'a'.repeat(64),expiresAtUnixMs:2200000,pngBase64:'iVBORw0KGgo='});await first;
 assert.equal(p.invitations().length,1);
});

test('canceling a preview while its approved invitation is in flight cannot reopen its QR',async()=>{
 let resolve;const p=await page({request:call=>call.url.endsWith('/Mesh/Invite')?new Promise(done=>{resolve=done;}):undefined});
 await p.submit('device-request',code);const flight=p.click('approve-device');await p.settle();
 await p.click('cancel-device-request');
 resolve({code:'MC1-EXAMPLE',singleUse:true,intent:'device_approval',handle:'a'.repeat(64),expiresAtUnixMs:2200000,pngBase64:'iVBORw0KGgo='});await flight;
 assert.equal(p.nodes.connection.hidden,true);assert.equal(p.nodes['connection-code'].value,'');
 assert.equal(p.nodes['device-request-preview'].hidden,true);assert.equal(p.invitations().length,1);
});

const returningPreview = overrides => ({code:'BR2-EXAMPLE',deviceLabel:'Living Room TV',
 expiresAtUnixMs:2300000,intent:'device_request',service:'bluefin/device-approval-request/2',
 singleUse:false,automaticReturn:true,requestHash:'c'.repeat(64),...overrides});

test('normal Connect defaults to a thirty-minute single-use Bluefin identity grant',async()=>{
 const p=await page();await p.click('login-code');
 assert.deepEqual(JSON.parse(JSON.stringify(p.invitations()[0].body)),{intent:'device_connect',lifetimeSeconds:1800});
 assert.equal(p.nodes.connection.hidden,false);
 assert.equal(p.nodes['connection-details'].hidden,false);
 assert.match(p.nodes['connection-status'].textContent,/device key is created automatically/);
 await p.click('signup-code');assert.equal(p.invitations().length,1);
});

test('the selected code window is used when creating a connection code',async()=>{
 const p=await page();
 p.nodes['connection-window'].value='7200';
 await p.click('login-code');
 assert.equal(p.invitations()[0].body.lifetimeSeconds,7200);
});

test('duplicate normal Connect clicks do not issue competing identity grants',async()=>{
 let resolve;const p=await page({request:call=>call.url.endsWith('/Mesh/Invite')?new Promise(done=>{resolve=done;}):undefined});
 const first=p.click('login-code');await p.settle();await p.click('login-code');
 assert.equal(p.invitations().length,1);
 resolve({code:'MC1-EXAMPLE',singleUse:true,intent:'device_connect',handle:'a'.repeat(64),expiresAtUnixMs:2240000,pngBase64:'iVBORw0KGgo='});
 await first;assert.equal(p.nodes['login-code'].disabled,false);
});

test('a BR2 approval returns to the waiting device without displaying a return code',async()=>{
 const p=await page({preview:returningPreview()});await p.submit('device-request','BR2-EXAMPLE');
 assert.equal(p.deliveries().length,0,'preview alone does not approve a device');
 await p.click('approve-device');
 assert.equal(p.invitations().length,1);assert.equal(p.deliveries().length,1);
 assert.equal(p.deliveries()[0].body.deviceRequest,'BR2-EXAMPLE');
 assert.equal(p.deliveries()[0].body.code,'MC1-EXAMPLE');
 assert.match(p.deliveries()[0].body.deliveryId,/^[a-f0-9]{64}$/);
 assert.equal(p.nodes.connection.hidden,false);
 assert.equal(p.nodes['connection-details'].hidden,true);
 assert.equal(p.nodes['connection-code'].value,'');
 assert.match(p.nodes['connection-status'].textContent,/Approval delivered/);
 assert.doesNotMatch(p.nodes.status.textContent,/Device connected/,'persistence is not completed enrollment');
});

test('delivery retries retain exactly one grant, request, and delivery identity after a lost reply',async()=>{
 let attempts=0;
 const p=await page({preview:returningPreview(),request:call=>{
  if(call.url.endsWith('/DeviceRequest/Deliver')&&attempts++===0)throw new Error('simulated network loss');
 }});
 await p.submit('device-request','BR2-EXAMPLE');await p.click('approve-device');
 assert.equal(p.deliveries().length,1);assert.match(p.nodes['connection-status'].textContent,/retry automatically/);
 await p.runTimer(500);
 assert.equal(p.deliveries().length,2);
 assert.deepEqual(p.deliveries()[0].body,p.deliveries()[1].body);
 assert.equal(p.invitations().length,1);
 assert.match(p.nodes['connection-status'].textContent,/Approval delivered/);
});

test('a busy receiver and pending receipt retry with the original bound tuple',async()=>{
 let attempts=0;
 const p=await page({preview:returningPreview(),request:call=>{
  if(!call.url.endsWith('/DeviceRequest/Deliver'))return;
  if(attempts++===0)return {httpStatus:503};
  if(attempts===2)return {requestHash:'c'.repeat(64),deliveryId:call.body.deliveryId,approvalHash:'b'.repeat(64),state:'pending'};
 }});
 await p.submit('device-request','BR2-EXAMPLE');await p.click('approve-device');
 await p.runTimer(500);await p.runTimer(1000);
 assert.equal(p.deliveries().length,3);assert.equal(p.invitations().length,1);
 for(const call of p.deliveries())assert.deepEqual(call.body,p.deliveries()[0].body);
 assert.match(p.nodes['connection-status'].textContent,/Approval delivered/);
});

test('invalid acknowledgements and terminal rejection cannot trigger a fresh grant or another delivery',async()=>{
 for(const failure of ['request','approval','delivery','state',400,401,410]){
  const p=await page({preview:returningPreview(),request:call=>{
   if(!call.url.endsWith('/DeviceRequest/Deliver'))return;
   if(typeof failure==='number')return {httpStatus:failure};
   return {requestHash:failure==='request'?'d'.repeat(64):'c'.repeat(64),
    approvalHash:failure==='approval'?'d'.repeat(64):'b'.repeat(64),
    deliveryId:failure==='delivery'?'d'.repeat(64):call.body.deliveryId,
    state:failure==='state'?'connected':'persisted'};
  }});
  await p.submit('device-request','BR2-EXAMPLE');await p.click('approve-device');
  assert.equal(p.invitations().length,1);assert.equal(p.deliveries().length,1);
  assert.equal(p.nodes.connection.hidden,true);
  assert.equal(p.timers.size,0);
  assert.doesNotMatch(p.nodes.status.textContent,/Device connected/);
 }
});

test('expiry ends pending delivery without generating another invitation',async()=>{
 const p=await page({preview:returningPreview(),request:call=>call.url.endsWith('/DeviceRequest/Deliver')?{httpStatus:503}:undefined});
 await p.submit('device-request','BR2-EXAMPLE');await p.click('approve-device');
 const pending=[...p.timers.values()].find(timer=>timer.at===2000500);assert.ok(pending);
 p.advance(300001);await pending.fn();await p.settle();
 assert.equal(p.deliveries().length,1);assert.equal(p.invitations().length,1);
 assert.equal(p.nodes.connection.hidden,true);assert.match(p.nodes.status.textContent,/expired/);
});

test('logout fences an in-flight delivery receipt and all retry timers',async()=>{
 let resolve;const p=await page({preview:returningPreview(),request:call=>call.url.endsWith('/DeviceRequest/Deliver')?new Promise(done=>{resolve=done;}):undefined});
 await p.submit('device-request','BR2-EXAMPLE');await p.click('approve-device');await p.settle();
 const first=p.deliveries()[0].body;await p.click('logout');
 resolve({requestHash:'c'.repeat(64),approvalHash:'b'.repeat(64),deliveryId:first.deliveryId,state:'pending'});
 await p.settle();
 assert.equal(p.deliveries().length,1);assert.equal(p.invitations().length,1);
 assert.equal(p.nodes.connection.hidden,true);assert.equal(p.timers.size,0);
});

test('request protocol, return capability and hash must agree before approval',async()=>{
 for(const preview of [
  returningPreview({automaticReturn:false}),
  returningPreview({service:'bluefin/device-approval-request/1'}),
  returningPreview({code:'BR1-EXAMPLE'}),
  returningPreview({requestHash:'invalid'}),
  returningPreview({code:'BR2-'+'A'.repeat(2048)})
 ]){
  const p=await page({preview});await p.submit('device-request','BR2-EXAMPLE');await p.click('approve-device');
  assert.equal(p.invitations().length,0);assert.equal(p.deliveries().length,0);
  assert.equal(p.nodes['device-request-preview'].hidden,true);
 }
});

test('only a used invitation reports completed device connection',async()=>{
 const p=await page({preview:returningPreview(),request:call=>/\/Mesh\/Invites\//.test(call.url)?{state:'used'}:undefined});
 await p.submit('device-request','BR2-EXAMPLE');await p.click('approve-device');
 await p.runTimer(2000);
 assert.equal(p.nodes.status.textContent,'Device connected.');
 assert.equal(p.nodes.connection.hidden,true);assert.equal(p.deliveries().length,1);
});


test('explicit request cancellation fences an active automatic delivery and its late receipt',async()=>{
 let resolve;const p=await page({preview:returningPreview(),request:call=>call.url.endsWith('/DeviceRequest/Deliver')?new Promise(done=>{resolve=done;}):undefined});
 await p.submit('device-request','BR2-EXAMPLE');await p.click('approve-device');
 assert.equal(p.deliveries().length,1);
 const first=p.deliveries()[0].body;await p.click('cancel-device-request');
 resolve({requestHash:'c'.repeat(64),approvalHash:'b'.repeat(64),deliveryId:first.deliveryId,state:'pending'});
 await p.settle();
 assert.equal(p.nodes.connection.hidden,true);assert.equal(p.nodes['device-request-preview'].hidden,true);
 assert.equal(p.timers.size,0);assert.equal(p.deliveries().length,1);assert.equal(p.invitations().length,1);
});

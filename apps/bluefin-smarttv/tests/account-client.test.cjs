'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const {create,nativePort,route}=require('../web/account-client.js');
const identity={kind:'connected',handle:'bluefin-mesh-v1:'+'a'.repeat(64),user:'1'.repeat(32)};
test('TV private requests retain only the captured opaque handle and never an HTTP destination',async()=>{
  const calls=[],owner=create({invoke:async command=>{calls.push(command);return command.op==='begin'?identity:{Items:[]};}});
  await owner.begin('MC1-FIXTURE');await owner.request('/Items?Limit=40');
  assert.deepEqual(calls[1],{op:'request',handle:identity.handle,method:'GET',path:'Items',query:[['Limit','40']],body:null});
  for(const bad of ['https://elsewhere.invalid/Items','//elsewhere.invalid/Items','/Items?api_key=x','/Items/../Users','/Items%2fElsewhere'])assert.throws(()=>route(bad));
  assert.equal('base'in owner.session,false);assert.equal('seed'in owner.session,false);
});
test('a delayed library or NAS result cannot publish after suspend or another account',async()=>{
  let release,started;const ready=new Promise(resolve=>started=resolve);
  const owner=create({invoke:async command=>{
    if(command.op==='begin'||command.op==='resume')return identity;
    if(command.op==='request'){started();return new Promise(resolve=>release=resolve);}return null;
  }});
  await owner.begin('MC1-FIXTURE');const reading=owner.nas({action:'status'});await ready;
  await owner.suspend();await owner.resume();release({code:'a stale code'});
  await assert.rejects(reading,{name:'AbortError'});
});
test('cancel and signout remain available while approval is waiting',async()=>{
  let release,started;const ready=new Promise(resolve=>started=resolve),calls=[];
  const owner=create({invoke:async command=>{calls.push(command.op);
    if(command.op==='requestAccess'){started();return new Promise(resolve=>release=resolve);}return null;
  }});
  const pending=owner.requestAccess();await ready;await owner.discard();release({code:'late approval'});
  await assert.rejects(pending,{name:'AbortError'});assert.deepEqual(calls,['requestAccess','discard']);
});
test('native port submits bounded jobs and cancellation does not wait on the pending result',async()=>{
  const calls=[],controller=new AbortController();let polling;
  const port=nativePort({invoke:async(action,text)=>{
    const value=JSON.parse(text);calls.push([action,value]);
    if(action==='account')return JSON.stringify({ok:true,value:{job:7,done:false}});
    if(action==='accountPoll'){controller.abort();polling=true;return JSON.stringify({ok:true,value:{job:7,done:false}});}
    return JSON.stringify({ok:true,value:{job:7,done:false}});
  }});
  await assert.rejects(port.invoke({op:'resume'},controller.signal),{name:'AbortError'});
  assert.equal(polling,true);assert.deepEqual(calls.find(([action])=>action==='accountCancel'),['accountCancel',{job:7}]);
});
test('web and Vega consume the same account ownership contract',()=>{
  assert.equal(fs.readFileSync(path.join(__dirname,'../web/account-client.js'),'utf8'),fs.readFileSync(path.join(__dirname,'../vega/account-client.cjs'),'utf8'));
  for(const file of ['../web/app.js','../vega/session.mjs']){
    const source=fs.readFileSync(path.join(__dirname,file),'utf8');
    assert.doesNotMatch(source,/MediaBrowser|AccessToken|fetch\(/);
  }
});

test('catalogue artwork shares the native read budget while cleanup bypasses queued reads',async()=>{
 const pending=[],calls=[];let running=0,maximum=0;
 const owner=create({invoke:async command=>{
  calls.push(command.op);
  if(command.op==='resume')return identity;
  if(command.op==='request'||command.op==='artwork'){
   running++;maximum=Math.max(maximum,running);
   await new Promise(resolve=>pending.push(resolve));running--;return command.op==='artwork'?{uri:'data:image/png;base64,AA=='}:{};
  }
  return null;
 }});
 await owner.resume();
 const requests=Array.from({length:12},(_,index)=>index%2?owner.artwork('1'.repeat(32)):owner.request('/Items'));
 const settled=Promise.allSettled(requests);
 for(let n=0;n<3;n++)await Promise.resolve();assert.equal(running,4);
 await owner.stopMedia();assert(calls.includes('stopMedia'),'decoder cleanup cannot wait behind artwork');
 await owner.logout();assert(calls.includes('logout'),'account retirement cannot wait behind reads');
 assert.equal(calls.filter(op=>op==='request'||op==='artwork').length,4);
 pending.forEach(resolve=>resolve());const results=await settled;
 assert(results.every(result=>result.status==='rejected'&&result.reason.name==='AbortError'));assert.equal(maximum,4);
});


'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict');
const {create}=require('./native-port-queue.cjs');
const tick=()=>new Promise(setImmediate);
test('account and standalone owners never overfill the SDK worker pending slot',async()=>{
 const calls=[],replies=[];let active=0,maximum=0;
 const port=create(()=>({invoke(action,text){calls.push([action,text]);active++;maximum=Math.max(maximum,active);
  return new Promise(resolve=>replies.push(()=>{active--;resolve('reply');}));}}));
 const tasks=Array.from({length:12},(_,n)=>port.invoke(n%2?'accountPoll':'snapshot',n%2?JSON.stringify({job:n}):''));
 await tick();assert.equal(calls.length,1);
 for(let n=0;n<tasks.length;n++){replies.shift()();await tick();}
 await Promise.all(tasks);assert.equal(maximum,1);assert.equal(calls.length,12);
});
test('suspend overtakes queued account reads and removes a not-yet-submitted Resume',async()=>{
 const calls=[];let release;
 const port=create(()=>({invoke(action,text){calls.push([action,text]);if(calls.length===1)return new Promise(resolve=>release=resolve);return Promise.resolve('reply');}}));
 const active=port.invoke('snapshot','');
 const resume=port.invoke('account',JSON.stringify({op:'resume'}));
 const read=port.invoke('account',JSON.stringify({op:'request',handle:'old'}));
 const rejected=Promise.allSettled([resume,read]);
 const suspend=port.invoke('account',JSON.stringify({op:'suspend'}));
 await tick();assert.equal(calls.length,1);release('reply');await Promise.all([active,suspend]);
 const outcomes=await rejected;assert(outcomes.every(value=>value.status==='rejected'&&value.reason.name==='AbortError'));
 assert.deepEqual(calls.map(([action,text])=>action==='account'?JSON.parse(text).op:action),['snapshot','suspend']);
});
test('cleanup retains reserved admission under ordinary queue pressure and duplicate cleanup coalesces',async()=>{
 const calls=[],replies=[];
 const port=create(()=>({invoke(action,text){calls.push([action,text]);return new Promise(resolve=>replies.push(resolve));}}));
 const active=port.invoke('snapshot','');const ordinary=Array.from({length:32},()=>port.invoke('snapshot',''));
 await assert.rejects(port.invoke('snapshot',''),/queue is full/);
 const payload=JSON.stringify({op:'logout',handle:'current'}),cleanup=port.invoke('account',payload);
 assert.equal(port.invoke('account',payload),cleanup);
 await tick();replies.shift()('reply');await tick();assert.equal(JSON.parse(calls[1][1]).op,'logout');
 for(let n=0;n<33;n++){replies.shift()('reply');await tick();}
 await Promise.all([active,cleanup,...ordinary]);
});

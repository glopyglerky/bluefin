'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const script=fs.readFileSync(path.join(__dirname,'../public-youtube.js'),'utf8');
const selection={schemaVersion:1,kind:'video',id:'M7lc1UVf-VE',startSeconds:0,watchUrl:'https://www.youtube.com/watch?v=M7lc1UVf-VE'};
const eligibility={schemaVersion:1,kind:'video',id:selection.id,availability:'ready',videos:[{videoId:selection.id,madeForKids:false}],checkedAt:100,expiresAt:400};
const catalogSource={schemaVersion:1,kind:'handle',id:'example',watchUrl:'https://www.youtube.com/@example'};
const catalogPage={schemaVersion:1,source:catalogSource,availability:'ready',items:[{title:'Public video',selection,eligibility}],nextCursor:'a'.repeat(32)};
// The Rust contract's separately executed tests own URL parsing and admission.
// These capsules test transport isolation, bounds and cancellation only.
function setup({fetch,complete,catalogComplete,origin='https://bluefin.test'}={}){
 const requests=[],checks=[],prepares=[],catalogChecks=[];
 const context=vm.createContext({URL,AbortController,TextDecoder,TextEncoder,setTimeout,clearTimeout});
 vm.runInContext(script,context);
 const client=context.BluefinPublicYouTube.create({origin:()=>origin,engine:async()=>({
  webPublicYouTubePrepare(input){prepares.push(JSON.parse(input));return JSON.stringify(selection);},
  webPublicYouTubeComplete(input,body){checks.push({input:JSON.parse(input),body});return JSON.stringify(complete?complete(JSON.parse(body)):{allowed:true,eligibility:JSON.parse(body)});},
  webPublicYouTubeSourcePrepare(input){assert.equal(JSON.parse(input).operation,'youtubePublicSourcePrepare');return JSON.stringify(catalogSource);},
  webPublicYouTubeSourceComplete(input,body){catalogChecks.push({input:JSON.parse(input),body});return JSON.stringify(catalogComplete?catalogComplete(JSON.parse(body)):JSON.parse(body));}
 }),fetch:async(url,options)=>{requests.push({url,options});return fetch?fetch(url,options):new Response(JSON.stringify(url.includes('/Catalog/')?catalogPage:eligibility),{headers:{'content-type':'application/json'}});}});
 return {client,requests,checks,prepares,catalogChecks};
}
test('public YouTube has no request before consent and uses only the exact anonymous same-origin route',async()=>{
 const t=setup(),prepared=await t.client.prepare('  '+selection.watchUrl+'  ');
 assert.equal(t.requests.length,0);assert.equal(t.prepares[0].input,selection.watchUrl);
 const result=await t.client.eligibility(prepared);
 assert.equal(t.requests.length,1);const {url,options}=t.requests[0];
 assert.equal(url,'https://bluefin.test/Bluefin/Public/YouTube/video/M7lc1UVf-VE');
 assert.equal(options.method,'GET');assert.equal(options.credentials,'omit');assert.equal(options.redirect,'error');
 assert.equal(options.mode,'same-origin');assert.equal(options.cache,'no-store');assert.equal(options.referrerPolicy,'no-referrer');
 assert.deepEqual(Object.keys(options.headers),['Accept']);assert.equal(options.body,undefined);
 assert.equal(t.checks[0].input.operation,'youtubePublicPrepare');assert.equal(t.checks[0].input.input,selection.watchUrl);
 assert.equal(t.client.allowed(prepared,result),true);assert.equal(t.checks.length,2);
});
test('the host cannot turn unavailable or rejected Rust admission into playback',async()=>{
 const t=setup({complete:body=>({allowed:false,eligibility:body})}),prepared=await t.client.prepare(selection.watchUrl);
 assert.equal(t.client.allowed(prepared,await t.client.eligibility(prepared)),false);
 assert.equal(t.client.allowed({...prepared},eligibility),false);
 await assert.rejects(t.client.eligibility({...prepared}),/Reopen/);
 assert.equal(t.requests.length,1);
 const rejected=setup({complete:()=>{throw Error('Exact selection changed');}}),other=await rejected.client.prepare(selection.watchUrl);
 await assert.rejects(rejected.client.eligibility(other),/Exact selection changed/);assert.equal(rejected.client.allowed(other,eligibility),false);
});
test('the anonymous YouTube body is bounded and must be JSON',async()=>{
 for(const response of [
  new Response('not json',{headers:{'content-type':'text/html'}}),
  new Response('{}',{headers:{'content-type':'application/json','content-length':'65537'}}),
  new Response('x'.repeat(65537),{headers:{'content-type':'application/json'}}),
  new Response('{}',{status:503,headers:{'content-type':'application/json'}})
 ]){
  const t=setup({fetch:()=>response}),prepared=await t.client.prepare(selection.watchUrl);
  await assert.rejects(t.client.eligibility(prepared));assert.equal(t.checks.length,0);
 }
});
test('cancellation before and during the public request cannot create playable admission',async()=>{
 const cancelled=new AbortController();cancelled.abort();
 const t=setup(),prepared=await t.client.prepare(selection.watchUrl);
 await assert.rejects(t.client.eligibility(prepared,cancelled.signal),{name:'AbortError'});assert.equal(t.requests.length,0);
 const live=new AbortController(),pending=setup({fetch:(_url,options)=>new Promise((_resolve,reject)=>options.signal.addEventListener('abort',()=>reject(Object.assign(Error('aborted'),{name:'AbortError'}))))});
 const next=await pending.client.prepare(selection.watchUrl),work=pending.client.eligibility(next,live.signal);live.abort();
 await assert.rejects(work,{name:'AbortError'});assert.equal(pending.checks.length,0);
});
test('an opaque, credential-bearing or insecure origin cannot send a public request',async()=>{
 for(const origin of ['null','file:///bluefin','http://bluefin.test','https://user:secret@bluefin.test']){
  const t=setup({origin}),prepared=await t.client.prepare(selection.watchUrl);await assert.rejects(t.client.eligibility(prepared));assert.equal(t.requests.length,0);
 }
});

test('catalog identities do not fetch before consent and every page uses the anonymous exact source route',async()=>{
 const t=setup(),source=await t.client.prepareSource(' @example ');
 assert.equal(t.requests.length,0);
 const page=await t.client.browse(source);
 assert.equal(page.items.length,1);
 const first=t.requests[0];assert.equal(first.url,'https://bluefin.test/Bluefin/Public/YouTube/Catalog/handle/example');
 assert.equal(first.options.credentials,'omit');assert.equal(first.options.redirect,'error');assert.equal(first.options.mode,'same-origin');
 assert.equal(first.options.cache,'no-store');assert.equal(first.options.referrerPolicy,'no-referrer');
 assert.deepEqual(Object.keys(first.options.headers),['Accept']);assert.equal(first.options.body,undefined);
 await t.client.browse(source,'a'.repeat(32));
 assert.equal(t.requests[1].url,first.url+'?cursor='+'a'.repeat(32));
});
test('a copied source capability or provider cursor cannot request a catalog page',async()=>{
 const t=setup(),source=await t.client.prepareSource('@example');
 await assert.rejects(t.client.browse({...source}),/Reopen/);
 for(const cursor of ['provider-page','A'.repeat(32),'a'.repeat(31),7,{},''])await assert.rejects(t.client.browse(source,cursor),/Reopen/);
 assert.equal(t.requests.length,0);
});
test('a rejected checked catalog page cannot become host-owned rows',async()=>{
 const t=setup({catalogComplete:()=>{throw Error('Wrong source or expired per-video eligibility');}}),source=await t.client.prepareSource('@example');
 await assert.rejects(t.client.browse(source),/Wrong source or expired/);assert.equal(t.requests.length,1);
});
test('catalog response bounds and cancellations are enforced before completing Rust admission',async()=>{
 for(const response of [
  new Response('{}',{headers:{'content-type':'text/html'}}),
  new Response('{}',{headers:{'content-type':'application/json','content-length':'65537'}}),
  new Response('x'.repeat(65537),{headers:{'content-type':'application/json'}})
 ]){
  const t=setup({fetch:()=>response}),source=await t.client.prepareSource('@example');
  await assert.rejects(t.client.browse(source));assert.equal(t.catalogChecks.length,0);
 }
 const t=setup(),source=await t.client.prepareSource('@example'),cancel=new AbortController();cancel.abort();
 await assert.rejects(t.client.browse(source,null,cancel.signal),{name:'AbortError'});assert.equal(t.requests.length,0);
 const current=new AbortController(),pending=setup({fetch:(_url,options)=>new Promise((_resolve,reject)=>options.signal.addEventListener('abort',()=>reject(Object.assign(Error('aborted'),{name:'AbortError'}))))});
 const s=await pending.client.prepareSource('@example'),work=pending.client.browse(s,null,current.signal);current.abort();
 await assert.rejects(work,{name:'AbortError'});assert.equal(pending.catalogChecks.length,0);
});
test('catalog unavailable and expired-cursor states are retained as data, not fabricated empty success',async()=>{
 for(const availability of ['notConfigured','notFound','unavailable','cursorExpired']){
  const page={schemaVersion:1,source:catalogSource,availability,items:[],nextCursor:null};
  const t=setup({fetch:()=>new Response(JSON.stringify(page),{headers:{'content-type':'application/json'}})}),source=await t.client.prepareSource('@example');
  const result=await t.client.browse(source);assert.equal(result.availability,availability);assert.equal(result.items.length,0);
 }
});

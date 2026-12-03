import {test} from 'node:test';
import assert from 'node:assert/strict';
import {Session,mergeSearchPage} from './session.mjs';
import client from './account-client.cjs';
const id = '1'.repeat(32), g = 'a'.repeat(64);
const lease = {version:1,mediaUrl:`/Bluefin/TV/v1/media/${g}/0`,releaseUrl:`/Bluefin/TV/v1/leases/${g}`,playSessionId:'synthetic-session'};
const response = (body, status=200) => new Response(status===204 ? null : JSON.stringify(body),{status});
function fixture(overrides = {}) {
  const calls=[];let refused=false;
  const account=client.create({invoke:async command=>{
    if(command.op==='begin'||command.op==='resume')return overrides.$begin?overrides.$begin():{kind:'connected',handle:'bluefin-mesh-v1:'+'b'.repeat(32),user:id};
    if(overrides.$command)await overrides.$command(command);
    if(command.op==='suspend'||command.op==='logout'||command.op==='discard'||command.op==='stopMedia')return null;
    if(command.op==='media')return {url:'http://127.0.0.1:31001/'+'c'.repeat(64)+'/'+command.path};
    if(command.op!=='request')throw Error('Unknown fixture command');
    if(refused)throw Error('The captured account was revoked.');
    const url='https://fixture.invalid/'+command.path+(command.query.length?'?'+new URLSearchParams(command.query):'');
    const path=new URL(url).pathname,options={method:command.method,body:command.body===null?undefined:JSON.stringify(command.body)};
    calls.push({path,url,handle:command.handle,...options});
    const result=overrides[path]?await overrides[path](options):path==='/Bluefin/TV/v1'?response({version:1,mediaLease:true}):
      path==='/Bluefin/TV/v1/leases'?response(lease,201):options.method==='DELETE'?response(null,204):response({Items:[{Id:id,Name:'Original synthetic fixture',Type:'Audio'}]});
    if(!result.ok){if(result.status===401)refused=true;throw Object.assign(Error('The captured library refused this request.'),{status:result.status});}
    return result.status===204?null:JSON.parse(await result.text());
  }});
  return {s:new Session(account),calls};
}
test('PQ account uses an opaque handle; player receives loopback capability; stop releases exact grant',async () => {
  const {s,calls} = fixture(); assert.equal((await s.connect('MC1-FIXTURE')).kind,'connected');
  await s.library(); assert.equal(await s.acquire(id,'audio'),`http://127.0.0.1:31001/${'c'.repeat(64)}${lease.mediaUrl}`);
  await s.report(12,true); await s.stop(); await s.stop();
  assert.equal(calls.filter(c => c.method==='DELETE').length,1);
  assert.match(calls.find(c=>c.path==='/Items').handle,/^bluefin-mesh-v1:/);assert.equal(calls.some(c=>c.headers),false);
  assert.equal(calls.some(c => c.path.includes('synthetic_token')),false);
  assert.equal(JSON.parse(calls.find(c=>c.path==='/Bluefin/TV/v1/leases').body).itemId,id);
});
test('unsafe grants fail closed and valid release is cleaned',async () => {
  for (const mediaUrl of ['https://foreign.invalid/video','/Bluefin/TV/v1/media/'+g+'/0?api_key=bad','/Bluefin/TV/v1/media/%2e%2e/0']) {
    const {s,calls} = fixture({'/Bluefin/TV/v1/leases':()=>response({...lease,mediaUrl},201)});
    await s.connect('MC1-FIXTURE'); await assert.rejects(s.acquire(id,'video')); assert.equal(calls.filter(c=>c.method==='DELETE').length,1);
  }
});
test('background fences an unread late grant without inventing cleanup authority',async () => {
  let deliver, admitted; const ready = new Promise(r=>admitted=r);
  const {s,calls} = fixture({'/Bluefin/TV/v1/leases':()=>{admitted();return new Promise(r=>deliver=r);}});
  await s.connect('MC1-FIXTURE'); const pending = s.acquire(id,'audio'); await ready; await s.suspend(); deliver(response(lease,201));
  await assert.rejects(pending); assert.equal(calls.filter(c=>c.method==='DELETE').length,0,'A retired owner cannot invent a cleanup request from an unread response');
});
test('logout rejects pending device enrollment and does not reinstate the account',async () => {
  let deliver, started; const ready = new Promise(r=>started=r);
  const {s} = fixture({$begin:()=>{started();return new Promise(r=>deliver=r);}});
  const pending = s.connect('MC1-FIXTURE'); await ready; await s.logout(); deliver({kind:'connected',handle:'bluefin-mesh-v1:'+'d'.repeat(32),user:id});
  await assert.rejects(pending); await assert.rejects(s.acquire(id,'audio'));
});
test('401 revocation and hostile header/base inputs',async () => {
  assert.throws(()=>new Session('https://user:pass@fixture.invalid'));
  assert.throws(()=>new Session('http://fixture.invalid','synthetic_device_0001'));
  assert.throws(()=>new Session('https://fixture.invalid','bad"device'));
  const {s} = fixture({'/Items':()=>response({},401)}); await s.connect('MC1-FIXTURE'); await assert.rejects(s.library()); await assert.rejects(s.acquire(id,'audio'));
});
test('account queue uses compare-and-swap and source-track admission is explicit',async () => {
  const {s,calls} = fixture({'/Bluefin/Music/Queue':() => response({revision:7,queue:{itemIds:[id],cursor:0}})});
  await s.connect('MC1-FIXTURE'); assert.equal((await s.loadQueue()).revision,7);
  await s.saveQueue([id],7);
  const update=JSON.parse(calls.find(c => c.path === '/Bluefin/Music/Queue' && c.method === 'PUT').body);
  assert.equal(update.expectedRevision,7); assert.deepEqual(update.queue.itemIds,[id]);
  await s.acquire(id,'video',120000000,{audio:2,subtitle:3});
  const playback=JSON.parse(calls.find(c => c.path === '/Bluefin/TV/v1/leases').body).playback;
  assert.equal(playback.audioStreamIndex,2);assert.equal(playback.subtitleStreamIndex,3);
  await s.stop(); assert.throws(() => s.saveQueue([id],null));
});
test('hostile account queues fail before item fetch',async () => {
  const {s} = fixture({'/Bluefin/Music/Queue':() => response({revision:1,queue:{itemIds:['https://foreign.invalid/']}})});
  await s.connect('MC1-FIXTURE');await assert.rejects(s.loadQueue());
});

test('Vega scoped metadata search preserves all refinements at the requested server cursor',async()=>{
 const {s,calls}=fixture();await s.connect('MC1-FIXTURE');
 const filters={scope:'tvShows',studioID:'2'.repeat(32),tag:'Service: Acme+',collectionID:'3'.repeat(32)};
 await s.search('ocean',filters,60);const request=calls.at(-1),query=new URL(request.url).searchParams;
 assert.equal(query.get('IncludeItemTypes'),'Series,Season,Episode');assert.equal(query.get('StudioIds'),'2'.repeat(32));
 assert.equal(query.get('Tags'),'Service: Acme+');assert.equal(query.get('ParentId'),'3'.repeat(32));assert.equal(query.get('StartIndex'),'60');
});
test('Vega broad search has server music artists, channels and programmes',async()=>{
 const {s,calls}=fixture();await s.connect('MC1-FIXTURE');
 for(const lane of ['library','artists','programmes','channels'])await s.search('ocean',{scope:'all'},0,lane);
 assert(calls.some(c=>c.path==='/Artists'));assert(calls.some(c=>c.path==='/LiveTv/Programs'));assert(calls.some(c=>c.path==='/LiveTv/Channels'));
 assert(!new URL(calls.find(c=>c.path==='/Items').url).searchParams.has('IncludeItemTypes'));
});
test('Vega Home uses only 404 to fall back to existing account recommendations',async()=>{
 for(const status of [200,404,403]){
  const {s,calls}=fixture({'/Bluefin/Home/Recommendations':()=>response(status===200?{recommendations:[]}: {},status),
   '/Movies/Recommendations':()=>response([])});
  await s.connect('MC1-FIXTURE');await s.home();
  assert.equal(calls.filter(c=>c.path==='/Movies/Recommendations').length,status===404?1:0);
 }
});
test('Vega catalogue discards results completed after logout',async()=>{
 let deliver,started;const ready=new Promise(resolve=>started=resolve);
 const {s}=fixture({'/Items':()=>{started();return new Promise(resolve=>deliver=resolve);}});
 await s.connect('MC1-FIXTURE');const pending=s.search('old',{scope:'movies'});await ready;await s.logout();
 deliver(response({Items:[{Id:id,Name:'private title'}]}));await assert.rejects(pending,/account|cancelled/i);
});

test('Vega cursor consumes source rows while merging duplicate IDs and stops on empty pages',()=>{
 let page=mergeSearchPage({lane:'library',items:[],next:0},{Items:[{Id:id},{Id:id}],TotalRecordCount:5});
 assert.equal(page.items.length,1);assert.equal(page.next,2);
 page=mergeSearchPage(page,{Items:[{Id:id},{Id:'2'.repeat(32)}],TotalRecordCount:5});
 assert.equal(page.items.length,2);assert.equal(page.next,4);
 page=mergeSearchPage(page,{Items:[],TotalRecordCount:5});assert.equal(page.next,page.total);
});
test('Vega partial facet aggregation cannot outlive its account',async()=>{
 let deliver,started;const ready=new Promise(resolve=>started=resolve);
 const {s}=fixture({'/Items/Filters2':()=>{started();return new Promise(resolve=>deliver=resolve);}});
 await s.connect('MC1-FIXTURE');const pending=s.searchFacets();await ready;await s.logout();deliver(response({Tags:['private group']}));
 await assert.rejects(pending,/account|refinements/i);
});

test('Vega artist navigation retains credited-media scope on following pages',async()=>{
 const {s,calls}=fixture();await s.connect('MC1-FIXTURE');
 for(const start of [0,40])await s.children(id,undefined,'MusicArtist',start);
 const requested=calls.map(call=>new URL(call.url)).filter(url=>url.searchParams.get('ArtistIds')===id);
 assert.equal(requested.length,2);assert.equal(requested[1].searchParams.get('StartIndex'),'40');
 for(const url of requested){assert.equal(url.searchParams.has('ParentId'),false);assert.equal(url.searchParams.get('IncludeItemTypes'),'MusicAlbum,Audio,MusicVideo');}
});

test('optional TV playback capability does not block connected catalogue and NAS controls',async()=>{
  for(const unavailable of [()=>response({version:1,mediaLease:false}),()=>response({},404)]){
    const {s,calls}=fixture({'/Bluefin/TV/v1':unavailable});
    assert.equal((await s.connect('MC1-FIXTURE')).kind,'connected');assert.equal(s.playbackAvailable,false);
    await s.library();await s.account.nas({action:'status'});
    assert(calls.some(call=>call.path==='/Items'));assert(calls.some(call=>call.path==='/Bluefin/Connect/Devices'));
    await assert.rejects(s.acquire(id,'video'),/playback/);
    assert(!calls.some(call=>call.path==='/Bluefin/TV/v1/leases'));
  }
});
test('a stalled or failed media stop cannot prevent the account logout fence',async()=>{
  let release,retired=false,entered;
  const ready=new Promise(resolve=>entered=resolve);
  const {s}=fixture({$command:async command=>{
    if(command.op==='stopMedia'){entered();await new Promise(resolve=>release=resolve);throw Error('Decoder drain failed');}
    if(command.op==='logout')retired=true;
  }});
  await s.connect('MC1-FIXTURE');const logout=s.logout();await ready;
  assert(retired,'logout must start before decoder drain completes');release();
  await assert.rejects(logout,/Decoder drain failed/);await assert.rejects(s.library());
});

import sports from './sports-presentation.cjs';
import youtube from './youtube-catalog.cjs';
import directory from './live-directory.cjs';
import {createHash} from 'node:crypto';
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {createPublicClient,addPage,catalogGeometry,loadCatalogPages,pageWindow,directMediaPlan,publicMediaPlan,bookRecord,bookSections,handoffAfterRetirement} from './public-client.mjs';
const seed=JSON.parse(await readFile(new URL('./reviewed-catalog.json',import.meta.url),'utf8'));
const response=value=>new Response(JSON.stringify(value),{headers:{'content-type':'application/json'}});
function fixture(extra={}){
  const writes=[],requests=[];let account=null;
  const client=createPublicClient({seed,configuration:{schema:1,base:'https://public.bluefin.test'},storage:{getItem:async()=>null,setItem:async(key,value)=>writes.push([key,value])},
    context:()=>account,fetch:async(url,options)=>{requests.push({url,options});return response({schema:1,sourceId:'ccmixter',items:[],nextCursor:null});},...extra});
  return {client,writes,requests,account:value=>{account=value;}};
}
const seeded=id=>seed.pages.flatMap(row=>row.response.items).find(item=>item.id===id);
test('packaged sources retain explicit country restrictions and complete37chapter playback metadata',async()=>{
  const t=fixture();await t.client.init();
  assert.equal(t.client.sources().length,10);assert.equal(t.client.enabled('librivox'),false);assert.equal(t.client.enabled('internet-archive'),true);
  const bunny=seeded('sample-bunny'),plan=await t.client.plan(bunny);
  assert.equal(plan.itemId,bunny.id);assert.equal(t.requests.length,0);assert.deepEqual(publicMediaPlan(plan),{kind:'hls',url:plan.streamUrl});assert.throws(()=>directMediaPlan(plan));
  await t.client.setCountry('US');
  const chapters=await t.client.chapters(seeded('book-253'));assert.equal(chapters.length,37);
  assert(chapters.some(item=>item.id==='book-253-section-124135'));assert.equal(t.requests.length,0);
  await t.client.remove(chapters[0]);assert.equal((await t.client.chapters(seeded('book-253'))).length,36);
  await t.client.setMaster(false);await assert.rejects(t.client.plan(chapters[1]),/unavailable/);
});
test('late public reads cannot cross source settings or account changes',async()=>{
  let resolve,started;const began=new Promise(r=>started=r);
  const t=fixture({fetch:async(url,options)=>{t.requests.push({url,options});started();return new Promise(r=>resolve=r);}});
  await t.client.init();const pending=t.client.browse('ccmixter',{cursor:'remote:0'});await began;
  await t.client.setSource('ccmixter',false);
  assert.equal(t.requests[0].options.signal.aborted,true);
  resolve(response({schema:1,sourceId:'ccmixter',items:[],nextCursor:null}));await assert.rejects(pending,{name:'AbortError'});
  assert.equal(t.requests[0].options.credentials,'omit');assert.equal(t.requests[0].options.redirect,'error');
  assert.deepEqual(Object.keys(t.requests[0].options.headers).sort(),['Accept','Content-Type']);
  assert.equal(JSON.parse(t.requests[0].options.body).token,undefined);
  let finish,begin;const gate=new Promise(r=>begin=r);
  const u=fixture({fetch:async()=>{begin();return new Promise(r=>finish=r);}});await u.client.init();
  const read=u.client.browse('ccmixter',{cursor:'remote:0'});await gate;u.account({id:'other'});
  finish(response({schema:1,sourceId:'ccmixter',items:[],nextCursor:null}));await assert.rejects(read,{name:'AbortError'});
});
test('saved public settings fail closed and serialized writes keep the latest choices',async()=>{
  const broken=fixture({storage:{getItem:async()=>'{broken',setItem:async()=>{}}});await broken.client.init();
  assert.equal(broken.client.preferences().enabled,false);assert.match(broken.client.notice,/could not be read/);
  let release;const writes=[],storage={getItem:async()=>null,setItem:async(_,raw)=>{writes.push(raw);if(writes.length===1)await new Promise(r=>release=r);}};
  const t=fixture({storage});await t.client.init();
  const first=t.client.setCountry('US'),second=t.client.setMaster(false);
  await new Promise(setImmediate);assert.equal(writes.length,1);release();await Promise.all([first,second]);
  assert.equal(JSON.parse(writes[1]).enabled,false);assert.equal(JSON.parse(writes[1]).country,'US');
});
const typedFollow=(id,competitionId='espn:golf:pga')=>({competitionId,participantKind:'athlete',participantId:id});
const legacyFollow=(id)=>({competitionId:'espn:hockey:nhl',participantKind:'team',participantId:id});

test('a failed durable follow leaves UI and disk unchanged and queued source and follow edits compose',async()=>{
  let durable=null, reject, started;
  const began=new Promise(resolve=>{started=resolve;});
  const calls=[];
  const storage={getItem:async()=>durable,setItem:async(key,raw)=>{
    calls.push(JSON.parse(raw));
    if(calls.length===2) await new Promise((_,fail)=>{reject=fail;started();});
    durable=raw;
  }};
  const {client}=fixture({storage});
  await client.init();
  await client.followTarget(typedFollow('kept'),true);
  const old=durable;
  const failure=client.followTarget(typedFollow('kept'),false);
  await began;
  const source=client.setCountry('US');
  const follow=client.followTarget(typedFollow('new'),true);
  assert.equal(client.followsTarget(typedFollow('kept')),true);
  assert.equal(durable,old);
  assert.equal(calls.length,2);
  const rejected=assert.rejects(failure,/Could not save your Sports follows/);
  reject(Error('disk unavailable'));
  await rejected;
  await Promise.all([source,follow]);
  assert.equal(client.preferences().country,'US');
  assert.deepEqual(client.followingTargets(),[typedFollow('kept'),typedFollow('new')]);
  const restarted=fixture({storage}).client;
  await restarted.init();
  assert.deepEqual(restarted.preferences(),client.preferences());
});

test('an ordinary settings write stays invisible until durable and a queued follow is fenced on account change',async()=>{
  let durable=null, release, started;
  const began=new Promise(resolve=>{started=resolve;});
  const storage={getItem:async()=>durable,setItem:async(key,raw)=>{
    await new Promise(resolve=>{release=resolve;started();});
    durable=raw;
  }};
  const t=fixture({storage});
  await t.client.init();
  const source=t.client.setCountry('US');
  await began;
  const follow=t.client.followTarget(typedFollow('cross-account'));
  const rejected=assert.rejects(follow,{name:'AbortError'});
  assert.equal(t.client.preferences().country,'unselected');
  t.account({id:'changed'});
  release();
  await source;
  await rejected;
  assert.equal(JSON.parse(durable).country,'US');
  assert.deepEqual(t.client.followingTargets(),[]);
});

test('Vega validates the canonical union on restore and for both legacy and typed controls',async()=>{
  const defaults=fixture().client.preferences();
  const typed=Array.from({length:255},(_,at)=>typedFollow('athlete-'+at));
  const full={...defaults,following:['espn:nhl:team:23'],followingTargets:[...typed,legacyFollow('23')]};
  let raw=JSON.stringify(full);
  const storage={getItem:async()=>raw,setItem:async(key,value)=>{raw=value;}};
  const {client}=fixture({storage});
  await client.init();
  assert.equal(client.followingTargets().length,256);
  assert.equal(client.follows({id:'23'},'nhl'),true);
  await assert.rejects(client.follow({id:'24'},'nhl'),/256/);
  await assert.rejects(client.followTarget(typedFollow('excess'),true),/256/);
  assert.deepEqual(JSON.parse(raw),full);
  await client.followTarget(legacyFollow('23'),false);
  assert.equal(client.follows({id:'23'},'nhl'),false);
  await client.follow({id:'24'},'nhl');
  assert.equal(client.followingTargets().length,256);
  raw=JSON.stringify({...full,following:[...full.following,'espn:nhl:team:24']});
  const restarted=fixture({storage}).client;
  await restarted.init();
  assert.equal(restarted.preferences().enabled,false);
  assert.deepEqual(restarted.followingTargets(),[]);
});

test('restored and edited follows reject trailing separators, with underscores confined to competition slugs',async()=>{
  const allowed=typedFollow('exact-1','espn:soccer:eng.league_cup');
  const t=fixture();
  await t.client.init();
  await t.client.followTarget(allowed,true);
  for(const tail of ['\n','\r','\u2028','\u2029']){
    await assert.rejects(t.client.followTarget(typedFollow('exact'+tail),true),/exact participant/);
    await assert.rejects(t.client.follow({id:'1'+tail},'nhl'),/exact team/);
    for(const fields of [{following:['espn:nhl:team:1'+tail]},{followingTargets:[typedFollow('exact'+tail)]}]){
      const value={...t.client.preferences(),...fields};
      const restored=fixture({storage:{getItem:async()=>JSON.stringify(value)}}).client;
      await restored.init();
      assert.equal(restored.preferences().enabled,false);
    }
  }
  await assert.rejects(t.client.followTarget(typedFollow('x','espn:so_cer:eng.league_cup'),true),/competition identity/);
  assert.deepEqual(t.client.followingTargets(),[allowed]);
});
test('custom source plans forward exact catalog cursor and never a caller media URL',async()=>{
  const sourceId='custom-'+'a'.repeat(24),descriptor={kind:'rss',url:'https://publisher.test/feed',title:'Publisher'};
  const source={...seed.sources[0],id:sourceId,title:'Publisher',eligibility:{kind:'publisher',allowedCountries:[],eligible:true}};
  const item={...seeded('sample-carefree'),sourceId,id:'entry-'+'b'.repeat(32),sourceUrl:'https://publisher.test/item',catalogCursor:'exact-page-token'};
  const t=fixture({fetch:async(url,options)=>{
    t.requests.push({url,options});const input=JSON.parse(options.body);
    if(input.operation==='externalSourceInspect')return response({schema:1,descriptor,source});
    if(input.operation==='externalSourceBrowse')return response({schema:1,sourceId,items:[item],nextCursor:null});
    return response({schema:1,sourceId,itemId:item.id,item,streamUrl:'https://publisher.test/audio.mp3',mimeType:'audio/mpeg'});
  }});
  await t.client.init();await t.client.addSource(descriptor);const page=await t.client.browse(sourceId);await t.client.plan(page.items[0]);
  const last=JSON.parse(t.requests.at(-1).options.body);assert.equal(last.operation,'externalSourcePlan');assert.equal(last.cursor,'exact-page-token');
  assert.deepEqual(last.source,descriptor);assert.equal(last.itemId,item.id);assert.equal(last.streamUrl,undefined);assert.equal(last.server,undefined);
});
test('four-page windows restore actual uneven boundaries and retain known terminal range',()=>{
  const window=pageWindow(),sizes=[17,20,2,20,1,20,3];let total=0;
  for(let index=0;index<sizes.length;index++){const count=sizes[index],items=Array.from({length:count},(_,offset)=>({id:String(total+offset)}));total+=count;addPage(window,index?String(index):null,{items,nextCursor:index+1<sizes.length?String(index+1):null});}
  assert.equal(window.pages.length,4);assert.equal(window.terminal,83);assert.equal(window.known[1].start,17);
  addPage(window,'1',{items:Array.from({length:20},(_,i)=>({id:String(17+i)})),nextCursor:'2'});
  assert.deepEqual(window.pages.map(page=>page.start),[17]);assert.equal(window.terminal,83);
  addPage(window,null,{items:Array.from({length:17},(_,i)=>({id:String(i)})),nextCursor:'1'});
  assert.deepEqual(window.pages.map(page=>page.start),[0,17]);assert.equal(window.terminal,83);
});
test('public responses and retry bursts are bounded without converting provider failures to empty success',async()=>{
  let calls=0;
  const t=fixture({fetch:async()=>{calls++;return new Response('',{status:429,headers:{'retry-after':'120'}});}});
  await t.client.init();await assert.rejects(t.client.browse('ccmixter',{cursor:'remote:0'}),/429/);
  await assert.rejects(t.client.browse('ccmixter',{cursor:'remote:0'}),/retry delay/);assert.equal(calls,1);
  const large=fixture({fetch:async()=>new Response('{}',{headers:{'content-length':String(2097153)}})});
  await large.client.init();await assert.rejects(large.client.browse('ccmixter',{cursor:'remote:0'}),/too large/);
});
test('native public plans select the proper player and reject parent books and unsupported manifests',()=>{
  const base={schema:1,sourceId:'blender',itemId:'sample-bunny',item:seeded('sample-bunny'),streamUrl:'https://publisher.test/film.mp4',mimeType:'video/mp4'};
  assert.deepEqual(publicMediaPlan(base),{kind:'file',url:base.streamUrl});assert.equal(directMediaPlan(base),base.streamUrl);
  for(const item of [{...base.item,hasChildren:true,kind:'audiobook'},{...base.item,kind:'book'}])assert.throws(()=>publicMediaPlan({...base,item}));
  for(const invalid of [{streamUrl:'https://publisher.test/live.mpd',mimeType:'application/dash+xml'},{streamUrl:'https://publisher.test/live.m3u8?key=secret',mimeType:'application/vnd.apple.mpegurl'}])assert.throws(()=>publicMediaPlan({...base,...invalid}));
  for(const change of [{streamUrl:'https://token@publisher.test/film.mp4'},{streamUrl:'https://publisher.test/live.m3u8',mimeType:'application/vnd.apple.mpegurl'},{mimeType:'application/epub+zip'},{itemId:'different'}]){
    assert.throws(()=>directMediaPlan({...base,...change}));
  }
});
test('missing private service configuration keeps reviewed offline entries useful',async()=>{
  const t=fixture({configuration:{schema:1,base:null}});await t.client.init();
  assert.equal((await t.client.browse('blender')).items.length,20);
  await assert.rejects(t.client.browse('ccmixter',{cursor:'remote:0'}),/unavailable in this package/);assert.equal(t.requests.length,0);
});

const reviewedBook={...seeded('sample-bunny'),sourceId:'gutenberg',id:'book-11',kind:'book',
  title:'Alice’s Adventures in Wonderland',creator:'Lewis Carroll',hasChildren:false,
  sourceUrl:'https://www.gutenberg.org/ebooks/11',allowedCountries:['US'],permittedActions:['read','download','openSource']};
const completeFixture='*** START OF THE PROJECT GUTENBERG EBOOK 11 ***\n'+('Complete synthetic reader fixture.\n'.repeat(500))+'*** END OF THE PROJECT GUTENBERG EBOOK 11 ***';
const bookResponse=(text=completeFixture)=>({schema:1,sourceId:'gutenberg',itemId:'book-11',mimeType:'text/plain',
  byteCount:new TextEncoder().encode(text).length,contentSha256:'a'.repeat(64),item:reviewedBook,text});
test('native book reads use the fixed anonymous operation and render every returned section',async()=>{
  const t=fixture({fetch:async(url,options)=>{t.requests.push({url,options});return response(bookResponse());}});
  await t.client.init();await t.client.setCountry('US');await t.client.setSource('gutenberg',true);
  const result=await t.client.readBook(reviewedBook);
  assert.equal(result.text,completeFixture);assert.equal(bookSections(result.text).join(''),completeFixture);
  assert.equal(t.requests.length,1);const request=t.requests[0];
  assert.equal(request.url,'https://public.bluefin.test/Bluefin/Public/v1/read');
  assert.deepEqual(JSON.parse(request.options.body),{operation:'freeLibraryReadText',sourceId:'gutenberg',itemId:'book-11',country:'US',enabled:true,freeLibrariesEnabled:true});
  assert.equal(request.options.credentials,'omit');assert.equal(request.options.redirect,'error');
  assert.deepEqual(Object.keys(request.options.headers).sort(),['Accept','Content-Type']);
});
test('native whole-book reads fence source country removal and account changes',async()=>{
  for(const change of ['source','country','account','removed']){
    let finish,started;const began=new Promise(resolve=>started=resolve);
    const t=fixture({fetch:async()=>{started();return new Promise(resolve=>finish=resolve);}});
    await t.client.init();await t.client.setCountry('US');await t.client.setSource('gutenberg',true);
    const pending=t.client.readBook(reviewedBook);await began;
    if(change==='source')await t.client.setSource('gutenberg',false);
    if(change==='country')await t.client.setCountry('GB');
    if(change==='removed')await t.client.remove(reviewedBook);
    if(change==='account')t.account({id:'another'});
    finish(response(bookResponse()));await assert.rejects(pending,{name:'AbortError'});
  }
  const t=fixture();await t.client.init();await assert.rejects(t.client.readBook(reviewedBook),/unavailable/);assert.equal(t.requests.length,0);
});
test('native reader rejects incomplete substituted oversized and decorated book responses',()=>{
  for(const change of [{itemId:'book-1342'},{sourceId:'blender'},{mimeType:'text/html'},{text:'partial'},{byteCount:1},
    {contentSha256:'bad'},{token:'private'},{item:{...reviewedBook,kind:'movie'}},{item:{...reviewedBook,allowedCountries:[]}}]){
    assert.throws(()=>bookRecord({...bookResponse(),...change},reviewedBook));
  }
  assert.throws(()=>bookRecord(bookResponse('x'.repeat(1048577)),reviewedBook));
  assert.equal(bookRecord(bookResponse(),reviewedBook).item.id,'book-11');
});
test('native reading sections preserve every character and never split a surrogate pair',()=>{
  const text='a'.repeat(11999)+'\u{1f30a}'+'\n'+'z'.repeat(14000),pages=bookSections(text);
  assert.equal(pages.join(''),text);assert.equal(pages[0].length,11999);
  assert(pages.every(page=>page.length<=12000));
  assert.throws(()=>bookSections(''));assert.throws(()=>bookSections('x'.repeat(4194305)));
});

const ytSource=youtube.prepare('@YouTube');
const ytCursor=n=>n.toString(16).padStart(32,'0');
function ytPage(count=1,next=null,now=Math.floor(Date.now()/1000)){
  return {schemaVersion:1,source:ytSource,availability:'ready',items:Array.from({length:count},(_,index)=>({
    title:'Public video '+index,
    selection:{schemaVersion:1,kind:'video',id:'M7lc1UVf-VE',startSeconds:0,watchUrl:'https://www.youtube.com/watch?v=M7lc1UVf-VE'},
    eligibility:{schemaVersion:1,kind:'video',id:'M7lc1UVf-VE',availability:'ready',videos:[{videoId:'M7lc1UVf-VE',madeForKids:false}],checkedAt:now,expiresAt:now+300}
  })),nextCursor:next};
}
test('YouTube metadata inputs preserve canonical channel playlist and Unicode handle identities',()=>{
  assert.equal(youtube.prepare('UCK8sQmJBp8GCxrOtXWBpyEA').kind,'channel');
  assert.equal(youtube.prepare('https://www.youtube.com/@caf%C3%A9/videos?si=share').watchUrl,'https://www.youtube.com/@caf%C3%A9');
  assert.equal(youtube.prepare('https://www.youtube.com/playlist?list=PLC77007E23FF423C6').kind,'playlist');
  for(const value of ['https://private.test/@YouTube','https://token@youtube.com/@YouTube','https://youtube.com/@YouTube?apiKey=secret','https://youtube.com/@../bad','@💙','https://youtube.com/@YouTube#private']){
    assert.throws(()=>youtube.prepare(value));
  }
});
test('YouTube page DTO preserves provider repeats and rejects changed identities or stale metadata',()=>{
  const value=ytPage(3);value.items[0].title='First';value.items[1].title='Second';value.items[2].title='Repeat';
  const page=youtube.page(value,ytSource,Math.floor(Date.now()/1000));
  assert.deepEqual(page.items.map(row=>row.title),['First','Second','Repeat']);
  for(const change of [
    p=>{p.source=youtube.prepare('@Other');},
    p=>{p.items[0].selection.id='dQw4w9WgXcQ';},
    p=>{p.items[0].eligibility.videos[0].videoId='dQw4w9WgXcQ';},
    p=>{delete p.items[0].eligibility.videos[0].madeForKids;},
    p=>{p.items[0].eligibility.expiresAt=0;},
    p=>{p.token='private';}
  ]){const bad=ytPage();change(bad);assert.throws(()=>youtube.page(bad,ytSource,Math.floor(Date.now()/1000)));}
});
test('YouTube metadata bounds reject oversized pages titles raw cursors and false unavailable data',()=>{
  for(const value of [ytPage(21),ytPage(1,'provider-token'),{...ytPage(),availability:'unavailable'}])assert.throws(()=>youtube.page(value,ytSource,Math.floor(Date.now()/1000)));
  for(const title of [' ','x'.repeat(641),'Control\ntext']){const value=ytPage();value.items[0].title=title;assert.throws(()=>youtube.page(value,ytSource,Math.floor(Date.now()/1000)));}
  for(const status of ['notConfigured','notFound','unavailable','cursorExpired']){
    const value={...ytPage(0),availability:status};
    assert.equal(youtube.page(value,ytSource,Math.floor(Date.now()/1000)).availability,status);
    assert(youtube.message(status).length>0);
  }
});
test('YouTube window retains four pages and stable discovered geometry across renewed continuation tokens',()=>{
  const window=youtube.window(ytSource),sizes=[17,20,2,20,1,20,3];
  sizes.forEach((count,index)=>youtube.add(window,window.known[index],ytPage(count,index+1<sizes.length?ytCursor(index+1):null)));
  assert.equal(window.pages.length,4);assert.equal(youtube.rows(window)[0].number,40);assert.equal(youtube.rows(window).at(-1).number,83);
  const points=JSON.stringify(window.known);
  youtube.add(window,window.known[1],ytPage(20,ytCursor(99)));
  assert.equal(JSON.stringify(window.known),points);assert.equal(window.pages.length,1);
  assert.equal(youtube.next(window).cursor,ytCursor(2));
  youtube.add(window,window.known[2],ytPage(2,ytCursor(98)));
  assert.deepEqual(window.pages.map(page=>page.point.index),[1,2]);
  assert.equal(youtube.rows(window)[0].number,18);assert.equal(youtube.rows(window).at(-1).number,39);
  assert.throws(()=>youtube.add(window,window.known[1],ytPage(19,ytCursor(97))),/changed size/);
  assert.equal(JSON.stringify(window.known),points);
});
test('YouTube cursor repetition fails without consuming a marker or admitting a broken continuation',()=>{
  const window=youtube.window(ytSource);
  youtube.add(window,window.known[0],ytPage(2,ytCursor(1)));
  assert.throws(()=>youtube.add(window,window.known[1],ytPage(2,ytCursor(1))),/repeated/);
  assert.equal(Object.hasOwn(window.known[1],'count'),false);
  youtube.add(window,window.known[1],ytPage(2,ytCursor(2)));
  assert.equal(youtube.next(window).cursor,ytCursor(2));
});
test('YouTube loader crosses empty continuations but caps a single operation at five pages',async()=>{
  const window=youtube.window(ytSource);let calls=0,published=0;
  await youtube.load(window,window.known[0],async()=>{calls++;return ytPage(calls===4?1:0,ytCursor(calls));},()=>true,()=>published++);
  assert.equal(calls,4);assert.equal(published,4);assert.equal(youtube.rows(window).length,1);
  const empty=youtube.window(ytSource);calls=0;
  await assert.rejects(youtube.load(empty,empty.known[0],async()=>ytPage(0,ytCursor(++calls)),()=>true),/five empty/);
  assert.equal(calls,5);assert.equal(empty.pages.length,4);assert.equal(empty.known.length,6);
});
test('YouTube empty backfill continues to its immediate successor while retaining the older range',async()=>{
  const window=youtube.window(ytSource),sizes=[1,0,2,3,4,5];
  sizes.forEach((count,index)=>youtube.add(window,window.known[index],ytPage(count,index+1<sizes.length?ytCursor(index+1):null)));
  assert.deepEqual(window.pages.map(page=>page.point.index),[2,3,4,5]);
  const markers=JSON.stringify(window.known),requested=[];
  await youtube.load(window,window.known[1],async cursor=>{
    requested.push(cursor);
    if(cursor===ytCursor(1))return ytPage(0,ytCursor(99));
    assert.equal(cursor,ytCursor(2));
    return ytPage(2,ytCursor(98));
  },()=>true);
  assert.deepEqual(requested,[ytCursor(1),ytCursor(2)]);
  assert.deepEqual(window.pages.map(page=>page.point.index),[1,2,3,4]);
  assert.equal(youtube.earlier(window).index,0);
  assert.equal(youtube.next(window).index,5);
  assert.equal(JSON.stringify(window.known),markers);
});
test('YouTube loader does not publish a reply after its view was retired',async()=>{
  const window=youtube.window(ytSource);let current=true,published=0;
  await assert.rejects(youtube.load(window,window.known[0],async()=>{current=false;return ytPage();},()=>current,()=>published++),{name:'AbortError'});
  assert.equal(published,0);assert.equal(window.pages.length,0);
});
test('native YouTube catalog reads are fixed anonymous GETs with exact source echoes',async()=>{
  const t=fixture({fetch:async(url,options)=>{t.requests.push({url,options});return response(ytPage(2,ytCursor(1)));}});
  await t.client.init();t.account({id:'private-library-owner'});
  const page=await t.client.youtubeBrowse('@YouTube',null,null);
  assert.equal(page.items.length,2);assert.equal(t.requests.length,1);
  const request=t.requests[0];
  assert.equal(request.url,'https://public.bluefin.test/Bluefin/Public/YouTube/Catalog/handle/YouTube');
  assert.equal(request.options.method,'GET');assert.equal(request.options.body,undefined);
  assert.deepEqual(request.options.headers,{Accept:'application/json'});
  assert.equal(request.options.credentials,'omit');assert.equal(request.options.redirect,'error');
  assert.equal(request.options.referrerPolicy,'no-referrer');
});
test('native YouTube catalog responses cannot cross master country account or caller cancellation',async()=>{
  for(const boundary of ['master','country','account','caller']){
    let finish,start;const began=new Promise(resolve=>start=resolve);
    const t=fixture({fetch:async(url,options)=>{t.requests.push({url,options});start();return new Promise(resolve=>finish=resolve);}});
    await t.client.init();const controller=new AbortController(),pending=t.client.youtubeBrowse('@YouTube',null,null,controller.signal);
    await began;
    if(boundary==='master')await t.client.setMaster(false);
    else if(boundary==='country')await t.client.setCountry('US');
    else if(boundary==='account')t.account({id:'different'});
    else controller.abort();
    finish(response(ytPage()));await assert.rejects(pending,{name:'AbortError'});
    if(boundary!=='account')assert.equal(t.requests[0].options.signal.aborted,true);
  }
});
test('native saved YouTube source switches reject reads before network and retire late replies',async()=>{
  const sourceId='custom-'+'c'.repeat(24),descriptor={kind:'youtube',url:'https://www.youtube.com/@YouTube'};
  const source={...seed.sources[0],id:sourceId,title:'YouTube',defaultEnabled:true,eligibility:{kind:'publisher',allowedCountries:[],eligible:true}};
  let finish,start;const began=new Promise(resolve=>start=resolve);
  const t=fixture({fetch:async(url,options)=>{
    t.requests.push({url,options});
    if(options.method==='POST')return response({schema:1,descriptor,source});
    start();return new Promise(resolve=>finish=resolve);
  }});
  await t.client.init();await t.client.addSource(descriptor);
  assert.equal(t.client.youtubeSource(sourceId),descriptor.url);
  const pending=t.client.youtubeBrowse('@YouTube',null,sourceId);await began;await t.client.setSource(sourceId,false);
  finish(response(ytPage()));await assert.rejects(pending,{name:'AbortError'});
  const count=t.requests.length;await assert.rejects(t.client.youtubeBrowse('@YouTube',null,sourceId),/Enable/);assert.equal(t.requests.length,count);
});
test('YouTube transport rejects oversized redirected responses and never converts missing configuration into a library request',async()=>{
  const large=fixture({fetch:async()=>new Response('{}',{headers:{'content-length':'65537'}})});await large.client.init();
  await assert.rejects(large.client.youtubeBrowse('@YouTube',null,null),/limit/);
  const redirect=fixture({fetch:async()=>({ok:true,redirected:true,headers:new Headers(),url:'https://other.test/data'})});await redirect.client.init();
  await assert.rejects(redirect.client.youtubeBrowse('@YouTube',null,null),/redirected/);
  const missing=fixture({configuration:{schema:1,base:null}});await missing.client.init();missing.account({id:'private-library'});
  await assert.rejects(missing.client.youtubeBrowse('@YouTube',null,null),/unavailable in this package/);assert.equal(missing.requests.length,0);
});

test('YouTube publisher handoff waits for the actual player retirement before opening',async()=>{
  let epoch=0,release;const opened=[];
  const pending=handoffAfterRetirement({url:'https://www.youtube.com/@YouTube',
    stop:()=>{epoch++;return new Promise(resolve=>release=resolve);},epoch:()=>epoch,current:()=>true,
    retirementFailed:()=>false,open:async url=>{opened.push(url);}});
  assert.deepEqual(opened,[]);release();await pending;
  assert.deepEqual(opened,['https://www.youtube.com/@YouTube']);
});
test('YouTube publisher handoff rejects retired selections changed players and failed retirement',async()=>{
  for(const change of ['selection','account','background','player','retirement']){
    let epoch=0,current=true,failed=false,release;const opened=[];
    const pending=handoffAfterRetirement({url:'https://www.youtube.com/@YouTube',
      stop:()=>{epoch++;return new Promise(resolve=>release=resolve);},epoch:()=>epoch,current:()=>current,
      retirementFailed:()=>failed,open:async url=>{opened.push(url);}});
    if(change==='player')epoch++;else if(change==='retirement')failed=true;else current=false;
    release();
    await assert.rejects(pending,change==='retirement'?/could not finish stopping/:{name:'AbortError'});
    assert.deepEqual(opened,[]);
  }
});

test('complete catalog resources use exact public identity and render full verified text',async()=>{
  const item={...reviewedBook,id:'ebook-84'},text='Complete synthetic chapter 🌊.\n'.repeat(45000),bytes=Buffer.from(text);
  const value={schema:1,sourceId:item.sourceId,itemId:item.id,mimeType:'text/plain',byteCount:bytes.length,contentSha256:createHash('sha256').update(bytes).digest('hex'),item,text};
  const t=fixture({fetch:async(url,options)=>{t.requests.push({url,options});return response(value);}});
  await t.client.init();await t.client.setCountry('US');await t.client.setSource('gutenberg',true);
  const result=await t.client.readResource(item);assert.equal(result.text,text);assert.equal(bookSections(result.text).join(''),text);
  assert.deepEqual(JSON.parse(t.requests[0].options.body),{operation:'freeLibraryResource',sourceId:'gutenberg',itemId:'ebook-84',country:'US',enabled:true,freeLibrariesEnabled:true,action:'read'});
  assert.equal(t.requests[0].options.credentials,'omit');assert.equal(t.requests[0].options.redirect,'error');
  assert.deepEqual(Object.keys(t.requests[0].options.headers).sort(),['Accept','Content-Type']);
});
test('complete resource responses cannot outlive account country source removal or view cancellation',async()=>{
  for(const change of ['account','country','source','removed','cancel']){
    let finish,started;const began=new Promise(resolve=>started=resolve);
    const t=fixture({fetch:async()=>{started();return new Promise(resolve=>finish=resolve);}});
    await t.client.init();await t.client.setCountry('US');await t.client.setSource('gutenberg',true);
    const item={...reviewedBook,id:'ebook-84'},pending=t.client.readResource(item);await began;
    if(change==='account')t.account({id:'other'});
    else if(change==='country')await t.client.setCountry('GB');
    else if(change==='source')await t.client.setSource('gutenberg',false);
    else if(change==='removed')await t.client.remove(item);else t.client.cancel();
    finish(response({}));await assert.rejects(pending,{name:'AbortError'});
  }
});
test('full catalog backfill renews dependent cursors while retaining counts and terminal geometry',()=>{
  const window=pageWindow(),sizes=[32,0,5,50,20,1];
  sizes.forEach((size,index)=>addPage(window,index?'catalog-'+index:null,{items:Array.from({length:size},(_,i)=>({id:index+'-'+i})),nextCursor:index+1<sizes.length?'catalog-'+(index+1):null}));
  assert.equal(window.pages.length,4);assert.equal(window.terminal,108);
  const geometry=JSON.stringify(window.known.map(({index,start,count})=>({index,start,count})));
  addPage(window,'catalog-1',{items:[],nextCursor:'fresh-page-2'});
  assert.equal(window.known[2].cursor,'fresh-page-2');assert.equal(window.known[3].cursor,undefined);assert.equal(window.pages[0].next,'fresh-page-2');
  assert.equal(JSON.stringify(window.known.map(({index,start,count})=>({index,start,count}))),geometry);
  assert.deepEqual(window.pages.map(page=>page.index),[1,2,3,4]);assert.equal(window.terminal,108);
  assert.throws(()=>addPage(window,'fresh-page-2',{items:[],nextCursor:null}),/changed/);
});
const directoryChannel=(index=1,country='US')=>({id:'public-live-iptv-'+index.toString(16).padStart(24,'0'),name:'Broadcaster '+index,description:'Public broadcaster stream',streamUrl:'https://broadcaster.test/live/index.m3u8?format=hls',sourceUrl:'https://broadcaster.test/',licenseUrl:'https://github.com/iptv-org/iptv#legal',credit:'IPTV.org metadata. Broadcast rights remain with the broadcaster.',country,categories:['news']});
const directoryPage=()=>({schema:1,providerId:'iptv-org',items:Array.from({length:40},(_,i)=>directoryChannel(i+1)),nextCursor:'iptv:40:'+'a'.repeat(16),total:80,sourceUrl:'https://iptv-org.github.io/',notice:'Broadcast rights apply.'});
test('public channel directory pages and fresh plans use captured country and no account authority',async()=>{
  const t=fixture({fetch:async(url,options)=>{t.requests.push({url,options});return response(JSON.parse(options.body).operation==='publicLiveDirectoryPlan'?directoryChannel():directoryPage());}});
  await t.client.init();await t.client.setDirectoryCountry('US');
  const page=await t.client.directoryBrowse({query:'news'});assert.equal(page.items.length,40);
  const channel=await t.client.directoryPlan(page.items[0].id);assert.equal(directory.plan(channel).itemId,channel.id);
  assert.deepEqual(JSON.parse(t.requests[1].options.body),{operation:'publicLiveDirectoryPlan',providerId:'iptv-org',enabled:true,freeTVEnabled:true,country:'US',channelId:channel.id});
  for(const request of t.requests){assert.equal(request.options.credentials,'omit');assert.equal(request.options.redirect,'error');assert.deepEqual(Object.keys(request.options.headers).sort(),['Accept','Content-Type']);}
  await t.client.setDirectory(false);await assert.rejects(t.client.directoryPlan(channel.id),/unavailable/);assert.equal(t.requests.length,2);
});
test('directory wire rejects repeated identities country substitution credentials and oversized pages',()=>{
  assert.equal(directory.page(directoryPage(),'US').items.length,40);
  for(const value of [{...directoryPage(),items:[directoryChannel(),directoryChannel()]},{...directoryPage(),items:[directoryChannel(1,'GB')]},{...directoryPage(),items:Array.from({length:41},(_,i)=>directoryChannel(i+1))},{...directoryPage(),nextCursor:'iptv:41:'+'a'.repeat(16)}])assert.throws(()=>directory.page(value,'US'));
  for(const change of [{streamUrl:'https://broadcaster.test/live.m3u8?token=private'},{streamUrl:'https://127.0.0.1/live.m3u8'},{licenseUrl:'https://unrelated.test/license'},{id:'caller-url'},{token:'private'}])assert.throws(()=>directory.channel({...directoryChannel(),...change}));
});
test('directory requests retire on source country account and Free TV master changes',async()=>{
  for(const change of ['directory','country','account','master','cancel']){
    let finish,started,enabled=true;const began=new Promise(resolve=>started=resolve);
    const t=fixture({freeTVEnabled:()=>enabled,fetch:async()=>{started();return new Promise(resolve=>finish=resolve);}});
    await t.client.init();await t.client.setDirectoryCountry('US');
    const pending=t.client.directoryPlan(directoryChannel().id);await began;
    if(change==='directory')await t.client.setDirectory(false);else if(change==='country')await t.client.setDirectoryCountry('GB');else if(change==='account')t.account({id:'other'});else if(change==='master')enabled=false;else t.client.cancel();
    finish(response(directoryChannel()));await assert.rejects(pending,{name:'AbortError'});
  }
});

test('broadcaster-country filtering preserves distribution rights across saved preference migration',async()=>{
  const t=fixture();await t.client.init();await t.client.setCountry('US');
  assert.equal(t.client.preferences().directoryCountry,'unselected');
  await t.client.setDirectoryCountry('GB');
  assert.equal(t.client.preferences().country,'US');assert.equal(t.client.preferences().directoryCountry,'GB');
  assert.equal(t.client.enabled('librivox'),true);
  const raw=t.writes.at(-1)[1],restored=fixture({storage:{getItem:async()=>raw,setItem:async()=>{}}});await restored.client.init();
  assert.equal(restored.client.preferences().country,'US');assert.equal(restored.client.preferences().directoryCountry,'GB');
  const old=JSON.parse(raw);delete old.directoryCountry;
  const migrated=fixture({storage:{getItem:async()=>JSON.stringify(old),setItem:async()=>{}}});await migrated.client.init();
  assert.equal(migrated.client.preferences().directoryCountry,'unselected');assert.equal(migrated.client.preferences().country,'US');
  await assert.rejects(t.client.setDirectoryCountry('United Kingdom'),/two-letter/);
});

test('native catalog loader retains exact empty-page progress and failed retry position',async()=>{
  const window=pageWindow(),calls=[];let fail=true;
  const read=async cursor=>{calls.push(cursor);const index=cursor?Number(cursor.slice(1)):0;
    if(index===5&&fail){fail=false;throw Error('Transient provider failure');}
    return {items:index===6?[{id:'last'}]:[],nextCursor:index<6?'p'+(index+1):null};};
  await assert.rejects(loadCatalogPages(window,0,read,()=>true),/Five source pages/);
  assert.deepEqual(calls,[null,'p1','p2','p3','p4']);assert.equal(window.retryIndex,5);assert.equal(window.continuePending,true);
  await assert.rejects(loadCatalogPages(window,window.retryIndex,read,()=>true),/Transient/);
  assert.equal(window.retryIndex,5);assert.equal(window.continuePending,false);
  await loadCatalogPages(window,window.retryIndex,read,()=>true);
  assert.deepEqual(calls,[null,'p1','p2','p3','p4','p5','p5','p6']);assert.equal(window.terminal,1);
});
test('native earlier-page failure keeps resident rows and refresh rehydrates the dependent cursor chain',async()=>{
  const window=pageWindow(),calls=[],rows=index=>Array.from({length:2},(_,i)=>({id:index+'-'+i}));
  for(let i=0;i<6;i++)addPage(window,i?'p'+i:null,{items:rows(i),nextCursor:i<5?'p'+(i+1):null});
  const before=JSON.stringify(window.pages),terminal=window.terminal;let fail=true;
  const read=async cursor=>{calls.push(cursor);const index=Number(cursor.replace(/^[pr]/,''));if(fail){fail=false;throw Error('Earlier page failed');}return {items:rows(index),nextCursor:index<5?'r'+(index+1):null};};
  await assert.rejects(loadCatalogPages(window,1,read,()=>true),/Earlier/);
  assert.equal(window.retryIndex,1);assert.equal(JSON.stringify(window.pages),before);assert.equal(window.terminal,terminal);
  await loadCatalogPages(window,window.retryIndex,read,()=>true);
  assert.deepEqual(calls,['p1','p1']);assert.equal(window.known[2].cursor,'r2');assert.equal(window.known[3].cursor,undefined);
  await loadCatalogPages(window,5,read,()=>true);
  assert.deepEqual(calls,['p1','p1','r2','r3','r4','r5']);assert.equal(window.terminal,terminal);assert.deepEqual(window.pages.map(part=>part.index),[2,3,4,5]);
});
test('native canceled catalog replies cannot publish rows or continuation markers',async()=>{
  const window=pageWindow();let finish,current=true;
  const pending=loadCatalogPages(window,0,()=>new Promise(resolve=>finish=resolve),()=>current);
  await new Promise(setImmediate);current=false;finish({items:[{id:'late'}],nextCursor:'p1'});
  await assert.rejects(pending,{name:'AbortError'});assert.equal(window.pages.length,0);assert.equal(window.known.length,1);
});
test('directory spacer geometry keeps retained channel positions stable during eviction and backfill',()=>{
  const window=pageWindow(),rows=index=>Array.from({length:40},(_,i)=>directoryChannel(index*40+i+1));
  for(let i=0;i<6;i++)addPage(window,i?'p'+i:null,{items:rows(i),nextCursor:i<5?'p'+(i+1):null});
  const before=catalogGeometry(window,100),anchor=rows(3)[4].id;
  const absolute=()=>{const flat=window.pages.flatMap(part=>part.items);return catalogGeometry(window,100).leading+flat.findIndex(item=>item.id===anchor)*100;};
  const position=absolute();assert.equal(before.leading,8000);assert.equal(before.trailing,0);
  addPage(window,'p1',{items:rows(1),nextCursor:'p2'});
  const after=catalogGeometry(window,100);assert.equal(after.leading,4000);assert.equal(after.trailing,4000);assert.equal(absolute(),position);
  assert.equal(window.pages.length,4);assert.throws(()=>catalogGeometry(window,0),/height/);
});

test('native empty backfill follows the immediate refreshed successor instead of the last resident page',async()=>{
  const window=pageWindow(),calls=[],sizes=[2,0,2,2,2,2];
  sizes.forEach((size,index)=>addPage(window,index?'p'+index:null,{items:Array.from({length:size},(_,i)=>({id:index+'-'+i})),nextCursor:index<5?'p'+(index+1):null}));
  await loadCatalogPages(window,1,async cursor=>{calls.push(cursor);return {items:cursor==='p1'?[]:[{id:'2-new'},{id:'2-next'}],nextCursor:cursor==='p1'?'renewed-2':'renewed-3'};},()=>true);
  assert.deepEqual(calls,['p1','renewed-2']);assert.equal(window.terminal,10);assert.deepEqual(window.pages.map(part=>part.index),[1,2,3,4]);
});

// Synthetic normalized records exercise the shipped adapter; they are not live-provider evidence.
const sportsFixture=()=>({"schema":1,"provider":"ESPN","league":"mlb","fetchedAt":"2026-11-29T22:00:00Z","stale":false,"event":{"id":"401907965","league":"mlb","name":"Atlanta at Philadelphia","shortName":"ATL @ PHI","date":"2026-11-29T22:00:00Z","home":{"id":"22","name":"Philadelphia","score":"3"},"away":{"id":"15","name":"Atlanta","score":"5"},"status":{"state":"in","detail":"Top 8th","period":8,"clock":null},"venue":"Fixture park","broadcasts":["Reported station"],"stats":[{"name":"hits","label":"Hits","away":"8","home":"6"}],"plays":[{"id":"501","text":"Solo home run.","period":8,"clock":null,"homeScore":"3","awayScore":"5","scoring":true,"teamId":"15"}]},"capability":{"providerId":"espn","competition":"mlb","sport":"baseball","scoreboard":true,"details":true,"standings":true,"playByPlay":"whenProvided","dataAuthorization":"operatorEvidenceRequired","termsUrl":"https://disneytermsofuse.com/english/"},"progression":{"periods":[{"away":"1","home":null}],"state":{"sport":"baseball","phase":"in","possessionTeamId":"15","latestPlay":{"id":"501","text":"Solo home run.","period":8,"clock":null,"homeScore":"3","awayScore":"5","scoring":true,"teamId":"15"},"metrics":[{"name":"hits","label":"Hits","away":"8","home":"6"}],"baseball":{"playId":"501","inning":8,"half":"top","balls":0,"strikes":1,"outs":2,"onFirst":false,"onSecond":true}}},"coverage":{"event":{"providerId":"espn","league":"mlb","id":"401907965","homeId":"22","awayId":"15"},"sourceUrl":"https://site.api.espn.com/apis/site/v2/sports/baseball/mlb/summary?event=401907965","observedAt":"2026-11-29T22:00:00Z","offers":[{"id":"espn:mlb:401907965:broadcast:0","broadcaster":"Reported radio","medium":"radio","reportedCountry":"US","language":"en","territory":"unverified","carriage":"providerListing","entitlement":"unknown","playback":"sourceOnly","sourceUrl":"https://www.espn.com/mlb/game/_/gameId/401907965"}]}});
const sportsExpected={league:'mlb',id:'401907965',homeId:'22',awayId:'15'},sportsNow=Date.parse('2026-11-29T22:00:30Z');

test('Sports detail preserves exact optional state and source-only radio coverage',()=>{
  const value=sports.presentation(sportsFixture(),sportsExpected,sportsNow),rows=Object.fromEntries(value.rows);
  assert.equal(rows['Game state'],'In progress');assert.equal(rows['Possession'],'Atlanta');
  assert.equal(rows['Latest reported play'],'Solo home run.');assert.equal(rows.Balls,'0');assert.equal(rows['First base'],'Empty');assert.equal(rows['Second base'],'Occupied');assert.equal(rows['Third base'],undefined);
  assert.match(rows.Hits,/Atlanta: 8.*Philadelphia: 6/);assert.equal(value.offers[0].medium,'radio');assert.equal(value.offers[0].url,'https://www.espn.com/mlb/game/_/gameId/401907965');
  assert.equal(value.offers[0].id,'espn:mlb:401907965:broadcast:0');assert.match(value.offers[0].note,/Access and territory unverified/);assert.equal(value.offers[0].streamUrl,undefined);assert.equal(value.stale,false);
  const blank=sportsFixture();blank.event.status.clock='';assert.equal(Object.fromEntries(sports.presentation(blank,sportsExpected,sportsNow).rows).Clock,undefined);
});
test('Sports latest play rejects every substituted field and phase or participant drift',()=>{
  const replacements={id:'502',text:'Different play.',period:9,clock:'0:01',homeScore:'4',awayScore:'6',scoring:false,teamId:'22'};
  for(const [key,value]of Object.entries(replacements)){const feed=sportsFixture();feed.progression.state.latestPlay[key]=value;assert.throws(()=>sports.presentation(feed,sportsExpected,sportsNow),/latest play/);}
  for(const mutate of [f=>f.progression.state.phase='post',f=>f.progression.state.possessionTeamId='99',f=>{f.event.status.state='post';f.progression.state.phase='post';}]){
    const feed=sportsFixture();mutate(feed);assert.throws(()=>sports.presentation(feed,sportsExpected,sportsNow));}
  const foreign=sportsFixture();foreign.event.plays[0].teamId='99';foreign.progression.state.latestPlay.teamId='99';assert.throws(()=>sports.presentation(foreign,sportsExpected,sportsNow),/team/);
});
test('Sports baseball binds counts to the latest exact play without defaulting unknown bases',()=>{
  for(const [key,value]of [['playId','500'],['inning',51],['half','middle'],['balls',5],['strikes',4],['outs',4],['onFirst',1]]){
    const feed=sportsFixture();feed.progression.state.baseball[key]=value;assert.throws(()=>sports.presentation(feed,sportsExpected,sportsNow));}
  const feed=sportsFixture();delete feed.progression.state.latestPlay;assert.throws(()=>sports.presentation(feed,sportsExpected,sportsNow),/baseball/);
});
test('Sports metrics and football position remain exact bounded provider evidence',()=>{
  const mismatch=sportsFixture();mismatch.progression.state.metrics[0].home='100';assert.throws(()=>sports.presentation(mismatch,sportsExpected,sportsNow),/metric/);
  const excess=sportsFixture();excess.progression.state.metrics=Array.from({length:7},()=>({...excess.event.stats[0]}));assert.throws(()=>sports.presentation(excess,sportsExpected,sportsNow),/records/);
  const feed=sportsFixture();feed.league='nfl';feed.event.league='nfl';delete feed.capability;delete feed.coverage;delete feed.progression.state.baseball;feed.progression.state.sport='football';
  feed.progression.football={possessionTeamId:'15',yardsToEndzone:35,downAndDistance:'2nd & 5',firstDown:{yardsToGain:5,yardsToEndzone:30}};
  const expected={...sportsExpected,league:'nfl'},value=sports.presentation(feed,expected,sportsNow);
  assert.match(Object.fromEntries(value.rows)['Ball'],/35 yards/);
  feed.progression.football.possessionTeamId='22';assert.throws(()=>sports.presentation(feed,expected,sportsNow),/conflicting possession/);
  feed.progression.football.possessionTeamId='15';feed.event.status.state='post';feed.progression.state.phase='post';assert.throws(()=>sports.presentation(feed,expected,sportsNow),/football state/);
});
test('Sports coverage rejects foreign authority URL territory or excess offers',()=>{
  for(const mutate of [
    f=>f.coverage.event.homeId='99',f=>f.coverage.sourceUrl+='&unexpected=1',f=>f.coverage.offers[0].sourceUrl+='?play=1',
    f=>f.coverage.offers[0].sourceUrl='https://video.example.test/game.m3u8',f=>f.coverage.offers[0].playback='direct',
    f=>f.coverage.offers[0].territory='verified',f=>f.coverage.offers[0].entitlement='authorized',f=>f.coverage.offers[0].reportedCountry='USA',
    f=>f.coverage.offers[0].broadcaster='x'.repeat(161),f=>f.coverage.offers[0].market='x'.repeat(65),
    f=>f.coverage.offers[0].broadcaster='Station\nInjected',
    f=>f.coverage.offers.push({...f.coverage.offers[0]}),
    f=>f.coverage.offers=Array.from({length:33},(_,i)=>({...f.coverage.offers[0],id:'entry-'+i}))
  ]){const feed=sportsFixture();mutate(feed);assert.throws(()=>sports.presentation(feed,sportsExpected,sportsNow));}
  const feed=sportsFixture();feed.coverage.offers=Array.from({length:32},(_,i)=>({...feed.coverage.offers[0],id:'entry-'+i}));assert.equal(sports.presentation(feed,sportsExpected,sportsNow).offers.length,32);
});
test('Sports detail validates selected identity and capability while keeping older envelopes readable',()=>{
  for(const mutate of [f=>f.event.id='1',f=>f.event.home.id='99',f=>f.event.away.id='22',f=>f.league='nhl',f=>f.capability.competition='nhl',f=>f.capability.dataAuthorization='licensed']){
    const feed=sportsFixture();mutate(feed);assert.throws(()=>sports.presentation(feed,sportsExpected,sportsNow));}
  const older=sportsFixture();delete older.progression;delete older.coverage;delete older.capability;
  assert.equal(sports.presentation(older,sportsExpected,sportsNow).rows.length,0);
});
test('Sports freshness never labels an aged or saved response as current',()=>{
  const feed=sportsFixture();assert.equal(sports.presentation(feed,sportsExpected,sportsNow+121000).stale,true);
  feed.stale=true;assert.match(sports.presentation(feed,sportsExpected,sportsNow).freshness,/Saved provider response/);
  feed.fetchedAt='2099-01-01T00:00:00Z';assert.throws(()=>sports.presentation(feed,sportsExpected,sportsNow),/update time/);
  feed.fetchedAt='not-a-date';assert.throws(()=>sports.presentation(feed,sportsExpected,sportsNow),/update time/);
});

test('typed Sports follows round-trip alongside the legacy seven without merging kinds',async()=>{
  const unfrozen=fixture();
  const old=unfrozen.client.preferences();
  delete old.followingTargets;
  old.following=['espn:nfl:team:10','espn:mls:team:12'];
  let saved=JSON.stringify(old);
  const storage={getItem:async()=>saved,setItem:async(_,value)=>{saved=value;}};
  const t=fixture({storage});
  await t.client.init();
  const team={competitionId:'espn:football:nfl',participantKind:'team',participantId:'10'};
  const member={...team,participantKind:'athlete'};
  assert.equal(t.client.followsTarget(team),true);
  assert.equal(t.client.followsTarget(member),false);
  await t.client.followTarget(team);
  await t.client.followTarget(member);
  assert.equal(t.client.follows({id:'10'},'nfl'),false);
  assert.deepEqual(t.client.preferences().following,['espn:mls:team:12']);
  const reloaded=fixture({storage});
  await reloaded.client.init();
  assert.equal(reloaded.client.followsTarget(member),true);
  assert.equal(reloaded.client.follows({id:'12'},'mls'),true);
  await assert.rejects(reloaded.client.followTarget({...member,participantId:'../10'}),/Choose an exact participant to follow/);
  assert.equal(reloaded.client.followsTarget(member),true);
});

test('Sports discovery uses the existing bounded anonymous route and excludes arbitrary transport fields',async()=>{
  const t=fixture();
  const request={operation:'publicSportsEventContests',competitionId:'espn:golf:pga',date:'2026-11-30',eventId:'round-1'};
  assert.throws(()=>t.client.sportDiscovery({...request,service:'https://example.test'}),/account or transport/);
  assert.equal(t.requests.length,0);
  await t.client.sportDiscovery(request);
  assert.equal(t.requests.length,1);
  assert.equal(t.requests[0].url,'https://public.bluefin.test/Bluefin/Public/v1/read');
  assert.equal(t.requests[0].options.credentials,'omit');
  assert.equal(t.requests[0].options.redirect,'error');
  assert.deepEqual(JSON.parse(t.requests[0].options.body),request);
  assert.equal(t.requests[0].options.headers.Authorization,undefined);
});

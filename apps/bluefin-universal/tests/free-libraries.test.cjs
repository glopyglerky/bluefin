'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const script=fs.readFileSync(path.join(__dirname,'../free-libraries.js'),'utf8');
const clone=value=>JSON.parse(JSON.stringify(value));
const source=(id,country)=>({id,title:id,description:'Reviewed collection',mediaTypes:['audio'],defaultEnabled:true,requiresAccount:false,
 eligibility:{kind:country?'countries':'worldwide',allowedCountries:country?[country]:[],eligible:!country},permittedActions:['play','openSource'],supportsSearch:true});
const item=(sourceId,id,extra={})=>({sourceId,id,title:id,kind:'audio',creator:'Fixture creator',description:'',
 sourceUrl:'https://media.test/credits/'+id,license:{name:'CC0',url:'https://creativecommons.org/publicdomain/zero/1.0/',label:'CC0'},attribution:'Fixture creator',
 allowedCountries:sourceId==='regional'?['US']:[],permittedActions:['play','openSource'],hasChildren:false,...extra});
function fixture(t,options={}){
 const requests=[],calls=[],saved=options.saved||new Map(),storage=options.storage||{getItem:key=>saved.get(key)||null,setItem:(key,value)=>saved.set(key,value)};
 let account={epoch:0,session:null},model;
 const context=vm.createContext({URL,TextEncoder,TextDecoder,Response,AbortController,setTimeout,clearTimeout,Date,performance});
 vm.runInContext(script,context);
 const engine={webFreeLibraryPrepare:raw=>{
  const input=JSON.parse(raw);calls.push(input);
  if(input.operation==='freeLibrarySources')return JSON.stringify({response:{schema:1,sources:options.sources||[source('world'),{...source('regional','US'),eligibility:{kind:'countries',allowedCountries:['US'],eligible:input.country==='US'}}]}});
  if(!input.enabled||!input.freeLibrariesEnabled)throw Error('Source disabled');
  if(input.sourceId==='regional'&&input.country!=='US')throw Error('Choose US explicitly');
  const overridden=options.prepare?.(input);if(overridden!==undefined)return JSON.stringify(overridden);
  if(input.operation==='freeLibraryBrowse')return JSON.stringify({response:{schema:1,sourceId:input.sourceId,items:[item(input.sourceId,'seed')],nextCursor:null}});
  if(input.operation==='freeLibraryPlan')return JSON.stringify({response:{schema:1,sourceId:input.sourceId,itemId:input.itemId,streamUrl:'https://media.test/'+input.itemId+'.mp3',mimeType:'audio/mpeg',item:item(input.sourceId,input.itemId)}});
  throw Error('Unexpected operation');
 },webFreeLibraryComplete:(request,body)=>JSON.stringify(options.complete?options.complete(JSON.parse(request),body):JSON.parse(body)),
 webExternalSourcePrepare:raw=>{const input=JSON.parse(raw);calls.push(input);if(!options.externalPrepare)throw Error('External fixture unavailable');return JSON.stringify(options.externalPrepare(input));},
 webExternalSourceComplete:(request,body)=>JSON.stringify(options.externalComplete?options.externalComplete(JSON.parse(request),body):JSON.parse(body))};
 Object.assign(engine,options.engine||{});
 const fetch=async(url,init)=>{requests.push({url,init});return options.fetch?.(url,init)||new Response('{}',{status:503});};
 model=context.BluefinFreeLibraries.create({storage,engine:async()=>engine,fetch,baseURI:options.baseURI||'https://bluefin.test/app',context:()=>account});
 t.after(()=>model.destroy());
 return {model,saved,requests,calls,api:context.BluefinFreeLibraries,setAccount:value=>account=value};
}
test('fresh shelves are bundled, use the Rust registry and require explicit regional selection',async t=>{
 const f=fixture(t);await f.model.refresh();assert.deepEqual(clone(f.model.items().map(row=>row.sourceId)),['world']);assert.equal(f.requests.length,0);
 assert.equal(f.model.snapshot().preferences.country,null);assert.equal(f.model.sourceEnabled('regional'),false);
 await f.model.setCountry('US');assert.equal(f.model.items().length,2);await f.model.setCountry('CA');assert.equal(f.model.items().length,1);
 assert(f.calls.every(call=>!Object.hasOwn(call,'account')&&!Object.hasOwn(call,'url')));
});
test('master, source and per-source title removal persist and restore without a server',async t=>{
 const f=fixture(t);await f.model.refresh();await f.model.removeItem('world','seed');assert.equal(f.model.items().length,0);
 const second=fixture(t,{saved:f.saved});await second.model.refresh();assert.equal(second.model.items().length,0);
 await second.model.restoreItems();assert.equal(second.model.items().length,1);
 await second.model.setSource('world',false);await assert.rejects(second.model.plan('world','seed'),/enabled/);
 const third=fixture(t,{saved:f.saved});await third.model.refresh();assert.equal(third.model.sourceEnabled('world'),false);
 await third.model.setEnabled(false);const fourth=fixture(t,{saved:f.saved});await fourth.model.refresh();assert.equal(fourth.model.snapshot().preferences.enabled,false);
 assert.equal(f.requests.length+second.requests.length+third.requests.length+fourth.requests.length,0);
});
test('malformed saved settings and the older master opt-out keep sources disabled',async t=>{
 for(const raw of ['{bad','{"enabled":true,"sourceOverrides":{"world":"yes"},"removedItemIds":[]}']){
  const f=fixture(t,{saved:new Map([['bluefin.freeLibraries.v1',raw]])});await f.model.refresh();assert.equal(f.model.snapshot().preferences.enabled,false);assert.equal(f.model.items().length,0);
 }
 const legacy=fixture(t,{saved:new Map([['bluefin.samplePack.enabled','false']])});await legacy.model.refresh();assert.equal(legacy.model.items().length,0);
});
test('live provider transport uses only the fixed Rust plan with no account credentials',async t=>{
 const f=fixture(t,{prepare:input=>input.query?{url:'https://catalog.test/api?q=fixture',maxBytes:2097152,sourceId:input.sourceId}:undefined,
 fetch:async()=>new Response(JSON.stringify({schema:1,sourceId:'world',items:[item('world','live')],nextCursor:null}))});
 await f.model.refresh();const value=await f.model.browse('world',{query:'fixture'});assert.equal(value.items[0].id,'live');
 const {url,init}=f.requests[0];assert.equal(url,'https://catalog.test/api?q=fixture');assert.equal(init.credentials,'omit');assert.equal(init.redirect,'error');
 assert.equal(init.referrerPolicy,'no-referrer');assert.deepEqual(clone(init.headers),{Accept:'application/json'});assert.equal(init.body,undefined);
});
test('a late provider response cannot revive a disabled source or cross an account change',async t=>{
 for(const change of ['source','account']){
  let release,started;const pendingFetch=new Promise(resolve=>started=resolve);
  const f=fixture(t,{prepare:input=>input.query?{url:'https://catalog.test/api',maxBytes:2097152,sourceId:input.sourceId}:undefined,
   fetch:async()=>{started();return new Promise(resolve=>release=()=>resolve(new Response(JSON.stringify({schema:1,sourceId:'world',items:[item('world','late')],nextCursor:null}))));}});
  await f.model.refresh();const work=f.model.browse('world',{query:'late'}),rejected=assert.rejects(work,{name:'AbortError'});await pendingFetch;
  if(change==='source')await f.model.setSource('world',false);else f.setAccount({epoch:1,session:{id:'new-account'}});
  release();await rejected;assert(!f.model.items().some(row=>row.id==='late'));
 }
});
test('page data is bounded while the caller retains real cursor boundaries for reverse scrolling',async t=>{
 const f=fixture(t,{prepare:input=>input.cursor?{response:{schema:1,sourceId:'world',items:Array.from({length:50},(_,i)=>item('world',input.cursor+'-'+i)),nextCursor:input.cursor+'x'}}:undefined});
 await f.model.refresh();for(let n=0;n<12;n++)await f.model.browse('world',{cursor:'page'+n});
 assert.equal(f.model.items().length,201);assert(!f.model.items().some(row=>row.id==='page0-0'));
 const reload=await f.model.browse('world',{cursor:'page0'});assert.equal(reload.items[0].id,'page0-0');assert.equal(f.model.items().length,201);
});
test('open-source-only items never receive an invented playback capability',async t=>{
 const f=fixture(t,{prepare:input=>input.operation==='freeLibraryPlan'?{response:{schema:1,sourceId:'world',itemId:'reference',streamUrl:'https://media.test/ignored.mp3',item:item('world','reference',{permittedActions:['openSource']})}}:undefined});
 await f.model.refresh();await assert.rejects(f.model.plan('world','reference'),/permitted playback plan/);
});
test('public plans reject app-origin media and bounded provider reads reject oversized documents',async t=>{
 const f=fixture(t,{prepare:input=>input.operation==='freeLibraryPlan'?{response:{schema:1,sourceId:'world',itemId:'seed',streamUrl:'https://bluefin.test/private/media',item:item('world','seed')}}:undefined});
 await f.model.refresh();await assert.rejects(f.model.plan('world','seed'),/permitted playback plan/);
 assert.equal(f.api.mediaURL('https://user:password@media.test/file'),null);
 assert.equal(f.api.publicURL('https://incompetech.com/music/royalty-free/index.html?isrc=USUAN1400037'),'https://incompetech.com/music/royalty-free/index.html?isrc=USUAN1400037');
 await assert.rejects(f.api.boundedText(new Response('x'.repeat(100)),new AbortController().signal,32),/too large/);
});

test('added source descriptors persist and later-page plans forward only the reviewed catalog cursor',async t=>{
 const descriptor={kind:'opds',url:'https://books.test/catalog.opds',title:'Books'},sourceId='external-'+ '1'.repeat(32),catalogCursor='opaque-reviewed-page';
 const externalItem=item(sourceId,'entry-'+ '2'.repeat(32),{kind:'book',catalogCursor,permittedActions:['read','openSource']});
 const externalPrepare=input=>{
  if(input.operation==='externalSourceInspect')return {response:{schema:1,descriptor,source:source(sourceId)}};
  assert.deepEqual(input.source,descriptor);assert.equal(input.enabled,true);assert.equal(input.freeLibrariesEnabled,true);
  if(input.operation==='externalSourceBrowse')return {response:{schema:1,sourceId,items:[externalItem],nextCursor:null}};
  assert.equal(input.operation,'externalSourcePlan');assert.equal(input.cursor,catalogCursor);assert.equal(input.itemId,externalItem.id);assert.equal(input.action,'read');
  assert.equal(input.streamUrl,undefined);return {response:{schema:1,sourceId,itemId:externalItem.id,streamUrl:'https://books.test/reviewed.pdf',mimeType:'application/pdf',item:externalItem}};
 };
 const f=fixture(t,{externalPrepare});await f.model.refresh();await f.model.addSource(descriptor);assert.equal(f.requests.length,0);
 await f.model.browse(sourceId);const plan=await f.model.plan(sourceId,externalItem.id,'read');assert.equal(plan.streamUrl,'https://books.test/reviewed.pdf');
 const restored=fixture(t,{saved:f.saved,externalPrepare});await restored.model.refresh();assert.deepEqual(clone(restored.model.descriptor(sourceId)),descriptor);
 await restored.model.removeSource(sourceId);assert.equal(restored.model.descriptor(sourceId),null);assert.equal(restored.model.sourceEnabled(sourceId),false);
});

test('complete audiobook collection follows every page beyond the visible four-page window',async t=>{
 const f=fixture(t,{prepare:input=>input.operation==='freeLibraryBrowse'&&input.parentItemId==='book'?(()=>{
  const page=input.cursor?Number(input.cursor.split('-')[1]):0,start=page*50,end=Math.min(start+50,275);
  return {response:{schema:1,sourceId:'world',items:Array.from({length:end-start},(_,i)=>item('world','chapter-'+(start+i))),nextCursor:end<275?'page-'+(page+1):null}};
 })():undefined});
 await f.model.refresh();const queue=await f.model.chapterQueue('world',{parentItemId:'book'});
 assert.equal(queue.length,275);assert.equal(queue[0].id,'chapter-0');assert.equal(queue.at(-1).id,'chapter-274');
 assert.equal(new Set(queue.map(row=>row.id)).size,275);assert(f.model.items().length<queue.length);
 assert.equal(f.calls.filter(row=>row.operation==='freeLibraryBrowse'&&row.parentItemId==='book').length,6);
 assert.equal(f.requests.length,0);
});
test('a complete audiobook fails closed on repeated pages, duplicate chapters and partial catalogs',async t=>{
 for(const kind of ['cycle','duplicate','empty-continuation','non-audio','too-large']){
  const f=fixture(t,{prepare:input=>input.operation==='freeLibraryBrowse'&&input.parentItemId==='book'?(()=>{
   const page=input.cursor?Number(input.cursor.split('-')[1]):0;
   const rows=kind==='empty-continuation'?[]:kind==='too-large'?Array.from({length:50},(_,i)=>item('world','chapter-'+(page*50+i))):
    [item('world',kind==='duplicate'?'repeated':'chapter-'+page,kind==='non-audio'?{kind:'movie'}:{})];
   return {response:{schema:1,sourceId:'world',items:rows,nextCursor:kind==='cycle'?'page-1':kind==='too-large'||page===0?'page-'+(page+1):null}};
  })():undefined});
  await f.model.refresh();await assert.rejects(f.model.chapterQueue('world',{parentItemId:'book'}),undefined,kind);
 }
});
test('source removal cancels an in-flight whole-book collection without a partial queue',async t=>{
 let release,started;const fetched=new Promise(resolve=>started=resolve);
 const f=fixture(t,{prepare:input=>input.parentItemId==='book'?{url:'https://catalog.test/book',maxBytes:2097152,sourceId:'world'}:undefined,
  fetch:async()=>{started();return new Promise(resolve=>release=()=>resolve(new Response(JSON.stringify({schema:1,sourceId:'world',items:[item('world','late')],nextCursor:null}))));}});
 await f.model.refresh();const work=f.model.chapterQueue('world',{parentItemId:'book'}),rejected=assert.rejects(work,{name:'AbortError'});
 await fetched;await f.model.setSource('world',false);release();await rejected;assert.equal(f.model.items().length,0);
});
test('later-page chapter plans retain their reviewed cursor after catalog windows are evicted',async t=>{
 const sourceId='external-'+ '3'.repeat(32),descriptor={kind:'catalog',url:'https://books.test/audio.json',title:'Complete audio'};
 const f=fixture(t,{externalPrepare:input=>{
  if(input.operation==='externalSourceInspect')return {response:{schema:1,descriptor,source:source(sourceId)}};
  if(input.operation==='externalSourceBrowse'){
   const page=Number(input.cursor?.slice(5)||0);
   return {response:{schema:1,sourceId,items:[item(sourceId,'chapter-'+page,{catalogCursor:'page-'+page})],nextCursor:page<5?'page-'+(page+1):null}};
  }
  assert.equal(input.operation,'externalSourcePlan');assert.equal(input.itemId,'chapter-0');assert.equal(input.cursor,'page-0');
  return {response:{schema:1,sourceId,itemId:input.itemId,streamUrl:'https://books.test/chapter-0.mp3',mimeType:'audio/mpeg',item:item(sourceId,input.itemId,{catalogCursor:'page-0'})}};
 }});
 await f.model.refresh();await f.model.addSource(descriptor);const queue=await f.model.chapterQueue(sourceId,{cursor:'page-0'});
 assert.equal(queue.length,6);assert(!f.model.items().some(row=>row.id==='chapter-0'));
 const plan=await f.model.plan(sourceId,queue[0].id,'play',undefined,queue[0].catalogCursor);assert.equal(plan.itemId,'chapter-0');
});

function completeBookFixture(t,options={}){
 const text='*** START OF THE PROJECT GUTENBERG EBOOK 11 ***\nSynthetic full text <script>is literal text</script>.\n*** END OF THE PROJECT GUTENBERG EBOOK 11 ***';
 const digest=require('node:crypto').createHash('sha256').update(text).digest('hex');
 const book=item('gutenberg','book-11',{kind:'book',permittedActions:['read','download','openSource']});
 const result={schema:1,sourceId:'gutenberg',itemId:'book-11',mimeType:'text/plain',byteCount:Buffer.byteLength(text),contentSha256:digest,item:book,text};
 const completions=[],preparations=[];
 const f=fixture(t,{...options,sources:[source('gutenberg')],engine:{
  webFreeBookPrepare:raw=>{
   const value=JSON.parse(raw);preparations.push(value);
   assert.equal(value.operation,'freeLibraryReadText');assert.equal(value.sourceId,'gutenberg');assert.equal(value.itemId,'book-11');
   assert.equal(value.enabled,true);assert.equal(value.freeLibrariesEnabled,true);
   return JSON.stringify({schema:1,sourceId:'gutenberg',itemId:'book-11',mimeType:'text/plain',byteCount:result.byteCount,contentSha256:digest,maxBytes:1048576});
  },
  webFreeBookComplete:(raw,body)=>{
   completions.push({request:JSON.parse(raw),body:JSON.parse(body)});
   // Synthetic binding of the portable validator; its real digest and
   // complete-edition rejection cases live in free_books.rs.
   assert.deepEqual(JSON.parse(body),result);return body;
  }},
  fetch:options.fetch||(()=>new Response(JSON.stringify(result),{headers:{'Content-Type':'application/json; charset=utf-8'}}))
 });
 return {...f,result,preparations,completions};
}
test('complete book reading uses only the anonymous same-origin operation and portable validation',async t=>{
 const f=completeBookFixture(t);await f.model.refresh();
 const result=await f.model.readBook('gutenberg','book-11');assert.deepEqual(clone(result),f.result);
 assert.equal(f.completions.length,1);assert.equal(f.requests.length,1);
 const request=f.requests[0];assert.equal(request.url,'https://bluefin.test/Bluefin/Public/v1/read');
 assert.equal(request.init.method,'POST');assert.equal(request.init.mode,'same-origin');
 assert.equal(request.init.credentials,'omit');assert.equal(request.init.redirect,'error');
 assert.equal(request.init.referrerPolicy,'no-referrer');assert.equal(request.init.cache,'no-store');
 assert.deepEqual(clone(request.init.headers),{Accept:'application/json','Content-Type':'application/json'});
 assert.deepEqual(JSON.parse(request.init.body),{operation:'freeLibraryReadText',sourceId:'gutenberg',itemId:'book-11',country:'unselected',enabled:true,freeLibrariesEnabled:true});
});
test('late complete-book replies cannot survive source master account or explicit cancellation',async t=>{
 for(const exit of ['source','master','account','cancel']){
  let release,started;const began=new Promise(resolve=>started=resolve);
  const f=completeBookFixture(t,{fetch:()=>{started();return new Promise(resolve=>release=()=>resolve(new Response(JSON.stringify(f.result),{headers:{'Content-Type':'application/json'}})));}});
  await f.model.refresh();const controller=new AbortController();
  const pending=f.model.readBook('gutenberg','book-11',controller.signal),rejected=assert.rejects(pending,{name:'AbortError'});await began;
  if(exit==='source')await f.model.setSource('gutenberg',false);
  else if(exit==='master')await f.model.setEnabled(false);
  else if(exit==='account')f.setAccount({epoch:1,session:{id:'other'}});
  else controller.abort();
  release();await rejected;assert.equal(f.completions.length,0,exit);
 }
});
test('the book reader rejects incomplete unexpected or oversized service replies',async t=>{
 for(const kind of ['partial','wrong-item','html','oversized','redirect']){
  const f=completeBookFixture(t,{fetch:()=>{
   if(kind==='html')return new Response('<html>not a book</html>',{headers:{'Content-Type':'text/html'}});
   if(kind==='oversized')return new Response('{}',{headers:{'Content-Type':'application/json','Content-Length':'2097153'}});
   if(kind==='redirect'){const reply=new Response(JSON.stringify(f.result),{headers:{'Content-Type':'application/json'}});Object.defineProperty(reply,'redirected',{value:true});return reply;}
   const body={...f.result,...(kind==='partial'?{text:'partial'}:{itemId:'book-1342'})};
   return new Response(JSON.stringify(body),{headers:{'Content-Type':'application/json'}});
  }});
  await f.model.refresh();await assert.rejects(f.model.readBook('gutenberg','book-11'),undefined,kind);
 }
});
test('disabled hidden and insecure book reads fail before a network request',async t=>{
 for(const kind of ['master','source','hidden','origin']){
  const f=completeBookFixture(t,{...(kind==='origin'?{baseURI:'http://bluefin.test/app'}:{})});await f.model.refresh();
  if(kind==='master')await f.model.setEnabled(false);
  if(kind==='source')await f.model.setSource('gutenberg',false);
  if(kind==='hidden')await f.model.removeItem('gutenberg','book-11');
  await assert.rejects(f.model.readBook('gutenberg','book-11'));assert.equal(f.requests.length,0,kind);
 }
});

test('CORS-rejected provider reads retain the exact anonymous Rust operation through the app service',async t=>{
 const f=fixture(t,{prepare:input=>input.query?{url:'https://catalog.example.org/api',maxBytes:2097152,sourceId:input.sourceId}:undefined,
  fetch:async(url,init)=>{
   if(new URL(url).hostname==='catalog.example.org')throw new TypeError('CORS unavailable');
   assert.equal(new URL(url).pathname,'/Bluefin/Public/v1/read');
   return new Response(JSON.stringify({schema:1,sourceId:'world',items:[item('world','real')],nextCursor:null}),{headers:{'Content-Type':'application/json'}});
  }});
 await f.model.refresh();const page=await f.model.browse('world',{query:'specific'});
 assert.equal(page.items[0].id,'real');assert.equal(f.requests.length,2);
 const second=f.requests[1];assert.equal(second.init.credentials,'omit');assert.equal(second.init.mode,'same-origin');
 assert.deepEqual(clone(second.init.headers),{Accept:'application/json','Content-Type':'application/json'});
 const request=JSON.parse(second.init.body);assert.equal(request.operation,'freeLibraryBrowse');assert.equal(request.query,'specific');
 assert(!('url' in request));assert(!('token' in request));assert(!('account' in request));
});
function resourceFixture(t,options={}){
 const book=item('world','ebook-123',{kind:'book',permittedActions:['read','download','openSource']});
 const text='A complete new catalog book.\nEnd of the original text.';
 const result={schema:1,sourceId:'world',itemId:book.id,mimeType:'text/plain',byteCount:Buffer.byteLength(text),
  contentSha256:require('node:crypto').createHash('sha256').update(text).digest('hex'),item:book,text};
 const completions=[],prepared=[];
 const f=fixture(t,{...options,engine:{
  webPublicResourcePrepare:raw=>{const input=JSON.parse(raw);prepared.push(input);assert.equal(input.operation,'freeLibraryResource');
   assert.equal(input.itemId,book.id);assert.equal(input.action,'read');
   return JSON.stringify({schema:1,sourceId:'world',itemId:book.id,maxTextBytes:4194304,maxBinaryBytes:8388608,maxResponseBytes:12582912,mimeTypes:['text/plain']});},
  webPublicResourceComplete:(raw,body)=>{completions.push(JSON.parse(raw));assert.deepEqual(JSON.parse(body),result);return body;}
 },fetch:options.fetch||(()=>new Response(JSON.stringify(result),{headers:{'Content-Type':'application/json'}}))});
 return {...f,result,prepared,completions};
}
test('new complete catalog books use the fresh resource operation with no caller asset URL',async t=>{
 const f=resourceFixture(t);await f.model.refresh();const result=await f.model.readResource('world','ebook-123');
 assert.deepEqual(clone(result),f.result);assert.equal(f.requests.length,1);assert.equal(f.completions.length,1);
 const wire=JSON.parse(f.requests[0].init.body);
 assert.deepEqual(wire,{operation:'freeLibraryResource',sourceId:'world',country:'unselected',enabled:true,freeLibrariesEnabled:true,itemId:'ebook-123',action:'read'});
 assert.equal(f.requests[0].init.credentials,'omit');assert.equal(f.requests[0].init.redirect,'error');
});
test('late complete resource replies lose source country account and explicit cancellation ownership',async t=>{
 for(const change of ['source','country','account','cancel']){
  let finish,begin;const began=new Promise(resolve=>begin=resolve);
  const f=resourceFixture(t,{fetch:()=>{begin();return new Promise(resolve=>finish=()=>resolve(new Response(JSON.stringify(f.result),{headers:{'Content-Type':'application/json'}})));}});
  await f.model.refresh();const controller=new AbortController();
  const pending=f.model.readResource('world','ebook-123','read',controller.signal),rejected=assert.rejects(pending,{name:'AbortError'});await began;
  if(change==='source')await f.model.setSource('world',false);else if(change==='country')await f.model.setCountry('CA');
  else if(change==='account')f.setAccount({epoch:1,session:{id:'new'}});else controller.abort();
  finish();await rejected;assert.equal(f.completions.length,0,change);
 }
});
test('resource MIME size and integrity failures cannot reach the reader',async t=>{
 for(const change of ['mime','size','body']){
  const f=resourceFixture(t,{fetch:()=>new Response(change==='body'?JSON.stringify({...f.result,text:'truncated'}):JSON.stringify(f.result),
   {headers:{'Content-Type':change==='mime'?'text/html':'application/json',...(change==='size'?{'Content-Length':'12582913'}:{})}})});
  await f.model.refresh();await assert.rejects(f.model.readResource('world','ebook-123'));
 }
});
function directoryFixture(t,options={}){
 const f=fixture(t),requests=[];let context={epoch:0,session:null},enabled=true;
 const client=f.api.createDirectory({storage:{getItem(){return null;},setItem(){}},baseURI:'https://bluefin.test/app',
  context:()=>context,enabled:()=>enabled,fetch:async(url,init)=>{requests.push({url,init});return options.fetch?.(url,init)||new Response(JSON.stringify(directoryPage()),{headers:{'Content-Type':'application/json'}});}});
 t.after(()=>client.destroy());return {client,requests,api:f.api,setContext:value=>context=value,setEnabled:value=>enabled=value};
}
function directoryChannel(){
 return {id:'public-live-iptv-'+'a'.repeat(24),name:'Real public channel',description:'Public news',
  streamUrl:'https://media.example.org/live/index.m3u8',sourceUrl:'https://broadcaster.example.org/',
  licenseUrl:'https://github.com/iptv-org/iptv#legal',credit:'Broadcast rights remain with the broadcaster.',country:'US',categories:['news']};
}
function directoryPage(){return {schema:1,providerId:'iptv-org',items:[directoryChannel()],nextCursor:null,total:1,sourceUrl:'https://iptv-org.github.io/',notice:'Regional restrictions and broadcaster rights apply.'};}
test('public directory browse and fresh playback use exact identities without account authority',async t=>{
 const f=directoryFixture(t,{fetch:(_url,init)=>new Response(JSON.stringify(JSON.parse(init.body).operation==='publicLiveDirectoryPlan'?directoryChannel():directoryPage()),{headers:{'Content-Type':'application/json'}})});
 const page=await f.client.browse({query:'news'});const plan=await f.client.plan(page.items[0].id);
 assert.equal(plan.streamUrl,directoryChannel().streamUrl);assert.equal(f.requests.length,2);
 for(const request of f.requests){assert.equal(new URL(request.url).pathname,'/Bluefin/Public/v1/read');assert.equal(request.init.credentials,'omit');assert.equal(request.init.redirect,'error');
  assert.deepEqual(clone(request.init.headers),{Accept:'application/json','Content-Type':'application/json'});const value=JSON.parse(request.init.body);assert(!('url' in value));assert(!('token' in value));assert(!('account' in value));}
 assert.equal(JSON.parse(f.requests[1].init.body).channelId,directoryChannel().id);
});
test('public directory cannot publish an obsolete source country account or stopped request',async t=>{
 for(const change of ['source','country','account','cancel','master']){
  let finish,begin;const began=new Promise(resolve=>begin=resolve);
  const f=directoryFixture(t,{fetch:()=>{begin();return new Promise(resolve=>finish=()=>resolve(new Response(JSON.stringify(directoryPage()),{headers:{'Content-Type':'application/json'}})));}});
  const pending=f.client.browse(),rejected=assert.rejects(pending,{name:'AbortError'});await began;
  if(change==='source')f.client.setEnabled(false);else if(change==='country')f.client.setCountry('CA');else if(change==='account')f.setContext({epoch:1,session:{}});
  else if(change==='master')f.setEnabled(false);else f.client.cancel();
  finish();await rejected;
 }
});
test('public directory rejects forged identity range credentials and changed playback selection',async t=>{
 for(const alter of [
  value=>({...value,total:2}),value=>({...value,items:[{...directoryChannel(),streamUrl:'https://media.example.org/live/index.m3u8?access_token=x'}]}),
  value=>({...value,items:[{...directoryChannel(),licenseUrl:'https://example.org/invented-license'}]})
 ]){
  const f=directoryFixture(t,{fetch:()=>new Response(JSON.stringify(alter(directoryPage())),{headers:{'Content-Type':'application/json'}})});
  await assert.rejects(f.client.browse());
 }
 const f=directoryFixture(t,{fetch:()=>new Response(JSON.stringify({...directoryChannel(),id:'public-live-iptv-'+'b'.repeat(24)}),{headers:{'Content-Type':'application/json'}})});
 await assert.rejects(f.client.plan(directoryChannel().id));const before=f.requests.length;
 await assert.rejects(f.client.plan('https://media.example.org/anything'));assert.equal(f.requests.length,before);
});
test('public HLS keeps every resource on the admitted origin and rejects ambiguous encryption attributes',t=>{
 const f=fixture(t),base='https://media.example.org/live/index.m3u8';
 assert.equal(f.api.publicManifest('#EXTM3U\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:6,\nsegment.ts\n',base).startsWith('#EXTM3U'),true);
 for(const line of ['#EXT-X-KEY:METHOD=AES-128,X=METHOD=NONE','#EXT-X-KEY:METHOD=NONE,METHOD=NONE',
  '#EXT-X-KEY:METHOD="NONE"','#EXT-X-SESSION-KEY:METHOD=NONE','#EXT-X-MAP:URI="https://other.example.org/init.mp4"','https://other.example.org/segment.ts'])
  assert.throws(()=>f.api.publicManifest('#EXTM3U\n'+line+'\n',base));
 assert.throws(()=>f.api.publicStreamTarget('https://media.example.org/segment.ts?token=x',base));
});

function hlsLoaderFixture(t,fetch){
 const f=fixture(t),sandbox={performance,setTimeout,clearTimeout,console,AbortController};sandbox.self=sandbox;
 vm.runInNewContext(fs.readFileSync(path.join(__dirname,'../vendor/hls.light.min.js'),'utf8'),sandbox,{filename:'packaged-hls.light.min.js'});
 const base='https://media.example.org/live/index.m3u8',requests=[];let active=true;
 const Loader=f.api.publicHlsLoader(sandbox.Hls.DefaultConfig.loader,{
  current(){if(!active)throw Object.assign(Error('Source changed'),{name:'AbortError'});},
  target:url=>f.api.publicStreamTarget(url,base),
  fetch:async(url,init)=>{requests.push({url,init});return fetch(url,init);}
 });
 const loaders=[];
 function load(fields={}){
  const loader=new Loader({});loaders.push(loader);
  return new Promise((resolve,reject)=>loader.load({type:'manifest',responseType:'text',url:base,...fields},{
   timeout:10000,loadPolicy:{maxLoadTimeMs:10000,timeoutRetry:null,errorRetry:null}
  },{onSuccess:(response,stats)=>resolve({response,stats}),onError:error=>reject(Error(error.text)),
   onTimeout:()=>reject(Error('Public load timed out')),onAbort:()=>reject(Error('Public load aborted'))}));
 }
 t.after(()=>loaders.forEach(loader=>loader.destroy()));
 return {load,requests,retire:()=>{active=false;}};
}
test('the actual packaged Hls lifecycle fetches anonymous complete manifests and exact byte ranges',async t=>{
 const f=hlsLoaderFixture(t,(_url,init)=>init.headers.Range?
  new Response(Uint8Array.of(1,2,3,4),{status:206,headers:{'Content-Range':'bytes 4-7/12'}}):
  new Response('#EXTM3U\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:6,\npart.ts\n'));
 const manifest=await f.load();assert.match(manifest.response.data,/part.ts/);assert(manifest.stats.loaded>0);
 const part=await f.load({type:'media-fragment',responseType:'arraybuffer',url:'https://media.example.org/live/part.ts',rangeStart:4,rangeEnd:8});
 assert.deepEqual(Array.from(new Uint8Array(part.response.data)),[1,2,3,4]);
 for(const request of f.requests){assert.equal(request.init.credentials,'omit');assert.equal(request.init.redirect,'error');assert.equal(request.init.referrerPolicy,'no-referrer');assert.equal(request.init.cache,'no-store');}
 assert.deepEqual(clone(f.requests[1].init.headers),{Range:'bytes=4-7'});
});
test('public adaptive loading rejects redirects encryption oversized bodies and changed range acknowledgements',async t=>{
 for(const kind of ['redirect','encrypted','oversized','range']){
  const f=hlsLoaderFixture(t,()=>{
   if(kind==='redirect'){const response=new Response('#EXTM3U\npart.ts\n');Object.defineProperty(response,'redirected',{value:true});return response;}
   if(kind==='encrypted')return new Response('#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI="key"\npart.ts\n');
   if(kind==='oversized')return new Response(new Uint8Array(2097153));
   return new Response(Uint8Array.of(1,2,3,4),{status:206,headers:{'Content-Range':'bytes 5-8/12'}});
  });
  await assert.rejects(f.load(kind==='range'?{type:'media-fragment',responseType:'arraybuffer',url:'https://media.example.org/live/part.ts',rangeStart:4,rangeEnd:8}:{}),undefined,kind);
 }
});
test('an adaptive response that finishes after source retirement is never delivered to Hls',async t=>{
 let release,begin;const began=new Promise(resolve=>begin=resolve);
 const f=hlsLoaderFixture(t,()=>{begin();return new Promise(resolve=>release=()=>resolve(new Response('#EXTM3U\npart.ts\n')));});
 const work=f.load(),rejected=assert.rejects(work,/Source changed/);await began;f.retire();release();await rejected;
});

test('an exact directory playback identity still obeys the current broadcaster-country filter',async t=>{
 const f=directoryFixture(t,{fetch:()=>new Response(JSON.stringify(directoryChannel()),{headers:{'Content-Type':'application/json'}})});
 f.client.setCountry('CA');await assert.rejects(f.client.plan(directoryChannel().id),/selected channel changed/);
 assert.equal(JSON.parse(f.requests[0].init.body).country,'CA');
 f.client.setCountry('US');assert.equal((await f.client.plan(directoryChannel().id)).country,'US');
});

test('an anonymous public guide remains available with only the two built-in stations enabled',async t=>{
 const id='public-live-ebs';
 const f=directoryFixture(t,{fetch:()=>new Response(JSON.stringify({programs:[{channelId:id,title:'Broadcast',start:'2026-12-04T16:00:00Z',end:'2026-12-04T17:00:00Z'}]}),{headers:{'Content-Type':'application/json'}})});
 f.client.setEnabled(false);
 const rows=await f.client.guide([id]);
 assert.equal(f.api.nowNext(rows[id],Date.parse('2026-12-04T16:45:00Z')).now.title,'Broadcast');
 assert.equal(f.api.nowNext(rows[id],Date.parse('2026-12-04T17:00:00Z')).now,null);
 assert.equal(f.requests.length,1);
});

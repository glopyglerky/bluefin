const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const source=fs.readFileSync(path.join(__dirname,'../web/app.js'),'utf8');
const html=fs.readFileSync(path.join(__dirname,'../web/index.html'),'utf8');
class Element {
 constructor(tag){this.tagName=tag.toUpperCase();this.children=[];this.attributes={};this.dataset={};this.style={setProperty(k,v){this[k]=String(v);},getPropertyValue(k){return this[k]||'';}};this.className='';this.value='';this.text='';this.classList={add(){},remove(){},toggle(){}};}
 appendChild(child){if(child.parentNode)child.remove();this.children.push(child);child.parentNode=this;return child;}
 insertBefore(child,before){const index=this.children.indexOf(before);if(index<0)return this.appendChild(child);this.children.splice(index,0,child);child.parentNode=this;return child;}
 removeAttribute(k){delete this.attributes[k];if(k==='src')this.src='';}
 get firstChild(){return this.children[0];} get lastChild(){return this.children.at(-1);}
 set textContent(value){this.text=String(value);this.children=[];}get textContent(){return this.text+this.children.map(x=>x.textContent||'').join(' ');}
 setAttribute(k,v){this.attributes[k]=String(v);}getAttribute(k){return this.attributes[k]??null;}addEventListener(){}focus(){}scrollIntoView(){}
 querySelector(selector){return this.querySelectorAll(selector)[0]||null;}
 querySelectorAll(selector){return this.children.flatMap(child=>[...(selector[0]==='.'?child.className.split(' ').includes(selector.slice(1)):selector.split(',').map(x=>x.toUpperCase()).includes(child.tagName))?[child]:[],...child.querySelectorAll(selector)]);}
 contains(node){return this===node||this.children.some(child=>child.contains(node));}
 remove(){if(this.parentNode)this.parentNode.children=this.parentNode.children.filter(x=>x!==this);this.parentNode=null;}
}
async function setup(reply,options={}){
 const nodes=new Map(),requests=[],nativeCommands=[],events={},user='11111111111141118111111111111111';
 const owners=new Map();let saved=null;
 let finishStartup;const ready=new Promise(resolve=>finishStartup=resolve);
 const node=id=>{if(!nodes.has(id))nodes.set(id,new Element('div'));return nodes.get(id);};
 const document={getElementById:node,createElement:tag=>{const value=new Element(tag);value.focus=()=>{document.activeElement=value;};if(options.measure)value.getBoundingClientRect=()=>options.measure(value);return value;},createDocumentFragment:()=>new Element('fragment'),
  body:new Element('body'),activeElement:new Element('button'),querySelectorAll:()=>[],querySelector:()=>new Element('button'),addEventListener(name,callback){events['document:'+name]=callback;}};
 const transport=async(url,options)=>{const u=new URL(url);requests.push({url:u,options});const result=await reply?.(u,options);
  return result||new Response(JSON.stringify(u.pathname==='/Bluefin/TV/v1'?{version:1,mediaLease:true}:u.pathname==='/Bluefin/Home/Recommendations'?{recommendations:[]}:u.pathname==='/Movies/Recommendations'?[]:{Items:[],TotalRecordCount:0}),{headers:{'Content-Type':'application/json'}});};
 const context=vm.createContext({document,location:new URL('https://bluefin.test'),URL,fetch:transport,Response,AbortController,Uint8Array,Blob,Map,Set,TextEncoder,TextDecoder,
  setTimeout,clearTimeout,setInterval(){},clearInterval(){},localStorage:{getItem(){throw Error('Unavailable');}},getComputedStyle:()=>({visibility:'visible'})});
 context.window=context;context.addEventListener=(name,callback)=>{events[name]=callback;};context.scrollTo=()=>{};
 context.BluefinPolicy={load:()=>Promise.resolve(),apply:options.apply||(()=>({}))};context.BluefinPlatform={name:'Test TV',init(){finishStartup();},exit(){},position:()=>({}),stop(){}};
 vm.runInContext(fs.readFileSync(path.join(__dirname,'../web/account-client.js'),'utf8'),context);
 context.BluefinTVDeviceEngine={load:async()=>({async webTVAccount(raw){
  const command=JSON.parse(raw);nativeCommands.push(command);let value=await options.native?.(command);
  if(value===undefined){
   if(command.op==='begin'){
    if(!owners.has(command.code))owners.set(command.code,{kind:'connected',handle:'bluefin-mesh-v1:'+(owners.size+1).toString(16).padStart(64,'0'),user});
    value=saved=owners.get(command.code);
   }else if(command.op==='resume')value=saved||{kind:'empty'};
   else if(command.op==='discard'||command.op==='logout'){saved=null;value={kind:'empty'};}
   else if(command.op==='request'){
    assert.equal(command.handle,saved?.handle,'catalogue requests retain the captured native owner');
    const url=new URL('/'+command.path,'https://bluefin.test');for(const pair of command.query)url.searchParams.append(...pair);
    const response=await transport(url.href,{method:command.method,body:command.body===null?undefined:JSON.stringify(command.body),headers:{'Content-Type':'application/json'}});
    if(!response.ok)throw Object.assign(Error('The captured library refused the request.'),{status:response.status});
    value=await response.json();
   }else value=null;
  }
  return JSON.stringify(value);
 },webTVAccountCancel(){nativeCommands.push({op:'cancelJobs'});}})};
 if(options.public){
  vm.runInContext(fs.readFileSync(path.join(__dirname,'../web/live-directory.js'),'utf8'),context);
 vm.runInContext(fs.readFileSync(path.join(__dirname,'../web/sports-presentation.js'),'utf8'),context);
  vm.runInContext(fs.readFileSync(path.join(__dirname,'../web/youtube-catalog.js'),'utf8'),context);
  vm.runInContext(fs.readFileSync(path.join(__dirname,'../web/public.js'),'utf8'),context);
 }
  if(options.prepare)options.prepare({document,node,context});
  vm.runInContext(source.replace(/\}\(\)\);\s*$/,"globalThis.contract={freeTV,playPublicTV,playPublicDirectory,playLibrary,handoffPublic,step,publicClient:function(){return publicSurface&&publicSurface.client;},stop,report,browse,show,search,searchMore,searchCall,homeRecommendations,holdPlaybackRetirement:function(wait){peerAudio={active:()=>false,stop:()=>wait};},setAccount:async function(code){if(code)await accountClient.begin(code);else await accountClient.discard();token=accountClient.session?.handle||'';user=accountClient.session?.user||'';},state:function(){return {epoch:epoch,viewName:viewName,searchState:searchState,publicPlaying:publicPlaying,current:current,controlsVisible:controlsVisible};}};}());"),context);
 await ready;await until(()=>nativeCommands.some(command=>command.op==='resume'));await new Promise(setImmediate);
 await context.contract.setAccount(options.signedOut?'':'MC1-fixture-account');
 return {ui:context.contract,requests,nativeCommands,content:node('content'),nodes,user,context,document,events,ready};
}
const json=(value,status=200)=>new Response(JSON.stringify(value),{status,headers:{'Content-Type':'application/json'}});
test('smart TV primary navigation has the six requested categories with separate utilities',()=>{
 const nav=html.match(/<nav id="nav"[\s\S]*?<\/nav>/)[0];
 assert.deepEqual([...nav.matchAll(/<button[^>]*>([^<]*)<\/button>/g)].map(match=>match[1]),['Home','Sports','TV Shows','Movies','Live TV','Music']);
 assert.match(html,/id="utilities"/);assert.match(html,/data-view="collections"/);
});
test('smart TV refined search queries every server page and counts duplicate source rows',async()=>{
 const a={Id:'22222222222242228222222222222222',Name:'A',Type:'Movie'},b={Id:'33333333333343338333333333333333',Name:'B',Type:'Movie'};
 const t=await setup(u=>u.searchParams.get('SearchTerm')==='sea'?json({Items:u.searchParams.get('StartIndex')==='0'?[a,a]:[b],TotalRecordCount:3}):undefined);
 await t.ui.show('search');await t.ui.search('sea',{scope:'movies',studioID:'44444444444444448444444444444444',tag:'Service: Acme+',collectionID:'55555555555545558555555555555555'});
 await t.ui.searchMore('library');
 const requests=t.requests.filter(r=>r.url.searchParams.get('SearchTerm')==='sea');
 assert.equal(requests.length,2);assert.equal(requests[1].url.searchParams.get('StartIndex'),'2');
 for(const {url}of requests){assert.equal(url.searchParams.get('IncludeItemTypes'),'Movie');assert.equal(url.searchParams.get('StudioIds'),'44444444444444448444444444444444');assert.equal(url.searchParams.get('Tags'),'Service: Acme+');assert.equal(url.searchParams.get('ParentId'),'55555555555545558555555555555555');}
 assert.deepEqual(Array.from(t.ui.state().searchState.pages[0].items,x=>x.Name),['A','B']);
});
test('smart TV broad search includes artists and live programme endpoints',async()=>{
 const t=await setup();await t.ui.show('search');await t.ui.search('sea',{scope:'all'});
 assert(t.requests.some(r=>r.url.pathname==='/Artists'));assert(t.requests.some(r=>r.url.pathname==='/LiveTv/Programs'));assert(t.requests.some(r=>r.url.pathname==='/LiveTv/Channels'));
});
test('smart TV home never changes a denied recommendation request into legacy access',async()=>{
 for(const status of [404,403]){
  const t=await setup(u=>u.pathname==='/Bluefin/Home/Recommendations'?json({},status):u.pathname==='/Movies/Recommendations'?json([]):undefined);
  await t.ui.show('home');
  assert.equal(t.requests.filter(r=>r.url.pathname==='/Movies/Recommendations').length,status===404?1:0);
 }
});

test('smart TV metadata controls survive initial search and changed search generations',async()=>{
 let finish;
 const t=await setup(async u=>{
  if(u.pathname==='/Studios'){await new Promise(resolve=>finish=resolve);return json({Items:[{Id:'44444444444444448444444444444444',Name:'Studio from server'}],TotalRecordCount:1});}
  if(u.pathname==='/Items/Filters2')return json({Tags:['Service: Acme+']});
 });
 await t.ui.show('search');await t.ui.search('later',{scope:'movies'});
 finish();for(let n=0;n<20;n++)await new Promise(setImmediate);
 assert.match(t.content.textContent,/Studio from server/);assert.match(t.content.textContent,/Service: Acme\+/);
});

test('smart TV artist selection pages through credited media instead of a folder',async()=>{
 const t=await setup(),artist='77777777777747778777777777777777';
 for(const start of [0,40])await t.ui.browse({Id:artist,Name:'Account artist',Type:'MusicArtist'},start);
 const requests=t.requests.filter(request=>request.url.searchParams.get('ArtistIds')===artist);
 assert.equal(requests.length,2);assert.equal(requests[1].url.searchParams.get('StartIndex'),'40');
 for(const {url}of requests){assert.equal(url.searchParams.has('ParentId'),false);assert.equal(url.searchParams.get('IncludeItemTypes'),'MusicAlbum,Audio,MusicVideo');}
});

test('smart TV guide clock clamps elapsed fill and retains remote programme focus until exit',async()=>{
 let now=Date.parse('2026-11-28T12:45:00Z');
 const channel={Id:'aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa',Name:'Fixture channel',Number:'7'};
 const programmes=[
  {ChannelId:channel.Id,Name:'First programme',StartDate:'2026-11-28T12:00:00Z',EndDate:'2026-11-28T13:00:00Z'},
  {ChannelId:channel.Id,Name:'Second programme',StartDate:'2026-11-28T13:00:00Z',EndDate:'2026-11-28T14:00:00Z'}
 ];
 const t=await setup(u=>u.pathname==='/LiveTv/Channels'?json({Items:[channel],TotalRecordCount:1}):
  u.pathname==='/LiveTv/Programs'?json({Items:programmes}):undefined);
 t.context.Date=class extends Date{constructor(...args){super(...(args.length?args:[now]));}static now(){return now;}};
 const intervals=new Map();let next=0;
 t.context.setInterval=(callback,delay)=>{const id=++next;intervals.set(id,{callback,delay});return id;};
 t.context.clearInterval=id=>intervals.delete(id);
 await t.ui.show('guide');
 const grid=t.content.querySelector('.guide-scroll'),marker=grid.querySelector('.guide-current-time'),cells=grid.querySelectorAll('.guide-cell');
 const first=cells[0],second=cells[1],control=first.querySelector('button');
 assert(control&&marker);assert.match(marker.textContent,/Now /);
 assert.equal(grid.querySelectorAll('.guide-now').length,0);
 assert.equal(grid.style.getPropertyValue('--guide-now-position'),'12.5%');
 assert.equal(first.style.getPropertyValue('--guide-elapsed-percent'),'50%');
 t.document.activeElement=control;control.onclick();
 assert.match(t.content.querySelector('.guide-selection').textContent,/First programme/);
 const timer=[...intervals.values()].find(x=>x.delay===30000);assert(timer);const requests=t.requests.length;
 now=Date.parse('2026-11-28T13:15:00Z');timer.callback();
 assert.equal(grid.style.getPropertyValue('--guide-now-position'),'37.5%');
 assert.equal(first.style.getPropertyValue('--guide-elapsed-percent'),'100%');
 assert.equal(second.style.getPropertyValue('--guide-elapsed-percent'),'25%');
 assert.equal(t.document.activeElement,control);assert.equal(first.querySelector('button'),control);
 for(const [at,position,fill]of [['2026-11-28T12:29:59Z','0%','0%'],['2026-11-28T14:30:01Z','100%','100%']]){
  now=Date.parse(at);timer.callback();assert.equal(marker.hidden,true);
  assert.equal(grid.style.getPropertyValue('--guide-now-position'),position);assert.equal(first.style.getPropertyValue('--guide-elapsed-percent'),fill);
 }
 assert.equal(t.requests.length,requests,'clock ticks do not reload channel data or move the guide window');
 t.events.pagehide();assert.equal(intervals.size,0);
});

async function until(predicate){for(let i=0;i<100;i++){if(predicate())return;await new Promise(setImmediate);}throw Error('Expected UI state did not arrive.');}
test('smart TV approval uses the native embedded QR at full size and checks the same saved request',async()=>{
 const approval={code:'MC1-APPROVAL-FIXTURE',image:'data:image/svg+xml;base64,PHN2Zy8+',enrollmentReady:false};
 const t=await setup(undefined,{signedOut:true,native:command=>['requestAccess','approvalStatus'].includes(command.op)?approval:undefined});
 t.nodes.get('requestApproval').onclick();await until(()=>t.nodes.get('deviceChallenge')?.querySelector('img'));
 let image=t.nodes.get('deviceChallenge').querySelector('img');
 assert.equal(image.width,320);assert.equal(image.height,320);assert.equal(image.src,approval.image);
 assert.match(t.nodes.get('deviceChallenge').textContent,/MC1-APPROVAL-FIXTURE/);
 t.nodes.get('deviceChallenge').querySelectorAll('button').find(button=>button.textContent==='Check approval').onclick();
 await until(()=>t.nativeCommands.some(command=>command.op==='approvalStatus'));await new Promise(setImmediate);
 image=t.nodes.get('deviceChallenge').querySelector('img');assert.equal(image.src,approval.image);
 assert.equal(t.nativeCommands.filter(command=>command.op==='requestAccess').length,1);
 t.nodes.get('discardAccount').onclick();await until(()=>t.nodes.get('deviceChallenge').hidden);
 assert.equal(t.nativeCommands.filter(command=>command.op==='discard').length,2,'explicit discard retires the saved request after fixture setup');
 assert.equal(t.requests.length,0,'embedded approval images never use a library URL or HTTP authentication');
});

test('smart TV approval rejects remote or non-image QR sources without making a credential request',async()=>{
 for(const image of ['https://bluefin.test/Bluefin/Accounts/Passkey/QR/fixture','file:///tmp/qr','data:image/svg+xml,<svg/>','data:text/html;base64,PHN2Zy8+']){
  const t=await setup(undefined,{signedOut:true,native:command=>command.op==='requestAccess'?{code:'MC1-SAVED-APPROVAL',image}:undefined});
  t.nodes.get('requestApproval').onclick();await until(()=>t.nodes.get('deviceChallenge')?.textContent.includes('MC1-SAVED-APPROVAL'));
  assert.equal(t.nodes.get('deviceChallenge').querySelector('img'),null,image);assert.equal(t.requests.length,0);
  assert.equal(t.nativeCommands.filter(command=>command.op==='requestAccess').length,1);
 }
});

test('smart TV page retirement fences a late approval result before it can display a QR',async()=>{
 let finish;const t=await setup(undefined,{signedOut:true,native:command=>command.op==='requestAccess'?new Promise(resolve=>{finish=resolve;}):undefined});
 t.nodes.get('requestApproval').onclick();await until(()=>finish);
 t.events.pagehide();await until(()=>t.nativeCommands.some(command=>command.op==='suspend'));
 finish({code:'MC1-LATE-APPROVAL',image:'data:image/svg+xml;base64,PHN2Zy8+'});await new Promise(setImmediate);
 assert.equal(t.document.getElementById('deviceChallenge').querySelector('img'),null);
 assert.equal(t.nativeCommands.filter(command=>command.op==='requestAccess').length,1);
 assert.equal(t.nativeCommands.filter(command=>command.op==='approvalStatus').length,0);assert.equal(t.requests.length,0);
});

test('smart TV submits the complete device code to the native owner and clears the input while approval is pending',async()=>{
 const t=await setup(undefined,{signedOut:true,native:command=>command.op==='begin'?{kind:'pairing'}:undefined});
 t.nodes.get('accountCode').value='  MC1-COMPLETE-CONNECTION-CODE  ';
 let prevented=false;t.nodes.get('connect').onsubmit({preventDefault(){prevented=true;}});
 await until(()=>t.nativeCommands.some(command=>command.op==='begin'));await new Promise(setImmediate);
 const command=t.nativeCommands.find(command=>command.op==='begin');
 assert.equal(prevented,true);assert.deepEqual(command,{op:'begin',code:'MC1-COMPLETE-CONNECTION-CODE'});
 assert.equal(t.nodes.get('accountCode').value,'');assert.match(t.nodes.get('status').textContent,/exact connection is saved/);
 assert.equal(t.requests.length,0);
});

const publicChannels=JSON.parse(fs.readFileSync(path.join(__dirname,'../../bluefin-universal/assets/public-live.json'),'utf8'));
async function publicTVFixture(){
 const t=await setup(),plays=[];
 t.context.BluefinPolicy.apply=request=>{
  assert.equal(request.op,'publicLive');
  if(!request.id)return publicChannels;
  const selected=publicChannels.find(channel=>channel.id===request.id);if(!selected)throw Error('Unknown public channel.');return selected;
 };
 t.context.BluefinPlatform.canPlay=()=>true;
 t.context.BluefinPlatform.playPublic=async url=>{plays.push(url);};
 await t.ui.setAccount('','');await t.ready;return {...t,plays};
}
test('smart TV Free TV is available signed out with exact source credits and no account traffic',async()=>{
 const t=await publicTVFixture();await t.ui.freeTV();
 assert.match(t.content.textContent,/Live TV/);assert.match(t.content.textContent,/Connect a library/);
 for(const channel of publicChannels){assert(t.content.textContent.includes(channel.name));assert(t.content.textContent.includes(channel.credit));assert(t.content.textContent.includes(channel.licenseUrl));}
 await t.ui.playPublicTV(publicChannels[0].id);assert.deepEqual(t.plays,[publicChannels[0].streamUrl]);
 assert.equal(t.ui.state().publicPlaying,true);assert.equal(t.ui.state().controlsVisible,true);
 await t.ui.report('/Sessions/Playing/Progress');await t.ui.stop();assert.equal(t.requests.length,0);
 assert.equal(t.ui.state().publicPlaying,false);assert.equal(t.nodes.get('now').hidden,true);
});
test('smart TV public output never sends the connected account or a library playback report',async()=>{
 const t=await publicTVFixture();await t.ui.setAccount('private-account-token',t.user);await t.ui.freeTV();
 assert.match(t.content.textContent,/Library channels and guide/);
 await t.ui.playPublicTV(publicChannels[1].id);await t.ui.report('/Sessions/Playing');await t.ui.stop();
 assert.deepEqual(t.plays,[publicChannels[1].streamUrl]);assert.equal(t.requests.length,0);
});
test('smart TV stop retires an in-flight public player before its preparation completes',async()=>{
 const t=await publicTVFixture();let finish;
 t.context.BluefinPlatform.playPublic=()=>new Promise(resolve=>finish=resolve);
 const pending=t.ui.playPublicTV(publicChannels[0].id);await until(()=>finish);await t.ui.stop();finish();
 await assert.rejects(pending,/cancelled/);assert.equal(t.ui.state().publicPlaying,false);assert.equal(t.ui.state().current,null);assert.equal(t.requests.length,0);
});
test('smart TV public selection rejects unknown identities before opening the player',async()=>{
 const t=await publicTVFixture();assert.throws(()=>t.ui.playPublicTV('https://example.invalid/live.m3u8'),/Unknown public channel/);assert.equal(t.plays.length,0);assert.equal(t.requests.length,0);
});
test('Samsung AVPlay ignores completion and preparation callbacks from a stopped public turn',async()=>{
 const preparations=[],listeners=[];let plays=0,ends=0;
 const player={open(){},setDisplayRect(){},setDisplayMethod(){},setListener(value){listeners.push(value);},prepareAsync(done){preparations.push(done);},play(){plays++;},stop(){},close(){}};
 const window={webapis:{avplay:player}},document={hidden:false,createElement:()=>({}),getElementById:()=>({appendChild(){}})};
 const context=vm.createContext({window,document,webapis:window.webapis,Promise,Error});
 vm.runInContext(fs.readFileSync(path.join(__dirname,'../platforms/tizen/platform.js'),'utf8'),context);
 const platform=window.BluefinPlatform;platform.init(()=>ends++,()=>{});
 const old=platform.playPublic(publicChannels[0].streamUrl);platform.stop();
 const next=platform.playPublic(publicChannels[1].streamUrl);preparations[0]();await assert.rejects(old,/cancelled/);
 listeners[0].onstreamcompleted();assert.equal(plays,0);assert.equal(ends,0);
 preparations[1]();await next;assert.equal(plays,1);listeners[1].onstreamcompleted();assert.equal(ends,1);
 await assert.rejects(platform.playPublic(publicChannels[0].streamUrl+'?token=private'),/Invalid public channel/);
});


const publicSource=fs.readFileSync(path.join(__dirname,'../web/public.js'),'utf8');
const movie={sourceId:'blender',id:'sample-bunny',title:'Big Buck Bunny',kind:'movie',creator:'Blender Foundation',description:'A reviewed film',sourceUrl:'https://example.test/source',license:{name:'CC BY 3.0',label:'CC BY 3.0',url:'https://creativecommons.org/licenses/by/3.0/'},attribution:'Blender Foundation',allowedCountries:[],permittedActions:['play','download','openSource'],hasChildren:false};
function publicPolicy(overrides={}){
 return command=>{
  const r=command.request||{};
  if(overrides.apply){const value=overrides.apply(command);if(value!==undefined)return value;}
  if(command.op==='publicLiveDirectory')return {schema:1,providerId:'iptv-org',maxResponseBytes:2097152};
  if(r.operation==='freeLibrarySources')return {response:{schema:1,sources:[
   {id:'blender',title:'Blender',description:'Open films',mediaTypes:['movie'],defaultEnabled:true,eligibility:{eligible:true,kind:'worldwide'},permittedActions:['play']},
   {id:'librivox',title:'LibriVox',description:'Books',mediaTypes:['audiobook'],defaultEnabled:true,eligibility:{eligible:r.country==='US',kind:'countries',reason:'Choose US'},permittedActions:['play']},
   {id:'radio-browser',title:'Radio Browser',description:'Directory',mediaTypes:['audio'],defaultEnabled:false,eligibility:{eligible:true,kind:'worldwide'},permittedActions:['openSource']}
  ]}};
  if(r.operation==='freeLibraryBrowse')return {response:{schema:1,sourceId:r.sourceId,items:r.sourceId==='blender'?[movie]:[],nextCursor:null}};
  if(r.operation==='freeLibraryPlan')return {response:{schema:1,sourceId:r.sourceId,itemId:r.itemId,streamUrl:'https://cdn.example.test/'+r.itemId+'.mp4',mimeType:'video/mp4',item:{...movie,sourceId:r.sourceId,id:r.itemId}}};
  throw Error('Unexpected public operation '+r.operation);
 };
}
function publicFixture(overrides={}){
 const values=new Map(),calls=[],requests=[];let account='account-a';
 const context=vm.createContext({URL,Response,TextEncoder,TextDecoder,Uint8Array,AbortController,setTimeout,clearTimeout,Promise,Math,Date,location:new URL('https://bluefin.test')});
 context.window=context;context.fetch=async(url,options)=>{requests.push({url,options});return overrides.fetch?overrides.fetch(url,options):json({});};
 vm.runInContext(fs.readFileSync(path.join(__dirname,'../web/youtube-catalog.js'),'utf8'),context);
 vm.runInContext(fs.readFileSync(path.join(__dirname,'../web/live-directory.js'),'utf8'),context);
 vm.runInContext(fs.readFileSync(path.join(__dirname,'../web/sports-presentation.js'),'utf8'),context);
 vm.runInContext(publicSource,context);
 const policy={apply(command){calls.push(command);return publicPolicy(overrides)(command);}};
 const storage={getItem:key=>values.get(key)||null,setItem:(key,value)=>values.set(key,value)};
 if(overrides.raw)values.set('bluefin.tv.public.v1',overrides.raw);
 const client=context.BluefinPublic.createClient({policy,storage,fetch:context.fetch,context:()=>account,configuration:overrides.configuration,freeTVEnabled:overrides.freeTVEnabled});
 client.refresh();
 return {client,calls,requests,values,public:context.BluefinPublic,context,setAccount:value=>account=value};
}
test('TV source defaults, explicit country and stored removal restore stay device-local',()=>{
 const f=publicFixture();assert.equal(f.client.available('blender'),true);assert.equal(f.client.available('radio-browser'),false);assert.equal(f.client.available('librivox'),false);
 f.client.setCountry('US');assert.equal(f.client.available('librivox'),true);
 f.client.remove(movie);assert.equal(f.client.visible(movie),false);assert(f.values.get('bluefin.tv.public.v1').includes('blender/sample-bunny'));
 f.client.restore();assert.equal(f.client.visible(movie),true);assert.equal(f.client.available('radio-browser'),false);
 f.client.setMaster(false);assert.equal(f.client.visible(movie),false);assert.equal(f.requests.length,0);
 const bad=publicFixture({raw:'{unfinished'});assert.equal(bad.client.preferences().enabled,false);
});
test('TV public selection resolves each new plan without account fields or private reports',async()=>{
 const f=publicFixture();await f.client.plan(movie,'play');await f.client.plan(movie,'play');
 const plans=f.calls.filter(c=>c.request?.operation==='freeLibraryPlan');assert.equal(plans.length,2);
 for(const {request}of plans)assert.deepEqual(Object.keys(request).sort(),['action','country','enabled','freeLibrariesEnabled','itemId','operation','sourceId']);
 assert.equal(f.requests.length,0);
 f.client.remove(movie);await assert.rejects(f.client.plan(movie,'play'),/unavailable/);
});
test('TV source switch fences a pending anonymous response and does not forward credentials',async()=>{
 let finish;
 const f=publicFixture({apply:c=>c.request?.operation==='freeLibraryPlan'?{url:'https://provider.example.test/plan',sourceId:'blender',maxBytes:2097152}:undefined,
  fetch:()=>new Promise(resolve=>finish=resolve)});
 const pending=f.client.plan(movie,'play');await new Promise(setImmediate);f.client.setSource('blender',false);finish(json({}));
 await assert.rejects(pending,/closed/);
 assert.equal(f.requests.length,1);const options=f.requests[0].options;
 assert.equal(options.credentials,'omit');assert.equal(options.redirect,'error');assert.equal(options.referrerPolicy,'no-referrer');assert.equal(options.headers.Authorization,undefined);
 assert.deepEqual(Object.keys(options.headers),['Accept']);
});
test('TV four-page catalog window preserves uneven cursor boundaries and its terminal range',()=>{
 const f=publicFixture(),w=f.public.pageWindow('blender'),sizes=[17,20,2,20,1,20];
 let start=0;
 for(let n=0;n<sizes.length;n++){
  const count=sizes[n],items=Array.from({length:count},(_,i)=>({...movie,id:'item-'+(start+i)}));
  f.public.addPage(w,n?'page-'+n:null,{sourceId:'blender',items,nextCursor:n+1<sizes.length?'page-'+(n+1):null});start+=count;
 }
 assert.equal(w.pages.length,4);assert.equal(w.frontier,80);assert.equal(w.terminal,80);assert.equal(w.pages[0].start,37);
 f.public.addPage(w,null,{sourceId:'blender',items:Array.from({length:17},(_,i)=>({...movie,id:'item-'+i})),nextCursor:'page-1'});
 assert.equal(w.pages.length,1);assert.equal(w.pages[0].start,0);assert.equal(w.pages[0].next,'page-1');assert.equal(w.terminal,80);
 assert.equal(w.cursors.find(x=>x.cursor==='page-2').start,37);
 assert.throws(()=>f.public.addPage(w,'page-1',{sourceId:'other',items:[],nextCursor:null}),/Invalid/);
});
test('TV complete audiobook loader preserves all real chapters and removed items',async()=>{
 const chapters=Array.from({length:37},(_,i)=>({...movie,sourceId:'librivox',id:'book-253-section-'+i,title:'Chapter '+(i+1),kind:'audiobook'}));
 const book={...movie,sourceId:'librivox',id:'book-253',kind:'audiobook',hasChildren:true};
 const f=publicFixture({apply:c=>{
  const r=c.request;
  if(r?.operation==='freeLibraryBrowse'&&r.sourceId==='librivox'){
   assert.equal(r.parentItemId,'book-253');const offset=r.cursor?20:0;
   return {response:{schema:1,sourceId:'librivox',items:chapters.slice(offset,offset+20),nextCursor:offset?null:'chapters:20'}};
  }
 }});f.client.setCountry('US');f.client.remove(chapters[4]);const queue=await f.client.chapters(book);
 assert.equal(queue.length,36);assert.equal(queue[0].id,chapters[0].id);assert.equal(queue[35].id,chapters[36].id);assert(!queue.some(x=>x.id===chapters[4].id));
 assert.equal(f.calls.filter(c=>c.request?.parentItemId==='book-253').length,2);
});
test('TV external plans re-resolve the exact source item with its bounded catalog cursor',async()=>{
 const descriptor={kind:'rss',url:'https://podcast.example.test/feed.xml',title:'Podcast'},sourceId='custom-'+'a'.repeat(24),cursor='external:opaque-page';
 const item={...movie,sourceId,id:'entry-'+'b'.repeat(32),kind:'audio',catalogCursor:cursor};
 const f=publicFixture({apply:c=>{
  const r=c.request;
  if(r?.operation==='externalSourceInspect')return {response:{schema:1,descriptor,source:{id:sourceId,title:'Podcast',description:'Publisher feed',mediaTypes:['audio'],defaultEnabled:true,eligibility:{eligible:true,kind:'publisher'}}}};
  if(r?.operation==='externalSourcePlan'){
   assert.equal(r.cursor,cursor);assert.equal(r.source.url,descriptor.url);assert.equal(r.itemId,item.id);
   assert.equal('streamUrl' in r,false);assert.equal('token' in r,false);
   return {response:{schema:1,sourceId,itemId:item.id,streamUrl:'https://media.example.test/episode.mp3',mimeType:'audio/mpeg',item}};
  }
 }});await f.client.addSource(descriptor);const plan=await f.client.plan(item,'play');assert.equal(plan.itemId,item.id);
 assert.equal(f.client.preferences().custom.length,1);f.client.removeSource(sourceId);await assert.rejects(f.client.plan(item,'play'),/unavailable/);
});
test('TV public Sports uses the strict portable operation and fences changed accounts',async()=>{
 let finish;
 const f=publicFixture({apply:c=>{
  if(c.op==='publicSports'&&!c.body)return {url:'https://site.api.espn.com/apis/site/v2/sports/hockey/nhl/scoreboard?dates=20261129',maxBytes:2097152,provider:'ESPN'};
  if(c.op==='publicSports')return {schema:1,provider:'ESPN',league:'nhl',events:[]};
 },fetch:()=>new Promise(resolve=>finish=resolve)});
 const input={operation:'publicSportsScoreboard',league:'nhl',date:'2026-11-29'},pending=f.client.read('publicSports',input);
 await new Promise(setImmediate);f.setAccount('account-b');finish(json({events:[]}));await assert.rejects(pending,/closed/);
 assert.equal(f.requests[0].options.credentials,'omit');assert.equal(f.requests[0].options.headers.Authorization,undefined);
 assert.deepEqual(Object.keys(f.calls.find(c=>c.op==='publicSports').request).sort(),['date','league','operation']);
 const event={id:'42',name:'Away at Home',home:{id:'7'},away:{id:'9'},broadcasts:['Public broadcaster']};
 const selected=f.public.selection(event,'nhl');assert.equal(selected.homeId,'7');assert.equal(selected.awayId,'9');assert.equal(selected.id,'42');assert.equal('account' in selected,false);
});
test('TV public media has a separate direct-file policy and cannot reuse a library grant',()=>{
 const f=publicFixture(),plan={schema:1,sourceId:'blender',itemId:movie.id,streamUrl:'https://cdn.example.test/movie.mp4',mimeType:'video/mp4',item:movie};
 assert.equal(f.public.mediaURL(plan),plan.streamUrl);
 const reviewedHLS={...plan,streamUrl:'https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8',mimeType:'application/vnd.apple.mpegurl'};assert.equal(f.public.mediaURL(reviewedHLS),reviewedHLS.streamUrl);
 assert.equal(f.public.mediaURL({...plan,item:{...movie,kind:'musicVideo'}}),plan.streamUrl);
 assert.throws(()=>f.public.mediaURL({...plan,item:{...movie,hasChildren:true,kind:'audiobook'}}));
 for(const streamUrl of ['https://bluefin.test/Bluefin/TV/v1/media/'+'a'.repeat(64)+'/0','https://name:secret@cdn.example.test/movie.mp4','http://cdn.example.test/movie.mp4'])assert.throws(()=>f.public.mediaURL({...plan,streamUrl}));
 assert.equal(f.public.mediaURL({...plan,streamUrl:'https://cdn.example.test/live.m3u8?format=hls',mimeType:'application/vnd.apple.mpegurl',item:{...movie,kind:'tvChannel'}}),'https://cdn.example.test/live.m3u8?format=hls');
 assert.throws(()=>f.public.mediaURL({...plan,streamUrl:'https://cdn.example.test/live.m3u8?token=private',mimeType:'application/vnd.apple.mpegurl'}));
 assert.throws(()=>f.public.mediaURL({...plan,streamUrl:'https://cdn.example.test/live.mpd',mimeType:'application/dash+xml'}),/original player/);
 assert.throws(()=>f.public.mediaURL({...plan,item:{...movie,permittedActions:['openSource']}}),/Invalid/);
});
test('TV guest public playback advances with fresh plans and never uses session reporting',async()=>{
 const calls=[],played=[],t=await setup(undefined,{public:true,apply:c=>{calls.push(c);return publicPolicy()(c);}});
 await t.ui.setAccount('',t.user);t.context.BluefinPlatform.playLibrary=plan=>{played.push(plan);return Promise.resolve();};
 for(let i=0;i<5;i++)await new Promise(setImmediate);
 assert.equal(t.nodes.get('nav').hidden,false);assert.match(t.content.textContent,/Blender/);assert.equal(t.requests.length,0);
 const second={...movie,id:'second-film',title:'Second film'};
 await t.ui.playLibrary(movie,[movie,second],null);await t.ui.report('/Sessions/Playing/Progress');await t.ui.step('next');
 assert.equal(played.length,2);assert.equal(played[1].itemId,'second-film');
 assert.equal(calls.filter(c=>c.request?.operation==='freeLibraryPlan').length,2);assert.equal(t.requests.length,0);
 t.ui.publicClient().setMaster(false);await new Promise(setImmediate);
 assert.equal(t.ui.state().publicPlaying,false);assert.equal(t.ui.state().current,null);
});

const bookItem={...movie,sourceId:'gutenberg',id:'book-11',title:'Alice',kind:'book',allowedCountries:['US'],permittedActions:['read','download','openSource']};
const bookSource={id:'gutenberg',title:'Project Gutenberg',description:'Reviewed books',mediaTypes:['book'],defaultEnabled:false,eligibility:{eligible:true,kind:'countries'},permittedActions:['read']};
function bookPolicy(c){
 if(c.request?.operation==='freeLibrarySources')return {response:{schema:1,sources:[{...bookSource,eligibility:{...bookSource.eligibility,eligible:c.request.country==='US'}}]}};
 if(c.request?.operation==='freeLibraryBrowse')return {response:{schema:1,sourceId:'gutenberg',items:[bookItem],nextCursor:null}};
 if(c.op==='publicResource'){
  if(c.body)return c.body;
  return {schema:1,sourceId:c.request.sourceId,itemId:c.request.itemId,maxResponseBytes:12*1024*1024};
 }
 if(c.op==='freeBook'){
  if(c.body)return c.body;
  return {schema:1,sourceId:'gutenberg',itemId:'book-11',mimeType:'text/plain',maxBytes:1048576,byteCount:100,contentSha256:'a'.repeat(64)};
 }
}
function enabledBooks(overrides={}){
 const t=publicFixture({apply:bookPolicy,configuration:{schema:1,base:'https://public.bluefin.test'},...overrides});
 t.client.setCountry('US');t.client.setSource('gutenberg',true);return t;
}
test('TV whole-book transport sends only the fixed selection and completes through shared Rust policy',async()=>{
 const text='*** START OF THE PROJECT GUTENBERG EBOOK 11 ***\nFixture\n*** END OF THE PROJECT GUTENBERG EBOOK 11 ***';
 const value={schema:1,sourceId:'gutenberg',itemId:'book-11',mimeType:'text/plain',text};
 const t=enabledBooks({fetch:()=>json(value)}),result=await t.client.readBook(bookItem);
 assert.equal(result.text,text);assert.equal(t.requests.length,1);
 const request=t.requests[0];assert.equal(request.url,'https://public.bluefin.test/Bluefin/Public/v1/read');
 assert.equal(request.options.credentials,'omit');assert.equal(request.options.redirect,'error');
 assert.deepEqual(Object.keys(request.options.headers).sort(),['Accept','Content-Type']);
 assert.deepEqual(JSON.parse(request.options.body),{operation:'freeLibraryReadText',sourceId:'gutenberg',itemId:'book-11',country:'US',enabled:true,freeLibrariesEnabled:true});
 assert.equal(t.calls.filter(call=>call.op==='freeBook'&&call.body).length,1);
});
test('TV complete books cancel on source country and account changes without late rendering',async()=>{
 for(const change of ['source','country','account']){
  let finish;const t=enabledBooks({fetch:()=>new Promise(resolve=>finish=resolve)});
  const read=t.client.readBook(bookItem);await new Promise(setImmediate);
  if(change==='source')t.client.setSource('gutenberg',false);
  if(change==='country')t.client.setCountry('GB');
  if(change==='account')t.setAccount('other');
  finish(json({text:'late'}));await assert.rejects(read,/closed/);
  assert.equal(t.calls.filter(call=>call.op==='freeBook'&&call.body).length,0);
 }
 const t=enabledBooks();t.client.setMaster(false);await assert.rejects(t.client.readBook(bookItem));assert.equal(t.requests.length,0);
});
test('TV reader preserves full sections and rejects oversized responses and redirected service routes',async()=>{
 const t=enabledBooks(),text='a'.repeat(11999)+'\u{1f30a}'+'\n'+'z'.repeat(14000),pages=t.public.bookSections(text);
 assert.equal(pages.join(''),text);assert.equal(pages[0].length,11999);assert(pages.every(page=>page.length<=12000));
 assert.throws(()=>t.public.bookSections('x'.repeat(4194305)));
 const large=enabledBooks({fetch:()=>Promise.resolve(new Response('{}',{headers:{'content-length':'2097153'}}))});
 await assert.rejects(large.client.readBook(bookItem),/too large/);
 const bad=enabledBooks({configuration:{schema:1,base:'https://name:secret@public.bluefin.test'}});
 await assert.rejects(bad.client.readBook(bookItem),/configuration/);assert.equal(bad.requests.length,0);
});
test('TV complete reader shows paged text and immediately clears it after master off',async()=>{
 const text='Complete section text '.repeat(1500),value={schema:1,sourceId:'gutenberg',itemId:'book-11',mimeType:'text/plain',text};
 let fail=false;const t=await setup((url)=>url.pathname.endsWith('/public-service.json')?json({schema:1,base:'https://public.bluefin.test'}):url.pathname==='/Bluefin/Public/v1/read'?(fail?Promise.resolve(new Response('',{status:503})):json(value)):undefined,{public:true,apply:publicPolicy({apply:bookPolicy})});
 await t.ui.setAccount('',t.user);for(let i=0;i<5;i++)await new Promise(setImmediate);
 const client=t.ui.publicClient();client.setCountry('US');client.setSource('gutenberg',true);await t.ui.show('home');
 const click=label=>{const node=t.content.querySelectorAll('button').find(node=>node.textContent===label);assert(node,label);return node.onclick({preventDefault(){}});};
 const tile=t.content.querySelectorAll('button').find(node=>node.getAttribute('data-public-item')==='book-11');assert(tile);await tile.onclick({preventDefault(){}});
 await click('Read in Bluefin');assert.match(t.content.textContent,/Section 1 of/);
 assert.equal(t.content.querySelector('.public-book-text').textContent,text.slice(0,12000));
 await click('Next section');assert.equal(t.content.querySelector('.public-book-text').textContent,text.slice(12000,24000));
 client.setMaster(false);assert.equal(t.content.querySelector('.public-book-text'),null);assert(!t.content.textContent.includes('Complete section text'));
 fail=true;client.setMaster(true);await t.ui.show('home');
 const again=t.content.querySelectorAll('button').find(node=>node.getAttribute('data-public-item')==='book-11');assert(again);await again.onclick({preventDefault(){}});
 await click('Read in Bluefin');assert.match(t.content.textContent,/public source is unavailable/);assert(!t.content.textContent.includes('Loading the complete reviewed text'));
 assert(t.content.querySelectorAll('button').some(node=>node.textContent==='Retry book'));
});

test('expanded Gutenberg books render complete resource text in Bluefin with exact current identity',async()=>{
 const item={...bookItem,id:'ebook-1342',title:'Pride and Prejudice'},calls=[],handed=[];
 const text='Complete synthetic edition.\n'.repeat(1600),value={schema:1,sourceId:'gutenberg',itemId:item.id,mimeType:'text/plain',text};
 const apply=publicPolicy({apply:c=>{
  calls.push(c);
  if(c.request?.operation==='freeLibraryBrowse')return {response:{schema:1,sourceId:'gutenberg',items:[item],nextCursor:null}};
  return bookPolicy(c);
 }});
 const t=await setup(url=>url.pathname.endsWith('/public-service.json')?json({schema:1,base:'https://public.bluefin.test'}):url.pathname==='/Bluefin/Public/v1/read'?json(value):undefined,{public:true,apply});
 t.context.BluefinPlatform.handoff=url=>{handed.push(url);return Promise.resolve();};
 await t.ui.setAccount('',t.user);for(let i=0;i<5;i++)await new Promise(setImmediate);
 const client=t.ui.publicClient();client.setCountry('US');client.setSource('gutenberg',true);await t.ui.show('home');
 const tile=t.content.querySelectorAll('button').find(node=>node.getAttribute('data-public-item')===item.id);assert(tile);await tile.onclick({preventDefault(){}});
 const open=t.content.querySelectorAll('button').find(node=>node.textContent==='Read in Bluefin');assert(open);await open.onclick({preventDefault(){}});
 assert.equal(t.content.querySelector('.public-book-text').textContent,text.slice(0,12000));assert.deepEqual(handed,[]);
 const request=t.requests.find(row=>row.url.pathname==='/Bluefin/Public/v1/read');
 assert.deepEqual(JSON.parse(request.options.body),{operation:'freeLibraryResource',sourceId:'gutenberg',country:'US',enabled:true,freeLibrariesEnabled:true,itemId:'ebook-1342',action:'read'});
 assert(calls.some(c=>c.op==='publicResource'&&c.body));assert.equal(calls.filter(c=>c.op==='freeBook').length,0);
});

const youtubeSource={schemaVersion:1,kind:'handle',id:'YouTube',watchUrl:'https://www.youtube.com/@YouTube'};
function youtubePage(nextCursor=null){
 const now=Math.floor(Date.now()/1000);
 return {schemaVersion:1,source:youtubeSource,availability:'ready',items:[{title:'Checked public video',
  selection:{schemaVersion:1,kind:'video',id:'M7lc1UVf-VE',startSeconds:0,watchUrl:'https://www.youtube.com/watch?v=M7lc1UVf-VE'},
  eligibility:{schemaVersion:1,kind:'video',id:'M7lc1UVf-VE',availability:'ready',videos:[{videoId:'M7lc1UVf-VE',madeForKids:false}],checkedAt:now,expiresAt:now+300}}],nextCursor};
}
test('TV web and Vega ship the same self-contained YouTube wire and window adapter',()=>{
 assert.equal(fs.readFileSync(path.join(__dirname,'../web/youtube-catalog.js'),'utf8'),fs.readFileSync(path.join(__dirname,'../vega/youtube-catalog.cjs'),'utf8'));
 assert.match(html,/youtube-catalog[.]js/);
});
test('TV YouTube catalog reads use the fixed anonymous route without private account authority',async()=>{
 const t=publicFixture({configuration:{schema:1,base:'https://public.bluefin.test'},fetch:()=>json(youtubePage())});
 const page=await t.client.youtubeBrowse('@YouTube',null,null);assert.equal(page.items.length,1);
 const request=t.requests[0];assert.equal(request.url,'https://public.bluefin.test/Bluefin/Public/YouTube/Catalog/handle/YouTube');
 assert.equal(request.options.method,'GET');assert.equal(request.options.body,undefined);
 assert.deepEqual(Object.keys(request.options.headers),['Accept']);assert.equal(request.options.credentials,'omit');assert.equal(request.options.redirect,'error');
});
test('TV YouTube responses are retired by source settings account and explicit view cancellation',async()=>{
 for(const change of ['master','country','account','cancel']){
  let finish;const t=publicFixture({configuration:{schema:1,base:'https://public.bluefin.test'},fetch:()=>new Promise(resolve=>finish=resolve)});
  const pending=t.client.youtubeBrowse('@YouTube',null,null);await until(()=>finish);
  if(change==='master')t.client.setMaster(false);else if(change==='country')t.client.setCountry('US');else if(change==='account')t.setAccount('different');else t.client.cancel();
  finish(json(youtubePage()));await assert.rejects(pending,{name:'AbortError'});
 }
});
test('TV YouTube unconfigured service status remains a failure state without invented catalog rows',async()=>{
 const t=publicFixture({configuration:{schema:1,base:'https://public.bluefin.test'},fetch:()=>json({...youtubePage(),availability:'notConfigured',items:[]})});
 const page=await t.client.youtubeBrowse('@YouTube',null,null);assert.equal(page.availability,'notConfigured');assert.equal(page.items.length,0);
 t.client.setMaster(false);const before=t.requests.length;await assert.rejects(t.client.youtubeBrowse('@YouTube',null,null),/Enable/);assert.equal(t.requests.length,before);
});

test('TV publisher handoff rechecks the selected source after predecessor playback retirement',async()=>{
 const t=await setup(),opened=[];t.context.BluefinPlatform.handoff=async url=>opened.push(url);
 let current=true;const pending=t.ui.handoffPublic('https://www.youtube.com/watch?v=M7lc1UVf-VE',()=>current);
 current=false;await assert.rejects(pending,{name:'AbortError'});assert.equal(opened.length,0);
 await t.ui.handoffPublic('https://www.youtube.com/watch?v=M7lc1UVf-VE',()=>true);
 assert.deepEqual(opened,['https://www.youtube.com/watch?v=M7lc1UVf-VE']);
});
test('TV publisher handoff cannot outlive a newer Stop or account selection',async()=>{
 for(const change of ['stop','account']){
  const t=await setup(),opened=[];t.context.BluefinPlatform.handoff=async url=>opened.push(url);
  // Hold the predecessor while the real account owner completes its asynchronous transition.
  let release;t.ui.holdPlaybackRetirement(new Promise(resolve=>{release=resolve;}));
  const pending=t.ui.handoffPublic('https://www.youtube.com/watch?v=M7lc1UVf-VE',()=>true);
  const rejected=assert.rejects(pending,{name:'AbortError'});
  if(change==='stop'){const stopping=t.ui.stop();release();await stopping;}
  else{await t.ui.setAccount('MC1-different-account');release();}
  await rejected;assert.equal(opened.length,0);
 }
});

test('TV full catalog backfill renews only the dependent cursor chain and keeps row geometry',()=>{
 const f=publicFixture(),window=f.public.pageWindow('gutenberg'),sizes=[32,0,5,50,20,1];
 sizes.forEach((size,index)=>f.public.addPage(window,index?'catalog-'+index:null,{sourceId:'gutenberg',items:Array.from({length:size},(_,i)=>({...bookItem,id:index+'-'+i})),nextCursor:index+1<sizes.length?'catalog-'+(index+1):null}));
 const geometry=JSON.stringify(window.cursors.map(({index,start,count})=>({index,start,count})));assert.equal(window.terminal,108);assert.equal(window.pages.length,4);
 f.public.addPage(window,'catalog-1',{sourceId:'gutenberg',items:[],nextCursor:'fresh-page-2'});
 assert.deepEqual(Array.from(window.pages,part=>part.index),[1,2,3,4]);assert.equal(window.pages[0].next,'fresh-page-2');
 assert.equal(window.cursors[2].cursor,'fresh-page-2');assert.equal(window.cursors[3].cursor,undefined);
 assert.equal(JSON.stringify(window.cursors.map(({index,start,count})=>({index,start,count}))),geometry);assert.equal(window.terminal,108);
 assert.throws(()=>f.public.addPage(window,'fresh-page-2',{sourceId:'gutenberg',items:[],nextCursor:null}),/changed/);
});
test('TV complete resource requests are retired before policy completion on source country account or removal',async()=>{
 for(const change of ['source','country','account','removed','cancel']){
  let finish;const t=enabledBooks({fetch:()=>new Promise(resolve=>finish=resolve)}),pending=t.client.readResource(bookItem);
  await until(()=>finish);
  if(change==='source')t.client.setSource('gutenberg',false);else if(change==='country')t.client.setCountry('GB');else if(change==='account')t.setAccount('other');else if(change==='removed')t.client.remove(bookItem);else t.client.cancel();
  finish(json({text:'late'}));await assert.rejects(pending,{name:'AbortError'});
  assert.equal(t.calls.filter(call=>call.op==='publicResource'&&call.body).length,0);
 }
});
const directoryChannel=(index=1,country='US')=>({id:'public-live-iptv-'+index.toString(16).padStart(24,'0'),name:'Broadcaster '+index,description:'Public broadcaster stream',streamUrl:'https://broadcaster.test/live/index.m3u8?format=hls',sourceUrl:'https://broadcaster.test/',licenseUrl:'https://github.com/iptv-org/iptv#legal',credit:'IPTV.org metadata. Broadcast rights remain with the broadcaster.',country,categories:['news']});
const directoryPage=()=>({schema:1,providerId:'iptv-org',items:Array.from({length:40},(_,i)=>directoryChannel(i+1)),nextCursor:'iptv:40:'+'a'.repeat(16),total:80,sourceUrl:'https://iptv-org.github.io/',notice:'Broadcast rights apply.'});
test('TV and Vega ship one identical public channel wire guard',()=>{
 assert.equal(fs.readFileSync(path.join(__dirname,'../web/live-directory.js'),'utf8'),fs.readFileSync(path.join(__dirname,'../vega/live-directory.cjs'),'utf8'));
 assert.match(html,/live-directory[.]js/);
});
test('TV public directory resolves exact channel ID and current country through anonymous shared service',async()=>{
 const t=publicFixture({configuration:{schema:1,base:'https://public.bluefin.test'},fetch:(_,options)=>json(JSON.parse(options.body).operation==='publicLiveDirectoryPlan'?directoryChannel():directoryPage())});
 t.client.setDirectoryCountry('US');const page=await t.client.directoryBrowse({query:'news'});assert.equal(page.items.length,40);
 const channel=await t.client.directoryPlan(page.items[0].id);assert.equal(channel.id,directoryChannel().id);
 assert.deepEqual(JSON.parse(t.requests[1].options.body),{operation:'publicLiveDirectoryPlan',providerId:'iptv-org',enabled:true,freeTVEnabled:true,channelId:channel.id,country:'US'});
 for(const row of t.requests){assert.equal(row.options.credentials,'omit');assert.equal(row.options.redirect,'error');assert.deepEqual(Object.keys(row.options.headers).sort(),['Accept','Content-Type']);}
 t.client.setDirectory(false);await assert.rejects(t.client.directoryPlan(channel.id),/off/);assert.equal(t.requests.length,2);
});
test('TV public channel requests fence source country account and Free TV master changes',async()=>{
 for(const change of ['directory','country','account','master','cancel']){
  let finish,enabled=true;const t=publicFixture({freeTVEnabled:()=>enabled,configuration:{schema:1,base:'https://public.bluefin.test'},fetch:()=>new Promise(resolve=>finish=resolve)});
  t.client.setDirectoryCountry('US');const pending=t.client.directoryPlan(directoryChannel().id);await until(()=>finish);
  if(change==='directory')t.client.setDirectory(false);else if(change==='country')t.client.setDirectoryCountry('GB');else if(change==='account')t.setAccount('other');else if(change==='master')enabled=false;else t.client.cancel();
  finish(json(directoryChannel()));await assert.rejects(pending,{name:'AbortError'});
 }
});

test('TV broadcaster filtering persists independently of distribution rights and migrates old preferences',()=>{
  const t=publicFixture();t.client.setCountry('US');
  assert.equal(t.client.preferences().directoryCountry,'unselected');
  t.client.setDirectoryCountry('GB');
  assert.equal(t.client.preferences().country,'US');assert.equal(t.client.preferences().directoryCountry,'GB');
  assert.equal(t.client.available('librivox'),true);
  const raw=t.values.get('bluefin.tv.public.v1'),restored=publicFixture({raw});
  assert.equal(restored.client.preferences().country,'US');assert.equal(restored.client.preferences().directoryCountry,'GB');
  const old=JSON.parse(raw);delete old.directoryCountry;
  const migrated=publicFixture({raw:JSON.stringify(old)});
  assert.equal(migrated.client.preferences().directoryCountry,'unselected');assert.equal(migrated.client.preferences().country,'US');
  assert.throws(()=>t.client.setDirectoryCountry('United Kingdom'),/two-letter/);
});

test('complete image decode failure offers exact retry and ignores a retired image callback',async()=>{
 const item={...movie,id:'reviewed-image',kind:'image',permittedActions:['download','openSource']},calls=[];
 const value={schema:1,sourceId:item.sourceId,itemId:item.id,mimeType:'image/png',base64:'verified-fixture',item};
 const t=await setup(url=>url.pathname.endsWith('/public-service.json')?json({schema:1,base:'https://public.bluefin.test'}):url.pathname==='/Bluefin/Public/v1/read'?json(value):undefined,{public:true,apply:publicPolicy({apply:c=>{
   if(c.request?.operation==='freeLibraryBrowse')return {response:{schema:1,sourceId:'blender',items:[item],nextCursor:null}};
   if(c.op==='publicResource'){calls.push(c);return c.body?c.body:{schema:1,sourceId:item.sourceId,itemId:item.id,maxResponseBytes:12*1024*1024};}
 }})});
 await t.ui.setAccount('',t.user);for(let i=0;i<5;i++)await new Promise(setImmediate);await t.ui.show('home');
 const click=label=>{const node=t.content.querySelectorAll('button').find(node=>node.textContent===label);assert(node,label);return node.onclick({preventDefault(){}});};
 const tile=t.content.querySelectorAll('button').find(node=>node.getAttribute('data-public-item')===item.id);assert(tile);await tile.onclick({preventDefault(){}});
 await click('View complete image');const failed=t.content.querySelector('img');assert(failed);failed.onerror();
 assert.match(t.content.textContent,/could not display the complete image/);assert(t.content.querySelectorAll('a').some(node=>node.textContent==='Original source'));
 const reads=calls.filter(call=>call.body).length;await click('Retry image');assert(calls.filter(call=>call.body).length>reads);
 const current=t.content.querySelector('img');assert(current);assert.notEqual(current,failed);
 failed.onerror();assert.doesNotMatch(t.content.textContent,/could not display the complete image/);
 t.ui.publicClient().setMaster(false);current.onerror();assert.doesNotMatch(t.content.textContent,/could not display the complete image/);
});

test('TV actual source loader preserves the next unread empty-page cursor and retries a later failure',async()=>{
 const f=publicFixture(),window=f.public.pageWindow('blender'),calls=[];let fail=true;
 const read=async cursor=>{
   calls.push(cursor);const index=cursor?Number(cursor.slice(1)):0;
   if(index===5&&fail){fail=false;throw Error('Transient provider failure');}
   return {sourceId:'blender',items:index===6?[movie]:[],nextCursor:index<6?'p'+(index+1):null};
 };
 await assert.rejects(f.public.loadCatalogPages(window,0,read,()=>true),/Five source pages/);
 assert.deepEqual(calls,[null,'p1','p2','p3','p4']);assert.equal(window.retryIndex,5);assert.equal(window.continuePending,true);
 await assert.rejects(f.public.loadCatalogPages(window,window.retryIndex,read,()=>true),/Transient/);
 assert.equal(window.retryIndex,5);assert.equal(window.continuePending,false);
 await f.public.loadCatalogPages(window,window.retryIndex,read,()=>true);
 assert.deepEqual(calls,[null,'p1','p2','p3','p4','p5','p5','p6']);assert.equal(window.terminal,1);
 assert.equal(window.pages.at(-1).items[0].id,movie.id);
});
test('TV earlier-page retry retains later rows then rehydrates renewed continuations through exact predecessors',async()=>{
 const f=publicFixture(),window=f.public.pageWindow('blender'),calls=[];
 const rows=index=>Array.from({length:2},(_,i)=>({...movie,id:index+'-'+i}));
 for(let i=0;i<6;i++)f.public.addPage(window,i?'p'+i:null,{sourceId:'blender',items:rows(i),nextCursor:i<5?'p'+(i+1):null});
 const before=JSON.stringify(window.pages),terminal=window.terminal;let fail=true;
 const read=async cursor=>{calls.push(cursor);const index=Number(cursor.replace(/^[pr]/,''));if(fail){fail=false;throw Error('Earlier page failed');}
   return {sourceId:'blender',items:rows(index),nextCursor:index<5?'r'+(index+1):null};};
 await assert.rejects(f.public.loadCatalogPages(window,1,read,()=>true),/Earlier/);
 assert.equal(window.retryIndex,1);assert.equal(JSON.stringify(window.pages),before);assert.equal(window.terminal,terminal);
 await f.public.loadCatalogPages(window,window.retryIndex,read,()=>true);
 assert.deepEqual(calls,['p1','p1']);assert.equal(window.cursors[2].cursor,'r2');assert.equal(window.cursors[3].cursor,undefined);
 await f.public.loadCatalogPages(window,5,read,()=>true);
 assert.deepEqual(calls,['p1','p1','r2','r3','r4','r5']);assert.equal(window.terminal,terminal);assert.equal(window.pages.length,4);
 assert.deepEqual(Array.from(window.pages,part=>part.index),[2,3,4,5]);
});
test('TV canceled catalog reply cannot change rows or cursor geometry',async()=>{
 const f=publicFixture(),window=f.public.pageWindow('blender');let finish,current=true;
 const pending=f.public.loadCatalogPages(window,0,()=>new Promise(resolve=>finish=resolve),()=>current);
 await until(()=>finish);current=false;finish({sourceId:'blender',items:[movie],nextCursor:'p1'});
 await assert.rejects(pending,{name:'AbortError'});assert.equal(window.pages.length,0);assert.equal(window.cursors.length,1);
});
test('TV source screen exposes exact Continue and Retry actions after empty pages and a later failure',async()=>{
 const calls=[];let fail=true;
 const t=await setup(undefined,{public:true,apply:publicPolicy({apply:c=>{
   if(c.request?.operation!=='freeLibraryBrowse'||c.request.sourceId!=='blender')return;
   const cursor=c.request.cursor||null,index=cursor?Number(cursor.slice(1)):0;calls.push(cursor);
   if(index===5&&fail){fail=false;throw Error('Transient source failure');}
   return {response:{schema:1,sourceId:'blender',items:index===6?[movie]:[],nextCursor:index<6?'p'+(index+1):null}};
 }})});
 await t.ui.setAccount('',t.user);for(let i=0;i<5;i++)await new Promise(setImmediate);await t.ui.show('home');calls.length=0;
 const click=label=>{const node=t.content.querySelectorAll('button').find(node=>node.textContent===label);assert(node,label);return node.onclick({preventDefault(){}});};
 await click('Browse Blender');assert.deepEqual(calls,[null,'p1','p2','p3','p4']);assert.match(t.content.textContent,/Five source pages/);
 await click('Continue source pages');assert.equal(calls.at(-1),'p5');assert.match(t.content.textContent,/Transient source failure/);
 await click('Retry source page');assert.deepEqual(calls,[null,'p1','p2','p3','p4','p5','p5','p6']);
 assert(t.content.querySelectorAll('button').some(node=>node.getAttribute('data-public-item')===movie.id));
});

test('TV empty backfill follows its immediate renewed successor while later pages remain resident',async()=>{
 const f=publicFixture(),window=f.public.pageWindow('blender'),calls=[],sizes=[2,0,2,2,2,2];
 sizes.forEach((size,index)=>f.public.addPage(window,index?'p'+index:null,{sourceId:'blender',items:Array.from({length:size},(_,i)=>({...movie,id:index+'-'+i})),nextCursor:index<5?'p'+(index+1):null}));
 await f.public.loadCatalogPages(window,1,async cursor=>{calls.push(cursor);return {sourceId:'blender',items:cursor==='p1'?[]:[{...movie,id:'2-new'} ,{...movie,id:'2-next'}],nextCursor:cursor==='p1'?'renewed-2':'renewed-3'};},()=>true);
 assert.deepEqual(calls,['p1','renewed-2']);assert.equal(window.terminal,10);assert.deepEqual(Array.from(window.pages,part=>part.index),[1,2,3,4]);
});

test('TV directory preserves channel geometry and focus through eviction, explicit backfill and scrolling',async()=>{
 const calls=[];let scrollY=0;
 const t=await setup((url,options)=>{
   if(url.pathname==='/public-service.json')return json({schema:1,base:'https://public.bluefin.test'});
   if(url.pathname!=='/Bluefin/Public/v1/read')return;
   const request=JSON.parse(options.body);if(request.operation==='publicLiveGuide')return json({programs:[]});assert.equal(request.operation,'publicLiveDirectoryBrowse');
   const offset=request.cursor?Number(request.cursor.split(':')[1]):0;calls.push(offset);
   return json({...directoryPage(),items:Array.from({length:40},(_,i)=>directoryChannel(offset+i+1)),nextCursor:offset<200?'iptv:'+(offset+40)+':'+'a'.repeat(16):null,total:240});
 },{public:true,apply:publicPolicy({apply:command=>command.op==='publicLive'?publicChannels:undefined}),measure:node=>{
   const leading=node.parentNode?.querySelector('.public-directory-leading');
   return {top:400+(parseFloat(leading?.style.height)||0)-scrollY,height:160};
 }});
 t.context.innerWidth=1000;await t.ui.setAccount('',t.user);for(let i=0;i<5;i++)await new Promise(setImmediate);await t.ui.freeTV();
 const click=label=>{const node=t.content.querySelectorAll('button').find(node=>node.textContent===label);assert(node,label);return node.onclick({preventDefault(){}});};
 const channel=id=>t.content.querySelectorAll('button').find(node=>node.getAttribute('data-public-channel')===directoryChannel(id).id);
 const top=id=>{const grid=t.content.querySelector('.public-directory-window'),index=grid.children.indexOf(channel(id));assert(index>=0);return parseFloat(t.content.querySelector('.public-directory-leading').style.height)+Math.floor(index/2)*274;};
 for(let i=0;i<3;i++)await click('Continue public channels');
 channel(90).focus();const originalTop=top(90);assert.equal(calls.length,4);
 await click('Continue public channels');assert.equal(calls.at(-1),160);
 assert.equal(t.content.querySelector('.public-directory-leading').style.height,'5480px');
 assert.equal(t.document.activeElement,channel(90));assert.equal(top(90),originalTop);assert.equal(channel(1),undefined);
 await click('Earlier public channels');assert.equal(calls.at(-1),0);
 assert.equal(t.content.querySelector('.public-directory-leading').style.height,'0px');
 assert.equal(t.content.querySelector('.public-directory-trailing').style.height,'5480px');
 assert.equal(t.document.activeElement,channel(90));assert.equal(top(90),originalTop);
 await click('Continue public channels');assert.equal(calls.at(-1),160);
 const before=calls.length;scrollY=400;t.context.scrollY=scrollY;t.events.scroll();
 await new Promise(resolve=>setTimeout(resolve,120));await until(()=>calls.length>before);
 assert.equal(calls.at(-1),0);assert.equal(t.document.activeElement,channel(90));assert.equal(top(90),originalTop);
 assert.equal(t.content.querySelector('.public-directory-leading').style.height,'0px');
});

const tvSportsFixture=()=>({"schema":1,"provider":"ESPN","league":"mlb","fetchedAt":"2026-11-29T22:00:00Z","stale":false,"event":{"id":"401907965","league":"mlb","name":"Atlanta at Philadelphia","shortName":"ATL @ PHI","date":"2026-11-29T22:00:00Z","home":{"id":"22","name":"Philadelphia","score":"3"},"away":{"id":"15","name":"Atlanta","score":"5"},"status":{"state":"in","detail":"Top 8th","period":8,"clock":null},"venue":"Fixture park","broadcasts":["Reported station"],"stats":[{"name":"hits","label":"Hits","away":"8","home":"6"}],"plays":[{"id":"501","text":"Solo home run.","period":8,"clock":null,"homeScore":"3","awayScore":"5","scoring":true,"teamId":"15"}]},"capability":{"providerId":"espn","competition":"mlb","sport":"baseball","scoreboard":true,"details":true,"standings":true,"playByPlay":"whenProvided","dataAuthorization":"operatorEvidenceRequired","termsUrl":"https://disneytermsofuse.com/english/"},"progression":{"periods":[{"away":"1","home":null}],"state":{"sport":"baseball","phase":"in","possessionTeamId":"15","latestPlay":{"id":"501","text":"Solo home run.","period":8,"clock":null,"homeScore":"3","awayScore":"5","scoring":true,"teamId":"15"},"metrics":[{"name":"hits","label":"Hits","away":"8","home":"6"}],"baseball":{"playId":"501","inning":8,"half":"top","balls":0,"strikes":1,"outs":2,"onFirst":false,"onSecond":true}}},"coverage":{"event":{"providerId":"espn","league":"mlb","id":"401907965","homeId":"22","awayId":"15"},"sourceUrl":"https://site.api.espn.com/apis/site/v2/sports/baseball/mlb/summary?event=401907965","observedAt":"2026-11-29T22:00:00Z","offers":[{"id":"espn:mlb:401907965:broadcast:0","broadcaster":"Reported radio","medium":"radio","reportedCountry":"US","language":"en","territory":"unverified","carriage":"providerListing","entitlement":"unknown","playback":"sourceOnly","sourceUrl":"https://www.espn.com/mlb/game/_/gameId/401907965"}]}});

test('TV and Vega retain one exact Sports presentation guard',()=>{
 assert.equal(fs.readFileSync(path.join(__dirname,'../web/sports-presentation.js'),'utf8'),fs.readFileSync(path.join(__dirname,'../vega/sports-presentation.cjs'),'utf8'));
 assert.match(html,/sports-presentation[.]js/);
});
async function sportsSurface(feed,overrides={}){
 const calls=[];let current=feed;
 const t=await setup(overrides.fetch,{public:true,apply:publicPolicy({apply:command=>{
   if(command.op!=='publicSports')return;
   calls.push(command.request);
   if(command.request.operation==='publicSportsScoreboard')return {response:{schema:1,provider:'ESPN',league:command.request.league,fetchedAt:current.fetchedAt,stale:false,events:[current.event]}};
   if(command.request.operation==='publicSportsEvent'){
     if(overrides.pending&&!command.body)return {url:'https://site.api.espn.com/apis/site/v2/sports/baseball/mlb/summary?event=401907965',maxBytes:2097152,provider:'ESPN'};
     return command.body?current:{response:current};
   }
   throw Error('Unexpected Sports request');
 }})});
 const click=async label=>{const button=t.content.querySelectorAll('button').find(node=>node.textContent===label);assert(button,label);return button.onclick({preventDefault(){}});};
 return {...t,calls,click,replace:value=>{current=value;},async open(){await t.ui.setAccount('',t.user);for(let i=0;i<5;i++)await new Promise(setImmediate);await t.ui.show('home');t.ui.publicClient().league('mlb');await t.ui.show('sports');await click('Game details');}};
}
test('TV actual game detail renders exact game state and source-only coverage without private requests',async()=>{
 const feed=tvSportsFixture();feed.fetchedAt=feed.coverage.observedAt=new Date().toISOString();const t=await sportsSurface(feed);await t.open();
 assert.match(t.content.textContent,/Reported game state/);assert.match(t.content.textContent,/Solo home run/);assert.match(t.content.textContent,/First base:\s+Empty/);assert.doesNotMatch(t.content.textContent,/Third base:/);
 assert.equal(t.calls.at(-1).event.homeId,'22');assert.equal(t.calls.at(-1).event.awayId,'15');assert.equal(t.calls.at(-1).event.id,feed.event.id);
 assert.equal('token' in t.calls.at(-1),false);await t.click('Coverage');
 assert.match(t.content.textContent,/Reported radio · radio/);assert.match(t.content.textContent,/Access and territory unverified/);
 assert.equal(t.content.querySelectorAll('a').find(node=>node.textContent==='Open provider listing').href,'https://www.espn.com/mlb/game/_/gameId/401907965');
 assert(!t.content.querySelectorAll('button').some(node=>/Play broadcast|Listen to game/.test(node.textContent)));
});
test('TV failed game refresh retains the prior exact evidence and restores focused controls',async()=>{
 const feed=tvSportsFixture();feed.fetchedAt=feed.coverage.observedAt=new Date().toISOString();const t=await sportsSurface(feed);await t.open();
 const refresh=t.content.querySelectorAll('button').find(node=>node.textContent==='Refresh');refresh.focus();
 const bad=structuredClone(feed);bad.progression.state.latestPlay.text='Unrelated latest play';t.replace(bad);await t.click('Refresh');
 assert.match(t.content.textContent,/latest play differs/);assert.match(t.content.textContent,/Showing the previous provider response/);assert.match(t.content.textContent,/Solo home run/);
 assert.doesNotMatch(t.content.textContent,/Unrelated latest play/);assert.equal(t.document.activeElement.textContent,'Refresh');
 t.replace(feed);await t.click('Retry');assert.doesNotMatch(t.content.textContent,/Refresh failed/);
});
test('TV late game response cannot reopen a retired Sports page',async()=>{
 const feed=tvSportsFixture();feed.fetchedAt=feed.coverage.observedAt=new Date().toISOString();let finish;
 const t=await sportsSurface(feed,{pending:true,fetch:url=>url.hostname==='site.api.espn.com'?new Promise(resolve=>finish=resolve):undefined});
 await t.ui.setAccount('',t.user);for(let i=0;i<5;i++)await new Promise(setImmediate);await t.ui.show('home');t.ui.publicClient().league('mlb');await t.ui.show('sports');
 const pending=t.click('Game details');await until(()=>finish);await t.ui.show('home');finish(json({provider:'fixture'}));await pending;
 assert.doesNotMatch(t.content.textContent,/Reported game state|Solo home run/);
});


test('TV Sports refresh restores the exact later coverage offer after reordered listings',async()=>{
 const feed=tvSportsFixture();feed.fetchedAt=feed.coverage.observedAt=new Date().toISOString();
 const second={...feed.coverage.offers[0],id:'espn:mlb:401907965:broadcast:1',broadcaster:'Second reported station',medium:'television'};
 feed.coverage.offers.push(second);const t=await sportsSurface(feed);await t.open();await t.click('Coverage');
 const offers=t.content.querySelectorAll('a').filter(node=>node.textContent==='Open provider listing');assert.equal(offers.length,2);
 offers[1].focus();const key=offers[1].getAttribute('data-sports-focus');assert.equal(key,'offer:'+second.id);
 const updated=structuredClone(feed);updated.coverage.offers.reverse();t.replace(updated);await t.click('Refresh');
 assert.equal(t.document.activeElement.getAttribute('data-sports-focus'),key);
 assert.equal(t.document.activeElement.parentNode.querySelector('h3').textContent,'Second reported station · television');
 assert.equal(t.content.querySelectorAll('a').filter(node=>node.textContent==='Open provider listing').length,2);
});


test('smart TV guide retains pages, retries only the failed offset and keeps continuation focus',async()=>{
 const channel={Id:'aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa',Name:'Fixture channel'};
 const at=Date.now(),start=new Date(at-60000).toISOString(),end=new Date(at+3600000).toISOString();
 const programmes=Array.from({length:250},(_,i)=>({Id:String(i),ChannelId:channel.Id,Name:'Page one '+i,StartDate:start,EndDate:end}));
 let fail=true;
 const t=await setup(u=>u.pathname==='/LiveTv/Channels'?json({Items:[channel],TotalRecordCount:1}):u.pathname==='/LiveTv/Programs'?
   u.searchParams.get('StartIndex')==='250'?(fail?json({},503):json({Items:[{ChannelId:channel.Id,Name:'Page two',StartDate:start,EndDate:end}],TotalRecordCount:251})):json({Items:programmes,TotalRecordCount:251}):undefined);
 await t.ui.show('guide');
 assert.match(t.content.textContent,/Page one/);
 const more=t.content.querySelectorAll('button').find(b=>b.textContent==='Load more programmes');assert(more);
 more.focus();more.onclick();more.onclick();
 await until(()=>t.content.textContent.includes('Retry programmes'));
 assert.match(t.content.textContent,/Page one/);
 assert.equal(t.requests.filter(r=>r.url.pathname==='/LiveTv/Programs').length,2);
 assert.equal(t.document.activeElement,more);
 fail=false;more.onclick();await until(()=>t.content.textContent.includes('Guide loaded'));
 assert.equal(t.requests.filter(r=>r.url.searchParams.get('StartIndex')==='250').length,2);
 assert(t.content.contains(t.document.activeElement));
});

test('smart TV slow guide shows channels and navigation before programmes finish',async()=>{
 let finish;const channel={Id:'aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa',Name:'Visible while loading'};
 const t=await setup(u=>u.pathname==='/LiveTv/Channels'?json({Items:[channel],TotalRecordCount:1}):u.pathname==='/LiveTv/Programs'?new Promise(resolve=>finish=resolve):undefined);
 const loading=t.ui.show('guide');await until(()=>finish);
 assert.match(t.content.textContent,/Visible while loading/);
 assert.match(t.content.textContent,/Loading programmes/);
 await t.ui.show('search');finish(json({Items:[]}));await loading;
 assert.doesNotMatch(t.content.textContent,/Visible while loading/);
});


test('smart TV guide follows short pages with a reported remainder and preserves programme focus',async()=>{
 const channel={Id:'aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa',Name:'Fixture channel'};
 const at=Date.now(),a=new Date(at-60000).toISOString(),b=new Date(at+3600000).toISOString();
 const t=await setup(u=>u.pathname==='/LiveTv/Channels'?json({Items:[channel],TotalRecordCount:1}):u.pathname==='/LiveTv/Programs'?json({Items:[{ChannelId:channel.Id,Name:'Stable programme',StartDate:a,EndDate:b}],TotalRecordCount:2}):undefined);
 await t.ui.show('guide');const old=t.content.querySelector('.guide-cell-button');old.focus();old.onclick();
 t.content.querySelectorAll('button').find(b=>b.textContent==='Load more programmes').onclick();
 await until(()=>t.content.textContent.includes('Guide loaded'));
 assert(t.content.contains(t.document.activeElement));assert.equal(t.document.activeElement.dataset.guideKey,old.dataset.guideKey);
 assert.match(t.content.querySelector('.guide-selection').textContent,/Stable programme/);
 assert.equal(t.requests.filter(r=>r.url.pathname==='/LiveTv/Programs')[1].url.searchParams.get('StartIndex'),'1');
});

test('smart TV programme 404 remains retryable and leaves channel controls visible',async()=>{
 const channel={Id:'aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa',Name:'Visible channel'};
 const t=await setup(u=>u.pathname==='/LiveTv/Channels'?json({Items:[channel],TotalRecordCount:25}):u.pathname==='/LiveTv/Programs'?json({},404):undefined);
 await t.ui.show('guide');assert.match(t.content.textContent,/Visible channel/);assert.match(t.content.textContent,/Retry programmes/);
 assert.match(t.content.textContent,/Next channels/);assert.doesNotMatch(t.content.textContent,/Guide loaded/);
});

test('smart TV last channel page and successful channel retry leave a visible focus target',async()=>{
 const channel={Id:'aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa',Name:'Fixture channel'};let fail=false;
 const t=await setup(u=>u.pathname==='/LiveTv/Channels'?(fail?json({},503):json({Items:[channel],TotalRecordCount:u.searchParams.get('StartIndex')==='0'?25:25})):u.pathname==='/LiveTv/Programs'?json({Items:[]}):undefined);
 await t.ui.show('guide');let next=t.content.querySelectorAll('button').find(b=>b.textContent==='Next channels');next.focus();next.onclick();
 await until(()=>t.requests.some(r=>r.url.searchParams.get('StartIndex')==='24'));await new Promise(setImmediate);
 assert(t.content.contains(t.document.activeElement));assert.equal(t.document.activeElement.textContent,'Earlier');
 fail=true;t.content.querySelectorAll('button').find(b=>b.textContent==='Now').onclick();await until(()=>t.content.querySelectorAll('button').some(b=>b.textContent==='Retry'));
 fail=false;const retry=t.content.querySelectorAll('button').find(b=>b.textContent==='Retry');retry.focus();retry.onclick();
 await until(()=>t.content.textContent.includes('Guide loaded'));assert(t.content.contains(t.document.activeElement));
});


test('TV controls BODY starts on a visible control and keeps directional geometry',async()=>{
 const t=await setup(undefined,{signedOut:true});
 const control=(tag,box)=>{const n=t.document.createElement(tag);n.getClientRects=()=>[box];n.getBoundingClientRect=()=>box;return n;};
 const home=control('button',{left:0,top:0,right:120,bottom:50,width:120,height:50});
 const next=control('button',{left:130,top:0,right:250,bottom:50,width:120,height:50});
 const shelf=control('button',{left:400,top:1400,right:520,bottom:1450,width:120,height:50});
 t.document.querySelectorAll=()=>[home,next,shelf];t.context.innerHeight=720;t.context.innerWidth=1280;
 t.document.body.getBoundingClientRect=()=>({left:0,top:0,width:1280,height:3000});
 t.document.activeElement=t.document.body;
 const press=key=>t.events['document:keydown']({key,target:t.document.activeElement,preventDefault(){}});
 press('ArrowDown');assert.equal(t.document.activeElement,home);
 press('ArrowRight');assert.equal(t.document.activeElement,next);
 press('ArrowLeft');assert.equal(t.document.activeElement,home);
});

test('TV controls account Back leaves the form without retiring saved account state',async()=>{
 for(const key of ['Escape','Back',10009,461]){
  const t=await setup(undefined,{signedOut:true,prepare({document,node}){const form=document.createElement('form');form.className='signin';node('content').appendChild(form);}});
  await t.ui.show('account');assert.equal(t.ui.state().viewName,'account');
  const before=t.nativeCommands.length;
  t.events['document:keydown']({key:typeof key==='string'?key:'Unidentified',keyCode:typeof key==='number'?key:undefined,target:t.nodes.get('accountCode'),preventDefault(){}});
  await until(()=>t.ui.state().viewName==='home');
  assert(!t.nativeCommands.slice(before).some(c=>['logout','discard','begin','approve'].includes(c.op)));
 }
});

test('TV controls input editing and select arrows keep native defaults',async()=>{
 const t=await setup(undefined,{signedOut:true});
 for(const [tag,keys] of [['INPUT',['ArrowLeft','ArrowRight','Backspace']],['SELECT',['ArrowUp','ArrowDown','ArrowLeft','ArrowRight']]]){
  for(const key of keys){let prevented=false;
   t.events['document:keydown']({key,target:{tagName:tag},preventDefault(){prevented=true;}});
   assert.equal(prevented,false,tag+' '+key);
  }
 }
});

test('TV controls directory missing service reports public access instead of book reading',async()=>{
 const f=publicFixture({configuration:{schema:1,base:null}});
 f.context.location=new URL('http://localhost:18765');
 await assert.rejects(f.client.directoryBrowse(),error=>{
  assert.match(error.message,/public source.*unavailable in this package/i);assert.doesNotMatch(error.message,/book/i);return true;
 });
 assert.equal(f.requests.length,0);
});

test('public guide batches visible stations and changes Now on the exact listing boundary',async()=>{
 const t=publicFixture({configuration:{schema:1,base:'https://public.bluefin.test'},fetch:()=>json({programs:[
  {channelId:'public-live-ebs',title:'Briefing',start:'2026-12-04T17:00:00Z',end:'2026-12-04T18:00:00Z',description:'Questions from the press.'},
  {channelId:'public-live-ebs',title:'Debate',start:'2026-12-04T18:00:00Z',end:'2026-12-04T19:00:00Z'},
  {channelId:'public-live-ebs',title:'Bad end',start:'2026-12-04T18:00:00Z',end:'2026-12-04T17:00:00Z'},
  {channelId:'unrequested',title:'Other station',start:'2026-12-04T17:30:00Z',end:'2026-12-04T18:30:00Z'}
 ]})});
 const ids=['public-live-ebs','public-live-ebsplus'],records=await t.client.guide(ids);
 assert.equal(t.requests.length,1);
 assert.deepEqual(JSON.parse(t.requests[0].options.body),{operation:'publicLiveGuide',channelIds:ids});
 assert.equal(t.requests[0].options.credentials,'omit');
 const guard=require('../vega/live-directory.cjs'),before=guard.nowNext(records[ids[0]],Date.parse('2026-12-04T17:59:59.999Z'));
 assert.equal(before.now.description,'Questions from the press.');assert.equal(before.next.title,'Debate');
 assert.equal(guard.nowNext(records[ids[0]],Date.parse('2026-12-04T18:00:00Z')).now.title,'Debate');
 assert.deepEqual(guard.nowNext(records[ids[1]],Date.now()),{now:null,next:null});
 assert.equal(records.unrequested,undefined);assert.equal(records[ids[0]].length,2);
 assert.equal(guard.channel({...directoryChannel(),artworkUrl:'https://station.example/logo.png'}).artworkUrl,'https://station.example/logo.png');
 assert.throws(()=>guard.channel({...directoryChannel(),artworkUrl:'http://station.example/logo.png'}));
});

test('opening Free TV renders station artwork and both programme titles while preserving Watch',async()=>{
 const station={...publicChannels[0],artworkUrl:'https://station.example/logo.png'},now=Date.now(),guideCalls=[];
 const when=delta=>new Date(now+delta).toISOString();
 const t=await setup((url,options)=>{
  if(url.pathname==='/public-service.json')return json({schema:1,base:'https://public.bluefin.test'});
  if(url.pathname!=='/Bluefin/Public/v1/read')return;
  const input=JSON.parse(options.body);
  if(input.operation==='publicLiveGuide'){guideCalls.push(input.channelIds);return json({programs:[
   {channelId:station.id,title:'Live press briefing',description:'Press questions in Brussels',start:when(-60000),end:when(3600000)},
   {channelId:station.id,title:'Afternoon debate',start:when(3600000),end:when(7200000)}]});}
  return json({...directoryPage(),items:[],total:0,nextCursor:null});
 },{signedOut:true,public:true,apply:publicPolicy({apply:cmd=>cmd.op==='publicLive'?[station,publicChannels[1]]:undefined})});
 await t.ui.freeTV();await new Promise(resolve=>setTimeout(resolve,180));
 await until(()=>t.content.textContent.includes('Afternoon debate'));
 assert.match(t.content.textContent,/Live press briefing/);assert.match(t.content.textContent,/Press questions in Brussels/);
 assert(t.content.querySelectorAll('button').some(button=>button.textContent==='Watch '+station.name));
 assert(t.content.querySelectorAll('img').some(image=>image.src===station.artworkUrl));
 assert.deepEqual(guideCalls,[[station.id,publicChannels[1].id]]);
 t.events.pagehide();
});

test('antenna guide keeps embedded current airings through failure and replaces them on retry',async()=>{
 const compact='aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa',formatted='AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA';
 const at=Date.now(),iso=offset=>new Date(at+offset).toISOString();
 const current={Id:'current',Name:'Embedded current',ChannelId:formatted,StartDate:iso(-300000),EndDate:iso(600000)};
 const channel={Id:compact,Name:'Antenna',CurrentProgram:current};
 const other={Id:'other',Name:'Other station',CurrentProgram:{...current,Name:'Wrong-channel title'}};
 let finish,fail=true;
 const t=await setup(u=>u.pathname==='/LiveTv/Channels'?json({Items:[channel,other],TotalRecordCount:2}):
  u.pathname==='/LiveTv/Programs'?(fail?new Promise(resolve=>finish=resolve):json({Items:[
   {...current,Name:'Corrected schedule'}, {...current,Id:'next',Name:'Next airing',StartDate:iso(1200000),EndDate:iso(2400000)}]})):undefined);
 const loading=t.ui.show('guide');await until(()=>finish);
 assert.match(t.content.textContent,/Embedded current/);assert.doesNotMatch(t.content.textContent,/Wrong-channel title/);
 assert.equal(t.requests.find(r=>r.url.pathname==='/LiveTv/Channels').url.searchParams.get('AddCurrentProgram'),'true');
 finish(json({},503));await loading;
 assert.match(t.content.textContent,/Embedded current/);
 fail=false;t.content.querySelectorAll('button').find(b=>b.textContent==='Retry programmes').onclick();
 await until(()=>t.content.textContent.includes('Corrected schedule'));
 assert.match(t.content.textContent,/Next airing/);assert.doesNotMatch(t.content.textContent,/Embedded current|Wrong-channel title/);
});

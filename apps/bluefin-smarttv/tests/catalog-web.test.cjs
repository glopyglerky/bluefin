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
 setAttribute(k,v){this.attributes[k]=String(v);}addEventListener(){}focus(){}scrollIntoView(){}
 querySelector(selector){return this.querySelectorAll(selector)[0]||null;}
 querySelectorAll(selector){return this.children.flatMap(child=>[...(selector[0]==='.'?child.className.split(' ').includes(selector.slice(1)):selector.split(',').map(x=>x.toUpperCase()).includes(child.tagName))?[child]:[],...child.querySelectorAll(selector)]);}
 contains(node){return this===node||this.children.some(child=>child.contains(node));}
 remove(){if(this.parentNode)this.parentNode.children=this.parentNode.children.filter(x=>x!==this);this.parentNode=null;}
}
function setup(reply){
 const nodes=new Map(),requests=[],events={},user='11111111111141118111111111111111';
 const node=id=>{if(!nodes.has(id))nodes.set(id,new Element('div'));return nodes.get(id);};
 const document={getElementById:node,createElement:tag=>new Element(tag),createDocumentFragment:()=>new Element('fragment'),
  body:new Element('body'),activeElement:new Element('button'),querySelectorAll:()=>[],querySelector:()=>new Element('button'),addEventListener(){}};
 const transport=async(url,options)=>{const u=new URL(url);requests.push({url:u,options});const result=await reply?.(u,options);
  return result||new Response(JSON.stringify(u.pathname==='/Bluefin/TV/v1'?{version:1,mediaLease:true}:u.pathname==='/Bluefin/Home/Recommendations'?{recommendations:[]}:u.pathname==='/Movies/Recommendations'?[]:{Items:[],TotalRecordCount:0}),{headers:{'Content-Type':'application/json'}});};
 const context=vm.createContext({document,location:new URL('https://bluefin.test'),URL,fetch:transport,Response,AbortController,Uint8Array,Blob,Map,Set,
  setTimeout,clearTimeout,setInterval(){},clearInterval(){},localStorage:{getItem(){throw Error('Unavailable');}},getComputedStyle:()=>({visibility:'visible'})});
 context.window=context;context.addEventListener=(name,callback)=>{events[name]=callback;};context.scrollTo=()=>{};
 context.BluefinPolicy={load:()=>Promise.resolve(),apply:()=>({})};context.BluefinPlatform={name:'Test TV',init(){},exit(){},position:()=>({}),stop(){}};
 vm.runInContext(source.replace(/\}\(\)\);\s*$/,"globalThis.contract={browse,show,search,searchMore,searchCall,homeRecommendations,acceptLogin,beginChallenge,cancelChallenge,setAccount:function(t,u){token=t;user=u;server='https://bluefin.test';},state:function(){return {epoch:epoch,viewName:viewName,searchState:searchState};}};}());"),context);
 context.contract.setAccount('fixture-token',user);
 return {ui:context.contract,requests,content:node('content'),nodes,user,context,document,events};
}
const json=(value,status=200)=>new Response(JSON.stringify(value),{status,headers:{'Content-Type':'application/json'}});
test('smart TV primary navigation has the six requested categories with separate utilities',()=>{
 const nav=html.match(/<nav id="nav"[\s\S]*?<\/nav>/)[0];
 assert.deepEqual([...nav.matchAll(/<button[^>]*>([^<]*)<\/button>/g)].map(match=>match[1]),['Home','Sports','TV Shows','Movies','Live TV','Music']);
 assert.match(html,/id="utilities"/);assert.match(html,/data-view="collections"/);
});
test('smart TV refined search queries every server page and counts duplicate source rows',async()=>{
 const a={Id:'22222222222242228222222222222222',Name:'A',Type:'Movie'},b={Id:'33333333333343338333333333333333',Name:'B',Type:'Movie'};
 const t=setup(u=>u.searchParams.get('SearchTerm')==='sea'?json({Items:u.searchParams.get('StartIndex')==='0'?[a,a]:[b],TotalRecordCount:3}):undefined);
 await t.ui.show('search');await t.ui.search('sea',{scope:'movies',studioID:'44444444444444448444444444444444',tag:'Service: Acme+',collectionID:'55555555555545558555555555555555'});
 await t.ui.searchMore('library');
 const requests=t.requests.filter(r=>r.url.searchParams.get('SearchTerm')==='sea');
 assert.equal(requests.length,2);assert.equal(requests[1].url.searchParams.get('StartIndex'),'2');
 for(const {url}of requests){assert.equal(url.searchParams.get('IncludeItemTypes'),'Movie');assert.equal(url.searchParams.get('StudioIds'),'44444444444444448444444444444444');assert.equal(url.searchParams.get('Tags'),'Service: Acme+');assert.equal(url.searchParams.get('ParentId'),'55555555555545558555555555555555');}
 assert.deepEqual(Array.from(t.ui.state().searchState.pages[0].items,x=>x.Name),['A','B']);
});
test('smart TV broad search includes artists and live programme endpoints',async()=>{
 const t=setup();await t.ui.show('search');await t.ui.search('sea',{scope:'all'});
 assert(t.requests.some(r=>r.url.pathname==='/Artists'));assert(t.requests.some(r=>r.url.pathname==='/LiveTv/Programs'));assert(t.requests.some(r=>r.url.pathname==='/LiveTv/Channels'));
});
test('smart TV home never changes a denied recommendation request into legacy access',async()=>{
 for(const status of [404,403]){
  const t=setup(u=>u.pathname==='/Bluefin/Home/Recommendations'?json({},status):u.pathname==='/Movies/Recommendations'?json([]):undefined);
  await t.ui.show('home');
  assert.equal(t.requests.filter(r=>r.url.pathname==='/Movies/Recommendations').length,status===404?1:0);
 }
});

test('smart TV metadata controls survive initial search and changed search generations',async()=>{
 let finish;
 const t=setup(async u=>{
  if(u.pathname==='/Studios'){await new Promise(resolve=>finish=resolve);return json({Items:[{Id:'44444444444444448444444444444444',Name:'Studio from server'}],TotalRecordCount:1});}
  if(u.pathname==='/Items/Filters2')return json({Tags:['Service: Acme+']});
 });
 await t.ui.show('search');await t.ui.search('later',{scope:'movies'});
 finish();for(let n=0;n<20;n++)await new Promise(setImmediate);
 assert.match(t.content.textContent,/Studio from server/);assert.match(t.content.textContent,/Service: Acme\+/);
});

test('smart TV artist selection pages through credited media instead of a folder',async()=>{
 const t=setup(),artist='77777777777747778777777777777777';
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
 const t=setup(u=>u.pathname==='/LiveTv/Channels'?json({Items:[channel],TotalRecordCount:1}):
  u.pathname==='/LiveTv/Programs'?json({Items:programmes}):undefined);
 t.context.Date=class extends Date{constructor(...args){super(...(args.length?args:[now]));}static now(){return now;}};
 const intervals=new Map();let next=0;
 t.context.setInterval=(callback,delay)=>{const id=++next;intervals.set(id,{callback,delay});return id;};
 t.context.clearInterval=id=>intervals.delete(id);
 await t.ui.show('guide');
 const grid=t.content.querySelector('.guide-scroll'),marker=grid.querySelector('.guide-current-time'),cells=grid.querySelectorAll('.guide-cell');
 const first=cells[0],second=cells[1],control=first.querySelector('button');
 assert(control&&marker);assert.match(marker.textContent,/Now /);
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
test('smart TV passkey QR keeps the same canonical request and 320px full image across appearances',async()=>{
 let finishExchange;const ticket='a'.repeat(32),proof={ticket,secret:'fixture-only'};
 const t=setup(url=>url.pathname.endsWith('/Initiate')?json({qr_url:'https://bluefin.test/Bluefin/Accounts/Passkey/QR/'+ticket,code:'123456',proof}):
  url.pathname.endsWith('/Exchange')?new Promise(resolve=>finishExchange=()=>resolve(json({pending:true}))):undefined);
 const listeners=new Set(),query={matches:true,addEventListener(_kind,fn){listeners.add(fn);},removeEventListener(_kind,fn){listeners.delete(fn);}};
 t.context.matchMedia=()=>query;
 const running=t.ui.beginChallenge('passkey');await until(()=>finishExchange);
 const image=t.nodes.get('deviceChallenge').querySelector('img');assert(image);
 assert.equal(image.width,320);assert.equal(image.height,320);assert.equal(image.className,'passkey-qr');
 assert.equal(image.src,'https://bluefin.test/Bluefin/Accounts/Passkey/QR/'+ticket+'?appearance=dark');
 query.matches=false;for(const change of listeners)change({matches:false});
 assert.equal(image.src,'https://bluefin.test/Bluefin/Accounts/Passkey/QR/'+ticket+'?appearance=light');
 assert.equal(t.requests.filter(row=>row.url.pathname.endsWith('/Initiate')).length,1);
 assert.equal(listeners.size,1);await t.ui.cancelChallenge();assert.equal(listeners.size,0);assert.equal(image.src,'');finishExchange();await running;
 assert.equal(t.requests.filter(row=>row.url.pathname.endsWith('/Cancel')).length,1);
});
test('smart TV validates the bare passkey QR route before adding an appearance query',async()=>{
 const t=setup(url=>url.pathname.endsWith('/Initiate')?json({qr_url:'https://bluefin.test/Bluefin/Accounts/Passkey/QR/'+'a'.repeat(32)+'?appearance=dark',code:'123456',proof:{ticket:'fixture'}}):undefined);
 await assert.rejects(t.ui.beginChallenge('passkey'),/Invalid passkey scan link/);
 assert.equal(t.nodes.get('deviceChallenge').querySelector('img'),null);
 assert.equal(t.requests.filter(row=>row.url.pathname.endsWith('/Cancel')).length,1);
});

test('smart TV page retirement disposes QR appearance callbacks before a late theme event',async()=>{
 let finishExchange;const ticket='b'.repeat(32);
 const t=setup(url=>url.pathname.endsWith('/Initiate')?json({qr_url:'https://bluefin.test/Bluefin/Accounts/Passkey/QR/'+ticket,code:'123456',proof:{ticket}}):
  url.pathname.endsWith('/Exchange')?new Promise(resolve=>finishExchange=()=>resolve(json({pending:true}))):undefined);
 const listeners=new Set(),query={matches:false,addEventListener(_kind,fn){listeners.add(fn);},removeEventListener(_kind,fn){listeners.delete(fn);}};t.context.matchMedia=()=>query;
 const running=t.ui.beginChallenge('passkey');await until(()=>finishExchange);
 const image=t.nodes.get('deviceChallenge').querySelector('img'),late=[...listeners][0];
 t.events.pagehide();assert.equal(listeners.size,0);assert.equal(image.src,'');query.matches=true;late();assert.equal(image.src,'');
 await t.ui.cancelChallenge();finishExchange();await running;
});

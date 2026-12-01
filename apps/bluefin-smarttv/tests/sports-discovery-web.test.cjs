'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict');
const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
const F=require('../../bluefin-universal/tests/helpers/sports-discovery-fixtures.cjs');
const common=path.join(__dirname,'../web'),modelPath=path.join(__dirname,'../../bluefin-universal/sports-discovery.js');
const KEY='bluefin.tv.public.v1';
class Events{
 constructor(){this.listeners=new Map();}
 addEventListener(name,fn){if(!this.listeners.has(name))this.listeners.set(name,new Set());this.listeners.get(name).add(fn);}
 removeEventListener(name,fn){this.listeners.get(name)?.delete(fn);}
 fire(name,event={}){for(const fn of [...(this.listeners.get(name)||[])])fn(event);}
}
function setup(reply=async()=>{throw Error('Unexpected transport');}){
 const timers=new Map(),requests=[],selections=[],notices=[],saved=new Map();
 let nextTimer=0,account='signed-out',rejectStorage=false;
 const document=new Events(),window=new Events();
 class Element extends Events{
  constructor(tag){super();this.tagName=tag.toUpperCase();this.children=[];this.attributes={};this.style={};this.className='';this._text='';this.ownerDocument=document;}
  appendChild(child){child.remove();this.children.push(child);child.parentNode=this;return child;}
  remove(){if(this.parentNode)this.parentNode.children=this.parentNode.children.filter(child=>child!==this);this.parentNode=null;}
  set textContent(value){this._text=String(value);for(const child of this.children)child.parentNode=null;this.children=[];}
  get textContent(){return this._text+this.children.map(child=>child.textContent).join(' ');}
  setAttribute(name,value){this.attributes[name]=String(value);}
  getAttribute(name){return this.attributes[name]??null;}
  matches(selector){if(selector[0]==='.')return this.className.split(' ').includes(selector.slice(1));
   if(selector[0]==='[')return Object.hasOwn(this.attributes,selector.slice(1,-1));return this.tagName===selector.toUpperCase();}
  querySelectorAll(selector){return this.children.flatMap(child=>[...(child.matches(selector)?[child]:[]),...child.querySelectorAll(selector)]);}
  querySelector(selector){return this.querySelectorAll(selector)[0]||null;}
  contains(value){return this===value||this.children.some(child=>child.contains(value));}
  focus(){document.activeElement=this;}
  getBoundingClientRect(){return {top:(this.className==='sports-discovery-window'?400:200)-window.scrollY,height:220};}
  animate(){this.animated=true;}
 }
 document.hidden=false;document.createElement=tag=>new Element(tag);document.body=new Element('body');document.activeElement=document.body;
 window.document=document;window.scrollY=0;window.innerHeight=720;window.scrollTo=(_x,y)=>{
  const canvas=root.querySelector('.sports-discovery-window');
  const max=window.clampScrolling?(canvas?Math.max(0,400+parseFloat(canvas.style.height)-window.innerHeight):0):Infinity;
  window.scrollY=Math.max(0,Math.min(max,y));
 };window.matchMedia=()=>({matches:false});
 const root=new Element('section');document.body.appendChild(root);
 const storage={getItem:key=>saved.get(key)||null,setItem(key,value){if(rejectStorage)throw Error('Storage full');saved.set(key,value);}};
 const policy={apply(command){
  if(command.op==='freeLibrary')return {response:{schema:1,sources:[]}};
  assert.equal(command.op,'publicSports');
  const selection=command.request;
  if(Object.hasOwn(command,'body'))return JSON.parse(command.body);
  return {url:F.source(selection,selection.cursor?Number(selection.cursor.replace(/^c/,''))/20+1:1),provider:'ESPN',maxBytes:2097152};
 }};
 const transport=async(url,options)=>{const request={url,options};requests.push(request);const value=await reply(new URL(url),options);
  return value instanceof Response?value:new Response(JSON.stringify(value),{headers:{'Content-Type':'application/json'}});};
 Object.assign(window,{URL,TextEncoder,TextDecoder,AbortController,Uint8Array,Response,Promise,Map,Set,fetch:transport,
  setTimeout(fn,delay){const key=++nextTimer;timers.set(key,{fn,delay});return key;},clearTimeout:key=>timers.delete(key)});
 const context=vm.createContext(window);context.window=context;
 vm.runInContext(fs.readFileSync(modelPath,'utf8'),context,{filename:'sports-discovery.js'});
 vm.runInContext(fs.readFileSync(path.join(common,'sports-discovery-ui.js'),'utf8'),context,{filename:'sports-discovery-ui.js'});
 vm.runInContext(fs.readFileSync(path.join(common,'public.js'),'utf8'),context,{filename:'public.js'});
 const makeClient=()=>context.BluefinPublic.createClient({policy,storage,fetch:transport,context:()=>account,notice:value=>notices.push(value)});
 let client=makeClient(),active=true,view;
 const create=(input,checkpoint)=>{view=context.BluefinTVSportsDiscovery.create({root,client,input,checkpoint,current:()=>active,
  select:(selection,title)=>selections.push({selection:JSON.parse(JSON.stringify(selection)),title}),handoff:()=>{},guide:()=>{},notice:value=>notices.push(value)});return view;};
 return {root,window,document,requests,selections,notices,timers,storage,saved,context,create,makeClient,
  get client(){return client;},reload(){client=makeClient();return client;},set account(value){account=value;},
  set rejectStorage(value){rejectStorage=value;},retire(){active=false;view?.destroy();client.cancel();},
  click(key){const found=root.querySelectorAll('[data-sports-focus]').find(node=>node.getAttribute('data-sports-focus')===key);assert(found,'Control '+key);assert(!found.disabled,key+' is disabled');return found.onclick();},
  tick(delay){const selected=[...timers].filter(([,timer])=>timer.delay===delay);for(const [key,timer]of selected){timers.delete(key);timer.fn();}},
  loadPrefs(value){saved.set(KEY,JSON.stringify(value));client=makeClient();return client;}};
}
const plain=value=>JSON.parse(JSON.stringify(value));
async function settle(){for(let i=0;i<20;i++)await new Promise(setImmediate);}
const target=(id='driver-1')=>({competitionId:'espn:racing:f1',participantKind:'athlete',participantId:id});

test('TV discovery follows exact anonymous selectors through sport, competition, event and contest',async t=>{
 const input={operation:'publicSportsDirectory'},s=setup(async()=>F.directory(input,F.sports(0,1)));t.after(()=>s.retire());
 const view=s.create(input);await view.ready;await settle();await s.click('row:espn:sport-0');
 assert.deepEqual(s.selections[0].selection,{operation:'publicSportsDirectory',sport:'sport-0'});
 const options=s.requests[0].options;assert.equal(options.credentials,'omit');assert.equal(options.redirect,'error');assert.equal(options.referrerPolicy,'no-referrer');
 assert.equal(Object.keys(options.headers).some(key=>/authorization|cookie|token/i.test(key)),false);
 const selection={operation:'publicSportsCompetition',competitionId:'espn:football:nfl',date:F.DATE};
 const events=setup(async()=>({...F.base(selection),events:[F.event()],total:1,nextCursor:null}));t.after(()=>events.retire());
 const list=events.create(selection);await list.ready;await settle();await events.click('row:401');
 assert.deepEqual(events.selections[0].selection,{operation:'publicSportsEventContests',competitionId:selection.competitionId,date:F.DATE,eventId:'401'});
 const parent=events.selections[0].selection,contests=setup(async()=>({...F.base(parent),event:F.event(),coverage:F.coverage(parent,F.event()),contests:[F.game()],total:1,nextCursor:null}));t.after(()=>contests.retire());
 const contestsView=contests.create(parent);await contestsView.ready;await settle();await contests.click('row:401');
 assert.deepEqual(contests.selections[0].selection,F.selection);
});

test('TV follows keep recognized legacy teams authoritative across both screens',()=>{
 const s=setup(),legacy={competitionId:'espn:hockey:nhl',participantKind:'team',participantId:'1'};
 const pref=s.client.preferences();pref.following=['espn:nhl:team:1'];pref.followTargets=[legacy,target()];
 s.loadPrefs(pref);assert.equal(s.client.followingTargets().length,2);
 s.client.followTarget(target('driver-2'),'Second driver');
 assert.deepEqual(plain(s.client.preferences().following),['espn:nhl:team:1']);
 assert.equal(s.client.preferences().followTargets.some(value=>value.competitionId==='espn:hockey:nhl'),false);
 s.client.follow({id:'1',name:'Team one'},'nhl');
 assert.equal(s.client.followsTarget(legacy),false);assert.equal(s.client.followingTargets().length,2);
 s.client.followTarget(legacy,'Team one');assert.deepEqual(plain(s.client.preferences().following),['espn:nhl:team:1']);
 assert.equal(s.reload().follows({id:'1'},'nhl'),true);
});

test('TV typed follow saves retain old state on failure and preserve bounded Unicode labels',()=>{
 const s=setup();s.client.followTarget(target(),'🏁'.repeat(100));
 const label=s.client.followName(target());assert.equal(label.length,128);
 assert.equal(s.reload().followName(target()),label);assert.equal(s.client.preferences().enabled,true);
 const old=plain(s.client.preferences());s.rejectStorage=true;
 assert.throws(()=>s.client.followTarget(target('driver-2'),'Second'),/previous selection is retained/);
 assert.deepEqual(plain(s.client.preferences()),old);
 assert.throws(()=>s.client.followTarget({...target(),participantId:'driver-2\n'},'Invalid'),/verified/);
});

test('TV follow limit counts the canonical union and rejects oversized restored input',()=>{
 const s=setup(),pref=s.client.preferences();
 pref.followTargets=Array.from({length:256},(_,n)=>target('driver-'+n));s.loadPrefs(pref);
 assert.equal(s.client.followingTargets().length,256);
 assert.throws(()=>s.client.followTarget(target('driver-next'),'Next'),/following list is full/);
 const invalid=plain(pref);invalid.following=['espn:nhl:team:1'];s.loadPrefs(invalid);
 assert.equal(s.client.preferences().enabled,false);assert.equal(s.client.followingTargets().length,0);
 const newline=s.client.preferences();newline.enabled=true;newline.following=['espn:nhl:team:1\n'];s.loadPrefs(newline);
 assert.equal(s.client.preferences().enabled,false);
});

test('TV external cancellation and account changes prevent late normalized responses',async()=>{
 let finish;const input={operation:'publicSportsDirectory'},s=setup(()=>new Promise(resolve=>{finish=resolve;}));
 const controller=new AbortController(),pending=s.client.read('publicSports',input,controller.signal);
 await settle();controller.abort();assert.equal(s.requests[0].options.signal.aborted,true);
 finish(F.directory(input,F.sports(0,1)));await assert.rejects(pending,{name:'AbortError'});
 let finishAccount;const other=setup(()=>new Promise(resolve=>{finishAccount=resolve;}));
 const accountRead=other.client.read('publicSports',input);await settle();other.account='other-account';
 finishAccount(F.directory(input,F.sports(0,1)));await assert.rejects(accountRead,{name:'AbortError'});
});

test('TV refresh failure retains rows and retry repeats the failed first page',async t=>{
 const input={operation:'publicSportsDirectory'},seen=[];let fail=false;
 const s=setup(async url=>{seen.push(url.href);if(fail)throw Error('Provider unavailable');return F.directory(input,F.sports(0,1));});t.after(()=>s.retire());
 const view=s.create(input);await view.ready;await settle();const old=view.model;
 fail=true;await view.refresh();await settle();assert.equal(view.model,old);assert.match(s.root.textContent,/Sport 0/);assert.match(s.root.textContent,/Provider unavailable/);
 fail=false;await s.click('retry');await settle();assert.notEqual(view.model,old);assert.equal(seen[1],seen[2]);assert.match(s.root.textContent,/Sport 0/);
});

test('TV summary failure preserves the selected contest and available details',async t=>{
 let summaryFails=false;
 const s=setup(async url=>{if(url.pathname.endsWith('/summary')){if(summaryFails)throw Error('Summary unavailable');return F.summary(F.selection);}return F.contestPage(F.selection);});t.after(()=>s.retire());
 const view=s.create(F.selection);await view.ready;await settle();await s.click('details');await settle();
 assert.match(s.root.textContent,/The reported scoring play/);const retained=view.model.detail;
 summaryFails=true;await s.click('details');await settle();
 assert.equal(view.model.detail,retained);assert.match(s.root.textContent,/Summary unavailable/);assert.match(s.root.textContent,/Participant 1/);
 assert.match(s.root.textContent,/The reported scoring play/);
});

test('TV long lists bound rows and payload pages and restore the exact continuation checkpoint',async t=>{
 const input={operation:'publicSportsDirectory'},total=140;
 const answer=async url=>{const page=Number(url.searchParams.get('page')),start=(page-1)*20;
  return F.directory({...input,...(start?{cursor:'c'+start}:{})},F.sports(start,20),total,start+20<total?'c'+(start+20):null,page);};
 const s=setup(answer);t.after(()=>s.retire());const view=s.create(input);await view.ready;await settle();
 for(let page=1;page<7;page++){s.window.scrollTo(0,400+page*20*220);s.window.fire('scroll');s.tick(60);await settle();}
 assert(view.model.pages.size<=4);assert(s.root.querySelectorAll('[data-sports-row-index]').length<=11);
 const checkpoint=plain(view.checkpoint);assert(checkpoint.start>=100);assert.equal(checkpoint.cursor,'c'+checkpoint.start);
 const copy=setup(answer);t.after(()=>copy.retire());const restored=copy.create(input,checkpoint);await restored.ready;await settle();
 assert.equal(new URL(copy.requests[0].url).searchParams.get('page'),String(checkpoint.start/20+1));
 assert.equal(copy.window.scrollY,checkpoint.scroll);assert.match(copy.root.textContent,/Sport 12[0-9]/);
});

test('TV remote movement loads the next visible result and retains participant focus',async t=>{
 const input={operation:'publicSportsDirectory'},s=setup(async()=>F.directory(input,F.sports(0,20)));t.after(()=>s.retire());
 const view=s.create(input);await view.ready;await settle();
 const first=s.root.querySelectorAll('[data-sports-row-index]')[0];first.focus();let prevented=false;
 s.root.fire('keydown',{key:'ArrowDown',preventDefault(){prevented=true;},stopPropagation(){}});
 await settle();assert(prevented);assert.equal(s.document.activeElement.getAttribute('data-sports-row-index'),'1');
});

test('TV background and retirement cancel in-flight work without installing late rows',async t=>{
 const input={operation:'publicSportsDirectory'};let finish,late=false;
 const s=setup(()=>late?new Promise(resolve=>{finish=resolve;}):Promise.resolve(F.directory(input,F.sports(0,1))));t.after(()=>s.retire());
 const view=s.create(input);await view.ready;await settle();late=true;
 const refreshing=view.refresh();await settle();s.document.hidden=true;s.document.fire('visibilitychange');
 assert.equal(s.requests.at(-1).options.signal.aborted,true);finish(F.directory(input,F.sports(0,1)));await refreshing;await settle();
 assert(view.model.paused);s.retire();assert.equal(s.document.listeners.get('visibilitychange').size,0);assert.equal(s.window.listeners.get('scroll').size,0);
 assert.equal(s.timers.size,0);
});

test('TV Following opens the saved competition and only verified roster members expose Follow',async t=>{
 const input={operation:'publicSportsContest',competitionId:'espn:tennis:atp',date:F.DATE,eventId:'401',contestId:'402',participantIds:['pair-1','pair-2']};
 const person=F.person('pair-1','roster',{members:[{id:'player-1',name:'Verified player'},{name:'Unnamed identity'}]});
 const match=F.game('402','athleteMatch',[person,F.person('pair-2','roster',{members:[{id:'player-2',name:'Second verified player'}]})],{detailCapabilities:{summary:false,source:'scoreboard',stats:'notReported',plays:'unsupported',state:'notReported'}});
 const parent=F.event('401','tournament',{sourceUrl:'https://www.espn.com/tennis/game/_/gameId/401'});
 const s=setup(async()=>F.contestPage(input,match,parent));t.after(()=>s.retire());const view=s.create(input);await view.ready;await settle();
 await s.click('row:pair-1');await settle();
 const labels=s.root.querySelectorAll('[data-sports-focus]').map(node=>node.textContent);
 assert(labels.includes('Follow Verified player'));assert.equal(labels.includes('Follow Unnamed identity'),false);
 const followKey='follow:'+JSON.stringify([input.competitionId,'athlete','player-1']);
 await s.click(followKey);await settle();await s.click('following');await settle();
 const savedKey='saved:'+JSON.stringify([input.competitionId,'athlete','player-1']);await s.click(savedKey);
 assert.equal(s.selections.at(-1).selection.competitionId,input.competitionId);
 assert.equal(s.selections.at(-1).selection.operation,'publicSportsCompetition');assert.match(s.selections.at(-1).selection.date,/^\d{4}-\d\d-\d\d$/);
});


test('TV empty refresh continuation failure and background retain the complete previous model',async t=>{
 const input={operation:'publicSportsDirectory'};let refreshing=false,finish,failSecond=true;
 const s=setup(async url=>{
  if(!refreshing)return F.directory(input,F.sports(0,1));
  if(url.searchParams.get('page')==='1')return F.directory(input,[],1,'c20');
  if(failSecond)throw Error('Second provider page failed');
  return new Promise(resolve=>{finish=resolve;});
 });t.after(()=>s.retire());
 const view=s.create(input);await view.ready;await settle();const retained=view.model;refreshing=true;
 await view.refresh();await settle();
 assert.equal(view.model,retained);assert.match(s.root.textContent,/Sport 0/);assert.match(s.root.textContent,/Second provider page failed/);
 failSecond=false;const retry=s.click('retry');await settle();
 assert.equal(new URL(s.requests.at(-1).url).searchParams.get('page'),'2');
 s.document.hidden=true;s.document.fire('visibilitychange');
 assert.equal(view.model,retained,'pausing an empty candidate never promotes it');
 finish(F.directory({...input,cursor:'c20'},F.sports(0,1),1,null,2));await retry;await settle();
 assert.equal(view.model,retained);
});

test('TV local Back restores a far participant after the long canvas exists and preserves the zero anchor',async t=>{
 const input={operation:'publicSportsContest',competitionId:'espn:golf:pga',date:F.DATE,eventId:'401',contestId:'401'};
 const answer=async(_op,selection)=>{
  const start=selection.cursor?Number(selection.cursor.slice(1)):0;
  const selected=F.event('401','leaderboard',{participantCount:140,sourceUrl:'https://www.espn.com/golf/leaderboard?tournamentId=401'});
  const contest=F.game('401','leaderboard',Array.from({length:20},(_,n)=>F.person('athlete-'+(start+n))),{participantCount:140});
  return {...F.contestPage(selection,contest,selected),nextCursor:start+20<140?'c'+(start+20):null};
 };
 const s=setup();s.client.read=answer;s.window.clampScrolling=true;t.after(()=>s.retire());const view=s.create(input);await view.ready;await settle();
 for(let page=1;page<7;page++){s.window.scrollTo(0,400+page*20*220);s.window.fire('scroll');s.tick(60);await settle();}
 const origin=s.window.scrollY;await s.click('row:athlete-120');await settle();assert.equal(s.root.querySelector('.sports-discovery-window'),null);
 assert.equal(view.back(),true);await settle();
 assert.equal(s.window.scrollY,origin);assert.equal(s.document.activeElement.getAttribute('data-sports-row-index'),'120');
 await s.click('following');await settle();assert.equal(view.back(),true);await settle();assert.equal(view.back(),false);
 const checkpoint=plain(view.checkpoint),copy=setup();copy.client.read=answer;copy.window.clampScrolling=true;t.after(()=>copy.retire());
 const restored=copy.create(input,checkpoint);await restored.ready;await settle();
 assert.equal(restored.model.starts.get(0),null);
 copy.window.scrollTo(0,0);copy.window.fire('scroll');copy.tick(60);await settle();
 assert.match(copy.root.textContent,/Participant athlete-0/);
});

test('TV saved competition slugs admit the observed underscore without widening sport or path tokens',()=>{
 const s=setup(),verified={competitionId:'espn:soccer:eng.league_cup',participantKind:'team',participantId:'1'};
 s.client.followTarget(verified,'Verified cup team');assert.equal(s.reload().followsTarget(verified),true);
 for(const competitionId of ['espn:soc_cer:eng.1','espn:soccer:_cup','espn:soccer:eng..cup','espn:soccer:eng.cup.','espn:soccer:eng/cup','espn:soccer:eng.cup\u2028']){
  assert.throws(()=>s.client.followTarget({...verified,competitionId},'Invalid'),/verified sports participant/);
 }
});

'use strict';
const {test}=require('node:test'),assert=require('node:assert/strict');
const F=require('./helpers/sports-discovery-fixtures.cjs'),{api}=F;
const copy=value=>JSON.parse(JSON.stringify(value));
const flush=()=>new Promise(resolve=>setImmediate(resolve));
test('discovery requests bind exact ordered participants and exclude private transport fields',()=>{
 assert.deepEqual(api.request(F.selection),F.selection);
 const cup={operation:'publicSportsCompetition',competitionId:'espn:soccer:eng.league_cup',date:F.DATE};
 assert.deepEqual(api.request(cup),cup);
 assert.equal(api.preparedURL(cup,{provider:'ESPN',maxBytes:2097152,url:F.source(cup)}).pathname,
  '/apis/site/v2/sports/soccer/eng.league_cup/scoreboard');
 const directory={operation:'publicSportsDirectory',sport:'soccer'};
 assert.equal(api.page(directory,F.directory(directory,[F.competition(cup.competitionId)])).rows[0].id,cup.competitionId);
 assert.throws(()=>api.request({...directory,sport:'soc_cer'}),/sport identity/);
 for(const field of ['token','server','url','headers','accountId'])assert.throws(()=>api.request({...F.selection,[field]:'private'}),/account or transport/);
 assert.throws(()=>api.request({...F.selection,participantIds:['1','1']}),/participants/);
 const reversed=F.contestPage(F.selection);reversed.contest.participants.reverse();
 assert.throws(()=>api.page(F.selection,reversed),/summary capability|participants/);
 assert.throws(()=>api.request({...F.selection,date:'2026-02-30'}),/valid date/);
 const route={provider:'ESPN',maxBytes:2097152,url:F.source(F.selection)};
 assert.equal(api.preparedURL(F.selection,route).hostname,'site.api.espn.com');
 for(const url of [route.url+'&token=x',route.url.replace('https:','http:'),route.url.replace('site.api.espn.com','127.0.0.1')])assert.throws(()=>api.preparedURL(F.selection,{...route,url}));
});
test('tournament selections preserve roster participants, exact contest and parent identity',()=>{
 const input={operation:'publicSportsEventContests',competitionId:'espn:tennis:atp',date:F.DATE,eventId:'tour-1'};
 const roster=F.person('pair-a','roster',{members:[{id:'a',name:'First player'},{id:'b',name:'Second player'}]});
 const contest=F.game('match-7','athleteMatch',[roster,F.person('pair-b','roster',{members:[{name:'Third player'},{name:'Fourth player'}]})]);
 const event=F.event('tour-1','tournament',{sourceUrl:null,contestCount:12});
 const response={...F.base(input),event,coverage:F.coverage(input,event),contests:[contest],total:1,nextCursor:null};
 assert.equal(api.page(input,response).rows[0].participants[0].members.length,2);
 assert.deepEqual(api.selection(input,contest),{operation:'publicSportsContest',competitionId:input.competitionId,date:F.DATE,eventId:'tour-1',contestId:'match-7',participantIds:['pair-a','pair-b']});
 const wrong=copy(response);wrong.event.id='another-tournament';assert.throws(()=>api.page(input,wrong),/event changed/);
});
test('leaderboard participants are paged without inventing opponents or provider display ranks',()=>{
 const input={operation:'publicSportsContest',competitionId:'espn:golf:pga',date:F.DATE,eventId:'tournament-3',contestId:'round-4'};
 const rows=Array.from({length:20},(_,n)=>F.person('athlete-'+n,'athlete',{order:n+1,metrics:[{name:'score',label:'Total',value:n===0?'-8':'-2'}]}));
 const contest=F.game('round-4','leaderboard',rows,{participantCount:147});
 const response=F.contestPage(input,contest,F.event('tournament-3','tournament',{sourceUrl:null,participantCount:147}));response.nextCursor='leaderboard-next';
 const decoded=api.page(input,response);assert.equal(decoded.total,147);assert.equal(decoded.rows.length,20);assert.equal(decoded.value.identity.participantIds,null);
 assert.throws(()=>api.page({...input,participantIds:['athlete-0','athlete-1']},response),/identity changed|participants/);
});
test('summary capability and actual summary response are separate verified facts',()=>{
 assert.equal(api.page(F.selection,F.contestPage(F.selection)).value.contest.detailCapabilities.summary,true);
 assert.throws(()=>api.page({...F.selection,detail:true},F.contestPage({...F.selection,detail:true})),/summary is unavailable/);
 const unsupported=copy(F.contestPage(F.selection));unsupported.contest.kind='leaderboard';assert.throws(()=>api.page(F.selection,unsupported),/summary capability/);
 assert.equal(api.page({...F.selection,detail:true},F.summary(F.selection)).value.contest.stats[0].home,'120');
});
test('detailed state rejects substituted phases, plays, possession and baseball identities',()=>{
 const input={...F.selection,competitionId:'espn:baseball:mlb',detail:true},good=F.summary(input);
 assert.equal(api.page(input,good).value.contest.reportedState.baseball.onFirst,false);
 for(const mutate of [
  v=>v.contest.reportedState.phase='post',
  v=>v.contest.reportedState.latestPlay.text='A different play',
  v=>v.contest.latestPlay.teamId='2',
  v=>v.contest.reportedState.baseball.playId='other',
  v=>{v.contest.status.state='post';v.contest.reportedState.phase='post';},
  v=>v.contest.plays[0].teamId='another-team',
 ]){const invalid=copy(good);mutate(invalid);assert.throws(()=>api.page(input,invalid));}
});
test('coverage is a source-only listing for the selected parent event',()=>{
 const input=F.selection,response=F.contestPage(input),offer={id:'espn-listing:'+'a'.repeat(64),broadcaster:'Reported radio',medium:'radio',
 territory:'unverified',carriage:'providerListing',entitlement:'unknown',playback:'sourceOnly',reportedCountry:'US',sourceUrl:response.event.sourceUrl};
 response.coverage.offers=[offer];assert.equal(api.page(input,response).value.coverage.offers[0].medium,'radio');
 for(const mutate of [v=>v.coverage.event.eventId='402',v=>v.coverage.offers[0].sourceUrl+='?token=x',v=>v.coverage.offers[0].playback='direct',v=>v.coverage.offers[0].entitlement='free']){
  const invalid=copy(response);mutate(invalid);assert.throws(()=>api.page(input,invalid),/coverage|listing/);
 }
});
test('four resident pages recover an earlier range with its exact saved continuation',async()=>{
 const seen=[],input={operation:'publicSportsDirectory'},model=api.create(input,{read:async request=>{
  const start=request.cursor?Number(request.cursor.slice(1)):0;seen.push(start);return F.directory(request,F.sports(start),120,start+20<120?'p'+(start+20):null,1+start/20);
 }});
 for(let start=0;start<120;start+=20){model.desired=[start,start+20];await model.requestPage(start);}
 assert.equal(model.pages.size,4);assert.equal(model.at(0),undefined);assert.equal(model.count(),120);
 await model.requestPage(0);assert.equal(model.at(0).id,'espn:sport-0');assert.equal(model.pages.size,4);assert.deepEqual(seen,[0,20,40,60,80,100,0]);
 model.stop();
});
test('five empty pages require explicit continuation and retain the next unconsumed cursor',async()=>{
 const seen=[],input={operation:'publicSportsDirectory'},model=api.create(input,{read:async request=>{
  const n=request.cursor?Number(request.cursor.slice(1)):0;seen.push(n);return F.directory(request,n<5?[]:F.sports(0,1),1,n<5?'p'+(n+1):null,n+1);
 }});
 await model.requestPage(0);assert.deepEqual(seen,[0,1,2,3,4]);assert.match(model.errors.get(0),/five empty/);assert.equal(model.at(0),undefined);
 await model.retry();assert.deepEqual(seen,[0,1,2,3,4,5]);assert.equal(model.at(0).id,'espn:sport-0');model.stop();
});
test('retry resumes a failed successor after empty pages without repeating accepted traversal',async()=>{
 const seen=[],input={operation:'publicSportsDirectory'};let failed=false;
 const model=api.create(input,{read:async request=>{
  const n=request.cursor?Number(request.cursor.slice(1)):0;seen.push(n);if(n===2&&!failed){failed=true;throw Error('Provider unavailable');}
  return F.directory(request,n<2?[]:F.sports(0,1),1,n<2?'p'+(n+1):null,n+1);
 }});
 await model.requestPage(0);assert.match(model.errors.get(0),/unavailable/);await model.retry();
 assert.deepEqual(seen,[0,1,2,2]);assert(model.at(0));model.stop();
});
test('renewed predecessor cursors invalidate failed tokens and rehydrate resident successors',async()=>{
 const input={operation:'publicSportsDirectory'},seen=[];let renewal=false;
 const model=api.create(input,{read:async request=>{
  const token=request.cursor??'root';seen.push(token);
  if(token==='root')return F.directory(request,F.sports(0),60,renewal?'new-20':'old-20');
  if(token==='old-20')return F.directory(request,F.sports(20),60,'old-40',2);
  if(token==='old-40')throw Error('Expired continuation');
  if(token==='new-20')return F.directory(request,F.sports(20),60,'new-40',2);
  if(token==='new-40')return F.directory(request,F.sports(40),60,null,3);
  throw Error('Unexpected token');
 }});
 await model.requestPage(0);await model.requestPage(20);await model.requestPage(40);assert(model.errors.has(40));
 renewal=true;await model.requestPage(0);assert(!model.errors.has(40));assert.equal(model.starts.has(40),false);
 model.ensure(40,60);await [...model.pending.values()][0];model.ensure(40,60);await [...model.pending.values()][0];
 assert.equal(model.at(40).id,'espn:sport-40');assert.deepEqual(seen,['root','old-20','old-40','root','new-20','new-40']);model.stop();
});
test('visible competition names hydrate with at most two concurrent requests',async()=>{
 const input={operation:'publicSportsDirectory',sport:'football'},pending=new Map(),calls=[];
 const rows=Array.from({length:6},(_,n)=>F.competition('espn:football:league-'+n,'providerKey'));
 const model=api.create(input,{read:async request=>{
  if(request.operation==='publicSportsDirectory')return F.directory(request,rows);
  calls.push(request.competitionId);return new Promise(resolve=>pending.set(request.competitionId,()=>resolve({...F.base(request),competition:{...F.competition(request.competitionId),name:'Publisher '+request.competitionId}})));
 }});
 await model.requestPage(0);model.ensure(0,6);await flush();assert.equal(calls.length,2);
 pending.get(rows[0].id)();await flush();assert.equal(calls.length,3);assert.match(model.name(rows[0]),/^Publisher/);
 model.pause();for(const release of pending.values())release();await flush();assert.equal(calls.length,3);model.stop();
});
test('summary failure retains base results and a later explicit retry uses the exact selection',async()=>{
 let fail=true;const calls=[],model=api.create(F.selection,{read:async request=>{
  calls.push(request);if(request.detail){if(fail)throw Error('Summary temporarily unavailable');return F.summary(request);}return F.contestPage(request);
 }});
 await model.requestPage(0);const base=model.latest;await model.loadDetail();assert.strictEqual(model.latest,base);assert.equal(model.detail,null);assert.match(model.detailError,/unavailable/);
 fail=false;await model.loadDetail();assert.strictEqual(model.latest,base);assert.equal(model.detail.contest.plays[0].id,'9001');
 assert.deepEqual(calls[2],{...F.selection,detail:true});model.stop();
});
test('retired view cannot accept a late page or late detailed summary',async()=>{
 let release;const model=api.create(F.selection,{read:request=>request.detail?new Promise(resolve=>release=()=>resolve(F.summary(request))):Promise.resolve(F.contestPage(request))});
 await model.requestPage(0);const pending=model.loadDetail();await flush();model.pause();release();await pending;assert.equal(model.detail,null);assert.equal(model.paused,true);
 let late;const other=api.create({operation:'publicSportsDirectory'},{read:request=>new Promise(resolve=>late=()=>resolve(F.directory(request,F.sports(0,1))))});
 const page=other.requestPage(0);await flush();other.stop();late();await page;assert.equal(other.latest,null);assert.equal(other.pages.size,0);model.stop();
});
test('changed ordering or total requires refresh without replacing a verified range',async()=>{
 let changed=false;const input={operation:'publicSportsDirectory'},model=api.create(input,{read:request=>Promise.resolve(F.directory(request,changed?F.sports(1,2):F.sports(0,2)))});
 await model.requestPage(0);changed=true;await model.requestPage(0);assert.equal(model.at(0).id,'espn:sport-0');assert.match(model.errors.get(0),/results changed/);model.stop();
});
test('unsupported and empty responses remain distinct and segment depth stays bounded',()=>{
 const input={operation:'publicSportsCompetition',competitionId:'espn:mma:ufc',date:F.DATE};
 const unsupported={...F.base(input),availability:'unsupported',events:[],total:0,nextCursor:null,unsupportedRecords:1};
 assert.equal(api.page(input,unsupported).value.availability,'unsupported');
 assert.equal(api.page(input,{...unsupported,availability:'empty',unsupportedRecords:0}).value.availability,'empty');
 const p=F.person('a','athlete',{segments:[{value:'6',label:'Set 1',children:[{value:'7',tiebreak:'4',children:[]}]}]});
 assert.equal(api.participant(p).segments[0].children[0].tiebreak,'4');
 p.segments[0].children[0].children=[{value:'1',children:[{value:'2'}]}];assert.throws(()=>api.participant(p),/score segments/);
});

test('normalized summary text bounds and optional state latestPlay match the shared contract',()=>{
 const input={...F.selection,detail:true},value=F.summary(input);
 value.contest.stats=[{name:'n'.repeat(256),label:'l'.repeat(512),home:'h'.repeat(512),away:'a'.repeat(512)}];
 delete value.contest.reportedState.latestPlay;assert.equal(api.page(input,value).value.contest.stats[0].home.length,512);
 for(const [field,size]of [['name',257],['label',513],['home',513],['away',513]]){
  const invalid=copy(value);invalid.contest.stats[0][field]='x'.repeat(size);assert.throws(()=>api.page(input,invalid),/paired statistics/);
 }
 const invalid=copy(value);invalid.contest.latestPlay.text='Substituted current play';assert.throws(()=>api.page(input,invalid),/latest play/);
});
test('first-down location and drive ownership remain bound to actual normalized plays',()=>{
 const input={...F.selection,detail:true},value=F.summary(input);
 value.contest.football={possessionTeamId:'1',yardsToEndzone:60,downAndDistance:'2nd and 8',firstDown:{yardsToGain:8,yardsToEndzone:52}};
 value.contest.drives=[{id:'1001',teamId:'1',description:'Reported drive',result:'Touchdown',scoring:true,playIds:['9001']}];
 assert.equal(api.page(input,value).value.contest.drives.length,1);
 for(const mutate of [
  v=>v.contest.football.firstDown.yardsToGain=0,
  v=>v.contest.football.firstDown.yardsToGain=61,
  v=>v.contest.football.firstDown.yardsToEndzone=51,
  v=>v.contest.drives[0].id='drive-text',
  v=>v.contest.drives[0].description='x'.repeat(241),
  v=>v.contest.drives[0].result='x'.repeat(65),
  v=>v.contest.drives[0].playIds=['9002'],
  v=>v.contest.drives.push({...v.contest.drives[0],id:'1002'}),
 ]){const invalid=copy(value);mutate(invalid);assert.throws(()=>api.page(input,invalid));}
 const baseball={...input,competitionId:'espn:baseball:mlb'},wrongSport=F.summary(baseball);
 wrongSport.contest.drives=copy(value.contest.drives);assert.throws(()=>api.page(baseball,wrongSport),/football drive/);
});
test('participant count and home-away pairing cannot mislabel a contest preview',()=>{
 const input=F.selection,value=F.contestPage(input);
 for(const mutate of [
  v=>v.contest.participantCount=1,
  v=>v.contest.participantCount=3,
  v=>v.contest.participants[0].side='away',
  v=>v.contest.participants[1].kind='athlete',
 ]){const invalid=copy(value);mutate(invalid);assert.throws(()=>api.page(input,invalid));}
});

test('typed following preserves absent fields and explicitly clears the edited target',()=>{
 const target={competitionId:'espn:tennis:atp',participantKind:'roster',participantId:'pair-a'};
 const original={teams:['espn:nhl:4'],players:['legacy-player'],native_home:true};
 const followed=api.editFollow(original,target,true);
 assert.deepEqual(followed.followTargets,[target]);assert.deepEqual(followed.teams,original.teams);assert.deepEqual(followed.players,original.players);
 assert.equal(Object.hasOwn(original,'followTargets'),false);
 assert.deepEqual(api.editFollow(followed,target,false).followTargets,[]);
 const legacy={competitionId:'espn:hockey:nhl',participantKind:'team',participantId:'4'};
 assert.equal(Object.hasOwn(api.editFollow(original,legacy,false),'followTargets'),false);
});
test('editing a legacy team removes equivalent typed records so the old Following control stays authoritative',()=>{
 const target={competitionId:'espn:hockey:nhl',participantKind:'team',participantId:'4'};
 const other={competitionId:'espn:tennis:atp',participantKind:'athlete',participantId:'a'};
 const mixed={teams:['espn:nhl:4'],followTargets:[target,other]};
 assert(api.followed(mixed,target));assert.equal(api.followedTargets(mixed).length,2);
 const removed=api.editFollow(mixed,target,false);assert.deepEqual(removed.teams,[]);assert.deepEqual(removed.followTargets,[other]);assert(!api.followed(removed,target));
 const added=api.editFollow({teams:[],followTargets:[]},target,true);assert.deepEqual(added.teams,['espn:nhl:4']);assert.deepEqual(added.followTargets,[]);
});
test('typed follows enforce canonical identities, uniqueness and the combined device limit',()=>{
 const target={competitionId:'espn:tennis:atp',participantKind:'athlete',participantId:'a'};
 for(const invalid of [{...target,token:'private'},{...target,competitionId:'atp'},{...target,participantKind:'person'},{...target,participantId:'a/b'}])assert.throws(()=>api.followTarget(invalid));
 assert.throws(()=>api.validateFollowTargets([target,target]),/Repeated/);
 assert.throws(()=>api.validateFollowTargets(null));
 const full={teams:['espn:nhl:4'],followTargets:Array.from({length:255},(_,n)=>({...target,participantId:String(n)}))};
 assert.throws(()=>api.editFollow(full,{...target,participantId:'extra'},true),/256/);
 assert.equal(api.editFollow(full,full.followTargets[0],false).followTargets.length,254);
});
test('reported nonlegacy football visual uses only verified ball and line-to-gain values',()=>{
 const input={...F.selection,competitionId:'espn:football:college-football',detail:true},value=F.summary(input);
 value.contest.football={possessionTeamId:'1',yardsToEndzone:61,downAndDistance:'2nd & 9',firstDown:{yardsToGain:9,yardsToEndzone:52}};
 assert.deepEqual(api.visualState(input,value).field,{yardsToEndzone:61,downAndDistance:'2nd & 9',firstDown:52});
 const changed=copy(value);changed.contest.football.firstDown.yardsToEndzone=51;assert.throws(()=>api.visualState(input,changed));
 value.contest.status.state='post';value.contest.reportedState.phase='post';delete value.contest.reportedState.possessionTeamId;value.contest.football=null;
 assert.equal(api.visualState(input,value),null);
});
test('baseball visual keeps unknown occupancy separate from reported false and never fills missing counts',()=>{
 const input={...F.selection,competitionId:'espn:baseball:college-baseball',detail:true},value=F.summary(input),visual=api.visualState(input,value);
 assert.deepEqual(visual.baseball.bases,[false,null,null]);assert.equal(visual.baseball.outs,null);assert.equal(visual.baseball.balls,1);
 value.contest.reportedState.baseball.onSecond=true;
 assert.deepEqual(api.visualState(input,value).baseball.bases,[false,true,null]);
});

test('shared model runs without newer array and string builtins on the existing TV browser target',async()=>{
 const fs=require('node:fs'),path=require('node:path'),vm=require('node:vm');
 const context=vm.createContext({window:{},TextEncoder,URL,AbortController});
 vm.runInContext('Array.prototype.at=undefined;Array.prototype.flatMap=undefined;String.prototype.replaceAll=undefined;globalThis=undefined;',context);
 vm.runInContext(fs.readFileSync(path.join(__dirname,'../sports-discovery.js'),'utf8'),context);
 const compatible=context.window.BluefinSportsDiscovery,input={...F.selection,detail:true};
 assert.equal(compatible.preparedURL(F.selection,{provider:'ESPN',maxBytes:2097152,url:F.source(F.selection)}).href,F.source(F.selection));
 assert.equal(compatible.page(input,F.summary(input)).value.contest.latestPlay.id,'9001');
 const model=compatible.create({operation:'publicSportsDirectory'},{read:async request=>F.directory(request,F.sports(0,2))});
 await model.requestPage(0);assert.equal(model.items().length,2);assert.equal(model.items()[1].id,'espn:sport-1');model.stop();
});
test('numeric summaries and legacy follow identities reject trailing line terminators',()=>{
 const input={...F.selection,detail:true},value=F.summary(input);
 for(const suffix of ['\n','\r','\r\n','\u2028','\u2029']){
  const play=copy(value);play.contest.plays[0].id+=suffix;play.contest.latestPlay.id+=suffix;if(play.contest.reportedState.latestPlay)play.contest.reportedState.latestPlay.id+=suffix;
  assert.throws(()=>api.page(input,play),/normalized play/);
  const participant=copy(value);participant.contest.participants[0].id+=suffix;assert.throws(()=>api.page(input,participant));
  assert.equal(api.legacyFollowTarget('espn:nhl:4'+suffix),null);
 }
});

test('manual refresh preserves accepted rows through empty pages, a failed cursor and exact explicit retry',async()=>{
 const input={operation:'publicSportsDirectory'},calls=[];let refresh=false,fail=true;
 const model=api.create(input,{read:async request=>{
  calls.push(request.cursor||'root');
  if(!refresh)return F.directory(request,F.sports(0,2));
  if(!request.cursor)return F.directory(request,[],3,'next-1');
  if(request.cursor==='next-1')return F.directory(request,[],3,'next-2',2);
  if(fail)throw Error('Provider temporarily unavailable');
  return F.directory(request,F.sports(10,3),3,null,3);
 }});
 await model.requestPage(0);const previous=model.latest,first=model.at(0);refresh=true;
 await model.refresh();assert.strictEqual(model.latest,previous);assert.strictEqual(model.at(0),first);
 assert.match(model.refreshError,/temporarily/);assert.equal(model.refreshPending,true);
 await model.requestPage(0);assert.deepEqual(calls,['root','root','next-1','next-2']);
 fail=false;await model.retryRefresh();assert.deepEqual(calls,['root','root','next-1','next-2','next-2']);
 assert.equal(model.at(0).id,'espn:sport-10');assert.equal(model.total,3);assert.equal(model.refreshPending,false);model.stop();
});
test('five empty refresh pages retain the old window until explicit Continue finds a settled replacement',async()=>{
 const input={operation:'publicSportsDirectory'},calls=[];let refresh=false;
 const model=api.create(input,{read:async request=>{
  if(!refresh)return F.directory(request,F.sports(0,2));
  const n=request.cursor?Number(request.cursor.slice(1)):0;calls.push(n);
  return F.directory(request,n<5?[]:F.sports(10,1),1,n<5?'r'+(n+1):null,n+1);
 }});
 await model.requestPage(0);refresh=true;await model.refresh();
 assert.match(model.refreshError,/five empty/);assert.equal(model.at(0).id,'espn:sport-0');assert.equal(model.total,2);
 model.ensure(0,2);await flush();assert.deepEqual(calls,[0,1,2,3,4]);
 await model.retryRefresh();assert.deepEqual(calls,[0,1,2,3,4,5]);assert.equal(model.at(0).id,'espn:sport-10');model.stop();
});
test('paused and superseded refresh replies cannot replace accepted results or a retained summary',async()=>{
 let refresh=false,release;const model=api.create(F.selection,{read:request=>{
  if(request.detail)return Promise.resolve(F.summary(request));
  if(refresh)return new Promise(resolve=>release=()=>resolve(F.contestPage(request)));
  return Promise.resolve(F.contestPage(request));
 }});
 await model.requestPage(0);await model.loadDetail();const previous=model.latest,summary=model.detail;
 refresh=true;const pending=model.refresh();await flush();model.pause();release();await pending;
 assert.strictEqual(model.latest,previous);assert.strictEqual(model.detail,summary);assert(model.paused);assert(model.refreshPending);assert(!model.refreshing);
 refresh=false;await model.retryRefresh();assert.equal(model.refreshPending,false);assert.strictEqual(model.detail,summary);assert(model.detailStale);
 let late;refresh=true;const newer=model.refresh();await flush();late=release;model.stop();late();await newer;assert.equal(model.latest,null);
});
test('an accepted empty refresh is distinct from an unfinished empty continuation',async()=>{
 let refresh=false;const input={operation:'publicSportsDirectory'},model=api.create(input,{read:request=>Promise.resolve(F.directory(request,refresh?[]:F.sports(0,1),refresh?0:1,null))});
 await model.requestPage(0);refresh=true;await model.refresh();assert.equal(model.total,0);assert.equal(model.pages.size,0);assert.equal(model.refreshPending,false);model.stop();
});
test('manual refresh clears failed visible-name hydration so the provider can be retried',async()=>{
 const input={operation:'publicSportsDirectory',sport:'football'},row=F.competition('espn:football:league-a','providerKey');let fail=true,calls=0;
 const model=api.create(input,{read:async request=>{
  if(request.operation==='publicSportsDirectory')return F.directory(request,[row]);
  calls++;if(fail)throw Error('Name unavailable');
  return {...F.base(request),competition:{...F.competition(row.id),name:'Actual publisher name'}};
 }});
 await model.requestPage(0);model.ensure(0,1);await flush();assert(model.nameErrors.has(row.id));assert.equal(calls,1);
 fail=false;await model.refresh();model.ensure(0,1);await flush();assert.equal(calls,2);assert.equal(model.name(row),'Actual publisher name');model.stop();
});

test('combined Follow capacity counts opaque retained teams and canonicalizes legacy duplicates',()=>{
 const target={competitionId:'espn:tennis:atp',participantKind:'athlete',participantId:'athlete-1'};
 const preferences={teams:Array.from({length:256},(_,index)=>'retained-team-'+index),followTargets:[]};
 assert.equal(api.followCount(preferences),256);assert.throws(()=>api.editFollow(preferences,target,true),/at most 256/);
 const legacy={competitionId:'espn:hockey:nhl',participantKind:'team',participantId:'4'};
 const repeated={teams:['espn:nhl:4'],followTargets:[legacy,target]};
 assert.equal(api.followCount(repeated),2);const edited=api.editFollow(repeated,legacy,false);
 assert.deepEqual(edited.teams,[]);assert.deepEqual(edited.followTargets,[target]);assert.equal(api.followCount(edited),1);
});

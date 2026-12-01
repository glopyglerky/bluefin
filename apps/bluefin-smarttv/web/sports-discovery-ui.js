/* Common-TV views over the shared, bounded sports discovery model. */
(function(global){
'use strict';
function create(options){
 const root=options.root,client=options.client,api=global.BluefinSportsDiscovery;
 if(!api)throw Error('The sports discovery model is missing from this package.');
 const input=api.request(options.input),doc=root.ownerDocument||document,ROW=220,MAX_SCROLL=ROW*100000+100000;
 let stopped=false,hidden=!!doc.hidden,scheduled=false,pollTimer=null,scrollTimer=null;
 let model,pending=null,selected=null,selectedIndex=null,following=false,followPage=0,wantsDetails=false,detailScroll=0,followingScroll=0;
 let checkpoint=options.checkpoint||null,restoringScroll=null;
 let requestedFocus=null,lastScroll=0,localError='',openDrives=new Set(),motionValues=new Map();
 const live=()=>!stopped&&options.current();
 const active=()=>live()&&!hidden&&!doc.hidden;
 const reduced=()=>!!global.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
 const node=(tag,text,cls)=>{const e=doc.createElement(tag);if(text!==undefined)e.textContent=text;if(cls)e.className=cls;return e;};
 const keyOf=t=>JSON.stringify([t.competitionId,t.participantKind,t.participantId]);
 function notify(error){if(!live()||error?.name==='AbortError')return;localError=String(error?.message||error);if(options.notice)options.notice(localError);schedule();}
 function run(fn){try{return Promise.resolve(fn()).catch(notify);}catch(error){notify(error);return Promise.resolve();}}
 function button(label,key,fn,disabled=false){
  const e=node('button',label);e.type='button';e.setAttribute('data-sports-focus',key);e.disabled=disabled;e.onclick=()=>run(fn);return e;
 }
 function schedule(){if(!live()||scheduled)return;scheduled=true;Promise.resolve().then(()=>{scheduled=false;if(live())render();});}
 function makeModel(){
  let next;
  next=api.create(input,{
   read:(selection,signal)=>client.read('publicSports',selection,signal),
   current:()=>live()&&(model===next||pending===next),
   changed:()=>{
    if(pending===next&&active()&&!next.paused&&next.latest&&!next.pending.size&&!next.errors.size&&
      (next.items().length>0||next.latest.nextCursor==null)){
     const previous=model,details=previous?.detail;
     model=next;pending=null;
     if(details){model.detail=details;model.detailStale=true;}
     previous?.stop();
     if(wantsDetails&&active())void model.loadDetail();
    }
    schedule();
   }
  });
  return next;
 }
 model=makeModel();
 if(checkpoint&&Number.isInteger(checkpoint.start)&&checkpoint.start>=0&&Number.isInteger(checkpoint.total)&&
   checkpoint.total>=checkpoint.start&&checkpoint.total<=100000&&Number.isFinite(checkpoint.scroll)&&checkpoint.scroll>=0&&checkpoint.scroll<=MAX_SCROLL&&
   (checkpoint.start===0&&checkpoint.cursor==null||typeof checkpoint.cursor==='string'&&/^[A-Za-z0-9_-]{1,1024}$/.test(checkpoint.cursor))){
  model.starts=new Map([[0,null],[checkpoint.start,checkpoint.cursor]]);model.total=checkpoint.total;model.known=true;
  model.desired=[checkpoint.start,checkpoint.start+20];restoringScroll=checkpoint.scroll;
  wantsDetails=checkpoint.wantsDetails===true;following=checkpoint.following===true;
  followPage=Number.isInteger(checkpoint.followPage)?Math.max(0,Math.min(12,checkpoint.followPage)):0;
  selectedIndex=Number.isInteger(checkpoint.selectedIndex)&&checkpoint.selectedIndex>=0&&checkpoint.selectedIndex<checkpoint.total?checkpoint.selectedIndex:null;
  detailScroll=Number.isFinite(checkpoint.detailScroll)&&checkpoint.detailScroll>=0&&checkpoint.detailScroll<=MAX_SCROLL?checkpoint.detailScroll:0;
  followingScroll=Number.isFinite(checkpoint.followingScroll)&&checkpoint.followingScroll>=0&&checkpoint.followingScroll<=MAX_SCROLL?checkpoint.followingScroll:0;
 }else checkpoint=null;
 function back(){
  if(!live())return false;
  if(selected){selected=null;requestedFocus=selectedIndex;restoringScroll=detailScroll;schedule();return true;}
  if(following){following=false;restoringScroll=followingScroll;schedule();return true;}
  return false;
 }
 function refresh(){
  if(!active())return;
  localError='';pending?.stop();pending=makeModel();schedule();
  return pending.requestPage(0);
 }
 function loadDetails(){wantsDetails=true;return model.loadDetail();}
 function startAt(index){
  const points=[...model.starts.keys()].filter(at=>at<=index).sort((a,b)=>b-a);
  return points[0]??0;
 }
 function armPoll(){
  clearTimeout(pollTimer);
  if(!active()||!input.date)return;
  pollTimer=setTimeout(async()=>{
   if(!active())return;
   if(!pending&&!model.pending.size){
    await model.requestPage(startAt(model.desired[0]||0));
    if(wantsDetails&&active())await model.loadDetail();
   }
   armPoll();
  },30000);
 }
 function status(value,target){
  if(!value)return;
  target.appendChild(node('p',api.statusText(value),'sports-status'));
 }
 function textAnimation(element,key,value){
  const before=motionValues.get(key);motionValues.delete(key);motionValues.set(key,value);
  while(motionValues.size>256)motionValues.delete(motionValues.keys().next().value);
  if(before!==undefined&&before!==value&&!reduced()&&typeof element.animate==='function'){
   element.animate([{opacity:.45},{opacity:1}],{duration:220});
  }
 }
 function fieldState(contest,target){
  if(!contest||contest.status.state!=='in')return;
  const reported=contest.reportedState||{},base=contest.state||{},football=contest.football;
  const panel=node('section',undefined,'sports-live-state'),people=contest.participants||[];
  const possession=reported.possessionTeamId??base.possessionParticipantId;
  const owner=people.find(p=>p.id===possession);
  if(owner)panel.appendChild(node('p',owner.name+' in possession'));
  const down=football?.downAndDistance??base.downAndDistance;
  if(down)panel.appendChild(node('p',down));
  const yards=football?.yardsToEndzone??base.yardsToEndzone;
  if(yards!=null){
   const label=node('p',yards+' yards to the end zone');
   const field=node('div',undefined,'sports-field'),marker=node('span',undefined,'sports-field-marker');
   field.setAttribute('role','img');field.setAttribute('aria-label',yards+' yards to the end zone');
   marker.style.left=(100-yards)+'%';field.appendChild(marker);
   if(football?.firstDown){
    const first=node('span',undefined,'sports-first-down');first.style.left=(100-football.firstDown.yardsToEndzone)+'%';
    first.setAttribute('aria-hidden','true');field.appendChild(first);
   }
   panel.appendChild(label);panel.appendChild(field);textAnimation(field,'field',String(yards));
  }
  const baseball=reported.baseball||{};
  for(const [key,label]of [['balls','Balls'],['strikes','Strikes'],['outs','Outs']]){
   const value=baseball[key]??base[key];if(value!=null)panel.appendChild(node('span',label+': '+value+' ','sports-count'));
  }
  const occupancy=[['onFirst','First base'],['onSecond','Second base'],['onThird','Third base']];
  if(occupancy.some(([key])=>(baseball[key]??base[key])!=null)){
   const bases=node('div',undefined,'sports-bases');
   for(const [key,label]of occupancy){
    const value=baseball[key]??base[key],square=node('span',undefined,'sports-base '+(value===true?'occupied':value===false?'empty':'unknown'));
    square.setAttribute('role','img');square.setAttribute('aria-label',label+': '+(value===true?'occupied':value===false?'empty':'not reported'));
    square.textContent=value==null?'?':'';bases.appendChild(square);textAnimation(square,key,String(value));
   }
   panel.appendChild(bases);
  }
  if(panel.children.length)target.appendChild(panel);
 }
 function followButton(person,target){
  if(!input.competitionId||!['team','athlete','roster'].includes(person.kind))return;
  const value={competitionId:input.competitionId,participantKind:person.kind,participantId:person.id};
  const follows=client.followsTarget(value);
  const control=button((follows?'Unfollow ':'Follow ')+person.name,'follow:'+keyOf(value),()=>{
   client.followTarget(value,person.name);localError='';schedule();
  });
  control.setAttribute('aria-pressed',String(follows));target.appendChild(control);
 }
 function participant(person,target){
  api.participant(person);target.appendChild(node('h3',person.name));
  if(person.score!=null){const score=node('p','Score: '+person.score,'sports-score');target.appendChild(score);textAnimation(score,'score:'+person.id,person.score);}
  if(person.winner===true)target.appendChild(node('p','Reported winner'));
  followButton(person,target);
  if(person.members.length){
   target.appendChild(node('h4','Roster'));
   for(const member of person.members){
    const row=node('div',undefined,'sports-roster-member');row.appendChild(node('p',member.name));
    if(member.id)followButton({id:member.id,kind:'athlete',name:member.name},row);
    target.appendChild(row);
   }
  }
  if(person.metrics.length){
   const list=node('dl',undefined,'sports-metrics');
   for(const metric of person.metrics){list.appendChild(node('dt',metric.label));list.appendChild(node('dd',metric.value));}
   target.appendChild(list);
  }
  function segments(values,parent){
   for(const value of values){
    const entry=node('li',(value.label||(value.period!=null?'Period '+value.period:'Reported score'))+': '+value.value+
      (value.tiebreak!=null?' · Tie-break '+value.tiebreak:'')+(value.winner===true?' · Reported winner':''));
    if(value.children.length){const nested=node('ul');segments(value.children,nested);entry.appendChild(nested);}parent.appendChild(entry);
   }
  }
  if(person.segments.length){const list=node('ul');segments(person.segments,list);target.appendChild(list);}
  if(!person.metrics.length&&!person.segments.length)target.appendChild(node('p','Further participant statistics have not been reported.','muted'));
 }
 function summary(target){
  const base=model.latest?.contest;if(!base)return;
  const panel=node('section',undefined,'sports-card');
  if(base.detailCapabilities.summary){
   panel.appendChild(button(model.detailLoading?'Loading details':model.detailError?'Retry details':model.detail?'Refresh details':'Load statistics and play-by-play',
    'details',loadDetails,model.detailLoading||!!pending));
  }else if(base.detailCapabilities.plays==='unsupported'){
   panel.appendChild(node('p','Play-by-play is not available for this format. Reported participant results and score breakdowns remain available.','muted'));
  }
  if(model.detailError)panel.appendChild(node('p',model.detailError+' The last available details are retained.','error'));
  const response=model.detail;
  if(response){
   const game=response.contest;
   openDrives=new Set([...openDrives].filter(id=>game.drives.some(d=>d.id===id)));
   panel.appendChild(node('h3','Game details'));
   panel.appendChild(node('p',(model.detailStale||model.detailError?'Last available summary · ':'Summary · ')+new Date(response.fetchedAt).toLocaleString(),'muted'));
   fieldState(game,panel);
   for(const [heading,rows]of [['Reported state',game.reportedState?.metrics||[]],['Statistics',game.stats]]){
    if(!rows.length)continue;
    panel.appendChild(node('h4',heading));const table=node('table',undefined,'sports-statistics');
    const headers=node('tr');for(const title of ['Statistic',game.participants[0].name,game.participants[1].name])headers.appendChild(node('th',title));table.appendChild(headers);
    for(const stat of rows){const row=node('tr');row.appendChild(node('th',stat.label));row.appendChild(node('td',stat.home??'Not reported'));row.appendChild(node('td',stat.away??'Not reported'));table.appendChild(row);}
    panel.appendChild(table);
   }
   if(game.latestPlay)panel.appendChild(node('p','Latest play: '+game.latestPlay.text,'sports-latest-play'));
   if(game.drives.length){
    panel.appendChild(node('h4','Drives'));
    for(const drive of [...game.drives].reverse()){
     const item=node('details'),title=node('summary');
     const team=game.participants.find(p=>p.id===drive.teamId);
     title.textContent=[team?.name,drive.result||'Reported drive',drive.scoring===true?'Scoring drive':null].filter(Boolean).join(' · ');
     title.setAttribute('data-sports-focus','drive:'+drive.id);item.open=openDrives.has(drive.id);
     item.ontoggle=()=>{if(item.open)openDrives.add(drive.id);else openDrives.delete(drive.id);};
     item.appendChild(title);if(drive.description)item.appendChild(node('p',drive.description));
     item.appendChild(node('p',drive.playIds.length+' reported plays'));
     item.appendChild(button('View drive plays','drive-plays:'+drive.id,()=>{model.driveId=drive.id;model.playStart=0;schedule();}));
     panel.appendChild(item);
    }
   }
   if(game.plays.length){
    panel.appendChild(node('h4','Play-by-play'));
    const drive=model.driveId?game.drives.find(d=>d.id===model.driveId):null;
    const ids=drive?new Set(drive.playIds):null,all=[...game.plays].reverse().filter(p=>!ids||ids.has(p.id));
    const start=Math.max(0,Math.min(model.playStart||0,Math.max(0,Math.floor((all.length-1)/40)*40))),plays=all.slice(start,start+40);
    if(drive)panel.appendChild(button('Show all plays','all-plays',()=>{model.driveId=null;model.playStart=0;schedule();}));
    panel.appendChild(node('p','Plays '+(all.length?start+1:0)+'–'+Math.min(start+40,all.length)+' of '+all.length,'muted'));
    for(const play of plays){
     const item=node('article',undefined,'sports-play');
     item.appendChild(node('p',[play.period!=null?'Period '+play.period:null,play.clock,play.scoring?'Scoring play':null].filter(Boolean).join(' · '),'muted'));
     item.appendChild(node('p',play.text));
     if(play.homeScore!=null||play.awayScore!=null)item.appendChild(node('p',game.participants[0].name+' '+(play.homeScore??'not reported')+' · '+game.participants[1].name+' '+(play.awayScore??'not reported')));
     panel.appendChild(item);
    }
    const navigation=node('div',undefined,'actions');
    navigation.appendChild(button('Newer plays','newer-plays',()=>{model.playStart=Math.max(0,start-40);schedule();},start===0));
    navigation.appendChild(button('Older plays','older-plays',()=>{model.playStart=start+40;schedule();},start+40>=all.length));
    panel.appendChild(navigation);
   }else panel.appendChild(node('p','Play-by-play has not been reported in this summary.','muted'));
  }
  target.appendChild(panel);
 }
 function coverage(target){
  const value=model.latest;if(!value?.coverage)return;
  const report=api.coverage(value.coverage,input,value.event),panel=node('section',undefined,'sports-card');
  panel.appendChild(node('h3','Reported event coverage'));
  if(options.guide)panel.appendChild(button('Sports on your live TV','connected-guide',options.guide));
  panel.appendChild(node('p','These broadcaster listings apply to the parent event. They do not verify each session, your region, subscription access, or a playable radio stream.','muted'));
  for(const offer of report.offers){
   const row=node('article');row.appendChild(node('h4',offer.broadcaster+' · '+offer.medium));
   row.appendChild(node('p',[offer.reportedCountry?'Reported country: '+offer.reportedCountry:null,offer.market,offer.language].filter(Boolean).join(' · ')));
   const url=api.eventLink(offer.sourceUrl,input.competitionId,input.eventId);
   if(url)row.appendChild(button('View publisher listing','coverage:'+offer.id,()=>options.handoff(url)));
   panel.appendChild(row);
  }
  if(!report.offers.length)panel.appendChild(node('p','No broadcaster listing was reported for this event.'));
  target.appendChild(panel);
 }
 function followingView(target){
  const follows=client.followingTargets(),start=Math.min(followPage*20,Math.max(0,Math.floor((follows.length-1)/20)*20));
  target.appendChild(node('h3','Followed participants'));
  target.appendChild(node('p','Following is saved on this TV. Select a participant to open its competition.','muted'));
  for(const value of follows.slice(start,start+20)){
   const row=node('section',undefined,'sports-card'),label=client.followName(value);
   row.appendChild(button(label,'saved:'+keyOf(value),()=>options.select({operation:'publicSportsCompetition',competitionId:value.competitionId,date:new Date().toISOString().slice(0,10)},label)));
   row.appendChild(node('p',value.competitionId+' · '+value.participantKind,'muted'));
   row.appendChild(button('Unfollow '+label,'remove:'+keyOf(value),()=>{client.followTarget(value,label);schedule();}));
   target.appendChild(row);
  }
  if(!follows.length)target.appendChild(node('p','Follow teams, athletes or rosters from their contest results.'));
  const nav=node('div',undefined,'actions');
  nav.appendChild(button('Previous follows','previous-follows',()=>{followPage=Math.max(0,followPage-1);schedule();},start===0));
  nav.appendChild(button('Next follows','next-follows',()=>{followPage++;schedule();},start+20>=follows.length));target.appendChild(nav);
 }
 function rowView(row,index){
  const next=api.selection(input,row),entry=button('','row:'+row.id,()=>{
   if(next)return options.select(next,model.name(row)||row.name||'Sports');
   detailScroll=global.scrollY||0;selectedIndex=index;selected=row;restoringScroll=Math.max(0,root.getBoundingClientRect().top+(global.scrollY||0));schedule();
  });
  entry.className='sports-discovery-row';entry.setAttribute('data-sports-row-index',String(index));
  entry.appendChild(node('strong',model.name(row)||row.name||'Reported contest'));
  if(row.nameStatus&&model.nameStatus(row)==='providerKey')entry.appendChild(node('small','Provider key · publisher name unavailable'));
  if(row.kind)entry.appendChild(node('small',({teamMatch:'Team match',athleteMatch:'Athlete match',leaderboard:'Leaderboard',tournament:'Tournament or event sessions',team:'Team',athlete:'Athlete',roster:'Roster',unsupported:'Unsupported format'})[row.kind]||row.kind));
  if(row.status)entry.appendChild(node('small',api.statusText(row.status)));
  if(row.score!=null){const score=node('strong',row.score,'sports-score');entry.appendChild(score);textAnimation(score,'row-score:'+row.id,row.score);}
  if(row.participants?.length)entry.appendChild(node('small',row.participants.map(p=>p.name+(p.score!=null?' '+p.score:'')).join(' · ')));
  if(row.contestCount!=null)entry.appendChild(node('small',row.contestCount+' reported contests'));
  return entry;
 }
 function rows(target){
  const canvas=node('div',undefined,'sports-discovery-window');
  canvas.setAttribute('aria-label','Reported sports results');canvas.style.height=(model.count()*ROW)+'px';target.appendChild(canvas);
  const top=canvas.getBoundingClientRect().top+(global.scrollY||0),height=global.innerHeight||720;
  const intendedScroll=restoringScroll??(global.scrollY||0);
  const first=Math.max(0,Math.min(Math.max(0,model.count()-1),Math.floor((intendedScroll-top)/ROW)-3)),last=Math.min(model.count(),first+Math.ceil(height/ROW)+7);
  for(let index=first;index<last;index++){
   const row=model.at(index),cell=node('div',undefined,'sports-discovery-cell');cell.style.top=(index*ROW)+'px';cell.style.height=(ROW-12)+'px';
   if(row)cell.appendChild(rowView(row,index));
   else{cell.appendChild(node('p','Loading result '+(index+1)+'…','muted'));cell.setAttribute('aria-busy','true');}
   canvas.appendChild(cell);
  }
  if(!pending)model.ensure(first,last);
  if(model.known&&!model.total&&!model.errors.size)target.appendChild(node('p','No results were reported for this selection. Try another date or competition.'));
  const nav=node('div',undefined,'actions');
  const navigate=offset=>{const next=Math.max(0,Math.min(model.count()-1,first+offset));requestedFocus=next;model.ensure(next,next+1);global.scrollTo?.(0,Math.max(0,top+next*ROW-80));schedule();};
  nav.appendChild(button('Previous results','previous-results',()=>navigate(-20),first===0));
  nav.appendChild(button('Next results','next-results',()=>navigate(20),!model.known||last>=model.total));target.appendChild(nav);
 }
 function render(){
  if(!live())return;
  const focused=doc.activeElement&&root.contains(doc.activeElement)?doc.activeElement.getAttribute('data-sports-focus'):null;
  const y=restoringScroll??(global.scrollY||0);root.textContent='';
  const controls=node('div',undefined,'actions');
  controls.appendChild(button('Refresh from first page','refresh',refresh,!!pending?.pending.size));
  controls.appendChild(button(following?'Back to results':'Following ('+client.followingTargets().length+')','following',()=>{
   if(following){back();return;}
   followingScroll=selected?detailScroll:(global.scrollY||0);following=true;selected=null;schedule();
  }));
  if(selected)controls.appendChild(button('Back to participants','back-participants',back));
  if(options.guide)controls.appendChild(button('Sports on your live TV','guide',options.guide));
  root.appendChild(controls);
  if(input.operation==='publicSportsCompetition'){
   const date=node('input');date.type='date';date.value=input.date;date.setAttribute('aria-label','Sports date in UTC');date.setAttribute('data-sports-focus','date');
   date.onchange=()=>run(()=>options.select({...input,date:api.day(date.value)},model.latest?.competition?.name||'Sports'));root.appendChild(date);
   root.appendChild(button('Today','today',()=>options.select({...input,date:new Date().toISOString().slice(0,10)},model.latest?.competition?.name||'Sports')));
  }
  if(localError)root.appendChild(node('p',localError,'error'));
  const problem=pending?.errors.size?pending:model;
  if(problem.errors.size){
   root.appendChild(node('p',[...problem.errors.values()][0]+' Last available results are retained.','error'));
   root.appendChild(button('Retry sports feed','retry',()=>problem.retry(),!!problem.pending.size));
  }
  if(model.pending.size||pending?.pending.size){const loading=node('p','Loading sports…','muted');loading.setAttribute('role','status');root.appendChild(loading);}
  const value=model.latest;
  if(value){
   if(value.competition)root.appendChild(node('h2',value.competition.name));
   if(value.event){root.appendChild(node('h3',value.event.name));status(value.event.status,root);}
   if(value.contest){
    root.appendChild(node('h3',value.contest.grouping?.name||value.contest.name||'Contest'));status(value.contest.status,root);
    if(value.contest.round)root.appendChild(node('p',value.contest.round));
    if(value.contest.kind==='leaderboard')root.appendChild(node('p','Provider order is preserved. Rank or position is shown only when reported.','muted'));
    fieldState(value.contest,root);
   }
   if(value.availability==='unsupported')root.appendChild(node('p','The provider returned records in an unsupported format. This does not mean there are no events.','muted'));
   if(value.availability==='partial'||value.unsupportedRecords>0)root.appendChild(node('p','Some provider records lack usable identities. Showing the verified records.','muted'));
   root.appendChild(node('p',(model.stale?'Last available ESPN response · ':'ESPN · ')+new Date(value.fetchedAt).toLocaleString(),'muted'));
  }
  if(following)followingView(root);
  else if(selected){
   const current=model.items().find(p=>p.id===selected.id);if(current)selected=current;
   const panel=node('section',undefined,'sports-card');
   if(!current)panel.appendChild(node('p','Last available participant details. Return to the results to refresh this position.','muted'));
   participant(selected,panel);root.appendChild(panel);
  }else{
   rows(root);summary(root);coverage(root);
  }
  if(restoringScroll!=null&&model.latest){global.scrollTo?.(0,restoringScroll);restoringScroll=null;}
  if(input.operation==='publicSportsDirectory')root.appendChild(node('p','The provider directory includes historical competitions. A listing does not guarantee a current schedule or live data.','muted'));
  const controlsNow=[...root.querySelectorAll('[data-sports-focus]')];
  const next=requestedFocus!=null?controlsNow.find(e=>e.getAttribute('data-sports-row-index')===String(requestedFocus)):controlsNow.find(e=>e.getAttribute('data-sports-focus')===focused);
  if(next){next.focus({preventScroll:true});if(requestedFocus!=null)requestedFocus=null;}
  if(focused&&global.scrollY!==y)global.scrollTo?.(0,y);
  lastScroll=global.scrollY||0;
 }
 function onScroll(){
  if(!active()||following||selected||scrollTimer)return;
  scrollTimer=setTimeout(()=>{scrollTimer=null;schedule();},60);
 }
 function onKey(event){
  if(!active()||!['ArrowDown','ArrowUp'].includes(event.key))return;
  const row=doc.activeElement?.getAttribute('data-sports-row-index');if(row==null)return;
  const next=Number(row)+(event.key==='ArrowDown'?1:-1);if(next<0||next>=model.count())return;
  event.preventDefault();event.stopPropagation();requestedFocus=next;
  const canvas=root.querySelector('.sports-discovery-window'),top=(canvas?.getBoundingClientRect().top||0)+(global.scrollY||0);
  model.ensure(next,next+1);global.scrollTo?.(0,Math.max(0,top+next*ROW-100));schedule();
 }
 function onVisibility(){
  hidden=!!doc.hidden;
  if(hidden){clearTimeout(pollTimer);model.pause();pending?.pause();}
  else if(live()){model.resume();pending?.resume();run(()=>pending?pending.retry():model.requestPage(startAt(model.desired[0]||0)));armPoll();}
 }
 global.addEventListener('scroll',onScroll,{passive:true});global.addEventListener('resize',schedule);
 root.addEventListener('keydown',onKey);doc.addEventListener('visibilitychange',onVisibility);
 const ready=model.requestPage(checkpoint?.start||0).then(async()=>{
  if(checkpoint?.selectedId)selected=model.items().find(p=>p.id===checkpoint.selectedId)||null;
  if(wantsDetails&&active())await model.loadDetail();
  schedule();armPoll();
 });
 return {ready,refresh,back,get model(){return model;},get checkpoint(){
  const start=startAt(model.desired[0]||0);
  return {start,cursor:model.starts.get(start)??null,total:model.total,scroll:global.scrollY||lastScroll,
   selectedId:selected?.id||null,selectedIndex,detailScroll,following,followingScroll,followPage,wantsDetails};
 },destroy(){
  if(stopped)return;stopped=true;clearTimeout(pollTimer);clearTimeout(scrollTimer);model.stop();pending?.stop();
  global.removeEventListener('scroll',onScroll);global.removeEventListener('resize',schedule);
  root.removeEventListener('keydown',onKey);doc.removeEventListener('visibilitychange',onVisibility);
 }};
}
global.BluefinTVSportsDiscovery={create};
})(typeof window==='undefined'?globalThis:window);

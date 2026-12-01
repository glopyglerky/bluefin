// Provider parsing stays in Rust. This module owns selected identities and a bounded UI window.
(() => {
'use strict';
const PAGE=20,MAX_PAGES=4,MAX_ROWS=100000,MAX_MARKERS=5001;
const OPS=new Set(['publicSportsDirectory','publicSportsCompetitionInfo','publicSportsCompetition','publicSportsEventContests','publicSportsContest']);
const kinds=new Set(['teamMatch','athleteMatch','leaderboard','tournament','unsupported']);
const participantKinds=new Set(['team','athlete','roster']);
const abort=()=>Object.assign(Error('This sports view is no longer active.'),{name:'AbortError'});
const fail=message=>{throw Error(message);};
const text=(value,max=256)=>typeof value==='string'&&value.length>0&&new TextEncoder().encode(value).length<=max&&!/[\u0000-\u001f\u007f-\u009f]/.test(value);
const id=value=>text(value,64)&&!/[^A-Za-z0-9_-]/.test(value);
const slug=(value,dotted=false)=>text(value,64)&&new RegExp(dotted?'^[a-z0-9][a-z0-9._-]*$':'^[a-z0-9][a-z0-9-]*$').test(value)&&!value.includes('..')&&!value.endsWith('.');
const whole=(value,max=MAX_ROWS)=>Number.isSafeInteger(value)&&value>=0&&value<=max;
const stamp=value=>text(value,64)&&/^\d{4}-\d\d-\d\dT/.test(value)&&Number.isFinite(Date.parse(value));
function competitionKey(value){
 if(typeof value!=='string')fail('Choose a provider competition.');
 const parts=value.split(':');if(parts.length!==3||parts[0]!=='espn'||!slug(parts[1])||!slug(parts[2],true))fail('Invalid competition identity.');
 return {id:value,sport:parts[1],slug:parts[2]};
}
function day(value){
 if(typeof value!=='string'||!/^\d{4}-\d\d-\d\d$/.test(value)||!Number.isFinite(Date.parse(value+'T12:00:00Z'))||new Date(value+'T12:00:00Z').toISOString().slice(0,10)!==value)fail('Choose a valid date.');
 return value;
}
function request(value){
 if(!value||!OPS.has(value.operation))fail('Unsupported sports selection.');
 const fields={publicSportsDirectory:['sport','cursor'],publicSportsCompetitionInfo:['competitionId'],
  publicSportsCompetition:['competitionId','date','cursor'],publicSportsEventContests:['competitionId','date','eventId','cursor'],
  publicSportsContest:['competitionId','date','eventId','contestId','participantIds','cursor','detail']}[value.operation];
 if(Object.keys(value).some(key=>key!=='operation'&&!fields.includes(key)))fail('A public sports selection cannot contain account or transport fields.');
 const output={operation:value.operation};
 if(value.sport!==undefined){if(!slug(value.sport))fail('Invalid sport identity.');output.sport=value.sport;}
 if(value.operation!=='publicSportsDirectory')output.competitionId=competitionKey(value.competitionId).id;
 if(!['publicSportsDirectory','publicSportsCompetitionInfo'].includes(value.operation))output.date=day(value.date);
 for(const key of ['eventId','contestId'])if(fields.includes(key)){if(!id(value[key]))fail('Choose the exact event and contest.');output[key]=value[key];}
 if(value.participantIds!==undefined){
  if(!Array.isArray(value.participantIds)||value.participantIds.length!==2||!value.participantIds.every(id)||value.participantIds[0]===value.participantIds[1])fail('Choose the two exact match participants.');
  output.participantIds=[...value.participantIds];
 }
 if(value.cursor!==undefined){if(!text(value.cursor,1024))fail('Invalid sports continuation.');output.cursor=value.cursor;}
 if(value.detail!==undefined){if(typeof value.detail!=='boolean')fail('Invalid detail selection.');output.detail=value.detail;}
 return output;
}
function preparedURL(input,value){
 input=request(input);
 if(value?.provider!=='ESPN'||value.maxBytes!==2097152||!text(value.url,2048))fail('Invalid public sports transport.');
 const url=new URL(value.url);
 if(url.protocol!=='https:'||url.username||url.password||url.port||url.hash||/%|\\/.test(value.url))fail('Invalid public sports transport.');
 if(input.operation==='publicSportsDirectory'){
  const pathname='/v2/sports'+(input.sport?'/'+input.sport+'/leagues':'');
  const entries=[...url.searchParams];
  if(url.origin!=='https://sports.core.api.espn.com'||url.pathname!==pathname||entries.length!==2||
   url.searchParams.get('limit')!=='20'||!/^[1-9]\d{0,3}$/.test(url.searchParams.get('page')||'')||Number(url.searchParams.get('page'))>5000)fail('Invalid sports directory transport.');
 }else{
  const key=competitionKey(input.competitionId);
  const expected=input.operation==='publicSportsCompetitionInfo'
   ?'https://sports.core.api.espn.com/v2/sports/'+key.sport+'/leagues/'+key.slug+'?lang=en&region=us'
   :'https://site.api.espn.com/apis/site/v2/sports/'+key.sport+'/'+key.slug+
    (input.detail===true?'/summary?event='+input.contestId:'/scoreboard?dates='+input.date.replace(/-/g,''));
  if(url.href!==expected)fail('The prepared sports route does not match this selection.');
 }
 return url;
}
function competition(value,expected){
 const key=competitionKey(value?.id);
 if(expected&&key.id!==expected||value.providerId!=='espn'||value.sport!==key.sport||value.slug!==key.slug||
  !text(value.name)||!['publisherName','providerKey'].includes(value.nameStatus)||
  value.dataAuthorization!=='operatorEvidenceRequired'||
  value.sourceUrl!=='https://sports.core.api.espn.com/v2/sports/'+key.sport+'/leagues/'+key.slug+'?lang=en&region=us')fail('The competition identity changed.');
 return value;
}
function state(value){
 if(!value||!['pre','in','post','unknown'].includes(value.state))fail('Invalid reported sports state.');
 for(const [key,max]of [['detail',256],['clock',64]])if(value[key]!=null&&!text(value[key],max))fail('Invalid reported sports state.');
 if(value.period!=null&&!whole(value.period,10000)||value.completed!=null&&typeof value.completed!=='boolean')fail('Invalid reported sports state.');
 return value;
}
function segments(values,depth=0,budget={count:0}){
 if(!Array.isArray(values)||values.length>100||depth>2&&values.length>0)fail('Invalid score segments.');
 for(const value of values){
  if(++budget.count>256||!text(value?.value,64))fail('Invalid score segments.');
  if(value.period!=null&&!whole(value.period,10000)||value.label!=null&&!text(value.label,64)||
   value.tiebreak!=null&&!text(value.tiebreak,32)||value.winner!=null&&typeof value.winner!=='boolean')fail('Invalid score segment.');
  segments(value.children||[],depth+1,budget);
 }
 return values;
}
function participant(value){
 if(!id(value?.id)||!participantKinds.has(value.kind)||!text(value.name))fail('Invalid participant identity.');
 if(value.side!=null&&!['home','away'].includes(value.side)||value.order!=null&&!whole(value.order,10000)||
  value.score!=null&&!text(value.score,64)||value.winner!=null&&typeof value.winner!=='boolean')fail('Invalid participant result.');
 if(!Array.isArray(value.metrics)||value.metrics.length>20||!Array.isArray(value.members)||value.members.length>4)fail('Invalid participant details.');
 const names=new Set();for(const metric of value.metrics){
  if(!text(metric?.name,96)||!text(metric.label,128)||!text(metric.value,128)||names.has(metric.name))fail('Invalid participant statistics.');names.add(metric.name);
 }
 for(const member of value.members)if(!text(member?.name)||member.id!=null&&!id(member.id))fail('Invalid roster member.');
 segments(value.segments||[]);
 return value;
}
function participants(values,max){
 if(!Array.isArray(values)||values.length>max)fail('Too many participants in this page.');
 const seen=new Set();for(const value of values){participant(value);if(seen.has(value.id))fail('Repeated participant identity.');seen.add(value.id);}
 return values;
}
function event(value,expected){
 if(!id(value?.id)||expected&&value.id!==expected||!kinds.has(value.kind)||!text(value.name)||
  !whole(value.contestCount,512)||value.participantCount!=null&&!whole(value.participantCount,512))fail('The selected event changed.');
 state(value.status);participants(value.participants,2);return value;
}
function contest(value,expected,preview=false){
 if(!id(value?.id)||expected&&value.id!==expected||!kinds.has(value.kind)||value.kind==='tournament'||
  value.name!=null&&!text(value.name)||!whole(value.participantCount,512))fail('The selected contest changed.');
 state(value.status);participants(value.participants,preview?2:20);
 if(value.participantCount<value.participants.length)fail('The participant count is smaller than its page.');
 if(value.kind==='teamMatch'&&(value.participantCount!==2||value.participants.length!==2||
  value.participants.some(row=>row.kind!=='team')||value.participants[0].side!=='home'||value.participants[1].side!=='away'))fail('The team participants changed.');
 if(value.kind==='athleteMatch'&&(value.participantCount!==2||value.participants.length!==2||
  value.participants.some(row=>!['athlete','roster'].includes(row.kind))))fail('The match participants changed.');
 const reported=value.state;if(!reported||typeof reported!=='object'||Array.isArray(reported))fail('Invalid contest state.');
 if(value.status.state!=='in'&&Object.keys(reported).some(key=>reported[key]!=null))fail('A non-live contest cannot have live field state.');
 if(reported.possessionParticipantId!=null&&!value.participants.some(row=>row.id===reported.possessionParticipantId))fail('The reported possession does not identify a participant.');
 for(const [key,max]of [['yardsToEndzone',100],['balls',4],['strikes',3],['outs',3]])if(reported[key]!=null&&!whole(reported[key],max))fail('Invalid reported field state.');
 for(const key of ['onFirst','onSecond','onThird'])if(reported[key]!=null&&typeof reported[key]!=='boolean')fail('Invalid reported base state.');
 if(reported.downAndDistance!=null&&!text(reported.downAndDistance,128))fail('Invalid reported field state.');
 return value;
}

function equalPlay(a,b){
 const fields=['id','text','period','clock','homeScore','awayScore','scoring','teamId'];
 return a==null||b==null?a==null&&b==null:fields.every(key=>(a[key]??null)===(b[key]??null));
}
function summaryFields(value,key,selectedEventId){
 const caps=value.detailCapabilities;
 if(!caps||typeof caps.summary!=='boolean'||!['scoreboard','summary'].includes(caps.source)||
  !['available','notReported'].includes(caps.stats)||!['available','notReported','unsupported'].includes(caps.plays)||
  !['available','notReported'].includes(caps.state))fail('Invalid contest detail capabilities.');
 const numeric=raw=>text(raw,20)&&!/[^0-9]/.test(raw);
 const supported=value.kind==='teamMatch'&&['football','basketball','baseball','hockey','soccer'].includes(key.sport)&&
  selectedEventId===value.id&&numeric(value.id)&&value.participantCount===2&&value.participants.length===2&&
  value.participants.every(row=>row.kind==='team'&&numeric(row.id))&&value.participants[0].side==='home'&&value.participants[1].side==='away';
 if(caps.summary!==supported||caps.source==='summary'&&!supported)fail('Unsupported contest summary capability.');
 if(!Array.isArray(value.stats)||value.stats.length>50||!Array.isArray(value.plays)||value.plays.length>1000||
  !Array.isArray(value.drives)||value.drives.length>64)fail('Invalid contest detail bounds.');
 const stat=rows=>{
  const seen=new Set();for(const row of rows){
   if(!text(row?.name,256)||!text(row.label,512)||seen.has(row.name)||
    row.home!=null&&!text(row.home,512)||row.away!=null&&!text(row.away,512))fail('Invalid paired statistics.');
   seen.add(row.name);
  }
 };
 stat(value.stats);
 const ids=new Set(),teams=new Set(value.participants.map(row=>row.id));
 for(const play of value.plays){
  if(!numeric(play?.id)||ids.has(play.id)||!text(play.text,2048)||typeof play.scoring!=='boolean'||
   play.period!=null&&!whole(play.period,50)||play.clock!=null&&!text(play.clock,64)||
   play.homeScore!=null&&!text(play.homeScore,64)||play.awayScore!=null&&!text(play.awayScore,64)||
   play.teamId!=null&&!teams.has(play.teamId))fail('Invalid normalized play.');
  ids.add(play.id);
 }
 if(!equalPlay(value.latestPlay,value.plays[value.plays.length-1]))fail('The latest play is not the current normalized play.');
 const report=value.reportedState;
 if(report!=null){
  if(report.sport!==key.sport||report.phase!==value.status.state||!Array.isArray(report.metrics)||report.metrics.length>6||
   report.possessionTeamId!=null&&(report.phase!=='in'||!teams.has(report.possessionTeamId))||
   report.latestPlay!=null&&!equalPlay(report.latestPlay,value.plays[value.plays.length-1]))fail('The reported state belongs to another contest phase or play.');
  stat(report.metrics);
  const baseball=report.baseball;
  if(baseball!=null){
   if(key.sport!=='baseball'||!value.latestPlay||baseball.playId!==value.latestPlay.id||
    baseball.inning!=null&&(!whole(baseball.inning,50)||baseball.inning===0)||
    baseball.half!=null&&!['top','bottom'].includes(baseball.half))fail('Invalid current baseball state.');
   for(const [field,max]of [['balls',4],['strikes',3],['outs',3]])if(baseball[field]!=null&&!whole(baseball[field],max))fail('Invalid baseball count.');
   for(const field of ['onFirst','onSecond','onThird'])if(baseball[field]!=null&&typeof baseball[field]!=='boolean')fail('Invalid baseball occupancy.');
  }
 }
 const football=value.football;
 if(football!=null){
  if(key.sport!=='football'||value.status.state!=='in'||!teams.has(football.possessionTeamId)||
   !whole(football.yardsToEndzone,100)||!text(football.downAndDistance,256))fail('Invalid current football position.');
  if(football.firstDown!=null&&(!whole(football.firstDown.yardsToGain,football.yardsToEndzone)||football.firstDown.yardsToGain===0||football.firstDown.yardsToEndzone!==football.yardsToEndzone-football.firstDown.yardsToGain))fail('Invalid first-down position.');
 }
 const drives=new Set(),assignedPlays=new Set();
 for(const drive of value.drives){
  if(key.sport!=='football'||!numeric(drive?.id)||drives.has(drive.id)||drive.teamId!=null&&!teams.has(drive.teamId)||
   drive.description!=null&&!text(drive.description,240)||drive.result!=null&&!text(drive.result,64)||
   drive.scoring!=null&&typeof drive.scoring!=='boolean'||!Array.isArray(drive.playIds)||drive.playIds.length>1000||
   !drive.playIds.every(playId=>numeric(playId)&&ids.has(playId)&&!assignedPlays.has(playId))||new Set(drive.playIds).size!==drive.playIds.length)fail('Invalid football drive.');
  drives.add(drive.id);for(const playId of drive.playIds)assignedPlays.add(playId);
 }
 if(caps.source==='scoreboard'&&(value.stats.length||value.plays.length||value.latestPlay!=null||value.reportedState!=null||value.football!=null||value.drives.length))fail('Detailed data has no summary source.');
 return value;
}

function eventLink(raw,competitionId,eventId){
 if(!text(raw,1024)||/%|\\|\.\./.test(raw))return null;
 let url;try{url=new URL(raw);}catch(_){return null;}
 if(url.protocol!=='https:'||url.hostname!=='www.espn.com'||url.port||url.username||url.password||url.hash)return null;
 const key=competitionKey(competitionId),parts=url.pathname.split('/').filter(Boolean),prefix=parts[0];
 const allowed=key.sport==='australian-football'?['afl']:key.sport==='racing'?[key.slug,'racing']:[key.sport,key.slug];
 if(!allowed.includes(prefix))return null;
 if(key.sport==='golf')return url.pathname==='/golf/leaderboard'&&url.search==='?tournamentId='+eventId?url.href:null;
 if(url.search||!parts.some((part,index)=>['gameId','eventId','id'].includes(part)&&parts[index+1]===eventId))return null;
 return url.href;
}
function coverage(value,input,selectedEvent){
 if(value==null)return null;
 if(value.scope!=='event'||value.playback!=='sourceOnly'||value.event?.providerId!=='espn'||
  value.event.competitionId!==input.competitionId||value.event.eventId!==input.eventId||!stamp(value.observedAt)||
  !Array.isArray(value.offers)||value.offers.length>32)fail('The coverage belongs to another event.');
 const source=eventLink(selectedEvent?.sourceUrl,input.competitionId,input.eventId);
 const seen=new Set();for(const offer of value.offers){
  if(!text(offer?.id,96)||seen.has(offer.id)||!text(offer.broadcaster,160)||
   !['television','radio','online','unknown'].includes(offer.medium)||offer.territory!=='unverified'||
   offer.carriage!=='providerListing'||offer.entitlement!=='unknown'||offer.playback!=='sourceOnly'||
   !source||offer.sourceUrl!==source)fail('Invalid event broadcast listing.');
  seen.add(offer.id);
 }
 return value;
}
function page(input,value){
 input=request(input);
 if(value?.schema!==1||value.provider!=='ESPN'||!stamp(value.fetchedAt)||
  !['ready','empty','partial','unsupported'].includes(value.availability)||value.stale!==false||value.dataAuthorization!=='operatorEvidenceRequired')fail('Invalid current sports response.');
 preparedURL(input,{provider:value.provider,maxBytes:2097152,url:value.sourceUrl});
 let rows,total;
 if(input.operation==='publicSportsDirectory'){
  if(value.kind!==(input.sport?'competitions':'sports')||(value.sport??undefined)!==input.sport||
   value.dataAuthorization!=='operatorEvidenceRequired')fail('The sport directory changed.');
  rows=value.items;total=value.total;
  if(!Array.isArray(rows))fail('Missing sports directory.');
  for(const row of rows){
   if(input.sport){competition(row);if(row.sport!==input.sport)fail('The competition belongs to another sport.');}
   else if(!slug(row?.sport)||row.id!=='espn:'+row.sport||row.providerId!=='espn'||!text(row.name,128)||
    row.sourceUrl!=='https://sports.core.api.espn.com/v2/sports/'+row.sport||row.dataAuthorization!=='operatorEvidenceRequired')fail('Invalid sport directory identity.');
  }
 }else{
  competition(value.competition,input.competitionId);
  if(input.operation==='publicSportsCompetitionInfo')return {value,rows:[],total:0,next:null};
  if(value.date!==input.date||value.dataAuthorization!=='operatorEvidenceRequired')fail('The sports date or source changed.');
  if(input.operation==='publicSportsCompetition'){rows=value.events;total=value.total;if(!Array.isArray(rows))fail('Missing sports events.');for(const row of rows)event(row);}
  else{
   event(value.event,input.eventId);coverage(value.coverage,input,value.event);
   if(input.operation==='publicSportsEventContests'){rows=value.contests;total=value.total;if(!Array.isArray(rows))fail('Missing event contests.');for(const row of rows){contest(row,undefined,true);summaryFields(row,competitionKey(input.competitionId),input.eventId);}}
   else{
    contest(value.contest,input.contestId);summaryFields(value.contest,competitionKey(input.competitionId),input.eventId);if(input.detail===true&&value.contest.detailCapabilities.source!=='summary')fail('The requested summary is unavailable.');rows=value.contest.participants;total=value.contest.participantCount;
    const identity=value.identity;
    if(identity?.providerId!=='espn'||identity.competitionId!==input.competitionId||identity.eventId!==input.eventId||identity.contestId!==input.contestId||
     JSON.stringify(identity.participantIds??null)!==JSON.stringify(input.participantIds??null))fail('The selected match identity changed.');
    const match=['teamMatch','athleteMatch'].includes(value.contest.kind);
    if(match&&(!input.participantIds||rows.length!==2||rows.some((row,index)=>row.id!==input.participantIds[index]))||
     !match&&input.participantIds!==undefined)fail('The selected participants changed.');
   }
  }
 }
 if(!Array.isArray(rows)||rows.length>PAGE||!whole(total)||rows.length>total||
  value.nextCursor!=null&&!text(value.nextCursor,1024))fail('Invalid sports page boundary.');
 const ids=new Set();for(const row of rows){if(ids.has(row.id))fail('Repeated sports row identity.');ids.add(row.id);}
 return {value,rows,total,next:value.nextCursor??null};
}
function create(input,{read,current=()=>true,changed=()=>{}}){
 const selected=request(input);delete selected.cursor;
 let revision=0,stopped=false,paused=false,active=null,sequence=0,detailController=null,detailSequence=0;
 let refreshCandidate=null,refreshSequence=0;
 const model={pages:new Map(),starts:new Map([[0,null]]),counts:new Map(),signatures:new Map(),errors:new Map(),pending:new Map(),names:new Map(),nameErrors:new Set(),
  detail:null,detailError:'',detailLoading:false,detailStale:false,refreshError:'',refreshing:false,refreshPending:false,total:0,known:false,revision:0,desired:[0,PAGE],latest:null,stale:false,paused:false,request:selected};
 const namesPending=new Map();let nameWanted=[];
 const live=()=>!stopped&&current();
 const notify=()=>{model.revision=++revision;if(live())changed(model);};
 const check=()=>{if(!live()||paused)throw abort();};
 model.at=index=>{for(const [start,rows]of model.pages)if(index>=start&&index<start+rows.length)return rows[index-start];};
 model.contains=index=>!!model.at(index);
 model.count=()=>model.known?model.total:PAGE;
 model.items=()=>[...model.pages].sort(([a],[b])=>a-b).reduce((all,[,rows])=>all.concat(rows),[]);
 model.status=()=>({paused,stale:model.stale,busy:!!active||model.refreshing,total:model.total,availability:model.latest?.availability});
 function evict(preferred){
  while(model.pages.size>MAX_PAGES){
   const [first,last]=model.desired;
   const distance=at=>at+(model.pages.get(at)?.length||0)<first?first-at:at>=last?at-last:0;
   const choices=[...model.pages.keys()].filter(at=>at!==preferred).sort((a,b)=>distance(b)-distance(a));
   model.pages.delete(choices[0]);
  }
 }
 function accept(start,cursor,decoded){
  if(model.known&&model.total!==decoded.total||start+decoded.rows.length>decoded.total||
   model.counts.has(start)&&model.counts.get(start)!==decoded.rows.length)fail('Sports results changed. Refresh this selection.');
  const signature=decoded.rows.map(row=>row.id).join('\n');
  if(model.signatures.has(start)&&model.signatures.get(start)!==signature)fail('Sports results changed. Refresh this selection.');
  const end=start+decoded.rows.length,previous=model.starts.get(end);
  if(decoded.next!==null&&decoded.next===cursor)fail('The sports continuation did not advance.');
  if(decoded.next===null&&end!==decoded.total)fail('The sports page is incomplete. Refresh this selection.');
  if(decoded.next!==null&&end>=decoded.total)fail('The sports continuation exceeds its result count.');
  model.total=decoded.total;model.known=true;model.latest=decoded.value;model.stale=false;if(model.detail)model.detailStale=model.detail.fetchedAt!==decoded.value.fetchedAt;
  if(decoded.rows.length){
   model.pages.set(start,decoded.rows);model.counts.set(start,decoded.rows.length);model.signatures.set(start,signature);model.errors.delete(start);
   if(decoded.next!==null){
    if(previous!==undefined&&previous!==decoded.next){
     for(const at of [...model.starts.keys()])if(at>=end){model.starts.delete(at);model.errors.delete(at);}
    }
    model.starts.set(end,decoded.next);
   }
  }else if(decoded.next!==null)model.starts.set(start,decoded.next);
  if(model.starts.size>MAX_MARKERS)fail('The sports result history is too large. Refresh this selection.');
  evict(start);notify();return end;
 }
 model.requestPage=async start=>{
  if(refreshCandidate)return;
  if(!live()||paused||!whole(start)||model.known&&start>=model.total&&model.total!==0)return;
  if(active)return model.pending.values().next().value;
  if(!model.starts.has(start)){model.errors.set(start,'The earlier continuation is unavailable. Refresh this selection.');notify();return;}
  const controller=new AbortController(),ticket=++sequence;active=controller;
  const task=Promise.resolve().then(async()=>{
   let cursor=model.starts.get(start);
   try{
    for(let attempt=0;attempt<5;attempt++){
     check();if(ticket!==sequence)throw abort();
     const input={...selected,...(cursor?{cursor}:{})};
     const value=await read(input,controller.signal);check();if(ticket!==sequence||controller.signal.aborted)throw abort();
     const decoded=page(input,value);
     accept(start,cursor,decoded);
     if(decoded.rows.length||decoded.next===null)return;
     cursor=decoded.next;model.starts.set(start,cursor);
    }
    model.errors.set(start,'The provider returned five empty pages. Continue to the next provider page.');
   }catch(error){
    if(live()&&ticket===sequence&&error.name!=='AbortError'){model.errors.set(start,String(error.message||error));model.stale=!!model.latest;}
   }finally{
    if(active===controller)active=null;if(model.pending.get(start)===task)model.pending.delete(start);if(live()&&ticket===sequence)notify();
   }
  });
  model.pending.set(start,task);notify();await task;hydrate();
 };
 model.ensure=(first,last)=>{
  if(!live()||paused||refreshCandidate)return;
  model.desired=[Math.max(0,first),Math.min(model.count(),Math.max(first,last))];
  const visible=[];for(let index=model.desired[0];index<model.desired[1];index++){const row=model.at(index);if(row)visible.push(row);}
  nameWanted=visible;hydrate();
  if(active)return;
  for(let index=model.desired[0];index<model.desired[1];index++){
   if(model.contains(index))continue;
   const start=[...model.starts.keys()].filter(at=>at<=index).sort((a,b)=>b-a)[0];
   if(start===undefined)return;
   if(model.pages.has(start)){
    const end=start+model.pages.get(start).length;
    if(model.starts.has(end)){if(!model.errors.has(end))void model.requestPage(end);}
    else if(!model.errors.has(start))void model.requestPage(start);
   }else if(!model.errors.has(start))void model.requestPage(start);
   return;
  }
 };
 model.retry=()=>{if(refreshCandidate)return model.retryRefresh();paused=false;model.paused=false;const start=model.errors.keys().next().value;model.errors.delete(start);return model.requestPage(start??0);};
 // A manual refresh prepares a separate bounded window. Empty continuations,
 // failures and cancellation never replace the last accepted visible snapshot.
 async function continueRefresh(){
  const candidate=refreshCandidate;
  if(!candidate||!live()||paused||model.refreshing)return;
  const ticket=++refreshSequence;model.refreshing=true;model.refreshError='';notify();
  candidate.resume();
  try{
   await candidate.retry();
   if(!live()||paused||ticket!==refreshSequence||refreshCandidate!==candidate)return;
   model.refreshError=[...candidate.errors.values()][0]||'';
   if(candidate.known&&candidate.latest&&!candidate.errors.size&&
      (candidate.total===0||candidate.items().length>0)){
    const next={};for(const field of ['pages','starts','counts','signatures','errors'])next[field]=new Map(candidate[field]);
    const latest=candidate.latest,total=candidate.total;
    refreshCandidate=null;model.refreshPending=false;
    Object.assign(model,next,{latest,total,known:true,stale:false,desired:[0,PAGE],scrollTop:0});
    if(model.detail)model.detailStale=true;
    candidate.stop();
   }else model.stale=!!model.latest;
  }finally{
   if(ticket===refreshSequence){model.refreshing=false;notify();hydrate();}
  }
 }
 model.refresh=async()=>{
  if(!live())return;paused=false;model.paused=false;
  refreshSequence++;refreshCandidate?.stop();
  const candidate=create(selected,{read,current:()=>live()&&!paused&&refreshCandidate===candidate});
  refreshCandidate=candidate;model.refreshPending=true;model.refreshError='';
  sequence++;active?.abort();active=null;model.pending.clear();
  for(const value of namesPending.values())value.abort();namesPending.clear();model.nameErrors.clear();
  model.cancelDetail();model.refreshing=false;
  await continueRefresh();
 };
 model.retryRefresh=async()=>{if(!live())return;paused=false;model.paused=false;await continueRefresh();};

 model.cancelDetail=()=>{detailSequence++;detailController?.abort();detailController=null;model.detailLoading=false;if(model.detail)model.detailStale=true;notify();};
 model.loadDetail=async()=>{
  if(!live()||paused||selected.operation!=='publicSportsContest'||model.latest?.contest?.detailCapabilities.summary!==true||detailController)return;
  const controller=new AbortController(),ticket=++detailSequence;detailController=controller;model.detailLoading=true;model.detailError='';notify();
  try{const input={...selected,detail:true};delete input.cursor;const value=await read(input,controller.signal);check();if(ticket!==detailSequence||controller.signal.aborted)throw abort();model.detail=page(input,value).value;model.detailStale=false;}
  catch(error){if(live()&&ticket===detailSequence&&error.name!=='AbortError')model.detailError=String(error.message||error);}
  finally{if(ticket===detailSequence){detailController=null;model.detailLoading=false;notify();}}
 };
 model.pause=()=>{if(stopped)return;refreshSequence++;refreshCandidate?.pause();model.refreshing=false;detailSequence++;detailController?.abort();detailController=null;model.detailLoading=false;if(model.detail)model.detailStale=true;paused=true;model.paused=true;sequence++;active?.abort();active=null;model.pending.clear();for(const value of namesPending.values())value.abort();namesPending.clear();model.stale=!!model.latest;notify();};
 model.resume=()=>{if(!live())return;paused=false;model.paused=false;notify();};
 model.stop=()=>{model.pause();refreshCandidate?.stop();refreshCandidate=null;model.refreshPending=false;stopped=true;model.pages.clear();model.names.clear();model.latest=null;};
 model.name=row=>model.names.get(row.id)?.name||row.name;
 model.nameStatus=row=>model.names.get(row.id)?.nameStatus||row.nameStatus;
 async function hydrateOne(row){
  const controller=new AbortController(),ticket=sequence;namesPending.set(row.id,controller);
  try{
   check();const input={operation:'publicSportsCompetitionInfo',competitionId:row.id};
   const result=page(input,await read(input,controller.signal)).value;check();
   if(ticket!==sequence||controller.signal.aborted)throw abort();
   model.names.delete(row.id);model.names.set(row.id,result.competition);
   while(model.names.size>128)model.names.delete(model.names.keys().next().value);
   notify();
  }catch(error){if(live()&&ticket===sequence&&error.name!=='AbortError'){model.nameErrors.add(row.id);while(model.nameErrors.size>128)model.nameErrors.delete(model.nameErrors.values().next().value);notify();}}
  finally{if(namesPending.get(row.id)===controller)namesPending.delete(row.id);if(live()&&ticket===sequence)hydrate();}
 }
 function hydrate(){
  if(!live()||paused||selected.operation!=='publicSportsDirectory'||!selected.sport)return;
  for(const row of nameWanted){
   if(namesPending.size>=2)break;
   if(row.nameStatus==='providerKey'&&!model.names.has(row.id)&&!model.nameErrors.has(row.id)&&!namesPending.has(row.id))void hydrateOne(row);
  }
 }
 return model;
}
function selection(input,row){
 input=request(input);
 if(input.operation==='publicSportsDirectory')return input.sport
  ?{operation:'publicSportsCompetition',competitionId:competition(row).id,date:new Date().toISOString().slice(0,10)}
  :{operation:'publicSportsDirectory',sport:row.sport};
 if(input.operation==='publicSportsCompetition')return {operation:'publicSportsEventContests',competitionId:input.competitionId,date:input.date,eventId:event(row).id};
 if(input.operation==='publicSportsEventContests'){
  const value=contest(row,undefined,true),match=['teamMatch','athleteMatch'].includes(value.kind);
  if(match&&(value.participants.length!==2||value.participantCount!==2))fail('This match has no verified participant pair.');
  return {operation:'publicSportsContest',competitionId:input.competitionId,date:input.date,eventId:input.eventId,contestId:value.id,...(match?{participantIds:value.participants.map(p=>p.id)}:{})};
 }
 return null;
}
function statusText(value){state(value);return [value.detail,value.period!=null?'Period '+value.period:null,value.clock].filter(Boolean).join(' · ')||({pre:'Scheduled',in:'In progress',post:'Completed',unknown:'Status not reported'})[value.state];}

const legacyCompetitions={nhl:'espn:hockey:nhl',nfl:'espn:football:nfl',nba:'espn:basketball:nba',mlb:'espn:baseball:mlb',wnba:'espn:basketball:wnba',epl:'espn:soccer:eng.1',mls:'espn:soccer:usa.1'};
function followTarget(value){
 if(!value||typeof value!=='object'||Object.keys(value).some(key=>!['competitionId','participantKind','participantId'].includes(key))||
  !participantKinds.has(value.participantKind)||!id(value.participantId))fail('Choose an exact participant to follow.');
 return {competitionId:competitionKey(value.competitionId).id,participantKind:value.participantKind,participantId:value.participantId};
}
function followKey(value){const target=followTarget(value);return [target.competitionId,target.participantKind,target.participantId].join('|');}
function legacyFollowKey(value){
 const target=followTarget(value),league=Object.keys(legacyCompetitions).find(key=>legacyCompetitions[key]===target.competitionId);
 return target.participantKind==='team'&&league&&/^[0-9]{1,20}$/.test(target.participantId)?'espn:'+league+':'+target.participantId:null;
}
function legacyFollowTarget(value){
 const match=text(value,64)&&value.match(/^espn:(nhl|nfl|nba|mlb|wnba|epl|mls):([0-9]{1,20})$/);
 return match&&match[0]===value?{competitionId:legacyCompetitions[match[1]],participantKind:'team',participantId:match[2]}:null;
}
function validateFollowTargets(value){
 if(value===undefined)return undefined;
 if(!Array.isArray(value)||value.length>256)fail('Choose at most 256 followed participants.');
 const keys=new Set();
 return value.map(item=>{const target=followTarget(item),key=followKey(target);if(keys.has(key))fail('Repeated followed participant.');keys.add(key);return target;});
}
function followed(preferences,value){
 const target=followTarget(value),key=followKey(target),legacy=legacyFollowKey(target);
 if(legacy&&(preferences?.teams||[]).some(id=>id===legacy||id===target.participantId))return true;
 return (validateFollowTargets(preferences?.followTargets)||[]).some(item=>followKey(item)===key);
}
function followedTargets(preferences){
 const entries=new Map();
 for(const key of preferences?.teams||[]){const target=legacyFollowTarget(key);if(target)entries.set(followKey(target),target);}
 for(const target of validateFollowTargets(preferences?.followTargets)||[])entries.set(followKey(target),target);
 return [...entries.values()];
}
function followCount(preferences){
 const opaque=new Set((preferences?.teams||[]).filter(value=>!legacyFollowTarget(value)));
 return followedTargets(preferences).length+opaque.size;
}
function editFollow(preferences,value,enabled){
 const target=followTarget(value),key=followKey(target),legacy=legacyFollowKey(target);
 if(typeof enabled!=='boolean'||!Array.isArray(preferences?.teams)||preferences.teams.length>256)fail('Invalid Sports preferences.');
 const output={...preferences,teams:[...preferences.teams]};
 const targets=validateFollowTargets(preferences.followTargets)||[];
 let retained=targets.filter(item=>followKey(item)!==key);
 if(legacy){
  output.teams=output.teams.filter(id=>id!==legacy&&id!==target.participantId);
  if(enabled)output.teams.push(legacy);
  output.all_teams=output.teams.length===0;
  if(preferences.followTargets!==undefined||retained.length!==targets.length)output.followTargets=retained;
 }else{
  if(enabled)retained.push(target);
  output.followTargets=retained;
 }
 if(output.teams.length>256||(output.followTargets?.length||0)>256||followCount(output)>256)fail('Choose at most 256 followed participants.');
 return output;
}
function visualState(input,envelope){
 input=request(input);page(input,envelope);
 const value=envelope.contest,key=competitionKey(input.competitionId);
 if(!value||value.status.state!=='in')return null;
 const state=value.reportedState?.baseball||value.state||{},field=value.football||value.state||{};
 const result={sport:key.sport,status:statusText(value.status),field:null,baseball:null};
 if(key.sport==='football'&&Number.isInteger(field.yardsToEndzone)){
  result.field={yardsToEndzone:field.yardsToEndzone,downAndDistance:field.downAndDistance||null,
   firstDown:field.firstDown?.yardsToEndzone??null};
 }
 if(key.sport==='baseball'){
  result.baseball={inning:state.inning??null,half:state.half??null,balls:state.balls??null,strikes:state.strikes??null,outs:state.outs??null,
   bases:[state.onFirst??null,state.onSecond??null,state.onThird??null]};
 }
 return result.field||result.baseball?result:null;
}

const api={followTarget,followKey,legacyFollowKey,legacyFollowTarget,validateFollowTargets,followed,followedTargets,followCount,editFollow,visualState,PAGE,MAX_PAGES,OPS,competitionKey,day,request,preparedURL,competition,event,contest,participant,page,coverage,eventLink,summaryFields,equalPlay,create,selection,statusText};
const root=typeof window!=='undefined'?window:typeof globalThis!=='undefined'?globalThis:null;
if(root)root.BluefinSportsDiscovery=api;if(typeof module!=='undefined'&&module.exports)module.exports=api;
})();

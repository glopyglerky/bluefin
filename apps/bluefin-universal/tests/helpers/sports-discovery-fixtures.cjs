'use strict';
const api=require('../../sports-discovery.js');
const WHEN='2026-11-30T12:00:00Z',DATE='2026-11-30';
function source(input,page=1){
 if(input.operation==='publicSportsDirectory')return 'https://sports.core.api.espn.com/v2/sports'+(input.sport?'/'+input.sport+'/leagues':'')+'?limit=20&page='+page;
 const key=api.competitionKey(input.competitionId);
 return input.operation==='publicSportsCompetitionInfo'?'https://sports.core.api.espn.com/v2/sports/'+key.sport+'/leagues/'+key.slug+'?lang=en&region=us'
 :'https://site.api.espn.com/apis/site/v2/sports/'+key.sport+'/'+key.slug+(input.detail?'/summary?event='+input.contestId:'/scoreboard?dates='+input.date.replaceAll('-',''));
}
function competition(id='espn:football:nfl',nameStatus='publisherName'){
 const key=api.competitionKey(id);return {id,providerId:'espn',sport:key.sport,slug:key.slug,name:key.slug.toUpperCase(),nameStatus,
  sourceUrl:source({operation:'publicSportsCompetitionInfo',competitionId:id}),dataAuthorization:'operatorEvidenceRequired'};
}
function base(input){return {schema:1,provider:'ESPN',fetchedAt:WHEN,stale:false,availability:'ready',dataAuthorization:'operatorEvidenceRequired',sourceUrl:source(input),
 ...(input.competitionId?{competition:competition(input.competitionId)}:{}),...(input.date?{date:input.date}:{})};}
function person(id,kind='athlete',extra={}){return {id,kind,name:'Participant '+id,metrics:[],members:[],segments:[],...extra};}
function game(id='401',kind='teamMatch',participants=[person('1','team',{side:'home'}),person('2','team',{side:'away'})],extra={}){
 return {id,kind,name:'Contest '+id,status:{state:'in',detail:'In progress',period:2,clock:'08:42'},participantCount:participants.length,participants,state:{},
  stats:[],plays:[],latestPlay:null,reportedState:null,football:null,drives:[],
  detailCapabilities:{summary:kind==='teamMatch',source:'scoreboard',stats:'notReported',plays:kind==='teamMatch'?'notReported':'unsupported',state:'notReported'},...extra};
}
function event(id='401',kind='teamMatch',extra={}){
 return {id,kind,name:'Event '+id,date:WHEN,status:{state:'in',detail:'In progress'},contestCount:1,participantCount:2,participants:[],
 sourceUrl:'https://www.espn.com/nfl/game/_/gameId/'+id,...extra};
}
function coverage(input,selected,offers=[]){return {event:{providerId:'espn',competitionId:input.competitionId,eventId:input.eventId},scope:'event',observedAt:WHEN,playback:'sourceOnly',offers};}
function directory(input,rows,total=rows.length,next=null,page=1){return {...base(input),sourceUrl:source(input,page),kind:input.sport?'competitions':'sports',sport:input.sport??null,items:rows,total,nextCursor:next};}
function sports(start=0,count=20){return Array.from({length:count},(_,n)=>{const sport='sport-'+(start+n);return {id:'espn:'+sport,providerId:'espn',sport,name:'Sport '+(start+n),sourceUrl:'https://sports.core.api.espn.com/v2/sports/'+sport,dataAuthorization:'operatorEvidenceRequired'};});}
function contestPage(input,contest=game(input.contestId),selected=event(input.eventId)){
 return {...base(input),event:selected,coverage:coverage(input,selected),contest,identity:{providerId:'espn',competitionId:input.competitionId,eventId:input.eventId,contestId:input.contestId,participantIds:input.participantIds??null},nextCursor:null};
}
function summary(input){
 const play={id:'9001',text:'The reported scoring play.',period:2,clock:'08:42',homeScore:'7',awayScore:'3',scoring:true,teamId:'1'};
 const sport=api.competitionKey(input.competitionId).sport;
 const contest=game(input.contestId,'teamMatch',undefined,{stats:[{name:'yards',label:'Total yards',home:'120',away:'93'}],plays:[play],latestPlay:{...play},
  reportedState:{sport,phase:'in',possessionTeamId:'1',latestPlay:{...play},metrics:[]},
  detailCapabilities:{summary:true,source:'summary',stats:'available',plays:'available',state:'available'}});
 if(sport==='baseball')contest.reportedState.baseball={playId:play.id,inning:2,half:'top',balls:1,strikes:2,onFirst:false};
 return contestPage({...input,detail:true},contest);
}
const selection={operation:'publicSportsContest',competitionId:'espn:football:nfl',date:DATE,eventId:'401',contestId:'401',participantIds:['1','2']};
module.exports={api,WHEN,DATE,source,competition,base,person,game,event,coverage,directory,sports,contestPage,summary,selection};

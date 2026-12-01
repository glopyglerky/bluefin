/* Display-only validation of the normalized ESPN event contract. No playback authority. */
(function (root, factory) {
  var api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.BluefinSports = api;
}(typeof window === 'object' ? window : globalThis, function () {
  'use strict';
  var PATHS = {nhl:'hockey/nhl',nfl:'football/nfl',nba:'basketball/nba',mlb:'baseball/mlb',wnba:'basketball/wnba',epl:'soccer/eng.1',mls:'soccer/usa.1'};
  var SPORTS = {nhl:'hockey',nfl:'football',nba:'basketball',mlb:'baseball',wnba:'basketball',epl:'soccer',mls:'soccer'};
  var PLAY_FIELDS = ['id','text','period','clock','homeScore','awayScore','scoring','teamId'];
  function record(value) { return !!value && typeof value === 'object' && !Array.isArray(value); }
  function bytes(value) {
    var size=0;
    for(var i=0;i<value.length;i++) {
      var code=value.charCodeAt(i);
      if(code>=0xd800&&code<=0xdbff) {
        var low=value.charCodeAt(++i);
        if(!(low>=0xdc00&&low<=0xdfff))throw Error('The provider returned invalid text.');
        size+=4;
      } else if(code>=0xdc00&&code<=0xdfff)throw Error('The provider returned invalid text.');
      else size+=code<0x80?1:code<0x800?2:3;
    }
    return size;
  }
  function text(value,max) {
    if(typeof value!=='string'||!value.trim()||bytes(value)>max||/[\u0000-\u001f\u007f-\u009f]/.test(value))
      throw Error('The provider returned invalid game information.');
    return value;
  }
  function optional(value,key,max) { return value[key]==null?null:text(value[key],max); }
  function number(value,key,min,max) {
    var n=value[key];if(n==null)return null;
    if(!Number.isInteger(n)||n<min||n>max)throw Error('The provider returned invalid game counts.');
    return n;
  }
  function numeric(value) { return typeof value==='string'&&/^[0-9]{1,20}$/.test(value); }
  function list(value,max) {
    if(!Array.isArray(value)||value.length>max)throw Error('The provider returned too many game records.');
    return value;
  }
  function same(left,right,fields) {
    return record(left)&&record(right)&&fields.every(function(key){return (left[key]==null?null:left[key])===(right[key]==null?null:right[key]);});
  }
  function presentation(detail,expected,now) {
    if(!record(detail)||detail.schema!==1||detail.provider!=='ESPN'||!record(expected)||!PATHS[expected.league]||
       detail.league!==expected.league)throw Error('The provider returned a different Sports feed.');
    var event=detail.event,league=detail.league,sport=SPORTS[league],rows=[],offers=[];
    if(!record(event)||event.league!==league||!numeric(event.id)||event.id!==expected.id||
       !record(event.home)||!record(event.away)||!numeric(event.home.id)||!numeric(event.away.id)||
       event.home.id===event.away.id||event.home.id!==expected.homeId||event.away.id!==expected.awayId||
       !record(event.status))throw Error('The provider returned a different game or team.');
    var home=text(event.home.name,256),away=text(event.away.name,256),plays=list(event.plays,1000),stats=list(event.stats,50);
    function team(id) { if(id===event.home.id)return home;if(id===event.away.id)return away;throw Error('The provider returned a different team.'); }
    var eventPhase=['pre','in','post'].indexOf(event.status.state)>=0?event.status.state:'unknown';
    var updatedAt=text(detail.fetchedAt,64),time=Date.parse(updatedAt),clock=now==null?Date.now():now;
    if(!Number.isFinite(time)||!Number.isFinite(clock)||time>clock+30000)throw Error('The provider returned an invalid update time.');
    if(detail.stale!=null&&typeof detail.stale!=='boolean')throw Error('The provider returned invalid freshness information.');
    var stale=detail.stale===true||clock-time>120000;
    var capability=detail.capability;
    if(capability!=null) {
      if(!record(capability)||capability.providerId!=='espn'||capability.competition!==league||capability.sport!==sport||
         capability.scoreboard!==true||capability.details!==true||capability.standings!==true||
         capability.playByPlay!=='whenProvided'||capability.dataAuthorization!=='operatorEvidenceRequired'||
         capability.termsUrl!=='https://disneytermsofuse.com/english/')throw Error('The provider returned a different competition capability.');
    }
    var progression=detail.progression;
    if(progression!=null&&!record(progression))throw Error('Invalid reported game progression.');
    if(progression&&progression.periods!=null)list(progression.periods,50).forEach(function(period,index) {
      if(!record(period))throw Error('Invalid reported period.');
      rows.push(['Period '+(index+1),away+': '+(optional(period,'away',64)||'Not reported')+' · '+home+': '+(optional(period,'home',64)||'Not reported')]);
    });
    var football=progression&&progression.football;
    if(football!=null) {
      if(!record(football)||sport!=='football'||eventPhase!=='in')throw Error('The provider returned non-current football state.');
      rows.push(['Possession',team(football.possessionTeamId)],['Down and distance',text(football.downAndDistance,256)]);
      var ball=number(football,'yardsToEndzone',0,100);if(ball!=null)rows.push(['Ball',ball+' yards to the end zone']);
      if(football.firstDown!=null) {
        if(!record(football.firstDown))throw Error('Invalid reported first down.');
        var gain=number(football.firstDown,'yardsToGain',0,100),line=number(football.firstDown,'yardsToEndzone',0,100);
        if(gain!=null&&line!=null)rows.push(['First-down line',gain+' yards to gain · '+line+' yards to the end zone']);
      }
    }
    var state=progression&&progression.state;
    if(state!=null) {
      if(!record(state)||state.sport!==sport||state.phase!==eventPhase)throw Error('The provider returned inconsistent game state.');
      rows.push(['Game state',({pre:'Before the game',in:'In progress',post:'Completed',unknown:'Not reported'})[state.phase]]);
      var period=number(event.status,'period',0,50),displayClock=event.status.clock===''?null:optional(event.status,'clock',64);
      if(period!=null)rows.push(['Current period',String(period)]);
      if(displayClock!=null)rows.push(['Clock',displayClock]);
      if(state.possessionTeamId!=null) {
        if(state.phase!=='in')throw Error('Possession is not current outside a live game.');
        var name=team(state.possessionTeamId);
        if(football&&football.possessionTeamId!==state.possessionTeamId)throw Error('The provider returned conflicting possession.');
        if(!football)rows.push(['Possession',name]);
      }
      var latest=state.latestPlay;
      if(latest!=null) {
        if(!numeric(latest.id)||typeof latest.scoring!=='boolean'||!same(latest,plays[plays.length-1],PLAY_FIELDS))
          throw Error('The reported latest play differs from this event.');
        if(latest.teamId!=null)team(latest.teamId);
        number(latest,'period',0,50);optional(latest,'clock',64);optional(latest,'homeScore',64);optional(latest,'awayScore',64);
        rows.push(['Latest reported play',text(latest.text,2048)]);
      }
      if(state.metrics!=null)list(state.metrics,6).forEach(function(metric) {
        if(!record(metric)||!stats.some(function(stat){return same(metric,stat,['name','label','home','away']);}))
          throw Error('The reported metric differs from this event.');
        text(metric.name,256);var label=text(metric.label,512),a=optional(metric,'away',512),h=optional(metric,'home',512);
        if(a!=null||h!=null)rows.push([label,away+': '+(a==null?'Not reported':a)+' · '+home+': '+(h==null?'Not reported':h)]);
      });
      var baseball=state.baseball;
      if(baseball!=null) {
        if(!record(baseball)||sport!=='baseball'||!numeric(baseball.playId)||latest==null||baseball.playId!==latest.id)
          throw Error('The reported baseball counts belong to a different play.');
        var inning=number(baseball,'inning',1,50),half=optional(baseball,'half',16);
        if(half!=null&&half!=='top'&&half!=='bottom')throw Error('Invalid reported inning.');
        if(inning!=null||half!=null)rows.push(['Inning',[(half==null?null:half.charAt(0).toUpperCase()+half.slice(1)),inning].filter(function(x){return x!=null;}).join(' ')]);
        [['balls','Balls',4],['strikes','Strikes',3],['outs','Outs',3]].forEach(function(row){var n=number(baseball,row[0],0,row[2]);if(n!=null)rows.push([row[1],String(n)]);});
        [['onFirst','First base'],['onSecond','Second base'],['onThird','Third base']].forEach(function(row){
          if(baseball[row[0]]!=null){if(typeof baseball[row[0]]!=='boolean')throw Error('Invalid reported base state.');rows.push([row[1],baseball[row[0]]?'Occupied':'Empty']);}
        });
      }
    }
    var observedAt=null,coverage=detail.coverage;
    if(coverage!=null) {
      var selected=coverage.event;
      if(!record(coverage)||!record(selected)||selected.providerId!=='espn'||selected.league!==league||
         selected.id!==event.id||selected.homeId!==event.home.id||selected.awayId!==event.away.id||
         coverage.sourceUrl!=='https://site.api.espn.com/apis/site/v2/sports/'+PATHS[league]+'/summary?event='+event.id)
        throw Error('The coverage belongs to a different game.');
      observedAt=text(coverage.observedAt,64);
      if(!Number.isFinite(Date.parse(observedAt))||Date.parse(observedAt)>clock+30000)throw Error('Invalid coverage observation.');
      var link='https://www.espn.com/'+(sport==='soccer'?'soccer/match':league+'/game')+'/_/gameId/'+event.id,seen={};
      list(coverage.offers,32).forEach(function(offer) {
        if(!record(offer)||offer.sourceUrl!==link||offer.territory!=='unverified'||offer.carriage!=='providerListing'||
           offer.entitlement!=='unknown'||offer.playback!=='sourceOnly'||['television','radio','online','unknown'].indexOf(offer.medium)<0)
          throw Error('Invalid provider coverage listing.');
        var key=text(offer.id,256);if(seen[key])throw Error('Repeated provider coverage listing.');seen[key]=true;
        var country=optional(offer,'reportedCountry',2);if(country!=null&&!/^[A-Z]{2}$/.test(country))throw Error('Invalid reported region.');
        var note=[optional(offer,'market',64),country==null?null:'Reported region: '+country,optional(offer,'language',16),'Access and territory unverified'].filter(Boolean).join(' · ');
        offers.push({id:key,broadcaster:text(offer.broadcaster,160),medium:offer.medium,note:note,url:link});
      });
    }
    return {rows:rows,offers:offers,observedAt:observedAt,updatedAt:updatedAt,stale:stale,phase:eventPhase,
      freshness:stale?'Saved provider response — refresh for current state.':'Updated from ESPN · '+updatedAt};
  }
  return {presentation:presentation};
}));

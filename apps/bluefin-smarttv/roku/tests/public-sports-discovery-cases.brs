' Load with source/public-policy.brs and source/sports-discovery-policy.brs.
' Normalized synthetic fixtures only. The runner performs no HTTP or account actions.
function RunPublicDiscoveryCases() as Object
    result={passed:0,failures:[]}
    cup={operation:"publicSportsCompetition",competitionId:"espn:soccer:eng.league_cup",date:"2026-11-30"}
    pG3Check(result,pG3Request(cup),"reported competition underscore accepted")
    pG3Check(result,pG3Key(cup.competitionId).path="soccer/eng.league_cup","competition source path retains exact underscore")
    pG3Check(result,not pG3Request({operation:"publicSportsDirectory",sport:"soc_cer"}),"sport underscore rejected")
    pG3Check(result,pG3Key("espn:soccer:_cup")=invalid,"competition starts with alphanumeric")
    input=pG3TestInput()
    pG3Check(result,pG3Request(input),"exact detailed selection")
    leagueCup={operation:"publicSportsCompetition",competitionId:"espn:soccer:eng.league_cup",date:"2026-11-30"}
    pG3Check(result,pG3Request(leagueCup),"publisher league cup competition key")
    leagueCupKey=pG3Key(leagueCup.competitionId)
    sourcePathMatches=false
    if leagueCupKey<>invalid then sourcePathMatches=leagueCupKey.path="soccer/eng.league_cup"
    pG3Check(result,sourcePathMatches,"league cup source path stays exact")
    pG3Check(result,not pG3Request({operation:"publicSportsDirectory",sport:"soc_cer"}),"underscore is not a sport token")
    pG3Check(result,pG3Key("espn:soccer:eng..league_cup")=invalid,"competition traversal stays invalid")
    changed=pG3TestInput(): changed.token="private"
    pG3Check(result,not pG3Request(changed),"private request fields rejected")
    changed=pG3TestInput(): changed.participantIds=["2","1"]
    pG3Check(result,pG3Page(pG3TestFixture(),changed)=invalid,"ordered pair is exact")
    data=pG3TestFixture()
    pG3Check(result,pG3Page(data,input)<>invalid,"complete summary and event coverage")
    data.identity.eventId="402"
    pG3Check(result,pG3Page(data,input)=invalid,"different parent event rejected")
    for each field in ["id","text","clock","homeScore","awayScore","teamId"]
        data=pG3TestFixture(): data.contest.reportedState.latestPlay[field]="99"
        pG3Check(result,pG3Page(data,input)=invalid,"substituted latest "+field)
    end for
    data=pG3TestFixture(): data.contest.reportedState.Delete("latestPlay")
    pG3Check(result,pG3Page(data,input)<>invalid,"optional reported latest play")
    data=pG3TestFixture(): data.contest.reportedState.phase="post"
    pG3Check(result,pG3Page(data,input)=invalid,"phase matches current contest")
    data=pG3TestFixture(): data.contest.status.state="post": data.contest.reportedState.phase="post"
    pG3Check(result,pG3Page(data,input)=invalid,"non-live possession rejected")
    data=pG3TestFixture(): data.contest.football.firstDown.yardsToEndzone=49
    pG3Check(result,pG3Page(data,input)=invalid,"line to gain uses exact arithmetic")
    data=pG3TestFixture(): data.contest.drives.Push(ParseJson(FormatJson(data.contest.drives[0]))): data.contest.drives[1].id="801"
    pG3Check(result,pG3Page(data,input)=invalid,"drive play cannot belong to two drives")
    data=pG3TestFixture(): data.coverage.offers[0].sourceUrl="https://www.espn.com/nfl/game/_/gameId/402"
    pG3Check(result,pG3Page(data,input)=invalid,"listing stays on parent event")
    data=pG3TestFixture(): data.contest.stats[0].home="xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"
    pG3Check(result,pG3Page(data,input)<>invalid,"full normalized statistic bound")
    person={id:"roster-a",kind:"roster",name:"Actual pair",score:"2",members:[{id:"athlete-a",name:"First athlete"},{name:"No verified ID"}],metrics:[],segments:[{period:1,label:"Set 1",value:"6",children:[{label:"Tiebreak",value:"7",children:[]}]}]}
    pG3Check(result,pG3Participant(person),"typed roster with nested segments")
    person.members[1].id="https://wrong"
    pG3Check(result,not pG3Participant(person),"member identity is never a URL")
    window=pG3Window()
    for index=0 to 4
        point=window.known[index]
        page=pG3TestPage(index*20,20,120,"cursor-"+(index+1).ToStr())
        pG3Check(result,pG3Accept(window,point,page)="","forward page "+index.ToStr())
    end for
    pG3Check(result,window.pages.Count()=4 and window.pages[0].index=1,"resident pages are bounded")
    first=window.known[0]
    pG3Check(result,pG3Accept(window,first,pG3TestPage(0,20,120,"renewed"))="","backfill renews continuation")
    pG3Check(result,window.known[1].cursor="renewed" and not window.known[2].valid,"dependent tokens retired, geometry retained")
    pG3Check(result,window.known[3].start=60 and pG3Point(window,3).index=1,"later cursor rehydrates from closest valid predecessor")
    point=window.known[1]
    bad=pG3TestPage(20,20,120,"next")
    bad.items[0].id="different"
    previousSignature=window.known[1].identities
    pG3Check(result,pG3Accept(window,point,bad)<>"","changed identities require Refresh")
    pG3Check(result,window.known[1].identities=previousSignature,"failed backfill retains saved signature")
    empty=pG3Window()
    for index=0 to 4
        pG3Check(result,pG3Accept(empty,empty.known[index],{items:[],total:1,nextCursor:"empty-"+(index+1).ToStr()})="","empty continuation "+index.ToStr())
    end for
    pG3Check(result,pG3Point(empty,5).cursor="empty-5","explicit continuation resumes after five empty pages")
    pG3Check(result,pG3Accept(empty,empty.known[5],pG3TestPage(0,1,1,invalid))="","sixth page remains reachable")
    prefs={following:["espn:nfl:team:1"],discoveryTargets:[]}
    target={competitionId:"espn:football:nfl",participantKind:"team",participantId:"1"}
    pG3Check(result,pG3Followed(prefs,target),"legacy follow is authoritative")
    pG3Check(result,pG3Toggle(prefs,target) and prefs.following.Count()=0,"typed unfollow updates legacy key")
    target={competitionId:"espn:tennis:atp",participantKind:"roster",participantId:"roster-a"}
    pG3Check(result,pG3Toggle(prefs,target) and pG3Followed(prefs,target),"canonical roster following")
    for index=1 to 255
        pG3Toggle(prefs,{competitionId:"espn:tennis:atp",participantKind:"athlete",participantId:index.ToStr()})
    end for
    pG3Check(result,not pG3Toggle(prefs,{competitionId:"espn:golf:pga",participantKind:"athlete",participantId:"extra"}),"combined following bound")
    pG3RefreshCases(result)
    pG3FollowSaveCases(result)
    pG3NameRetryCases(result)
    pG3DateCases(result)
    pG3ReplayCases(result)
    return result
end function
function pG3TestInput() as Object
    return ParseJson("{""operation"":""publicSportsContest"",""competitionId"":""espn:football:nfl"",""date"":""2026-11-30"",""eventId"":""401"",""contestId"":""401"",""participantIds"":[""1"",""2""],""detail"":true}")
end function
function pG3TestFixture() as Object
    return ParseJson("{""schema"":1,""provider"":""ESPN"",""fetchedAt"":""2026-11-30T12:00:00Z"",""stale"":false,""availability"":""ready"",""sourceUrl"":""https://site.api.espn.com/apis/site/v2/sports/football/nfl/summary?event=401"",""dataAuthorization"":""operatorEvidenceRequired"",""competition"":{""id"":""espn:football:nfl"",""providerId"":""espn"",""sport"":""football"",""slug"":""nfl"",""name"":""National Football League"",""nameStatus"":""publisherName"",""sourceUrl"":""https://sports.core.api.espn.com/v2/sports/football/leagues/nfl?lang=en&region=us"",""dataAuthorization"":""operatorEvidenceRequired""},""date"":""2026-11-30"",""event"":{""id"":""401"",""kind"":""teamMatch"",""name"":""Selected event"",""status"":{""state"":""in""},""contestCount"":1,""participantCount"":2,""participants"":[],""sourceUrl"":""https://www.espn.com/nfl/game/_/gameId/401""},""contest"":{""id"":""401"",""kind"":""teamMatch"",""name"":""Selected game"",""status"":{""state"":""in"",""period"":2,""clock"":""08:42""},""participantCount"":2,""participants"":[{""id"":""1"",""kind"":""team"",""name"":""Team 1"",""side"":""home"",""score"":""7"",""segments"":[],""metrics"":[],""members"":[]},{""id"":""2"",""kind"":""team"",""name"":""Team 2"",""side"":""away"",""score"":""3"",""segments"":[],""metrics"":[],""members"":[]}],""state"":{},""stats"":[{""name"":""yards"",""label"":""Total yards"",""home"":""120"",""away"":""93""}],""plays"":[{""id"":""9001"",""text"":""Reported scoring play."",""period"":2,""clock"":""08:42"",""homeScore"":""7"",""awayScore"":""3"",""scoring"":true,""teamId"":""1""}],""latestPlay"":{""id"":""9001"",""text"":""Reported scoring play."",""period"":2,""clock"":""08:42"",""homeScore"":""7"",""awayScore"":""3"",""scoring"":true,""teamId"":""1""},""reportedState"":{""sport"":""football"",""phase"":""in"",""possessionTeamId"":""1"",""metrics"":[],""latestPlay"":{""id"":""9001"",""text"":""Reported scoring play."",""period"":2,""clock"":""08:42"",""homeScore"":""7"",""awayScore"":""3"",""scoring"":true,""teamId"":""1""}},""football"":{""possessionTeamId"":""1"",""yardsToEndzone"":60,""downAndDistance"":""2nd & 10"",""firstDown"":{""yardsToGain"":10,""yardsToEndzone"":50}},""drives"":[{""id"":""800"",""description"":""Reported drive"",""result"":""Touchdown"",""scoring"":true,""teamId"":""1"",""playIds"":[""9001""]}],""detailCapabilities"":{""summary"":true,""source"":""summary"",""stats"":""available"",""plays"":""available"",""state"":""available""}},""identity"":{""providerId"":""espn"",""competitionId"":""espn:football:nfl"",""eventId"":""401"",""contestId"":""401"",""participantIds"":[""1"",""2""]},""coverage"":{""event"":{""providerId"":""espn"",""competitionId"":""espn:football:nfl"",""eventId"":""401""},""scope"":""event"",""observedAt"":""2026-11-30T12:00:00Z"",""playback"":""sourceOnly"",""offers"":[{""id"":""espn-listing-a"",""broadcaster"":""Reported channel"",""medium"":""television"",""territory"":""unverified"",""carriage"":""providerListing"",""entitlement"":""unknown"",""playback"":""sourceOnly"",""sourceUrl"":""https://www.espn.com/nfl/game/_/gameId/401""}]},""nextCursor"":null}")
end function
function pG3TestPage(start as Integer, count as Integer, total as Integer, cursor as Dynamic) as Object
    items=[]
    for index=start to start+count-1
        items.Push({id:index.ToStr()})
    end for
    return {items:items,total:total,nextCursor:cursor}
end function
sub pG3Check(result as Object, value as Boolean, label as String)
    if value then result.passed=result.passed+1 else result.failures.Push(label)
end sub

sub pG3RefreshCases(result as Object)
    view={window:pG3Window(),candidate:pG3Window(),last:{name:"accepted"},detail:{name:"accepted summary"},retry:invalid,error:"",more:false}
    accepted=pG3TestPage(10,1,1,invalid)
    pG3Check(result,pG3Accept(view.window,view.window.known[0],accepted)="","refresh fixture installs an accepted result")

    empty={items:[],total:1,nextCursor:"next"}
    readWindow=pG3ReadWindow(view)
    pG3Check(result,pG3Accept(readWindow,readWindow.known[0],empty)="","empty candidate can continue")
    pG3Check(result,not pG3CommitRefresh(view,empty),"empty candidate does not publish")
    failedPoint={index:1,start:0,cursor:"substituted",valid:true}
    pG3Check(result,pG3Accept(readWindow,failedPoint,pG3TestPage(20,1,1,invalid))<>"","bad candidate continuation fails validation")
    pG3Check(result,view.window.pages[0].page.items[0].id="10" and view.detail.name="accepted summary","failed candidate preserves accepted page and summary")

    view.error="temporary": view.retry={target:1,point:readWindow.known[1]}: view.more=true
    pG3DiscardRefresh(view)
    pG3Check(result,view.candidate=invalid and view.retry=invalid and not view.more,"cancel retires the candidate and its retry")
    pG3Check(result,not pG3CommitRefresh(view,pG3TestPage(20,1,1,invalid)),"retired candidate cannot publish")
    pG3Check(result,view.window.pages[0].page.items[0].id="10" and view.last.name="accepted","cancel preserves the accepted result")

    view.candidate=pG3Window()
    input={operation:"publicSportsDirectory"}
    data={schema:1,provider:"ESPN",kind:"sports",availability:"empty",stale:false,items:[],total:0,nextCursor:invalid,
        sourceUrl:"https://sports.core.api.espn.com/v2/sports?limit=20&page=1",dataAuthorization:"operatorEvidenceRequired",fetchedAt:"2026-11-30T12:00:00Z"}
    empty=pG3Page(data,input)
    pG3Check(result,empty<>invalid,"terminal empty response validates")
    if empty<>invalid
        readWindow=pG3ReadWindow(view)
        pG3Check(result,pG3Accept(readWindow,readWindow.known[0],empty)="","terminal empty response enters the candidate")
        pG3Check(result,pG3CommitRefresh(view,empty) and view.candidate=invalid,"validated terminal empty candidate publishes atomically")
        pG3Check(result,view.window.pages.Count()=0 and view.window.total=0,"terminal empty replaces accepted rows with the renderable empty state")
    end if

    view.candidate=pG3Window()
    pG3Check(result,not pG3CommitRefresh(view,{items:[],total:1,nextCursor:invalid}),"terminal empty cannot omit reported rows")
    page=pG3TestPage(20,1,1,invalid)
    readWindow=pG3ReadWindow(view)
    pG3Check(result,pG3Accept(readWindow,readWindow.known[0],page)="","validated replacement enters the candidate")
    pG3Check(result,pG3CommitRefresh(view,page) and view.candidate=invalid,"nonempty candidate publishes atomically")
    pG3Check(result,view.window.pages[0].page.items[0].id="20" and view.detail.name="accepted summary","publish replaces pages and retains matching summary")
end sub

sub pG3FollowSaveCases(result as Object)
    prefs=pDefaults()
    original=FormatJson(prefs)
    target={competitionId:"espn:tennis:atp",participantKind:"athlete",participantId:"athlete-a"}
    registry=pG3TestRegistry(original,true,false)
    saved=pG3SaveFollow(prefs,target,registry)
    pG3Check(result,saved.error<>"" and saved.raw=invalid and not pG3Followed(saved.preferences,target),"write failure surfaces and keeps old selection")
    pG3Check(result,registry.durable=original and registry.flushCount=0,"write failure does not flush a candidate")

    registry=pG3TestRegistry(original,false,true)
    saved=pG3SaveFollow(prefs,target,registry)
    pG3Check(result,saved.error<>"" and not pG3Followed(saved.preferences,target),"flush failure keeps old selection")
    pG3Check(result,registry.staged=original and registry.durable=original and registry.flushCount=2,"failed flush restores prior stored bytes")

    registry=pG3TestRegistry(invalid,false,true)
    saved=pG3SaveFollow(prefs,target,registry)
    pG3Check(result,saved.error<>"" and saved.raw=invalid and not pG3Followed(saved.preferences,target),"first-save flush failure keeps the old selection")
    pG3Check(result,not registry.Exists("preferences.v1") and registry.durable=invalid and registry.flushCount=2,"first-save rollback deletes and flushes the staged key")
    retry=pG3SaveFollow(prefs,target,registry)
    pG3Check(result,retry.error="" and registry.durable=retry.raw and pG3Followed(retry.preferences,target),"retry after first-save rollback persists the follow")

    registry=pG3TestRegistry(original,false,false)
    saved=pG3SaveFollow(prefs,target,registry)
    pG3Check(result,saved.error="" and registry.durable=saved.raw and pG3Followed(saved.preferences,target),"publish follows only after successful flush")
    pG3Check(result,FormatJson(prefs)=original,"candidate never mutates the caller's accepted preferences")
end sub
function pG3TestRegistry(raw as Dynamic, rejectWrite as Boolean, rejectFlush as Boolean) as Object
    return {staged:raw,durable:raw,writeFailed:rejectWrite,flushFailed:rejectFlush,flushCount:0,
        exists:pG3RegistryExists,read:pG3RegistryRead,write:pG3RegistryWrite,delete:pG3RegistryDelete,flush:pG3RegistryFlush}
end function
function pG3RegistryExists(key as String) as Boolean
    return key="preferences.v1" and m.staged<>invalid
end function
function pG3RegistryRead(key as String) as String
    if m.exists(key) then return m.staged
    return ""
end function
function pG3RegistryWrite(key as String, value as String) as Boolean
    if key<>"preferences.v1" or m.writeFailed then return false
    m.staged=value
    return true
end function
function pG3RegistryDelete(key as String) as Boolean
    if not m.Exists(key) then return false
    m.staged=invalid
    return true
end function
function pG3RegistryFlush() as Boolean
    m.flushCount=m.flushCount+1
    if m.flushFailed
        m.flushFailed=false
        return false
    end if
    m.durable=m.staged
    return true
end function

sub pG3NameRetryCases(result as Object)
    pG3Check(result,pG3CanHydrate(invalid,100,100),"new focused key may hydrate")
    first=pG3NameRecord(invalid,invalid,100)
    pG3Check(result,not pG3CanHydrate(first,129,0),"failed focused key has a cooldown")
    pG3Check(result,not pG3CanHydrate(first,130,150),"shared provider backoff wins over the per-key cooldown")
    pG3Check(result,pG3CanHydrate(first,150,150),"refocused key can retry after both cooldowns")
    second=pG3NameRecord(first,invalid,150)
    third=pG3NameRecord(second,invalid,180)
    pG3Check(result,not pG3CanHydrate(third,10000,0),"automatic name attempts capped at three per cache entry")
    saved=pG3NameRecord(second,"Publisher name",151)
    pG3Check(result,saved.name="Publisher name" and not pG3CanHydrate(saved,10000,0),"verified name is retained without further lookups")
end sub

sub pG3DateCases(result as Object)
    pG3Check(result,pG3Date("1900-01-01") and pG3Date("2200-12-31"),"Gregorian range includes both endpoints")
    pG3Check(result,pG3Date("2000-02-29") and pG3Date("2028-02-29"),"real leap days are accepted")
    for each badDate in ["1900-02-29","2100-02-29","2026-02-30","2026-04-31","2026-01-00","2026-13-01","1899-12-31","2201-01-01","2026-1-01"]
        changed=pG3TestInput(): changed.date=badDate
        pG3Check(result,not pG3Request(changed),"reject impossible date before a new window "+badDate)
    end for
end sub

sub pG3ReplayCases(result as Object)
    window=pG3Window()
    for i=0 to 3
        page=pG3TestPage(i*20,20,120,"old-"+(i+1).ToStr())
        pG3Check(result,pG3Accept(window,window.known[i],page)="","replay fixture keeps marker "+i.ToStr())
    end for
    pG3Check(result,pG3Accept(window,window.known[0],pG3TestPage(0,20,120,"renewed"))="","renew baseline continuation")
    failed=pG3ReadPlan(window,3,invalid)
    pG3Check(result,failed.target=3 and failed.point.index=1 and failed.point.cursor="renewed","later destination downloads an earlier predecessor")
    retry=pG3ReadPlan(window,failed.target,failed)
    pG3Check(result,retry.target=3 and retry.point.index=1 and retry.point.cursor="renewed","retry keeps the failed predecessor and requested destination")
    page=pG3TestPage(20,20,120,"recovered")
    pG3Check(result,pG3Accept(window,retry.point,page)="","exact nonempty predecessor rehydrates the next marker")
    destination=pG3NextTarget(retry,page)
    pG3Check(result,destination=3,"nonempty predecessor retry continues to original destination")
    pG3Check(result,pG3NextTarget(retry,{items:[],nextCursor:"another"})=3,"empty predecessor does not overwrite the intended destination")
    following=pG3ReadPlan(window,destination,invalid)
    pG3Check(result,following.target=3 and following.point.index=2 and following.point.cursor="recovered","next leg retains original destination through rehydration")
    pG3Check(result,pG3Accept(window,window.known[0],pG3TestPage(0,20,120,"renewed-again"))="","second renewal retires old failed cursor")
    retry=pG3ReadPlan(window,failed.target,failed)
    pG3Check(result,retry.target=3 and retry.point.cursor="renewed-again","retry avoids a superseded cursor")
end sub

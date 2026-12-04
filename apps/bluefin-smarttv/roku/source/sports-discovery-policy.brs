' Validation of normalized Rust discovery results. No provider HTTP or media authority.
function pG3Text(v as Dynamic, limit as Integer) as Boolean
    if not pString(v,limit) then return false
    if Len(v)=0 or CreateObject("roRegex","[[:cntrl:]]","").IsMatch(v) then return false
    bytes=CreateObject("roByteArray"): bytes.FromAsciiString(v)
    return bytes.Count()<=limit
end function
function pG3Optional(v as Dynamic, limit as Integer) as Boolean
    return v=invalid or pG3Text(v,limit)
end function
function pG3Int(v as Dynamic, low as Integer, high as Integer) as Boolean
    if not pHas(["Integer","roInt","LongInteger","roLongInteger","Float","roFloat","Double","roDouble"],Type(v)) then return false
    return v>=low and v<=high and v=Int(v)
end function
function pG3Bool(v as Dynamic) as Boolean
    return Type(v)="Boolean" or Type(v)="roBoolean"
end function
function pG3Keys(v as Dynamic, keys as Object) as Boolean
    if Type(v)<>"roAssociativeArray" then return false
    for each key in v
        if not pHas(keys,key) then return false
    end for
    return true
end function
function pG3Slug(v as Dynamic, dotted as Boolean) as Boolean
    if not pG3Text(v,64) then return false
    rule="^[a-z0-9][a-z0-9-]*$"
    if dotted then rule="^[a-z0-9][a-z0-9._-]*$"
    return CreateObject("roRegex",rule,"").IsMatch(v) and Instr(1,v,"..")=0 and Right(v,1)<>"."
end function
function pG3Id(v as Dynamic) as Boolean
    if not pG3Text(v,64) then return false
    return CreateObject("roRegex","^[A-Za-z0-9_-]+$","").IsMatch(v)
end function
function pG3Numeric(v as Dynamic) as Boolean
    if not pG3Text(v,20) then return false
    return CreateObject("roRegex","^[0-9]+$","").IsMatch(v)
end function
function pG3Key(v as Dynamic) as Dynamic
    if not pG3Text(v,134) then return invalid
    pieces=v.Split(":")
    if pieces.Count()<>3 then return invalid
    if pieces[0]<>"espn" or not pG3Slug(pieces[1],false) or not pG3Slug(pieces[2],true) then return invalid
    return {id:v,sport:pieces[1],slug:pieces[2],path:pieces[1]+"/"+pieces[2]}
end function
function pG3Cursor(v as Dynamic) as Boolean
    if v=invalid then return true
    return pG3Text(v,1024) and CreateObject("roRegex","^[A-Za-z0-9_-]+$","").IsMatch(v)
end function
function pG3Date(value as Dynamic) as Boolean
    if not pG3Text(value,10) then return false
    if not CreateObject("roRegex","^[0-9]{4}-[0-9]{2}-[0-9]{2}$","").IsMatch(value) then return false
    year=Int(Val(Left(value,4)))
    month=Int(Val(Mid(value,6,2)))
    day=Int(Val(Right(value,2)))
    if year<1900 or year>2200 or month<1 or month>12 then return false
    days=[31,28,31,30,31,30,31,31,30,31,30,31]
    maximum=days[month-1]
    if month=2 and (year mod 4)=0 and ((year mod 100)<>0 or (year mod 400)=0) then maximum=29
    return day>=1 and day<=maximum
end function
function pG3Request(v as Dynamic) as Boolean
    if not pG3Keys(v,["operation","sport","competitionId","date","eventId","contestId","participantIds","cursor","detail"]) then return false
    op=v.operation
    if not pHas(["publicSportsDirectory","publicSportsCompetitionInfo","publicSportsCompetition","publicSportsEventContests","publicSportsContest"],op) then return false
    fields=["operation","cursor"]
    if op="publicSportsDirectory"
        fields.Push("sport")
        if v.sport<>invalid
            if not pG3Slug(v.sport,false) then return false
        end if
    else
        fields.Push("competitionId")
        if pG3Key(v.competitionId)=invalid then return false
        if op="publicSportsCompetitionInfo"
            fields=["operation","competitionId"]
        else
            fields.Push("date")
            if not pG3Date(v.date) then return false
            if op<>"publicSportsCompetition"
                fields.Push("eventId")
                if not pG3Id(v.eventId) then return false
            end if
            if op="publicSportsContest"
                fields.Append(["contestId","participantIds","detail"])
                if not pG3Id(v.contestId) then return false
                if v.participantIds<>invalid
                    if Type(v.participantIds)<>"roArray" then return false
                    if v.participantIds.Count()<>2 then return false
                    if not pG3Id(v.participantIds[0]) or not pG3Id(v.participantIds[1]) or v.participantIds[0]=v.participantIds[1] then return false
                end if
                if v.detail<>invalid
                    if not pG3Bool(v.detail) then return false
                    if v.detail
                        key=pG3Key(v.competitionId)
                        if not pHas(["football","basketball","baseball","hockey","soccer"],key.sport) or not pG3Numeric(v.eventId) or v.eventId<>v.contestId then return false
                        if v.participantIds=invalid then return false
                        if not pG3Numeric(v.participantIds[0]) or not pG3Numeric(v.participantIds[1]) then return false
                    end if
                end if
            end if
        end if
    end if
    return pG3Keys(v,fields) and pG3Cursor(v.cursor) and Len(FormatJson(v))<=16384
end function
function pG3Source(v as Dynamic, input as Object) as Boolean
    if not pG3Text(v,1024) then return false
    if input.operation="publicSportsDirectory"
        prefix="https://sports.core.api.espn.com/v2/sports"
        if input.sport<>invalid then prefix+="/"+input.sport+"/leagues"
        prefix+="?limit=20&page="
        if Left(v,Len(prefix))<>prefix then return false
        suffix=Mid(v,Len(prefix)+1)
        if not CreateObject("roRegex","^[1-9][0-9]{0,4}$","").IsMatch(suffix) then return false
        return Val(suffix)<=5001
    end if
    key=pG3Key(input.competitionId)
    if key=invalid then return false
    if input.operation="publicSportsCompetitionInfo" then return v="https://sports.core.api.espn.com/v2/sports/"+key.sport+"/leagues/"+key.slug+"?lang=en&region=us"
    suffix="/scoreboard?dates="+input.date.Replace("-","")
    if input.detail=true then suffix="/summary?event="+input.contestId
    return v="https://site.api.espn.com/apis/site/v2/sports/"+key.path+suffix
end function
function pG3Competition(v as Dynamic, id as Dynamic) as Boolean
    if Type(v)<>"roAssociativeArray" then return false
    key=pG3Key(v.id)
    if key=invalid then return false
    if id<>invalid and v.id<>id then return false
    if v.providerId<>"espn" or v.sport<>key.sport or v.slug<>key.slug or v.dataAuthorization<>"operatorEvidenceRequired" then return false
    if not pG3Text(v.name,256) or not pHas(["publisherName","providerKey"],v.nameStatus) then return false
    return pG3Source(v.sourceUrl,{operation:"publicSportsCompetitionInfo",competitionId:v.id})
end function
function pG3Status(v as Dynamic) as Boolean
    if Type(v)<>"roAssociativeArray" then return false
    if not pHas(["pre","in","post","unknown"],v.state) or not pG3Optional(v.detail,512) or not pG3Optional(v.clock,64) then return false
    if v.period<>invalid and not pG3Int(v.period,0,10000) then return false
    return v.completed=invalid or pG3Bool(v.completed)
end function
function pG3Segments(values as Dynamic, depth as Integer, budget as Object) as Boolean
    if Type(values)<>"roArray" or depth>2 then return false
    for each item in values
        budget.count=budget.count+1
        if budget.count>256 or Type(item)<>"roAssociativeArray" then return false
        if not pG3Text(item.value,64) or not pG3Optional(item.label,128) or not pG3Optional(item.tiebreak,64) then return false
        if item.period<>invalid and not pG3Int(item.period,0,10000) then return false
        if item.winner<>invalid and not pG3Bool(item.winner) then return false
        if Type(item.children)<>"roArray" then return false
        if item.children.Count()>0
            if not pG3Segments(item.children,depth+1,budget) then return false
        end if
    end for
    return true
end function
function pG3Participant(v as Dynamic) as Boolean
    if Type(v)<>"roAssociativeArray" then return false
    if not pG3Id(v.id) or not pHas(["team","athlete","roster"],v.kind) or not pG3Text(v.name,256) then return false
    if not pG3Optional(v.score,64) or not pG3Optional(v.abbreviation,64) or not pG3Optional(v.shortName,256) then return false
    if v.side<>invalid and not pHas(["home","away"],v.side) then return false
    if v.order<>invalid and not pG3Int(v.order,0,10000) then return false
    if v.winner<>invalid and not pG3Bool(v.winner) then return false
    if Type(v.metrics)<>"roArray" or Type(v.members)<>"roArray" then return false
    if v.metrics.Count()>20 or v.members.Count()>4 then return false
    for each metric in v.metrics
        if Type(metric)<>"roAssociativeArray" then return false
        if not pG3Text(metric.name,128) or not pG3Text(metric.label,128) or not pG3Text(metric.value,128) then return false
    end for
    for each member in v.members
        if Type(member)<>"roAssociativeArray" then return false
        if not pG3Text(member.name,256) then return false
        if member.id<>invalid and not pG3Id(member.id) then return false
    end for
    return pG3Segments(v.segments,0,{count:0})
end function
function pG3Participants(values as Dynamic, limit as Integer) as Boolean
    if Type(values)<>"roArray" then return false
    if values.Count()>limit then return false
    seen={}
    for each entry in values
        if not pG3Participant(entry) then return false
        if seen.DoesExist(entry.id) then return false
        seen[entry.id]=true
    end for
    return true
end function
function pG3EventURL(v as Dynamic, id as String) as Boolean
    if not pG3Text(v,2048) then return false
    if v="https://www.espn.com/golf/leaderboard?tournamentId="+id then return true
    match=CreateObject("roRegex","^https://www[.]espn[.]com/[A-Za-z0-9/_-]+/(gameId|eventId|id)/([A-Za-z0-9_-]+)$","").Match(v)
    if match.Count()<>3 then return false
    return match[2]=id
end function
function pG3Event(v as Dynamic, expected as Dynamic) as Boolean
    if Type(v)<>"roAssociativeArray" then return false
    if not pG3Id(v.id) or not pG3Text(v.name,512) or not pHas(["teamMatch","athleteMatch","leaderboard","tournament","unsupported"],v.kind) then return false
    if expected<>invalid and v.id<>expected then return false
    if not pG3Status(v.status) or not pG3Int(v.contestCount,0,512) or not pG3Participants(v.participants,2) then return false
    if v.participantCount<>invalid and not pG3Int(v.participantCount,v.participants.Count(),512) then return false
    if v.sourceUrl<>invalid and not pG3EventURL(v.sourceUrl,v.id) then return false
    return pG3Optional(v.date,64) and pG3Optional(v.endDate,64)
end function
function pG3HasParticipant(v as Object, id as Dynamic) as Boolean
    if not pG3Id(id) then return false
    for each participant in v.participants
        if participant.id=id then return true
    end for
    return false
end function
function pG3Stat(v as Dynamic) as Boolean
    if Type(v)<>"roAssociativeArray" then return false
    return pG3Text(v.name,256) and pG3Text(v.label,512) and pG3Optional(v.home,512) and pG3Optional(v.away,512)
end function
function pG3SamePlay(a as Dynamic, b as Dynamic) as Boolean
    if a=invalid or b=invalid then return a=invalid and b=invalid
    if Type(a)<>"roAssociativeArray" or Type(b)<>"roAssociativeArray" then return false
    for each field in ["id","text","period","clock","homeScore","awayScore","scoring","teamId"]
        if FormatJson(a[field])<>FormatJson(b[field]) then return false
    end for
    return true
end function
function pG3Summary(v as Object, input as Object) as Boolean
    key=pG3Key(input.competitionId)
    cap=v.detailCapabilities
    if Type(cap)<>"roAssociativeArray" then return false
    if not pG3Bool(cap.summary) or not pHas(["scoreboard","summary"],cap.source) then return false
    for each flag in ["stats","state"]
        if not pHas(["available","notReported"],cap[flag]) then return false
    end for
    if not pHas(["available","notReported","unsupported"],cap.plays) then return false
    supported=v.kind="teamMatch" and input.eventId=v.id and pG3Numeric(v.id) and pHas(["football","basketball","baseball","hockey","soccer"],key.sport)
    if supported
        supported=v.participants.Count()=2
        if supported then supported=pG3Numeric(v.participants[0].id) and pG3Numeric(v.participants[1].id)
    end if
    if cap.summary and not supported then return false
    if cap.source="summary" and not cap.summary then return false
    if input.detail=true and cap.source<>"summary" then return false
    if Type(v.stats)<>"roArray" or Type(v.plays)<>"roArray" or Type(v.drives)<>"roArray" then return false
    if v.stats.Count()>50 or v.plays.Count()>1000 or v.drives.Count()>64 then return false
    for each stat in v.stats
        if not pG3Stat(stat) then return false
    end for
    seen={}
    lastPlay=invalid
    for each play in v.plays
        if Type(play)<>"roAssociativeArray" then return false
        if not pG3Numeric(play.id) or not pG3Text(play.text,2048) or not pG3Bool(play.scoring) then return false
        if seen.DoesExist(play.id) then return false
        seen[play.id]=true
        if play.period<>invalid and not pG3Int(play.period,0,50) then return false
        if not pG3Optional(play.clock,64) or not pG3Optional(play.homeScore,64) or not pG3Optional(play.awayScore,64) then return false
        if play.teamId<>invalid and not pG3HasParticipant(v,play.teamId) then return false
        lastPlay=play
    end for
    if not pG3SamePlay(v.latestPlay,lastPlay) then return false
    state=v.reportedState
    if state<>invalid
        if Type(state)<>"roAssociativeArray" then return false
        if state.sport<>key.sport or state.phase<>v.status.state then return false
        if state.possessionTeamId<>invalid
            if v.status.state<>"in" or not pG3HasParticipant(v,state.possessionTeamId) then return false
        end if
        if state.latestPlay<>invalid and not pG3SamePlay(state.latestPlay,lastPlay) then return false
        if Type(state.metrics)<>"roArray" then return false
        if state.metrics.Count()>6 then return false
        for each metric in state.metrics
            if not pG3Stat(metric) then return false
        end for
        b=state.baseball
        if b<>invalid
            if Type(b)<>"roAssociativeArray" or key.sport<>"baseball" or lastPlay=invalid then return false
            if b.playId<>lastPlay.id then return false
            if b.inning<>invalid and not pG3Int(b.inning,1,50) then return false
            if b.half<>invalid and not pHas(["top","bottom"],b.half) then return false
            for each field in ["balls","strikes","outs"]
                maximum=3
                if field="balls" then maximum=4
                if b[field]<>invalid and not pG3Int(b[field],0,maximum) then return false
            end for
            for each field in ["onFirst","onSecond","onThird"]
                if b[field]<>invalid and not pG3Bool(b[field]) then return false
            end for
        end if
    end if
    field=v.football
    if field<>invalid
        if Type(field)<>"roAssociativeArray" or key.sport<>"football" or v.status.state<>"in" then return false
        if not pG3HasParticipant(v,field.possessionTeamId) or not pG3Int(field.yardsToEndzone,0,100) or not pG3Text(field.downAndDistance,128) then return false
        line=field.firstDown
        if line<>invalid
            if Type(line)<>"roAssociativeArray" then return false
            if not pG3Int(line.yardsToGain,1,field.yardsToEndzone) or not pG3Int(line.yardsToEndzone,0,100) then return false
            if line.yardsToEndzone<>field.yardsToEndzone-line.yardsToGain then return false
        end if
    end if
    owned={}: driveIds={}
    for each drive in v.drives
        if Type(drive)<>"roAssociativeArray" or key.sport<>"football" then return false
        if not pG3Numeric(drive.id) or driveIds.DoesExist(drive.id) then return false
        driveIds[drive.id]=true
        if not pG3Optional(drive.description,240) or not pG3Optional(drive.result,64) then return false
        if drive.teamId<>invalid and not pG3HasParticipant(v,drive.teamId) then return false
        if drive.scoring<>invalid and not pG3Bool(drive.scoring) then return false
        if Type(drive.playIds)<>"roArray" then return false
        if drive.playIds.Count()>1000 then return false
        for each id in drive.playIds
            if not pG3Numeric(id) then return false
            if not seen.DoesExist(id) or owned.DoesExist(id) then return false
            owned[id]=true
        end for
    end for
    return true
end function
function pG3Contest(v as Dynamic, input as Object, full as Boolean) as Boolean
    if Type(v)<>"roAssociativeArray" then return false
    if not pG3Id(v.id) or not pHas(["teamMatch","athleteMatch","leaderboard","unsupported"],v.kind) or not pG3Status(v.status) then return false
    maximum=2
    if full then maximum=20
    if not pG3Participants(v.participants,maximum) or not pG3Int(v.participantCount,v.participants.Count(),512) then return false
    if v.kind="teamMatch"
        if v.participants.Count()<>2 or v.participantCount<>2 then return false
        if v.participants[0].kind<>"team" or v.participants[1].kind<>"team" or v.participants[0].side<>"home" or v.participants[1].side<>"away" then return false
    end if
    if v.kind="athleteMatch"
        if v.participants.Count()<>2 or v.participantCount<>2 then return false
        for each participant in v.participants
            if not pHas(["athlete","roster"],participant.kind) then return false
        end for
    end if
    if full
        if v.id<>input.contestId then return false
        if pHas(["teamMatch","athleteMatch"],v.kind)
            if Type(input.participantIds)<>"roArray" then return false
            if input.participantIds.Count()<>2 then return false
            if input.participantIds[0]<>v.participants[0].id or input.participantIds[1]<>v.participants[1].id then return false
        else if input.participantIds<>invalid
            return false
        end if
    end if
    state=v.state
    if Type(state)<>"roAssociativeArray" then return false
    if v.status.state<>"in" and state.Count()>0 then return false
    if state.possessionParticipantId<>invalid and not pG3HasParticipant(v,state.possessionParticipantId) then return false
    for each field in ["yardsToEndzone","balls","strikes","outs"]
        maximum=3
        if field="yardsToEndzone" then maximum=100
        if field="balls" then maximum=4
        if state[field]<>invalid and not pG3Int(state[field],0,maximum) then return false
    end for
    for each field in ["onFirst","onSecond","onThird"]
        if state[field]<>invalid and not pG3Bool(state[field]) then return false
    end for
    if not pG3Optional(state.downAndDistance,128) then return false
    if v.grouping<>invalid
        if Type(v.grouping)<>"roAssociativeArray" then return false
        if v.grouping.id<>invalid and not pG3Id(v.grouping.id) then return false
        if not pG3Optional(v.grouping.name,256) then return false
    end if
    return pG3Optional(v.name,512) and pG3Optional(v.round,128) and pG3Summary(v,input)
end function
function pG3Coverage(v as Dynamic, input as Object, event as Object) as Boolean
    if Type(v)<>"roAssociativeArray" then return false
    if Type(v.event)<>"roAssociativeArray" then return false
    if v.event.providerId<>"espn" or v.event.competitionId<>input.competitionId or v.event.eventId<>input.eventId then return false
    if v.scope<>"event" or v.playback<>"sourceOnly" or not pG3Text(v.observedAt,64) or Type(v.offers)<>"roArray" then return false
    if v.offers.Count()>32 then return false
    seen={}
    for each offer in v.offers
        if Type(offer)<>"roAssociativeArray" then return false
        if not pG3Text(offer.id,128) or seen.DoesExist(offer.id) or not pG3Text(offer.broadcaster,256) then return false
        seen[offer.id]=true
        if not pHas(["television","radio","online","unknown"],offer.medium) or offer.territory<>"unverified" or offer.carriage<>"providerListing" or offer.entitlement<>"unknown" or offer.playback<>"sourceOnly" then return false
        if not pG3EventURL(offer.sourceUrl,input.eventId) or offer.sourceUrl<>event.sourceUrl then return false
        if not pG3Optional(offer.market,128) or not pG3Optional(offer.language,32) then return false
        if offer.reportedCountry<>invalid
            if not pString(offer.reportedCountry,2) then return false
            if not CreateObject("roRegex","^[A-Z]{2}$","").IsMatch(offer.reportedCountry) then return false
        end if
    end for
    return true
end function
function pG3Page(v as Dynamic, input as Object) as Dynamic
    if not pG3Request(input) or Type(v)<>"roAssociativeArray" then return invalid
    if v.schema<>1 or v.provider<>"ESPN" or v.dataAuthorization<>"operatorEvidenceRequired" or not pG3Bool(v.stale) then return invalid
    if not pHas(["ready","empty","partial","unsupported"],v.availability) or not pG3Text(v.fetchedAt,64) or not pG3Source(v.sourceUrl,input) or not pG3Cursor(v.nextCursor) then return invalid
    op=input.operation
    if op="publicSportsDirectory"
        expected="sports"
        if input.sport<>invalid then expected="competitions"
        if v.kind<>expected or v.sport<>input.sport then return invalid
        items=v.items
        if Type(items)<>"roArray" then return invalid
        for each row in items
            if input.sport<>invalid
                if not pG3Competition(row,invalid) then return invalid
                if row.sport<>input.sport then return invalid
            else
                if Type(row)<>"roAssociativeArray" then return invalid
                if not pG3Slug(row.sport,false) or row.id<>"espn:"+row.sport or row.providerId<>"espn" or row.dataAuthorization<>"operatorEvidenceRequired" or not pG3Text(row.name,256) then return invalid
                if row.sourceUrl<>"https://sports.core.api.espn.com/v2/sports/"+row.sport then return invalid
            end if
        end for
        total=v.total
    else
        if not pG3Competition(v.competition,input.competitionId) then return invalid
        if op="publicSportsCompetitionInfo" then return {items:[],total:0,nextCursor:invalid,data:v}
        if v.date<>input.date then return invalid
        if op="publicSportsCompetition"
            items=v.events: total=v.total
            if Type(items)<>"roArray" then return invalid
            for each event in items
                if not pG3Event(event,invalid) then return invalid
            end for
        else
            if not pG3Event(v.event,input.eventId) or not pG3Coverage(v.coverage,input,v.event) then return invalid
            if op="publicSportsEventContests"
                items=v.contests: total=v.total
                if Type(items)<>"roArray" then return invalid
                for each contest in items
                    if not pG3Contest(contest,input,false) then return invalid
                end for
            else
                if not pG3Contest(v.contest,input,true) or Type(v.identity)<>"roAssociativeArray" then return invalid
                for each field in ["competitionId","eventId","contestId"]
                    if v.identity[field]<>input[field] then return invalid
                end for
                if v.identity.providerId<>"espn" or FormatJson(v.identity.participantIds)<>FormatJson(input.participantIds) then return invalid
                items=v.contest.participants: total=v.contest.participantCount
            end if
        end if
    end if
    if items.Count()>20 or not pG3Int(total,items.Count(),100000) then return invalid
    seen={}
    for each row in items
        if not pG3Text(row.id,134) or seen.DoesExist(row.id) then return invalid
        seen[row.id]=true
    end for
    return {items:items,total:total,nextCursor:v.nextCursor,data:v}
end function
function pG3Window() as Object
    return {known:[{index:0,start:0,cursor:invalid,valid:true}],pages:[],total:0}
end function
function pG3Accept(window as Object, point as Object, page as Object) as String
    if point.index<0 or point.index>=window.known.Count() then return "Unknown page. Refresh this selection."
    known=window.known[point.index]
    if not known.valid or known.cursor<>point.cursor or known.start<>point.start then return "The continuation changed. Retry from the preceding page."
    identities=[]
    for each row in page.items
        identities.Push(row.id)
    end for
    fingerprint=FormatJson(identities)
    if known.DoesExist("count")
        if known.count<>page.items.Count() or known.identities<>fingerprint then return "The provider changed this ordered page. Refresh this selection."
    end if
    if page.nextCursor<>invalid
        for each saved in window.known
            if saved.valid and saved.index<>point.index+1 and saved.cursor=page.nextCursor then return "The provider repeated a continuation."
        end for
        if point.index+1>=5001 then return "This result exceeds the bounded page window."
    end if
    changed=known.DoesExist("next") and known.next<>page.nextCursor
    known.count=page.items.Count(): known.identities=fingerprint: known.next=page.nextCursor
    if changed
        for each saved in window.known
            if saved.index>point.index then saved.valid=false
        end for
    end if
    if page.nextCursor<>invalid
        following={index:point.index+1,start:point.start+page.items.Count(),cursor:page.nextCursor,valid:true}
        if point.index+1<window.known.Count()
            old=window.known[point.index+1]
            if old.start<>following.start then return "The provider changed the page range. Refresh."
            following.Append(old)
            following.cursor=page.nextCursor: following.valid=true
            window.known[point.index+1]=following
        else
            window.known.Push(following)
        end if
    end if
    fresh={index:point.index,start:point.start,page:page}
    ordered=[]: added=false
    for each saved in window.pages
        if saved.index<>point.index
            if not added and saved.index>point.index
                ordered.Push(fresh)
                added=true
            end if
            ordered.Push(saved)
        end if
    end for
    if not added then ordered.Push(fresh)
    while ordered.Count()>4
        if ordered[0].index=point.index then ordered.Pop() else ordered.Shift()
    end while
    window.pages=ordered: window.total=page.total
    return ""
end function
function pG3Point(window as Object, target as Integer) as Dynamic
    if target<0 or target>=window.known.Count() then return invalid
    for index=target to 0 step -1
        if window.known[index].valid then return window.known[index]
    end for
    return invalid
end function
function pG3ReadWindow(view as Object) as Object
    if view.candidate<>invalid then return view.candidate
    return view.window
end function
sub pG3DiscardRefresh(view as Object)
    if view.candidate=invalid then return
    view.candidate=invalid
    view.retry=invalid: view.more=false: view.error=""
end sub
function pG3CommitRefresh(view as Object, page as Object) as Boolean
    if view.candidate=invalid then return false
    if page.items.Count()=0
        if page.nextCursor<>invalid or page.total<>0 then return false
        view.candidate.pages=[]
    end if
    view.window=view.candidate: view.candidate=invalid
    return true
end function
function pG3ReadPlan(window as Object, target as Integer, retry as Dynamic) as Dynamic
    point=pG3Point(window,target)
    if retry<>invalid
        if retry.target=target
            failed=retry.point
            current=pG3Point(window,failed.index)
            if current<>invalid
                if current.index=failed.index and current.start=failed.start and current.cursor=failed.cursor then point=current
            end if
        end if
    end if
    if point=invalid then return invalid
    return {target:target,point:{index:point.index,start:point.start,cursor:point.cursor}}
end function
function pG3NextTarget(plan as Object, page as Object) as Dynamic
    if page.nextCursor=invalid then return invalid
    if plan.point.index<plan.target then return plan.target
    if page.items.Count()=0 then return plan.point.index+1
    return invalid
end function
function pG3CanHydrate(record as Dynamic, now as Dynamic, blockedUntil as Dynamic) as Boolean
    if now<blockedUntil then return false
    if record=invalid then return true
    if record.name<>invalid then return false
    return record.attempts<3 and now>=record.retryAt
end function
function pG3NameRecord(previous as Dynamic, name as Dynamic, now as Dynamic) as Object
    if name<>invalid then return {name:name}
    attempts=1
    if previous<>invalid
        if previous.name=invalid then attempts=previous.attempts+1
    end if
    return {name:invalid,attempts:attempts,retryAt:now+30}
end function
function pG3Resident(window as Object, index as Integer) as Dynamic
    for each page in window.pages
        if page.index=index then return page
    end for
    return invalid
end function
function pG3FollowTarget(value as Dynamic) as Boolean
    if not pG3Keys(value,["competitionId","participantKind","participantId"]) then return false
    return pG3Key(value.competitionId)<>invalid and pHas(["team","athlete","roster"],value.participantKind) and pG3Id(value.participantId)
end function
function pG3FollowKey(value as Object) as String
    return value.competitionId+"|"+value.participantKind+"|"+value.participantId
end function
function pG3Legacy(value as Object) as Dynamic
    if value.participantKind<>"team" or not pG3Numeric(value.participantId) then return invalid
    mapping={"espn:hockey:nhl":"nhl","espn:football:nfl":"nfl","espn:basketball:nba":"nba","espn:baseball:mlb":"mlb","espn:basketball:wnba":"wnba","espn:soccer:eng.1":"epl","espn:soccer:usa.1":"mls"}
    if not mapping.DoesExist(value.competitionId) then return invalid
    return "espn:"+mapping[value.competitionId]+":team:"+value.participantId
end function
function pG3Followed(prefs as Object, target as Object) as Boolean
    legacy=pG3Legacy(target)
    if legacy<>invalid then return pHas(prefs.following,legacy)
    for each saved in prefs.discoveryTargets
        if pG3FollowKey(saved)=pG3FollowKey(target) then return true
    end for
    return false
end function
function pG3Toggle(prefs as Object, target as Object) as Boolean
    if not pG3FollowTarget(target) then return false
    key=pG3FollowKey(target): retained=[]
    for each saved in prefs.discoveryTargets
        if pG3FollowKey(saved)<>key then retained.Push(saved)
    end for
    was=pG3Followed(prefs,target)
    legacy=pG3Legacy(target)
    if legacy<>invalid
        old=[]
        for each saved in prefs.following
            if saved<>legacy then old.Push(saved)
        end for
        if not was
            if old.Count()+retained.Count()>=256 then return false
            old.Push(legacy)
        end if
        prefs.following=old
    else if not was
        if prefs.following.Count()+retained.Count()>=256 then return false
        retained.Push(target)
    end if
    prefs.discoveryTargets=retained
    return true
end function

function pG3SaveFollow(prefs as Object, target as Object, section as Dynamic) as Object
    result={preferences:prefs,raw:invalid,error:"This TV could not save the follow. The previous selection is still shown."}
    candidate=ParseJson(FormatJson(prefs))
    if not pG3Toggle(candidate,target) or not pPreferences(candidate)
        result.error="This follow exceeds the TV's saved preference limit."
        return result
    end if
    if section=invalid then return result
    key="preferences.v1"
    existed=section.Exists(key)
    prior=""
    if existed then prior=section.Read(key)
    raw=FormatJson(candidate)
    if not section.Write(key,raw) then return result
    if section.Flush() then return {preferences:candidate,raw:raw,error:""}

    ' Remove the uncommitted update before any later registry flush.
    if existed then restored=section.Write(key,prior) else restored=section.Delete(key)
    if restored then restored=section.Flush()
    if not restored then result.error="This TV could not verify the saved follows. The previous selection is still shown."
    return result
end function

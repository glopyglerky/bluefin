' Native, bounded navigation over the shared Rust Sports discovery contract.
sub publicG3Init()
    m.g3=invalid: m.g3Visible=false: m.g3Serial=0
    m.g3Names={}: m.g3NameOrder=[]
    m.g3NameTimer=m.top.findNode("g3NameTimer")
    m.g3NameTimer.ObserveField("fire","publicG3Hydrate")
    m.g3Visual=m.top.findNode("g3Visual")
end sub
sub publicG3Leave()
    m.g3Visible=false
    if m.g3<>invalid
        m.g3.pending=false
        pG3DiscardRefresh(m.g3)
    end if
    m.g3=invalid
    if m.g3NameTimer<>invalid then m.g3NameTimer.control="stop"
    if m.g3Visual<>invalid then m.g3Visual.visible=false
end sub
function publicG3Current(view as Dynamic) as Boolean
    if Type(view)<>"roAssociativeArray" or m.g3=invalid then return false
    return view.serial=m.g3.serial and view.account=m.accountGeneration and view.revision=m.publicRevision and m.g3Visible
end function
sub publicG3Open(input as Object, title as String)
    if not pG3Request(input) then return
    rememberScreen()
    invalidateCatalog()
    m.g3Serial=m.g3Serial+1
    m.g3={serial:m.g3Serial,account:m.accountGeneration,revision:m.publicRevision,input:input,title:title,window:pG3Window(),candidate:invalid,anchor:0,pending:false,paused:false,error:"",followError:"",retry:invalid,more:false,last:invalid,detail:invalid,detailError:"",detailStale:false,participant:invalid,section:"result",drive:invalid,focus:"",fresh:false}
    publicG3Render(m.g3)
    publicG3Load(m.g3,0,0)
end sub
sub publicG3Load(view as Object, target as Integer, reads as Integer, retry=invalid as Dynamic)
    if not publicG3Current(view) or view.paused or view.pending then return
    plan=pG3ReadPlan(pG3ReadWindow(view),target,retry)
    if plan=invalid
        view.retry=invalid: view.more=false
        view.error="The continuation is unavailable. Refresh this selection."
        publicG3Render(view)
        return
    end if
    if reads>=5
        view.more=true: view.retry=plan
        view.error="More empty or renewed pages are available. Continue when ready."
        publicG3Render(view)
        return
    end if
    input=ParseJson(FormatJson(view.input))
    if plan.point.cursor<>invalid then input.cursor=plan.point.cursor
    view.pending=true: view.error="": view.retry=invalid: view.more=false
    publicG3Render(view)
    publicRequest("g3Page",input,{view:view,plan:plan,reads:reads,focus:view.focus})
end sub
sub publicG3Failed(context as Object, message as String)
    view=context.view
    if not publicG3Current(view) then return
    view.pending=false
    if context.kind="g3Name"
        publicG3CacheName(context.input.competitionId,invalid)
    else if context.kind="g3Detail"
        view.detailError=message: view.detailStale=view.detail<>invalid
    else
        view.fresh=false: view.error=message: view.retry=context.plan: view.more=false
        if view.candidate<>invalid and view.detail<>invalid then view.detailStale=true
    end if
    publicG3Render(view)
end sub
sub publicG3Response(context as Object, data as Dynamic)
    view=context.view
    if not publicG3Current(view) then return
    parsed=pG3Page(data,context.input)
    if parsed=invalid
        publicG3Failed(context,"The source changed its identity or result shape. Retry this exact selection.")
        return
    end if
    view.pending=false
    if context.kind="g3Name"
        publicG3CacheName(context.input.competitionId,data.competition.name)
    else if context.kind="g3Detail"
        view.detail=data: view.detailError="": view.detailStale=false: view.fresh=true
    else
        plan=context.plan
        problem=pG3Accept(pG3ReadWindow(view),plan.point,parsed)
        if problem<>""
            publicG3Failed(context,problem)
            return
        end if
        nextTarget=pG3NextTarget(plan,parsed)
        if view.candidate<>invalid
            if not pG3CommitRefresh(view,parsed)
                if nextTarget<>invalid
                    publicG3Load(view,nextTarget,context.reads+1)
                else
                    pG3DiscardRefresh(view)
                    view.error="The source reported an inconsistent result. The previous result is still shown."
                    view.detailStale=view.detail<>invalid
                    publicG3Render(view)
                end if
                return
            end if
            view.participant=invalid: view.section="result": view.drive=invalid: view.playOffset=0
        end if
        view.last=data: view.anchor=plan.point.index: view.fresh=true: view.error="": view.more=false
        if parsed.items.Count()>0 and pHas(["next","earlier","retry"],context.focus) then view.focus="row:"+parsed.items[0].id
        if view.detail<>invalid then view.detailStale=true
        if nextTarget<>invalid
            publicG3Load(view,nextTarget,context.reads+1)
            return
        end if
        if plan.point.index<plan.target then view.error="The requested page is no longer reported. Refresh this selection."
    end if
    publicG3Render(view)
end sub
sub publicG3Detail(view as Object)
    if not publicG3Current(view) or view.pending or view.last=invalid then return
    if view.input.operation<>"publicSportsContest" then return
    if view.last.contest.detailCapabilities.summary<>true then return
    input=ParseJson(FormatJson(view.input)): input.detail=true: input.Delete("cursor")
    view.pending=true: view.detailError=""
    publicG3Render(view)
    publicRequest("g3Detail",input,{view:view})
end sub
function publicG3ActionFor(view as Object, kind as String, key as String) as Object
    return {kind:kind,serial:view.serial,account:view.account,revision:view.revision,key:key}
end function
sub publicG3Add(view as Object, labels as Object, actions as Object, label as String, kind as String, key as String, extra as Object)
    labels.Push(label)
    action=publicG3ActionFor(view,kind,key)
    action.Append(extra)
    actions.Push(action)
end sub
function publicG3Title(row as Object) as String
    label=pDisplay(row.name)
    if label="" then label=pDisplay(row.id)
    if row.nameStatus="providerKey"
        cached=m.g3Names[row.id]
        if Type(cached)="roAssociativeArray"
            if cached.name<>invalid then return cached.name
        end if
        label+=" (provider key)"
    end if
    if row.score<>invalid then label+=" — "+pDisplay(row.score)
    if row.status<>invalid
        if row.status.detail<>invalid then label+=" — "+pDisplay(row.status.detail)
    end if
    return label
end function
sub publicG3Facts(view as Object, labels as Object, actions as Object, contest as Object)
    if contest.status.detail<>invalid then publicG3Add(view,labels,actions,contest.status.detail,"g3Fact","status",{text:contest.status.detail})
    if contest.status.period<>invalid then publicG3Add(view,labels,actions,"Period: "+pDisplay(contest.status.period),"g3Fact","period",{text:"Provider period: "+pDisplay(contest.status.period)})
    if contest.status.clock<>invalid then publicG3Add(view,labels,actions,"Clock: "+contest.status.clock,"g3Fact","clock",{text:"Provider clock: "+contest.status.clock})
    if contest.round<>invalid then publicG3Add(view,labels,actions,"Round: "+contest.round,"g3Fact","round",{text:contest.round})
    if contest.grouping<>invalid
        if contest.grouping.name<>invalid then publicG3Add(view,labels,actions,contest.grouping.name,"g3Fact","group",{text:contest.grouping.name})
    end if
    state=contest.state
    if contest.reportedState<>invalid
        if contest.reportedState.baseball<>invalid then state=contest.reportedState.baseball
    end if
    for each field in ["downAndDistance","yardsToEndzone","inning","half","balls","strikes","outs"]
        if state[field]<>invalid then publicG3Add(view,labels,actions,field+": "+pDisplay(state[field]),"g3Fact","state:"+field,{text:field+": "+pDisplay(state[field])})
    end for
    for each field in ["onFirst","onSecond","onThird"]
        if state[field]<>invalid
            word="Empty"
            if state[field] then word="Occupied"
            publicG3Add(view,labels,actions,field+": "+word,"g3Fact","state:"+field,{text:field+": "+word})
        end if
    end for
    if contest.football<>invalid
        line=contest.football.firstDown
        publicG3Add(view,labels,actions,contest.football.downAndDistance,"g3Fact","football",{text:contest.football.downAndDistance})
        if line<>invalid then publicG3Add(view,labels,actions,"First down: "+pDisplay(line.yardsToGain)+" yards to gain","g3Fact","line",{text:"Line to gain: "+pDisplay(line.yardsToEndzone)+" yards from the scoring end zone."})
    end if
    if contest.latestPlay<>invalid then publicG3Add(view,labels,actions,"Latest: "+Left(contest.latestPlay.text,180),"g3Fact","latest:"+contest.latestPlay.id,{text:contest.latestPlay.text})
end sub
sub publicG3Render(view as Object)
    if not publicG3Current(view) and m.g3<>invalid
        if view.serial<>m.g3.serial then return
    end if
    labels=[]: actions=[]
    publicG3Add(view,labels,actions,"Refresh this selection","g3Refresh","refresh",{})
    if view.input.date<>invalid then publicG3Add(view,labels,actions,"Date: "+view.input.date,"g3Date","date",{})
    control="Cancel loading": kind="g3Pause"
    if view.paused then control="Resume loading": kind="g3Resume"
    publicG3Add(view,labels,actions,control,kind,"loading",{})
    if view.error<>""
        publicG3Add(view,labels,actions,view.error,"g3Fact","error",{text:view.error})
        retryLabel="Retry exact page"
        if view.more then retryLabel="Continue"
        if view.retry<>invalid then publicG3Add(view,labels,actions,retryLabel,"g3Page","retry",{index:view.retry.target,explicit:true,retry:view.retry})
    end if
    if view.participant<>invalid
        publicG3ParticipantRows(view,labels,actions)
    else if view.section="stats" or view.section="plays" or view.section="drives"
        publicG3SummaryRows(view,labels,actions)
    else
        pages=view.window.pages
        if pages.Count()>0
            firstPage=pages[0]
            if firstPage.index>0 then publicG3Add(view,labels,actions,"Earlier results","g3Page","earlier",{index:firstPage.index-1,explicit:false})
            for each page in pages
                for each row in page.page.items
                    label=publicG3Title(row)
                    extra={row:row}
                    publicG3Add(view,labels,actions,label,"g3Row","row:"+row.id,extra)
                end for
            end for
            lastPage=pages[pages.Count()-1]
            following=lastPage.index+1
            if following<view.window.known.Count()
                point=view.window.known[following]
                if point.valid or view.window.known[lastPage.index].next<>invalid then publicG3Add(view,labels,actions,"More results","g3Page","next",{index:following,explicit:false})
            end if
        else if not view.pending and view.error=""
            text="No records returned for this selection."
            if view.last<>invalid
                if view.last.availability="unsupported" then text="The source returned an unsupported competition format."
                if view.last.reason="contestsNotReported" then text="This event has no reported sessions or contests yet."
            end if
            publicG3Add(view,labels,actions,text,"g3Fact","empty",{text:text})
        end if
        if view.last<>invalid
            if view.last.contest<>invalid
                contest=view.last.contest
                if view.detail<>invalid and not view.detailStale then contest=view.detail.contest
                if contest.kind<>"leaderboard" then publicG3Facts(view,labels,actions,contest)
                if contest.detailCapabilities.summary
                    button="Load detailed summary"
                    if view.detail<>invalid then button="Refresh detailed summary"
                    if view.detailError<>"" then button="Retry detailed summary"
                    publicG3Add(view,labels,actions,button,"g3Detail","detail",{})
                else
                    publicG3Add(view,labels,actions,"Play-by-play is not supplied for this format.","g3Fact","unsupported",{text:"No detailed-summary adapter is available for this contest format."})
                end if
                if view.detailError<>"" then publicG3Add(view,labels,actions,view.detailError,"g3Fact","detail-error",{text:view.detailError})
                if view.detail<>invalid
                    for each section in ["stats","plays","drives"]
                        publicG3Add(view,labels,actions,UCase(Left(section,1))+Mid(section,2),"g3Section","section:"+section,{section:section})
                    end for
                end if
            end if
            if view.last.coverage<>invalid
                for each offer in view.last.coverage.offers
                    publicG3Add(view,labels,actions,offer.broadcaster+" — "+offer.medium+" listing","g3Coverage","offer:"+offer.id,{offer:offer})
                end for
            end if
        end if
    end if
    publicG3Add(view,labels,actions,"Back","back","back",{})
    m.g3Rendering=true
    rows(view.title,labels,actions)
    m.g3Rendering=false
    m.g3=view: m.g3Visible=true
    m.g3Visual.visible=false
    m.list.numRows=6
    if view.last<>invalid and view.participant=invalid and view.section="result"
        if view.last.contest<>invalid then publicG3Visual(view)
    end if
    status="Source: ESPN. Results and listings do not grant broadcast access."
    if view.last<>invalid then status="ESPN • "+pDisplay(view.last.fetchedAt)+" • "+pDisplay(view.window.total)+" reported records"
    if not view.fresh or view.paused then status+=" • Saved result"
    if view.pending then status+=" • Loading"
    if view.detailStale then status+=" • Summary needs refresh"
    m.status.text=status
    if view.followError<>"" then m.status.text=view.followError
    for index=0 to actions.Count()-1
        if actions[index].key=view.focus then m.list.jumpToItem=index
    end for
    if view.input.date=Left(CreateObject("roDateTime").ToISOString(),10) and not view.paused then m.publicSportsRefresh.control="start"
end sub
sub publicG3ParticipantRows(view as Object, labels as Object, actions as Object)
    p=view.participant
    target={competitionId:view.input.competitionId,participantKind:p.kind,participantId:p.id}
    label="Follow "+p.name
    if pG3Followed(m.publicPrefs,target) then label="Unfollow "+p.name
    publicG3Add(view,labels,actions,label,"g3Follow","follow:"+p.id,{target:target})
    if view.followError<>"" then publicG3Add(view,labels,actions,view.followError,"g3Fact","follow-error",{text:view.followError})
    publicG3Add(view,labels,actions,p.name+" — "+p.kind,"g3Fact","name",{text:p.name+" • "+p.kind})
    if p.score<>invalid then publicG3Add(view,labels,actions,"Score: "+p.score,"g3Fact","score",{text:"Provider score: "+p.score})
    for each metric in p.metrics
        publicG3Add(view,labels,actions,metric.label+": "+metric.value,"g3Fact","metric:"+metric.name,{text:metric.label+": "+metric.value})
    end for
    publicG3SegmentRows(view,labels,actions,p.segments,"",0)
    for each member in p.members
        publicG3Add(view,labels,actions,member.name,"g3Fact","member:"+member.name,{text:member.name})
        if member.id<>invalid
            target={competitionId:view.input.competitionId,participantKind:"athlete",participantId:member.id}
            label="Follow "+member.name
            if pG3Followed(m.publicPrefs,target) then label="Unfollow "+member.name
            publicG3Add(view,labels,actions,label,"g3Follow","follow-member:"+member.id,{target:target})
        end if
    end for
    publicG3Add(view,labels,actions,"Return to result","g3ParticipantClose","result",{})
end sub
sub publicG3SegmentRows(view as Object, labels as Object, actions as Object, segments as Object, prefix as String, depth as Integer)
    if depth>2 then return
    for index=0 to segments.Count()-1
        segment=segments[index]
        name=pDisplay(segment.label)
        if name="" and segment.period<>invalid then name="Period "+pDisplay(segment.period)
        if name="" then name="Reported score"
        label=prefix+name+": "+segment.value
        if segment.tiebreak<>invalid then label+=" • tiebreak "+segment.tiebreak
        publicG3Add(view,labels,actions,label,"g3Fact","segment:"+prefix+index.ToStr(),{text:label})
        publicG3SegmentRows(view,labels,actions,segment.children,prefix+name+" / ",depth+1)
    end for
end sub
sub publicG3SummaryRows(view as Object, labels as Object, actions as Object)
    if view.detail=invalid then return
    contest=view.detail.contest
    if view.detailStale then publicG3Add(view,labels,actions,"Saved summary — refresh to verify the current result","g3Detail","saved",{})
    if view.section="stats"
        for each stat in contest.stats
            label=stat.label+" • Home: "+pDisplay(stat.home)+" • Away: "+pDisplay(stat.away)
            publicG3Add(view,labels,actions,label,"g3Fact","stat:"+stat.name,{text:label})
        end for
        if contest.stats.Count()=0 then publicG3Add(view,labels,actions,"Statistics were not reported.","g3Fact","empty",{text:"This response contains no paired statistics."})
    else if view.section="drives"
        onlyScoring=view.drive="scoring"
        toggle="Show scoring drives"
        if onlyScoring then toggle="Show all drives"
        publicG3Add(view,labels,actions,toggle,"g3DriveFilter","filter",{})
        for each drive in contest.drives
            if not onlyScoring or drive.scoring=true
                label=pDisplay(drive.description)+" "+pDisplay(drive.result)
                if label.Trim()="" then label="Drive "+drive.id
                publicG3Add(view,labels,actions,label,"g3Drive","drive:"+drive.id,{drive:drive})
            end if
        end for
        if contest.drives.Count()=0 then publicG3Add(view,labels,actions,"No drive grouping was reported.","g3Fact","empty",{text:"No drive grouping was reported."})
    else
        allowed=invalid
        if Type(view.drive)="roAssociativeArray" then allowed=view.drive.playIds
        plays=contest.plays
        start=view.playOffset
        if not pG3Int(start,0,1000) then start=0
        visible=[]
        for each play in plays
            if allowed=invalid or pHas(allowed,play.id) then visible.Push(play)
        end for
        if start>0 then publicG3Add(view,labels,actions,"Earlier plays","g3PlayPage","play-earlier",{offset:start-20})
        finish=start+19
        if finish>=visible.Count() then finish=visible.Count()-1
        for index=start to finish
            play=visible[index]
            label=pDisplay(play.period)+" "+pDisplay(play.clock)+" • "+Left(play.text,160)
            publicG3Add(view,labels,actions,label,"g3Fact","play:"+play.id,{text:play.text+Chr(10)+"Home: "+pDisplay(play.homeScore)+" • Away: "+pDisplay(play.awayScore)})
        end for
        if start+20<visible.Count() then publicG3Add(view,labels,actions,"More plays","g3PlayPage","play-next",{offset:start+20})
        if visible.Count()=0 then publicG3Add(view,labels,actions,"No plays were reported.","g3Fact","empty",{text:"This response contains no plays for this selection."})
    end if
    publicG3Add(view,labels,actions,"Return to result","g3Section","result",{section:"result"})
end sub
sub publicG3Focus()
    if not publicG3Current(m.g3) then return
    view=m.g3
    m.g3NameTimer.control="stop"
    view.nameTarget=invalid
    index=m.list.itemFocused
    if index<0 or index>=m.actions.Count() then return
    action=m.actions[index]
    view.focus=action.key
    if view.pending or view.paused or m.publicTask<>invalid then return
    if action.kind="g3Page" and action.explicit<>true and view.error="" and view.candidate=invalid
        publicG3Load(view,action.index,0)
    else if action.kind="g3Row" and view.input.operation="publicSportsDirectory" and view.input.sport<>invalid
        if action.row.nameStatus="providerKey"
            now=CreateObject("roDateTime").AsSeconds()
            if pG3CanHydrate(m.g3Names[action.row.id],now,m.publicBlockedUntil)
                view.nameTarget=action.row.id
                m.g3NameTimer.control="start"
            end if
        end if
    end if
end sub
sub publicG3Hydrate()
    if not publicG3Current(m.g3) or not m.list.HasFocus() then return
    view=m.g3
    if view.pending or view.paused or m.publicTask<>invalid then return
    if pG3Key(view.nameTarget)=invalid then return
    index=m.list.itemFocused
    if index<0 or index>=m.actions.Count() then return
    action=m.actions[index]
    if action.kind<>"g3Row" or action.key<>"row:"+view.nameTarget then return
    now=CreateObject("roDateTime").AsSeconds()
    if not pG3CanHydrate(m.g3Names[view.nameTarget],now,m.publicBlockedUntil) then return
    view.pending=true
    publicRequest("g3Name",{operation:"publicSportsCompetitionInfo",competitionId:view.nameTarget},{view:view})
end sub
sub publicG3Tick()
    if not publicG3Current(m.g3) or m.publicTask<>invalid then return
    if m.video.visible or m.publicActive<>invalid then return
    view=m.g3
    if view.paused or view.candidate<>invalid or view.more or view.participant<>invalid or view.section<>"result" then return
    if view.input.date<>Left(CreateObject("roDateTime").ToISOString(),10) then return
    if view.retry<>invalid
        if view.retry.target<>view.anchor then return
    end if
    publicG3Load(view,view.anchor,0,view.retry)
end sub
function publicG3Restore(previous as Object) as Boolean
    if previous.g3=invalid then return false
    view=previous.g3
    if view.account<>m.accountGeneration or view.revision<>m.publicRevision
        publicSportsMenu()
        m.status.text="The account or source choices changed. Open this Sports selection again."
        return true
    end if
    view.pending=false: view.fresh=false
    m.g3=view: m.g3Visible=true
    publicG3Render(view)
    if not view.paused then publicG3Load(view,view.anchor,0)
    return true
end function
function publicG3Action(action as Object) as Boolean
    if action.kind="g3Explore"
        publicG3Open({operation:"publicSportsDirectory"},"Explore sports")
        return true
    end if
    if Left(action.kind,2)<>"g3" then return false
    view=m.g3
    if not publicG3Current(view) then return true
    if action.serial<>view.serial or action.account<>view.account or action.revision<>view.revision then return true
    view.focus=action.key
    if action.kind="g3Pause"
        publicCancelBrowse(): view.pending=false: view.paused=true: view.fresh=false
        pG3DiscardRefresh(view)
        m.g3NameTimer.control="stop": m.publicSportsRefresh.control="stop"
    else if action.kind="g3Resume"
        view.paused=false: publicG3Load(view,view.anchor,0)
        return true
    else if action.kind="g3Refresh"
        publicCancelBrowse()
        view.pending=false: view.paused=false: view.fresh=false
        view.candidate=pG3Window()
        if view.input.operation="publicSportsDirectory" then publicG3ForgetFailedNames()
        publicG3Load(view,0,0)
        return true
    else if action.kind="g3Date"
        keyboard("Sports date YYYY-MM-DD","g3Date",false)
        return true
    else if action.kind="g3Page"
        if view.pending then return true
        if action.retry=invalid then pG3DiscardRefresh(view)
        view.paused=false
        publicG3Load(view,action.index,0,action.retry)
        return true
    else if action.kind="g3Detail"
        publicG3Detail(view)
        return true
    else if action.kind="g3Row"
        row=action.row: op=view.input.operation
        if op="publicSportsDirectory"
            if view.input.sport=invalid
                publicG3Open({operation:"publicSportsDirectory",sport:row.sport},row.name)
            else
                publicG3Open({operation:"publicSportsCompetition",competitionId:row.id,date:m.publicDate},publicG3Title(row))
            end if
            return true
        else if op="publicSportsCompetition"
            publicG3Open({operation:"publicSportsEventContests",competitionId:view.input.competitionId,date:view.input.date,eventId:row.id},row.name)
            return true
        else if op="publicSportsEventContests"
            if row.kind="unsupported"
                m.status.text="This provider contest format is not supported."
                return true
            end if
            input={operation:"publicSportsContest",competitionId:view.input.competitionId,date:view.input.date,eventId:view.input.eventId,contestId:row.id}
            if pHas(["teamMatch","athleteMatch"],row.kind) then input.participantIds=[row.participants[0].id,row.participants[1].id]
            publicG3Open(input,publicG3Title(row))
            return true
        else
            view.participant=row
        end if
    else if action.kind="g3Participant"
        view.participant=action.participant
    else if action.kind="g3ParticipantClose"
        view.participant=invalid
    else if action.kind="g3Follow"
        saved=pG3SaveFollow(m.publicPrefs,action.target,CreateObject("roRegistrySection","bluefin-public"))
        view.followError=saved.error
        if saved.error=""
            publicCancelBrowse()
            view.pending=false
            pG3DiscardRefresh(view)
            m.publicPrefs=saved.preferences
            m.publicValidPreferences=saved.raw
        end if
    else if action.kind="g3Section"
        view.section=action.section: view.drive=invalid: view.playOffset=0
    else if action.kind="g3DriveFilter"
        if view.drive="scoring" then view.drive=invalid else view.drive="scoring"
    else if action.kind="g3Drive"
        view.drive=action.drive: view.section="plays": view.playOffset=0
    else if action.kind="g3PlayPage"
        view.playOffset=action.offset
    else if action.kind="g3Fact" or action.kind="g3Coverage"
        dialog=CreateObject("roSGNode","Dialog")
        dialog.title="Provider record"
        dialog.message=action.text
        if action.kind="g3Coverage"
            offer=action.offer
            dialog.title=offer.broadcaster+" — "+offer.medium
            dialog.message="This listing is for the parent event. Session coverage, regional availability and access are unverified. Open this exact provider page on another device:"+Chr(10)+offer.sourceUrl
        end if
        dialog.buttons=["Close"]: dialog.ObserveField("buttonSelected","closeProvider"): m.top.dialog=dialog
        return true
    end if
    publicG3Render(view)
    return true
end function
function publicG3Keyboard(kind as String, text as String) as Boolean
    if kind<>"g3Date" then return false
    if not publicG3Current(m.g3) then return true
    input=ParseJson(FormatJson(m.g3.input)): input.date=text
    if not pG3Request(input)
        m.status.text="Enter a real calendar date from 1900 to 2200 in YYYY-MM-DD format."
        return true
    end if
    m.publicDate=text
    publicCancelBrowse()
    view=m.g3
    pG3DiscardRefresh(view)
    view.input=input: view.window=pG3Window(): view.anchor=0: view.pending=false: view.paused=false
    view.last=invalid: view.detail=invalid: view.detailError="": view.detailStale=false: view.followError=""
    view.participant=invalid: view.section="result": view.drive=invalid: view.playOffset=0: view.fresh=false
    publicG3Load(view,0,0)
    return true
end function
sub publicG3Visual(view as Object)
    contest=view.last.contest
    if view.detail<>invalid and not view.detailStale then contest=view.detail.contest
    if contest.status.state<>"in" then return
    sport=pG3Key(view.input.competitionId).sport
    if sport<>"football" and sport<>"baseball" then return
    group=m.g3Visual
    group.RemoveChildrenIndex(group.GetChildCount(),0)
    textColor="0xCCD0D3FF": background="0x061727FF"
    if m.appearance="light" then textColor="0x061727FF": background="0xCCD0D3FF"
    if sport="football"
        field=contest.football
        if field=invalid
            if contest.state.yardsToEndzone=invalid then return
            field=contest.state
        end if
        if not pG3Int(field.yardsToEndzone,0,100) then return
        label=group.CreateChild("Label"): label.text="Reported distance to scoring end zone: "+pDisplay(field.yardsToEndzone)+" yards"
        label.width=850: label.height=32: label.color=textColor
        bar=group.CreateChild("Rectangle"): bar.translation=[0,42]: bar.width=840: bar.height=4: bar.color=textColor
        for value=0 to 4
            tick=group.CreateChild("Rectangle"): tick.translation=[value*210,38]: tick.width=2: tick.height=12: tick.color=textColor
        end for
        marker=group.CreateChild("Rectangle"): marker.translation=[(100-field.yardsToEndzone)*8.4-3,30]: marker.width=6: marker.height=30: marker.color="0x8289A5FF"
        if field.firstDown<>invalid
            line=group.CreateChild("Rectangle"): line.translation=[(100-field.firstDown.yardsToEndzone)*8.4-1,24]: line.width=2: line.height=42: line.color=textColor
        end if
        label=group.CreateChild("Label"): label.text=pDisplay(field.downAndDistance): label.translation=[0,70]: label.width=850: label.height=32: label.color=textColor
    else
        state=contest.state
        if contest.reportedState<>invalid
            if contest.reportedState.baseball<>invalid then state=contest.reportedState.baseball
        end if
        label=group.CreateChild("Label"): label.text="Reported bases — unknown bases remain marked ?"
        label.width=850: label.height=32: label.color=textColor
        positions=[[210,55],[120,25],[30,55]]
        fields=["onFirst","onSecond","onThird"]
        names=["1st","2nd","3rd"]
        for index=0 to 2
            value=state[fields[index]]
            baseOutline=group.CreateChild("Rectangle"): baseOutline.translation=positions[index]: baseOutline.width=52: baseOutline.height=42: baseOutline.color=textColor
            inset=group.CreateChild("Rectangle"): inset.translation=[positions[index][0]+3,positions[index][1]+3]: inset.width=46: inset.height=36: inset.color=background
            if value=true then inset.color="0x8289A5FF"
            label=group.CreateChild("Label"): label.translation=[positions[index][0]+3,positions[index][1]+5]: label.width=46: label.height=28: label.color=textColor: label.horizAlign="center"
            label.text=names[index]
            if value=invalid then label.text="?"
        end for
        summary=""
        for each field in ["balls","strikes","outs"]
            if state[field]<>invalid then summary+=field+": "+pDisplay(state[field])+"  "
        end for
        label=group.CreateChild("Label"): label.text=summary: label.translation=[320,50]: label.width=520: label.height=50: label.color=textColor
    end if
    group.visible=true
    m.list.translation=[330,350]: m.list.numRows=4
end sub

sub publicG3CacheName(id as String, name as Dynamic)
    if not m.g3Names.DoesExist(id) then m.g3NameOrder.Push(id)
    now=CreateObject("roDateTime").AsSeconds()
    m.g3Names[id]=pG3NameRecord(m.g3Names[id],name,now)
    while m.g3NameOrder.Count()>128
        m.g3Names.Delete(m.g3NameOrder.Shift())
    end while
end sub
sub publicG3ForgetFailedNames()
    retained=[]
    for each id in m.g3NameOrder
        if m.g3Names[id].name=invalid then m.g3Names.Delete(id) else retained.Push(id)
    end for
    m.g3NameOrder=retained
end sub

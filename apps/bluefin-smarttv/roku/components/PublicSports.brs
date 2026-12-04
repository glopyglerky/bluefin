' Public ESPN schedules, scores, standings and game details; no account required.
function pDisplay(value as Dynamic) as String
    if GetInterface(value,"ifString") <> invalid then return Left(value,1024)
    if Type(value) = "Integer" or Type(value) = "roInt" or Type(value) = "Float" or Type(value) = "roFloat" or Type(value) = "Double" or Type(value) = "roDouble" then return value.ToStr()
    return ""
end function
sub publicSportsMenu()
    invalidateCatalog()
    leagues = ["nhl","nfl","nba","mlb","wnba","epl","mls"]
    names = ["NHL","NFL","NBA","MLB","WNBA","Premier League","MLS"]
    labels = ["Explore sports"]
    actions = [{kind:"g3Explore"}]
    for index = 0 to leagues.Count()-1
        labels.Push(names[index])
        actions.Push({kind:"publicLeague",league:leagues[index]})
    end for
    labels.Push("Date: "+m.publicDate)
    actions.Push({kind:"publicSportsDate"})
    labels.Push("Back")
    actions.Push({kind:"back"})
    rows("Sports",labels,actions)
    m.status.text = "Public scores and schedules from ESPN. Game broadcasts may have separate access requirements."
end sub
sub publicLeagueMenu(league as String)
    if not pHas(["nhl","nfl","nba","mlb","wnba","epl","mls"],league) then return
    m.publicPrefs.league = league
    publicSavePreferences(false)
    leagueLabels = ["Scores — "+m.publicDate,"Standings","Teams and following","Followed teams' games","Choose date","Back"]
    leagueActions = [{kind:"publicScores",following:false},{kind:"publicStandings"},{kind:"publicTeams"},{kind:"publicScores",following:true},{kind:"publicSportsDate"},{kind:"back"}]
    rows(UCase(league),leagueLabels,leagueActions)
    m.status.text = "Source: ESPN. Select a game for summary, stats and plays."
end sub
function publicFollowing(team as Dynamic) as Boolean
    if Type(team) <> "roAssociativeArray" then return false
    return pHas(m.publicPrefs.following,"espn:"+m.publicPrefs.league+":team:"+pDisplay(team.id))
end function
sub publicFetchSports(kind as String, refresh as Boolean, following as Boolean)
    league = m.publicPrefs.league
    context = {league:league,refresh:refresh,following:following}
    if refresh then context.focus = m.list.itemFocused
    if kind = "sportsScores"
        input = {operation:"publicSportsScoreboard",league:league,date:m.publicDate}
    else if kind = "sportsStandings"
        input = {operation:"publicSportsStandings",league:league}
    else
        input = {operation:"publicSportsTeams",league:league}
    end if
    if not refresh then rows("Loading sports",["Back"],[{kind:"back"}])
    publicRequest(kind,input,context)
end sub
sub publicSportsTick()
    if m.g3Visible
        publicG3Tick()
        return
    end if
    if m.publicSportsView = invalid or m.publicTask <> invalid then return
    if m.video.visible or m.publicActive <> invalid then return
    view = m.publicSportsView
    if view.kind = "scores" then publicFetchSports("sportsScores",true,view.following)
    if view.kind = "game"
        if view.account <> m.accountGeneration or view.revision <> m.publicRevision or view.selected.league <> m.publicPrefs.league then return
        visible = false
        for each entry in m.actions
            if entry.kind = "publicGameRefresh"
                if entry.selected.id = view.selected.id then visible = true
            end if
        end for
        if visible then publicLoadGame(view.selected,true,view.section)
    end if
end sub
sub publicSportsResponse(context as Object, data as Dynamic)
    if Type(data) <> "roAssociativeArray"
        publicSportsFailed(context,"The sports source returned an invalid response.")
        return
    end if
    if data.schema <> 1 or data.provider <> "ESPN" or data.league <> context.league
        publicSportsFailed(context,"The sports source returned a different league.")
        return
    end if
    labels = []
    actions = []
    if context.kind = "sportsScores"
        if Type(data.events) <> "roArray" then return
        if data.events.Count() > 512 then return
        for each event in data.events
            if Type(event.home) = "roAssociativeArray" and Type(event.away) = "roAssociativeArray" and Type(event.status) = "roAssociativeArray"
                include = true
                if context.following then include = publicFollowing(event.home) or publicFollowing(event.away)
                if include and pId(event.id) and pString(event.name,1024)
                    label = pDisplay(event.away.name)+" "+pDisplay(event.away.score)+" — "+pDisplay(event.home.name)+" "+pDisplay(event.home.score)
                    labels.Push(label)
                    actions.Push({kind:"publicGame",event:event,league:context.league,account:m.accountGeneration,revision:m.publicRevision})
                    labels.Push(pDisplay(event.status.detail)+"  "+pDisplay(event.date))
                    actions.Push({kind:"publicGame",event:event,league:context.league,account:m.accountGeneration,revision:m.publicRevision})
                end if
            end if
        end for
        if labels.Count() = 0
            label = "No games were returned for this league and date"
            if context.following then label = "No returned games match the teams you follow"
            labels.Push(label)
            actions.Push({kind:"waitAccount"})
        end if
        labels.Push("Refresh scores")
        actions.Push({kind:"publicScores",following:context.following})
        labels.Push("Back")
        actions.Push({kind:"back"})
        rows(UCase(context.league)+" — "+m.publicDate,labels,actions)
        m.publicSportsView = {kind:"scores",following:context.following}
        m.publicSportsRefresh.control = "start"
    else if context.kind = "sportsStandings"
        m.publicSportsRefresh.control = "stop"
        if Type(data.groups) <> "roArray" then return
        if data.groups.Count() > 64 then return
        for each group in data.groups
            labels.Push(pDisplay(group.name))
            actions.Push({kind:"waitAccount"})
            if Type(group.entries) = "roArray"
                if group.entries.Count() <= 128
                    for each entry in group.entries
                        if Type(entry.team) = "roAssociativeArray"
                            labels.Push(pDisplay(entry.rank)+" "+pDisplay(entry.team.name))
                            actions.Push({kind:"publicTeam",team:entry.team})
                            stats = ""
                            if Type(entry.stats) = "roAssociativeArray"
                                count = 0
                                for each key in entry.stats
                                    if count < 8 then stats += key+": "+pDisplay(entry.stats[key])+"  "
                                    count = count + 1
                                end for
                            end if
                            if stats <> ""
                                labels.Push(stats)
                                actions.Push({kind:"publicTeam",team:entry.team})
                            end if
                        end if
                    end for
                end if
            end if
        end for
        if labels.Count() = 0
            labels.Push("Standings are not available yet")
            actions.Push({kind:"waitAccount"})
        end if
        labels.Push("Back")
        actions.Push({kind:"back"})
        rows(UCase(context.league)+" standings",labels,actions)
    else if context.kind = "sportsTeams"
        m.publicSportsRefresh.control = "stop"
        if Type(data.teams) <> "roArray" then return
        if data.teams.Count() > 256 then return
        for each team in data.teams
            if Type(team) = "roAssociativeArray"
                label = pDisplay(team.name)
                if publicFollowing(team) then label = "Following — "+label
                labels.Push(label)
                actions.Push({kind:"publicTeam",team:team})
            end if
        end for
        labels.Push("Back")
        actions.Push({kind:"back"})
        rows(UCase(context.league)+" teams",labels,actions)
    else if context.kind = "sportsGame"
        m.publicSportsRefresh.control = "stop"
        if pSportsPresentation(data,context.selected) = invalid
            publicSportsFailed(context,"The provider returned inconsistent game state or coverage. Retry this exact game.")
            return
        end if
        section = "Summary"
        if context.section <> invalid then section = context.section
        publicGameDetail(data,context.selected,section)
        if context.refresh = true and context.focus <> invalid
            if context.focus >= 0 and context.focus < m.actions.Count() then m.list.jumpToItem = context.focus
        end if
        return
    end if
    m.status.text = "Source: ESPN. These scores do not grant access to a broadcast."
    if context.refresh = true and context.focus <> invalid
        if context.focus >= 0 and context.focus < labels.Count() then m.list.jumpToItem = context.focus
    end if
end sub
sub publicSportsFailed(context as Object, message as String)
    if context.account <> m.accountGeneration or context.revision <> m.publicRevision or context.league <> m.publicPrefs.league then return
    m.publicSportsRefresh.control = "stop"
    view = m.publicSportsView
    if context.kind = "sportsGame" and Type(view) = "roAssociativeArray"
        if view.kind = "game" and view.account = m.accountGeneration and view.revision = m.publicRevision
            if pSportsSameFields(context.selected,view.selected,["league","id","homeId","awayId"])
                if pSportsPresentation(view.feed,view.selected) <> invalid
                    publicGameDetail(view.feed,view.selected,view.section,message)
                    return
                end if
            end if
        end if
    end if
    rows("Sports source unavailable",["Retry","Back"],[{kind:"publicSportsRetry",context:context},{kind:"back"}])
    m.status.text = message
end sub
function publicSportsScopeCurrent(action as Object) as Boolean
    if action.account <> m.accountGeneration or action.revision <> m.publicRevision then return false
    if Type(action.selected) <> "roAssociativeArray" then return false
    return action.selected.league = m.publicPrefs.league
end function
sub publicLoadGame(selectedEvent as Object, refresh as Boolean, section as String)
    context = {league:selectedEvent.league,selected:selectedEvent,refresh:refresh,section:section}
    if refresh then context.focus = m.list.itemFocused
    if not refresh then rows("Loading game",["Back"],[{kind:"back"}])
    publicRequest("sportsGame",{operation:"publicSportsEvent",league:selectedEvent.league,event:selectedEvent},context)
end sub
sub publicGameDetail(feed as Object, selectedEvent as Object, section as String, problem = "" as String)
    presentation = pSportsPresentation(feed,selectedEvent)
    if presentation = invalid
        m.status.text = "This saved game response could not be verified. Refresh this game."
        return
    end if
    event = feed.event
    labels = []
    actions = []
    scope = {feed:feed,selected:selectedEvent,account:m.accountGeneration,revision:m.publicRevision}
    for each sectionName in ["Summary","Stats","Plays","Coverage"]
        labels.Push(sectionName)
        actions.Push({kind:"publicGameSection",feed:feed,selected:selectedEvent,section:sectionName,problem:problem,account:scope.account,revision:scope.revision})
    end for
    values = []
    if section = "Summary"
        values.Push({label:"Score",value:pDisplay(event.away.name)+" "+pDisplay(event.away.score)+" — "+pDisplay(event.home.name)+" "+pDisplay(event.home.score)})
        values.Push({label:"Status",value:pDisplay(event.status.detail)})
        if event.date <> invalid then values.Push({label:"Start",value:pDisplay(event.date)})
        if event.venue <> invalid then values.Push({label:"Venue",value:pDisplay(event.venue)})
        for each fact in presentation.rows
            values.Push(fact)
        end for
        if presentation.rows.Count() = 0 then values.Push({label:"Reported game state",value:"Detailed game state has not been reported for this game."})
    else if section = "Stats"
        for each stat in event.stats
            home = "Not reported"
            away = "Not reported"
            if stat.home <> invalid then home = pDisplay(stat.home)
            if stat.away <> invalid then away = pDisplay(stat.away)
            values.Push({label:pDisplay(stat.label),value:away+" / "+home})
        end for
        if values.Count() = 0 then values.Push({label:"Statistics",value:"Statistics are not available for this game yet."})
    else if section = "Plays"
        for each play in event.plays
            if pSportsText(play.text,2048) then values.Push({label:pDisplay(play.clock),value:play.text})
        end for
        if values.Count() = 0 then values.Push({label:"Plays",value:"Plays are not available for this game yet."})
    else if section = "Coverage"
        values.Push({label:"Reported coverage",value:"Provider listings do not establish regional availability, subscription access or a playable stream."})
        if presentation.observedAt <> invalid then values.Push({label:"Observed by ESPN",value:presentation.observedAt})
        for each offer in presentation.offers
            labels.Push(offer.broadcaster+" · "+offer.medium)
            actions.Push({kind:"publicSportsCoverage",offer:offer,feed:feed,selected:selectedEvent,account:scope.account,revision:scope.revision})
        end for
        if presentation.offers.Count() = 0 then values.Push({label:"Coverage",value:"No coverage listings were reported for this game."})
    end if
    for each fact in values
        labels.Push(fact.label+": "+fact.value)
        actions.Push({kind:"publicSportsFact",title:fact.label,text:fact.value,feed:feed,selected:selectedEvent,account:scope.account,revision:scope.revision})
    end for
    for each team in [event.home,event.away]
        label = "Follow "+pDisplay(team.name)
        if publicFollowing(team) then label = "Following "+pDisplay(team.name)
        labels.Push(label)
        actions.Push({kind:"publicTeam",team:team})
    end for
    labels.Push("Refresh game")
    actions.Push({kind:"publicGameRefresh",selected:selectedEvent,section:section,account:scope.account,revision:scope.revision})
    labels.Push("Back")
    actions.Push({kind:"back"})
    rows(section+" — "+pDisplay(event.name),labels,actions)
    m.publicSportsView = {kind:"game",feed:feed,selected:selectedEvent,section:section,problem:problem,account:scope.account,revision:scope.revision}
    m.status.text = "ESPN · "+presentation.updatedAt+". Select a fact for the complete text."
    if presentation.stale then m.status.text = "Saved provider response. Refresh for current state. ESPN · "+presentation.updatedAt
    if problem <> ""
        m.status.text = problem+" Showing the previous provider response. Choose Refresh game to retry."
        m.publicSportsRefresh.control = "stop"
    else if presentation.phase = "in" or presentation.phase = "pre"
        m.publicSportsRefresh.control = "start"
    end if
end sub
sub publicSportsNotice(action as Object)
    if not publicSportsScopeCurrent(action) then return
    presentation = pSportsPresentation(action.feed,action.selected)
    if presentation = invalid
        m.status.text = "This saved game response could not be verified. Refresh this game."
        return
    end if
    heading = action.title
    message = action.text
    if action.kind = "publicSportsCoverage"
        match = invalid
        for each offer in presentation.offers
            if offer.url = action.offer.url and offer.broadcaster = action.offer.broadcaster and offer.medium = action.offer.medium then match = offer
        end for
        if match = invalid then return
        heading = match.broadcaster+" · "+match.medium
        message = match.note+Chr(10)+"Open the provider listing on your phone or another device:"+Chr(10)+match.url
    end if
    if not pString(heading,512) or not pString(message,4096) then return
    dialog = CreateObject("roSGNode","Dialog")
    dialog.title = heading
    dialog.message = message
    dialog.buttons = ["Close"]
    dialog.ObserveField("buttonSelected","closeProvider")
    m.top.dialog = dialog
end sub
function publicSportsRestore(previous as Object) as Boolean
    if Type(previous.actions) <> "roArray" then return false
    for each action in previous.actions
        if action.kind = "publicGameRefresh"
            if not publicSportsScopeCurrent(action)
                publicSportsMenu()
                m.status.text = "The account or Sports selection changed. Select this game again."
                return true
            end if
            publicLoadGame(action.selected,false,action.section)
            return true
        end if
    end for
    return false
end function
sub publicTeam(team as Object)
    name = pDisplay(team.name)
    label = "Follow "+name
    if publicFollowing(team) then label = "Unfollow "+name
    rows(name,[label,"Back"],[{kind:"publicFollow",team:team},{kind:"back"}])
    m.status.text = "Following is stored only on this TV."
end sub
function publicSportsAction(action as Object) as Boolean
    if action.kind = "publicSports"
        rememberScreen()
        publicSportsMenu()
    else if action.kind = "publicLeague"
        rememberScreen()
        publicLeagueMenu(action.league)
    else if action.kind = "publicSportsDate"
        keyboard("Sports date YYYY-MM-DD","publicSportsDate",false)
    else if action.kind = "publicScores"
        rememberScreen()
        m.publicSportsRefresh.control = "stop"
        publicFetchSports("sportsScores",false,action.following)
    else if action.kind = "publicStandings"
        rememberScreen()
        publicFetchSports("sportsStandings",false,false)
    else if action.kind = "publicTeams"
        rememberScreen()
        publicFetchSports("sportsTeams",false,false)
    else if action.kind = "publicGame"
        if action.account <> m.accountGeneration or action.revision <> m.publicRevision or action.league <> m.publicPrefs.league then return true
        m.publicSportsRefresh.control = "stop"
        rememberScreen()
        event = action.event
        if Type(event.home) <> "roAssociativeArray" or Type(event.away) <> "roAssociativeArray" then return true
        selectedEvent = {id:event.id,league:action.league,name:event.name,shortName:event.shortName,date:event.date,homeId:pDisplay(event.home.id),awayId:pDisplay(event.away.id),venue:event.venue,broadcasts:event.broadcasts}
        publicLoadGame(selectedEvent,false,"Summary")
    else if action.kind = "publicGameSection"
        if not publicSportsScopeCurrent(action) then return true
        rememberScreen()
        publicGameDetail(action.feed,action.selected,action.section,action.problem)
    else if action.kind = "publicSportsRetry"
        context = action.context
        if context.account = m.accountGeneration and context.revision = m.publicRevision and context.league = m.publicPrefs.league then publicRequest(context.kind,context.input,context)
    else if action.kind = "publicGameRefresh"
        if publicSportsScopeCurrent(action) then publicLoadGame(action.selected,true,action.section)
    else if action.kind = "publicSportsFact" or action.kind = "publicSportsCoverage"
        publicSportsNotice(action)
    else if action.kind = "publicTeam"
        rememberScreen()
        publicTeam(action.team)
    else if action.kind = "publicFollow"
        key = "espn:"+m.publicPrefs.league+":team:"+pDisplay(action.team.id)
        if not CreateObject("roRegex","^espn:(nhl|nfl|nba|mlb|wnba|epl|mls):team:[0-9]{1,20}$","").IsMatch(key) then return true
        retained = []
        found = false
        for each saved in m.publicPrefs.following
            if saved = key then found = true else retained.Push(saved)
        end for
        if not found and retained.Count()+m.publicPrefs.discoveryTargets.Count() < 256 then retained.Push(key)
        m.publicPrefs.following = retained
        publicSavePreferences(false)
        publicTeam(action.team)
    else
        return false
    end if
    return true
end function

' Display-only validation of the normalized ESPN event. This never creates a media grant.
function pSportsText(value as Dynamic, maximum as Integer) as Boolean
    if GetInterface(value,"ifString") = invalid then return false
    if Len(value.Trim()) = 0 then return false
    if CreateObject("roRegex","[[:cntrl:]]","").IsMatch(value) then return false
    bytes = CreateObject("roByteArray")
    bytes.FromAsciiString(value)
    return bytes.Count() <= maximum
end function
function pSportsOptionalText(value as Dynamic, maximum as Integer) as Boolean
    if value = invalid then return true
    return pSportsText(value,maximum)
end function
function pSportsNumeric(value as Dynamic) as Boolean
    if not pSportsText(value,20) then return false
    return CreateObject("roRegex","^[0-9]{1,20}$","").IsMatch(value)
end function
function pSportsCount(value as Dynamic, minimum as Integer, maximum as Integer) as Boolean
    if value = invalid then return true
    if not pHas(["Integer","roInt","LongInteger","roLongInteger","Float","roFloat","Double","roDouble"],Type(value)) then return false
    if value < minimum or value > maximum then return false
    return value = Int(value)
end function
function pSportsBoolean(value as Dynamic) as Boolean
    return Type(value) = "Boolean" or Type(value) = "roBoolean"
end function
function pSportsTime(value as Dynamic) as Dynamic
    if not pSportsText(value,64) then return invalid
    if not CreateObject("roRegex","^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}([.][0-9]+)?Z$","").IsMatch(value) then return invalid
    date = CreateObject("roDateTime")
    date.FromISO8601String(value)
    seconds = date.AsSeconds()
    if seconds <= 0 then return invalid
    return seconds
end function
function pSportsSameFields(firstValue as Dynamic, secondValue as Dynamic, fields as Object) as Boolean
    if Type(firstValue) <> "roAssociativeArray" or Type(secondValue) <> "roAssociativeArray" then return false
    for each key in fields
        if FormatJson(firstValue[key]) <> FormatJson(secondValue[key]) then return false
    end for
    return true
end function
function pSportsTeam(event as Object, id as Dynamic) as Dynamic
    if id = event.home.id then return event.home.name
    if id = event.away.id then return event.away.name
    return invalid
end function
sub pSportsRow(outputRows as Object, label as String, value as Dynamic)
    if value <> invalid then outputRows.Push({label:label,value:pDisplay(value)})
end sub
function pSportsPresentation(data as Dynamic, expected as Dynamic, nowSeconds = invalid as Dynamic) as Dynamic
    if Type(data) <> "roAssociativeArray" or Type(expected) <> "roAssociativeArray" then return invalid
    paths = {nhl:"hockey/nhl",nfl:"football/nfl",nba:"basketball/nba",mlb:"baseball/mlb",wnba:"basketball/wnba",epl:"soccer/eng.1",mls:"soccer/usa.1"}
    sports = {nhl:"hockey",nfl:"football",nba:"basketball",mlb:"baseball",wnba:"basketball",epl:"soccer",mls:"soccer"}
    league = expected.league
    if not pHas(["nhl","nfl","nba","mlb","wnba","epl","mls"],league) then return invalid
    if data.schema <> 1 or data.provider <> "ESPN" or data.league <> league then return invalid
    event = data.event
    if Type(event) <> "roAssociativeArray" then return invalid
    if event.league <> league or not pSportsNumeric(event.id) or event.id <> expected.id then return invalid
    if Type(event.home) <> "roAssociativeArray" or Type(event.away) <> "roAssociativeArray" or Type(event.status) <> "roAssociativeArray" then return invalid
    if not pSportsNumeric(event.home.id) or not pSportsNumeric(event.away.id) then return invalid
    if event.home.id <> expected.homeId or event.away.id <> expected.awayId or event.home.id = event.away.id then return invalid
    if not pSportsText(event.home.name,256) or not pSportsText(event.away.name,256) then return invalid
    if Type(event.plays) <> "roArray" or Type(event.stats) <> "roArray" then return invalid
    if event.plays.Count() > 1000 or event.stats.Count() > 50 then return invalid
    phase = "unknown"
    if pHas(["pre","in","post"],event.status.state) then phase = event.status.state
    stamp = pSportsTime(data.fetchedAt)
    if nowSeconds = invalid then nowSeconds = CreateObject("roDateTime").AsSeconds()
    if stamp = invalid then return invalid
    if stamp > nowSeconds+30 then return invalid
    if data.stale <> invalid
        if not pSportsBoolean(data.stale) then return invalid
    end if
    stale = data.stale = true or nowSeconds-stamp > 120
    output = {rows:[],offers:[],observedAt:invalid,updatedAt:data.fetchedAt,stale:stale,phase:phase}
    sport = sports[league]
    capability = data.capability
    if capability <> invalid
        if Type(capability) <> "roAssociativeArray" then return invalid
        if capability.providerId <> "espn" or capability.competition <> league or capability.sport <> sport then return invalid
        if capability.scoreboard <> true or capability.details <> true or capability.standings <> true then return invalid
        if capability.playByPlay <> "whenProvided" or capability.dataAuthorization <> "operatorEvidenceRequired" then return invalid
        if capability.termsUrl <> "https://disneytermsofuse.com/english/" then return invalid
    end if
    progression = data.progression
    football = invalid
    state = invalid
    if progression <> invalid
        if Type(progression) <> "roAssociativeArray" then return invalid
        if progression.periods <> invalid
            if Type(progression.periods) <> "roArray" then return invalid
            if progression.periods.Count() > 50 then return invalid
            index = 0
            for each period in progression.periods
                if Type(period) <> "roAssociativeArray" then return invalid
                if not pSportsOptionalText(period.away,64) or not pSportsOptionalText(period.home,64) then return invalid
                away = "Not reported"
                home = "Not reported"
                if period.away <> invalid then away = period.away
                if period.home <> invalid then home = period.home
                output.rows.Push({label:"Period "+(index+1).ToStr(),value:event.away.name+": "+away+" · "+event.home.name+": "+home})
                index = index+1
            end for
        end if
        football = progression.football
        state = progression.state
    end if
    if football <> invalid
        if Type(football) <> "roAssociativeArray" or sport <> "football" or phase <> "in" then return invalid
        possession = pSportsTeam(event,football.possessionTeamId)
        if possession = invalid or not pSportsText(football.downAndDistance,256) then return invalid
        pSportsRow(output.rows,"Possession",possession)
        pSportsRow(output.rows,"Down and distance",football.downAndDistance)
        if not pSportsCount(football.yardsToEndzone,0,100) then return invalid
        if football.yardsToEndzone <> invalid then pSportsRow(output.rows,"Ball",football.yardsToEndzone.ToStr()+" yards to the end zone")
        if football.firstDown <> invalid
            firstDown = football.firstDown
            if Type(firstDown) <> "roAssociativeArray" then return invalid
            if not pSportsCount(firstDown.yardsToGain,0,100) or not pSportsCount(firstDown.yardsToEndzone,0,100) then return invalid
            if firstDown.yardsToGain <> invalid and firstDown.yardsToEndzone <> invalid then pSportsRow(output.rows,"First-down line",firstDown.yardsToGain.ToStr()+" yards to gain · "+firstDown.yardsToEndzone.ToStr()+" yards to the end zone")
        end if
    end if
    if state <> invalid
        if Type(state) <> "roAssociativeArray" then return invalid
        if state.sport <> sport or state.phase <> phase then return invalid
        phases = {"pre":"Before the game","in":"In progress","post":"Completed","unknown":"Not reported"}
        pSportsRow(output.rows,"Game state",phases[phase])
        if not pSportsCount(event.status.period,0,50) then return invalid
        pSportsRow(output.rows,"Current period",event.status.period)
        if event.status.clock <> ""
            if not pSportsOptionalText(event.status.clock,64) then return invalid
            pSportsRow(output.rows,"Clock",event.status.clock)
        end if
        if state.possessionTeamId <> invalid
            possession = pSportsTeam(event,state.possessionTeamId)
            if phase <> "in" or possession = invalid then return invalid
            if football <> invalid
                if football.possessionTeamId <> state.possessionTeamId then return invalid
            else
                pSportsRow(output.rows,"Possession",possession)
            end if
        end if
        latest = state.latestPlay
        if latest <> invalid
            if Type(latest) <> "roAssociativeArray" or event.plays.Count() = 0 then return invalid
            if not pSportsNumeric(latest.id) or not pSportsBoolean(latest.scoring) then return invalid
            if not pSportsSameFields(latest,event.plays[event.plays.Count()-1],["id","text","period","clock","homeScore","awayScore","scoring","teamId"]) then return invalid
            if latest.teamId <> invalid
                if pSportsTeam(event,latest.teamId) = invalid then return invalid
            end if
            if not pSportsCount(latest.period,0,50) or not pSportsOptionalText(latest.clock,64) then return invalid
            if not pSportsOptionalText(latest.homeScore,64) or not pSportsOptionalText(latest.awayScore,64) then return invalid
            if not pSportsText(latest.text,2048) then return invalid
            output.rows.Push({label:"Latest reported play",value:latest.text})
        end if
        if state.metrics <> invalid
            if Type(state.metrics) <> "roArray" then return invalid
            if state.metrics.Count() > 6 then return invalid
            for each metric in state.metrics
                if Type(metric) <> "roAssociativeArray" then return invalid
                if not pSportsText(metric.name,256) or not pSportsText(metric.label,512) then return invalid
                if not pSportsOptionalText(metric.home,512) or not pSportsOptionalText(metric.away,512) then return invalid
                matched = false
                for each stat in event.stats
                    if pSportsSameFields(metric,stat,["name","label","home","away"]) then matched = true
                end for
                if not matched then return invalid
                if metric.home <> invalid or metric.away <> invalid
                    away = "Not reported"
                    home = "Not reported"
                    if metric.away <> invalid then away = metric.away
                    if metric.home <> invalid then home = metric.home
                    output.rows.Push({label:metric.label,value:event.away.name+": "+away+" · "+event.home.name+": "+home})
                end if
            end for
        end if
        baseball = state.baseball
        if baseball <> invalid
            if Type(baseball) <> "roAssociativeArray" or sport <> "baseball" or latest = invalid then return invalid
            if not pSportsNumeric(baseball.playId) then return invalid
            if baseball.playId <> latest.id then return invalid
            if not pSportsCount(baseball.inning,1,50) or not pSportsOptionalText(baseball.half,16) then return invalid
            inningText = ""
            if baseball.half <> invalid
                if not pHas(["top","bottom"],baseball.half) then return invalid
                inningText = baseball.half
            end if
            if baseball.inning <> invalid then inningText += " "+baseball.inning.ToStr()
            if inningText <> "" then pSportsRow(output.rows,"Inning",inningText.Trim())
            for each field in [{key:"balls",label:"Balls",maximum:4},{key:"strikes",label:"Strikes",maximum:3},{key:"outs",label:"Outs",maximum:3}]
                if not pSportsCount(baseball[field.key],0,field.maximum) then return invalid
                pSportsRow(output.rows,field.label,baseball[field.key])
            end for
            for each field in [{key:"onFirst",label:"First base"},{key:"onSecond",label:"Second base"},{key:"onThird",label:"Third base"}]
                occupancy = baseball[field.key]
                if occupancy <> invalid
                    if not pSportsBoolean(occupancy) then return invalid
                    label = "Empty"
                    if occupancy then label = "Occupied"
                    pSportsRow(output.rows,field.label,label)
                end if
            end for
        end if
    end if
    coverage = data.coverage
    if coverage <> invalid
        if Type(coverage) <> "roAssociativeArray" then return invalid
        identity = coverage.event
        if Type(identity) <> "roAssociativeArray" then return invalid
        if identity.providerId <> "espn" or identity.league <> league or identity.id <> event.id then return invalid
        if identity.homeId <> event.home.id or identity.awayId <> event.away.id then return invalid
        if coverage.sourceUrl <> "https://site.api.espn.com/apis/site/v2/sports/"+paths[league]+"/summary?event="+event.id then return invalid
        observed = pSportsTime(coverage.observedAt)
        if observed = invalid then return invalid
        if observed > nowSeconds+30 then return invalid
        output.observedAt = coverage.observedAt
        if Type(coverage.offers) <> "roArray" then return invalid
        if coverage.offers.Count() > 32 then return invalid
        providerPath = league+"/game"
        if sport = "soccer" then providerPath = "soccer/match"
        link = "https://www.espn.com/"+providerPath+"/_/gameId/"+event.id
        seen = {}
        for each offer in coverage.offers
            if Type(offer) <> "roAssociativeArray" then return invalid
            if offer.sourceUrl <> link or offer.territory <> "unverified" or offer.carriage <> "providerListing" then return invalid
            if offer.entitlement <> "unknown" or offer.playback <> "sourceOnly" then return invalid
            if not pHas(["television","radio","online","unknown"],offer.medium) then return invalid
            if not pSportsText(offer.id,256) or not pSportsText(offer.broadcaster,160) then return invalid
            if seen.DoesExist(offer.id) then return invalid
            seen[offer.id] = true
            if not pSportsOptionalText(offer.market,64) or not pSportsOptionalText(offer.language,16) then return invalid
            if not pSportsOptionalText(offer.reportedCountry,2) then return invalid
            if offer.reportedCountry <> invalid
                if not CreateObject("roRegex","^[A-Z]{2}$","").IsMatch(offer.reportedCountry) then return invalid
            end if
            note = ""
            if offer.market <> invalid then note += offer.market+" · "
            if offer.reportedCountry <> invalid then note += "Reported region: "+offer.reportedCountry+" · "
            if offer.language <> invalid then note += offer.language+" · "
            note += "Access and territory unverified"
            output.offers.Push({broadcaster:offer.broadcaster,medium:offer.medium,note:note,url:link})
        end for
    end if
    return output
end function

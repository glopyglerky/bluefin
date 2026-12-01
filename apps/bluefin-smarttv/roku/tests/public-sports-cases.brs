' Load this file with the shipped PublicSports.brs and source/public-policy.brs.
' Synthetic normalized records only; no HTTP, accounts or playback.
function RunPublicSportsCases() as Object
    result = {passed:0,failures:[]}
    expected = {league:"mlb",id:"401907965",homeId:"22",awayId:"15"}
    now = pSportsTime("2026-11-29T22:00:30Z")
    feed = pSportsFixture()
    presentation = pSportsPresentation(feed,expected,now)
    pSportsCheck(result,presentation <> invalid,"exact state is admitted")
    if presentation = invalid then return result
    pSportsCheck(result,presentation.offers.Count() = 1 and presentation.offers[0].medium = "radio","radio remains a provider listing")
    pSportsCheck(result,presentation.offers[0].url = "https://www.espn.com/mlb/game/_/gameId/401907965","only canonical provider handoff")
    pSportsCheck(result,pSportsRowValue(presentation.rows,"Balls") = "0","reported zero is preserved")
    pSportsCheck(result,pSportsRowValue(presentation.rows,"First base") = "Empty","reported false is Empty")
    pSportsCheck(result,pSportsRowValue(presentation.rows,"Second base") = "Occupied","reported true is Occupied")
    pSportsCheck(result,pSportsRowValue(presentation.rows,"Third base") = invalid,"unreported base stays absent")
    changes = [{key:"id",value:"502"},{key:"text",value:"Different play."},{key:"period",value:9},{key:"clock",value:"0:01"},{key:"homeScore",value:"4"},{key:"awayScore",value:"6"},{key:"scoring",value:false},{key:"teamId",value:"22"}]
    for each change in changes
        value = pSportsFixture()
        value.progression.state.latestPlay[change.key] = change.value
        pSportsCheck(result,pSportsPresentation(value,expected,now) = invalid,"substituted latest play "+change.key)
    end for
    value = pSportsFixture()
    value.progression.state.phase = "post"
    pSportsCheck(result,pSportsPresentation(value,expected,now) = invalid,"phase must match the event")
    value = pSportsFixture()
    value.event.status.state = "post"
    value.progression.state.phase = "post"
    pSportsCheck(result,pSportsPresentation(value,expected,now) = invalid,"possession is live only")
    value = pSportsFixture()
    value.progression.state.possessionTeamId = "99"
    pSportsCheck(result,pSportsPresentation(value,expected,now) = invalid,"possession is an exact participant")
    for each change in [{key:"playId",value:"499"},{key:"inning",value:51},{key:"balls",value:5},{key:"strikes",value:4},{key:"outs",value:4},{key:"half",value:"middle"},{key:"onFirst",value:1}]
        value = pSportsFixture()
        value.progression.state.baseball[change.key] = change.value
        pSportsCheck(result,pSportsPresentation(value,expected,now) = invalid,"invalid baseball "+change.key)
    end for
    value = pSportsFixture()
    value.progression.state.metrics[0].home = "100"
    pSportsCheck(result,pSportsPresentation(value,expected,now) = invalid,"metric must match this event")
    value = pSportsFixture()
    value.coverage.event.homeId = "99"
    pSportsCheck(result,pSportsPresentation(value,expected,now) = invalid,"coverage must match both teams")
    for each change in [{key:"sourceUrl",value:"https://www.espn.com/mlb/game/_/gameId/401907965?play=1"},{key:"territory",value:"verified"},{key:"playback",value:"direct"},{key:"entitlement",value:"authorized"},{key:"reportedCountry",value:"USA"}]
        value = pSportsFixture()
        value.coverage.offers[0][change.key] = change.value
        pSportsCheck(result,pSportsPresentation(value,expected,now) = invalid,"coverage rejects "+change.key)
    end for
    value = pSportsFixture()
    value.coverage.offers.Push(ParseJson(FormatJson(value.coverage.offers[0])))
    pSportsCheck(result,pSportsPresentation(value,expected,now) = invalid,"duplicate listings rejected")
    value = pSportsFixture()
    value.coverage.offers = []
    for index = 0 to 31
        offer = ParseJson(FormatJson(feed.coverage.offers[0]))
        offer.id = "entry-"+index.ToStr()
        value.coverage.offers.Push(offer)
    end for
    pSportsCheck(result,pSportsPresentation(value,expected,now) <> invalid,"32 bounded listings remain available")
    value.coverage.offers.Push(ParseJson(FormatJson(feed.coverage.offers[0])))
    pSportsCheck(result,pSportsPresentation(value,expected,now) = invalid,"33 listings rejected")
    value = pSportsPresentation(feed,expected,now+121)
    pSportsCheck(result,value.stale,"aged state is visibly saved")
    value = pSportsFixture()
    value.fetchedAt = "2099-01-01T00:00:00Z"
    pSportsCheck(result,pSportsPresentation(value,expected,now) = invalid,"future metadata is not current")
    value = pSportsFixture()
    value.Delete("progression")
    value.Delete("coverage")
    value.Delete("capability")
    presentation = pSportsPresentation(value,expected,now)
    pSportsCheck(result,presentation <> invalid,"older base envelopes remain readable")
    pSportsCheck(result,presentation.rows.Count() = 0,"missing state is not fabricated")
    return result
end function
function pSportsFixture() as Object
    return ParseJson("{""schema"":1,""provider"":""ESPN"",""league"":""mlb"",""fetchedAt"":""2026-11-29T22:00:00Z"",""stale"":false,""event"":{""id"":""401907965"",""league"":""mlb"",""name"":""Atlanta at Philadelphia"",""shortName"":""ATL @ PHI"",""date"":""2026-11-29T22:00:00Z"",""home"":{""id"":""22"",""name"":""Philadelphia"",""score"":""3""},""away"":{""id"":""15"",""name"":""Atlanta"",""score"":""5""},""status"":{""state"":""in"",""detail"":""Top 8th"",""period"":8,""clock"":null},""venue"":""Fixture park"",""broadcasts"":[""Reported station""],""stats"":[{""name"":""hits"",""label"":""Hits"",""away"":""8"",""home"":""6""}],""plays"":[{""id"":""501"",""text"":""Solo home run."",""period"":8,""clock"":null,""homeScore"":""3"",""awayScore"":""5"",""scoring"":true,""teamId"":""15""}]},""capability"":{""providerId"":""espn"",""competition"":""mlb"",""sport"":""baseball"",""scoreboard"":true,""details"":true,""standings"":true,""playByPlay"":""whenProvided"",""dataAuthorization"":""operatorEvidenceRequired"",""termsUrl"":""https://disneytermsofuse.com/english/""},""progression"":{""periods"":[{""away"":""1"",""home"":null}],""state"":{""sport"":""baseball"",""phase"":""in"",""possessionTeamId"":""15"",""latestPlay"":{""id"":""501"",""text"":""Solo home run."",""period"":8,""clock"":null,""homeScore"":""3"",""awayScore"":""5"",""scoring"":true,""teamId"":""15""},""metrics"":[{""name"":""hits"",""label"":""Hits"",""away"":""8"",""home"":""6""}],""baseball"":{""playId"":""501"",""inning"":8,""half"":""top"",""balls"":0,""strikes"":1,""outs"":2,""onFirst"":false,""onSecond"":true}}},""coverage"":{""event"":{""providerId"":""espn"",""league"":""mlb"",""id"":""401907965"",""homeId"":""22"",""awayId"":""15""},""sourceUrl"":""https://site.api.espn.com/apis/site/v2/sports/baseball/mlb/summary?event=401907965"",""observedAt"":""2026-11-29T22:00:00Z"",""offers"":[{""id"":""espn:mlb:401907965:broadcast:0"",""broadcaster"":""Reported radio"",""medium"":""radio"",""reportedCountry"":""US"",""language"":""en"",""territory"":""unverified"",""carriage"":""providerListing"",""entitlement"":""unknown"",""playback"":""sourceOnly"",""sourceUrl"":""https://www.espn.com/mlb/game/_/gameId/401907965""}]}}")
end function
function pSportsRowValue(rows as Object, label as String) as Dynamic
    for each row in rows
        if row.label = label then return row.value
    end for
    return invalid
end function
sub pSportsCheck(result as Object, condition as Boolean, label as String)
    if condition then result.passed = result.passed+1 else result.failures.Push(label)
end sub

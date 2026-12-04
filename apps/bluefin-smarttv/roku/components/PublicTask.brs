' Isolated account-free service. This Task never sees a library session or token.
sub init()
    m.top.functionName = "execute"
end sub
function publicFailure(message as String) as Object
    return {ok:false, message:message}
end function
sub execute()
    m.port = CreateObject("roMessagePort")
    m.top.ObserveField("cancel", m.port)
    m.seed = pSeed()
    request = m.top.request
    if m.seed = invalid or Type(request) <> "roAssociativeArray"
        m.top.result = publicFailure("The packaged public catalog is invalid.")
        return
    end if
    if not pPreferences(request.preferences)
        m.top.result = publicFailure("Review your public source settings.")
        return
    end if
    m.prefs = request.preferences
    m.freeTVEnabled = request.freeTVEnabled = true
    if request.mode = "youtubeCatalog"
        m.top.result = readYouTube(request.input)
    else if request.mode = "chapters"
        m.top.result = collectChapters(request.item)
    else
        m.top.result = readPublic(request.input)
    end if
end sub
function readPublic(input as Dynamic) as Object
    if m.top.cancel then return publicFailure("This public action was canceled.")
    if Type(input) <> "roAssociativeArray" then return publicFailure("Invalid public request.")
    allowed = ["publicLiveGuide","publicLiveDirectoryBrowse","publicLiveDirectoryPlan","freeLibraryResource","externalSourceResource","freeLibraryReadText","freeLibraryBrowse","freeLibraryPlan","externalSourceInspect","externalSourceBrowse","externalSourcePlan","publicSportsScoreboard","publicSportsTeams","publicSportsStandings","publicSportsEvent","publicSportsDirectory","publicSportsCompetitionInfo","publicSportsCompetition","publicSportsEventContests","publicSportsContest"]
    if not pHas(allowed, input.operation) then return publicFailure("Unsupported public operation.")
    if input.operation = "freeLibraryReadText"
        if input.Count() <> 6 then return publicFailure("Book reads accept only a reviewed identity and current source choices.")
        for each field in ["operation","sourceId","itemId","country","enabled","freeLibrariesEnabled"]
            if not input.DoesExist(field) then return publicFailure("The book request is incomplete.")
        end for
        if input.sourceId <> "gutenberg" or input.country <> "US" then return publicFailure("Choose an enabled reviewed US book.")
        if not pHas(["book-11","book-1342"],input.itemId) then return publicFailure("This book has no reviewed complete edition.")
    end if
    if pHas(["publicLiveDirectoryBrowse","publicLiveDirectoryPlan"],input.operation)
        if not m.freeTVEnabled or not m.prefs.directoryEnabled then return publicFailure("The public channel directory is off.")
        if input.providerId <> "iptv-org" or input.freeTVEnabled <> true or input.enabled <> true or input.country <> m.prefs.directoryCountry then return publicFailure("The public channel settings changed.")
        if input.operation = "publicLiveDirectoryPlan"
            if not pDirectoryId(input.channelId) then return publicFailure("Choose an exact public channel.")
        end if
    end if
    if pHas(["publicSportsDirectory","publicSportsCompetitionInfo","publicSportsCompetition","publicSportsEventContests","publicSportsContest"],input.operation)
        if not pG3Request(input) then return publicFailure("Invalid exact Sports discovery selection.")
    end if
    if input.operation = "publicLiveGuide"
        if not m.freeTVEnabled or input.Count() <> 2 or Type(input.channelIds) <> "roArray" then return publicFailure("Invalid public guide selection.")
        if input.channelIds.Count() < 1 or input.channelIds.Count() > 40 then return publicFailure("Invalid guide window.")
        for each id in input.channelIds
            if id <> "public-live-ebs" and id <> "public-live-ebsplus"
                if not m.prefs.directoryEnabled or not pDirectoryId(id) then return publicFailure("Invalid public guide channel.")
            end if
        end for
    end if
    body = FormatJson(input)
    if Len(body) > 16384 then return publicFailure("The public request is too large.")
    if input.sourceId <> invalid
        if not pId(input.sourceId) then return publicFailure("Invalid public source.")
        if not pEnabled(m.seed, m.prefs, input.sourceId) then return publicFailure("This source is off or unavailable in your content country.")
        if input.enabled <> true or input.freeLibrariesEnabled <> true or input.country <> m.prefs.country then return publicFailure("The source settings changed.")
    end if
    local = pOffline(m.seed, input)
    if local <> invalid then return {ok:true, data:local, packaged:true}
    config = ParseJson(ReadAsciiFile("pkg:/source/public-service.json"))
    if Type(config) <> "roAssociativeArray" then return publicFailure("Online public browsing is unavailable in this package.")
    if config.schema <> 1 or not pPublicURL(config.base) then return publicFailure("Online public browsing is unavailable in this package. The reviewed catalog remains available.")
    origin = config.base
    if Right(origin,1) = "/" then origin = Left(origin,Len(origin)-1)
    if not CreateObject("roRegex", "^https://[a-zA-Z0-9.-]+(:443)?$", "").IsMatch(origin) then return publicFailure("Invalid public service configuration.")
    transfer = CreateObject("roUrlTransfer")
    transfer.SetMessagePort(m.port)
    transfer.SetCertificatesFile("common:/certs/ca-bundle.crt")
    transfer.EnablePeerVerification(true)
    transfer.EnableHostVerification(true)
    transfer.SetMinimumTransferRate(512, 15)
    transfer.SetUrl(origin + "/Bluefin/Public/v1/read")
    transfer.AddHeader("Content-Type", "application/json")
    transfer.AddHeader("Accept", "application/json")
    transfer.AddHeader("User-Agent", "Bluefin-Roku-Public/1")
    if not transfer.AsyncPostFromString(body) then return publicFailure("Public browsing could not start.")
    clock = CreateObject("roTimespan")
    clock.Mark()
    deadline = 25000
    if input.operation = "freeLibraryReadText" then deadline = 18000
    if pHas(["freeLibraryResource","externalSourceResource","publicLiveGuide"],input.operation) or input.sourceId = "gutenberg" then deadline = 35000
    while clock.TotalMilliseconds() < deadline
        if m.top.cancel
            transfer.AsyncCancel()
            return publicFailure("This public action was canceled.")
        end if
        event = wait(250, m.port)
        if Type(event) = "roUrlEvent"
            if event.GetSourceIdentity() = transfer.GetIdentity()
                code = event.GetResponseCode()
                if code <> 200
                    if code = 429 or code = 503 then return {ok:false, message:"Public browsing is busy. Retry after the displayed delay.", retrySeconds:60}
                    return publicFailure("The public source is unavailable (" + code.ToStr() + "). Retry or open its original page.")
                end if
                text = event.GetString()
                limit = 2097152
                if pHas(["freeLibraryResource","externalSourceResource"],input.operation) then limit = 12582912
                bytes = CreateObject("roByteArray")
                bytes.FromAsciiString(text)
                if bytes.Count() > limit then return publicFailure("The public response exceeds the TV limit.")
                value = ParseJson(text)
                if Type(value) <> "roAssociativeArray" then return publicFailure("The public source returned invalid data.")
                if input.operation = "freeLibraryReadText"
                    if not pBookRecord(value,input.itemId) then return publicFailure("The complete reviewed text could not be verified.")
                end if
                if pHas(["freeLibraryResource","externalSourceResource"],input.operation)
                    if not pResourceRecord(value,input) then return publicFailure("The complete resource could not be verified.")
                end if
                if input.operation = "publicLiveDirectoryBrowse"
                    if not pDirectoryPage(value,m.prefs.directoryCountry) then return publicFailure("The directory response could not be verified.")
                else if input.operation = "publicLiveDirectoryPlan"
                    if not pDirectoryChannel(value,input.channelId) then return publicFailure("The selected public channel changed.")
                    if m.prefs.directoryCountry <> "unselected" and value.country <> m.prefs.directoryCountry then return publicFailure("The channel no longer matches the selected country.")
                end if
                return {ok:true, data:value, packaged:false}
            end if
        end if
    end while
    transfer.AsyncCancel()
    return publicFailure("The public source did not respond in time.")
end function
function collectChapters(book as Dynamic) as Object
    if not pVisible(m.seed, m.prefs, book) then return publicFailure("This book is unavailable.")
    if book.hasChildren <> true or book.kind <> "audiobook" then return publicFailure("This item is not a chapter collection.")
    items = []
    seen = {}
    cursors = {}
    cursor = book.catalogCursor
    for pageNumber = 0 to 127
        if m.top.cancel then return publicFailure("This book request was canceled.")
        extra = {}
        if cursor <> invalid then extra.cursor = cursor
        if pFindCustom(m.prefs, book.sourceId) = invalid then extra.parentItemId = book.id
        response = readPublic(pInput(m.prefs, book.sourceId, "Browse", extra))
        if not response.ok then return response
        page = response.data
        if not pPageRecord(page, book.sourceId) then return publicFailure("The source returned an invalid chapter page.")
        for each item in page.items
            if seen.DoesExist(item.id) then return publicFailure("The source repeated a chapter.")
            seen[item.id] = true
            if seen.Count() > 500 then return publicFailure("This book exceeds the 500-chapter limit.")
            if pVisible(m.seed, m.prefs, item) and pHas(item.permittedActions, "play")
                if item.kind = "audiobook" or item.kind = "audio" then items.Push(item)
            end if
        end for
        if page.nextCursor = invalid or page.nextCursor = "" then return {ok:true, data:{items:items}}
        if cursors.DoesExist(page.nextCursor) then return publicFailure("The source repeated a chapter cursor.")
        cursors[page.nextCursor] = true
        cursor = page.nextCursor
    end for
    return publicFailure("This book exceeds the 128-page limit.")
end function

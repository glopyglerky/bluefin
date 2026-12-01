' Only a configured anonymous Catalog GET route is available to this Task.
function readYouTube(input as Dynamic) as Object
    if m.top.cancel then return publicFailure("This YouTube request was canceled.")
    if not pYTKeys(input,["source","cursor","sourceId"]) then return publicFailure("Invalid YouTube catalog request.")
    source = pYTSource(input.source)
    if source = invalid then return publicFailure("Enter a public YouTube source.")
    if input.cursor <> invalid
        if not pYTCursor(input.cursor) then return publicFailure("Invalid YouTube page cursor.")
    end if
    if not m.prefs.enabled then return publicFailure("Enable Free libraries before browsing YouTube.")
    if input.sourceId <> invalid
        if not pId(input.sourceId) then return publicFailure("Invalid YouTube source identity.")
        if not pEnabled(m.seed,m.prefs,input.sourceId) then return publicFailure("This YouTube source is off.")
        saved = pFindCustom(m.prefs,input.sourceId)
        if saved = invalid then return publicFailure("This YouTube source was removed.")
        if saved.descriptor.kind <> "youtube" then return publicFailure("This is not a YouTube source.")
        if not pYTSame(pYTPrepare(saved.descriptor.url),source) then return publicFailure("This YouTube source changed.")
    end if
    config = ParseJson(ReadAsciiFile("pkg:/source/public-service.json"))
    if Type(config) <> "roAssociativeArray" then return publicFailure("The public YouTube catalog service is not configured in this package.")
    if config.schema <> 1 or not pPublicURL(config.base) then return publicFailure("The public YouTube catalog service is not configured in this package.")
    origin = config.base
    if Right(origin,1) = "/" then origin = Left(origin,Len(origin)-1)
    if not CreateObject("roRegex","^https://[a-zA-Z0-9.-]+(:443)?$","").IsMatch(origin) then return publicFailure("Invalid public service configuration.")
    transfer = CreateObject("roUrlTransfer")
    transfer.SetMessagePort(m.port)
    transfer.SetCertificatesFile("common:/certs/ca-bundle.crt")
    transfer.EnablePeerVerification(true)
    transfer.EnableHostVerification(true)
    transfer.SetMinimumTransferRate(512,30)
    url = origin + "/Bluefin/Public/YouTube/Catalog/" + source.kind + "/" + transfer.Escape(source.id)
    if input.cursor <> invalid then url += "?cursor=" + input.cursor
    transfer.SetUrl(url)
    transfer.AddHeader("Accept","application/json")
    transfer.AddHeader("User-Agent","Bluefin-Roku-Public/1")
    if not transfer.AsyncGetToString() then return publicFailure("The YouTube catalog request could not start.")
    clock = CreateObject("roTimespan")
    clock.Mark()
    while clock.TotalMilliseconds() < 30000
        if m.top.cancel
            transfer.AsyncCancel()
            return publicFailure("This YouTube request was canceled.")
        end if
        event = wait(250,m.port)
        if Type(event) = "roUrlEvent"
            if event.GetSourceIdentity() = transfer.GetIdentity()
                code = event.GetResponseCode()
                if code <> 200
                    if code = 429 or code = 503 then return {ok:false,message:"The YouTube catalog is busy. Retry after the displayed delay.",retrySeconds:60}
                    return publicFailure("The YouTube catalog is unavailable (" + code.ToStr() + ").")
                end if
                text = event.GetString()
                if pYTBytes(text) > 65536 then return publicFailure("The YouTube page exceeds the TV limit.")
                value = ParseJson(text)
                if not pYTPage(value,source) then return publicFailure("The public YouTube page could not be verified.")
                return {ok:true,data:value}
            end if
        end if
    end while
    transfer.AsyncCancel()
    return publicFailure("YouTube did not respond in time. Retry or open its original source.")
end function

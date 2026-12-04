' Public catalog guards shared by the SceneGraph renderer and anonymous Task.
' The package is an exact reviewed Rust catalog export, never a saved remote feed.
function pString(value as Dynamic, maximum as Integer) as Boolean
    if GetInterface(value, "ifString") = invalid then return false
    return Len(value) <= maximum
end function
function pId(value as Dynamic) as Boolean
    if not pString(value, 256) then return false
    if Len(value) = 0 then return false
    return not CreateObject("roRegex", "[[:cntrl:]]", "").IsMatch(value)
end function
function pHas(values as Dynamic, needle as Dynamic) as Boolean
    if Type(values) <> "roArray" then return false
    for each value in values
        if value = needle then return true
    end for
    return false
end function
function pCountry(value as Dynamic) as Boolean
    if not pString(value, 10) then return false
    if value = "unselected" then return true
    return CreateObject("roRegex", "^[A-Z]{2}$", "").IsMatch(value)
end function
function pCountries(values as Dynamic) as Boolean
    if Type(values) <> "roArray" then return false
    if values.Count() > 256 then return false
    for each value in values
        if not pString(value, 2) then return false
        if not CreateObject("roRegex", "^[A-Z]{2}$", "").IsMatch(value) then return false
    end for
    return true
end function
function pAllowed(values as Dynamic, country as String) as Boolean
    if not pCountries(values) then return false
    return values.Count() = 0 or pHas(values, country)
end function
function pPublicURL(value as Dynamic) as Boolean
    if not pString(value, 4096) then return false
    if Instr(1,value,Chr(92)) > 0 then return false
    if CreateObject("roRegex", "[[:space:][:cntrl:]\\#@]", "").IsMatch(value) then return false
    match = CreateObject("roRegex", "^https://([a-zA-Z0-9-]+([.][a-zA-Z0-9-]+)+)(:443)?([/?].*)?$", "").Match(value)
    if match.Count() < 2 then return false
    host = LCase(match[1])
    if CreateObject("roRegex", "^[0-9.]+$", "").IsMatch(host) then return false
    for each ending in [".local", ".localhost", ".internal", ".invalid", ".test", ".lan", ".home"]
        if Right(host, Len(ending)) = ending then return false
    end for
    return true
end function
function pDescriptor(value as Dynamic) as Boolean
    if Type(value) <> "roAssociativeArray" then return false
    if not pHas(["rss","opds","peertube","catalog","website","youtube","m3u"], value.kind) then return false
    if not pPublicURL(value.url)
        if value.kind <> "youtube" then return false
        if pYTPrepare(value.url) = invalid then return false
    end if
    if value.title <> invalid
        if not pString(value.title, 160) then return false
    end if
    for each key in value
        if not pHas(["kind","url","title"], key) then return false
    end for
    return true
end function
function pSourceRecord(value as Dynamic) as Boolean
    if Type(value) <> "roAssociativeArray" then return false
    if not pId(value.id) or not pString(value.title, 1024) then return false
    if Type(value.defaultEnabled) <> "Boolean" and Type(value.defaultEnabled) <> "roBoolean" then return false
    if Type(value.mediaTypes) <> "roArray" or Type(value.permittedActions) <> "roArray" then return false
    if Type(value.eligibility) <> "roAssociativeArray" then return false
    return pCountries(value.eligibility.allowedCountries)
end function
function pItemRecord(value as Dynamic, sourceId as String) as Boolean
    if Type(value) <> "roAssociativeArray" then return false
    if value.sourceId <> sourceId or not pId(value.id) then return false
    if not pString(value.title, 4096) or not pString(value.creator, 4096) then return false
    if not pHas(["movie","episode","musicVideo","audio","audiobook","book","image","tvChannel"],value.kind) then return false
    if Type(value.hasChildren) <> "Boolean" and Type(value.hasChildren) <> "roBoolean" then return false
    if not pCountries(value.allowedCountries) then return false
    if not pPublicURL(value.sourceUrl) then return false
    if Type(value.permittedActions) <> "roArray" then return false
    for each action in value.permittedActions
        if not pHas(["play","openSource","download","browse","read"], action) then return false
    end for
    if value.catalogCursor <> invalid
        if not pString(value.catalogCursor, 4096) then return false
    end if
    return true
end function
function pPageRecord(value as Dynamic, sourceId as String) as Boolean
    if Type(value) <> "roAssociativeArray" then return false
    if value.schema <> 1 or value.sourceId <> sourceId then return false
    if Type(value.items) <> "roArray" then return false
    if value.items.Count() > 50 then return false
    if value.nextCursor <> invalid
        if not pString(value.nextCursor, 4096) then return false
    end if
    seen = {}
    for each item in value.items
        if not pItemRecord(item, sourceId) then return false
        if seen.DoesExist(item.id) then return false
        seen[item.id] = true
    end for
    return true
end function
function pSeed() as Dynamic
    text = ReadAsciiFile("pkg:/source/reviewed-catalog.json")
    if Len(text) > 2097152 then return invalid
    value = ParseJson(text)
    if Type(value) <> "roAssociativeArray" then return invalid
    if value.schema <> 1 then return invalid
    if Type(value.sources) <> "roArray" or Type(value.pages) <> "roArray" or Type(value.plans) <> "roArray" then return invalid
    if value.sources.Count() > 128 or value.pages.Count() > 256 or value.plans.Count() > 1024 then return invalid
    for each source in value.sources
        if not pSourceRecord(source) then return invalid
    end for
    for each page in value.pages
        if not pPageRecord(page.response, page.sourceId) then return invalid
    end for
    return value
end function
function pDefaults() as Object
    return {schema:1, enabled:true, country:"unselected", overrides:{}, directoryEnabled:true, directoryCountry:"unselected", removed:[], custom:[], league:"nhl", following:[], discoveryTargets:[]}
end function
function pPreferences(value as Dynamic) as Boolean
    if Type(value) <> "roAssociativeArray" then return false
    if value.discoveryTargets = invalid then value.discoveryTargets = []
    if Type(value.discoveryTargets) <> "roArray" then return false
    if value.discoveryTargets.Count() > 256 then return false
    typedSeen = {}
    for each target in value.discoveryTargets
        if not pG3FollowTarget(target) or pG3Legacy(target) <> invalid then return false
        followKey = pG3FollowKey(target)
        if typedSeen.DoesExist(followKey) then return false
        typedSeen[followKey] = true
    end for
    if value.directoryEnabled = invalid then value.directoryEnabled = true
    if value.directoryCountry = invalid then value.directoryCountry = "unselected"
    if not pCountry(value.directoryCountry) then return false
    if Type(value.directoryEnabled) <> "Boolean" and Type(value.directoryEnabled) <> "roBoolean" then return false
    if value.schema <> 1 or not pCountry(value.country) then return false
    if Type(value.enabled) <> "Boolean" and Type(value.enabled) <> "roBoolean" then return false
    if Type(value.overrides) <> "roAssociativeArray" or Type(value.removed) <> "roArray" or Type(value.custom) <> "roArray" or Type(value.following) <> "roArray" then return false
    if value.overrides.Count() > 64 or value.removed.Count() > 256 or value.custom.Count() > 16 or value.following.Count()+value.discoveryTargets.Count() > 256 then return false
    for each key in value.overrides
        if not pId(key) then return false
        v = value.overrides[key]
        if Type(v) <> "Boolean" and Type(v) <> "roBoolean" then return false
    end for
    for each key in value.removed
        if not pString(key, 513) then return false
    end for
    for each custom in value.custom
        if not pDescriptor(custom.descriptor) or not pSourceRecord(custom.source) then return false
        if not CreateObject("roRegex", "^custom-[a-f0-9]{24}$", "").IsMatch(custom.source.id) then return false
    end for
    if not pHas(["nhl","nfl","nba","mlb","wnba","epl","mls"], value.league) then return false
    for each key in value.following
        if not pString(key, 64) then return false
        if not CreateObject("roRegex", "^espn:(nhl|nfl|nba|mlb|wnba|epl|mls):team:[0-9]{1,20}$", "").IsMatch(key) then return false
    end for
    return Len(FormatJson(value)) <= 65536
end function
function pFindSource(seed as Object, prefs as Object, id as String) as Dynamic
    for each source in seed.sources
        if source.id = id then return source
    end for
    for each custom in prefs.custom
        if custom.source.id = id then return custom.source
    end for
    return invalid
end function
function pFindCustom(prefs as Object, id as String) as Dynamic
    for each custom in prefs.custom
        if custom.source.id = id then return custom
    end for
    return invalid
end function
function pEnabled(seed as Object, prefs as Object, id as String) as Boolean
    if not prefs.enabled then return false
    source = pFindSource(seed, prefs, id)
    if source = invalid then return false
    if not pAllowed(source.eligibility.allowedCountries, prefs.country) then return false
    if prefs.overrides.DoesExist(id) then return prefs.overrides[id]
    return source.defaultEnabled
end function
function pVisible(seed as Object, prefs as Object, item as Dynamic) as Boolean
    if Type(item) <> "roAssociativeArray" then return false
    if not pId(item.sourceId) then return false
    if not pItemRecord(item, item.sourceId) then return false
    if not pEnabled(seed, prefs, item.sourceId) then return false
    if pHas(prefs.removed, item.sourceId + "/" + item.id) then return false
    return pAllowed(item.allowedCountries, prefs.country)
end function
function pInput(prefs as Object, sourceId as String, operation as String, extra as Object) as Object
    input = {operation:"freeLibrary"+operation, sourceId:sourceId, country:prefs.country, enabled:true, freeLibrariesEnabled:true}
    custom = pFindCustom(prefs, sourceId)
    if custom <> invalid
        input.operation = "externalSource"+operation
        input.source = custom.descriptor
    end if
    input.Append(extra)
    return input
end function
function pOffline(seed as Object, input as Object) as Dynamic
    if input.operation = "freeLibraryBrowse" and (input.query = invalid or input.query = "")
        for each page in seed.pages
            if page.sourceId = input.sourceId and page.parentItemId = input.parentItemId and page.cursor = input.cursor then return page.response
        end for
    else if input.operation = "freeLibraryPlan"
        for each plan in seed.plans
            if plan.sourceId = input.sourceId and plan.itemId = input.itemId and plan.action = input.action then return plan.response
        end for
    end if
    return invalid
end function
function pPlanRecord(value as Dynamic, item as Object, action as String) as Boolean
    if Type(value) <> "roAssociativeArray" then return false
    if value.schema <> 1 or value.sourceId <> item.sourceId or value.itemId <> item.id then return false
    if not pItemRecord(value.item, item.sourceId) then return false
    if value.item.id <> item.id or not pHas(value.item.permittedActions, action) then return false
    return pPublicURL(value.streamUrl) and pString(value.mimeType, 128)
end function

' Validate the native envelope; the fixed Rust service also verifies the reviewed edition.
function pBookRecord(value as Dynamic, itemId as String) as Boolean
    if Type(value) <> "roAssociativeArray" then return false
    if value.Count() <> 8 then return false
    for each field in ["schema","sourceId","itemId","mimeType","byteCount","contentSha256","item","text"]
        if not value.DoesExist(field) then return false
    end for
    if value.schema <> 1 or value.sourceId <> "gutenberg" or value.itemId <> itemId or value.mimeType <> "text/plain" then return false
    if not pHas(["book-11","book-1342"],itemId) then return false
    if not pString(value.text,1048576) or not pString(value.contentSha256,64) then return false
    if not CreateObject("roRegex","^[a-f0-9]{64}$","").IsMatch(value.contentSha256) then return false
    if not pHas(["Integer","LongInteger","Float","Double","roInt","roLongInteger","roFloat","roDouble"],Type(value.byteCount)) then return false
    if not pItemRecord(value.item,"gutenberg") then return false
    item = value.item
    if item.id <> itemId or item.kind <> "book" or item.hasChildren then return false
    if not pHas(item.permittedActions,"read") or item.allowedCountries.Count() <> 1 then return false
    if item.allowedCountries[0] <> "US" then return false
    data = CreateObject("roByteArray")
    data.FromAsciiString(value.text)
    if data.Count() <> value.byteCount or data.Count() = 0 or data.Count() > 1048576 then return false
    digest = CreateObject("roEVPDigest")
    if digest.Setup("sha256") <> 0 then return false
    if LCase(digest.Process(data)) <> value.contentSha256 then return false
    number = Mid(itemId,6)
    startMarker = "*** START OF THE PROJECT GUTENBERG EBOOK " + number + " ***"
    endMarker = "*** END OF THE PROJECT GUTENBERG EBOOK " + number + " ***"
    startAt = Instr(1,value.text,startMarker)
    endAt = Instr(1,value.text,endMarker)
    return startAt > 0 and endAt > startAt + Len(startMarker)
end function

' The service resolves a fresh exact-ID Plan; the renderer independently checks
' the whole anonymous response and complete bytes before opening any resource.
function pResourceRecord(value as Dynamic, input as Object) as Boolean
    if Type(value) <> "roAssociativeArray" then return false
    if value.Count() <> 8 then return false
    if value.schema <> 1 or value.sourceId <> input.sourceId or value.itemId <> input.itemId then return false
    if not pHas(["text/plain","application/pdf","image/png","image/jpeg"],value.mimeType) then return false
    if not pHas(["read","download"],input.action) then return false
    if not pString(value.contentSha256,64) then return false
    if not CreateObject("roRegex","^[a-f0-9]{64}$","").IsMatch(value.contentSha256) then return false
    if not pHas(["Integer","LongInteger","Float","Double","roInt","roLongInteger","roFloat","roDouble"],Type(value.byteCount)) then return false
    if value.byteCount < 1 or value.byteCount > 8388608 or Int(value.byteCount) <> value.byteCount then return false
    if not pItemRecord(value.item,input.sourceId) then return false
    item = value.item
    if item.id <> input.itemId or item.hasChildren or not pHas(item.permittedActions,input.action) then return false
    if not pAllowed(item.allowedCountries,input.country) then return false
    data = CreateObject("roByteArray")
    fields = ["schema","sourceId","itemId","mimeType","byteCount","contentSha256","item"]
    if value.mimeType = "text/plain"
        fields.Push("text")
        if item.kind <> "book" or not pString(value.text,4194304) then return false
        if value.byteCount > 4194304 or Instr(1,value.text,Chr(0)) > 0 then return false
        data.FromAsciiString(value.text)
    else
        fields.Push("base64")
        if not pString(value.base64,11184812) then return false
        if CreateObject("roRegex","[^A-Za-z0-9+/=]","").IsMatch(value.base64) then return false
        data.FromBase64String(value.base64)
        if data.ToBase64String() <> value.base64 then return false
        if value.mimeType = "application/pdf"
            if item.kind <> "book" or data.Count() < 8 then return false
            if data[0] <> 37 or data[1] <> 80 or data[2] <> 68 or data[3] <> 70 or data[4] <> 45 then return false
        else
            if item.kind <> "image" or input.action <> "download" then return false
            if not pResourceImageBounds(data,value.mimeType) then return false
        end if
    end if
    for each field in fields
        if not value.DoesExist(field) then return false
    end for
    if data.Count() <> value.byteCount then return false
    digest = CreateObject("roEVPDigest")
    if digest.Setup("sha256") <> 0 then return false
    return LCase(digest.Process(data)) = value.contentSha256
end function

' Read dimensions before asking the native image decoder to allocate pixels.
function pResourceImageBounds(data as Object, mime as String) as Boolean
    if mime = "image/png"
        if data.Count() < 33 then return false
        magic = [137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82]
        for i = 0 to magic.Count()-1
            if data[i] <> magic[i] then return false
        end for
        width = data[16]*16777216.0 + data[17]*65536.0 + data[18]*256.0 + data[19]
        height = data[20]*16777216.0 + data[21]*65536.0 + data[22]*256.0 + data[23]
        return pResourcePixels(width,height)
    end if
    if mime <> "image/jpeg" or data.Count() < 4 then return false
    if data[0] <> 255 or data[1] <> 216 or data[data.Count()-2] <> 255 or data[data.Count()-1] <> 217 then return false
    offset = 2
    while offset+3 < data.Count()
        if data[offset] <> 255 then return false
        while offset < data.Count()
            if data[offset] <> 255 then exit while
            offset = offset+1
        end while
        if offset >= data.Count() then return false
        marker = data[offset]
        offset = offset+1
        if marker = 0 or marker = 216 or marker = 217 or marker = 218 then return false
        if marker <> 1 and (marker < 208 or marker > 215)
            if offset+1 >= data.Count() then return false
            length = data[offset]*256+data[offset+1]
            if length < 2 or offset+length > data.Count() then return false
            if marker >= 192 and marker <= 207 and marker <> 196 and marker <> 200 and marker <> 204
                if length < 8 then return false
                height = data[offset+3]*256+data[offset+4]
                width = data[offset+5]*256+data[offset+6]
                return pResourcePixels(width,height)
            end if
            offset = offset+length
        end if
    end while
    return false
end function
function pResourcePixels(width as Double, height as Double) as Boolean
    return width >= 1 and height >= 1 and width <= 16384 and height <= 16384 and width*height <= 40000000
end function

function pCatalogWindow() as Object
    return {known:[{index:0,start:0,cursor:invalid,count:invalid,admitted:true,nextCursor:invalid}],pages:[],frontier:0,terminal:invalid}
end function
function pCatalogPoint(window as Object, cursor as Dynamic) as Dynamic
    for each point in window.known
        if point.admitted and point.cursor = cursor then return point
    end for
    return invalid
end function
' A refreshed predecessor can renew a token without changing discovered rows.
' Resolve an evicted index only through its nearest currently admitted predecessor.
function pCatalogRequestPoint(window as Object, index as Integer) as Dynamic
    if index < 0 or index >= window.known.Count() then return invalid
    while index >= 0
        point = window.known[index]
        if point.admitted then return point
        index = index-1
    end while
    return invalid
end function
function pCatalogContinuation(window as Object, index as Integer, target as Integer, count as Integer) as Dynamic
    following = index+1
    if following >= window.known.Count() then return invalid
    if not window.known[following].admitted then return invalid
    if target > index then return target
    if count = 0 then return following
    return invalid
end function
function pCatalogAdd(window as Object, cursor as Dynamic, page as Object) as String
    point = pCatalogPoint(window,cursor)
    if point = invalid then return "Unknown catalog page."
    count = page.items.Count()
    if count > 50 or point.start+count > 100000 then return "The catalog exceeds its supported range."
    if point.count <> invalid
        if point.count <> count then return "The catalog changed its page boundaries. Refresh this source."
    end if
    nextCursor = page.nextCursor
    if nextCursor = "" then nextCursor = invalid
    following = point.index+1
    if nextCursor <> invalid
        repeated = pCatalogPoint(window,nextCursor)
        if repeated <> invalid
            if repeated.index <> following then return "The source repeated a catalog page."
        end if
        if following >= window.known.Count()
            if window.known.Count() >= 2048 then return "The catalog page map is full."
        else if window.known[following].start <> point.start+count
            return "The catalog changed its page boundaries. Refresh this source."
        end if
    end if
    if point.count <> invalid and point.nextCursor <> nextCursor
        ' Retain counts, resident rows and the known terminal range, but no
        ' dependent request may reuse a token issued by the retired chain.
        for i = following to window.known.Count()-1
            window.known[i].admitted = false
        end for
    end if
    point.count = count
    point.nextCursor = nextCursor
    if nextCursor <> invalid
        if following = window.known.Count()
            window.known.Push({index:following,start:point.start+count,cursor:nextCursor,count:invalid,admitted:true,nextCursor:invalid})
        else
            window.known[following].cursor = nextCursor
            window.known[following].admitted = true
        end if
    else if following = window.known.Count()
        window.terminal = point.start+count
    end if
    pageRows = []
    inserted = false
    for each previous in window.pages
        if previous.index > point.index and not inserted
            pageRows.Push({index:point.index,start:point.start,cursor:cursor,items:page.items,nextCursor:nextCursor})
            inserted = true
        end if
        if previous.index <> point.index then pageRows.Push(previous)
    end for
    if not inserted then pageRows.Push({index:point.index,start:point.start,cursor:cursor,items:page.items,nextCursor:nextCursor})
    anchor = 0
    for i = 0 to pageRows.Count()-1
        if pageRows[i].index = point.index then anchor = i
    end for
    first = anchor
    last = anchor
    while first > 0
        if pageRows[first-1].index+1 <> pageRows[first].index then exit while
        first = first-1
    end while
    while last+1 < pageRows.Count()
        if pageRows[last].index+1 <> pageRows[last+1].index then exit while
        last = last+1
    end while
    retained = []
    for i = first to last
        retained.Push(pageRows[i])
    end for
    while retained.Count() > 4
        if retained[0].index = point.index then retained.Pop() else retained.Shift()
    end while
    window.pages = retained
    if point.start+count > window.frontier then window.frontier = point.start+count
    return ""
end function

function pDirectoryId(id as Dynamic) as Boolean
    if not pString(id,64) then return false
    return CreateObject("roRegex","^public-live-iptv-[a-f0-9]{24}$","").IsMatch(id)
end function
function pDirectoryChannel(value as Dynamic, expected as Dynamic) as Boolean
    if Type(value) <> "roAssociativeArray" then return false
    fields = 9
    if value.DoesExist("artworkUrl")
        fields = 10
        if not pPublicURL(value.artworkUrl) then return false
    end if
    if value.Count() <> fields or not pDirectoryId(value.id) then return false
    if expected <> invalid
        if value.id <> expected then return false
    end if
    for each field in ["id","name","description","streamUrl","sourceUrl","licenseUrl","credit","country","categories"]
        if not value.DoesExist(field) then return false
    end for
    if not pString(value.name,512) or not pString(value.description,4096) or not pString(value.credit,2048) then return false
    if not pPublicURL(value.streamUrl) or not pPublicURL(value.sourceUrl) then return false
    path = value.streamUrl.Split("?")[0]
    if Right(LCase(path),5) <> ".m3u8" then return false
    if value.licenseUrl <> "https://github.com/iptv-org/iptv#legal" then return false
    if not pString(value.country,2) then return false
    if not CreateObject("roRegex","^[A-Z]{2}$","").IsMatch(value.country) then return false
    if Type(value.categories) <> "roArray" then return false
    if value.categories.Count() > 16 then return false
    for each category in value.categories
        if not pString(category,64) then return false
    end for
    return true
end function
function pDirectoryPage(value as Dynamic, country as String) as Boolean
    if Type(value) <> "roAssociativeArray" then return false
    if value.schema <> 1 or value.providerId <> "iptv-org" or value.sourceUrl <> "https://iptv-org.github.io/" then return false
    if Type(value.items) <> "roArray" then return false
    if value.items.Count() > 40 or not pString(value.notice,4096) then return false
    if not pHas(["Integer","LongInteger","Float","Double","roInt","roLongInteger","roFloat","roDouble"],Type(value.total)) then return false
    if value.total < value.items.Count() or value.total > 50000 or Int(value.total) <> value.total then return false
    if value.nextCursor <> invalid
        if not pString(value.nextCursor,96) then return false
        if not CreateObject("roRegex","^iptv:[1-9][0-9]{0,4}:[a-f0-9]{16}$","").IsMatch(value.nextCursor) then return false
        offset = value.nextCursor.Split(":")[1].ToInt()
        if offset mod 40 <> 0 or offset > value.total then return false
    end if
    seen = {}
    for each channel in value.items
        if not pDirectoryChannel(channel,invalid) then return false
        if country <> "unselected" and channel.country <> country then return false
        if seen.DoesExist(channel.id) then return false
        seen[channel.id] = true
    end for
    return true
end function

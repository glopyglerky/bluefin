' Typed public YouTube metadata. The service's shared Rust contract decides provider eligibility.
' These records only authorize displaying titles and an exact official publisher link.
function pYTKeys(value as Dynamic, names as Object) as Boolean
    if Type(value) <> "roAssociativeArray" then return false
    if value.Count() <> names.Count() then return false
    for each key in names
        if not value.DoesExist(key) then return false
    end for
    return true
end function
function pYTBytes(text as String) as Integer
    data = CreateObject("roByteArray")
    data.FromAsciiString(text)
    return data.Count()
end function
function pYTCharacters(text as String) as Integer
    data = CreateObject("roByteArray")
    data.FromAsciiString(text)
    count = 0
    for index = 0 to data.Count()-1
        if data[index] < 128 or data[index] >= 192 then count = count + 1
    end for
    return count
end function
function pYTPlaylist(id as Dynamic) as Boolean
    if not pString(id,80) then return false
    if Len(id) < 12 then return false
    return CreateObject("roRegex","^(PL|UU|OLAK5uy_)[A-Za-z0-9_-]+$","").IsMatch(id)
end function
function pYTCursor(value as Dynamic) as Boolean
    if not pString(value,32) then return false
    return CreateObject("roRegex","^[a-f0-9]{32}$","").IsMatch(value)
end function
function pYTIdentity(kind as Dynamic, id as Dynamic) as Dynamic
    if not pString(id,120) then return invalid
    url = ""
    if kind = "channel"
        if not CreateObject("roRegex","^UC[A-Za-z0-9_-]{22}$","").IsMatch(id) then return invalid
        url = "https://www.youtube.com/channel/" + id
    else if kind = "playlist"
        if not pYTPlaylist(id) then return invalid
        url = "https://www.youtube.com/playlist?list=" + id
    else if kind = "handle"
        if pYTCharacters(id) < 1 or pYTCharacters(id) > 30 then return invalid
        ' Keep non-ASCII letters intact for the shared Rust parser. No URI
        ' delimiters or control bytes can enter the fixed Catalog route.
        if CreateObject("roRegex","[[:space:][:cntrl:]/\\?#%&=+@:]","").IsMatch(id) then return invalid
        for index = 1 to Len(id)
            character = Mid(id,index,1)
            if Asc(character) < 128
                if not CreateObject("roRegex","^[A-Za-z0-9._-]$","").IsMatch(character) then return invalid
            end if
        end for
        if pHas([".","_","-"],Left(id,1)) or pHas([".","_","-"],Right(id,1)) then return invalid
        url = "https://www.youtube.com/@" + CreateObject("roUrlTransfer").Escape(id)
    else
        return invalid
    end if
    return {schemaVersion:1,kind:kind,id:id,watchUrl:url}
end function
function pYTSource(value as Dynamic) as Dynamic
    if not pYTKeys(value,["schemaVersion","kind","id","watchUrl"]) then return invalid
    if value.schemaVersion <> 1 then return invalid
    expected = pYTIdentity(value.kind,value.id)
    if expected = invalid then return invalid
    if value.watchUrl <> expected.watchUrl then return invalid
    return expected
end function
function pYTPrepare(raw as Dynamic) as Dynamic
    if not pString(raw,2048) then return invalid
    if pYTBytes(raw) > 2048 or Len(raw) = 0 then return invalid
    if CreateObject("roRegex","[[:space:][:cntrl:]\\#]","").IsMatch(raw) then return invalid
    if Left(raw,1) = "@" then return pYTIdentity("handle",Mid(raw,2))
    if pYTPlaylist(raw) then return pYTIdentity("playlist",raw)
    candidate = pYTIdentity("channel",raw)
    if candidate <> invalid then return candidate
    matched = CreateObject("roRegex","^https://(www[.]|m[.])?youtube[.]com/(.*)$","").Match(raw)
    if matched.Count() <> 3 then return invalid
    path = matched[2]
    playlist = CreateObject("roRegex","^playlist[?]list=([A-Za-z0-9_-]+)(&si=[A-Za-z0-9_-]{1,128})?$","").Match(path)
    if playlist.Count() >= 2 then return pYTIdentity("playlist",playlist[1])
    share = Instr(1,path,"?")
    if share > 0
        query = Mid(path,share+1)
        if not CreateObject("roRegex","^si=[A-Za-z0-9_-]{1,128}$","").IsMatch(query) then return invalid
        path = Left(path,share-1)
    end if
    if Right(path,1) = "/" then path = Left(path,Len(path)-1)
    if Right(path,7) = "/videos" then path = Left(path,Len(path)-7)
    if Right(path,9) = "/featured" then path = Left(path,Len(path)-9)
    if Left(path,8) = "channel/" then return pYTIdentity("channel",Mid(path,9))
    if Left(path,1) = "@"
        decoded = CreateObject("roUrlTransfer").Unescape(Mid(path,2))
        return pYTIdentity("handle",decoded)
    end if
    return invalid
end function
function pYTSame(a as Dynamic, b as Dynamic) as Boolean
    if pYTSource(a) = invalid or pYTSource(b) = invalid then return false
    return a.kind = b.kind and a.id = b.id and a.watchUrl = b.watchUrl
end function
function pYTSelection(value as Dynamic) as Boolean
    if not pYTKeys(value,["schemaVersion","kind","id","startSeconds","watchUrl"]) then return false
    if value.schemaVersion <> 1 or value.kind <> "video" or value.startSeconds <> 0 then return false
    if not pString(value.id,11) then return false
    if not CreateObject("roRegex","^[A-Za-z0-9_-]{11}$","").IsMatch(value.id) then return false
    return value.watchUrl = "https://www.youtube.com/watch?v=" + value.id
end function
function pYTNumber(value as Dynamic) as Boolean
    if not pHas(["Integer","roInt","LongInteger","roLongInteger","Float","roFloat","Double","roDouble"],Type(value)) then return false
    return value >= 0 and value <= 9007199254740991 and value = Fix(value)
end function
function pYTEligibility(value as Dynamic, selection as Object, now as Dynamic) as Boolean
    if not pYTKeys(value,["schemaVersion","kind","id","availability","videos","checkedAt","expiresAt"]) then return false
    if value.schemaVersion <> 1 or value.kind <> "video" or value.id <> selection.id then return false
    if not pHas(["ready","notConfigured","notFound","notEmbeddable","unavailable","playlistTooLarge"],value.availability) then return false
    if Type(value.videos) <> "roArray" then return false
    if value.availability <> "ready" then return value.videos.Count() = 0 and value.checkedAt = invalid and value.expiresAt = invalid
    if value.videos.Count() <> 1 then return false
    checked = value.videos[0]
    if not pYTKeys(checked,["videoId","madeForKids"]) then return false
    if checked.videoId <> selection.id then return false
    if Type(checked.madeForKids) <> "Boolean" and Type(checked.madeForKids) <> "roBoolean" then return false
    if not pYTNumber(value.checkedAt) or not pYTNumber(value.expiresAt) then return false
    return value.checkedAt <= now+30 and value.expiresAt > now and value.expiresAt > value.checkedAt and value.expiresAt-value.checkedAt <= 300
end function
function pYTPage(value as Dynamic, expected as Object) as Boolean
    if not pYTKeys(value,["schemaVersion","source","availability","items","nextCursor"]) then return false
    if value.schemaVersion <> 1 or not pYTSame(value.source,expected) then return false
    if not pHas(["ready","notConfigured","notFound","unavailable","cursorExpired"],value.availability) then return false
    if Type(value.items) <> "roArray" then return false
    if value.items.Count() > 20 then return false
    if value.nextCursor <> invalid
        if not pYTCursor(value.nextCursor) then return false
    end if
    if value.availability <> "ready" then return value.items.Count() = 0 and value.nextCursor = invalid
    now = CreateObject("roDateTime").AsSeconds()
    for each row in value.items
        if not pYTKeys(row,["title","selection","eligibility"]) then return false
        if not pString(row.title,640) then return false
        if row.title.Trim() = "" or pYTBytes(row.title) > 640 then return false
        if CreateObject("roRegex","[[:cntrl:]]","").IsMatch(row.title) then return false
        if not pYTSelection(row.selection) then return false
        if not pYTEligibility(row.eligibility,row.selection,now) then return false
    end for
    return true
end function
function pYTMessage(state as String) as String
    if state = "notConfigured" then return "The YouTube catalog service is unavailable. Open the original source on YouTube."
    if state = "notFound" then return "This YouTube source is unavailable or private."
    if state = "cursorExpired" then return "This YouTube page expired. Refresh the source to start again."
    if state = "ready" then return "YouTube returned no public videos on this page."
    return "YouTube could not load this page. Retry or open the original source."
end function
function pYTWindow(source as Object) as Object
    return {source:source,known:[{index:0,cursor:invalid,start:0}],pages:[]}
end function
function pYTAdd(window as Object, point as Object, page as Object) as String
    if point.index < 0 or point.index >= window.known.Count() then return "Unknown YouTube page. Refresh this source."
    known = window.known[point.index]
    if known.cursor <> point.cursor or known.start <> point.start then return "The YouTube page changed. Refresh this source."
    if not pYTSame(page.source,window.source) or page.availability <> "ready" then return "Invalid YouTube source page."
    if known.DoesExist("count")
        if known.count <> page.items.Count() then return "The YouTube page changed size. Refresh to preserve its order."
    else
        if page.nextCursor <> invalid
            if window.known.Count() >= 2048 then return "Open this large source on YouTube to continue."
            for each saved in window.known
                if saved.cursor = page.nextCursor then return "YouTube repeated a page cursor."
            end for
            window.known.Push({index:point.index+1,cursor:page.nextCursor,start:point.start+page.items.Count()})
        end if
        known.count = page.items.Count()
    end if
    stored = ParseJson(FormatJson(page))
    stored.nextCursor = invalid
    if point.index+1 < window.known.Count() then stored.nextCursor = window.known[point.index+1].cursor
    fresh = {index:point.index,cursor:point.cursor,start:point.start,data:stored}
    ordered = []
    added = false
    for each existing in window.pages
        if existing.index <> point.index
            if not added and existing.index > point.index
                ordered.Push(fresh)
                added = true
            end if
            ordered.Push(existing)
        end if
    end for
    if not added then ordered.Push(fresh)
    anchor = 0
    for index = 0 to ordered.Count()-1
        if ordered[index].index = point.index then anchor = index
    end for
    left = anchor
    while left > 0
        if ordered[left-1].index+1 <> ordered[left].index then exit while
        left = left - 1
    end while
    right = anchor
    while right+1 < ordered.Count()
        if ordered[right].index+1 <> ordered[right+1].index then exit while
        right = right + 1
    end while
    retained = []
    for index = left to right
        retained.Push(ordered[index])
    end for
    while retained.Count() > 4
        if retained[0].index = point.index then retained.Pop() else retained.Shift()
    end while
    window.pages = retained
    return ""
end function
function pYTNext(window as Object) as Dynamic
    if window.pages.Count() = 0 then return invalid
    last = window.pages[window.pages.Count()-1]
    if last.index+1 < window.known.Count() then return window.known[last.index+1]
    return invalid
end function
function pYTEarlier(window as Object) as Dynamic
    if window.pages.Count() = 0 then return invalid
    first = window.pages[0]
    if first.index > 0 then return window.known[first.index-1]
    return invalid
end function

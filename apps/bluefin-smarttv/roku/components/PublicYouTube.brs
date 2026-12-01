' Native metadata browsing, retaining no more than four twenty-row pages.
function publicYouTubeCurrent() as Boolean
    state = m.publicYouTube
    if Type(state) <> "roAssociativeArray" then return false
    if state.account <> m.accountGeneration or state.revision <> m.publicRevision or not m.publicPrefs.enabled then return false
    if state.sourceId <> invalid
        if not pEnabled(m.publicSeed,m.publicPrefs,state.sourceId) then return false
        saved = pFindCustom(m.publicPrefs,state.sourceId)
        if saved = invalid then return false
        if saved.descriptor.kind <> "youtube" then return false
        if not pYTSame(pYTPrepare(saved.descriptor.url),state.window.source) then return false
    end if
    return true
end function
sub publicOpenYouTube(input as String, sourceId as Dynamic)
    source = pYTPrepare(input)
    if source = invalid
        m.status.text = "Enter a YouTube channel, handle or playlist address."
        return
    end if
    if not m.publicPrefs.enabled
        m.status.text = "Enable Free libraries before browsing YouTube."
        return
    end if
    if sourceId <> invalid
        if not pEnabled(m.publicSeed,m.publicPrefs,sourceId)
            m.status.text = "Enable this YouTube source in Libraries & sources."
            return
        end if
    end if
    publicCancelBrowse()
    m.publicYouTube = {input:source.watchUrl,sourceId:sourceId,window:pYTWindow(source),account:m.accountGeneration,revision:m.publicRevision,pending:false,error:"",rendering:false,focusKey:invalid}
    rows("Loading YouTube catalog",["Back"],[{kind:"back"}])
    publicYouTubeLoad(m.publicYouTube.window.known[0],5)
end sub
sub publicYouTubeLoad(point as Object, remaining as Integer)
    if not publicYouTubeCurrent() then return
    state = m.publicYouTube
    if state.pending then return
    index = m.list.itemFocused
    if index >= 0 and index < m.actions.Count()
        action = m.actions[index]
        if action.kind = "youtubeVideo" then state.focusKey = action.key
        if action.kind = "youtubePage"
            state.focusKey = point.index.ToStr() + "/0"
            if point.DoesExist("count") and point.index < state.window.pages[0].index
                last = point.count - 1
                if last >= 0 then state.focusKey = point.index.ToStr() + "/" + last.ToStr()
            end if
        end if
    end if
    state.pending = true
    state.error = ""
    input = {source:state.window.source,cursor:point.cursor,sourceId:state.sourceId}
    publicRequest("youtubeCatalog",input,{point:point,remaining:remaining,sourceId:state.sourceId})
    if m.publicTask = invalid then state.pending = false
end sub
sub publicYouTubeResponse(context as Object, data as Object)
    if not publicYouTubeCurrent() then return
    state = m.publicYouTube
    state.pending = false
    if not pYTPage(data,state.window.source)
        state.error = "The YouTube page could not be verified. Refresh this source."
        publicYouTubeRender()
        return
    end if
    if data.availability <> "ready"
        state.error = pYTMessage(data.availability)
        publicYouTubeRender()
        return
    end if
    problem = pYTAdd(state.window,context.point,data)
    if problem <> ""
        state.error = problem
        publicYouTubeRender()
        return
    end if
    nextPoint = invalid
    if context.point.index+1 < state.window.known.Count() then nextPoint = state.window.known[context.point.index+1]
    if data.items.Count() = 0 and nextPoint <> invalid
        if context.remaining > 1
            publicYouTubeLoad(nextPoint,context.remaining-1)
            return
        end if
        state.error = "YouTube returned five empty pages. Retry the next page or refresh this source."
    end if
    publicYouTubeRender()
end sub
sub publicYouTubeFailed(message as String)
    if not publicYouTubeCurrent() then return
    m.publicYouTube.pending = false
    m.publicYouTube.error = message
    publicYouTubeRender()
end sub
sub publicYouTubeRender()
    if not publicYouTubeCurrent() then return
    state = m.publicYouTube
    state.rendering = true
    labels = []
    actions = []
    firstNumber = invalid
    lastNumber = invalid
    earlier = pYTEarlier(state.window)
    if earlier <> invalid
        labels.Push("Earlier YouTube videos")
        actions.Push({kind:"youtubePage",point:earlier})
    end if
    focus = 0
    for each page in state.window.pages
        for index = 0 to page.data.items.Count()-1
            row = page.data.items[index]
            number = page.start + index + 1
            if firstNumber = invalid then firstNumber = number
            lastNumber = number
            key = page.index.ToStr() + "/" + index.ToStr()
            if state.focusKey = key then focus = labels.Count()
            labels.Push(number.ToStr() + ". " + row.title)
            actions.Push({kind:"youtubeVideo",row:row,key:key,account:state.account,revision:state.revision})
        end for
    end for
    if firstNumber = invalid
        labels.Push("No public videos loaded")
        actions.Push({kind:"waitAccount"})
    end if
    nextPoint = pYTNext(state.window)
    if nextPoint <> invalid
        labels.Push("More YouTube videos")
        actions.Push({kind:"youtubePage",point:nextPoint})
    end if
    if state.error <> ""
        labels.Push("Retry YouTube page")
        retry = nextPoint
        if retry = invalid then retry = state.window.known[0]
        actions.Push({kind:"youtubePage",point:retry})
    end if
    labels.Push("Refresh YouTube source")
    actions.Push({kind:"youtubeRefresh",saved:state})
    labels.Push("Original YouTube source and privacy")
    actions.Push({kind:"youtubeSourceNotice"})
    labels.Push("Back")
    actions.Push({kind:"back"})
    heading = "YouTube channel"
    if state.window.source.kind = "playlist" then heading = "YouTube playlist"
    rows(heading,labels,actions)
    state.ignoreFocusKey = invalid
    if actions[focus].kind = "youtubeVideo" then state.ignoreFocusKey = actions[focus].key
    m.list.jumpToItem = focus
    if state.error <> ""
        m.status.text = state.error
    else if firstNumber <> invalid
        m.status.text = "Videos " + firstNumber.ToStr() + "–" + lastNumber.ToStr() + " in YouTube order. Select a title for its official YouTube link."
    else
        m.status.text = "No public videos were returned on this page."
    end if
    state.rendering = false
end sub
function publicYouTubeFocus() as Boolean
    if not publicYouTubeCurrent() then return false
    state = m.publicYouTube
    if state.rendering or state.pending or state.error <> "" then return true
    index = m.list.itemFocused
    if index < 0 or index >= m.actions.Count() then return true
    action = m.actions[index]
    if action.kind = "youtubeVideo"
        if state.ignoreFocusKey = action.key
            state.ignoreFocusKey = invalid
            return true
        end if
    end if
    state.ignoreFocusKey = invalid
    if action.kind = "youtubePage"
        publicYouTubeLoad(action.point,5)
        return true
    end if
    if action.kind <> "youtubeVideo" then return true
    videoCount = 0
    videoIndex = 0
    for position = 0 to m.actions.Count()-1
        if m.actions[position].kind = "youtubeVideo"
            if position = index then videoIndex = videoCount
            videoCount = videoCount + 1
        end if
    end for
    nextPoint = pYTNext(state.window)
    earlier = pYTEarlier(state.window)
    if videoCount > 0 and videoIndex >= videoCount-2 and nextPoint <> invalid
        publicYouTubeLoad(nextPoint,5)
    else if videoIndex <= 1 and earlier <> invalid
        publicYouTubeLoad(earlier,5)
    end if
    return true
end function
sub publicYouTubeNotice(action as Object)
    if not publicYouTubeCurrent() then return
    state = m.publicYouTube
    if action.kind = "youtubeVideo"
        if action.account <> state.account or action.revision <> state.revision then return
        if not pYTSelection(action.row.selection) then return
        title = action.row.title
        url = action.row.selection.watchUrl
        text = "Open this exact public video in YouTube on your phone or another device:" + Chr(10) + url
    else
        title = "Original YouTube source"
        url = state.window.source.watchUrl
        text = url + Chr(10) + "Bluefin uses YouTube API Services for public metadata without sending a Bluefin account. Playback uses the official YouTube app or website."
        text += Chr(10) + "https://www.youtube.com/t/terms" + Chr(10) + "https://policies.google.com/privacy"
    end if
    dialog = CreateObject("roSGNode","Dialog")
    dialog.title = Left(title,256)
    dialog.message = text
    dialog.buttons = ["Close"]
    dialog.ObserveField("buttonSelected","closeProvider")
    m.top.dialog = dialog
end sub
function publicYouTubeAction(action as Object) as Boolean
    if action.kind = "youtubeInput"
        rememberScreen()
        keyboard("YouTube channel, handle or playlist","youtubeInput",false)
    else if action.kind = "youtubePage"
        publicYouTubeLoad(action.point,5)
    else if action.kind = "youtubeRefresh"
        if publicYouTubeCurrent() then publicOpenYouTube(m.publicYouTube.input,m.publicYouTube.sourceId)
    else if action.kind = "youtubeVideo" or action.kind = "youtubeSourceNotice"
        publicYouTubeNotice(action)
    else
        return false
    end if
    return true
end function

function publicYouTubeRestore(previous as Object) as Boolean
    saved = invalid
    for each action in previous.actions
        if action.kind = "youtubeRefresh" then saved = action.saved
    end for
    if Type(saved) <> "roAssociativeArray" then return false
    m.publicYouTube = saved
    if not publicYouTubeCurrent()
        m.publicYouTube = invalid
        publicSourceSettings()
        m.status.text = "That source or account changed. Review your source settings."
        return true
    end if
    saved.pending = false
    saved.error = ""
    point = saved.window.known[0]
    if saved.window.pages.Count() > 0 then point = saved.window.known[saved.window.pages[0].index]
    if previous.index >= 0 and previous.index < previous.actions.Count()
        selectedAction = previous.actions[previous.index]
        if selectedAction.kind = "youtubeVideo" then saved.focusKey = selectedAction.key
    end if
    saved.window.pages = []
    rows("Refreshing YouTube catalog",["Back"],[{kind:"back"}])
    publicYouTubeLoad(point,5)
    return true
end function

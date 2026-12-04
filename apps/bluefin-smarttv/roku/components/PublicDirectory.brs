' Anonymous Live TV directory. Only a fresh shared-Rust exact-ID Plan starts a player.
sub publicOpenDirectory(query as String)
    if not m.freeTVEnabled or not m.publicPrefs.directoryEnabled
        m.status.text = "Enable Free TV and IPTV.org to browse public channels."
        return
    end if
    view = {directory:true,window:pCatalogWindow(),sourceId:"iptv-org",parent:invalid,pending:false,account:m.accountGeneration,revision:m.publicRevision,country:m.publicPrefs.directoryCountry,query:query,retryIndex:invalid,continueIndex:invalid,continuationRequired:false,failedPage:false,problem:""}
    m.publicWindow = view
    publicBrowseIndex(view,0,0)
end sub
sub publicDirectoryLoad(view as Object, index as Integer, attempt as Integer)
    if not publicCatalogCurrent(view) or view.pending then return
    point = pCatalogRequestPoint(view.window,index)
    if point = invalid then return
    if attempt = 0 then view.continuationRequired = false
    cursor = point.cursor
    input = {operation:"publicLiveDirectoryBrowse",providerId:"iptv-org",enabled:true,freeTVEnabled:true,country:view.country}
    if view.query <> "" then input.query = view.query
    if cursor <> invalid then input.cursor = cursor
    m.publicWindow = view
    if view.window.pages.Count() = 0 then rows("Loading public channels",["Back"],[{kind:"back"}])
    publicRequest("directoryBrowse",input,{window:view,cursor:cursor,index:point.index,target:index,attempt:attempt})
    view.pending = m.publicTask <> invalid
    if view.pending then m.status.text = "Loading public channels..."
end sub
sub publicDirectoryResponse(context as Object, data as Object)
    if context.kind = "directoryPlan"
        if context.playback <> m.playbackGeneration or not m.freeTVEnabled or not m.publicPrefs.directoryEnabled then return
        if context.country <> m.publicPrefs.directoryCountry then return
        if not pDirectoryChannel(data,context.id) then return
        if context.country <> "unselected" and data.country <> context.country then return
        publicDirectoryStart(data,context)
        return
    end if
    view = context.window
    if not publicCatalogCurrent(view) then return
    view.pending = false
    if not pDirectoryPage(data,view.country)
        view.failedPage = true
        view.retryIndex = context.target
        publicDirectoryRender(view,"The public directory response is invalid.")
        return
    end if
    publicCatalogAccept(view,context,data)
end sub
sub publicDirectoryRender(view as Object, problem as String)
    if not publicCatalogCurrent(view) then return
    view.problem = problem
    selectedId = ""
    if m.publicCatalogVisible and m.list.itemFocused >= 0 and m.list.itemFocused < m.actions.Count()
        previous = m.actions[m.list.itemFocused]
        if previous.kind = "publicDirectoryItem" then selectedId = previous.channel.id
    end if
    m.publicWindow = view
    labels = ["Find a public channel"]
    actions = [{kind:"publicDirectorySearch"}]
    pages = view.window.pages
    if pages.Count() > 0 and pages[0].index > 0
        labels.Push("Earlier public channels")
        actions.Push({kind:"publicPage",window:view,index:pages[0].index-1})
    end if
    selectedIndex = 0
    for each page in pages
        for each channel in page.items
            if channel.id = selectedId then selectedIndex = actions.Count()
            labels.Push(channel.name+" - "+channel.country)
            actions.Push({kind:"publicDirectoryItem",channel:channel,country:view.country,station:channel})
        end for
    end for
    if labels.Count() = 1
        labels.Push("No channels in this range")
        actions.Push({kind:"waitAccount"})
    end if
    if problem <> "" and view.failedPage
        labels.Push("Retry channel page")
        actions.Push({kind:"publicPage",window:view,index:view.retryIndex,explicit:true})
    end if
    if view.continuationRequired
        labels.Push("Continue public channels")
        actions.Push({kind:"publicPage",window:view,index:view.continueIndex,explicit:true})
    else if pages.Count() > 0
        last = pages[pages.Count()-1]
        if last.index+1 < view.window.known.Count()
            labels.Push("Continue public channels")
            actions.Push({kind:"publicPage",window:view,index:last.index+1})
        end if
    end if
    labels.Push("Refresh directory")
    actions.Push({kind:"publicDirectory",query:view.query})
    labels.Push("Back")
    actions.Push({kind:"back"})
    rows("Public channels - "+view.country,labels,actions)
    m.publicCatalogVisible = true
    m.list.jumpToItem = selectedIndex
    m.status.text = "IPTV.org directory. Broadcaster rights and regional availability apply."
    if problem <> "" then m.status.text = problem
end sub
sub publicDirectoryDetail(channel as Object, country as String)
    if not m.freeTVEnabled or not m.publicPrefs.directoryEnabled or country <> m.publicPrefs.directoryCountry then return
    if not pDirectoryChannel(channel,invalid) then return
    labels = ["Watch "+channel.name,"Source and broadcast rights","Back"]
    notice = channel.description+Chr(10)+channel.credit+Chr(10)+channel.sourceUrl+Chr(10)+channel.licenseUrl
    actions = [{kind:"publicDirectoryPlay",id:channel.id,station:channel},{kind:"publicLiveNotice",notice:notice},{kind:"back"}]
    rows(channel.name,labels,actions)
    m.status.text = channel.credit
end sub
sub beginPublicDirectory(id as String)
    if not m.freeTVEnabled or not m.publicPrefs.directoryEnabled or not pDirectoryId(id) then return
    invalidateCatalog()
    if m.task <> invalid or m.pendingItem <> invalid
        m.status.text = "Wait for the current library action, then select Watch again."
        return
    end if
    if m.lease <> invalid
        stopPlayer()
        m.pendingPublic = {id:id,account:m.accountGeneration,revision:m.publicRevision,country:m.publicPrefs.directoryCountry,directory:true}
        return
    end if
    stopPlayer()
    input = {operation:"publicLiveDirectoryPlan",providerId:"iptv-org",enabled:true,freeTVEnabled:true,country:m.publicPrefs.directoryCountry,channelId:id}
    publicRequest("directoryPlan",input,{id:id,playback:m.playbackGeneration,country:m.publicPrefs.directoryCountry})
end sub
sub publicDirectoryStart(channel as Object, context as Object)
    if context.playback <> m.playbackGeneration or context.account <> m.accountGeneration or context.revision <> m.publicRevision then return
    content = CreateObject("roSGNode","ContentNode")
    content.url = channel.streamUrl
    content.title = channel.name
    content.description = channel.credit
    content.streamFormat = "hls"
    agent = CreateObject("roHttpAgent")
    agent.SetCertificatesFile("common:/certs/ca-bundle.crt")
    m.video.SetHttpAgent(agent)
    m.player = m.video
    m.current = {Id:channel.id,Name:channel.name,Type:"TvChannel"}
    m.publicPlaying = true
    m.publicDirectoryActive = {id:channel.id,country:context.country,account:context.account,revision:context.revision}
    m.player.content = content
    showNativeVideo()
    m.player.control = "play"
end sub
function publicDirectoryAction(action as Object) as Boolean
    if action.kind = "publicDirectory"
        rememberScreen()
        invalidateCatalog()
        query = ""
        if action.query <> invalid then query = action.query
        publicOpenDirectory(query)
    else if action.kind = "publicDirectorySearch"
        keyboard("Channel or category","publicDirectoryQuery",false)
    else if action.kind = "publicDirectoryItem"
        rememberScreen()
        publicDirectoryDetail(action.channel,action.country)
    else if action.kind = "publicDirectoryPlay"
        m.playbackScreen = screen()
        beginPublicDirectory(action.id)
    else if action.kind = "publicDirectoryCountry"
        keyboard("Broadcaster country (blank means all)","publicDirectoryCountry",false)
    else if action.kind = "publicDirectoryToggle"
        m.publicPrefs.directoryEnabled = not m.publicPrefs.directoryEnabled
        publicSaveDirectoryPreferences()
        publicLiveMenu()
    else
        return false
    end if
    return true
end function

' A broadcaster filter is independent of book/media distribution rights.
' Retire only an active or pending directory player; library audio keeps its owner.
sub publicSaveDirectoryPreferences()
    retire = m.publicDirectoryActive <> invalid
    if m.pendingPublic <> invalid
        if m.pendingPublic.directory = true then retire = true
    end if
    if m.publicContext <> invalid and m.publicTask <> invalid
        if m.publicContext.kind = "directoryPlan" then retire = true
    end if
    if retire then stopPlayer()
    publicSavePreferences(false)
end sub

sub stationGuideStop()
    m.stationGuideClock.control = "stop"
    m.stationGuidePanel.visible = false
    m.top.findNode("stationGuideLogo").uri = ""
    if m.stationGuideTask <> invalid
        m.stationGuideTask.UnobserveField("result")
        m.stationGuideTask.cancel = true
        m.stationGuideTask = invalid
    end if
end sub

function stationGuideSlot(item as Dynamic) as String
    if item = invalid then return "No listing"
    time = CreateObject("roDateTime")
    time.FromSeconds(item.begins)
    time.ToLocalTime()
    return time.GetHours().ToStr()+":"+Right("0"+time.GetMinutes().ToStr(),2)+"  "+item.title
end function

sub stationGuideFocus()
    if m.stationGuideClock = invalid or m.actions = invalid or not m.freeTVEnabled or not m.list.visible then return
    index = m.list.itemFocused
    if index < 0 then index = 0
    if index >= m.actions.Count() then return
    first = index-5
    if first < 0 then first = 0
    last = index+7
    if last >= m.actions.Count() then last = m.actions.Count()-1
    ids = []
    now = CreateObject("roDateTime").AsSeconds()
    m.stationGuidePanel.visible = false
    for row = first to last
        action = m.actions[row]
        channel = action.station
        if channel <> invalid
            entry = m.stationGuideCache[channel.id]
            current = invalid
            following = invalid
            fresh = false
            if entry <> invalid
                fresh = entry.refresh > now
                for each item in entry.programs
                    if item.begins <= now and now < item.finishes
                        if current = invalid
                            current = item
                        else if current.begins < item.begins
                            current = item
                        end if
                    else if item.begins > now
                        if following = invalid
                            following = item
                        else if following.begins > item.begins
                            following = item
                        end if
                    end if
                end for
            end if
            if not fresh then ids.Push(channel.id)
            if action.kind = "publicDirectoryItem" or action.kind = "publicLiveDetail"
                label = channel.name
                if current <> invalid then label = label+"   ·   "+current.title
                m.list.content.GetChild(row).title = label
            end if
            if row = index
                m.stationGuidePanel.visible = true
                logo = m.top.findNode("stationGuideLogo")
                logoUrl = ""
                if channel.artworkUrl <> invalid and pPublicURL(channel.artworkUrl) then logoUrl = channel.artworkUrl
                if logo.uri <> logoUrl then logo.uri = logoUrl
                identity = m.top.findNode("stationGuideIdentity")
                identity.text = Left(channel.name,16)
                identity.visible = logo.loadStatus <> "ready" or logoUrl = ""
                m.top.findNode("stationGuideDescription").text = channel.description
                m.top.findNode("stationGuideNow").text = "Now"+Chr(10)+stationGuideSlot(current)
                m.top.findNode("stationGuideNext").text = "Next"+Chr(10)+stationGuideSlot(following)
            end if
        end if
    end for
    if ids.Count() = 0 or m.stationGuideTask <> invalid then return
    m.stationGuideIds = ids
    m.stationGuideTask = CreateObject("roSGNode","PublicTask")
    m.stationGuideTask.request = {mode:"catalog",input:{operation:"publicLiveGuide",channelIds:ids},preferences:m.publicPrefs,freeTVEnabled:m.freeTVEnabled}
    m.stationGuideTask.ObserveField("result","stationGuideResponse")
    m.stationGuideTask.control = "RUN"
end sub

sub stationGuideResponse()
    if m.stationGuideTask = invalid then return
    result = m.stationGuideTask.result
    if result = invalid then return
    m.stationGuideTask.UnobserveField("result")
    m.stationGuideTask = invalid
    deadline = CreateObject("roDateTime").AsSeconds()+120
    programs = []
    if result.ok and Type(result.data) = "roAssociativeArray"
        if Type(result.data.programs) = "roArray"
            if result.data.programs.Count() <= 4096
                programs = result.data.programs
                deadline = deadline+180
            end if
        end if
    end if
    if m.stationGuideCache.Count() > 160 then m.stationGuideCache = {}
    for each id in m.stationGuideIds
        m.stationGuideCache[id] = {refresh:deadline,programs:[]}
    end for
    for each slot in programs
        if Type(slot) = "roAssociativeArray"
            if pHas(m.stationGuideIds,slot.channelId) and pString(slot.title,1024)
                begins = pSportsTime(slot.start)
                finishes = pSportsTime(slot.end)
                if begins <> invalid and finishes <> invalid
                    if finishes > begins then m.stationGuideCache[slot.channelId].programs.Push({title:slot.title,begins:begins,finishes:finishes})
                end if
            end if
        end if
    end for
    stationGuideFocus()
end sub

' Native public browsing. Network work stays in PublicTask; UI callbacks own focus.
sub publicInit()
    m.publicSeed = pSeed()
    m.publicPrefs = pDefaults()
    m.publicRevision = 0
    m.publicGeneration = 0
    m.publicAudioGeneration = 0
    m.publicTask = invalid
    m.publicBook = invalid
    m.publicDirectoryActive = invalid
    m.publicWindow = invalid
    m.publicCatalogVisible = false
    m.publicYouTube = invalid
    m.publicAudioTask = invalid
    m.publicContext = invalid
    m.publicSearchState = invalid
    m.publicBlockedUntil = 0
    m.publicQueue = []
    m.publicQueueIndex = 0
    m.publicQueueParent = invalid
    m.publicActive = invalid
    m.publicDeferred = invalid
    m.publicRepeat = "off"
    m.publicResume = invalid
    m.publicDate = Left(CreateObject("roDateTime").ToISOString(),10)
    section = CreateObject("roRegistrySection", "bluefin-public")
    raw = section.Read("preferences.v1")
    if raw <> ""
        saved = invalid
        if Len(raw) <= 65536 then saved = ParseJson(raw)
        if pPreferences(saved) then m.publicPrefs = saved else m.publicPrefs.enabled = false
    end if
    m.publicValidPreferences = FormatJson(m.publicPrefs)
    raw = section.Read("queue.v1")
    if Len(raw) <= 8192 and raw <> ""
        value = ParseJson(raw)
        if Type(value) = "roAssociativeArray"
            if value.schema = 1 and pHas(["off","all","one"],value.repeatMode)
                if Type(value.item) = "roAssociativeArray"
                    if pId(value.item.sourceId)
                        if pItemRecord(value.item,value.item.sourceId) then m.publicResume = value
                    end if
                end if
            end if
        end if
    end if
    if m.publicSeed = invalid
        m.publicSeed = {schema:1,sources:[],pages:[],plans:[]}
        m.publicPrefs.enabled = false
    end if
end sub
sub publicCancelBrowse()
    m.publicGeneration = m.publicGeneration + 1
    if m.publicWindow <> invalid then m.publicWindow.pending = false
    if m.publicTask <> invalid
        m.publicTask.UnobserveField("result")
        m.publicTask.cancel = true
        m.publicTask = invalid
    end if
end sub
sub publicInvalidate()
    publicG3Leave()
    m.publicCatalogVisible = false
    m.publicYouTube = invalid
    publicCloseBook(false)
    if m.publicSportsRefresh <> invalid then m.publicSportsRefresh.control = "stop"
    m.publicSportsView = invalid
    publicCancelBrowse()
    m.publicSearchState = invalid
end sub
function publicSources() as Object
    values = []
    for each source in m.publicSeed.sources
        values.Push(source)
    end for
    for each custom in m.publicPrefs.custom
        values.Push(custom.source)
    end for
    return values
end function
function publicCurrent(item as Dynamic) as Boolean
    return pVisible(m.publicSeed, m.publicPrefs, item)
end function
sub publicRequest(kind as String, input as Object, context as Object)
    context.kind = kind
    context.input = input
    publicCancelBrowse()
    now = CreateObject("roDateTime").AsSeconds()
    if now < m.publicBlockedUntil
        m.status.text = "Public browsing is waiting for the service retry delay."
        if Left(kind,2)="g3" then publicG3Failed(context,m.status.text)
        if (kind = "browse" or kind = "directoryBrowse") and context.window <> invalid
            context.window.pending = false
            context.window.failedPage = true
            context.window.retryIndex = context.target
            publicCatalogRender(context.window,m.status.text)
        end if
        return
    end if
    context.kind = kind
    context.generation = m.publicGeneration
    context.account = m.accountGeneration
    context.revision = m.publicRevision
    m.publicContext = context
    m.publicTask = CreateObject("roSGNode", "PublicTask")
    requestMode = "read"
    if kind = "youtubeCatalog" then requestMode = "youtubeCatalog"
    m.publicTask.request = {mode:requestMode,input:input,preferences:m.publicPrefs,freeTVEnabled:m.freeTVEnabled}
    m.publicTask.ObserveField("result","publicResponse")
    m.publicTask.control = "RUN"
end sub
sub publicResponse()
    if m.publicTask = invalid then return
    result = m.publicTask.result
    context = m.publicContext
    m.publicTask.UnobserveField("result")
    m.publicTask = invalid
    if context.generation <> m.publicGeneration or context.account <> m.accountGeneration or context.revision <> m.publicRevision then return
    if not result.ok
        if result.retrySeconds <> invalid then m.publicBlockedUntil = CreateObject("roDateTime").AsSeconds() + result.retrySeconds
        if Left(context.kind,2)="g3"
            publicG3Failed(context,result.message)
        else if context.kind = "youtubeCatalog"
            publicYouTubeFailed(result.message)
        else if (context.kind = "browse" or context.kind = "directoryBrowse") and context.window <> invalid
            context.window.pending = false
            context.window.retryIndex = context.target
            context.window.failedPage = true
            publicCatalogRender(context.window,result.message)
        else if Left(context.kind,6) = "sports"
            publicSportsFailed(context,result.message)
        else if context.kind = "search"
            if m.publicSearchState <> invalid
                m.publicSearchState.failures = m.publicSearchState.failures + 1
                publicSearchNext()
            end if
        else
            rows("Public source unavailable",["Retry","Back"],[{kind:"publicRetry",context:context},{kind:"back"}])
            m.status.text = result.message
        end if
        return
    end if
    data = result.data
    if Left(context.kind,2)="g3"
        publicG3Response(context,data)
    else if context.kind = "directoryBrowse" or context.kind = "directoryPlan"
        publicDirectoryResponse(context,data)
    else if context.kind = "youtubeCatalog"
        publicYouTubeResponse(context,data)
    else if context.kind = "book" or context.kind = "resource"
        if not publicCurrent(context.item) then return
        if data.itemId <> context.item.id or data.sourceId <> context.item.sourceId then return
        publicShowBook(data)
    else if context.kind = "browse"
        view = context.window
        if view = invalid then return
        view.pending = false
        if not pPageRecord(data,context.sourceId)
            view.failedPage = true
            view.retryIndex = context.target
            publicCatalogRender(view,"The source returned an invalid catalog page.")
            return
        end if
        publicCatalogAccept(view,context,data)
    else if context.kind = "inspect"
        if Type(data) <> "roAssociativeArray" then return
        if data.schema <> 1 or not pDescriptor(data.descriptor) or not pSourceRecord(data.source)
            m.status.text = "This source returned invalid metadata."
            return
        end if
        if not CreateObject("roRegex","^custom-[a-f0-9]{24}$","").IsMatch(data.source.id) then return
        found = false
        for index = 0 to m.publicPrefs.custom.Count()-1
            if m.publicPrefs.custom[index].source.id = data.source.id
                m.publicPrefs.custom[index] = {source:data.source,descriptor:data.descriptor}
                found = true
            end if
        end for
        if not found
            if m.publicPrefs.custom.Count() >= 16
                m.status.text = "This TV has reached its 16 added-source limit."
                return
            end if
            m.publicPrefs.custom.Push({source:data.source,descriptor:data.descriptor})
        end if
        m.publicPrefs.overrides[data.source.id] = true
        publicSavePreferences(true)
        publicSourceSettings()
    else if context.kind = "search"
        if pPageRecord(data,context.sourceId) and m.publicSearchState <> invalid
            for each item in data.items
                publicSearchAdd(item)
            end for
        end if
        publicSearchNext()
    else if Left(context.kind,6) = "sports"
        publicSportsResponse(context,data)
    end if
end sub
function publicMatches(item as Object, category as String) as Boolean
    if category = "Home" or category = "Search" then return true
    if category = "Movies" then return item.kind = "movie"
    if category = "TV Shows" then return item.kind = "episode"
    if category = "Music" then return item.kind = "audio" or item.kind = "audiobook" or item.kind = "musicVideo"
    return false
end function
sub publicHome(category as String)
    invalidateCatalog()
    labels = []
    actions = []
    if category = "Music" and m.publicResume <> invalid
        labels.Push("Resume queue: " + m.publicResume.item.title)
        actions.Push({kind:"publicResume"})
    end if
    for each page in m.publicSeed.pages
        if page.parentItemId = invalid
            for each item in page.response.items
                if publicCurrent(item) and publicMatches(item,category)
                    labels.Push(item.title)
                    actions.Push({kind:"publicItem",item:item})
                end if
            end for
        end if
    end for
    for each source in publicSources()
        if pEnabled(m.publicSeed,m.publicPrefs,source.id)
            labels.Push("Browse " + source.title)
            actions.Push({kind:"publicBrowse",sourceId:source.id,cursor:invalid,parent:invalid})
        end if
    end for
    if labels.Count() = 0
        labels.Push("Choose sources and a content country")
        actions.Push({kind:"publicSources"})
    end if
    labels.Push("Libraries & sources")
    actions.Push({kind:"publicSources"})
    rows(category,labels,actions)
    m.status.text = "Public libraries work without a Bluefin account. Source and country choices apply on this TV."
end sub
sub publicBrowse(sourceId as String, cursor as Dynamic, parent as Dynamic)
    if not pEnabled(m.publicSeed,m.publicPrefs,sourceId)
        m.status.text = "Enable this source and choose an eligible content country first."
        return
    end if
    custom = pFindCustom(m.publicPrefs,sourceId)
    if custom <> invalid and parent = invalid
        if custom.descriptor.kind = "youtube"
            publicOpenYouTube(custom.descriptor.url,sourceId)
            return
        end if
    end if
    if parent <> invalid
        if not publicCurrent(parent) then return
    end if
    window = pCatalogWindow()
    window.known[0].cursor = cursor
    view = {window:window,sourceId:sourceId,parent:parent,pending:false,account:m.accountGeneration,revision:m.publicRevision,retryIndex:invalid,continueIndex:invalid,continuationRequired:false,failedPage:false,problem:""}
    m.publicWindow = view
    publicBrowseIndex(view,0,0)
end sub
function publicCatalogCurrent(view as Dynamic) as Boolean
    if view = invalid then return false
    if view.account <> m.accountGeneration or view.revision <> m.publicRevision then return false
    if view.directory = true then return m.freeTVEnabled and m.publicPrefs.directoryEnabled and view.country = m.publicPrefs.directoryCountry
    if not pEnabled(m.publicSeed,m.publicPrefs,view.sourceId) then return false
    if view.parent <> invalid
        if not publicCurrent(view.parent) then return false
    end if
    return true
end function
sub publicBrowseIndex(view as Object, index as Integer, attempt as Integer)
    if view.directory = true
        publicDirectoryLoad(view,index,attempt)
        return
    end if
    if not publicCatalogCurrent(view) or view.pending then return
    point = pCatalogRequestPoint(view.window,index)
    if point = invalid then return
    if attempt = 0 then view.continuationRequired = false
    extra = {}
    if point.cursor <> invalid then extra.cursor = point.cursor
    if view.parent <> invalid
        if pFindCustom(m.publicPrefs,view.sourceId) = invalid then extra.parentItemId = view.parent.id
        if point.cursor = invalid and view.parent.catalogCursor <> invalid then extra.cursor = view.parent.catalogCursor
    end if
    m.publicWindow = view
    if view.window.pages.Count() = 0 then rows("Loading public library",["Back"],[{kind:"back"}])
    publicRequest("browse",pInput(m.publicPrefs,view.sourceId,"Browse",extra),{sourceId:view.sourceId,cursor:point.cursor,parent:view.parent,window:view,index:point.index,target:index,attempt:attempt})
    view.pending = m.publicTask <> invalid
    if view.pending then m.status.text = "Loading more titles..."
end sub
sub publicCatalogAccept(view as Object, context as Object, data as Object)
    problem = pCatalogAdd(view.window,context.cursor,data)
    if problem <> ""
        view.retryIndex = context.target
        view.failedPage = true
        publicCatalogRender(view,problem)
        return
    end if
    view.retryIndex = invalid
    view.failedPage = false
    view.continuationRequired = false
    continuation = pCatalogContinuation(view.window,context.index,context.target,data.items.Count())
    if continuation <> invalid
        if context.attempt < 4
            publicBrowseIndex(view,continuation,context.attempt+1)
            return
        end if
        view.continueIndex = continuation
        view.continuationRequired = true
        publicCatalogRender(view,"Five source pages were checked. Continue browsing to resume at the next unconsumed page.")
        return
    end if
    if context.index < context.target
        publicCatalogRender(view,"The source no longer provides the discovered continuation. Refresh this source.")
        return
    end if
    publicCatalogRender(view,"")
end sub
sub publicCatalogRender(view as Object, problem as String)
    if view.directory = true
        publicDirectoryRender(view,problem)
        return
    end if
    if not publicCatalogCurrent(view) then return
    view.problem = problem
    selectedId = ""
    if m.publicCatalogVisible and m.list.itemFocused >= 0 and m.list.itemFocused < m.actions.Count()
        old = m.actions[m.list.itemFocused]
        if old.kind = "publicItem" then selectedId = old.item.id
    end if
    m.publicWindow = view
    labels = []
    actions = []
    pages = view.window.pages
    if pages.Count() > 0 and pages[0].index > 0
        earlier = view.window.known[pages[0].index-1]
        labels.Push("Earlier titles")
        actions.Push({kind:"publicPage",window:view,index:earlier.index})
    end if
    selectedIndex = 0
    for each page in pages
        for each item in page.items
            if publicCurrent(item)
                if item.id = selectedId then selectedIndex = actions.Count()
                labels.Push(item.title)
                actions.Push({kind:"publicItem",item:item})
            end if
        end for
    end for
    if labels.Count() = 0
        labels.Push("No available titles in this range")
        actions.Push({kind:"waitAccount"})
    end if
    if problem <> "" and view.failedPage
        labels.Push("Retry this page")
        actions.Push({kind:"publicPage",window:view,index:view.retryIndex,explicit:true})
    end if
    if view.continuationRequired
        labels.Push("Continue browsing")
        actions.Push({kind:"publicPage",window:view,index:view.continueIndex,explicit:true})
    else if pages.Count() > 0
        last = pages[pages.Count()-1]
        if last.index+1 < view.window.known.Count()
            labels.Push("Continue browsing")
            actions.Push({kind:"publicPage",window:view,index:last.index+1})
        end if
    end if
    labels.Push("Refresh source")
    actions.Push({kind:"publicBrowse",sourceId:view.sourceId,cursor:invalid,parent:view.parent})
    labels.Push("Back")
    actions.Push({kind:"back"})
    source = pFindSource(m.publicSeed,m.publicPrefs,view.sourceId)
    title = source.title
    if view.parent <> invalid then title = view.parent.title
    rows(title,labels,actions)
    m.publicCatalogVisible = true
    m.list.jumpToItem = selectedIndex
    m.status.text = "Source: "+source.title+". Source and license are shown for each title."
    if problem <> "" then m.status.text = problem
end sub
sub publicCatalogFocus()
    if not m.publicCatalogVisible or m.publicWindow = invalid then return
    view = m.publicWindow
    if view.pending or m.publicTask <> invalid or not publicCatalogCurrent(view) then return
    index = m.list.itemFocused
    if index <= 0 or index >= m.actions.Count() then return
    action = m.actions[index]
    if action.kind = "publicPage"
        if action.explicit = true or view.continuationRequired then return
        if view.failedPage and action.index = view.retryIndex then return
        pages = view.window.pages
        if pages.Count() > 0
            last = pages[pages.Count()-1]
            if action.index = last.index+1 then publicBrowseIndex(view,action.index,0)
        end if
    end if
end sub
function publicCatalogRestore(previous as Object) as Boolean
    if previous.publicCatalog = invalid then return false
    view = previous.publicCatalog
    if not publicCatalogCurrent(view)
        publicSourceSettings()
        m.status.text = "The account or source settings changed. Choose this source again."
        return true
    end if
    view.pending = false
    publicCatalogRender(view,view.problem)
    if previous.index >= 0 and previous.index < m.actions.Count() then m.list.jumpToItem = previous.index
    return true
end function
sub publicItem(item as Object)
    if not publicCurrent(item)
        m.status.text = "This title is no longer available with the current source settings."
        return
    end if
    labels = []
    actions = []
    if item.hasChildren
        labels.Push("Browse chapters or files")
        actions.Push({kind:"publicBrowse",sourceId:item.sourceId,cursor:invalid,parent:item})
        if item.kind = "audiobook"
            labels.Push("Play complete audiobook")
            actions.Push({kind:"publicPlay",item:item})
        end if
    else if pHas(item.permittedActions,"play")
        labels.Push("Play")
        actions.Push({kind:"publicPlay",item:item})
    end if
    if item.kind = "book" and pHas(item.permittedActions,"read")
        labels.Push("Read in Bluefin")
        actions.Push({kind:"publicReadBook",item:item})
    end if
    if item.kind = "image" and pHas(item.permittedActions,"download")
        labels.Push("View complete image")
        actions.Push({kind:"publicReadBook",item:item})
    end if
    labels.Push("Source and license")
    actions.Push({kind:"publicNotice",item:item})
    if pHas(item.permittedActions,"read") or pHas(item.permittedActions,"download") or pHas(item.permittedActions,"openSource")
        labels.Push("Original source page")
        actions.Push({kind:"provider",url:item.sourceUrl})
    end if
    labels.Push("Remove this title")
    actions.Push({kind:"publicRemove",item:item})
    labels.Push("Back")
    actions.Push({kind:"back"})
    rows(item.title,labels,actions)
    m.status.text = item.creator
    if pString(item.description,8192) then m.status.text = Left(item.description,170)
end sub
sub publicNotice(item as Object)
    notice = item.title + Chr(10) + item.creator
    if pString(item.attribution,8192) then notice += Chr(10) + item.attribution
    if Type(item.license) = "roAssociativeArray"
        if pString(item.license.name,512) then notice += Chr(10) + item.license.name
        if pPublicURL(item.license.url) then notice += Chr(10) + item.license.url
    end if
    notice += Chr(10) + item.sourceUrl
    dialog = CreateObject("roSGNode","Dialog")
    dialog.title = "Source and license"
    dialog.message = notice
    dialog.buttons = ["Close"]
    dialog.ObserveField("buttonSelected","closeProvider")
    m.top.dialog = dialog
end sub
sub publicSourceSettings()
    labels = []
    actions = []
    if m.publicPrefs.enabled then labels.Push("Free libraries: On") else labels.Push("Free libraries: Off")
    actions.Push({kind:"publicMaster"})
    labels.Push("Content country: " + m.publicPrefs.country)
    actions.Push({kind:"publicCountry"})
    labels.Push("Add a public source")
    actions.Push({kind:"publicAdd"})
    labels.Push("Browse a YouTube channel or playlist")
    actions.Push({kind:"youtubeInput"})
    for each source in publicSources()
        on = source.defaultEnabled
        if m.publicPrefs.overrides.DoesExist(source.id) then on = m.publicPrefs.overrides[source.id]
        label = source.title + ": Off"
        if on then label = source.title + ": On"
        if not pAllowed(source.eligibility.allowedCountries,m.publicPrefs.country) then label += " — choose a supported country"
        labels.Push(label)
        actions.Push({kind:"publicToggle",sourceId:source.id})
        labels.Push("Browse " + source.title)
        actions.Push({kind:"publicBrowse",sourceId:source.id,cursor:invalid,parent:invalid})
        if pFindCustom(m.publicPrefs,source.id) <> invalid
            labels.Push("Remove source: " + source.title)
            actions.Push({kind:"publicDeleteSource",sourceId:source.id})
        end if
    end for
    if m.publicPrefs.removed.Count() > 0
        labels.Push("Restore removed titles (" + m.publicPrefs.removed.Count().ToStr() + ")")
        actions.Push({kind:"publicRestore"})
    end if
    labels.Push("Live TV sources")
    actions.Push({kind:"publicLive"})
    labels.Push("Appearance")
    actions.Push({kind:"appearance"})
    labels.Push("Back")
    actions.Push({kind:"back"})
    rows("Libraries & sources",labels,actions)
    m.status.text = "Country is your explicit choice. Switching a source off stops its public playback."
end sub
sub publicSavePreferences(stopPublic as Boolean)
    if not pPreferences(m.publicPrefs)
        m.publicPrefs = ParseJson(m.publicValidPreferences)
        m.status.text = "This TV cannot save more source settings. Remove an unused source or restore removed titles."
        return
    end if
    if stopPublic then m.publicRevision = m.publicRevision + 1
    publicInvalidate()
    if stopPublic and (m.publicActive <> invalid or m.publicAudioTask <> invalid or m.publicDeferred <> invalid or m.publicDirectoryActive <> invalid or m.pendingPublic <> invalid) then stopPlayer()
    raw = FormatJson(m.publicPrefs)
    m.publicValidPreferences = raw
    section = CreateObject("roRegistrySection","bluefin-public")
    wrote = section.Write("preferences.v1",raw)
    flushed = section.Flush()
    if not wrote or not flushed then m.status.text = "These source settings apply for this session; the TV could not save them."
end sub
sub publicSearchMenu()
    searchLabels = ["Search public libraries","Explore TV Shows","Explore Movies","Explore Music","Explore Sports","Explore Live TV","Libraries & sources"]
    searchActions = [{kind:"publicSearchTerm"},{kind:"publicCategory",title:"TV Shows"},{kind:"publicCategory",title:"Movies"},{kind:"publicCategory",title:"Music"},{kind:"publicSports"},{kind:"publicLive"},{kind:"publicSources"}]
    rows("Welcome to Search",searchLabels,searchActions)
    m.status.text = "Search the enabled public libraries, or explore a category."
end sub
sub publicSearchAdd(item as Object)
    state = m.publicSearchState
    if state = invalid then return
    key = item.sourceId + "/" + item.id
    if state.seen.DoesExist(key) or state.items.Count() >= 200 or not publicCurrent(item) then return
    state.seen[key] = true
    state.items.Push(item)
end sub
sub publicSearchBegin(term as String)
    invalidateCatalog()
    term = Left(term.Trim(),128)
    if term = ""
        publicSearchMenu()
        return
    end if
    state = {term:term,items:[],seen:{},sources:[],index:0,failures:0}
    m.publicSearchState = state
    for each page in m.publicSeed.pages
        for each item in page.response.items
            if Instr(1,LCase(item.title+" "+item.creator),LCase(term)) > 0 then publicSearchAdd(item)
        end for
    end for
    for each source in publicSources()
        if pEnabled(m.publicSeed,m.publicPrefs,source.id) and source.supportsSearch = true then state.sources.Push(source.id)
    end for
    rows("Searching public libraries",["Back"],[{kind:"back"}])
    publicSearchNext()
end sub
sub publicSearchNext()
    state = m.publicSearchState
    if state = invalid then return
    if state.index < state.sources.Count()
        sourceId = state.sources[state.index]
        state.index = state.index + 1
        publicRequest("search",pInput(m.publicPrefs,sourceId,"Browse",{query:state.term}),{sourceId:sourceId})
        return
    end if
    labels = []
    actions = []
    for each item in state.items
        labels.Push(item.title)
        actions.Push({kind:"publicItem",item:item})
    end for
    if labels.Count() = 0
        labels.Push("No matching available titles")
        actions.Push({kind:"waitAccount"})
    end if
    labels.Push("Search again")
    actions.Push({kind:"publicSearchTerm"})
    labels.Push("Back")
    actions.Push({kind:"back"})
    rows("Search: "+state.term,labels,actions)
    if state.failures > 0 then m.status.text = "Reviewed matches are shown. Some online sources could not refresh; browse a source to retry."
end sub
function publicKeyboard(kind as String, text as String) as Boolean
    if publicG3Keyboard(kind,text) then return true
    if kind = "publicCountry"
        country = UCase(text)
        if country = "" then country = "unselected"
        if not pCountry(country)
            m.status.text = "Enter a two-letter content country, such as US, or leave it blank."
            return true
        end if
        m.publicPrefs.country = country
        publicSavePreferences(true)
        publicSourceSettings()
    else if kind = "youtubeInput"
        publicOpenYouTube(text,invalid)
    else if kind = "publicDirectoryCountry"
        country = UCase(text.Trim())
        if country = "" then country = "unselected"
        if not pCountry(country)
            m.status.text = "Enter a two-letter broadcaster country, or leave it blank for all countries."
            return true
        end if
        m.publicPrefs.directoryCountry = country
        publicSaveDirectoryPreferences()
        publicLiveMenu()
    else if kind = "publicDirectoryQuery"
        publicOpenDirectory(Left(text.Trim(),256))
    else if kind = "publicSearch"
        publicSearchBegin(text)
    else if kind = "publicSourceURL"
        validURL = pPublicURL(text)
        sourceURL = text
        if m.publicDraft.kind = "youtube"
            youtube = pYTPrepare(text)
            if youtube <> invalid
                validURL = true
                sourceURL = youtube.watchUrl
            end if
        end if
        if not validURL
            m.status.text = "Use a public HTTPS source address without credentials or a fragment."
            return true
        end if
        m.publicDraft.url = sourceURL
        keyboard("Source name (optional)","publicSourceTitle",false)
    else if kind = "publicSourceTitle"
        if text <> "" then m.publicDraft.title = Left(text,160)
        rows("Checking public source",["Back"],[{kind:"back"}])
        publicRequest("inspect",{operation:"externalSourceInspect",source:m.publicDraft,country:m.publicPrefs.country},{})
    else if kind = "publicSportsDate"
        if not CreateObject("roRegex","^[0-9]{4}-[0-9]{2}-[0-9]{2}$","").IsMatch(text)
            m.status.text = "Use a date in YYYY-MM-DD format."
            return true
        end if
        m.publicDate = text
        publicSportsMenu()
    else
        return false
    end if
    return true
end function
function publicActivate(action as Object) as Boolean
    if publicG3Action(action) then return true
    kind = action.kind
    if kind = "publicCategory"
        publicHome(action.title)
    else if kind = "publicSources"
        rememberScreen()
        invalidateCatalog()
        publicSourceSettings()
    else if kind = "publicBrowse"
        rememberScreen()
        invalidateCatalog()
        publicBrowse(action.sourceId,action.cursor,action.parent)
    else if kind = "publicPage"
        publicBrowseIndex(action.window,action.index,0)
    else if kind = "publicItem"
        rememberScreen()
        invalidateCatalog()
        publicItem(action.item)
    else if kind = "publicReadBook"
        publicReadBook(action.item)
    else if kind = "publicNotice"
        publicNotice(action.item)
    else if kind = "publicMaster"
        m.publicPrefs.enabled = not m.publicPrefs.enabled
        publicSavePreferences(true)
        publicSourceSettings()
    else if kind = "publicCountry"
        keyboard("Content country (two-letter code)","publicCountry",false)
    else if kind = "publicToggle"
        source = pFindSource(m.publicSeed,m.publicPrefs,action.sourceId)
        if source = invalid then return true
        on = source.defaultEnabled
        if m.publicPrefs.overrides.DoesExist(source.id) then on = m.publicPrefs.overrides[source.id]
        m.publicPrefs.overrides[source.id] = not on
        publicSavePreferences(true)
        publicSourceSettings()
    else if kind = "publicDeleteSource"
        retained = []
        for each custom in m.publicPrefs.custom
            if custom.source.id <> action.sourceId then retained.Push(custom)
        end for
        m.publicPrefs.custom = retained
        m.publicPrefs.overrides.Delete(action.sourceId)
        publicSavePreferences(true)
        publicSourceSettings()
    else if kind = "publicRemove"
        key = action.item.sourceId + "/" + action.item.id
        if m.publicPrefs.removed.Count() < 256 and not pHas(m.publicPrefs.removed,key) then m.publicPrefs.removed.Push(key)
        publicSavePreferences(true)
        publicHome("Home")
    else if kind = "publicRestore"
        m.publicPrefs.removed = []
        publicSavePreferences(true)
        publicSourceSettings()
    else if kind = "publicAdd"
        rememberScreen()
        sourceLabels = ["Podcast / RSS","OPDS books","PeerTube","Public catalog","Website","YouTube","Public M3U television","Back"]
        sourceActions = [{kind:"publicAddKind",value:"rss"},{kind:"publicAddKind",value:"opds"},{kind:"publicAddKind",value:"peertube"},{kind:"publicAddKind",value:"catalog"},{kind:"publicAddKind",value:"website"},{kind:"publicAddKind",value:"youtube"},{kind:"publicAddKind",value:"m3u"},{kind:"back"}]
        rows("Add a public source",sourceLabels,sourceActions)
    else if kind = "publicAddKind"
        m.publicDraft = {kind:action.value}
        keyboard("Public HTTPS source URL","publicSourceURL",false)
    else if kind = "publicSearch"
        rememberScreen()
        invalidateCatalog()
        publicSearchMenu()
    else if kind = "publicSearchTerm"
        keyboard("Search public libraries","publicSearch",false)
    else if kind = "publicRetry"
        context = action.context
        publicRequest(context.kind,context.input,context)
    else if publicDirectoryAction(action)
        return true
    else if publicYouTubeAction(action)
        return true
    else if publicAudioAction(action)
        return true
    else if publicSportsAction(action)
        return true
    else
        return false
    end if
    return true
end function

function publicPrepareArtwork() as Boolean
    for each action in m.actions
        if action.kind = "publicItem"
            m.list.itemSize = [550,64]
            m.artPreview.visible = true
            publicLoadArtwork(action.item)
            focusArtwork()
            return true
        end if
    end for
    return false
end function
sub publicLoadArtwork(item as Object)
    if not publicCurrent(item) then return
    m.artPoster.uri = ""
    m.artTitle.text = Left(item.title,256)
    m.artProgress.width = 0
    agent = CreateObject("roHttpAgent")
    agent.SetCertificatesFile("common:/certs/ca-bundle.crt")
    m.artPoster.SetHttpAgent(agent)
    if Type(item.artwork) = "roAssociativeArray"
        if pPublicURL(item.artwork.url) then m.artPoster.uri = item.artwork.url
    end if
end sub

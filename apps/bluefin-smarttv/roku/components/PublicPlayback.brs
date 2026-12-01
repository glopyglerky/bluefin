' Public audio owns a separate request generation from catalog navigation.
sub publicStopPlayback()
    m.publicDirectoryActive = invalid
    if m.publicContext <> invalid
        if m.publicContext.kind = "directoryPlan" then publicCancelBrowse()
    end if
    if m.publicAudioProgress <> invalid then m.publicAudioProgress.control = "stop"
    m.publicAudioGeneration = m.publicAudioGeneration + 1
    m.publicActive = invalid
    m.publicDeferred = invalid
    if m.publicAudioTask <> invalid
        m.publicAudioTask.UnobserveField("result")
        m.publicAudioTask.cancel = true
        m.publicAudioTask = invalid
    end if
end sub
sub publicAudioRequest(mode as String, item as Object)
    if not publicCurrent(item) then return
    if m.publicQueueParent <> invalid
        if not publicCurrent(m.publicQueueParent) then return
    end if
    if m.publicAudioTask <> invalid
        m.publicAudioTask.UnobserveField("result")
        m.publicAudioTask.cancel = true
    end if
    m.publicAudioGeneration = m.publicAudioGeneration + 1
    extra = {itemId:item.id,action:"play"}
    if item.catalogCursor <> invalid then extra.cursor = item.catalogCursor
    request = {mode:mode,item:item,preferences:m.publicPrefs}
    if mode <> "chapters" then request.input = pInput(m.publicPrefs,item.sourceId,"Plan",extra)
    m.publicAudioContext = {generation:m.publicAudioGeneration,account:m.accountGeneration,revision:m.publicRevision,item:item,mode:mode}
    m.publicAudioTask = CreateObject("roSGNode","PublicTask")
    m.publicAudioTask.request = request
    m.publicAudioTask.ObserveField("result","publicAudioResponse")
    m.publicAudioTask.control = "RUN"
    m.status.text = "Preparing " + item.title
end sub
sub publicPlay(item as Object)
    if not publicCurrent(item) then return
    if m.lease <> invalid
        m.pendingItem = invalid
        m.pendingSelection = invalid
        stopPlayer()
        m.publicDeferred = {item:item,account:m.accountGeneration,generation:m.playbackGeneration}
        return
    end if
    m.pendingItem = invalid
    m.pendingSelection = invalid
    stopPlayer()
    m.publicQueueParent = invalid
    m.publicQueue = []
    m.publicQueueIndex = 0
    m.publicResumeId = invalid
    if item.hasChildren and item.kind = "audiobook"
        m.publicQueueParent = item
        publicAudioRequest("chapters",item)
    else if pHas(item.permittedActions,"play")
        m.publicQueue = [item]
        publicAudioRequest("plan",item)
    end if
end sub
sub publicAudioResponse()
    if m.publicAudioTask = invalid then return
    context = m.publicAudioContext
    result = m.publicAudioTask.result
    m.publicAudioTask.UnobserveField("result")
    m.publicAudioTask = invalid
    if context.generation <> m.publicAudioGeneration or context.account <> m.accountGeneration or context.revision <> m.publicRevision then return
    if not publicCurrent(context.item) then return
    if m.publicQueueParent <> invalid
        if not publicCurrent(m.publicQueueParent) then return
    end if
    if not result.ok
        m.publicActive = invalid
        m.status.text = result.message
        return
    end if
    if context.mode = "chapters"
        if Type(result.data) <> "roAssociativeArray" then return
        if Type(result.data.items) <> "roArray" then return
        if result.data.items.Count() = 0 or result.data.items.Count() > 500
            m.status.text = "This book has no available playable chapters."
            return
        end if
        m.publicQueue = result.data.items
        m.publicQueueIndex = 0
        if m.publicResumeId <> invalid
            for index = 0 to m.publicQueue.Count()-1
                if m.publicQueue[index].id = m.publicResumeId then m.publicQueueIndex = index
            end for
        end if
        m.publicResumeId = invalid
        publicAudioRequest("plan",m.publicQueue[m.publicQueueIndex])
        return
    end if
    plan = result.data
    if not pPlanRecord(plan,context.item,"play") or not publicCurrent(plan.item)
        m.status.text = "The source returned an invalid playback plan."
        return
    end if
    item = plan.item
    if item.hasChildren or not pHas(["movie","episode","musicVideo","audio","audiobook","tvChannel"],item.kind) then return
    mime = LCase(plan.mimeType)
    format = ""
    isAudio = item.kind = "audio" or item.kind = "audiobook"
    if mime = "audio/mpeg" then format = "mp3"
    if mime = "audio/aac" then format = "aac"
    if mime = "audio/mp4" then format = "mp4"
    if mime = "audio/flac" then format = "flac"
    if mime = "video/mp4" then format = "mp4"
    if mime = "application/vnd.apple.mpegurl" or mime = "application/x-mpegurl" then format = "hls"
    if mime = "application/dash+xml" then format = "dash"
    if pFindCustom(m.publicPrefs,item.sourceId) <> invalid and format = "dash"
        m.status.text = "This added source uses a streaming manifest. Open its original page on a supported device."
        return
    end if
    if format = ""
        m.status.text = "This media format is unavailable on Roku. Open its original source page."
        return
    end if
    content = CreateObject("roSGNode","ContentNode")
    content.url = plan.streamUrl
    content.title = item.title
    content.description = item.creator
    content.streamFormat = format
    if item.durationSeconds <> invalid then content.length = item.durationSeconds
    if Type(item.artwork) = "roAssociativeArray"
        if pPublicURL(item.artwork.url)
            content.hdPosterUrl = item.artwork.url
            content.sdPosterUrl = item.artwork.url
        end if
    end if
    m.current = {Id:item.id,Name:item.title,Type:"Movie"}
    m.publicPlaying = true
    m.publicActive = {item:item,generation:m.publicAudioGeneration,account:m.accountGeneration,audio:isAudio}
    if isAudio
        m.current.Type = "Audio"
        m.player = m.audio
    else
        m.player = m.video
    end if
    ' A fresh HTTP agent owns no Authorization header or library session.
    agent = CreateObject("roHttpAgent")
    agent.SetCertificatesFile("common:/certs/ca-bundle.crt")
    m.player.SetHttpAgent(agent)
    m.player.content = content
    if isAudio then publicAudioControls() else showNativeVideo()
    m.player.control = "play"
    if isAudio
        publicPersistQueue()
        m.publicAudioProgress.control = "start"
    end if
end sub
sub publicPersistQueue()
    if m.publicQueue.Count() = 0 then return
    item = m.publicQueue[m.publicQueueIndex]
    if m.publicQueueParent <> invalid then item = m.publicQueueParent
    ' This is catalog metadata, not a resolved stream, headers, or playback lease.
    savedItem = {id:item.id,sourceId:item.sourceId,title:Left(item.title,256),creator:Left(item.creator,256),kind:item.kind,
        hasChildren:item.hasChildren,allowedCountries:item.allowedCountries,permittedActions:item.permittedActions,sourceUrl:item.sourceUrl}
    if item.catalogCursor <> invalid then savedItem.catalogCursor = item.catalogCursor
    value = {schema:1,item:savedItem,selectedId:m.publicQueue[m.publicQueueIndex].id,repeatMode:m.publicRepeat}
    raw = FormatJson(value)
    if Len(raw) > 8192
        m.status.text = "Playback is available; this queue exceeds the TV's saved-metadata limit."
        return
    end if
    section = CreateObject("roRegistrySection","bluefin-public")
    wrote = section.Write("queue.v1",raw)
    flushed = section.Flush()
    if wrote and flushed then m.publicResume = value else m.status.text = "Playback is available; the TV could not save this queue."
end sub
sub publicAudioControls()
    if m.publicActive = invalid then return
    labels = ["Pause / resume","Previous chapter or track","Next chapter or track","Back 10 seconds","Forward 30 seconds","Playing next","Repeat: "+m.publicRepeat,"Source and license","Stop"]
    actions = [{kind:"pause"},{kind:"publicPrevious"},{kind:"publicNext"},{kind:"seek",delta:-10},{kind:"seek",delta:30},{kind:"publicQueue"},{kind:"publicRepeat"},{kind:"publicNotice",item:m.publicActive.item},{kind:"stop"}]
    rows("Now playing: " + m.publicActive.item.title,labels,actions)
    m.status.text = (m.publicQueueIndex+1).ToStr() + " of " + m.publicQueue.Count().ToStr() + " — " + m.publicActive.item.creator
end sub
sub publicQueueMenu()
    labels = []
    actions = []
    for index = 0 to m.publicQueue.Count()-1
        item = m.publicQueue[index]
        if publicCurrent(item)
            label = (index+1).ToStr() + ". " + item.title
            if index = m.publicQueueIndex then label = "Playing — " + label
            labels.Push(label)
            actions.Push({kind:"publicQueueSelect",index:index})
        end if
    end for
    labels.Push("Back to player")
    actions.Push({kind:"controls"})
    labels.Push("Stop")
    actions.Push({kind:"stop"})
    rows("Playing next",labels,actions)
end sub
sub publicQueueSelect(index as Integer)
    if index < 0 or index >= m.publicQueue.Count() then return
    item = m.publicQueue[index]
    if not publicCurrent(item) then return
    if m.publicQueueParent <> invalid
        if not publicCurrent(m.publicQueueParent) then return
    end if
    stopPlayer()
    m.publicQueueIndex = index
    publicAudioRequest("plan",item)
end sub
sub publicQueueStep(delta as Integer, natural as Boolean)
    if m.publicQueue.Count() = 0 then return
    index = m.publicQueueIndex + delta
    if natural and m.publicRepeat = "one" then index = m.publicQueueIndex
    if index < 0
        if m.publicRepeat = "all" then index = m.publicQueue.Count()-1 else index = 0
    end if
    if index >= m.publicQueue.Count()
        if m.publicRepeat = "all"
            index = 0
        else
            if natural then leavePlayer() else m.status.text = "This is the final chapter or track."
            return
        end if
    end if
    publicQueueSelect(index)
end sub
function publicPlayerFinished() as Boolean
    if m.publicActive = invalid then return false
    active = m.publicActive
    if active.generation <> m.publicAudioGeneration or active.account <> m.accountGeneration then return false
    if not active.audio then return false
    if m.player <> m.audio or m.audio.state <> "finished" then return false
    ' Stop clears this ownership token before touching the native player.
    publicQueueStep(1,true)
    return true
end function
function publicAudioAction(action as Object) as Boolean
    if action.kind = "publicPlay"
        m.playbackScreen = screen()
        publicPlay(action.item)
    else if action.kind = "publicQueue"
        publicQueueMenu()
    else if action.kind = "publicNext"
        publicQueueStep(1,false)
    else if action.kind = "publicPrevious"
        publicQueueStep(-1,false)
    else if action.kind = "publicQueueSelect"
        publicQueueSelect(action.index)
    else if action.kind = "publicRepeat"
        if m.publicRepeat = "off"
            m.publicRepeat = "all"
        else if m.publicRepeat = "all"
            m.publicRepeat = "one"
        else
            m.publicRepeat = "off"
        end if
        publicPersistQueue()
        publicAudioControls()
    else if action.kind = "publicResume"
        saved = m.publicResume
        if saved = invalid then return true
        if not publicCurrent(saved.item)
            m.status.text = "Restore this source, title, and content country before resuming."
            return true
        end if
        m.playbackScreen = screen()
        m.publicRepeat = saved.repeatMode
        publicPlay(saved.item)
        if pId(saved.selectedId)
            m.publicResumeId = saved.selectedId
            if m.publicDeferred <> invalid then m.publicDeferred.resumeId = saved.selectedId
        end if
    else
        return false
    end if
    return true
end function

function publicTime(seconds as Dynamic) as String
    value = Int(seconds)
    if value < 0 then value = 0
    minutes = Int(value / 60)
    remainder = value mod 60
    tail = remainder.ToStr()
    if remainder < 10 then tail = "0"+tail
    return minutes.ToStr()+":"+tail
end function
sub publicAudioTick()
    if m.publicActive = invalid then return
    if not m.publicActive.audio or m.player <> m.audio then return
    if Left(m.title.text,13) <> "Now playing: " then return
    m.status.text = publicTime(m.audio.position)+" / "+publicTime(m.audio.duration)+" — "+(m.publicQueueIndex+1).ToStr()+" of "+m.publicQueue.Count().ToStr()+" — "+m.publicActive.item.creator
end sub

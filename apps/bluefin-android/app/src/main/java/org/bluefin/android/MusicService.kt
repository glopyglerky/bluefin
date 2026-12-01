package org.bluefin.android

import android.Manifest
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import androidx.media3.common.*
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.ForwardingTimeline
import androidx.media3.session.LibraryResult
import androidx.media3.session.MediaLibraryService
import androidx.media3.session.MediaSession
import androidx.media3.session.SessionCommand
import androidx.media3.session.SessionCommands
import androidx.media3.session.SessionError
import com.google.common.collect.ImmutableList
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.SettableFuture
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONObject

private data class FreeAudio(val selection: FreeLibraryPlayback, val owner: Account?) {
    fun valid(context: android.content.Context): Boolean {
        val core = BluefinRuntime.core(context)
        val access = FreeLibraryPreferences.read(context)
        return core.account == owner && !core.cleanupPending &&
            access == selection.access && access.permits(selection.item)
    }
}

/** Owns the player, account, reporting and proxy lease independently of any Activity. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class MusicService : MediaLibraryService() {
    private lateinit var player: ExoPlayer
    private lateinit var session: MediaLibrarySession
    private val sessionId = java.util.UUID.randomUUID().toString()
    private val browse = CarMusicLibrary()
    private var carSelection: CarMusicLibrary.Selection? = null
    private var carQueries = 0
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val playbackMutex = Mutex()
    private var work: Job? = null
    private var requestKey: String? = null
    private var destroyed = false
    private var foregroundOwned = false
    private var preparing = false
    private val stopCommand = androidx.media3.session.SessionCommand(STOP, android.os.Bundle.EMPTY)
    private fun preparingNotification(): android.app.Notification {
        val manager = requireNotNull(getSystemService(android.app.NotificationManager::class.java)) { "Notifications are unavailable" }
        manager.createNotificationChannel(android.app.NotificationChannel("preparing", "Music preparation", android.app.NotificationManager.IMPORTANCE_LOW))
        val stopIntent = Intent(this, MusicService::class.java).setAction(STOP)
            .putExtra("request", sessionId)
        val stop = android.app.PendingIntent.getService(this, 0, stopIntent,
            android.app.PendingIntent.FLAG_IMMUTABLE or android.app.PendingIntent.FLAG_UPDATE_CURRENT)
        return androidx.core.app.NotificationCompat.Builder(this, "preparing")
            .setSmallIcon(android.R.drawable.ic_media_play).setContentTitle("Bluefin")
            .setContentText(if (work?.isCancelled == true) "Stopping; completing cleanup" else "Preparing music")
            .setOngoing(true).addAction(android.R.drawable.ic_media_pause, "Stop", stop)
            .setStyle(androidx.media3.session.MediaStyleNotificationHelper.MediaStyle(session)).build()
    }
    override fun onUpdateNotification(session: MediaSession, startInForegroundRequired: Boolean) {
        // No fabricated player timeline while native admission is pending. Keep the
        // real user-started lease until playback or captured-account cleanup finishes.
        if (foregroundOwned && (preparing || work?.isCancelled == true)) return
        super.onUpdateNotification(session, startInForegroundRequired)
    }
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Exporting the browser must not export unauthenticated player commands.
        // Media3 1.6.1 puts our private session ID in its immutable notification intents.
        val sessionAction = intent?.takeIf {
            it.data?.scheme == "androidx.media3.session.MediaSessionImpl" &&
                it.data?.pathSegments?.firstOrNull() == sessionId
        }
        super.onStartCommand(sessionAction, flags, startId)
        if (intent?.action == START) {
            val request = pending
            if (request == null || request.id != intent.getStringExtra("request")) {
                if (pending == null && work?.isActive != true && !foregroundOwned) stopSelf(startId)
                return START_NOT_STICKY
            }
            pending = null
            if (request.owner != BluefinRuntime.core(this).account ||
                request.free?.valid(this) == false || request.free != null && foregroundVideoReaders.isActive) {
                if (work?.isActive != true) stopSelf(startId)
                return START_NOT_STICKY
            }
            val key = request.free?.let { "free/" + it.selection.key } ?: ("${request.owner?.scope}:${request.items.map { it.id }}:${request.offline}:${request.iroh}:0")
            if (requestKey == key && work?.isActive == true) return START_NOT_STICKY
            preparing = true
            foregroundOwned = true
            androidx.core.app.ServiceCompat.startForeground(this, PREPARING_NOTIFICATION, preparingNotification(),
                android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
            val free = request.free
            if (free != null) playFree(free) else play(request.items, request.offline, request.iroh)
        } else if (intent?.action == STOP && intent.getStringExtra("request") == sessionId) {
            requestStop()
            scope.launch { stopAndJoin() }
        }
        return START_NOT_STICKY
    }
    private var queueIndex = 0
    private var queueSize = 0
    private var requestedIndex: Int? = null
    private fun navigate(delta: Int) {
        val next = queueIndex + delta
        if (work?.isActive == true && next in 0 until queueSize) requestedIndex = next
    }
    var status = "Ready"; private set
    internal var publicPlayback: FreeLibraryPlayback? = null; private set
    internal val hasActivePlayback: Boolean get() = !destroyed && work?.isActive == true
    override fun onCreate() {
        super.onCreate()
        instance = this
        player = ExoPlayer.Builder(this).build().apply {
            setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MUSIC).build(), true)
            setHandleAudioBecomingNoisy(true)
            setWakeMode(C.WAKE_MODE_LOCAL)
        }
        val controls = object : ForwardingSimpleBasePlayer(player) {
            override fun handleSetMediaItems(items: List<MediaItem>, startIndex: Int, startPositionMs: Long): ListenableFuture<*> {
                val controller = session.controllerForCurrentRequest
                if (controller != null && isAndroidAuto(controller)) {
                    val owner = BluefinRuntime.core(this@MusicService).account
                    carSelection = items.singleOrNull()?.let { browse.select(owner, it.mediaId) }
                }
                return Futures.immediateVoidFuture()
            }

            override fun handlePrepare(): ListenableFuture<*> {
                if (carSelection != null && session.controllerForCurrentRequest?.let(::isAndroidAuto) == true)
                    return Futures.immediateVoidFuture()
                return super.handlePrepare()
            }

            override fun handleSetPlayWhenReady(playWhenReady: Boolean): ListenableFuture<*> {
                if (playWhenReady && session.controllerForCurrentRequest?.let(::isAndroidAuto) == true) {
                    carSelection?.let { selection ->
                        carSelection = null
                        val core = BluefinRuntime.core(this@MusicService)
                        if (core.account == selection.owner && !core.cleanupPending && !foregroundVideoReaders.isActive)
                            play(selection.tracks, false, core.pinnedPlaybackRoute(selection.owner),
                                startIndex = selection.index, expectedOwner = selection.owner, fromCar = true)
                        return Futures.immediateVoidFuture()
                    }
                }
                return super.handleSetPlayWhenReady(playWhenReady)
            }

            override fun handleStop(): ListenableFuture<*> {
                requestStop()
                return com.google.common.util.concurrent.Futures.immediateVoidFuture()
            }
            override fun getState(): State {
                val state = super.getState()
                val projected = state.buildUpon().setAvailableCommands(state.availableCommands.buildUpon()
                    .addAll(Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
                        Player.COMMAND_SEEK_TO_PREVIOUS, Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM).build())
                // Media3's legacy metadata reads the underlying timeline URI even when an
                // external controller lacks GET_CURRENT_MEDIA_ITEM. Publish display data only.
                val timeline = object : ForwardingTimeline(player.currentTimeline) {
                    override fun getWindow(index: Int, window: Timeline.Window, projectionUs: Long): Timeline.Window {
                        val result = super.getWindow(index, window, projectionUs)
                        val media = result.mediaItem
                        result.mediaItem = track(media.mediaId, media.mediaMetadata.title)
                        result.manifest = null
                        return result
                    }
                }
                return projected.setPlaylist(timeline, player.currentTracks,
                    player.currentMediaItem?.let { track(it.mediaId, it.mediaMetadata.title).mediaMetadata }).build()
            }
            override fun handleSeek(mediaItemIndex: Int, positionMs: Long, seekCommand: Int): com.google.common.util.concurrent.ListenableFuture<*> {
                when (seekCommand) {
                    Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM -> navigate(1)
                    Player.COMMAND_SEEK_TO_PREVIOUS, Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM -> navigate(-1)
                    else -> return super.handleSeek(mediaItemIndex, positionMs, seekCommand)
                }
                return com.google.common.util.concurrent.Futures.immediateVoidFuture()
            }
        }
        session = MediaLibrarySession.Builder(this, controls, carCallback())
            .setId(sessionId)
            .setCustomLayout(listOf(androidx.media3.session.CommandButton.Builder()
                .setDisplayName("Stop").setIconResId(android.R.drawable.ic_media_pause)
                .setSessionCommand(stopCommand).build()))
            .build()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaLibrarySession = session

    private fun installedApp(packageName: String): ApplicationInfo? =
        runCatching { packageManager.getApplicationInfo(packageName, 0) }.getOrNull()

    private fun ApplicationInfo.isSystemApp(): Boolean =
        flags and (ApplicationInfo.FLAG_SYSTEM or ApplicationInfo.FLAG_UPDATED_SYSTEM_APP) != 0

    private fun isAndroidAuto(controller: MediaSession.ControllerInfo): Boolean {
        if (controller.packageName != ANDROID_AUTO) return false
        val companion = installedApp(ANDROID_AUTO)?.takeIf { it.uid == controller.uid } ?: return false
        return companion.isSystemApp() || (Build.VERSION.SDK_INT >= 28 && autoReleaseSigners.any { digest ->
            packageManager.hasSigningCertificate(ANDROID_AUTO, digest, PackageManager.CERT_INPUT_SHA256)
        })
    }

    private fun canControl(controller: MediaSession.ControllerInfo): Boolean =
        controller.uid == android.os.Process.myUid() || isAndroidAuto(controller) ||
            (controller.isTrusted && installedApp(controller.packageName)?.uid == controller.uid &&
                packageManager.checkPermission(Manifest.permission.MEDIA_CONTENT_CONTROL, controller.packageName) ==
                PackageManager.PERMISSION_GRANTED)

    private fun folder(id: String, title: String) = MediaItem.Builder().setMediaId(id)
        .setMediaMetadata(MediaMetadata.Builder().setTitle(title).setIsBrowsable(true).setIsPlayable(false)
            .setMediaType(MediaMetadata.MEDIA_TYPE_FOLDER_MIXED).build()).build()

    private fun track(id: String, title: CharSequence?) = MediaItem.Builder().setMediaId(id)
        .setMediaMetadata(MediaMetadata.Builder().setTitle(title?.take(256)).setIsBrowsable(false).setIsPlayable(true)
            .setMediaType(MediaMetadata.MEDIA_TYPE_MUSIC).build()).build()

    private fun carCallback() = object : MediaLibrarySession.Callback {
        override fun onConnect(session: MediaSession, controller: MediaSession.ControllerInfo): MediaSession.ConnectionResult {
            if (!canControl(controller)) return MediaSession.ConnectionResult.reject()
            val car = isAndroidAuto(controller)
            val playerCommands = Player.Commands.Builder()
            if (controller.uid == android.os.Process.myUid()) {
                playerCommands.addAllCommands().remove(Player.COMMAND_SET_MEDIA_ITEM).remove(Player.COMMAND_CHANGE_MEDIA_ITEMS)
            } else {
                playerCommands.addAll(Player.COMMAND_PLAY_PAUSE, Player.COMMAND_PREPARE, Player.COMMAND_STOP,
                    Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM, Player.COMMAND_SEEK_TO_DEFAULT_POSITION,
                    Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
                    Player.COMMAND_SEEK_TO_PREVIOUS, Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM,
                    Player.COMMAND_GET_METADATA)
                if (car) playerCommands.add(Player.COMMAND_SET_MEDIA_ITEM)
            }
            val sessionCommands = MediaSession.ConnectionResult.DEFAULT_SESSION_COMMANDS.buildUpon().add(stopCommand)
            if (car) sessionCommands.add(SessionCommand.COMMAND_CODE_LIBRARY_GET_LIBRARY_ROOT)
                .add(SessionCommand.COMMAND_CODE_LIBRARY_GET_CHILDREN).add(SessionCommand.COMMAND_CODE_LIBRARY_GET_ITEM)
            return MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                .setAvailableSessionCommands(sessionCommands.build()).setAvailablePlayerCommands(playerCommands.build()).build()
        }

        override fun onCustomCommand(session: MediaSession, controller: MediaSession.ControllerInfo,
            customCommand: SessionCommand, args: android.os.Bundle): ListenableFuture<androidx.media3.session.SessionResult> {
            val code = when {
                !canControl(controller) -> SessionError.ERROR_PERMISSION_DENIED
                customCommand.customAction != STOP -> SessionError.ERROR_NOT_SUPPORTED
                else -> {
                    scope.launch { stopAndJoin() }
                    androidx.media3.session.SessionResult.RESULT_SUCCESS
                }
            }
            return Futures.immediateFuture(androidx.media3.session.SessionResult(code))
        }

        override fun onGetLibraryRoot(session: MediaLibrarySession, browser: MediaSession.ControllerInfo,
            params: LibraryParams?): ListenableFuture<LibraryResult<MediaItem>> =
            Futures.immediateFuture(if (isAndroidAuto(browser)) LibraryResult.ofItem(folder(CAR_ROOT, "Bluefin"), params)
                else LibraryResult.ofError(SessionError.ERROR_PERMISSION_DENIED))

        override fun onGetChildren(session: MediaLibrarySession, browser: MediaSession.ControllerInfo,
            parentId: String, page: Int, pageSize: Int,
            params: LibraryParams?): ListenableFuture<LibraryResult<ImmutableList<MediaItem>>> {
            if (!isAndroidAuto(browser)) return carError(SessionError.ERROR_PERMISSION_DENIED)
            if (page < 0 || pageSize < 1) return carError(SessionError.ERROR_BAD_VALUE)
            val core = BluefinRuntime.core(this@MusicService)
            val owner = core.account ?: return carError(SessionError.ERROR_SESSION_AUTHENTICATION_EXPIRED)
            if (core.cleanupPending) return carError(SessionError.ERROR_SESSION_AUTHENTICATION_EXPIRED)
            if (params?.isOffline == true || params?.isRecent == true)
                return Futures.immediateFuture(LibraryResult.ofItemList(emptyList(), params))
            if (parentId == CAR_ROOT) {
                val children = if (page == 0) listOf(folder(CAR_TRACKS, "Tracks")) else emptyList()
                return Futures.immediateFuture(LibraryResult.ofItemList(children, params))
            }
            val offset = when {
                parentId == CAR_TRACKS -> 0
                parentId.startsWith("$CAR_TRACKS/") -> parentId.substringAfter('/').toIntOrNull()
                else -> null
            } ?: return carError(SessionError.ERROR_BAD_VALUE)
            val size = minOf(pageSize, CarMusicLibrary.pageSize)
            val start = offset.toLong() + page.toLong() * size
            if (offset < 0 || start > Int.MAX_VALUE - size) return carError(SessionError.ERROR_BAD_VALUE)
            if (carQueries >= 2) return carError(SessionError.ERROR_UNKNOWN)
            val result = SettableFuture.create<LibraryResult<ImmutableList<MediaItem>>>()
            carQueries++
            val job = scope.launch {
                try {
                    val reply = core.callOwned(owner, "musicItems", JSONObject().put("kind", "songs")
                        .put("startIndex", start.toInt()).put("limit", size))
                    if (owner != core.account || core.cleanupPending) {
                        result.set(LibraryResult.ofError(SessionError.ERROR_SESSION_AUTHENTICATION_EXPIRED))
                        return@launch
                    }
                    val rows = reply.items().take(size)
                    val media = browse.expose(owner, rows).map { (id, item) -> track(id, item.name) }.toMutableList()
                    val next = start + rows.size
                    if (pageSize > size && rows.isNotEmpty() && next < reply.optInt("TotalRecordCount"))
                        media.add(folder("$CAR_TRACKS/$next", "More tracks"))
                    result.set(LibraryResult.ofItemList(media, params))
                } catch (error: CancellationException) {
                    result.cancel(false)
                    throw error
                } catch (_: Exception) {
                    result.set(LibraryResult.ofError(SessionError.ERROR_UNKNOWN))
                } finally {
                    carQueries--
                }
            }
            result.addListener({ if (result.isCancelled) job.cancel() }, com.google.common.util.concurrent.MoreExecutors.directExecutor())
            return result
        }

        override fun onGetItem(session: MediaLibrarySession, browser: MediaSession.ControllerInfo,
            mediaId: String): ListenableFuture<LibraryResult<MediaItem>> {
            if (!isAndroidAuto(browser)) return carError(SessionError.ERROR_PERMISSION_DENIED)
            val core = BluefinRuntime.core(this@MusicService)
            val selection = browse.select(core.account, mediaId)?.takeUnless { core.cleanupPending }
                ?: return carError(SessionError.ERROR_BAD_VALUE)
            return Futures.immediateFuture(LibraryResult.ofItem(track(mediaId, selection.tracks[selection.index].name), null))
        }

        override fun onSetMediaItems(session: MediaSession, controller: MediaSession.ControllerInfo,
            mediaItems: List<MediaItem>, startIndex: Int, startPositionMs: Long): ListenableFuture<MediaSession.MediaItemsWithStartPosition> {
            val item = mediaItems.singleOrNull()
            if (!isAndroidAuto(controller) || item == null || item.localConfiguration != null ||
                item.requestMetadata.mediaUri != null || item.requestMetadata.searchQuery != null)
                return Futures.immediateFailedFuture(UnsupportedOperationException("Select a Bluefin library track"))
            val core = BluefinRuntime.core(this@MusicService)
            val selection = browse.select(core.account, item.mediaId)?.takeUnless { core.cleanupPending }
                ?: return Futures.immediateFailedFuture(IllegalArgumentException("Track selection expired"))
            val admitted = track(item.mediaId, selection.tracks[selection.index].name)
            return Futures.immediateFuture(MediaSession.MediaItemsWithStartPosition(listOf(admitted), C.INDEX_UNSET, C.TIME_UNSET))
        }

        override fun onAddMediaItems(session: MediaSession, controller: MediaSession.ControllerInfo,
            mediaItems: List<MediaItem>): ListenableFuture<List<MediaItem>> =
            Futures.immediateFailedFuture(UnsupportedOperationException("Use the admitted queue"))
    }

    private fun <T : Any> carError(code: Int): ListenableFuture<LibraryResult<T>> =
        Futures.immediateFuture<LibraryResult<T>>(LibraryResult.ofError<T>(code))

    private fun play(items: List<LibraryItem>, offline: Boolean, iroh: JSONObject?, startIndex: Int = 0,
        expectedOwner: Account? = BluefinRuntime.core(this).account, fromCar: Boolean = false) {
        val core = BluefinRuntime.core(this)
        val owner = core.account
        if (owner != expectedOwner || fromCar && (core.cleanupPending || foregroundVideoReaders.isActive)) return
        carSelection = null
        publicPlayback = null
        val key = "${owner?.scope}:${items.map { it.id }}:$offline:$iroh:$startIndex"
        if (requestKey == key && work?.isActive == true) return
        requestKey = key
        work?.cancel()
        work = scope.launch { playbackMutex.withLock {
            val queue = items.take(200).toList()
            if (owner != core.account || fromCar && (core.cleanupPending || foregroundVideoReaders.isActive)) return@withLock
            queueIndex = startIndex; queueSize = queue.size; requestedIndex = null
            while (queueIndex in queue.indices) {
                val item = queue[queueIndex]
                ensureActive()
                check(item.audio) { "Music queue accepts audio only" }
                var plan: JSONObject? = null
                var started = false
                var position = 0L
                fun fields() = JSONObject().put("itemId", item.id)
                    .put("mediaSourceId", plan?.optString("mediaSourceId"))
                    .put("playSessionId", plan?.optString("playSessionId"))
                    .put("playMethod", plan?.optString("playMethod"))
                    .put("positionTicks", position * 10000 + (plan?.optLong("startOffsetTicks") ?: 0))
                try {
                    preparing = foregroundOwned
                    status = "Preparing ${item.name}"
                    val uri = if (owner == null) {
                        check(item.id == "demo-audio" && !offline)
                        Uri.parse("asset:///bluefin-tone.wav")
                    } else if (offline) {
                        val records = core.callOwned(owner, "downloads").getJSONArray("Items")
                        val record = (0 until records.length()).map { records.getJSONObject(it) }
                            .single { it.optString("itemId") == item.id && it.optString("state") == "completed" }
                        // Only core verification supplies localUrl after bounded size/hash and no-follow checks.
                        val local = Uri.parse(record.getString("localUrl"))
                        check(local.scheme == "file" && local.authority.isNullOrEmpty())
                        local
                    } else {
                        withContext(NonCancellable) {
                            plan = core.callOwned(owner, "playback", JSONObject().put("itemId", item.id)
                                .put("startTicks", item.ticks).put("mediaType", "Audio")
                                .put("androidCapabilities", decoderObservations()).apply { if (iroh != null) put("iroh", iroh) })
                        }
                        val p = requireNotNull(plan)
                        val local = Uri.parse(p.getString("url"))
                        check(local.scheme == "http" && local.host == "127.0.0.1" && local.userInfo == null && local.fragment == null)
                        check(p.optJSONObject("headers")?.length() in listOf(null, 0))
                        local
                    }
                    ensureActive()
                    check(core.account == owner && (!fromCar || !core.cleanupPending && !foregroundVideoReaders.isActive))
                    player.setMediaItem(MediaItem.Builder().setUri(uri).setMediaId(java.util.UUID.randomUUID().toString())
                        .setMediaMetadata(MediaMetadata.Builder().setTitle(item.name).build()).build())
                    player.seekTo((item.ticks - (plan?.optLong("startOffsetTicks") ?: 0)).coerceAtLeast(0) / 10000); player.prepare(); player.play()
                    preparing = false
                    onUpdateNotification(session, true)
                    getSystemService(android.app.NotificationManager::class.java)?.cancel(PREPARING_NOTIFICATION)
                    if (plan != null) { core.callOwned(owner, "started", fields()); started = true }
                    status = if (offline) "Verified downloaded source · output depends on device" else "${plan?.optString("playMethod") ?: "Original synthetic audio"} · output depends on device"
                    var seconds = 0
                    while (player.playbackState != Player.STATE_ENDED && requestedIndex == null) {
                        delay(250)
                        position = player.currentPosition.coerceAtLeast(0)
                        if (player.playbackState == Player.STATE_IDLE) return@withLock
                        player.playerError?.let { throw IllegalStateException(it.errorCodeName) }
                        if (++seconds % 40 == 0 && plan != null) core.callOwned(owner, "progress", fields().put("isPaused", !player.isPlaying))
                    }
                } catch (e: CancellationException) { throw e }
                catch (_: Exception) { status = "Playback unavailable. Check account, download or pinned route."; break }
                finally {
                    // Stop readers before releasing the proxy or allowing removal/sign-out.
                    val report = fields()
                    if (!destroyed) { player.stop(); player.clearMediaItems() }
                    withContext(NonCancellable) {
                        if (plan != null) {
                            if (started) runCatching { core.callOwned(owner, "stopped", report) }
                            val release = runCatching { core.callOwned(owner, "releasePlayback", report) }
                            val stop = runCatching { core.callOwned(owner, "stopPlaybackProxy", JSONObject().put("proxyId", plan!!.getString("proxyId"))) }
                            if (release.isFailure || stop.isFailure) status = "Local playback stopped; server cleanup unconfirmed."
                        }
                    }
                }
                queueIndex = requestedIndex ?: (queueIndex + 1)
                requestedIndex = null
            }
        } }
        val admitted = work
        admitted?.invokeOnCompletion {
            scope.launch {
                if (work === admitted && foregroundOwned) {
                    foregroundOwned = false; preparing = false
                    if (!destroyed) super@MusicService.onUpdateNotification(session, false)
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    getSystemService(android.app.NotificationManager::class.java)?.cancel(PREPARING_NOTIFICATION)
                    stopSelf()
                }
            }
        }
    }
    /** Public audio resolves each source/item through Rust and never reports to a private account. */
    private fun playFree(request: FreeAudio) {
        val selection = request.selection
        val item = selection.item
        if (!request.valid(this) || !selection.audio || foregroundVideoReaders.isActive) return
        val key = "free/" + selection.key
        if (requestKey == key && work?.isActive == true) return
        requestKey = key
        publicPlayback = selection
        carSelection = null
        work?.cancel()
        work = scope.launch {
            playbackMutex.withLock {
                val core = BluefinRuntime.core(this@MusicService)
                fun current() = !destroyed && request.valid(this@MusicService) && publicPlayback == selection
                val preferences = FreeLibraryPreferences.stores(this@MusicService)
                val listener = android.content.SharedPreferences.OnSharedPreferenceChangeListener { _, _ ->
                    if (!current() && !destroyed) { player.stop(); player.clearMediaItems() }
                }
                preferences.forEach { it.registerOnSharedPreferenceChangeListener(listener) }
                try {
                    check(current()) { "This source is no longer enabled for the current account and country." }
                    status = "Loading audiobook chapters"
                    val tracks = core.freeLibraryAudioQueue(selection, ::current)
                    queueIndex = 0; queueSize = tracks.size; requestedIndex = null
                    while (queueIndex in tracks.indices) {
                        ensureActive()
                        check(current()) { "This source was disabled, removed, or its account changed." }
                        val chapter = tracks[queueIndex]
                        status = "Loading " + chapter.title
                        val plan = core.freeLibraryPlan(chapter, selection.access, current = ::current)
                        ensureActive()
                        check(current()) { "This source is no longer enabled." }
                        player.setMediaItem(MediaItem.Builder().setMediaId(selection.occurrence + "/" + chapter.id)
                            .setUri(plan.streamUrl).apply { if (plan.mimeType != null) setMimeType(plan.mimeType) }
                            .setMediaMetadata(MediaMetadata.Builder().setTitle(plan.item.title)
                                .setArtist(plan.item.creator).setAlbumTitle(item.title).build()).build())
                        player.prepare(); player.play()
                        preparing = false
                        onUpdateNotification(session, true)
                        getSystemService(android.app.NotificationManager::class.java)?.cancel(PREPARING_NOTIFICATION)
                        while (player.playbackState != Player.STATE_ENDED && requestedIndex == null) {
                            delay(250); ensureActive()
                            check(current()) { "This source was disabled, removed, or its account changed." }
                            player.playerError?.let { throw IllegalStateException("Playback failed: " + it.errorCodeName) }
                            if (player.playbackState == Player.STATE_IDLE) return@withLock
                            status = when {
                                player.isPlaying -> chapter.title + " · " + (queueIndex + 1) + " of " + queueSize
                                player.playbackState == Player.STATE_BUFFERING -> "Buffering " + chapter.title
                                else -> "Paused · " + chapter.title
                            }
                        }
                        player.stop(); player.clearMediaItems()
                        queueIndex = requestedIndex ?: (queueIndex + 1)
                        requestedIndex = null
                    }
                    status = "Finished"
                } catch (failure: CancellationException) { throw failure }
                catch (failure: Exception) { status = failure.message ?: "This audio could not play." }
                finally {
                    preferences.forEach { it.unregisterOnSharedPreferenceChangeListener(listener) }
                    lastPublicStatus = selection.key to status
                    if (!destroyed) { player.stop(); player.clearMediaItems() }
                }
            }
        }
        val admitted = work
        admitted?.invokeOnCompletion {
            scope.launch {
                if (work === admitted && foregroundOwned) {
                    foregroundOwned = false; preparing = false
                    if (!destroyed) super@MusicService.onUpdateNotification(session, false)
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    getSystemService(android.app.NotificationManager::class.java)?.cancel(PREPARING_NOTIFICATION)
                    stopSelf()
                }
            }
        }
    }

    override fun onDestroy() {
        destroyed = true
        work?.cancel()
        player.stop()
        session.release(); player.release()
        // Cleanup coroutine retains the captured account. Do not cancel it during its finalizer.
        work?.invokeOnCompletion { scope.cancel() } ?: scope.cancel()
        if (instance === this) instance = null
        super.onDestroy()
    }
    companion object {
        private const val START = "org.bluefin.android.START_MUSIC"
        private const val STOP = "org.bluefin.android.STOP_MUSIC"
        private const val PREPARING_NOTIFICATION = 2001
        private const val ANDROID_AUTO = "com.google.android.projection.gearhead"
        // Production and rotated Android Auto signer digests from Google's UAMP package allowlist.
        private val autoReleaseSigners = listOf(
            "fdb00c43dbde8b51cb312aa81d3b5fa17713adb94b28f598d77f8eb89daceedf",
            "1ca8dcc0bed3cbd872d2cb791200c0292ca9975768a82d676b8b424fb65b5295"
        ).map { digest -> digest.chunked(2).map { it.toInt(16).toByte() }.toByteArray() }
        private const val CAR_ROOT = "bluefin-music"
        private const val CAR_TRACKS = "bluefin-tracks"
        private data class Pending(val id: String, val owner: Account?, val items: List<LibraryItem>,
            val offline: Boolean, val iroh: JSONObject?, val free: FreeAudio? = null)
        private var pending: Pending? = null
        private var instance: MusicService? = null
        private var lastPublicStatus: Pair<String, String>? = null
        /** Called by the visible production music screen; no account or queue in Intents. */
        fun start(context: android.content.Context, items: List<LibraryItem>, offline: Boolean, iroh: JSONObject?) {
            check(android.os.Looper.myLooper() == android.os.Looper.getMainLooper())
            require(items.isNotEmpty() && items.size <= 200 && items.all { it.audio })
            val request = Pending(java.util.UUID.randomUUID().toString(), BluefinRuntime.core(context).account,
                items.toList(), offline, iroh?.let { JSONObject(it.toString()) })
            pending = request
            try {
                androidx.core.content.ContextCompat.startForegroundService(context,
                    Intent(context, MusicService::class.java).setAction(START).putExtra("request", request.id))
            } catch (e: Exception) { if (pending === request) pending = null; throw e }
        }
        /** A typed selection from the current source browser supplies identity, never a stream URL. */
        internal fun startFree(context: android.content.Context, selection: FreeLibraryPlayback) {
            check(android.os.Looper.myLooper() == android.os.Looper.getMainLooper())
            val core = BluefinRuntime.core(context)
            val audio = FreeAudio(selection, core.account)
            require(selection.audio && audio.valid(context) && !foregroundVideoReaders.isActive)
            lastPublicStatus = selection.key to "Preparing audio…"
            val request = Pending(java.util.UUID.randomUUID().toString(), core.account, emptyList(), false, null, audio)
            pending = request
            try {
                androidx.core.content.ContextCompat.startForegroundService(context,
                    Intent(context, MusicService::class.java).setAction(START).putExtra("request", request.id))
            } catch (failure: Exception) { if (pending === request) pending = null; throw failure }
        }
        internal fun freeStatus(key: String): String? = instance?.takeIf { it.publicPlayback?.key == key }?.status
            ?: lastPublicStatus?.takeIf { it.first == key }?.second

        fun current(): MusicService? = instance
        /** Stop audible work immediately; retained native preparation still owns its cleanup. */
        fun requestStop() {
            pending = null
            val service = instance ?: return
            service.carSelection = null
            service.work?.cancel()
            if (!service.destroyed) { service.player.stop(); service.player.clearMediaItems() }
            service.status = if (service.publicPlayback == null) "Stopping; waiting for server cleanup." else "Stopped"
        }
        suspend fun stopAndJoin() = withContext(Dispatchers.Main.immediate) {
            // ExoPlayer and service state belong to Main even when sign-out is
            // requested by a background caller. Joining suspends this dispatcher.
            val service = instance ?: return@withContext
            val captured = service.work
            requestStop()
            captured?.join()
            service.playbackMutex.withLock {
                if (service.work === captured) {
                    if (!service.destroyed) { service.player.stop(); service.player.clearMediaItems() }
                    service.stopSelf()
                }
            }
        }
    }
}

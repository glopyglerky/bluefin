package org.bluefin.android

import kotlinx.coroutines.launch

import android.content.Context
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.security.MessageDigest

object NativeCore {
    val available = runCatching { System.loadLibrary("bluefin_android") }.isSuccess
    @JvmStatic external fun invoke(request: String): String
    @JvmStatic external fun decodeMeshImage(bytes: ByteArray): String
}

internal fun decodeNativeReply(op: String, response: JSONObject): JSONObject {
    if (!response.optBoolean("ok")) {
        val message = response.optString("error", "Native request failed")
        if (op == "releasePlayback" && response.has("cleanupResources")) {
            throw NativeCleanupFailure(message, readResources(response.getJSONObject("cleanupResources")))
        }
        error(message)
    }
    if (op == "quickConnectEnabled") return JSONObject().put("enabled", response.optBoolean("value"))
    return response.optJSONObject("value") ?: JSONObject().put("Items", response.optJSONArray("value") ?: JSONArray())
}

data class Account(val server: String, val userId: String, val token: String, val deviceId: String,
    val meshSessionId: String? = null) {
    val scope: String get() = MessageDigest.getInstance("SHA-256")
        .digest(("$server\n$userId" + (meshSessionId?.let { "\nmesh:$it\ndevice:$deviceId" } ?: "")).toByteArray()).joinToString("") { "%02x".format(it) }
    fun json() = JSONObject().put("server", server).put("userId", userId).put("token", token).put("deviceId", deviceId)
        .apply { meshSessionId?.let { put("meshSessionId", it) } }
}

object BluefinRuntime {
    @Volatile private var client: CoreClient? = null
    fun core(context: Context): CoreClient = client ?: synchronized(this) {
        client ?: CoreClient(context.applicationContext).also { client = it }
    }
}

data class SignOutReport(val localCleanupComplete: Boolean, val serverRevoked: Boolean, val playbackReleaseComplete: Boolean,
    val protectedStateComplete: Boolean = true) {
    val complete get() = localCleanupComplete && serverRevoked && playbackReleaseComplete && protectedStateComplete
}

/** Implemented only by the isolated JVM test fixture; application source supplies no implementation. */
internal interface LegacyProtocolFixtureExchange : Function3<String, JSONObject, Account?, JSONObject>

private data class MeshAdmission(val account: Account, val stamp: String)
private data class MeshRequestSnapshot(val account: Account, val encoded: String)

class CoreClient private constructor(private val context: Context?, store: CleanupStore,
    private val exchange: ((String, JSONObject, Account?) -> JSONObject)?, private val stopReaders: suspend () -> Unit,
    meshStore: MeshStore?) {
    constructor(context: Context) : this(context, AccountVault(context), null, {
        withContext(Dispatchers.Main.immediate) { foregroundVideoReaders.stopAndJoin() }
        MusicService.stopAndJoin()
    }, MeshVault(context))
    internal constructor(store: CleanupStore, meshStore: MeshStore? = null, stopReaders: suspend () -> Unit = {},
        exchange: (String, JSONObject, Account?) -> JSONObject) : this(null, store, exchange, stopReaders, meshStore)
    private fun legacyProtocolAllowed(server: String?): Boolean = exchange is LegacyProtocolFixtureExchange ||
        server?.let(CoreRequestEnvironment::permitsLegacyProtocolFixture) == true
    private val nativeConnectRequired = "Connect this library with its Bluefin QR code or connection code."
    private val mutex = Mutex()
    private val signOutMutex = Mutex()
    // A cancelled JNI caller retains this admission until its bounded native call physically returns.
    private val meshRecoveryMutex = Mutex()
    internal val deviceLinks: DeviceLinkCoordinator by lazy {
        val app = checkNotNull(context) { "Protected device link storage is unavailable." }
        DeviceLinkCoordinator(DeviceLinkLedger(MeshVault.deviceLinks(app)), NativeDeviceLinkPort(::deviceLinkRequest),
            music = DevicePeerMusicResources(NativeDevicePeerMusicPort(::devicePeerMusicRequest), System::currentTimeMillis),
            protocols = DeviceMeshProtocols(DeviceMeshPort(::deviceMeshProtocolRequest)))
    }
    // This device identity is independent of library accounts. Never use request(),
    // Account.json(), cacheRoot(), environment decoration or the account mutex here.
    internal fun deviceLinkRequest(operation: String, fields: JSONObject): JSONObject {
        val input = deviceLinkRequestFields(operation, fields)
            .put("operation", operation).put("clientPlatform", "android")
        if (deviceLinkUsesRelays(operation)) input.put("relayAllowlist", meshRelays())
        val encoded = input.toString()
        check(encoded.toByteArray(Charsets.UTF_8).size <= 65536)
        exchange?.let { return it(operation, input, null) }
        check(NativeCore.available) { "The native device connection core is unavailable." }
        return decodeNativeReply(operation, JSONObject(NativeCore.invoke(encoded)))
    }
    internal fun devicePeerMusicRequest(operation: String, fields: JSONObject): JSONObject {
        val input = devicePeerMusicRequestFields(operation, fields)
        if (operation.startsWith("ownedLibrary") || operation == "peerMediaShare") {
            val files = OwnedAudioFiles(checkNotNull(context))
            input.put("libraryRoot", files.libraryRoot.absolutePath)
            if (operation == "ownedLibraryImport") files.requireStaged(input.getString("sourcePath"))
        }
        if (operation == "peerMediaShare" || operation == "peerMediaOpen") input.put("relayAllowlist", meshRelays())
        input.put("operation", operation).put("clientPlatform", "android")
        val encoded = input.toString()
        check(encoded.toByteArray(Charsets.UTF_8).size <= 65536)
        exchange?.let { return it(operation, input, null) }
        check(NativeCore.available) { "The native song sharing core is unavailable." }
        return decodeNativeReply(operation, JSONObject(NativeCore.invoke(encoded)))
    }
    internal fun deviceMeshProtocolRequest(operation: String, fields: JSONObject): JSONObject {
        val input = deviceMeshProtocolRequestFields(operation, fields, meshRelays())
            .put("operation", operation).put("clientPlatform", "android")
        val encoded = input.toString()
        check(encoded.toByteArray(Charsets.UTF_8).size <= 65536)
        exchange?.let { return it(operation, input, null) }
        check(NativeCore.available) { "The native device mesh core is unavailable." }
        return decodeNativeReply(operation, JSONObject(NativeCore.invoke(encoded)))
    }
    @Volatile private var signOutInProgress = false

    private val localMusicMutex = Mutex()
    private var localMusicGeneration = 0L
    private var localMusicLease: LocalMusicLease? = null
    internal suspend fun acquireLocalMusic(owner: Account): LocalMusicLease = localMusicMutex.withLock {
        check(account == owner) { "The music account changed." }
        val previous = localMusicLease
        localMusicLease = null
        withContext(Dispatchers.IO) {
            previous?.let { localMusicRequest("musicLibraryClear", JSONObject().put("context", it.context)) }
        }
        check(account == owner) { "The music account changed." }
        LocalMusicLease(owner, ++localMusicGeneration, localMusicContext(owner)).also { localMusicLease = it }
    }
    internal suspend fun localMusicCall(owner: LocalMusicLease, operation: String, fields: JSONObject,
        current: () -> Boolean = { true }): JSONObject = localMusicMutex.withLock {
        if (localMusicLease != owner || account != owner.account || !current()) throw CancellationException("The music account or view changed.")
        require(fields.optString("context") == owner.context) { "The music context changed." }
        val reply = withContext(Dispatchers.IO) {
            if (account != owner.account || !current()) throw CancellationException("The music account or view changed.")
            localMusicRequest(operation, fields)
        }
        if (localMusicLease != owner || account != owner.account || !current()) throw CancellationException("The music account or view changed.")
        reply
    }
    internal suspend fun releaseLocalMusic(owner: LocalMusicLease) = localMusicMutex.withLock {
        // A retired screen must never clear the replacement screen's cache, even for the same account.
        if (localMusicLease != owner) return@withLock
        localMusicLease = null
        withContext(Dispatchers.IO) { localMusicRequest("musicLibraryClear", JSONObject().put("context", owner.context)) }
    }
    private fun localMusicRequest(operation: String, fields: JSONObject): JSONObject {
        // This path never calls request(), Account.json(), cacheRoot() or environment decoration.
        val input = localMusicEnvelope(operation, fields)
        exchange?.let { return it(operation, input, null) }
        check(NativeCore.available) { "Local music search is unavailable in this build." }
        return decodeNativeReply(operation, JSONObject(NativeCore.invoke(input.toString())))
    }

    private val cleanup = CleanupCoordinator(store, ::request)
    @Volatile private var meshAdmission: MeshAdmission? = null
    @Volatile private var meshAdmissionFailed = false
    private val installationIdentity by lazy {
        val app = checkNotNull(context) { "Protected Bluefin identity storage is unavailable." }
        MeshInstallationIdentity(MeshVault.installation(app)) { meshRequest("meshIdentityCreate", JSONObject()) }
    }
    private val mesh = meshStore?.let { MeshCoordinator(it, ::meshRequest, ::activateMesh, { cleanup.account },
        installationSeed = { installationIdentity.seed() }) }
    init {
        // Pending sign-out remains unpublished and uses its receipt path; never
        // admit an indebted account merely to make startup cleanup possible.
        val owner = cleanup.account?.takeIf { it.meshSessionId != null }
        if (owner != null && !cleanup.cleanupPending && mesh?.authenticationReady(owner) == true) {
            try {
                mesh.restoreForOwner(owner)
                meshAdmission = admitMesh(owner)
            } catch (_: Exception) { meshAdmissionFailed = true }
        }
    }

    private fun admitMesh(owner: Account): MeshAdmission {
        check(!signOutInProgress && !cleanup.cleanupPending && !legacyAccountRetained) { cleanupMessage }
        check(owner.meshSessionId != null)
        check(cleanup.account == null || cleanup.account == owner) { "Finish sign out before connecting another account." }
        val input = decoratedMeshRequest(owner)
        return MeshAdmission(owner, localMeshOwner("meshSessionAdmit", owner, input))
    }

    private fun activateMesh(owner: Account) {
        try {
            val candidate = admitMesh(owner)
            val prepared = prepareMeshRequest("libraries", owner, candidate)
            cleanup.adoptMesh(owner) { sendRequest("libraries", JSONObject(), owner, prepared) }
            // Verification and durable adoption complete before publication.
            meshAdmission = candidate
            meshAdmissionFailed = false
        } catch (failure: Exception) {
            meshAdmission = null
            meshAdmissionFailed = true
            throw failure
        }
    }
    private fun protectedAccountReady(owner: Account?): Boolean = when {
        owner == null -> true
        owner.meshSessionId != null -> meshAdmission?.account == owner && mesh?.authenticationReady(owner) == true
        else -> legacyProtocolAllowed(owner.server) && mesh?.authenticationReady(owner) != false
    }
    // Preserve old credentials and cleanup debt. They are not active authentication
    // and cannot be replaced until a same-owner PQ migration settles that debt.
    val legacyAccountRetained: Boolean get() = cleanup.protectedOwner?.let {
        it.meshSessionId == null && !legacyProtocolAllowed(it.server)
    } == true
    val account: Account? get() = if (signOutInProgress) null else cleanup.account.takeIf(::protectedAccountReady)
    private val recoveryAccount = MutableStateFlow(account?.takeIf { it.meshSessionId != null })
    internal val meshRecoveryOwner: StateFlow<Account?> = recoveryAccount.asStateFlow()
    private fun publishRecoveryOwner() {
        recoveryAccount.value = account?.takeIf { it.meshSessionId != null }
    }
    private var pinnedPlayback: Pair<Account, JSONObject>? = null

    // These selection and read methods are used on the UI and media-session dispatcher.
    internal fun pinPlaybackRoute(owner: Account, peer: String, address: String) {
        check(legacyProtocolAllowed(owner.server)) { nativeConnectRequired }
        check(owner.meshSessionId == null) { "This account already uses its protected mesh connection." }
        if (account == owner) pinnedPlayback = owner to JSONObject().put("peerId", peer).put("peerAddress", address)
    }

    internal fun clearPinnedPlaybackRoute() { pinnedPlayback = null }

    internal fun pinnedPlaybackRoute(owner: Account?): JSONObject? = pinnedPlayback
        ?.takeIf { account == owner && it.first == owner && owner?.meshSessionId == null }?.second?.let { JSONObject(it.toString()) }
    private val meshAuthorityUnavailable: Boolean get() = cleanup.protectedOwner?.meshSessionId != null && !protectedAccountReady(cleanup.protectedOwner)
    val meshAdmissionNeedsRetry: Boolean get() = !signOutInProgress && !cleanup.cleanupPending && !legacyAccountRetained &&
        (meshAdmissionFailed || meshAuthorityUnavailable || mesh?.let { it.hasPending && it.hasStoredSession } == true)
    val cleanupPending: Boolean get() = signOutInProgress || cleanup.cleanupPending || mesh?.storageFailed == true || mesh?.orphaned == true || meshAuthorityUnavailable
    val cleanupMessage: String get() = if (signOutInProgress) "Finishing sign out. Wait for active readers and protected cleanup."
        else if (legacyAccountRetained) "Your previous library connection needs a secure migration before it can reconnect. Its saved sign-out state has been kept."
        else if (meshAdmissionFailed) "The saved secure connection could not be restored. Retry its existing connection or finish sign out."
        else if (mesh?.storageFailed == true) "Protected connection storage is unavailable. Retry recovery; keep this installation signed out."
        else if (meshAuthorityUnavailable) "The saved account has no matching protected device credential. Retry recovery or finish sign out; keep its recovery state."
        else if (mesh?.orphaned == true) "A saved device connection still needs cleanup. Finish sign out before connecting another account."
        else cleanup.cleanupMessage
    // Android's /data/user/0 alias is a platform symlink; resolve the app-owned base
    // before the core performs its strict no-follow traversal of offline entries.
    private fun cacheRoot() = java.io.File(context!!.noBackupFilesDir.canonicalFile, "offline").apply { mkdirs() }.absolutePath
    suspend fun call(operation: String, fields: JSONObject = JSONObject()): JSONObject = mutex.withLock {
        val requestFields = JSONObject(fields.toString())
        validateAccountCall(operation, requestFields)
        check(protectedAccountReady(cleanup.account)) { cleanupMessage }
        dispatchAccountCall(cleanup.account, operation, requestFields)
    }
    suspend fun callOwned(owner: Account?, operation: String, fields: JSONObject = JSONObject()): JSONObject = mutex.withLock {
        val requestFields = JSONObject(fields.toString())
        validateAccountCall(operation, requestFields)
        check(account == owner) { "Account changed. Retry from the current library." }
        dispatchAccountCall(owner, operation, requestFields)
    }
    // Core.mutex remains held across local preparation and the later dispatch.
    // The snapshot is immutable and cannot recapture a native generation in IO.
    private suspend fun dispatchAccountCall(owner: Account?, operation: String, fields: JSONObject): JSONObject {
        try {
            val prepared = withContext(Dispatchers.IO) { prepareMeshRequest(operation, owner) }
            return withContext(Dispatchers.IO) {
                cleanup.call(operation, fields, owner) { op, callFields, captured ->
                    sendRequest(op, callFields, captured, prepared)
                }
            }
        } finally { publishRecoveryOwner() }
    }
    internal suspend fun catalogLibraryPage(owner: Account, identity: CatalogIdentity, start: Int): CatalogLibraryPage =
        CatalogLibraryPage.parse(callOwned(owner, "items", JSONObject()
            .put("catalogIdentity", identity.json()).put("startIndex", start).put("limit", catalogLibraryPageSize)), start)
    private suspend fun publicCatalogCall(operation: String, fields: JSONObject): JSONObject = withContext(Dispatchers.IO) {
        exchange?.invoke(operation, fields, null) ?: run {
            check(NativeCore.available) { "Public catalog is unavailable." }
            fields.put("operation", operation).put("clientPlatform", "android")
            decodeNativeReply(operation, JSONObject(NativeCore.invoke(fields.toString())))
        }
    }
    internal suspend fun freeLibraryCall(operation: String, fields: JSONObject): JSONObject = kotlinx.coroutines.coroutineScope {
        val input = freeLibraryRequestFields(operation, fields)
        val owner = account
        suspend fun read(input: JSONObject): JSONObject {
            currentCoroutineContext().ensureActive()
            if (account != owner) throw CancellationException("The public source account context changed.")
            val response = publicCatalogCall(operation, input)
            currentCoroutineContext().ensureActive()
            if (account != owner) throw CancellationException("The public source account context changed.")
            return response
        }
        val network = operation in setOf("freeLibraryBrowse", "freeLibraryPlan", "externalSourceBrowse", "externalSourcePlan",
            "freeLibraryResource", "externalSourceResource", "publicLiveGuide", "publicLiveDirectoryBrowse", "publicLiveDirectoryPlan")
        if (!network) return@coroutineScope read(input)
        val requestId = java.util.UUID.randomUUID().toString()
        val completed = java.util.concurrent.atomic.AtomicBoolean(false)
        // A blocked JNI caller cannot run its own finally until the HTTP call returns.
        // This sibling sends cancellation independently while the original call is still blocked.
        val relay = launch(start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED) {
            try { kotlinx.coroutines.awaitCancellation() }
            finally {
                if (!completed.get()) withContext(kotlinx.coroutines.NonCancellable + Dispatchers.IO) {
                    runCatching { publicCatalogCall("freeLibraryCancel", JSONObject().put("requestId", requestId)) }
                }
            }
        }
        try { read(input.put("requestId", requestId)) }
        finally { completed.set(true); relay.cancel() }
    }
    internal suspend fun publicYouTubeCall(operation: String, fields: JSONObject,
        current: () -> Boolean = { true }): JSONObject {
        val input = publicYouTubeRequestFields(operation, fields)
        val owner = account
        suspend fun checkCurrent() {
            currentCoroutineContext().ensureActive()
            if (account != owner || cleanupPending || !current()) throw CancellationException("The YouTube selection changed.")
        }
        checkCurrent()
        val reply = publicCatalogCall(operation, input)
        checkCurrent()
        return reply
    }
    internal suspend fun youtubePublicSelection(input: String, current: () -> Boolean = { true }): YouTubePublicSelection =
        YouTubePublicSelection.parse(publicYouTubeCall("youtubePublicPrepare", JSONObject().put("input", input), current))
    internal suspend fun youtubePublicSource(input: String, current: () -> Boolean = { true }): YouTubeCatalogSource =
        YouTubeCatalogSource.parse(publicYouTubeCall("youtubePublicSourcePrepare", JSONObject().put("input", input), current))
    internal suspend fun youtubePublicCatalog(source: YouTubeCatalogSource, cursor: String? = null,
        current: () -> Boolean = { true }): YouTubeCatalogPage {
        val origin = youtubePublicOrigin(context?.getString(R.string.bluefin_public_catalog_origin))
        check(origin != null) { "The in-app YouTube catalog service is unavailable in this package. Open the original YouTube source." }
        val fields = JSONObject().put("input",source.watchUrl).put("publicOrigin",origin)
        if (cursor != null) fields.put("cursor",cursor)
        return YouTubeCatalogPage.parse(publicYouTubeCall("youtubePublicBrowse",fields,current),source,System.currentTimeMillis()/1000)
    }
    internal suspend fun youtubePublicEligibility(selection: YouTubePublicSelection,
        current: () -> Boolean = { true }): YouTubeEligibility {
        val origin = youtubePublicOrigin(context?.getString(R.string.bluefin_public_catalog_origin))
        check(origin != null) { "The in-app YouTube eligibility service is unavailable in this package. Open the original link on YouTube." }
        val reply = publicYouTubeCall("youtubePublicEligibility", JSONObject()
            .put("input", selection.watchUrl).put("publicOrigin", origin), current)
        return YouTubeEligibility.parse(reply, selection, System.currentTimeMillis() / 1000)
    }
    internal suspend fun publicSportsCall(operation: String, fields: JSONObject,
        current: () -> Boolean = { true }): JSONObject {
        val input = publicSportsRequestFields(operation, fields)
        val owner = account
        suspend fun checkCurrent() {
            currentCoroutineContext().ensureActive()
            if (account != owner || !current()) throw CancellationException("The sports selection changed.")
        }
        checkCurrent()
        val result = publicCatalogCall(operation, input)
        checkCurrent()
        return result
    }
    internal suspend fun publicLiveGuide(ids: List<String>): Map<String, List<PublicProgramme>> {
        require(ids.size in 1..40 && ids.all { PublicLiveChannel.isIdentity(it) })
        val value = freeLibraryCall("publicLiveGuide", JSONObject().put("channelIds", org.json.JSONArray(ids)))
        return publicProgrammes(value, ids)
    }
    suspend fun publicLiveChannels(): List<PublicLiveChannel> =
        PublicLiveChannel.parseCatalog(publicCatalogCall("publicLiveChannels", JSONObject()))
    suspend fun publicLiveChannel(id: String, access: PublicLiveAccess? = null,
        current: () -> Boolean = { true }): PublicLiveChannel {
        require(PublicLiveChannel.isIdentity(id)) { "This free TV channel is unavailable" }
        val owner = account
        suspend fun checkCurrent() {
            currentCoroutineContext().ensureActive()
            if (account != owner || !current()) throw CancellationException("The selected free TV channel changed.")
        }
        checkCurrent()
        val result = if (publicDirectoryIdentity(id)) {
            require(access != null && access.permits(id)) { "The channel directory is turned off." }
            val planned = freeLibraryCall("publicLiveDirectoryPlan",
                access.request().put("country", access.country).put("channelId", id))
            require(access.country == "unselected" || planned.getString("country") == access.country) {
                "The selected channel no longer matches the broadcaster country."
            }
            PublicLiveChannel.parseDirectory(planned)
        } else {
            require(access == null || access.permits(id))
            PublicLiveChannel.parse(publicCatalogCall("publicLiveChannel", JSONObject().put("channelId", id)))
        }
        checkCurrent()
        require(result.id == id) { "The free TV channel changed" }
        return result
    }
    suspend fun publicTvSearch(query: String): List<PublicTvTitle> =
        PublicTvTitle.parse(publicCatalogCall("publicTvSearch", JSONObject().put("query", query)))
    suspend fun publicFilmSearch(query: String): List<PublicFilmTitle> =
        PublicFilmTitle.parse(publicCatalogCall("publicFilmSearch", JSONObject().put("query", query)))
    suspend fun publicTitleSources(id: String, kind: String, imdbId: String?): PublicTitleSources =
        PublicTitleSources.parse(publicCatalogCall("publicTitleSources", JSONObject()
            .put("id", id).put("kind", kind).put("imdbId", imdbId)))
    suspend fun publicCatalogOffers(identity: CatalogIdentity, country: String?): CatalogOfferResponse {
        require(country == null || country.matches(Regex("[A-Z]{2}"))) { "Choose a country from the catalog" }
        val value = publicCatalogCall("publicCatalogOffers", JSONObject()
            .put("identity", identity.json()).put("country", country ?: JSONObject.NULL))
        return CatalogOfferResponse.parse(value, identity, country)
    }
    suspend fun publicCatalogCountries(identity: CatalogIdentity): CatalogRegistry =
        CatalogRegistry.parse(publicCatalogCall("publicCatalogCountries", JSONObject().put("identity", identity.json())))
    suspend fun publicMusicSearch(kind: String, query: String, offset: Long = 0): CatalogMusicSearch {
        require(kind in setOf("artist", "releaseGroup", "recording"))
        require(offset >= 0)
        return CatalogMusicSearch.parse(publicCatalogCall("publicMusicSearch", JSONObject()
            .put("kind", kind).put("query", query.trim().take(200)).put("offset", offset)))
    }
    suspend fun publicMusicDetail(identity: CatalogIdentity): CatalogMusicDetail =
        CatalogMusicDetail.parse(publicCatalogCall("publicMusicDetail", JSONObject().put("identity", identity.json())), identity)
    // These exact operations already own receipt-scoped cleanup or local resources.
    // They must remain usable without admitting a retired/indebted account.
    private fun ordinaryMeshOperation(operation: String): Boolean = operation !in setOf(
        "androidSignOut", "releasePlayback", "stopPlaybackProxy", "downloadCancel", "downloadRemove",
        "meshRevoke", "meshLocalSignOut", "meshCloseResources", "meshSuspendResources")

    private fun decoratedMeshRequest(owner: Account): JSONObject = owner.json().also {
        (mesh ?: error("Protected mesh storage is unavailable.")).decorate(owner, it)
        it.put("relayAllowlist", meshRelays())
    }

    private fun localMeshOwner(operation: String, owner: Account, fields: JSONObject): String {
        check(operation == "meshSessionAdmit" || operation == "meshSessionOwner")
        val input = JSONObject(fields.toString()).put("operation", operation).put("clientPlatform", "android")
        val result = exchange?.invoke(operation, input, owner) ?: run {
            check(NativeCore.available) { "The native connection core is unavailable." }
            val encoded = input.toString()
            check(encoded.toByteArray(Charsets.UTF_8).size <= 65536)
            decodeNativeReply(operation, JSONObject(NativeCore.invoke(encoded)))
        }
        check(result.keys().asSequence().toSet() == setOf("owner"))
        return result.getString("owner").also {
            check(it.matches(Regex("[0-9a-f]{64}"))) { "The native connection owner is unavailable." }
        }
    }

    private fun prepareMeshRequest(operation: String, owner: Account?,
        admission: MeshAdmission? = meshAdmission): MeshRequestSnapshot? {
        if (owner?.meshSessionId == null) return null
        val input = decoratedMeshRequest(owner)
        if (ordinaryMeshOperation(operation)) {
            try {
                val captured = checkNotNull(admission) { "Retry the saved secure connection before using it." }
                check(captured.account == owner) { "The admitted connection owner changed." }
                val stamp = localMeshOwner("meshSessionOwner", owner, input)
                check(stamp == captured.stamp) { "The native connection owner changed." }
                input.put("meshOwner", stamp)
            } catch (failure: Exception) {
                meshAdmission = null
                meshAdmissionFailed = true
                throw failure
            }
        }
        return MeshRequestSnapshot(owner, input.toString())
    }

    private fun request(op: String, fields: JSONObject, owner: Account?): JSONObject =
        sendRequest(op, fields, owner, prepareMeshRequest(op, owner))

    private fun sendRequest(op: String, fields: JSONObject, owner: Account?,
        prepared: MeshRequestSnapshot?): JSONObject {
        check(owner?.meshSessionId != null || legacyProtocolAllowed(owner?.server ?: fields.optString("server"))) {
            nativeConnectRequired
        }
        if (owner?.meshSessionId == null) exchange?.let { return it(op, fields, owner) }
        val input = if (owner?.meshSessionId != null) {
            check(prepared?.account == owner) { "The captured connection owner changed." }
            JSONObject(checkNotNull(prepared).encoded)
        } else owner?.json() ?: JSONObject()
        fields.keys().forEach { input.put(it, fields.get(it)) }
        // A legacy optional route is never allowed to override the captured mesh.
        if (owner?.meshSessionId != null) input.remove("iroh")
        exchange?.let { return it(op, input, owner) }
        check(NativeCore.available) { "Android native core is not packaged. Demo is available." }
        input.put("operation", op).put("clientPlatform", "android").put("cacheRoot", cacheRoot())
        CoreRequestEnvironment.decorate(input)
        val encoded = input.toString()
        check(encoded.toByteArray(Charsets.UTF_8).size <= 65536) { "Request too large" }
        return decodeNativeReply(op, JSONObject(NativeCore.invoke(encoded)))
    }
    suspend fun login(server: String, username: String, password: String) = mutex.withLock {
        check(legacyProtocolAllowed(server)) { nativeConnectRequired }
        check(!signOutInProgress) { cleanupMessage }
        try {
            withContext(Dispatchers.IO) {
                check(mesh?.pendingOrUnavailable != true) { "Resume or disconnect the saved mesh connection first." }
                cleanup.login(server, username, password)
            }
        } finally { publishRecoveryOwner() }
    }
    suspend fun accountRequest(server: String, op: String, fields: JSONObject = JSONObject()): JSONObject = mutex.withLock {
        check(legacyProtocolAllowed(server)) { nativeConnectRequired }
        require(op in setOf("info", "accountOptions", "quickConnectEnabled", "createAccount",
            "quickConnectInitiate", "quickConnectStatus", "passkeyInitiate", "passkeyCancel"))
        check(op == "passkeyCancel" || account == null && !cleanupPending) { "Finish sign out before switching accounts." }
        check(op == "passkeyCancel" || mesh?.pendingOrUnavailable != true) { "Resume or disconnect the saved mesh connection first." }
        withContext(Dispatchers.IO) { request(op, fields.put("server", server), null) }
    }

    suspend fun exchangeSignIn(server: String, device: String, op: String, fields: JSONObject): Boolean = mutex.withLock {
        check(legacyProtocolAllowed(server)) { nativeConnectRequired }
        check(!signOutInProgress) { cleanupMessage }
        require(op == "passkeyExchange" || op == "quickConnectAuthenticate")
        check(mesh?.pendingOrUnavailable != true) { "Resume or disconnect the saved mesh connection first." }
        try {
            withContext(Dispatchers.IO) {
                cleanup.loginUsing(server, device) {
                    request(op, fields.put("server", server).put("deviceId", device), null)
                }
            }
        } finally { publishRecoveryOwner() }
    }

    private fun prepareSignOut() {
        meshAdmission = null
        meshAdmissionFailed = false
        if (cleanup.protectedOwner == null) mesh?.storedAccount()?.let { cleanup.retainMeshForCleanup(it) }
        cleanup.beginSignOut()
        cleanup.protectedOwner?.takeIf { it.meshSessionId != null }?.let { owner ->
            (mesh ?: error("Protected mesh storage is unavailable.")).restoreForOwner(owner)
        }
    }

    suspend fun beginSignOut() = mutex.withLock {
        try { withContext(Dispatchers.IO) { prepareSignOut() } }
        finally { publishRecoveryOwner() }
    }

    /** Cancellation may stop admission; acquired cleanup owns its readers until they have joined. */
    suspend fun logout(): SignOutReport {
        val expectedOwner = cleanup.protectedOwner
        val report = signOutMutex.withLock {
            mutex.lock()
            try {
                currentCoroutineContext().ensureActive()
                check(cleanup.protectedOwner == expectedOwner) { "The cleanup account changed. Retry sign out for the current account." }
                signOutInProgress = true
                publishRecoveryOwner()
            } catch (failure: Throwable) {
                mutex.unlock()
                throw failure
            }
            withContext(NonCancellable) {
                try {
                    var preparedOwner: Account? = null
                    val prepared = try {
                        withContext(Dispatchers.IO) { prepareSignOut() }
                        Result.success(Unit)
                    } catch (failure: Exception) {
                        Result.failure<Unit>(failure)
                    } finally {
                        preparedOwner = cleanup.protectedOwner
                        mutex.unlock()
                    }
                    // Finalizers need the Core mutex. Admission remains blocked
                    // across this gap, including when preparation had no owner.
                    if (preparedOwner != null) stopReaders()
                    prepared.getOrThrow()
                    mutex.withLock {
                        check(cleanup.protectedOwner == preparedOwner) { "The protected cleanup owner changed." }
                        withContext(Dispatchers.IO) {
                            val owner = preparedOwner
                            val result = cleanup.logout()
                            if (result.complete && owner?.meshSessionId != null) {
                                try { mesh?.retire(owner) }
                                catch (_: Exception) { return@withContext result.copy(protectedStateComplete = false) }
                            }
                            if (result.complete && mesh?.hasPending == true) {
                                val state = mesh.advance("discard", null)
                                if (state.pending) return@withContext SignOutReport(true, false, true)
                            }
                            result
                        }
                    }
                } finally {
                    mutex.withLock { signOutInProgress = false; publishRecoveryOwner() }
                }
            }
        }
        currentCoroutineContext().ensureActive()
        return report
    }

    // Application-reviewed routes, independent of imported invitation fields.
    private fun meshRelays() = JSONArray(listOf("https://use1-1.relay.n0.iroh.link./", "https://usw1-1.relay.n0.iroh.link./"))

    private fun meshRequest(operation: String, fields: JSONObject): JSONObject {
        val input = JSONObject(fields.toString()).put("operation", operation).put("clientPlatform", "android")
            .put("relayAllowlist", meshRelays())
        val encoded = input.toString()
        check(encoded.toByteArray(Charsets.UTF_8).size <= 65536) { "The protected connection request is too large." }
        exchange?.let { return it(operation, input, null) }
        check(NativeCore.available) { "The native connection core is unavailable." }
        return decodeNativeReply(operation, JSONObject(NativeCore.invoke(encoded)))
    }

    private suspend fun <T> meshOwned(work: (MeshCoordinator) -> T): T = mutex.withLock {
        // Cancellation cannot release ownership while JNI is still using an
        // authority or before its result has been committed to protected storage.
        currentCoroutineContext().ensureActive()
        try {
            withContext(NonCancellable + Dispatchers.IO) {
                check(!signOutInProgress && !cleanup.cleanupPending && !legacyAccountRetained) { cleanupMessage }
                work(mesh ?: error("Protected mesh storage is unavailable."))
            }
        } finally { publishRecoveryOwner() }
    }
    internal suspend fun meshNetworkChanged() = withContext(Dispatchers.IO) {
        // A path hint carries no account authority and must not queue behind a stalled health request.
        meshRequest("meshNetworkChanged", JSONObject())
        Unit
    }

    internal suspend fun meshWarmConnection(owner: Account): MeshWarmConnectionResult = meshRecoveryMutex.withLock {
        val input = mutex.withLock {
            currentCoroutineContext().ensureActive()
            if (owner.meshSessionId == null || account != owner || cleanupPending)
                throw CancellationException("The mesh recovery account changed.")
            try {
                withContext(Dispatchers.IO) {
                    JSONObject(checkNotNull(prepareMeshRequest("meshWarmConnection", owner)).encoded)
                }
            } finally { publishRecoveryOwner() }
        }
        currentCoroutineContext().ensureActive()
        val result = withContext(Dispatchers.IO) {
            MeshWarmConnectionResult.parse(exchange?.invoke("meshWarmConnection", input, owner)
                ?: meshRequest("meshWarmConnection", input))
        }
        mutex.withLock {
            if (account != owner || cleanupPending)
                throw CancellationException("The mesh recovery account changed.")
        }
        result
    }

    suspend fun meshView(): MeshView = meshOwned { it.view() }
    suspend fun meshBegin(code: String, accountName: String): MeshView = meshOwned {
        check(cleanup.account == null) { "Sign out before connecting another account." }
        it.begin(code, accountName)
    }
    suspend fun meshRequestAccess(): MeshView = meshOwned { it.requestAccess() }
    suspend fun meshRequestQr(attemptId: String, dark: Boolean): ByteArray = meshOwned { it.requestQr(attemptId, dark) }
    suspend fun meshResume(attemptId: String?): MeshView = meshOwned { coordinator ->
        // Only this explicit action retries a failed active restoration. A saved
        // completed journal uses its normal activate/verify path in advance().
        if (!coordinator.hasPending) cleanup.account?.takeIf {
            it.meshSessionId != null && !protectedAccountReady(it)
        }?.let { owner ->
            try {
                coordinator.restoreForOwner(owner)
                meshAdmission = admitMesh(owner)
                meshAdmissionFailed = false
            } catch (failure: Exception) {
                meshAdmission = null
                meshAdmissionFailed = true
                throw failure
            }
        }
        coordinator.advance("resume", attemptId)
    }
    suspend fun meshProceed(attemptId: String): MeshView = meshOwned { it.advance("proceed", attemptId) }
    suspend fun meshDiscard(attemptId: String): MeshView = meshOwned { it.advance("discard", attemptId) }
    suspend fun meshCallback(callback: String): MeshView = meshOwned { it.advance("proceed", null, callback) }
    suspend fun meshPasskeyOptions(attemptId: String, password: String?): MeshView = meshOwned {
        it.passkeyOptions(attemptId, password)
    }
    suspend fun meshCredential(attemptId: String, revision: Long, credential: String): MeshView = meshOwned {
        it.credential(attemptId, revision, credential)
    }
    suspend fun meshPasskeyQr(attemptId: String, dark: Boolean): ByteArray = meshOwned { it.passkeyQr(attemptId, dark) }
    suspend fun decodeMeshImage(bytes: ByteArray): String = withContext(Dispatchers.IO) {
        require(bytes.isNotEmpty() && bytes.size <= 8 * 1024 * 1024) { "Choose an image no larger than 8 MiB." }
        check(NativeCore.available) { "The native connection decoder is unavailable." }
        decodeNativeReply("meshInviteDecode", JSONObject(NativeCore.decodeMeshImage(bytes))).getString("code")
    }
}

data class LibraryItem(val id: String, val name: String, val type: String, val overview: String = "", val ticks: Long = 0, val providerLinks: List<Pair<String, String>> = emptyList(), val artworkSources: List<CatalogArtwork> = listOf(CatalogArtwork(id)), val imdbId: String? = null, val catalogIdentity: CatalogIdentity? = null) {
    val playable get() = type in setOf("Movie", "Episode", "Audio", "TvChannel")
    val audio get() = type == "Audio"
    companion object {
        fun parse(v: JSONObject) = LibraryItem(v.getString("Id"), v.optString("Name", "Untitled"), v.optString("Type"),
            v.optString("Overview"), v.optJSONObject("UserData")?.optLong("PlaybackPositionTicks") ?: 0,
            v.optJSONArray("ExternalUrls")?.let { links ->
                (0 until minOf(links.length(), 8)).mapNotNull { index ->
                    val link = links.optJSONObject(index) ?: return@mapNotNull null
                    val name = link.optString("Name").take(80)
                    val url = link.optString("Url")
                    if (name.isNotBlank() && safeProviderUrl(url)) name to url else null
                }
            } ?: emptyList(), catalogArtwork(v),
            v.optJSONObject("ProviderIds")?.let { it.optString("Imdb").ifBlank { it.optString("IMDb") } }
                ?.takeIf { it.matches(Regex("tt[0-9]{7,12}")) },
            libraryCatalogIdentity(v.optString("Type"), v.optJSONObject("ProviderIds")))
    }
}
fun JSONObject.items(): List<LibraryItem> {
    val a = optJSONArray("Items") ?: JSONArray()
    return (0 until a.length()).map { LibraryItem.parse(a.getJSONObject(it)) }
}
object Demo {
    val items = listOf(
        LibraryItem("demo-movie", "The glass harbor", "Movie", "An original synthetic catalog entry. No film is included."),
        LibraryItem("demo-series", "Night observatory", "Series", "A synthetic series for browsing seasons and episodes."),
        LibraryItem("demo-episode", "First light", "Episode", "Season 1, episode 1. Synthetic metadata; no episode media."),
        LibraryItem("demo-audio", "Three notes at sea", "Audio", "An original three-second synthesized audio fixture."),
        LibraryItem("demo-channel", "Bluefin test channel", "TvChannel", "Synthetic guide entry. No broadcast stream is included."))
    fun section(name: String, query: String = "") = items.filter {
        when(name) { "Movies" -> it.type == "Movie"; "TV Shows" -> it.type == "Series"; "Episodes" -> it.type == "Episode"; "Music" -> it.audio; "Live TV" -> it.type == "TvChannel"; else -> true }
    }.filter { it.name.contains(query, true) }
}

/** A provider page is an external handoff, never an entitlement or a playback source. */
fun safeProviderUrl(raw: String): Boolean = runCatching {
    val uri = java.net.URI(raw)
    raw.length <= 4096 && raw.none { it.isISOControl() } && uri.scheme == "https" &&
        !uri.host.isNullOrBlank() && uri.userInfo == null && uri.port in listOf(-1, 443) &&
        uri.rawQuery == null && uri.rawFragment == null
}.getOrDefault(false)

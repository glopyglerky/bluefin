package org.bluefin.android

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.SystemClock
import android.os.ext.SdkExtensions
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

/** Foreground OS discovery for the installation, independent of the Connect screen.
 * TXT records are hints. Only an existing protected peer can reach the native PQ probe. */
internal class DevicePeerNearby(context: Context, private val coordinator: DeviceLinkCoordinator) {
    private val manager = context.getSystemService(NsdManager::class.java)
    private val wifi = context.applicationContext.getSystemService(WifiManager::class.java)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var foreground = false
    private var generation = 0L
    private var loop: Job? = null
    private var changes: Job? = null
    private var refreshing: Job? = null
    private var refreshAgain = false
    private var browser: NsdManager.DiscoveryListener? = null
    private var registration: NsdManager.RegistrationListener? = null
    private var published: String? = null
    private var multicast: WifiManager.MulticastLock? = null
    private var peers = emptySet<DeviceLinkPeer>()
    private val services = linkedMapOf<String, NsdServiceInfo>()
    private val attempted = mutableMapOf<String, Long>()
    private val verified = mutableMapOf<String, Pair<String, Long>>()
    private val candidates = linkedMapOf<String, DevicePeerDiscovery>()
    private val probes = mutableMapOf<String, Job>()
    // Older Android cannot cancel resolution. Retain this single slot until its
    // callback even across background/foreground transitions; never accumulate work.
    private var resolving: NsdManager.ResolveListener? = null

    fun start() {
        if (foreground) return
        foreground = true; generation++
        changes = scope.launch { coordinator.nearbyChanges.collect { refreshSoon() } }
        loop = scope.launch { while (foreground) { refreshSoon(); delay(10_000) } }
    }
    fun stop() {
        foreground = false; generation++
        loop?.cancel(); loop = null; changes?.cancel(); changes = null
        refreshing?.cancel(); refreshing = null; refreshAgain = false
        stopResources()
    }
    fun close() { stop(); scope.cancel() }
    fun refreshSoon() {
        if (!foreground) return
        if (refreshing?.isActive == true) { refreshAgain = true; return }
        val epoch = generation
        refreshing = scope.launch {
            do {
                refreshAgain = false
                try {
                    val configuration = coordinator.nearbyConfiguration()
                    if (!foreground || generation != epoch) return@launch
                    if (!configuration.enabled) { stopResources(); continue }
                    peers = configuration.peers.toSet()
                    startResources()
                    publish(configuration.announcement)
                    pump()
                } catch (cancelled: CancellationException) { throw cancelled }
                catch (_: Exception) { /* Protected identity remains available for retry. */ }
            } while (foreground && generation == epoch && refreshAgain)
        }
    }
    private fun key(service: NsdServiceInfo) = service.serviceType + "/" + service.serviceName
    private fun startResources() {
        if (browser != null || manager == null) return
        if (Build.VERSION.SDK_INT < 33 || SdkExtensions.getExtensionVersion(Build.VERSION_CODES.TIRAMISU) < 7) {
            try { multicast = wifi?.createMulticastLock("bluefin-device-discovery")?.apply { setReferenceCounted(false); acquire() } }
            catch (_: Exception) { multicast = null }
        }
        val epoch = generation
        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(type: String) = Unit
            override fun onDiscoveryStopped(type: String) { val callback = this; scope.launch {
                if (browser === callback) stopResources()
            } }
            override fun onStartDiscoveryFailed(type: String, code: Int) { val callback = this; scope.launch { if (browser === callback) stopResources() } }
            override fun onStopDiscoveryFailed(type: String, code: Int) = Unit
            override fun onServiceFound(service: NsdServiceInfo) { val callback = this; scope.launch {
                if (generation != epoch || !foreground || browser !== callback ||
                    service.serviceType.trimEnd('.') != "_bluefin-mesh._udp" || service.serviceName.toByteArray().size > 255) return@launch
                val key = key(service)
                if (key !in services && services.size >= 64) return@launch
                services[key] = service; pump()
            } }
            override fun onServiceLost(service: NsdServiceInfo) { val callback = this; scope.launch {
                if (generation != epoch || browser !== callback) return@launch
                val key = key(service); services.remove(key); attempted.remove(key); verified.remove(key)
                candidates.remove(key)
                probes.remove(key)?.cancel()
            } }
        }
        browser = listener
        try { manager.discoverServices("_bluefin-mesh._udp.", NsdManager.PROTOCOL_DNS_SD, listener) }
        catch (_: Exception) { stopResources() }
    }
    private fun stopResources() {
        generation++
        browser?.let { try { manager?.stopServiceDiscovery(it) } catch (_: Exception) { } }; browser = null
        registration?.let { try { manager?.unregisterService(it) } catch (_: Exception) { } }; registration = null; published = null
        if (Build.VERSION.SDK_INT >= 34) resolving?.let {
            try { manager?.stopServiceResolution(it) } catch (_: Exception) { }
        }
        services.clear(); attempted.clear(); verified.clear(); candidates.clear(); peers = emptySet()
        probes.values.forEach { it.cancel() }; probes.clear()
        multicast?.let { if (it.isHeld) it.release() }; multicast = null
    }
    private fun publish(announcement: DevicePeerAnnouncement?) {
        if (announcement?.fingerprint == published) return
        registration?.let { try { manager?.unregisterService(it) } catch (_: Exception) { } }; registration = null; published = null
        if (announcement == null || manager == null) return
        val listener = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(info: NsdServiceInfo) { val callback = this; scope.launch {
                if (registration !== callback || !foreground || browser == null) {
                    try { manager.unregisterService(callback) } catch (_: Exception) { }
                }
            } }
            override fun onRegistrationFailed(info: NsdServiceInfo, code: Int) { val callback = this; scope.launch {
                if (registration === callback) { registration = null; published = null }
            } }
            override fun onServiceUnregistered(info: NsdServiceInfo) = Unit
            override fun onUnregistrationFailed(info: NsdServiceInfo, code: Int) = Unit
        }
        registration = listener; published = announcement.fingerprint
        val info = NsdServiceInfo().apply {
            serviceName = announcement.name; serviceType = "_bluefin-mesh._udp."; port = announcement.port
            announcement.txt.forEach { (key, value) -> setAttribute(key, value) }
        }
        try { manager.registerService(info, NsdManager.PROTOCOL_DNS_SD, listener) }
        catch (_: Exception) { registration = null; published = null }
    }
    @Suppress("DEPRECATION")
    private fun pump() {
        if (!foreground || browser == null || resolving != null || manager == null) return
        val now = SystemClock.elapsedRealtime()
        val next = services.entries.firstOrNull { now - (attempted[it.key] ?: -20_000) >= 20_000 } ?: return
        val key = next.key; val info = next.value; val epoch = generation
        attempted[key] = now
        val listener = object : NsdManager.ResolveListener {
            override fun onResolveFailed(service: NsdServiceInfo, code: Int) { val callback = this; scope.launch { finish(callback) } }
            override fun onResolutionStopped(service: NsdServiceInfo) { val callback = this; scope.launch { finish(callback) } }
            override fun onServiceResolved(service: NsdServiceInfo) { val callback = this; scope.launch {
                if (resolving !== callback) return@launch
                finish(callback)
                if (generation != epoch || !foreground || key !in services) return@launch
                try {
                    val attributes = service.attributes
                    require(attributes.size == 5 && attributes.all { it.key.length + it.value.size <= 255 })
                    val addresses = if (Build.VERSION.SDK_INT >= 34) service.hostAddresses else listOfNotNull(service.host)
                    require(service.port in 1..65535)
                    val numeric = addresses.mapNotNull { address ->
                        if (address.isAnyLocalAddress || address.isLoopbackAddress || address.isMulticastAddress || address.isLinkLocalAddress) null
                        else address.hostAddress?.takeIf { '%' !in it }?.let { if (':' in it) "[$it]:${service.port}" else "$it:${service.port}" }
                    }.distinct().sorted().take(4)
                    val fields = JSONObject().put("txt", JSONArray(attributes.entries.sortedBy { it.key }.map {
                        JSONArray().put(it.key).put(JSONArray(it.value.map { byte -> byte.toInt() and 255 }))
                    })).put("addresses", JSONArray(numeric))
                    val sighting = DevicePeerDiscovery.parse(fields)
                    if (sighting.peer !in peers) return@launch
                    val previous = verified[key]
                    if (previous?.first == sighting.fingerprint && SystemClock.elapsedRealtime() - previous.second < 60_000) return@launch
                    candidates[key] = sighting
                    pumpProbes()
                } catch (_: Exception) { /* Bounded malformed discovery input is ignored. */ }
            } }
        }
        resolving = listener
        try { manager.resolveService(info, listener) }
        catch (_: Exception) { resolving = null; pump() }
    }
    private fun finish(listener: NsdManager.ResolveListener) {
        if (resolving === listener) { resolving = null; pump() }
    }
    private fun pumpProbes() {
        if (!foreground || browser == null) return
        while (probes.size < 2) {
            val next = candidates.entries.firstOrNull { it.key !in probes } ?: return
            val key = next.key; val sighting = next.value; candidates.remove(key)
            if (sighting.peer !in peers) continue
            val epoch = generation
            verified[key] = sighting.fingerprint to SystemClock.elapsedRealtime()
            probes[key] = scope.launch {
                try { coordinator.refreshNearbyRoute(sighting) }
                catch (cancelled: CancellationException) { throw cancelled }
                catch (_: Exception) { /* Discovery never expands authority or reports an authorization error. */ }
                finally { if (generation == epoch) { probes.remove(key); pumpProbes() } }
            }
        }
    }
}

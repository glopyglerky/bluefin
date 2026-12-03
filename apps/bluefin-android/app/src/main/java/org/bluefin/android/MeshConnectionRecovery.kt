package org.bluefin.android

import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.isActive
import org.json.JSONObject
import kotlin.random.Random

internal data class MeshWarmConnectionResult(val connected: Boolean, val retryable: Boolean, val reason: String) {
    val canRetry: Boolean get() = retryable && reason in setOf("network", "closed", "busy", "server")
    companion object {
        fun parse(value: JSONObject): MeshWarmConnectionResult {
            val result = MeshWarmConnectionResult(value.getBoolean("connected"), value.getBoolean("retryable"),
                value.getString("reason"))
            require(!result.connected || !result.retryable)
            require(result.reason.length in 1..64)
            return result
        }
    }
}

/** One foreground account lifetime. Only the native core classifies retryable transport failures. */
internal class MeshConnectionRecovery(private val scope: CoroutineScope, private val api: API) {
    enum class State { IDLE, CONNECTING, READY, WAITING_FOR_NETWORK, RETRYING, REFUSED }
    data class API(
        val warm: suspend (Account) -> MeshWarmConnectionResult,
        val networkChanged: suspend () -> Unit,
        val isCurrent: (Account) -> Boolean,
        val sleep: suspend (Long) -> Unit = { delay(it) },
        val jitter: () -> Double = { Random.nextDouble(0.8, 1.2) },
        val ready: (Account) -> Unit = {},
        val changed: (State) -> Unit = {}
    )

    private var owner: Account? = null
    private var blocked: Account? = null
    private var foreground = false
    private var available = true
    private var lifetime = 0L
    private var attempt = 0L
    private var worker: Job? = null
    private var notification: Job? = null
    private var notificationPending = false
    var state: State = State.IDLE
        private set(value) { if (field != value) { field = value; api.changed(value) } }

    fun bind(next: Account?) {
        val account = next?.takeIf { it.meshSessionId != null }
        if (owner == account) return
        stop()
        owner = account
        if (account != null) {
            notifyTransport()
            recover()
        }
    }

    fun setForeground(active: Boolean) {
        if (foreground == active) return
        foreground = active
        if (active) {
            notifyTransport()
            recover()
        } else {
            cancelWorker()
            state = if (blocked != null) State.REFUSED else State.IDLE
        }
    }

    /** Called for changed paths even when old and new paths both have internet access. */
    fun pathChanged(hasInternet: Boolean) {
        available = hasInternet
        notifyTransport()
        if (hasInternet) recover()
        else {
            cancelWorker()
            if (foreground && owner != null && blocked == null) state = State.WAITING_FOR_NETWORK
        }
    }

    fun stop() {
        ++lifetime
        cancelWorker()
        notification?.cancel()
        notification = null
        notificationPending = false
        owner = null
        blocked = null
        state = State.IDLE
    }

    private fun cancelWorker() {
        ++attempt
        worker?.cancel()
        worker = null
    }

    private fun current(generation: Long, request: Long, account: Account): Boolean =
        scope.isActive && lifetime == generation && attempt == request && foreground && available &&
            owner == account && blocked == null && api.isCurrent(account)

    private fun notifyTransport() {
        if (!foreground || owner == null) return
        notificationPending = true
        if (notification?.isActive == true) return
        val generation = lifetime
        notification = scope.launch {
            try {
                while (lifetime == generation && notificationPending && foreground && owner != null) {
                    notificationPending = false
                    try { api.networkChanged() }
                    catch (cancelled: CancellationException) { throw cancelled }
                    catch (_: Exception) { /* The bounded health request reports any remaining failure. */ }
                }
            } finally {
                if (lifetime == generation) notification = null
            }
        }
    }

    private fun recover() {
        val account = owner ?: return
        if (!foreground || !available || blocked != null || !api.isCurrent(account)) return
        cancelWorker()
        val generation = lifetime
        val request = attempt
        worker = scope.launch {
            var backoff = 250L
            var recovered = true
            try {
                while (current(generation, request, account)) {
                    if (recovered) state = State.CONNECTING
                    val result = try { api.warm(account) }
                    catch (cancelled: CancellationException) { throw cancelled }
                    catch (_: Exception) {
                        if (current(generation, request, account)) {
                            blocked = account
                            state = State.REFUSED
                        }
                        return@launch
                    }
                    if (!current(generation, request, account)) return@launch
                    if (result.connected) {
                        state = State.READY
                        if (recovered) api.ready(account)
                        recovered = false
                        backoff = 250L
                        api.sleep(15_000)
                    } else if (result.canRetry) {
                        state = State.RETRYING
                        recovered = true
                        api.sleep((backoff * api.jitter().coerceIn(0.8, 1.2)).toLong().coerceIn(1L, 8_000L))
                        backoff = (backoff * 2).coerceAtMost(8_000)
                    } else {
                        // Path flaps or resume cannot turn authorization/configuration refusal into retries.
                        blocked = account
                        state = State.REFUSED
                        return@launch
                    }
                }
            } finally {
                if (lifetime == generation && attempt == request) worker = null
            }
        }
    }
}

/** Observes only the foreground default route; no background service or connection promise. */
internal class MeshNetworkObserver(context: Context, private val changed: (Boolean) -> Unit) {
    private val connectivity = checkNotNull(context.getSystemService(ConnectivityManager::class.java))
    private val handler = Handler(Looper.getMainLooper())
    private data class Path(val network: Network?, val internet: Boolean, val properties: LinkProperties?)
    private var previous: Path? = null
    private var callback: ConnectivityManager.NetworkCallback? = null
    private var generation = 0L

    fun start() {
        if (callback != null) return
        val expected = ++generation
        var defaultNetwork: Network? = null
        fun current() = generation == expected && callback != null
        fun report(path: Path) {
            if (current() && path != previous) {
                previous = path
                changed(path.internet)
            }
        }
        val observer = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                if (current()) defaultNetwork = network
            }
            override fun onLost(network: Network) {
                if (!current() || network != defaultNetwork) return
                defaultNetwork = null
                report(Path(null, false, null))
            }
            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                if (!current() || network != defaultNetwork) return
                report(Path(network, capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET),
                    previous?.takeIf { it.network == network }?.properties))
            }
            override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) {
                if (!current() || network != defaultNetwork) return
                previous?.takeIf { it.network == network }?.let { report(it.copy(properties = properties)) }
            }
        }
        callback = observer
        previous = null
        try {
            connectivity.registerDefaultNetworkCallback(observer, handler)
            // Prime the observer outside the callback. Later updates use Android's
            // ordered callback snapshots, including changes on the same network.
            val network = connectivity.activeNetwork
            defaultNetwork = network
            report(Path(network, network?.let(connectivity::getNetworkCapabilities)
                ?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true,
                network?.let(connectivity::getLinkProperties)))
        } catch (_: RuntimeException) {
            runCatching { connectivity.unregisterNetworkCallback(observer) }
            callback = null
            // If Android cannot supply path observations, foreground health checks still recover transport.
            changed(true)
        }
    }

    fun stop() {
        ++generation
        callback?.let { runCatching { connectivity.unregisterNetworkCallback(it) } }
        callback = null
        previous = null
    }
}

/** Account changes rebind the driver; late callbacks and native results retain their old ownership. */
@Composable
internal fun ObserveMeshConnection(core: CoreClient) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current.applicationContext
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val owner by core.meshRecoveryOwner.collectAsState()
    val recovery = remember(core, scope) {
        MeshConnectionRecovery(scope, MeshConnectionRecovery.API(
            warm = { core.meshWarmConnection(it) },
            networkChanged = { core.meshNetworkChanged() },
            isCurrent = { core.account == it && !core.cleanupPending }
        ))
    }
    SideEffect { recovery.bind(owner) }
    DisposableEffect(context, lifecycle, recovery) {
        val network = MeshNetworkObserver(context, recovery::pathChanged)
        fun update() {
            val active = lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)
            if (active) network.start() else network.stop()
            recovery.setForeground(active)
        }
        val observer = LifecycleEventObserver { _, _ -> update() }
        lifecycle.addObserver(observer)
        update()
        onDispose {
            lifecycle.removeObserver(observer)
            network.stop()
            recovery.setForeground(false)
            recovery.stop()
        }
    }
}

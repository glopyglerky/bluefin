package org.bluefin.android

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.Message
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.SslErrorHandler
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.graphics.Color
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import java.util.Locale

/** JS can report only bounded playback observations; no native storage/network/account method is exposed. */
internal class YouTubeObservationBridge(private val observation: YouTubePlaybackObservation,
    private val changed: () -> Unit) {
    private val main = Handler(Looper.getMainLooper())
    @JavascriptInterface fun event(owner: String?, kind: String?, body: String?) {
        if (owner == null || owner.length > 64 || kind == null || kind.length > 16 || body == null || body.length > 2048) return
        main.post { if (observation.event(owner, kind, body)) changed() }
    }
}

internal fun openYouTubePage(context: Context, url: String, failed: (String) -> Unit) {
    val uri = runCatching { Uri.parse(url) }.getOrNull()
    if (uri == null || uri.scheme != "https" || uri.host.isNullOrBlank() || uri.userInfo != null) {
        failed("This provider link is unavailable."); return
    }
    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, uri)) }
        .onFailure { failed("A browser or YouTube app could not open this link.") }
}

@Composable internal fun YouTubePlayerScreen(core: CoreClient, target: YouTubeEmbedTarget,
    access: FreeLibraryAccess, sourceId: String?, recheck: () -> Unit, done: () -> Unit) {
    BoxWithConstraints(Modifier.fillMaxSize()) {
        if (maxWidth < 224.dp || maxHeight < 224.dp) {
            Column(Modifier.padding(12.dp).verticalScroll(rememberScrollState())) {
                Text("Enlarge this window to show YouTube's complete player.")
                TextButton(onClick = recheck) { Text("Back to selection") }
                TextButton(onClick = done) { Text("Close") }
            }
        } else {
            YouTubePlayerBody(core, target, access, sourceId,
                wide = maxWidth > maxHeight && maxWidth >= 480.dp, recheck = recheck, done = done)
        }
    }
}

@SuppressLint("SetJavaScriptEnabled")
@Composable private fun YouTubePlayerBody(core: CoreClient, target: YouTubeEmbedTarget,
    access: FreeLibraryAccess, sourceId: String?, wide: Boolean, recheck: () -> Unit, done: () -> Unit) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val dark = MaterialTheme.colorScheme.background == Color(0xFF061727)
    val owner = remember(target) { core.account }
    var revision by remember(target) { mutableIntStateOf(0) }
    var failure by remember(target) { mutableStateOf<String?>(null) }
    var closed by remember(target) { mutableStateOf(false) }
    var customView by remember(target) { mutableStateOf<View?>(null) }
    var customCallback by remember(target) { mutableStateOf<WebChromeClient.CustomViewCallback?>(null) }
    val observation = remember(target) { YouTubePlaybackObservation(admittedIds = target.eligibility.videos.map { it.videoId }.toSet()) }
    var lease by remember(target) { mutableStateOf<VideoReaders.Lease?>(null) }
    val popups = remember(target) { mutableSetOf<WebView>() }
    val latestChanged by rememberUpdatedState({ revision++ })
    fun providerFailure(message: String) { if (!closed) failure = message }
    val available = remember(target) {
        runCatching {
            WebView(context).apply {
                setBackgroundColor(android.graphics.Color.parseColor(if (dark) "#061727" else "#CCD0D3"))
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                settings.mixedContentMode = android.webkit.WebSettings.MIXED_CONTENT_NEVER_ALLOW
                settings.safeBrowsingEnabled = true
                settings.mediaPlaybackRequiresUserGesture = false // autoplay=0; only the explicit Play action starts playback.
                settings.setSupportMultipleWindows(true)
                settings.javaScriptCanOpenWindowsAutomatically = false
                android.webkit.CookieManager.getInstance().setAcceptThirdPartyCookies(this, false)
                importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
                addJavascriptInterface(YouTubeObservationBridge(observation) { latestChanged() }, "BluefinYouTube")
                webViewClient = object : WebViewClient() {
                    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                        if (!request.isForMainFrame) return false
                        if (request.url.toString() == youtubeAppOrigin(context.packageName) + "/") return false
                        if (request.hasGesture()) openYouTubePage(context, request.url.toString(), ::providerFailure)
                        return true
                    }
                    override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                        if (request.isForMainFrame) providerFailure("YouTube could not load. Check the connection and try again.")
                    }
                    override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: android.net.http.SslError) {
                        handler.cancel(); providerFailure("YouTube could not establish a secure connection.")
                    }
                    override fun onRenderProcessGone(view: WebView, detail: android.webkit.RenderProcessGoneDetail): Boolean {
                        providerFailure("The YouTube player stopped. Check the selection again.")
                        observation.close(); closed = true
                        customView = null; customCallback?.onCustomViewHidden(); customCallback = null
                        (view.parent as? ViewGroup)?.removeView(view); view.destroy()
                        popups.toList().forEach { it.destroy() }; popups.clear()
                        foregroundVideoReaders.finished(lease)
                        return true
                    }
                }
                webChromeClient = object : WebChromeClient() {
                    override fun onShowCustomView(view: View, callback: CustomViewCallback) {
                        if (closed || customView != null) { callback.onCustomViewHidden(); return }
                        customView = view; customCallback = callback
                    }
                    override fun onHideCustomView() {
                        customView = null; customCallback?.onCustomViewHidden(); customCallback = null
                    }
                    override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: Message): Boolean {
                        if (!isUserGesture || closed || popups.size >= 4) return false
                        val popup = WebView(context).also { popups.add(it) }
                        fun closePopup() { if (popups.remove(popup)) { popup.stopLoading(); popup.destroy() } }
                        Handler(Looper.getMainLooper()).postDelayed({ closePopup() }, 15_000)
                        popup.webViewClient = object : WebViewClient() {
                            private var handled = false
                            private fun open(url: String) {
                                if (handled) return; handled = true
                                if (!closed) openYouTubePage(context, url, ::providerFailure)
                                closePopup()
                            }
                            override fun shouldOverrideUrlLoading(child: WebView, request: WebResourceRequest): Boolean {
                                open(request.url.toString()); return true
                            }
                            override fun onPageStarted(child: WebView, url: String, icon: Bitmap?) { if (url != "about:blank") open(url) }
                        }
                        (resultMsg.obj as? WebView.WebViewTransport)?.let { it.webView = popup; resultMsg.sendToTarget(); return true }
                        closePopup(); return false
                    }
                }
            }
        }
    }
    val web = available.getOrNull()
    fun hideFullscreen() {
        customView = null
        customCallback?.onCustomViewHidden(); customCallback = null
    }
    fun stop() {
        if (closed) return
        closed = true; observation.close(); hideFullscreen()
        popups.toList().forEach { it.stopLoading(); it.destroy() }; popups.clear()
        web?.let {
            it.removeJavascriptInterface("BluefinYouTube")
            it.stopLoading()
            it.loadUrl("about:blank")
            it.onPause()
            (it.parent as? ViewGroup)?.removeView(it)
            it.destroy()
        }
        foregroundVideoReaders.finished(lease)
    }
    fun current(): Boolean = !closed && core.account == owner && !core.cleanupPending &&
        FreeLibraryPreferences.read(context) == access && access.masterEnabled &&
        (sourceId == null || access.permits(sourceId))
    DisposableEffect(web, lifecycle, access) {
        lease = foregroundVideoReaders.register { stop() }
        val stores = FreeLibraryPreferences.stores(context)
        val listener = android.content.SharedPreferences.OnSharedPreferenceChangeListener { _, _ -> if (!current()) stop() }
        val observer = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_STOP) stop() }
        stores.forEach { it.registerOnSharedPreferenceChangeListener(listener) }
        lifecycle.addObserver(observer)
        onDispose {
            lifecycle.removeObserver(observer)
            stores.forEach { it.unregisterOnSharedPreferenceChangeListener(listener) }
            stop()
        }
    }
    SideEffect {
        if (web != null && !closed) {
            val color = if (dark) "#061727" else "#CCD0D3"
            web.setBackgroundColor(android.graphics.Color.parseColor(color))
            web.evaluateJavascript("document.documentElement.style.backgroundColor='" + color +
                "';if(document.body)document.body.style.backgroundColor='" + color + "';", null)
        }
    }
    LaunchedEffect(web, observation) {
        try {
            check(web != null && lease != null) { "The system YouTube WebView is unavailable on this device." }
            check(target.fresh(System.currentTimeMillis() / 1000)) { "Refresh this selection's YouTube playback status." }
            MusicService.stopAndJoin()
            currentCoroutineContext().ensureActive()
            check(current() && lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) { "The source or player changed." }
            web.loadDataWithBaseURL(youtubeAppOrigin(context.packageName) + "/",
                youtubePlayerHtml(target, context.packageName, observation.occurrence, dark, System.currentTimeMillis() / 1000),
                "text/html", "UTF-8", null)
            val started = android.os.SystemClock.elapsedRealtime()
            while (current()) {
                delay(250)
                if (failure != null || observation.problem != null && !observation.ready) break
                if (!observation.ready && android.os.SystemClock.elapsedRealtime() - started > 20_000) {
                    failure = "YouTube has not loaded. Check the selection again or open the original page."
                    break
                }
            }
            stop()
        } catch (cancelled: CancellationException) { throw cancelled }
        catch (error: Exception) {
            providerFailure(error.message ?: "The YouTube player could not open.")
            stop()
        }
    }
    BackHandler { if (customView != null) hideFullscreen() else { stop(); done() } }
    val status = remember(revision, failure, closed) {
        failure ?: observation.problem ?: if (closed) "Playback stopped." else when (observation.state) {
            0 -> "Finished"; 1 -> "Playing on YouTube"; 2 -> "Paused"; 3 -> "Buffering"
            else -> if (observation.ready) "Ready to play" else "Loading YouTube…"
        }
    }
    val controls: @Composable () -> Unit = {
        Text(target.label, style = MaterialTheme.typography.titleLarge)
        Text(status, modifier = Modifier.semantics { contentDescription = "YouTube playback status" })
        if (observation.durationSeconds > 0 || observation.positionSeconds > 0) {
            fun time(seconds: Double): String = (seconds.toLong() / 60).toString() + ":" +
                String.format(Locale.ROOT, "%02d", seconds.toLong() % 60)
            Text(time(observation.positionSeconds) + " / " + time(observation.durationSeconds),
                modifier = Modifier.semantics { contentDescription = "YouTube playback position" })
        }
        Button(onClick = {
            if (current() && observation.ready) {
                if (target.fresh(System.currentTimeMillis() / 1000)) {
                    web?.evaluateJavascript("window.bluefinPlay&&window.bluefinPlay()", null)
                } else { stop(); recheck() }
            }
        }, enabled = current() && observation.ready) { Text("Play on YouTube") }
        OutlinedButton(onClick = { stop(); recheck() }) { Text("Check selection again") }
        TextButton(onClick = { stop(); openYouTubePage(context, target.watchUrl) { failure = it } }) { Text("Open YouTube") }
        TextButton(onClick = { stop(); done() }) { Text("Close player") }
    }
    val player: @Composable (Modifier) -> Unit = { modifier ->
        if (web != null && !closed) {
            AndroidView(factory = { web.also { (it.parent as? ViewGroup)?.removeView(it) } },
                modifier = modifier.semantics { contentDescription = "Official YouTube embedded player" })
        } else Box(modifier)
    }
    if (customView != null) {
        AndroidView(factory = { checkNotNull(customView).also { view -> (view.parent as? ViewGroup)?.removeView(view) } },
            modifier = Modifier.fillMaxSize())
    } else if (wide) {
        Row(Modifier.fillMaxSize().padding(12.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            player(Modifier.weight(1f).fillMaxHeight())
            Column(Modifier.width(220.dp).fillMaxHeight().verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp)) { controls() }
        }
    } else {
        Column(Modifier.fillMaxSize().padding(12.dp).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(8.dp)) {
            BoxWithConstraints(Modifier.fillMaxWidth()) {
                player(Modifier.fillMaxWidth().height(maxOf(200.dp, maxWidth * 9 / 16)))
            }
            controls()
        }
    }
}

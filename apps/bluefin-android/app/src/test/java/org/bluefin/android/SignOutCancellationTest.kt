package org.bluefin.android

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/** Real Core dispatcher/mutex boundaries with a controlled persistence seam; no device claim. */
class SignOutCancellationTest {
    private val a = Account("https://fixture.invalid", "owner-a", "token-a", "device-a")
    private val b = a.copy(userId = "owner-b", token = "token-b", deviceId = "device-b")

    private class Store(initial: CleanupState) : CleanupStore {
        @Volatile var state = initial
        @Volatile var interrupted = false
        var afterPendingWrite: (() -> Unit)? = null
        var beforeEnd: (() -> Unit)? = null
        override fun load() = if (interrupted) state.copy(pending = true) else state
        override fun begin() { interrupted = true }
        override fun write(state: CleanupState) {
            this.state = state
            if (state.pending) afterPendingWrite?.invoke()
        }
        override fun end() { beforeEnd?.invoke(); interrupted = false }
    }

    private fun loginReply() = JSONObject().put("User", JSONObject().put("Id", b.userId)).put("AccessToken", b.token)
    private fun cleanupReply() = JSONObject().put("localCleanupComplete", true).put("serverRevoked", true)
        .put("playbackReleaseComplete", true).put("cleanupResources", resourceJson(emptyList()))

    @Test fun cancellationBeforeOwnershipCannotStopReadersOfAnAdmittedLogin() = runBlocking {
        val entered = CompletableDeferred<Unit>()
        val releaseLogin = CountDownLatch(1)
        val stopped = AtomicInteger()
        val store = Store(CleanupState())
        val core = legacyProtocolFixture(store, stopReaders = { stopped.incrementAndGet(); Unit }) { op, _, _ ->
            assertEquals("login", op)
            entered.complete(Unit)
            assertTrue("The fixture must release the held login", releaseLogin.await(5, TimeUnit.SECONDS))
            loginReply()
        }
        val login = launch { core.login(b.server, b.userId, "synthetic") }
        try {
            withTimeout(5000) { entered.await() }
            // UNDISPATCHED reaches the held Core mutex before cancellation.
            val logout = launch(start = CoroutineStart.UNDISPATCHED) { core.logout(); fail("Cancelled admission returned") }
            logout.cancel()
            withTimeout(5000) { logout.join() }
            assertEquals(0, stopped.get())
            releaseLogin.countDown()
            withTimeout(5000) { login.join() }
            assertEquals(b.userId, core.account?.userId)
            assertFalse(core.cleanupPending)
            assertEquals("The newly admitted account's readers are untouched", 0, stopped.get())
        } finally {
            releaseLogin.countDown()
        }
    }

    @Test fun cancellationAfterTheDurableWriteStillJoinsOwnedReadersBeforeRetirement() = runBlocking {
        val entered = CompletableDeferred<Unit>()
        val releaseReaders = CompletableDeferred<Unit>()
        val joined = AtomicInteger()
        val nativeCalls = AtomicInteger()
        val store = Store(CleanupState(a))
        lateinit var core: CoreClient
        lateinit var logout: Job
        var returnedNormally = false
        core = legacyProtocolFixture(store, stopReaders = {
            assertNull(core.account)
            assertTrue(core.cleanupPending)
            assertEquals(a, store.load().owner)
            assertTrue(store.load().pending)
            entered.complete(Unit)
            releaseReaders.await()
            joined.incrementAndGet()
        }) { op, _, owner ->
            assertEquals("androidSignOut", op)
            assertEquals(a, owner)
            assertEquals("Native retirement must follow the owned reader join", 1, joined.get())
            nativeCalls.incrementAndGet()
            cleanupReply()
        }
        logout = launch(start = CoroutineStart.LAZY) { core.logout(); returnedNormally = true }
        store.afterPendingWrite = {
            store.afterPendingWrite = null
            // Cancel on IO after the durable state changed, before dispatcher return.
            logout.cancel()
        }
        logout.start()
        try {
            withTimeout(5000) { entered.await() }
            assertTrue(logout.isCancelled)
            assertFalse("Cancellation cannot finish the operation while its reader is still held", logout.isCompleted)
            assertEquals(0, nativeCalls.get())
            assertTrue(runCatching { core.login(b.server, b.userId, "synthetic") }.isFailure)
            releaseReaders.complete(Unit)
            withTimeout(5000) { logout.join() }
            assertEquals(1, joined.get())
            assertEquals(1, nativeCalls.get())
            assertFalse("Caller cancellation is propagated after owned cleanup", returnedNormally)
            assertFalse(core.cleanupPending)
            assertNull(store.load().owner)
        } finally {
            releaseReaders.complete(Unit)
        }
    }

    @Test fun emptyOwnerCleanupKeepsAdmissionBlockedAndNeverJoinsNewAccountReaders() = runBlocking {
        val prepared = CompletableDeferred<Unit>()
        val releasePreparation = CountDownLatch(1)
        val stopped = AtomicInteger()
        val logins = AtomicInteger()
        val store = Store(CleanupState(pending = true, report = SignOutReport(true, true, true)))
        store.beforeEnd = {
            store.beforeEnd = null
            prepared.complete(Unit)
            assertTrue("The fixture must release empty-state preparation", releasePreparation.await(5, TimeUnit.SECONDS))
        }
        val core = legacyProtocolFixture(store, stopReaders = { stopped.incrementAndGet(); Unit }) { op, _, _ ->
            assertEquals("No native retirement may target a later login", "login", op)
            logins.incrementAndGet()
            loginReply()
        }
        val logout = launch { assertTrue(core.logout().complete) }
        try {
            withTimeout(5000) { prepared.await() }
            // This login is queued on the Core mutex before preparation releases it.
            val queuedLogin = async(start = CoroutineStart.UNDISPATCHED) {
                runCatching { core.login(b.server, b.userId, "synthetic") }
            }
            releasePreparation.countDown()
            assertTrue(withTimeout(5000) { queuedLogin.await() }.isFailure)
            withTimeout(5000) { logout.join() }
            assertEquals(0, logins.get())
            assertEquals("Empty cleanup has no reader owner to join", 0, stopped.get())
            core.login(b.server, b.userId, "synthetic")
            assertEquals(b.userId, core.account?.userId)
            assertEquals(1, logins.get())
            assertEquals(0, stopped.get())
        } finally {
            releasePreparation.countDown()
        }
    }
}

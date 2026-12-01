package org.bluefin.android

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.yield
import org.junit.Assert.*
import org.junit.Test

class MeshConnectionRecoveryTest {
    private val owner = Account("https://accounts.example", "owner", "", "device", "a".repeat(64))
    private val ready = MeshWarmConnectionResult(true, false, "ready")

    private inner class Fixture(scope: CoroutineScope) {
        var current: Account? = owner
        var operation: suspend (Account) -> MeshWarmConnectionResult = { ready }
        val calls = mutableListOf<Account>()
        val confirmed = mutableListOf<Account>()
        val sleeps = Channel<Long>(Channel.UNLIMITED)
        val resume = Channel<Unit>()
        var notifications = 0
        val recovery = MeshConnectionRecovery(scope, MeshConnectionRecovery.API(
            warm = { calls += it; operation(it) },
            networkChanged = { notifications++ },
            isCurrent = { current == it },
            sleep = { sleeps.send(it); resume.receive() },
            jitter = { 1.0 },
            ready = { confirmed += it }
        ))
        fun start() { recovery.bind(owner); recovery.setForeground(true) }
    }

    @Test fun foregroundOwnsHealthChecksAndBackgroundDoesNotRetry() = runBlocking {
        val fixture = Fixture(this)
        fixture.recovery.bind(owner)
        yield()
        assertTrue(fixture.calls.isEmpty())
        fixture.recovery.setForeground(true)
        assertEquals(15_000L, fixture.sleeps.receive())
        assertEquals(1, fixture.calls.size)
        fixture.recovery.setForeground(false)
        fixture.recovery.pathChanged(true)
        yield()
        assertEquals(1, fixture.calls.size)
        assertEquals(MeshConnectionRecovery.State.IDLE, fixture.recovery.state)
        fixture.recovery.setForeground(true)
        assertEquals(15_000L, fixture.sleeps.receive())
        assertEquals(2, fixture.calls.size)
        fixture.recovery.stop()
    }

    @Test fun healthyToHealthyPathChangeNotifiesTransportAndBypassesTheHealthDelay() = runBlocking {
        val fixture = Fixture(this)
        fixture.start()
        assertEquals(15_000L, fixture.sleeps.receive())
        val before = fixture.notifications
        fixture.recovery.pathChanged(true)
        assertEquals(15_000L, fixture.sleeps.receive())
        assertEquals(2, fixture.calls.size)
        assertTrue(fixture.notifications > before)
        fixture.recovery.stop()
    }

    @Test fun internetLossWaitsAndRestorationRecoversTheSameProtectedAccount() = runBlocking {
        val fixture = Fixture(this)
        fixture.start()
        fixture.sleeps.receive()
        fixture.recovery.pathChanged(false)
        yield()
        assertEquals(MeshConnectionRecovery.State.WAITING_FOR_NETWORK, fixture.recovery.state)
        assertEquals(1, fixture.calls.size)
        fixture.recovery.pathChanged(true)
        assertEquals(15_000L, fixture.sleeps.receive())
        assertEquals(listOf(owner, owner), fixture.calls)
        fixture.recovery.stop()
    }

    @Test fun explicitTransientFailuresBackOffIndefinitelyWithABoundedDelay() = runBlocking {
        val fixture = Fixture(this)
        fixture.operation = {
            if (fixture.calls.size <= 7) MeshWarmConnectionResult(false, true, "network") else ready
        }
        fixture.start()
        for (pause in listOf(250L, 500L, 1_000L, 2_000L, 4_000L, 8_000L, 8_000L)) {
            assertEquals(pause, fixture.sleeps.receive())
            assertEquals(MeshConnectionRecovery.State.RETRYING, fixture.recovery.state)
            fixture.resume.send(Unit)
        }
        assertEquals(15_000L, fixture.sleeps.receive())
        assertEquals(8, fixture.calls.size)
        assertEquals(MeshConnectionRecovery.State.READY, fixture.recovery.state)
        fixture.recovery.stop()
    }

    @Test fun everyTypedTransientReasonRequiresTheNativeRetryFlag() = runBlocking {
        // Shared Rust maps both Network and Timeout to network; Retired maps to closed but is not retryable.
        for (reason in listOf("network", "closed", "busy", "server")) {
            val fixture = Fixture(this)
            fixture.operation = { MeshWarmConnectionResult(false, true, reason) }
            fixture.start()
            assertEquals(250L, fixture.sleeps.receive())
            assertEquals(MeshConnectionRecovery.State.RETRYING, fixture.recovery.state)
            fixture.recovery.stop()
            val refused = Fixture(this)
            refused.operation = { MeshWarmConnectionResult(false, false, reason) }
            refused.start()
            yield()
            assertEquals(MeshConnectionRecovery.State.REFUSED, refused.recovery.state)
            assertEquals(1, refused.calls.size)
            refused.recovery.stop()
        }
    }

    @Test fun authorizationAndConfigurationRefusalNeverRetryOnPathOrForegroundChanges() = runBlocking {
        for (reason in listOf("authorization", "authentication", "relay_policy", "invalid", "unknown")) {
            val fixture = Fixture(this)
            // An inconsistent future native retry flag must not make authentication retryable.
            fixture.operation = { MeshWarmConnectionResult(false, true, reason) }
            fixture.start()
            yield()
            assertEquals(MeshConnectionRecovery.State.REFUSED, fixture.recovery.state)
            fixture.recovery.pathChanged(false)
            fixture.recovery.pathChanged(true)
            fixture.recovery.setForeground(false)
            fixture.recovery.setForeground(true)
            yield()
            assertEquals(1, fixture.calls.size)
            assertTrue(fixture.confirmed.isEmpty())
            fixture.recovery.stop()
        }
    }

    @Test fun unknownNativeFailureStopsAndANewAccountGetsItsOwnRecovery() = runBlocking {
        val fixture = Fixture(this)
        fixture.operation = { error("Protected authority is unavailable") }
        fixture.start()
        yield()
        assertEquals(MeshConnectionRecovery.State.REFUSED, fixture.recovery.state)
        val replacement = owner.copy(meshSessionId = "b".repeat(64), deviceId = "replacement")
        fixture.current = replacement
        fixture.operation = { ready }
        fixture.recovery.bind(replacement)
        assertEquals(15_000L, fixture.sleeps.receive())
        assertEquals(listOf(owner, replacement), fixture.calls)
        assertEquals(listOf(replacement), fixture.confirmed)
        fixture.recovery.stop()
    }

    @Test fun lateNativeResultCannotRefuseOrRefreshAReplacementAccount() = runBlocking {
        val fixture = Fixture(this)
        val entered = CompletableDeferred<Unit>()
        val finish = CompletableDeferred<Unit>()
        fixture.operation = {
            if (it == owner) {
                entered.complete(Unit)
                withContext(NonCancellable) { finish.await() }
                MeshWarmConnectionResult(false, false, "authorization")
            } else ready
        }
        fixture.start()
        entered.await()
        val replacement = owner.copy(meshSessionId = "b".repeat(64))
        fixture.current = replacement
        fixture.recovery.bind(replacement)
        assertEquals(15_000L, fixture.sleeps.receive())
        finish.complete(Unit)
        yield()
        assertEquals(MeshConnectionRecovery.State.READY, fixture.recovery.state)
        assertEquals(listOf(replacement), fixture.confirmed)
        fixture.recovery.stop()
    }

    @Test fun backgroundAndAccountRetirementFenceAnUncooperativeNativeResult() = runBlocking {
        val fixture = Fixture(this)
        val entered = CompletableDeferred<Unit>()
        val finish = CompletableDeferred<Unit>()
        fixture.operation = {
            entered.complete(Unit)
            withContext(NonCancellable) { finish.await() }
            ready
        }
        fixture.start()
        entered.await()
        fixture.recovery.setForeground(false)
        fixture.current = null
        fixture.recovery.bind(null)
        finish.complete(Unit)
        yield()
        assertEquals(MeshConnectionRecovery.State.IDLE, fixture.recovery.state)
        assertTrue(fixture.confirmed.isEmpty())
        fixture.recovery.setForeground(true)
        yield()
        assertEquals(1, fixture.calls.size)
        fixture.recovery.stop()
    }
}

package org.bluefin.android

import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import android.content.Context
import android.content.ContextWrapper
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.UUID

/** Actual Keystore/AtomicFile/JNI checks; a protocol journey still needs a real owner. */
@RunWith(AndroidJUnit4::class)
class MeshVaultRuntimeTest {
    @Test fun independentVaultsCannotEraseANewerPreparedRequest() {
        val app = ApplicationProvider.getApplicationContext<Context>()
        val root = File(app.noBackupFilesDir, "mesh-test-" + UUID.randomUUID()).apply { mkdirs() }
        val context = object : ContextWrapper(app) { override fun getNoBackupFilesDir() = root }
        try {
            val first = MeshVault(context); val second = MeshVault(context)
            val old = first.load()
            val exact = JSONObject().put("prepared", "synthetic-exact-Finish").toString()
            val saved = second.compareAndSet(old.revision, exact, null)
            assertTrue(runCatching { first.compareAndSet(old.revision, null, null) }.isFailure)
            assertEquals(saved, MeshVault(context).load())
            val retired = second.compareAndSet(saved.revision, null, null)
            assertTrue(retired.revision > saved.revision)
            assertEquals(retired, MeshVault(context).load())
        } finally { root.deleteRecursively() }
    }

    @Test fun imageAbiRejectsOversizeAndInvalidDataWithoutWideningJson() {
        assertTrue(NativeCore.available)
        assertFalse(JSONObject(NativeCore.decodeMeshImage(ByteArray(8 * 1024 * 1024 + 1))).getBoolean("ok"))
        assertFalse(JSONObject(NativeCore.decodeMeshImage("not an image".toByteArray())).getBoolean("ok"))
        val ordinary = JSONObject().put("operation", "meshNativeInspect").put("padding", "x".repeat(65536)).toString()
        assertEquals("Request too large", JSONObject(NativeCore.invoke(ordinary)).getString("error"))
    }

    @Test fun anUnconfirmedDirectorySyncCannotDeleteAlreadyCommittedAuthority() {
        val app = ApplicationProvider.getApplicationContext<Context>()
        val root = File(app.noBackupFilesDir, "mesh-test-" + UUID.randomUUID()).apply { mkdirs() }
        val context = object : ContextWrapper(app) { override fun getNoBackupFilesDir() = root }
        try {
            val initial = MeshVault(context).compareAndSet(0, JSONObject().put("identity", "synthetic-device").toString(), null)
            val exact = JSONObject().put("prepared", "synthetic-exact-Finish").toString()
            val failing = MeshVault(context) { throw java.io.IOException("Synthetic parent sync failure") }
            assertTrue(runCatching { failing.compareAndSet(initial.revision, exact, null) }.isFailure)
            val recovered = MeshVault(context).load()
            assertEquals(initial.revision + 1, recovered.revision)
            assertEquals(exact, recovered.journal)
            assertTrue(runCatching { MeshVault(context).compareAndSet(initial.revision, null, null) }.isFailure)
        } finally { root.deleteRecursively() }
    }
}

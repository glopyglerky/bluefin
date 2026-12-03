package org.bluefin.android

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.RandomAccessFile
import java.nio.file.Files
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private enum class MeshVaultScope(val directory: String, val alias: String) {
    ACCOUNT("mesh-v1", "bluefin-mesh-v1"),
    DEVICE_LINKS("device-links-v1", "bluefin-device-links-v1"),
    INSTALLATION("mesh-installation-v1", "bluefin-mesh-installation-v1")
}

/** Device-only encrypted journal. File locking and revisions also fence stale processes. */
internal class MeshVault private constructor(context: Context, private val scope: MeshVaultScope,
    private val syncParent: (File) -> Unit) : MeshStore {
    constructor(context: Context, syncParent: (File) -> Unit = ::syncMeshDirectory) :
        this(context, MeshVaultScope.ACCOUNT, syncParent)
    private val root = File(context.noBackupFilesDir.canonicalFile, scope.directory).apply {
        val created = mkdirs()
        check(created || isDirectory) { "Protected connection directory is unavailable." }
        check(!Files.isSymbolicLink(toPath()))
        if (created) syncMeshDirectory(parentFile!!)
    }
    private val file = File(root, "journal")
    private val atomic = AtomicFile(file)
    private val lock = File(root, "journal.lock")
    private val alias = scope.alias

    private fun key(create: Boolean): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        check(create) { "Protected connection key is unavailable." }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
            init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
        }.generateKey()
    }

    private fun <T> locked(body: () -> T): T = synchronized(processLock) {
        for (path in listOf(file, File(root, "journal.bak"), File(root, "journal.new"), lock)) {
            check(!Files.isSymbolicLink(path.toPath())) { "Invalid protected connection path." }
        }
        RandomAccessFile(lock, "rw").use { handle -> handle.channel.lock().use { body() } }
    }

    override fun load(): MeshRecord = locked { read() }

    private fun read(): MeshRecord {
        if (!file.exists() && !File(root, "journal.bak").exists()) return MeshRecord()
        val bytes = atomic.openRead().use { input ->
            val out = ByteArrayOutputStream()
            val buffer = ByteArray(8192)
            while (true) {
                val count = input.read(buffer)
                if (count < 0) break
                check(out.size() + count <= MeshVaultCodec.MAX_ENVELOPE_BYTES) { "Protected connection envelope is too large." }
                out.write(buffer, 0, count)
            }
            out.toByteArray()
        }
        return MeshVaultCodec.open(String(bytes, Charsets.UTF_8), key(false), scope.alias)
    }

    override fun compareAndSet(expectedRevision: Long, journal: String?, session: String?): MeshRecord = locked {
        val current = read()
        check(current.revision == expectedRevision) { "The protected connection was changed by another operation." }
        val next = MeshRecord.parse(MeshRecord(Math.addExact(expectedRevision, 1), journal, session).json().toString())
        val encoded = MeshVaultCodec.seal(next, key(!file.exists() && !File(root, "journal.bak").exists()), scope.alias)
        val output = atomic.startWrite()
        var committed = false
        try {
            output.write(encoded.toByteArray(Charsets.UTF_8))
            // AtomicFile implementations can log a failed sync instead of
            // throwing. Require an acknowledged file sync before publishing.
            output.fd.sync()
            atomic.finishWrite(output)
            committed = true
            // AtomicFile may also log a failed rename. An acknowledged CAS must
            // load the exact encrypted revision we just published, not its predecessor.
            check(read() == next) { "Protected connection commit could not be confirmed." }
            syncParent(root)
        } catch (failure: Exception) {
            // On older Android releases failWrite deletes the base file before
            // restoring its backup. After finishWrite that backup is gone: keep
            // the committed authority if parent-directory durability is unknown.
            if (!committed) atomic.failWrite(output)
            throw failure
        }
        next
    }

    companion object {
        private val processLock = Any()
        fun deviceLinks(context: Context): MeshStore = MeshVault(context, MeshVaultScope.DEVICE_LINKS, ::syncMeshDirectory)
        fun installation(context: Context): MeshStore = MeshVault(context, MeshVaultScope.INSTALLATION, ::syncMeshDirectory)
    }
}

private fun syncMeshDirectory(root: File) {
    val fd = android.system.Os.open(root.path, android.system.OsConstants.O_RDONLY, 0)
    try { android.system.Os.fsync(fd) } finally { android.system.Os.close(fd) }
}

/** The Android Keystore supplies the key; this codec is also exercised by host tests. */
internal object MeshVaultCodec {
    const val MAX_ENVELOPE_BYTES = ((MeshRecord.MAX_BYTES + 16 + 2) / 3) * 4 + 256
    private const val defaultDomain = "bluefin-mesh-v1"
    private fun aad(domain: String): ByteArray {
        require(domain in setOf(defaultDomain, "bluefin-device-links-v1", "bluefin-mesh-installation-v1"))
        return domain.toByteArray(Charsets.UTF_8)
    }
    fun seal(record: MeshRecord, key: SecretKey, domain: String = defaultDomain): String {
        val plain = record.json().toString()
        MeshRecord.parse(plain)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, key); updateAAD(aad(domain)) }
        return JSONObject().put("version", 1).put("iv", Base64.getEncoder().encodeToString(cipher.iv))
            .put("body", Base64.getEncoder().encodeToString(cipher.doFinal(plain.toByteArray(Charsets.UTF_8)))).toString()
    }
    fun open(encoded: String, key: SecretKey, domain: String = defaultDomain): MeshRecord {
        require(encoded.toByteArray(Charsets.UTF_8).size <= MAX_ENVELOPE_BYTES)
        val value = JSONObject(encoded)
        require(value.keys().asSequence().toSet() == setOf("version", "iv", "body") && value.get("version") == 1)
        val iv = Base64.getDecoder().decode(value.getString("iv")); require(iv.size == 12)
        val body = Base64.getDecoder().decode(value.getString("body")); require(body.size <= MeshRecord.MAX_BYTES + 16)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply {
            init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, iv)); updateAAD(aad(domain))
        }
        return MeshRecord.parse(String(cipher.doFinal(body), Charsets.UTF_8))
    }
}

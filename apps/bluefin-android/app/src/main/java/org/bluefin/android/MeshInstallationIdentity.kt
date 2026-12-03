package org.bluefin.android

import org.json.JSONObject

/** App-private key custody is independent of account journals and device links. */
internal class MeshInstallationIdentity(private val store: MeshStore, private val create: () -> JSONObject) {
    fun seed(): String {
        val record = store.load()
        check(record.session == null) { "The Bluefin identity store contains unrelated account data." }
        record.journal?.let { return decode(it) }
        val seed = create().getString("deviceSeed")
        require(seed.matches(Regex("[a-f0-9]{64}")) && seed.any { it != '0' }) { "The Bluefin identity key is invalid." }
        val encoded = JSONObject().put("version", 1).put("deviceSeed", seed).toString()
        val saved = store.compareAndSet(record.revision, encoded, null)
        check(saved.journal == encoded && saved.session == null) { "The Bluefin identity key was not saved." }
        // A persistence failure never authorizes enrollment. A retry reloads any
        // committed key instead of generating or replacing another identity.
        return decode(checkNotNull(saved.journal))
    }

    private fun decode(encoded: String): String {
        require(encoded.toByteArray(Charsets.UTF_8).size <= 256) { "The Bluefin identity record is invalid." }
        val value = JSONObject(encoded)
        require(value.keys().asSequence().toSet() == setOf("version", "deviceSeed") && value.get("version") == 1)
        return value.getString("deviceSeed").also {
            require(it.matches(Regex("[a-f0-9]{64}")) && it.any { char -> char != '0' }) { "The saved Bluefin identity key is invalid." }
        }
    }
}

package org.bluefin.android

import android.content.Context
import android.os.Build
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.CredentialManager
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.CreateCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialCancellationException
import org.json.JSONObject
import java.util.Base64

/** Immutable public ceremony data. No password, device seed or signed request enters UI state. */
data class MeshPasskeyOptions(val kind: String, val rpId: String, val origin: String,
    val publicKey: String?, val username: String? = null,
    val accountBindingId: String? = null, val expectedUserHandle: String? = null) {
    companion object {
        fun parse(value: JSONObject) = MeshPasskeyOptions(value.getString("kind"),
            value.getString("rpId"), value.getString("origin"),
            value.optJSONObject("publicKey")?.toString(),
            value.optString("username").takeIf { it.isNotBlank() && it != "null" },
            value.optString("accountBindingId").takeIf { it.isNotBlank() && it != "null" },
            value.optString("expectedUserHandle").takeIf { it.isNotBlank() && it != "null" })
    }
}

internal class MeshPasskeyCancelled : Exception()
internal typealias MeshPasskeyPrompt = suspend (MeshPasskeyOptions) -> String

/** Bind Credential Manager to the app's packaged service identity, never a typed server address. */
internal object MeshPasskeyPolicy {
    fun validateRelyingParty(value: String) {
        val labels = value.split('.')
        require(value.isNotEmpty() && value.length <= 253 && labels.size >= 2 &&
            labels.last().any { it in 'a'..'z' } &&
            labels.all { it.length in 1..63 && it.matches(Regex("[a-z0-9](?:[a-z0-9-]*[a-z0-9])?")) }) {
            "This Bluefin build needs an update to use native passkeys."
        }
    }

    fun validateProfile(options: MeshPasskeyOptions, relyingParty: String) {
        validateRelyingParty(relyingParty)
        require(options.rpId == relyingParty && options.origin == "https://$relyingParty") {
            "This connection does not use this app’s Bluefin passkey identity. Update Bluefin on both devices."
        }
    }

    fun request(options: MeshPasskeyOptions, relyingParty: String): String {
        validateProfile(options, relyingParty)
        val encoded = requireNotNull(options.publicKey) { "The server returned an incomplete passkey request." }
        require(encoded.toByteArray(Charsets.UTF_8).size <= 48 * 1024)
        val key = JSONObject(encoded)
        val expected = expectedHandle(options)
        val challenge = key.optString("challenge")
        require(challenge.matches(Regex("[A-Za-z0-9_-]{22,1366}"))) { "The passkey challenge is invalid." }
        val decoded = Base64.getUrlDecoder().decode(challenge)
        require(decoded.size in 16..1024 &&
            Base64.getUrlEncoder().withoutPadding().encodeToString(decoded) == challenge) { "The passkey challenge is invalid." }
        when (options.kind) {
            "registration" -> require(key.getJSONObject("rp").getString("id") == relyingParty &&
                key.getJSONObject("user").getString("id") == expected &&
                key.getJSONObject("authenticatorSelection").getString("userVerification") == "required") {
                    "This passkey request belongs to a different Bluefin library."
                }
            "assertion" -> require(key.getString("rpId") == relyingParty && key.getString("userVerification") == "required")
            else -> error("This connection is not ready for a passkey.")
        }
        return encoded
    }
    /** Rust derives this handle from the protected journal's pinned NAS identity,
     * not an identity or handle asserted by the remote server. */
    fun expectedHandle(options: MeshPasskeyOptions): String {
        val binding = options.accountBindingId
        require(binding != null && binding.matches(Regex("[a-f0-9]{32}")) && binding.any { it != '0' }) {
            "The server returned an incomplete Bluefin account binding. Update Bluefin on both devices."
        }
        val expected = options.expectedUserHandle
        require(expected != null && expected.matches(Regex("[A-Za-z0-9_-]{22}")))
        val bytes = Base64.getUrlDecoder().decode(expected)
        require(bytes.size == 16 && Base64.getUrlEncoder().withoutPadding().encodeToString(bytes) == expected)
        return expected
    }

    fun credential(options: MeshPasskeyOptions, response: String): String {
        require(options.kind in setOf("registration", "assertion"))
        require(response.toByteArray(Charsets.UTF_8).size <= 48 * 1024) { "The passkey response is too large." }
        val value = JSONObject(response)
        require(value.getString("type") == "public-key") { "The passkey response is invalid." }
        if (options.kind == "assertion") {
            require(value.getJSONObject("response").optString("userHandle") == expectedHandle(options)) {
                "That passkey belongs to a different Bluefin library. Choose the passkey for this connection."
            }
        }
        return response
    }

}

internal class NativePasskey(private val context: Context) {
    companion object {
        fun preflight(context: Context) {
            MeshPasskeyPolicy.validateRelyingParty(context.getString(R.string.bluefin_passkey_relying_party_id))
            check(Build.VERSION.SDK_INT >= 28) { "Update your device software to use Bluefin passkeys in the app." }
        }

        fun validateProfile(context: Context, options: MeshPasskeyOptions) {
            MeshPasskeyPolicy.validateProfile(options, context.getString(R.string.bluefin_passkey_relying_party_id))
            MeshPasskeyPolicy.expectedHandle(options)
        }
    }

    suspend fun authenticate(options: MeshPasskeyOptions): String {
        preflight(context)
        val request = MeshPasskeyPolicy.request(options, context.getString(R.string.bluefin_passkey_relying_party_id))
        val manager = CredentialManager.create(context)
        try {
            val response = if (options.kind == "registration") {
                val credential = manager.createCredential(context, CreatePublicKeyCredentialRequest(request))
                check(credential is CreatePublicKeyCredentialResponse) { "Choose a Bluefin passkey to finish connecting." }
                credential.registrationResponseJson
            } else {
                val credential = manager.getCredential(context,
                    GetCredentialRequest(listOf(GetPublicKeyCredentialOption(request)))).credential
                check(credential is PublicKeyCredential) { "Choose a Bluefin passkey to finish connecting." }
                credential.authenticationResponseJson
            }
            return MeshPasskeyPolicy.credential(options, response)
        } catch (_: CreateCredentialCancellationException) {
            throw MeshPasskeyCancelled()
        } catch (_: GetCredentialCancellationException) {
            throw MeshPasskeyCancelled()
        }
    }
}

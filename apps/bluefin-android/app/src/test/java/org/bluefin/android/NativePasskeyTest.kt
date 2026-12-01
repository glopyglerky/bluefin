package org.bluefin.android

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.Base64

class NativePasskeyTest {
    private fun options(kind: String = "assertion"): MeshPasskeyOptions {
        val key = JSONObject().put("challenge", Base64.getUrlEncoder().withoutPadding().encodeToString(ByteArray(32) { 7 }))
        if (kind == "registration") {
            key.put("rp", JSONObject().put("id", "accounts.example").put("name", "Bluefin"))
                .put("authenticatorSelection", JSONObject().put("userVerification", "required"))
                .put("user", JSONObject().put("id", "yHb_gwWt1l1xeKtETfWsuA").put("name", "Current account"))
                .put("pubKeyCredParams", JSONArray().put(JSONObject().put("type", "public-key").put("alg", -7)))
        } else {
            key.put("rpId", "accounts.example").put("userVerification", "required")
        }
        return MeshPasskeyOptions(kind, "accounts.example", "https://accounts.example", key.toString(),
            accountBindingId = "1".repeat(32), expectedUserHandle = "yHb_gwWt1l1xeKtETfWsuA")
    }

    @Test fun nativeOptionsRetainTheMeshChallengeAndRelyingParty() {
        for (kind in listOf("assertion", "registration")) {
            val options = options(kind)
            assertEquals(options.publicKey, MeshPasskeyPolicy.request(options, "accounts.example"))
        }
    }

    @Test fun anotherRelyingPartyCannotOpenTheSystemPasskeySheet() {
        assertTrue(runCatching { MeshPasskeyPolicy.request(options(), "other.example") }.isFailure)
        val nested = options().let { it.copy(publicKey = JSONObject(it.publicKey!!).put("rpId", "other.example").toString()) }
        assertTrue(runCatching { MeshPasskeyPolicy.request(nested, "accounts.example") }.isFailure)
    }

    @Test fun unconfiguredOrInvalidDistributionIdentityIsRejected() {
        for (identity in listOf("", "https://accounts.example", "Accounts.example", ".accounts.example", "accounts..example", "accounts.example.", "127.0.0.1")) {
            assertTrue(identity, runCatching { MeshPasskeyPolicy.validateRelyingParty(identity) }.isFailure)
        }
    }

    @Test fun accountPasswordCannotBeRequestedForAnUnapprovedProfile() {
        for (origin in listOf("http://accounts.example", "https://other.example", "https://accounts.example@other.example",
            "https://accounts.example:444", "https://accounts.example/signin", "https://sub.accounts.example",
            "https://accounts.example:443", "https://accounts.example/")) {
            val value = options().copy(kind = "account_verification", origin = origin, publicKey = null)
            assertTrue(origin, runCatching { MeshPasskeyPolicy.validateProfile(value, "accounts.example") }.isFailure)
        }
    }

    @Test fun nativeRequestCannotWeakenUserVerification() {
        val assertion = options().let { it.copy(publicKey = JSONObject(it.publicKey!!).put("userVerification", "preferred").toString()) }
        val registration = options("registration").let {
            it.copy(publicKey = JSONObject(it.publicKey!!).put("authenticatorSelection",
                JSONObject().put("userVerification", "discouraged")).toString())
        }
        for (value in listOf(assertion, registration)) {
            assertTrue(runCatching { MeshPasskeyPolicy.request(value, "accounts.example") }.isFailure)
        }
    }

    @Test fun malformedAndOversizedChallengesAreRejectedBeforeThePrompt() {
        for (challenge in listOf("", "AQID", "AA==", "not a challenge", "A".repeat(4096))) {
            val value = options().let { it.copy(publicKey = JSONObject(it.publicKey!!).put("challenge", challenge).toString()) }
            assertTrue(runCatching { MeshPasskeyPolicy.request(value, "accounts.example") }.isFailure)
        }
    }
    @Test fun anotherNasCannotOverwriteTheOriginalPasskeyUserHandle() {
        val value = options("registration").let {
            it.copy(publicKey = JSONObject(it.publicKey!!).put("user",
                JSONObject().put("id", "AAAAAAAAAAAAAAAAAAAAAA").put("name", "Current account")).toString())
        }
        assertTrue(runCatching { MeshPasskeyPolicy.request(value, "accounts.example") }.isFailure)
    }

    @Test fun anotherNasCannotReceiveAnAssertionForTheOriginalPasskey() {
        val options = options()
        for (handle in listOf(JSONObject.NULL, "", "AAAAAAAAAAAAAAAAAAAAAA")) {
            val response = JSONObject().put("type", "public-key")
                .put("response", JSONObject().put("userHandle", handle)).toString()
            assertTrue(runCatching { MeshPasskeyPolicy.credential(options, response) }.isFailure)
        }
        val own = JSONObject().put("type", "public-key").put("response",
            JSONObject().put("userHandle", options.expectedUserHandle)).toString()
        assertEquals(own, MeshPasskeyPolicy.credential(options, own))
    }

}

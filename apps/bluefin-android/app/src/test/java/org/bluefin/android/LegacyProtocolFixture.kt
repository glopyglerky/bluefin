package org.bluefin.android

import org.json.JSONObject

/** Legacy protocol and lifecycle regressions are separate from shipped native account acceptance. */
internal fun legacyProtocolFixture(store: CleanupStore, meshStore: MeshStore? = null,
    stopReaders: suspend () -> Unit = {}, exchange: (String, JSONObject, Account?) -> JSONObject): CoreClient =
    CoreClient(store, meshStore, stopReaders, object : LegacyProtocolFixtureExchange {
        override fun invoke(operation: String, fields: JSONObject, owner: Account?): JSONObject =
            exchange(operation, fields, owner)
    })

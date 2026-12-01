"""Distribution identity consistency and malformed-input regression coverage."""
import base64
import importlib.util
import json
from pathlib import Path
import unittest

SPEC = importlib.util.spec_from_file_location(
    "native_passkeys", Path(__file__).resolve().parents[1] / "prepare-native-passkeys.py"
)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


class NativePasskeyConfigurationTests(unittest.TestCase):
    def test_one_identity_binds_all_platform_outputs(self):
        fingerprint = ":".join(f"{value:02X}" for value in range(32))
        files = MODULE.prepare({
            "rp_id": "accounts.example",
            "desktop_enabled": True,
            "mesh_relays": ["https://relay.example/"],
            "apple_app_ids": ["ABCDE12345.org.example.bluefin"],
            "android_apps": [{"package_name": "org.example.bluefin", "sha256_cert_fingerprints": [fingerprint]}],
        })
        profile = json.loads(files["native-passkeys.json"])["native_passkeys"]
        self.assertEqual(profile["origin"], "https://accounts.example")
        self.assertEqual(profile["android_origins"], [
            "android:apk-key-hash:" + base64.urlsafe_b64encode(bytes(range(32))).decode().rstrip("=")
        ])
        self.assertEqual(json.loads(files["apple-app-site-association"]),
                         {"webcredentials": {"apps": ["ABCDE12345.org.example.bluefin"]}})
        self.assertEqual(json.loads(files["assetlinks.json"])[0]["target"]["sha256_cert_fingerprints"], [fingerprint])
        self.assertEqual(files["BluefinPasskeys.xcconfig"], b"BLUEFIN_PASSKEY_RP_ID = accounts.example\n")
        self.assertEqual(files["android-passkeys.properties"], b"bluefinPasskeyRelyingPartyId=accounts.example\n")
        self.assertIn(b"BLUEFIN_PASSKEY_RP_ID=accounts.example\n", files["desktop-passkeys.env"])
        self.assertIn(b"BLUEFIN_MESH_POLICY_JSON=", files["desktop-passkeys.env"])
        self.assertEqual(json.loads(files["desktop-mesh-policy.json"]),
                         {"version": 1, "enabled": True, "relays": ["https://relay.example/"]})

    def test_desktop_identity_needs_explicit_platform_enablement_and_matches_server_origin(self):
        files = MODULE.prepare({"rp_id": "accounts.example", "desktop_enabled": True,
                                "mesh_relays": ["https://relay.example/"]})
        self.assertIn(b"BLUEFIN_PASSKEY_RP_ID=accounts.example\n", files["desktop-passkeys.env"])
        self.assertIn(b"BLUEFIN_MESH_POLICY_JSON=", files["desktop-passkeys.env"])
        self.assertEqual(json.loads(files["desktop-mesh-policy.json"]),
                         {"version": 1, "enabled": True, "relays": ["https://relay.example/"]})
        profile = json.loads(files["native-passkeys.json"])["native_passkeys"]
        self.assertEqual(profile["rp_id"], "accounts.example")
        self.assertEqual(profile["origin"], "https://accounts.example")
        self.assertEqual(json.loads(files["apple-app-site-association"])["webcredentials"]["apps"], [])
        for enabled in ["true", 1, None, False]:
            with self.subTest(enabled=enabled), self.assertRaises(ValueError):
                MODULE.prepare({"rp_id": "accounts.example", "desktop_enabled": enabled})

    def test_desktop_packaging_cannot_emit_a_missing_empty_or_unapproved_policy(self):
        for relays in [None, [], ["http://relay.example/"], ["https://user@relay.example/"],
                       ["https://relay.example/path"], ["https://relay.example/?hint=1"],
                       ["https://relay.example/#hint"], ["https://Relay.example/"],
                       ["https://relay.example:443/"], ["https://relay.example/"] * 2,
                       ["https://a.example/", "https://b.example/", "https://c.example/"],
                       ["https://relay.example/'\\nINJECTED=1"]]:
            with self.subTest(relays=relays), self.assertRaises(ValueError):
                MODULE.prepare({"rp_id": "accounts.example", "desktop_enabled": True,
                                "mesh_relays": relays})
        non_desktop = MODULE.prepare({"rp_id": "accounts.example",
                                      "apple_app_ids": ["ABCDE12345.org.example.bluefin"]})
        self.assertNotIn("desktop-passkeys.env", non_desktop)
        self.assertNotIn("desktop-mesh-policy.json", non_desktop)

    def test_rp_cannot_inject_a_route_wildcard_or_build_setting(self):
        for value in ["", "https://accounts.example", "*.example", "accounts.example.", "Accounts.example",
                      "localhost", "127.0.0.1", "accounts.example:443", "a..example", "-a.example",
                      "a-.example", "a/another.example", "user@accounts.example",
                      "accounts.example\nCODE_SIGNING_ALLOWED=NO", "$(DOMAIN)", "a." + "b" * 64]:
            with self.subTest(value=value), self.assertRaises(ValueError):
                MODULE.prepare({"rp_id": value, "apple_app_ids": ["ABCDE12345.org.example.bluefin"]})

    def test_app_associations_require_exact_identities(self):
        cases = [
            {"apple_app_ids": ["ABCDE12345.*"]},
            {"apple_app_ids": ["org.example.bluefin"]},
            {"apple_app_ids": ["ABCDE12345.org.example.bluefin"] * 2},
            {"android_apps": [{"package_name": "*", "sha256_cert_fingerprints": ["AA:" * 31 + "AA"]}]},
            {"android_apps": [{"package_name": "org.example.bluefin", "sha256_cert_fingerprints": ["00:" * 31 + "00"]}]},
            {"android_apps": [{"package_name": "org.example.bluefin", "sha256_cert_fingerprints": ["aa:" * 31 + "aa"]}]},
            {"apple_app_ids": [], "android_apps": []},
            {"apple_app_ids": "ABCDE12345.org.example.bluefin"},
            {"apple_app_ids": ["ABCDE12345.org.example.bluefin"], "origin": "https://other.example"},
        ]
        for fields in cases:
            with self.subTest(fields=fields), self.assertRaises(ValueError):
                MODULE.prepare({"rp_id": "accounts.example", **fields})

    def test_duplicate_json_keys_are_rejected(self):
        with self.assertRaises(ValueError):
            json.loads('{"rp_id":"first.example","rp_id":"second.example"}', object_pairs_hook=MODULE.unique_object)


if __name__ == "__main__":
    unittest.main()

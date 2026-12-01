#!/usr/bin/env python3
"""Prepare one native Bluefin passkey identity for app packaging and HTTPS association."""
from __future__ import annotations

import argparse
import base64
import ipaddress
import json
import re
from pathlib import Path
from urllib.parse import urlsplit


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def canonical_rp(value: object) -> str:
    require(isinstance(value, str), "rp_id must be a domain name")
    require(3 <= len(value) <= 253 and value == value.lower(), "rp_id must be a lowercase ASCII domain")
    labels = value.split(".")
    require(len(labels) >= 2 and all(
        re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", label) for label in labels
    ), "rp_id must be a domain without a scheme, port, path, wildcard or trailing dot")
    require(any("a" <= char <= "z" for char in labels[-1]), "rp_id must not be an IP address or numeric suffix")
    try:
        ipaddress.ip_address(value)
    except ValueError:
        pass
    else:
        raise ValueError("rp_id must not be an IP address")
    return value


def approved_relays(value: object) -> list[str]:
    require(isinstance(value, list) and 1 <= len(value) <= 2,
            "Desktop Connect requires one or two administrator-approved relay URLs")
    result: list[str] = []
    for relay in value:
        require(isinstance(relay, str) and relay.isascii() and 1 <= len(relay) <= 256,
                "Relay URL must be bounded ASCII")
        parsed = urlsplit(relay)
        require(parsed.scheme == "https" and parsed.path == "/" and not parsed.query
                and not parsed.fragment and parsed.username is None and parsed.password is None,
                "Use a canonical HTTPS relay origin with a trailing slash")
        host = parsed.hostname
        require(bool(host), "Relay URL needs a host")
        try:
            address = ipaddress.ip_address(host)
        except ValueError:
            canonical_rp(host[:-1] if host.endswith(".") else host)
            display = host
        else:
            require(str(address) == host, "Relay IP address must be canonical")
            display = "[" + host + "]" if address.version == 6 else host
        port = parsed.port
        require(port is None or (1 <= port <= 65535 and port != 443),
                "Relay port must be canonical")
        normalized = "https://" + display + (":" + str(port) if port is not None else "") + "/"
        require(normalized == relay, "Relay URL must be canonical")
        require(relay not in result, "Duplicate approved relay")
        result.append(relay)
    return sorted(result)


def unique_object(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result: dict[str, object] = {}
    for key, value in pairs:
        require(key not in result, "Duplicate configuration key: " + key)
        result[key] = value
    return result


def prepare(config: object) -> dict[str, bytes]:
    require(isinstance(config, dict), "Configuration must be an object")
    require(set(config) <= {"rp_id", "apple_app_ids", "android_apps", "desktop_enabled", "mesh_relays"}, "Unknown configuration field")
    rp = canonical_rp(config.get("rp_id"))
    apple = config.get("apple_app_ids", [])
    android = config.get("android_apps", [])
    desktop = config.get("desktop_enabled", False)
    require(isinstance(desktop, bool), "desktop_enabled must be a boolean")
    require(desktop or "mesh_relays" not in config, "mesh_relays requires desktop_enabled")
    relays = approved_relays(config.get("mesh_relays")) if desktop else []
    require(isinstance(apple, list) and len(apple) <= 16, "apple_app_ids must have at most 16 entries")
    require(isinstance(android, list) and len(android) <= 8, "android_apps must have at most 8 entries")
    require(bool(apple or android or desktop), "Enable at least one application platform")
    require(all(isinstance(app, str) and re.fullmatch(
        r"[A-Z0-9]{10}\.[A-Za-z0-9][A-Za-z0-9-]*(?:\.[A-Za-z0-9][A-Za-z0-9-]*)+", app
    ) for app in apple), "Use exact Apple application-identifier values; wildcards are forbidden")
    require(len(set(apple)) == len(apple), "Duplicate Apple app identity")
    links: list[dict[str, object]] = []
    origins: set[str] = set()
    packages: set[str] = set()
    for app in android:
        require(isinstance(app, dict) and set(app) == {"package_name", "sha256_cert_fingerprints"},
                "Android entries require package_name and sha256_cert_fingerprints")
        package = app["package_name"]
        require(isinstance(package, str) and re.fullmatch(
            r"[A-Za-z][A-Za-z0-9_]*(?:\.[A-Za-z][A-Za-z0-9_]*)+", package
        ), "Invalid Android package name")
        require(package not in packages, "Duplicate Android package")
        packages.add(package)
        fingerprints = app["sha256_cert_fingerprints"]
        require(isinstance(fingerprints, list) and 1 <= len(fingerprints) <= 8,
                "Each Android package requires 1 through 8 actual signing fingerprints")
        require(all(isinstance(value, str) and re.fullmatch(r"(?:[0-9A-F]{2}:){31}[0-9A-F]{2}", value)
                    for value in fingerprints), "Use canonical uppercase SHA-256 certificate fingerprints")
        require(len(set(fingerprints)) == len(fingerprints), "Duplicate signing fingerprint")
        for fingerprint in fingerprints:
            digest = bytes.fromhex(fingerprint.replace(":", ""))
            require(any(digest), "An all-zero signing fingerprint is not a certificate identity")
            origins.add("android:apk-key-hash:" + base64.urlsafe_b64encode(digest).decode().rstrip("="))
        links.append({
            "relation": ["delegate_permission/common.get_login_creds"],
            "target": {"namespace": "android_app", "package_name": package,
                       "sha256_cert_fingerprints": sorted(fingerprints)},
        })
    require(len(origins) <= 8, "The server profile permits at most eight Android signing origins")

    def encoded(value: object) -> bytes:
        return (json.dumps(value, sort_keys=True, indent=2) + "\n").encode()

    files = {
        "apple-app-site-association": encoded({"webcredentials": {"apps": sorted(apple)}}),
        "assetlinks.json": encoded(sorted(links, key=lambda item: item["target"]["package_name"])),
        "native-passkeys.json": encoded({"native_passkeys": {
            "rp_id": rp, "origin": "https://" + rp, "android_origins": sorted(origins),
        }}),
        "BluefinPasskeys.xcconfig": ("BLUEFIN_PASSKEY_RP_ID = " + rp + "\n").encode(),
        "android-passkeys.properties": ("bluefinPasskeyRelyingPartyId=" + rp + "\n").encode(),
    }
    if desktop:
        policy = {"version": 1, "enabled": True, "relays": relays}
        files["desktop-mesh-policy.json"] = encoded(policy)
        compact = json.dumps(policy, sort_keys=True, separators=(",", ":"))
        files["desktop-passkeys.env"] = (
            "BLUEFIN_PASSKEY_RP_ID=" + rp + "\n"
            + "BLUEFIN_MESH_POLICY_JSON='" + compact + "'\n"
        ).encode()
    return files


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("configuration", type=Path)
    parser.add_argument("output", type=Path, help="Fresh directory outside the source checkout")
    args = parser.parse_args()
    with args.configuration.open("rb") as stream:
        raw = stream.read(32 * 1024 + 1)
    require(len(raw) <= 32 * 1024, "Configuration exceeds 32 KiB")
    files = prepare(json.loads(raw, object_pairs_hook=unique_object))
    source = Path(__file__).resolve().parents[1]
    output = args.output.resolve()
    require(output.is_absolute() and not output.is_relative_to(source), "Keep distribution identity outside source")
    require(output.parent.is_dir(), "Output parent must already exist")
    output.mkdir(mode=0o700, exist_ok=False)
    for name, content in files.items():
        with (output / name).open("xb") as stream:
            stream.write(content)
    print("Prepared native passkey identity and association files in " + str(output))
    print("Publish the two association files at the RP's HTTPS /.well-known/ paths before signing the apps.")


if __name__ == "__main__":
    main()

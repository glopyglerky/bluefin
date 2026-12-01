# Standard LAN discovery dependencies

The server uses mdns-sd 0.22.0 for standard DNS-SD publication and its
socket-pktinfo 0.4.2 dependency for packet interface metadata. These are
server dependencies; the native client dependency inventories are unchanged.

The original crate archives were verified against the exact checksums in
Cargo.lock. [DNS-SD-SOURCES.json](DNS-SD-SOURCES.json) records the source URLs,
upstream commits, archive checksums and hashes of the original license files.
No upstream source has been modified.

| Component | License declaration | Original notices |
| --- | --- | --- |
| mdns-sd 0.22.0 | Apache-2.0 OR MIT | [Apache](licenses/mdns-sd-0.22.0-LICENSE-APACHE.txt), [MIT](licenses/mdns-sd-0.22.0-LICENSE-MIT.txt) |
| socket-pktinfo 0.4.2 | MIT | [MIT](licenses/socket-pktinfo-0.4.2-LICENSE.txt) |

Preserve this notice, the source manifest and these original license files
alongside a conveyed server binary. Include the exact locked packages in
the complete corresponding-source closure described by
[MPL-NOTICE.md](MPL-NOTICE.md#complete-server-source-delivery).
The repository's existing license allowlist already admits both licenses.

The application disables upstream logging and automatic address expansion.
The server network settings select the interfaces used for publication.
Discovery provides public routing hints; library access still requires the
normal invitation, pinned identity and account authorization.

## Upstream references

- [mdns-sd source](https://github.com/keepsimple1/mdns-sd/tree/1de5aaf636d8d951d6a70ce195e961bfaa8622df)
- [ServiceDaemon API](https://docs.rs/mdns-sd/0.22.0/mdns_sd/struct.ServiceDaemon.html)
- [ServiceInfo interface selection](https://docs.rs/mdns-sd/0.22.0/mdns_sd/struct.ServiceInfo.html#method.set_interfaces)
- [socket-pktinfo source](https://github.com/pixsper/socket-pktinfo/tree/c6e67877f079411bb1de395b2843a12ddc6f555b)

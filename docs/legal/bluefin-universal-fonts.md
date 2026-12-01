# Universal bundled font notices

Reviewed 2026-11-30. Universal pins `eframe 0.33.3` with its `default_fonts`
feature. The selected `epaint_default_fonts 0.33.3` archive embeds four unchanged
font files. Its package license expression is
`(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0`.

The exact-package exception in `deny.toml` permits the two font licenses for
`epaint_default_fonts@0.33.3`. It does not add either license to the general
allowlist, relicense the fonts under GPL, or make a compatibility claim for
modified fonts or unrelated dependencies. The fonts remain separate works
under their original licenses while accompanying the GPL-3.0-only application.

The [SIL OFL FAQ](https://openfontlicense.org/ofl-faq/), sections 1.2-1.4 and
1.20, permits font bundling with applications while retaining the copyright and
license. The [Ubuntu Font Licence](https://canonical.com/legal/font-licence)
permits bundling and redistribution subject to its copyright and license
conditions. The included Hack notice also preserves its Bitstream Vera terms,
reserved names and DejaVu public-domain statement. No font is modified, renamed,
sold separately, or represented as covered by the application's GPL license.

## Retained texts and delivery

`apps/bluefin-universal/assets/legal/font-notices.txt` includes the original
package MIT license and every original font license text. The source texts are
copied byte-for-byte from the exact archive or pinned upstream revision; their
byte ranges and SHA-256 digests are recorded in the adjacent
`font-notices-provenance.json`. Noto and Ubuntu copyright/trademark statements
come from the name tables in the actual archived font files. Hack and
emoji-icon copyright statements are also present in their original license
texts.

| Font | Original rights and notice |
| --- | --- |
| Hack Regular | Source Foundry Authors, 2018; Bitstream, 2003; MIT, Bitstream Vera terms and DejaVu public-domain statement |
| Noto Emoji Regular | Google Inc., 2013; SIL OFL 1.1; Noto trademark notice |
| Ubuntu Light | Canonical Ltd., 2011; Ubuntu Font Licence 1.0; Ubuntu and Canonical trademark notice |
| emoji-icon-font | John Slegers, 2014; MIT |

The notice text is compiled into the UI. Open **Account > Font licenses** to
read or select it without a server connection. The browser DOM UI also shows
the same escaped text on the connection page and in Account. The notices do
not fetch text, fonts, or personal data from a network service.

## Source binding

- Published archive: `epaint_default_fonts-0.33.3.crate`.
- Archive SHA-256: `5c4fbe202b6578d3d56428fa185cdf114a05e49da05f477b3c7f0fbb221f1862`.
- Upstream Git revision, from the archive's `.cargo_vcs_info.json`:
  `44cdd653e2317d300fb8a6c9c36b03f23991e803`, path `crates/epaint_default_fonts`.
- [Pinned upstream source](https://github.com/emilk/egui/tree/44cdd653e2317d300fb8a6c9c36b03f23991e803/crates/epaint_default_fonts).
- [Pinned package MIT license](https://github.com/emilk/egui/blob/44cdd653e2317d300fb8a6c9c36b03f23991e803/LICENSE-MIT).

All font hashes and the extraction records are in the provenance JSON. Updating
the package or font bytes requires reviewing those records and this exact
exception again. The separate parser maintenance decision and its removal
criteria are in [security dependency decisions](../bluefin/security-dependency-decisions.md).

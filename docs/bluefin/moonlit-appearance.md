# Bluefin moonlit appearance

Bluefin uses navy, silver, and periwinkle for its interface.

## Palette

| Role | Light | Dark |
| --- | --- | --- |
| Background and panels | `#CCD0D3` | `#061727` |
| Text | `#061727` | `#CCD0D3` |
| Periwinkle accent and primary fill | `#8289A5` | `#8289A5` |
| Text on periwinkle | `#061727` | `#061727` |

Use navy for small labels on silver. Use periwinkle for accents and fills with navy labels. Settings forms use the adaptive background for both the page and its rows. Bluefin's mark is a curved fin above two waves.

## Client coverage

- Universal web and connection pages follow the system light/dark preference.
- Native Rust desktop registers both palettes without forcing a theme. This client uses flat colors without engraving.
- Apple main clients retain their existing appearance setting. Shared backgrounds, buttons, sign-in mark, and generated platform assets use the palette. iOS includes light and dark app-icon variants.
- Watch retains its existing dark presentation. Full-color widgets use the matching light/dark palette and preserve system rendering in other modes.
- Android and Android TV follow the system preference. Vector resources and native window colors have matching variants.
- Browser TV, Tizen, and webOS use light/dark CSS. Vega uses its existing React Native system-color hook.
- Roku offers Light and Dark in its Appearance menu.

## Historical verification of the original palette on 2026-11-26

- Existing progressive web and packaging suites: 46 passed, zero failed.
- JavaScript syntax check and Git whitespace checks passed.
- All changed Swift sources parsed. Shared style and native mark typechecked at iOS 15 and tvOS 15.
- Watch background APIs typechecked at the project's watchOS 26 minimum. Widget views and supporting files typechecked at the project's iOS 26 minimum.
- Both native icon generators completed successfully. Original fin and wave coordinates were retained. Generated asset catalogs parsed successfully.
- Nine Android/Roku XML resources parsed. Material3 color parameters were checked against the pinned 1.3.2 source.
- Rust theme module passed rustfmt checking; the edited UI file parsed through rustfmt.

Full application builds, installed-device acceptance, and browser rendering are not qualified by these checks. Available local browser launchers had no installed browser binary. The native Rust compile was not run because the existing Cargo source cache target was unavailable. The supplied visual concept illustrates the intended appearance.

Source base: `45ead646a880996e89f6869c18724ac2e8e943b6`. This theme work is isolated on `work/bluefin-moonlit-theme-20261126`.

## Music and materials update

The subsequent [music playback and materials update](music-playback-and-materials.md) removes the repeating line texture, adopts public Liquid Glass controls on supported Apple systems, and adds media-clock lyric rendering. Its release qualification is separate from the initial palette checks above.

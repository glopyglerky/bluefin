# YouTube catalog browsing on TV

Common web TV clients, Roku and Vega browse public channels, handles and playlists through the existing anonymous GET /Bluefin/Public/YouTube/Catalog/{kind}/{id} service. The optional cursor is a 32-character lowercase hexadecimal value issued by the service. Each page has schema version 1, the exact canonical source, availability, at most twenty title/selection/eligibility records, and an optional next cursor.

The service executes the shared Rust YouTube contract and official metadata checks. TV clients validate the source echo, exact video URL, bounded title, every eligibility identity and its freshness. These records authorize metadata presentation only. Common web TV and Vega use their existing official URL handoff; Roku presents the exact official video or source link for another device. No TV adapter extracts media, downloads YouTube audio/video, bypasses ads, or claims an unsupported embedded player.

## Sources and paging

A saved YouTube descriptor appears in Libraries & sources. Its Browse action opens checked catalog records rather than treating the channel as a playable file. A separate manual channel/handle/playlist control supports browsing without saving a source. Both paths require the Free libraries master switch; saved descriptors also require their source switch and current content country.

Active windows retain at most four twenty-row pages. Provider order and duplicate playlist occurrences are preserved. Known cursor markers retain actual row offsets. Re-fetching an older page keeps the originally discovered continuation chain because the service can issue a fresh token for the same page. A changed row count requires an explicit refresh. A single load follows at most five empty continuation pages, then presents retry and refresh. Expired cursors remain a visible provider state.

Native list or remote focus reaching the end loads the next page. Earlier-page controls recover evicted rows. The browser adapter also observes the next-page sentinel. Roku restores the selected source with a fresh read when returning through navigation history.

## Authority and lifecycle

No Bluefin server address, token, cookie, API key, user identifier or private media grant is included in the catalog GET. Package staging supplies a single HTTPS public-service origin; the checked-in configuration remains unbound. Requests use the existing anonymous network ownership and are fenced by account identity, source/master/country changes, view cancellation and response size. The body limit is 64 KiB and the deadline is thirty seconds.

A public URL handoff is an explicit user action. Web TV rechecks the selected source and account after stopping a previous playback owner, so a settings/account change during cleanup cannot open an obsolete selection. Vega retires the catalog view on background transition. Roku’s Task carries only public settings and the selected metadata identity.

## Qualification

The source includes eleven additional Vega wire/window/client regressions and six web TV tests for bundle parity, anonymous requests, cancellation, unavailable service states and handoff races. Existing SDK compilation and package/runtime gates must run against the exact integrated source. These authored tests and source inspection do not establish device playback or provider availability. A missing operator YouTube API configuration is reported as unavailable, never converted to invented titles or URL-only playback eligibility.

The web and Vega packages contain byte-identical copies of the small wire/window adapter because the Vega package closure does not include its sibling web directory. A source regression enforces their parity. Provider fetching and official eligibility remain in the shared Rust service.

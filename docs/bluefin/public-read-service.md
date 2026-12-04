# Anonymous public reads

POST /Bluefin/Public/v1/read executes the same portable Rust contracts used by
the native and WASM clients. Roku and Vega packages may receive the service
origin from deployment configuration. The source tree contains no deployment
hostname, and users do not need a personal server or an account to use it.

The JSON request is at most 16 KiB. Supported operations are freeLibrarySources,
freeLibraryBrowse, freeLibraryPlan, externalSourceInspect, externalSourceBrowse,
externalSourcePlan, publicSportsScoreboard, publicSportsTeams, publicSportsEvent,
publicSportsStandings, publicLiveChannels, publicLiveChannel,
publicLiveDirectoryBrowse, publicLiveDirectoryPlan and publicLiveGuide.
Their existing source, country, cursor, item and permission contracts apply.
The HTTP boundary rejects unknown fields, native relay/platform decorations,
credential-bearing headers, query parameters and compressed request bodies.

A response is at most 2 MiB. The route owns no account/session manager, user
library, media proxy, pairing or playback lease. An operator's existing network
access policy still applies. Admission permits eight active reads, 120 reads
per resolved client per minute and 480 per service per minute. Only the existing
trusted-proxy policy can resolve a forwarded address. Rate rejection returns
429 and Retry-After. Input has a five-second deadline. Providers have twenty
seconds, with thirty-five seconds for public directory and guide requests.
Dropping the request drops its provider future and concurrency permit.

Provider work uses the existing shared Rust parsers and source capabilities.
Anonymous transports disable environment proxies, redirects and cookies, and
pin the full DNS answer set only after every address is verified public.
Source restrictions, exact item identities, publisher retry delays, bounded
caches and explicit country selection remain in force. A provider failure is
an error, never a fabricated empty catalog or playable item.

A publicLiveGuide request takes one to forty exact public channel IDs. It returns
programme titles, UTC start and end times, and publisher descriptions where
available. Clients convert times for display. A provider outage is identified
by unavailableChannelIds. Local tuner IDs and account fields belong to the
connected guide and are rejected at this endpoint.

For packaged offline browsing, bluefin-catalog's reviewed_seed_catalog example
exports deterministic source definitions, reviewed pages, complete bundled
audiobook chapters and exact reviewed plans. It performs no network access.
The manifest carries source and item country restrictions; clients must still
enforce their current master/source switches, country and removals before
showing or playing a record. It does not cache arbitrary remote catalogs or
make a failed live Sports request look successful.

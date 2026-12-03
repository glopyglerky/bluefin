# Concurrent cold-cache image publication

Status: atomic publication is implemented in current server source. Historical
benchmark failures remain retained evidence; fresh HTTP qualification is pending.

The `gates/bench/runs/noisy-preview` recording contains HTTP 200 `image/jpeg`
responses with zero bytes under concurrent cold requests. Its exact interleaving
was not traced. Retain those failures; serializing benchmark requests is only a
mitigation and does not establish server correctness.

## Current implementation

Commit `4bacbe20464a6855a64a187fe4ad853289f9bce5` fixed publication in the
production encoder. `ImageProcessor::encode_to_cache` delegates to
`ImageCrateEncoder::encode_image`; its blocking encode calls `write_encoded`.
The encoder finishes bytes in memory before `atomic_write_media` creates a unique
sibling with `create_new`, writes and syncs it, and renames it to the final path.
Failed writes or renames remove the temporary and preserve the previous target.
Competing writers use separate temporaries. Cache keys, version, formats, quality,
encoding limits and the helper's existing permission handling are preserved.

`ImageProcessor` additionally coordinates concurrent misses per cache key. Cache
readers need not acquire that lock because published files are complete. The
production `StdFileMeta::cache_exists` rejects empty and non-file cache entries on
both initial lookup and the lookup after waiting for a writer. A normal request
therefore regenerates a legacy zero-byte entry through the same atomic writer.
It leaves an unusable entry in place if regeneration fails and serves the original,
so later requests can retry. Original-file existence and passthrough are unchanged.
Nonempty corrupt images are outside this length check's recovery scope.

## Verification and remaining acceptance

Existing `an_encode_appears_at_its_path_only_complete` checks JPEG, PNG and WebP
visibility and decoding. Existing per-key concurrency tests cover encoding,
failure and request cancellation. File-helper tests cover permission preservation,
write failure, rename failure and temporary cleanup.
`normal_request_repairs_empty_cache_and_reuses_valid_hit` exercises a normal
production-encoder request for each format, seeds a legacy empty entry, verifies
repair and decoding, and checks subsequent hit bytes and modification time.

These source and authored-test observations do not establish a new executed pass.
Run focused checks through the shared NAS Forge owner. Before closing runtime
acceptance, use a disposable fixture and fresh cache for concurrent GETs of the
same poster and resize options, recording status, type, bytes and decode success.
Do not use a live library or suppress zero-byte failures.

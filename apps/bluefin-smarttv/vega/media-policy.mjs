import {publicURL} from "./public-client.mjs";

// Every media subrequest stays inside the exact opaque admission grant.
export function grantResource(root, candidate) {
  const pattern = /^(https:\/\/[a-z0-9.-]+(?::[0-9]+)?(?:\/[a-z0-9._~-]+)*\/Bluefin\/TV\/v1\/media\/[a-f0-9]{64}\/)[0-9]+$/i;
  const match = pattern.exec(root);
  if (!match || typeof candidate !== 'string' || !candidate.startsWith(match[1]) || !/^[0-9]+$/.test(candidate.slice(match[1].length))) throw Error('Invalid media capability');
  return candidate;
}

// Public playback has its own fixed broadcaster roots; account grants stay unchanged.
export function publicResource(root, candidate) {
  if (!/^https:\/\/streams\.prd\.commavservices\.eu\/live\/(ebs|ebsplus)\/index\.m3u8$/.test(root)) throw Error('Invalid public channel');
  const url = new URL(candidate);
  if (url.protocol !== 'https:' || url.hostname !== 'streams.prd.commavservices.eu' || url.port || url.username || url.password || url.search || url.hash) throw Error('Invalid public media resource');
  return url.href;
}

// This playback path admits clear HLS only. A METHOD substring in another
// attribute, duplicate METHOD, NONE-prefix value or key URI never disables DRM.
export function clearManifest(text) {
  for (const line of text.split(/\r?\n/)) {
    const trimmed=line.trim();
    if (/^#EXT-X-(SESSION-)?KEY:/.test(trimmed) && trimmed.slice(trimmed.indexOf(':')+1)!=='METHOD=NONE') {
      throw Error('Encrypted media unavailable');
    }
  }
  return text;
}

// The root is the exact freshly admitted public-library plan. HLS children stay
// inside that HTTPS origin, without credentials or redirects. Ordinary broadcaster
// query parameters are retained; the common public URL guard rejects credential keys.
export function publicLibraryResource(root,candidate){
  const base=publicURL(root),url=publicURL(candidate);
  if(!/\.m3u8$/i.test(base.pathname))throw Error('Invalid public HLS resource');
  if(url.origin!==base.origin)throw Error('Public HLS left its admitted origin');
  return url.href;
}

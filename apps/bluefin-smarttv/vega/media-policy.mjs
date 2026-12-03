import {publicURL} from "./public-client.mjs";

// Every media subrequest stays inside the exact opaque admission grant.
export function grantResource(root, candidate) {
  const literal=value=>typeof value==='string'&&value.length>0&&value.length<=8192&&!/[^\x21-\x7e]|[%\\]/.test(value);
  const resourceNumber=value=>/^(0|[1-9][0-9]{0,9})$/.test(value)&&Number(value)<=4294967295;
  if(!literal(root)||!literal(candidate))throw Error('Invalid native PQ media capability');
  // Capabilities have a literal grammar. Do not let URL resolution erase dot
  // segments, percent escapes or backslashes before checking the captured lease.
  const pattern=/^(http:\/\/127\.0\.0\.1:([0-9]{1,5}))(\/[a-f0-9]{64})(\/Bluefin\/TV\/v1\/media\/[a-f0-9]{64}\/)([0-9]+)$/;
  const match=pattern.exec(root);
  if(!match||Number(match[2])<1||Number(match[2])>65535||String(Number(match[2]))!==match[2]||!resourceNumber(match[5]))throw Error('Invalid native PQ media capability');
  const prefix=match[3]+match[4];
  // The NAS rewrites HLS children to the exact same TV lease. Its absolute
  // path is mapped into this decoder's process capability, never fetched as-is.
  const captured=[match[1]+prefix,prefix,match[4]].find(value=>candidate.startsWith(value));
  const id=captured?candidate.slice(captured.length):candidate;
  if(!resourceNumber(id))throw Error('Media left its captured TV lease');
  return match[1]+prefix+id;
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

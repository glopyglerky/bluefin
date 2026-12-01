import {test} from 'node:test';
import assert from 'node:assert/strict';
import {grantResource,publicResource,publicLibraryResource} from './media-policy.mjs';
const root='https://fixture.invalid/Bluefin/TV/v1/media/'+'a'.repeat(64)+'/0';
test('adaptive manifests and segments must use the same exact grant',() => {
 assert.equal(grantResource(root,root.slice(0,-1)+'123'),root.slice(0,-1)+'123');
 for(const uri of [root+'?token=secret',root.replace('a'.repeat(64),'b'.repeat(64)),root.replace('fixture.invalid','foreign.invalid'),root+'/../1',root+'#x','https://user:pass@fixture.invalid/','file:///tmp/media','1']) assert.throws(() => grantResource(root,uri));
});

test('public broadcaster media never shares the account capability policy',()=>{
 const source='https://streams.prd.commavservices.eu/live/ebs/index.m3u8';
 for(const path of ['/live/ebs/index.m3u8','/live/ebs/480p/segment.m4s','/live/ebs/audio/segment.m4s']){
  const uri='https://streams.prd.commavservices.eu'+path;assert.equal(publicResource(source,uri),uri);assert.throws(()=>grantResource(root,uri));
 }
 for(const uri of [source+'?token=secret',source+'#fragment',source.replace('commavservices.eu','example.invalid'),source.replace('https:','http:'),'https://user:pass@streams.prd.commavservices.eu/live/ebs/index.m3u8'])assert.throws(()=>publicResource(source,uri));
 assert.throws(()=>publicResource(root,source));assert.throws(()=>publicResource(source.replace('/ebs/','/other/'),source));
});

test('clear HLS rejects hidden duplicate or NONE-prefix key methods', async () => {
  const {clearManifest}=await import('./media-policy.mjs');
  assert.equal(clearManifest('#EXTM3U\n#EXT-X-KEY:METHOD=NONE\nsegment.m4s'),'#EXTM3U\n#EXT-X-KEY:METHOD=NONE\nsegment.m4s');
  for(const line of ['METHOD=AES-128,X=METHOD=NONE','METHOD=NONE,METHOD=AES-128','METHOD=NONEOTHER','METHOD="NONE"','METHOD=NONE,URI="https://example.test/key"']){
    assert.throws(()=>clearManifest('#EXTM3U\n#EXT-X-KEY:'+line));
  }
});

test('public library HLS stays inside its exact admitted origin and excludes credentials',()=>{
  const root='https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8';
  for(const path of ['x36xhzz.m3u8','url_0/193039199_mp4_h264_aac_hd_7.m3u8','url_0/segment_0.ts?format=ts']){
    const uri='https://test-streams.mux.dev/x36xhzz/'+path;assert.equal(publicLibraryResource(root,uri),uri);
  }
  assert.equal(publicLibraryResource(root,'https://test-streams.mux.dev/shared/segment.ts?quality=high'),'https://test-streams.mux.dev/shared/segment.ts?quality=high');
  for(const uri of [root+'?token=secret',root+'#x',root.replace('mux.dev','other.test'),'https://private@teste.test/segment.ts','file:///segment.ts'])assert.throws(()=>publicLibraryResource(root,uri));
  assert.throws(()=>publicLibraryResource(root.replace('.m3u8','.mp4'),root));
});

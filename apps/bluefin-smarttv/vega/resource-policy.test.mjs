import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {utf8,sha256,resourceRecord} from './resource-policy.mjs';

const book={sourceId:'gutenberg',id:'ebook-84',kind:'book',hasChildren:false,permittedActions:['read','download'],allowedCountries:['US']};
const image={...book,sourceId:'wikimedia-commons',id:'file-reviewed-image',kind:'image',allowedCountries:[],permittedActions:['download','openSource']};
const digest=data=>createHash('sha256').update(data).digest('hex');
function record(item,mimeType,data){
  return {schema:1,sourceId:item.sourceId,itemId:item.id,mimeType,byteCount:data.length,contentSha256:digest(data),item,
    ...(mimeType==='text/plain'?{text:data.toString('utf8')}:{base64:data.toString('base64')})};
}
// Exact existing 64×64 split-scan JPEG fixture: crates/ferrofin-drawing/tests/fixtures/split_scans_420.jpg
// SHA-256 d79d3840d46ffd498ff61d5fb16bbc65654f3e2797886c1aa781b9119a9a22a8. Kept inline for the isolated Vega SDK package.
const jpegFixture=Buffer.from('/9j/4AAQSkZJRgABAgAAAQABAAD/wAARCABAAEADACIAAREBAhEB/9sAQwABAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEB/9sAQwEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEB/8QAFQABAQAAAAAAAAAAAAAAAAAAAAn/xAApEAAAAwQKAgMAAAAAAAAAAAAAAwQBAgUJBgcIGThWdJO01BESQYGR/8QAFAEBAAAAAAAAAAAAAAAAAAAAAP/EABQRAQAAAAAAAAAAAAAAAAAAAAD/2gAIAQAAAD8ApxLGljVIVlVIQSMxmCJj1J6Yp9558olrWteIJeb59iWt+W/v2KdXPlnfLqPZTdcLnyzvl1HspuuFz5Z3y6j2U3XC58s75dR7Kbrhc+Wd8uo9lN1wufLO+XUeym64mLM5ljVIVa1IRuMwaCJiFJCY1915woljWNdIOeZ49SWN+Gfn2KdSe8O9HdGTxk4sMAAACPM4TDvSLRncZQEnvDvR3Rk8ZOLDAAAAjzOEw70i0Z3GUBJ7w70d0ZPGTiwwAAAI8zhMO9ItGdxlASe8O9HdGTxk4sMAAACPM4TDvSLRncZQEnvDvR3Rk8ZOLDAAAAjzOEw70i0Z3GUBJ7w70d0ZPGTiwwAAAI8zhMO9ItGdxlAmLLGmc1IVa1IQSDRmNpiFJCYpx5180ljWNdIJdb59jmN+G/n0KdXwdnfMSPeTdgL4OzvmJHvJuwF8HZ3zEj3k3YC+Ds75iR7ybsBfB2d8xI95N2Avg7O+Yke8m7AmLM5mc1IVlVIRuDQaNpj1J6Y1x11w0lrWteIOdZ49Tmt+Wfv0P//aAAgBAREAPwAAAAAA/9oACAECEQA/AAAAAAD/2Q==','base64');
const validate=(value,sourceId)=>{assert.equal(value.sourceId,sourceId);return value;};
test('resource SHA matches independent platform vectors across every padding boundary',()=>{
  for(const length of [0,1,55,56,63,64,65,127,128,4097]){
    const data=Buffer.alloc(length);for(let index=0;index<length;index++)data[index]=(index*197+31)&255;
    assert.equal(sha256(data),digest(data));
  }
  const text='Full text — 日本語 🌊\n';assert.deepEqual(Buffer.from(utf8(text)),Buffer.from(text));
  assert.throws(()=>utf8('\ud800'));assert.throws(()=>utf8('\udc00'));
});
test('complete resource text preserves more than the former one MiB limit and verifies every byte',()=>{
  const data=Buffer.from('Complete 🌊 chapter.\n'.repeat(65000)),value=record(book,'text/plain',data);
  assert(data.length>1048576&&data.length<4194304);
  assert.equal(resourceRecord(value,book,'read',validate).text,value.text);
  for(const change of [{text:value.text+'x'},{byteCount:data.length-1},{contentSha256:'0'.repeat(64)},{token:'private'},{itemId:'ebook-11'},{mimeType:'text/html'}]){
    assert.throws(()=>resourceRecord({...value,...change},book,'read',validate));
  }
  assert.throws(()=>resourceRecord({...value,byteCount:4194305},book,'read',validate));
  const control=record(book,'text/plain',Buffer.from('bad\u0000text'));assert.throws(()=>resourceRecord(control,book,'read',validate));
});
test('complete resource PNG renders only verified bounded bytes and rejects noncanonical encoding',()=>{
  const data=Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jF1EAAAAASUVORK5CYII=','base64');
  const value=record(image,'image/png',data),result=resourceRecord(value,image,'download',validate);
  assert.equal(result.dataUrl,'data:image/png;base64,'+value.base64);
  for(const base64 of [value.base64+'\n',value.base64.replace(/.$/,'A'),'='+value.base64.slice(1)])assert.throws(()=>resourceRecord({...value,base64},image,'download',validate));
  const huge=Buffer.from(data);huge.writeUInt32BE(20000,16);
  assert.throws(()=>resourceRecord(record(image,'image/png',huge),image,'download',validate),/dimensions/);
  const damaged=Buffer.from(data);damaged[damaged.length-8]=0;
  assert.throws(()=>resourceRecord(record(image,'image/png',damaged),image,'download',validate),/PNG/);
});
test('PDF and JPEG resources cannot substitute another format permission or container',()=>{
  const pdf=record(book,'application/pdf',Buffer.from('%PDF-1.7\nSynthetic complete fixture\n%%EOF\n'));
  assert.equal(resourceRecord(pdf,book,'read',validate).mimeType,'application/pdf');
  assert.throws(()=>resourceRecord(record(book,'application/pdf',Buffer.from('%PDF-1.7\nmissing end')),book,'read',validate));
  const jpeg=record(image,'image/jpeg',jpegFixture);
  assert.equal(resourceRecord(jpeg,image,'download',validate).dataUrl,'data:image/jpeg;base64,'+jpeg.base64);
  for(const item of [{...image,hasChildren:true},{...image,kind:'book'},{...image,permittedActions:['openSource']}]){
    assert.throws(()=>resourceRecord({...jpeg,item},image,'download',validate));
  }
  assert.throws(()=>resourceRecord(jpeg,image,'read',validate));
});

test('resource base64 rejects interior padding even with a matching declared SHA',()=>{
  const value=record(image,'image/jpeg',Buffer.from([97,0,0]));
  assert.throws(()=>resourceRecord({...value,base64:'YQ=A'},image,'download',validate),/encoding/);
  for(const base64 of ['Y=AA','=QAA','YQ==']){
    assert.throws(()=>resourceRecord({...value,base64},image,'download',validate),/encoding/);
  }
});
test('real JPEG dimensions are bounded before native decode even when bytes and SHA agree',()=>{
  const value=record(image,'image/jpeg',jpegFixture);
  assert.equal(value.contentSha256,'d79d3840d46ffd498ff61d5fb16bbc65654f3e2797886c1aa781b9119a9a22a8');
  assert.equal(resourceRecord(value,image,'download',validate).dataUrl,'data:image/jpeg;base64,'+value.base64);
  const marker=jpegFixture.indexOf(Buffer.from([255,192]));assert(marker>0);
  for(const [width,height] of [[20000,64],[16384,4096],[0,64]]){
    const data=Buffer.from(jpegFixture);data.writeUInt16BE(height,marker+5);data.writeUInt16BE(width,marker+7);
    assert.throws(()=>resourceRecord(record(image,'image/jpeg',data),image,'download',validate),/dimensions/);
  }
  const truncated=Buffer.from([255,216,255,192,0,17,8,0,64,255,217]);
  assert.throws(()=>resourceRecord(record(image,'image/jpeg',truncated),image,'download',validate),/JPEG/);
});

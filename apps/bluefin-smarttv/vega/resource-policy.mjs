// Native rendering guard over the canonical shared Rust resource response.
// No provider URLs or credentials enter this byte verifier.
export const MAX_RESOURCE_RESPONSE=12*1024*1024;
export function utf8(text){
  const out=[];
  for(let i=0;i<text.length;i++){
    let c=text.charCodeAt(i);
    if(c>=0xd800&&c<=0xdbff){const low=text.charCodeAt(++i);if(!(low>=0xdc00&&low<=0xdfff))throw Error('Invalid UTF-8 text.');c=0x10000+((c-0xd800)<<10)+(low-0xdc00);}
    else if(c>=0xdc00&&c<=0xdfff)throw Error('Invalid UTF-8 text.');
    if(c<0x80)out.push(c);else if(c<0x800)out.push(0xc0|(c>>6),0x80|(c&63));
    else if(c<0x10000)out.push(0xe0|(c>>12),0x80|((c>>6)&63),0x80|(c&63));
    else out.push(0xf0|(c>>18),0x80|((c>>12)&63),0x80|((c>>6)&63),0x80|(c&63));
  }
  return new Uint8Array(out);
}
function binary(text,expected){
  const padding=(3-expected%3)%3;
  if(typeof text!=='string'||text.length!==4*Math.ceil(expected/3)||/[^A-Za-z0-9+/=]/.test(text)||
    (padding?text.indexOf('=')!==text.length-padding||text.slice(-padding)!=='='.repeat(padding):text.includes('=')))throw Error('Invalid complete resource encoding.');
  const alphabet='ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/',out=new Uint8Array(expected);let at=0;
  for(let i=0;i<text.length;i+=4){
    const a=alphabet.indexOf(text[i]),b=alphabet.indexOf(text[i+1]),c=text[i+2]==='='?0:alphabet.indexOf(text[i+2]),d=text[i+3]==='='?0:alphabet.indexOf(text[i+3]);
    if(text[i+2]==='='&&(b&15)||text[i+3]==='='&&text[i+2]!=='='&&(c&3))throw Error('Noncanonical complete resource encoding.');
    if(at<expected)out[at++]=(a<<2)|(b>>4);if(at<expected)out[at++]=((b&15)<<4)|(c>>2);if(at<expected)out[at++]=((c&3)<<6)|d;
  }
  return out;
}
function jpegDimensions(data){
  if(data.length<4||data[0]!==255||data[1]!==216||data[data.length-2]!==255||data[data.length-1]!==217)throw Error('The complete JPEG is invalid.');
  let at=2,segments=0,dimensions=null;
  while(at<data.length-2&&at<1048576&&++segments<=4096){
    if(data[at++]!==255)throw Error('The complete JPEG header is invalid.');
    while(at<data.length-2&&data[at]===255)at++;
    const marker=data[at++];
    if(marker===0||marker===216||marker===217||marker>=208&&marker<=215)throw Error('The complete JPEG header is invalid.');
    if(marker===1)continue;
    if(at+2>data.length-2)throw Error('The complete JPEG header is truncated.');
    const length=data[at]*256+data[at+1];
    if(length<2||at+length>data.length-2||at+length>1048576)throw Error('The complete JPEG header is invalid.');
    if([192,193,194,195,197,198,199,201,202,203,205,206,207].includes(marker)){
      const components=data[at+7];
      if(dimensions||length<11||!components||components>4||length!==8+components*3)throw Error('The complete JPEG frame is invalid.');
      const height=data[at+3]*256+data[at+4],width=data[at+5]*256+data[at+6];
      if(!width||!height||width>16384||height>16384||width*height>40000000)throw Error('The complete image dimensions are unsupported.');
      dimensions={width,height};
    }
    if(marker===218){
      if(!dimensions||length<8||data[at+2]<1||data[at+2]>4||length!==6+data[at+2]*2)throw Error('The complete JPEG scan is invalid.');
      return dimensions;
    }
    at+=length;
  }
  throw Error('The complete JPEG dimensions are unavailable within the header limit.');
}
const K=[0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2];
const rotate=(x,n)=>(x>>>n)|(x<<(32-n));
export function sha256(data){
  const h=[0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19],w=new Int32Array(64);
  const length=Math.ceil((data.length+9)/64)*64;
  function octet(at){if(at<data.length)return data[at];if(at===data.length)return 128;if(at>=length-4)return (data.length*8)>>>((length-1-at)*8)&255;return 0;}
  for(let offset=0;offset<length;offset+=64){
    for(let i=0;i<16;i++){const at=offset+i*4;w[i]=(octet(at)<<24)|(octet(at+1)<<16)|(octet(at+2)<<8)|octet(at+3);}
    for(let i=16;i<64;i++){const x=w[i-15],y=w[i-2];w[i]=(w[i-16]+(rotate(x,7)^rotate(x,18)^(x>>>3))+w[i-7]+(rotate(y,17)^rotate(y,19)^(y>>>10)))|0;}
    let [a,b,c,d,e,f,g,z]=h;
    for(let i=0;i<64;i++){const t1=(z+(rotate(e,6)^rotate(e,11)^rotate(e,25))+((e&f)^(~e&g))+K[i]+w[i])|0,t2=((rotate(a,2)^rotate(a,13)^rotate(a,22))+((a&b)^(a&c)^(b&c)))|0;z=g;g=f;f=e;e=(d+t1)|0;d=c;c=b;b=a;a=(t1+t2)|0;}
    [a,b,c,d,e,f,g,z].forEach((v,i)=>{h[i]=(h[i]+v)|0;});
  }
  return h.map(v=>(v>>>0).toString(16).padStart(8,'0')).join('');
}
export function resourceRecord(value,item,action,validateItem){
  const payload=value?.mimeType==='text/plain'?'text':'base64',keys=['schema','sourceId','itemId','mimeType','byteCount','contentSha256','item',payload].sort().join(',');
  if(!value||Object.keys(value).sort().join(',')!==keys||value.schema!==1||value.sourceId!==item.sourceId||value.itemId!==item.id||
    !['read','download'].includes(action)||!Number.isSafeInteger(value.byteCount)||value.byteCount<=0||
    !/^[a-f0-9]{64}$/.test(value.contentSha256||'')||!['text/plain','application/pdf','image/png','image/jpeg'].includes(value.mimeType))throw Error('The complete resource response is invalid.');
  const canonical=validateItem(value.item,item.sourceId);
  if(canonical.id!==item.id||canonical.hasChildren||!canonical.permittedActions.includes(action)||
    (value.mimeType.startsWith('image/')?canonical.kind!=='image'||action!=='download':canonical.kind!=='book'))throw Error('The resource identity or permission changed.');
  let data;
  if(payload==='text'){
    if(value.byteCount>4*1024*1024||typeof value.text!=='string'||value.text.length>4*1024*1024||/[\u0000-\u0008\u000b\u000e-\u001f\u007f]/.test(value.text))throw Error('The complete text is invalid.');
    data=utf8(value.text);
  }else{
    if(value.byteCount>8*1024*1024)throw Error('The complete resource is too large.');
    data=binary(value.base64,value.byteCount);
    const begins=(values)=>values.every((v,i)=>data[i]===v);
    if(value.mimeType==='application/pdf'){
      if(!begins([37,80,68,70,45])||!Array.from(data.slice(-1024)).map(v=>String.fromCharCode(v)).join('').includes('%%EOF'))throw Error('The complete PDF is invalid.');
    }else if(value.mimeType==='image/png'){
      if(!begins([137,80,78,71,13,10,26,10])||data.length<33||!Array.from(data.slice(12,16)).every((v,i)=>v===[73,72,68,82][i])||!Array.from(data.slice(-8,-4)).every((v,i)=>v===[73,69,78,68][i]))throw Error('The complete PNG is invalid.');
      const dimension=at=>data[at]*16777216+data[at+1]*65536+data[at+2]*256+data[at+3],width=dimension(16),height=dimension(20);
      if(!width||!height||width>16384||height>16384||width*height>40000000)throw Error('The complete image dimensions are unsupported.');
    }else jpegDimensions(data);
  }
  if(data.length!==value.byteCount||sha256(data)!==value.contentSha256)throw Error('The complete resource bytes changed.');
  return {...value,item:canonical,...(value.mimeType.startsWith('image/')?{dataUrl:'data:'+value.mimeType+';base64,'+value.base64}:{})};
}

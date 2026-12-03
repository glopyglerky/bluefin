// TV platform custody for the unchanged Rust device-link/2 owner.
// Selected only by the tv-web-host build feature. The ordinary HTTPS host is unchanged.
const NAME='bluefin-tv-device-links-v1',LIMIT=262144,AAD=new TextEncoder().encode(NAME);
const TIZEN_ID='BluefinTV1.app',TIZEN_PACKAGE='BluefinTV1',WEBOS_ID='org.bluefin.tv';
let contextKey=null,mode=null,databasePromise,releaseLease,leaseHeld=false,retired=false,acquiring=null;
export function tvApplicationContext(){
  const url=new URL(globalThis.location?.href||''),base=new URL(globalThis.document?.baseURI||url.href);
  if(url.username||url.password||url.search||base.protocol!==url.protocol||base.host!==url.host||
     new URL('.',base).href!==new URL('.',url).href)throw Error('The Bluefin application location changed.');
  let kind='https',appId=null;
  if(url.protocol==='https:'){
    if(!globalThis.isSecureContext)throw Error('Device linking requires a trusted HTTPS application.');
  }else if(url.protocol==='file:'&&!url.host&&url.pathname.endsWith('/index.html')){
    // The native application caller, not a URL parameter or user agent, grants this exception.
    const app=globalThis.tizen?.application?.getCurrentApplication?.();
    const identifier=globalThis.PalmSystem?.identifier;
    const webos=typeof identifier==='string'?identifier.split(/\s+/,1)[0]:null;
    if(app?.appInfo?.id===TIZEN_ID&&app.appInfo.packageId===TIZEN_PACKAGE&&!webos){
      kind='tizen';appId=TIZEN_ID;
    }else if(!app&&webos===WEBOS_ID&&typeof globalThis.PalmServiceBridge==='function'){
      // LG's public webOSTV.js fetchAppId reads this exact native caller property.
      kind='webos';appId=WEBOS_ID;
    }else throw Error('This file is not running in the installed Bluefin TV application.');
  }else throw Error('Device linking requires an installed Bluefin TV app or trusted HTTPS page.');
  if(!globalThis.crypto?.subtle||!globalThis.indexedDB||!globalThis.navigator?.locks?.request)
    throw Error('This TV runtime cannot protect and exclusively own a remembered Bluefin identity.');
  const root=new URL('.',url).href,key=JSON.stringify([kind,appId,root]);
  if(contextKey!==null&&contextKey!==key)throw Error('The Bluefin application identity changed.');
  return {schema:1,kind,appId,root,key};
}
function context(){
  if(retired)throw Error('This Bluefin device owner has closed.');
  return tvApplicationContext();
}
export function tvDeviceContext(){
  const value=context();return JSON.stringify({schema:1,kind:value.kind,appId:value.appId});
}
export function tvDeviceInvitationURL(code){
  const value=context();
  if(typeof code!=='string'||code.length>3072||!/^MC1-[A-Z0-9-]+$/i.test(code))throw Error('Invalid device invitation.');
  if(value.kind!=='https')return 'bluefin://connect/'+code;
  const url=new URL(location.href);url.search='';url.hash='bluefin-connect='+code;return url.href;
}
function current(){
  const value=context();
  if(mode!=='persistent'||!leaseHeld||contextKey!==value.key)throw Error('This page no longer owns the TV identity.');
}
const request=value=>new Promise((resolve,reject)=>{
  const timer=setTimeout(()=>reject(Error('Device storage did not respond.')),5000);
  value.onsuccess=()=>{clearTimeout(timer);resolve(value.result);};
  value.onerror=()=>{clearTimeout(timer);reject(Error('Device storage is unavailable.'));};
});
async function lock(){
  if(leaseHeld)return;if(acquiring)return acquiring;
  const value=context();contextKey=value.key;
  let ready,failed,release;const acquired=new Promise((resolve,reject)=>{ready=resolve;failed=reject;});
  const lifetime=new Promise(resolve=>{release=resolve;});
  acquiring=acquired;
  navigator.locks.request(NAME,{mode:'exclusive',ifAvailable:true},async lease=>{
    if(!lease){failed(Error('This Bluefin TV identity is already open. Close its other connection first.'));return;}
    if(retired){failed(Error('This Bluefin device owner has closed.'));return;}
    try{if(context().key!==contextKey)throw Error('The TV application changed.');}
    catch(error){failed(error);return;}
    releaseLease=release;leaseHeld=true;ready();await lifetime;leaseHeld=false;
  }).catch(failed);
  try{await acquired;}finally{acquiring=null;}
}
function database(){
  context();
  return databasePromise||=new Promise((resolve,reject)=>{
    let value;try{value=indexedDB.open(NAME,1);}catch(_){reject(Error('Protected TV storage is unavailable.'));return;}
    let expired=false;const timer=setTimeout(()=>{expired=true;reject(Error('Protected TV storage did not respond.'));},5000);
    value.onupgradeneeded=()=>value.result.createObjectStore('vault');
    value.onsuccess=()=>{clearTimeout(timer);if(expired)value.result.close();else resolve(value.result);};
    value.onerror=()=>{clearTimeout(timer);reject(Error('Protected TV storage is unavailable.'));};
    value.onblocked=()=>{clearTimeout(timer);expired=true;reject(Error('Close older Bluefin instances and retry.'));};
  }).catch(error=>{databasePromise=undefined;throw error;});
}
async function transaction(db,work){
  return new Promise((resolve,reject)=>{
    const tx=db.transaction('vault','readwrite'),store=tx.objectStore('vault');
    let failure;const timer=setTimeout(()=>{failure=Error('Device storage did not respond.');try{tx.abort();}catch(_){}reject(failure);},5000);
    tx.oncomplete=()=>{clearTimeout(timer);resolve();};
    tx.onabort=tx.onerror=()=>{clearTimeout(timer);reject(failure||Error('The device journal changed or could not be saved.'));};
    try{work(store,tx);}catch(error){failure=error;tx.abort();}
  });
}
async function key(db){
  let found=await request(db.transaction('vault').objectStore('vault').get('key'));if(found)return found;
  const generated=await crypto.subtle.generateKey({name:'AES-GCM',length:256},false,['encrypt','decrypt']);
  current();await transaction(db,store=>store.add(generated,'key'));
  found=await request(db.transaction('vault').objectStore('vault').get('key'));
  if(!found)throw Error('Protected TV key is unavailable.');return found;
}
export async function openDeviceLinkVault(remember){
  if(remember!==true||retired)throw Error('TV device links require protected persistent storage.');
  context();
  await lock();try{await database();}catch(error){releaseLease?.();leaseHeld=false;throw error;}
  mode='persistent';return loadDeviceLinkVault();
}
export async function loadDeviceLinkVault(){
  current();const db=await database(),secret=await key(db);current();
  const value=await request(db.transaction('vault').objectStore('vault').get('record'));current();
  if(!value)return JSON.stringify({revision:0,value:null});
  if(!Number.isSafeInteger(value.revision)||value.revision<1||value.revision>=Number.MAX_SAFE_INTEGER||
     !(value.bytes instanceof ArrayBuffer)||value.bytes.byteLength>LIMIT+16||!(value.iv instanceof Uint8Array)||value.iv.byteLength!==12)
    throw Error('The saved TV identity is invalid. It has not been replaced.');
  const plain=new Uint8Array(await crypto.subtle.decrypt({name:'AES-GCM',iv:value.iv,additionalData:AAD},secret,value.bytes));
  try{current();return JSON.stringify({revision:value.revision,value:new TextDecoder('utf-8',{fatal:true}).decode(plain)});}
  finally{plain.fill(0);}
}
export async function saveDeviceLinkVault(expected,serialized){
  current();
  if(!Number.isSafeInteger(expected)||expected<0||expected>=Number.MAX_SAFE_INTEGER-1||typeof serialized!=='string'||!serialized.length)
    throw Error('Invalid TV device journal.');
  const plain=new TextEncoder().encode(serialized);
  if(plain.byteLength>LIMIT){plain.fill(0);throw Error('Device journal size limit.');}
  const db=await database(),secret=await key(db),iv=crypto.getRandomValues(new Uint8Array(12));let bytes;
  try{bytes=await crypto.subtle.encrypt({name:'AES-GCM',iv,additionalData:AAD},secret,plain);}
  finally{plain.fill(0);}
  current();await transaction(db,(store,tx)=>{
    const old=store.get('record');
    old.onsuccess=()=>{try{current();if((old.result?.revision||0)!==expected){tx.abort();return;}
      store.put({revision:expected+1,iv,bytes},'record');}catch(_){tx.abort();}};
  });
}
// The Rust owner releases only after every listener/claim/peer endpoint has retired.
export function releaseDeviceLinkVault(){retired=true;releaseLease?.();leaseHeld=false;}
function packagedPolicy(url){
  return new Promise((resolve,reject)=>{
    const xhr=new XMLHttpRequest();let done=false;
    const finish=(error,value)=>{if(done)return;done=true;error?reject(error):resolve(value);};
    xhr.open('GET',url,true);xhr.timeout=10000;
    xhr.onprogress=event=>{if(event.loaded>8192){xhr.abort();finish(Error('Application relay policy size limit.'));}};
    xhr.onerror=xhr.ontimeout=xhr.onabort=()=>finish(Error('Packaged application relay policy is unavailable.'));
    xhr.onload=()=>{try{
      tvApplicationContext();
      if(![0,200].includes(xhr.status)||xhr.responseURL&&xhr.responseURL!==url||
         typeof xhr.responseText!=='string'||new TextEncoder().encode(xhr.responseText).length>8192)
        throw Error('Invalid packaged relay policy.');
      finish(null,xhr.responseText);
    }catch(error){finish(error);}};
    xhr.send(null);
  });
}
export async function readMeshPolicy(){
  const value=tvApplicationContext(),url=new URL('mesh-policy.json',value.root).href;
  if(value.kind!=='https')return packagedPolicy(url);
  const abort=new AbortController(),timer=setTimeout(()=>abort.abort(),10000);let reader;
  try{
    const response=await fetch(url,{credentials:'omit',redirect:'error',cache:'no-store',signal:abort.signal});
    if(!response.ok||response.url!==url||!response.body)throw Error('Application relay policy is unavailable.');
    reader=response.body.getReader();const chunks=[];let size=0;
    for(;;){const part=await reader.read();if(part.done)break;size+=part.value.byteLength;
      if(size>8192)throw Error('Application relay policy size limit.');chunks.push(part.value);}
    tvApplicationContext();const bytes=new Uint8Array(size);let at=0;
    for(const chunk of chunks){bytes.set(chunk,at);at+=chunk.byteLength;}
    return new TextDecoder('utf-8',{fatal:true}).decode(bytes);
  }finally{clearTimeout(timer);abort.abort();try{await reader?.cancel();}catch(_){}}
}

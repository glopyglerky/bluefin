// Platform custody only. Rust owns identity validation, /2 claims and peer authority.
const NAME='bluefin-device-links-v1', LIMIT=262144, AAD=new TextEncoder().encode(NAME);
let mode=null, memory={revision:0,value:null}, databasePromise, releaseLease, leaseHeld=false, retired=false;
const request=value=>new Promise((resolve,reject)=>{
  const timer=setTimeout(()=>reject(Error('Device storage did not respond')),5000);
  value.onsuccess=()=>{clearTimeout(timer);resolve(value.result);};
  value.onerror=()=>{clearTimeout(timer);reject(Error('Device storage is unavailable'));};
});
function current(){if(retired||mode===null||(mode==='persistent'&&!leaseHeld))throw Error('This page no longer owns the device identity');}
async function lock(){
  if(leaseHeld)return;
  if(!globalThis.navigator?.locks?.request)throw Error('This browser cannot exclusively own a remembered device. Use a temporary device or a supported browser.');
  let ready, failed;const acquired=new Promise((resolve,reject)=>{ready=resolve;failed=reject;});
  const lifetime=new Promise(resolve=>{releaseLease=resolve;});
  navigator.locks.request(NAME,{mode:'exclusive',ifAvailable:true},async value=>{
    if(!value){failed(Error('This remembered device is already open in another Bluefin tab. Close its device connection first.'));return;}
    if(retired){failed(Error('This page has closed'));return;}
    leaseHeld=true;ready();await lifetime;leaseHeld=false;
  }).catch(failed);
  await acquired;
}
function database(){
  if(!globalThis.isSecureContext||globalThis.location?.protocol!=='https:'||!globalThis.crypto?.subtle)throw Error('Protected device storage requires this trusted HTTPS page');
  return databasePromise||=new Promise((resolve,reject)=>{
    let value;try{value=indexedDB.open(NAME,1);}catch(_){reject(Error('Protected device storage is unavailable'));return;}
    let expired=false;const timer=setTimeout(()=>{expired=true;reject(Error('Protected device storage did not respond'));},5000);
    value.onupgradeneeded=()=>value.result.createObjectStore('vault');
    value.onsuccess=()=>{clearTimeout(timer);if(expired)value.result.close();else resolve(value.result);};
    value.onerror=()=>{clearTimeout(timer);reject(Error('Protected device storage is unavailable'));};
    value.onblocked=()=>{clearTimeout(timer);expired=true;reject(Error('Close older Bluefin tabs and retry'));};
  }).catch(error=>{databasePromise=undefined;throw error;});
}
async function transaction(db,work){
  return new Promise((resolve,reject)=>{
    const tx=db.transaction('vault','readwrite'), store=tx.objectStore('vault');
    let failure;const timer=setTimeout(()=>{failure=Error('Device storage did not respond');try{tx.abort();}catch(_){}reject(failure);},5000);
    tx.oncomplete=()=>{clearTimeout(timer);resolve();};
    tx.onabort=tx.onerror=()=>{clearTimeout(timer);reject(failure||Error('The device journal changed or could not be saved'));};
    try{work(store,tx);}catch(error){failure=error;tx.abort();}
  });
}
async function key(db){
  let found=await request(db.transaction('vault').objectStore('vault').get('key'));
  if(found)return found;
  const generated=await crypto.subtle.generateKey({name:'AES-GCM',length:256},false,['encrypt','decrypt']);
  current();await transaction(db,store=>store.add(generated,'key'));
  found=await request(db.transaction('vault').objectStore('vault').get('key'));
  if(!found)throw Error('Protected device key is unavailable');return found;
}
export async function openDeviceLinkVault(remember){
  if(typeof remember!=='boolean'||retired)throw Error('Invalid device storage choice');
  const selected=remember?'persistent':'memory';
  if(mode!==null&&mode!==selected)throw Error('Close this device connection before changing its storage');
  if(selected==='persistent'){await lock();try{await database();}catch(error){releaseLease?.();leaseHeld=false;throw error;}}
  mode=selected;return loadDeviceLinkVault();
}
export async function loadDeviceLinkVault(){
  current();if(mode==='memory')return JSON.stringify(memory);
  const db=await database(), secret=await key(db);current();
  const value=await request(db.transaction('vault').objectStore('vault').get('record'));current();
  if(!value)return JSON.stringify({revision:0,value:null});
  if(!Number.isSafeInteger(value.revision)||value.revision<1||value.revision>=Number.MAX_SAFE_INTEGER||
    !(value.bytes instanceof ArrayBuffer)||value.bytes.byteLength>LIMIT+16||!(value.iv instanceof Uint8Array)||value.iv.byteLength!==12)throw Error('The saved device identity is invalid. It has not been replaced.');
  const plain=new Uint8Array(await crypto.subtle.decrypt({name:'AES-GCM',iv:value.iv,additionalData:AAD},secret,value.bytes));
  try{current();return JSON.stringify({revision:value.revision,value:new TextDecoder('utf-8',{fatal:true}).decode(plain)});}finally{plain.fill(0);}
}
export async function saveDeviceLinkVault(expected,serialized){
  current();if(!Number.isSafeInteger(expected)||expected<0||expected>=Number.MAX_SAFE_INTEGER-1||typeof serialized!=='string'||!serialized.length)throw Error('Invalid device journal');
  const plain=new TextEncoder().encode(serialized);if(plain.byteLength>LIMIT){plain.fill(0);throw Error('Device journal size limit');}
  if(mode==='memory'){plain.fill(0);if(memory.revision!==expected)throw Error('Device journal changed');memory={revision:expected+1,value:serialized};return;}
  const db=await database(),secret=await key(db),iv=crypto.getRandomValues(new Uint8Array(12));let bytes;
  try{bytes=await crypto.subtle.encrypt({name:'AES-GCM',iv,additionalData:AAD},secret,plain);}finally{plain.fill(0);}
  current();await transaction(db,(store,tx)=>{const old=store.get('record');old.onsuccess=()=>{
    if(!leaseHeld||retired||(old.result?.revision||0)!==expected){tx.abort();return;}
    store.put({revision:expected+1,iv,bytes},'record');
  };});
}
// Rust calls this only after its listener and current claim endpoints are closed.
export function releaseDeviceLinkVault(){retired=true;releaseLease?.();leaseHeld=false;memory={revision:memory.revision+1,value:null};}

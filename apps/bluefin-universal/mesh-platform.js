// Browser APIs only. Invitation validation, PQ transport, retries, account
// authority and media routes are implemented in Rust.
const journalLimit = 131072;
let databasePromise;
// A scanned invitation creates a temporary browser device by default. Opening
// the page never touches IndexedDB or asks for storage permissions.
let storageMode = 'memory';
let memoryJournal = {revision:0,value:null};
let memoryInstallation = null;
let memoryOutbox = {revision:0,value:null};
let journalTouched = false;
let accountRevision = 0;
export function meshAccountRevision(){return Number.isSafeInteger(accountRevision)?accountRevision:NaN;}
export async function selectMeshStorage(remember) {
  if (typeof remember !== 'boolean') throw Error('Invalid connection storage choice');
  const next = remember ? 'persistent' : 'memory';
  if (next === storageMode) return;
  if (journalTouched) {
    const current = storageMode === 'memory' ? memoryJournal : JSON.parse(await loadPersistentMeshVault());
    if (current.value !== null) throw Error('A connection is already active in this tab');
  }
  const pending=storageMode==='memory'?memoryOutbox:JSON.parse(await loadPersistentRecord('approval-outbox','bluefin-mesh-approval-outbox-v1'));
  if(pending.value!==null)throw Error('Resume the saved approval delivery before changing storage');
  if (remember) {await database();persistentLifecycle();} // Explicit opt-in only; failures stay visible.
  storageMode=next;journalTouched=false;accountRevision++;
}
export async function loadMeshVault() {
  journalTouched=true;
  if (storageMode === 'persistent') return loadPersistentMeshVault();
  return JSON.stringify(memoryJournal);
}
export async function saveMeshVault(expected, serialized) {
  if (!Number.isSafeInteger(expected) || expected < 0 || expected >= Number.MAX_SAFE_INTEGER
      || (serialized !== null && (typeof serialized !== 'string' || !serialized.length
          || new TextEncoder().encode(serialized).byteLength > journalLimit))) throw Error('Invalid connection journal');
  journalTouched=true;
  if (storageMode === 'persistent') {await savePersistentMeshVault(expected,serialized);accountRevision++;return;}
  if (memoryJournal.revision !== expected) throw Error('Connection changed in this tab');
  memoryJournal={revision:expected+1,value:serialized};accountRevision++;
}
// A separate installation record survives normal journal clear and sign-out.
// Rust owns seed generation and validation; this binding only protects bytes.
export async function loadOrCreateMeshInstallation(candidate) {
  if (typeof candidate !== 'string' || !candidate.length ||
      new TextEncoder().encode(candidate).byteLength > 1024)
    throw Error('Invalid Bluefin installation key');
  if (storageMode === 'memory') return memoryInstallation ??= candidate;
  const db=await database(), secret=await key(db), storeName='installation';
  const read=()=>request(db.transaction('vault').objectStore('vault').get(storeName));
  let record=await read();
  if (!record) {
    const iv=crypto.getRandomValues(new Uint8Array(12)), plain=new TextEncoder().encode(candidate);
    let bytes;
    try {bytes=await crypto.subtle.encrypt({
      name:'AES-GCM',iv,additionalData:new TextEncoder().encode('bluefin-mesh-installation-v1')
    },secret,plain);} finally {plain.fill(0);}
    await new Promise((resolve,reject)=>{
      const tx=db.transaction('vault','readwrite');
      const timer=setTimeout(()=>{try{tx.abort();}catch(_){}reject(Error('Installation key storage did not respond'));},5000);
      tx.objectStore('vault').add({version:1,iv,bytes},storeName);
      tx.oncomplete=()=>{clearTimeout(timer);resolve();};
      // A competing tab may have installed the origin's key first. Read its
      // actual committed record; never replace it with this candidate.
      tx.onabort=()=>{clearTimeout(timer);resolve();};
      tx.onerror=event=>event.preventDefault();
    });
    record=await read();
  }
  if (!record || record.version!==1 || !(record.bytes instanceof ArrayBuffer) ||
      record.bytes.byteLength>1040 || !(record.iv instanceof Uint8Array) || record.iv.byteLength!==12)
    throw Error('The protected Bluefin installation key is invalid');
  const plain=new Uint8Array(await crypto.subtle.decrypt({
    name:'AES-GCM',iv:record.iv,additionalData:new TextEncoder().encode('bluefin-mesh-installation-v1')
  },secret,record.bytes));
  try {return new TextDecoder('utf-8',{fatal:true}).decode(plain);}
  finally {plain.fill(0);}
}
export function meshRemembered() {return storageMode === 'persistent';}
export function clearEphemeralMeshVault() {
  accountRevision++;
  if (storageMode === 'memory') {
    memoryJournal={revision:memoryJournal.revision+1,value:null};
    memoryInstallation=null;
    memoryOutbox={revision:memoryOutbox.revision+1,value:null};
  }
}

const request = value => new Promise((resolve,reject) => {
  const timer=setTimeout(()=>reject(Error('Protected connection storage did not respond')),5000);
  value.onsuccess = () => {clearTimeout(timer);resolve(value.result);};
  value.onerror = () => {clearTimeout(timer);reject(Error('Protected connection storage unavailable'));};
});
function database() {
  if (!globalThis.isSecureContext || location.protocol !== 'https:') throw Error('Use a trusted HTTPS address');
  return databasePromise ||= new Promise((resolve,reject) => {
    let open;
    try {
      const storage=globalThis.indexedDB;
      if (!storage || typeof storage.open !== 'function') throw Error('Unavailable');
      open=storage.open('bluefin-mesh-v1',1);
    } catch (_) {
      reject(Error('Protected connection storage unavailable. Leave Remember this device off to use a temporary connection.'));
      return;
    }
    let expired=false;
    const timer=setTimeout(()=>{expired=true;reject(Error('Protected connection storage did not respond'));},5000);
    open.onupgradeneeded = () => open.result.createObjectStore('vault');
    open.onsuccess = () => {clearTimeout(timer);if(expired)open.result.close();else resolve(open.result);};
    open.onerror = () => {clearTimeout(timer);reject(Error('Protected connection storage unavailable'));};
    open.onblocked = () => {clearTimeout(timer);expired=true;reject(Error('Close older Bluefin tabs and retry'));};
  }).catch(error=>{databasePromise=undefined;throw error;});
}
async function key(db) {
  const found = await request(db.transaction('vault').objectStore('vault').get('key'));
  if (found) return found;
  const generated = await crypto.subtle.generateKey({name:'AES-GCM',length:256},false,['encrypt','decrypt']);
  await new Promise(resolve => {
    const transaction = db.transaction('vault','readwrite');
    transaction.objectStore('vault').add(generated,'key');
    transaction.oncomplete = resolve;
    // Another tab may have installed the same origin's key first.
    transaction.onabort = resolve;
    transaction.onerror = event => event.preventDefault();
  });
  const stored = await request(db.transaction('vault').objectStore('vault').get('key'));
  if (!stored) throw Error('Protected connection key unavailable');
  return stored;
}
async function loadPersistentRecord(recordName, aad) {
  const db = await database(), secret = await key(db);
  const record = await request(db.transaction('vault').objectStore('vault').get(recordName));
  if (!record) return JSON.stringify({revision:0,value:null});
  if (!Number.isSafeInteger(record.revision) || record.revision < 1) throw Error('Invalid connection journal');
  if (record.bytes === null) return JSON.stringify({revision:record.revision,value:null});
  if (!(record.bytes instanceof ArrayBuffer) || record.bytes.byteLength > journalLimit + 16
      || !(record.iv instanceof Uint8Array) || record.iv.byteLength !== 12) throw Error('Invalid connection journal');
  const bytes = new Uint8Array(await crypto.subtle.decrypt(
    {name:'AES-GCM',iv:record.iv,additionalData:new TextEncoder().encode(aad)},secret,record.bytes));
  try {return JSON.stringify({revision:record.revision,value:new TextDecoder('utf-8',{fatal:true}).decode(bytes)});}
  finally {bytes.fill(0);}
}
async function savePersistentRecord(recordName, aad, expected, serialized) {
  if (!Number.isSafeInteger(expected) || expected < 0 || expected >= Number.MAX_SAFE_INTEGER) throw Error('Invalid connection revision');
  const db = await database(), secret = await key(db);
  const iv = crypto.getRandomValues(new Uint8Array(12));
  let bytes = null;
  if (serialized !== null) {
    const plain = new TextEncoder().encode(serialized);
    if (!plain.byteLength || plain.byteLength > journalLimit) {plain.fill(0);throw Error('Connection journal limit');}
    try {bytes = await crypto.subtle.encrypt(
      {name:'AES-GCM',iv,additionalData:new TextEncoder().encode(aad)},secret,plain);}
    finally {plain.fill(0);}
  }
  return new Promise((resolve,reject) => {
    const transaction = db.transaction('vault','readwrite'), store = transaction.objectStore('vault');
    const old = store.get(recordName);
    old.onsuccess = () => {
      if ((old.result?.revision || 0) !== expected) {transaction.abort();return;}
      store.put({revision:expected+1,iv,bytes},recordName);
    };
    transaction.oncomplete = () => {persistentLifecycle()?.postMessage({type:"journal"});resolve();};
    transaction.onabort = () => reject(Error('Connection changed in another tab. Resume the saved connection.'));
    transaction.onerror = () => reject(Error('Connection could not be saved'));
  });
}
async function loadPersistentMeshVault() {return loadPersistentRecord('record','bluefin-mesh-v1');}
async function savePersistentMeshVault(expected, serialized) {
  return savePersistentRecord('record','bluefin-mesh-v1',expected,serialized);
}
export async function loadMeshApprovalOutbox() {
  if (storageMode==='persistent') return loadPersistentRecord('approval-outbox','bluefin-mesh-approval-outbox-v1');
  return JSON.stringify(memoryOutbox);
}
export async function saveMeshApprovalOutbox(expected, serialized) {
  if (!Number.isSafeInteger(expected)||expected<0||expected>=Number.MAX_SAFE_INTEGER||
      (serialized!==null&&(typeof serialized!=='string'||!serialized.length||new TextEncoder().encode(serialized).byteLength>journalLimit)))
    throw Error('Invalid saved approval delivery');
  if (storageMode==='persistent') return savePersistentRecord('approval-outbox','bluefin-mesh-approval-outbox-v1',expected,serialized);
  if (memoryOutbox.revision!==expected) throw Error('Approval delivery changed in this tab');
  memoryOutbox={revision:expected+1,value:serialized};
}
export function takeMeshLaunch() {
  return globalThis.takeBluefinLaunch?.() || '';
}
export async function readMeshPolicy() {
  if (!globalThis.isSecureContext || location.protocol !== 'https:') throw Error('Use a trusted HTTPS address');
  const controller = new AbortController(), timer = setTimeout(() => controller.abort(),10000);
  try {
    const response = await fetch(new URL('./mesh-policy.json', document.baseURI),{
      credentials:'omit',redirect:'error',cache:'no-store',referrerPolicy:'no-referrer',signal:controller.signal});
    if (!response.ok || !response.body) throw Error('Browser mesh policy unavailable');
    const reader = response.body.getReader(), chunks=[];let total=0;
    try {for(;;){const {done,value}=await reader.read();if(done)break;total+=value.length;if(total>8192)throw Error('Policy limit');chunks.push(value);}}
    catch(error){await reader.cancel();throw error;}
    const bytes = new Uint8Array(total);let at=0;for(const chunk of chunks){bytes.set(chunk,at);at+=chunk.length;}
    return new TextDecoder('utf-8',{fatal:true}).decode(bytes);
  } finally {clearTimeout(timer);}
}
function decode(value) {
  if (typeof value !== 'string' || !/^[A-Za-z0-9_-]+$/.test(value) || value.length > 65536 || value.length % 4 === 1) throw Error('Invalid passkey options');
  return Uint8Array.from(atob(value.replace(/-/g,'+').replace(/_/g,'/')),c=>c.charCodeAt(0));
}
function encode(value) {
  return btoa(String.fromCharCode(...new Uint8Array(value))).replace(/\+/g,'-').replace(/\//g,'_').replace(/=+$/,'');
}
let passkeyController;
export function meshPasskeyPreflight() {
  if (!globalThis.isSecureContext || location.protocol !== 'https:' || !window.PublicKeyCredential
      || typeof navigator.credentials?.create !== 'function' || typeof navigator.credentials?.get !== 'function')
    throw Error('This browser cannot show native passkeys. Use an updated Bluefin app or browser.');
}
export function cancelMeshPasskey() {
  passkeyController?.abort();
}
function matchingUserHandle(value, expected) {
  if (typeof value !== 'string' || value !== expected) return false;
  const bytes = decode(value);
  return bytes.byteLength === 16 && encode(bytes) === value;
}
export async function meshPasskey(serialized, expectedUserHandle) {
  meshPasskeyPreflight();
  if (typeof serialized !== 'string' || serialized.length > 65536) throw Error('Invalid native passkey options');
  const value = JSON.parse(serialized);
  if (value.kind === 'account_verification') throw Error('Confirm your account in Bluefin before creating a passkey.');
  if (value.origin !== location.origin || typeof value.rpId !== 'string'
      || value.origin !== 'https://' + value.rpId || !['assertion','registration'].includes(value.kind))
    throw Error('This Bluefin app is not configured for this passkey identity.');
  const enroll = value.kind === 'registration', options = value.publicKey;
  if (!options || (enroll ? options.rp?.id : options.rpId) !== value.rpId)
    throw Error('The native passkey identity does not match this Bluefin app.');
  // This value comes from the Rust client's pinned NAS identity, never the
  // server's RP or a claim in the response.
  if (!matchingUserHandle(expectedUserHandle, expectedUserHandle))
    throw Error('The native passkey account binding is invalid.');
  if (enroll && !matchingUserHandle(options.user?.id, expectedUserHandle))
    throw Error('The passkey registration belongs to a different NAS account.');
  if (passkeyController) throw Error('A passkey prompt is already active.');
  const controller = new AbortController();passkeyController = controller;
  try {
    const parser = enroll ? PublicKeyCredential.parseCreationOptionsFromJSON : PublicKeyCredential.parseRequestOptionsFromJSON;
    let publicKey;
    if (parser) publicKey = parser.call(PublicKeyCredential,options);
    else {
      publicKey = {...options,challenge:decode(options.challenge)};
      if (enroll) publicKey.user={...options.user,id:decode(options.user.id)};
      for (const name of ['allowCredentials','excludeCredentials']) if (options[name])
        publicKey[name]=options[name].map(item=>({...item,id:decode(item.id)}));
    }
    const credential = enroll ? await navigator.credentials.create({publicKey,signal:controller.signal})
      : await navigator.credentials.get({publicKey,signal:controller.signal});
    // A late platform result after closing Connect cannot authorize Finish.
    if (controller.signal.aborted) throw Error('Passkey sign-in was closed.');
    if (!credential) throw Error('No passkey selected');
    let result;
    if (credential.toJSON) result=credential.toJSON();
    else {
      const response=credential.response,clientDataJSON=encode(response.clientDataJSON);
      result={id:credential.id,rawId:encode(credential.rawId),type:credential.type,
        authenticatorAttachment:credential.authenticatorAttachment,
        clientExtensionResults:credential.getClientExtensionResults(),
        response:enroll ? {clientDataJSON,attestationObject:encode(response.attestationObject),transports:response.getTransports?.()}
          : {clientDataJSON,authenticatorData:encode(response.authenticatorData),signature:encode(response.signature),userHandle:response.userHandle ? encode(response.userHandle) : null}};
    }
    if (!enroll && !matchingUserHandle(result.response?.userHandle, expectedUserHandle))
      throw Error('The selected passkey belongs to a different NAS account.');
    return JSON.stringify(result);
  } finally {if(passkeyController === controller)passkeyController=undefined;}
}

let meshMediaHandler;
const mediaStreams = new Set();
export function setMeshMediaHandler(handler) { meshMediaHandler = handler; }
navigator.serviceWorker?.addEventListener('message', async event => {
  if (event.data?.op !== 'bluefin-mesh-read') return;
  const port = event.ports?.[0];
  if (!port) return;
  const expected = new URL('./media-worker.js',document.baseURI).href;
  if (!meshMediaHandler || event.source !== navigator.serviceWorker.controller
      || event.source?.scriptURL !== expected || mediaStreams.size >= 4) {
    port.postMessage({type:'error'});port.close();return;
  }
  const message = event.data;
  if (typeof message.handle !== 'string' || !/^bluefin-mesh-v1:[a-f0-9]{64}$/.test(message.handle)
      || !['GET','HEAD'].includes(message.method) || typeof message.url !== 'string'
      || typeof message.range !== 'string') {
    port.postMessage({type:'error'});port.close();return;
  }
  const operation = {};
  mediaStreams.add(operation);
  let stream,reading=false,closed=false,idle;
  const finish = () => {
    clearTimeout(idle);closed=true;stream?.cancel();
    if (!reading && stream) {stream.free();stream=undefined;}
    mediaStreams.delete(operation);port.close();
  };
  const arm = () => {clearTimeout(idle);idle=setTimeout(finish,30000);};
  port.onmessage = async input => {
    if (input.data?.op === 'cancel') {finish();return;}
    if (input.data?.op !== 'pull' || reading || closed || !stream) {
      port.postMessage({type:'error'});finish();return;
    }
    reading=true;clearTimeout(idle);
    try {
      const bytes=await stream.next();
      if (closed) return;
      if (bytes === null) {port.postMessage({type:'end'});finish();}
      else if (bytes instanceof Uint8Array && bytes.byteLength > 0 && bytes.byteLength <= 8192) {
        port.postMessage({type:'chunk',bytes},[bytes.buffer]);arm();
      } else {port.postMessage({type:'error'});finish();}
    } catch (_) {if(!closed)port.postMessage({type:'error'});finish();}
    finally {
      reading=false;
      if (closed && stream) {stream.free();stream=undefined;}
    }
  };
  arm();
  try {
    stream=await meshMediaHandler(message.handle,message.method,message.url,message.range);
    if (closed) {stream.cancel();stream.free();stream=undefined;return;}
    const head=JSON.parse(stream.head());
    port.postMessage({type:'head',status:head.status,headers:head.headers});arm();
  } catch (_) {if(!closed)port.postMessage({type:'error'});finish();}
});

let lifecycleHandler;
let lifecycleChannel = null;
function persistentLifecycle() {
  if (!lifecycleChannel && typeof BroadcastChannel === 'function') {
    try {lifecycleChannel=new BroadcastChannel('bluefin-mesh-lifecycle-v1');lifecycleChannel.addEventListener('message',receiveLifecycle);} catch (_) {}
  }
  return lifecycleChannel;
}
function stopOutput(handle) {dispatchEvent(new CustomEvent('bluefin-mesh-retired',{detail:handle}));}
export function setMeshLifecycleHandler(handler) { lifecycleHandler=handler; }
export function notifyMeshRetiring(handle) {
  accountRevision++;
  stopOutput(handle);
  if (storageMode === 'persistent') persistentLifecycle()?.postMessage({type:'retire',handle});
}
export function stopMeshOutput(handle) {stopOutput(handle);}
function receiveLifecycle(event) {
  if (storageMode !== 'persistent') return;
  const value=event.data;
  if (value?.type === 'retire' && typeof value.handle === 'string'
      && /^bluefin-mesh-v1:[a-f0-9]{64}$/.test(value.handle)) {
    accountRevision++;stopOutput(value.handle);lifecycleHandler?.(value.handle).catch(()=>{});
  } else if (value?.type === 'journal') {accountRevision++;lifecycleHandler?.('').catch(()=>{});}
}
document.addEventListener('visibilitychange',()=>{
  if (document.visibilityState === 'visible') lifecycleHandler?.('').catch(()=>{});
});


// One document-owned recovery loop per installed Rust session. Every callback
// carries the local owner generation so an old result cannot revive a replaced
// account, closed page, or explicitly retired session.
let meshRecoveryHandler;
let meshPageExitHandler;
let recoveryPageRetired=false;
const meshRecoveryOwners=new Map();
const recoveryDelays=[1000,2000,4000,8000,15000,30000];
const recoveryVisible=()=>!document.hidden && document.visibilityState!=='hidden' && navigator.onLine!==false;
function recoveryCurrent(owner){return !recoveryPageRetired && meshRecoveryOwners.get(owner.handle)===owner;}
function recoveryStatus(owner,status){
  if(!recoveryCurrent(owner)||owner.status===status)return;
  owner.status=status;
  dispatchEvent(new CustomEvent('bluefin-mesh-status',{detail:{handle:owner.handle,state:status}}));
}
function scheduleRecovery(owner,delay){
  clearTimeout(owner.timer);owner.timer=null;
  if(!recoveryCurrent(owner)||owner.blocked||!recoveryVisible())return;
  owner.timer=setTimeout(()=>{owner.timer=null;runMeshRecovery(owner);},delay);
}
async function runMeshRecovery(owner){
  if(!recoveryCurrent(owner)||owner.blocked||owner.running||!meshRecoveryHandler||!recoveryVisible())return;
  owner.running=true;owner.pending=false;
  const changed=owner.changed;owner.changed=false;
  let result;
  try{result=await meshRecoveryHandler(owner.handle,owner.generation,changed,true);}
  catch(_){result='blocked';}
  owner.running=false;
  if(!recoveryCurrent(owner)||owner.blocked)return;
  if(result==='retired'){stopMeshRecovery(owner.handle,owner.generation);return;}
  if(result==='blocked'){
    owner.blocked=true;clearTimeout(owner.timer);owner.timer=null;
    recoveryStatus(owner,'blocked');return;
  }
  if(!recoveryVisible()){recoveryStatus(owner,navigator.onLine===false?'offline':'paused');return;}
  if(result==='healthy'){
    owner.failures=0;recoveryStatus(owner,'healthy');
    scheduleRecovery(owner,owner.pending?0:20000);
  }else if(result==='transient'){
    owner.changed=true;recoveryStatus(owner,'reconnecting');
    const delay=recoveryDelays[Math.min(owner.failures++,recoveryDelays.length-1)];
    scheduleRecovery(owner,owner.pending?0:delay);
  }else if(result==='busy'){
    scheduleRecovery(owner,1000);
  }else{
    owner.blocked=true;recoveryStatus(owner,'blocked');
  }
}
export function setMeshRecoveryHandler(handler){meshRecoveryHandler=handler;}
export function setMeshPageExitHandler(handler){meshPageExitHandler=handler;}
export function startMeshRecovery(handle,generation){
  if(recoveryPageRetired||typeof handle!=='string'||!/^bluefin-mesh-v1:[a-f0-9]{64}$/.test(handle)
      ||typeof generation!=='string'||!/^\d{1,20}$/.test(generation))return;
  const old=meshRecoveryOwners.get(handle);if(old)clearTimeout(old.timer);
  const owner={handle,generation,timer:null,running:false,waking:false,pending:false,changed:true,blocked:false,failures:0,status:''};
  meshRecoveryOwners.set(handle,owner);
  if(!recoveryVisible())recoveryStatus(owner,navigator.onLine===false?'offline':'paused');
  else scheduleRecovery(owner,0);
}
export function stopMeshRecovery(handle,generation){
  const owner=meshRecoveryOwners.get(handle);
  if(!owner||owner.generation!==generation)return;
  clearTimeout(owner.timer);meshRecoveryOwners.delete(handle);
}
function wakeRecovery(owner){
  if(!recoveryCurrent(owner)||owner.blocked)return;
  owner.changed=true;owner.pending=true;
  clearTimeout(owner.timer);owner.timer=null;
  if(!recoveryVisible()){recoveryStatus(owner,navigator.onLine===false?'offline':'paused');return;}
  if(!owner.running)scheduleRecovery(owner,0);
  else if(!owner.waking&&meshRecoveryHandler){
    // A stalled probe must not delay the signal that unblocks its relay.
    owner.waking=true;
    Promise.resolve(meshRecoveryHandler(owner.handle,owner.generation,true,false))
      .catch(()=>{}).finally(()=>{owner.waking=false;});
  }
}
export function meshTransportFailed(handle,generation,retryable){
  const owner=meshRecoveryOwners.get(handle);
  if(!owner||owner.generation!==generation||owner.blocked)return;
  if(retryable){recoveryStatus(owner,'reconnecting');wakeRecovery(owner);}
  else{owner.blocked=true;clearTimeout(owner.timer);owner.timer=null;recoveryStatus(owner,'blocked');}
}
function wakeMeshOwners(){for(const owner of meshRecoveryOwners.values())wakeRecovery(owner);}
addEventListener('online',wakeMeshOwners);
addEventListener('offline',wakeMeshOwners);
addEventListener('pageshow',wakeMeshOwners);
navigator.connection?.addEventListener?.('change',wakeMeshOwners);
document.addEventListener('visibilitychange',wakeMeshOwners);
addEventListener('pagehide',()=>{
  recoveryPageRetired=true;
  try{meshPageExitHandler?.();}
  finally{
    for(const owner of meshRecoveryOwners.values())clearTimeout(owner.timer);
    meshRecoveryOwners.clear();
  }
});

export async function copyMeshCode(value) {
  if (typeof value !== 'string' || value.length > 3072) throw Error('Invalid connection code');
  await navigator.clipboard.writeText(value);
}

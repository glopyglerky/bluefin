// Installed TV account custody. The native caller checks are shared with the
// peer owner; the account has its own lease, journal and installation key.
import {tvApplicationContext,readMeshPolicy} from './tv-device-links-platform.js';
import {notifyMeshRetiring as retireOutput} from './mesh-platform.js';
export {readMeshPolicy};
export {cancelMeshPasskey,copyMeshCode,setMeshLifecycleHandler,setMeshMediaHandler,
  setMeshRecoveryHandler,setMeshPageExitHandler,startMeshRecovery,stopMeshRecovery,
  meshTransportFailed,stopMeshOutput} from './mesh-platform.js';

const NAME='bluefin-tv-account-v1',LIMIT=131072;
let contextKey=null,databasePromise,held=false,acquiring,revision=0;
function current(){
  const value=tvApplicationContext();
  if(!held||contextKey!==value.key)throw Error('This page no longer owns the TV account.');
}
function request(value){return new Promise((resolve,reject)=>{
  const timer=setTimeout(()=>reject(Error('Protected account storage did not respond.')),5000);
  value.onsuccess=()=>{clearTimeout(timer);resolve(value.result);};
  value.onerror=()=>{clearTimeout(timer);reject(Error('Protected account storage is unavailable.'));};
});}
function database(){
  current();return databasePromise||=new Promise((resolve,reject)=>{
    const open=indexedDB.open(NAME,1);let expired=false;
    const timer=setTimeout(()=>{expired=true;reject(Error('Protected account storage did not respond.'));},5000);
    open.onupgradeneeded=()=>open.result.createObjectStore('vault');
    open.onsuccess=()=>{clearTimeout(timer);if(expired)open.result.close();else resolve(open.result);};
    open.onerror=open.onblocked=()=>{clearTimeout(timer);expired=true;reject(Error('Protected account storage is unavailable.'));};
  }).catch(error=>{databasePromise=undefined;throw error;});
}
async function transaction(db,work){
  current();return new Promise((resolve,reject)=>{
    const tx=db.transaction('vault','readwrite');
    const timer=setTimeout(()=>{try{tx.abort();}catch(_){}reject(Error('Protected account storage did not respond.'));},5000);
    tx.oncomplete=()=>{clearTimeout(timer);resolve();};
    tx.onabort=tx.onerror=()=>{clearTimeout(timer);reject(Error('The protected account changed or could not be saved.'));};
    try{work(tx.objectStore('vault'),tx);}catch(_){tx.abort();}
  });
}
async function key(db){
  let value=await request(db.transaction('vault').objectStore('vault').get('key'));current();
  if(value)return value;
  const generated=await crypto.subtle.generateKey({name:'AES-GCM',length:256},false,['encrypt','decrypt']);
  await transaction(db,store=>store.add(generated,'key'));
  value=await request(db.transaction('vault').objectStore('vault').get('key'));current();
  if(!value)throw Error('The protected account key is unavailable.');return value;
}
export async function selectMeshStorage(remember){
  if(remember!==true)throw Error('TV accounts require protected persistent storage.');
  const context=tvApplicationContext();
  if(held){current();return;}if(acquiring)return acquiring;
  contextKey=context.key;
  let ready,failed;acquiring=new Promise((resolve,reject)=>{ready=resolve;failed=reject;});
  // A page owns its account until document destruction. Suspending a protocol
  // or closing Connect never releases custody while another operation drains.
  navigator.locks.request(NAME,{mode:'exclusive',ifAvailable:true},async lease=>{
    if(!lease){failed(Error('This Bluefin TV account is already open in another page.'));return;}
    try{
      if(tvApplicationContext().key!==contextKey)throw Error('The installed TV application changed.');
      held=true;await database();ready();
    }catch(error){held=false;failed(error);return;}
    await new Promise(()=>{});
  }).catch(failed);
  try{await acquiring;}finally{acquiring=undefined;}
}
function aad(name){return new TextEncoder().encode(NAME+':'+name);}
async function read(name,limit=LIMIT){
  current();const db=await database(),secret=await key(db);
  const value=await request(db.transaction('vault').objectStore('vault').get(name));current();
  if(!value)return {revision:0,value:null};
  if(!Number.isSafeInteger(value.revision)||value.revision<1||value.revision>=Number.MAX_SAFE_INTEGER)
    throw Error('The saved TV account is invalid. It has not been replaced.');
  if(value.bytes===null)return {revision:value.revision,value:null};
  if(!(value.bytes instanceof ArrayBuffer)||value.bytes.byteLength>limit+16||
     !(value.iv instanceof Uint8Array)||value.iv.byteLength!==12)throw Error('Invalid protected TV account.');
  const plain=new Uint8Array(await crypto.subtle.decrypt({name:'AES-GCM',iv:value.iv,additionalData:aad(name)},secret,value.bytes));
  try{current();return {revision:value.revision,value:new TextDecoder('utf-8',{fatal:true}).decode(plain)};}
  finally{plain.fill(0);}
}
async function save(name,expected,serialized,limit=LIMIT){
  current();
  if(!Number.isSafeInteger(expected)||expected<0||expected>=Number.MAX_SAFE_INTEGER-1||
     (serialized!==null&&(typeof serialized!=='string'||!serialized.length)))throw Error('Invalid TV account journal.');
  const db=await database(),secret=await key(db),iv=crypto.getRandomValues(new Uint8Array(12));let bytes=null;
  if(serialized!==null){
    const plain=new TextEncoder().encode(serialized);
    try{if(plain.byteLength>limit)throw Error('TV account journal limit.');
      bytes=await crypto.subtle.encrypt({name:'AES-GCM',iv,additionalData:aad(name)},secret,plain);
    }finally{plain.fill(0);}
  }
  await transaction(db,(store,tx)=>{
    const old=store.get(name);old.onsuccess=()=>{
      try{current();if((old.result?.revision||0)!==expected){tx.abort();return;}
        store.put({revision:expected+1,iv,bytes},name);
      }catch(_){tx.abort();}
    };
  });
}
export async function loadMeshVault(){return JSON.stringify(await read('account'));}
export async function saveMeshVault(expected,value){await save('account',expected,value);revision++;}
export async function loadMeshApprovalOutbox(){return JSON.stringify(await read('approval-outbox'));}
export async function saveMeshApprovalOutbox(expected,value){await save('approval-outbox',expected,value);}
export async function loadOrCreateMeshInstallation(candidate){
  if(typeof candidate!=='string'||!candidate.length||new TextEncoder().encode(candidate).length>1024)
    throw Error('Invalid TV installation key.');
  const existing=await read('installation',1024);
  if(existing.value!==null)return existing.value;
  if(existing.revision!==0)throw Error('The TV installation identity has been cleared unexpectedly.');
  await save('installation',0,candidate,1024);
  return (await read('installation',1024)).value;
}
export function takeMeshLaunch(){tvApplicationContext();return '';}
export function meshRemembered(){return held;}
export function meshAccountRevision(){current();return Number.isSafeInteger(revision)?revision:NaN;}
export function clearEphemeralMeshVault(){revision++;}
export function notifyMeshRetiring(handle){revision++;retireOutput(handle);}

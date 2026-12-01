// Browser platform binding for explicitly selected, playable local audio.
// No URL import, provider fetch, account state, or peer cache is accepted.
const MAX_FILE=2*1024*1024*1024,MAX_SLICE=1024*1024;
const blobSize=Object.getOwnPropertyDescriptor(Blob.prototype,'size').get;
const blobSlice=Blob.prototype.slice,blobBuffer=Blob.prototype.arrayBuffer;
const fileName=Object.getOwnPropertyDescriptor(File.prototype,'name').get;
const files=new Map();
let importRevision=0;
const failure=()=>Error('The selected audio file is unavailable or changed.');
export function cancelOwnedPeerImport(){importRevision++;}
function deadline(promise,milliseconds){let timer;return Promise.race([promise,new Promise((_,reject)=>{timer=setTimeout(()=>reject(failure()),milliseconds);})]).finally(()=>clearTimeout(timer));}
async function checkAudio(file,revision){
 const audio=document.createElement('audio'),url=URL.createObjectURL(file);
 try{
  await new Promise((resolve,reject)=>{
   let timer;
   const cleanup=()=>{clearTimeout(timer);audio.removeEventListener('canplay',ready);audio.removeEventListener('error',bad);audio.removeEventListener('encrypted',bad);};
   const bad=()=>{cleanup();reject(Error('Choose playable, unprotected local audio.'));};
   const ready=()=>{cleanup();Number.isFinite(audio.duration)&&audio.duration>0&&revision===importRevision?resolve():reject(failure());};
   audio.addEventListener('canplay',ready);audio.addEventListener('error',bad);audio.addEventListener('encrypted',bad);
   timer=setTimeout(bad,10000);audio.preload='auto';audio.src=url;audio.load();
  });
 }finally{try{audio.pause();audio.removeAttribute('src');audio.load();}finally{URL.revokeObjectURL(url);}}
}
export async function openOwnedPeerFile(file){
 if(files.size)throw Error('Stop sharing the current song before selecting another.');
 // Native brand checks reject plain objects and URLs even if they copy a File's fields.
 let name,size;try{name=fileName.call(file);size=blobSize.call(file);}catch(_){throw Error('Choose a local audio file using the file picker.');}
 if(typeof name!=='string'||!name||name.length>4096||/[\/\\\x00-\x1f\x7f]/.test(name)||!Number.isSafeInteger(size)||size<1||size>MAX_FILE)throw failure();
 const revision=++importRevision;
 await checkAudio(file,revision);
 if(revision!==importRevision||files.size)throw failure();
 const handle=crypto.randomUUID().replaceAll('-','');
 files.set(handle,{file,size,active:0});
 return JSON.stringify({handle,name,bytes:size});
}
export async function readOwnedPeerFile(handle,offset,count){
 const entry=files.get(handle);
 if(!entry||!Number.isSafeInteger(offset)||!Number.isSafeInteger(count)||offset<0||count<1||count>MAX_SLICE||offset>=entry.size||entry.active>=4)throw failure();
 const end=Math.min(entry.size,offset+count);entry.active++;
 try{
  const bytes=await deadline(blobBuffer.call(blobSlice.call(entry.file,offset,end)),10000);
  if(files.get(handle)!==entry||bytes.byteLength!==end-offset)throw failure();
  return new Uint8Array(bytes);
 }finally{entry.active--;}
}
export function closeOwnedPeerFile(handle){files.delete(handle);}

let handler;
const streams=new Set();
export function setPeerMediaHandler(value){handler=value;}
navigator.serviceWorker?.addEventListener('message',async event=>{
 if(event.data?.op!=='bluefin-peer-read')return;
 const port=event.ports?.[0];if(!port)return;
 const data=event.data,expected=new URL('./media-worker.js',document.baseURI).href;
 if(!handler||event.source!==navigator.serviceWorker.controller||event.source?.scriptURL!==expected||streams.size>=4||
  !data||Object.keys(data).some(key=>!['op','handle','method','range'].includes(key))||
  typeof data.handle!=='string'||!/^bluefin-peer-v1:[a-f0-9]{64}$/.test(data.handle)||
  !['GET','HEAD'].includes(data.method)||typeof data.range!=='string'||data.range.length>128){
  port.postMessage({type:'error'});port.close();return;
 }
 const operation={};streams.add(operation);
 let stream,reading=false,closed=false,idle;
 const finish=()=>{clearTimeout(idle);closed=true;stream?.cancel();if(!reading&&stream){stream.free();stream=undefined;}streams.delete(operation);port.close();};
 const arm=()=>{clearTimeout(idle);idle=setTimeout(finish,30000);};
 port.onmessage=async input=>{
  if(input.data?.op==='cancel'){finish();return;}
  if(input.data?.op!=='pull'||reading||closed||!stream){port.postMessage({type:'error'});finish();return;}
  reading=true;clearTimeout(idle);
  try{
   const bytes=await stream.next();if(closed)return;
   if(bytes===null){port.postMessage({type:'end'});finish();}
   else if(bytes instanceof Uint8Array&&bytes.byteLength>0&&bytes.byteLength<=8192){port.postMessage({type:'chunk',bytes},[bytes.buffer]);arm();}
   else{port.postMessage({type:'error'});finish();}
  }catch(_){if(!closed)port.postMessage({type:'error'});finish();}
  finally{reading=false;if(closed&&stream){stream.free();stream=undefined;}}
 };
 arm();
 try{
  stream=await handler(data.handle,data.method,data.range);
  if(closed){stream.cancel();stream.free();stream=undefined;return;}
  const head=JSON.parse(stream.head());port.postMessage({type:'head',status:head.status,headers:head.headers});arm();
 }catch(_){if(!closed)port.postMessage({type:'error'});finish();}
});

// Anonymous metadata transport for YouTube's visible official player.
// Parsing, exact identity, Made for Kids metadata and freshness remain in Rust.
(() => {
'use strict';
const MAX_BODY=65536,MAX_INPUT=2048;
const aborted=()=>Object.assign(Error('This YouTube selection changed.'),{name:'AbortError'});
async function boundedBody(response,signal){
 if(!response.ok)throw Error('YouTube availability could not be checked (HTTP '+response.status+').');
 if(!/^application\/json(?:\s*;|$)/i.test(response.headers?.get('content-type')||''))throw Error('Invalid YouTube availability response.');
 if(Number(response.headers?.get('content-length'))>MAX_BODY)throw Error('YouTube availability response is too large.');
 if(!response.body?.getReader)throw Error('A bounded browser response reader is required.');
 const reader=response.body.getReader(),decoder=new TextDecoder('utf-8',{fatal:true}),parts=[];let size=0;
 const cancel=()=>{reader.cancel().catch(()=>{});};signal.addEventListener('abort',cancel,{once:true});
 try{
  for(;;){
   if(signal.aborted)throw aborted();const {done,value}=await reader.read();if(signal.aborted)throw aborted();if(done)break;
   size+=value.byteLength;if(size>MAX_BODY)throw Error('YouTube availability response is too large.');parts.push(decoder.decode(value,{stream:true}));
  }
  parts.push(decoder.decode());return parts.join('');
 }finally{signal.removeEventListener('abort',cancel);await reader.cancel().catch(()=>{});reader.releaseLock();}
}
function create(options){
 const prepared=new WeakMap();
 async function prepare(input){
  if(typeof input!=='string'||input.trim().length>MAX_INPUT)throw Error('Enter a public YouTube video or playlist link.');
  const engine=await options.engine();
  if(typeof engine?.webPublicYouTubePrepare!=='function'||typeof engine?.webPublicYouTubeComplete!=='function')throw Error('Reload Bluefin to load YouTube playback.');
  const request=JSON.stringify({operation:'youtubePublicPrepare',input:input.trim()});
  const selection=Object.freeze(JSON.parse(engine.webPublicYouTubePrepare(request)));
  if(selection?.schemaVersion!==1||!['video','playlist'].includes(selection.kind)||typeof selection.id!=='string'||!selection.id||selection.id.length>80||typeof selection.watchUrl!=='string')throw Error('Invalid YouTube selection.');
  prepared.set(selection,{engine,request});return selection;
 }
 function complete(selection,body){
  const entry=prepared.get(selection);if(!entry)throw Error('Reopen this YouTube selection.');
  const result=JSON.parse(entry.engine.webPublicYouTubeComplete(entry.request,body));
  if(typeof result?.allowed!=='boolean'||!result.eligibility)throw Error('Invalid YouTube playback check.');
  return result;
 }
 function allowed(selection,eligibility){
  try{return complete(selection,JSON.stringify(eligibility)).allowed===true;}catch{return false;}
 }

 const sources=new WeakMap();
 async function prepareSource(input){
  if(typeof input!=='string'||!input.trim()||input.trim().length>MAX_INPUT)throw Error('Enter a public YouTube channel, handle or playlist.');
  const engine=await options.engine();
  if(typeof engine?.webPublicYouTubeSourcePrepare!=='function'||typeof engine?.webPublicYouTubeSourceComplete!=='function')throw Error('Reload Bluefin to load YouTube catalogs.');
  const request=JSON.stringify({operation:'youtubePublicSourcePrepare',input:input.trim()});
  const source=Object.freeze(JSON.parse(engine.webPublicYouTubeSourcePrepare(request)));
  if(source?.schemaVersion!==1||!['channel','handle','playlist'].includes(source.kind)||typeof source.id!=='string'||!source.id||source.id.length>120||typeof source.watchUrl!=='string')throw Error('Invalid YouTube source.');
  sources.set(source,{engine,request});return source;
 }
 async function browse(source,cursor=null,parentSignal){
  const entry=sources.get(source);if(!entry)throw Error('Reopen this YouTube source.');
  if(cursor!==null&&(typeof cursor!=='string'||!/^[a-f0-9]{32}$/.test(cursor)))throw Error('Reopen this YouTube catalog page.');
  const origin=new URL(options.origin());
  if(origin.protocol!=='https:'||origin.username||origin.password||origin.origin==='null')throw Error('Open Bluefin over HTTPS to browse YouTube.');
  const url=new URL('/Bluefin/Public/YouTube/Catalog/'+encodeURIComponent(source.kind)+'/'+encodeURIComponent(source.id),origin.origin);
  if(cursor!==null)url.searchParams.set('cursor',cursor);
  const controller=new AbortController(),abort=()=>controller.abort();
  parentSignal?.addEventListener('abort',abort,{once:true});if(parentSignal?.aborted)abort();
  const timer=setTimeout(abort,30000);
  try{
   if(controller.signal.aborted)throw aborted();
   const response=await (options.fetch||fetch)(url.href,{method:'GET',credentials:'omit',redirect:'error',cache:'no-store',mode:'same-origin',
    referrerPolicy:'no-referrer',headers:{Accept:'application/json'},signal:controller.signal});
   const body=await boundedBody(response,controller.signal);if(controller.signal.aborted)throw aborted();
   const page=JSON.parse(entry.engine.webPublicYouTubeSourceComplete(entry.request,body));
   if(page?.schemaVersion!==1||!Array.isArray(page.items)||page.items.length>20||!['ready','notConfigured','notFound','unavailable','cursorExpired'].includes(page.availability))throw Error('Invalid YouTube catalog page.');
   return page;
  }finally{clearTimeout(timer);parentSignal?.removeEventListener('abort',abort);}
 }

 async function eligibility(selection,parentSignal){
  if(!prepared.has(selection))throw Error('Reopen this YouTube selection.');
  const origin=new URL(options.origin());
  if(origin.protocol!=='https:'||origin.username||origin.password||origin.origin==='null')throw Error('Open Bluefin over HTTPS to check YouTube playback.');
  const url=new URL('/Bluefin/Public/YouTube/'+encodeURIComponent(selection.kind)+'/'+encodeURIComponent(selection.id),origin.origin);
  const controller=new AbortController(),abort=()=>controller.abort();
  parentSignal?.addEventListener('abort',abort,{once:true});if(parentSignal?.aborted)abort();
  const timer=setTimeout(abort,12000);
  try{
   if(controller.signal.aborted)throw aborted();
   const response=await (options.fetch||fetch)(url.href,{method:'GET',credentials:'omit',redirect:'error',cache:'no-store',mode:'same-origin',
    referrerPolicy:'no-referrer',headers:{Accept:'application/json'},signal:controller.signal});
   const body=await boundedBody(response,controller.signal);if(controller.signal.aborted)throw aborted();
   return complete(selection,body).eligibility;
  }finally{clearTimeout(timer);parentSignal?.removeEventListener('abort',abort);}
 }
 return {prepare,eligibility,allowed,prepareSource,browse};
}
globalThis.BluefinPublicYouTube={create};
})();

'use strict';
// The SDK module has one worker and one pending slot. Both app-owned Rust
// authorities share this short-call queue; network jobs remain inside Rust.
function create(resolveNative){
  const normal=[],urgent=[];let running=false;
  const aborted=()=>Object.assign(Error('The TV account operation was retired before submission.'),{name:'AbortError'});
  function classify(action,text){
    let operation;
    if(action==='account'){try{operation=JSON.parse(text)?.op;}catch(_){} }
    const retirement=action==='account'&&['suspend','logout','discard'].includes(operation);
    const cleanup=retirement||action==='accountCancel'||action==='account'&&operation==='stopMedia'||
      ['close','hide','retire','forget','stopAudio','revokeAudio'].includes(action);
    return {retirement,cleanup};
  }
  function pump(){
    if(running)return;const entry=urgent.shift()||normal.shift();if(!entry)return;
    running=true;
    Promise.resolve().then(()=>{
      const native=resolveNative();if(!native)throw Error('The native Bluefin account and device module is unavailable in this build.');
      return native.invoke(entry.action,entry.text);
    }).then(entry.resolve,entry.reject).finally(()=>{running=false;pump();});
  }
  return {invoke(action,text){
    if(typeof action!=='string'||action.length>32||typeof text!=='string'||text.length>65536)return Promise.reject(Error('Invalid native Bluefin request.'));
    const {retirement,cleanup}=classify(action,text);
    if(retirement){
      // A queued Resume must never run after the Suspend that retired its
      // presentation. Explicit cleanup remains runnable and coalesces below.
      for(let n=normal.length-1;n>=0;n--){const entry=normal[n];
        if(entry.action==='account'||entry.action==='accountPoll'){normal.splice(n,1);entry.reject(aborted());}
      }
    }
    const queue=cleanup?urgent:normal;
    if(cleanup){const existing=urgent.find(entry=>entry.action===action&&entry.text===text);if(existing)return existing.promise;}
    if(queue.length>=(cleanup?16:32))return Promise.reject(Error('The native Bluefin command queue is full.'));
    let resolve,reject;const promise=new Promise((yes,no)=>{resolve=yes;reject=no;});
    queue.push({action,text,resolve,reject,promise});pump();return promise;
  }};
}
module.exports={create};

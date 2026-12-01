/* Checked YouTube catalog DTO and bounded metadata window. No media extraction or player authority.
 * This exact adapter is packaged in both the web and Vega runtimes; parity is checked by the TV suite.
 */
(function(root,factory){
  var api=factory();
  if(typeof module==='object'&&module.exports)module.exports=api;
  else root.BluefinYouTubeCatalog=api;
}(typeof globalThis!=='undefined'?globalThis:this,function(){
  'use strict';
  var PAGE=20,MAX=65536,MAX_POINTS=2048;
  function fail(message){throw Error(message||'The YouTube catalog response is invalid.');}
  function keys(value,expected){return !!value&&typeof value==='object'&&!Array.isArray(value)&&Object.keys(value).sort().join(',')===expected.slice().sort().join(',');}
  function copy(value){return JSON.parse(JSON.stringify(value));}
  function bytes(text){
    var size=0;for(var i=0;i<text.length;i++){var c=text.charCodeAt(i);
      if(c>=0xd800&&c<=0xdbff){var next=text.charCodeAt(++i);if(!(next>=0xdc00&&next<=0xdfff))fail();size+=4;}
      else if(c>=0xdc00&&c<=0xdfff)fail();else size+=c<128?1:c<2048?2:3;
    }return size;
  }
  function playlist(id){return typeof id==='string'&&id.length>=12&&id.length<=80&&/^(PL|UU|OLAK5uy_)[A-Za-z0-9_-]+$/.test(id);}
  function video(id){return typeof id==='string'&&/^[A-Za-z0-9_-]{11}$/.test(id);}
  function cursor(value){return typeof value==='string'&&/^[a-f0-9]{32}$/.test(value);}
  function handle(id){
    if(typeof id!=='string'||Array.from(id).length<1||Array.from(id).length>30)return false;
    try{return new RegExp('^[\\p{Alphabetic}\\p{Number}](?:[\\p{Alphabetic}\\p{Number}._-]*[\\p{Alphabetic}\\p{Number}])?$','u').test(id);}
    catch(_){return /^[A-Za-z0-9](?:[A-Za-z0-9._-]*[A-Za-z0-9])?$/.test(id);}
  }
  function identity(kind,id){
    var url;
    if(kind==='channel'&&typeof id==='string'&&/^UC[A-Za-z0-9_-]{22}$/.test(id))url='https://www.youtube.com/channel/'+id;
    else if(kind==='playlist'&&playlist(id))url='https://www.youtube.com/playlist?list='+id;
    else if(kind==='handle'&&handle(id))url='https://www.youtube.com/@'+encodeURIComponent(id);
    else fail('Enter a public YouTube channel, handle or playlist.');
    return {schemaVersion:1,kind:kind,id:id,watchUrl:url};
  }
  function source(value){
    if(!keys(value,['schemaVersion','kind','id','watchUrl'])||value.schemaVersion!==1)fail();
    var canonical=identity(value.kind,value.id);
    if(value.watchUrl!==canonical.watchUrl)fail('The YouTube source identity changed.');
    return canonical;
  }
  function prepare(input){
    if(typeof input!=='string'||!input.length||bytes(input)>2048||/[\u0000-\u0020\u007f-\u009f\\#]/.test(input))fail('Enter a public YouTube channel, handle or playlist.');
    if(/^UC[A-Za-z0-9_-]{22}$/.test(input))return identity('channel',input);
    if(playlist(input))return identity('playlist',input);
    if(input[0]==='@')return identity('handle',input.slice(1));
    var parsed=new URL(input);
    if(parsed.protocol!=='https:'||['youtube.com','www.youtube.com','m.youtube.com'].indexOf(parsed.hostname)<0||parsed.username||parsed.password||parsed.port||parsed.hash)fail('Use an original YouTube source address.');
    var path=parsed.pathname.replace(/\/$/,'').replace(/\/(videos|featured)$/,'');
    var pairs=Array.from(parsed.searchParams.entries()),seen={};
    pairs.forEach(function(pair){if(seen[pair[0]])fail();seen[pair[0]]=true;});
    if(path==='/playlist'){
      if(pairs.some(function(pair){return pair[0]!=='list'&&pair[0]!=='si';}))fail();
      var list=parsed.searchParams.get('list');
      if(!playlist(list))fail();
      var share=parsed.searchParams.get('si');
      if(share!==null&&!/^[A-Za-z0-9_-]{1,128}$/.test(share))fail();
      return identity('playlist',list);
    }
    if(pairs.some(function(pair){return pair[0]!=='si'||!/^[A-Za-z0-9_-]{1,128}$/.test(pair[1]);}))fail();
    if(path.indexOf('/channel/')===0)return identity('channel',path.slice(9));
    if(path.indexOf('/@')===0)return identity('handle',decodeURIComponent(path.slice(2)));
    fail('Enter a channel, handle or playlist. Videos open in the official YouTube app.');
  }
  function same(a,b){return a.kind===b.kind&&a.id===b.id&&a.watchUrl===b.watchUrl&&a.schemaVersion===b.schemaVersion;}
  function selection(value){
    if(!keys(value,['schemaVersion','kind','id','startSeconds','watchUrl'])||value.schemaVersion!==1||
      value.kind!=='video'||!video(value.id)||value.startSeconds!==0||value.watchUrl!=='https://www.youtube.com/watch?v='+value.id)fail('The YouTube video identity changed.');
    return copy(value);
  }
  function eligibility(value,selected,now){
    if(!keys(value,['schemaVersion','kind','id','availability','videos','checkedAt','expiresAt'])||value.schemaVersion!==1||
      value.kind!=='video'||value.id!==selected.id||!Array.isArray(value.videos)||
      ['ready','notConfigured','notFound','notEmbeddable','unavailable','playlistTooLarge'].indexOf(value.availability)<0)fail();
    if(value.availability==='ready'){
      if(value.videos.length!==1||!keys(value.videos[0],['videoId','madeForKids'])||
        value.videos[0].videoId!==selected.id||typeof value.videos[0].madeForKids!=='boolean'||
        !Number.isSafeInteger(value.checkedAt)||!Number.isSafeInteger(value.expiresAt)||
        value.checkedAt<0||value.checkedAt>now+30||value.expiresAt<=now||value.expiresAt<=value.checkedAt||value.expiresAt-value.checkedAt>300)fail('Refresh this source; its YouTube metadata is incomplete or expired.');
    }else if(value.videos.length||value.checkedAt!==null||value.expiresAt!==null)fail();
    return copy(value);
  }
  function page(value,expected,now){
    expected=source(expected);
    if(!keys(value,['schemaVersion','source','availability','items','nextCursor'])||value.schemaVersion!==1||
      !same(source(value.source),expected)||['ready','notConfigured','notFound','unavailable','cursorExpired'].indexOf(value.availability)<0||
      !Array.isArray(value.items)||value.items.length>PAGE||value.nextCursor!==null&&!cursor(value.nextCursor))fail();
    if(value.availability!=='ready'&&(value.items.length||value.nextCursor!==null))fail();
    var rows=value.items.map(function(row){
      if(!keys(row,['title','selection','eligibility'])||typeof row.title!=='string'||!row.title.trim()||bytes(row.title)>640||/[\u0000-\u001f\u007f-\u009f]/.test(row.title))fail();
      var selected=selection(row.selection);
      return {title:row.title,selection:selected,eligibility:eligibility(row.eligibility,selected,now)};
    });
    return {schemaVersion:1,source:expected,availability:value.availability,items:rows,nextCursor:value.nextCursor};
  }
  function message(value){
    if(value==='notConfigured')return 'The YouTube catalog service is unavailable. Open the original source on YouTube.';
    if(value==='notFound')return 'This YouTube source is unavailable or private.';
    if(value==='cursorExpired')return 'This YouTube page expired. Refresh the source to begin again.';
    if(value==='ready')return 'YouTube returned no public videos on this page.';
    return 'YouTube could not load this page. Retry or open the original source.';
  }
  function origin(raw){
    var url=new URL(raw);
    if(url.protocol!=='https:'||url.username||url.password||url.search||url.hash||url.pathname!=='/'||url.port&&url.port!=='443')fail('The public catalog service configuration is invalid.');
    return url.origin;
  }
  function path(value,next){
    value=source(value);if(next!==null&&next!==undefined&&!cursor(next))fail('Invalid YouTube page cursor.');
    return '/Bluefin/Public/YouTube/Catalog/'+value.kind+'/'+encodeURIComponent(value.id)+(next?'?cursor='+next:'');
  }
  function aborted(){var error=Error('This YouTube source was closed or changed.');error.name='AbortError';return error;}
  async function read(options){
    var selected=source(options.source),url=origin(options.origin)+path(selected,options.cursor),controller=new AbortController();
    function live(){if(controller.signal.aborted||options.signal&&options.signal.aborted||options.current&&!options.current())throw aborted();}
    function cancel(){controller.abort();}
    live();if(options.signal)options.signal.addEventListener('abort',cancel,{once:true});
    var timer,deadline=new Promise(function(_,reject){timer=setTimeout(function(){controller.abort();reject(Error('YouTube did not respond in time. Retry or open its original source.'));},30000);});
    var work=(async function(){
      live();
      var response=await options.fetch(url,{method:'GET',credentials:'omit',redirect:'error',referrerPolicy:'no-referrer',cache:'no-store',headers:{Accept:'application/json'},signal:controller.signal});
      live();
      if(response.redirected||response.url&&response.url!==url)fail('The public YouTube service redirected this request.');
      if(!response.ok){var failure=Error('The YouTube catalog is unavailable ('+response.status+').');failure.status=response.status;throw failure;}
      if(Number(response.headers.get('content-length'))>MAX)fail('The YouTube page exceeds the TV limit.');
      var text='';
      if(response.body&&response.body.getReader&&typeof TextDecoder==='function'){
        var reader=response.body.getReader(),decoder=new TextDecoder('utf-8',{fatal:true}),size=0;
        while(true){var part=await reader.read();live();if(part.done)break;size+=part.value.byteLength;if(size>MAX){await reader.cancel();fail('The YouTube page exceeds the TV limit.');}text+=decoder.decode(part.value,{stream:true});}
        text+=decoder.decode();
      }else{text=await response.text();live();if(bytes(text)>MAX)fail('The YouTube page exceeds the TV limit.');}
      live();return page(JSON.parse(text),selected,Math.floor(Date.now()/1000));
    }());
    try{return await Promise.race([work,deadline]);}
    finally{clearTimeout(timer);controller.abort();if(options.signal)options.signal.removeEventListener('abort',cancel);}
  }
  function windowState(value){return {source:source(value),known:[{index:0,cursor:null,start:0}],pages:[]};}
  function add(state,point,value){
    var known=state.known[point.index];
    if(!known||known.cursor!==point.cursor||known.start!==point.start||!same(state.source,value.source)||value.availability!=='ready'||value.items.length>PAGE)fail();
    if(Object.prototype.hasOwnProperty.call(known,'count')){
      if(known.count!==value.items.length)fail('The YouTube page changed size. Refresh the source to keep its order.');
      // The service issues a fresh continuation on every fetch. Backfill uses
      // the original discovered cursor chain until explicit Refresh.
    }else{
      if(value.nextCursor){
        if(!cursor(value.nextCursor)||state.known.some(function(p){return p.cursor===value.nextCursor;}))fail('YouTube repeated its page cursor.');
        if(point.index>=MAX_POINTS-1)fail('Open this large source in the official YouTube app to continue.');
        state.known.push({index:point.index+1,cursor:value.nextCursor,start:point.start+value.items.length});
      }
      known.count=value.items.length;
    }
    var successor=state.known[point.index+1],stored=copy(value);
    stored.nextCursor=successor?successor.cursor:null;
    state.pages=state.pages.filter(function(p){return p.point.index!==point.index;});
    state.pages.push({point:{index:known.index,cursor:known.cursor,start:known.start},value:stored});
    state.pages.sort(function(a,b){return a.point.index-b.point.index;});
    var anchor=state.pages.findIndex(function(p){return p.point.index===point.index;}),left=anchor,right=anchor;
    while(left>0&&state.pages[left-1].point.index+1===state.pages[left].point.index)left--;
    while(right+1<state.pages.length&&state.pages[right].point.index+1===state.pages[right+1].point.index)right++;
    state.pages=state.pages.slice(left,right+1);
    while(state.pages.length>4){if(state.pages[0].point.index===point.index)state.pages.pop();else state.pages.shift();}
    return state;
  }
  function rows(state){return state.pages.reduce(function(all,p){return all.concat(p.value.items.map(function(row,index){return {key:p.point.index+'/'+index,number:p.point.start+index+1,value:row};}));},[]);}
  function earlier(state){return state.pages.length?state.known[state.pages[0].point.index-1]||null:null;}
  function next(state){var p=state.pages[state.pages.length-1];return p&&p.value.nextCursor?state.known[p.point.index+1]||null:null;}
  async function load(state,point,fetchPage,current,publish){
    var target=point;
    for(var index=0;index<5;index++){
      if(!current())throw aborted();
      var value=await fetchPage(target.cursor);
      if(!current())throw aborted();
      if(value.availability!=='ready')return value;
      add(state,target,value);if(publish)publish();
      // Backfill can leave later pages resident. Continue directly after the
      // page just fetched, never after the end of that resident window.
      var successor=state.known[target.index+1]||null;
      if(value.items.length||!successor)return value;
      target=successor;
    }
    fail('YouTube returned five empty pages. Retry the next page or refresh this source.');
  }
  return {prepare:prepare,source:source,page:page,selection:selection,path:path,read:read,message:message,window:windowState,add:add,rows:rows,earlier:earlier,next:next,load:load};
}));

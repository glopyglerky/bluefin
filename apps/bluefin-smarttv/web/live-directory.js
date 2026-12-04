/* Native-view guards for the shared Rust public channel directory. */
(function(root,factory){if(typeof module==='object'&&module.exports)module.exports=factory();else root.BluefinLiveDirectory=factory();}(typeof window!=='undefined'?window:this,function(){
  'use strict';
  var provider='iptv-org',source='https://iptv-org.github.io/',rights='https://github.com/iptv-org/iptv#legal';
  function url(value){
    if(typeof value!=='string'||value.length>4096||/[\u0000-\u0020\\]/.test(value))throw Error('Invalid public channel address.');
    var parsed=new URL(value),host=parsed.hostname.toLowerCase();
    if(parsed.protocol!=='https:'||parsed.username||parsed.password||parsed.hash||parsed.port&&parsed.port!=='443'||host.indexOf('.')<0||host.indexOf(':')>=0||/^[0-9.]+$/.test(host)||/\.(local|localhost|internal|invalid|lan|home|onion)$/.test(host))throw Error('Invalid public channel address.');
    parsed.searchParams.forEach(function(_,key){if(/^(token|access_token|auth|authorization|api_key|apikey|password|passwd|secret|key|hdnea|hdnts|signature|sig)$/i.test(key))throw Error('Public channels cannot carry credentials.');});
    return parsed;
  }
  function id(value){return typeof value==='string'&&/^public-live-iptv-[a-f0-9]{24}$/.test(value);}
  function text(value,limit){return typeof value==='string'&&value.length<=limit&&!/[\u0000-\u001f]/.test(value);}
  function channel(value,expected){
    if(!value||Object.keys(value).filter(function(k){return k!=='artworkUrl';}).sort().join(',')!==['id','name','description','streamUrl','sourceUrl','licenseUrl','credit','country','categories'].sort().join(',')||
      !id(value.id)||expected&&value.id!==expected||!text(value.name,512)||!value.name||!text(value.description,4096)||!text(value.credit,2048)||
      !/^[A-Z]{2}$/.test(value.country||'')||value.licenseUrl!==rights||!Array.isArray(value.categories)||value.categories.length>16||!value.categories.every(function(x){return text(x,64);}))throw Error('The public channel identity is invalid.');
    if(!/\.m3u8$/i.test(url(value.streamUrl).pathname))throw Error('This channel has no admitted public HLS stream.');
    url(value.sourceUrl);if(value.artworkUrl!=null)url(value.artworkUrl);return value;
  }
  function page(value,country){
    if(!value||value.schema!==1||value.providerId!==provider||!Array.isArray(value.items)||value.items.length>40||
      !Number.isSafeInteger(value.total)||value.total<0||value.total>50000||value.sourceUrl!==source||!text(value.notice,4096)||
      value.nextCursor!==null&&value.nextCursor!==undefined&&!/^iptv:[1-9][0-9]{0,4}:[a-f0-9]{16}$/.test(value.nextCursor))throw Error('The public channel page is invalid.');
    if(value.total<value.items.length)throw Error('The public directory count is invalid.');
    if(value.nextCursor){var offset=Number(value.nextCursor.split(':')[1]);if(offset%40!==0||offset>value.total)throw Error('The public directory cursor is invalid.');}
    var seen={};value.items.forEach(function(item){channel(item);if(seen[item.id]||country!=='unselected'&&item.country!==country)throw Error('The directory returned a repeated or differently filtered channel.');seen[item.id]=true;});
    return value;
  }
  function plan(value){
    channel(value);
    var item={id:value.id,sourceId:provider,title:value.name,creator:'Broadcaster',description:value.description,kind:'tvChannel',hasChildren:false,
      sourceUrl:value.sourceUrl,license:{name:'Broadcaster rights',label:'Broadcaster rights',url:rights},attribution:value.credit,allowedCountries:[],permittedActions:['play','openSource']};
    return {schema:1,sourceId:provider,itemId:item.id,item:item,streamUrl:value.streamUrl,mimeType:'application/vnd.apple.mpegurl'};
  }
  function guidePrograms(value, ids) {
    if (!value || !Array.isArray(value.programs) || value.programs.length > 4096) throw Error('Invalid programme guide.');
    var rows = {};
    ids.forEach(function(id) { rows[id] = []; });
    value.programs.forEach(function(p) {
      if (!p || !Object.prototype.hasOwnProperty.call(rows, p.channelId) || typeof p.title !== 'string' || !p.title.trim() || p.title.length > 1024) return;
      var start = Date.parse(p.start), end = Date.parse(p.end);
      if (!Number.isFinite(start) || !Number.isFinite(end) || end <= start) return;
      rows[p.channelId].push({title:p.title.trim(),start:start,end:end,description:typeof p.description === 'string' ? p.description.slice(0,4096) : ''});
    });
    Object.keys(rows).forEach(function(id) { rows[id].sort(function(a,b) { return a.start - b.start || a.end - b.end; }); });
    return rows;
  }
  function nowNext(entries, now) {
    var present = null, next = null;
    (entries || []).forEach(function(p) {
      if (p.start <= now && now < p.end && (!present || present.start < p.start)) present = p;
      if (p.start > now && (!next || p.start < next.start)) next = p;
    });
    return {now:present,next:next};
  }
  function guideTime(ms) {
    return new Date(ms).toLocaleTimeString(undefined,{hour:'numeric',minute:'2-digit'});
  }
  return {guidePrograms:guidePrograms,nowNext:nowNext,guideTime:guideTime,provider:provider,channel:channel,page:page,plan:plan,id:id,url:url};
}));

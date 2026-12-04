/* Thin TV views over the portable Rust catalog policy. No account data enters public requests. */
(function () {
  'use strict';
  var KEY='bluefin.tv.public.v1', MAX=2097152;
  var LEAGUES=[['nhl','NHL'],['nfl','NFL'],['nba','NBA'],['mlb','MLB'],['wnba','WNBA'],['epl','Premier League'],['mls','MLS']];
  function clone(value){return JSON.parse(JSON.stringify(value));}
  function abort(){var e=new Error('This view was closed.');e.name='AbortError';return e;}
  function id(value){return typeof value==='string'&&value.length>0&&value.length<=256&&!/[\u0000-\u001f]/.test(value);}
  function completeBook(item){return !item.hasChildren&&item.kind==='book'&&item.permittedActions.indexOf('read')>=0;}
  function readableImage(item){return !item.hasChildren&&item.kind==='image'&&item.permittedActions.indexOf('download')>=0;}
  function validFollowTarget(value){
    if(!value||Object.keys(value).sort().join(',')!=='competitionId,participantId,participantKind')return false;
    var parts=typeof value.competitionId==='string'?value.competitionId.split(':'):[];
    function segment(s,dotted){return typeof s==='string'&&s.length>=1&&s.length<=64&&
      /^[a-z0-9]/.test(s)&&!(dotted?/[^a-z0-9._-]/:/[^a-z0-9-]/).test(s)&&
      !/[\u0000-\u001f\u007f-\u009f]/.test(s)&&s.indexOf('..')<0&&s.slice(-1)!=='.';}
    return parts.length===3&&parts[0]==='espn'&&segment(parts[1],false)&&segment(parts[2],true)&&
      ['team','athlete','roster'].indexOf(value.participantKind)>=0&&typeof value.participantId==='string'&&
      /^[A-Za-z0-9_-]{1,64}$/.test(value.participantId)&&!/[\u0000-\u001f\u007f-\u009f]/.test(value.participantId);
  }
  function followTargetKey(value){return JSON.stringify([value.competitionId,value.participantKind,value.participantId]);}
  function legacyFollowTarget(key){
    var match=/^espn:(nhl|nfl|nba|mlb|wnba|epl|mls):team:([0-9]{1,20})$/.exec(key);
    if(!match||match[0]!==key)return null;
    var mapping={nhl:'hockey:nhl',nfl:'football:nfl',nba:'basketball:nba',mlb:'baseball:mlb',
      wnba:'basketball:wnba',epl:'soccer:eng.1',mls:'soccer:usa.1'};
    return {competitionId:'espn:'+mapping[match[1]],participantKind:'team',participantId:match[2]};
  }
  function canonicalLegacyFollowKey(target){
    if(target.participantKind!=='team'||!/^[0-9]{1,20}$/.test(target.participantId))return null;
    var mapping={'espn:hockey:nhl':'nhl','espn:football:nfl':'nfl','espn:basketball:nba':'nba','espn:baseball:mlb':'mlb',
      'espn:basketball:wnba':'wnba','espn:soccer:eng.1':'epl','espn:soccer:usa.1':'mls'};
    return mapping[target.competitionId]?'espn:'+mapping[target.competitionId]+':team:'+target.participantId:null;
  }
  function followLabel(label){
    var value=label.slice(0,128),last=value.charCodeAt(value.length-1);
    if(last>=0xd800&&last<=0xdbff)value=value.slice(0,-1);
    return value;
  }
  function defaults(){return {schema:1,enabled:true,country:'unselected',directoryCountry:'unselected',overrides:{},directoryEnabled:true,removed:[],custom:[],league:'nhl',following:[],followTargets:[],followNames:{}};}
  function load(storage){
    var raw;try{raw=storage&&storage.getItem(KEY);}catch(_){return defaults();}
    if(!raw)return defaults();
    try{
      if(new TextEncoder().encode(raw).length>65536)throw Error('limit');
      var p=JSON.parse(raw);if(p&&p.followTargets===undefined)p.followTargets=[];if(p&&p.followNames===undefined)p.followNames={};if(p&&p.directoryEnabled===undefined)p.directoryEnabled=true;if(p&&p.directoryCountry===undefined)p.directoryCountry='unselected';
      if(!p||p.schema!==1||typeof p.enabled!=='boolean'||typeof p.directoryEnabled!=='boolean'||!/^unselected$|^[A-Z]{2}$/.test(p.country)||!/^unselected$|^[A-Z]{2}$/.test(p.directoryCountry)||
        !p.overrides||typeof p.overrides!=='object'||Array.isArray(p.overrides)||Object.keys(p.overrides).length>128||
        !Array.isArray(p.removed)||p.removed.length>2000||!p.removed.every(id)||
        !Array.isArray(p.custom)||p.custom.length>32||!Array.isArray(p.following)||p.following.length>256||
        !p.following.every(function(x){return !!legacyFollowTarget(x);})||
        !LEAGUES.some(function(x){return x[0]===p.league;})||
        !Array.isArray(p.followTargets)||p.followTargets.length>256||!p.followTargets.every(validFollowTarget)||
        new Set(p.followTargets.map(followTargetKey)).size!==p.followTargets.length||
        !p.followNames||typeof p.followNames!=='object'||Array.isArray(p.followNames)||Object.keys(p.followNames).length>256||
        !Object.keys(p.followNames).every(function(k){return typeof p.followNames[k]==='string'&&p.followNames[k].length<=128&&!/[\u0000-\u001f\u007f-\u009f]/.test(p.followNames[k]);}))throw Error('invalid');
      Object.keys(p.overrides).forEach(function(k){if(!id(k)||typeof p.overrides[k]!=='boolean')throw Error('invalid');});
      var combined=new Set(p.followTargets.map(followTargetKey));
      p.following.forEach(function(key){combined.add(followTargetKey(legacyFollowTarget(key)));});
      if(combined.size>256)throw Error('following limit');
      return p;
    }catch(_){var safe=defaults();safe.enabled=false;return safe;}
  }
  function createClient(options){
    var policy=options.policy, storage=options.storage, transport=options.fetch||window.fetch.bind(window);
    var prefs=load(storage), sources=[], generation=0, controllers=[], backoff={};
    function context(){return options.context?options.context():'';}
    function cancel(){generation++;controllers.slice().forEach(function(x){x.abort();});}
    function save(){var raw=JSON.stringify(prefs);if(raw.length>65536)throw Error('The saved source list is full.');try{if(storage)storage.setItem(KEY,raw);}catch(_){if(options.notice)options.notice('These preferences could not be saved on this TV.');}}
    function snapshot(){return clone(prefs);}
    function source(sourceId){return sources.find(function(x){return x.id===sourceId;});}
    function available(sourceId){
      var s=source(sourceId);return !!(prefs.enabled&&s&&s.eligibility&&s.eligibility.eligible&&
        (Object.prototype.hasOwnProperty.call(prefs.overrides,sourceId)?prefs.overrides[sourceId]:s.defaultEnabled));
    }
    function removed(item){return prefs.removed.indexOf(item.sourceId+'/'+item.id)>=0;}
    function visible(item){return available(item.sourceId)&&!removed(item)&&Array.isArray(item.allowedCountries)&&(!item.allowedCountries.length||item.allowedCountries.indexOf(prefs.country)>=0);}
    function assertLive(own,account){if(own!==generation||account!==context())throw abort();}
    function readText(response,limit){
      if(Number(response.headers.get('content-length'))>limit)throw Error('The public response is too large.');
      if(response.body&&response.body.getReader){
        var reader=response.body.getReader(),decoder=new TextDecoder('utf-8',{fatal:true}),size=0,text='';
        function next(){return reader.read().then(function(part){
          if(part.done)return text+decoder.decode();
          size+=part.value.byteLength;if(size>limit){reader.cancel();throw Error('The public response is too large.');}
          text+=decoder.decode(part.value,{stream:true});return next();
        });}
        return next();
      }
      return response.text().then(function(text){if(new TextEncoder().encode(text).length>limit)throw Error('The public response is too large.');return text;});
    }
    function read(op,input,signal){
      var own=generation,account=context(),prepared;
      function check(){assertLive(own,account);if(signal&&signal.aborted||controller&&controller.signal&&controller.signal.aborted)throw abort();}
      try{
        if(signal&&signal.aborted)throw abort();
        if(new TextEncoder().encode(JSON.stringify(input)).length>16384)throw Error('The request is too large.');
        prepared=policy.apply({op:op,request:input});
        if(prepared&&Object.prototype.hasOwnProperty.call(prepared,'response'))return Promise.resolve(prepared.response).then(function(value){check();return value;});
        var url=new URL(prepared.url);
        if(url.protocol!=='https:'||url.username||url.password||url.hash||prepared.maxBytes!==(op==='externalSource'&&input.source&&input.source.kind==='m3u'?8*1024*1024:MAX))throw Error('The public source returned an invalid read route.');
        if(op!=='publicSports'&&prepared.sourceId!==input.sourceId)throw Error('The source changed its read route.');
        if(op==='publicSports'){
          if(window.BluefinSportsDiscovery&&window.BluefinSportsDiscovery.OPS.has(input.operation))window.BluefinSportsDiscovery.preparedURL(input,prepared);
          else if(url.origin!=='https://site.api.espn.com'||!/^\/apis\/(site\/v2|v2)\/sports\//.test(url.pathname))throw Error('Invalid public Sports route.');
        }
        if(backoff[url.href]>Date.now())throw Error('The provider asked Bluefin to wait. Try again later.');
        if(controllers.length>=4)throw Error('Wait for the current public requests.');
      }catch(e){return Promise.reject(e);}
      var controller=window.AbortController?new AbortController():{abort:function(){}};
      controllers.push(controller);
      var abortListener=function(){controller.abort();};if(signal)signal.addEventListener('abort',abortListener,{once:true});
      var timer;
      var deadline=new Promise(function(_,reject){timer=setTimeout(function(){controller.abort();reject(Error('The public source took too long to respond.'));},12000);});
      var work=transport(url.href,{method:'GET',credentials:'omit',redirect:'error',referrerPolicy:'no-referrer',cache:'no-store',headers:{Accept:op==='externalSource'?'application/json, application/atom+xml, application/rss+xml, application/xml, text/xml':'application/json'},signal:controller.signal})
        .then(function(response){
          check();
          if(!response.ok){
            if(response.status===429||response.status===503){var hint=response.headers.get('retry-after'),seconds=/^\d+$/.test(hint||'')?Number(hint):Math.max(0,(Date.parse(hint)-Date.now())/1000);backoff[url.href]=Date.now()+Math.min(900,Math.max(1,isFinite(seconds)?seconds:30))*1000+Math.floor(Math.random()*1000);}
            throw Error('The public source is unavailable ('+response.status+').');
          }
          return readText(response,prepared.maxBytes);
        }).then(function(body){
          check();
          var command={op:op,request:input,body:op==='freeLibrary'&&input.sourceId!=='dvids'?JSON.parse(body):body};
          if(op==='publicSports')command.now=Math.floor(Date.now()/1000);
          return policy.apply(command);
        }).then(function(value){check();return value;});
      return Promise.race([work,deadline]).finally(function(){clearTimeout(timer);if(signal)signal.removeEventListener('abort',abortListener);var i=controllers.indexOf(controller);if(i>=0)controllers.splice(i,1);});
    }
    function refresh(){
      var result=policy.apply({op:'freeLibrary',request:{operation:'freeLibrarySources',country:prefs.country}});
      if(!result.response||result.response.schema!==1||!Array.isArray(result.response.sources))throw Error('The public source catalog is invalid.');
      sources=result.response.sources.slice(0,128);
      prefs.custom.forEach(function(descriptor){
        try{
          var value=policy.apply({op:'externalSource',request:{operation:'externalSourceInspect',source:descriptor,country:prefs.country}}).response;
          if(!value||!value.source||!value.descriptor)throw Error('invalid');
          sources.push(value.source);
        }catch(_){/* An invalid saved descriptor confers no authority. */}
      });
      return sources.slice();
    }
    function change(action){var next=clone(prefs);action(next);if(JSON.stringify(next).length>65536)throw Error('The saved source list is full.');cancel();prefs=next;save();refresh();if(options.changed)options.changed();return snapshot();}
    function setMaster(value){return change(function(p){p.enabled=!!value;});}
    function setCountry(value){if(!/^unselected$|^[A-Z]{2}$/.test(value))throw Error('Choose a two-letter country code.');return change(function(p){p.country=value;});}
    function setSource(sourceId,value){if(!source(sourceId))throw Error('Unknown source.');return change(function(p){p.overrides[sourceId]=!!value;});}
    function remove(item){if(!id(item.sourceId)||!id(item.id))throw Error('Invalid item.');return change(function(p){var key=item.sourceId+'/'+item.id;if(p.removed.indexOf(key)<0){if(p.removed.length>=2000)throw Error('The removal list is full.');p.removed.push(key);}});}
    function restore(){return change(function(p){p.removed=[];p.overrides={};});}
    function removeSource(sourceId){
      return change(function(p){p.custom=p.custom.filter(function(d){try{return policy.apply({op:'externalSource',request:{operation:'externalSourceInspect',source:d,country:p.country}}).response.source.id!==sourceId;}catch(_){return false;}});delete p.overrides[sourceId];});
    }
    function addSource(descriptor){
      return read('externalSource',{operation:'externalSourceInspect',source:descriptor,country:prefs.country}).then(function(value){
        if(!value||!value.descriptor||!value.source)throw Error('The source could not be inspected.');
        return change(function(p){
          var old=sources.some(function(s){return s.id===value.source.id;});if(!old){if(p.custom.length>=32)throw Error('The source list is full.');p.custom.push(value.descriptor);}
          p.overrides[value.source.id]=true;
        });
      });
    }
    function descriptor(sourceId){
      for(var i=0;i<prefs.custom.length;i++){var d=prefs.custom[i];try{if(policy.apply({op:'externalSource',request:{operation:'externalSourceInspect',source:d,country:prefs.country}}).response.source.id===sourceId)return d;}catch(_){}}
      return null;
    }
    function inputFor(sourceId,operation,extra){
      if(!available(sourceId))throw Error('This source is turned off or unavailable in your selected country.');
      var d=descriptor(sourceId),input={operation:(d?'externalSource':'freeLibrary')+operation,sourceId:sourceId,country:prefs.country,enabled:true,freeLibrariesEnabled:true};
      if(d)input.source=d;
      Object.keys(extra||{}).forEach(function(k){input[k]=extra[k];});
      return {op:d?'externalSource':'freeLibrary',input:input};
    }
    function browse(sourceId,extra){
      var request;try{request=inputFor(sourceId,'Browse',extra);}catch(e){return Promise.reject(e);}
      return read(request.op,request.input).then(function(page){
        if(!page||page.schema!==1||page.sourceId!==sourceId||!Array.isArray(page.items)||page.items.length>50||page.items.some(function(x){return x.sourceId!==sourceId||!id(x.id);})||
          page.nextCursor!==null&&page.nextCursor!==undefined&&(typeof page.nextCursor!=='string'||page.nextCursor.length>4096))throw Error('The source returned an invalid page.');
        return page;
      });
    }
    function plan(item,action){
      var request;
      try{
        if(!visible(item)||!Array.isArray(item.permittedActions)||item.permittedActions.indexOf(action)<0)throw Error('This action is unavailable for the selected item.');
        var extra={itemId:item.id,action:action};if(item.catalogCursor)extra.cursor=item.catalogCursor;
        request=inputFor(item.sourceId,'Plan',extra);
      }catch(e){return Promise.reject(e);}
      return read(request.op,request.input).then(function(value){
        if(!visible(item)||!value||value.schema!==1||value.sourceId!==item.sourceId||value.itemId!==item.id||!value.item||value.item.id!==item.id||value.item.sourceId!==item.sourceId)throw Error('The selected item changed.');
        var url=new URL(value.streamUrl);if(url.protocol!=='https:'||url.username||url.password||url.hash)throw Error('The source returned an invalid media plan.');
        return value;
      });
    }
    function publicEndpoint(signal){
      function configured(value){
        if(!value||value.schema!==1)throw Error('The public service configuration is invalid.');
        var raw=value.base;
        if(!raw&&window.location&&window.location.protocol==='https:')raw=window.location.origin;
        if(!raw)throw Error('This public source is unavailable in this package. Open its original page.');
        var url=new URL(raw);
        if(url.protocol!=='https:'||url.username||url.password||url.search||url.hash||url.pathname!=='/'||url.port&&url.port!=='443')throw Error('The public service configuration is invalid.');
        return url.origin+'/Bluefin/Public/v1/read';
      }
      if(options.configuration!==undefined)return Promise.resolve().then(function(){return configured(options.configuration);});
      return transport(new URL('public-service.json',window.location.href).href,{method:'GET',credentials:'omit',redirect:'error',cache:'no-store',signal:signal})
        .then(function(response){if(!response.ok){if(response.status===404)return {schema:1,base:null};throw Error('The public service configuration is unavailable.');}return readText(response,4096).then(JSON.parse);})
        .then(configured);
    }
    function readBook(item){
      var own=generation,account=context(),input,descriptor;
      function live(){assertLive(own,account);if(controller&&controller.signal&&controller.signal.aborted||!visible(item)||prefs.country!=='US')throw abort();}
      try{
        live();
        if(!completeBook(item)||item.sourceId!=='gutenberg'||['book-11','book-1342'].indexOf(item.id)<0||item.permittedActions.indexOf('read')<0)throw Error('This title opens at its original publisher.');
        input={operation:'freeLibraryReadText',sourceId:item.sourceId,itemId:item.id,country:prefs.country,enabled:true,freeLibrariesEnabled:true};
        descriptor=policy.apply({op:'freeBook',request:input});
        if(!descriptor||descriptor.schema!==1||descriptor.sourceId!==item.sourceId||descriptor.itemId!==item.id||descriptor.mimeType!=='text/plain'||descriptor.maxBytes!==1048576)throw Error('The reviewed book selection is invalid.');
        if(controllers.length>=4)throw Error('Wait for the current public requests.');
      }catch(e){return Promise.reject(e);}
      var controller=window.AbortController?new AbortController():{abort:function(){}},timer;
      controllers.push(controller);
      var deadline=new Promise(function(_,reject){timer=setTimeout(function(){controller.abort();reject(Error('The book source took too long to respond.'));},18000);});
      var work=publicEndpoint(controller.signal).then(function(url){
        live();
        if(backoff[url]>Date.now())throw Error('The book service asked Bluefin to wait. Try again later.');
        return transport(url,{method:'POST',credentials:'omit',redirect:'error',referrerPolicy:'no-referrer',cache:'no-store',
          headers:{Accept:'application/json','Content-Type':'application/json'},body:JSON.stringify(input),signal:controller.signal}).then(function(response){
            live();
            if(!response.ok){
              if(response.status===429||response.status===503){var hint=response.headers.get('retry-after'),seconds=/^\d+$/.test(hint||'')?Number(hint):Math.max(0,(Date.parse(hint)-Date.now())/1000);backoff[url]=Date.now()+Math.min(900,Math.max(1,isFinite(seconds)?seconds:30))*1000;}
              throw Error('The complete book is unavailable ('+response.status+'). Open the original source or retry.');
            }
            if(response.redirected||response.url&&response.url!==url)throw Error('The book service redirected this request.');
            return readText(response,MAX);
          });
      }).then(function(raw){
        live();var value=policy.apply({op:'freeBook',request:input,body:JSON.parse(raw)});live();return value;
      });
      return Promise.race([work,deadline]).finally(function(){clearTimeout(timer);controller.abort();var at=controllers.indexOf(controller);if(at>=0)controllers.splice(at,1);});
    }
    function serviceRead(input,limit,verify,live){
      var own=generation,account=context(),controller=window.AbortController?new AbortController():{abort:function(){}},timer;
      function current(){assertLive(own,account);if(controller.signal&&controller.signal.aborted)throw abort();if(live)live();}
      if(controllers.length>=4)return Promise.reject(Error('Wait for the current public requests.'));
      controllers.push(controller);
      var deadline=new Promise(function(_,reject){timer=setTimeout(function(){controller.abort();reject(Error('The public source took too long to respond.'));},30000);});
      var work=publicEndpoint(controller.signal).then(function(url){
        current();
        if(backoff[url]>Date.now())throw Error('The public service asked Bluefin to wait. Try again later.');
        return transport(url,{method:'POST',credentials:'omit',redirect:'error',referrerPolicy:'no-referrer',cache:'no-store',
          headers:{Accept:'application/json','Content-Type':'application/json'},body:JSON.stringify(input),signal:controller.signal}).then(function(response){
            current();
            if(!response.ok){if(response.status===429||response.status===503)backoff[url]=Date.now()+60000;throw Error('The public source is unavailable ('+response.status+'). Retry or open its original page.');}
            if(response.redirected||response.url&&response.url!==url)throw Error('The public service redirected this request.');
            return readText(response,limit);
          });
      }).then(function(raw){current();var value=verify(JSON.parse(raw));current();return value;});
      return Promise.race([work,deadline]).finally(function(){clearTimeout(timer);controller.abort();var at=controllers.indexOf(controller);if(at>=0)controllers.splice(at,1);});
    }
    function readResource(item){
      var input,prepared;
      try{
        if(!visible(item)||!completeBook(item)&&!readableImage(item))throw Error('This complete resource is unavailable.');
        var action=readableImage(item)?'download':'read',extra={itemId:item.id,action:action};if(item.catalogCursor)extra.cursor=item.catalogCursor;
        input=inputFor(item.sourceId,'Resource',extra).input;prepared=policy.apply({op:'publicResource',request:input});
        if(prepared.schema!==1||prepared.sourceId!==item.sourceId||prepared.itemId!==item.id||prepared.maxResponseBytes!==12*1024*1024)throw Error('Invalid complete resource selection.');
      }catch(error){return Promise.reject(error);}
      return serviceRead(input,prepared.maxResponseBytes,function(value){return policy.apply({op:'publicResource',request:input,body:value});},function(){if(!visible(item))throw abort();});
    }
    function guide(channelIds){
      if(!channelIds.length || channelIds.length>40 || options.freeTVEnabled && !options.freeTVEnabled())return Promise.resolve({});
      return serviceRead({operation:'publicLiveGuide',channelIds:channelIds},1048576,function(value){return window.BluefinLiveDirectory.guidePrograms(value,channelIds);});
    }
    function directoryAvailable(){return prefs.directoryEnabled&&(!options.freeTVEnabled||options.freeTVEnabled());}
    function directoryRead(extra,plan){
      var input,ownCountry=prefs.directoryCountry;
      try{
        if(!directoryAvailable())throw Error('The public channel directory is off.');
        input={operation:plan?'publicLiveDirectoryPlan':'publicLiveDirectoryBrowse',providerId:'iptv-org',enabled:true,freeTVEnabled:true};
        if(plan){if(!window.BluefinLiveDirectory.id(extra.channelId))throw Error('Choose an exact public channel.');input.channelId=extra.channelId;input.country=prefs.directoryCountry;}
        else{input.country=prefs.directoryCountry;Object.keys(extra||{}).forEach(function(key){if(['query','cursor'].indexOf(key)<0)throw Error('Invalid channel filter.');input[key]=extra[key];});}
        policy.apply({op:'publicLiveDirectory',request:input});
      }catch(error){return Promise.reject(error);}
      return serviceRead(input,MAX,function(value){
        return plan?window.BluefinLiveDirectory.channel(value,input.channelId):window.BluefinLiveDirectory.page(value,ownCountry);
      },function(){if(!directoryAvailable()||prefs.directoryCountry!==ownCountry)throw abort();}).then(function(value){
        if(plan&&ownCountry!=='unselected'&&value.country!==ownCountry)throw abort();return value;
      });
    }
    function directoryBrowse(extra){return directoryRead(extra||{},false);}
    function directoryPlan(id){return directoryRead({channelId:id},true);}
    function setDirectory(value){return change(function(p){p.directoryEnabled=!!value;});}
    function setDirectoryCountry(value){if(!/^unselected$|^[A-Z]{2}$/.test(value))throw Error('Choose a two-letter broadcaster country code.');return change(function(p){p.directoryCountry=value;});}
    function youtubeScope(input,sourceId){
      var own=generation,account=context(),selected=window.BluefinYouTubeCatalog.prepare(input);
      function valid(){
        if(own!==generation||account!==context()||!prefs.enabled)return false;
        if(!sourceId)return true;
        if(!available(sourceId))return false;
        var saved=descriptor(sourceId);
        if(!saved||saved.kind!=='youtube')return false;
        try{return window.BluefinYouTubeCatalog.prepare(saved.url).watchUrl===selected.watchUrl;}catch(_){return false;}
      }
      if(!valid())throw Error('Enable this YouTube source in Libraries & sources before browsing.');
      return {source:selected,current:valid};
    }
    function youtubeSource(sourceId){
      var saved=descriptor(sourceId);
      return saved&&saved.kind==='youtube'?saved.url:null;
    }
    function youtubeBrowse(input,next,sourceId){
      var scope,controller,key;
      try{
        scope=youtubeScope(input,sourceId);key='youtube:'+scope.source.watchUrl;
        if(backoff[key]>Date.now())throw Error('YouTube asked Bluefin to wait before retrying.');
        if(controllers.length>=4)throw Error('Wait for the current public requests.');
        controller=new AbortController();controllers.push(controller);
      }catch(error){return Promise.reject(error);}
      return publicEndpoint(controller.signal).then(function(endpoint){
        if(!scope.current()||controller.signal.aborted)throw abort();
        return window.BluefinYouTubeCatalog.read({fetch:transport,origin:endpoint.slice(0,-'/Bluefin/Public/v1/read'.length),
          source:scope.source,cursor:next,signal:controller.signal,current:scope.current});
      }).catch(function(error){
        if(error.status===429||error.status===503)backoff[key]=Date.now()+30000;
        throw error;
      }).finally(function(){controller.abort();var at=controllers.indexOf(controller);if(at>=0)controllers.splice(at,1);});
    }
    function chapters(book){
      if(!visible(book)||!book.hasChildren||book.kind!=='audiobook')return Promise.reject(Error('Select an available audiobook.'));
      var result=[],seen={},cursor,requests=0;
      function next(){
        if(++requests>32)throw Error('This book exceeds the chapter limit.');
        var extra=book.catalogCursor?{cursor:cursor||book.catalogCursor}:{parentItemId:book.id};
        if(cursor)extra.cursor=cursor;
        return browse(book.sourceId,extra).then(function(page){
          page.items.forEach(function(item){if(!seen[item.id]&&visible(item)&&item.permittedActions.indexOf('play')>=0&&!item.hasChildren&&(item.kind==='audio'||item.kind==='audiobook')){seen[item.id]=true;result.push(item);}});
          if(result.length>512)throw Error('This book exceeds the chapter limit.');
          if(!page.nextCursor)return result;
          if(page.nextCursor===cursor)throw Error('The source repeated a chapter page.');
          cursor=page.nextCursor;return next();
        });
      }
      return Promise.resolve().then(next);
    }
    function followingTargets(){
      var found={};prefs.followTargets.forEach(function(t){found[followTargetKey(t)]=t;});
      prefs.following.forEach(function(key){var t=legacyFollowTarget(key);if(t)found[followTargetKey(t)]=t;});
      return Object.keys(found).sort().map(function(key){return clone(found[key]);});
    }
    function followsTarget(target){if(!validFollowTarget(target))return false;var key=followTargetKey(target);return followingTargets().some(function(t){return followTargetKey(t)===key;});}
    function followTarget(target,label){
      if(!validFollowTarget(target))throw Error('Choose a verified sports participant.');
      var next=clone(prefs),key=followTargetKey(target),selected=followsTarget(target);
      next.followTargets=next.followTargets.filter(function(t){return followTargetKey(t)!==key;});
      next.following=next.following.filter(function(old){var t=legacyFollowTarget(old);return !t||followTargetKey(t)!==key;});
      if(selected)delete next.followNames[key];
      else{
        if(followingTargets().length>=256)throw Error('The following list is full. Remove a participant before adding another.');
        var legacy=canonicalLegacyFollowKey(target);
        if(legacy)next.following.push(legacy);else next.followTargets.push(clone(target));
        if(typeof label==='string'&&label.length&&!/[\u0000-\u001f\u007f-\u009f]/.test(label))next.followNames[key]=followLabel(label);
      }
      // Keep recognized team selections authoritative in the existing team list.
      next.followTargets=next.followTargets.filter(function(value){
        var legacy=canonicalLegacyFollowKey(value);if(!legacy)return true;
        if(next.following.indexOf(legacy)<0)next.following.push(legacy);return false;
      });
      next.following=Array.from(new Set(next.following)).sort();
      var encoded=JSON.stringify(next);
      if(new TextEncoder().encode(encoded).length>65536)throw Error('The saved preferences are full. Remove a participant before adding another.');
      if(!storage)throw Error('Saved following is unavailable on this TV.');
      try{storage.setItem(KEY,encoded);}catch(_){throw Error('Following could not be saved on this TV. Your previous selection is retained.');}
      prefs=next;return !selected;
    }
    function follows(team,league){var target=legacyFollowTarget('espn:'+league+':team:'+team.id);return !!target&&followsTarget(target);}
    function follow(team,league){var target=legacyFollowTarget('espn:'+league+':team:'+team.id);if(!target)throw Error('Invalid provider team.');return followTarget(target,team.name);}
    function league(value){if(!LEAGUES.some(function(x){return x[0]===value;}))throw Error('Unknown league.');prefs.league=value;save();}
    return {refresh:refresh,sources:function(){return sources.slice();},preferences:snapshot,source:source,available:available,visible:visible,
      cancel:cancel,read:read,browse:browse,plan:plan,readBook:readBook,readResource:readResource,guide:guide,directoryAvailable:directoryAvailable,directoryBrowse:directoryBrowse,directoryPlan:directoryPlan,setDirectory:setDirectory,setDirectoryCountry:setDirectoryCountry,chapters:chapters,youtubeScope:youtubeScope,youtubeSource:youtubeSource,youtubeBrowse:youtubeBrowse,setMaster:setMaster,setCountry:setCountry,setSource:setSource,
      remove:remove,restore:restore,addSource:addSource,removeSource:removeSource,follow:follow,follows:follows,league:league,
      followingTargets:followingTargets,followTarget:followTarget,followsTarget:followsTarget,followName:function(target){return prefs.followNames[followTargetKey(target)]||target.participantKind+' '+target.participantId;}};
  }

  function pageWindow(sourceId,extra){
    return {sourceId:sourceId,extra:extra||{},pages:[],cursors:[{index:0,start:0,cursor:null,count:null}],frontier:0,terminal:null,endIndex:null,cursorRevision:0,retryIndex:0,continuePending:false,error:'',pending:false};
  }
  function pagePoint(state,index){
    if(!Number.isInteger(index)||index<0||!state.cursors[index]||state.endIndex!==null&&index>state.endIndex)return null;
    while(index>0&&state.cursors[index].cursor===undefined)index--;
    return state.cursors[index].cursor===undefined?null:state.cursors[index];
  }
  function followingPage(state,index){
    return state.endIndex!==null&&index>=state.endIndex?null:state.cursors[index+1]||null;
  }
  function addPage(state,cursor,page){
    var entry=state.cursors.find(function(x){return x.cursor!==undefined&&x.cursor===cursor;});
    if(!entry||page.sourceId!==state.sourceId||!Array.isArray(page.items)||page.items.length>50)throw Error('Invalid source page.');
    if(entry.count!==null&&entry.count!==page.items.length)throw Error('The source changed its page boundaries. Refresh this source.');
    var end=entry.start+page.items.length,next=page.nextCursor==null?null:page.nextCursor,successor=state.cursors[entry.index+1];
    if(end>100000)throw Error('The source exceeds the browse limit.');
    if(next!==null){
      if(typeof next!=='string'||!next||next.length>4096||state.cursors.some(function(x){return x.index!==entry.index+1&&x.cursor===next;}))throw Error('The source repeated its page cursor.');
      if(!successor&&state.cursors.length>=2048)throw Error('The source exceeds the page limit.');
      if(successor&&successor.start!==end)throw Error('The source changed its page boundaries. Refresh this source.');
    }else if(end<state.frontier)throw Error('The source ended before its existing titles. Refresh this source.');
    if(next!==null){
      if(successor){
        if(successor.cursor!==next){
          state.cursorRevision++;
          successor.cursor=next;
          state.cursors.forEach(function(point){if(point.index>successor.index)delete point.cursor;});
          if(state.retryIndex>=successor.index){state.retryIndex=successor.index;state.continuePending=false;state.error='';}
        }
      }else state.cursors.push({index:entry.index+1,start:end,cursor:next,count:null});
      if(state.endIndex===entry.index){state.endIndex=null;state.terminal=null;}
    }else{
      state.endIndex=entry.index;state.terminal=end;
      state.cursors.forEach(function(point){if(point.index>entry.index)delete point.cursor;});
    }
    entry.count=page.items.length;state.frontier=Math.max(state.frontier,end);
    state.pages=state.pages.filter(function(x){return x.index!==entry.index;});
    state.pages.push({index:entry.index,start:entry.start,cursor:cursor,items:page.items,next:null});
    state.pages.sort(function(a,b){return a.index-b.index;});
    state.pages.forEach(function(part){var after=followingPage(state,part.index);part.cursor=state.cursors[part.index].cursor;part.next=after&&after.cursor!==undefined?after.cursor:null;});
    var anchor=state.pages.findIndex(function(x){return x.index===entry.index;}),left=anchor,right=anchor;
    while(left>0&&state.pages[left-1].index+1===state.pages[left].index)left--;
    while(right+1<state.pages.length&&state.pages[right].index+1===state.pages[right+1].index)right++;
    state.pages=state.pages.slice(left,right+1);
    while(state.pages.length>4){if(entry.index===state.pages[0].index)state.pages.pop();else state.pages.shift();}
    return state;
  }
  function loadCatalogPages(state,index,read,current,changed){
    var point=pagePoint(state,index),budget=0;
    if(!point)return Promise.reject(Error('This page is unavailable. Refresh the source.'));
    state.error='';state.continuePending=false;
    function step(){
      if(!current())return Promise.reject(abort());
      state.retryIndex=point.index;
      var revision=state.cursorRevision,cursor=point.cursor,at=point.index;
      return Promise.resolve().then(function(){if(!current())throw abort();return read(cursor);}).then(function(page){
        if(!current()||revision!==state.cursorRevision)throw abort();
        addPage(state,cursor,page);if(changed)changed(state);
        var following=followingPage(state,at);
        if(!following||page.items.length&&at>=index)return page;
        point=pagePoint(state,at<index?index:following.index);
        if(!point||point.index<=at)throw Error('This source cannot continue safely. Refresh it.');
        state.retryIndex=point.index;
        if(++budget>=5){state.continuePending=true;throw Error('Five source pages were read. Continue browsing to try the next unread page.');}
        return step();
      });
    }
    return step().catch(function(error){if(!current())throw abort();if(error.name!=='AbortError')state.error=error.message;throw error;});
  }
  function selection(event,league){
    return {id:event.id,league:league,name:event.name,shortName:event.shortName||null,date:event.date||null,
      homeId:event.home.id,awayId:event.away.id,venue:event.venue||null,broadcasts:event.broadcasts||[]};
  }
  function programmeRow(card,channel){
    var mark=document.createElement('span'),listing=document.createElement('div');
    mark.className='public-station-logo';
    var words=channel.name.trim().split(/\s+/);
    mark.textContent=words.length===1?channel.name.slice(0,3):words.slice(0,3).map(function(word){return word[0];}).join('');
    mark.setAttribute('aria-hidden','true');
    if(channel.artworkUrl){
      var image=document.createElement('img');image.alt='';image.loading='lazy';image.referrerPolicy='no-referrer';
      image.onerror=function(){image.hidden=true;};image.src=channel.artworkUrl;mark.appendChild(image);
    }
    listing.className='public-programmes';listing.textContent='Programme listings unavailable';
    card.appendChild(mark);card.appendChild(listing);
    return {id:channel.id,card:card,listing:listing};
  }
  function watchProgrammeRows(rows,client){
    var closed=false,pending=false,refresh={},programmes={},scrollTimer;
    function update(){
      if(closed || document.hidden || !client)return;
      var now=Date.now(),ids=[];
      rows.forEach(function(row){
        var box=row.card.getBoundingClientRect&&row.card.getBoundingClientRect();
        if(box&&(box.bottom < -240 || box.top > (window.innerHeight||1080)+240))return;
        if((refresh[row.id]||0)<=now&&ids.length<40)ids.push(row.id);
        var pair=window.BluefinLiveDirectory.nowNext(programmes[row.id],now),stamp=JSON.stringify(pair);
        if(row.stamp===stamp)return;
        row.stamp=stamp;row.listing.textContent='';
        ['now','next'].forEach(function(key){
          var item=pair[key],slot=document.createElement('span'),label=document.createElement('small'),title=document.createElement('strong');
          label.textContent=(key==='now'?'Now':'Next')+(item?' · '+window.BluefinLiveDirectory.guideTime(item.start):'');
          title.textContent=item?item.title:'No listing';slot.appendChild(label);slot.appendChild(title);
          if(item&&item.description){var description=document.createElement('small');description.textContent=item.description;slot.appendChild(description);}
          row.listing.appendChild(slot);
        });
      });
      if(!ids.length||pending)return;
      pending=true;
      client.guide(ids).then(function(value){
        if(!closed)ids.forEach(function(id){programmes[id]=value[id]||[];refresh[id]=Date.now()+300000;});
      },function(){if(!closed)ids.forEach(function(id){refresh[id]=Date.now()+120000;});})
        .finally(function(){pending=false;if(!closed)update();});
    }
    function scroll(){if(scrollTimer)return;scrollTimer=setTimeout(function(){scrollTimer=null;update();},120);}
    if(window.addEventListener)window.addEventListener('scroll',scroll,{passive:true});
    var timer=setInterval(update,30000);scroll();
    return function(){closed=true;clearInterval(timer);clearTimeout(scrollTimer);if(window.removeEventListener)window.removeEventListener('scroll',scroll);};
  }
  function create(options){
    var root,route,history=[],serial=0,observer=null,refreshTimer=null,scrollListener=null,scrollTimer=null,discoveryView=null,stopProgrammeGuide=null;
    var client=createClient({policy:options.policy,storage:options.storage,fetch:options.fetch,context:options.context,notice:options.notice,freeTVEnabled:options.freeTVEnabled,changed:function(){if(route&&route.kind==='reader'){var item=route.item;cancel();route={kind:'detail',item:item};render();}else if(route&&route.kind==='youtube'){cancel();route.window=window.BluefinYouTubeCatalog.window(route.window.source);route.scope=null;route.error='Source settings changed. Review this source and refresh.';render();}else if(route&&(route.kind==='directory'||route.kind==='directoryDetail')){cancel();route={kind:'directory',window:pageWindow('iptv-org')};render();}if(options.preferencesChanged)options.preferencesChanged();}});
    function element(tag,text,cls){var n=document.createElement(tag);if(text!==undefined)n.textContent=text;if(cls)n.className=cls;return n;}
    function action(title,fn,primary){var n=element('button',title,primary?'primary':'');n.onclick=function(){return run(fn);};return n;}
    function run(fn){try{return Promise.resolve(fn()).catch(error);}catch(e){error(e);return Promise.resolve();}}
    function error(e){if(e.name!=='AbortError'&&options.notice)options.notice(e.message||'The public source could not be loaded.');}
    function cleanup(){if(stopProgrammeGuide){stopProgrammeGuide();stopProgrammeGuide=null;}if(discoveryView){if(route&&route.kind==='sportsDiscovery')route.checkpoint=discoveryView.checkpoint;discoveryView.destroy();discoveryView=null;}if(scrollListener&&window.removeEventListener)window.removeEventListener('scroll',scrollListener);scrollListener=null;if(scrollTimer)clearTimeout(scrollTimer);scrollTimer=null;if(observer)observer.disconnect();observer=null;if(refreshTimer)clearInterval(refreshTimer);refreshTimer=null;}
    function cancel(){serial++;cleanup();client.cancel();if(route&&route.kind==='reader'){route={kind:'detail',item:route.item};if(root)root.textContent='';}}
    function active(own){if(own!==serial||!root||document.hidden)throw abort();}
    function enter(next,host,push){
      cancel();if(host)root=host;if(push&&route){var saved=clone(route);if(saved.window){if(saved.kind==='youtube'){saved.restorePoint=saved.window.pages.length?saved.window.pages[0].point:saved.window.known[0];saved.scope=null;}else saved.window.restoreIndex=saved.window.pages.length?saved.window.pages[0].index:0;saved.window.pages=[];saved.window.pending=false;}history.push({route:saved,scroll:window.scrollY});if(history.length>16)history.shift();}
      route=next;if(options.routeChanged)options.routeChanged(next.kind);return render();
    }
    function back(){
      if(discoveryView&&discoveryView.back())return Promise.resolve();
      var prior=history.pop();if(!prior)return options.home();
      return enter(prior.route,null,false).then(function(){window.scrollTo(0,prior.scroll||0);});
    }
    function link(host,title,url){
      if(!url)return;var a=element('a',title);a.href=url;a.target='_blank';a.rel='noopener noreferrer';a.referrerPolicy='no-referrer';a.onclick=function(e){e.preventDefault();return run(function(){return options.handoff(url);});};host.appendChild(a);return a;
    }
    function controls(title){
      root.textContent='';root.appendChild(element('h1',title));var actions=element('div',undefined,'actions');
      actions.appendChild(action('Back',back));actions.appendChild(action('Libraries & sources',function(){return enter({kind:'settings'},null,true);}));
      root.appendChild(actions);
    }
    function artwork(item,tile){
      if(!item.artwork||!item.artwork.url)return;
      var img=element('img');img.alt='';img.loading='lazy';img.crossOrigin='anonymous';img.referrerPolicy='no-referrer';img.src=item.artwork.url;tile.insertBefore(img,tile.firstChild);
    }
    function itemTile(item){
      var tile=action('',function(){return enter({kind:'detail',item:item},null,true);});
      tile.className='tile public-tile';tile.setAttribute('data-public-item',item.id);tile.appendChild(element('strong',item.title));tile.appendChild(element('small',item.creator||item.license.label));artwork(item,tile);return tile;
    }
    function home(scope){
      if(root.className.indexOf('public-catalog-section')>=0){root.textContent='';root.appendChild(element('h2','Free libraries'));root.appendChild(action('Libraries & sources',function(){return enter({kind:'settings'},null,true);}));}else controls(scope==='music'?'Listen':scope==='movie'?'Watch':'Home');
      var own=serial,sources=client.refresh().filter(function(s){return client.available(s.id)&&(!scope||s.mediaTypes.indexOf(scope)>=0||(scope==='movie'&&s.mediaTypes.indexOf('episode')>=0)||(scope==='music'&&s.mediaTypes.some(function(k){return k==='audio'||k==='audiobook';})));});
      if(!client.preferences().enabled){root.appendChild(element('p','Free libraries are turned off. You can enable sources in Libraries & sources.'));return Promise.resolve();}
      if(!sources.length){root.appendChild(element('p','No enabled sources are available for this selection. Choose your country and sources in Settings.'));return Promise.resolve();}
      return sources.reduce(function(promise,source){return promise.then(function(){
        active(own);var section=element('section',undefined,'shelf');section.appendChild(element('h2',source.title));section.appendChild(element('p',source.description));
        section.appendChild(action('Browse '+source.title,function(){return openSource(source.id);}));root.appendChild(section);
        var request;
        try{request=options.policy.apply({op:'freeLibrary',request:{operation:'freeLibraryBrowse',sourceId:source.id,country:client.preferences().country,enabled:true,freeLibrariesEnabled:true}});}
        catch(_){return;}
        if(!request.response)return;
        var grid=element('div',undefined,'grid');(request.response.items||[]).filter(client.visible).slice(0,8).forEach(function(item){grid.appendChild(itemTile(item));});section.appendChild(grid);
      });},Promise.resolve());
    }
    function settings(){
      controls('Libraries & sources');var p=client.preferences(),master=element('label','Free libraries'),toggle=element('input');toggle.type='checkbox';toggle.checked=p.enabled;
      toggle.onchange=function(){client.setMaster(toggle.checked);render();};master.appendChild(toggle);root.appendChild(master);
      var country=element('label','Country for public-domain rights'),input=element('input');input.type='text';input.maxLength=2;input.placeholder='Two-letter country, such as US';input.value=p.country==='unselected'?'':p.country;country.appendChild(input);root.appendChild(country);
      root.appendChild(action('Save country',function(){client.setCountry(input.value.trim().toUpperCase()||'unselected');return render();}));
      var sources=client.refresh();sources.forEach(function(source){
        var card=element('section',undefined,'source-option'),label=element('label',source.title),check=element('input');check.type='checkbox';
        check.checked=Object.prototype.hasOwnProperty.call(p.overrides,source.id)?p.overrides[source.id]:source.defaultEnabled;
        check.onchange=function(){client.setSource(source.id,check.checked);return render();};label.appendChild(check);card.appendChild(label);card.appendChild(element('p',source.description));
        if(!source.eligibility.eligible)card.appendChild(element('p',source.eligibility.reason||'Unavailable in the selected country.'));
        if(/^custom-/.test(source.id))card.appendChild(action('Remove source',function(){client.removeSource(source.id);return render();}));
        if(client.available(source.id))card.appendChild(action('Browse '+source.title,function(){return openSource(source.id);}));
        root.appendChild(card);
      });
      root.appendChild(action('Restore sources and removed titles',function(){client.restore();return render();}));
      root.appendChild(action('Free TV channels',options.freeTV));
      var form=element('form',undefined,'public-source-form'),kind=element('select');
      [['m3u','Public M3U television'],['rss','Podcast or media RSS'],['opds','OPDS books'],['peertube','PeerTube'],['catalog','Public catalog JSON'],['website','Website'],['youtube','YouTube source']].forEach(function(v){var o=element('option',v[1]);o.value=v[0];kind.appendChild(o);});
      kind.setAttribute('aria-label','Source kind');var url=element('input');url.type='url';url.required=true;url.placeholder='Public HTTPS source address';url.setAttribute('aria-label','Source address');url.maxLength=4096;
      var title=element('input');title.placeholder='Source title';title.maxLength=128;title.setAttribute('aria-label','Source title');
      form.appendChild(kind);form.appendChild(url);form.appendChild(title);var submit=element('button','Add source');submit.type='submit';form.appendChild(submit);
      form.onsubmit=function(e){e.preventDefault();return run(function(){var d={kind:kind.value,url:url.value.trim()};if(title.value.trim())d.title=title.value.trim();return client.addSource(d).then(render);});};root.appendChild(form);
      var youtubeForm=element('form',undefined,'public-source-form'),youtubeInput=element('input');
      youtubeInput.type='text';youtubeInput.maxLength=2048;youtubeInput.placeholder='YouTube channel, handle or playlist';
      youtubeInput.setAttribute('aria-label','YouTube source');youtubeInput.disabled=!p.enabled;
      var youtubeGo=element('button','Browse YouTube source');youtubeGo.type='submit';youtubeGo.disabled=!p.enabled;
      youtubeForm.appendChild(youtubeInput);youtubeForm.appendChild(youtubeGo);
      youtubeForm.onsubmit=function(event){event.preventDefault();return run(function(){return openYouTube(youtubeInput.value.trim(),null);});};
      root.appendChild(youtubeForm);
      root.appendChild(element('p','YouTube sources show checked public titles in provider order. Choose a video to open its official app or page; this TV does not extract or download YouTube media.'));

      return Promise.resolve();
    }
    function search(){
      controls('Search');var form=element('form',undefined,'searchbox'),input=element('input'),select=element('select');
      input.type='search';input.maxLength=256;input.placeholder='Find media in an enabled source';input.setAttribute('aria-label','Search free libraries');
      client.refresh().filter(function(s){return client.available(s.id);}).forEach(function(source){var o=element('option',source.title);o.value=source.id;select.appendChild(o);});
      select.setAttribute('aria-label','Search source');form.appendChild(select);form.appendChild(input);var go=element('button','Search');go.type='submit';form.appendChild(go);
      form.onsubmit=function(e){e.preventDefault();return openSource(select.value,input.value.trim()?{query:input.value.trim()}:{});};root.appendChild(form);return Promise.resolve();
    }
    function openSource(sourceId,extra){
      var saved=client.youtubeSource(sourceId);
      if(saved){
        if(extra&&extra.query)throw Error('YouTube browsing keeps the channel or playlist order. Browse that source without a search term.');
        return openYouTube(saved,sourceId);
      }
      return enter({kind:'browse',window:pageWindow(sourceId,extra)},null,true);
    }
    function openYouTube(input,sourceId){
      var scope=client.youtubeScope(input,sourceId);
      return enter({kind:'youtube',input:scope.source.watchUrl,sourceId:sourceId||null,
        window:window.BluefinYouTubeCatalog.window(scope.source),scope:null,error:'',pending:false},null,true);
    }
    function loadYouTube(state,point){
      if(state.pending)return Promise.resolve();
      state.scope=client.youtubeScope(state.input,state.sourceId);
      var own=serial;state.pending=true;state.error='';
      function valid(){active(own);if(route!==state||!state.scope.current())throw abort();return true;}
      return window.BluefinYouTubeCatalog.load(state.window,point,function(cursor){
        return client.youtubeBrowse(state.input,cursor,state.sourceId);
      },valid).then(function(page){
        valid();if(page.availability!=='ready')state.error=window.BluefinYouTubeCatalog.message(page.availability);
      }).catch(function(error){valid();state.error=error.message||'YouTube could not load this page.';})
        .finally(function(){state.pending=false;});
    }
    function youtube(){
      var state=route,api=window.BluefinYouTubeCatalog,own=serial;
      var focused=document.activeElement&&document.activeElement.getAttribute?document.activeElement.getAttribute('data-youtube-entry'):null;
      controls(state.window.source.kind==='playlist'?'YouTube playlist':'YouTube channel');
      root.appendChild(element('p','Public titles in YouTube order. Playback opens in the official YouTube app or page.'));
      if(!state.scope)state.scope=client.youtubeScope(state.input,state.sourceId);
      if(!state.scope.current()){
        root.appendChild(element('p','This source or account changed. Enable the source and refresh before continuing.'));
        root.appendChild(action('Refresh YouTube source',function(){return openYouTube(state.input,state.sourceId);}));
        return Promise.resolve();
      }
      function handoff(url){
        active(own);if(route!==state||!state.scope.current())throw abort();
        var account=options.context?options.context():'',preferences=JSON.stringify(client.preferences());
        function current(){
          return own===serial&&route===state&&!document.hidden&&account===(options.context?options.context():'')&&
            preferences===JSON.stringify(client.preferences())&&client.preferences().enabled&&
            (!state.sourceId||client.available(state.sourceId));
        }
        return options.handoff(url,current);
      }
      root.appendChild(action('Open original YouTube source',function(){return handoff(state.window.source.watchUrl);}));
      root.appendChild(action('Refresh YouTube source',function(){return openYouTube(state.input,state.sourceId);}));
      root.appendChild(element('p','Bluefin uses YouTube API Services for public titles and embedding status. Requests carry this source identity without a Bluefin account. Opening the official app or page is governed by YouTube’s terms and Google’s privacy policy.'));
      link(root,'YouTube Terms of Service','https://www.youtube.com/t/terms');link(root,'Google Privacy Policy','https://policies.google.com/privacy');
      if(state.error){
        root.appendChild(element('p',state.error));
        root.appendChild(action('Retry YouTube page',function(){return loadYouTube(state,api.next(state.window)||state.restorePoint||state.window.known[0]).then(render);}));
      }
      if(!state.window.pages.length&&!state.error)return loadYouTube(state,state.restorePoint||state.window.known[0]).then(function(){active(own);return render();});
      var values=api.rows(state.window),earlier=api.earlier(state.window),next=api.next(state.window);
      root.appendChild(element('p',values.length?'Showing videos '+values[0].number+'–'+values[values.length-1].number+' in YouTube order.':'No public videos on this page.','youtube-window-status'));
      if(earlier){
        var previous=action('Earlier YouTube videos',function(){return loadYouTube(state,earlier).then(render);});
        previous.onfocus=function(){if(!state.pending&&!state.error)run(function(){return loadYouTube(state,earlier).then(render);});};
        root.appendChild(previous);
      }
      var grid=element('div',undefined,'grid youtube-catalog-window');
      values.forEach(function(entry){
        var button=action(entry.number+'. '+entry.value.title,function(){return handoff(entry.value.selection.watchUrl);});
        button.setAttribute('data-youtube-entry',entry.key);button.setAttribute('aria-label','Open on YouTube: '+entry.value.title);
        button.appendChild(element('small','Open in the official YouTube app or page'));grid.appendChild(button);
      });root.appendChild(grid);
      if(next){
        var more=action('More YouTube videos',function(){return loadYouTube(state,next).then(render);});
        more.onfocus=function(){if(!state.pending&&!state.error)run(function(){return loadYouTube(state,next).then(render);});};root.appendChild(more);
        if(!state.error&&window.IntersectionObserver){
          observer=new IntersectionObserver(function(entries){if(entries.some(function(entry){return entry.isIntersecting;})&&!state.pending){observer.disconnect();run(function(){return loadYouTube(state,next).then(render);});}},{rootMargin:'240px'});observer.observe(more);
        }
      }
      if(focused)Array.prototype.some.call(root.querySelectorAll('button'),function(button){if(button.getAttribute('data-youtube-entry')===focused){button.focus();return true;}return false;});
      return Promise.resolve();
    }
    function loadPage(state,index){
      if(state.pending)return Promise.resolve();state.pending=true;var own=serial;
      return loadCatalogPages(state,index,function(cursor){
        var extra=clone(state.extra);if(cursor)extra.cursor=cursor;
        return client.browse(state.sourceId,extra);
      },function(){return own===serial&&!!root&&!document.hidden;}).catch(function(failure){
        active(own);if(failure.name!=='AbortError')state.error=failure.message;
      }).finally(function(){state.pending=false;});
    }
    function browse(){
      var state=route.window,source=client.source(state.sourceId),own=serial;
      if(!source||!client.available(state.sourceId))throw Error('This source is unavailable.');
      var focus=document.activeElement&&document.activeElement.getAttribute?document.activeElement.getAttribute('data-public-item'):null;
      controls(source.title);
      if(state.error){
        root.appendChild(element('p',state.error));
        root.appendChild(action(state.continuePending?'Continue source pages':'Retry source page',function(){return loadPage(state,state.retryIndex).then(render);}));
        root.appendChild(action('Refresh source',function(){return enter({kind:'browse',window:pageWindow(state.sourceId,clone(state.extra))},null,false);}));
      }
      if(!state.pages.length)return state.error?Promise.resolve():loadPage(state,state.restoreIndex||0).then(function(){active(own);return render();});
      var grid=element('div',undefined,'grid public-window'),first=state.pages[0],last=state.pages[state.pages.length-1];
      var leading=element('div',undefined,'public-page-space');leading.setAttribute('aria-hidden','true');root.appendChild(leading);
      if(first.index>0){
        var earlier=state.cursors.filter(function(x){return x.index<first.index;}).sort(function(a,b){return b.index-a.index;})[0];
        if(earlier){var prior=action('Earlier titles',function(){return loadPage(state,earlier.index).then(render);});prior.onfocus=function(){if(!state.pending&&!state.error)run(function(){return loadPage(state,earlier.index).then(render);});};root.appendChild(prior);}
      }
      state.pages.forEach(function(page){page.items.filter(client.visible).forEach(function(item){grid.appendChild(itemTile(item));});});root.appendChild(grid);
      if(!grid.children.length)root.appendChild(element('p','No visible titles on this page. Removed titles can be restored in Settings.'));
      var following=followingPage(state,last.index);
      if(following&&!state.error){
        var more=action('Continue browsing',function(){return loadPage(state,following.index).then(render);});more.className='public-page-sentinel';root.appendChild(more);
        more.onfocus=function(){if(!state.pending&&!state.error)run(function(){return loadPage(state,following.index).then(render);});};
        if(!state.error&&window.IntersectionObserver){observer=new IntersectionObserver(function(entries){if(entries.some(function(e){return e.isIntersecting;})&&!state.pending){observer.disconnect();run(function(){return loadPage(state,following.index).then(render);});}},{rootMargin:'240px'});observer.observe(more);}
      }
      var trailing=element('div',undefined,'public-page-space');trailing.setAttribute('aria-hidden','true');root.appendChild(trailing);
      var computed=window.getComputedStyle?window.getComputedStyle(grid):null,template=computed&&computed.gridTemplateColumns;
      var columns=template&&template!=='none'?template.trim().split(/\s+/).length:Math.max(1,Math.floor(((grid.clientWidth||window.innerWidth||1000)+22)/207));
      var box=grid.firstChild&&grid.firstChild.getBoundingClientRect?grid.firstChild.getBoundingClientRect():null,rowHeight=Math.max(120,box&&box.height||280)+22;
      leading.style.height=Math.floor(first.start/columns)*rowHeight+'px';
      var end=last.start+last.items.length,total=state.terminal===null?state.frontier:state.terminal;
      trailing.style.height=Math.max(0,Math.ceil(total/columns)-Math.ceil(end/columns))*rowHeight+'px';
      if(grid.firstChild)grid.firstChild.style.gridColumnStart=String(first.start%columns+1);
      if(window.addEventListener&&grid.getBoundingClientRect){
        scrollListener=function(){
          if(scrollTimer||state.pending||state.error)return;
          scrollTimer=setTimeout(function(){
            scrollTimer=null;if(own!==serial||state.pending||state.error||document.hidden)return;
            var origin=grid.getBoundingClientRect().top+(window.scrollY||0)-Math.floor(first.start/columns)*rowHeight;
            var target=Math.max(0,Math.floor(((window.scrollY||0)-origin)/rowHeight))*columns;
            if(target>=first.start&&target<end||target>=state.frontier)return;
            var boundary=state.cursors.filter(function(c){return c.start<=target;}).sort(function(a,b){return b.start-a.start;})[0];
            if(boundary)run(function(){return loadPage(state,boundary.index).then(render);});
          },80);
        };window.addEventListener('scroll',scrollListener,{passive:true});
      }
      if(focus){var buttons=root.querySelectorAll('[data-public-item]');Array.prototype.some.call(buttons,function(b){if(b.getAttribute('data-public-item')===focus){b.focus();return true;}return false;});}
      return Promise.resolve();
    }
    function loadDirectory(state,index){
      if(state.window.pending)return Promise.resolve();
      var own=serial;state.window.pending=true;state.error='';
      return loadCatalogPages(state.window,index,function(cursor){
        var extra=clone(state.window.extra);if(cursor)extra.cursor=cursor;
        return client.directoryBrowse(extra).then(function(value){state.notice=value.notice;return {sourceId:'iptv-org',items:value.items,nextCursor:value.nextCursor};});
      },function(){return own===serial&&!!root&&!document.hidden;}).catch(function(failure){
        active(own);if(failure.name!=='AbortError')state.error=failure.message;
      }).finally(function(){state.window.pending=false;state.retryIndex=state.window.retryIndex;});
    }
    function directoryView(){
      var state=route,own=serial,p=client.preferences();
      var focus=document.activeElement&&document.activeElement.getAttribute?document.activeElement.getAttribute('data-public-channel'):null;
      controls('Public channel directory');
      root.appendChild(element('p','IPTV.org links public broadcaster streams. Broadcaster rights, regional restrictions and schedules apply.'));
      root.appendChild(action(p.directoryEnabled?'Turn IPTV.org directory off':'Turn IPTV.org directory on',function(){client.setDirectory(!p.directoryEnabled);return render();}));
      root.appendChild(element('p','Filter by the broadcaster’s country. This does not change your content-rights country.'));
      var country=element('input');country.type='text';country.maxLength=2;country.value=p.directoryCountry==='unselected'?'':p.directoryCountry;country.placeholder='All countries';country.setAttribute('aria-label','Broadcaster country');
      root.appendChild(country);root.appendChild(action('Filter broadcaster country',function(){return client.setDirectoryCountry(country.value.trim().toUpperCase()||'unselected');}));
      root.appendChild(action('All broadcaster countries',function(){return client.setDirectoryCountry('unselected');}));
      if(!client.directoryAvailable()){root.appendChild(element('p','Enable Free TV and this directory to browse.'));return Promise.resolve();}
      var form=element('form'),query=element('input');query.type='search';query.maxLength=256;query.value=state.window.extra.query||'';query.setAttribute('aria-label','Find a public channel');
      var go=element('button','Find public channels');go.type='submit';form.appendChild(query);form.appendChild(go);
      form.onsubmit=function(event){event.preventDefault();return run(function(){return enter({kind:'directory',window:pageWindow('iptv-org',query.value.trim()?{query:query.value.trim()}:{} )},null,false);});};root.appendChild(form);
      if(!state.window.pages.length&&!state.error)return loadDirectory(state,state.window.restoreIndex||0).then(function(){active(own);return render();});
      if(state.error){root.appendChild(element('p',state.error));root.appendChild(action(state.window.continuePending?'Continue channel pages':'Retry channel page',function(){return loadDirectory(state,state.retryIndex||0).then(render);}));}
      var pages=state.window.pages,navigation=element('div',undefined,'public-directory-navigation');
      navigation.style.minHeight='56px';
      if(pages.length&&pages[0].index>0){var previous=state.window.cursors[pages[0].index-1];navigation.appendChild(action('Earlier public channels',function(){return loadDirectory(state,previous.index).then(render);}));}
      root.appendChild(navigation);
      var leading=element('div',undefined,'public-page-space public-directory-leading');leading.setAttribute('aria-hidden','true');root.appendChild(leading);
      var guideRows=[],list=element('div',undefined,'grid public-directory-window public-channel-grid');
      pages.forEach(function(page){page.items.forEach(function(channel){
        var card=action('',function(){return enter({kind:'directoryDetail',channel:channel,country:p.directoryCountry},null,true);});
        card.className='tile';card.setAttribute('data-public-channel',channel.id);card.setAttribute('aria-label',channel.name+' · '+channel.country+' · '+channel.categories.join(', '));
        card.style.height='252px';card.style.boxSizing='border-box';card.style.overflow='hidden';
        var title=element('strong',channel.name);title.style.display='-webkit-box';title.style.webkitBoxOrient='vertical';title.style.webkitLineClamp='2';title.style.overflow='hidden';
        card.appendChild(title);card.appendChild(element('small',channel.description||channel.country+' · '+channel.categories.join(', ')));guideRows.push(programmeRow(card,channel));list.appendChild(card);
      });});root.appendChild(list);stopProgrammeGuide=watchProgrammeRows(guideRows,client);
      if(!list.children.length&&!state.error)root.appendChild(element('p','No public channels match this range. Try another country or search.'));
      if(pages.length){
        var last=pages[pages.length-1],following=followingPage(state.window,last.index);
        if(following&&!state.error){var more=action('Continue public channels',function(){return loadDirectory(state,following.index).then(render);});more.onfocus=function(){if(!state.window.pending&&!state.error)run(function(){return loadDirectory(state,following.index).then(render);});};root.appendChild(more);
          if(!state.error&&window.IntersectionObserver){observer=new IntersectionObserver(function(entries){if(entries.some(function(entry){return entry.isIntersecting;})&&!state.window.pending){observer.disconnect();run(function(){return loadDirectory(state,following.index).then(render);});}},{rootMargin:'240px'});observer.observe(more);}
        }
      }
      var trailing=element('div',undefined,'public-page-space public-directory-trailing');trailing.setAttribute('aria-hidden','true');root.appendChild(trailing);
      if(pages.length){
        var first=pages[0],lastPage=pages[pages.length-1],computed=window.getComputedStyle?window.getComputedStyle(list):null,template=computed&&computed.gridTemplateColumns;
        var columns=template&&template!=='none'?template.trim().split(/\s+/).length:Math.max(1,Math.floor(((list.clientWidth||window.innerWidth||1000)+22)/422));
        var gap=parseFloat(computed&&(computed.rowGap||computed.gap));if(!isFinite(gap))gap=22;
        var rowHeight=252+gap,end=lastPage.start+lastPage.items.length,total=state.window.terminal===null?state.window.frontier:state.window.terminal;
        leading.style.height=Math.floor(first.start/columns)*rowHeight+'px';
        trailing.style.height=Math.max(0,Math.ceil(total/columns)-Math.ceil(end/columns))*rowHeight+'px';
        if(list.firstChild)list.firstChild.style.gridColumnStart=String(first.start%columns+1);
        if(window.addEventListener&&list.getBoundingClientRect){
          scrollListener=function(){
            if(scrollTimer||state.window.pending||state.error)return;
            scrollTimer=setTimeout(function(){
              scrollTimer=null;if(own!==serial||state.window.pending||state.error||document.hidden)return;
              var origin=list.getBoundingClientRect().top+(window.scrollY||0)-Math.floor(first.start/columns)*rowHeight;
              var target=Math.max(0,Math.floor(((window.scrollY||0)-origin)/rowHeight))*columns;
              if(target>=first.start&&target<end||target>=state.window.frontier)return;
              var boundary=state.window.cursors.filter(function(point){return point.start<=target;}).sort(function(a,b){return b.start-a.start;})[0];
              if(boundary)run(function(){return loadDirectory(state,boundary.index).then(render);});
            },80);
          };window.addEventListener('scroll',scrollListener,{passive:true});
        }
      }
      if(focus){Array.prototype.some.call(root.querySelectorAll('button'),function(button){if(button.getAttribute('data-public-channel')===focus){try{button.focus({preventScroll:true});}catch(_){button.focus();}return true;}return false;});}
      if(state.notice)root.appendChild(element('p',state.notice));
      return Promise.resolve();
    }
    function directoryDetail(){
      var channel=route.channel;
      if(!client.directoryAvailable()||route.country!==client.preferences().directoryCountry)throw abort();
      controls(channel.name);var section=element('section',undefined,'public-channel-detail');root.appendChild(section);stopProgrammeGuide=watchProgrammeRows([programmeRow(section,channel)],client);root.appendChild(element('p',channel.description));root.appendChild(element('p',channel.credit));
      root.appendChild(action('Watch '+channel.name,function(){return options.playDirectory(channel.id);},true));
      link(root,'Broadcaster',channel.sourceUrl);link(root,'Directory rights and removal policy',channel.licenseUrl);return Promise.resolve();
    }
    function detail(){
      var item=route.item;if(!client.visible(item))throw Error('This item is unavailable.');
      controls(item.title);root.appendChild(element('p',item.creator||''));root.appendChild(element('p',item.description||''));root.appendChild(element('p',item.attribution));
      root.appendChild(element('p',item.license.label||item.license.name));link(root,'License',item.license.url);link(root,'Open source',item.sourceUrl);
      if(item.artwork){root.appendChild(element('p',item.artwork.attribution||''));link(root,'Artwork source',item.artwork.sourceUrl);}
      var actions=element('div',undefined,'actions');
      if(item.hasChildren){
        actions.appendChild(action('Browse chapters or collection',function(){var extra=item.catalogCursor?{cursor:item.catalogCursor}:{parentItemId:item.id};return enter({kind:'browse',window:pageWindow(item.sourceId,extra)},null,true);},true));
        if(item.kind==='audiobook')actions.appendChild(action('Play audiobook',function(){return client.chapters(item).then(function(items){if(!items.length)throw Error('This book has no playable chapters.');return options.play(items[0],items,item);});}));
      }
      if(item.permittedActions.indexOf('play')>=0)actions.appendChild(action('Play',function(){return options.play(item,[item],null);},true));
      if(completeBook(item)||readableImage(item))actions.appendChild(action(readableImage(item)?'View complete image':'Read in Bluefin',function(){return enter({kind:'reader',item:item,page:0},null,true);}));
      if(item.permittedActions.indexOf('download')>=0)actions.appendChild(action('Download from source',function(){return client.plan(item,'download').then(function(plan){return options.handoff(plan.streamUrl);});}));
      actions.appendChild(action('Remove title',function(){client.remove(item);return back();}));root.appendChild(actions);return Promise.resolve();
    }
    function reader(){
      var state=route,item=state.item,own=serial;
      if(!client.visible(item)){controls('Book unavailable');root.appendChild(element('p','This title was removed or its source is off.'));return Promise.resolve();}
      controls(item.title);
      root.appendChild(element('p',item.attribution));
      if(!state.book){
        if(state.error){root.appendChild(element('p',state.error));root.appendChild(action('Retry book',function(){state.error='';return render();}));link(root,'Original source',item.sourceUrl);return Promise.resolve();}
        root.appendChild(element('p','Loading the complete resource…'));
        return client.readResource(item).then(function(value){active(own);state.book=value;state.sections=value.mimeType==='text/plain'?bookSections(value.text):null;return render();})
          .catch(function(failure){active(own);state.error=failure.message||'The complete book could not be loaded.';return render();});
      }
      if(state.book.mimeType==='image/png'||state.book.mimeType==='image/jpeg'){
        if(state.imageError){
          root.appendChild(element('p','This TV could not display the complete image. Retry it or open the original source.'));
          root.appendChild(action('Retry image',function(){state.book=null;state.imageError=false;state.imageAttempt=null;return render();}));
          link(root,'Original source',item.sourceUrl);return Promise.resolve();
        }
        var picture=element('img'),attempt={};state.imageAttempt=attempt;picture.alt=item.title;
        picture.onerror=function(){
          if(own!==serial||route!==state||state.imageAttempt!==attempt||document.hidden||!client.visible(item))return;
          state.imageError=true;state.imageAttempt=null;render();
        };
        picture.src='data:'+state.book.mimeType+';base64,'+state.book.base64;
        picture.style.maxWidth='100%';picture.style.maxHeight='70vh';picture.style.objectFit='contain';root.appendChild(picture);
        link(root,'Original source',item.sourceUrl);return Promise.resolve();
      }
      if(state.book.mimeType==='application/pdf'){
        root.appendChild(element('p','The complete PDF is verified. Use the publisher’s reader on a device with PDF support.'));
        link(root,'Open publisher',item.sourceUrl);return Promise.resolve();
      }
      var pages=state.sections,index=Math.max(0,Math.min(state.page||0,pages.length-1));
      state.page=index;
      root.appendChild(element('p','Section '+(index+1)+' of '+pages.length+' · Complete text'));
      var text=element('pre',pages[index],'public-book-text');text.setAttribute('aria-label','Book text');text.tabIndex=0;root.appendChild(text);
      var actions=element('div',undefined,'actions');
      function page(delta){state.page=Math.max(0,Math.min(index+delta,pages.length-1));return render();}
      if(index>0)actions.appendChild(action('Previous section',function(){return page(-1);}));
      actions.appendChild(action('Scroll text up',function(){text.scrollTop=Math.max(0,text.scrollTop-Math.max(200,text.clientHeight*.75));}));
      actions.appendChild(action('Scroll text down',function(){text.scrollTop+=Math.max(200,text.clientHeight*.75);}));
      if(index+1<pages.length)actions.appendChild(action('Next section',function(){return page(1);}));
      root.appendChild(actions);link(root,'Original source',item.sourceUrl);return Promise.resolve();
    }
    function sportsRequest(state){
      var input={league:state.league};
      if(state.event){input.operation='publicSportsEvent';input.event=selection(state.event,state.league);}
      else if(state.tab==='standings')input.operation='publicSportsStandings';
      else if(state.tab==='teams')input.operation='publicSportsTeams';
      else {input.operation='publicSportsScoreboard';input.date=state.date;}
      return input;
    }
    function loadSports(state){
      if(state.pending)return Promise.resolve();var own=serial;state.pending=true;state.error='';
      return client.read('publicSports',sportsRequest(state)).then(function(feed){
        active(own);if(!feed||feed.schema!==1||feed.league!==state.league||feed.provider!=='ESPN')throw Error('The provider returned a different Sports feed.');
        if(state.event)window.BluefinSports.presentation(feed,selection(state.event,state.league));
        state.feed=feed;
      }).catch(function(e){active(own);state.error=e.message;}).finally(function(){state.pending=false;});
    }
    function teamFollow(host,team,league){
      host.appendChild(action((client.follows(team,league)?'Unfollow ':'Follow ')+team.name,function(){client.follow(team,league);return render();}));
    }
    function reportedSports(feed,selected,coverageOnly,failed){
      var value=window.BluefinSports.presentation(feed,selected),panel=element('section',undefined,'sports-card');
      panel.setAttribute('aria-label',coverageOnly?'Reported coverage':'Reported game state');
      panel.setAttribute('aria-live','polite');
      panel.appendChild(element('p',failed?'Refresh failed. Showing the previous provider response.':value.freshness,'muted'));
      if(!coverageOnly){
        panel.appendChild(element('h2','Reported game state'));
        if(!value.rows.length)panel.appendChild(element('p','Detailed game state has not been reported for this game.'));
        value.rows.forEach(function(row){var line=element('p');line.appendChild(element('strong',row[0]+': '));line.appendChild(element('span',row[1]));panel.appendChild(line);});
      }else{
        panel.appendChild(element('h2','Reported coverage'));
        panel.appendChild(element('p','Provider listings do not establish regional availability, subscription access or a playable stream.','muted'));
        if(value.observedAt)panel.appendChild(element('p','ESPN · observed '+value.observedAt,'muted'));
        if(!value.offers.length)panel.appendChild(element('p','No coverage listings were reported for this game.'));
        value.offers.forEach(function(offer){var row=element('section',undefined,'sports-card');row.appendChild(element('h3',offer.broadcaster+' · '+offer.medium));row.appendChild(element('p',offer.note));var handoff=link(row,'Open provider listing',offer.url);handoff.setAttribute('data-sports-focus','offer:'+offer.id);panel.appendChild(row);});
      }
      root.appendChild(panel);
    }
    function refreshSportsView(state){
      var focused=root&&root.contains(document.activeElement)?document.activeElement:null;
      var focus=focused?focused.textContent:null,key=focused&&focused.getAttribute?focused.getAttribute('data-sports-focus'):null,own=serial;
      return loadSports(state).then(render).then(function(){
        active(own);if(key||focus)Array.prototype.some.call(root.querySelectorAll('button,a'),function(node){if(key?node.getAttribute('data-sports-focus')===key:node.textContent===focus){node.focus();return true;}return false;});
      });
    }
    function sports(){
      var state=route.sports,own=serial;controls(state.event?state.event.name:'Sports');
      root.appendChild(action('Explore all sports and competitions',function(){return enter({kind:'sportsDiscovery',input:{operation:'publicSportsDirectory'}},null,true);}));
      var actions=element('div',undefined,'actions'),league=element('select');league.setAttribute('aria-label','Sports league');
      LEAGUES.forEach(function(v){var o=element('option',v[1]);o.value=v[0];o.selected=v[0]===state.league;league.appendChild(o);});
      league.onchange=function(){client.league(league.value);return enter({kind:'sports',sports:{league:league.value,date:state.date,tab:'scores'}},null,false);};actions.appendChild(league);
      ['scores','standings','teams'].forEach(function(tab){var b=action(tab==='scores'?'Scores':tab==='teams'?'Following':'Standings',function(){return enter({kind:'sports',sports:{league:state.league,date:state.date,tab:tab}},null,!!state.event);});b.setAttribute('aria-pressed',String(!state.event&&state.tab===tab));actions.appendChild(b);});
      actions.appendChild(action('Refresh',function(){return refreshSportsView(state);}));root.appendChild(actions);
      if(!state.event&&state.tab==='scores'){
        var date=element('input');date.type='date';date.value=state.date;date.setAttribute('aria-label','Sports date in UTC');
        date.onchange=function(){return enter({kind:'sports',sports:{league:state.league,date:date.value,tab:'scores'}},null,false);};root.appendChild(date);
        root.appendChild(action('Today',function(){return enter({kind:'sports',sports:{league:state.league,date:new Date().toISOString().slice(0,10),tab:'scores'}},null,false);}));
        var filter=action(state.followed?'Show all games':'Show followed teams',function(){state.followed=!state.followed;return render();});filter.setAttribute('aria-pressed',String(!!state.followed));root.appendChild(filter);
      }
      if(!state.feed&&!state.error)return loadSports(state).then(function(){active(own);return render();});
      if(state.error){root.appendChild(element('p',state.error));root.appendChild(action('Retry',function(){return refreshSportsView(state);}));}
      var feed=state.feed;if(!feed)return Promise.resolve();
      root.appendChild(element('p','Scores and statistics: '+feed.provider+' · '+feed.fetchedAt,'muted'));
      if(state.event){
        var event=feed.event;
        if(!event||event.id!==state.event.id)throw Error('This game changed.');
        root.appendChild(element('h2',event.away.name+' '+(event.away.score||'')+' · '+event.home.name+' '+(event.home.score||'')));
        root.appendChild(element('p',event.status.detail||''));root.appendChild(element('p',(event.broadcasts||[]).join(' · ')));
        teamFollow(root,event.away,state.league);teamFollow(root,event.home,state.league);
        var tabs=element('div',undefined,'actions');['Summary','Stats','Plays','Coverage'].forEach(function(tab){tabs.appendChild(action(tab,function(){state.panel=tab;return render();}));});root.appendChild(tabs);
        if(state.panel==='Stats'){(event.stats||[]).slice(0,50).forEach(function(stat){root.appendChild(element('p',stat.label+' · '+(stat.away||'—')+' / '+(stat.home||'—')));});if(!event.stats.length)root.appendChild(element('p','No statistics are available for this game yet.'));}
        else if(state.panel==='Plays'){
          var plays=event.plays||[],end=state.playEnd||plays.length,start=Math.max(0,end-80);
          if(start>0)root.appendChild(action('Earlier plays',function(){state.playEnd=start;return render();}));
          plays.slice(start,end).forEach(function(play){root.appendChild(element('p',(play.clock?play.clock+' · ':'')+play.text));});
          if(end<plays.length)root.appendChild(action('Later plays',function(){state.playEnd=Math.min(plays.length,end+80);return render();}));
          if(!plays.length)root.appendChild(element('p','No plays are available for this game yet.'));
        }else if(state.panel==='Coverage'){reportedSports(feed,selection(state.event,state.league),true,!!state.error);}
        else {root.appendChild(element('p',event.date||''));root.appendChild(element('p',event.venue||''));reportedSports(feed,selection(state.event,state.league),false,!!state.error);}
      }else if(state.tab==='standings'){
        (feed.groups||[]).forEach(function(group){root.appendChild(element('h2',group.name));group.entries.forEach(function(row){var card=element('section',undefined,'sports-card');card.appendChild(element('h3',(row.rank===null||row.rank===undefined?'':row.rank+'. ')+row.team.name));card.appendChild(element('p',Object.keys(row.stats).map(function(k){return k+': '+row.stats[k];}).join(' · ')));teamFollow(card,row.team,state.league);root.appendChild(card);});});
      }else if(state.tab==='teams'){
        (feed.teams||[]).forEach(function(team){var card=element('section',undefined,'sports-card');card.appendChild(element('h3',team.name));teamFollow(card,team,state.league);root.appendChild(card);});
      }else{
        var events=(feed.events||[]).filter(function(event){return !state.followed||client.follows(event.home,state.league)||client.follows(event.away,state.league);});
        events.forEach(function(event){var card=element('section',undefined,'sports-card');card.appendChild(element('h3',event.away.name+' '+(event.away.score||'')+' · '+event.home.name+' '+(event.home.score||'')));card.appendChild(element('p',event.status.detail||event.date||''));card.appendChild(action('Game details',function(){return enter({kind:'sports',sports:{league:state.league,date:state.date,tab:'scores',event:event}},null,true);}));root.appendChild(card);});
        if(!events.length)root.appendChild(element('p',state.followed?'No games match your followed teams on this date.':'No games are scheduled on this date.'));
      }
      var live=state.event?feed.event.status.state==='in':(feed.events||[]).some(function(e){return e.status.state==='in';});
      if(!state.error&&(live||state.date===new Date().toISOString().slice(0,10))&&(!state.tab||state.tab==='scores')){
        refreshTimer=setInterval(function(){if(!document.hidden&&own===serial&&!state.pending)run(function(){return refreshSportsView(state);});},30000);
      }
      return Promise.resolve();
    }
    function discovery(){
      controls(route.title||'Explore sports');
      if(!window.BluefinTVSportsDiscovery){root.appendChild(element('p','Sports discovery is unavailable in this package. Reload the updated app.'));return Promise.resolve();}
      var own=serial,selectedRoute=route,account=options.context?options.context():'',host=element('section');root.appendChild(host);
      discoveryView=window.BluefinTVSportsDiscovery.create({root:host,client:client,input:route.input,checkpoint:route.checkpoint,
        current:function(){return own===serial&&route===selectedRoute&&!!root&&account===(options.context?options.context():'');},
        select:function(input,title){return enter({kind:'sportsDiscovery',input:input,title:title},null,true);},
        handoff:function(url){
          function current(){return own===serial&&route===selectedRoute&&!document.hidden&&account===(options.context?options.context():'');}
          if(!current())return Promise.reject(abort());
          return options.handoff(url,current);
        },guide:options.sportsGuide,notice:options.notice});
      return discoveryView.ready;
    }
    function render(){
      cleanup();
      try{
        if(!root||!route)return Promise.resolve();
        if(route.kind==='directory')return directoryView();
        if(route.kind==='directoryDetail')return directoryDetail();
        if(route.kind==='home')return home(route.scope);
        if(route.kind==='settings')return settings();
        if(route.kind==='search')return search();
        if(route.kind==='browse')return browse();
        if(route.kind==='detail')return detail();
        if(route.kind==='reader')return reader();
        if(route.kind==='youtube')return youtube();
        if(route.kind==='sports')return sports();
        if(route.kind==='sportsDiscovery')return discovery();
      }catch(e){error(e);}
      return Promise.resolve();
    }
    function open(kind,host,scope){history=[];client.refresh();var next=kind==='directory'?{kind:'directory',window:pageWindow('iptv-org')}:kind==='sports'?{kind:'sports',sports:{league:client.preferences().league,date:new Date().toISOString().slice(0,10),tab:'scores'}}:{kind:kind,scope:scope};return enter(next,host,false);}
    return {open:open,cancel:cancel,back:back,client:client,render:render,hasHistory:function(){return history.length>0;}};
  }
  function bookSections(text){
    if(typeof text!=='string'||!text.length||new TextEncoder().encode(text).length>4*1048576)throw Error('The complete book text is invalid.');
    var pages=[],start=0;
    while(start<text.length){var end=Math.min(start+12000,text.length),last=text.charCodeAt(end-1);if(end<text.length&&last>=0xd800&&last<=0xdbff)end--;pages.push(text.slice(start,end));start=end;}
    return pages;
  }
  function mediaURL(plan){
    if(!plan||plan.schema!==1||!plan.item||plan.item.sourceId!==plan.sourceId||plan.item.id!==plan.itemId||
      !Array.isArray(plan.item.permittedActions)||plan.item.permittedActions.indexOf('play')<0||
      plan.item.hasChildren!==false||['movie','episode','musicVideo','audio','audiobook','tvChannel'].indexOf(plan.item.kind)<0)throw Error('Invalid public media plan.');
    var url=window.BluefinLiveDirectory.url(plan.streamUrl),mime=String(plan.mimeType||'').toLowerCase().split(';')[0];
    if(url.protocol!=='https:'||url.username||url.password||url.hash||url.origin===window.location.origin)throw Error('Invalid public media route.');
    if(plan.sourceId==='blender'&&plan.itemId==='sample-bunny'&&url.href==='https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8'&&mime==='application/vnd.apple.mpegurl')return url.href;
    if(/mpegurl/.test(mime)&&/\.m3u8$/i.test(url.pathname))return url.href;
    if(/dash\+xml/.test(mime)||/\.mpd$/i.test(url.pathname))throw Error('Open this source in its original player. This TV public path supports direct files and clear HLS.');
    if(mime&&!/^(audio\/(mpeg|mp3|mp4|aac|ogg|flac|wav|x-wav)|video\/(mp4|webm|ogg))$/.test(mime))throw Error('The TV does not support this public media format.');
    return url.href;
  }
  window.BluefinPublic={programmeRow:programmeRow,watchProgrammeRows:watchProgrammeRows,create:create,createClient:createClient,pageWindow:pageWindow,pagePoint:pagePoint,followingPage:followingPage,addPage:addPage,loadCatalogPages:loadCatalogPages,selection:selection,mediaURL:mediaURL,bookSections:bookSections};
}());

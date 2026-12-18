/* On-demand video/course views. Progress stays on this device; media is not cached. */
(()=>{'use strict';
const $=id=>document.getElementById(id),el=(tag,text,cls)=>{const n=document.createElement(tag);if(text!==undefined)n.textContent=text;if(cls)n.className=cls;return n;};
const user=document.querySelector('meta[name="refseek-username"]')?.content||'local';
const icons={folder:'<svg viewBox="0 0 32 32" aria-hidden="true"><path fill="#151515" d="M1 7h12l3 3h15v18H1z"/><path fill="#fff1a3" d="M2 8h10l4 3h14v3H2z"/><path fill="#b2811c" d="M2 14h28v13H2z"/><path fill="#ffdc66" d="M5 15h26l-5 12H1z"/><path stroke="#fff6bb" d="M5 15h25M5 15L2 25"/></svg>',dvd:'<svg viewBox="0 0 16 16" aria-hidden="true"><path fill="#17213b" d="M5 0h6v1h2v2h2v2h1v6h-1v2h-2v2h-2v1H5v-1H3v-2H1v-2H0V5h1V3h2V1h2z"/><path fill="#d9e6ff" d="M5 1h6v1h2v2h2v7h-1v2h-3v2H5v-1H3v-3H1V5h1V3h3z"/><path fill="#8dd4f6" d="M3 3h3v3H3zm7 7h3v3h-3z"/><path fill="#edbbfa" d="M10 2h2v3h-2zM3 10h2v3H3z"/><path fill="#17213b" d="M6 5h4v1h1v4h-1v1H6v-1H5V6h1z"/><path fill="#fffdf3" d="M7 6h2v1h1v2H9v1H7V9H6V7h1z"/></svg>',flame:window.refseekFlame};
function icon(name){const n=el('span',undefined,'media-icon '+name);n.innerHTML=icons[name];return n;}
const style=el('style');style.textContent=`.media-browser,.course-workspace{padding:16px;border:1px solid var(--border,#6c77a8);margin:16px 0;background:var(--surface,transparent)}.media-toolbar{display:flex;gap:12px;align-items:center;flex-wrap:wrap;margin-bottom:16px}.media-grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(min(100%,220px),1fr));gap:14px}.media-card{display:flex;flex-direction:column;gap:10px;align-items:flex-start;text-align:left;padding:16px!important;min-height:160px;overflow-wrap:anywhere}.media-card:focus-visible{outline:3px solid #23a5ff}.media-icon{display:inline-flex;width:64px;height:64px;image-rendering:pixelated}.media-icon svg{width:100%;height:100%;shape-rendering:crispEdges}.media-icon.dvd{width:24px;height:24px}.media-icon.flame{width:16px;height:20px;vertical-align:middle}.course-icon{display:flex;align-items:end;gap:4px}.course-title{display:flex;align-items:center;gap:8px;overflow-wrap:anywhere}.video-player{background:#090b17;border:2px solid var(--border,#6c77a8);width:100%;min-width:0;display:flex;flex-direction:column}.video-player video{display:block;max-height:65vh;width:100%;background:#000;min-height:180px}.video-controls{display:flex;gap:8px;padding:10px;align-items:center;flex-wrap:wrap;background:var(--surface2,#202a4c);color:var(--text,inherit)}.video-controls button,.video-controls select{font:inherit}.video-seek{flex:1 1 180px;min-width:80px}.video-volume{width:80px}.course-layout{display:grid;grid-template-columns:minmax(0,1fr) minmax(200px,30%);gap:16px}.course-playlist{max-height:65vh;overflow:auto;display:flex;flex-direction:column;gap:4px}.course-playlist button{text-align:left;overflow-wrap:anywhere}.course-playlist [aria-current=true]{border-left:4px solid #23a5ff!important}.course-files{display:flex;gap:8px;flex-direction:column;margin-top:16px}.course-files>div{display:flex;align-items:center;gap:10px;flex-wrap:wrap;overflow-wrap:anywhere}.video-player:fullscreen{justify-content:center;height:100%;width:100%;background:#090b17}.video-player:fullscreen video{max-height:calc(100vh - 90px);flex:1;min-height:0}.course-location{outline:2px solid #23a5ff!important}.course-mode #foldertree th:nth-child(4),.course-mode #foldertree th:nth-child(5),.course-mode #foldertree td:nth-child(4),.course-mode #foldertree td:nth-child(5){display:none}.course-mode .map-workspace{grid-template-columns:minmax(240px,28%) minmax(0,1fr)}.course-mode .map-heading,.course-mode .map-name-search{display:none}@media(max-width:850px){.course-mode .map-workspace{grid-template-columns:minmax(0,1fr)}}.media-error{padding:12px;color:var(--text,inherit);background:var(--surface,transparent)}@media(max-width:850px){.course-layout{grid-template-columns:minmax(0,1fr)}.course-playlist{max-height:250px}.video-controls{gap:6px}}`;
document.head.append(style);
style.textContent+='.media-toolbar h3{min-width:0;max-width:100%;overflow-wrap:anywhere}';
style.textContent+='.video-stable-text{display:inline-grid;white-space:nowrap;font-variant-numeric:tabular-nums}.video-stable-text>span,.video-stable-text::after{grid-area:1/1}.video-stable-text::after{content:attr(data-width-sample);visibility:hidden}';
const pane=el('section',undefined,'media-browser');pane.hidden=true;pane.id='media-browser';$('search_panel').append(pane);
const coursePane=el('section',undefined,'course-workspace');coursePane.hidden=true;coursePane.id='course-workspace';$('map-search-results').append(coursePane);
let mode='videos',course=null,library='',items=[],videos=[],player=null,active=null,ticket=0,offset=0,more=false;
const collator=new Intl.Collator(undefined,{numeric:true,sensitivity:'base'});
const progressKey=id=>'refseek-playback:'+user+':'+(state.libraryId||library)+':'+id;
function read(key){try{return JSON.parse(localStorage.getItem(key)||'null');}catch{return null;}}
function write(key,value){try{localStorage.setItem(key,JSON.stringify(value));}catch{}}
function time(n){if(!Number.isFinite(n))return '0:00';n=Math.max(0,Math.floor(n));return (n>=3600?Math.floor(n/3600)+':':'')+String(Math.floor(n/60)%60).padStart(n>=3600?2:1,'0')+':'+String(n%60).padStart(2,'0');}
function stop(){
 if(!player)return;
 const {video,save,cancelSeek}=player;
 save();cancelSeek();player=null;active=null;
 video.pause();video.removeAttribute('src');video.load();
}
function closeBrowser(){++ticket;document.body.classList.remove("course-mode");pane.hidden=true;coursePane.hidden=true;$('shared-search-results').hidden=false;stop();course=null;}
function displayPath(value){let p=String(value).replaceAll('\\','/');if(p.toLowerCase().startsWith('//?/unc/'))p='//'+p.slice(8);else if(p.startsWith('//?/'))p=p.slice(4);return p.replaceAll('/','\\');}
function relative(item){if(!course)return item.name;const path=String(item.path).replaceAll('/','\\'),base=String(course.path).replaceAll('/','\\');return path.toLowerCase().startsWith(base.toLowerCase()+'\\')?path.slice(base.length+1):item.name;}
function playerFor(item,host,restoreTime=null){
 stop();
 active=item;
 const box=el('div',undefined,'video-player'),stage=el('div',undefined,'video-stage'),video=el('video');
 const loading=el('span','Opening video…','video-loading');
 loading.setAttribute('role','status');
 video.preload=!phoneAppearance.matches || Number.isFinite(item.start_ms) ? 'metadata' : 'none';
 video.playsInline=true;
 video.setAttribute('aria-label',item.name);
 stage.append(video,loading);
 box.append(stage);
 const controls=el('div',undefined,'video-controls'),seek=el('input'),mute=el('button','Mute'),volume=el('input'),rate=el('select'),full=el('button','Fullscreen');
 const play=el('button',undefined,'video-stable-text'),playLabel=el('span','Play');
 const clock=el('span',undefined,'video-stable-text'),clockLabel=el('span','0:00 / 0:00');
 play.dataset.widthSample='Pause';
 clock.dataset.widthSample=clockLabel.textContent;
 play.append(playLabel);clock.append(clockLabel);
 seek.type='range';seek.min='0';seek.max='0';seek.step='any';seek.value='0';seek.className='video-seek';seek.setAttribute('aria-label','Seek video');seek.dataset.noValuePopup='';seek.style.touchAction='none';
 seek.disabled=true;
 seek.setAttribute('aria-description','Hold Shift for fine scrubbing while paused.');
 volume.type='range';volume.min='0';volume.max='100';volume.step='5';volume.value='80';volume.className='video-volume';volume.setAttribute('aria-label','Volume');video.volume=.8;
 for(const n of [.5,.75,1,1.25,1.5,1.75,2]){const o=el('option',n+'×');o.value=String(n);o.selected=n===1;rate.append(o);}rate.setAttribute('aria-label','Playback speed');
 const previous=el('button','Previous'),next=el('button','Next');previous.disabled=!course||videos.findIndex(v=>v.id===item.id)<=0;next.disabled=!course||videos.findIndex(v=>v.id===item.id)>=videos.length-1;
 previous.onclick=()=>select(videos[videos.findIndex(v=>v.id===item.id)-1]);next.onclick=()=>select(videos[videos.findIndex(v=>v.id===item.id)+1]);
 const transport=el('div',undefined,'video-transport'),navigation=el('div',undefined,'video-navigation');
 full.className='video-fullscreen';
 transport.append(play,seek,clock,mute,volume,rate,full);
 const match=Number.isFinite(item.start_ms)?el('button','Jump to match · '+time(item.start_ms/1000)):null;
 if(match){match.disabled=true;transport.append(match);}
 navigation.classList.toggle('no-course',!course);
 navigation.append(previous,next);
 controls.append(transport,navigation);
 box.append(controls);
 const error=el('div',undefined,'media-error');error.hidden=true;const download=el('a','Download original');download.href='/media/'+item.id+'?download=1';error.append(el('span','This video could not be played. Its codec may be unsupported, or access changed. '),download);box.append(error);
 const key=progressKey(item.id);
 let last=0,opened=false,watched=false,drag=null,pending=null,seeking=null,seekTimeout;
 const seekError=el('p','','media-seek-error');seekError.hidden=true;seekError.setAttribute('role','status');box.append(seekError);
 let failedSeek=null;
 const retrySeek=el('button','Retry seek');retrySeek.hidden=true;box.append(retrySeek);
 function save(){
   if(watched && opened && !drag && !pending && !seeking && !video.seeking && Number.isFinite(video.duration) && video.duration>0){
     write(key,{time:video.ended||video.currentTime>=video.duration-2?0:video.currentTime,duration:video.duration,saved:Date.now()});
   }
 }
 function updateTime(){
   const target=drag?.target??pending?.target??seeking?.target??video.currentTime;
   seek.value=String(target);
   seek.setAttribute('aria-valuetext',time(target));
   clockLabel.textContent=time(target)+' / '+time(video.duration);
 }
 function cancelSeek(){
   clearTimeout(seekTimeout);
   const pointer=drag?.pointer;drag=null;pending=null;seeking=null;
   if(pointer!==undefined && seek.hasPointerCapture(pointer))seek.releasePointerCapture(pointer);
 }
 function failSeek(){
   failedSeek=pending?.target??seeking?.target??drag?.target;
   cancelSeek();video.pause();updateTime();
   seekError.textContent='Could not seek to that position.';seekError.hidden=false;retrySeek.hidden=failedSeek===undefined;
 }
 function finishSeek(){
   if(!seeking)return;
   clearTimeout(seekTimeout);
   const complete=seeking;seeking=null;
   if(pending){pumpSeek();return;}
   updateTime();
   if(complete.commit && !drag && !video.ended && complete.resume){
     video.play().catch(e=>{if(e.name!=='AbortError')showError();});
   }
 }
 function pumpSeek(){
   if(seeking || !pending || video.seeking)return;
   seeking=pending;pending=null;
   if(Math.abs(video.currentTime-seeking.target)<.001){finishSeek();return;}
   try{
     video.currentTime=seeking.target;
     seekTimeout=setTimeout(failSeek,8000);
   }catch{failSeek();}
 }
 function requestSeek(target,commit=true,resume=false){
   if(!Number.isFinite(video.duration) || video.duration<=0 || !Number.isFinite(target))return;
   target=Math.max(0,Math.min(video.duration,target));
   seekError.textContent='';seekError.hidden=true;retrySeek.hidden=true;
   pending={target,commit,resume:resume && target<video.duration};
   updateTime();pumpSeek();
 }
 function frameAvailable(){
   if(video.seeking || video.readyState<HTMLMediaElement.HAVE_CURRENT_DATA)return;
   opened=true;
   loading.hidden=true;
   seek.disabled=!Number.isFinite(video.duration)||video.duration<=0;
   if(match)match.disabled=seek.disabled;
   updateTime();
 }
 function showError(){
   if(player?.video!==video)return;
   cancelSeek();
   loading.hidden=true;
   error.hidden=false;
   if(video.error)playLabel.textContent='Retry';
 }
 video.onloadedmetadata=()=>{
   seek.max=String(Number.isFinite(video.duration)?video.duration:0);
   const end=time(video.duration);
   clock.dataset.widthSample=end+' / '+end;
   const saved=read(key);
   if(Number.isFinite(restoreTime))requestSeek(restoreTime);
   else if(!match && saved&&Number.isFinite(saved.time)&&saved.time>0&&saved.time<video.duration-2&&Math.abs(saved.duration-video.duration)<2)requestSeek(saved.time);
   updateTime();
 };
 video.onloadeddata=video.oncanplay=video.onplaying=frameAvailable;
 video.onseeked=()=>{if(seeking)finishSeek();else pumpSeek();frameAvailable();};
 video.onwaiting=()=>{
   if(video.paused && opened)return;
   loading.textContent=opened?'Buffering…':'Opening video…';
   loading.hidden=false;
 };
 video.ontimeupdate=()=>{
   updateTime();
   if(performance.now()-last>5000){last=performance.now();save();}
 };
 video.onplay=()=>{watched=true;playLabel.textContent='Pause';error.hidden=true;};
 video.onpause=()=>{playLabel.textContent='Play';if(opened)loading.hidden=true;if(player?.video===video)save();};
 video.onended=()=>{playLabel.textContent='Play';save();};
 video.onerror=showError;
 play.onclick=()=>{
   if(drag || seeking || pending)return;
   if(!video.paused){video.pause();return;}
   if(video.error){
     opened=false;
     seek.disabled=true;
     loading.textContent='Opening video…';
     loading.hidden=false;
     error.hidden=true;
     video.load();
   }
   video.play().catch(e=>{if(e.name!=='AbortError')showError();});
 };
 function pointerTarget(event){
   if(drag.fine)return Math.max(0,Math.min(video.duration,drag.start+(event.clientX-drag.x)/30));
   const rect=seek.getBoundingClientRect();
   // The native thumb has an 8 CSS pixel inset, scaled with the range.
   const inset=8*rect.width/Math.max(1,seek.offsetWidth);
   return video.duration*Math.max(0,Math.min(1,(event.clientX-rect.left-inset)/Math.max(1,rect.width-2*inset)));
 }
 seek.onpointerdown=event=>{
   if(!event.isPrimary || event.button!==0 || seek.disabled || drag)return;
   event.preventDefault();seek.focus({preventScroll:true});seek.setPointerCapture(event.pointerId);
   const current=pending?.target??seeking?.target??video.currentTime;
   const resume=!video.paused || !!(pending?.resume??seeking?.resume);
   drag={pointer:event.pointerId,x:event.clientX,start:current,target:current,resume,fine:!resume&&event.shiftKey};
   if(seeking)seeking.resume=false;
   video.pause();
   drag.target=pointerTarget(event);requestSeek(drag.target,false);
 };
 seek.onpointermove=event=>{
   if(event.pointerId!==drag?.pointer)return;
   drag.target=pointerTarget(event);requestSeek(drag.target,false);
 };
 seek.onpointerup=event=>{
   if(event.pointerId!==drag?.pointer)return;
   const {target,resume}=drag;drag=null;
   requestSeek(target,true,resume);
 };
 function abortDrag(){
   const {pointer,start,resume}=drag;drag=null;
   if(seek.hasPointerCapture(pointer))seek.releasePointerCapture(pointer);
   requestSeek(start,true,resume);
 }
 seek.onpointercancel=seek.onlostpointercapture=event=>{
   if(event.pointerId!==drag?.pointer)return;
   abortDrag();
 };
 seek.onkeydown=event=>{
   if(event.key==='Escape' && drag){event.preventDefault();abortDrag();return;}
   const current=pending?.target??seeking?.target??video.currentTime;
   const step=video.paused?1/30:5;
   const offsets={ArrowLeft:-step,ArrowDown:-step,ArrowRight:step,ArrowUp:step,PageDown:-5,PageUp:5};
   if(!(event.key in offsets)&&!['Home','End'].includes(event.key))return;
   event.preventDefault();
   requestSeek(event.key==='Home'?0:event.key==='End'?video.duration:current+offsets[event.key]);
 };
 seek.oninput=()=>{if(!drag)requestSeek(Number(seek.value));};
 if(match)match.onclick=()=>requestSeek(item.start_ms/1000);
 retrySeek.onclick=()=>requestSeek(failedSeek);
 mute.onclick=()=>{video.muted=!video.muted;mute.textContent=video.muted?'Unmute':'Mute';};
 volume.oninput=()=>{video.volume=Number(volume.value)/100;};
 rate.onchange=()=>{video.playbackRate=Number(rate.value);};
 full.onclick=()=>{if(document.fullscreenElement)document.exitFullscreen().catch(()=>{});else box.requestFullscreen?.().catch(()=>{});};
 box.tabIndex=0;
 box.onkeydown=e=>{
   if(['INPUT','SELECT','BUTTON','A'].includes(e.target.tagName))return;
   if(e.code==='Space'||e.key==='k')play.click();
   else if(e.key==='ArrowRight'&&!seek.disabled)requestSeek(video.currentTime+5);
   else if(e.key==='ArrowLeft'&&!seek.disabled)requestSeek(video.currentTime-5);
   else if(e.key==='f')full.click();
   else if(e.key==='m')mute.click();
   else return;
   e.preventDefault();
 };
 host.replaceChildren(box);
 player={video,save,cancelSeek,position:()=>drag?.start??video.currentTime};
 video.src='/media/'+item.id;
 if(course)write('refseek-course-last:'+user+':'+library+':'+course.path,item.id);
 document.querySelectorAll('.course-playlist button').forEach(b=>b.setAttribute('aria-current',String(b.dataset.id===item.id)));
}
function visit(action){return window.RefseekNavigation?window.RefseekNavigation.visit(action):action();}
function select(item){if(item)visit(()=>playerFor(item,$('course-video')));}
function showStandalone(item,restoreTime){
 const stage=el('div');pane.replaceChildren();toolbar(pane,item.name,false);pane.append(stage);playerFor(item,stage,restoreTime);
}
async function load(append=false){const serial=++ticket;const params=new URLSearchParams({limit:'200',offset:String(append?offset:0)});if(course)params.set('course',course.path);try{const r=await fetch('/api/media?'+params);const data=await r.json();if(!r.ok)throw Error(data.error||'Could not load media');if(serial!==ticket)return false;library=data.library_id;items=append?items.concat(data.items):data.items;items.sort((a,b)=>collator.compare(a.path,b.path));offset=(append?offset:0)+data.items.length;more=data.more;videos=items.filter(i=>i.kind==='video');if(course)renderCourse();else renderCollection(data.courses);return true;}catch(e){if(serial===ticket)(course?coursePane:pane).append(el('p',e.message,'media-error'));return false;}}
function toolbar(host,title,allowRefresh=true){const bar=el('div',undefined,'media-toolbar');bar.append(el('h3',title));const back=el('button','Back');back.onclick=()=>{if(!window.RefseekNavigation?.back()){closeBrowser();showTab('search');}};bar.append(back);if(allowRefresh){const refresh=el('button','Refresh');refresh.onclick=()=>load();bar.append(refresh);}host.append(bar);}
function renderCollection(courses){stop();pane.replaceChildren();toolbar(pane,mode==='courses'?'Courses':'Videos');const grid=el('div',undefined,'media-grid');pane.append(grid);const rows=mode==='courses'?courses:items;for(const item of rows){const card=el('button',undefined,'media-card');if(item.spicy||item.degenerate)card.classList.add('spicy-folder');if(item.degenerate)card.classList.add('degenerate-folder');if(mode==='courses'){const art=el('span',undefined,'course-icon');art.append(icon('folder'),icon('dvd'));card.append(art,el('strong',item.name),el('span',item.videos+' videos · '+item.files+' files'));card.ondblclick=()=>visit(()=>openCourse(item));card.onclick=()=>{card.setAttribute('aria-selected','true');};card.onkeydown=e=>{if(e.key==='Enter'){e.preventDefault();visit(()=>openCourse(item));}};let taps=0;card.addEventListener('touchend',e=>{if(Date.now()-taps<500){e.preventDefault();visit(()=>openCourse(item));}taps=Date.now();});}else{card.append(icon('dvd'),el('strong',item.name),el('span','Click to load video'));card.onclick=()=>visit(()=>showStandalone(item));}if(item.spicy||item.degenerate)card.append(icon('flame'),el('span',item.degenerate?'Degenerate':'Spicy'));grid.append(card);}if(!rows.length)pane.append(el('p',mode==='courses'?'No marked courses are visible. Mark a folder as Course and scan it.':'No standalone videos are visible. Scan a folder containing videos.'));if(more&&mode==='videos'){const next=el('button','Load more');next.onclick=()=>load(true);pane.append(next);}}
function renderCourse(){
 const keep=active?.id;player?.save();if(player)stop();coursePane.replaceChildren();toolbar(coursePane,'Course');const bread=el('div',undefined,'course-title');bread.append(icon('folder'),icon('dvd'),el('strong',displayPath(course.path)));if(course.spicy||course.degenerate)bread.append(icon('flame'),el('span',course.degenerate?'Degenerate':'Spicy'));coursePane.append(bread);
 const layout=el('div',undefined,'course-layout'),stage=el('div'),playlist=el('nav',undefined,'course-playlist');stage.id='course-video';stage.append(el('p','Choose a video to load it. Playback progress is remembered on this device.'));playlist.setAttribute('aria-label','Course playlist');layout.append(stage,playlist);coursePane.append(layout);
 for(const item of videos){const b=el('button',relative(item));b.dataset.id=item.id;b.onclick=()=>select(item);playlist.append(b);}
 const files=el('div',undefined,'course-files');
 files.append(el('h4','Course files — read only'));
 for(const item of items.filter(i=>i.kind!=='video')){
   const row=el('div'),download=el('a','Download');
   download.href='/media/'+item.id+'?download=1';
   row.append(el('span',relative(item)),download);
   if(item.preview){
     const preview=el('button','Preview');
     preview.onclick=()=>{
       player?.video.pause();
       const pdf=item.pdf?{...item.pdf,page:1}:null;
       const params=new URLSearchParams({path:item.path,...(pdf?{page:'1'}:{})});
       const source=new URLSearchParams({path:item.path});
       if(item.kind==='image')source.set('view','1');
       const original=pdf||item.kind==='image'?'/file?'+source:download.href;
       openLightbox({...item,pdf,rel:item.name,thumb:'/thumb?'+params,preview:'/thumb?'+params+'&large=1',open:original});
     };
     row.append(preview);
   }
   files.append(row);
 }
 coursePane.append(files);if(more){const b=el('button','Load more course files');b.onclick=()=>load(true);coursePane.append(b);}if(keep){const item=videos.find(i=>i.id===keep);if(item)playerFor(item,stage);}
}
const mapKey=path=>{let p=String(path).replaceAll('\\','/');if(p.toLowerCase().startsWith('//?/unc/'))p='//'+p.slice(8);else if(p.startsWith('//?/'))p=p.slice(4);return p.replace(/\/+$/,'').toLowerCase();};
const priorFolders=renderFolders;renderFolders=(...args)=>{const result=priorFolders(...args);if(course)document.querySelectorAll('.folder-filter-row').forEach(row=>{if(mapKey(row.dataset.folder)===mapKey(course.path)){row.classList.add('course-location');row.querySelector('.folder-name')?.click();}});return result;};
function openCourse(value){document.body.classList.add("course-mode");stop();course=value;pane.hidden=true;coursePane.hidden=false;closeLightbox();showTab('map');$('shared-search-results').hidden=true;const target=mapKey(value.path);for(const key of folderChildren.keys()){const parent=mapKey(key);if(key&&(target===parent||target.startsWith(parent+'/')))openFolders.add(key);}renderFolders();document.querySelector('.course-location')?.scrollIntoView({block:'nearest'});return load();}
function openMatch(hit){
 ++ticket;stop();course=null;videos=[];mode='videos';showTab('search');
 pane.hidden=false;coursePane.hidden=true;$('shared-search-results').hidden=true;
 showStandalone({...hit.video,name:hit.rel});
}
function openCollection(view){stop();course=null;mode=view;showTab('search');pane.hidden=false;coursePane.hidden=true;$('shared-search-results').hidden=true;pane.replaceChildren(el('p','Loading '+view+'…'));return load();}
function historyState(){
 if(pane.hidden && coursePane.hidden)return null;
 return {mode,course,item:active,position:player?.position()};
}
async function restoreHistory(view,stillCurrent){
 if(!view)return true;
 if(view.course){
   if(!await openCourse(view.course) || !stillCurrent())return false;
   if(view.item){
     const item=videos.find(item=>item.id===view.item.id);
     if(!item)return false;
     playerFor(item,$('course-video'),view.position);
   }
   return true;
 }
 if(!view.item)return openCollection(view.mode);
 const ownTicket=++ticket;
 try{
   if(!/^[a-f0-9]{64}$/i.test(view.item.id))return false;
   const response=await fetch('/media/'+view.item.id,{method:'HEAD',cache:'no-store'});
   if(!response.ok || ownTicket!==ticket || !stillCurrent())return false;
 }catch{return false;}
 mode=view.mode;pane.hidden=false;$('shared-search-results').hidden=true;
 showStandalone(view.item,view.position);return true;
}
window.RefseekMedia={openMatch:hit=>visit(()=>openMatch(hit)),open:view=>visit(()=>openCollection(view)),closeBrowser,
 openCourse:value=>visit(()=>openCourse(value)),historyState,restoreHistory};
addEventListener('pagehide',()=>player?.save());document.addEventListener('visibilitychange',()=>{if(document.hidden)player?.save();});
const originalTab=showTab;showTab=(name,...args)=>{if(name!==(course?'map':'search')&&(!pane.hidden||!coursePane.hidden))closeBrowser();originalTab(name,...args);};
})();

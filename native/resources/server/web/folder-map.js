/* Map is the existing folder scope UI beside the shared Search results. */
(()=>{
 'use strict';const $=id=>document.getElementById(id),panel=$('map_panel');if(!panel)return;
 panel.innerHTML='<h2>Map</h2><div class="map-heading"><button type="button" id="map-edit-search">Edit search</button><span id="map-query" class="hint"></span></div><div class="map-workspace"><aside id="map-folders"></aside><section id="map-search-results" aria-label="Search results"></section></div>';
 const details=$('folderfilters'),folders=document.createElement('section');folders.id='folderfilters';folders.className='map-folder-controls';
 const title=document.createElement('h3');title.textContent='Search folders';folders.append(title);
 for(const child of [...details.childNodes])if(child.nodeName!=='SUMMARY')folders.append(child);
 details.replaceWith(folders);$('map-folders').append(folders);
 const empty=document.createElement('p');empty.className='hint';empty.textContent='No indexed folders. Add a folder in Library to begin.';folders.append(empty);
 const summary=document.createElement('details');
 summary.className='map-scope-summary';
 summary.open=true;
 summary.innerHTML=`<summary class="search-scope-title">Search scope</summary>
  <div class="search-scope-heading"><button type="button" id="map-choose-folders">Choose in Map</button><div class="scope-bulk-actions"></div></div>
  <div id="scope-pdf-only" hidden></div>
  <p id="scope-status" class="scope-status" role="status"></p>
  <div class="scope-window"></div>`;
 const scopeSections=['favorites','include','skip'];
 const scopeWindow=summary.querySelector('.scope-window');
 const scopeStatus=summary.querySelector('#scope-status');
 const pdfOnlyStatus=summary.querySelector('#scope-pdf-only');
 let bookmarkJump=null, pendingRemoval=null;
 const scopeArrival=new Set();
 const bookmarkDialog=document.createElement('dialog');
 bookmarkDialog.className='scope-bookmark-confirm';
 bookmarkDialog.setAttribute('aria-labelledby','scope-confirm-title');
 bookmarkDialog.setAttribute('aria-describedby','scope-confirm-items');
 bookmarkDialog.innerHTML=`<form method="dialog"><h2 id="scope-confirm-title"></h2><ul id="scope-confirm-items"></ul>
  <div class="bar"><button value="keep" type="submit" autofocus>Keep</button><button value="remove" type="submit">Remove</button></div></form>`;
 document.body.append(bookmarkDialog);
 const mapTypes=document.createElement('fieldset');
 mapTypes.id='map-file-types';
 mapTypes.innerHTML='<legend>File types on Map</legend><div class="map-type-buttons"></div>';
 folders.before(mapTypes);
 const fileTypes=[['','All files'],['document','PDFs'],['video','Videos'],['still','Images'],['gif','GIFs'],['audio','Audio'],['text','Text files'],['other','Other']];
 const mapKinds=new Set();
 const mapTypeButtons=new Map();
 let favoriteKey=null, favorites=new Map(), indexedSource=null, indexed=new Map();
 let mapJump=null;
 const pdfPanel=document.createElement('details');
 pdfPanel.id='map-pdfs';
 pdfPanel.innerHTML='<summary>PDFs</summary><div class="pdf-scope-body"><div id="map-pdf-choices" class="pdf-scope-choices"></div><form id="map-pdf-form"><label for="map-pdf-query">PDF name</label><div class="bar"><input id="map-pdf-query" type="search" placeholder="Filter by PDF name"><button type="submit">Find PDFs</button></div></form><p id="map-pdf-status" class="hint" role="status"></p><div id="map-pdf-results" class="pdf-scope-choices"></div><button type="button" id="map-pdf-more" hidden>Load more PDFs</button></div>';
 folders.before(pdfPanel);
 const previewSkips=[];
 let revealSkip=null;
 let pdfPicker={query:'', offset:0, rows:[], more:false, controller:null};
 const folderPdfs=new Map();
 const scope=(value=scopePayload())=>JSON.stringify([value.roots||[],value.excluded_roots||[],value.only_folder||null,value.included_pdfs||[],value.excluded_pdfs||[]]);

 function samePath(a,b){return folderKey(a)===folderKey(b);}
 function entry(set,path){return [...set].find(item=>samePath(item,path));}
 function includedPdfPaths(){return state.onlyPdf?[state.onlyPdf]:[...state.includePdfs];}
 function pdfName(path){
  return String(path).split(/[\\/]/).filter(Boolean).pop() || 'PDF';
 }
 function pdfChoiceName(path){
  const parts=String(path).split(/[\\/]/).filter(Boolean);
  return parts.length>1?parts.at(-1)+' · '+parts.at(-2):pdfName(path);
 }
 function folderIndex(){
  if(indexedSource!==folderChildren){
   indexedSource=folderChildren;
   indexed=new Map([...folderChildren.values()].flat().map(row=>[folderKey(row.path),row]));
  }
  return indexed;
 }
 function parentOf(path){return path.replace(/[\\/][^\\/]*$/,'');}
 function isVisible(item){return folderIndex().has(folderKey(item.folder||item.path));}
 function favoriteId(item){return item.kind+':'+folderKey(item.path);}
 const scopeIcons={
  star:'M5 0h2v2h1v2h4v2h-2v1H9v2h1v3H8v-1H7V9H5v2H4v1H2V9h1V7H2V6H0V4h4V2h1z',
  emptyStar:'M5 0h2v2h1v2h4v2h-2v1H9v2h1v3H8v-1H7V9H5v2H4v1H2V9h1V7H2V6H0V4h4V2h1z M5 3v2H2v1h2v1h1v2h2V7h1V6h2V5H7V3z',
  pin:'M2 0h8v1h1v6h-1v2H8v1H7v2H5v-2H4V9H2V7H1V1h1z M3 2v4h6V2z M5 3h2v2H5z',
  minus:'M2 5h8v2H2z',
  folder:'M1 2h4v2h6v7H0V3h1z M2 5v4h7V5z',
  pdf:'M2 1h5v1h1v1h1v1h1v7H2z M4 3v6h4V5H6V3z M5 6h2v1H5z',
  search:'M2 0h5v1h2v2h1v4H9v1h1v1h1v1h1v2h-2v-1H9v-1H8V9H2V8H1V7H0V2h1V1h1z M3 2v1H2v4h1v1h4V7h1V3H7V2z',
  chevron:'M3 2h2v1h1v1h1v1h1v2H7v1H6v1H5v1H3V8h1V7h1V5H4V4H3z',
  check:'M9 2h2v2H9v2H7v2H5v2H3V8H1V6h2v2h2V6h2V4h2z',
  cross:'M0 0h3v1h1v1h1v1h2V2h1V1h1V0h3v3h-1v1h-1v1H9v2h1v1h1v1h1v3H9v-1H8v-1H7V9H5v1H4v1H3v1H0V9h1V8h1V7h1V5H2V4H1V3H0z'
 };
 const classicStrawBroom=`
  <path fill="var(--broom-outline)" d="M9 0h2v1h-2zM8 1h1v1h-1zM10 1h1v1h-1zM7 2h1v1h-1zM10 2h1v1h-1zM6 3h1v1h-1zM9 3h1v1h-1zM5 4h1v1h-1zM8 4h1v1h-1zM4 5h1v1h-1zM8 5h1v1h-1zM3 6h1v1h-1zM8 6h1v1h-1zM2 7h1v1h-1zM9 7h1v1h-1zM1 8h1v1h-1zM9 8h1v1h-1zM0 9h1v1h-1zM8 9h1v1h-1zM0 10h2v1h-2zM3 10h1v1h-1zM5 10h1v1h-1zM7 10h2v1h-2zM2 11h1v1h-1zM4 11h1v1h-1zM6 11h1v1h-1z"/>
  <path fill="var(--broom-wood)" d="M9 1h1v1h-1zM8 2h1v1h-1zM7 3h1v1h-1zM6 4h1v1h-1z"/>
  <path fill="var(--broom-wood-highlight)" d="M9 2h1v1h-1zM8 3h1v1h-1zM7 4h1v1h-1z"/>
  <path fill="var(--broom-binding)" d="M5 5h3v1h-3zM4 6h1v1h-1zM7 6h1v1h-1zM8 7h1v1h-1z"/>
  <path fill="var(--broom-straw-highlight)" d="M5 6h1v1h-1zM3 7h1v1h-1zM5 7h1v1h-1zM2 8h1v1h-1zM4 8h1v1h-1zM7 8h1v1h-1zM1 9h1v1h-1zM4 9h1v1h-1zM6 9h1v1h-1z"/>
  <path fill="var(--broom-straw)" d="M6 6h1v1h-1zM4 7h1v1h-1zM6 7h2v1h-2zM3 8h1v1h-1zM5 8h2v1h-2zM8 8h1v1h-1zM2 9h2v1h-2zM5 9h1v1h-1zM7 9h1v1h-1zM2 10h1v1h-1zM4 10h1v1h-1zM6 10h1v1h-1z"/>`;
 function scopeIcon(name){
  const artwork=name==='broom'?classicStrawBroom:`<path fill="currentColor" fill-rule="evenodd" d="${scopeIcons[name]}"/>`;
  return `<svg viewBox="0 0 12 12" width="16" height="16" aria-hidden="true" shape-rendering="crispEdges">${artwork}</svg>`;
 }
 scopeWindow.innerHTML=`<div class="scope-window-title"><span class="scope-title-bookmarks">${scopeIcon('star')}Bookmarks</span><span class="scope-title-ignore">${scopeIcon('minus')}Ignore</span><small>Pixel Side</small></div>
  <label class="scope-find">${scopeIcon('search')}<input id="scope-find" type="search" aria-label="Find a PDF or folder" placeholder="Find a PDF or folder" autocomplete="off"></label>
  <div class="scope-window-tools"></div>
  <div class="scope-groups">${[['favorites','Bookmarks','star'],['include','Look in','folder'],['skip','Ignore','minus']].map(([id,name,icon])=>
   `<details id="scope-${id}"${id==='include'?' open':''}><summary><span class="scope-chevron">${scopeIcon('chevron')}</span><span class="scope-section-icon">${scopeIcon(icon)}</span><span>${name}</span><span class="scope-count"></span></summary><div class="scope-body"></div></details>`).join('')}</div>
  <div class="scope-window-footer"></div>`;
 const scopeFind=scopeWindow.querySelector('#scope-find');
 const scopeTools=scopeWindow.querySelector('.scope-window-tools');
 const scopeFooter=scopeWindow.querySelector('.scope-window-footer');
 const clearVisible=iconAction('broom','Clear visible selections');
 clearVisible.id='scope-clear-visible';
 const removeChecked=iconAction('cross','Remove all checked entries');
 removeChecked.id='scope-remove-checked';
 removeChecked.setAttribute('aria-haspopup','dialog');
 summary.querySelector('.scope-bulk-actions').append(clearVisible,removeChecked);
 function loadFavorites(){
  const user=document.querySelector('meta[name="refseek-username"]')?.content||'local';
  const key=state.libraryId?'refseek-map-favorites:'+JSON.stringify([user,state.libraryId]):null;
  if(key===favoriteKey)return;
  favoriteKey=key;
  favorites=new Map();
  if(!key)return;
  try{
   const items=JSON.parse(localStorage.getItem(key)||'[]');
   if(Array.isArray(items))for(const item of items){
    if(item&&['folder','pdf'].includes(item.kind)&&typeof item.path==='string'&&item.path&&
       (item.kind==='folder'||typeof item.folder==='string'&&!!item.folder))favorites.set(favoriteId(item),item);
   }
  }catch{}
 }
 function setFavorites(items,on){
  for(const {kind,path,folder} of items){
   const item={kind,path,folder},id=favoriteId(item);
   if(on)favorites.set(id,item);else favorites.delete(id);
  }
  try{if(favoriteKey)localStorage.setItem(favoriteKey,JSON.stringify([...favorites.values()]));}catch{}
 }
 function applyStar(button,item){
  const id=favoriteId(item),saved=favorites.has(id);
  button.dataset.bookmarkIdentity=id;
  const label=(saved?'Remove bookmark':'Bookmark')+': '+pdfName(item.path);
  button.setAttribute('aria-pressed',String(saved));button.setAttribute('aria-label','Bookmark: '+pdfName(item.path));button.title=label;
  if(saved)button.setAttribute('aria-haspopup','dialog');else button.removeAttribute('aria-haspopup');
  const star=button.querySelector('.map-star');if(star)star.innerHTML=scopeIcon(saved?'star':'emptyStar');
  const caption=button.querySelector('.map-star+span');if(caption)caption.textContent=saved?'Bookmarked':'Bookmark';
 }
 function favoriteButton(item){
  const button=document.createElement('button');button.type='button';button.className='ghost map-favorite';
  button.innerHTML='<span class="map-star" aria-hidden="true"></span>';
  applyStar(button,item);
  button.onclick=()=>toggleBookmark(item,button);
  return button;
 }
 function scopeAction(label,callback){
  const button=document.createElement('button');button.type='button';button.className='ghost';button.textContent=label;button.onclick=callback;
  return button;
 }
 function scopeSection(id){return summary.querySelector('#scope-'+id);}
 function scopeName(item){return item.kind==='pdf'?pdfChoiceName(item.path):pdfName(item.path);}
 function itemRule(item,excluded=false){return excluded?'skip-'+item.kind:item.only?'only-pdf':item.direct?'direct-folder':item.kind;}
 function itemChecked(item,excluded=false){return scopeRuleChecked(itemRule(item,excluded),item.path);}
 function setItemChecked(item,checked,excluded=false){checkScopeRule(itemRule(item,excluded),item.path,checked);}
 function isIgnored(item){return entry(item.kind==='pdf'?state.skipPdfs:state.skipFolders,item.path)!==undefined&&itemChecked(item,true);}
 function cancelBookmarkJump(){
  if(!bookmarkJump)return;
  clearTimeout(bookmarkJump.timer);bookmarkJump=null;
 }
 function openScope(id){
  summary.open=true;
  scopeSection(id).open=true;
  renderScope();
 }
 function revealLookIn(item){
  showTab('search');
  loadFavorites();
  const id=favorites.has(favoriteId(item))&&!bookmarkJump?.ids.has(favoriteId(item))?'favorites':'include';
  const section=scopeSection(id);
  const filter=scopeFind.value.trim().toLowerCase();
  if(filter&&!scopeName(item).toLowerCase().includes(filter))scopeFind.value='';
  for(let ancestor=section.parentElement.closest('details');ancestor;ancestor=ancestor.parentElement.closest('details'))ancestor.open=true;
  scopeSection('include').open=true;
  openScope(id);
  const row=scopeFocus(JSON.stringify([id,item.kind,folderKey(item.path),!!item.direct,'row']));
  const target=row||section.querySelector('summary');
  target.focus({preventScroll:true});
  target.scrollIntoView({block:'nearest',inline:'nearest'});
 }
 window.RefseekRevealLookIn=revealLookIn;
 function removeLookInRule(item){
  if(item.only&&state.onlyPdf&&samePath(state.onlyPdf,item.path))state.onlyPdf=null;
  if(item.direct&&state.onlyFolder&&samePath(state.onlyFolder,item.path))state.onlyFolder=null;
  if(!item.only&&!item.direct){
   const set=item.kind==='pdf'?state.includePdfs:state.rootsSel;
   const existing=entry(set,item.path);
   if(existing!==undefined)set.delete(existing);
  }
  setItemChecked(item,true);
 }
 function removeLinkedLookInRules(item){
  removeLookInRule({...item,direct:false,only:false});
  if(item.kind==='pdf'&&state.onlyPdf&&samePath(state.onlyPdf,item.path))removeLookInRule({...item,only:true});
  if(item.kind==='folder'&&state.onlyFolder&&samePath(state.onlyFolder,item.path))removeLookInRule({...item,direct:true});
 }
 function saveScopeBookmarks(items){
  loadFavorites();
  items=items.filter(item=>!favorites.has(favoriteId(item))&&!isIgnored(item));
  if(!items.length)return;
  setFavorites(items,true);
  refreshBookmarkWidgets(items);
  scopeStatus.textContent=items.length===1?'Bookmark saved.':`${items.length} bookmarks saved.`;
  const ids=new Set([...(bookmarkJump?.ids||[]),...items.map(favoriteId)]);
  cancelBookmarkJump();
  const started=performance.now();
  bookmarkJump={ids,started,timer:setTimeout(()=>{
   if(!bookmarkJump)return;
   const saved=[...bookmarkJump.ids].filter(id=>favorites.has(id)&&!isIgnored(favorites.get(id)));
   const moveFocus=!!document.activeElement?.closest('[data-flashing]');
   cancelBookmarkJump();
   if(!saved.length){renderScope();return;}
   scopeArrival.clear();
   for(const id of saved)scopeArrival.add(id);
   openScope('favorites');
   const target=scopeSection('favorites').querySelector('[data-just-saved] button.map-favorite');
   if(moveFocus){
    target?.focus({preventScroll:true});
    target?.scrollIntoView({block:'nearest'});
   }
  },1000)};
  renderScope();
 }
 function confirmRemoval(title,labels,cancel,trigger,apply){
  if(!labels.length||bookmarkDialog.open)return;
  bookmarkDialog.querySelector('h2').textContent=title;
  bookmarkDialog.querySelector('ul').replaceChildren(...labels.map(label=>{
   const line=document.createElement('li');line.textContent=label;return line;
  }));
  bookmarkDialog.querySelector('[value="keep"]').textContent=cancel;
  pendingRemoval={apply,trigger,key:trigger?.dataset.scopeAction};
  bookmarkDialog.returnValue='';
  bookmarkDialog.showModal();
 }
 function confirmBookmarkRemoval(item,trigger){
  confirmRemoval('Remove bookmark?',[scopeName(item)],'Keep bookmark',trigger,()=>{
   setFavorites([item],false);
   refreshBookmarkWidgets([item]);renderScope();
   scopeStatus.textContent='Bookmark removed.';
  });
 }
 function confirmCheckedRemoval(entries){
  const names={favorites:'Bookmarks',include:'Look in',skip:'Ignore'};
  const bookmarks=entries.filter(([id])=>id==='favorites').map(([,item])=>item);
  const labels=entries.map(([id,item])=>names[id]+' · '+scopeName(item)+
   (id==='favorites'?' (bookmark and search rule)':item.only?' (PDF only)':item.direct?' (direct files)':''));
  confirmRemoval(`Remove ${entries.length} selected ${entries.length===1?'entry':'entries'}?`,labels,'Cancel',removeChecked,()=>{
   for(const [id,item] of entries){
    if(id==='skip')deleteSkipRule(item.kind,item.path);
    else if(id==='favorites'||item.only)removeLinkedLookInRules(item);
    else removeLookInRule(item);
   }
   if(bookmarks.length){setFavorites(bookmarks,false);refreshBookmarkWidgets(bookmarks);}
   renderFolders();
   window.RefseekPreviewScope?.(lbRecord);
   scopeStatus.textContent=entries.length===1?'Selected entry removed.':`${entries.length} selected entries removed.`;
  });
 }
 bookmarkDialog.addEventListener('close',()=>{
  if(!pendingRemoval)return;
  const {apply,trigger,key}=pendingRemoval;
  pendingRemoval=null;
  if(bookmarkDialog.returnValue==='remove')apply();
  if(trigger?.isConnected&&!trigger.disabled)trigger.focus({preventScroll:true});
  else if(trigger===removeChecked)scopeFind.focus({preventScroll:true});
  else if(key)(scopeFocus(key)||scopeSection('favorites').querySelector('summary')).focus({preventScroll:true});
 });
 addEventListener('popstate',()=>{
  if(bookmarkDialog.open){pendingRemoval=null;bookmarkDialog.close('keep');}
 });
 function toggleBookmark(item,trigger){
  loadFavorites();
  if(favorites.has(favoriteId(item))){confirmBookmarkRemoval(item,trigger);return;}
  setFavorites([item],true);refreshBookmarkWidgets([item]);renderScope();
 }
 function refreshBookmarkWidgets(items){
  const changed=new Map(items.map(item=>[favoriteId(item),item]));
  for(const button of document.querySelectorAll('button[data-bookmark-identity]')){
   const item=changed.get(button.dataset.bookmarkIdentity);
   if(item)applyStar(button,item);
  }
 }
 function scopeFocus(id){return [...summary.querySelectorAll('[data-scope-action]')].find(element=>element.dataset.scopeAction===id);}
 function iconAction(name,label,callback){
  const button=scopeAction('',callback);
  button.innerHTML=scopeIcon(name);button.setAttribute('aria-label',label);button.title=label;
  return button;
 }
 for(const id of scopeSections)scopeSection(id).querySelector('summary').addEventListener('click',event=>{
  event.preventDefault();
  const section=scopeSection(id);
  section.open=!section.open;
  renderScope();
 });
 scopeFind.addEventListener('input',()=>{
  renderScope();
  const count=scopeWindow.querySelectorAll('.scope-list>li').length;
  scopeStatus.textContent=!scopeSections.some(id=>scopeSection(id).open)?'Open a section to see matching PDFs and folders.':
   count===0?'No matching PDFs or folders.':`${count} ${count===1?'match':'matches'} in open sections.`;
 });
 function renderScope(preserveFocus=true){
  loadFavorites();
  const current=document.activeElement;
  const focusedSection=current?.closest('.scope-groups>details');
  const focusKey=preserveFocus&&summary.contains(current)?current.dataset.scopeAction:null;
  const saved=[...favorites.values()].reverse().filter(item=>isVisible(item)&&!bookmarkJump?.ids.has(favoriteId(item)));
  const includes=[...state.rootsSel].map(path=>({kind:'folder',path}));
  if(state.onlyFolder)includes.push({kind:'folder',path:state.onlyFolder,direct:true});
  includes.push(...[...state.includePdfs].map(path=>({kind:'pdf',path,folder:parentOf(path)})));
  if(state.onlyPdf)includes.push({kind:'pdf',path:state.onlyPdf,folder:parentOf(state.onlyPdf),only:true});
  const lookIn=includes.filter(item=>(!favorites.has(favoriteId(item))||bookmarkJump?.ids.has(favoriteId(item)))&&
   (item.kind!=='pdf'||item.only||!state.onlyPdf||!samePath(state.onlyPdf,item.path)));
  const skips=[...state.skipFolders].map(path=>({kind:'folder',path}));
  skips.push(...[...state.skipPdfs].map(path=>({kind:'pdf',path,folder:parentOf(path)})));
  const filter=scopeFind.value.trim().toLowerCase();
  const matching=items=>items.filter(item=>!filter||scopeName(item).toLowerCase().includes(filter));
  const groups=[['favorites',saved,'Bookmark a folder or PDF from Look in, Map, or its preview.'],
   ['include',lookIn,includes.length?'Your saved items are in Bookmarks.':'All indexed locations. Choose in Map to narrow Search.'],
   ['skip',skips,'No folders or PDFs ignored.']];
  const matchingRules=item=>includes.filter(rule=>favoriteId(rule)===favoriteId(item));
  const checked=(group,item)=>group==='favorites'||item.only?matchingRules(item).some(rule=>itemChecked(rule)):itemChecked(item,group==='skip');
  function updateCheck(group,item,on){
   if(group!=='favorites'){
    setItemChecked(item,on,group==='skip');
    if(item.only&&!on)for(const linked of matchingRules(item))setItemChecked(linked,false);
    return;
   }
   const rules=matchingRules(item);
   if(on&&!rules.length){
    (item.kind==='pdf'?state.includePdfs:state.rootsSel).add(item.path);
    setItemChecked(item,true);
   }else for(const rule of rules)setItemChecked(rule,on);
  }
  const shown=groups.flatMap(([id,items])=>scopeSection(id).open?matching(items).map(item=>[id,item]):[]);
  const checkedShown=shown.filter(([id,item])=>checked(id,item));
  const allChecked=groups.flatMap(([id,items])=>items.filter(item=>checked(id,item)).map(item=>[id,item]));
  clearVisible.disabled=!checkedShown.length;
  clearVisible.onclick=()=>{
   const focused=document.activeElement===clearVisible;
   for(const [id,item] of checkedShown)updateCheck(id,item,false);
   syncFolderControls();
   if(focused&&clearVisible.disabled)scopeFind.focus({preventScroll:true});
   scopeStatus.textContent='Visible selections cleared.';
  };
  removeChecked.disabled=!allChecked.length;
  removeChecked.onclick=()=>confirmCheckedRemoval(allChecked);
  const editOpen=scopeSection('include').open||scopeSection('favorites').open;
  scopeWindow.dataset.group=!editOpen&&scopeSection('skip').open?'skip':'';
  scopeTools.replaceChildren();scopeFooter.replaceChildren();
  if(editOpen||scopeSection('skip').open){
   const selectAll=shown.length>0&&checkedShown.length===shown.length;
   const tools=document.createElement('div');tools.className='scope-actions scope-select-actions';
   const toggle=scopeAction(selectAll?'Deselect shown':'Select shown',()=>{
    for(const [id,item] of shown)updateCheck(id,item,!selectAll);
    syncFolderControls();
   });
   toggle.dataset.scopeAction='select-shown';toggle.disabled=!shown.length;
   const counts=document.createElement('span');counts.className='scope-selection-count';
   const picked=document.createElement('span');picked.textContent=checkedShown.length+' selected';
   const total=document.createElement('span');total.textContent=saved.length+' saved';
   counts.append(picked,total);tools.append(toggle,counts);scopeTools.append(tools);
  }
  if(editOpen){
   const selectedLookIn=checkedShown.filter(([id])=>id==='include').map(([,item])=>item);
   const save=scopeAction('Save selected',()=>saveScopeBookmarks(selectedLookIn));
   save.disabled=!selectedLookIn.some(item=>!favorites.has(favoriteId(item)));
   save.dataset.scopeAction='include-save-selected';
   scopeFooter.append(save);
  }
  pdfOnlyStatus.hidden=!activeOnlyPdf();
  pdfOnlyStatus.replaceChildren();
  if(activeOnlyPdf()){
   const title=document.createElement('span');title.textContent='PDF only · '+pdfName(state.onlyPdf);
   const end=scopeAction('End PDF-only search',()=>{state.onlyPdf=null;renderFolders();scopeSection('include').querySelector('summary').focus();});
   end.dataset.scopeAction='end-pdf-only';pdfOnlyStatus.append(title,end);
  }
  for(const [id,allItems,emptyLabel] of groups){
   const section=scopeSection(id),body=section.querySelector('.scope-body');
   section.querySelector('.scope-count').textContent=allItems.length;
   const oldScroll=body.querySelector('.scope-list')?.scrollTop||0;
   body.replaceChildren();
   if(!section.open)continue;
   const items=matching(allItems);
   if(!items.length){const hint=document.createElement('p');hint.className='hint';hint.textContent=filter?'No matches.':emptyLabel;body.append(hint);}
   const list=document.createElement('ul');list.className='scope-list';
   for(const item of items){
    const row=document.createElement('li');
    const itemId=favoriteId(item),enabled=checked(id,item);
    row.dataset.bookmarkRow=itemId;row.toggleAttribute('data-selected',enabled);
    row.toggleAttribute('data-just-saved',id==='favorites'&&scopeArrival.has(itemId));
    const label=document.createElement('div');label.className='scope-item-name';
    const type=document.createElement('small');type.textContent=item.only?'PDF only':item.direct?'Folder · direct files':item.kind==='pdf'?'PDF':'Folder';
    if(id==='favorites'&&includes.some(rule=>favoriteId(rule)===itemId))type.textContent+=' · Look in';
    const title=document.createElement('span');title.textContent=scopeName(item);
    title.title=guest?title.textContent:item.path;
    const glyph=document.createElement('span');glyph.className='scope-kind-icon';glyph.innerHTML=scopeIcon(item.kind);
    label.title=title.title+' — '+type.textContent;label.append(glyph,type,title);
    const scopeIdentity=[id,item.kind,folderKey(item.path),!!item.direct];
    row.tabIndex=-1;
    row.dataset.scopeAction=JSON.stringify([...scopeIdentity,'row']);
    const actions=document.createElement('div');actions.className='scope-row-actions';
    const check=document.createElement('input');check.type='checkbox';check.checked=enabled;
    check.dataset.scopeAction=JSON.stringify([...scopeIdentity,'select']);
    check.setAttribute('aria-label',(id==='skip'?'Exclude from next search: ':'Include in next search: ')+title.textContent);
    check.onchange=()=>{updateCheck(id,item,check.checked);syncFolderControls();};
    const checkmark=document.createElement('span');checkmark.className='scope-checkmark';checkmark.innerHTML=scopeIcon('check');
    const jump=iconAction('pin','Jump to Map: '+title.textContent,()=>{cancelBookmarkJump();void jumpToMap(item);});
    jump.dataset.scopeAction=JSON.stringify([...scopeIdentity,'jump']);
    if(id==='skip'){
     const restore=scopeAction('Restore',()=>{removeSkip(item.kind,item.path);scopeStatus.textContent=item.kind==='pdf'?'PDF restored.':'Folder restored.';});
     restore.setAttribute('aria-label','Restore '+title.textContent);
     restore.dataset.scopeAction=JSON.stringify([...scopeIdentity,'restore']);
     actions.append(restore,jump);row.append(check,checkmark,label,actions);list.append(row);continue;
    }
    const remove=iconAction('minus',(id==='include'?'Remove from Look in: ':'Remove bookmark: ')+title.textContent,()=>{
     if(id==='favorites'){confirmBookmarkRemoval(item,remove);return;}
     removeLookInRule(item);
     renderFolders();
     scopeStatus.textContent=item.kind==='pdf'?'PDF removed from Look in.':'Folder removed from Look in.';
    });
    remove.dataset.scopeAction=JSON.stringify([...scopeIdentity,'remove']);
    if(id==='favorites')remove.setAttribute('aria-haspopup','dialog');
    const star=favoriteButton(item);
    star.dataset.scopeAction=JSON.stringify([...scopeIdentity,'bookmark']);
    if(id==='include')star.onclick=()=>saveScopeBookmarks([item]);
    if(isIgnored(item))star.disabled=true;
    if(id==='include'&&bookmarkJump?.ids.has(itemId)){
     star.dataset.flashing='';star.style.animationDelay=`-${performance.now()-bookmarkJump.started}ms`;
     star.setAttribute('aria-disabled','true');
    }
    actions.append(remove,star,jump);
    row.append(check,checkmark,label,actions);list.append(row);
   }
   if(items.length){body.append(list);list.scrollTop=oldScroll;}
   const actions=document.createElement('div');actions.className='scope-actions';
   if(id==='skip'&&allItems.length){
    actions.append(scopeAction('Clear ignored',()=>{state.skipFolders.clear();state.skipPdfs.clear();window.RefseekClearPreviewSkips();renderFolders();section.querySelector('summary').focus();}));
    if(previewSkips.length)actions.append(scopeAction('Undo last ignore',()=>{const choice=previewSkips.at(-1);removeSkip(choice.kind,choice.path);section.querySelector('summary').focus();}));
   }
   if(actions.childElementCount)body.append(actions);
  }
  if(focusKey){const replacement=scopeFocus(focusKey);if(replacement&&!replacement.disabled)replacement.focus({preventScroll:true});
   else if(!current.isConnected)(focusedSection?.querySelector('summary')||scopeFind).focus({preventScroll:true});}
 }
 function forgetPreviewSkip(kind,path){
  const index=previewSkips.findIndex(item=>item.kind===kind&&samePath(item.path,path));
  if(index!==-1)previewSkips.splice(index,1);
  if(revealSkip?.kind===kind&&samePath(revealSkip.path,path))revealSkip=null;
 }
 window.RefseekClearPreviewSkips=()=>{previewSkips.length=0;revealSkip=null;};
 function deleteSkipRule(kind,path){
  checkScopeRule('skip-'+kind,path,true);
  const set=kind==='pdf'?state.skipPdfs:state.skipFolders;
  const existing=entry(set,path);
  if(existing!==undefined)set.delete(existing);
  forgetPreviewSkip(kind,path);
 }
 function removeSkip(kind,path){
  deleteSkipRule(kind,path);
  renderFolders();
  window.RefseekPreviewScope?.(lbRecord);
 }
 function setPdfRule(path,label,selected){
  const include=label==='Include';
  checkScopeRule(include?'pdf':'skip-pdf',path,true);
  if(include&&state.onlyPdf&&(selected||samePath(state.onlyPdf,path))){
   const closesOnly=!selected;
   state.onlyPdf=null;
   if(closesOnly)return;
  }
  const set=include?state.includePdfs:state.skipPdfs;
  const existing=entry(set,path);
  if(selected){
   if(existing===undefined)set.add(path);
  }else if(existing!==undefined)set.delete(existing);
  forgetPreviewSkip('pdf',path);
 }
 function togglePdf(path,selected){
  if(selected)setPdfRule(path,'Include',true);
  else checkScopeRule(state.onlyPdf&&samePath(state.onlyPdf,path)?'only-pdf':'pdf',path,false);
  syncFolderControls();
  if(selected)revealLookIn({kind:'pdf',path});
 }
 function pdfChoice(path,label,checked,onChange){
  const row=document.createElement('label');row.className='pdf-scope-choice';
  const input=document.createElement('input');input.type='checkbox';input.checked=checked;
  input.onchange=()=>onChange(input.checked);
  const text=document.createElement('span');text.className='pdf-scope-text';text.textContent=label;
  row.append(input,text);
  row.title=guest?label:path;
  return row;
 }
 function renderPdfChoices(){
  const included=includedPdfPaths();
  {
   const box=$('map-pdf-choices');
   box.replaceChildren();
   for(const path of included){
   box.append(pdfChoice(path,pdfChoiceName(path),scopeRuleChecked(state.onlyPdf&&samePath(path,state.onlyPdf)?'only-pdf':'pdf',path),checked=>togglePdf(path,checked)));
   }
   for(const path of state.skipPdfs){
   const row=pdfChoice(path,'Skip '+pdfChoiceName(path),scopeRuleChecked('skip-pdf',path),checked=>{checkScopeRule('skip-pdf',path,checked);syncFolderControls();});
    row.dataset.pdfSkip=folderKey(path);
    row.classList.toggle('preview-skip-highlight',previewSkips.some(item=>item.kind==='pdf'&&samePath(item.path,path)));
    box.append(row);
   }
   if(included.length){
    const clear=document.createElement('button');clear.type='button';clear.textContent=state.onlyPdf?'End PDF-only search':'Clear PDF selection';
    clear.onclick=()=>{if(state.onlyPdf)state.onlyPdf=null;else state.includePdfs.clear();syncFolderControls();};box.append(clear);
   }
   box.hidden=!box.children.length;
  }
  const choices=$('map-pdf-results');
  choices.replaceChildren();
  for(const row of pdfPicker.rows){
   const folder=row.folder&&pdfName(row.folder);
   const name=(row.rel||pdfName(row.path))+(folder?' · '+folder:'');
   choices.append(pdfChoice(row.path,name,entry(included,row.path)!==undefined&&scopeRuleChecked('pdf',row.path),checked=>{
    togglePdf(row.path,checked);
    if(!checked)[...choices.querySelectorAll('input')][pdfPicker.rows.indexOf(row)]?.focus();
   }));
  }
  $('map-pdf-more').hidden=!pdfPicker.more;
  pdfPanel.firstElementChild.textContent=folderFiltered()&&(included.length||state.skipPdfs.size)
   ? `PDFs (${included.length} selected, ${state.skipPdfs.size} skipped)` : 'PDFs';
 }
 async function findPdfs(append=false){
  pdfPicker.controller?.abort();
  if(!append)pdfPicker={query:$('map-pdf-query').value.trim(),offset:0,rows:[],more:false,controller:null};
  const picker=pdfPicker,controller=new AbortController();
  picker.controller=controller;
  $('map-pdf-more').disabled=true;
  $('map-pdf-status').textContent='Finding indexed PDFs…';
  const deadline=setTimeout(()=>controller.abort(),130000);
  try{
   const response=await fetch('/api/search_image',{method:'POST',headers:{'Content-Type':'application/json'},
    signal:controller.signal,body:JSON.stringify({mode:'pdfs',name_query:picker.query,kind:['document'],k:24,offset:picker.offset})});
   const result=await response.json();
   if(picker!==pdfPicker||picker.controller!==controller)return;
   if(!response.ok||result.error)throw Error(result.error||'PDF lookup failed.');
   const rows=(result.results||[]).filter(row=>row.pdf);
   picker.rows.push(...rows);picker.offset+=rows.length;picker.more=!!result.more&&rows.length>0;
   $('map-pdf-status').textContent=result.count?`${result.count} indexed PDFs`:'No indexed PDFs found.';
   renderPdfChoices();
  }catch(error){
   if(picker===pdfPicker&&picker.controller===controller)$('map-pdf-status').textContent=error.name==='AbortError'?'PDF lookup cancelled.':error.message;
  }finally{
   clearTimeout(deadline);
   if(picker===pdfPicker&&picker.controller===controller){picker.controller=null;$('map-pdf-more').disabled=false;}
  }
 }
 $('map-pdf-form').onsubmit=event=>{event.preventDefault();findPdfs();};
 $('map-pdf-more').onclick=()=>findPdfs(true);

 async function loadFolderPdfs(path,trigger){
  let book=folderPdfs.get(path);
  if(!book){book={rows:[],more:true};folderPdfs.set(path,book);}
  if(book.controller||!book.more)return;
  const controller=new AbortController();
  const offset=book.rows.length;
  book.controller=controller;book.error=false;
  if(trigger){trigger.textContent='Loading PDFs…';trigger.setAttribute('aria-disabled','true');}
  const deadline=setTimeout(()=>controller.abort(),30000);
  try{
   const response=await fetch('/api/search_image',{method:'POST',headers:{'Content-Type':'application/json'},
    signal:controller.signal,body:JSON.stringify({mode:'pdfs',name_query:'',only_folder:path,kind:['document'],k:24,offset:book.rows.length})});
   const result=await response.json();
   if(!response.ok||result.error)throw Error('Could not load PDFs');
   const rows=(result.results||[]).filter(row=>row.pdf);
   book.rows.push(...rows);book.more=!!result.more&&rows.length>0;
  }catch{book.error=true;}
  finally{
   clearTimeout(deadline);book.controller=null;
   if(folderPdfs.get(path)===book&&openFolders.has(path)&&selectedTab==='map'){
    const restoreFocus=trigger&&document.activeElement===trigger;
    renderFolders();
    if(restoreFocus){
     const tree=$('foldertree'),newPath=book.rows[offset]?.path;
     const newRow=newPath&&[...tree.querySelectorAll('[data-map-pdf]')].find(row=>samePath(row.dataset.mapPdf,newPath));
     const retry=[...tree.querySelectorAll('[data-folder-pdf-more]')].find(button=>samePath(button.dataset.folderPdfMore,path));
     (newRow?.querySelector('.folder-name')||retry)?.focus();
    }
   }
  }
 }

 function previewOptions(expanded){
  $('lb-skip').setAttribute('aria-expanded',String(expanded));
  $('lb-skip-options').hidden=!expanded;
 }
 window.RefseekPreviewScope=record=>{
  previewOptions(false);
  $('lb-skip').hidden=!record?.folder||(!record.pdf&&!['image','video','audio','text','document'].includes(record.kind));
  $('lb-skip-folder').disabled=!record?.folder||entry(state.skipFolders,record.folder)!==undefined&&scopeRuleChecked('skip-folder',record.folder);
  $('lb-skip-pdf').hidden=!record?.pdf;
  $('lb-skip-pdf').disabled=!record?.pdf||entry(state.skipPdfs,record.path)!==undefined&&scopeRuleChecked('skip-pdf',record.path);
  const star=$('lb-favorite');star.hidden=!record?.pdf||!record.folder;
  if(!star.hidden)applyStar(star,{kind:'pdf',path:record.path,folder:record.folder});
 };
 $('lb-skip').onclick=()=>previewOptions($('lb-skip-options').hidden);
 $('lb-favorite').onclick=()=>{
  if(!lbRecord?.pdf||!lbRecord.folder)return;
  const item={kind:'pdf',path:lbRecord.path,folder:lbRecord.folder};
  toggleBookmark(item,$('lb-favorite'));
 };
 const mapItem=record=>record.pdf?{kind:'pdf',path:record.path,folder:record.folder}:{kind:'folder',path:record.folder};
 $('lb-jump-map').onclick=()=>{if(lbRecord?.folder)void jumpToMap(mapItem(lbRecord),lbRecord.pdf?lbRecord:null);};
 $('lb-pdf-only').onclick=()=>{
  const book=lbRecord;
  if(!book?.pdf)return;
  const select=()=>{
   showTab('search');
   closeLightbox();
   state.onlyPdf=book.path;
   checkScopeRule('only-pdf',book.path,true);
   renderFolders();
   syncFocus();
   revealLookIn({kind:'pdf',path:book.path});
  };
  if(window.RefseekNavigation)window.RefseekNavigation.visit(select);
  else select();
 };
 function addPreviewSkip(record,kind){
  if(!record)return;
  let path=kind==='pdf'?record.path:record.folder;
  if(!path)return;
  const set=kind==='pdf'?state.skipPdfs:state.skipFolders;
  const exists=entry(set,path);
  if(exists!==undefined){
   checkScopeRule('skip-'+kind,exists,true);
   if(selectedTab==='search')openScope('skip');
   renderFolders();return;
  }
  checkScopeRule('skip-'+kind,path,true);
  if(kind==='folder'){
   const rows=[...folderChildren.values()].flat();
   const found=rows.find(row=>samePath(row.path,path));
   if(found)path=found.path;
   const byPath=new Map(rows.map(row=>[row.path,row]));
   let parent=found?.parent;
   while(parent){openFolders.add(parent);names.collapsed.delete(folderKey(parent));parent=byPath.get(parent)?.parent;}
  }
  if(kind==='pdf')setPdfRule(path,'Skip',true);
  else{
   set.add(path);
  }
  revealSkip={kind,path};
  previewSkips.push(revealSkip);
  if(selectedTab==='search')openScope('skip');
  renderFolders();
  window.RefseekRevealScope();
 }
 for(const kind of ['folder','pdf']){
  $('lb-skip-'+kind).onclick=()=>{
   addPreviewSkip(lbRecord,kind);
   window.RefseekNavigation?.keepScopeOnPreviewBack();
   window.RefseekPreviewScope(lbRecord);
   $('lb-skip').focus();
  };
 }

 const cardMenu=document.createElement('div');
 cardMenu.id='card-skip-options';
 cardMenu.setAttribute('popover','auto');
 cardMenu.setAttribute('role','group');
 cardMenu.setAttribute('aria-label','Skip search scope');
 document.body.append(cardMenu);
 let cardTrigger=null;
 cardMenu.addEventListener('toggle',event=>{
  if(event.newState==='closed'){
   cardTrigger?.setAttribute('aria-expanded','false');
   cardTrigger=null;
  }
 });
 function showCardSkip(trigger,record){
  if(cardMenu.matches(':popover-open') && cardTrigger===trigger){
   cardMenu.hidePopover();
   return;
  }
  cardTrigger?.setAttribute('aria-expanded','false');
  cardTrigger=trigger;
  cardMenu.replaceChildren();
  for(const [kind,label,path,choices] of [
   ['pdf','Skip this PDF',record.pdf&&record.path,state.skipPdfs],
   ['folder','Skip this folder',record.folder,state.skipFolders]
  ]){
   if(!path)continue;
   const choice=document.createElement('button');
   choice.type='button';
   choice.textContent=label;
   choice.disabled=entry(choices,path)!==undefined&&scopeRuleChecked('skip-'+kind,path);
   choice.onclick=()=>{
    addPreviewSkip(record,kind);
    cardMenu.hidePopover();
    trigger.focus();
   };
   cardMenu.append(choice);
  }
  cardMenu.append(scopeAction('Jump to Map',()=>{cardMenu.hidePopover();void jumpToMap(mapItem(record),record.pdf?record:null);}));
  trigger.setAttribute('aria-expanded','true');
  if(!cardMenu.matches(':popover-open'))cardMenu.showPopover();
  const anchor=trigger.getBoundingClientRect();
  const bounds=cardMenu.getBoundingClientRect();
  const left=Math.max(8,Math.min(anchor.right-bounds.width,document.documentElement.clientWidth-bounds.width-8));
  const top=anchor.bottom+bounds.height+12<=window.innerHeight
   ? anchor.bottom+4 : Math.max(8,anchor.top-bounds.height-4);
  cardMenu.style.left=left+'px';
  cardMenu.style.top=top+'px';
  (cardMenu.querySelector('button:not(:disabled)')||cardMenu).focus();
 }
 cardMenu.tabIndex=-1;
 cardMenu.addEventListener('keydown',event=>{
  if(event.key==='Escape'){
   event.preventDefault();
   const trigger=cardTrigger;
   cardMenu.hidePopover();
   trigger?.focus();
  }
 });
 window.RefseekResultSkip=record=>{
  if(!record.folder || (!record.pdf&&!['image','video','audio','text','document'].includes(record.kind)))return null;
  const trigger=document.createElement('button');
  trigger.type='button';
  trigger.className='card-skip ghost';
  trigger.textContent='Skip';
  trigger.setAttribute('aria-label','Skip result source');
  trigger.setAttribute('aria-expanded','false');
  trigger.setAttribute('aria-controls',cardMenu.id);
  trigger.onclick=()=>showCardSkip(trigger,record);
  return trigger;
 };
 window.RefseekRevealScope=()=>{
  if(!revealSkip||selectedTab!=='map'||!$('lightbox').hidden)return;
  const target=revealSkip;
  if(target.kind==='pdf')pdfPanel.open=true;
  const rows=target.kind==='pdf' ? pdfPanel.querySelectorAll('[data-pdf-skip]') : $('foldertree').querySelectorAll('[data-folder]');
  const row=[...rows].find(item=>samePath(item.dataset.pdfSkip||item.dataset.folder,target.path));
  if(row){revealSkip=null;requestAnimationFrame(()=>row.scrollIntoView({block:'nearest',inline:'nearest'}));}
 };
 function mapMatches(folder){
  return !mapKinds.size||[...mapKinds].some(kind=>Number(folder.file_types?.[kind])>0);
 }
 function mapCount(folder){
  if(!folder)return 0;
  return mapKinds.size?[...mapKinds].reduce((sum,kind)=>sum+(Number(folder.file_types?.[kind])||0),0):Number(folder.files)||0;
 }
 function focusMapJump(){
  const jump=mapJump;
  if(!jump||selectedTab!=='map')return;
  const row=$('foldertree').querySelector('.map-jump-target');
  if(!row)return;
  requestAnimationFrame(()=>{
   if(mapJump!==jump||!row.isConnected)return;
   row.scrollIntoView({block:'center',inline:'nearest'});
   row.querySelector('.folder-name')?.focus({preventScroll:true});
  });
 }
 async function jumpToMap(item,book=null){
  const index=folderIndex(),folder=index.get(folderKey(item.folder||item.path));
  if(!folder)return;
  if(item.kind==='pdf'&&!book)book=folderPdfs.get(folder.path)?.rows.find(row=>samePath(row.path,item.path))||null;
  const jump={...item,folder:folder.path,book};
  const open=()=>{
   if(lbRecord)closeLightbox();
   window.RefseekMedia?.closeBrowser();
   showNames(false);names.active=false;++names.ticket;names.controller?.abort();$('map-name-cancel').hidden=true;
   $('map-name-status').textContent='';
   if(!mapMatches(folder)||(item.kind==='pdf'&&mapKinds.size&&!mapKinds.has('document')))mapKinds.clear();
   mapJump=jump;selectedFolder=null;
   for(let parent=folder;parent;parent=parent.parent==null?null:index.get(folderKey(parent.parent)))openFolders.add(parent.path);
   showTab('map');renderFolders();focusMapJump();
  };
  if(window.RefseekNavigation)window.RefseekNavigation.visit(open);else open();
  if(item.kind!=='pdf'||book)return;
  try{
   const response=await fetch('/api/search_image',{method:'POST',headers:{'Content-Type':'application/json'},signal:AbortSignal.timeout(20000),body:JSON.stringify({mode:'pdfs',name_query:pdfName(item.path),only_folder:folder.path,kind:['document'],ignore_useless_pages:false,k:30})});
   if(!response.ok)return;
   const found=(await response.json()).results?.find(row=>row.pdf&&samePath(row.path,item.path));
   if(found&&mapJump===jump&&selectedTab==='map'){jump.book=found;renderFolders();focusMapJump();}
  }catch{}
 }
 for(const [kind,label] of fileTypes){
  const button=scopeAction(label,()=>{
   if(!kind)mapKinds.clear();else if(mapKinds.has(kind))mapKinds.delete(kind);else mapKinds.add(kind);
   showNames(false);names.active=false;++names.ticket;names.controller?.abort();$('map-name-cancel').hidden=true;
   $('map-name-status').textContent='';mapJump=null;renderFolders();
  });
  button.classList.add('chip');mapTypeButtons.set(kind,button);mapTypes.querySelector('.map-type-buttons').append(button);
 }
 const shared=document.createElement('div');shared.id='shared-search-results';
 const home=document.createElement('div');home.id='search-results-home';document.querySelector('.cobalt-composer').after(summary,home);home.append(shared);
 for(const el of [document.querySelector('.cobalt-actions'),$('status'),$('results'),$('pager')])shared.append(el);
 const galleryTitle=document.createElement('h3');galleryTitle.className='gallery-results-title';galleryTitle.textContent='Results';
 const arrangement=shared.querySelector('.cobalt-arrangement');
 arrangement.before(galleryTitle);
 const galleryEmpty=document.createElement('p');galleryEmpty.className='gallery-empty';
 galleryEmpty.textContent='Enter a description or add a reference image to search your library.';
 $('results').after(galleryEmpty);
 const stale=document.createElement('p');stale.id='map-stale-results';stale.className='hint';stale.setAttribute('role','status');stale.hidden=true;stale.textContent='Scope changed. Press Search to refresh these results.';shared.prepend(stale);
 const cancel=document.createElement('button');cancel.type='button';cancel.id='map-cancel';cancel.textContent='Cancel';cancel.hidden=true;$('go').after(cancel);
 let resultScope=null,request=0;
 const names={active:false,showing:false,query:'',page:0,more:false,count:0,folders:new Set(),controller:null,ticket:0,saved:null,cache:null,scope:null,collapsed:new Set()};
 const folderKey=path=>{let value=String(path).replaceAll('\\','/');if(value.toLowerCase().startsWith('//?/unc/'))value='//'+value.slice(8);else if(value.startsWith('//?/'))value=value.slice(4);return value.replace(/\/+$/,'').toLowerCase();};
 const finder=document.createElement('section');finder.className='map-name-search';finder.innerHTML='<label for="map-name-query">Find files and folders</label><input id="map-name-query" type="search" placeholder="Search indexed names and extensions"><div class="bar"><button type="button" id="map-name-find">Find names</button><button type="button" id="map-name-clear">Clear names</button><button type="button" id="map-name-cancel" hidden>Cancel names</button></div><p id="map-name-status" class="hint" role="status"></p>';
 panel.querySelector('.map-heading').after(finder);
 function capture(){return{nodes:[...$('results').childNodes],items:visibleResults,page:state.page,more:currentPageHasMore,status:$('status').textContent,discoveryScope:structuredClone(window.RefseekResultScope||scopePayload()),resultRequest};}
 function restore(value){window.RefseekResultScope=value.discoveryScope;resultRequest=value.resultRequest;if(value.nodes){$('results').replaceChildren(...value.nodes);for(const img of $('results').querySelectorAll('img[data-preview-src]'))window.RefseekPreviews?.observe(img);visibleResults=value.items;}else render(value.items);state.page=value.page;currentPageHasMore=value.more;$('status').textContent=value.status;renderPager(value.more);CobaltSearch.refreshLayout();}
 function showNames(on){
  if(on===names.showing)return;
  if(on){names.saved=capture();if(names.cache)restore(names.cache);}else{names.cache=capture();if(names.saved)restore(names.saved);}
  names.showing=on;$('results').classList.toggle('name-lookup-results',on);
 }
 async function findNames(page=0,explicit=false){
  const text=explicit?$('map-name-query').value.trim():names.query;if(!text){clearNames();return;}
  names.controller?.abort();const ticket=++names.ticket;names.controller=new AbortController();$('map-name-cancel').hidden=false;
  const types=mapKinds.size?[...mapKinds]:fileTypes.slice(1).map(([kind])=>kind);
  const selection=explicit?{kind:types.map(kind=>kind==='other'?'attachment':kind),...scopePayload()}:names.selection;
  const controller=names.controller;let timedOut=false;const queued=!explicit&&state.queuedPages;const deadline=queued?null:setTimeout(()=>{timedOut=true;controller.abort();},130000);
  const submitted=explicit?scope():names.scope;$('map-name-status').textContent='Finding indexed files and folders…';
  try{
   const k=window.resultPageSize();
   if(!explicit&&names.pageSize!==k)page=0;
   const payload={mode:'names',name_query:text,...selection,ignore_useless_pages:ignoreUselessPages.checked,k,offset:page*k};
   const {response,data}=await window.readResultPage('names',selection,payload,queued,controller.signal,message=>{$('map-name-status').textContent=message;});
   if(ticket!==names.ticket)return;if(!response.ok||data.error)throw Error(data.error||'Name lookup failed.');
   if(explicit)names.collapsed.clear();names.active=true;names.query=text;names.page=page;names.pageSize=k;names.more=!!data.more;names.count=data.count||0;names.scope=submitted;names.selection=selection;names.folders=new Set((data.name_folders||[]).map(folderKey));
   // Older standalone fixtures can omit ancestors; infer them from returned permitted paths.
   if(!data.name_folders)for(const row of data.results||[])for(const rows of folderChildren.values())for(const folder of rows)if(folderKey(row.path).startsWith(folderKey(folder.path)+'/'))names.folders.add(folderKey(folder.path));
   showNames(true);const {kind,...scope}=selection;window.RefseekResultScope=scope;resultRequest=null;state.page=page;render(data.results||[]);currentPageHasMore=names.more;renderPager(names.more);$('status').textContent=`${names.count} indexed files · name lookup`;
   $('map-name-status').textContent=names.count?`${names.count} indexed files · ${text}`:'No indexed files or folders match these names.';
   if(selectedTab!=='map')showNames(false);renderFolders();CobaltSearch.refreshLayout();return data;
  }catch(error){if(timedOut&&ticket===names.ticket)$('map-name-status').textContent='Name lookup timed out. Previous results retained.';if(ticket===names.ticket&&error.name!=='AbortError')$('map-name-status').textContent=error.message;}
  finally{clearTimeout(deadline);if(ticket===names.ticket)$('map-name-cancel').hidden=true;}
 }
 window.RefseekVisibilityChanged=()=>{
  window.clearResultBatches?.();
  for(const group of folderPdfs.values())group.controller?.abort();
  folderPdfs.clear();
  mapJump=null;
  pdfPicker.controller?.abort();pdfPicker={query:'',offset:0,rows:[],more:false,controller:null};
  $('map-pdf-status').textContent='';$('map-pdf-more').disabled=false;
  window.RefseekResultScope=null;
  const hadNames=names.active||!!names.query;
  ++names.ticket;names.controller?.abort();names.active=false;names.showing=false;names.saved=null;names.cache=null;names.folders.clear();names.collapsed.clear();resultScope=null;$('map-name-cancel').hidden=true;$('map-name-status').textContent=hadNames?'Folder visibility changed. Find names again.':'';$('results').classList.remove('name-lookup-results');};
 window.RefseekMapUselessChanged=keep=>{
  ++names.ticket;names.controller?.abort();$('map-name-cancel').hidden=true;
  if(!keep){
   showNames(false);names.active=false;names.saved=null;names.cache=null;names.folders.clear();names.collapsed.clear();resultScope=null;
   $('map-name-status').textContent=names.query?'Find names again to apply this setting.':'';
   renderFolders();return;
  }
  for(const [lookup,snapshot] of [[false,names.saved],[true,names.cache]]){
   if(!snapshot)continue;
   const items=snapshot.items.filter(item=>lookup&&item.pdf||keep(item));
   if(items.length!==snapshot.items.length){snapshot.items=items;snapshot.nodes=null;}
   if(snapshot.status&&!lookup)snapshot.status='Marked item hidden from search.';
  }
 };
 function clearNames(){++names.ticket;names.controller?.abort();$('map-name-cancel').hidden=true;showNames(false);names.active=false;names.cache=null;names.folders.clear();$('map-name-query').value='';$('map-name-status').textContent='';renderFolders();}
 $('map-name-find').onclick=()=>findNames(0,true);$('map-name-query').onkeydown=e=>{if(e.key==='Enter'){e.preventDefault();findNames(0,true);}};
 $('map-name-clear').onclick=clearNames;$('map-name-cancel').onclick=()=>{++names.ticket;names.controller?.abort();$('map-name-cancel').hidden=true;$('map-name-status').textContent='Name lookup cancelled. Previous results retained.';};
 function sync(){
  folders.hidden=false;empty.hidden=!!$('foldertree').querySelector('[data-folder]');
  empty.textContent=mapKinds.size?'No folders contain the selected file types.':'No indexed folders to display.';
  for(const [kind,button] of mapTypeButtons){
   const selected=kind?mapKinds.has(kind):!mapKinds.size;
   button.classList.toggle('on',selected);button.setAttribute('aria-pressed',String(selected));
  }
  const included=includedPdfPaths();
  for(const row of $('foldertree').querySelectorAll('[data-map-pdf]')){
   const path=row.dataset.mapPdf;
   row.querySelector('[data-rule="Include"]').checked=entry(included,path)!==undefined&&scopeRuleChecked(state.onlyPdf&&samePath(path,state.onlyPdf)?'only-pdf':'pdf',path);
   row.querySelector('[data-rule="Skip"]').checked=entry(state.skipPdfs,path)!==undefined&&scopeRuleChecked('skip-pdf',path);
  }
  for(const row of $('foldertree').querySelectorAll('[data-folder]')){
   const path=row.dataset.folder;
   row.querySelector('[data-rule="Include"]').checked=entry(state.rootsSel,path)!==undefined&&scopeRuleChecked('folder',path);
   row.querySelector('[data-rule="Skip"]').checked=entry(state.skipFolders,path)!==undefined&&scopeRuleChecked('skip-folder',path);
  }
  renderPdfChoices();
  renderScope();
  stale.hidden=resultScope===null||resultScope===scope();
  const q=$('q').value.trim();$('map-query').textContent=q?`Search: ${q}`:'Uses the query and references from Search';
  if(names.active&&names.scope!==scope())$('map-name-status').textContent='Scope changed. Find names again to refresh.';
 }
 const originalSync=syncFolderControls;syncFolderControls=()=>{originalSync();sync();};
 let sortColumn='files',sortDescending=true,selectedFolder=null;
 const hint=folders.querySelector('p.hint');
 renderFolders=focusPath=>{
  loadFavorites();
  if(hint)hint.textContent=mapKinds.size?"Share is the percentage of the parent's matching files. Include and Skip apply to descendants.":"Share is the percentage of the parent's indexed files. Include and Skip apply to descendants.";
  const box=$('foldertree');box.replaceChildren();
  const byPath=new Map();for(const rows of folderChildren.values())for(const folder of rows)byPath.set(folder.path,folder);
  const table=document.createElement('table');table.className='map-folder-table';table.setAttribute('role','treegrid');table.setAttribute('aria-label','Indexed folders');
  const head=table.createTHead(),header=head.insertRow();
  for(const [key,label]of [['folder','Folder'],['share','Share'],['files','Files'],['include','Include'],['skip','Skip']]){
   const th=document.createElement('th');th.scope='col';th.className='folder-column-'+key;
   if(['folder','share','files'].includes(key)){
    th.setAttribute('aria-sort',sortColumn===key?(sortDescending?'descending':'ascending'):'none');
    const button=document.createElement('button');button.type='button';button.textContent=label;button.dataset.folderSort=key;button.title=key==='share'?"Share of parent's displayed file count. Click to sort siblings.":'Sort sibling folders; click again to reverse';
    if(key==='files'&&mapKinds.size)button.setAttribute('aria-label','Sort by matching files');
    button.onclick=()=>{if(sortColumn===key)sortDescending=!sortDescending;else{sortColumn=key;sortDescending=key!=='folder';}renderFolders();box.querySelector('[data-folder-sort="'+key+'"]').focus();};th.append(button);
   }else th.textContent=label;header.append(th);
  }
  const body=table.createTBody();
  const foundPdfs=new Map();
  if(names.active&&names.showing)for(const book of visibleResults)if(book.pdf){
   const key=folderKey(book.folder||parentOf(book.path));
   if(!foundPdfs.has(key))foundPdfs.set(key,[]);
   foundPdfs.get(key).push(book);
  }
  function appendPdfs(folder,depth){
   const path=folder.path,group=folderPdfs.get(path);
   if(!names.active&&!group)void loadFolderPdfs(path);
   const books=names.active?(foundPdfs.get(folderKey(path))||[]):(group?.rows?.slice()||[]);
   if(mapJump?.book&&samePath(mapJump.folder,path)&&!books.some(book=>samePath(book.path,mapJump.path)))books.unshift(mapJump.book);
   for(const book of books){
    const row=body.insertRow();row.className='folder-filter-row map-pdf-row';row.dataset.mapPdf=book.path;
    row.classList.toggle('map-jump-target',mapJump?.kind==='pdf'&&samePath(book.path,mapJump.path));
    row.setAttribute('aria-level',String(depth+1));
    const cell=row.insertCell();cell.className='folder-name-cell';
    const box=document.createElement('div');box.className='folder-name-box';
    box.style.setProperty('--folder-indent',Math.min(depth*14+18,180)+'px');box.style.paddingInlineStart='var(--folder-indent)';
    const icon=document.createElement('img');icon.className='map-pdf-icon';icon.src='/ui-assets/pdf-book.svg';icon.alt='';
    const name=document.createElement('button');name.type='button';name.className='folder-name';name.textContent=pdfName(book.path);
    name.title=name.textContent;name.setAttribute('aria-label','Preview '+name.textContent);name.onclick=()=>openLightbox(book,name);
    box.append(icon,name,favoriteButton({kind:'pdf',path:book.path,folder:path}));cell.append(box);
    const share=row.insertCell();share.className='folder-share';share.textContent='—';
    const pages=row.insertCell();pages.className='folder-file-count';pages.textContent=Number(book.pdf.pages).toLocaleString();pages.dataset.unit=Number(book.pdf.pages)===1?'page':'pages';pages.title=pages.textContent+' '+pages.dataset.unit;
   for(const label of ['Include','Skip']){
     const cell=row.insertCell();cell.className='folder-rule-cell';const tag=document.createElement('label');tag.className='check';tag.dataset.phoneLabel=label;
     const input=document.createElement('input');input.type='checkbox';
     input.dataset.rule=label;input.setAttribute('aria-label',label+' '+name.textContent);
     input.onchange=()=>{
      if(input.checked)setPdfRule(book.path,label,true);
      else checkScopeRule(label==='Skip'?'skip-pdf':state.onlyPdf&&samePath(book.path,state.onlyPdf)?'only-pdf':'pdf',book.path,false);
      syncFolderControls();
      if(label==='Include'&&input.checked)revealLookIn({kind:'pdf',path:book.path});
     };
     tag.append(input);cell.append(tag);
    }
   }
   if(!names.active&&(!group||group.controller||group.more)){
    const row=body.insertRow();row.className='map-pdf-status';
    const cell=row.insertCell();cell.colSpan=5;
    if(!group||group.controller){cell.textContent='Loading PDFs…';cell.setAttribute('role','status');}
    else{const button=document.createElement('button');button.type='button';button.textContent=group.error?'Retry PDF list':'Load more PDFs';button.dataset.folderPdfMore=path;button.onclick=()=>{void loadFolderPdfs(path,button);};cell.append(button);}
   }
  }
  const sorted=parent=>[...(folderChildren.get(parent)||[])].sort((a,b)=>{
   const value=sortColumn==='folder'?String(a.label||a.path).localeCompare(String(b.label||b.path)):mapCount(a)-mapCount(b);
   return (sortDescending?-value:value)||String(a.path).localeCompare(String(b.path));
  });
  function append(parent,depth){for(const folder of sorted(parent)){
   const folderLabel=guest||depth?folder.label:folder.path,path=folder.path,open=names.active?!names.collapsed.has(folderKey(path)):openFolders.has(path),hasPdfs=names.active?foundPdfs.has(folderKey(path)):(!mapKinds.size||mapKinds.has('document'))&&Number(folder.direct_pdfs)>0,hasChildren=(folderChildren.get(path)||[]).some(child=>mapMatches(child)&&(!names.active||names.folders.has(folderKey(child.path))))||hasPdfs;
   if(!mapMatches(folder)||names.active&&!names.folders.has(folderKey(path)))continue;
   const row=body.insertRow();row.className='folder-filter-row';row.dataset.folder=path;row.classList.toggle('preview-skip-highlight',previewSkips.some(item=>item.kind==='folder'&&samePath(item.path,path)));row.setAttribute('aria-level',String(depth+1));row.setAttribute('aria-selected',String(selectedFolder===path));if(hasChildren)row.setAttribute('aria-expanded',String(open));
   row.classList.toggle('map-jump-target',!!mapJump&&samePath(mapJump.folder,path)&&(mapJump.kind==='folder'||!mapJump.book));
   const nameCell=row.insertCell();nameCell.className='folder-name-cell';const nameBox=document.createElement('div');nameBox.className='folder-name-box';nameBox.style.setProperty('--folder-indent',Math.min(depth*14,180)+'px');nameBox.style.paddingInlineStart='var(--folder-indent)';nameCell.append(nameBox);
   const toggle=document.createElement('button');toggle.type='button';toggle.className='ghost folder-toggle';toggle.textContent=open?'−':'+';toggle.disabled=!hasChildren;toggle.setAttribute('aria-label',`${open?'Collapse':'Expand'} ${folder.label}`);toggle.setAttribute('aria-expanded',String(open));if(!hasChildren)toggle.style.visibility='hidden';
   toggle.onclick=()=>{if(names.active){open?names.collapsed.add(folderKey(path)):names.collapsed.delete(folderKey(path));}else{open?openFolders.delete(path):openFolders.add(path);}renderFolders(path);};
   const icon=document.createElement('span');icon.className='folder-table-icon';icon.setAttribute('aria-hidden','true');
   const name=document.createElement('button');name.type='button';name.className='folder-label folder-name';name.textContent=folderLabel;name.title=guest?folderLabel:path;
   name.onclick=()=>{selectedFolder=path;for(const other of body.rows)other.setAttribute('aria-selected',String(other.dataset.folder===path));};name.ondblclick=()=>{if(hasChildren)toggle.click();};
   name.onkeydown=e=>{if(e.key==='ArrowRight'&&hasChildren&&!open||e.key==='ArrowLeft'&&hasChildren&&open){e.preventDefault();toggle.click();}};
   const content=document.createElement('div');content.className='folder-name-content';
   const tags=document.createElement('div');tags.className='folder-tags';
   content.append(name,tags);nameBox.append(toggle,icon,content,favoriteButton({kind:'folder',path}));
   const files=mapCount(folder),parentFiles=folder.parent==null?files:mapCount(byPath.get(folder.parent)),share=parentFiles>0?files/parentFiles:0;
   const percent=row.insertCell();percent.className='folder-share';percent.dataset.share=String(share);percent.title=`${files.toLocaleString()} of ${parentFiles.toLocaleString()} ${mapKinds.size?'matching':'indexed'} files`;
   const bar=document.createElement('span');bar.className='folder-share-bar';bar.style.width=Math.max(0,Math.min(1,share))*100+'%';bar.setAttribute('aria-hidden','true');const value=document.createElement('span');value.className='folder-share-value';value.textContent=(share*100).toFixed(1)+'%';percent.append(bar,value);
   const count=row.insertCell();count.className='folder-file-count';count.textContent=files.toLocaleString();count.dataset.unit=files===1?'file':'files';
   for(const [label,set]of [['Include',state.rootsSel],['Skip',state.skipFolders]]){
    const cell=row.insertCell();cell.className='folder-rule-cell';const tag=document.createElement('label');tag.className='check';tag.dataset.phoneLabel=label;const input=document.createElement('input');input.type='checkbox';input.checked=set.has(path);input.setAttribute('aria-label',`${label} ${guest?folderLabel:path}`);input.title=`${label} ${folderLabel}`;
    input.dataset.rule=label;
    input.onchange=()=>{
     if(input.checked){
      checkScopeRule(label==='Include'?'folder':'skip-folder',path,true);
      set.add(path);
      if(label==='Include')forgetPreviewSkip('folder',path);
     }else{
      checkScopeRule(label==='Include'?'folder':'skip-folder',path,false);
     }
     renderFolders();
     if(label==='Include'&&input.checked){revealLookIn({kind:'folder',path});return;}
     [...box.querySelectorAll('[data-folder]')].find(item=>item.dataset.folder===path)?.querySelector('input[data-rule='+label+']')?.focus();
    };tag.append(input);cell.append(tag);
   }
   if(path===focusPath)toggle.focus();if(open){append(path,depth+1);if(hasPdfs)appendPdfs(folder,depth+1);}
  }}
  append(null,0);box.append(table);if(focusPath)box.querySelectorAll('.folder-filter-row').forEach(row=>{if(row.dataset.folder===focusPath)row.querySelector('.folder-toggle').focus();});
  $('collapsefolders').disabled=names.active?!names.folders.size:!openFolders.size;syncFolderControls();
 };
 function placeActions(){
   const modern=document.documentElement.hasAttribute('data-search-workspace'),host=$('refseek-search-actions');
   const inSearch=modern && selectedTab==='search' && host;
   const fallback=document.querySelector('.cobalt-actions');
   const target=selectedTab==='map'?panel.querySelector('.map-heading'):inSearch?host:fallback;
   target.prepend($('go'),cancel);
   (inSearch?host:fallback).append($('searchall'),$('clear'));
   const phoneExtras=$('filter-view-options');
   const types=$('search-file-types');
   (types?.contains($('chips'))?types:$('chips')).after(summary);
   if(inSearch&&phoneExtras?.isConnected)phoneExtras.prepend(arrangement);
   else galleryTitle.after(arrangement);
 }
 document.addEventListener('refseek-layout',placeActions);
 const cloneMapResults=value=>value&&{...value,items:[...value.items],nodes:value.nodes&&[...value.nodes],discoveryScope:structuredClone(value.discoveryScope)};
 window.RefseekMapHistory={
  snapshot:()=>({kinds:[...mapKinds],query:$('map-name-query').value,status:$('map-name-status').textContent,
   openScopeSections:scopeSections.filter(id=>scopeSection(id).open),scopeQuery:scopeFind.value,scopeOpen:summary.open,resultScope,
   nameView:{active:names.active,showing:names.showing,query:names.query,page:names.page,pageSize:names.pageSize,more:names.more,count:names.count,scope:names.scope,
    folders:[...names.folders],collapsed:[...names.collapsed],selection:structuredClone(names.selection),saved:cloneMapResults(names.saved),cache:cloneMapResults(names.cache)}}),
  restore:view=>{
   if(!view)return;
   mapKinds.clear();for(const kind of view.kinds)mapKinds.add(kind);
   const state=view.nameView;
   Object.assign(names,state,{folders:new Set(state.folders),collapsed:new Set(state.collapsed),saved:cloneMapResults(state.saved),cache:cloneMapResults(state.cache)});
   $('map-name-query').value=view.query;$('map-name-status').textContent=view.status;
   $('results').classList.toggle('name-lookup-results',names.showing);
   scopeFind.value=view.scopeQuery||'';summary.open=view.scopeOpen;scopeArrival.clear();resultScope=view.resultScope;
   for(const id of scopeSections)scopeSection(id).open=view.openScopeSections.includes(id);
  },
  cancelPending:()=>{++request;cancel.hidden=true;++names.ticket;names.controller?.abort();$('map-name-cancel').hidden=true;cancelBookmarkJump();}
 };
 const originalTab=showTab;showTab=(name,focus=false,restoreNameView)=>{
  if(name!=='search')cancelBookmarkJump();
  if(names.showing&&(name!=='map'||restoreNameView===false))showNames(false);
  originalTab(name,focus);
  placeActions();
  if(selectedTab==='search'||selectedTab==='map')$(selectedTab==='map'?'map-search-results':'search-results-home').append(shared);
  if(selectedTab==='map'&&names.active&&!names.showing&&restoreNameView!==false){
   showNames(true);
   if(names.pageSize!==window.resultPageSize())void findNames(0);
  }
  sync();CobaltSearch.refreshLayout();window.RefseekRevealScope();
 };
 const originalRun=run;run=async(paginate=false)=>{
  if(paginate&&names.showing&&selectedTab==='map')return findNames(state.page);
  const ticket=++request,submitted=paginate&&window.RefseekResultScope?scope(window.RefseekResultScope):scope();cancel.hidden=false;
  try{const data=await originalRun(paginate);if(data&&ticket===request)resultScope=submitted;return data;}
  finally{if(ticket===request){cancel.hidden=true;sync();}}
 };
 cancel.onclick=()=>{++request;++searchSerial;searchController?.abort();cancel.hidden=true;$('status').textContent='Search cancelled. Previous results retained.';sync();};
 const semanticClear=$('clear').onclick;$('clear').onclick=()=>{++request;++names.ticket;names.controller?.abort();if(names.active)clearNames();if(state.onlyPdf)state.onlyPdf=null;else state.includePdfs.clear();window.RefseekResultScope=null;resultScope=null;cancel.hidden=true;semanticClear();sync();};
 const semanticGo=$('go').onclick;$('go').onclick=()=>{if(names.active){const draft=$('map-name-query').value;clearNames();$('map-name-query').value=draft;}semanticGo();};
 const collapse=$('collapsefolders').onclick;$('collapsefolders').onclick=()=>{if(names.active){names.collapsed=new Set(names.folders);renderFolders();}else collapse();};
 $('map-edit-search').onclick=()=>{showTab('search');$('q').focus();};$('map-choose-folders').onclick=()=>showTab('map');
 // Clearing selections is an edit. Search all folders remains the explicit search action.
 $('clearfolders').onclick=()=>{clearFolderFilters();renderFolders();};
 addEventListener('storage',event=>{if(favoriteKey&&event.key===favoriteKey){favoriteKey=null;renderFolders();if(lbRecord)window.RefseekPreviewScope(lbRecord);}});
 renderFolders();showTab(selectedTab);
})();

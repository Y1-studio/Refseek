/* Visibility is checked by the server, including original/media requests. */
(()=>{
  const base='refseek-spicy:'+location.origin+':'+(document.querySelector('meta[name="refseek-username"]')?.content||'local');
  const spicy=document.getElementById('show-spicy');
  const degenerate=document.getElementById('show-degenerate');
  let library='',key='',level=0;
  function savedLevel(){
    try{
      const value=localStorage.getItem(key);
      return value==='2'?2:value==='true'||value==='1'?1:0;
    }catch{return 0;}
  }
  try{library=localStorage.getItem(base+':last-library')||'';}catch{}
  key=base+':'+library;level=savedLevel();
  function applyLevel(){
    spicy.checked=level>=1;
    degenerate.checked=level===2;
    document.cookie='refseek_spicy='+level+'; Path=/; SameSite=Strict';
  }
  spicy.disabled=degenerate.disabled=true;
  applyLevel();
  const request=window.fetch.bind(window);
  window.fetch=async(input,options)=>{
    const url=new URL(typeof input==='string'?input:input.url,location.href);
    if(url.origin===location.origin&&url.pathname==='/api/index'&&options?.body){
      try{const p=JSON.parse(options.body);if((p.folders?.length===1||p.folder)&&!p.rescan&&!p.verify_contents)p.label={spicy:document.getElementById('add-spicy')?.checked||false,course:document.getElementById('add-course')?.checked||false,degenerate:document.getElementById('add-degenerate')?.checked||false};options={...options,body:JSON.stringify(p)};}catch{}
    }
    let response=await request(input,options);
    if(url.origin===location.origin&&url.pathname==='/api/status'&&response.ok){
      let data=await response.clone().json();
      const next=data.library_id||data.data_dir||'legacy';
      if(next!==library){
        library=next;key=base+':'+library;
        try{localStorage.setItem(base+':last-library',library);}catch{}
        const previous=level;
        level=savedLevel();applyLevel();
        if(previous!==level){
          response=await request(input,options);
          if(!response.ok)return response;
          data=await response.clone().json();
        }
      }
      spicy.disabled=degenerate.disabled=false;
      window.refseekFolderLabels=data.folder_labels||{};
      decorate();
    }
    return response;
  };
  const FLAME='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 13 16" shape-rendering="crispEdges" aria-hidden="true"><rect x="6" y="0" width="1" height="1" fill="#a42b10"/><rect x="7" y="0" width="1" height="1" fill="#a42b10"/><rect x="5" y="1" width="1" height="1" fill="#a42b10"/><rect x="6" y="1" width="1" height="1" fill="#ff7100"/><rect x="7" y="1" width="1" height="1" fill="#ff7100"/><rect x="5" y="2" width="1" height="1" fill="#a42b10"/><rect x="6" y="2" width="1" height="1" fill="#ff7100"/><rect x="7" y="2" width="1" height="1" fill="#ff7100"/><rect x="6" y="3" width="1" height="1" fill="#a42b10"/><rect x="7" y="3" width="1" height="1" fill="#ff7100"/><rect x="8" y="3" width="1" height="1" fill="#ff7100"/><rect x="2" y="4" width="1" height="1" fill="#a42b10"/><rect x="6" y="4" width="1" height="1" fill="#a42b10"/><rect x="7" y="4" width="1" height="1" fill="#ff7100"/><rect x="8" y="4" width="1" height="1" fill="#ff7100"/><rect x="9" y="4" width="1" height="1" fill="#a42b10"/><rect x="1" y="5" width="1" height="1" fill="#a42b10"/><rect x="2" y="5" width="1" height="1" fill="#ff7100"/><rect x="3" y="5" width="1" height="1" fill="#a42b10"/><rect x="5" y="5" width="1" height="1" fill="#a42b10"/><rect x="6" y="5" width="1" height="1" fill="#ff7100"/><rect x="7" y="5" width="1" height="1" fill="#ff7100"/><rect x="8" y="5" width="1" height="1" fill="#ff7100"/><rect x="9" y="5" width="1" height="1" fill="#ff7100"/><rect x="10" y="5" width="1" height="1" fill="#a42b10"/><rect x="1" y="6" width="1" height="1" fill="#a42b10"/><rect x="2" y="6" width="1" height="1" fill="#ff7100"/><rect x="3" y="6" width="1" height="1" fill="#ff7100"/><rect x="4" y="6" width="1" height="1" fill="#a42b10"/><rect x="5" y="6" width="1" height="1" fill="#ff7100"/><rect x="6" y="6" width="1" height="1" fill="#ff7100"/><rect x="7" y="6" width="1" height="1" fill="#ff7100"/><rect x="8" y="6" width="1" height="1" fill="#ffd32a"/><rect x="9" y="6" width="1" height="1" fill="#ff7100"/><rect x="10" y="6" width="1" height="1" fill="#a42b10"/><rect x="0" y="7" width="1" height="1" fill="#a42b10"/><rect x="1" y="7" width="1" height="1" fill="#a42b10"/><rect x="2" y="7" width="1" height="1" fill="#ff7100"/><rect x="3" y="7" width="1" height="1" fill="#ff7100"/><rect x="4" y="7" width="1" height="1" fill="#ff7100"/><rect x="5" y="7" width="1" height="1" fill="#ff7100"/><rect x="6" y="7" width="1" height="1" fill="#ff7100"/><rect x="7" y="7" width="1" height="1" fill="#ffd32a"/><rect x="8" y="7" width="1" height="1" fill="#ffd32a"/><rect x="9" y="7" width="1" height="1" fill="#ff7100"/><rect x="10" y="7" width="1" height="1" fill="#ff7100"/><rect x="11" y="7" width="1" height="1" fill="#a42b10"/><rect x="0" y="8" width="1" height="1" fill="#a42b10"/><rect x="1" y="8" width="1" height="1" fill="#ff7100"/><rect x="2" y="8" width="1" height="1" fill="#ff7100"/><rect x="3" y="8" width="1" height="1" fill="#ff7100"/><rect x="4" y="8" width="1" height="1" fill="#ff7100"/><rect x="5" y="8" width="1" height="1" fill="#ffd32a"/><rect x="6" y="8" width="1" height="1" fill="#ffd32a"/><rect x="7" y="8" width="1" height="1" fill="#ffd32a"/><rect x="8" y="8" width="1" height="1" fill="#ffd32a"/><rect x="9" y="8" width="1" height="1" fill="#ff7100"/><rect x="10" y="8" width="1" height="1" fill="#ff7100"/><rect x="11" y="8" width="1" height="1" fill="#ff7100"/><rect x="12" y="8" width="1" height="1" fill="#a42b10"/><rect x="0" y="9" width="1" height="1" fill="#a42b10"/><rect x="1" y="9" width="1" height="1" fill="#ff7100"/><rect x="2" y="9" width="1" height="1" fill="#ff7100"/><rect x="3" y="9" width="1" height="1" fill="#ffd32a"/><rect x="4" y="9" width="1" height="1" fill="#ffd32a"/><rect x="5" y="9" width="1" height="1" fill="#ffd32a"/><rect x="6" y="9" width="1" height="1" fill="#ffd32a"/><rect x="7" y="9" width="1" height="1" fill="#ffd32a"/><rect x="8" y="9" width="1" height="1" fill="#ffd32a"/><rect x="9" y="9" width="1" height="1" fill="#ff7100"/><rect x="10" y="9" width="1" height="1" fill="#ff7100"/><rect x="11" y="9" width="1" height="1" fill="#a42b10"/><rect x="0" y="10" width="1" height="1" fill="#a42b10"/><rect x="1" y="10" width="1" height="1" fill="#ff7100"/><rect x="2" y="10" width="1" height="1" fill="#ffd32a"/><rect x="3" y="10" width="1" height="1" fill="#ffd32a"/><rect x="4" y="10" width="1" height="1" fill="#ffd32a"/><rect x="5" y="10" width="1" height="1" fill="#fff8c8"/><rect x="6" y="10" width="1" height="1" fill="#fff8c8"/><rect x="7" y="10" width="1" height="1" fill="#ffd32a"/><rect x="8" y="10" width="1" height="1" fill="#ffd32a"/><rect x="9" y="10" width="1" height="1" fill="#ff7100"/><rect x="10" y="10" width="1" height="1" fill="#a42b10"/><rect x="0" y="11" width="1" height="1" fill="#a42b10"/><rect x="1" y="11" width="1" height="1" fill="#ff7100"/><rect x="2" y="11" width="1" height="1" fill="#ffd32a"/><rect x="3" y="11" width="1" height="1" fill="#ffd32a"/><rect x="4" y="11" width="1" height="1" fill="#fff8c8"/><rect x="5" y="11" width="1" height="1" fill="#fff8c8"/><rect x="6" y="11" width="1" height="1" fill="#fff8c8"/><rect x="7" y="11" width="1" height="1" fill="#ffd32a"/><rect x="8" y="11" width="1" height="1" fill="#ffd32a"/><rect x="9" y="11" width="1" height="1" fill="#ff7100"/><rect x="10" y="11" width="1" height="1" fill="#a42b10"/><rect x="1" y="12" width="1" height="1" fill="#a42b10"/><rect x="2" y="12" width="1" height="1" fill="#ff7100"/><rect x="3" y="12" width="1" height="1" fill="#ffd32a"/><rect x="4" y="12" width="1" height="1" fill="#fff8c8"/><rect x="5" y="12" width="1" height="1" fill="#fff8c8"/><rect x="6" y="12" width="1" height="1" fill="#fff8c8"/><rect x="7" y="12" width="1" height="1" fill="#ffd32a"/><rect x="8" y="12" width="1" height="1" fill="#ff7100"/><rect x="9" y="12" width="1" height="1" fill="#a42b10"/><rect x="2" y="13" width="1" height="1" fill="#a42b10"/><rect x="3" y="13" width="1" height="1" fill="#ff7100"/><rect x="4" y="13" width="1" height="1" fill="#ffd32a"/><rect x="5" y="13" width="1" height="1" fill="#fff8c8"/><rect x="6" y="13" width="1" height="1" fill="#ffd32a"/><rect x="7" y="13" width="1" height="1" fill="#ff7100"/><rect x="8" y="13" width="1" height="1" fill="#a42b10"/><rect x="3" y="14" width="1" height="1" fill="#a42b10"/><rect x="4" y="14" width="1" height="1" fill="#ff7100"/><rect x="5" y="14" width="1" height="1" fill="#ff7100"/><rect x="6" y="14" width="1" height="1" fill="#ff7100"/><rect x="7" y="14" width="1" height="1" fill="#a42b10"/><rect x="4" y="15" width="1" height="1" fill="#a42b10"/><rect x="5" y="15" width="1" height="1" fill="#a42b10"/><rect x="6" y="15" width="1" height="1" fill="#a42b10"/></svg>';
  const style=document.createElement('style');style.textContent='.spicy-folder{border-left:4px solid #ff7600!important;background:color-mix(in srgb,#ffad22 12%,transparent)}.spicy-tag svg{width:20px;height:26px;flex:none;image-rendering:pixelated}.spicy-tag{display:inline-flex;align-items:center;gap:4px;color:#331a0a;background:#ffd32a;font-weight:bold;padding:2px 6px;white-space:nowrap}.course-folder .folder-table-icon{position:relative;background:#ffdc66}.course-folder .folder-table-icon:after{content:"";position:absolute;right:-5px;bottom:-4px;width:8px;height:8px;background:#d9e6ff;border:2px solid #17213b;box-shadow:inset 2px 0 #8dd4f6,inset -2px 0 #edbbfa}.course-tag{border:1px solid #b2811c;background:#ffdc66;color:#332706;padding:2px 5px;font-weight:bold}.spicy-folder .folder-table-icon{background:#ff7100}.root-labels{display:flex;gap:10px;flex-wrap:wrap}';document.head.append(style);
  const normalize=p=>{let s=String(p).replaceAll('/','\\');if(s.startsWith('\\\\?\\UNC\\'))s='\\\\'+s.slice(8);else if(s.startsWith('\\\\?\\'))s=s.slice(4);return s.toLowerCase();};
  function label(p, inherited=true){
    const key=normalize(p), result={};
    for(const [root,value] of Object.entries(window.refseekFolderLabels||{})){
      const rootKey=normalize(root);
      if(key===rootKey||inherited&&key.startsWith(rootKey+'\\')){
        for(const field of ['spicy','degenerate','course'])if(value[field])result[field]=true;
      }
    }
    return result;
  }
  function decorate(){
    if(!window.refseekFolderLabels)return;
    for(const row of document.querySelectorAll('#rootslist .rootrow')){
      if(row.querySelector('.root-labels'))continue;
      const name=row.querySelector('.rname');if(!name)continue;const p=name.title||name.textContent,current=label(p,false);
      row.classList.toggle('spicy-folder',!!(current.spicy||current.degenerate));
      row.classList.toggle('degenerate-folder',!!current.degenerate);
      const controls=document.createElement('div');controls.className='root-labels';
      for(const [field,title] of [['spicy','Spicy'],['degenerate','Degenerate'],['course','Course']]){
        const l=document.createElement('label'),c=document.createElement('input');c.type='checkbox';c.checked=!!current[field];l.append(c,document.createTextNode(title));controls.append(l);
        c.onchange=async()=>{try{const value={spicy:!!current.spicy,degenerate:!!current.degenerate,course:!!current.course,[field]:c.checked};const r=await fetch('/api/folder_labels',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({path:p,label:value})});const d=await r.json();if(!r.ok||d.error)throw Error(d.error||'Labels could not be saved');current[field]=c.checked;await boot();}catch(e){c.checked=!c.checked;alert(e.message);}};
      }
      row.append(controls);
    }
    for(const row of document.querySelectorAll('.folder-filter-row')){
      const value=label(row.dataset.folder);row.classList.toggle('spicy-folder',!!(value.spicy||value.degenerate));row.classList.toggle('degenerate-folder',!!value.degenerate);row.classList.toggle('course-folder',!!value.course);
      const host=row.querySelector('.folder-tags')||row.querySelector('.folder-name-box')||row.cells?.[0]||row;
      if((value.spicy||value.degenerate)&&!row.querySelector('.spicy-tag')){const tag=document.createElement('span');tag.className='spicy-tag';tag.innerHTML=FLAME;tag.append(document.createTextNode(value.degenerate?'Degenerate':'Spicy'));host.append(tag);}
      if(value.course&&!row.querySelector('.course-tag')){const tag=document.createElement('span');tag.className='course-tag';tag.textContent='Course';tag.title='Part of this course, including all subsections';host.append(tag);}
    }
  }
  new MutationObserver(decorate).observe(document.getElementById('rootslist'),{childList:true});
  let asking=false;
  async function saveVisibility(next){
    level=next;
    visibility='';
    try{localStorage.setItem(key,next===2?'2':String(next===1));}catch{}
    applyLevel();
    await refreshViews();
  }
  async function askForVisibility(next, toggle){
    applyLevel();
    if(asking)return;
    asking=true;
    const higher=next===2;
    const dialog=document.createElement('dialog');dialog.className='spicy-warning-dialog';
    dialog.setAttribute('aria-labelledby','spicy-warning-title');
    const title=document.createElement('h2');title.id='spicy-warning-title';title.textContent=higher?'Before enabling Degenerate':'Before enabling Spicy';
    const message=document.createElement('p');message.textContent='Loading the host’s warning…';
    const actions=document.createElement('div');actions.className='spicy-warning-actions';
    const cancel=document.createElement('button');cancel.type='button';cancel.textContent='Cancel';cancel.autofocus=true;
    const confirm=document.createElement('button');confirm.type='button';confirm.textContent=higher?'Enable degenerate content':'Enable spicy content';confirm.disabled=true;
    actions.append(cancel,confirm);dialog.append(title,message,actions);document.body.append(dialog);
    const close=()=>{dialog.close();dialog.remove();asking=false;toggle.focus();};
    cancel.onclick=close;dialog.oncancel=e=>{e.preventDefault();close();};
    confirm.onclick=()=>{close();saveVisibility(next);};dialog.showModal();
    if(higher){
      message.textContent='Degenerate folders may contain more explicit material. Enabling this also shows Spicy folders.';
      confirm.disabled=false;
      return;
    }
    try{
      const response=await fetch('/api/status');if(!response.ok)throw new Error('Warning unavailable');
      const state=await response.json();if(!dialog.isConnected)return;
      message.textContent=state.spicy_warning||'Spicy folders may contain sensitive or explicit content. Only enable them if you want to see this material.';
      confirm.disabled=false;
    }catch{if(dialog.isConnected)message.textContent='The host’s warning could not be loaded. Cancel and try again.';}
  }
  spicy.onchange=()=>spicy.checked?askForVisibility(1,spicy):saveVisibility(0);
  degenerate.onchange=()=>degenerate.checked?askForVisibility(2,degenerate):saveVisibility(1);
  fetch('/api/status').then(r=>r.json()).then(p=>{window.refseekFolderLabels=p.folder_labels||{};decorate();}).catch(()=>{});
  const originalFolders=renderFolders;renderFolders=(...args)=>{const result=originalFolders(...args);decorate();return result;};
  let visibility='',checking=false;
  async function refreshViews(){
    searchController?.abort();
    ++searchSerial;
    closeLightbox();
    window.RefseekMedia?.closeBrowser();
    window.RefseekVisibilityChanged?.();
    visibleResults=[];lastPreviewRecord=null;
    document.getElementById('results').replaceChildren();
    document.getElementById('pager').hidden=true;
    state.page=0;currentPageHasMore=false;
    window.RefseekNavigation?.invalidate();
    await boot();
    document.getElementById('status').textContent='Folder visibility changed. Search again to refresh results.';
  }
  async function checkVisibility(){
    if(checking||document.hidden)return;
    checking=true;
    try{
      const selectedLevel=level;
      const r=await fetch('/api/visibility');
      if(r.status===401){await refreshViews();return;}
      if(!r.ok||level!==selectedLevel)return;
      const data=await r.json();
      const changed=visibility&&visibility!==data.stamp;
      visibility=data.stamp;
      if(changed)await refreshViews();
    }catch{}finally{checking=false;}
  }
  checkVisibility();setInterval(checkVisibility,5000);
  window.refseekLabel=label;window.refseekFlame=FLAME;
})();

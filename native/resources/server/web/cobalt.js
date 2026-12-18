/* Search composition and launcher-owned chat. Library/Settings DOM is retained. */
(()=>{
 'use strict';
 const $=id=>document.getElementById(id),escape=escapeHtml;
 const cs={wants:[],removes:[],positive:[],negative:[],at:[0,0],edit:[false,false],positive_strength:1,negative_strength:1,negative_text_strength:.5};
 const panel=$('search_panel'),heading=panel.querySelector('h2'),legacy=document.createElement('div');legacy.className='cobalt-legacy';
 const keep=new Set([heading,$('folderfilters'),$('chips'),$('status'),$('results'),$('pager')]);
 for(const el of [...panel.children])if(!keep.has(el))legacy.append(el);panel.append(legacy);
 const composer=document.createElement('div');composer.className='cobalt-composer';composer.innerHTML=`<div class="cobalt-words"><label for="q">Search</label><div id="cobalt-general"></div><div class="cobalt-entries"><div class="cobalt-entry-group"><label for="cobalt-want-draft">Want</label><div class="cobalt-entry"><input id="cobalt-want-draft" placeholder="Add something you want…"><button type="button" class="cobalt-want" id="cobalt-add-want" aria-label="Add Want">+</button></div></div><div class="cobalt-negative-entry"><div class="cobalt-entry-group"><label for="cobalt-remove-draft">Negative</label><div class="cobalt-entry"><input id="cobalt-remove-draft" placeholder="Add something to reduce…"><button type="button" class="cobalt-remove" id="cobalt-add-remove" aria-label="Add Negative">+</button></div></div><input id="cobalt-negative-strength" type="range" min="0" max="200" value="50" class="cobalt-vertical" aria-label="Negative text strength"></div></div><div><p class="hint">Want &amp; Remove</p><div class="cobalt-pool" id="cobalt-pool"></div></div><section class="cobalt-chat-ad" aria-label="Refseek word helper invitation"><button type="button" class="cobalt-chat-art" id="cobalt-open-chat" aria-label="Get the words! Open photo chat"><img class="cobalt-ad-wide" src="/ui-assets/chat-invitation.svg" width="960" height="280" alt="Congratulations! Your word search is over. Can't name that pose? Use Refseek's local AI. It runs here. It doesn't train on your art. Get the words!"></button><button type="button" class="cobalt-ad-dismiss" id="cobalt-dismiss-ad" aria-label="Dismiss invitation" title="Dismiss invitation"></button></section></div><aside class="cobalt-refs"><div class="cobalt-balance"><label for="blend">Reference balance</label><div class="cobalt-balance-row"><span>Words</span><span id="cobalt-balance-input"></span><span>References</span></div></div><div id="cobalt-positive"></div><div id="cobalt-negative"></div></aside>`;
 heading.after(composer);heading.textContent='Find your next reference.';$('cobalt-general').append($('q'));$('q').placeholder='For example, warm window light';$('cobalt-balance-input').append($('blend'));$('cobalt-balance-input').style.cssText='flex:1;min-width:0';
 const advanced=document.createElement('details');advanced.className='refine';advanced.innerHTML='<summary>Aspects &amp; advanced</summary><div id="cobalt-advanced" class="bar"></div>';
 const advancedBox=advanced.querySelector('div');for(const id of ['combine','focus_slider','method_row','method_hint']){const el=$(id);el.hidden=false;advancedBox.append(el);}composer.querySelector('.cobalt-words').append($('chips'),advanced);composer.after($('folderfilters'));$('folderfilters').hidden=false;$('folderfilters').open=true;$('folderfilters').querySelector('summary').textContent='Search folders';
 $('combine').value='avg';
 const actions=document.createElement('div');actions.className='cobalt-actions';actions.innerHTML='<div class="cobalt-arrangement"><button type="button" data-cobalt-layout="classic" aria-pressed="false">Classic</button><button type="button" data-cobalt-layout="pinterest" aria-pressed="true">Pinterest</button></div>';advanced.after(actions);actions.prepend($('go'),$('searchall'),$('clear'));$('go').textContent='Search library';$('k').hidden=true;
 const words=composer.querySelector('.cobalt-words'),refs=composer.querySelector('.cobalt-refs');
 const ad=words.querySelector('.cobalt-chat-ad'),entries=words.querySelector('.cobalt-entries');
 const phone=matchMedia('(max-width:640px)');
 function disclosure(title,id){
   const details=document.createElement('details'),summary=document.createElement('summary'),count=document.createElement('span');
   details.id=id;count.className='refseek-count';summary.append(title,count);details.append(summary);return details;
 }
 const isGallery=()=>document.documentElement.dataset.layoutTheme==='gallery';
 const isSidebar=()=>document.documentElement.hasAttribute('data-search-sidebar');
 const queryField=$('cobalt-general'),queryLabel=words.querySelector('label[for="q"]');
 const terms=disclosure('Search terms','search-terms'),references=disclosure('Image references','image-references');
 const filter=disclosure('Filter','search-filter');
 filter.open=true;
 const filterExtras=document.createElement('details');
 filterExtras.open=true;
 filterExtras.innerHTML='<summary>Result view</summary><div id="filter-view-options"></div>';
 const arrangement=actions.querySelector('.cobalt-arrangement');
 function focusWantDraft(){
   if(filter.isConnected)filter.open=true;
   terms.open=true;
   $('cobalt-want-draft').focus();
 }
 const kinds=disclosure('Search file types','search-file-types');
 kinds.open=true;
 const chips=$('chips');
 const balance=refs.querySelector('.cobalt-balance');
 const blendInfo=document.createElement('output');
 blendInfo.id='phone-blend-value';blendInfo.htmlFor='blend';
 function updateBlendValue(){
   const image=Number($('blend').value);
   blendInfo.value='Words '+(100-image)+'% · Image '+image+'%';
 }
 $('blend').addEventListener('input',updateBlendValue);
 const balanceHint=document.createElement('small');
 balanceHint.id='balance-hint';balanceHint.textContent='Add words and a positive image to adjust the balance.';

 references.open=!phone.matches;
 entries.before(terms);terms.append(entries,$('cobalt-pool').parentElement);
 refs.before(references);references.append(refs);
 const right=document.createElement('div');right.className='refseek-right';composer.append(right);
 const searchActions=document.createElement('div');searchActions.id='refseek-search-actions';
 const gelatinQuery=document.createElement('div');gelatinQuery.id='gelatin-query';
 const wantRow=document.createElement('div');wantRow.className='refseek-want-row';
 const wantEntry=$('cobalt-want-draft').closest('.cobalt-entry-group');wantEntry.before(wantRow);wantRow.append(wantEntry);
 const want=document.createElement('input');want.id='want-strength';want.type='range';want.min='0';want.max='200';want.value='100';want.setAttribute('aria-label','Want strength');
 function strengthLabel(input){
   const label=document.createElement('label'),output=document.createElement('output');
   label.className='refseek-term-strength';label.htmlFor=input.id;output.htmlFor=input.id;output.value=input.value+'%';
   input.addEventListener('input',()=>output.value=input.value+'%');
   label.append('Strength',input,output);return label;
 }
 wantRow.append(strengthLabel(want));want.addEventListener('input',syncBalance);
 const negative=$('cobalt-negative-strength'),negativeRow=negative.parentElement;negativeRow.append(strengthLabel(negative));
 function refreshCounts(){
   const draft=$('cobalt-remove-draft').value.split(/[,\r\n]/).filter(v=>v.trim()).length;
   const n=cs.wants.length+cs.removes.length+draft;
   terms.querySelector('.refseek-count').textContent=n ? n+(n===1?' term':' terms') : '';
   references.querySelector('.refseek-count').textContent=[cs.positive.length && cs.positive.length+' positive',cs.negative.length && cs.negative.length+' negative'].filter(Boolean).join(' · ');
   filter.querySelector('.refseek-count').textContent=[references,terms].map(el=>el.querySelector('.refseek-count').textContent).filter(Boolean).join(' · ');
 }
 entries.addEventListener('input',e=>{if(e.target.id==='cobalt-remove-draft')refreshCounts();});
 const mediaLinks=document.createElement('div');mediaLinks.className='refseek-media-links';
 const mediaHome=document.createComment('Search media links');composer.after(mediaHome,mediaLinks);
 function placeMediaLinks(){
   const modern=document.documentElement.hasAttribute('data-search-workspace');
   // The status refresh regenerates all chips and their click handlers.
   const fresh=$('chips').querySelectorAll('[data-media-view]');
   if(modern && fresh.length)mediaLinks.replaceChildren(...fresh);
   if(!modern && mediaLinks.childElementCount)$('chips').querySelector('[data-kind="video"]')?.before(...mediaLinks.children);
   mediaLinks.hidden=!modern || !mediaLinks.childElementCount;
 }
 document.addEventListener('refseek-kinds',placeMediaLinks);
 const adCopy=document.createElement('span');adCopy.className='refseek-ad-copy';
 adCopy.innerHTML='<img src="/ui-assets/mascot.png" alt=""><span class="refseek-ad-text"><strong>Can’t name that pose?</strong><small>Find words for poses, lighting, and composition.</small></span><span class="refseek-no-training" aria-label="No training on your art"></span><b>Get the words!</b>';
 $('cobalt-open-chat').append(adCopy);
 let previousTheme,previousPreset,termsOpen=false,refsOpen=references.open;
 function refreshLayoutTheme(){
   const modern=document.documentElement.hasAttribute('data-search-workspace');
   const compact=phone.matches;
   const preset=document.documentElement.dataset.themePreset;
   const sidebar=isSidebar(), pixelSidebar=preset==='pixel-sidebar';
   const groupFileTypes=compact || pixelSidebar;
   const fileTypes=groupFileTypes?kinds:chips;
   if(groupFileTypes && chips.parentElement!==kinds){chips.before(kinds);kinds.append(chips);}
   else if(!groupFileTypes && chips.parentElement===kinds)kinds.replaceWith(chips);
   for(const id of ['cobalt-want-draft','cobalt-remove-draft']){
     const current=$(id);
     if((current.tagName==='TEXTAREA')===compact)continue;
     const next=document.createElement(compact?'textarea':'input');
     next.id=id;next.placeholder=current.placeholder;next.value=current.value;
     if(compact)next.rows=1;
     const focused=current===document.activeElement,start=current.selectionStart,end=current.selectionEnd;
     current.replaceWith(next);
     if(focused){next.focus({preventScroll:true});next.setSelectionRange(start,end);}
   }
   balance.querySelector('label').textContent=compact?'Words / image balance':'Reference balance';
   if(compact){
     balance.append(blendInfo,balanceHint);updateBlendValue();
     $('blend').setAttribute('aria-describedby','phone-blend-value balance-hint');
   }else{
     blendInfo.remove();balanceHint.remove();
     $('blend').removeAttribute('aria-describedby');
   }

   if(previousTheme!==modern){
     if(!modern && previousTheme===true){termsOpen=terms.open;refsOpen=references.open;}
     terms.open=modern?termsOpen:true;references.open=modern?refsOpen:true;
     previousTheme=modern;
   }
   if(pixelSidebar && previousPreset!==preset)terms.open=true;
   previousPreset=preset;
   if(sidebar){
     if(!gelatinQuery.isConnected)heading.before(gelatinQuery);
     gelatinQuery.append(queryLabel,queryField,searchActions);
     if(pixelSidebar){
       filterExtras.remove();
       words.append(filter);
       filter.append(terms,fileTypes,references,advanced,mediaLinks);
     }else{
       words.append(terms,fileTypes,references,advanced,mediaLinks);
       filter.remove();
     }
   }else if(modern){
     words.prepend(queryLabel,queryField);
     right.append(advanced);
     if(phone.matches){
       queryField.after(searchActions,filter);
       filterExtras.querySelector('#filter-view-options').append(mediaLinks);
       filter.append(references,terms,fileTypes,advanced,filterExtras);
     }else{
       queryField.after(terms,fileTypes);words.append(searchActions);right.prepend(references);
       mediaHome.after(mediaLinks);filter.remove();
     }
   }else if(!modern){composer.append(references);words.append(advanced);searchActions.remove();}
   if(!sidebar)gelatinQuery.remove();
   heading.textContent=sidebar?'Refine search':'Find your next reference.';
   const compactAdd=compact || pixelSidebar;
   $('cobalt-add-want').textContent=modern && !compactAdd?'Add Want':'+';
   $('cobalt-add-remove').textContent=modern && !compactAdd?'Add Negative':'+';
   for(const slider of [want,negative]){
     const vertical=!compact && !pixelSidebar;
     slider.classList.toggle('cobalt-vertical',vertical);
     slider.closest('.rust-rail')?.classList.toggle('vertical',vertical);
   }
   queryLabel.textContent=modern?'Describe what you want to find':'Search';
   placeMediaLinks();ad.hidden=!$('ui_show_ad').checked;document.dispatchEvent(new Event('refseek-layout'));
 }
 phone.addEventListener('change',()=>{refreshLayoutTheme();restoreArrangement();});
 $('ui_layout_theme').addEventListener('change',()=>{refreshLayoutTheme();restoreArrangement();renderStack('positive');renderStack('negative');});
 let layout;
 function arrangementKey(){
   const preset=document.documentElement.dataset.themePreset;
   return preset?'refseek-arrangement-'+preset:isGallery()?'refseek-gallery-arrangement':'refseek-search-layout';
 }
 function restoreArrangement(){
   const root=document.documentElement;
   let preferred=root.dataset.layoutTheme==='refseek'&&!root.dataset.themePreset?'classic':'pinterest';
   try{const saved=localStorage.getItem(arrangementKey());if(['classic','pinterest'].includes(saved))preferred=saved;}catch{}
   setLayout(preferred);
 }
 // Stable columns: image decoding updates vertical positions, never card ownership.
 const masonry={frame:0,columns:0,assignment:new WeakMap(),observed:new Set()};
 function queueMasonry(){if(!masonry.frame)masonry.frame=requestAnimationFrame(placeMasonry);}
 const masonryResize=new ResizeObserver(queueMasonry);
 function placeMasonry(){masonry.frame=0;for(const [i,img]of [...$('results').querySelectorAll('.thumb img')].entries()){if(i<4)img.loading='eager';img.fetchPriority=i<2?'high':'auto';}const box=$('results'),cards=[...box.children].filter(e=>e.classList.contains('card'));
   if(layout==='classic'){box.classList.remove('cobalt-masonry');box.style.height='';for(const card of cards){card.style.width='';card.style.left='';card.style.top='';}return;}
   const width=box.clientWidth;if(!width)return;const phone=matchMedia('(max-width:640px)').matches,gap=phone?6:14,target=parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--card-width'))||230;
   const columns=phone?3:Math.max(1,Math.floor((width+gap)/(target+gap))),cardWidth=(width-gap*(columns-1))/columns;
   if(columns!==masonry.columns){masonry.assignment=new WeakMap();masonry.columns=columns;}
   const active=new Set(cards);for(const old of masonry.observed)if(!active.has(old)){masonryResize.unobserve(old);masonry.observed.delete(old);}
   box.classList.add('cobalt-masonry');const heights=Array(columns).fill(0);
   for(const card of cards){if(!masonry.observed.has(card)){masonryResize.observe(card);masonry.observed.add(card);}let column=masonry.assignment.get(card);if(column===undefined){column=heights.indexOf(Math.min(...heights));masonry.assignment.set(card,column);}card.style.width=cardWidth+'px';card.style.left=column*(cardWidth+gap)+'px';card.style.top=heights[column]+'px';heights[column]+=card.offsetHeight+gap;}
   box.style.height=Math.max(0,Math.max(...heights)-gap)+'px';
 }
 new MutationObserver(queueMasonry).observe($('results'),{childList:true});masonryResize.observe($('results'));
 new MutationObserver(queueMasonry).observe(document.documentElement,{attributes:true,attributeFilter:['style','class']});
 function setLayout(value){layout=value;queueMasonry();$('results').classList.toggle('cobalt-classic',value==='classic');for(const b of arrangement.querySelectorAll('[data-cobalt-layout]'))b.setAttribute('aria-pressed',String(b.dataset.cobaltLayout===value));}
 arrangement.addEventListener('click',e=>{const b=e.target.closest('[data-cobalt-layout]');if(b){setLayout(b.dataset.cobaltLayout);try{localStorage.setItem(arrangementKey(),layout);}catch{}}});restoreArrangement();
 imageOnly=()=>false;
 function status(text){$('status').textContent=text;}
 function addTag(kind){
  const input=$(kind==='wants'?'cobalt-want-draft':'cobalt-remove-draft'),text=input.value.trim();
  if(kind==='removes'){
   const seen=new Set(cs.removes.map(v=>v.text.toLowerCase())),additions=[];
   for(const phrase of input.value.split(/[,\r\n]/).map(v=>v.trim()).filter(Boolean)){const key=phrase.toLowerCase();if(!seen.has(key)){seen.add(key);additions.push({text:phrase,weight:1});}}
   if(cs.removes.length+additions.length>20)return status('Maximum 20 negative tags; shorten the draft or remove a tag first.');
   cs.removes.push(...additions);
  }else{
   if(!text)return;if(cs[kind].length>=20)return status('Maximum 20 tags in this group.');
   if(cs[kind].some(v=>v.text.toLowerCase()===text.toLowerCase())||$('q').value.trim().toLowerCase()===text.toLowerCase())return status('That phrase is already included.');
   cs[kind].push({text,weight:1});
  }
  input.value='';renderPool();input.focus();
 }
 function renderPool(){const pool=$('cobalt-pool');pool.replaceChildren();for(const kind of ['wants','removes'])for(const [index,cue]of cs[kind].entries()){const tag=document.createElement('span');tag.className='cobalt-tag '+(kind==='wants'?'cobalt-want':'cobalt-remove');const remove=document.createElement('button');remove.type='button';remove.textContent='-';remove.setAttribute('aria-label','Remove '+cue.text);remove.onclick=()=>{cs[kind].splice(index,1);renderPool();};const percent=document.createElement('input');percent.type='number';percent.min=0;percent.max=200;percent.step=1;percent.value=Math.round(cue.weight*100);percent.setAttribute('aria-label',cue.text+' influence percent');percent.oninput=()=>{if(percent.value!==''&&Number.isFinite(percent.valueAsNumber))cue.weight=Math.max(0,Math.min(200,percent.valueAsNumber))/100;};const word=document.createElement('span');word.className='cobalt-tag-label';word.textContent=cue.text;const box=document.createElement('span');box.className='cobalt-percent';box.append(percent,document.createTextNode('%'));tag.append(remove,box,word);pool.append(tag);}pool.parentElement.hidden=!pool.childElementCount;syncBalance();}
 for(const [kind,button,id] of [['wants','cobalt-add-want','cobalt-want-draft'],['removes','cobalt-add-remove','cobalt-remove-draft']]){
   $(button).onclick=()=>addTag(kind);
   $(id).closest('.cobalt-entry').addEventListener('keydown',e=>{
     if(e.target.id===id && e.key==='Enter' && !e.isComposing){e.preventDefault();addTag(kind);}
   });
 }
 entries.addEventListener('paste',e=>{if(e.target.id!=='cobalt-remove-draft')return;const text=e.clipboardData?.getData('text/plain');if(text&&/[\r\n]/.test(text)){e.preventDefault();e.target.setRangeText(text.replace(/\r\n?|\n/g,','),e.target.selectionStart,e.target.selectionEnd,'end');refreshCounts();}});
 $('cobalt-negative-strength').oninput=e=>{cs.negative_text_strength=Number(e.target.value)/100;e.target.setAttribute('aria-valuetext',e.target.value+' percent');};
 function syncBalance(){refreshCounts();const enabled=cs.positive.length&&($('q').value.trim()||Number($('want-strength').value)>0&&cs.wants.some(c=>c.weight>0));$('blend').disabled=!enabled;const row=$('blend').closest('.cobalt-balance');row.classList.toggle('disabled',!enabled);balanceHint.hidden=!!enabled;row.title=enabled?'Words and reference image balance':'Add positive words and a reference image to use this balance';$('combine').disabled=!!cs.positive.length;styleRails();}
 $('q').addEventListener('input',syncBalance);
 function styleRails(){for(const input of composer.querySelectorAll('input[type=range]')){let rail=input.parentElement;if(!rail.classList.contains('rust-rail')){input.step='1';const vertical=input.matches('.cobalt-vertical')||!!input.closest('.cobalt-strength');rail=document.createElement('span');rail.className='rust-rail'+(vertical?' vertical':'');input.before(rail);rail.append(input);const track=document.createElement('span');track.className='rust-rail-track';const thumb=document.createElement('span');thumb.className='rust-rail-thumb';track.append(thumb);rail.append(track);const update=()=>{const min=Number(input.min)||0,max=Number(input.max)||100,p=100*(Number(input.value)-min)/(max-min);rail.style.setProperty('--rail-position',Math.max(0,Math.min(100,p))+'%');rail.classList.toggle('disabled',input.disabled);input.setAttribute('aria-valuetext',input.value+' percent');input.title=(input.getAttribute('aria-label')||'Strength')+': '+input.value+'%';};input.addEventListener('input',update);rail.update=update;}rail.update();}}
 function refreshAspectControls(){
 const style=cs.positive.some(c=>c.aspect==='style'),select=$('aspect_method');
 const methods=styleModels.available?['style_contrastive','style_current','baseline']:['baseline'];
 const labels={style_contrastive:'Contrastive style adapter · default',style_current:'Current style adapter',baseline:'Existing aspect method'};
 if(select.dataset.optionsKey!=='cobalt:'+methods.join(',')){select.replaceChildren(...methods.map(value=>{const option=document.createElement('option');option.value=value;option.textContent=labels[value];return option;}));select.dataset.optionsKey='cobalt:'+methods.join(',');}
 const preferred=aspectMethodChoices.style||'style_contrastive';select.value=methods.includes(preferred)?preferred:'baseline';
 $('method_row').hidden=!style;
 $('method_row').querySelector('label').textContent='Style method';
 $('method_report').hidden=true;
 $('method_hint').hidden=!style;
 $('method_hint').textContent=!styleModels.available?'Trained style adapters are unavailable on this host.':select.value==='style_contrastive'?'Contrastive style adapter with its saved blend with original similarity.':select.value==='style_current'?'Current style adapter with its saved blend with original similarity.':'Existing aspect method for Style.';
 $('focus_slider').hidden=!cs.positive.some(c=>c.aspect!=='similarity');styleRails();
 }
 // The legacy focus buttons are hidden in this composer. Keep async capability
 // refreshes connected to its reference aspects without launching searches.
 const legacySyncFocus=syncFocus;syncFocus=()=>{legacySyncFocus();refreshAspectControls();};
 $('aspect_method').onchange=()=>{aspectMethodChoices.style=$('aspect_method').value;refreshAspectControls();};
 $('focus_strength').oninput=()=>{$('focus_amount').textContent=$('focus_strength').value+'%';};
 $('focus_strength').onchange=()=>{};
 function cueWire(cue){const result={weight:cue.weight,aspect:cue.aspect||'similarity',method:cue.method||'contrastive'};if(cue.path)result.path=cue.path;else result.base64=cue.base64;return result;}
 function plan(){return {want_strength:Number($('want-strength').value)/100,wants:cs.wants.map(v=>({...v})),removes:cs.removes.map(v=>({...v})),positive:cs.positive.map(cueWire),negative:cs.negative.map(cueWire),positive_strength:cs.positive_strength,negative_strength:cs.negative_strength,negative_text_strength:cs.negative_text_strength};}
 async function importImages(kind,files){
  let added=0;const errors=[];
  for(const file of files){
   if(!file.size||file.size>25*1048576){errors.push('Choose pictures between 1 byte and 25 MiB.');continue;}
   if(cs[kind].length>=12){errors.push('Maximum 12 images per stack.');break;}
   try{
    const bytes=new Uint8Array(await file.slice(0,12).arrayBuffer());
    const png=[137,80,78,71,13,10,26,10].every((v,i)=>bytes[i]===v);
    const jpeg=bytes[0]===255&&bytes[1]===216&&bytes[2]===255;
    const webp=String.fromCharCode(...bytes.slice(0,4))==='RIFF'&&String.fromCharCode(...bytes.slice(8,12))==='WEBP';
    if(!png&&!jpeg&&!webp){errors.push('Use a still JPEG, PNG or WebP picture.');continue;}
    const mime=png?'image/png':jpeg?'image/jpeg':'image/webp',data=await readAsDataURL(file),base64=data.split(',')[1];
    if(addImage(kind,{name:file.name,base64,url:'data:'+mime+';base64,'+base64,mime}))added++;
   }catch{errors.push('Could not read a dropped picture.');}
  }
  if(added||errors.length)status((added?`${added} ${kind} reference${added===1?'':'s'} ready. Press Search when ready. `:'')+[...new Set(errors)].join(' '));
 }
 function chooseImage(kind){const input=document.createElement('input');input.type='file';input.multiple=true;input.accept='image/jpeg,image/png,image/webp';input.onchange=()=>importImages(kind,[...input.files]);input.click();}
 const fileDrag=e=>[...e.dataTransfer?.types||[]].includes('Files');
 const clearDrop=()=>{for(const node of composer.querySelectorAll('.cobalt-drop-over'))node.classList.remove('cobalt-drop-over');};
 composer.addEventListener('dragover',e=>{if(!fileDrag(e))return;e.preventDefault();e.stopPropagation();e.dataTransfer.dropEffect='copy';clearDrop();(e.target.closest('#cobalt-negative')||$('cobalt-positive')).classList.add('cobalt-drop-over');});
 composer.addEventListener('dragleave',e=>{if(!composer.contains(e.relatedTarget))clearDrop();});
 composer.addEventListener('drop',e=>{if(!fileDrag(e))return;e.preventDefault();e.stopPropagation();clearDrop();void importImages(e.target.closest('#cobalt-negative')?'negative':'positive',[...e.dataTransfer.files]);});
 // Prevent browser navigation for a misplaced file; other drop handlers still run.
 for(const event of ['dragover','drop'])document.addEventListener(event,e=>{if(fileDrag(e))e.preventDefault();});
 function addImage(kind,cue){if(cs[kind].length>=12){status('Maximum 12 images per stack.');return false;}const identity=cue.path||cue.base64;if(cs[kind].some(v=>(v.path||v.base64)===identity)){status('That image is already in the stack.');return false;}cs[kind].push({...cue,weight:1,aspect:'similarity',method:'contrastive'});cs.at[kind==='negative'?1:0]=cs[kind].length-1;renderStack(kind);syncBalance();return true;}
 const stackWheel=[0,0];
 function renderStack(kind){const negative=kind==='negative',slot=negative?1:0,list=cs[kind],at=Math.min(cs.at[slot],Math.max(0,list.length-1));cs.at[slot]=at;const cue=list[at],node=$('cobalt-'+kind),strength=negative?'negative_strength':'positive_strength';node.className='cobalt-stack '+kind+(!cue?' empty':'');node.innerHTML=`<div>${negative?'Negative':'Positive'} references <small>· ${list.length} ${list.length===1?'image':'images'}</small></div><div class="cobalt-stack-body ${cs.edit[slot]?'editing':''}"><div class="cobalt-image-slot"></div><div class="cobalt-strength"><span>Strength</span><input type="range" min="0" max="200" value="${Math.round((cue?.weight??1)*100)}" ${!cue?'disabled':''} data-image-strength="true" aria-label="${negative?'Negative':'Positive'} reference strength"></div></div><div class="cobalt-stack-pages"><button type="button" data-stack-prev ${list.length<2?'disabled':''}>&lt; Prev</button><span>${list.length?at+1:0} / ${list.length}</span><button type="button" data-stack-next ${list.length<2?'disabled':''}>Next &gt;</button></div><div class="cobalt-stack-tools"><button type="button" data-stack-add class="${negative?'cobalt-remove':'cobalt-want'}" aria-label="Add ${kind} reference images">+<span class="cobalt-picture-icon" aria-hidden="true"></span></button><button type="button" data-stack-remove ${!cue?'disabled':''}>Remove current</button>${!negative&&cue?'<select aria-label="Selected reference aspect"><option value="similarity">Similarity</option><option value="pose">Pose similarity</option><option value="subject">Subject</option><option value="style">Style</option><option value="viewpoint">Viewpoint</option><option value="composition">Composition</option><option value="color">Color</option><option value="lighting">Lighting</option></select>':''}</div>`;
  const imageSlot=node.querySelector('.cobalt-image-slot');if(cue){const img=document.createElement('img');img.src=cue.url||'/thumb?path='+encodeURIComponent(cue.path)+(cue.page?'&page='+cue.page:'');img.alt=cue.name||'Reference image';img.className='cobalt-stack-photo';img.tabIndex=0;img.setAttribute('role','button');img.setAttribute('aria-label','Preview '+(cue.name||'reference image'));img.onclick=()=>{const preview=cue.path?'/thumb?path='+encodeURIComponent(cue.path)+'&large=1':cue.url;openLightbox({kind:'image',path:cue.path,base64:cue.base64,rel:cue.name||'Reference image',preview,thumb:cue.url,open:cue.path?'/file?path='+encodeURIComponent(cue.path):undefined,reference_only:true});};img.onkeydown=e=>{if(e.key==='Enter'||e.key===' '){e.preventDefault();img.click();}};imageSlot.append(img);}else{imageSlot.className='cobalt-stack-empty';imageSlot.textContent='Add a full image';}
  const move=step=>{if(list.length>1){cs.at[slot]=(at+step+list.length)%list.length;renderStack(kind);}};imageSlot.onwheel=e=>{if(list.length<2)return;e.preventDefault();if(Date.now()-stackWheel[slot]>150){stackWheel[slot]=Date.now();move(e.deltaY>0?1:-1);}};node.querySelector('[data-stack-prev]').onclick=()=>move(-1);node.querySelector('[data-stack-next]').onclick=()=>move(1);node.querySelector('[data-stack-add]').onclick=()=>chooseImage(kind);node.querySelector('[data-stack-remove]').onclick=()=>{list.splice(at,1);cs.at[slot]=Math.max(0,at-1);renderStack(kind);syncBalance();};node.querySelector('input[type=range]').oninput=e=>{if(cue)cue.weight=Number(e.target.value)/100;e.target.setAttribute('aria-valuetext',e.target.value+' percent');};const imageGain=node.querySelector('[data-image-strength]');if(imageGain)imageGain.oninput=e=>{cue.weight=Number(e.target.value)/100;};const aspect=node.querySelector('select');if(aspect){aspect.value=cue.aspect;aspect.onchange=e=>{cue.aspect=e.target.value;refreshAspectControls();};}
  const gain=node.querySelector('.cobalt-strength'),pages=node.querySelector('.cobalt-stack-pages');
  if(cue && document.documentElement.hasAttribute('data-search-workspace')){
    gain.firstElementChild.textContent='Influence';
    const previewButton=button('Preview',()=>imageSlot.querySelector('img').click());
    const output=document.createElement('output');output.value=Math.round(cue.weight*100)+'%';
    imageGain.addEventListener('input',()=>output.value=imageGain.value+'%');
    gain.append(output);pages.append(gain,previewButton,node.querySelector('[data-stack-remove]'));
  }
  if(negative)state.negimage=cue||null;else state.image=cue||null;syncBalance();refreshAspectControls();
 }
 setImage=(file,data)=>{addImage('positive',{name:file.name,url:data,base64:data.split(',')[1],mime:file.type});return false;};setNegImage=(file,data)=>{addImage('negative',{name:file.name,url:data,base64:data.split(',')[1],mime:file.type});return false;};clearImage=()=>{cs.positive.length=0;renderStack('positive');};clearNegImage=()=>{cs.negative.length=0;renderStack('negative');};
 async function usePdfPage(record, page, trigger, message, current){
  if(!record?.pdf||trigger.disabled)return;
  const pageKey=JSON.stringify([scopeRuleKey('pdf-reference',record.path),page]);
  if(cs.positive.some(cue=>cue.pageKey===pageKey)||cs.positive.length>=12){
   message.textContent='This page is already in the stack or the stack is full.';return;
  }
  trigger.disabled=true;
  message.textContent='Preparing page reference…';
  try{
   const url=new URL(record.thumb,location.href);
   if(url.origin!==location.origin||url.pathname!=='/thumb')throw Error();
   url.searchParams.set('page',page);
   url.searchParams.set('large','1');
   url.searchParams.delete('strip');
   url.searchParams.delete('lossless');
   let blob=window.RefseekPreviews?.cachedBlob(url);
   if(!blob){
    const response=await fetch(url,{signal:AbortSignal.timeout(30000)});
    if(!response.ok)throw Error();
    blob=await response.blob();
   }
   const mime=blob.type.split(';')[0];
   if(!['image/png','image/jpeg','image/webp'].includes(mime)||!blob.size||blob.size>25*1048576)throw Error();
   const data=await readAsDataURL(blob);
   if(!current())return;
   const added=addImage('positive',{name:`${record.rel} · Page ${page}`,base64:data.split(',')[1],url:data,mime,pageKey});
   if(!added){message.textContent='This page is already in the stack or the stack is full.';return;}
   const openSearch=()=>{closeLightbox();showTab('search');filter.open=true;references.open=true;};
   if(window.RefseekNavigation)window.RefseekNavigation.visit(openSearch);
   else openSearch();
   status('PDF page added as a reference.');
   $('cobalt-positive').querySelector('.cobalt-stack-photo')?.focus();
  }catch{if(current())message.textContent='Could not prepare this page as a reference.';}
  finally{trigger.disabled=false;}
 }
 $('lb-reference').onclick=()=>{
  const record=lbRecord;
  if(record?.pdf){void usePdfPage(record,record.pdf.page,$('lb-reference'),$('lb-reader-status'),()=>lbRecord===record);return;}
  if(record?.kind==='image'){addImage('positive',{name:record.rel,path:record.path,base64:record.base64,url:record.preview||record.thumb});closeLightbox();}
 };
 $('lb-negative').onclick=()=>{if(lbRecord?.kind==='image'){addImage('negative',{name:lbRecord.rel,path:lbRecord.path,base64:lbRecord.base64,url:lbRecord.preview||lbRecord.thumb});closeLightbox();}};
 // The server owns an accepted page. Even a lost submit reply is recovered by ID.
 let receivedPage=null;
 window.RefseekSearchPage=async function(payload,signal,showStatus){
  const bytes=crypto.getRandomValues(new Uint8Array(16));
  const id=Array.from(bytes,n=>n.toString(16).padStart(2,'0')).join('');
  const url='/api/search_page/'+id,body=JSON.stringify(payload);
  const submitUrl=receivedPage?url+'?received='+receivedPage:url;
  let submit=true,accepted=false,failSince=0,delay=300;
  for(;;){
   signal.throwIfAborted();
   const attempt=AbortSignal.any([signal,AbortSignal.timeout(15000)]);
   try{
    const response=await fetch(submit?submitUrl:url,submit?{method:'POST',headers:{'Content-Type':'application/json'},body,signal:attempt}:{signal:attempt});
    const data=await response.json();
    if(response.headers.get('x-refseek-page')==='complete'){receivedPage=id;return {response,data};}
    if(response.status===202){
     accepted=true;submit=false;failSince=0;
     showStatus(data.state==='running'?'Loading your page…':'Waiting for your turn…');
    }else if(response.status===404&&!accepted&&!submit){
     submit=true;
    }else if([408,429,502,503,504].includes(response.status)){
     throw Error('Page service is busy');
    }else return {response,data};
   }catch(error){
    signal.throwIfAborted();
    // Check for the original before resending a body whose reply was lost.
    submit=false;
    if(!failSince)failSince=Date.now();
    if(Date.now()-failSince>120000)throw Error('Could not reach the page service. Try again.');
    showStatus('Checking your page again…');
   }
   await new Promise(resolve=>{const timer=setTimeout(done,delay);function done(){clearTimeout(timer);signal.removeEventListener('abort',done);resolve();}signal.addEventListener('abort',done,{once:true});if(signal.aborted)done();});
   delay=Math.min(2000,Math.round(delay*1.4));
  }
 };
 const resultBatches=new Map();
 let batchEpoch=0;
 window.clearResultBatches=()=>{resultBatches.clear();batchEpoch++;};
 window.addEventListener('pagehide',window.clearResultBatches);
 document.addEventListener('refseek-access-issue',window.clearResultBatches);
 window.resultPageSize=()=>Math.max(1,Math.min(200,Math.trunc(Number($('k').value)||24)));
 window.readResultPage=async function(mode,query,payload,queued,signal,showStatus){
  const {offset,k}=payload;
  const pages=state.resultBatches?4:1;
  const start=Math.floor(offset/(pages*k))*pages*k;
  let batch=resultBatches.get(mode);
  if(!batch||batch.query!==query||batch.start!==start||batch.k!==k||batch.ignore!==payload.ignore_useless_pages){
   const epoch=batchEpoch;
   const request=pages>1?{...payload,offset:start,batch_pages:pages}:payload;
   let response,data;
   if(queued)({response,data}=await window.RefseekSearchPage(request,signal,showStatus));
   else{
    response=await fetch('/api/search_image',{method:'POST',headers:{'Content-Type':'application/json'},signal,body:JSON.stringify(request)});
    data=await response.json();
   }
   signal.throwIfAborted();
   if(!response.ok||data.error||pages===1)return {response,data};
   if(epoch!==batchEpoch)throw Error('Library changed. Search again.');
   // Keep only metadata in this tab. Rendering a single slice starts its thumbnails.
   batch={query,start,k,ignore:payload.ignore_useless_pages,data};
   resultBatches.set(mode,batch);
  }
  const relative=offset-start;
  return {response:{ok:true},data:{...batch.data,results:batch.data.results.slice(relative,relative+k),more:relative+k<batch.data.results.length||batch.data.more}};
 };
 run=async(paginate=false)=>{
  if(!state.libraryReady)return status('The library is still loading. Wait for it to finish or use Retry loading above.');
  let submitted=paginate?resultRequest:null;
  if(!submitted){
   if(!activeOnlyPdf()&&!state.kinds.size)return status('Select at least one search file type.');
   if($('cobalt-want-draft').value.trim()){focusWantDraft();return status('Add the Want draft or clear it before searching.');}
   const general=$('q').value.trim();if(!general&&!(Number($('want-strength').value)>0&&cs.wants.some(v=>v.weight>0))&&!cs.positive.some(v=>v.weight>0)&&!cs.positive.length&&!(cs.negative_text_strength>0&&($('cobalt-remove-draft').value.trim()||cs.removes.some(v=>v.weight>0))))return status('Enter text, a negative query, or a positive reference.');
   const k=window.resultPageSize();
   const composition=plan();for(const cue of composition.positive)if(cue.aspect==='style')cue.method=({'style_current':'current','style_contrastive':'contrastive','baseline':'baseline'})[$('aspect_method').value]||'contrastive';
   submitted={q:general,not:$('cobalt-remove-draft').value.trim(),not_weight:cs.negative_text_strength,wants:[],kind:activeOnlyPdf()?['document']:[...state.kinds],k,...scopePayload(),img_weight:blendAlpha(),focus_strength:Number($('focus_strength').value)/100,combine:$('combine').value,composition};
  }
  if(paginate&&submitted.k!==window.resultPageSize())submitted={...submitted,k:window.resultPageSize()};
  const ticket=++searchSerial;if(searchController)searchController.abort();searchController=new AbortController();
  const payload={...submitted,offset:state.page*submitted.k,ignore_useless_pages:ignoreUselessPages.checked};status('Searching…');
  const queued=paginate&&state.queuedPages;
  const controller=searchController;let timedOut=false;const deadline=queued?null:setTimeout(()=>{timedOut=true;controller.abort();},130000);
  try{let response,data;
   ({response,data}=await window.readResultPage('search',submitted,payload,queued,controller.signal,status));
   if(ticket!==searchSerial)return;if(!response.ok||data.error){status(data.error||'Search failed.');return;}resultRequest=submitted;window.RefseekResultScope={scope_union:payload.scope_union,roots:payload.roots,excluded_roots:payload.excluded_roots,only_folder:payload.only_folder,included_pdfs:payload.included_pdfs,excluded_pdfs:payload.excluded_pdfs};render(data.results||[]);setLayout(layout);currentPageHasMore=!!data.more;renderPager(!!data.more);status(`${(data.results||[]).length} results · same ranking in Classic and Pinterest`);return data;}catch(e){if(ticket!==searchSerial)return;if(timedOut)status('Search timed out. Previous results were retained; try again when the server is ready.');else if(e.name!=='AbortError')status('Search failed: '+e.message);}finally{clearTimeout(deadline);}
 };
 for(const id of ['ui_results','k'])$(id).addEventListener('change',()=>{
  if(!state.libraryReady||(!resultRequest&&!$('results').classList.contains('name-lookup-results')))return;
  state.page=0;void run(true);
 });
 $('go').onclick=()=>{state.page=0;run();};$('clear').onclick=()=>{window.clearResultBatches();++searchSerial;searchController?.abort();state.page=0;currentPageHasMore=false;resultRequest=null;render([]);renderPager(false);status('');$('q').value='';cs.wants.length=0;cs.removes.length=0;cs.positive.length=0;cs.negative.length=0;$('cobalt-want-draft').value='';$('cobalt-remove-draft').value='';renderPool();renderStack('positive');renderStack('negative');};
 refreshLayoutTheme();renderPool();renderStack('positive');renderStack('negative');
 const dialog=document.createElement('dialog');dialog.id='photo-chat';dialog.setAttribute('aria-labelledby','chat-title');dialog.innerHTML=`<header class="cobalt-chat-head" id="chat-title"><span>PHOTO CHAT</span><button type="button" id="chat-close">Close</button></header><div class="cobalt-chat-history"><label for="chat-history">Conversation</label><select id="chat-history"></select><button type="button" id="chat-new">New</button></div><div class="cobalt-chat-workspace"><div id="chat-thread" class="cobalt-chat-thread" role="log" aria-label="Conversation"></div><section class="cobalt-chat-compose"><label for="chat-draft">Message <span class="hint">Ctrl + Enter to send</span></label><textarea id="chat-draft" placeholder="Ask about a photo…"></textarea><div id="chat-attachments" class="cobalt-chat-photos"></div><div class="cobalt-chat-attachment-tools"><span>Attach</span><button type="button" id="chat-reference">Reference</button><button type="button" id="chat-selected">Result / PDF page</button><button type="button" id="chat-file">Image file</button><button type="button" id="chat-paste">Paste</button></div><label class="check"><input id="chat-skip-missing" type="checkbox">Text only for unavailable old photos</label><div class="cobalt-chat-send-row"><p id="chat-status" role="status"></p><button type="button" id="chat-stop" disabled>Stop</button><button type="button" id="chat-send">Send</button></div></section></div><footer class="cobalt-chat-foot">Chat uses the host’s configured AI. Pictures are sent only on Send. The host controls settings in Desktop’s Server tab. The newest 32 messages are submitted; older history stays in this page.</footer>`;document.body.append(dialog);
 const chatPanel=document.createElement('section');chatPanel.id='chat_panel';chatPanel.className='panel';chatPanel.hidden=true;chatPanel.setAttribute('role','tabpanel');chatPanel.setAttribute('aria-labelledby','chat_tab');document.querySelector('main').append(chatPanel);chatPanel.append(dialog);tabs.push('chat');
 const draftPlaceholder=$('chat-draft').placeholder;
 const chatHistory=dialog.querySelector('.cobalt-chat-history');
 const attachTools=dialog.querySelector('.cobalt-chat-attachment-tools');
 const missingPhotos=$('chat-skip-missing').closest('label');
 const attachMenu=document.createElement('details');
 attachMenu.className='phone-chat-attach';
 const attachSummary=document.createElement('summary');
 attachSummary.textContent='+ Attach';
 const attachChoices=document.createElement('div');
 attachChoices.className='phone-chat-choices';
 attachMenu.append(attachSummary,attachChoices);
 const appHeader=document.querySelector('body > header');
 function fitChatViewport(){
   if(phone.matches && dialog.open){
     chatPanel.style.setProperty('--chat-viewport',(window.visualViewport?.height || window.innerHeight)+'px');
     chatPanel.style.setProperty('--chat-header-height',appHeader.getBoundingClientRect().height+'px');
   }
 }
 function arrangeChat(){
   $('chat-draft').placeholder=phone.matches?'Message':draftPlaceholder;
   if(phone.matches){
     chatHistory.append($('chat-close'));
     $('chat-draft').before(attachMenu);
     attachChoices.append(attachTools,missingPhotos);
     fitChatViewport();
   }else{
     attachMenu.open=false;
     attachMenu.remove();
     $('chat-title').append($('chat-close'));
     $('chat-attachments').after(attachTools,missingPhotos);
     chatPanel.style.removeProperty('--chat-viewport');
   }
 }
 attachTools.addEventListener('click',e=>{
   if(attachMenu.open && e.target.closest('button')){
     attachMenu.open=false;
     if(e.target.id!=='chat-paste')attachSummary.focus();
   }
 });
 document.addEventListener('pointerdown',e=>{
   if(attachMenu.open && !attachMenu.contains(e.target))attachMenu.open=false;
 });
 attachMenu.addEventListener('keydown',e=>{
   if(e.key==='Escape' && attachMenu.open){e.preventDefault();e.stopPropagation();attachMenu.open=false;attachSummary.focus();}
 });
 dialog.addEventListener('close',()=>{attachMenu.open=false;});
 phone.addEventListener('change',arrangeChat);arrangeChat();
 new ResizeObserver(fitChatViewport).observe(appHeader);
 window.visualViewport?.addEventListener('resize',fitChatViewport);
 const workspaceTab=showTab;showTab=(name,focus=false)=>{workspaceTab(name,focus);if(selectedTab==='chat'){const opening=!dialog.open;if(opening){dialog.show();fitChatViewport();queueMicrotask(()=>refreshChat());}renderChat();}else if(dialog.open)dialog.close();};
 const chat={conversations:[{title:'New conversation',messages:[]}],active:0,attachments:[],job:null,poll:null,selection:'',editing:null,key:null};
 function current(){return chat.conversations[chat.active];}
 function saveChat(){if(!chat.key||document.documentElement.dataset.server==='public')return;const safe=chat.conversations.map(c=>({...c,messages:c.messages.map(m=>({...m,attachments:(m.attachments||[]).map(a=>a.data_url?{name:a.name,missing:true}:a)}))}));try{localStorage.setItem(chat.key,JSON.stringify({conversations:safe,active:chat.active}));}catch{}}
 function note(text){$('chat-status').textContent=text;}
 function button(text,fn){const b=document.createElement('button');b.type='button';b.textContent=text;b.onclick=fn;return b;}
 function photos(node,items,removable=false){node.replaceChildren();items.forEach((a,i)=>{const figure=document.createElement('figure');if(a.data_url||a.path){const img=document.createElement('img');img.src=a.data_url||'/thumb?path='+encodeURIComponent(a.path)+(a.page?'&page='+a.page:'');img.alt=a.name||'Chat attachment';figure.append(img);}const caption=document.createElement('figcaption');caption.textContent=(a.name||'Photo')+(a.missing?' · unavailable after restart':'');figure.append(caption);if(removable)figure.append(button('Remove',()=>{chat.attachments.splice(i,1);renderAttachments();}));node.append(figure);});}
 function renderAttachments(){photos($('chat-attachments'),chat.attachments,true);}
 function renderChat(){
  const list=$('chat-history');list.replaceChildren();chat.conversations.forEach((c,i)=>{const option=document.createElement('option');option.value=i;option.textContent=c.title;option.selected=i===chat.active;list.append(option);});list.disabled=!!chat.job;
  chat.selection='';const formatBudget={left:4096};const thread=$('chat-thread'),oldScroll=thread.scrollTop,atEnd=thread.scrollHeight-thread.clientHeight-oldScroll<48;thread.replaceChildren();if(!current().messages.length){const empty=document.createElement('div');empty.className='cobalt-chat-empty';empty.innerHTML='<div class="phone-chat-welcome"><img src="/ui-assets/mascot.png" alt="" width="40" height="48"><strong>Ask about an image</strong><p>Tap + Attach to add a photo, reference, or PDF page.</p></div><strong>A place to work with your images.</strong><p>Attach a reference, a search result or a PDF page, then ask a question.</p><p>Select part of a final answer to add it to Want.</p>';thread.append(empty);}current().messages.forEach((m,index)=>{const box=document.createElement('article');box.className='cobalt-message '+m.role;const label=document.createElement('div');label.className='cobalt-message-role';label.textContent=m.role==='assistant'?'Assistant':'You';box.append(label);if(m.attachments?.length){const attached=document.createElement('div');attached.className='cobalt-chat-photos';photos(attached,m.attachments);box.append(attached);}const reply=m.role==='assistant'?(m.replies||[])[m.version||0]:null;if(reply?.reasoning){const details=document.createElement('details');const summary=document.createElement('summary');summary.textContent='Reasoning · not searchable';const text=document.createElement('div');text.className='cobalt-reasoning';text.style.userSelect='none';text.textContent=reply.reasoning;details.append(summary,text);box.append(details);}
   if(m.role==='assistant'){const text=RefseekChatFormat.render(reply?.text||'',formatBudget);text.onkeydown=RefseekChatFormat.keyboard;box.append(text);}else{const text=document.createElement('p');text.textContent=m.text;box.append(text);}
   const tools=document.createElement('div');tools.className='cobalt-message-actions';if(m.role==='assistant'){const retry=button('Retry',()=>sendChat(index));retry.disabled=!!chat.job;tools.append(retry);if(m.replies.length>1){tools.append(button('< Answer',()=>{m.version=Math.max(0,(m.version||0)-1);chat.selection='';renderChat();saveChat();}),document.createTextNode((m.version+1)+' / '+m.replies.length),button('Answer >',()=>{m.version=Math.min(m.replies.length-1,(m.version||0)+1);chat.selection='';renderChat();saveChat();}));}const add=button('Add selection to Want',()=>{if(!chat.selection||chat.job)return;if(cs.wants.length>=20)return note('Want pool is full. Remove a tag first.');cs.wants.push({text:chat.selection,weight:1});chat.selection='';renderPool();dialog.close();showTab('search');focusWantDraft();status('Added to Want · Search has not run.');});add.dataset.selectionWant='';add.disabled=true;tools.append(add);}
   tools.append(button('Copy',()=>navigator.clipboard?.writeText(reply?.text||m.text||'')),button('Edit',()=>{if(chat.job)return;chat.editing=index;$('chat-draft').value=reply?.text||m.text||'';chat.attachments=[...(m.attachments||[])];renderAttachments();note('Editing message. Save retains previous answers; Retry generates another version.');}));box.append(tools);thread.append(box);
  });for(const text of thread.querySelectorAll('textarea')){text.style.height='auto';text.style.height=Math.max(64,text.scrollHeight+2)+'px';}thread.scrollTop=atEnd?thread.scrollHeight:oldScroll;$('chat-send').disabled=!!chat.job;$('chat-stop').disabled=!chat.job;$('chat-new').disabled=!!chat.job;$('chat-send').textContent=chat.editing===null?'Send':'Save edit';
 }
 document.addEventListener('selectionchange',()=>{chat.selection='';for(const add of $('chat-thread').querySelectorAll('[data-selection-want]'))add.disabled=true;const selection=window.getSelection();if(chat.job||!selection?.rangeCount)return;const range=selection.getRangeAt(0),node=range.startContainer.nodeType===Node.ELEMENT_NODE?range.startContainer:range.startContainer.parentElement,answer=node?.closest('.cobalt-final-answer');if(!answer||!$('chat-thread').contains(answer)||!answer.contains(range.endContainer))return;const value=selection.toString();if(!value.trim())return;chat.selection=value;const add=answer.closest('.cobalt-message').querySelector('[data-selection-want]');if(add)add.disabled=false;});
 $('chat-history').onchange=()=>{if(chat.job)return;chat.active=Number($('chat-history').value);chat.editing=null;chat.selection='';chat.attachments=[];$('chat-draft').value='';renderChat();renderAttachments();saveChat();};
 new ResizeObserver(()=>{for(const text of $('chat-thread').querySelectorAll('textarea')){text.style.height='auto';text.style.height=Math.max(64,text.scrollHeight+2)+'px';}}).observe($('chat-thread'));
 async function verifyChatIdentity(){if(document.documentElement.dataset.server!=='public')return true;const response=await fetch('/api/chat/status'),data=await response.json();if(!response.ok||!data.history_key)throw Error('Chat session unavailable. Refresh and sign in again.');const key='refseek-chat-v1:'+data.history_key;if(chat.key&&chat.key!==key){clearTimeout(chat.poll);chat.job=null;chat.conversations=[{title:'New conversation',messages:[]}];chat.active=0;chat.attachments=[];chat.selection='';chat.editing=null;$('chat-draft').value='';renderChat();renderAttachments();location.reload();return false;}chat.key=key;return true;}
 window.addEventListener('focus',()=>{if(chat.key)verifyChatIdentity().catch(e=>note(e.message));});
 document.addEventListener('visibilitychange',()=>{if(!document.hidden&&chat.key)verifyChatIdentity().catch(e=>note(e.message));});
 async function openChat(){const alreadyOpen=dialog.open;showTab('chat');if(alreadyOpen)await refreshChat();}
 async function refreshChat(){try{const r=await fetch('/api/chat/status'),data=await r.json();const key='refseek-chat-v1:'+data.history_key;if(chat.key&&chat.key!==key){await verifyChatIdentity();return;}if(!chat.key&&data.history_key){chat.key=key;try{const saved=document.documentElement.dataset.server==='public'?null:JSON.parse(localStorage.getItem(key)||'null');if(saved?.conversations?.length){chat.conversations=saved.conversations;chat.active=Math.min(saved.active||0,chat.conversations.length-1);}}catch{}}if(!r.ok)throw Error('Chat unavailable.');note(data.configured?'Attachments are sent only on Send.':phone.matches?'AI chat is off. Ask the host to enable it.':'Ask the host to enable AI chat in Desktop’s Server tab.');}catch{note('Chat unavailable. Ask the host to check Desktop Server 2.2.14 or newer.');}renderChat();}
 $('ui_show_ad').addEventListener('change',()=>{ad.hidden=!$('ui_show_ad').checked;});
 $('cobalt-open-chat').onclick=openChat;$('cobalt-dismiss-ad').onclick=()=>{$('cobalt-dismiss-ad').closest('.cobalt-chat-ad').hidden=true;$('ui_show_ad').checked=false;applyAppearance(true);composer.classList.add('cobalt-ad-dismissed');queueMasonry();};$('chat-close').onclick=()=>showTab('search');$('chat-new').onclick=()=>{if(chat.job)return;chat.conversations.push({title:'New conversation',messages:[]});chat.active=chat.conversations.length-1;chat.attachments=[];chat.editing=null;$('chat-draft').value='';renderChat();renderAttachments();saveChat();};
 function wireAttachment(a){if(a.missing){if(!$('chat-skip-missing').checked)throw Error('An old photo is unavailable. Reattach it or explicitly choose text only.');return null;}return a.path?{type:'image',path:a.path,page:a.page||null}:{type:'image',data_url:a.data_url};}
 async function sendChat(retry=null){try{if(!await verifyChatIdentity())return;}catch(e){note(e.message);return;}if(chat.job)return;if(retry===null&&chat.editing!==null){const m=current().messages[chat.editing];if(m.role==='assistant'){m.replies.push({text:$('chat-draft').value,reasoning:(m.replies[m.version]||{}).reasoning||'',finish:'edited'});m.version=m.replies.length-1;}else{m.text=$('chat-draft').value;m.attachments=[...chat.attachments];}chat.editing=null;chat.attachments=[];$('chat-draft').value='';renderChat();renderAttachments();saveChat();return;}
  let rows=retry===null?[...current().messages,{role:'user',text:$('chat-draft').value,attachments:[...chat.attachments]}]:current().messages.slice(0,retry);if(retry===null&&!rows.at(-1).text.trim()&&!rows.at(-1).attachments.length)return;
  let messages;try{messages=rows.map(m=>({role:m.role,text:m.role==='assistant'?(m.replies[m.version]||{}).text||'':m.text,attachments:(m.attachments||[]).map(wireAttachment).filter(Boolean)}));}catch(e){note(e.message);return;}
  try{const r=await fetch('/api/chat/send',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({messages:messages.slice(-32)})}),data=await r.json();if(!r.ok||data.error)throw Error(data.error||'Chat request failed.');const c=current();let answer;if(retry===null){if(!c.messages.length)c.title=rows.at(-1).text.slice(0,45)||'Photo conversation';c.messages.push(rows.at(-1));answer={role:'assistant',replies:[{text:'',reasoning:''}],version:0};c.messages.push(answer);$('chat-draft').value='';chat.attachments=[];}else{answer=c.messages[retry];answer.replies.push({text:'',reasoning:''});answer.version=answer.replies.length-1;}chat.job=data.id;chat.selection='';renderChat();renderAttachments();note('Receiving reply…');
   const poll=async()=>{try{const response=await fetch('/api/chat/job?id='+encodeURIComponent(chat.job)),snapshot=await response.json();if(!response.ok)throw Error(snapshot.error||'Chat request unavailable.');Object.assign(answer.replies[answer.version],{text:snapshot.text||'',reasoning:snapshot.reasoning||'',finish:snapshot.finish,stopped:snapshot.stopped});renderChat();if(snapshot.done){chat.job=null;renderChat();saveChat();note(snapshot.error||(snapshot.stopped?'Reply stopped.':snapshot.omitted?`${snapshot.omitted} older turns omitted from this request; saved history retained.`:'Reply complete.'));return;}chat.poll=setTimeout(poll,160);}catch(e){chat.job=null;renderChat();saveChat();note(e.message);}};poll();
  }catch(e){note(e.message);}
 }
 $('chat-send').onclick=()=>sendChat();$('chat-stop').onclick=async()=>{if(chat.job)await fetch('/api/chat/stop',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({id:chat.job})});};$('chat-draft').onkeydown=e=>{if(e.ctrlKey&&e.key==='Enter'){e.preventDefault();sendChat();}};
 function attachReference(cue){if(!cue)return note('Choose a reference or result first.');if(chat.attachments.length>=12)return note('Maximum 12 photos per message.');chat.attachments.push(cue.path?{path:cue.path,page:cue.page,name:cue.name||'Library reference'}:{data_url:cue.url||'data:image/png;base64,'+cue.base64,name:cue.name||'Photo'});renderAttachments();}
 $('chat-reference').onclick=()=>attachReference(cs.positive[cs.at[0]]);$('chat-selected').onclick=()=>{const record=lbRecord||lastPreviewRecord;attachReference(record&&(record.kind==='image'||record.pdf)?{path:record.path,page:record.pdf?.page,name:record.rel,url:record.preview,base64:record.base64}:null);};$('chat-file').onclick=()=>{const input=document.createElement('input');input.type='file';input.accept='image/png,image/jpeg,image/webp';input.multiple=true;input.onchange=async()=>{for(const file of input.files){if(file.size>25*1048576){note('Photo exceeds 25 MiB.');continue;}attachReference({url:await readAsDataURL(file),name:file.name});}};input.click();};$('chat-paste').onclick=()=>{$('chat-draft').focus();note(matchMedia('(max-width:640px)').matches?'Touch and hold the message field, then choose Paste to attach a copied photo.':'Press Ctrl+V to paste a photo into this conversation.');};
 document.addEventListener('paste',async e=>{if(!dialog.open)return;const file=Array.from(e.clipboardData?.items||[]).find(v=>v.type.startsWith('image/'))?.getAsFile();if(!file)return;e.preventDefault();e.stopImmediatePropagation();if(file.size>25*1048576)return note('Photo exceeds 25 MiB.');attachReference({url:await readAsDataURL(file),name:'Pasted photo'});},true);
 const chatResult=document.createElement('button');chatResult.type='button';chatResult.textContent='Chat about this';chatResult.onclick=()=>{if(lbRecord)attachReference({path:lbRecord.path,page:lbRecord.pdf?.page,name:lbRecord.rel,url:lbRecord.preview,base64:lbRecord.base64});closeLightbox();openChat();};$('lb-reference').after(chatResult);
 // Paint content images above the CRT in their existing native DOM surfaces.
 // The mascot/logo are interface artwork and deliberately stay underneath.
 const glass=document.createElement('div');glass.className='cobalt-crt';glass.setAttribute('aria-hidden','true');document.body.append(glass);
 // Each opaque foreground surface owns its glass. Photos rise only inside
 // that surface; they cannot escape over the sticky header or result viewer.
 for(const surface of [document.querySelector('body>header'),dialog,$('lightbox')]){
  const local=glass.cloneNode();surface.append(local);
 }
 const crtKey=()=>appearanceKey+({
   'cobalt-gelatin':'-gelatin-crt','pixel-sidebar':'-pixel-sidebar-crt'
 }[document.documentElement.dataset.themePreset] || '-crt');
 function readCRT(){
   try{const saved=localStorage.getItem(crtKey());if(saved!==null)return saved==='true';}catch{}
   return !isSidebar();
 }
 let crtEnabled=readCRT();
 const crtSwitch=document.createElement('button');crtSwitch.type='button';crtSwitch.id='crt-toggle';crtSwitch.setAttribute('role','switch');crtSwitch.setAttribute('aria-label','CRT filter');crtSwitch.title='Turn the CRT filter on or off';
 crtSwitch.innerHTML='<span>CRT</span><span class="crt-rocker" aria-hidden="true"><span class="crt-state"></span><span class="crt-thumb"></span></span>';
 const nav=document.querySelector('.navtabs'),navigation=document.createElement('div');navigation.className='cobalt-navigation';nav.before(navigation);
 const headerChat=button('Photo chat',openChat);headerChat.id='chat_tab';headerChat.setAttribute('role','tab');headerChat.setAttribute('aria-controls','chat_panel');headerChat.setAttribute('aria-selected','false');nav.append(headerChat);navigation.append(nav);headerChat.onkeydown=e=>{if(['ArrowLeft','ArrowRight','Home','End'].includes(e.key)){e.preventDefault();const i=tabs.indexOf('chat'),next=e.key==='Home'?0:e.key==='End'?tabs.length-1:(i+tabs.length+(e.key==='ArrowLeft'?-1:1))%tabs.length;showTab(tabs[next],true);}};
 if(role){
   const user=document.querySelector('meta[name="refseek-username"]')?.content;
   const accountRole=document.querySelector('meta[name="refseek-account-role"]')?.content;
   $('signed-in-account').textContent=user?`Signed in as ${user}${accountRole?' · '+accountRole:''}`:'Signed in';
 }
 navigation.append(crtSwitch,ad);
 const phoneSettings=document.createElement('div');
 phoneSettings.className='phone-session-info';
 $('settings_panel').append(phoneSettings);
 const secondary=[document.querySelector('body>header .tools'),$('sub')].filter(Boolean).map(node=>{
   const marker=document.createComment('desktop header control');
   node.before(marker);
   return {node,marker};
 });
 for(const tab of nav.querySelectorAll('[role=tab]')){tab.setAttribute('aria-label',tab.textContent);tab.dataset.phoneLabel=({search_tab:'Search',map_tab:'Map',library_tab:'Library',settings_tab:'Settings',chat_tab:'Chat'})[tab.id]||tab.textContent;}
 const headerTitle=document.querySelector('body>header h1'),phoneTitleBar=document.createElement('div');
 phoneTitleBar.className='phone-title-bar';
 function phoneHeader(){
   if(phone.matches){
     if(!phoneTitleBar.isConnected)headerTitle.before(phoneTitleBar);
     phoneTitleBar.append(headerTitle,ad);
     for(const {node} of secondary)phoneSettings.append(node);
   }else{
     if(phoneTitleBar.isConnected)phoneTitleBar.replaceWith(headerTitle);
     navigation.append(ad);
     for(const {node,marker} of secondary)marker.after(node);
   }
   queueMasonry();
 }
 phone.addEventListener('change',phoneHeader);phoneHeader();
 $('lb-pdf-prev').setAttribute('aria-label',$('lb-pdf-prev').textContent);$('lb-pdf-next').setAttribute('aria-label',$('lb-pdf-next').textContent);
 const phoneBar=document.createElement('div');phoneBar.className='phone-viewer-bar';const phoneTitle=document.createElement('span');phoneTitle.id='phone-viewer-title';phoneTitle.textContent='Preview';const phoneClose=button('Close',()=>closeLightbox());phoneClose.setAttribute('aria-label','Close preview');phoneBar.append(phoneTitle,phoneClose,glass.cloneNode());$('lb-box').prepend(phoneBar);
 const phoneSettingsHint=document.createElement('p');phoneSettingsHint.className='phone-settings-hint hint';phoneSettingsHint.textContent='Phone layouts use compact image columns. UI scale, card width and thumbnail height apply to the desktop layout; text size and theme apply here.';$('ui_zoom').closest('label')?.before(phoneSettingsHint);
 if(document.documentElement.dataset.server==='public'){
  const access=document.createElement('section');access.id='server-folder-access';access.className='cobalt-access-help';access.setAttribute('role','status');
  access.innerHTML='<strong>Your account needs folder access</strong><p>Signing in succeeded. Owner accounts also need explicit folder grants before they can search.</p><details><summary>How to enable access in Desktop</summary><ol><li>Server → Shared folders: choose folders, or Allow all folders.</li><li>Accounts → Existing accounts → Edit your account → Folder grants: choose folders, or Allow all folders, then Save changes.</li><li>Save/Start the server settings if shared folders changed, then sign in again.</li></ol><p>Account administration stays in Desktop.</p></details>';
  document.querySelector('main').prepend(access);
  const updateAccess=()=>{access.hidden=!(window.RefseekAccessIssue||document.querySelector('meta[name="refseek-needs-folders"]')?.content==='true');};
  document.addEventListener('refseek-access-issue',updateAccess);updateAccess();
 }
 function refreshCRT(){document.documentElement.dataset.crt=crtEnabled?'on':'off';crtSwitch.setAttribute('aria-checked',String(crtEnabled));crtSwitch.querySelector('.crt-state').textContent=crtEnabled?'ON':'OFF';}
 function restoreCRT(){crtEnabled=readCRT();refreshCRT();}
 crtSwitch.addEventListener('click',()=>{crtEnabled=!crtEnabled;try{localStorage.setItem(crtKey(),String(crtEnabled));}catch{}refreshCRT();});
 $('ui_layout_theme').addEventListener('change',restoreCRT);phone.addEventListener('change',restoreCRT);refreshCRT();
 window.CobaltSearch={state:cs,plan,addImage,addTag,usePdfPage,openChat,chat,refreshCRT,refreshLayout:queueMasonry};
})();

/* Bounded preview loading and scroll-driven discovery in the result viewer. */
(()=>{
 'use strict';
 const $=id=>document.getElementById(id),active=new Set(),pending=[],jobs=new WeakMap(),urls=new WeakMap();
 const cached=new Map();let cachedBytes=0;
 function cacheKey(url){
  const key=new URL(url,location.href);
  if(key.pathname==='/thumb'){
   if(!key.searchParams.has('page'))key.searchParams.delete('large');
   key.searchParams.delete('_retry');key.searchParams.sort();
  }
  return key.href;
 }
 function remember(key,blob){if(cached.has(key)){cachedBytes-=cached.get(key).size;cached.delete(key);}while(cached.size>=96||cachedBytes+blob.size>16*1048576){const oldest=cached.keys().next().value;if(oldest===undefined)break;cachedBytes-=cached.get(oldest).size;cached.delete(oldest);}if(blob.size<=16*1048576){cached.set(key,blob);cachedBytes+=blob.size;}}
 const pause=(ms,signal)=>new Promise((resolve,reject)=>{const timer=setTimeout(done,ms);function done(){signal.removeEventListener('abort',stop);resolve();}function stop(){clearTimeout(timer);reject(new DOMException('Cancelled','AbortError'));}signal.addEventListener('abort',stop,{once:true});});
 function pump(){
  for(const urgent of [true,false,false,false]){
   const limit=urgent?1:3;
   if([...active].filter(j=>j.urgent===urgent).length>=limit)continue;
   const at=pending.findIndex(j=>j.urgent===urgent&&j.img.isConnected);if(at<0)continue;
   const job=pending.splice(at,1)[0];active.add(job);runPreview(job).finally(()=>{active.delete(job);if(jobs.get(job.img)===job)jobs.delete(job.img);pump();});
  }
 }
 async function runPreview(job){
  const {img,url,controller}=job,signal=controller.signal;let timedOut=false;
  const deadline=setTimeout(()=>{timedOut=true;controller.abort();},70000);
  try{
   const key=cacheKey(url);let blob=cached.get(key);
   if(!blob){
    let response;
    for(let attempt=0;attempt<4;attempt++){
     response=await fetch(url,{signal});
     if(![429,503].includes(response.status)||attempt===3)break;
     await response.body?.cancel();await pause(500*2**attempt,signal);
    }
    if(!response.ok)throw Error(response.status===503?'Previews are busy. Retry shortly.':'Preview unavailable. Retry.');
    const maxBytes=(job.animated?64:32)*1048576;
    if(Number(response.headers.get('content-length'))>maxBytes){await response.body?.cancel();throw Error('Preview exceeds the size limit.');}
    blob=await response.blob();if(blob.size>maxBytes||!blob.type.startsWith('image/'))throw Error('Preview unavailable. Retry.');
    // A retried blank PDF page is delivered as PNG and stays out of the session cache.
    if(!signal.aborted && !(blob.type==='image/png' && new URL(key).searchParams.has('page')))remember(key,blob);
   }else{remember(key,blob);}
   if(signal.aborted||!img.isConnected||jobs.get(img)!==job)return;
   const next=URL.createObjectURL(blob),decoded=new Image();decoded.decoding='async';decoded.src=next;
   try{await decoded.decode();}catch(error){URL.revokeObjectURL(next);if(cached.has(key)){cachedBytes-=cached.get(key).size;cached.delete(key);}throw error;}
   if(signal.aborted||!img.isConnected||jobs.get(img)!==job){URL.revokeObjectURL(next);return;}
   const old=urls.get(img);urls.set(img,next);img.decoding='async';img.src=next;if(old)URL.revokeObjectURL(old);
   img.closest('.thumb')?.classList.remove('thumb-unavailable');img.removeAttribute('aria-busy');
  }catch(error){
   if(jobs.get(img)!==job||!img.isConnected)return;
   if(error.name==='AbortError'&&!timedOut)return;
   img.removeAttribute('aria-busy');
   if(job.failure)job.failure(timedOut?'Preview is taking too long. Retry.':error.message);
   else img.onerror?.(new Event('error'));
  }finally{clearTimeout(deadline);}
 }
 function load(img,url,urgent=false,failure=null,animated=false){
  jobs.get(img)?.controller.abort();for(let n=pending.length-1;n>=0;n--)if(pending[n].img===img)pending.splice(n,1);
  const job={img,url,urgent,failure,animated,controller:new AbortController()};jobs.set(img,job);img.setAttribute('aria-busy','true');pending.push(job);pump();
 }
 const visibility=new IntersectionObserver(entries=>{for(const e of entries){const img=e.target,job=jobs.get(img);if(e.isIntersecting){const url=img.dataset.previewSrc;if(url&&!job&&(!img.src.startsWith('blob:')||!img.naturalWidth))load(img,url);}else if(job&&!job.urgent){job.controller.abort();jobs.delete(img);for(let n=pending.length-1;n>=0;n--)if(pending[n]===job)pending.splice(n,1);}}},{rootMargin:'160px'});
 function observe(img){visibility.observe(img);}
 const renderResults=render;render=items=>{renderResults(items);for(const img of $('results').querySelectorAll('img[data-preview-src]'))observe(img);};
 new MutationObserver(records=>{
  for(const job of active)if(!job.img.isConnected)job.controller.abort();
  for(let n=pending.length-1;n>=0;n--)if(!pending[n].img.isConnected){jobs.delete(pending[n].img);pending.splice(n,1);}
  for(const record of records)for(const node of record.removedNodes)if(node.nodeType===1){for(const img of [node,...node.querySelectorAll('img')]){const url=urls.get(img);if(url&&!img.isConnected){URL.revokeObjectURL(url);urls.delete(img);visibility.unobserve(img);}}}
 }).observe(document.body,{childList:true,subtree:true});
 window.RefseekPreviews={observe,load,cachedBlob:url=>cached.get(cacheKey(url))};

 // CSS compositing keeps photos above their surface's glass. No image-shaped
 // masks, layout reads or scroll/resize bookkeeping are needed.

 const baseOpen=openLightbox,baseClose=closeLightbox,box=$('lb-box');
 const section=document.createElement('section');section.id='cobalt-related';box.querySelector('figcaption').append(section);
 const previewStatus=document.createElement('p');previewStatus.className='hint';previewStatus.setAttribute('role','status');$('lb-stage').after(previewStatus);
 let current=null,trail=[],controller=null,ticket=0;
 function stop(){
  ++ticket;controller?.abort();controller=null;
  const img=$('lb-img');jobs.get(img)?.controller.abort();
  const url=urls.get(img);if(url){URL.revokeObjectURL(url);urls.delete(img);}
 }
 function make(record){return{record,items:[],offset:0,more:true,started:false,busy:false,scroll:0,scope:structuredClone(window.RefseekResultScope||scopePayload())};}
 function draw(){
  const existing=new Map([...section.querySelectorAll('.cobalt-related button')].map(node=>[node.dataset.path,node]));
  section.replaceChildren();if(!current)return;
  const title=document.createElement('h3');title.textContent='More like this';section.append(title);
  if(trail.length){const back=document.createElement('button');back.type='button';back.textContent='Back one image';back.onclick=()=>display(trail.pop(),true);section.append(back);}
  const grid=document.createElement('div');grid.className='cobalt-related';section.append(grid);
  for(const hit of current.items){if(existing.has(hit.path)){grid.append(existing.get(hit.path));continue;}const button=document.createElement('button');button.dataset.path=hit.path;button.type='button';button.setAttribute('aria-label','Open related image '+(hit.rel||''));const img=document.createElement('img');img.alt=hit.rel||'Related image';img.dataset.previewSrc=hit.thumb;button.append(img);button.onclick=()=>{current.scroll=box.scrollTop;trail.push(current);if(trail.length>32)trail.shift();display(make(hit),false);};grid.append(button);observe(img);}
  const message=document.createElement('p');message.className='hint';message.setAttribute('role','status');message.textContent=current.busy?'Loading similar images…':!current.started?'Scroll down to find similar images.':!current.more?(current.items.length?'No more similar images.':'No similar images found.'):'Scroll down for more.';section.append(message);
 }
 async function more(){
  if(!current||current.busy||!current.more)return;
  const view=current,id=++ticket;view.started=true;view.busy=true;draw();const requestController=new AbortController();controller=requestController;const signal=requestController.signal;const deadline=setTimeout(()=>requestController.abort(),130000);
  try{
   let response;
   const payload={q:'',kind:['image'],k:12,offset:view.offset,...view.scope,ignore_useless_pages:ignoreUselessPages.checked,img_weight:1,focus_strength:0,composition:{wants:[],removes:[],positive:[{path:view.record.path,weight:1,aspect:'similarity',method:'contrastive'}],negative:[],positive_strength:1,negative_strength:0,negative_text_strength:0}};
   for(let attempt=0;attempt<4;attempt++){response=await fetch('/api/search_image',{method:'POST',headers:{'Content-Type':'application/json'},signal,body:JSON.stringify(payload)});if(![429,503].includes(response.status)||attempt===3)break;await response.body?.cancel();await pause(500*2**attempt,signal);}
   const data=await response.json();if(id!==ticket||current!==view)return;if(!response.ok||data.error)throw Error(data.error||'Similar images unavailable.');
   const hits=data.results||[],seen=new Set([view.record.path,...view.items.map(r=>r.path)]);view.offset+=hits.length;view.more=!!data.more&&hits.length>0;
   for(const hit of hits)if(hit.kind==='image'&&!seen.has(hit.path)){seen.add(hit.path);view.items.push(hit);}
   view.busy=false;draw();
  }catch(error){if(id!==ticket||current!==view)return;view.busy=false;draw();const retry=document.createElement('button');retry.type='button';retry.textContent='Retry similar images';retry.onclick=more;section.append(document.createTextNode(error.name==='AbortError'?'Loading timed out. ':error.message+' '),retry);}
  finally{clearTimeout(deadline);}
 }
 function display(view,restore){
  stop();current=view;current.busy=false;
  const record=view.record,ready=record.preview?.startsWith('data:')?record.preview:null;
  baseOpen({...record,preview:ready||'data:image/gif;base64,R0lGODlhAQABAAD/ACwAAAAAAQABAAACADs='},view.trigger);lbRecord=record;lastPreviewRecord=record;const phoneTitle=$('phone-viewer-title');if(phoneTitle)phoneTitle.textContent=record.pdf?'PDF preview':'Image preview';previewStatus.replaceChildren();
  $('lb-open').disabled=!lbUrl;
  const img=$('lb-img');
  if(!ready&&(record.kind==='image'||record.pdf)){
   const animated=record.kind==='image'&&/\.gif$/i.test(record.path||'');
   const poster=record.preview||record.thumb;
   const url=animated?'/file?'+new URLSearchParams({path:record.path,view:'1'}):poster;
   let fallback=false;
   const start=()=>{
    fallback=false;
    previewStatus.textContent=animated?'Loading GIF…':'Loading preview…';
    if(url)load(img,url,true,message=>{
     fallback=animated;
     previewStatus.replaceChildren(document.createTextNode((animated?'GIF animation unavailable.':message)+' '));
     const retry=document.createElement('button');retry.type='button';retry.textContent=animated?'Retry GIF':'Retry preview';
     retry.onclick=start;previewStatus.append(retry);
     if(animated&&poster)load(img,poster,true,()=>{});
    },animated);
   };
   img.onload=()=>{if(!fallback&&img.src.startsWith('blob:'))previewStatus.textContent='';};
   start();
  }
  const eligible=record.kind==='image'&&record.path&&!record.reference_only;
  section.hidden=!eligible;if(eligible)draw();else section.replaceChildren();
  if(record.reference_only){$('lb-prev').disabled=true;$('lb-next').disabled=true;$('lb-meta').textContent='Reference image';}
  box.scrollTop=restore?view.scroll:0;
 }
 openLightbox=(record,trigger)=>{trail=[];display({...make(record),trigger},false);};
 window.RefseekRelatedUselessChanged=keep=>{
  ++ticket;controller?.abort();controller=null;
  for(const view of [...trail,...(current?[current]:[])]){
   view.items=keep ? view.items.filter(keep) : [];
   view.offset=0;view.busy=false;view.started=false;view.more=true;
  }
  if(current&&current.record.kind==='image')draw();
 };
 closeLightbox=()=>{stop();current=null;trail=[];baseClose();previewStatus.replaceChildren();section.replaceChildren();};
 // Only a real scroll in the result viewer initiates discovery; opening does not.
 box.addEventListener('scroll',()=>{if(current&&!current.record.reference_only&&current.record.kind==='image'&&current.record.path&&box.scrollTop>0&&box.scrollTop+box.clientHeight>=box.scrollHeight-180)more();},{passive:true});
 // Existing handlers captured the old function before the viewer extension.
 $('lb-close').onclick=()=>closeLightbox();$('lb-back').onclick=()=>closeLightbox();
})();
// Numeric values for every native range, including dynamically rendered references.
(()=>{'use strict';
 const box=document.createElement('div');box.className='slider-value-box';box.hidden=true;box.setAttribute('role','group');
 const number=document.createElement('input');number.type='number';number.inputMode='decimal';number.setAttribute('aria-label','Slider value');
 const unit=document.createElement('span');box.append(number,unit);document.body.append(box);
 let active=null,editing=false,start='',down=null,lastDown=null,hideTimer;
 const numericRange=element=>element.matches?.('input[type=range]:not([data-no-value-popup])');
 const name=input=>input.getAttribute('aria-label')||document.querySelector('label[for="'+input.id+'"]')?.textContent.trim()||input.closest('label')?.childNodes[0]?.textContent.trim()||'Slider';
 const suffix=input=>['ui_cards','ui_thumbs'].includes(input.id)?' px':input.id==='ui_text'?'':'%';
 function place(){
   if(!active?.isConnected){hide();return;}
   const slider=active.getBoundingClientRect(),inset=8;
   if(phoneAppearance.matches){
     const width=Math.min(170,innerWidth-16);
     box.style.width=width+'px';
     box.style.left=Math.max(inset,Math.min(innerWidth-width-inset,slider.left+slider.width/2-width/2))+'px';
     box.style.top=Math.max(inset,Math.min(innerHeight-60,slider.top>=50?slider.top-46:slider.bottom))+'px';
     return;
   }
   const viewportWidth=document.documentElement.clientWidth,viewportHeight=document.documentElement.clientHeight;
   box.style.width=Math.min(170,viewportWidth-2*inset)+'px';
   const {width,height}=box.getBoundingClientRect();
   const gap=8,above=slider.top-height-gap,below=slider.bottom+gap;
   let left=slider.left+(slider.width-width)/2,top=above;
   if(above<inset){
     top=below;
     if(below+height>viewportHeight-inset){
       const toRight=slider.right+gap,toLeft=slider.left-width-gap;
       if(toRight+width<=viewportWidth-inset || toLeft>=inset){
         left=toRight+width<=viewportWidth-inset?toRight:toLeft;
         top=slider.top+(slider.height-height)/2;
       }else if(!editing){
         hide();
         return;
       }
     }
   }
   box.style.left=Math.max(inset,Math.min(viewportWidth-width-inset,left))+'px';
   box.style.top=Math.max(inset,Math.min(viewportHeight-height-inset,top))+'px';
 }
 function hide(){clearTimeout(hideTimer);box.hidden=true;active=null;editing=false;down=null;}
 function show(input){if(input.disabled||editing&&input!==active)return;clearTimeout(hideTimer);active=input;number.min=input.min;number.max=input.max;number.step=input.step||'1';number.value=input.value;number.readOnly=!editing;number.setAttribute('aria-label',name(input)+' value');unit.textContent=suffix(input);box.hidden=false;place();}
 function edit(input){if(!input||input.disabled)return;active=input;start=input.value;editing=true;show(input);number.readOnly=false;number.focus();number.select();}
 function set(value){if(!active)return;active.value=String(value);active.dispatchEvent(new Event('input',{bubbles:true}));active.dispatchEvent(new Event('change',{bubbles:true}));}
 function commit(cancel=false){if(!active)return;const value=number.valueAsNumber;const valid=number.value.trim()!==''&&Number.isFinite(value)&&number.checkValidity();if(!cancel&&valid)set(value);else if(cancel)set(start);hide();}
 document.addEventListener('pointerover',e=>{if(numericRange(e.target)&&!editing)show(e.target);});
 document.addEventListener('focusin',e=>{if(numericRange(e.target))show(e.target);});
 document.addEventListener('input',e=>{if(numericRange(e.target)&&!editing)show(e.target);});
 document.addEventListener('change',e=>{if(e.target===active&&!editing&&!phoneAppearance.matches)place();});
 document.addEventListener('pointerdown',e=>{
   const input=numericRange(e.target)?e.target:e.target.closest?.('.rust-rail')?.querySelector('input[type=range]')||e.target;
   if(numericRange(input)&&!input.disabled){
     if(editing)commit();
     const at=performance.now();
     const previous=lastDown?.input===input&&at-lastDown.at<500?lastDown.value:input.value;
     down={input,value:input.value,x:e.clientX,y:e.clientY,touch:e.pointerType==='touch',moved:false};
     lastDown={input,value:previous,at};
     if(down.touch){e.preventDefault();input.setPointerCapture(e.pointerId);}
     show(input);
   }else if(!box.contains(input)&&editing)commit();else if(!box.contains(input))hide();
 });
 document.addEventListener('pointermove',e=>{if(down&&Math.hypot(e.clientX-down.x,e.clientY-down.y)>6)down.moved=true;if(down?.touch&&down.moved){e.preventDefault();const input=down.input,r=input.getBoundingClientRect(),vertical=!!input.closest('.vertical')||input.classList.contains('cobalt-vertical'),min=Number(input.min)||0,max=Number(input.max)||100,step=Number(input.step)||1,p=vertical?(r.bottom-7-e.clientY)/Math.max(1,r.height-14):(e.clientX-r.left-9)/Math.max(1,r.width-18);input.value=String(min+Math.round(Math.max(0,Math.min(1,p))*(max-min)/step)*step);input.dispatchEvent(new Event('input',{bubbles:true}));}});
 document.addEventListener('pointerup',e=>{const touch=down?.touch,dragged=down?.moved,input=down?.input,old=down?.value;down=null;if(touch){e.preventDefault();if(input.hasPointerCapture(e.pointerId))input.releasePointerCapture(e.pointerId);if(!dragged){input.value=old;input.dispatchEvent(new Event('input',{bubbles:true}));edit(input);}else{input.dispatchEvent(new Event('change',{bubbles:true}));hide();}}});
 document.addEventListener('pointercancel',()=>{down=null;if(!editing)hide();});
 document.addEventListener('dblclick',e=>{if(numericRange(e.target)){e.preventDefault();if(lastDown?.input===e.target){e.target.value=lastDown.value;e.target.dispatchEvent(new Event('input',{bubbles:true}));}edit(e.target);}});
 document.addEventListener('keydown',e=>{if(numericRange(e.target)&&e.key==='Enter'){e.preventDefault();edit(e.target);}});
 document.addEventListener('pointerout',e=>{
   if(editing||down||!(e.target===active||box.contains(e.target))||box.contains(e.relatedTarget)||e.relatedTarget===active)return;
   if(phoneAppearance.matches){hide();return;}
   // Allow the pointer to cross the gap from the slider to its value field.
   clearTimeout(hideTimer);
   hideTimer=setTimeout(hide,240);
 });
 document.addEventListener('focusout',e=>{if(e.target===active&&!box.contains(e.relatedTarget)&&!down&&!editing)hide();});
 number.addEventListener('pointerdown',()=>{if(!editing)edit(active);});
 box.addEventListener('pointerover',()=>clearTimeout(hideTimer));
 number.addEventListener('keydown',e=>{if(e.key==='Enter'||e.key==='Escape'){e.preventDefault();commit(e.key==='Escape');}});
 number.addEventListener('blur',()=>{if(editing)commit();});
 addEventListener('scroll',()=>{if(!editing)hide();else place();},true);addEventListener('resize',place);
})();

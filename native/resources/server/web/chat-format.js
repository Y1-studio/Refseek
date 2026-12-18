/* Display-only Markdown subset. Replies remain raw text in history and requests.
   DOM is built from fixed elements/text nodes: no HTML, links or remote embeds. */
(()=>{
 'use strict';
 const cache=new Map(),maxBytes=65536,maxLines=1024,maxRuns=2048;
 let cacheBytes=0;
 const normal=()=>({strong:false,italic:false,code:false,heading:0});
 const plain=source=>({text:source,spans:[{text:source,style:normal()}],lines:[],fallback:true,cost:1});
 function parse(source){
  source=String(source);if(source.length>maxBytes||new TextEncoder().encode(source).length>maxBytes||source.split('\n').length>maxLines)return plain(source);
  const doc={text:'',spans:[],lines:[],fallback:false,cost:0};let current=null,fenced=false,first=true;
  const same=(a,b)=>a.strong===b.strong&&a.italic===b.italic&&a.code===b.code&&a.heading===b.heading;
  function append(text,style,inLine=true){if(!text)return;doc.text+=text;const last=doc.spans.at(-1);if(last&&same(last.style,style))last.text+=text;else doc.spans.push({text,style:{...style}});if(inLine){const last=current.runs.at(-1);if(last&&same(last.style,style))last.text+=text;else current.runs.push({text,style:{...style}});}}
  function inline(text,style,depth=0){if(depth>=4){append(text,style);return;}let i=0,literal=0;while(i<text.length){const tail=text.slice(i),ch=String.fromCodePoint(text.codePointAt(i));
   if(ch==='\\'&&tail.length>1&&'\\*_`#'.includes(tail[1])){append(text.slice(literal,i),style);append(tail[1],style);i+=2;literal=i;continue;}
   const prior=ch==='_'&&i?String.fromCodePoint(text.codePointAt(i-(i>1&&/[\uDC00-\uDFFF]/.test(text[i-1])?2:1))):'';
   const token=tail.startsWith('`')?'`':tail.startsWith('**')?'**':tail.startsWith('__')?'__':ch==='*'?'*':ch==='_'&&!/[\p{L}\p{N}]/u.test(prior)?'_':null;
   if(token){const end=text.indexOf(token,i+token.length);if(end>i+token.length){append(text.slice(literal,i),style);const next={...style};if(token==='`'){next.code=true;append(text.slice(i+token.length,end),next);}else{if(token.length===2)next.strong=true;else next.italic=true;inline(text.slice(i+token.length,end),next,depth+1);}i=end+token.length;literal=i;if(doc.spans.length>maxRuns)return;continue;}}
   i+=ch.length;
  }append(text.slice(literal),style);}
  for(const raw of source.split('\n')){const line=raw.endsWith('\r')?raw.slice(0,-1):raw;if(line.startsWith('```')){fenced=!fenced;continue;}current={kind:'paragraph',runs:[],marker:''};doc.lines.push(current);if(!first)append('\n',normal(),false);first=false;
   if(fenced){current.kind='code';append(line,{...normal(),code:true});continue;}
   const heading=line.match(/^(#{1,3}) +(.*)$/);if(heading){current.kind='heading';inline(heading[2].trimStart(),{...normal(),strong:true,heading:heading[1].length});}
   else if(line.startsWith('> ')){current.kind='quote';current.marker='│ ';append('│ ',normal());inline(line.slice(2),{...normal(),italic:true});}
   else{const trimmed=line.replace(/^[ \t]+/,'');if(/^[-*+] /.test(trimmed)){current.kind='bullet';current.marker='• ';append('• ',normal());inline(trimmed.slice(2).trimStart(),normal());}else inline(line,normal());}
   if(doc.spans.length>maxRuns)return plain(source);
  }
  if(!doc.text&&source)return plain(source);doc.cost=doc.lines.length+doc.lines.reduce((n,line)=>n+line.runs.length*3,0);return doc;
 }
 function get(source){if(cache.has(source)){const item=cache.get(source);cache.delete(source);cache.set(source,item);return item.doc;}const doc=parse(source);if(source.length<=maxBytes){const size=source.length+doc.text.length;while(cache.size&&(cache.size>=64||cacheBytes+size>2*1024*1024)){const key=cache.keys().next().value;cacheBytes-=cache.get(key).size;cache.delete(key);}cache.set(source,{doc,size});cacheBytes+=size;}return doc;}
 function render(source,budget={left:4096}){const doc=get(source),box=document.createElement('div');box.className='cobalt-final-answer';box.setAttribute('role','textbox');box.setAttribute('aria-readonly','true');box.setAttribute('aria-multiline','true');box.setAttribute('aria-label','Final answer');box.tabIndex=0;
  if(doc.fallback||doc.cost>budget.left){const pre=document.createElement('pre');pre.className='cobalt-format-plain';pre.textContent=source;box.append(pre);box.dataset.formatFallback='true';return box;}budget.left-=doc.cost;
  for(const line of doc.lines){const row=document.createElement('div');row.className='cobalt-format-line '+line.kind;if(line.kind==='heading'){row.setAttribute('role','heading');row.setAttribute('aria-level',String(line.runs[0]?.style.heading||1));}if(!line.runs.length)row.append(document.createElement('br'));
   for(const run of line.runs){let parent=row;if(run.style.strong){const strong=document.createElement('strong');parent.append(strong);parent=strong;}if(run.style.italic){const em=document.createElement('em');parent.append(em);parent=em;}if(run.style.code){const code=document.createElement('code');parent.append(code);parent=code;}parent.append(document.createTextNode(run.text));}box.append(row);
  }return box;
 }
 // Keep keyboard selection available without making formatted output editable.
 function keyboard(event){const box=event.currentTarget,selection=window.getSelection();if(!selection)return;if((event.ctrlKey||event.metaKey)&&event.key.toLowerCase()==='a'){event.preventDefault();const range=document.createRange();range.selectNodeContents(box);selection.removeAllRanges();selection.addRange(range);return;}
  if(!['ArrowLeft','ArrowRight','ArrowUp','ArrowDown','Home','End'].includes(event.key)||typeof selection.modify!=='function')return;
  event.preventDefault();const backward=['ArrowLeft','ArrowUp','Home'].includes(event.key);if(!box.contains(selection.anchorNode)||!box.contains(selection.focusNode)){const range=document.createRange();range.selectNodeContents(box);range.collapse(true);selection.removeAllRanges();selection.addRange(range);}
  const granularity=event.key==='Home'||event.key==='End'?'lineboundary':event.key==='ArrowUp'||event.key==='ArrowDown'?'line':event.ctrlKey||event.metaKey?'word':'character';selection.modify(event.shiftKey?'extend':'move',backward?'backward':'forward',granularity);
  if(!box.contains(selection.focusNode)){const walker=document.createTreeWalker(box,NodeFilter.SHOW_TEXT),nodes=[];let node;while(node=walker.nextNode())nodes.push(node);const target=backward?nodes[0]:nodes.at(-1);if(target)selection.extend(target,backward?0:target.textContent.length);}
 }
 window.RefseekChatFormat={parse,get,render,keyboard};
})();

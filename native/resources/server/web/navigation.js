/* Same-document history. Keep library records and unsent input out of URLs and history.state. */
(() => {
  'use strict';
  const entries = new Map();
  const instance = Date.now().toString(36) + Math.random().toString(36).slice(2);
  const rawTab = showTab, rawOpen = openLightbox, rawClose = closeLightbox;
  const filterKeys = ['kinds', 'rootsSel', 'skipFolders', 'onlyFolder', 'onlyPdf', 'includePdfs', 'skipPdfs', 'disabledScope', 'query', 'page'];
  let current, nextId = 0, applying = false, generation = 0, visibility = 0, restoring;

  function snapshot() {
    const active = document.activeElement;
    const selected = document.getElementById(selectedTab+'_tab');
    const focus = active?.id.endsWith('_tab')&&selected ? selected : active;
    const card = focus?.closest('#results .card');
    return {
      tab: selectedTab, media: window.RefseekMedia.historyState(), preview: lbRecord,
      reader: window.RefseekPdfReader.historyState(), visibility,
      scroll: [scrollX, scrollY], focus,
      scopeFocus: focus?.dataset.scopeAction, map: window.RefseekMapHistory.snapshot(),
      resultFocus: card && focus.matches('.result-open') ? [...card.parentElement.children].indexOf(card) : null,
      results: visibleResults, more: currentPageHasMore,
      nameLookup: document.getElementById('results').classList.contains('name-lookup-results'),
      scope: window.RefseekResultScope, resultRequest, status: document.getElementById('status').textContent,
      filters: Object.fromEntries(filterKeys.map(key => [key, state[key] instanceof Set ? new Set(state[key]) : state[key]])),
      query: document.getElementById('q')?.value,
      folders: new Set(openFolders),
    };
  }

  function surface(view) {
    const media = view.media;
    return [view.tab, media?.mode, media?.course?.path, !!media?.item, !!view.preview, !!view.reader].join('|');
  }

  function write(replace, view, parent) {
    const id = replace && current ? current.id : ++nextId;
    current = {id, parent, view};
    restoring = null;
    entries.set(id, current);
    const url = new URL(location.href);
    url.hash = view.tab === 'search' ? '' : view.tab;
    history[replace ? 'replaceState' : 'pushState']({refseek: instance, id}, '', url);
  }

  function remember() { if (current && current !== restoring) current.view = snapshot(); }

  function visit(action, replace = false) {
    if (applying) return action();
    ++generation;
    remember();
    const before = current;
    const beforeSurface = surface(before.view);
    applying = true;
    let result;
    try { result = action(); } finally { applying = false; }
    const view = snapshot();
    const reuse = replace || beforeSurface === surface(view);
    write(reuse, view, reuse ? before.parent : before.id);
    return result;
  }

  function back(steps = 1) {
    let entry = current;
    for (let i = 0; i < steps; ++i) {
      entry = entries.get(entry?.parent);
      if (!entry) return false;
    }
    history.go(-steps);
    return true;
  }

  function keepScopeOnPreviewBack() {
    const parent=entries.get(current?.parent)?.view;
    if(!parent||!lbRecord)return;
    for(const key of filterKeys.filter(key=>!['kinds','query','page'].includes(key))) {
      parent.filters[key]=state[key] instanceof Set?new Set(state[key]):state[key];
    }
    const {scopeOpen,openScopeSections,scopeQuery}=window.RefseekMapHistory.snapshot();
    Object.assign(parent.map,{scopeOpen,openScopeSections,scopeQuery});
  }

  function invalidate() {
    ++visibility;
    ++generation;
    restoring = null;
    for (const entry of entries.values()) {
      entry.view = {...entry.view, media:null, preview:null, reader:null, results:[], more:false, resultRequest:null, focus:null, scopeFocus:null, resultFocus:null};
    }
  }

  function invalidateSearchResults(keep, message) {
    for (const {view} of entries.values()) {
      const results = keep ? view.results.filter(item => view.nameLookup && item.pdf || keep(item)) : [];
      if (results.length !== view.results.length) {
        view.results = results;
        view.focus = null;
        view.resultFocus = null;
      }
      if (!keep) {
        view.filters.page = 0; view.more = false; view.scope = null; view.resultRequest = null;
      }
      const names = view.map?.nameView;
      if (names) {
        if (!keep) { names.page = 0; names.more = false; }
        for (const [lookup, key] of [[false,'saved'],[true,'cache']]) {
          const snapshot=names[key];
          if (!snapshot) continue;
          snapshot.items=keep?snapshot.items.filter(item=>lookup&&item.pdf||keep(item)):[];
          snapshot.nodes=null;
          if (!keep) { snapshot.page=0; snapshot.more=false; snapshot.resultRequest=null; }
        }
      }
      if (view.status) view.status = message;
    }
  }

  async function canOpen(record) {
    if (record.base64 || record.reference_only && !record.path) return true;
    try {
      const url = new URL(record.thumb || record.preview || record.open, location.href);
      if (url.origin !== location.origin || !['/thumb', '/file'].includes(url.pathname)) return false;
      const response = await fetch(url, {method:'HEAD', cache:'no-store'});
      return response.ok || response.status >= 500;
    } catch { return false; }
  }

  addEventListener('popstate', async event => {
    if (event.state?.refseek !== instance) return;
    const target = entries.get(event.state.id);
    if (!target || current === target) return;
    remember();
    const previous = current;
    const token = ++generation;
    const isCurrent = () => generation === token;
    current = restoring = target;
    const view = target.view;
    const valid = view.visibility === visibility;
    if (valid && target.id === previous.parent && previous.view.reader?.page && view.preview
        && previous.view.preview?.path === view.preview.path) {
      view.preview = pdfPageRecord(view.preview, previous.view.reader.page);
      view.focus = previous.view.reader.trigger;
    }
    applying = true;
    let mediaReady;
    try {
      rawClose();
      window.RefseekMedia.closeBrowser();
      ++searchSerial;
      searchController?.abort();
      window.RefseekMapHistory.cancelPending();
      if (valid) window.RefseekMapHistory.restore(view.map);
      rawTab(view.tab,false,valid&&view.nameLookup);
      if (valid) {
        for (const [key, value] of Object.entries(view.filters)) state[key] = value instanceof Set ? new Set(value) : value;
        openFolders.clear();
        for (const path of view.folders) openFolders.add(path);
        const query = document.getElementById('q');
        if (query && view.query !== undefined) query.value = view.query;
        currentPageHasMore = view.more;
        window.RefseekResultScope = view.scope;
        resultRequest = view.resultRequest;
        if (visibleResults !== view.results) {
          render(view.results);
        }
        renderPager(view.more);
        document.getElementById('status').textContent = view.status;
        renderFolders();
        syncFocus();
      }
      mediaReady = valid ? window.RefseekMedia.restoreHistory(view.media, isCurrent) : Promise.resolve(false);
    } finally { applying = false; }
    const mediaRestored = await mediaReady;
    if (!isCurrent()) return;
    if (mediaRestored && view.preview && await canOpen(view.preview)) {
      if (!isCurrent()) return;
      applying = true;
      try {
        rawOpen(view.preview, view.focus);
        if (view.reader) window.RefseekPdfReader.restoreHistory(view.reader);
      } finally { applying = false; }
    }
    if (!isCurrent()) return;
    scrollTo({left:view.scroll[0], top:view.scroll[1], behavior:'instant'});
    const scopeFocus = valid&&view.scopeFocus && [...document.querySelectorAll('[data-scope-action]')].find(element=>element.dataset.scopeAction===view.scopeFocus);
    const focus = view.focus?.isConnected ? view.focus : scopeFocus || (view.resultFocus !== null
      ? document.getElementById('results').children[view.resultFocus]?.querySelector('.result-open') : null);
    focus?.focus({preventScroll:true});
    restoring = null;
  });

  history.scrollRestoration = 'manual';
  write(true, snapshot(), null);
  window.RefseekNavigation = {visit, back, keepScopeOnPreviewBack, invalidate, invalidateSearchResults};
  showTab = (name, ...args) => name === selectedTab ? rawTab(name, ...args) : visit(() => rawTab(name, ...args));
  openLightbox = (...args) => visit(() => rawOpen(...args));
  closeLightbox = () => lbRecord ? visit(rawClose, true) : rawClose();
  for (const id of ['lb-close', 'lb-back', 'lb-close-pdf']) {
    const button = document.getElementById(id);
    button.onclick = () => { if (!back()) closeLightbox(); };
  }
  document.querySelector('.phone-viewer-bar button[aria-label="Close preview"]')?.addEventListener('click', event => {
    if (back()) event.stopImmediatePropagation();
  }, true);
})();

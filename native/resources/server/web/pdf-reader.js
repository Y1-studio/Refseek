(() => {
  'use strict';
  const el = id => document.getElementById(id);
  const reader = el('pdf-reader');
  const stage = el('pdf-reader-stage');
  const sheet = el('pdf-reader-sheet');
  const status = el('pdf-reader-status');
  const exportStatus = el('pdf-reader-export-status');
  const previewStatus = el('lb-reader-status');
  const previewExportStatus = el('lb-reader-export-status');
  const pageInput = el('pdf-reader-page');
  const previous = el('pdf-reader-prev');
  const next = el('pdf-reader-next');
  const save = el('pdf-reader-save');
  const reference = el('pdf-reader-reference');
  const openReader = el('lb-open-reader');
  const resume = el('lb-resume-reader');
  const savePreview = el('lb-save-pdf-page');
  const downloadPdf = el('lb-download-pdf');
  const downloadReaderPdf = el('pdf-reader-download');
  const fitWidth = el('pdf-reader-fit-width');
  const fitPage = el('pdf-reader-fit-page');
  const zoomIn = el('pdf-reader-zoom-in');
  const zoomOut = el('pdf-reader-zoom-out');
  const phone = matchMedia('(max-width:640px)');
  const sourceLimit = 64 * 1024 * 1024;
  const previewImageSide = 1200;
  const pageImageNotice = 'Page image · text selection unavailable';
  const vendor = new URL('/ui-assets/pdfjs/', location.origin).href;
  const user = document.querySelector('meta[name="refseek-username"]')?.content || 'local';
  let active = null;
  let preview = null;
  let library = state.libraryId;
  let pdfModule;

  function progressKey(record) {
    if (!library) return null;
    const path = String(record.path).replaceAll('/', '\\').replace(/^\\\\\?\\UNC\\/i, '\\\\').replace(/^\\\\\?\\/, '').toLowerCase();
    return 'refseek-pdf-page:' + JSON.stringify([user, library, path]);
  }

  function savedPage(record) {
    try {
      const key = progressKey(record);
      const page = key && Number(localStorage.getItem(key));
      return Number.isInteger(page) && page > 0 && page <= record.pdf.pages ? page : null;
    } catch { return null; }
  }

  function remember(record, page) {
    try {
      const key = progressKey(record);
      if (key) localStorage.setItem(key, String(page));
    } catch { /* Reading still works with storage disabled. */ }
  }

  function setPreview(record) {
    if (active && (!record?.pdf || record.path !== active.record.path)) closeReader('dismissed');
    preview = record?.pdf ? record : null;
    const anchor=el(preview?'lb-save-pdf-page':'lb-negative');
    anchor.before(el('lb-reference'),el('lb-favorite'));
    el('lb-reader-actions').hidden = el('lb-page-reader').hidden = !preview;
    downloadPdf.disabled = downloadReaderPdf.disabled = !preview;
    previewStatus.textContent = '';
    previewExportStatus.textContent = '';
    savePreview.disabled = false;
    syncResume();
  }

  function syncResume() {
    const page = preview && savedPage(preview);
    const focused = document.activeElement === resume;
    resume.hidden = !page || page === preview.pdf.page;
    resume.textContent = page ? 'Resume page ' + page : '';
    resume.dataset.page = page || '';
    if (focused && resume.hidden && preview) openReader.focus({preventScroll:true});
  }

  addEventListener('storage', event => {
    if (preview && (event.key === null || event.key === progressKey(preview))) syncResume();
  });

  function keepInRange(value, total, fallback) {
    const page = Math.trunc(Number(value));
    return page > 0 ? Math.min(page, total) : fallback;
  }

  function sync(session) {
    const focused = document.activeElement;
    const ready = !!session.document || !!session.raster;
    const total = session.document?.numPages || session.record.pdf.pages;
    if (!session.pageEdited) pageInput.value = session.page;
    pageInput.max = total;
    el('pdf-reader-total').textContent = '/ ' + total;
    el('pdf-reader-zoom').value = Math.round(session.zoom * 100) + '%';
    pageInput.disabled = !ready;
    previous.disabled = !ready || session.page <= 1;
    next.disabled = !ready || session.page >= total;
    fitWidth.disabled = fitPage.disabled = !ready;
    fitWidth.setAttribute('aria-pressed', String(session.fit === 'width'));
    fitPage.setAttribute('aria-pressed', String(session.fit === 'page'));
    zoomOut.disabled = !ready || session.zoom <= .5;
    zoomIn.disabled = !ready || session.zoom >= 3;
    save.disabled = !ready || (session.raster && session.pageImage?.number !== session.page);
    reference.disabled = session.lastPage !== session.page || !!session.referencePending;
    save.setAttribute('aria-busy', String(!!session.export));
    if (ready && (focused === previous || focused === next) && focused.disabled) {
      pageInput.focus({preventScroll:true});
    } else if (ready && (focused === zoomIn || focused === zoomOut) && focused.disabled) {
      (focused === zoomIn ? zoomOut : zoomIn).focus({preventScroll:true});
    }
  }

  function loadModule() {
    pdfModule ||= import(vendor + 'pdf.min.mjs').catch(error => {
      pdfModule = null;
      throw error;
    });
    return pdfModule;
  }

  function cancelRender(session) {
    session.pageRequest?.abort();
    session.render?.cancel();
    session.render = null;
    session.textLayer?.cancel();
    session.textLayer = null;
  }

  function stopPdfWorker(session) {
    session.pdfWorker?.destroy();
    session.worker?.terminate();
  }

  function closeReader(destination = 'preview') {
    const session = active;
    if (!session) return;
    active = null;
    session.controller.abort();
    cancelRender(session);
    session.export?.cancel();
    const stopWorker = () => stopPdfWorker(session);
    if (session.document && !session.workerFailed) {
      const deadline = setTimeout(stopWorker, 2000);
      session.loading.destroy().catch(() => {}).finally(() => {
        clearTimeout(deadline);
        stopWorker();
      });
    } else {
      stopWorker();
    }
    reader.close();
    sheet.replaceChildren();
    if (destination === 'dismissed') return;
    syncResume();
    if (destination === 'all') {
      closeLightbox();
      return;
    }
    if (session.lastPage && preview?.path === session.record.path) showPdfPage(session.lastPage);
    const target = session.trigger?.isConnected && !session.trigger.hidden ? session.trigger : openReader;
    target.focus({preventScroll:true});
  }

  function fail(session, message) {
    if (active !== session) return;
    if (window.RefseekNavigation) window.RefseekNavigation.visit(closeReader, true);
    else closeReader();
    previewStatus.textContent = message;
  }

  async function readSource(record, signal) {
    const url = new URL(record.open, location.href);
    if (url.origin !== location.origin || url.pathname !== '/file') throw Error('PDF source is unavailable.');
    const response = await fetch(url.href, {signal, cache:'no-store', credentials:'same-origin'});
    if (response.status !== 200) {
      if ([400, 404, 413].includes(response.status)) return null;
      throw Error('The PDF could not be loaded into the reader.');
    }
    if (Number(response.headers.get('Content-Length')) > sourceLimit) {
      await response.body?.cancel();
      return null;
    }
    return response;
  }

  async function readPageImage(record, number, signal, lossless = true) {
    const url = new URL(record.thumb, location.href);
    if (url.origin !== location.origin || url.pathname !== '/thumb') throw Error('Page image is unavailable.');
    url.searchParams.delete('strip');
    url.searchParams.set('page', number);
    url.searchParams.set('large', '1');
    if (lossless) url.searchParams.set('lossless', '1');
    else url.searchParams.delete('lossless');
    const response = await fetch(url, {signal, cache:'no-store', credentials:'same-origin'});
    const type = response.headers.get('Content-Type') || '';
    if (!response.ok || !(type.startsWith('image/png') || !lossless && type.startsWith('image/jpeg'))) {
      throw Error('Page image is unavailable.');
    }
    return response.blob();
  }

  async function start(page, trigger, restored) {
    if (!preview || active) return;
    const session = {record:preview, page, trigger,
      document:null, controller:new AbortController(), serial:0, zoom:restored?.zoom??1, fit:restored?.fit??(phone.matches?'width':'page'),
      progressPending:true, pageEdited:false, restoreScroll:restored?.scroll??null};
    active = session;
    const title = el('pdf-reader-name');
    title.textContent = session.record.rel || 'PDF reader';
    title.title = title.textContent;
    sheet.replaceChildren();
    status.textContent = 'Loading PDF…';
    exportStatus.textContent = '';
    sync(session);
    reader.showModal();
    el('pdf-reader-close').focus();
    const {signal} = session.controller;
    const cancelled = new Promise((_, reject) => {
      signal.addEventListener('abort', () => reject(signal.reason), {once:true});
    });
    const timer = setTimeout(() => session.controller.abort(Error('Loading the PDF timed out.')), 45000);
    try {
      const module = loadModule();
      module.catch(() => {});
      const source = await Promise.race([cancelled, readSource(session.record, signal)]);
      if (active !== session) return;
      if (!source) {
        session.raster = true;
        void draw(session, true);
        return;
      }
      const bytes = source.arrayBuffer();
      bytes.catch(() => {});
      const pdf = await Promise.race([cancelled, module]);
      if (active !== session) return;
      session.pdf = pdf;
      // A new port keeps a failed worker from poisoning subsequent attempts in this tab.
      session.worker = new Worker(vendor + 'pdf.worker.min.mjs', {type:'module'});
      session.worker.addEventListener('error', event => {
        event.preventDefault();
        session.workerFailed = true;
        const message = 'The PDF reader could not start. Try again.';
        session.controller.abort(Error(message));
        fail(session, message);
      }, {signal});
      session.pdfWorker = new pdf.PDFWorker({port:session.worker});
      const data = await Promise.race([cancelled, bytes]);
      if (active !== session) return;
      if (data.byteLength > sourceLimit) {
        stopPdfWorker(session);
        session.raster = true;
        void draw(session, true);
        return;
      }
      session.loading = pdf.getDocument({data, worker:session.pdfWorker, useWasm:false, enableXfa:false, isEvalSupported:false,
        cMapUrl:vendor+'cmaps/', cMapPacked:true, standardFontDataUrl:vendor+'standard_fonts/',
        iccUrl:vendor+'iccs/', wasmUrl:vendor+'wasm/'});
      session.loading.onPassword = () => fail(session, 'This PDF is password protected.');
      try {
        session.document = await Promise.race([cancelled, session.loading.promise]);
      } catch (error) {
        if (signal.aborted || active !== session) throw error;
        stopPdfWorker(session);
        session.raster = true;
        void draw(session, true);
        return;
      }
      if (active !== session) return;
      session.page = keepInRange(session.page, session.document.numPages, 1);
      void draw(session, true);
    } catch (error) {
      fail(session, signal.aborted && signal.reason?.message ? signal.reason.message : 'The PDF could not be loaded into the reader.');
    } finally { clearTimeout(timer); }
  }

  function displayScale(original, session, noticeHeight = 0) {
    const style = getComputedStyle(stage);
    const width = Math.max(1, stage.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight));
    const height = Math.max(1, stage.clientHeight - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom) - noticeHeight);
    const fit = session.fit === 'width' ? width / original.width :
      Math.min(width / original.width, height / original.height);
    return fit * session.zoom;
  }

  function canvasFor(viewport, resolution = 1) {
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.floor(viewport.width * resolution));
    canvas.height = Math.max(1, Math.floor(viewport.height * resolution));
    canvas.style.width = viewport.width + 'px';
    canvas.style.height = viewport.height + 'px';
    return canvas;
  }

  function showPage(session, number, canvas, newPage, text) {
    canvas.setAttribute('role','img');
    canvas.setAttribute('aria-label','PDF page ' + number);
    canvas.dataset.page = number;
    sheet.replaceChildren(canvas, ...(text ? [text] : []));
    session.lastPage = number;
    if (session.progressPending) {
      remember(session.record, number);
      session.progressPending = false;
    }
    status.textContent = text ? '' : pageImageNotice;
    if (session.restoreScroll) {
      stage.scrollTo(...session.restoreScroll);
      session.restoreScroll = null;
    } else if (newPage) {
      stage.scrollTo(0,0);
    }
    sync(session);
  }

  async function drawPageImage(session, number, newPage, current, signal) {
    status.textContent = 'Loading page image ' + number + '…';
    try {
      const deadline = AbortSignal.any([signal, AbortSignal.timeout(30000)]);
      const cached = session.pageImage?.number === number ? session.pageImage : null;
      const pixelRatio = devicePixelRatio || 1;
      let lossless = !!cached?.lossless || session.zoom > 1 || pixelRatio > 1.5;
      let blob = cached && (!lossless || cached.lossless) ? cached.blob : null;
      if (!blob) {
        try { blob = await readPageImage(session.record, number, deadline, lossless); }
        catch (error) {
          if (lossless || deadline.aborted || !current()) throw error;
          blob = await readPageImage(session.record, number, deadline);
          lossless = true;
        }
      }
      if (!current()) return;
      let image = await createImageBitmap(blob);
      try {
        if (!current()) return;
        status.textContent = pageImageNotice;
        const margin = parseFloat(getComputedStyle(status).marginBottom) || 0;
        const notice = status.offsetHeight + margin;
        let scale = displayScale(image, session, notice);
        if (!lossless && scale * pixelRatio > 1.05 && Math.max(image.width,image.height) >= previewImageSide) {
          image.close();
          blob = await readPageImage(session.record, number, deadline);
          if (!current()) return;
          image = await createImageBitmap(blob);
          if (!current()) return;
          lossless = true;
          scale = displayScale(image, session, notice);
        }
        const canvas = canvasFor(image);
        canvas.style.width = image.width * scale + 'px';
        canvas.style.height = image.height * scale + 'px';
        canvas.getContext('2d').drawImage(image, 0, 0);
        session.pageImage = {number, blob, lossless};
        showPage(session, number, canvas, newPage);
      } finally { image.close(); }
    } catch {
      if (current()) status.textContent = 'Could not display page ' + number + '. Try another page or go back to preview.';
    }
  }

  async function draw(session, newPage = false) {
    if (active !== session || !(session.document || session.raster)) return;
    const serial = ++session.serial;
    const number = session.page;
    const current = () => active === session && serial === session.serial;
    cancelRender(session);
    const request = new AbortController();
    session.pageRequest = request;
    if (newPage) sheet.replaceChildren();
    sync(session);
    if (session.raster || session.pageImage?.number === number) {
      await drawPageImage(session, number, newPage, current, request.signal);
      return;
    }
    status.textContent = 'Loading page ' + number + '…';
    let timer;
    const deadline = new Promise((_, reject) => {
      timer = setTimeout(() => reject(Error('Page render timed out.')), 30000);
      request.signal.addEventListener('abort', () => reject(request.signal.reason), {once:true});
    });
    try {
      const page = await Promise.race([session.document.getPage(number), deadline]);
      if (!current()) return;
      const viewport = page.getViewport({scale:displayScale(page.getViewport({scale:1}), session)});
      const maxEdge = Math.max(viewport.width, viewport.height);
      const resolution = Math.min(devicePixelRatio || 1, 3, 4096 / maxEdge,
        Math.sqrt(8_000_000 / (viewport.width * viewport.height)));
      const canvas = canvasFor(viewport, resolution);
      const scaleX = canvas.width / viewport.width;
      const scaleY = canvas.height / viewport.height;
      session.render = page.render({canvas, viewport, transform:[scaleX,0,0,scaleY,0,0],
        annotationMode:session.pdf.AnnotationMode.ENABLE, background:'white'});
      await Promise.race([session.render.promise, deadline]);
      if (!current()) return;
      session.render = null;
      const text = document.createElement('div');
      text.className = 'textLayer';
      text.style.setProperty('--total-scale-factor', String(viewport.scale * viewport.userUnit));
      showPage(session, number, canvas, newPage, text);
      try {
        const layer = new session.pdf.TextLayer({textContentSource:page.streamTextContent(), container:text, viewport});
        session.textLayer = layer;
        layer.render().catch(() => text.remove());
      } catch { text.remove(); }
    } catch {
      if (!current()) return;
      session.render?.cancel();
      session.render = null;
      await drawPageImage(session, number, newPage, current, request.signal);
    } finally { clearTimeout(timer); }
  }

  function changePage(value) {
    const session = active;
    if (!session?.document && !session?.raster) return;
    const page = keepInRange(value, session.document?.numPages || session.record.pdf.pages, session.page);
    session.pageEdited = false;
    if (page === session.page) { sync(session); return; }
    session.page = page;
    session.restoreScroll = null;
    session.progressPending = true;
    void draw(session, true);
  }

  function commitPageInput() {
    if (active?.pageEdited) changePage(pageInput.value);
  }

  function zoom(fit, delta = 0) {
    const session = active;
    if (!session?.document && !session?.raster) return;
    if (fit) session.fit = fit;
    session.zoom = fit ? 1 : Math.max(.5, Math.min(3, session.zoom + delta));
    void draw(session);
  }

  function filename(record, page) {
    const stem = (record.rel || 'PDF').replace(/\.pdf$/i,'').replace(/[<>:"/\\|?*\x00-\x1f]/g, '_');
    return `${stem}-page-${page}.png`;
  }

  function download(blob, name) {
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = name;
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 30000);
  }

  async function exportPage() {
    const session = active;
    if ((!session?.document && !session?.raster) || session.export) return;
    commitPageInput();
    const number = session.page;
    if (session.raster && session.pageImage?.number !== number) return;
    exportStatus.textContent = '';
    const controller = new AbortController();
    const exportJob = {cancel() { controller.abort(); this.render?.cancel(); }};
    session.export = exportJob;
    sync(session);
    try {
      if (session.pageImage?.number === number) {
        const blob = session.pageImage.lossless ? session.pageImage.blob : await readPageImage(session.record, number,
          AbortSignal.any([controller.signal, AbortSignal.timeout(30000)]));
        if (active === session) download(blob, filename(session.record, number));
        return;
      }
      const page = await session.document.getPage(number);
      if (active !== session) return;
      const original = page.getViewport({scale:1});
      const viewport = page.getViewport({scale:2048 / Math.max(original.width, original.height)});
      const canvas = canvasFor(viewport);
      exportJob.render = page.render({canvas, viewport,
        annotationMode:session.pdf.AnnotationMode.ENABLE, background:'white'});
      await exportJob.render.promise;
      const blob = await new Promise(resolve => canvas.toBlob(resolve,'image/png'));
      if (!blob) throw Error('PNG export failed.');
      if (active === session) download(blob, filename(session.record, number));
    } catch {
      if (active === session) exportStatus.textContent = 'Could not save this page as PNG.';
    } finally {
      if (active === session) { session.export = null; sync(session); }
    }
  }

  async function exportPreview() {
    if (!preview || !lbUrl) return;
    const record = preview;
    previewExportStatus.textContent = '';
    savePreview.disabled = true;
    try {
      const response = await fetch(lbUrl, {cache:'no-store'});
      if (!response.ok || !response.headers.get('Content-Type')?.startsWith('image/png')) throw Error();
      const blob = await response.blob();
      if (preview === record) download(blob, filename(record, record.pdf.page));
    } catch {
      if (preview === record) previewExportStatus.textContent = 'Could not save this page as PNG.';
    } finally {
      if (preview === record) savePreview.disabled = false;
    }
  }

  function openAt(page, trigger) {
    if (window.RefseekNavigation) window.RefseekNavigation.visit(() => start(page, trigger));
    else start(page, trigger);
  }
  function readerBack() { if (!window.RefseekNavigation?.back()) closeReader(); }
  openReader.onclick = event => openAt(preview?.pdf.page, event.currentTarget);
  el('lb-page-reader').onclick = openReader.onclick;
  resume.onclick = event => openAt(Number(resume.dataset.page), event.currentTarget);
  savePreview.onclick = exportPreview;
  el('lb-close-pdf').onclick = () => closeLightbox();
  el('pdf-reader-close').onclick = () => { if (!window.RefseekNavigation?.back(2)) closeReader('all'); };
  el('pdf-reader-back').onclick = readerBack;
  reader.addEventListener('cancel', event => { event.preventDefault(); readerBack(); });
  previous.onclick = () => changePage(active?.page - 1);
  next.onclick = () => changePage(active?.page + 1);
  pageInput.oninput = () => { if (active) active.pageEdited = true; };
  pageInput.onchange = commitPageInput;
  pageInput.onkeydown = event => {
    if (event.key === 'Enter') { event.preventDefault(); commitPageInput(); }
  };
  fitWidth.onclick = () => zoom('width');
  fitPage.onclick = () => zoom('page');
  zoomOut.onclick = () => zoom(null,-.25);
  zoomIn.onclick = () => zoom(null,.25);
  save.onclick = exportPage;
  function saveOriginal() {
    if (!preview) return;
    const link = document.createElement('a');
    link.href = '/pdf-download?' + new URLSearchParams({path:preview.path});
    link.download = '';
    link.click();
  }
  downloadPdf.onclick = downloadReaderPdf.onclick = saveOriginal;
  reference.onclick = async () => {
    const session = active;
    if (!session || session.lastPage !== session.page || session.referencePending) return;
    const page = session.page;
    session.referencePending = true;
    try {
      await window.CobaltSearch.usePdfPage(session.record, page, reference, exportStatus, () => active === session && page === session.page);
    } finally {
      session.referencePending = false;
      if (active === session) sync(session);
    }
  };
  let resizeFrame;
  new ResizeObserver(() => {
    cancelAnimationFrame(resizeFrame);
    if (active?.document || active?.raster) resizeFrame = requestAnimationFrame(() => { if (active) void draw(active); });
  }).observe(stage);
  window.RefseekPdfReader = {setPreview, historyState() {
    if (active) return {page:active.lastPage||active.page, trigger:active.trigger, fit:active.fit, zoom:active.zoom,
      scroll:active.restoreScroll??[stage.scrollLeft,stage.scrollTop]};
    return null;
  }, restoreHistory(saved) {
    return start(saved.page, saved.trigger?.isConnected?saved.trigger:openReader, saved);
  }, setLibrary(id) {
    library = id;
    if (preview) syncResume();
  }};
})();

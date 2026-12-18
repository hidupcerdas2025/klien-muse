use crate::models::SiteAdapterConfig;

/// Identitas browser desktop biasa untuk webview akun + popup.
/// Log kemampuan 2026-12-18 membuktikan webview memperkenalkan diri
/// sebagai Microsoft Edge WebView2 (UA berakhiran Edg/159 dan brands
/// memuat "Microsoft Edge WebView2"), sedangkan di browser HP user
/// video chat bisa diputar+diunduh dan di webview ini situs tidak
/// membuat pemutar, More/Share penampil disabled, Save tidak meminta
/// URL. UA jaringan disetel di builder Rust (user_agent, tanpa Edg);
/// skrip ini menyelaraskan permukaan JS yang dibaca situs sebelum
/// skrip situs jalan: navigator.userAgentData brands/mobile/platform
/// dan getHighEntropyValues, tanpa penanda WebView2. Versi mayor
/// mengikuti Chromium WebView2 terpasang saat log diambil (159);
/// naikkan bersama UA di manager.rs bila WebView2 user naik mayor.
/// Header Sec-CH-UA jaringan tetap urusan Chromium dan tidak diubah
/// skrip ini. Bahasa tidak disentuh.
pub const IDENTITY_INIT_JS: &str = r####"  (() => {
    try {
      if (window.__museIdentityInstalled) return;
      window.__museIdentityInstalled = true;
      const brands = [
        { brand: 'Chromium', version: '159' },
        { brand: 'Google Chrome', version: '159' },
        { brand: 'Not/A)Brand', version: '8' }
      ];
      const fullVersionList = brands.map((b) => ({
        brand: b.brand,
        version: b.brand === 'Not/A)Brand' ? '8.0.0.0' : '159.0.0.0'
      }));
      const uaData = {
        brands,
        mobile: false,
        platform: 'Windows',
        getHighEntropyValues: (hints) => Promise.resolve({
          architecture: 'x86',
          bitness: '64',
          brands,
          fullVersionList,
          mobile: false,
          model: '',
          platform: 'Windows',
          platformVersion: '10.0.0',
          uaFullVersion: '159.0.0.0',
          wow64: false
        }),
        toJSON: () => ({ brands, mobile: false, platform: 'Windows' })
      };
      try {
        Object.defineProperty(Navigator.prototype, 'userAgentData', {
          configurable: true,
          enumerable: true,
          get: () => uaData
        });
      } catch (_) {
        try {
          Object.defineProperty(navigator, 'userAgentData', {
            configurable: true, enumerable: true, value: uaData
          });
        } catch (_) {}
      }
    } catch (_) {}
  })();"####;

/// Identitas mobile diagnostik (sakelar per akun, default mati).
/// Di browser HP user video chat bisa diputar+diunduh, di webview
/// desktop ini situs tidak membuat pemutar walau tanpa proxy dan
/// identitas JS sudah Chrome desktop biasa. Skrip ini + UA Android
/// di manager.rs menguji apakah situs hanya memberi pemutar/Save
/// ke mobile. Risiko: UI chat bisa berubah jadi tata letak mobile.
/// Header Sec-CH-UA jaringan: menyetel UserAgent WebView2 dapat
/// menghapus header Sec-CH-UA-* (dokumentasi Microsoft), jadi
/// penanda WebView2 di header kemungkinan sudah hilang sejak
/// user_agent builder dipasang; sakelar ini menguji sisanya.
pub const MOBILE_IDENTITY_INIT_JS: &str = r####"  (() => {
    try {
      if (window.__museIdentityInstalled) return;
      window.__museIdentityInstalled = true;
      const brands = [
        { brand: 'Chromium', version: '159' },
        { brand: 'Google Chrome', version: '159' },
        { brand: 'Not/A)Brand', version: '8' }
      ];
      const fullVersionList = brands.map((b) => ({
        brand: b.brand,
        version: b.brand === 'Not/A)Brand' ? '8.0.0.0' : '159.0.0.0'
      }));
      const uaData = {
        brands,
        mobile: true,
        platform: 'Android',
        getHighEntropyValues: (hints) => Promise.resolve({
          architecture: 'arm',
          bitness: '64',
          brands,
          fullVersionList,
          mobile: true,
          model: 'Pixel 8',
          platform: 'Android',
          platformVersion: '14.0.0',
          uaFullVersion: '159.0.0.0',
          wow64: false
        }),
        toJSON: () => ({ brands, mobile: true, platform: 'Android' })
      };
      try {
        Object.defineProperty(Navigator.prototype, 'userAgentData', {
          configurable: true,
          enumerable: true,
          get: () => uaData
        });
      } catch (_) {
        try {
          Object.defineProperty(navigator, 'userAgentData', {
            configurable: true, enumerable: true, value: uaData
          });
        } catch (_) {}
      }
      try {
        Object.defineProperty(Navigator.prototype, 'maxTouchPoints', {
          configurable: true, enumerable: true, get: () => 5
        });
      } catch (_) {}
    } catch (_) {}
  })();"####;

pub const BACKGROUND_RAF_INIT_JS: &str = r####"  (() => {
    try {
      if (window.__museRafInstalled) return;
      window.__museRafInstalled = true;
      const origRaf = window.requestAnimationFrame ? window.requestAnimationFrame.bind(window) : null;
      const origCancel = window.cancelAnimationFrame ? window.cancelAnimationFrame.bind(window) : null;
      if (!origRaf) return;
      let nextId = -1;
      const timers = new Map();
      window.requestAnimationFrame = (cb) => {
        if (typeof cb !== 'function') return 0;
        if (document.visibilityState === 'hidden' || window.__museBgSuspended === true) {
          const id = nextId--;
          const tid = setTimeout(() => { timers.delete(id); cb(performance.now()); }, 32);
          timers.set(id, tid);
          return id;
        }
        return origRaf(cb);
      };
      window.cancelAnimationFrame = (id) => {
        if (timers.has(id)) {
          clearTimeout(timers.get(id));
          timers.delete(id);
          return;
        }
        if (origCancel) origCancel(id);
      };
    } catch (_) {}
  })();"####;

pub const BACKGROUND_SUSPEND_INIT_JS: &str = r####"  (() => {
    try {
      if (window.__museBgSuspendInstalled) return;
      window.__museBgSuspendInstalled = true;
      window.__museBgSuspended = false;

      const BG_NOISE_FETCH_RE = /google-analytics|googletagmanager|\/cdn-cgi\/rum|\/otlp\/|\/pixel\//i;

      if (typeof window.fetch === 'function') {
        const prevFetch = window.fetch.bind(window);
        window.fetch = function(input, init) {
          try {
            if (window.__museBgSuspended) {
              const url = typeof input === 'string' ? input : (input && input.url ? String(input.url) : '');
              if (url && BG_NOISE_FETCH_RE.test(url)) {
                return Promise.resolve(new Response('{}', { status: 200, headers: { 'Content-Type': 'application/json' } }));
              }
            }
          } catch (_) {}
          return prevFetch(input, init);
        };
      }

      window.__museSetBgSuspended = (suspend) => {
        const next = Boolean(suspend);
        if (next === window.__museBgSuspended) return;
        window.__museBgSuspended = next;
      };
    } catch (_) {}
  })();"####;

pub const NET_HOOK_INIT_JS: &str = r####"  (() => {
    try {
      if (window.__museNet && window.__museNet.installed) return;
      const state = { installed: true, seq: 0, entries: [], wsLastAt: 0, wsText: '', esLastAt: 0, esText: '' };
      window.__museNet = state;
      const TELEMETRY_RE = /google-analytics|googletagmanager|\/_mp\/|\/cdn-cgi\/rum|\/otlp\/|\/pixel\/|\/unread-count|\/consent\/status|\/client-ip|\.(?:js|css|png|jpg|jpeg|svg|woff2?|ico)(?:\?|$)/i;
      const pushEntry = (e) => { state.entries.push(e); if (state.entries.length > 40) state.entries.splice(0, state.entries.length - 40); };
      if (typeof window.fetch === 'function') {
        const origFetch = window.fetch.bind(window);
        window.fetch = function(input, init) {
          let url = '', method = 'GET';
          try {
            url = typeof input === 'string' ? input : (input && input.url ? String(input.url) : '');
            method = ((init && init.method) || (input && input.method) || 'GET').toUpperCase();
          } catch (_) {}
          const p = origFetch(input, init);
          try {
            if (!url || TELEMETRY_RE.test(url)) return p;
            const startedAt = Date.now();
            const entry = { id: ++state.seq, url: url.slice(0, 220), method, startedAt, updatedAt: startedAt, status: 0, contentType: '', isStream: false, done: false, text: '', errorSnippet: '' };
            pushEntry(entry);
            p.then((resp) => {
              try {
                if (!resp) { entry.done = true; return; }
                entry.status = resp.status || 0;
                entry.updatedAt = Date.now();
                const ct = (resp.headers && resp.headers.get ? (resp.headers.get('content-type') || '') : '').toLowerCase();
                entry.contentType = ct;
                if (entry.status >= 400 && resp.clone) {
                  resp.clone().text().then((t) => { entry.errorSnippet = (t || '').replace(/\s+/g, ' ').trim().slice(0, 220); entry.done = true; }).catch(() => { entry.done = true; });
                  return;
                }
                entry.isStream = ct.includes('event-stream') || ct.includes('ndjson') || ct.includes('stream');
                entry.done = !entry.isStream;
              } catch (_) { entry.done = true; }
            }).catch((err) => { entry.done = true; entry.errorSnippet = String(err || '').slice(0, 200); });
          } catch (_) {}
          return p;
        };
      }
    } catch (_) {}
  })();"####;

/// Shim Save/unduhan chat, dipasang di webview akun DAN popup, dan
/// berjalan di semua frame yang aman: frame atas muse.ai, iframe
/// muse.ai, serta iframe about:srcdoc/blob/data turunan muse.ai
/// (penampil video/menu Save bisa berjalan di iframe seperti itu;
/// RUNTIME_INIT_JS berhenti di frame bukan-atas sehingga shim di sana
/// tidak pernah terpasang). Iframe https pihak ketiga tidak disentuh.
///
/// Diagnosis putaran ketiga: Save tetap diam dan More options tetap
/// dinonaktifkan situs di akun berproxy, tanpa notice sama sekali.
/// Shim kini mencatat tiap tahap ke window.__museSaveLog (frame turunan
/// meneruskan barisnya ke frame atas via postMessage); backend
/// menyedotnya tiap probe 5 detik ke %TEMP%\muse-switcher-download.log
/// dan baris berawalan NOTICE: diteruskan jadi notice aplikasi yang
/// terlihat user walau penampil layar penuh menutupi halaman. Log
/// hanya memuat skema+host, jalur, ukuran, dan hasil — tanpa URL penuh
/// bertoken, tanpa kredensial, tanpa isi berkas.
pub const SAVE_SHIM_INIT_JS: &str = r####"  (() => {
    try {
      const host = (location.hostname || '').toLowerCase();
      const isMuseHost = host === 'muse.ai' || host.endsWith('.muse.ai');
      let ancestorIsMuse = false;
      try {
        const origins = location.ancestorOrigins;
        for (let i = 0; origins && i < origins.length; i++) {
          const h = new URL(origins[i]).hostname.toLowerCase();
          if (h === 'muse.ai' || h.endsWith('.muse.ai')) ancestorIsMuse = true;
        }
      } catch (_) {}
      const derivedFrame = ['about:', 'blob:', 'data:'].includes(location.protocol);
      const saveShimAllowed = isMuseHost || (derivedFrame && ancestorIsMuse);
      // Penampung log diagnosis. Frame turunan meneruskan barisnya ke
      // frame atas; backend hanya bisa eval di frame atas webview/popup.
      const slog = (msg) => {
        try {
          const line = new Date().toISOString()
            + ' [' + (window === window.top ? 'top' : 'frame') + ' '
            + location.protocol + '//' + (location.hostname || '') + '] ' + msg;
          const buf = window.__museSaveLog = window.__museSaveLog || [];
          buf.push(line);
          if (buf.length > 300) buf.splice(0, buf.length - 300);
          if (window !== window.top) {
            try { window.top.postMessage({ __museSaveLogLine: line }, '*'); } catch (_) {}
          }
        } catch (_) {}
      };
      if (window === window.top && !window.__museSaveLogListener) {
        window.__museSaveLogListener = true;
        window.addEventListener('message', (ev) => {
          try {
            if (ev.data && typeof ev.data.__museSaveLogLine === 'string') {
              const buf = window.__museSaveLog = window.__museSaveLog || [];
              buf.push(ev.data.__museSaveLogLine);
              if (buf.length > 300) buf.splice(0, buf.length - 300);
            }
          } catch (_) {}
        });
        window.__museSaveLogDrain = () => {
          const buf = window.__museSaveLog || [];
          window.__museSaveLog = [];
          return JSON.stringify(buf);
        };
      }
      if (!saveShimAllowed) {
        // Hanya frame turunan muse.ai yang ditolak yang dicatat; iframe
        // pihak ketiga biasa tidak perlu memenuhi log.
        if (derivedFrame || ancestorIsMuse) {
          slog('shim TIDAK dipasang: protocol=' + location.protocol
            + ' host=' + host + ' ancestorMuse=' + ancestorIsMuse);
        }
        return;
      }
      if (window.__museSaveShimInstalled) return;
      window.__museSaveShimInstalled = true;
      slog('shim dipasang: pickerNative=' + (typeof window.showSaveFilePicker === 'function')
        + ' shareNative=' + (typeof navigator.share === 'function')
        + ' canShareNative=' + (typeof navigator.canShare === 'function')
        + ' fullscreenEnabled=' + Boolean(document.fullscreenEnabled));
      // Diagnosis kemampuan webview (PR selidiki-kemampuan-webview):
      // di browser HP video bisa diputar/diunduh, di webview ini
      // penampil tidak pernah membuat elemen video dan More/Share
      // disabled dari situs. Catat kemampuan yang mungkin diperiksa
      // situs, sekali per halaman frame atas, supaya log bisa
      // dibandingkan dengan browser biasa. Tanpa data pribadi:
      // hanya UA ringkas, merek/platform, dan hasil uji kemampuan.
      if (window === window.top) {
        try {
          const ua = String(navigator.userAgent || '');
          const v = document.createElement('video');
          const canShareFile = (() => {
            try {
              return typeof navigator.canShare === 'function'
                ? navigator.canShare({ files: [new File(['x'], 'x.mp4', { type: 'video/mp4' })] })
                : 'tidak-ada';
            } catch (e) { return 'error:' + (e && e.name || e); }
          })();
          const uad = navigator.userAgentData;
          slog('kemampuan webview: ua=' + ua.slice(0, 180)
            + ' | brands=' + (uad && uad.brands
              ? uad.brands.map((b) => b.brand + '/' + b.version).join(',')
              : 'tidak-ada')
            + ' mobile=' + (uad ? uad.mobile : '?')
            + ' platform=' + ((uad && uad.platform) || navigator.platform || '?')
            + ' bahasa=' + (navigator.language || '?')
            + ' tz=' + (() => { try { return Intl.DateTimeFormat().resolvedOptions().timeZone; } catch (_) { return '?'; } })()
            + ' sentuh=' + (navigator.maxTouchPoints || 0)
            + ' pointerKasar=' + Boolean(window.matchMedia
              && window.matchMedia('(pointer: coarse)').matches)
            + ' layar=' + screen.width + 'x' + screen.height
            + ' dpr=' + (window.devicePixelRatio || 1)
            + ' visibilitas=' + document.visibilityState
            + ' canPlayMp4=' + (v.canPlayType('video/mp4') || 'kosong')
            + ' canPlayAvc=' + (v.canPlayType('video/mp4; codecs="avc1.42E01E"') || 'kosong')
            + ' canPlayWebm=' + (v.canPlayType('video/webm') || 'kosong')
            + ' mediaSource=' + (typeof window.MediaSource === 'function'
              ? (window.MediaSource.isTypeSupported
                ? window.MediaSource.isTypeSupported('video/mp4; codecs="avc1.42E01E"')
                : 'ada-tanpa-uji')
              : 'tidak-ada')
            + ' mediaCapabilities=' + Boolean(navigator.mediaCapabilities
              && navigator.mediaCapabilities.decodingInfo)
            + ' eme=' + (typeof navigator.requestMediaKeySystemAccess === 'function')
            + ' picker=' + (typeof window.showSaveFilePicker === 'function')
            + ' share=' + (typeof navigator.share === 'function')
            + ' canShareBerkasNative=' + canShareFile
            + ' clipboard=' + Boolean(navigator.clipboard)
            + ' serviceWorker=' + Boolean(navigator.serviceWorker)
            + ' webgl=' + Boolean(document.createElement('canvas').getContext('webgl2')
              || document.createElement('canvas').getContext('webgl')));
          if (navigator.mediaCapabilities && navigator.mediaCapabilities.decodingInfo) {
            navigator.mediaCapabilities.decodingInfo({
              type: 'file',
              video: { contentType: 'video/mp4; codecs="avc1.42E01E"',
                width: 720, height: 1280, bitrate: 2000000, framerate: 30 }
            }).then((r) => slog('kemampuan decodingInfo mp4: supported='
              + r.supported + ' smooth=' + r.smooth
              + ' powerEfficient=' + r.powerEfficient))
              .catch((e) => slog('kemampuan decodingInfo mp4 error: '
                + String(e && e.message || e)));
          }
          if (typeof navigator.requestMediaKeySystemAccess === 'function') {
            navigator.requestMediaKeySystemAccess('com.widevine.alpha', [{
              initDataTypes: ['cenc'],
              videoCapabilities: [{ contentType: 'video/mp4; codecs="avc1.42E01E"' }]
            }]).then(() => slog('kemampuan eme widevine: bisa'))
              .catch((e) => slog('kemampuan eme widevine: tidak '
                + String(e && e.name || e)));
          }
          if (uad && uad.getHighEntropyValues) {
            uad.getHighEntropyValues(['platformVersion', 'architecture', 'model'])
              .then((h) => slog('kemampuan uaData tinggi: platformVersion='
                + (h.platformVersion || '?') + ' arch=' + (h.architecture || '?')
                + ' model=' + (h.model || 'kosong')))
              .catch(() => {});
          }
        } catch (err) {
          slog('kemampuan webview gagal dicatat: '
            + String(err && err.message || err));
        }
      }
      // Diagnosis putaran keempat (log user): klik More options dan
      // Save sampai ke halaman (disabled=false), tetapi sesudahnya
      // tidak ada picker/anchor/fetch/share/on_download sama sekali.
      // Jalur Save situs lolos dari permukaan yang shim tangkap, jadi
      // shim kini (a) menginstrumentasi fetch/XHR/window.open/anchor/
      // createObjectURL/error sesudah klik Save, dan (b) memasang
      // watchdog: bila dalam beberapa detik tidak ada jalur unduhan
      // yang terpicu, shim mengunduh sendiri media yang terkait klik
      // More/Save (lihat pickCandidateMedia; avatar dikecualikan dan
      // kandidat tidak yakin tidak diunduh), atau blob video yang
      // dibuat situs sesudah klik. SEMUA jalur ini
      // berjalan di webview akun yang sama sehingga tetap keluar lewat
      // proxy/jembatan akun itu; bila gagal, berhenti dengan notice —
      // tidak pernah ada fallback koneksi langsung/IP rumah.
      let lastSaveClickAt = 0;
      let savePathwayAt = 0;
      let sitePathwayAt = 0;
      let siteLargeBlobAt = 0;
      let saveWaitEl = null;
      let candidateMediaUrl = '';
      let candidateMediaKind = '';
      let candidateMediaAt = 0;
      let candidateUncertain = false;
      let candidateExpectVideo = false;
      let candidateSourceLabel = '';
      let candidateThumbEl = null;
      let candidateBlob = null;
      let candidateBlobAt = 0;
      let saveInflight = 0;
      let watchdogTimer = null;
      // Jalur baru sesudah log penampil 11:16 UTC: penampil situs
      // sendiri tidak membuat elemen video (media hanya img blob,
      // More/Share disabled dari situs), jadi klik penampil buntu.
      // Yang ditangkap sekarang adalah respons fetch/XHR situs
      // sesudah klik Save: URL unduhan/media di dalamnya diunduh di
      // webview akun yang sama (proxy/jembatan akun, tanpa fallback
      // IP PC); struktur respons dicatat aman (kunci + skema/host +
      // ekstensi, tanpa URL bertoken penuh) bila URL tidak ada.
      let saveResponseUrls = [];
      let saveCapturePending = 0;
      // Log 11:31 UTC: respons sesudah Save hanya telemetri
      // (text/plain 0 byte, JSON {success,accepted}), handler Save
      // situs tidak meminta URL unduhan sama sekali di webview ini.
      // URL media video karena itu ditangkap dari data chat/media
      // yang dimuat halaman SEJAK shim dipasang (semua respons
      // fetch/XHR), diindeks berdasarkan nama berkas, lalu
      // dicocokkan persis saat Save. Log aman: nama berkas + kunci
      // + skema/host + skor, tanpa URL bertoken penuh/kredensial.
      const mediaUrlIndex = new Map();
      const siteVideoBlobs = [];
      let candidateFileBase = '';
      // Log 11:41 UTC: indeks URL halaman kosong, nama berkas
      // kandidat tidak ada (tombol View hanya di penampil), tetapi
      // ada 8 blob video tertangkap tanpa metadata terikat pesan.
      // Blob kini didaftarkan dengan urutan buat, ukuran, tipe,
      // asal fetch/respons, nama berkas asal, dan metadata probe
      // (durasi/dimensi), lalu diikat ke thumbnail pesan yang
      // di-Save. Ambigu tetap berhenti bersuara.
      let candidateThumbInfo = null;
      let siteVideoBlobSeq = 0;
      const shimStartedAt = Date.now();
      let internalFetchDepth = 0;
      const schemeHost = (u) => {
        try { const x = new URL(String(u || ''), location.href); return x.protocol + '//' + (x.hostname || ''); }
        catch (_) { return String(u || '').split(':')[0] + ':'; }
      };
      const inSaveWindow = () => lastSaveClickAt > 0 && (Date.now() - lastSaveClickAt) < 45000;
      const markPathway = (what, fromSite) => {
        if (!inSaveWindow()) return;
        savePathwayAt = Date.now();
        // Jalur SITUS (anchor/picker/share/blob besar situs) membatalkan
        // watchdog + notice gagal; triggerDownload shim sendiri bukan.
        if (fromSite !== false) {
          sitePathwayAt = Date.now();
          if (saveWaitEl) { try { saveWaitEl.remove(); } catch (_) {} saveWaitEl = null; }
        }
        slog('jalur unduhan terpicu: ' + what);
      };
      const fileNameFrom = (url, disposition, fallbackName) => {
        try {
          const m = /filename\*?=(?:UTF-8'')?"?([^";]+)"?/i.exec(disposition || '');
          if (m) return decodeURIComponent(m[1]);
        } catch (_) {}
        try {
          const base = decodeURIComponent(new URL(url).pathname.split('/').pop() || '');
          if (/\.[a-z0-9]{2,5}$/i.test(base)) return base;
        } catch (_) {}
        return fallbackName || 'muse-video.mp4';
      };
      // Nama/ekstensi mengikuti tipe ASLI hasil fetch, bukan tebakan
      // kandidat: poster .jpg yang ternyata video/mp4 harus tersimpan
      // sebagai .mp4, dan sebaliknya.
      const extForType = (ct) => {
        const t = String(ct || '').toLowerCase().split(';')[0].trim();
        const map = { 'video/mp4': 'mp4', 'video/webm': 'webm', 'video/quicktime': 'mov',
          'video/x-m4v': 'm4v', 'video/mpeg': 'mpg', 'image/jpeg': 'jpg',
          'image/png': 'png', 'image/webp': 'webp', 'image/gif': 'gif',
          'image/avif': 'avif', 'application/pdf': 'pdf' };
        return map[t] || '';
      };
      const nameForType = (name, ct, fallbackName) => {
        const ext = extForType(ct);
        let base = String(name || fallbackName || 'muse-file');
        if (!ext) return base;
        base = base.replace(/\.[a-z0-9]{2,5}$/i, '');
        return base + '.' + ext;
      };
      const triggerDownload = (href, name) => {
        // Atribut download SELALU dipasang: tanpa itu klik anchor blob
        // hanya menavigasi frame ke blob (pratinjau), bukan mengunduh,
        // dan handler on_download aplikasi tidak pernah terpicu.
        const a = document.createElement('a');
        a.href = href;
        a.download = name || 'muse-file';
        a.rel = 'noopener';
        a.dataset.museSaveShim = '1';
        a.style.display = 'none';
        (document.body || document.documentElement).appendChild(a);
        markPathway('triggerDownload', false);
        slog('triggerDownload skema=' + String(href).split(':')[0]
          + ' nama=' + a.download);
        a.click();
        setTimeout(() => { try { a.remove(); } catch (_) {} }, 4000);
      };
      const saveBlob = (blob, name) => {
        try {
          slog('saveBlob nama=' + (name || 'muse-file')
            + ' tipe=' + (blob && blob.type || '')
            + ' ukuran=' + (blob && blob.size));
          const url = URL.createObjectURL(blob);
          triggerDownload(url, name || 'muse-file');
          setTimeout(() => { try { URL.revokeObjectURL(url); } catch (_) {} }, 60000);
        } catch (err) {
          slog('NOTICE: Save gagal: ' + String(err && err.message || err));
          throw err;
        }
      };
      const saveNotice = (msg) => {
        // Notice di halaman bisa tertutup penampil layar penuh; baris
        // NOTICE: di log diteruskan backend jadi notice aplikasi.
        slog('NOTICE: ' + msg);
        try {
          const el = document.createElement('div');
          el.textContent = msg;
          Object.assign(el.style, {
            position: 'fixed', left: '50%', bottom: '24px', transform: 'translateX(-50%)',
            zIndex: '2147483647', pointerEvents: 'none', maxWidth: '80vw',
            background: 'rgba(18,22,34,0.95)', color: '#f3f4f6', borderRadius: '10px',
            padding: '10px 14px', fontSize: '13px',
            fontFamily: '-apple-system, BlinkMacSystemFont, sans-serif',
            boxShadow: '0 10px 30px rgba(0,0,0,0.4)'
          });
          (document.body || document.documentElement).appendChild(el);
          setTimeout(() => { try { el.remove(); } catch (_) {} }, 6000);
        } catch (_) {}
      };
      const showSaveWaiting = () => {
        try {
          if (saveWaitEl) return;
          const el = document.createElement('div');
          el.textContent = 'Menunggu unduhan dari situs\u2026';
          Object.assign(el.style, {
            position: 'fixed', left: '50%', bottom: '24px', transform: 'translateX(-50%)',
            zIndex: '2147483647', pointerEvents: 'none', maxWidth: '80vw',
            background: 'rgba(18,22,34,0.95)', color: '#f3f4f6', borderRadius: '10px',
            padding: '10px 14px', fontSize: '13px',
            fontFamily: '-apple-system, BlinkMacSystemFont, sans-serif',
            boxShadow: '0 10px 30px rgba(0,0,0,0.4)'
          });
          (document.body || document.documentElement).appendChild(el);
          saveWaitEl = el;
        } catch (_) {}
      };
      const hideSaveWaiting = () => {
        if (saveWaitEl) { try { saveWaitEl.remove(); } catch (_) {} saveWaitEl = null; }
      };
      window.__museSaveBlob = saveBlob;
      // Pemilihan kandidat media watchdog. Putaran sebelumnya memilih
      // video terlihat terbesar di halaman dan salah sasaran ke video
      // avatar (video pesan chat bisa berupa thumbnail, satu-satunya
      // elemen <video> yang ada justru avatar animasi kecil). Sekarang
      // kandidat dinilai dari kedekatan dengan klik More/Save dan
      // konteks DOM-nya; avatar/profil dikecualikan; bila tidak yakin,
      // watchdog TIDAK mengunduh apa pun (gagal bersuara + log),
      // daripada menyimpan berkas yang salah ke folder tujuan.
      // Sumber video dari elemen <video>: currentSrc/src, anak
      // <source>, dan atribut data-* yang dipakai pemutar malas muat.
      const videoSourcesOf = (v) => {
        const out = [];
        const push = (u) => { if (u && !out.includes(u)) out.push(u); };
        push(v.currentSrc); push(v.src);
        ['src', 'data-src', 'data-video-src', 'data-video-url', 'data-url']
          .forEach((a) => push(v.getAttribute && v.getAttribute(a)));
        if (v.querySelectorAll) {
          v.querySelectorAll('source').forEach((so) => {
            push(so.src); push(so.getAttribute('src'));
            push(so.getAttribute('data-src'));
          });
        }
        return out.filter(Boolean);
      };
      const looksLikeVideoUrl = (u) => /\.(mp4|webm|mov|m4v|mpg|mpeg)(\?|#|$)/i.test(String(u || ''));
      // Avatar Muse teridentifikasi jelas di log user 10:28 UTC:
      // data-hatch-avatar-layer/slot dan
      // data-hatch-media-owner=avatar-layer pada elemen videonya.
      // Media seperti itu (atau di dalam leluhur ber-atribut itu)
      // dikecualikan MUTLAK: tidak pernah jadi kandidat, sumber
      // terkait, atau sumber performance resource, apa pun skor dan
      // konteks videonya. Bonus konteks video sebelumnya justru
      // mengangkat avatar 128x128 ini mengalahkan thumbnail pesan.
      const isHatchAvatarMedia = (el) => {
        let n = el;
        for (let i = 0; n && i < 12; i++) {
          if (n.attributes) {
            for (const a of Array.from(n.attributes)) {
              if (a.name.startsWith('data-hatch-avatar-')) return true;
              if (a.name === 'data-hatch-media-owner'
                && String(a.value).toLowerCase() === 'avatar-layer') return true;
            }
          }
          n = n.parentElement;
        }
        return false;
      };
      const hatchAvatarSrcs = () => {
        const out = new Set();
        try {
          document.querySelectorAll('video, img').forEach((m) => {
            if (!isHatchAvatarMedia(m)) return;
            [m.currentSrc, m.src, m.poster].forEach((u) => { if (u) out.add(u); });
            if (m.tagName === 'VIDEO') videoSourcesOf(m).forEach((u) => out.add(u));
          });
        } catch (_) {}
        return out;
      };

      // Diagnosis putaran kelima (log user 09:00/09:17 UTC): video
      // chat di DOM hanya berupa img blob thumbnail/poster, tidak ada
      // <video>/sumber video di wadah pesan, konteksVideo=false,
      // sehingga watchdog menyimpan jpg. Sumber video sebenarnya
      // dicari dari sinyal lain: atribut data-* kandidat/leluhur,
      // lencana durasi, ikon play, elemen video tersembunyi di
      // seluruh dokumen, dan performance resource bertipe video.
      // Log hanya nama atribut + nilai aman (ID dipotong, URL hanya
      // skema+host+ekstensi) — tanpa URL bertoken/kredensial/isi.
      const safeAttrValue = (v) => {
        const t = String(v || '').trim();
        if (!t) return '';
        if (/^(https?|blob|data):/i.test(t)) {
          const ext = (/\.([a-z0-9]{2,5})(\?|#|$)/i.exec(t) || [])[1] || '';
          return schemeHost(t) + (ext ? '/.' + ext.toLowerCase() : '');
        }
        if (t.length > 48 || /^[A-Za-z0-9_\-]{32,}$/.test(t)) {
          return t.slice(0, 12) + '...(panjang ' + t.length + ')';
        }
        return t.replace(/\s+/g, ' ').slice(0, 48);
      };
      const describeElAttrs = (el) => {
        if (!el || !el.attributes) return '';
        const out = [];
        for (const a of Array.from(el.attributes)) {
          if (a.name.startsWith('data-') || a.name === 'aria-label'
            || a.name === 'role' || a.name === 'title') {
            out.push(a.name + '=' + safeAttrValue(a.value));
          }
        }
        const cls = String(el.className && el.className.baseVal !== undefined
          ? el.className.baseVal : el.className || '');
        const interesting = cls.split(/\s+/)
          .filter((c) => /video|media|attach|thumb|poster|play/i.test(c));
        if (interesting.length) out.push('class~' + interesting.join(',').slice(0, 80));
        return out.join(' ');
      };
      const performanceVideoResources = () => {
        const out = [];
        try {
          const entries = performance.getEntriesByType
            ? performance.getEntriesByType('resource') : [];
          entries.forEach((e) => {
            const name = String(e.name || '');
            const isVideo = looksLikeVideoUrl(name)
              || e.initiatorType === 'video' || e.initiatorType === 'media';
            if (!isVideo) return;
            if (hatchAvatarSrcs().has(name)) return;
            out.push({ url: name,
              size: Math.round(e.transferSize || e.encodedBodySize || 0),
              ageMs: Math.round(performance.now() - (e.startTime || 0)),
              start: e.startTime || 0 });
          });
        } catch (_) {}
        return out;
      };
      const pickCandidateMedia = (clickEl, ev, label) => {
        const px = ev && typeof ev.clientX === 'number' ? ev.clientX : -1;
        const py = ev && typeof ev.clientY === 'number' ? ev.clientY : -1;
        const vw = window.innerWidth || 0;
        const vh = window.innerHeight || 0;
        // Leluhur klik dari terdekat: media di dalam wadah pesan yang
        // sama dengan tombol More adalah kandidat terkuat.
        const ancestors = [];
        let node = clickEl;
        for (let i = 0; node && i < 10; i++) { ancestors.push(node); node = node.parentElement; }
        // Konteks video: wadah pesan yang sama memuat <video> (walau
        // sumbernya belum dimuat), tombol play, atau tautan berkas
        // video. Bila konteksnya video, gambar poster/thumbnail TIDAK
        // boleh menang atas sumber video aslinya.
        const contextAncestors = ancestors.slice(0, 7)
          .filter((a) => a && a.tagName !== 'BODY' && a.tagName !== 'HTML');
        // Save dari menu portal: leluhur klik adalah menu, bukan wadah
        // pesan, sehingga konteks video hilang (log 10:43 UTC:
        // More konteksVideo=true, Save konteksVideo=false lalu jpg
        // terunduh). Tambahkan leluhur media non-avatar terdekat dari
        // titik klik agar konteks dideteksi dari wadah pesan/media itu,
        // bukan dari portal menu. Ini juga menolong Save tanpa More
        // sebelumnya yang tercatat.
        try {
          const nearMedia = Array.from(document.querySelectorAll('video, img'))
            .filter((m) => !isHatchAvatarMedia(m))
            .map((m) => {
              const r = m.getBoundingClientRect();
              const dx = px < 0 ? 9999 : Math.max(r.left - px, 0, px - r.right);
              const dy = py < 0 ? 9999 : Math.max(r.top - py, 0, py - r.bottom);
              return { m, r, dist: Math.hypot(dx, dy) };
            })
            .filter((x) => x.r.width >= 40 && x.r.height >= 40 && x.dist <= 480)
            .sort((a, b) => a.dist - b.dist)[0];
          if (nearMedia) {
            let n = nearMedia.m;
            for (let i = 0; n && i < 7; i++) {
              if (n.tagName !== 'BODY' && n.tagName !== 'HTML'
                && !contextAncestors.includes(n)) contextAncestors.push(n);
              n = n.parentElement;
            }
          }
        } catch (_) {}
        let contextVideo = false;
        const relatedVideoSrcs = [];
        contextAncestors.forEach((anc) => {
          if (!anc.querySelectorAll) return;
          // Wadah sebesar daftar chat bukan konteks pesan ini; lewati
          // agar video pesan lain tidak membuat konteks video palsu.
          try {
            const ar = anc.getBoundingClientRect();
            if (vh > 0 && ar.height > vh * 1.2) return;
          } catch (_) {}
          anc.querySelectorAll('video').forEach((v) => {
            if (isHatchAvatarMedia(v)) return;
            contextVideo = true;
            videoSourcesOf(v).forEach((u) => {
              if (!relatedVideoSrcs.includes(u)) relatedVideoSrcs.push(u);
            });
          });
          anc.querySelectorAll('a[href], [data-video-src], [data-video-url]').forEach((a) => {
            const u = a.getAttribute('href') || a.getAttribute('data-video-src')
              || a.getAttribute('data-video-url') || '';
            if (looksLikeVideoUrl(u)) {
              contextVideo = true;
              if (!relatedVideoSrcs.includes(u)) relatedVideoSrcs.push(u);
            }
          });
          anc.querySelectorAll('button, [role="button"]').forEach((b) => {
            const bl = String(b.getAttribute('aria-label') || b.textContent || '');
            if (/\b(play|putar)\b/i.test(bl)) contextVideo = true;
          });
        });
        // Sinyal konteks video tambahan: thumbnail video sering tidak
        // punya <video> di wadahnya, tetapi punya lencana durasi
        // (0:15), ikon/tombol play, atau penanda video pada
        // class/data-*/aria leluhurnya. URL video pada data-* mana
        // pun di wadah pesan juga diambil sebagai sumber terkait.
        contextAncestors.forEach((anc) => {
          if (!anc.querySelectorAll) return;
          try {
            const ar = anc.getBoundingClientRect();
            if (vh > 0 && ar.height > vh * 1.2) return;
          } catch (_) {}
          const scan = [anc, ...anc.querySelectorAll('[data-video-src], [data-video-url], [data-src], [data-url], [aria-label], svg')];
          scan.slice(0, 60).forEach((el) => {
            const marker = String(el.getAttribute && (el.getAttribute('aria-label') || ''))
              + ' ' + String(el.className && el.className.baseVal !== undefined
                ? el.className.baseVal : el.className || '');
            if (/\b(video|play|putar)\b/i.test(marker)) contextVideo = true;
            if (el.attributes && !isHatchAvatarMedia(el)) {
              for (const a of Array.from(el.attributes)) {
                if (!a.name.startsWith('data-')) continue;
                if (looksLikeVideoUrl(a.value)) {
                  contextVideo = true;
                  if (!relatedVideoSrcs.includes(a.value)) relatedVideoSrcs.push(a.value);
                } else if (/video/i.test(a.name + '=' + a.value)) contextVideo = true;
              }
            }
          });
          const text = String(anc.textContent || '');
          if (/(^|\s)\d{1,2}:\d{2}(?!\s*(AM|PM))(\s|$)/.test(text)
            && anc.querySelector('img')) contextVideo = true;
        });
        // Sumber video dari performance resource: berkas video yang
        // sudah dimuat halaman (mis. untuk thumbnail/pratinjau) walau
        // elemennya tidak ada di wadah pesan. URL penuh hanya dipakai
        // di memori untuk fetch di webview akun ini; log hanya
        // skema+host+ekstensi+ukuran+umur.
        const perfVideos = performanceVideoResources();
        if (perfVideos.length) {
          slog('performance resource video: ' + perfVideos.slice(-5).map((r) => {
            const ext = (/\.([a-z0-9]{2,5})(\?|#|$)/i.exec(r.url) || [])[1] || '?';
            return schemeHost(r.url) + '/.' + ext.toLowerCase()
              + ' ukuran=' + r.size + ' umurMs=' + r.ageMs;
          }).join(' | '));
        }
        if (contextVideo && !relatedVideoSrcs.length && perfVideos.length) {
          const recent = perfVideos.filter((r) => r.ageMs < 30 * 60 * 1000)
            .sort((a, b) => b.size - a.size)[0];
          if (recent) relatedVideoSrcs.push(recent.url);
        }
        const allVideos = Array.from(document.querySelectorAll('video'));
        if (allVideos.length) {
          slog('elemen video dokumen: ' + allVideos.slice(0, 6).map((v) => {
            const vr = v.getBoundingClientRect();
            const vs = videoSourcesOf(v);
            return Math.round(vr.width) + 'x' + Math.round(vr.height)
              + (isHatchAvatarMedia(v) ? ' avatar-hatch' : '')
              + ' sumber=' + (vs.length ? schemeHost(vs[0]) : 'tidak-ada');
          }).join(' | '));
        }
        const srcCount = {};
        const els = Array.from(document.querySelectorAll('video, img'));
        els.forEach((m) => {
          const src = m.currentSrc || m.src || '';
          if (src) srcCount[src] = (srcCount[src] || 0) + 1;
        });
        const scored = [];
        els.forEach((m) => {
          const kind = m.tagName === 'VIDEO' ? 'video' : 'img';
          const src = m.currentSrc || m.src || '';
          if (!src) return;
          const r = m.getBoundingClientRect();
          const w = Math.round(r.width); const h = Math.round(r.height);
          if (w < 8 || h < 8) return;
          // Irisan dengan viewport: media di luar layar tidak dihitung
          // "terlihat" (video pesan lama di atas lipatan scroll).
          const visW = Math.max(0, Math.min(r.right, vw) - Math.max(r.left, 0));
          const visH = Math.max(0, Math.min(r.bottom, vh) - Math.max(r.top, 0));
          const visArea = visW * visH;
          const dx = px < 0 ? 9999 : Math.max(r.left - px, 0, px - r.right);
          const dy = py < 0 ? 9999 : Math.max(r.top - py, 0, py - r.bottom);
          const dist = Math.round(Math.hypot(dx, dy));
          const hint = String(m.getAttribute('alt') || '') + ' '
            + String(m.getAttribute('aria-label') || '') + ' '
            + String(m.className || '');
          let exclude = '';
          if (isHatchAvatarMedia(m)) exclude = 'avatar-hatch';
          else if (w <= 96 && h <= 96) exclude = 'kecil-avatar';
          else if (w < 110 || h < 110) exclude = 'terlalu-kecil';
          else if (/avatar|profile|profil/i.test(hint)) exclude = 'label-avatar';
          else if (m.closest && m.closest('header, nav, aside, [role="banner"]')
            && !(document.fullscreenElement && document.fullscreenElement.contains(m))) {
            exclude = 'header-sidebar';
          } else if (srcCount[src] > 2 && w <= 160 && h <= 160) exclude = 'berulang-kecil';
          else if (visArea < (w * h) * 0.35) exclude = 'di-luar-viewport';
          let ancestorDepth = -1;
          for (let i = 0; i < ancestors.length; i++) {
            if (ancestors[i].contains && ancestors[i].contains(m)) { ancestorDepth = i; break; }
          }
          const coversViewport = vw > 0 && vh > 0 && visArea > vw * vh * 0.45;
          // Gambar poster/thumbnail: src-nya sama dengan poster
          // <video>, bertumpuk dengan <video>, atau berada di wadah
          // pesan yang sama dengan sumber video terkait klik.
          let isPoster = false;
          if (kind === 'img') {
            isPoster = allVideos.some((v) => {
              if (isHatchAvatarMedia(v)) return false;
              if (v.poster && src && v.poster === src) return true;
              const vr = v.getBoundingClientRect();
              const ox = Math.max(0, Math.min(r.right, vr.right) - Math.max(r.left, vr.left));
              const oy = Math.max(0, Math.min(r.bottom, vr.bottom) - Math.max(r.top, vr.top));
              return ox * oy > (w * h) * 0.5;
            }) || (contextVideo && ancestorDepth >= 0 && ancestorDepth <= 6
              && relatedVideoSrcs.length > 0);
          }
          let score = Math.log10(Math.max(visArea, 1)) * 10;
          // Video asli harus mengalahkan poster di wadah yang sama:
          // bonus video besar, poster dihukum berat bila ada sumber
          // video terkait. Gambar hanya menang bila memang tidak ada
          // video terkait klik More/Save ini.
          if (kind === 'video') score += contextVideo ? 70 : 25;
          if (isPoster) score -= relatedVideoSrcs.length ? 90 : 45;
          if (coversViewport) score += 40;
          if (ancestorDepth >= 0) score += Math.max(0, 30 - ancestorDepth * 4);
          score -= Math.min(dist, 1200) / 12;
          scored.push({ kind, src, w, h, x: Math.round(r.left), y: Math.round(r.top),
            dist, ancestorDepth, coversViewport, exclude, isPoster,
            score: Math.round(score * 10) / 10 });
        });
        // Sumber video terkait yang elemennya tersembunyi/kecil/belum
        // tampil (pemutar malas muat) tetap kandidat video sah dan
        // harus mengalahkan poster-nya.
        relatedVideoSrcs.forEach((u) => {
          if (scored.some((c) => c.kind === 'video' && c.src === u)) return;
          scored.push({ kind: 'video', src: u, w: 0, h: 0, x: Math.round(px), y: Math.round(py),
            dist: 0, ancestorDepth: 0, coversViewport: false, exclude: '',
            isPoster: false, score: 120 });
        });
        scored.sort((a, b) => (b.score - a.score));
        const usable = scored.filter((c) => !c.exclude);
        const top = usable[0] || null;
        // Yakin hanya bila kandidat terkait klik: di dalam wadah yang
        // sama, menutupi viewport (penampil layar penuh), atau dekat
        // dengan titik klik. Selain itu jangan menebak.
        // Konteks video tetapi yang terpilih gambar (poster) dan
        // sumber video tidak ditemukan: JANGAN simpan gambar diam-
        // diam. Gagal bersuara + log, bukan berkas salah jenis.
        const wrongKind = Boolean(contextVideo && top && top.kind === 'img');
        const confident = Boolean(top && !wrongKind && (top.coversViewport
          || top.ancestorDepth >= 0 || top.dist <= 320));
        candidateExpectVideo = contextVideo;
        const desc = scored.slice(0, 5).map((c) => c.kind + ' ' + c.w + 'x' + c.h
          + '@' + c.x + ',' + c.y + ' dist=' + c.dist + ' anc=' + c.ancestorDepth
          + ' skor=' + c.score + (c.isPoster ? ' poster' : '')
          + (c.exclude ? ' kecualikan=' + c.exclude : '')
          + ' ' + schemeHost(c.src)).join(' | ');
        slog('kandidat media (' + label + ') yakin=' + confident
          + ' konteksVideo=' + contextVideo + ' sumberVideoTerkait=' + relatedVideoSrcs.length
          + ': ' + (desc || 'tidak ada'));
        // Atribut kandidat teratas + leluhur klik: petunjuk ID
        // lampiran/tipe media untuk putaran diagnosis berikutnya.
        try {
          const topEl = top && els.find((m) => (m.currentSrc || m.src || '') === top.src);
          if (topEl) slog('atribut kandidat teratas: ' + (describeElAttrs(topEl) || 'tidak ada'));
          const ancDesc = ancestors.slice(0, 5).map(describeElAttrs).filter(Boolean);
          if (ancDesc.length) slog('atribut leluhur klik: ' + ancDesc.join(' || ').slice(0, 400));
        } catch (_) {}
        // Thumbnail pesan terkait klik disimpan sebagai pintu masuk
        // penampil media: bila konteksnya video tetapi sumbernya
        // tidak ada di DOM chat, watchdog membuka penampil dari
        // thumbnail ini dan menunggu elemen video non-avatar.
        candidateThumbEl = null;
        try {
          const thumbCand = scored.filter((c) => c.kind === 'img' && !c.exclude
            && c.ancestorDepth >= 0)
            .sort((a, b) => (a.ancestorDepth - b.ancestorDepth) || (a.dist - b.dist))[0]
            || scored.filter((c) => c.kind === 'img' && !c.exclude)[0];
          if (thumbCand) {
            candidateThumbEl = els.find((m) => (m.currentSrc || m.src || '') === thumbCand.src
              && !isHatchAvatarMedia(m)) || null;
          }
        } catch (_) {}
        // Identitas thumbnail pesan untuk mengikat blob video:
        // urutannya di antara thumbnail video DOM, lencana durasi
        // wadah pesannya, dan rasio tampil/alami thumbnail.
        candidateThumbInfo = null;
        try {
          if (candidateThumbEl) {
            const badgeOf = (img) => {
              let n = img;
              for (let i = 0; n && i < 6; i++) {
                try {
                  const r = n.getBoundingClientRect();
                  if (vh > 0 && r.height > vh * 1.2) break;
                  const m = /(?:^|\s)(\d{1,2}):(\d{2})(?!\s*(?:AM|PM))(?:\s|$)/i
                    .exec(String(n.textContent || ''));
                  if (m) return Number(m[1]) * 60 + Number(m[2]);
                } catch (_) {}
                n = n.parentElement;
              }
              return 0;
            };
            const seenSrc = new Set();
            const thumbs = [];
            document.querySelectorAll('img').forEach((img) => {
              if (isHatchAvatarMedia(img)) return;
              const src = img.currentSrc || img.src || '';
              if (!src || seenSrc.has(src)) return;
              const r = img.getBoundingClientRect();
              if (r.width < 100 || r.height < 100) return;
              if (img.closest && img.closest('header, nav, aside, [role="banner"]')) return;
              const dur = badgeOf(img);
              let marker = false;
              let n = img;
              for (let i = 0; n && i < 5 && !marker; i++) {
                const t = String(n.getAttribute && (n.getAttribute('aria-label') || ''))
                  + ' ' + String(n.className && n.className.baseVal !== undefined
                    ? n.className.baseVal : n.className || '');
                if (/\b(video|play|putar)\b/i.test(t)) marker = true;
                n = n.parentElement;
              }
              if (!dur && !marker && img !== candidateThumbEl) return;
              seenSrc.add(src);
              thumbs.push({ img, src, dur,
                ratio: r.height > 0 ? r.width / r.height : 0 });
            });
            const idx = thumbs.findIndex((t) => t.img === candidateThumbEl
              || t.src === (candidateThumbEl.currentSrc || candidateThumbEl.src || ''));
            const tr = candidateThumbEl.getBoundingClientRect();
            candidateThumbInfo = {
              index: idx, count: thumbs.length,
              durationSec: badgeOf(candidateThumbEl),
              ratio: tr.height > 0 ? tr.width / tr.height : 0,
              naturalRatio: candidateThumbEl.naturalHeight > 0
                ? candidateThumbEl.naturalWidth / candidateThumbEl.naturalHeight : 0
            };
            slog('thumbnail kandidat urutan=' + (idx >= 0 ? (idx + 1) : '?')
              + '/' + thumbs.length
              + ' durasiLencana=' + (candidateThumbInfo.durationSec || '?')
              + ' rasio=' + candidateThumbInfo.ratio.toFixed(3)
              + ' rasioAlami=' + (candidateThumbInfo.naturalRatio
                ? candidateThumbInfo.naturalRatio.toFixed(3) : '?'));
          }
        } catch (_) {}
        if (confident) {
          candidateMediaUrl = top.src;
          candidateMediaKind = top.kind;
          candidateMediaAt = Date.now();
          candidateUncertain = false;
        } else {
          candidateMediaUrl = '';
          candidateMediaKind = '';
          candidateMediaAt = Date.now();
          candidateUncertain = true;
        }
        candidateSourceLabel = label;
        return confident;
      };


      const sanitizeFileBase = (name) => String(name || '')
        .replace(/\.[a-z0-9]{2,5}$/i, '')
        .replace(/[\\/:*?"<>|]+/g, '-')
        .replace(/[. ]+$/g, '').trim().slice(0, 80);
      // Nama berkas dari tombol "View <nama>" di strip penampil/chat
      // (log: "View kaaba-malam-vertikal-10s."). Pilih yang paling
      // dekat thumbnail kandidat/titik klik supaya tidak tertukar
      // dengan media lain di strip yang sama.
      const captureViewFileName = (ev) => {
        try {
          const px = ev && ev.clientX || 0; const py = ev && ev.clientY || 0;
          let best = ''; let bestDist = Infinity;
          document.querySelectorAll('button, [role="button"], a').forEach((b) => {
            const label = String(b.getAttribute('aria-label') || '').trim();
            const m = /^view\s+(.+)$/i.exec(label);
            if (!m) return;
            const base = sanitizeFileBase(m[1]);
            if (!base || base.length < 3) return;
            const r = b.getBoundingClientRect();
            const dist = Math.hypot(r.left + r.width / 2 - px, r.top + r.height / 2 - py);
            if (dist < bestDist) { bestDist = dist; best = base; }
          });
          if (best) {
            candidateFileBase = best;
            slog('nama berkas dari tombol View: ' + best);
            return;
          }
          // Tombol View mungkin hanya ada di penampil; cari nama
          // berkas video di teks/atribut wadah pesan dekat klik.
          const hostEl = ev && ev.target && ev.target.closest
            ? ev.target.closest('button, a, [role="button"], [role="menuitem"]') : null;
          let node = hostEl;
          for (let i = 0; node && i < 6 && !candidateFileBase; i++) {
            const hay = String(node.textContent || '') + ' '
              + Array.from(node.attributes || []).map((a) => a.value).join(' ');
            const fm = /([A-Za-z0-9][A-Za-z0-9._-]{2,80}\.(?:mp4|webm|mov|m4v|mpg|mpeg))/i.exec(hay);
            if (fm) {
              candidateFileBase = sanitizeFileBase(fm[1]);
              slog('nama berkas dari wadah pesan: ' + candidateFileBase);
            }
            node = node.parentElement;
          }
        } catch (_) {}
      };
      const normalizeFileBase = (name) => String(name || '')
        .replace(/\.[a-z0-9]{2,5}$/i, '').toLowerCase()
        .replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '');
      const fileBaseFromUrl = (url) => {
        try {
          const u = new URL(String(url), location.href);
          for (const q of ['filename', 'file_name', 'name', 'download']) {
            const v = u.searchParams.get(q);
            if (v && /\.[a-z0-9]{2,5}$/i.test(v)) return sanitizeFileBase(decodeURIComponent(v));
          }
          const base = decodeURIComponent(u.pathname.split('/').pop() || '');
          if (/\.[a-z0-9]{2,5}$/i.test(base) && base.length > 6) return sanitizeFileBase(base);
        } catch (_) {}
        return '';
      };
      const indexMediaUrl = (entry, source) => {
        if (!entry || !entry.url || entry.score < 30) return false;
        if (/\.m3u8(\?|#|$)/i.test(entry.url)) return false;
        const prev = mediaUrlIndex.get(entry.url);
        const fileBase = entry.fileBase || fileBaseFromUrl(entry.url)
          || (prev && prev.fileBase) || '';
        const isNew = !prev;
        mediaUrlIndex.set(entry.url, {
          url: entry.url, key: entry.key || (prev && prev.key) || '',
          score: Math.max(entry.score, prev ? prev.score : 0),
          fileBase, at: prev ? prev.at : Date.now(), source });
        if (mediaUrlIndex.size > 200) {
          const oldest = Array.from(mediaUrlIndex.values())
            .sort((a, b) => a.at - b.at)[0];
          if (oldest) mediaUrlIndex.delete(oldest.url);
        }
        return isNew;
      };
      const responseUrlScore = (url, keyHint) => {
        const u = String(url || '');
        const key = String(keyHint || '').toLowerCase();
        let score = 0;
        if (/\.(mp4|webm|mov|m4v|mpg|mpeg)(\?|#|$)/i.test(u)) score += 50;
        if (/\.m3u8(\?|#|$)/i.test(u)) score += 35;
        if (/(download|media|video|file|source|playback|signed|attachment)/.test(key)) score += 30;
        else if (/(url|href|link|src)/.test(key)) score += 10;
        try {
          const h = new URL(u, location.href).hostname.toLowerCase();
          if (h && h !== 'muse.ai' && !h.endsWith('.muse.ai')) score += 10;
          if (/(cdn|storage|media|files|video)/.test(h)) score += 10;
        } catch (_) {}
        if (/\.(jpg|jpeg|png|webp|gif|avif|svg)(\?|#|$)/i.test(u)) score -= 80;
        if (/\.(js|css|woff2?|ico)(\?|#|$)/i.test(u)) score -= 80;
        return score;
      };
      // Pindai teks respons (JSON/RSC) mencari URL media/unduhan dan
      // catat struktur aman: kunci-kunci + skema/host/ekstensi URL,
      // TIDAK PERNAH URL penuh bertoken/kredensial/isi berkas.
      const collectSaveResponseUrls = (text, sourceLabel, isSaveResponse) => {
        try {
          const raw = String(text || '').slice(0, 2000000);
          const unescaped = raw.replace(/\\u0026/g, '&').replace(/\\\//g, '/');
          const keys = [];
          const found = new Map();
          const addUrl = (url, keyHint, siblingName) => {
            try {
              const abs = new URL(String(url), location.href).href;
              if (!/^https?:/i.test(abs)) return;
              const score = responseUrlScore(abs, keyHint);
              const fileBase = siblingName ? sanitizeFileBase(siblingName) : '';
              const prev = found.get(abs);
              if (!prev || score > prev.score) {
                found.set(abs, { url: abs, key: String(keyHint || ''), score,
                  fileBase: fileBase || (prev && prev.fileBase) || '' });
              } else if (fileBase && !prev.fileBase) prev.fileBase = fileBase;
            } catch (_) {}
          };
          let parsed = null;
          try { parsed = JSON.parse(raw); } catch (_) {}
          if (parsed && typeof parsed === 'object') {
            const walk = (node, path, depth) => {
              if (!node || depth > 5 || keys.length > 60) return;
              if (Array.isArray(node)) {
                node.slice(0, 20).forEach((v, i) => walk(v, path + '[' + i + ']', depth + 1));
                return;
              }
              if (typeof node === 'object') {
                // Nama berkas saudara dalam objek yang sama
                // (filename/name/title/...) mengikat URL media objek
                // ini ke nama berkasnya untuk pencocokan saat Save.
                let siblingName = '';
                for (const nk of ['filename', 'file_name', 'fileName', 'name', 'title']) {
                  const nv = node[nk];
                  if (typeof nv === 'string' && /\.(mp4|webm|mov|m4v|mpg|mpeg)$/i.test(nv.trim())) {
                    siblingName = nv.trim(); break;
                  }
                }
                Object.keys(node).slice(0, 40).forEach((k) => {
                  const p2 = path ? path + '.' + k : k;
                  if (keys.length < 60) keys.push(p2);
                  const v = node[k];
                  if (typeof v === 'string' && /^https?:\/\//i.test(v)) {
                    addUrl(v, k, siblingName);
                  } else walk(v, p2, depth + 1);
                });
                return;
              }
              if (typeof node === 'string') {
                const key = path.split('.').pop() || '';
                if (/^https?:\/\//i.test(node)) addUrl(node, key);
                else if (/^\//.test(node)
                  && /(download|media|video|file|attachment)/i.test(node + ' ' + key)) {
                  addUrl(node, key);
                }
              }
            };
            walk(parsed, '', 0);
          } else {
            const keyRe = /"([A-Za-z0-9_]{2,40})"\s*:/g;
            let km;
            while ((km = keyRe.exec(raw)) !== null && keys.length < 40) {
              if (!keys.includes(km[1])) keys.push(km[1]);
            }
          }
          const urlRe = /https?:\/\/[^\s"'<>\\\)\]]+/g;
          let um;
          while ((um = urlRe.exec(unescaped)) !== null) {
            addUrl(um[0].replace(/[.,;]+$/, ''), '');
          }
          const ranked = Array.from(found.values())
            .sort((a, b) => b.score - a.score).slice(0, 8);
          let newlyIndexed = [];
          ranked.forEach((r) => {
            if (indexMediaUrl(r, sourceLabel)) newlyIndexed.push(r);
            if (isSaveResponse
              && !saveResponseUrls.some((x) => x.url === r.url)) {
              saveResponseUrls.push({ url: r.url, key: r.key, score: r.score, at: Date.now() });
            }
          });
          saveResponseUrls.sort((a, b) => b.score - a.score);
          if (isSaveResponse) {
            slog('respons Save ' + sourceLabel + ' kunci=['
              + keys.slice(0, 40).join(',') + '] urlDitemukan=' + ranked.length
              + (ranked.length ? ' [' + ranked.map((r) => (r.key || '?') + ' '
                + schemeHost(r.url) + ' skor=' + r.score).join(' | ') + ']' : ''));
          } else if (newlyIndexed.length) {
            // Hanya URL media BARU yang dicatat supaya log tidak
            // banjir telemetri halaman.
            slog('indeks media halaman +' + newlyIndexed.length + ' dari '
              + sourceLabel + ' total=' + mediaUrlIndex.size + ' ['
              + newlyIndexed.slice(0, 6).map((r) => (r.fileBase
                || fileBaseFromUrl(r.url) || '?') + ' ' + schemeHost(r.url)
                + ' kunci=' + (r.key || '?') + ' skor=' + r.score).join(' | ') + ']');
          }
        } catch (err) {
          slog('pindai respons gagal: ' + String(err && err.message || err));
        }
      };
      // Tangkap salinan respons fetch situs sesudah Save tanpa
      // mengganggu respons asli yang dibaca situs (clone).
      const captureFetchResponse = async (resp, url, method, isSaveResponse) => {
        saveCapturePending++;
        try {
          const ct = String(resp.headers.get('content-type') || '').toLowerCase();
          const len = Number(resp.headers.get('content-length') || 0);
          if (/^video\/|application\/octet-stream/.test(ct)) {
            // Clone respons video memaksa unduhan penuh bercabang
            // (tee) dan bisa mengganggu pemutar streaming situs;
            // di luar jendela Save cukup catat header-nya saja,
            // blob avatar/pratinjau tidak perlu ditampung.
            if (!isSaveResponse) {
              slog('respons video situs (tidak di-clone) ' + method + ' '
                + schemeHost(url) + ' tipe=' + ct.split(';')[0]
                + ' ukuran=' + (len || '?'));
              return;
            }
            const blob = await resp.clone().blob();
            registerSiteVideoBlob(blob, '', {
              label: method + ' ' + schemeHost(url),
              name: fileBaseFromUrl(url)
                || sanitizeFileBase(fileNameFrom(url,
                  resp.headers.get('content-disposition') || '', ''))
            });
            if (isSaveResponse) slog('respons Save ' + method + ' ' + schemeHost(url)
              + ' blob tipe=' + (blob.type || ct) + ' ukuran=' + blob.size);
            if (isSaveResponse && blob.size > 20000
              && (!candidateExpectVideo || /^video\/|octet-stream/i.test(blob.type || ct))) {
              candidateBlob = blob; candidateBlobAt = Date.now();
              if (blob.size > 1000000 && /^video\//i.test(blob.type || ct)) {
                siteLargeBlobAt = Date.now();
                markPathway('blob video besar situs ukuran=' + blob.size);
              }
            }
            return;
          }
          if (!/(json|text\/plain|text\/html|application\/x-ndjson)/.test(ct)) return;
          if (len > 5000000) {
            if (isSaveResponse) slog('respons Save ' + method + ' ' + schemeHost(url)
              + ' terlalu besar untuk dipindai ukuran=' + len);
            return;
          }
          const text = await resp.clone().text();
          collectSaveResponseUrls(text, method + ' ' + schemeHost(url)
            + ' tipe=' + ct.split(';')[0] + ' ukuran=' + text.length,
            isSaveResponse);
        } catch (err) {
          slog('tangkap respons gagal ' + schemeHost(url) + ': '
            + String(err && err.message || err));
        } finally {
          saveCapturePending = Math.max(0, saveCapturePending - 1);
        }
      };
      // Sumber di halaman: data-*/href leluhur thumbnail & pesan,
      // atribut tombol View, performance resource (termasuk yang
      // dimuat sebelum shim terpasang). Semua masuk indeks yang
      // sama; avatar Hatch dikecualikan.
      const scanPageMediaSources = () => {
        let added = 0;
        try {
          const avatarSrcs = hatchAvatarSrcs();
          const consider = (u, key, fileBase) => {
            if (!u || avatarSrcs.has(u)) return;
            const score = Math.max(responseUrlScore(u, key),
              looksLikeVideoUrl(u) ? 50 : 0);
            if (indexMediaUrl({ url: u, key, score, fileBase }, 'halaman')) added++;
          };
          let node = candidateThumbEl;
          for (let i = 0; node && i < 8; i++) {
            if (node.attributes) {
              for (const a of Array.from(node.attributes)) {
                if (/^(https?:)?\/\//i.test(a.value || '')
                  || /^\//.test(a.value || '')) {
                  try { consider(new URL(a.value, location.href).href, a.name, ''); }
                  catch (_) {}
                }
              }
            }
            node = node.parentElement;
          }
          document.querySelectorAll('button, [role="button"], a').forEach((b) => {
            const label = String(b.getAttribute('aria-label') || '').trim();
            const m = /^view\s+(.+)$/i.exec(label);
            const fb = m ? sanitizeFileBase(m[1]) : '';
            if (b.attributes) {
              for (const a of Array.from(b.attributes)) {
                if (/^(https?:)?\/\//i.test(a.value || '')) {
                  try { consider(new URL(a.value, location.href).href, a.name, fb); }
                  catch (_) {}
                }
              }
            }
            if (b.href) consider(b.href, 'href', fb);
          });
          performanceVideoResources().forEach((r) => {
            consider(r.url, 'performance', '');
          });
          if (added) slog('indeks media halaman +' + added
            + ' dari pindai halaman/performance total=' + mediaUrlIndex.size);
        } catch (_) {}
        return added;
      };
      // Cocokkan Save konteks video ke indeks: nama berkas persis
      // (ternormalisasi) wajib bila nama diketahui; banyak URL
      // berbeda untuk nama sama = ambigu, berhenti. Tanpa nama,
      // hanya boleh bila indeks berisi tepat satu URL video.
      const matchIndexedMedia = () => {
        scanPageMediaSources();
        const entries = Array.from(mediaUrlIndex.values())
          .filter((e) => e.score >= 30);
        const want = normalizeFileBase(candidateFileBase);
        slog('cocokkan indeks media: nama=' + (candidateFileBase || 'tidak-ada')
          + ' entri=' + entries.length + ' ['
          + entries.slice(0, 8).map((e) => (e.fileBase || '?') + ' '
            + schemeHost(e.url) + ' skor=' + e.score).join(' | ') + ']');
        if (want) {
          const hits = entries.filter((e) =>
            normalizeFileBase(e.fileBase || fileBaseFromUrl(e.url)) === want);
          const urls = Array.from(new Set(hits.map((e) => e.url)));
          if (urls.length === 1) return { url: urls[0], fileBase: candidateFileBase };
          if (urls.length > 1) return { ambiguous: urls.length };
          return {};
        }
        const urls = Array.from(new Set(entries.map((e) => e.url)));
        if (urls.length === 1) {
          return { url: urls[0],
            fileBase: entries[0].fileBase || fileBaseFromUrl(urls[0]) };
        }
        if (urls.length > 1) return { ambiguous: urls.length };
        return {};
      };
      // Registrasi blob video situs dengan metadata pengikat:
      // urutan buat, ukuran, tipe, waktu relatif sejak shim
      // dipasang, asal fetch/respons (metode + skema/host + nama
      // berkas path/disposition), nama File bila ada. Blob yang
      // sama (identitas objek) tidak didaftarkan dua kali; URL
      // createObjectURL dan asal fetch digabungkan ke entri sama.
      // Log aman: tanpa URL bertoken/kredensial/isi berkas.
      const registerSiteVideoBlob = (blob, url, origin) => {
        try {
          if (!blob || !(blob.size > 20000)) return null;
          const bt = String(blob.type || '');
          if (bt && !/^video\//i.test(bt) && !/octet-stream/i.test(bt)) return null;
          let entry = siteVideoBlobs.find((b) => b.blob === blob);
          if (!entry) {
            entry = { seq: ++siteVideoBlobSeq, blob, url: url || '',
              at: Date.now(), type: bt, size: blob.size,
              name: sanitizeFileBase(blob.name || ''),
              originLabel: '', originName: '',
              meta: null, metaPromise: null };
            siteVideoBlobs.push(entry);
            if (siteVideoBlobs.length > 30) siteVideoBlobs.shift();
          }
          if (url && !entry.url) entry.url = url;
          if (origin) {
            if (origin.label && !entry.originLabel) entry.originLabel = origin.label;
            if (origin.name && !entry.originName) {
              entry.originName = sanitizeFileBase(origin.name);
            }
          }
          if (!entry.logged) {
            entry.logged = true;
            slog('blob video tertangkap #' + entry.seq
              + ' ukuran=' + entry.size + ' tipe=' + (entry.type || '?')
              + ' t+' + Math.round((entry.at - shimStartedAt) / 1000) + 's'
              + ' asal=' + (entry.originLabel || 'createObjectURL')
              + ' nama=' + (entry.name || entry.originName || 'tidak-ada'));
          }
          return entry;
        } catch (_) { return null; }
      };
      // Probe metadata blob lewat elemen video tersembunyi
      // (loadedmetadata): durasi + dimensi asli untuk dicocokkan
      // lencana durasi dan rasio thumbnail pesan.
      const probeBlobMeta = (entry) => {
        if (entry.meta) return Promise.resolve(entry.meta);
        if (entry.metaPromise) return entry.metaPromise;
        entry.metaPromise = new Promise((resolve) => {
          let done = false;
          const finish = (meta) => {
            if (done) return; done = true;
            entry.meta = meta;
            slog('blob video #' + entry.seq + ' metadata durasi='
              + (meta.duration ? meta.duration.toFixed(1) : '?')
              + ' dimensi=' + (meta.w || '?') + 'x' + (meta.h || '?'));
            resolve(meta);
          };
          try {
            const v = document.createElement('video');
            v.muted = true; v.preload = 'metadata';
            const u = entry.url || URL.createObjectURL(entry.blob);
            const timer = setTimeout(() => finish({ duration: 0, w: 0, h: 0 }), 4000);
            v.addEventListener('loadedmetadata', () => {
              clearTimeout(timer);
              finish({ duration: isFinite(v.duration) ? v.duration : 0,
                w: v.videoWidth || 0, h: v.videoHeight || 0 });
              try { v.removeAttribute('src'); v.load(); } catch (_) {}
            });
            v.addEventListener('error', () => {
              clearTimeout(timer); finish({ duration: 0, w: 0, h: 0 });
            });
            v.src = u;
          } catch (_) { finish({ duration: 0, w: 0, h: 0 }); }
        });
        return entry.metaPromise;
      };
      // Ikat blob tertangkap ke pesan yang di-Save. Yakin hanya
      // bila: nama berkas persis cocok tunggal, ATAU satu-satunya
      // blob yang durasi+rasionya cocok lencana/thumbnail, ATAU
      // urutan thumbnail = urutan blob (jumlah sama) dan
      // durasi+rasio pasangan itu cocok. Duplikat isi sama
      // (ukuran+durasi+dimensi sama) dihitung satu kelompok.
      // Selain itu ambigu: berhenti, sebut bukti yang kurang.
      const bindSiteVideoBlob = async () => {
        const avatarSrcs = hatchAvatarSrcs();
        let entries = siteVideoBlobs.filter((b) =>
          !(b.url && avatarSrcs.has(b.url)) && b.blob.size > 20000);
        if (!entries.length) return {};
        await Promise.all(entries.map((e) => probeBlobMeta(e)));
        const groups = [];
        entries.forEach((e) => {
          const key = e.size + '|' + e.type + '|'
            + Math.round((e.meta && e.meta.duration || 0) * 10) + '|'
            + (e.meta && e.meta.w || 0) + 'x' + (e.meta && e.meta.h || 0);
          const g = groups.find((x) => x.key === key);
          if (g) g.entries.push(e); else groups.push({ key, entries: [e] });
        });
        const info = candidateThumbInfo || {};
        const wantName = normalizeFileBase(candidateFileBase);
        slog('ikat blob video: blob=' + entries.length
          + ' kelompok=' + groups.length
          + ' namaKandidat=' + (candidateFileBase || 'tidak-ada')
          + ' thumbnail=' + (info.index >= 0 ? (info.index + 1) : '?')
          + '/' + (info.count || '?')
          + ' durasiLencana=' + (info.durationSec || '?') + ' ['
          + groups.map((g) => {
            const e = g.entries[0];
            return '#' + e.seq + ' ' + e.size + 'B'
              + ' dur=' + (e.meta && e.meta.duration
                ? e.meta.duration.toFixed(1) : '?')
              + ' ' + (e.meta && e.meta.w || '?') + 'x'
              + (e.meta && e.meta.h || '?')
              + ' nama=' + (e.name || e.originName || '?')
              + (g.entries.length > 1 ? ' x' + g.entries.length : '');
          }).join(' | ') + ']');
        const pick = (g, reason) => ({ entry: g.entries[0], reason });
        if (wantName) {
          const hits = groups.filter((g) => g.entries.some((e) =>
            normalizeFileBase(e.name || e.originName) === wantName));
          if (hits.length === 1) return pick(hits[0], 'nama persis');
          if (hits.length > 1) return { ambiguous: hits.length,
            missing: 'nama sama pada ' + hits.length + ' kelompok blob berbeda' };
        }
        const ratioOf = (e) => (e.meta && e.meta.h > 0)
          ? e.meta.w / e.meta.h : 0;
        const durOk = (e) => Boolean(info.durationSec && e.meta
          && e.meta.duration
          && Math.abs(e.meta.duration - info.durationSec) <= 1.5);
        const ratioOk = (e) => {
          const want = info.naturalRatio || info.ratio || 0;
          const got = ratioOf(e);
          return Boolean(want && got && Math.abs(got - want) / want <= 0.15);
        };
        if (info.durationSec) {
          const hits = groups.filter((g) => durOk(g.entries[0])
            && ratioOk(g.entries[0]));
          if (hits.length === 1) return pick(hits[0], 'durasi+rasio tunggal');
          if (hits.length > 1 && info.index >= 0
            && groups.length === info.count) {
            const g = groups[info.index];
            if (g && hits.includes(g)) return pick(g, 'urutan+durasi+rasio');
          }
        }
        if (info.index >= 0 && groups.length === info.count
          && groups.length > 0) {
          const g = groups[info.index];
          const e = g && g.entries[0];
          if (e && ratioOk(e) && (!info.durationSec || durOk(e))) {
            return pick(g, 'urutan thumbnail=blob + rasio'
              + (info.durationSec ? '+durasi' : ''));
          }
        }
        if (groups.length === 1) return pick(groups[0], 'satu kelompok blob');
        const missing = [];
        if (!wantName) missing.push('nama berkas kandidat tidak ada');
        if (!info.durationSec) missing.push('lencana durasi thumbnail tidak terbaca');
        if (info.count && groups.length !== info.count) {
          missing.push('jumlah thumbnail video ' + info.count
            + ' != kelompok blob ' + groups.length);
        }
        if (!missing.length) missing.push('durasi/rasio tidak cocok tunggal');
        return { ambiguous: groups.length, missing: missing.join('; ') };
      };
      // Unduh satu URL media di webview akun ini: fetch keluar lewat
      // proxy/jembatan akun yang sama, gagal berhenti dengan error
      // yang jadi notice — TANPA fallback IP PC/rumah.
      const downloadMediaUrl = async (url, expectVideo, preferredBase) => {
        const fallbackName = (preferredBase || (expectVideo ? 'muse-video' : 'muse-image'))
          + (expectVideo ? '.mp4' : '.jpg');
        if (String(url).startsWith('blob:') || String(url).startsWith('data:')) {
          triggerDownload(url, fallbackName);
          return;
        }
        internalFetchDepth++;
        let resp;
        try { resp = await fetch(url, { credentials: 'include' }); }
        finally { internalFetchDepth--; }
        const ct = resp.headers.get('content-type') || '';
        const cd = resp.headers.get('content-disposition') || '';
        slog('watchdog fetch ' + schemeHost(url) + ' status=' + resp.status
          + ' tipe=' + ct + ' disposition=' + Boolean(cd));
        if (!resp.ok) throw new Error('HTTP ' + resp.status);
        if (expectVideo && /^image\//i.test(ct)) {
          throw new Error('hasil unduhan ternyata gambar (' + ct
            + '), bukan video; dibatalkan agar tidak menyimpan poster');
        }
        if (expectVideo && /(json|text\/html)/i.test(ct)) {
          throw new Error('URL respons Save mengembalikan ' + ct
            + ', bukan berkas video');
        }
        const blob = await resp.blob();
        slog('unduhan URL respons Save tipe=' + (blob.type || ct)
          + ' ukuran=' + blob.size);
        if (expectVideo && blob.size <= 20000) {
          throw new Error('hasil unduhan terlalu kecil (' + blob.size
            + ' byte) untuk video; dibatalkan');
        }
        saveBlob(blob, nameForType(
          preferredBase ? preferredBase + '.mp4'
            : fileNameFrom(url, cd, fallbackName), ct || blob.type, fallbackName));
      };
      // Konteks video tetapi sumbernya tidak ada di DOM chat (video
      // hanya thumbnail img blob): buka penampil media dari thumbnail
      // pesan yang di-Save, tunggu elemen video NON-avatar muncul,
      // ambil sumbernya. Penampil ditutup lagi bila watchdog yang
      // membukanya. Gagal di tahap mana pun = notice + log, chat
      // tidak ditinggal dalam keadaan aneh sebisa mungkin.
      const sleepMs = (ms) => new Promise((r) => setTimeout(r, ms));
      // Kumpulkan elemen termasuk di shadow DOM (penampil bisa
      // memakai komponen dengan shadow root; querySelectorAll biasa
      // tidak menembusnya sehingga elemen video tidak terlihat).
      const collectDeep = (root, selector, out, depth) => {
        out = out || []; depth = depth || 0;
        if (!root || depth > 6 || out.length > 200) return out;
        try {
          if (root.querySelectorAll) {
            root.querySelectorAll(selector).forEach((el) => out.push(el));
            root.querySelectorAll('*').forEach((el) => {
              if (el.shadowRoot) collectDeep(el.shadowRoot, selector, out, depth + 1);
            });
          }
        } catch (_) {}
        return out;
      };
      const viewerRoot = () => document.querySelector(
        '[role="dialog"], [aria-modal="true"]') || document.body;
      // Instrumentasi isi dialog penampil: tombol (label/aria/ukuran/
      // disabled), media img/video/canvas (ukuran+skema host sumber),
      // iframe (skema host+ukuran), kemampuan codec. Tanpa URL
      // bertoken/kredensial/isi berkas. Dari log ini terbukti apakah
      // penampil punya tombol Play, hanya poster, iframe pemutar,
      // atau tidak membuat elemen video sama sekali.
      const describeViewer = (stage) => {
        try {
          const root = viewerRoot();
          const isDialog = root !== document.body;
          const btns = collectDeep(root, 'button, [role="button"], a')
            .slice(0, 14).map((b) => {
              const r = b.getBoundingClientRect();
              const label = String(b.getAttribute('aria-label') || b.textContent || '')
                .replace(/\s+/g, ' ').trim().slice(0, 30);
              return '"' + label + '" ' + Math.round(r.width) + 'x' + Math.round(r.height)
                + (b.disabled || b.getAttribute('aria-disabled') === 'true' ? ' disabled' : '');
            });
          const media = collectDeep(root, 'video, img, canvas')
            .slice(0, 10).map((m) => {
              const r = m.getBoundingClientRect();
              const src = m.currentSrc || m.src || '';
              return m.tagName.toLowerCase() + ' ' + Math.round(r.width) + 'x'
                + Math.round(r.height)
                + (isHatchAvatarMedia(m) ? ' avatar-hatch' : '')
                + (src ? ' ' + schemeHost(src) : ' tanpa-sumber');
            });
          const frames = collectDeep(root, 'iframe').slice(0, 6).map((f) => {
            const r = f.getBoundingClientRect();
            return Math.round(r.width) + 'x' + Math.round(r.height)
              + ' ' + schemeHost(f.src || 'about:blank');
          });
          let codec = '';
          try {
            const probe = document.createElement('video');
            codec = ' mp4=' + (probe.canPlayType('video/mp4') || 'tidak')
              + ' webm=' + (probe.canPlayType('video/webm') || 'tidak');
          } catch (_) {}
          slog('isi penampil (' + stage + ') dialog=' + isDialog
            + ' tombol=[' + btns.join(' | ') + ']'
            + ' media=[' + media.join(' | ') + ']'
            + ' iframe=[' + frames.join(' | ') + ']' + codec);
        } catch (err) {
          slog('isi penampil (' + stage + ') gagal dicatat: '
            + String(err && err.message || err));
        }
      };
      const viewerVideoSrc = (beforeSrcs) => {
        const vw2 = window.innerWidth || 0; const vh2 = window.innerHeight || 0;
        let best = '';
        const consider = (v) => {
          if (best || !v || isHatchAvatarMedia(v)) return;
          const srcs = videoSourcesOf(v).filter((u) => !hatchAvatarSrcs().has(u));
          if (!srcs.length) return;
          const r = v.getBoundingClientRect();
          const inDialog = Boolean(v.closest && v.closest('[role="dialog"], [aria-modal="true"]'));
          const covers = vw2 > 0 && vh2 > 0 && r.width * r.height > vw2 * vh2 * 0.2;
          const isNew = srcs.some((u) => !beforeSrcs.has(u));
          if (inDialog || covers || isNew) best = srcs[0];
        };
        collectDeep(document, 'video').forEach(consider);
        // Iframe pemutar same-origin: video bisa ada di dokumennya.
        if (!best) {
          collectDeep(document, 'iframe').forEach((f) => {
            try {
              if (f.contentDocument) {
                f.contentDocument.querySelectorAll('video').forEach(consider);
              }
            } catch (_) {}
          });
        }
        return best;
      };
      const closeViewer = async () => {
        try {
          if (document.fullscreenElement && document.exitFullscreen) {
            await document.exitFullscreen().catch(() => {});
          }
        } catch (_) {}
        try {
          const btn = document.querySelector(
            '[role="dialog"] button[aria-label*="close" i], [role="dialog"] button[aria-label*="tutup" i], [aria-modal="true"] button[aria-label*="close" i]');
          if (btn) { btn.click(); await sleepMs(300); return; }
        } catch (_) {}
        try {
          document.dispatchEvent(new KeyboardEvent('keydown',
            { key: 'Escape', code: 'Escape', bubbles: true }));
          await sleepMs(300);
        } catch (_) {}
      };
      const tryOpenViewerForVideo = async () => {
        const thumb = candidateThumbEl;
        if (!thumb || !thumb.isConnected) {
          slog('watchdog penampil: thumbnail pesan tidak tersedia');
          return '';
        }
        const beforeSrcs = new Set();
        document.querySelectorAll('video').forEach((v) => {
          if (!isHatchAvatarMedia(v)) videoSourcesOf(v).forEach((u) => beforeSrcs.add(u));
        });
        const beforePerf = new Set(performanceVideoResources().map((r) => r.url));
        const startPerf = performance.now();
        const hadDialog = Boolean(document.querySelector('[role="dialog"], [aria-modal="true"]'));
        const target = (thumb.closest && thumb.closest('button, a, [role="button"]')) || thumb;
        // MutationObserver: catat elemen video/iframe/dialog yang
        // ditambahkan sesudah penampil dibuka, walau kemudian hilang.
        let moVideo = 0; let moFrame = 0; let moDialog = 0;
        let observer = null;
        try {
          observer = new MutationObserver((muts) => {
            muts.forEach((mu) => {
              mu.addedNodes.forEach((n) => {
                if (!n || n.nodeType !== 1) return;
                const tag = n.tagName || '';
                if (tag === 'VIDEO') moVideo++;
                if (tag === 'IFRAME') moFrame++;
                if (n.getAttribute && (n.getAttribute('role') === 'dialog'
                  || n.getAttribute('aria-modal') === 'true')) moDialog++;
                if (n.querySelectorAll) {
                  moVideo += n.querySelectorAll('video').length;
                  moFrame += n.querySelectorAll('iframe').length;
                }
              });
            });
          });
          observer.observe(document.documentElement,
            { childList: true, subtree: true });
        } catch (_) {}
        slog('watchdog penampil: membuka penampil media dari thumbnail pesan');
        try { target.click(); } catch (err) {
          slog('watchdog penampil: klik thumbnail gagal: '
            + String(err && err.message || err));
          if (observer) observer.disconnect();
          return '';
        }
        // Tunggu bertahap sampai ~15 detik. Percobaan play berjenjang:
        // (1) tombol berlabel Play/Putar, (2) klik tengah penampil
        // (overlay/canvas/poster tanpa label), (3) tombol/overlay
        // sekali lagi, (4) video.play() langsung bila elemennya ada
        // tetapi sumbernya belum terbaca. Setiap percobaan dicatat.
        const playAttempts = new Set();
        const tryPlay = (stage) => {
          if (playAttempts.has(stage)) return;
          const root = viewerRoot();
          if (stage === 'tombol' || stage === 'tombol-2') {
            const playBtn = collectDeep(root, 'button, [role="button"]')
              .find((b) => {
                const bl = String(b.getAttribute('aria-label') || b.getAttribute('title')
                  || b.textContent || '');
                const br = b.getBoundingClientRect();
                return /\b(play|putar)\b/i.test(bl) && br.width > 0 && br.height > 0
                  && !b.disabled && b.getAttribute('aria-disabled') !== 'true';
              });
            if (playBtn) {
              playAttempts.add(stage);
              slog('watchdog penampil: klik tombol play penampil (' + stage + ')');
              try { playBtn.click(); } catch (_) {}
              return;
            }
            if (stage === 'tombol') return; // coba lagi tahap berikut
          }
          if (stage === 'tengah' || stage === 'tombol-2') {
            // Overlay tengah: elemen teratas di tengah dialog/viewport.
            // Jangan klik Share/More/Close; yang diklik poster/canvas/
            // overlay pemutar itu sendiri.
            try {
              const rr = root === document.body
                ? { left: 0, top: 0, width: window.innerWidth, height: window.innerHeight }
                : root.getBoundingClientRect();
              const cx = rr.left + rr.width / 2; const cy = rr.top + rr.height / 2;
              const el = document.elementFromPoint(cx, cy);
              if (el && !isHatchAvatarMedia(el)) {
                const lbl = String(el.getAttribute && (el.getAttribute('aria-label') || '')
                  || el.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 30);
                if (!/share|more options|close|tutup/i.test(lbl)) {
                  playAttempts.add(stage);
                  slog('watchdog penampil: klik tengah penampil (' + stage + ') elemen='
                    + String(el.tagName || '').toLowerCase()
                    + ' label="' + lbl + '"');
                  const clickTarget = (el.closest
                    && el.closest('button, [role="button"]')) || el;
                  clickTarget.click();
                }
              }
            } catch (_) {}
          }
        };
        let described = 0;
        try {
          for (let i = 0; i < 60; i++) {
            await sleepMs(250);
            if (i === 3 || i === 20) { describeViewer('t+' + (i * 250) + 'ms'); described++; }
            if (i === 2) tryPlay('tombol');
            if (i === 8) tryPlay('tengah');
            if (i === 20) tryPlay('tombol-2');
            const src = viewerVideoSrc(beforeSrcs);
            if (src) {
              slog('watchdog penampil: sumber video ditemukan ' + schemeHost(src));
              return src;
            }
            // Elemen video ada tetapi sumber belum terbaca: paksa
            // load/play sekali, peristiwa videonya tercatat terpisah.
            if (i === 12 || i === 32) {
              collectDeep(document, 'video').forEach((v) => {
                if (isHatchAvatarMedia(v)) return;
                try {
                  slog('watchdog penampil: video.play() langsung readyState='
                    + v.readyState + ' networkState=' + v.networkState);
                  const pr = v.play();
                  if (pr && pr.catch) pr.catch((e) => slog(
                    'watchdog penampil: play() ditolak: '
                    + String(e && e.name || e)));
                } catch (e) {
                  slog('watchdog penampil: play() error: '
                    + String(e && e.name || e));
                }
              });
            }
            // Resource video BARU sesudah penampil dibuka: ambil dari
            // situ bila elemen video tetap tidak ada. Hanya resource
            // yang muncul sesudah klik thumbnail dan bukan avatar,
            // supaya video pesan lain tidak tertukar.
            if (i >= 8) {
              const fresh = performanceVideoResources()
                .filter((r) => !beforePerf.has(r.url) && r.start >= startPerf - 50)
                .sort((a, b) => b.size - a.size)[0];
              if (fresh) {
                slog('watchdog penampil: sumber dari performance resource baru '
                  + schemeHost(fresh.url) + ' ukuran=' + fresh.size);
                return fresh.url;
              }
            }
          }
        } finally {
          if (observer) observer.disconnect();
        }
        describeViewer('akhir');
        slog('watchdog penampil: elemen video non-avatar tidak muncul'
          + ' dialogBaru=' + Boolean(!hadDialog
            && document.querySelector('[role="dialog"], [aria-modal="true"]'))
          + ' mutasiVideo=' + moVideo + ' mutasiIframe=' + moFrame
          + ' mutasiDialog=' + moDialog
          + ' percobaanPlay=' + Array.from(playAttempts).join(','));
        if (!hadDialog) await closeViewer();
        return '';
      };
      // Catat klik Save/Download/More options apa adanya (tanpa
      // mencegahnya) supaya log membuktikan apakah klik user sampai
      // ke halaman dan apakah tombolnya dinonaktifkan situs.
      document.addEventListener('click', (ev) => {
        try {
          const el = ev.target && ev.target.closest
            ? ev.target.closest('button, a, [role="menuitem"], [role="button"]') : null;
          if (!el) return;
          const label = String(el.getAttribute('aria-label') || el.textContent || '')
            .replace(/\s+/g, ' ').trim().slice(0, 40);
          if (/save|download|more options|simpan|unduh/i.test(label)) {
            let cursor = '';
            try { cursor = getComputedStyle(el).cursor; } catch (_) {}
            slog('klik terdeteksi label="' + label + '" disabled='
              + Boolean(el.disabled) + ' ariaDisabled='
              + String(el.getAttribute('aria-disabled'))
              + ' cursor=' + cursor);
            // Kandidat media terkait klik ini. Kandidat dari klik More
            // dipertahankan untuk Save berikutnya (menu Save bisa berupa
            // portal yang jauh dari media pesan); Save tanpa More yang
            // baru memilih kandidat dari titik klik Save itu sendiri.
            const isSaveLabel = /^save$|download|simpan|unduh/i.test(label);
            // Konteks/kandidat klik More dipertahankan utuh untuk Save
            // berikutnya, TERMASUK keadaan yakin=false/kandidat kosong
            // dengan konteksVideo=true (log 10:43 UTC). Syarat lama
            // (candidateMediaUrl && !candidateUncertain) membuang
            // keadaan itu, Save menghitung ulang dari portal menu,
            // konteksVideo berubah true->false, watchdog mengunduh
            // img poster dan penampil tidak pernah dibuka.
            const keepMoreState = isSaveLabel
              && /more options/i.test(candidateSourceLabel)
              && candidateMediaAt > 0
              && Date.now() - candidateMediaAt < 60000;
            if (keepMoreState) {
              slog('kandidat media memakai konteks klik More sebelumnya: '
                + 'konteksVideo=' + candidateExpectVideo
                + ' yakin=' + !candidateUncertain
                + ' jenis=' + (candidateMediaKind || 'tidak-ada')
                + ' ' + (candidateMediaUrl ? schemeHost(candidateMediaUrl) : 'tanpa-url'));
            } else {
              pickCandidateMedia(el, ev, label);
            }
            if (/more options/i.test(label)) candidateFileBase = '';
            captureViewFileName(ev);
            if (/^save$|download|simpan|unduh/i.test(label)) {
              lastSaveClickAt = Date.now();
              savePathwayAt = 0;
              sitePathwayAt = 0;
              siteLargeBlobAt = 0;
              hideSaveWaiting();
              candidateBlob = null;
              saveResponseUrls = [];
              if (watchdogTimer) clearTimeout(watchdogTimer);
              const clickedAt = lastSaveClickAt;
              const check = () => {
                if (clickedAt !== lastSaveClickAt) return;
                if (sitePathwayAt >= clickedAt) { hideSaveWaiting(); return; }
                // Sabar: log 12:23 UTC Save situs baru mengunduh 12
                // detik sesudah klik; watchdog lama menyerah di 3,5
                // detik dengan notice gagal palsu. Tunggu jalur situs
                // sampai 25 detik (blob besar/fetch berjalan: sampai
                // 40 detik) sebelum shim mengunduh sendiri.
                const elapsed = Date.now() - clickedAt;
                const busy = saveInflight > 0 || saveCapturePending > 0
                  || siteLargeBlobAt >= clickedAt;
                const deadline = busy ? 40000 : 25000;
                if (elapsed < deadline) {
                  if (elapsed >= 3500) showSaveWaiting();
                  slog('watchdog: menunggu jalur unduhan situs '
                    + Math.round(elapsed / 1000) + 's/'
                    + Math.round(deadline / 1000) + 's');
                  watchdogTimer = setTimeout(check, 2500);
                  return;
                }
                hideSaveWaiting();
                if (sitePathwayAt >= clickedAt) return;
                slog('watchdog: tidak ada jalur unduhan situs, shim mengunduh sendiri');
                (async () => {
                  try {
                    if (sitePathwayAt >= clickedAt) return;
                    if (candidateBlob && candidateBlobAt >= clickedAt
                      && (!candidateBlob.type || /video|octet-stream/i.test(candidateBlob.type))
                      && candidateBlob.size > 20000) {
                      saveBlob(candidateBlob, nameForType(
                        candidateFileBase || 'muse-video', candidateBlob.type,
                        'muse-video.mp4'));
                      return;
                    }
                    // Jalur utama baru: URL unduhan/media dari respons
                    // fetch/XHR situs sesudah klik Save. Penampil tidak
                    // dibuka lagi (log 11:16 UTC: penampil situs tidak
                    // membuat elemen video, More/Share disabled).
                    const respUrls = saveResponseUrls
                      .filter((r) => r.at >= clickedAt && r.score >= 30
                        && !/\.m3u8(\?|#|$)/i.test(r.url))
                      .slice(0, 3);
                    let respErr = null;
                    for (const r of respUrls) {
                      try {
                        slog('watchdog mencoba URL respons Save kunci='
                          + (r.key || '?') + ' ' + schemeHost(r.url)
                          + ' skor=' + r.score);
                        await downloadMediaUrl(r.url, candidateExpectVideo,
                          candidateFileBase);
                        return;
                      } catch (err) {
                        respErr = err;
                        slog('URL respons Save gagal ' + schemeHost(r.url)
                          + ': ' + String(err && err.message || err));
                      }
                    }
                    // Jalur indeks media halaman: URL video dari data
                    // chat yang dimuat halaman, dicocokkan nama
                    // berkas persis. Ambigu = berhenti bersuara,
                    // tidak menebak video pesan lain.
                    if (candidateExpectVideo) {
                      const hit = matchIndexedMedia();
                      if (hit.ambiguous) {
                        throw new Error('ada ' + hit.ambiguous
                          + ' URL video berbeda yang cocok/tertangkap dan '
                          + 'tidak bisa dipastikan mana milik pesan ini; '
                          + 'unduhan dibatalkan agar tidak tertukar');
                      }
                      if (hit.url) {
                        slog('watchdog memakai URL indeks media nama='
                          + (hit.fileBase || '?') + ' ' + schemeHost(hit.url));
                        await downloadMediaUrl(hit.url, true,
                          hit.fileBase || candidateFileBase);
                        return;
                      }
                      // Blob video tertangkap diikat ke pesan ini
                      // lewat nama persis / durasi+rasio tunggal /
                      // urutan thumbnail=blob. Ambigu = berhenti
                      // menyebut bukti yang kurang, tidak menebak.
                      const bound = await bindSiteVideoBlob();
                      if (bound.entry) {
                        slog('watchdog memakai blob video #' + bound.entry.seq
                          + ' ikatan=' + bound.reason
                          + ' ukuran=' + bound.entry.size);
                        saveBlob(bound.entry.blob, nameForType(
                          bound.entry.name || bound.entry.originName
                            || candidateFileBase || 'muse-video',
                          bound.entry.blob.type, 'muse-video.mp4'));
                        return;
                      }
                      if (bound.ambiguous) {
                        throw new Error('ada ' + bound.ambiguous
                          + ' kelompok blob video tertangkap dan tidak '
                          + 'bisa dipastikan mana milik pesan ini ('
                          + (bound.missing || 'bukti ikatan kurang')
                          + '); unduhan dibatalkan agar tidak tertukar');
                      }
                    }
                    if (respErr && !candidateMediaUrl) throw respErr;
                    if (!candidateMediaUrl) {
                      throw new Error(candidateExpectVideo
                        ? 'konteksnya video tetapi sumber video tidak ditemukan '
                          + 'di respons Save, indeks media halaman, maupun halaman (kunci respons dan '
                          + 'kandidat tercatat di log), unduhan dibatalkan agar '
                          + 'tidak menyimpan gambar poster/thumbnail'
                        : candidateUncertain
                          ? 'media yang mau disimpan tidak yakin (kandidat tercatat di log), '
                            + 'unduhan dibatalkan agar tidak menyimpan berkas yang salah'
                          : 'media tidak ditemukan di halaman');
                    }
                    const fallbackName = candidateFileBase
                      ? candidateFileBase + (candidateMediaKind === 'img' ? '.jpg' : '.mp4')
                      : candidateMediaKind === 'img'
                        ? 'muse-image.jpg' : 'muse-video.mp4';
                    if (candidateMediaUrl.startsWith('blob:') || candidateMediaUrl.startsWith('data:')) {
                      triggerDownload(candidateMediaUrl, fallbackName);
                      return;
                    }
                    // Fetch di webview akun ini: keluar lewat
                    // proxy/jembatan akun yang sama. Gagal = berhenti
                    // dengan notice, TANPA fallback IP rumah.
                    internalFetchDepth++;
                    let resp;
                    try {
                      resp = await fetch(candidateMediaUrl, { credentials: 'include' });
                    } finally { internalFetchDepth--; }
                    const ct = resp.headers.get('content-type') || '';
                    const cd = resp.headers.get('content-disposition') || '';
                    slog('watchdog fetch ' + schemeHost(candidateMediaUrl)
                      + ' status=' + resp.status + ' tipe=' + ct
                      + ' disposition=' + Boolean(cd));
                    if (!resp.ok) throw new Error('HTTP ' + resp.status);
                    if (candidateExpectVideo && /^image\//i.test(ct)) {
                      throw new Error('hasil unduhan ternyata gambar (' + ct
                        + '), bukan video; dibatalkan agar tidak menyimpan poster');
                    }
                    const blob = await resp.blob();
                    saveBlob(blob, nameForType(
                      fileNameFrom(candidateMediaUrl, cd, fallbackName), ct, fallbackName));
                  } catch (err) {
                    // Unduhan situs tiba belakangan: batalkan notice
                    // gagal, jangan unduh dobel.
                    if (sitePathwayAt >= clickedAt) {
                      slog('watchdog: jalur situs tiba belakangan, notice gagal dibatalkan');
                      return;
                    }
                    saveNotice('Save gagal: ' + String(err && err.message || err)
                      + '. Unduhan dihentikan, tidak dialihkan ke koneksi langsung.');
                  }
                })();
              };
              watchdogTimer = setTimeout(check, 3500);
            }
          }
        } catch (_) {}
      }, true);
      // Diagnosis play terpisah dari Save: catat peristiwa elemen
      // video NON-avatar (play/playing/pause/error/stalled/waiting/
      // canplay) + readyState/networkState/kode error, hanya
      // skema+host sumber. Dari log berikutnya terbukti apakah
      // penampil membuat elemen video dan apakah play jalan,
      // tertahan jaringan/proxy, atau error codec/sumber.
      try {
        ['play', 'playing', 'pause', 'canplay', 'waiting', 'stalled', 'error']
          .forEach((type) => {
            document.addEventListener(type, (ev) => {
              try {
                const v = ev.target;
                if (!v || v.tagName !== 'VIDEO' || isHatchAvatarMedia(v)) return;
                const srcs = videoSourcesOf(v);
                slog('peristiwa video ' + type
                  + ' readyState=' + v.readyState
                  + ' networkState=' + v.networkState
                  + ' paused=' + v.paused
                  + ' durasi=' + (isFinite(v.duration) ? Math.round(v.duration) : '?')
                  + ' error=' + (v.error ? v.error.code : 'tidak-ada')
                  + ' sumber=' + (srcs.length ? schemeHost(srcs[0]) : 'tidak-ada'));
              } catch (_) {}
            }, true);
          });
      } catch (_) {}
      // Diagnosis play manual: klik thumbnail/tombol play di luar
      // Save dicatat isi penampilnya sesudah jeda, supaya log
      // membuktikan apakah penampil membuat elemen video saat user
      // sendiri yang membuka, atau berhenti di poster saja.
      try {
        document.addEventListener('click', (ev) => {
          try {
            if (inSaveWindow()) return;
            const t = ev.target;
            if (!t || !t.closest) return;
            const btn = t.closest('button, [role="button"]');
            const bl = btn ? String(btn.getAttribute('aria-label')
              || btn.textContent || '') : '';
            const media = t.closest('img, video, canvas');
            const isPlay = /\b(play|putar)\b/i.test(bl);
            if (!isPlay && !media) return;
            if (media && isHatchAvatarMedia(media)) return;
            const r = (media || btn).getBoundingClientRect();
            if (r.width < 80 || r.height < 80) return;
            slog('klik media/play manual label="' + bl.replace(/\s+/g, ' ').trim().slice(0, 30)
              + '" media=' + (media ? media.tagName.toLowerCase() : 'tidak-ada'));
            setTimeout(() => describeViewer('play-manual+800ms'), 800);
            setTimeout(() => describeViewer('play-manual+3s'), 3000);
          } catch (_) {}
        }, true);
      } catch (_) {}
      // Instrumentasi jalur Save yang lolos dari shim: fetch/XHR/
      // createObjectURL/error hanya dicatat dalam jendela sesudah klik
      // Save (skema+host saja, tanpa path/query bertoken).
      try {
        const origFetch2 = window.fetch.bind(window);
        window.fetch = function (input, init) {
          const url = typeof input === 'string' ? input : (input && input.url) || '';
          const method = String((init && init.method) || (input && input.method) || 'GET').toUpperCase();
          const watch = inSaveWindow() && internalFetchDepth === 0;
          if (watch) { saveInflight++; slog('fetch sesudah Save ' + method + ' ' + schemeHost(url)); }
          const p = origFetch2(input, init);
          if (internalFetchDepth === 0) p.then((resp) => {
            if (watch) {
              saveInflight = Math.max(0, saveInflight - 1);
              try {
                slog('fetch selesai ' + schemeHost(url) + ' status=' + resp.status
                  + ' tipe=' + (resp.headers.get('content-type') || '')
                  + ' disposition=' + Boolean(resp.headers.get('content-disposition')));
              } catch (_) {}
            }
            // SEMUA respons situs dipindai untuk indeks media
            // halaman (clone, tidak mengganggu situs); hanya
            // respons sesudah Save yang dicatat rinci.
            if (resp && resp.ok) captureFetchResponse(resp, url, method, watch);
          }).catch((err) => {
            if (watch) {
              saveInflight = Math.max(0, saveInflight - 1);
              slog('fetch gagal ' + schemeHost(url) + ': ' + String(err && err.message || err));
            }
          });
          return p;
        };
      } catch (err) { slog('instrumentasi fetch gagal: ' + String(err && err.message || err)); }
      try {
        const origXhrOpen = XMLHttpRequest.prototype.open;
        const origXhrSend = XMLHttpRequest.prototype.send;
        XMLHttpRequest.prototype.open = function (method, url) {
          this.__museSaveUrl = String(url || '');
          this.__museSaveMethod = String(method || 'GET').toUpperCase();
          return origXhrOpen.apply(this, arguments);
        };
        XMLHttpRequest.prototype.send = function () {
          const watchXhr = inSaveWindow();
          if (internalFetchDepth === 0) {
            if (watchXhr) {
              saveInflight++;
              slog('XHR sesudah Save ' + this.__museSaveMethod + ' ' + schemeHost(this.__museSaveUrl));
            }
            this.addEventListener('loadend', () => {
              if (watchXhr) saveInflight = Math.max(0, saveInflight - 1);
              try {
                if (watchXhr) slog('XHR selesai ' + schemeHost(this.__museSaveUrl) + ' status=' + this.status
                  + ' tipe=' + (this.getResponseHeader('content-type') || '')
                  + ' disposition=' + Boolean(this.getResponseHeader('content-disposition')));
                if (this.status >= 200 && this.status < 300) {
                  const rt = this.responseType;
                  if ((rt === '' || rt === 'text') && typeof this.responseText === 'string') {
                    if (this.responseText.length <= 5000000) collectSaveResponseUrls(this.responseText,
                      'XHR ' + this.__museSaveMethod + ' '
                      + schemeHost(this.__museSaveUrl)
                      + ' ukuran=' + this.responseText.length, watchXhr);
                  } else if (rt === 'json' && this.response) {
                    collectSaveResponseUrls(JSON.stringify(this.response),
                      'XHR ' + this.__museSaveMethod + ' '
                      + schemeHost(this.__museSaveUrl), watchXhr);
                  } else if (rt === 'blob' && this.response
                    && this.response.size > 20000
                    && /^video\/|octet-stream/i.test(this.response.type || '')) {
                    registerSiteVideoBlob(this.response, '', {
                      label: 'XHR ' + this.__museSaveMethod + ' '
                        + schemeHost(this.__museSaveUrl),
                      name: fileBaseFromUrl(this.__museSaveUrl)
                    });
                    if (watchXhr && (!candidateExpectVideo
                      || /^video\/|octet-stream/i.test(this.response.type || ''))) {
                      candidateBlob = this.response; candidateBlobAt = Date.now();
                      slog('XHR blob sesudah Save tipe=' + (this.response.type || '')
                        + ' ukuran=' + this.response.size);
                    }
                  }
                }
              } catch (_) {}
            });
          }
          return origXhrSend.apply(this, arguments);
        };
      } catch (err) { slog('instrumentasi XHR gagal: ' + String(err && err.message || err)); }
      try {
        const origCreateObjectURL = URL.createObjectURL.bind(URL);
        URL.createObjectURL = function (obj) {
          const url = origCreateObjectURL(obj);
          try {
            if (obj && typeof obj === 'object' && 'size' in obj
              && obj.size > 20000 && /^video\//i.test(String(obj.type || ''))) {
              registerSiteVideoBlob(obj, url, null);
            }
            if (inSaveWindow() && obj && typeof obj === 'object' && 'size' in obj) {
              slog('createObjectURL sesudah Save tipe=' + (obj.type || '') + ' ukuran=' + obj.size);
              // Blob video besar sesudah Save adalah bukti situs sedang
              // mengunduh sendiri (log 12:23 UTC: blob 18,7MB tiba 12
              // detik sesudah Save, anchor menyusul): jangan diganggu,
              // watchdog menunggu anchor situs, bukan unduh dobel.
              if (obj.size > 1000000 && /^video\//i.test(String(obj.type || ''))) {
                siteLargeBlobAt = Date.now();
                markPathway('blob video besar situs ukuran=' + obj.size);
              }
              const bt = String(obj.type || '');
              if (obj.size > 20000 && (candidateExpectVideo
                ? (/^video\//i.test(bt) || /octet-stream/i.test(bt) || bt === '')
                : true)) {
                candidateBlob = obj; candidateBlobAt = Date.now();
              }
            }
          } catch (_) {}
          return url;
        };
      } catch (_) {}
      window.addEventListener('error', (ev) => {
        if (inSaveWindow()) slog('error halaman sesudah Save: ' + String(ev.message || '').slice(0, 160));
      }, true);
      window.addEventListener('unhandledrejection', (ev) => {
        if (inSaveWindow()) slog('promise ditolak sesudah Save: '
          + String(ev.reason && ev.reason.message || ev.reason || '').slice(0, 160));
      });
      document.addEventListener('submit', (ev) => {
        try {
          const f = ev.target;
          if (inSaveWindow() && f) slog('form submit sesudah Save ' + String(f.method || 'get').toUpperCase()
            + ' ' + schemeHost(f.action || location.href));
        } catch (_) {}
      }, true);
      // showSaveFilePicker -> handle palsu yang menampung tulisan lalu
      // mengunduhnya lewat handler aplikasi saat close(). Nama dan
      // tipe dari options situs dipertahankan. Permukaan API dibuat
      // lengkap (getWriter, seek/truncate, query/requestPermission):
      // situs yang memakai writable.getWriter() sebelumnya kena
      // TypeError yang ditelan diam-diam sehingga Save tidak jalan.
      try {
        const nativePicker = typeof window.showSaveFilePicker === 'function'
          ? window.showSaveFilePicker.bind(window) : null;
        window.__museNativeSavePicker = nativePicker;
        window.showSaveFilePicker = async (options) => {
          const opts = options || {};
          const name = String(opts.suggestedName || 'muse-file');
          let mime = '';
          try {
            const accept = opts.types && opts.types[0] && opts.types[0].accept;
            if (accept) mime = Object.keys(accept)[0] || '';
          } catch (_) {}
          markPathway('showSaveFilePicker');
          slog('showSaveFilePicker dipanggil nama=' + name + ' mime=' + mime);
          const parts = [];
          let closed = false;
          let written = 0;
          const writeChunk = async (chunk) => {
            if (closed) throw new Error('writable closed');
            const data = chunk && typeof chunk === 'object' && 'type' in chunk && chunk.type === 'write'
              ? chunk.data : chunk;
            if (data !== undefined && data !== null) {
              parts.push(data);
              try {
                written += typeof data === 'string' ? data.length
                  : (data.size || data.byteLength || 0);
              } catch (_) {}
            }
          };
          const closeWritable = async () => {
            if (closed) return;
            closed = true;
            slog('picker close: bagian=' + parts.length + ' byte=' + written);
            saveBlob(new Blob(parts, mime ? { type: mime } : undefined), name);
          };
          const writable = {
            write: writeChunk,
            seek: async () => {},
            truncate: async () => { parts.length = 0; written = 0; },
            abort: async () => {
              closed = true; parts.length = 0;
              slog('picker abort');
            },
            close: closeWritable,
            getWriter: () => ({
              write: writeChunk,
              close: closeWritable,
              abort: async () => { closed = true; parts.length = 0; },
              releaseLock: () => {},
              ready: Promise.resolve(),
              desiredSize: 1
            })
          };
          return {
            kind: 'file',
            name,
            createWritable: async () => writable,
            getFile: async () => new File(parts, name, mime ? { type: mime } : undefined),
            queryPermission: async () => 'granted',
            requestPermission: async () => 'granted',
            isSameEntry: async () => false,
            remove: async () => { slog('picker handle.remove dipanggil (diabaikan)'); },
            move: async () => { slog('picker handle.move dipanggil (diabaikan)'); }
          };
        };
      } catch (err) {
        slog('pasang shim picker gagal: ' + String(err && err.message || err));
      }
      // Anchor blob/data yang diklik programatik tanpa ditempel ke DOM
      // tidak pernah mencapai listener document (event-nya tidak
      // merambat ke document), dan klik anchor lepas seperti itu tidak
      // selalu memulai unduhan di WebView2. Tangkap di prototipenya.
      try {
        const origAnchorClick = HTMLAnchorElement.prototype.click;
        HTMLAnchorElement.prototype.click = function () {
          try {
            if (!(this.dataset && this.dataset.museSaveShim === '1')) {
              const href = this.href || '';
              if (inSaveWindow()) {
                slog('anchor.click ' + schemeHost(href)
                  + ' download="' + (this.getAttribute('download') || '')
                  + '" target=' + (this.target || '')
                  + ' connected=' + this.isConnected);
                if (this.hasAttribute('download') || this.target === '_blank') {
                  markPathway('anchor.click');
                }
              }
              const isBlobData = href.startsWith('blob:') || href.startsWith('data:');
              if (isBlobData && (this.hasAttribute('download')
                || this.target === '_blank' || !this.isConnected)) {
                triggerDownload(href, this.getAttribute('download') || '');
                return;
              }
              // Anchor https lepas ber-atribut download: klik aslinya
              // tidak selalu memulai unduhan di WebView2. Unduh lewat
              // anchor shim di webview yang sama (proxy akun ini).
              if (!this.isConnected && this.hasAttribute('download')
                && /^https?:\/\//i.test(href)) {
                triggerDownload(href, this.getAttribute('download') || fileNameFrom(href, ''));
                return;
              }
            }
          } catch (err) {
            slog('anchor.click patch error: ' + String(err && err.message || err));
          }
          return origAnchorClick.call(this);
        };
      } catch (err) {
        slog('pasang patch anchor.click gagal: ' + String(err && err.message || err));
      }
      // Tautan unduhan blob/data yang membuka jendela baru: unduh di
      // frame ini saja, blob-nya hanya valid di origin/frame pembuat.
      document.addEventListener('click', (ev) => {
        try {
          const a = ev.target && ev.target.closest ? ev.target.closest('a[href]') : null;
          if (!a) return;
          if (a.dataset && a.dataset.museSaveShim === '1') return;
          const href = a.href || '';
          const isBlobData = href.startsWith('blob:') || href.startsWith('data:');
          if (isBlobData) {
            if (a.hasAttribute('download') || a.target === '_blank') {
              slog('klik tautan blob/data download="'
                + (a.getAttribute('download') || '') + '"');
              ev.preventDefault();
              ev.stopPropagation();
              triggerDownload(href, a.getAttribute('download') || '');
            }
            return;
          }
          // Tautan https cross-origin ber-atribut download: browser
          // mengabaikan atribut download untuk cross-origin, jadi klik
          // hanya menavigasi/pratinjau dan tidak mengunduh. Ambil
          // berkasnya (tetap lewat proxy akun ini) lalu unduh sebagai
          // blob; bila fetch ditolak CORS, jatuhkan ke perilaku bawaan
          // jendela baru supaya server ber-Content-Disposition tetap
          // mengunduh dan kegagalan tidak diam-diam.
          if (a.hasAttribute('download') && /^https?:\/\//i.test(href)) {
            let sameOrigin = false;
            let targetHost = '';
            try {
              const u = new URL(href);
              sameOrigin = u.origin === location.origin;
              targetHost = u.hostname;
            } catch (_) {}
            if (sameOrigin) {
              // Sebelumnya dibiarkan bawaan dan ternyata tidak sampai
              // on_download. Ambil sendiri di webview ini (proxy akun
              // yang sama); gagal = notice + berhenti, tanpa fallback
              // koneksi langsung.
              slog('klik tautan unduhan same-origin host=' + targetHost
                + ', mengambil via fetch');
              ev.preventDefault();
              ev.stopPropagation();
              markPathway('tautan same-origin');
              const name2 = a.getAttribute('download') || '';
              (async () => {
                try {
                  const resp = await fetch(href, { credentials: 'include' });
                  const cd = resp.headers.get('content-disposition') || '';
                  slog('fetch same-origin status=' + resp.status
                    + ' disposition=' + Boolean(cd));
                  if (!resp.ok) throw new Error('HTTP ' + resp.status);
                  saveBlob(await resp.blob(), name2 || fileNameFrom(href, cd));
                } catch (err) {
                  saveNotice('Save gagal: ' + String(err && err.message || err)
                    + '. Unduhan dihentikan, tidak dialihkan ke koneksi langsung.');
                }
              })();
              return;
            }
            slog('klik tautan unduhan cross-origin host=' + targetHost
              + ', mengambil via fetch');
            ev.preventDefault();
            ev.stopPropagation();
            const name = a.getAttribute('download') || '';
            (async () => {
              try {
                const resp = await fetch(href, { credentials: 'include' });
                slog('fetch unduhan host=' + targetHost + ' status=' + resp.status);
                if (!resp.ok) throw new Error('HTTP ' + resp.status);
                const blob = await resp.blob();
                let fileName = name;
                if (!fileName) {
                  try { fileName = decodeURIComponent(new URL(href).pathname.split('/').pop() || ''); } catch (_) {}
                }
                saveBlob(blob, fileName || 'muse-file');
              } catch (err) {
                saveNotice('Save gagal diambil langsung, membuka tautan aslinya di jendela akun ini: '
                  + String(err && err.message || err));
                const b = document.createElement('a');
                b.href = href;
                b.target = '_blank';
                b.rel = 'noopener';
                b.dataset.museSaveShim = '1';
                b.style.display = 'none';
                (document.body || document.documentElement).appendChild(b);
                b.click();
                setTimeout(() => { try { b.remove(); } catch (_) {} }, 4000);
              }
            })();
          }
        } catch (err) {
          slog('listener klik shim error: ' + String(err && err.message || err));
        }
      }, true);
      // window.open(blob:/data:) dari menu Save diperlakukan sama;
      // URL https (connect/OAuth) tidak disentuh.
      try {
        const origOpen = window.open.bind(window);
        window.open = function (url, target, features) {
          try {
            const u = String(url || '');
            if (inSaveWindow()) {
              slog('window.open sesudah Save ' + schemeHost(u)
                + ' target=' + String(target || ''));
              markPathway('window.open');
            }
            if (u.startsWith('blob:') || u.startsWith('data:')) {
              slog('window.open ' + u.split(':')[0] + ': -> unduh di frame ini');
              triggerDownload(u, '');
              return null;
            }
          } catch (_) {}
          return origOpen(url, target, features);
        };
      } catch (_) {}
      // Web Share: WebView2/Edge di Windows bisa saja menyediakan
      // navigator.share tetapi canShare({files}) menolak berkas,
      // sehingga situs menonaktifkan menu More/Save. Bungkus selalu:
      // canShare menjawab true untuk berkas/tautan/teks, share berkas
      // disimpan ke folder tujuan, share teks/tautan dicoba native
      // dulu lalu jatuh ke clipboard. Kegagalan tidak diam-diam.
      try {
        const nativeShare = typeof navigator.share === 'function'
          ? navigator.share.bind(navigator) : null;
        let canShareLogged = false;
        navigator.canShare = (data) => {
          const ok = Boolean(data
            && ((data.files && data.files.length) || data.url || data.text || data.title));
          if (inSaveWindow() && !canShareLogged) {
            canShareLogged = true;
            slog('canShare dipanggil berkas=' + (data && data.files ? data.files.length : 0)
              + ' hasil=' + ok);
          }
          return ok;
        };
        navigator.share = async (data) => {
          const d = data || {};
          markPathway('navigator.share');
          slog('navigator.share dipanggil berkas='
            + (d.files ? d.files.length : 0)
            + ' url=' + Boolean(d.url) + ' teks=' + Boolean(d.text));
          if (d.files && d.files.length) {
            for (const f of d.files) saveBlob(f, f.name || 'muse-file');
            return;
          }
          if (nativeShare) {
            try { await nativeShare(d); return; } catch (err) {
              if (err && err.name === 'AbortError') throw err;
              slog('share native gagal: ' + String(err && err.message || err));
            }
          }
          const text = [d.title, d.text, d.url].filter(Boolean).join('\n');
          if (text && navigator.clipboard && navigator.clipboard.writeText) {
            await navigator.clipboard.writeText(text);
            saveNotice('Tautan disalin ke clipboard.');
            return;
          }
          saveNotice('Save/Share tidak tersedia di jendela ini.');
          throw new Error('share tidak tersedia');
        };
      } catch (err) {
        slog('pasang shim share gagal: ' + String(err && err.message || err));
      }
    } catch (_) {}
  })();"####;

pub const RUNTIME_INIT_JS: &str = r####"  (() => {
    try {
      if (location.protocol !== 'https:') return;
      if (window !== window.top) return;
      if (window.__museRuntimeInstalled) return;
      window.__museRuntimeInstalled = true;

      const initHost = (location.hostname || '').toLowerCase();
      const isMuseHost = initHost === 'muse.ai' || initHost.endsWith('.muse.ai');

      const origFetch = window.fetch;
      const authCheck = window.__museAuthCheck || { status: 'unknown', reason: '', checkedAt: 0, inflight: false };
      window.__museAuthCheck = authCheck;

      const markAuthInvalid = (reason) => {
        authCheck.status = 'invalid'; authCheck.reason = String(reason || 'unauthorized'); authCheck.checkedAt = Date.now();
        window.__museQuota = null; window.__museQuotaDetail = null;
        try { localStorage.removeItem('__muse_cached_quota__'); localStorage.removeItem('__muse_cached_quota_detail_v2__'); } catch (_) {}
      };
      const markAuthOk = () => { authCheck.status = 'ok'; authCheck.reason = ''; authCheck.checkedAt = Date.now(); authCheck.failStreak = 0; };

      const BAD_EMAIL_RE = /^(?:support|privacy|help|legal|press|noreply|no-reply|info|security|contact|abuse|feedback|sales|terms|hello|team|admin|postmaster|notifications)@/i;
      const EMAIL_RE = /^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$/;
      const PROVIDER_EMAIL_RE = /@(?:[a-z0-9-]+\.)?(?:muse\.ai|meta\.com|facebook\.com)$/i;
      const BAD_NAME_RE = /^(?:Meta|Muse|Button|Settings|Profile|Account|User|Avatar|Loading|Unknown|Hatch|Home|Chat|New Chat|Log in|Sign up|待登录账号|已登录账号|通用|设置)$/i;
      const isGoodEmail = (s) => typeof s === 'string' && EMAIL_RE.test(s.trim().toLowerCase()) && !BAD_EMAIL_RE.test(s.trim().toLowerCase()) && !s.toLowerCase().endsWith('@example.com') && !s.toLowerCase().endsWith('@sentry.io');
      const recordApiEmail = (raw) => {
        if (!isGoodEmail(raw)) return;
        const clean = raw.trim().toLowerCase();
        if (!window.__museApiEmail || (PROVIDER_EMAIL_RE.test(window.__museApiEmail) && !PROVIDER_EMAIL_RE.test(clean))) window.__museApiEmail = clean;
      };
      const recordApiName = (raw) => {
        if (typeof raw !== 'string') return;
        const clean = raw.replace(/\s+/g, ' ').trim();
        if (clean.length < 2 || clean.length > 60 || /^https?:\/\//i.test(clean) || /^\d+$/.test(clean) || BAD_NAME_RE.test(clean)) return;
        if (!window.__museApiName) window.__museApiName = clean;
      };

      // Track email/phone typed into login form so identity is immediately known upon login
      document.addEventListener('input', (ev) => {
        try {
          const el = ev.target;
          if (!el || el.tagName !== 'INPUT') return;
          const t = (el.type || '').toLowerCase();
          const n = ((el.name || '') + ' ' + (el.id || '') + ' ' + (el.placeholder || '')).toLowerCase();
          if (t === 'email' || /email|邮箱|mail/.test(n)) {
            const v = (el.value || '').trim();
            if (isGoodEmail(v)) window.__museTypedEmail = v.toLowerCase();
          }
        } catch (_) {}
      }, true);

      const setQuota = (text, pct) => {
        if (!text) return;
        const cleanPct = typeof pct === 'number' && Number.isFinite(pct) ? Math.max(0, Math.min(100, Math.round(pct))) : null;
        const obj = { text: String(text).slice(0, 48), pct: cleanPct };
        window.__museQuota = obj;
        try { localStorage.setItem('__muse_cached_quota__', JSON.stringify(obj)); } catch (_) {}
      };
      const saveDetail = (detail) => {
        if (!detail || !detail.planLabel) return;
        window.__museQuotaDetail = detail;
        try { localStorage.setItem('__muse_cached_quota_detail_v2__', JSON.stringify(detail)); } catch (_) {}
        const rem = typeof detail.planUsedPercent === 'number' ? Math.max(0, Math.min(100, 100 - detail.planUsedPercent)) : null;
        setQuota(detail.planValue || detail.planLabel, rem);
      };
      window.__museSaveDetail = saveDetail;

      const mapMuseSub = (node) => {
        if (!node || typeof node !== 'object') return null;
        const s = (node.subscription && typeof node.subscription === 'object' && node.subscription.usage) ? node.subscription : node;
        const u = s.usage;
        if (!u || typeof u !== 'object') return null;
        if (!('state' in u) && !('percentUsed' in u) && !('percent_used' in u) && !('quotaStatus' in u) && !('quota_status' in u)) return null;
        const subType = s.subscriptionType || s.subscription_type || '';
        const tierName = (s.tier && typeof s.tier.name === 'string' && s.tier.name.trim()) || '';
        const planLabel = (typeof s.usageRowLabel === 'string' && s.usageRowLabel.trim()) || (typeof s.usage_row_label === 'string' && s.usage_row_label.trim()) || tierName || (subType === 'PAID' ? '订阅版' : subType === 'FREE' ? '免费版' : '基础额度');
        const rawPct = typeof u.percentUsed === 'number' ? u.percentUsed : u.percent_used;
        const qStatus = u.quotaStatus || u.quota_status || '';
        let planUsedPercent = null;
        if (u.state !== 'UNLIMITED' && typeof rawPct === 'number' && Number.isFinite(rawPct)) planUsedPercent = Math.max(0, Math.min(100, Math.round(rawPct)));
        else if (qStatus === 'DEPLETED') planUsedPercent = 100;
        const rawVal = (typeof s.usageRowValueLabel === 'string' && s.usageRowValueLabel.trim()) || (typeof s.usage_row_value_label === 'string' && s.usage_row_value_label.trim()) || '';
        const planValue = rawVal || (u.state === 'UNLIMITED' ? '无限额度' : planUsedPercent !== null ? ('已使用 ' + planUsedPercent + '%') : qStatus === 'DEPLETED' ? '已用尽' : qStatus === 'LOW' ? '额度偏低' : '额度充足');
        let planSubtext = (typeof s.statusSubtitle === 'string' && s.statusSubtitle.trim()) || (typeof s.usageRowFooter === 'string' && s.usageRowFooter.trim()) || null;
        if (!planSubtext) {
          const rawReset = u.resetsAt ?? u.resets_at;
          if (typeof rawReset === 'number' && rawReset > 1000000000) {
            const d = new Date(rawReset > 100000000000 ? rawReset : rawReset * 1000);
            if (!Number.isNaN(d.getTime())) planSubtext = '将在 ' + (d.getMonth() + 1) + '月' + d.getDate() + '日重置';
          }
        }
        const topupVal = (typeof s.topupRowValueLabel === 'string' && s.topupRowValueLabel.trim()) || '';
        const topupBal = typeof s.topupBalance === 'number' ? s.topupBalance : s.topup_balance;
        const topupTot = typeof s.topupTotal === 'number' ? s.topupTotal : s.topup_total;
        let extraLabel = null, extraValue = null, extraSubtext = null, extraUsedPercent = null;
        if (topupVal || (typeof topupTot === 'number' && topupTot > 0)) {
          extraLabel = (typeof s.topupRowLabel === 'string' && s.topupRowLabel.trim()) || '额外的使用额度';
          if (typeof topupTot === 'number' && topupTot > 0 && typeof topupBal === 'number') extraUsedPercent = Math.max(0, Math.min(100, Math.round(((topupTot - topupBal) / topupTot) * 100)));
          else if (topupVal) {
            const mp = topupVal.match(/(\d{1,3})\s*%/);
            if (mp) extraUsedPercent = Math.max(0, Math.min(100, parseInt(mp[1], 10)));
          }
          extraValue = topupVal || (extraUsedPercent !== null ? ('已使用 ' + extraUsedPercent + '%') : null);
          extraSubtext = '从不过期';
        }
        return { planLabel, planValue, planSubtext, planUsedPercent, extraLabel, extraValue, extraSubtext, extraUsedPercent };
      };

      const SKIP_INSPECT_KEYS = new Set([
        'messages', 'message', 'conversation', 'conversations', 'turns', 'history', 'content', 'contents',
        'prompt', 'prompts', 'choices', 'parts', 'examples', 'samples', 'suggestions', 'tool_calls', 'toolCalls', 'delta', 'deltas',
        // Never inspect third-party connected mailboxes / OAuth integrations / MCP connectors as the Meta login email
        'integrations', 'integration', 'connectors', 'connector', 'connected_accounts', 'connectedAccounts',
        'linked_accounts', 'linkedAccounts', 'third_party_accounts', 'thirdPartyAccounts',
        'oauth_accounts', 'oauthAccounts', 'external_accounts', 'externalAccounts',
        'mailboxes', 'mailbox', 'mail_accounts', 'mailAccounts', 'gmail', 'smtp', 'imap',
        'connections', 'connection', 'apps', 'tools', 'plugins', 'mcp', 'mcp_servers', 'mcpServers',
        'channels', 'channel', 'webhooks', 'recipients', 'senders', 'emails', 'from', 'to', 'cc', 'bcc'
      ]);
      const INTEGRATION_VAL_RE = /gmail|outlook|imap|smtp|oauth|connector|integration|mcp|calendar|drive|slack|notion|github|discord|telegram|whatsapp|mailbox|mail_account|email_tool/i;
      const isIntegrationObj = (node) => {
        if ('provider' in node || 'provider_id' in node || 'providerId' in node || 'connector_id' in node || 'connectorId' in node ||
            'integration_id' in node || 'integrationId' in node || 'oauth_provider' in node || 'oauthProvider' in node ||
            'scopes' in node || 'smtp_host' in node || 'imap_host' in node || 'mailbox_id' in node || 'mailboxId' in node ||
            'mcp_server' in node || 'mcpServer' in node || 'connection_id' in node || 'connectionId' in node) return true;
        for (const k of ['type', 'kind', 'service', 'app', 'source', 'tool', 'tool_name', 'toolName', 'connector', 'integration']) {
          if (typeof node[k] === 'string' && INTEGRATION_VAL_RE.test(node[k])) return true;
        }
        return false;
      };
      const EXPLICIT_EMAIL_KEYS = [
        'user_email', 'userEmail', 'primary_email', 'primaryEmail',
        'billing_email', 'billingEmail', 'customer_email', 'customerEmail',
        'login_email', 'loginEmail', 'account_email', 'accountEmail',
        'verified_email', 'verifiedEmail'
      ];
      const inspectNode = (node, depth, skipSub) => {
        if (!node || typeof node !== 'object' || depth > 10) return;
        if (Array.isArray(node)) { for (let i = 0; i < node.length && i < 30; i++) inspectNode(node[i], depth + 1, skipSub); return; }
        const integrationNode = isIntegrationObj(node);
        const looksLikeUserObj = !integrationNode && (
          'user_id' in node || 'userId' in node || 'viewer_id' in node || 'viewerId' in node ||
          'subscription' in node || 'subscriptionType' in node || 'subscription_type' in node ||
          'is_authenticated' in node || 'authenticated' in node
        );
        if (!integrationNode) {
          for (const ek of EXPLICIT_EMAIL_KEYS) {
            if (typeof node[ek] === 'string' && node[ek].includes('@')) recordApiEmail(node[ek]);
          }
          if (looksLikeUserObj && typeof node.email === 'string' && node.email.includes('@')) {
            recordApiEmail(node.email);
          }
        }
        if (looksLikeUserObj) {
          for (const nk of ['display_name', 'displayName', 'full_name', 'fullName', 'username', 'user_name', 'userName', 'preferred_username']) {
            if (typeof node[nk] === 'string') recordApiName(node[nk]);
          }
          if (typeof node.avatar_url === 'string' && node.avatar_url.startsWith('http')) window.__museApiAvatar = node.avatar_url;
          if (typeof node.picture === 'string' && node.picture.startsWith('http')) window.__museApiAvatar = node.picture;
        }
        let nextSkip = Boolean(skipSub);
        if (!nextSkip) { const mapped = mapMuseSub(node); if (mapped) { saveDetail(mapped); nextSkip = true; } }
        const remCredits = node.remaining_credits ?? node.credits_remaining ?? node.credit_balance ?? node.quota_remaining;
        if (typeof remCredits === 'number' && Number.isFinite(remCredits)) {
          const total = node.total_credits ?? node.monthly_limit ?? node.quota_limit;
          if (typeof total === 'number' && total > 0) {
            const pct = Math.max(0, Math.min(100, Math.round((remCredits / total) * 100)));
            setQuota('剩余 ' + remCredits + '/' + total, pct);
          } else {
            setQuota('剩余额度 ' + remCredits, null);
          }
        }
        if (node.code === 'out_of_credits' || node.error === 'rate_limit_exceeded') {
          setQuota('额度已用尽', 0);
        }
        const keys = Object.keys(node);
        for (let i = 0; i < keys.length && i < 40; i++) {
          const k = keys[i];
          if (SKIP_INSPECT_KEYS.has(k)) continue;
          const v = node[k];
          if (v && typeof v === 'object') inspectNode(v, depth + 1, nextSkip);
        }
      };

      const inspectText = (txt) => {
        if (typeof txt !== 'string' || txt.length < 2 || txt.length > 180000) return;
        if (!/percent_used|percentUsed|quota_status|quotaStatus|usage_row_value_label|usageRowValueLabel|topup_balance|topupBalance|remaining_credits|credit_balance|out_of_credits|UNLIMITED|email|credits|allowance|balance|usage|tokens|billing|subscription|displayName|display_name/i.test(txt)) return;
        try { inspectNode(JSON.parse(txt), 0, false); return; } catch (_) {}
        const looksLikeConnectorPayload = /gmail|outlook|imap|smtp|oauth|connector|integration|connected_account|connectedAccount|mailbox|mcp_server|mcpServer/i.test(txt);
        if (txt.includes('@') && !looksLikeConnectorPayload) {
          const keyedEmailRe = /\\?"(?:user_email|userEmail|primary_email|primaryEmail|billing_email|billingEmail|customer_email|customerEmail|login_email|loginEmail|account_email|accountEmail|verified_email|verifiedEmail)\\?"\s*:\s*\\?"([a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,})\\?"/g;
          let km;
          while ((km = keyedEmailRe.exec(txt)) !== null) recordApiEmail(km[1]);
        }
        const lines = txt.split('\n');
        for (let i = 0; i < lines.length && i < 400; i++) {
          const idx = lines[i].indexOf(':');
          if (idx > 0 && idx < 16) {
            const rest = lines[i].slice(idx + 1).trim();
            if (rest.startsWith('{') || rest.startsWith('[')) { try { inspectNode(JSON.parse(rest), 0, false); } catch (_) {} }
          }
        }
      };

      const scanTpChunk = (chunk) => {
        if (!Array.isArray(chunk)) return;
        if (window.__museSubActionId && window.__musePreloadModId && window.__museSubModId) return;
        for (let i = 0; i < chunk.length; i++) {
          const item = chunk[i];
          if (Array.isArray(item)) { scanTpChunk(item); continue; }
          if (typeof item === 'function') {
            let src = ''; try { src = Function.prototype.toString.call(item); } catch (_) { continue; }
            if (src.includes('fetchSubscriptionAction')) {
              const mAct = src.match(/createServerReference\)\("([0-9a-f]{32,64})"[^)]*"fetchSubscriptionAction"\)/);
              if (mAct) window.__museSubActionId = mAct[1];
              if (i > 0 && typeof chunk[i - 1] === 'number') window.__museSubModId = chunk[i - 1];
            }
            if (src.includes('preloadHatchSettingsData')) {
              const mPre = src.match(/\.A\((\d+)\)\.then\(\(\{preloadHatchSettingsData\b/);
              if (mPre) window.__musePreloadModId = parseInt(mPre[1], 10);
            }
            if (src.includes('createServerReference')) {
              const reProf = /createServerReference\)\("([0-9a-f]{32,64})"[^)]*"((?:fetch|get)(?:User|Account|Profile|Viewer|Settings|Email|Identity|Me|CurrentUser|HatchUser|HatchProfile|HatchSettings|HatchEmail)[A-Za-z0-9_]*Action)"\)/g;
              let mp;
              while ((mp = reProf.exec(src)) !== null) {
                if (!Array.isArray(window.__museProfileActions)) window.__museProfileActions = [];
                if (!window.__museProfileActions.includes(mp[1]) && window.__museProfileActions.length < 6) {
                  window.__museProfileActions.push(mp[1]);
                }
              }
            }
          }
        }
      };

      // Critical: Hook globalThis.TURBOPACK getter/setter AND push() at document_start so chunks loaded later are ALWAYS intercepted!
      if (isMuseHost) {
        try {
          const tpArr = Array.isArray(globalThis.TURBOPACK) ? globalThis.TURBOPACK : [];
          tpArr.forEach((chunk) => { try { scanTpChunk(chunk); } catch (_) {} });
          const origArrPush = Array.prototype.push;
          tpArr.push = function(...items) {
            try { items.forEach((item) => { try { scanTpChunk(item); } catch (_) {} }); } catch (_) {}
            return origArrPush.apply(this, items);
          };
          let tpRuntime = (!Array.isArray(globalThis.TURBOPACK) && globalThis.TURBOPACK) ? globalThis.TURBOPACK : null;
          if (tpRuntime && typeof tpRuntime.push === 'function') {
            const origObjPush = tpRuntime.push.bind(tpRuntime);
            tpRuntime.push = function(...items) {
              try { items.forEach((item) => { try { scanTpChunk(item); } catch (_) {} }); } catch (_) {}
              return origObjPush(...items);
            };
          } else {
            Object.defineProperty(globalThis, 'TURBOPACK', {
              configurable: true,
              enumerable: true,
              get() { return tpRuntime || tpArr; },
              set(val) {
                if (val && typeof val === 'object' && !Array.isArray(val) && typeof val.push === 'function') {
                  const origPush = val.push.bind(val);
                  val.push = function(...items) {
                    try { items.forEach((item) => { try { scanTpChunk(item); } catch (_) {} }); } catch (_) {}
                    return origPush(...items);
                  };
                  tpRuntime = val;
                  setTimeout(() => {
                    if (typeof window.__museRefreshBackendQuota === 'function') window.__museRefreshBackendQuota(false);
                    if (typeof window.__museRefreshIdentity === 'function') window.__museRefreshIdentity();
                  }, 1200);
                } else {
                  tpRuntime = val;
                }
              }
            });
          }
        } catch (_) {}

        window.__museVerifySession = async (force) => {
          if (authCheck.inflight) return;
          const failStreak = authCheck.failStreak || 0;
          const cooldown = authCheck.status === 'ok' ? 120000 : (failStreak > 0 ? Math.min(300000, 60000 * Math.pow(2, failStreak - 1)) : 15000);
          if (!force && authCheck.checkedAt && Date.now() - authCheck.checkedAt < cooldown) return;
          const fetchFn = typeof origFetch === 'function' ? origFetch : window.fetch;
          if (typeof fetchFn !== 'function') return;
          authCheck.inflight = true;
          try {
            const r1 = await fetchFn.call(window, '/api/client-version', { credentials: 'same-origin', cache: 'no-store', headers: { Accept: 'application/json' } });
            if (r1 && r1.status === 401) { authCheck.failStreak = (authCheck.failStreak || 0) + 1; markAuthInvalid('client_version_401'); return; }
            if (r1 && r1.ok) {
              try { r1.clone().text().then(inspectText).catch(() => {}); } catch (_) {}
              const r2 = await fetchFn.call(window, '/api/auth/check', { method: 'POST', credentials: 'include', cache: 'no-store', headers: { Accept: 'application/json' } });
              if (r2 && (r2.status === 401 || r2.status === 403)) { authCheck.failStreak = (authCheck.failStreak || 0) + 1; markAuthInvalid('auth_check_' + r2.status); return; }
              if (r2 && r2.ok) { try { r2.clone().text().then(inspectText).catch(() => {}); } catch (_) {} markAuthOk(); return; }
            }
            authCheck.failStreak = (authCheck.failStreak || 0) + 1;
            authCheck.checkedAt = Date.now();
          } catch (_) { authCheck.failStreak = (authCheck.failStreak || 0) + 1; authCheck.checkedAt = Date.now(); }
          finally { authCheck.inflight = false; }
        };

        window.__museRefreshBackendQuota = async (force) => {
          if (window.__museQuotaInflight) return;
          if (window.__museQuotaLastFailed && window.__museQuotaAttemptAt && Date.now() - window.__museQuotaAttemptAt < 90000) return;
          if (!force && window.__museQuotaFetchedAt && Date.now() - window.__museQuotaFetchedAt < 90000) return;
          const tpGlobal = globalThis.TURBOPACK;
          if (!tpGlobal || Array.isArray(tpGlobal) || typeof tpGlobal.push !== 'function') return;
          window.__museQuotaAttemptAt = Date.now();
          window.__museQuotaLastFailed = true;
          window.__museQuotaInflight = true;
          try {
            if (!window.__museTp) {
              tpGlobal.push(['__muse_init__', 999999991, (ctx) => { window.__museTp = ctx; }]);
              tpGlobal.push(['__muse_run__', { otherChunks: [], runtimeModuleIds: [999999991] }]);
            }
            const tp = window.__museTp;
            if (!tp) return;
            if (!window.__museSubModId && !window.__musePreloadModId && !window.__museScriptsScanned) {
              window.__museScriptsScanned = true;
              for (const sc of Array.from(document.querySelectorAll('script[src*="/_next/static/"]'))) {
                if (!sc.src) continue;
                try {
                  const txt = await origFetch.call(window, sc.src, { cache: 'force-cache' }).then((r) => r.text());
                  const mPre = txt.match(/\.A\((\d+)\)\.then\(\(\{preloadHatchSettingsData\b/);
                  if (mPre) window.__musePreloadModId = parseInt(mPre[1], 10);
                  const mAct = txt.match(/createServerReference\)\("([0-9a-f]{32,64})"[^)]*"fetchSubscriptionAction"\)/);
                  if (mAct) window.__museSubActionId = mAct[1];
                  if (window.__musePreloadModId && window.__museSubActionId) break;
                } catch (_) {}
              }
            }
            if (!window.__museSubModId && window.__musePreloadModId && typeof tp.A === 'function') {
              await tp.A(window.__musePreloadModId).catch(() => {});
            }
            if (window.__museSubModId && typeof tp.i === 'function') {
              const mod = tp.i(window.__museSubModId);
              const fn = mod && (mod.f || mod.default || Object.values(mod).find((x) => typeof x === 'function'));
              if (typeof fn === 'function') {
                const res = await fn({ includeAgreement: true });
                inspectNode(res, 0, true);
                const mapped = mapMuseSub(res);
                if (mapped) { markAuthOk(); window.__museQuotaFetchedAt = Date.now(); window.__museQuotaLastFailed = false; saveDetail(mapped); return; }
              }
            }
            let callServerFn = null;
            if (tp.c && typeof tp.c.values === 'function') {
              for (const m of tp.c.values()) { if (m && m.exports && typeof m.exports.callServer === 'function') { callServerFn = m.exports.callServer; break; } }
            }
            const aid = window.__museSubActionId || '40e0249eeae158685b6a8d0c3b203f53dd4f2c7d63';
            if (callServerFn && aid) {
              const res = await callServerFn(aid, [{ includeAgreement: true }]);
              inspectNode(res, 0, true);
              const mapped = mapMuseSub(res);
              if (mapped) { markAuthOk(); window.__museQuotaFetchedAt = Date.now(); window.__museQuotaLastFailed = false; saveDetail(mapped); }
            }
          } catch (err) {
            const msg = String(err && (err.message || err));
            if (/401|403|unauthenticated|unauthorized|authentication required|checkpoint/i.test(msg)) {
              markAuthInvalid('muse_sub_auth');
            }
          } finally {
            window.__museQuotaInflight = false;
          }
        };

        window.__museRefreshIdentity = async () => {
          if (window.__museApiEmail || window.__museIdFetchDone || window.__museIdFetchInflight) return;
          window.__museIdFetchInflight = true;
          try {
            const fetchFn = typeof origFetch === 'function' ? origFetch : window.fetch;
            if (typeof fetchFn === 'function') {
              try {
                const chk = await fetchFn.call(window, '/api/auth/check', { method: 'POST', credentials: 'include', cache: 'no-store', headers: { Accept: 'application/json' } });
                if (chk && chk.ok) { const txt = await chk.text(); inspectText(txt); }
              } catch (_) {}
            }
            if (!window.__museApiEmail) {
              const tpGlobal = globalThis.TURBOPACK;
              if (tpGlobal && !Array.isArray(tpGlobal) && typeof tpGlobal.push === 'function') {
                if (!window.__museTp) {
                  tpGlobal.push(['__muse_init__', 999999991, (ctx) => { window.__museTp = ctx; }]);
                  tpGlobal.push(['__muse_run__', { otherChunks: [], runtimeModuleIds: [999999991] }]);
                }
                const tp = window.__museTp;
                if (tp && window.__musePreloadModId && typeof tp.A === 'function') {
                  try {
                    const preMod = await tp.A(window.__musePreloadModId).catch(() => null);
                    if (preMod && typeof preMod.preloadHatchSettingsData === 'function') {
                      const preRes = await Promise.resolve(preMod.preloadHatchSettingsData()).catch(() => null);
                      if (preRes) inspectNode(preRes, 0, false);
                    }
                  } catch (_) {}
                }
                if (!window.__museApiEmail && tp && tp.c && typeof tp.c.values === 'function' && Array.isArray(window.__museProfileActions)) {
                  let callServerFn = null;
                  for (const m of tp.c.values()) { if (m && m.exports && typeof m.exports.callServer === 'function') { callServerFn = m.exports.callServer; break; } }
                  if (callServerFn) {
                    for (const aid of window.__museProfileActions) {
                      try {
                        const actRes = await callServerFn(aid, []);
                        inspectNode(actRes, 0, false);
                        if (window.__museApiEmail) break;
                      } catch (_) {}
                    }
                  }
                }
              }
            }
          } catch (_) {}
          finally {
            window.__museIdFetchInflight = false;
            window.__museIdFetchDone = true;
          }
        };

        if (typeof origFetch === 'function') {
          const prevFetch = window.fetch;
          window.fetch = function(...args) {
            const reqUrl = typeof args[0] === 'string' ? args[0] : (args[0] && args[0].url) || '';
            const p = prevFetch.apply(this, args);
            p.then((res) => {
              try {
                let reqPath = null;
                try {
                  const parsedUrl = new URL(reqUrl || '', location.origin);
                  if (parsedUrl.origin === location.origin && parsedUrl.pathname.startsWith('/api/')) reqPath = parsedUrl.pathname;
                } catch (_) {}
                const ct = (res.headers && res.headers.get('content-type')) || '';
                if (reqPath && reqPath !== '/api/logout' && reqPath !== '/api/auth/checkpoint/terminate' && !reqPath.startsWith('/api/falco') && reqPath !== '/api/metaconfig/exposure_sessionless' && !reqPath.startsWith('/api/marketing/')) {
                  if (res.status === 401) markAuthInvalid('http_401');
                  else if (res.status === 403) {
                    if (reqPath === '/api/auth/check') markAuthInvalid('auth_check_403');
                    else if (ct.includes('json')) {
                      res.clone().text().then((body) => {
                        if (/"type"\s*:\s*"checkpointRequired"|"error"\s*:\s*"Authentication required"|"invalidation"/i.test(body)) markAuthInvalid('auth_403');
                      }).catch(() => {});
                    }
                  } else if (res.ok && (reqPath === '/api/client-version' || reqPath === '/api/auth/check' || reqPath.startsWith('/api/messages') || reqPath.startsWith('/api/chat'))) {
                    markAuthOk();
                  }
                }
                const isChatTraffic = !!(reqPath && (reqPath.startsWith('/api/chat') || reqPath.startsWith('/api/messages') || reqPath.startsWith('/api/conversations') || reqPath.startsWith('/api/threads') || reqPath.startsWith('/api/upload') || reqPath.startsWith('/api/files')));
                const isAccountMetaPath = !!(reqPath && /auth|account|profile|user|viewer|me\b|settings|billing|subscription|quota|usage|credit|client-version/i.test(reqPath));
                if (!isChatTraffic && res.status !== 204 && !ct.includes('event-stream') && !ct.includes('ndjson') && !ct.includes('text/x-component') && (ct.includes('json') || ct.includes('text/plain')) && isAccountMetaPath) {
                  res.clone().text().then(inspectText).catch(() => {});
                }
                if (reqUrl.includes('/api/chat') || reqUrl.includes('/api/messages')) {
                  clearTimeout(window.__musePostChatTimer);
                  window.__musePostChatTimer = setTimeout(() => {
                    if (typeof window.__museRefreshBackendQuota === 'function') window.__museRefreshBackendQuota(true);
                  }, 8000);
                }
              } catch (_) {}
            }).catch(() => {});
            return p;
          };
        }

        const OrigWS = window.WebSocket;
        if (typeof OrigWS === 'function') {
          const WS_QUOTA_RE = /percent_used|percentUsed|quota_status|quotaStatus|usage_row_value_label|usageRowValueLabel|topup_balance|topupBalance|remaining_credits|credit_balance|out_of_credits/;
          let lastWsInspectAt = 0;
          window.WebSocket = new Proxy(OrigWS, {
            construct(target, args, newTarget) {
              const ws = Reflect.construct(target, args, newTarget);
              ws.addEventListener('message', (ev) => {
                const data = ev.data;
                if (typeof data !== 'string' || data.length < 16 || data.length > 120000) return;
                const now = Date.now();
                if (now - lastWsInspectAt < 3000) return;
                if (WS_QUOTA_RE.test(data)) {
                  lastWsInspectAt = now;
                  inspectText(data);
                }
              });
              return ws;
            }
          });
        }

        // Auto-approve watcher
        const BASE_DANGER_RE = /删除|移除|注销|清空|退出登录|退出账户|确认退出|支付|付款|购买|订阅|充值|转账|密码|更改邮箱|停用|封禁|delete|remove|logout|log out|sign out|payment|purchase|billing|checkout|subscribe|charge|transfer|password|deactivate/i;
        const PROMPT_RE = /授权|审批|权限|批准|请求允许|请求执行|需要你的允许|需要您的允许|需要确认|等待确认|待确认|待批准|是否(?:允许|批准|授权|同意|继续)|要允许|你的助手想要|助手想要|访问网站|打开网站|访问该网站|允许访问|浏览网页|approve|approval|authorize|permission|wants to|would like to|needs approval|waiting for (?:your )?(?:approval|confirmation)|confirm|allow\s+.{0,32}\bto\b|access\s+(?:this\s+)?(?:website|site|url|page)|visit\s+(?:this\s+)?(?:website|site|url)/i;
        const SINGLE_APPROVE_BTN_RE = /^(?:允许(?!.*(?:始终|总是))[^，。！？]{0,12}|本次允许|仅允许一次|允许访问|允许本次访问|允许此网站|批准(?!.*(?:始终|总是))[^，。！？]{0,12}|同意(?:并继续)?|确认授权|确认允许|继续执行|allow(?!\s+always)(?:\s+(?:once|this\s+time|access|this\s+site))?|approve(?:\s+once)?|authorize|grant)$/i;
        const ALWAYS_APPROVE_BTN_RE = /^(?:(?:总是|始终|永久|一直)(?:允许|批准|同意)[^，。！？]{0,14}|(?:允许|批准)[^，。！？]{0,8}(?:始终|总是)[^，。！？]{0,10}|always\s+(?:allow|approve|permit|trust)(?:\s+[\w\s'-]{1,24})?|(?:allow|approve)\s+always(?:\s+[\w\s'-]{1,24})?)$/i;
        const APPROVE_BTN_RE = /^(?:(?:允许|本次允许|仅允许一次|允许访问|允许此网站|始终允许|总是允许|批准|始终批准|确认)[^，。！？]{0,18}|同意(?:并继续)?|确认授权|确认允许|继续执行|(?:allow|always\s+allow|approve|always\s+approve|authorize|grant|confirm)(?:\s+[\w\s'-]{1,28})?)$/i;
        const REJECT_BTN_RE = /^(?:(?:拒绝|不允许|不批准)[^，。！？]{0,12}|取消|暂不|以后再说|(?:deny|decline|reject|don't allow)|cancel|never)$/i;
        const pickApproveBtn = (btns) => {
          const preferAlways = window.__museAutoApprovePreferAlways === true;
          if (preferAlways) {
            return btns.find((b) => ALWAYS_APPROVE_BTN_RE.test(getLbl(b)) && !isDanger(getLbl(b)))
              || btns.find((b) => SINGLE_APPROVE_BTN_RE.test(getLbl(b)) && !isDanger(getLbl(b)))
              || btns.find((b) => APPROVE_BTN_RE.test(getLbl(b)) && !isDanger(getLbl(b)));
          }
          return btns.find((b) => SINGLE_APPROVE_BTN_RE.test(getLbl(b)) && !isDanger(getLbl(b)))
            || btns.find((b) => APPROVE_BTN_RE.test(getLbl(b)) && !isDanger(getLbl(b)));
        };
        const clickedAt = new WeakMap();
        const getLbl = (b) => ((b.textContent || b.getAttribute('aria-label') || '') + '').replace(/\s+/g, ' ').trim();
        const isDanger = (txt) => {
          if (BASE_DANGER_RE.test(txt)) return true;
          const extra = window.__museAutoApproveExtraDanger || '';
          return extra ? extra.split(/[,，\n]+/).map((w) => w.trim()).filter(Boolean).some((w) => txt.toLowerCase().includes(w.toLowerCase())) : false;
        };
        const isNotHidden = (el) => {
          if (!el || !el.isConnected || el.hidden || el.getAttribute?.('aria-hidden') === 'true') return false;
          if (el.offsetParent === null && el.tagName !== 'BODY') {
            try {
              const st = getComputedStyle(el);
              if (st.position !== 'fixed' || st.display === 'none' || st.visibility === 'hidden' || st.opacity === '0') return false;
            } catch (_) { return false; }
          }
          return true;
        };
        const findApprovalTarget = () => {
          const scopes = document.querySelectorAll('[role="dialog"], [role="alertdialog"], [aria-modal="true"], dialog, [class*="permission" i], [class*="approval" i], [class*="confirm" i], [data-testid*="approval" i], [data-testid*="permission" i]');
          for (const box of scopes) {
            if (!isNotHidden(box)) continue;
            const r = box.getBoundingClientRect();
            if (r.width < 120 || r.height < 40) continue;
            const txt = (box.textContent || '').trim();
            if (!txt || txt.length > 2500 || !PROMPT_RE.test(txt) || isDanger(txt)) continue;
            const btns = Array.from(box.querySelectorAll('button, [role="button"]')).filter((b) => !b.disabled && isNotHidden(b));
            if (!btns.some((b) => REJECT_BTN_RE.test(getLbl(b)))) continue;
            const hit = pickApproveBtn(btns);
            if (hit) return hit;
          }
          // Inline approval cards inside chat stream (e.g. "允许访问网站" / tool call Allow/Deny cards)
          const mainEl = document.querySelector('main, [role="main"]');
          if (mainEl) {
            const allBtns = Array.from(mainEl.querySelectorAll('button, [role="button"]'));
            const tailBtns = allBtns.length > 16 ? allBtns.slice(-16) : allBtns;
            const approveBtns = tailBtns.filter((b) => !b.disabled && isNotHidden(b) && (ALWAYS_APPROVE_BTN_RE.test(getLbl(b)) || SINGLE_APPROVE_BTN_RE.test(getLbl(b)) || APPROVE_BTN_RE.test(getLbl(b))));
            for (const ab of approveBtns) {
              if (isDanger(getLbl(ab))) continue;
              let parent = ab.parentElement;
              for (let depth = 0; depth < 5 && parent && parent !== mainEl; depth++) {
                const siblingBtns = Array.from(parent.querySelectorAll('button, [role="button"]')).filter((b) => !b.disabled && isNotHidden(b));
                if (siblingBtns.length <= 8 && siblingBtns.some((b) => REJECT_BTN_RE.test(getLbl(b)))) {
                  const ctxTxt = (parent.textContent || '').trim();
                  if (ctxTxt.length > 0 && ctxTxt.length <= 2200 && PROMPT_RE.test(ctxTxt) && !isDanger(ctxTxt)) {
                    const preferred = pickApproveBtn(siblingBtns) || ab;
                    return preferred;
                  }
                }
                parent = parent.parentElement;
              }
            }
          }
          return null;
        };
        // Broader read-only detector for sidebar / macOS alerts: detects BOTH dialogs AND inline chat approval cards,
        // including sensitive/dangerous confirmations and background-hidden WebViews.
        const hasPendingApproval = () => {
          if (findApprovalTarget()) return true;
          const scopes = document.querySelectorAll('[role="dialog"], [role="alertdialog"], [aria-modal="true"], dialog, [class*="permission" i], [class*="approval" i], [class*="confirm" i], [data-testid*="approval" i], [data-testid*="permission" i]');
          for (const box of scopes) {
            if (!isNotHidden(box)) continue;
            const txt = (box.textContent || '').trim();
            if (!txt || txt.length > 3000 || !PROMPT_RE.test(txt)) continue;
            const btns = Array.from(box.querySelectorAll('button, [role="button"]')).filter((b) => !b.disabled && isNotHidden(b));
            if (btns.some((b) => APPROVE_BTN_RE.test(getLbl(b))) && btns.some((b) => REJECT_BTN_RE.test(getLbl(b)))) {
              return true;
            }
          }
          // Inline approval card fallback inside main chat stream (only scan the last 16 buttons to avoid reflows in long chats)
          const mainEl = document.querySelector('main, [role="main"]');
          if (mainEl) {
            const allBtns = Array.from(mainEl.querySelectorAll('button, [role="button"]'));
            const tailBtns = allBtns.length > 16 ? allBtns.slice(-16) : allBtns;
            const approveBtns = tailBtns.filter((b) => !b.disabled && isNotHidden(b) && APPROVE_BTN_RE.test(getLbl(b)));
            for (const ab of approveBtns) {
              let parent = ab.parentElement;
              for (let depth = 0; depth < 4 && parent && parent !== mainEl; depth++) {
                const siblingBtns = Array.from(parent.querySelectorAll('button, [role="button"]')).filter((b) => !b.disabled && isNotHidden(b));
                if (siblingBtns.length <= 8 && siblingBtns.some((b) => REJECT_BTN_RE.test(getLbl(b)))) {
                  const ctxTxt = (parent.textContent || '').trim();
                  if (ctxTxt.length > 0 && ctxTxt.length <= 2200 && PROMPT_RE.test(ctxTxt)) {
                    return true;
                  }
                }
                parent = parent.parentElement;
              }
            }
          }
          return false;
        };
        window.__museFindAuthPrompt = findApprovalTarget;
        window.__museHasPendingApproval = hasPendingApproval;
        window.__museScanAutoApprove = () => {
          if (window.__museAutoApprove !== true) return false;
          const btn = findApprovalTarget();
          if (!btn) return false;
          const cd = Math.max(1500, Number(window.__museAutoApproveCooldownMs) || 4000);
          const prev = clickedAt.get(btn) || 0;
          if (Date.now() - prev < cd) return false;
          clickedAt.set(btn, Date.now());
          btn.click();
          return true;
        };
        setInterval(() => { try { if (window.__museAutoApprove === true) window.__museScanAutoApprove(); } catch (_) {} }, 1400);

        // Quick /slash Skill palette inside Muse composer
        const ensurePalette = () => {
          let el = document.getElementById('__muse_slash_palette__');
          if (el) return el;
          el = document.createElement('div');
          el.id = '__muse_slash_palette__';
          Object.assign(el.style, {
            position: 'fixed', zIndex: '2147483647', minWidth: '280px', maxWidth: '420px', maxHeight: '260px',
            overflowY: 'auto', borderRadius: '12px', background: 'rgba(18, 22, 34, 0.96)', color: '#f3f4f6',
            border: '1px solid rgba(148,163,184,0.28)', boxShadow: '0 14px 36px rgba(0,0,0,0.42)',
            padding: '6px', display: 'none', fontFamily: '-apple-system, BlinkMacSystemFont, sans-serif', fontSize: '12.5px'
          });
          document.documentElement.appendChild(el);
          return el;
        };
        const setVal = (el, text) => {
          if (el.tagName === 'TEXTAREA') {
            const desc = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value');
            if (desc && desc.set) desc.set.call(el, text); else el.value = text;
            el.dispatchEvent(new Event('input', { bubbles: true }));
          } else {
            let inserted = false;
            if (text) {
              try {
                el.focus();
                const sel = window.getSelection();
                const range = document.createRange();
                range.selectNodeContents(el);
                sel.removeAllRanges();
                sel.addRange(range);
                inserted = !!(document.execCommand && document.execCommand('insertText', false, text));
              } catch (_) { inserted = false; }
            }
            if (!inserted) { el.textContent = text; el.dispatchEvent(new Event('input', { bubbles: true })); }
          }
        };
        document.addEventListener('input', (ev) => {
          try {
            if (!window.__museSlashEnabled || !Array.isArray(window.__museSlashItems) || !window.__museSlashItems.length) return;
            const el = ev.target;
            if (!el || (el.tagName !== 'TEXTAREA' && el.getAttribute?.('contenteditable') !== 'true')) return;
            const val = (el.tagName === 'TEXTAREA' ? el.value : (el.textContent || '')).trimStart();
            if (!val || val.charCodeAt(0) !== 47) {
              const existing = document.getElementById('__muse_slash_palette__');
              if (existing && existing.style.display !== 'none') existing.style.display = 'none';
              return;
            }
            const m = val.match(/^\/([a-zA-Z0-9\u4e00-\u9fa5_-]{0,24})(?:\s+([\s\S]*))?$/);
            const box = ensurePalette();
            if (!m) { if (box.style.display !== 'none') box.style.display = 'none'; return; }
            const q = (m[1] || '').toLowerCase(), rest = (m[2] || '').trim();
            const hits = window.__museSlashItems.filter((it) => !q || it.command.toLowerCase().includes(q) || it.title.toLowerCase().includes(q)).slice(0, 8);
            if (!hits.length) { box.style.display = 'none'; return; }
            const rect = el.getBoundingClientRect();
            box.style.left = Math.max(12, Math.min(window.innerWidth - 340, rect.left)) + 'px';
            box.style.bottom = Math.max(16, window.innerHeight - rect.top + 8) + 'px';
            box.innerHTML = '';
            for (const item of hits) {
              const row = document.createElement('div');
              Object.assign(row.style, { padding: '7px 10px', borderRadius: '8px', cursor: 'pointer', display: 'flex', flexDirection: 'column', gap: '2px' });
              row.onmouseenter = () => { row.style.background = 'rgba(0,100,224,0.32)'; };
              row.onmouseleave = () => { row.style.background = 'transparent'; };
              const head = document.createElement('div'); head.style.fontWeight = '600'; head.textContent = '/' + item.command + ' · ' + item.title;
              const desc = document.createElement('div'); desc.style.fontSize = '11px'; desc.style.opacity = '0.72'; desc.textContent = item.description || item.template.slice(0, 60);
              row.append(head, desc);
              row.onmousedown = (e) => {
                e.preventDefault();
                const expanded = item.template.includes('{{input}}') ? item.template.replace(/\{\{\s*input\s*\}\}/gi, rest) : (rest ? item.template + '\n\n' + rest : item.template);
                setVal(el, expanded);
                box.style.display = 'none';
              };
              box.appendChild(row);
            }
            box.style.display = 'block';
          } catch (_) {}
        }, true);
        document.addEventListener('keydown', (e) => { if (e.key === 'Escape') { const b = document.getElementById('__muse_slash_palette__'); if (b) b.style.display = 'none'; } }, true);
      }

      if (!window.__museChildSpaceListenerInstalled) {
        window.__museChildSpaceListenerInstalled = true;
        window.__museChildSpaces = {};
        window.__museLatestChildSpace = null;
        window.__museClearChildSpaces = () => {
          window.__museChildSpaces = {};
          window.__museLatestChildSpace = null;
        };
        window.addEventListener('message', (ev) => {
          try {
            const d = ev && ev.data;
            if (!d || typeof d !== 'object' || d.type !== '__muse_space_child_payload__') return;
            let slot = typeof d.slot === 'number' && d.slot >= 0 ? d.slot : -1;
            if (slot < 0 && ev.source) {
              const frames = Array.from(document.querySelectorAll('iframe'));
              for (let i = 0; i < frames.length; i++) {
                try {
                  if (frames[i].contentWindow === ev.source) {
                    const attr = frames[i].getAttribute('data-muse-frame-slot');
                    slot = attr !== null && attr !== '' ? Number(attr) : i;
                    break;
                  }
                } catch (_) {}
              }
            }
            const entry = {
              slot,
              url: String(d.url || ''),
              baseUrl: String(d.baseUrl || d.url || ''),
              title: String(d.title || ''),
              html: String(d.html || ''),
              css: String(d.css || ''),
              links: Array.isArray(d.links) ? d.links.slice(0, 12) : [],
              htmlClass: String(d.htmlClass || ''),
              htmlTheme: String(d.htmlTheme || ''),
              htmlStyle: String(d.htmlStyle || ''),
              bodyBg: String(d.bodyBg || ''),
              bodyColor: String(d.bodyColor || ''),
              visibleTextLen: Number(d.visibleTextLen || d.textLen || 0),
              hasVisual: Boolean(d.hasVisual),
              summaryText: String(d.summaryText || ''),
              height: Number(d.height || 0),
              ts: Number(d.ts || Date.now()),
            };
            const key = slot >= 0 ? ('slot_' + slot) : ('url_' + (entry.url || 'child'));
            window.__museChildSpaces[key] = entry;
            if (entry.visibleTextLen >= 6 || entry.html.length >= 160) {
              window.__museLatestChildSpace = entry;
            }
          } catch (_) {}
        });
      }
    } catch (_) {}
  })();"####;

pub const IDENTITY_PROBE_JS: &str = r####"  (() => {
    try {
      const host = (location.hostname || '').toLowerCase();
      const path = (location.pathname || '').toLowerCase();
      const isMuse = host === 'muse.ai' || host.endsWith('.muse.ai');
      const isMetaCenter = host === 'accountscenter.meta.com';
      const mk = (p) => JSON.stringify(Object.assign({
        auth: false, loggedOut: false, staleSession: false, pageError: '',
        email: '', emailAuthoritative: false, typed: window.__museTypedEmail || '',
        displayName: '', avatar: '', botStatus: 'idle',
        quotaText: '', quotaPct: null, quotaDetail: null
      }, p));
      if (document.readyState === 'loading') return mk({});
      const bad = /^(support|privacy|help|legal|press|noreply|no-reply|info|security|contact|abuse|feedback|sales|terms|hello|team|admin|postmaster|notifications)@/i;
      const prov = /@(?:[a-z0-9-]+\.)?(?:muse\.ai|meta\.com|facebook\.com)$/i;
      const emailRe = /[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}/g;
      const cands = [];
      const push = (raw) => { if (typeof raw === 'string' && raw.includes('@')) { const m = raw.match(emailRe); if (m) cands.push(...m); } };
      let _bodyTextCache = null;
      const getBodyText = () => {
        if (_bodyTextCache === null) _bodyTextCache = (document.body && document.body.innerText) || '';
        return _bodyTextCache;
      };

      if (isMetaCenter) {
        const bodyText = getBodyText();
        if (/Log in to Meta|登录\s*Meta|Create a Meta account|创建\s*Meta\s*账户|Sign up for Meta/i.test(bodyText)) {
          return mk({ loggedOut: true });
        }
        push(bodyText);
        const valid = [...new Set(cands.map((c) => c.toLowerCase()))].filter((c) => !bad.test(c) && !c.endsWith('@example.com') && !c.endsWith('@sentry.io'));
        return mk({ email: valid.find((e) => !prov.test(e)) || valid[0] || '', emailAuthoritative: true });
      }
      if (!isMuse) return mk({});

      const hasComposer = Array.from(document.querySelectorAll('textarea, [contenteditable="true"]')).some((el) => !el.disabled && el.offsetParent !== null && el.getBoundingClientRect().width > 120);
      if (/^\/(login|signin|signup|auth)\b/.test(path)) return mk({ loggedOut: true });
      const isSettingsPath = /^\/(settings|profile|account)\b/.test(path);
      if (!hasComposer && !isSettingsPath && /登录或创建账户|登录\s*Muse|Log in to Muse|Log in or sign up|Continue with email|输入验证码|verification code/i.test(getBodyText())) return mk({ loggedOut: true });
      if (/^\/blocked\b/.test(path)) return mk({ pageError: '账号需安全验证或受限，请在右侧页面处理' });

      const isDegradedSettings = isSettingsPath && (() => {
        const bodyText = getBodyText();
        return /(?:Meta\s*账户|Meta\s*Account)/i.test(bodyText) &&
          /(?:帮助与支持|Help\s*&\s*support)/i.test(bodyText) &&
          /(?:^|\n)\s*(?:退出|Log out)\s*(?:\n|$)/i.test(bodyText) &&
          !/订阅|使用量|用量|Subscription|Usage|Billing/i.test(bodyText);
      })();

      if (typeof window.__museRefreshBackendQuota === 'function') window.__museRefreshBackendQuota(false);
      if (typeof window.__museVerifySession === 'function') window.__museVerifySession(false);
      if (!window.__museApiEmail && typeof window.__museRefreshIdentity === 'function') window.__museRefreshIdentity();

      if (isDegradedSettings) {
        if (!window.__museAuthCheck || window.__museAuthCheck.inflight || !window.__museAuthCheck.checkedAt) return mk({});
        if (window.__museAuthCheck.status === 'invalid') return mk({ loggedOut: true, staleSession: true });
        return mk({ pageError: '登录态异常，请退出或清理重登' });
      }
      if (!hasComposer && window.__museAuthCheck && window.__museAuthCheck.status === 'invalid') return mk({ loggedOut: true, staleSession: true });
      if (!hasComposer && !/^\/(settings|profile|account)\b/.test(path) && (!window.__museAuthCheck || window.__museAuthCheck.status !== 'ok')) return mk({});

      if (window.__museApiEmail) cands.push(window.__museApiEmail);

      // Extract ONLY explicitly keyed Meta/Muse login-identity email fields from __next_f
      // (never unkeyed chat strings, and never connected mailbox / integration / settings DOM text!)
      try {
        if (Array.isArray(self.__next_f)) {
          const nfLen = self.__next_f.length;
          if (window.__museNextFLen !== nfLen) {
            window.__museNextFLen = nfLen;
            const nfEmails = [];
            const keyedEmailRe = /\\?"(?:user_email|userEmail|primary_email|primaryEmail|billing_email|billingEmail|customer_email|customerEmail|login_email|loginEmail|account_email|accountEmail|verified_email|verifiedEmail)\\?"\s*:\s*\\?"([a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,})\\?"/g;
            for (let i = 0; i < nfLen; i++) {
              const entry = self.__next_f[i];
              const s = Array.isArray(entry) && typeof entry[1] === 'string' ? entry[1] : (typeof entry === 'string' ? entry : '');
              if (s && s.includes('@') && s.length < 180000 && !/gmail|outlook|imap|smtp|connector|integration|connected_account|mailbox|mcp_server/i.test(s)) {
                let km;
                while ((km = keyedEmailRe.exec(s)) !== null) nfEmails.push(km[1]);
              }
            }
            window.__museNextFEmails = nfEmails;
          }
          if (Array.isArray(window.__museNextFEmails)) cands.push(...window.__museNextFEmails);
        }
      } catch (_) {}

      const valid = [...new Set(cands.map((c) => c.toLowerCase()))].filter((c) => !bad.test(c) && !c.endsWith('@example.com') && !c.endsWith('@sentry.io'));
      const foundEmail = valid.find((e) => !prov.test(e)) || valid[0] || '';

      const extractLiveAvatar = () => {
        if (window.__museAvatarData && (Date.now() - (window.__museAvatarAt || 0) < 300000)) {
          return window.__museAvatarData;
        }
        const selectors = [
          '[data-hatch-media-owner="avatar-layer"]',
          '[data-hatch-avatar-host]:not([data-hatch-avatar-host-hidden="true"]) video',
          '[data-hatch-avatar-host]:not([data-hatch-avatar-host-hidden="true"]) img',
          '[data-hatch-avatar-host] video',
          '[data-hatch-avatar-host] img',
          '[data-hatch-avatar-media-static] video',
          '[data-hatch-avatar-media-static] img',
          '[class*="hatch-avatar"] video',
          '[class*="hatch-avatar"] img',
          '[data-avatar-parity-side] img',
          '[data-testid*="avatar" i] img',
          'header [class*="avatar" i] img',
          'nav [class*="avatar" i] img',
          'button[aria-label*="Profile" i] img',
          'button[aria-label*="Account" i] img',
          'img[src^="blob:"]',
          '[class*="avatar" i] img'
        ];
        let target = null;
        for (const sel of selectors) {
          const isHatch = sel.includes('hatch');
          const list = document.querySelectorAll(sel);
          for (const el of list) {
            if (el.closest && el.closest('.landing-rebus-avatar-slot')) continue;
            const r = el.getBoundingClientRect();
            if (!isHatch && (r.width < 16 || r.height < 16 || r.width > 520 || Math.abs(r.width - r.height) > 64)) continue;
            if (isHatch && r.width > 520) continue;
            if (el.tagName === 'VIDEO' && el.readyState >= 2 && el.videoWidth > 0) { target = el; break; }
            if (el.tagName === 'IMG' && el.complete && el.naturalWidth > 0) { target = el; break; }
          }
          if (target) break;
        }
        if (!target) return window.__museApiAvatar || window.__museAvatarData || '';
        const isVideo = target.tagName === 'VIDEO';
        const baseSrc = target.currentSrc || target.src || target.poster || (isVideo ? 'live-video' : '');
        const nowTs = Date.now();
        if (window.__museAvatarData && window.__museAvatarKey === baseSrc && (!isVideo || (nowTs - (window.__museAvatarAt || 0) < 300000))) {
          return window.__museAvatarData;
        }
        try {
          const sw = isVideo ? target.videoWidth : target.naturalWidth;
          const sh = isVideo ? target.videoHeight : target.naturalHeight;
          if (!sw || !sh) return window.__museApiAvatar || window.__museAvatarData || '';
          const size = 72;
          const canvas = document.createElement('canvas');
          canvas.width = size; canvas.height = size;
          const ctx = canvas.getContext('2d');
          if (!ctx) return window.__museApiAvatar || window.__museAvatarData || '';
          const side = Math.min(sw, sh);
          ctx.drawImage(target, (sw - side) / 2, (sh - side) / 2, side, side, 0, 0, size, size);
          const px = ctx.getImageData(0, 0, size, size).data;
          let visible = 0;
          for (let i = 3; i < px.length; i += 64) { if (px[i] > 12) { visible++; if (visible >= 4) break; } }
          if (visible < 4) return window.__museApiAvatar || window.__museAvatarData || '';
          let dataUrl = canvas.toDataURL('image/webp', 0.85);
          if (!dataUrl || !dataUrl.startsWith('data:image/') || dataUrl.length < 32) dataUrl = canvas.toDataURL('image/png');
          if (dataUrl && dataUrl.startsWith('data:image/') && dataUrl.length < 60000) {
            window.__museAvatarKey = baseSrc;
            window.__museAvatarAt = nowTs;
            window.__museAvatarData = dataUrl;
            return dataUrl;
          }
        } catch (_) {}
        if (!isVideo && target.src && target.src.startsWith('http')) return target.src;
        return window.__museApiAvatar || window.__museAvatarData || '';
      };

      // Live Muse bot status: needs_auth > working > idle
      let botStatus = 'idle';
      if ((typeof window.__museHasPendingApproval === 'function' && window.__museHasPendingApproval())
          || (typeof window.__museFindAuthPrompt === 'function' && window.__museFindAuthPrompt())) {
        botStatus = 'needs_auth';
      } else {
        const stopBtn = Array.from(document.querySelectorAll('button[aria-label*="停止"], button[aria-label*="Stop" i], button[data-testid*="stop" i], [aria-busy="true"]'))
          .some((el) => el.offsetParent !== null && el.getBoundingClientRect().width >= 12);
        const hatchBusy = Array.from(document.querySelectorAll('[data-hatch-status], [data-agent-status], [class*="thinking" i], [class*="working" i]'))
          .some((el) => {
            if (el.offsetParent === null) return false;
            const st = ((el.getAttribute('data-hatch-status') || el.getAttribute('data-agent-status') || el.textContent || '') + '').toLowerCase();
            return /work|think|search|run|generat|stream|busy|思考|工作中|搜索中|生成中|处理中/.test(st);
          });
        if (stopBtn || hatchBusy) botStatus = 'working';
      }

      const avatar = extractLiveAvatar();
      let detail = window.__museQuotaDetail || null;
      if (!detail) { try { const c = localStorage.getItem('__muse_cached_quota_detail_v2__'); if (c) detail = JSON.parse(c); } catch (_) {} }
      const quotaText = detail ? (detail.planValue || detail.planLabel) : ((window.__museQuota && window.__museQuota.text) || '');
      const quotaPct = detail && typeof detail.planUsedPercent === 'number' ? Math.max(0, Math.min(100, 100 - detail.planUsedPercent)) : (window.__museQuota ? window.__museQuota.pct : null);
      return mk({ auth: true, email: foundEmail, displayName: window.__museApiName || '', avatar, botStatus, quotaText, quotaPct, quotaDetail: detail });
    } catch (_) {
      return JSON.stringify({ auth: false, loggedOut: false, staleSession: false, pageError: '', email: '', emailAuthoritative: false, typed: '', displayName: '', avatar: '', botStatus: 'idle', quotaText: '', quotaPct: null, quotaDetail: null });
    }
  })();"####;

pub const LIGHT_BOT_STATUS_PROBE_JS: &str = r####"  (() => {
    try {
      if ((typeof window.__museHasPendingApproval === 'function' && window.__museHasPendingApproval())
          || (typeof window.__museFindAuthPrompt === 'function' && window.__museFindAuthPrompt())) {
        return 'needs_auth';
      }
      const stopBtn = Array.from(document.querySelectorAll('button[aria-label*="停止"], button[aria-label*="Stop" i], button[data-testid*="stop" i], [aria-busy="true"]'))
        .some((el) => { try { const st = getComputedStyle(el); return st.display !== 'none' && st.visibility !== 'hidden'; } catch (_) { return false; } });
      if (stopBtn) return 'working';
      const hatchBusy = Array.from(document.querySelectorAll('[data-hatch-status], [data-agent-status], [class*="thinking" i], [class*="working" i]'))
        .some((el) => {
          const st = ((el.getAttribute('data-hatch-status') || el.getAttribute('data-agent-status') || el.textContent || '') + '').toLowerCase();
          return /work|think|search|run|generat|stream|busy|思考|工作中|搜索中|生成中|处理中/.test(st);
        });
      return hatchBusy ? 'working' : 'idle';
    } catch (_) {
      return 'idle';
    }
  })();"####;

pub const FOREGROUND_RESUME_REFLOW_JS: &str = r####"  (() => {
    try {
      requestAnimationFrame(() => {
        try {
          document.dispatchEvent(new Event('visibilitychange'));
          window.dispatchEvent(new Event('focus'));
        } catch (_) {}
      });
    } catch (_) {}
  })();"####;

pub const WAKE_GROUP_WEBVIEW_JS: &str = r####"  (() => {
    try {
      window.dispatchEvent(new Event('focus'));
      document.dispatchEvent(new Event('visibilitychange'));
      window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true }));
      const txt = (document.body && document.body.innerText) || '';
      const connecting = /(?:正在连接|连接中|Connecting|Reconnecting|离线|重连中)/i.test(txt.slice(0, 600));
      return JSON.stringify({ connecting });
    } catch (_) {
      return JSON.stringify({ connecting: false });
    }
  })();"####;

pub const EXPORT_CONVERSATION_JS: &str = r####"  (() => {
    try {
      const nodes = Array.from(document.querySelectorAll('[data-message-author-role], [data-testid*="message" i], article'));
      const messages = [];
      const seen = new Set();
      for (const n of nodes) {
        const txt = (n.innerText || '').trim();
        if (!txt || txt.length < 2 || seen.has(txt)) continue;
        seen.add(txt);
        const role = n.getAttribute('data-message-author-role') || (n.matches('[data-testid*="user" i]') ? 'user' : 'assistant');
        messages.push({ role, content: txt });
      }
      if (!messages.length) {
        const main = document.querySelector('main') || document.body;
        const txt = (main && main.innerText ? main.innerText : '').trim();
        if (txt) messages.push({ role: 'page', content: txt });
      }
      return JSON.stringify({ ok: true, title: document.title || 'Muse Conversation', url: location.href, messages });
    } catch (err) {
      return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
    }
  })();"####;


pub fn timezone_override_js(tz: &str) -> String {
  let tz_json = serde_json::to_string(tz).unwrap_or_else(|_| "\"\"".into());
  r####"    (() => {
      try {
        const tz = __TZ__;
        const tzLog = (msg) => {
          try {
            const buf = window.__museSaveLog = window.__museSaveLog || [];
            buf.push(new Date().toISOString() + ' ['
              + (window === window.top ? 'top' : 'frame') + ' '
              + location.protocol + '//' + (location.hostname || '')
              + '] ' + msg);
          } catch (_) {}
        };
        if (!tz) { tzLog('timezone akun input=kosong ter-resolve='
          + Intl.DateTimeFormat().resolvedOptions().timeZone); return; }
        // Ejaan Indonesia dinormalisasi ke IANA saat dipakai juga
        // (akun lama tersimpan "Asia/Singapura"): log live
        // 2026-12-18 Intl menolaknya dan patch tidak dipasang.
        const tzInput = tz;
        const TZ_ALIAS = { singapura: 'Singapore', tokio: 'Tokyo',
          jepang: 'Tokyo', hongkong: 'Hong_Kong', hong_kong: 'Hong_Kong',
          peking: 'Shanghai', beijing: 'Shanghai', hanoi: 'Ho_Chi_Minh',
          saigon: 'Ho_Chi_Minh', rangoon: 'Yangon', dacca: 'Dhaka',
          calcutta: 'Kolkata', bombay: 'Kolkata', mumbai: 'Kolkata',
          delhi: 'Kolkata', moskow: 'Moscow', roma: 'Rome',
          wina: 'Vienna', praha: 'Prague', warsawa: 'Warsaw',
          athena: 'Athens', lisboa: 'Lisbon', kopenhagen: 'Copenhagen',
          brussel: 'Brussels', kairo: 'Cairo', new_york: 'New_York',
          los_angeles: 'Los_Angeles', kuala_lumpur: 'Kuala_Lumpur',
          ho_chi_minh: 'Ho_Chi_Minh', sao_paulo: 'Sao_Paulo',
          buenos_aires: 'Buenos_Aires', mexico_city: 'Mexico_City' };
        const TZ_REGION = { eropa: 'Europe', amerika: 'America',
          afrika: 'Africa', pasifik: 'Pacific', atlantik: 'Atlantic',
          asia: 'Asia', europe: 'Europe', america: 'America',
          africa: 'Africa', australia: 'Australia', pacific: 'Pacific',
          atlantic: 'Atlantic', indian: 'Indian',
          antarctica: 'Antarctica', arctic: 'Arctic', etc: 'Etc' };
        const TZ_BARE = { singapura: 'Asia/Singapore',
          singapore: 'Asia/Singapore', tokio: 'Asia/Tokyo',
          tokyo: 'Asia/Tokyo', jepang: 'Asia/Tokyo',
          jakarta: 'Asia/Jakarta', makassar: 'Asia/Makassar',
          jayapura: 'Asia/Jayapura', bangkok: 'Asia/Bangkok',
          kuala_lumpur: 'Asia/Kuala_Lumpur',
          hongkong: 'Asia/Hong_Kong', hong_kong: 'Asia/Hong_Kong',
          seoul: 'Asia/Seoul', shanghai: 'Asia/Shanghai',
          taipei: 'Asia/Taipei', manila: 'Asia/Manila',
          dubai: 'Asia/Dubai', karachi: 'Asia/Karachi',
          kolkata: 'Asia/Kolkata', dhaka: 'Asia/Dhaka',
          london: 'Europe/London', paris: 'Europe/Paris',
          berlin: 'Europe/Berlin', moskow: 'Europe/Moscow',
          moscow: 'Europe/Moscow', sydney: 'Australia/Sydney',
          perth: 'Australia/Perth', auckland: 'Pacific/Auckland',
          new_york: 'America/New_York',
          los_angeles: 'America/Los_Angeles', utc: 'UTC', gmt: 'GMT' };
        const tzClean = String(tz).trim().replace(/\s+/g, '_');
        let tzNorm = TZ_BARE[tzClean.toLowerCase()] || tzClean.split('/')
          .map((part, i) => {
            const low = part.toLowerCase();
            if (i === 0 && TZ_REGION[low]) return TZ_REGION[low];
            if (TZ_ALIAS[low]) return TZ_ALIAS[low];
            return low.split('_').map((w) => w
              ? w[0].toUpperCase() + w.slice(1) : w).join('_');
          }).join('/');
        const OrigDTF = Intl.DateTimeFormat;
        try { new OrigDTF(undefined, { timeZone: tzNorm }); } catch (_) {
          tzLog('timezone akun input=' + tzInput + ' ternormalisasi=' + tzNorm + ' TIDAK VALID, patch tidak dipasang ter-resolve='
            + Intl.DateTimeFormat().resolvedOptions().timeZone);
          return;
        }
        const PatchedDTF = function(locales, options) {
          const nextOpts = Object.assign({}, options || {});
          if (!nextOpts.timeZone) nextOpts.timeZone = tzNorm;
          return new OrigDTF(locales, nextOpts);
        };
        PatchedDTF.prototype = OrigDTF.prototype;
        PatchedDTF.supportedLocalesOf = OrigDTF.supportedLocalesOf;
        if (OrigDTF.supportedValuesOf) {
          PatchedDTF.supportedValuesOf = OrigDTF.supportedValuesOf;
        }
        Intl.DateTimeFormat = PatchedDTF;
        // Date#getTimezoneOffset harus ikut timezone akun, bukan
        // timezone sistem PC: situs yang membaca offset (bukan Intl)
        // sebelumnya melihat Asia/Jakarta walau akun disetel
        // Asia/Tokyo. Offset dihitung dari Intl asli per tanggal
        // supaya DST zona tujuan tetap benar.
        const offsetFmt = new OrigDTF('en-US', {
          timeZone: tzNorm, hourCycle: 'h23',
          year: 'numeric', month: '2-digit', day: '2-digit',
          hour: '2-digit', minute: '2-digit', second: '2-digit'
        });
        const tzOffsetMinutes = (date) => {
          const parts = {};
          for (const part of offsetFmt.formatToParts(date)) {
            if (part.type !== 'literal') parts[part.type] = Number(part.value);
          }
          const asUtc = Date.UTC(parts.year, parts.month - 1, parts.day,
            parts.hour % 24, parts.minute, parts.second);
          return Math.round((asUtc - Math.floor(date.getTime() / 1000) * 1000) / 60000);
        };
        Date.prototype.getTimezoneOffset = function() {
          try { return -tzOffsetMinutes(this); } catch (_) { return 0; }
        };
        if (window === window.top) {
          tzLog('timezone akun input=' + tzInput + ' ternormalisasi=' + tzNorm + ' ter-resolve='
            + Intl.DateTimeFormat().resolvedOptions().timeZone
            + ' offset=' + new Date().getTimezoneOffset());
        }
      } catch (_) {}
    })();"####.replace("__TZ__", &tz_json)
}

pub fn build_group_send_js(adapter: &SiteAdapterConfig, job_id: &str, prompt_text: &str) -> String {
  let a_json = serde_json::to_string(adapter).unwrap_or_else(|_| "{}".into());
  let j_json = serde_json::to_string(job_id).unwrap_or_else(|_| "\"\"".into());
  let p_json = serde_json::to_string(prompt_text).unwrap_or_else(|_| "\"\"".into());
  r####"    (() => {
      try {
        const adapter = __ADAPTER__;
        const jobId = __JOB_ID__;
        const promptText = __PROMPT__;
        const host = (location.hostname || '').toLowerCase();
        const path = (location.pathname || '').toLowerCase();
        const isVis = (el, minW = 16, minH = 12) => {
          if (!el || !el.isConnected) return false;
          const r = el.getBoundingClientRect();
          if (r.width < minW || r.height < minH) return false;
          let cur = el;
          for (let d = 0; cur && cur.nodeType === 1 && d < 8; d++) {
            try {
              const st = getComputedStyle(cur);
              if (st.display === 'none' || st.visibility === 'hidden') return false;
              const op = parseFloat(st.opacity);
              if (!Number.isNaN(op) && op < 0.05) return false;
            } catch (_) {}
            cur = cur.parentElement;
          }
          return true;
        };

        if (window.__museAutoApprove === true && typeof window.__museScanAutoApprove === 'function') {
          if (window.__museScanAutoApprove()) return JSON.stringify({ ok: false, status: 'retry_soon', error: '' });
        }
        if ((typeof window.__museHasPendingApproval === 'function' && window.__museHasPendingApproval())
            || (typeof window.__museFindAuthPrompt === 'function' && window.__museFindAuthPrompt())) {
          return JSON.stringify({ ok: false, status: 'needs_auth', error: '检测到页面授权确认，请前往该账号页面点击允许' });
        }

        const loginInputs = document.querySelectorAll('input[type="password"], input[type="email"]');
        let hasLoginForm = false;
        for (const inp of loginInputs) { if (isVis(inp, 40, 18)) { hasLoginForm = true; break; } }

        const isUsableComposer = (el) => {
          if (!el || el.disabled || el.readOnly) return false;
          if (el.getAttribute('aria-disabled') === 'true') return false;
          if (el.getAttribute('contenteditable') === 'false') return false;
          const type = (el.getAttribute('type') || '').toLowerCase();
          if (type === 'hidden' || type === 'password' || type === 'email' || type === 'search') return false;
          const ph = ((el.getAttribute('placeholder') || el.getAttribute('aria-label') || '') + '').toLowerCase();
          if (/\b(search|filter)\b|搜索|筛选/.test(ph)) return false;
          return isVis(el, 80, 16);
        };

        let composer = null;
        for (const sel of (adapter.composerSelectors || [])) {
          if (!sel) continue;
          try {
            const matched = Array.from(document.querySelectorAll(sel)).filter(isUsableComposer);
            if (matched.length > 0) {
              matched.sort((a, b) => b.getBoundingClientRect().bottom - a.getBoundingClientRect().bottom);
              composer = matched[0];
              break;
            }
          } catch (_) {}
        }
        if (!composer) {
          const candidates = Array.from(document.querySelectorAll('textarea, [contenteditable="true"], [role="textbox"]'))
            .filter((el) => isUsableComposer(el) && isVis(el, 100, 16));
          candidates.sort((a, b) => {
            const score = (el) => {
              let s = el.getBoundingClientRect().bottom;
              if (el.closest('form')) s += 400;
              if (el.tagName === 'TEXTAREA' || el.id === 'prompt-textarea') s += 120;
              return s;
            };
            return score(b) - score(a);
          });
          composer = candidates[0] || null;
        }

        if (!composer) {
          if ((window.__museAuthCheck && window.__museAuthCheck.status === 'invalid') || hasLoginForm || /^\/(login|signin|signup|auth)\b/.test(path)) {
            return JSON.stringify({ ok: false, status: 'logged_out', error: '该账号登录态已失效，请前往重新登录' });
          }
          const bodyTxt = (document.body && document.body.innerText) || '';
          const hasRetryBtn = Array.from(document.querySelectorAll('button, a, [role="button"]')).some((el) => {
            if (!isVis(el, 16, 12)) return false;
            const label = ((el.innerText || el.getAttribute('aria-label') || '') + '').trim();
            return /^(?:重试|Try again|退出|Log out)$/i.test(label);
          });
          if (/^\/blocked\b/.test(path) || (/(?:^|\n)\s*(?:出错了|Something went wrong|Application Error|应用出错)\s*(?:\n|$)/.test(bodyTxt) && hasRetryBtn)) {
            return JSON.stringify({ ok: false, status: 'page_error', error: '该账号页面出错，请检查代理或清理重登' });
          }
          return JSON.stringify({ ok: false, status: 'no_composer', error: '当前页面未找到聊天输入框，请切换至该账号页检查登录状态' });
        }

        const resolveChatColumn = (comp) => {
          const winH = window.innerHeight || document.documentElement.clientHeight || 800;
          if (comp && comp.isConnected) {
            let cur = comp.parentElement;
            while (cur && cur !== document.body && cur !== document.documentElement) {
              const r = cur.getBoundingClientRect();
              if (r.height >= winH * 0.5 && r.width >= 220) return cur;
              cur = cur.parentElement;
            }
          }
          return document.querySelector('main, [role="main"]') || document.body;
        };
        const resolveComposerBar = (comp, col) => {
          const winH = window.innerHeight || document.documentElement.clientHeight || 800;
          if (!comp || !comp.isConnected) return null;
          let bar = comp;
          let cur = comp.parentElement;
          while (cur && cur !== col && cur !== document.body) {
            const r = cur.getBoundingClientRect();
            if (r.height >= winH * 0.36) break;
            bar = cur;
            cur = cur.parentElement;
          }
          return bar;
        };

        const chatCol = resolveChatColumn(composer);
        const composerBar = resolveComposerBar(composer, chatCol);
        const colRect = chatCol.getBoundingClientRect();

        const adapterAsst = Array.isArray(adapter.assistantMessageSelectors) ? adapter.assistantMessageSelectors.filter(Boolean) : [];
        const baseMsgSelector = '[data-message-author-role], [data-role], [data-testid="message-bubble"], [data-testid="message-text"], [data-testid*="assistant" i], [data-testid*="response" i], [data-testid*="turn" i], article, [class*="markdown" i], [class*="prose" i]';
        const msgSelector = adapterAsst.length ? adapterAsst.join(', ') + ', ' + baseMsgSelector : baseMsgSelector;
        const isExcludedContainer = (el) => Boolean((composerBar && composerBar.contains(el)) || (el.closest && el.closest('nav, aside, header, footer, form')));
        const isMessageWrapper = (el) => {
          const tid = (el.getAttribute('data-testid') || '').toLowerCase();
          if (/list|container|scroll|wrapper|feed|history|timestamp|time|date|header|footer|avatar/.test(tid)) return true;
          const nested = el.querySelectorAll('[data-message-author-role], [data-role], [data-testid="message-bubble"], [data-testid="message-text"], article').length;
          return nested > 1;
        };
        const extractCleanText = (rootNode, skipChrome) => {
          if (!rootNode) return '';
          const skipSel = skipChrome
            ? 'nav, aside, header, footer, form, button, script, style, time, svg, noscript, template, [hidden], [aria-hidden="true"]'
            : 'script, style, time, svg, noscript, template, [hidden], [aria-hidden="true"]';
          const blockSel = 'p, div, li, tr, h1, h2, h3, h4, h5, h6, pre, blockquote, article, section';
          const parts = [];
          let lastBlk = null;
          try {
            const walker = document.createTreeWalker(rootNode, 4);
            let n;
            while ((n = walker.nextNode())) {
              const v = n.nodeValue;
              if (!v || !v.trim()) continue;
              const p = n.parentElement;
              if (!p || (skipChrome && composerBar && composerBar.contains(p)) || (p.closest && p.closest(skipSel))) continue;
              const blk = (p.closest && p.closest(blockSel)) || p;
              if (parts.length > 0 && blk !== lastBlk) parts.push('\n');
              parts.push(v.trim());
              lastBlk = blk;
            }
          } catch (_) {}
          return parts.join('').replace(/\n{3,}/g, '\n\n').trim();
        };
        const getNodeText = (el) => {
          if (!el) return '';
          const t = (el.innerText || '').trim();
          return t || extractCleanText(el, false);
        };
        const getSearchRoot = () => {
          for (const sel of (adapter.messageListSelectors || [])) {
            if (!sel || sel === 'main') continue;
            try {
              const el = chatCol.querySelector(sel);
              if (el && el.getBoundingClientRect().height > 10) return el;
            } catch (_) {}
          }
          return chatCol.querySelector('[data-testid="message-list"], [data-testid*="chat-messages" i], [data-testid*="message-feed" i]') || chatCol;
        };
        const collectBaseline = () => {
          const sRoot = getSearchRoot();
          const texts = [];
          const els = [];
          let list = [];
          try { list = sRoot.querySelectorAll(msgSelector); } catch (_) { list = sRoot.querySelectorAll(baseMsgSelector); }
          for (const el of list) {
            if (isExcludedContainer(el) || isMessageWrapper(el)) continue;
            if (!isVis(el, 20, 12)) continue;
            els.push(el);
            const txt = getNodeText(el);
            if (txt) texts.push(txt);
          }
          return { texts, els };
        };

        const baselineInfo = collectBaseline();
        const baselineBlocks = baselineInfo.texts;
        const baselineMainText = extractCleanText(getSearchRoot(), true);
        const normWs = (s) => (s || '').replace(/\s+/g, ' ').trim();
        const stripBaselineTail = (raw) => {
          let s = (raw || '').trim();
          for (let k = 0; k < 6; k++) {
            const next = s.replace(/(?:\r?\n|\s|^)(?:\d{1,2}:\d{2}|Muse|已阅读|已发送|已连接|空闲中|复制|Copy|消息|检查下载)$/i, '').trim();
            if (next === s) break;
            s = next;
          }
          return s;
        };
        const baselineCleanSet = new Set();
        for (const bt of baselineBlocks) { const c = stripBaselineTail(bt); if (c) baselineCleanSet.add(c); }
        for (const ln of baselineMainText.split(/\r?\n/)) { const c = stripBaselineTail(ln); if (c) baselineCleanSet.add(c); }
        const sRoot = getSearchRoot();
        const baselineDomEls = new WeakSet();
        try { for (const el of sRoot.querySelectorAll('*')) baselineDomEls.add(el); } catch (_) {}
        let lastBaselineEl = baselineInfo.els.length > 0 ? baselineInfo.els[baselineInfo.els.length - 1] : null;
        if (!lastBaselineEl && sRoot) {
          try {
            const allRootEls = Array.from(sRoot.querySelectorAll('*'));
            for (let i = allRootEls.length - 1; i >= 0; i--) {
              const el = allRootEls[i];
              if (!el || isExcludedContainer(el) || el.children.length > 0) continue;
              if (!isVis(el, 8, 8)) continue;
              if ((el.textContent || '').trim()) { lastBaselineEl = el; break; }
            }
          } catch (_) {}
        }
        const baselineMainNorm = normWs(baselineMainText);
        const baselineBlockNorms = baselineBlocks.map((bt) => normWs(stripBaselineTail(bt))).filter((s) => s.length >= 8);
        const lines = promptText.split('\n').map((l) => l.trim()).filter(Boolean);
        const isFooterLine = (l) => l.includes('不要复述上方方括号标题') || l.includes('不要重复上方协议标签') || l.includes('不要重复以上协议标签');
        const promptNeedle = (lines.length >= 2 && isFooterLine(lines[lines.length - 1]))
          ? lines[lines.length - 2]
          : (lines.length > 0 ? lines[lines.length - 1] : promptText.trim());
        const headCandidates = lines.filter((l) => !/^\[[^\]]{1,24}\]$/.test(l) && !isFooterLine(l));
        const headPick = headCandidates.find((l) => {
          const n40 = normWs(l).slice(0, 40);
          return n40 && (!baselineMainNorm || !baselineMainNorm.includes(n40));
        }) || headCandidates[0] || '';
        const promptHead = headPick.slice(0, 48);
        const endMarker = '（请直接回答「当前问题」，不要复述上方方括号标题）';
        const baselineMarkerCount = baselineMainText ? (baselineMainText.split(endMarker).length - 1) : 0;
        const baselineNeedleCount = (baselineMainText && promptNeedle) ? (baselineMainText.split(promptNeedle).length - 1) : 0;
        const baselineHeadCount = (baselineMainText && promptHead) ? (baselineMainText.split(promptHead).length - 1) : 0;
        const busyRe = /Researching\s+\w+|Searching\s+for\b|正在搜索|正在联网搜索|正在检索|正在读取|正在解析|正在加载|正在生成|正在处理|努力思考中|努力工作中/gi;
        const baselineBodyBusyCount = ((document.body && document.body.innerText) ? (document.body.innerText.match(busyRe) || []).length : 0);

        if (window.__museNet) { window.__museNet.esText = ''; window.__museNet.wsText = ''; }
        window.__museGroupJobs = window.__museGroupJobs || {};
        if (window.__museGroupJobs[jobId] && window.__museGroupJobs[jobId].observer) {
          try { window.__museGroupJobs[jobId].observer.disconnect(); } catch (_) {}
        }
        const jobRec = {
          jobId, host, composerEl: composer,
          chatColRect: { left: colRect.left, right: colRect.right, width: colRect.width },
          promptText, promptNeedle, promptHead,
          baselineCount: baselineBlocks.length,
          baselineSet: new Set(baselineBlocks.map((t) => t.slice(0, 220))),
          baselineExact: new Set(baselineBlocks),
          baselineCleanSet,
          baselineEls: new Set(baselineInfo.els),
          baselineDomEls,
          lastBaselineEl,
          baselineMainText, baselineMainNorm, baselineBlockNorms,
          baselineLines: new Set(baselineMainText.split(/\r?\n/).map((l) => l.trim()).filter(Boolean)),
          baselineMarkerCount, baselineNeedleCount, baselineHeadCount, baselineBodyBusyCount,
          netStartSeq: (window.__museNet && window.__museNet.seq) || 0,
          netStartAt: Date.now(), startedAt: Date.now(), lastDomMutAt: Date.now(),
          observer: null, lastText: '', lastChangedAt: Date.now()
        };
        try {
          if (typeof MutationObserver === 'function') {
            const obs = new MutationObserver(() => { jobRec.lastDomMutAt = Date.now(); });
            obs.observe(getSearchRoot(), { childList: true, subtree: true, characterData: true });
            jobRec.observer = obs;
          }
        } catch (_) {}
        window.__museGroupJobs[jobId] = jobRec;

        composer.focus();
        if (composer.tagName === 'TEXTAREA' || composer.tagName === 'INPUT') {
          const tracker = composer._valueTracker;
          if (tracker && typeof tracker.setValue === 'function') { try { tracker.setValue(''); } catch (_) {} }
          const proto = composer.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
          const desc = Object.getOwnPropertyDescriptor(proto, 'value');
          if (desc && typeof desc.set === 'function') desc.set.call(composer, promptText);
          else composer.value = promptText;
          try { composer.dispatchEvent(new InputEvent('input', { bubbles: true, cancelable: true, inputType: 'insertText', data: promptText })); } catch (_) {}
          composer.dispatchEvent(new Event('input', { bubbles: true }));
          composer.dispatchEvent(new Event('change', { bubbles: true }));
        } else {
          try {
            const sel = window.getSelection();
            if (sel) {
              sel.removeAllRanges();
              const range = document.createRange();
              range.selectNodeContents(composer);
              sel.addRange(range);
            }
            document.execCommand('insertText', false, promptText);
          } catch (_) {}
          if ((composer.innerText || '').trim() !== promptText.trim()) {
            composer.textContent = promptText;
            try { composer.dispatchEvent(new InputEvent('beforeinput', { bubbles: true, cancelable: true, inputType: 'insertText', data: promptText })); } catch (_) {}
            try { composer.dispatchEvent(new InputEvent('input', { bubbles: true, cancelable: true, inputType: 'insertText', data: promptText })); } catch (_) { composer.dispatchEvent(new Event('input', { bubbles: true })); }
          }
        }

        const isUsableSendBtn = (b) => {
          if (!b || b.disabled || b.getAttribute('aria-disabled') === 'true') return false;
          if (!isVis(b, 16, 16)) return false;
          const label = ((b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('title') || '') + ' ' + (b.getAttribute('data-testid') || '') + ' ' + (b.innerText || '')).trim().toLowerCase();
          if (/stop|停止|attach|upload|voice|mic|record|menu|上传|附件|附加|语音|录音|听写|dictat|模型/.test(label)) return false;
          return true;
        };
        const findSendBtn = (allowSvgFallback) => {
          const scopes = [];
          const form = composer.closest('form');
          if (form) scopes.push(form);
          let cur = composer.parentElement;
          for (let d = 0; cur && d < 6; d++) { if (!scopes.includes(cur)) scopes.push(cur); cur = cur.parentElement; }
          for (const sel of (adapter.sendButtonSelectors || [])) {
            if (!sel) continue;
            for (const scope of scopes) {
              try { for (const b of scope.querySelectorAll(sel)) { if (isUsableSendBtn(b)) return b; } } catch (_) {}
            }
            try { for (const b of document.querySelectorAll(sel)) { if (isUsableSendBtn(b)) return b; } } catch (_) {}
          }
          for (const scope of scopes) {
            for (const b of scope.querySelectorAll('button, [role="button"]')) {
              if (!isUsableSendBtn(b)) continue;
              const label = ((b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('title') || '') + ' ' + (b.getAttribute('data-testid') || '') + ' ' + (b.innerText || '')).trim().toLowerCase();
              if (b.getAttribute('type') === 'submit' || /send|submit|发送|提交|提问/.test(label)) return b;
            }
          }
          if (allowSvgFallback) {
            const near = composer.closest('form') || composer.parentElement?.parentElement || composer.parentElement;
            if (near) {
              const btns = Array.from(near.querySelectorAll('button, [role="button"]')).filter((b) => {
                if (!isUsableSendBtn(b)) return false;
                const label = ((b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('title') || '') + ' ' + (b.getAttribute('data-testid') || '') + ' ' + (b.innerText || '')).trim().toLowerCase();
                if (/plus|add|新建|历史/.test(label)) return false;
                return Boolean(b.querySelector('svg'));
              });
              if (btns.length > 0) return btns[btns.length - 1];
            }
          }
          return null;
        };
        const dispatchEnter = () => {
          try {
            composer.focus();
            ['keydown', 'keypress', 'keyup'].forEach((evType) => {
              composer.dispatchEvent(new KeyboardEvent(evType, { key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true, cancelable: true }));
            });
          } catch (_) {}
        };

        let submitClicked = false;
        const trySubmit = (attempt) => {
          try {
            if (submitClicked) return;
            if (adapter.preferEnterSubmit && attempt === 0) {
              submitClicked = true;
              dispatchEnter();
              setTimeout(() => {
                try {
                  const curBlocks = collectBaseline().texts;
                  const rem = (composer.value || composer.innerText || '').trim();
                  if (curBlocks.length <= baselineBlocks.length && rem.length >= Math.min(20, promptText.trim().length)) {
                    const sb = findSendBtn(true);
                    if (sb) sb.click();
                  }
                } catch (_) {}
              }, 450);
              return;
            }
            const sendBtn = findSendBtn(attempt >= 4);
            if (sendBtn && !sendBtn.disabled && sendBtn.getAttribute('aria-disabled') !== 'true') {
              submitClicked = true;
              composer.focus();
              sendBtn.click();
              setTimeout(() => {
                try {
                  const curBlocks = collectBaseline().texts;
                  const rem = (composer.value || composer.innerText || '').trim();
                  if (curBlocks.length <= baselineBlocks.length && rem.length >= Math.min(20, promptText.trim().length)) {
                    dispatchEnter();
                  }
                } catch (_) {}
              }, 450);
              return;
            }
            if (attempt < 20) { setTimeout(() => trySubmit(attempt + 1), 80); return; }
            submitClicked = true;
            dispatchEnter();
          } catch (_) {}
        };
        Promise.resolve().then(() => { setTimeout(() => trySubmit(0), 60); });
        return JSON.stringify({ ok: true, status: 'sent', error: '' });
      } catch (err) {
        return JSON.stringify({ ok: false, status: 'error', error: String(err && (err.message || err)) });
      }
    })();"####
    .replace("__ADAPTER__", &a_json)
    .replace("__JOB_ID__", &j_json)
    .replace("__PROMPT__", &p_json)
}

pub fn build_group_poll_js(adapter: &SiteAdapterConfig, job_id: &str, member_alias: &str) -> String {
  let a_json = serde_json::to_string(adapter).unwrap_or_else(|_| "{}".into());
  let j_json = serde_json::to_string(job_id).unwrap_or_else(|_| "\"\"".into());
  let alias_json = serde_json::to_string(member_alias).unwrap_or_else(|_| "\"\"".into());
  r####"    (() => {
      try {
        const adapter = __ADAPTER__;
        const jobId = __JOB_ID__;
        const memberAlias = (__ALIAS__ || '').trim();
        const job = window.__museGroupJobs && window.__museGroupJobs[jobId];
        if (!job) return JSON.stringify({ state: 'error', text: '', error: '页面已刷新或任务上下文已丢失' });

        const isVis = (el, minW = 16, minH = 12) => {
          if (!el || !el.isConnected) return false;
          const r = el.getBoundingClientRect();
          if (r.width < minW || r.height < minH) return false;
          let cur = el;
          for (let d = 0; cur && cur.nodeType === 1 && d < 8; d++) {
            try {
              const st = getComputedStyle(cur);
              if (st.display === 'none' || st.visibility === 'hidden') return false;
              const op = parseFloat(st.opacity);
              if (!Number.isNaN(op) && op < 0.05) return false;
            } catch (_) {}
            cur = cur.parentElement;
          }
          return true;
        };

        if (window.__museAutoApprove === true && typeof window.__museScanAutoApprove === 'function') {
          if (window.__museScanAutoApprove()) return JSON.stringify({ state: 'streaming', text: job.lastText || '' });
        }
        if ((typeof window.__museHasPendingApproval === 'function' && window.__museHasPendingApproval())
            || (typeof window.__museFindAuthPrompt === 'function' && window.__museFindAuthPrompt())) {
          return JSON.stringify({ state: 'needs_auth', text: job.lastText || '', error: '该账号触发授权确认，请前往原生页面点击允许后重试' });
        }

        const isInteractiveBtn = (b) => {
          if (!isVis(b, 12, 12) || b.disabled || b.getAttribute('aria-disabled') === 'true' || b.getAttribute('aria-hidden') === 'true') return false;
          try { if (getComputedStyle(b).pointerEvents === 'none') return false; } catch (_) {}
          return true;
        };
        const sendBtns = Array.from(document.querySelectorAll('button, [role="button"]')).filter((b) => {
          if (!isInteractiveBtn(b)) return false;
          const t = (b.innerText || b.getAttribute('aria-label') || b.getAttribute('title') || b.getAttribute('data-testid') || '').trim();
          return /^(发送|发送消息|Send|Send message)$/i.test(t);
        });
        const overlapsSendBtn = (el) => {
          if (!el || !sendBtns.length) return false;
          const r1 = el.getBoundingClientRect();
          return sendBtns.some((sb) => {
            if (sb === el) return false;
            const r2 = sb.getBoundingClientRect();
            return Math.abs(r1.top - r2.top) < 12 && Math.abs(r1.left - r2.left) < 12;
          });
        };

        const adapterStops = Array.isArray(adapter.stopButtonSelectors) ? adapter.stopButtonSelectors.filter(Boolean) : [];
        const baseStopSelector = 'button[aria-label*="Stop" i], button[aria-label*="停止"], button[data-testid*="stop" i]';
        const stopSelector = adapterStops.length ? adapterStops.join(', ') + ', ' + baseStopSelector : baseStopSelector;
        let domGenerating = false;
        let stopEls = [];
        try { stopEls = document.querySelectorAll(stopSelector); } catch (_) { stopEls = document.querySelectorAll(baseStopSelector); }
        for (const sEl of stopEls) {
          if (sEl.closest && sEl.closest('nav, aside, header')) continue;
          if (!isInteractiveBtn(sEl) || overlapsSendBtn(sEl)) continue;
          domGenerating = true;
          break;
        }
        if (!domGenerating) {
          for (const b of document.querySelectorAll('button, [role="button"]')) {
            if (!isInteractiveBtn(b) || overlapsSendBtn(b)) continue;
            const txt = (b.innerText || b.getAttribute('aria-label') || b.getAttribute('title') || '').trim();
            if (/^(停止|停止生成|Stop|Stop generating)$/i.test(txt)) { domGenerating = true; break; }
          }
        }

        const resolveActiveComposer = () => {
          if (job.composerEl && job.composerEl.isConnected) return job.composerEl;
          for (const sel of (adapter.composerSelectors || [])) {
            if (!sel) continue;
            try {
              const list = Array.from(document.querySelectorAll(sel)).filter((el) => isVis(el, 80, 16));
              if (list.length > 0) { list.sort((a, b) => b.getBoundingClientRect().bottom - a.getBoundingClientRect().bottom); return list[0]; }
            } catch (_) {}
          }
          const fb = Array.from(document.querySelectorAll('textarea, [contenteditable="true"], [role="textbox"]')).filter((el) => isVis(el, 100, 16));
          fb.sort((a, b) => b.getBoundingClientRect().bottom - a.getBoundingClientRect().bottom);
          return fb[0] || null;
        };
        const resolveChatColumn = (comp) => {
          const winH = window.innerHeight || document.documentElement.clientHeight || 800;
          if (comp && comp.isConnected) {
            let cur = comp.parentElement;
            while (cur && cur !== document.body && cur !== document.documentElement) {
              const r = cur.getBoundingClientRect();
              if (r.height >= winH * 0.5 && r.width >= 220) return cur;
              cur = cur.parentElement;
            }
          }
          return document.querySelector('main, [role="main"]') || document.body;
        };
        const resolveComposerBar = (comp, col) => {
          const winH = window.innerHeight || document.documentElement.clientHeight || 800;
          if (!comp || !comp.isConnected) return null;
          let bar = comp;
          let cur = comp.parentElement;
          while (cur && cur !== col && cur !== document.body) {
            const r = cur.getBoundingClientRect();
            if (r.height >= winH * 0.36) break;
            bar = cur;
            cur = cur.parentElement;
          }
          return bar;
        };

        const activeComposer = resolveActiveComposer();
        if (activeComposer) job.composerEl = activeComposer;
        const composerVal = activeComposer ? (activeComposer.value || activeComposer.innerText || '').trim() : '';
        const chatCol = resolveChatColumn(activeComposer);
        const composerBar = resolveComposerBar(activeComposer, chatCol);
        const colRect = (chatCol && chatCol !== document.body) ? chatCol.getBoundingClientRect() : (job.chatColRect || null);

        if (!domGenerating && composerBar && composerVal === '') {
          for (const b of composerBar.querySelectorAll('button, [role="button"]')) {
            if (!isInteractiveBtn(b) || overlapsSendBtn(b)) continue;
            const rectSvg = b.querySelector('svg rect');
            if (rectSvg && !b.querySelector('svg path, svg circle, svg line, svg polyline, svg polygon')) {
              const rRect = rectSvg.getBoundingClientRect();
              const rw = parseFloat(rectSvg.getAttribute('width') || '0') || rRect.width;
              const rh = parseFloat(rectSvg.getAttribute('height') || '0') || rRect.height;
              if (rw >= 6 && rw <= 20 && rh >= 6 && Math.abs(rw - rh) <= 2) { domGenerating = true; break; }
            }
          }
        }

        const busyRe = /Researching\s+\w+|Searching\s+for\b|正在搜索|正在联网搜索|正在检索|正在读取|正在解析|正在加载|正在生成|正在处理|努力思考中|努力工作中/gi;
        const curBodyBusyCount = ((document.body && document.body.innerText) ? (document.body.innerText.match(busyRe) || []).length : 0);
        if (curBodyBusyCount > (job.baselineBodyBusyCount || 0)) domGenerating = true;

        const extraWords = Array.isArray(adapter.transientStatusWords) ? adapter.transientStatusWords.map((w) => String(w || '').trim()).filter(Boolean) : [];
        const extraIdleRe = /^(?:空闲中|已连接|已阅读|消息|检查下载|Idle|Connected|Muse)$/i;
        let statusBusy = false;
        let progressText = '';
        const isIdleOnlyStatus = (s) => /^(?:(?:Muse|空闲中|已连接|已阅读|消息|检查下载|Idle|Connected)[….\s]*)+$/i.test((s || '').trim());
        const isTransientStatusText = (s) => {
          const t = (s || '').trim();
          if (!t) return false;
          if (memberAlias && t.toLowerCase() === memberAlias.toLowerCase()) return true;
          if (extraWords.some((w) => t === w || t === ('Muse\n' + w))) return true;
          return /^(?:(?:Muse)[ \t\r\n]+(?:正在[\u4e00-\u9fa5]{1,10}|[\u4e00-\u9fa5]{1,8}中|已连接|已阅读|消息|Thinking|Warming\s*up|Sending|Working|Searching|Researching|Replying|Retrieving|Loading|Idle|Connected)[….\s]*|(?:Muse)[ \t\r\n]*|(?:正在预热|预热中|空闲中|已连接|连接中|正在连接|仍在发送中|发送中|努力工作中|工作中|努力思考中|正在思考|思考中|正在搜索|正在搜索网页|正在联网搜索|搜索中|正在检索|检索中|正在回复|回复中|正在分析|分析中|正在查询|查询中|正在处理|处理中|正在生成|生成中|正在准备|准备中|加载中|待命中|已阅读|消息|检查下载|Thinking|Warming\s*up|Sending|Working|Searching|Researching|Replying|Retrieving|Loading|Idle|Connected)[….\s]*)+$/i.test(t);
        };
        const isTransientProgressOnly = (txt) => {
          const s = (txt || '').trim();
          if (!s) return false;
          if (isTransientStatusText(s)) return !isIdleOnlyStatus(s) && (!memberAlias || s.toLowerCase() !== memberAlias.toLowerCase());
          const lines = s.split(/\r?\n/).map((l) => l.trim().replace(/[。….\s]+$/g, '')).filter(Boolean);
          if (lines.length === 0 || lines.length > 3 || s.length > 100) return false;
          return lines.every((l) =>
            /^(?:Muse)$/i.test(l)
            || (memberAlias && l.toLowerCase() === memberAlias.toLowerCase())
            || /^(?:正在|努力|准备|开始)[^\n。！？!?]{1,32}$/.test(l)
            || /^[\u4e00-\u9fa5A-Za-z0-9 _\-]{1,18}中$/.test(l)
            || /^(?:正在|努力|开始)?(?:搜索|联网搜索|检索|查询|思考|深度思考|分析|阅读|读取|读入|解析|打开|下载|提取|整合|合并|修订|完善|优化|确认|等待|接收|获取|拉取|同步|写入|保存|浏览|整理|生成|处理|准备|加载|连接|预热|调用|执行|工作|研究|检查|审阅|评审|核对|评估|起草|撰写|编写|规划|制定|综合|汇总|梳理|对比|查看|构思|草拟|校验|复核|总结)[^\n。！？!?]{0,30}$/.test(l)
            || /^(?:已(?:搜索|阅读|读取|检索|解析|接收|获取|加载|打开|提取|合并|整合|浏览|思考|检查|审阅|核对)[^\n。！？!?]{0,24})$/.test(l)
            || /^(?:Searching|Researching|Thinking|Analyzing|Reading|Browsing|Generating|Loading|Fetching|Parsing|Opening|Merging|Synthesizing|Processing|Preparing|Running|Calling|Executing|Working|Warming\s*up|Sending|Retrieving|Checking|Reviewing|Drafting|Writing|Planning|Summarizing|Verifying|Evaluating)\b[^\n.!?]{0,70}$/i.test(l)
          );
        };
        const escRe = (v) => v.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
        const cleanChrome = (txt) => {
          let s = (txt || '')
            .replace(/(\r?\n\s*(复制|Copy|Copy code|Regenerate|重新生成|重试|Retry|Share|分享|Edit|编辑|Like|Dislike)\s*)+$/gi, '')
            .trim();
          if (isTransientProgressOnly(s)) { statusBusy = true; if (!progressText) progressText = s; return ''; }
          if (isTransientStatusText(s)) { if (!isIdleOnlyStatus(s) && !extraIdleRe.test(s)) statusBusy = true; return ''; }
          const leadStatusRe = /^(?:(?:Muse)\s*\r?\n+|(?:正在预热|预热中|空闲中|仍在发送中|发送中|正在搜索网页|正在联网搜索|正在搜索|搜索中|正在思考|思考中|读取中|解析中|处理中|生成中|正在[^\r\n。！？!?]{1,28}[。….]?|已(?:搜索|阅读|读取|检索|解析)[^\r\n]{0,20}[。….]?|Thinking[.\s]*|Searching[.\s]*|Reading[.\s]*|Thought for \d+s?)\s*\r?\n+)+/i;
          s = s.replace(leadStatusRe, '').trim();
          const tailRe = /(?:(?:Muse)[ \t\r\n]+(?:正在[\u4e00-\u9fa5]{1,10}|[\u4e00-\u9fa5]{1,8}中|已连接|已阅读|消息|Thinking|Warming\s*up|Sending|Working|Searching|Researching|Replying|Retrieving|Loading|Idle|Connected)(?:[ \t\r\n]+消息)?)+$|(?:\r?\n|\s|^)(?:Muse|已连接|连接中|正在连接|正在预热|预热中|空闲中|仍在发送中|发送中|努力工作中|工作中|努力思考中|正在思考|思考中|正在搜索|正在搜索网页|搜索中|正在检索|检索中|正在回复|回复中|正在分析|分析中|正在查询|查询中|正在处理|处理中|正在生成|生成中|正在准备|准备中|加载中|待命中|消息|检查下载|停止|发送|Sending|已阅读|附加文件|开始听写|添加附件|发送消息|留下心情|共享页面|更多选项|\d{1,2}:\d{2})$/i;
          for (let k = 0; k < 10; k++) {
            let next = s.replace(tailRe, '').trim();
            if (memberAlias) {
              const aliasRe = new RegExp('(?:\\r?\\n|^)\\s*' + escRe(memberAlias) + '\\s*$', 'i');
              next = next.replace(aliasRe, '').trim();
            }
            for (const ew of extraWords) {
              const ewRe = new RegExp('(?:\\r?\\n|\\s|^)(?:Muse\\s+)?' + escRe(ew) + '$', 'i');
              next = next.replace(ewRe, '').trim();
            }
            if (next === s) break;
            s = next;
          }
          if (isTransientProgressOnly(s)) { statusBusy = true; if (!progressText) progressText = s; return ''; }
          if (isTransientStatusText(s)) { if (!isIdleOnlyStatus(s) && !extraIdleRe.test(s)) statusBusy = true; return ''; }
          return s;
        };

        const normWs = (s) => (s || '').replace(/\s+/g, ' ').trim();
        const promptNorm = (job.promptText || '').trim();
        const promptNormWs = normWs(promptNorm);
        const isSameAsPrompt = (t) => {
          const s = (t || '').trim();
          if (!s || s === promptNorm) return true;
          const nt = normWs(s);
          if (nt.length >= 12 && promptNormWs.includes(nt)) return true;
          if (job.promptHead && s.includes(job.promptHead) && s.length <= promptNorm.length + 120) return true;
          if (promptNorm.startsWith('[阶段要求]') && s.startsWith('[阶段要求]') && s.length <= promptNorm.length + 120) return true;
          if (job.promptNeedle && s === job.promptNeedle && s.length <= promptNorm.length + 12) return true;
          if ((s.includes('不要复述上方方括号标题') || s.includes('不要重复上方协议标签') || s.includes('不要重复以上协议标签')) && (s.includes('[当前问题]') || s.includes('[用户问题]') || s.includes('[当前群聊发言]'))) return true;
          return false;
        };

        let scopedList = null;
        for (const sel of (adapter.messageListSelectors || [])) {
          if (!sel || sel === 'main') continue;
          try {
            const el = chatCol.querySelector(sel);
            if (el && el.getBoundingClientRect().height > 10) { scopedList = el; break; }
          } catch (_) {}
        }
        if (!scopedList) scopedList = chatCol.querySelector('[data-testid="message-list"], [data-testid*="chat-messages" i], [data-testid*="message-feed" i]');
        const searchRoot = scopedList || chatCol;
        const isOutOfColBounds = (el) => {
          if (!colRect || colRect.width < 120 || !el || !el.getBoundingClientRect) return false;
          const r = el.getBoundingClientRect();
          if (r.width === 0 && r.height === 0) return false;
          return r.right < colRect.left - 16 || r.left > colRect.right + 16;
        };
        const isExcluded = (el) => Boolean((composerBar && composerBar.contains(el)) || (el.closest && el.closest('nav, aside, header, footer, form')) || isOutOfColBounds(el));
        const isMessageWrapper = (el) => {
          const tid = (el.getAttribute('data-testid') || '').toLowerCase();
          if (/list|container|scroll|wrapper|feed|history|timestamp|time|date|header|footer|avatar/.test(tid)) return true;
          const nested = el.querySelectorAll('[data-message-author-role], [data-role], [data-testid="message-bubble"], [data-testid="message-text"], article').length;
          return nested > 1;
        };
        const extractCleanText = (rootNode, skipChrome) => {
          if (!rootNode) return '';
          const skipSel = skipChrome
            ? 'nav, aside, header, footer, form, button, script, style, time, svg, noscript, template, [hidden], [aria-hidden="true"]'
            : 'script, style, time, svg, noscript, template, [hidden], [aria-hidden="true"]';
          const blockSel = 'p, div, li, tr, h1, h2, h3, h4, h5, h6, pre, blockquote, article, section';
          const parts = [];
          let lastBlk = null, lastRow = null, lastCell = null;
          try {
            const walker = document.createTreeWalker(rootNode, 4);
            let n;
            while ((n = walker.nextNode())) {
              const v = n.nodeValue;
              if (!v || !v.trim()) continue;
              const p = n.parentElement;
              if (!p || (skipChrome && composerBar && composerBar.contains(p)) || (p.closest && p.closest(skipSel))) continue;
              if (skipChrome && isOutOfColBounds(p)) continue;
              const row = p.closest ? p.closest('tr') : null;
              const cell = p.closest ? p.closest('td, th') : null;
              const blk = (p.closest && p.closest(blockSel)) || p;
              if (parts.length > 0) {
                if (row && row === lastRow && cell && cell !== lastCell) parts.push(' | ');
                else if (blk !== lastBlk) parts.push('\n');
              }
              parts.push(v.trim());
              lastBlk = blk; lastRow = row; lastCell = cell;
            }
          } catch (_) {}
          return parts.join('').replace(/\n{3,}/g, '\n\n').trim();
        };
        const getNodeText = (el) => {
          if (!el) return '';
          if (el.querySelector && el.querySelector('table, tr')) return extractCleanText(el, false);
          const t = (el.innerText || '').trim();
          return t || extractCleanText(el, false);
        };
        const stripTailLite = (raw) => {
          let s = (raw || '').trim();
          for (let k = 0; k < 6; k++) {
            const next = s.replace(/(?:\r?\n|\s|^)(?:\d{1,2}:\d{2}|Muse|已阅读|已发送|已连接|空闲中|复制|Copy|消息|检查下载)$/i, '').trim();
            if (next === s) break;
            s = next;
          }
          return s;
        };
        const isOldBaselineText = (t) => {
          const raw = (t || '').trim();
          if (!raw) return true;
          const stripped = stripTailLite(raw);
          const nt = normWs(stripped);
          if (!nt) return true;
          if (job.baselineExact && (job.baselineExact.has(raw) || job.baselineExact.has(stripped))) return true;
          if (job.baselineCleanSet && (job.baselineCleanSet.has(raw) || job.baselineCleanSet.has(stripped))) return true;
          if (job.baselineLines && (job.baselineLines.has(raw) || job.baselineLines.has(stripped))) return true;
          if (nt.length >= 4 && job.baselineMainNorm && job.baselineMainNorm.includes(nt)) return true;
          if (nt.length >= 60 && job.baselineMainNorm) {
            const head48 = nt.slice(0, 48), tail48 = nt.slice(-48);
            if (job.baselineMainNorm.includes(head48) && job.baselineMainNorm.includes(tail48)) return true;
            const tLines = stripped.split(/\r?\n/).map((l) => normWs(l)).filter((l) => l.length >= 12);
            if (tLines.length >= 3) {
              let hits = 0;
              for (const ln of tLines) { if (job.baselineMainNorm.includes(ln)) hits++; }
              if (hits / tLines.length >= 0.7) return true;
            }
          }
          if (nt.length >= 24 && Array.isArray(job.baselineBlockNorms)) {
            for (const b of job.baselineBlockNorms) {
              if (b.includes(nt) || (nt.includes(b) && b.length >= nt.length * 0.75)) return true;
            }
          }
          return false;
        };
        const isBaselineNode = (el) => Boolean(el && job.baselineDomEls && job.baselineDomEls.has(el));
        const isAfterLastBaseline = (el) => Boolean(
          el && job.lastBaselineEl && job.lastBaselineEl.isConnected
          && el !== job.lastBaselineEl && !el.contains(job.lastBaselineEl) && !job.lastBaselineEl.contains(el)
          && (job.lastBaselineEl.compareDocumentPosition(el) & 4)
        );

        const adapterAsst = Array.isArray(adapter.assistantMessageSelectors) ? adapter.assistantMessageSelectors.filter(Boolean) : [];
        const baseMsgSelector = '[data-message-author-role], [data-role], [data-testid="message-bubble"], [data-testid="message-text"], [data-testid*="assistant" i], [data-testid*="response" i], [data-testid*="turn" i], article, [class*="markdown" i], [class*="prose" i]';
        const allNodesSelector = adapterAsst.length ? adapterAsst.join(', ') + ', ' + baseMsgSelector : baseMsgSelector;
        let rawNodeList = [];
        try { rawNodeList = Array.from(searchRoot.querySelectorAll(allNodesSelector)); } catch (_) { rawNodeList = Array.from(searchRoot.querySelectorAll(baseMsgSelector)); }
        const allNodes = rawNodeList.filter((el) => !isExcluded(el) && !isMessageWrapper(el) && isVis(el, 20, 12));

        const fullMain = extractCleanText(searchRoot, true);
        const endMarker = '（请直接回答「当前问题」，不要复述上方方括号标题）';
        const markerIdx = fullMain.lastIndexOf(endMarker);
        const needleIdx = job.promptNeedle ? fullMain.lastIndexOf(job.promptNeedle) : -1;
        const curMarkerCount = fullMain ? (fullMain.split(endMarker).length - 1) : 0;
        const curNeedleCount = (fullMain && job.promptNeedle) ? (fullMain.split(job.promptNeedle).length - 1) : 0;
        const curHeadCount = (fullMain && job.promptHead) ? (fullMain.split(job.promptHead).length - 1) : 0;
        const hasNewMarker = curMarkerCount > (job.baselineMarkerCount || 0);
        const hasNewNeedle = curNeedleCount > (job.baselineNeedleCount || 0);
        const hasNewHead = curHeadCount > (job.baselineHeadCount || 0);
        const hasNewUserTurn = hasNewMarker || hasNewNeedle || hasNewHead;

        let userIdx = -1;
        const needleFull = job.promptNeedle || '';
        const needlePrefix = needleFull.length > 24 ? needleFull.slice(0, 24) : needleFull;
        const headFull = job.promptHead || '';
        const headPrefix = headFull.length > 24 ? headFull.slice(0, 24) : headFull;
        const matchesPromptSig = (txt) => Boolean(
          txt && (
            (needleFull && txt.includes(needleFull))
            || (needlePrefix.length >= 6 && txt.includes(needlePrefix))
            || (headFull && txt.includes(headFull))
            || (headPrefix.length >= 8 && txt.includes(headPrefix))
          )
        );
        if (needlePrefix || headPrefix || hasNewMarker) {
          for (let i = allNodes.length - 1; i >= 0; i--) {
            const el = allNodes[i];
            const rawT = getNodeText(el);
            if (!rawT) continue;
            if (isBaselineNode(el) && (!hasNewUserTurn || isOldBaselineText(rawT))) continue;
            if (matchesPromptSig(rawT) || (hasNewMarker && !isBaselineNode(el) && rawT.includes(endMarker))) { userIdx = i; break; }
          }
        }
        let userAnchorEl = userIdx >= 0 ? allNodes[userIdx] : null;
        if (!userAnchorEl && (needlePrefix || headPrefix || hasNewMarker)) {
          try {
            const walker = document.createTreeWalker(searchRoot, 4);
            let tNode;
            while ((tNode = walker.nextNode())) {
              const p = tNode.parentElement;
              if (!p || isExcluded(p)) continue;
              const v = (tNode.nodeValue || '').trim();
              if (!v) continue;
              if (isBaselineNode(p) && (!hasNewUserTurn || isOldBaselineText(v))) continue;
              if (matchesPromptSig(v) || (hasNewMarker && !isBaselineNode(p) && v.includes(endMarker))) userAnchorEl = p;
            }
          } catch (_) {}
        }

        let userTurnBox = userAnchorEl;
        if (userTurnBox) {
          const trivialSiblingRe = /^(?:\d{1,2}:\d{2}|👍|❤️|😂|🎉|复制|编辑|重试|Copy|Edit|Retry|已发送|已读)$/i;
          let cur = userTurnBox.parentElement;
          while (cur && cur !== searchRoot && cur !== chatCol && cur !== document.body) {
            if (composerBar && cur.contains(composerBar)) break;
            if (job.lastBaselineEl && job.lastBaselineEl.isConnected && cur.contains(job.lastBaselineEl)) break;
            const ct = (cur.innerText || '').trim();
            if (ct.length > promptNorm.length + 120) break;
            let hasAssistantSibling = false, seenBranch = false;
            for (const ch of cur.children) {
              if (ch === userTurnBox || ch.contains(userTurnBox)) { seenBranch = true; continue; }
              if (seenBranch) {
                const st = (ch.innerText || '').trim();
                if (st && !trivialSiblingRe.test(st)) { hasAssistantSibling = true; break; }
              }
            }
            if (hasAssistantSibling) break;
            userTurnBox = cur;
            cur = cur.parentElement;
          }
        }

        const extractAfterUserTurn = (rootNode, turnBox) => {
          if (!rootNode || !turnBox) return { text: '', hasFreshDom: false };
          const skipSel = 'nav, aside, header, footer, form, button, script, style, time, svg, noscript, template, [hidden], [aria-hidden="true"]';
          const blockSel = 'p, div, li, tr, h1, h2, h3, h4, h5, h6, pre, blockquote, article, section';
          const parts = [];
          let hasFreshDom = false, lastBlk = null, lastRow = null, lastCell = null;
          try {
            const walker = document.createTreeWalker(rootNode, 4);
            let n;
            while ((n = walker.nextNode())) {
              const v = n.nodeValue;
              if (!v || !v.trim()) continue;
              const p = n.parentElement;
              if (!p || (composerBar && composerBar.contains(p)) || (p.closest && p.closest(skipSel))) continue;
              if (turnBox === p || turnBox.contains(p) || (turnBox.compareDocumentPosition(p) & 4) === 0) continue;
              if (isBaselineNode(p) && job.lastBaselineEl && job.lastBaselineEl.isConnected && (job.lastBaselineEl.compareDocumentPosition(p) & 4) === 0) continue;
              if (isOutOfColBounds(p) || !isVis(p, 1, 1)) continue;
              if (!isBaselineNode(p)) hasFreshDom = true;
              const row = p.closest ? p.closest('tr') : null;
              const cell = p.closest ? p.closest('td, th') : null;
              const blk = (p.closest && p.closest(blockSel)) || p;
              if (parts.length > 0) {
                if (row && row === lastRow && cell && cell !== lastCell) parts.push(' | ');
                else if (blk !== lastBlk) parts.push('\n');
              }
              parts.push(v.trim());
              lastBlk = blk; lastRow = row; lastCell = cell;
            }
          } catch (_) {}
          return { text: parts.join('').replace(/\n{3,}/g, '\n\n').trim(), hasFreshDom };
        };

        const isBeforeUserAnchor = (el) => {
          const ref = userTurnBox || userAnchorEl;
          if (!ref || !el) return false;
          if (el === ref || el.contains(ref) || ref.contains(el)) return true;
          return (ref.compareDocumentPosition(el) & 4) === 0;
        };

        const sentIntoDom = Boolean(userTurnBox) || userIdx >= 0 || hasNewUserTurn || allNodes.length > (job.baselineCount || 0);
        const stillUnsent = !sentIntoDom && composerVal.length >= Math.min(20, promptNorm.length) && composerVal === promptNorm;

        const now = Date.now();
        const isAsyncAgent = Boolean(adapter.asyncAgent);
        const netState = window.__museNet;
        const apiPats = Array.isArray(adapter.chatApiPatterns) ? adapter.chatApiPatterns.map((p) => String(p || '').toLowerCase()).filter(Boolean) : [];
        const netEntries = (netState && Array.isArray(netState.entries)) ? netState.entries.filter((e) => e && e.id > (job.netStartSeq || 0)) : [];
        const relevantNet = netEntries.filter((e) => {
          const u = (e.url || '').toLowerCase();
          const patMatch = apiPats.length ? apiPats.some((p) => u.includes(p)) : false;
          return e.method === 'POST' || e.isStream || patMatch;
        });
        const poolNet = relevantNet.filter((e) => e.method === 'POST' || e.isStream);
        const activePostStream = poolNet.some((e) => (e.method === 'POST' || (e.isStream && !isAsyncAgent)) && !e.done && (now - (e.updatedAt || e.startedAt || 0)) < 12000);
        const activePushStream = !isAsyncAgent && Boolean(netState && ((netState.wsLastAt > (job.netStartAt || 0) && now - netState.wsLastAt < 4000) || (netState.esLastAt > (job.netStartAt || 0) && now - netState.esLastAt < 4000)));
        const netGenerating = activePostStream || activePushStream;

        let candidateText = '';
        if (!stillUnsent) {
          const confirmedNewTurn = Boolean(userTurnBox) && (!isBaselineNode(userTurnBox) || hasNewUserTurn);
          if (confirmedNewTurn) {
            const afterRes = extractAfterUserTurn(searchRoot, userTurnBox);
            const afterDom = cleanChrome(afterRes.text);
            if (afterDom && !isSameAsPrompt(afterDom)) {
              if (!isOldBaselineText(afterDom) || (afterRes.hasFreshDom && afterDom.length <= 80)) candidateText = afterDom;
            }
          }

          if (!candidateText && (confirmedNewTurn || hasNewUserTurn || allNodes.length > (job.baselineCount || 0))) {
            const baseAsstSelector = '[data-message-author-role="assistant"], [data-role="assistant"], [data-testid*="assistant" i]';
            const assistantSelector = adapterAsst.length ? adapterAsst.join(', ') + ', ' + baseAsstSelector : baseAsstSelector;
            let rawAsstNodes = [];
            try { rawAsstNodes = Array.from(searchRoot.querySelectorAll(assistantSelector)); } catch (_) { rawAsstNodes = Array.from(searchRoot.querySelectorAll(baseAsstSelector)); }
            const assistantNodes = rawAsstNodes.filter((el) => !isExcluded(el) && !isMessageWrapper(el) && isVis(el, 20, 12));
            const collectedAsst = [];
            for (const node of assistantNodes) {
              if (isBeforeUserAnchor(node)) continue;
              if (job.baselineEls && job.baselineEls.has(node)) continue;
              if (isBaselineNode(node) && isOldBaselineText(cleanChrome(getNodeText(node)))) continue;
              if (!userTurnBox && job.lastBaselineEl && job.lastBaselineEl.isConnected && !isAfterLastBaseline(node)) continue;
              if (assistantNodes.some((other) => other !== node && other.contains(node))) continue;
              const t = cleanChrome(getNodeText(node));
              if (!t || isSameAsPrompt(t)) continue;
              const allowShortRepeat = confirmedNewTurn && !isBaselineNode(node) && t.length <= 80;
              if (!allowShortRepeat && isOldBaselineText(t)) continue;
              collectedAsst.push(t);
            }
            if (collectedAsst.length > 0) candidateText = userTurnBox ? collectedAsst.join('\n\n') : collectedAsst[collectedAsst.length - 1];
          }

          if (!candidateText && !userTurnBox && (hasNewUserTurn || allNodes.length > (job.baselineCount || 0))) {
            for (let i = allNodes.length - 1; i >= 0; i--) {
              if (i < (job.baselineCount || 0)) continue;
              const el = allNodes[i];
              if (job.baselineEls && job.baselineEls.has(el)) continue;
              if (isBaselineNode(el)) continue;
              if (job.lastBaselineEl && job.lastBaselineEl.isConnected && !isAfterLastBaseline(el)) continue;
              if (el.getAttribute('data-message-author-role') === 'user' || el.getAttribute('data-role') === 'user') continue;
              const rawElText = getNodeText(el);
              if (!rawElText || matchesPromptSig(rawElText)) continue;
              if (job.baselineSet && job.baselineSet.has(rawElText.slice(0, 220))) continue;
              let t = rawElText;
              if (t.startsWith(promptNorm)) t = t.slice(promptNorm.length).trim();
              t = cleanChrome(t);
              if (!t || isSameAsPrompt(t) || isOldBaselineText(t)) continue;
              candidateText = t;
              break;
            }
          }

          if (!candidateText) {
            let sliceStart = -1;
            if (hasNewMarker && markerIdx >= 0) sliceStart = markerIdx + endMarker.length;
            else if (hasNewNeedle && needleIdx >= 0) sliceStart = needleIdx + job.promptNeedle.length;
            if (sliceStart >= 0) {
              const after = cleanChrome(fullMain.slice(sliceStart));
              if (after && !isSameAsPrompt(after) && !isOldBaselineText(after)) candidateText = after;
            }
          }

          if (!candidateText) {
            for (let i = poolNet.length - 1; i >= 0; i--) {
              const nt = cleanChrome((poolNet[i].text || '').trim());
              if (nt && !isSameAsPrompt(nt) && !isOldBaselineText(nt)) { candidateText = nt; break; }
            }
            if (!candidateText && netState && netState.esLastAt > (job.netStartAt || 0) && netState.esText) {
              const est = cleanChrome(netState.esText);
              if (est && !isSameAsPrompt(est) && !isOldBaselineText(est)) candidateText = est;
            }
          }
        }

        const cleanupJob = () => {
          if (job && job.observer) { try { job.observer.disconnect(); } catch (_) {} }
          delete window.__museGroupJobs[jobId];
        };

        if (statusBusy) domGenerating = true;
        const isGenerating = domGenerating || netGenerating;

        if (candidateText && candidateText !== job.lastText) {
          job.lastText = candidateText;
          job.lastChangedAt = now;
        }

        const stableMs = now - (job.lastChangedAt || job.startedAt);
        const elapsedMs = now - job.startedAt;
        const recentDomMut = Boolean(job.lastDomMutAt && (now - job.lastDomMutAt) < (isAsyncAgent ? 2500 : 1200));
        const effectiveGenerating = isGenerating || recentDomMut;

        if (job.lastText) {
          const trimmedLines = job.lastText.trim().split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
          const lastLine = trimmedLines.length ? trimmedLines[trimmedLines.length - 1] : '';
          const looksIncomplete =
            (job.lastText.length < 24 && !/[。！？.!?]$/.test(job.lastText))
            || /(?:[:：\-—*•]|^(?:#{1,6}\s+|\d+[.、]\s*)[^\n。！？.!?]{1,28})$/.test(lastLine);
          const neededStableMs = isAsyncAgent
            ? (looksIncomplete ? 9000 : (job.lastText.length < 40 ? 6000 : 4500))
            : (looksIncomplete ? 3600 : (job.lastText.length < 24 ? 1800 : 1400));
          const quietFallbackMs = Math.max(neededStableMs + 1500, isAsyncAgent ? 7500 : 4200);
          const noDomFallbackMs = Math.max(neededStableMs + 2000, isAsyncAgent ? 9000 : 4800);
          const hardStableCapMs = isAsyncAgent ? 30000 : 22000;
          if (
            (!effectiveGenerating && stableMs >= neededStableMs)
            || (!isGenerating && stableMs >= quietFallbackMs)
            || (!domGenerating && !recentDomMut && stableMs >= noDomFallbackMs)
            || stableMs >= hardStableCapMs
          ) {
            cleanupJob();
            return JSON.stringify({ state: 'done', text: job.lastText, error: '' });
          }
          return JSON.stringify({ state: 'streaming', text: job.lastText, transient: false, error: '' });
        }

        const okPost = [...relevantNet].reverse().find((e) => e.method === 'POST' && e.status >= 200 && e.status < 300);
        const fatalChatNet = [...relevantNet].reverse().find((e) => e.status === 401 || e.status === 403 || e.status === 429 || (e.method === 'POST' && e.status >= 400));
        if (!isGenerating && fatalChatNet && (now - (fatalChatNet.updatedAt || fatalChatNet.startedAt)) >= 2500) {
          cleanupJob();
          const msg = (fatalChatNet.status === 401 || fatalChatNet.status === 403)
            ? ('账号登录态已失效（HTTP ' + fatalChatNet.status + '），请前往该账号页面重新登录')
            : fatalChatNet.status === 429
              ? '触发站点限流（HTTP 429），请稍后点击重试'
              : ('接口返回异常（HTTP ' + fatalChatNet.status + (fatalChatNet.errorSnippet ? '：' + fatalChatNet.errorSnippet : '') + '）');
          return JSON.stringify({ state: 'error', text: '', error: msg });
        }

        const stuckStillSending = Boolean(progressText && progressText.includes('仍在发送中') && elapsedMs >= 15000);
        if (stuckStillSending) {
          cleanupJob();
          return JSON.stringify({ state: 'stalled_retry', text: '', error: '' });
        }

        if (isAsyncAgent && !job.lastText && !progressText && sentIntoDom && elapsedMs >= 7000) {
          progressText = okPost ? ('已送达（HTTP ' + okPost.status + '），等待回复…') : '消息已发出，等待回复…';
        }

        const timedOut = stillUnsent
          ? (elapsedMs >= 20000)
          : isAsyncAgent
            ? (elapsedMs >= 95000)
            : (!isGenerating && elapsedMs >= 65000);
        if (timedOut) {
          cleanupJob();
          const waitedSec = Math.round(elapsedMs / 1000);
          const msg = stillUnsent
            ? '消息已填入但未能自动触发发送，请前往该账号页面检查输入框'
            : okPost
              ? ('消息已送达（已等待 ' + waitedSec + ' 秒），但未收到新回复，可前往该账号页查看或点击重试')
              : (!sentIntoDom && !relevantNet.some((e) => e.method === 'POST'))
                ? '未检测到发送请求发出，请检查该账号登录或网络状态后重试'
                : ('发送后未检测到新回复（已等待 ' + waitedSec + ' 秒），可前往查看或点击重试');
          return JSON.stringify({ state: 'error', text: '', error: msg });
        }

        return JSON.stringify({ state: 'streaming', text: progressText, transient: Boolean(progressText), error: '' });
      } catch (err) {
        return JSON.stringify({ state: 'error', text: '', error: String(err && (err.message || err)) });
      }
    })();"####
    .replace("__ADAPTER__", &a_json)
    .replace("__JOB_ID__", &j_json)
    .replace("__ALIAS__", &alias_json)
}

pub fn build_inject_composer_js(text: &str, auto_submit: bool) -> String {
  let t_json = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
  r####"    (() => {
      try {
        const text = __TEXT__;
        const autoSubmit = __AUTO_SUBMIT__;
        const list = Array.from(document.querySelectorAll('textarea, [contenteditable="true"], [role="textbox"]'))
          .filter((el) => !el.disabled && !el.readOnly && el.getBoundingClientRect().width >= 80);
        const el = list.sort((a, b) => b.getBoundingClientRect().bottom - a.getBoundingClientRect().bottom)[0];
        if (!el) return JSON.stringify({ ok: false, error: '未在当前页面找到 Muse 输入框' });
        el.focus();
        if (el.tagName === 'TEXTAREA' || el.tagName === 'INPUT') {
          const desc = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value');
          const cur = (el.value || '').trim();
          const next = cur ? (cur + '\n\n' + text) : text;
          if (desc && desc.set) desc.set.call(el, next); else el.value = next;
          el.dispatchEvent(new Event('input', { bubbles: true }));
        } else {
          const cur = (el.textContent || '').trim();
          const insertStr = cur ? ('\n\n' + text) : text;
          let inserted = false;
          try {
            const sel = window.getSelection();
            const range = document.createRange();
            range.selectNodeContents(el);
            range.collapse(false);
            if (sel) { sel.removeAllRanges(); sel.addRange(range); }
            inserted = document.execCommand('insertText', false, insertStr);
          } catch (_) {}
          if (!inserted || !(el.textContent || '').includes(text.slice(0, 24))) {
            el.textContent = cur ? (cur + '\n\n' + text) : text;
            try {
              el.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText', data: insertStr }));
            } catch (_) {
              el.dispatchEvent(new Event('input', { bubbles: true }));
            }
          }
        }
        if (autoSubmit) {
          setTimeout(() => {
            const btn = document.querySelector('button[aria-label*="发送"], button[aria-label*="Send" i], button[type="submit"]');
            if (btn && !btn.disabled) btn.click();
          }, 120);
        }
        return JSON.stringify({ ok: true });
      } catch (err) {
        return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
      }
    })();"####
    .replace("__TEXT__", &t_json)
    .replace("__AUTO_SUBMIT__", if auto_submit { "true" } else { "false" })
}

pub const RELAY_SCROLL_EARLIER_JS: &str = r####"(() => {
  try {
    const composers = Array.from(document.querySelectorAll('textarea, [contenteditable="true"], [role="textbox"]'))
      .filter((el) => el.getBoundingClientRect().width >= 80)
      .sort((a, b) => b.getBoundingClientRect().bottom - a.getBoundingClientRect().bottom);
    const comp = composers[0] || null;
    const winH = window.innerHeight || document.documentElement.clientHeight || 800;
    let chatCol = document.querySelector('main, [role="main"]') || document.body;
    if (comp) {
      let cur = comp.parentElement;
      while (cur && cur !== document.body && cur !== document.documentElement) {
        const r = cur.getBoundingClientRect();
        if (r.height >= winH * 0.45 && r.width >= 220) { chatCol = cur; break; }
        cur = cur.parentElement;
      }
    }
    let best = null;
    let bestScore = 0;
    const all = [chatCol, ...Array.from(chatCol.querySelectorAll('div, section, main'))];
    for (const el of all) {
      if (comp && (el === comp || (el.contains(comp) && el !== chatCol))) continue;
      const sh = el.scrollHeight || 0;
      const ch = el.clientHeight || 0;
      if (sh > ch + 24 && ch >= 160) {
        const st = getComputedStyle(el);
        if (/(auto|scroll|overlay)/.test(st.overflowY || st.overflow || '')) {
          const score = sh - ch + ch * 0.25;
          if (score > bestScore) { bestScore = score; best = el; }
        }
      }
    }
    if (best) {
      best.scrollTop = 0;
      best.dispatchEvent(new Event('scroll', { bubbles: true }));
      return JSON.stringify({ ok: true, scrolled: true, scrollHeight: best.scrollHeight });
    }
    window.scrollTo(0, 0);
    return JSON.stringify({ ok: true, scrolled: true, scrollHeight: document.documentElement.scrollHeight });
  } catch (err) {
    return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
  }
})();"####;

pub const RELAY_READ_CHAT_JS: &str = r####"(() => {
  try {
    const isLayoutVisible = (el, minW = 10, minH = 10) => {
      if (!el || !el.isConnected) return false;
      const r = el.getBoundingClientRect();
      if (r.width < minW || r.height < minH) return false;
      let cur = el;
      for (let d = 0; cur && cur.nodeType === 1 && d < 6; d++) {
        try {
          const st = getComputedStyle(cur);
          if (st.display === 'none' || st.visibility === 'hidden') return false;
          const op = parseFloat(st.opacity);
          if (!Number.isNaN(op) && op < 0.05) return false;
        } catch (_) {}
        cur = cur.parentElement;
      }
      return true;
    };
    const composers = Array.from(document.querySelectorAll('textarea, [contenteditable="true"], [role="textbox"]'))
      .filter((el) => isLayoutVisible(el, 80, 14))
      .sort((a, b) => b.getBoundingClientRect().bottom - a.getBoundingClientRect().bottom);
    const comp = composers[0] || null;
    const winH = window.innerHeight || document.documentElement.clientHeight || 800;
    let chatCol = document.querySelector('main, [role="main"]') || document.body;
    if (comp) {
      let cur = comp.parentElement;
      while (cur && cur !== document.body && cur !== document.documentElement) {
        const r = cur.getBoundingClientRect();
        if (r.height >= winH * 0.45 && r.width >= 220) { chatCol = cur; break; }
        cur = cur.parentElement;
      }
    }
    let composerBar = null;
    if (comp) {
      composerBar = comp;
      let cur = comp.parentElement;
      while (cur && cur !== chatCol && cur !== document.body) {
        const r = cur.getBoundingClientRect();
        if (r.height >= winH * 0.32) break;
        composerBar = cur;
        cur = cur.parentElement;
      }
    }
    const colRect = chatCol.getBoundingClientRect();
    const compTop = composerBar ? composerBar.getBoundingClientRect().top : (comp ? comp.getBoundingClientRect().top - 8 : winH + 9999);

    let feedRoot = chatCol;
    let bestScrollScore = 0;
    for (const el of chatCol.querySelectorAll('div, section, ul, ol')) {
      if (composerBar && (el === composerBar || el.contains(composerBar))) continue;
      if (el.closest('nav, aside, header, footer, form')) continue;
      const r = el.getBoundingClientRect();
      if (r.width < colRect.width * 0.45 || r.height < 140) continue;
      const sh = el.scrollHeight || 0;
      const ch = el.clientHeight || 0;
      try {
        const st = getComputedStyle(el);
        if (sh > ch + 16 && /(auto|scroll|overlay)/.test(st.overflowY || st.overflow || '')) {
          const score = sh + r.width * 0.3;
          if (score > bestScrollScore) { bestScrollScore = score; feedRoot = el; }
        }
      } catch (_) {}
    }

    let isGenerating = false;
    const stopEls = document.querySelectorAll('button[aria-label*="Stop" i], button[aria-label*="停止"], button[data-testid*="stop" i]');
    for (const s of stopEls) {
      if (s.closest && s.closest('nav, aside, header')) continue;
      if (isLayoutVisible(s, 12, 12) && !s.disabled) { isGenerating = true; break; }
    }
    if (!isGenerating && typeof window.__museIsWorking === 'function' && window.__museIsWorking()) {
      isGenerating = true;
    }
    const hasPendingApproval = Boolean(
      (typeof window.__museHasPendingApproval === 'function' && window.__museHasPendingApproval()) ||
      (typeof window.__museFindAuthPrompt === 'function' && window.__museFindAuthPrompt())
    );

    const isOutOfColX = (r) => {
      if (!colRect || colRect.width < 120) return false;
      return r.right < colRect.left - 20 || r.left > colRect.right + 20;
    };
    const isExcluded = (el) => {
      if (!el || !el.isConnected) return true;
      if (composerBar && (el === composerBar || composerBar.contains(el) || el.contains(composerBar))) return true;
      if (comp && (el === comp || el.contains(comp) || comp.contains(el))) return true;
      if (el.closest && el.closest('nav, aside, header, footer, form, [role="navigation"], [role="banner"], [role="dialog"]')) return true;
      const r = el.getBoundingClientRect();
      if (isOutOfColX(r)) return true;
      if (r.top >= colRect.top - 4 && r.bottom <= colRect.top + 66 && r.height < 64 && r.width > colRect.width * 0.7) {
        try {
          const pos = getComputedStyle(el).position;
          if (pos === 'sticky' || pos === 'fixed') return true;
        } catch (_) {}
      }
      return false;
    };

    const CHROME_LINE_RE = /^(?:Muse|已阅读|已读|已发送|已送达|已连接|空闲中|连接中|正在连接|消息|发送|发送消息|停止|复制|Copy|Copy code|Regenerate|重新生成|重试|Retry|Share|分享|Edit|编辑|Like|Dislike|留下心情|回复|共享页面|更多选项|附加文件|开始听写|添加附件|检查下载|Spaces|设置|新建|新对话|New chat|Today|Yesterday|今天|昨天|\d{1,2}:\d{2}|(?:上午|下午|AM|PM)?\s*\d{1,2}:\d{2}|(?:\d{4}年)?\d{1,2}月\d{1,2}日(?:\s+\d{1,2}:\d{2})?|星期[一二三四五六日天](?:\s+\d{1,2}:\d{2})?)$/i;

    const extractCleanText = (rootNode) => {
      if (!rootNode) return '';
      const skipSel = 'nav, aside, header, footer, form, button, script, style, svg, noscript, template, [hidden], [aria-hidden="true"]';
      const blockSel = 'p, div, li, tr, h1, h2, h3, h4, h5, h6, pre, blockquote, article, section';
      const parts = [];
      let lastBlk = null, lastRow = null, lastCell = null;
      try {
        const walker = document.createTreeWalker(rootNode, 4);
        let n;
        while ((n = walker.nextNode())) {
          const v = n.nodeValue;
          if (!v || !v.trim()) continue;
          const p = n.parentElement;
          if (!p || (p.closest && p.closest(skipSel))) continue;
          if (composerBar && composerBar.contains(p)) continue;
          const row = p.closest ? p.closest('tr') : null;
          const cell = p.closest ? p.closest('td, th') : null;
          const blk = (p.closest && p.closest(blockSel)) || p;
          if (parts.length > 0) {
            if (row && row === lastRow && cell && cell !== lastCell) parts.push(' | ');
            else if (blk !== lastBlk) parts.push('\n');
          }
          parts.push(v.trim());
          lastBlk = blk; lastRow = row; lastCell = cell;
        }
      } catch (_) {}
      let raw = parts.join('').replace(/\n{3,}/g, '\n\n').trim();
      if (!raw) raw = (rootNode.innerText || '').trim();
      const lines = raw.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
      while (lines.length && CHROME_LINE_RE.test(lines[0])) lines.shift();
      while (lines.length && CHROME_LINE_RE.test(lines[lines.length - 1])) lines.pop();
      return lines.join('\n').trim();
    };

    const extractImages = (rootNode) => {
      const imgs = [];
      if (!rootNode || !rootNode.querySelectorAll) return imgs;
      for (const img of rootNode.querySelectorAll('img')) {
        const src = img.currentSrc || img.src || '';
        if (!src || (!src.startsWith('http') && !src.startsWith('data:image/'))) continue;
        const r = img.getBoundingClientRect();
        const nw = img.naturalWidth || r.width || 0;
        const nh = img.naturalHeight || r.height || 0;
        if (Math.max(r.width, nw) < 72 || Math.max(r.height, nh) < 56) continue;
        if (!imgs.includes(src)) imgs.push(src);
        if (imgs.length >= 4) break;
      }
      return imgs;
    };

    const parseRgb = (bg) => {
      const m = String(bg || '').match(/rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)(?:\s*,\s*([\d.]+))?\s*\)/i);
      if (!m) return null;
      const a = m[4] === undefined ? 1 : parseFloat(m[4]);
      if (a < 0.12) return null;
      return { r: +m[1], g: +m[2], b: +m[3], a };
    };
    const colorLuma = (c) => c ? (0.299 * c.r + 0.587 * c.g + 0.114 * c.b) : -1;
    const colorSat = (c) => c ? (Math.max(c.r, c.g, c.b) - Math.min(c.r, c.g, c.b)) : 0;
    const feedBg = (() => { try { return getComputedStyle(feedRoot).backgroundColor || ''; } catch (_) { return ''; } })();
    const bodyBg = (() => { try { return getComputedStyle(document.body).backgroundColor || ''; } catch (_) { return ''; } })();
    const feedLuma = (() => {
      const fc = parseRgb(feedBg) || parseRgb(bodyBg);
      return fc ? colorLuma(fc) : 245;
    })();
    const isAccentUserStyle = (st) => {
      if (!st) return false;
      const bg = parseRgb(st.backgroundColor);
      if (!bg) return false;
      const fg = parseRgb(st.color);
      const bgL = colorLuma(bg);
      const fgL = fg ? colorLuma(fg) : -1;
      const sat = colorSat(bg);
      if (sat >= 48 && bgL < 185 && (fgL < 0 || fgL >= 175)) return true;
      if (feedLuma > 190 && bgL < 62 && fgL >= 195) return true;
      return false;
    };
    const isNeutralAssistantStyle = (st) => {
      if (!st) return false;
      const bg = parseRgb(st.backgroundColor);
      if (!bg) return false;
      const fg = parseRgb(st.color);
      const bgL = colorLuma(bg);
      const fgL = fg ? colorLuma(fg) : -1;
      const sat = colorSat(bg);
      if (feedLuma > 190 && sat <= 24 && bgL >= 185 && fgL >= 0 && fgL <= 125) return true;
      return false;
    };
    const maxCornerRadius = (st) => Math.max(
      parseFloat(st.borderTopLeftRadius || '0') || 0,
      parseFloat(st.borderTopRightRadius || '0') || 0,
      parseFloat(st.borderBottomLeftRadius || '0') || 0,
      parseFloat(st.borderBottomRightRadius || '0') || 0
    );
    const hasDistinctBg = (st) => {
      const bg = st.backgroundColor || '';
      if (!parseRgb(bg)) return false;
      return bg !== feedBg && bg !== bodyBg;
    };
    const feedRect = feedRoot.getBoundingClientRect();

    const detectRoleHint = (el, bubbleEl) => {
      const attrRole = (el.getAttribute('data-message-author-role') || el.getAttribute('data-role') || '').toLowerCase();
      if (attrRole === 'user' || attrRole === 'human') return 'user';
      if (attrRole === 'assistant' || attrRole === 'bot' || attrRole === 'model') return 'assistant';
      const tid = (el.getAttribute('data-testid') || '').toLowerCase();
      if (/(?:^|[-_])(user|human|outgoing|self)(?:$|[-_])/.test(tid)) return 'user';
      if (/(?:^|[-_])(assistant|bot|incoming|muse|ai)(?:$|[-_])/.test(tid)) return 'assistant';
      const probe = bubbleEl || el;
      const pr = probe.getBoundingClientRect();
      let cur = probe;
      for (let d = 0; cur && cur !== feedRoot && d < 4; d++) {
        try {
          const st = getComputedStyle(cur);
          if (isAccentUserStyle(st)) return 'user';
          if (d === 0 && isNeutralAssistantStyle(st)) return 'assistant';
        } catch (_) {}
        cur = cur.parentElement;
      }
      cur = probe;
      for (let d = 0; cur && cur !== feedRoot && d < 5; d++) {
        try {
          const st = getComputedStyle(cur);
          const cr = cur.getBoundingClientRect();
          const par = cur.parentElement;
          const parW = par ? par.getBoundingClientRect().width : feedRect.width;
          if ((st.alignSelf === 'flex-end' || st.alignSelf === 'end') && cr.width < parW * 0.86) return 'user';
          if ((st.alignSelf === 'flex-start' || st.alignSelf === 'start') && cr.width < parW * 0.86) return 'assistant';
          const ml = parseFloat(st.marginLeft || '0') || 0;
          const mr = parseFloat(st.marginRight || '0') || 0;
          if (ml >= 52 && mr <= 18 && cr.width < parW * 0.82) return 'user';
          if (par && par !== feedRoot) {
            const pst = getComputedStyle(par);
            if ((pst.display === 'flex' || pst.display === 'inline-flex') && !/column/.test(pst.flexDirection || '')) {
              if ((pst.justifyContent === 'flex-end' || pst.justifyContent === 'end') && cr.width < parW * 0.86) return 'user';
              if ((pst.justifyContent === 'flex-start' || pst.justifyContent === 'start') && cr.width < parW * 0.86) return 'assistant';
            }
          }
        } catch (_) {}
        cur = cur.parentElement;
      }
      if (el !== probe) {
        for (const img of el.querySelectorAll('img')) {
          const ir = img.getBoundingClientRect();
          if (ir.width >= 16 && ir.width <= 48 && ir.height >= 16 && ir.height <= 48 && ir.right <= pr.left + 8) return 'assistant';
        }
      }
      return null;
    };

    const isMessageWrapper = (el) => {
      const tid = (el.getAttribute('data-testid') || '').toLowerCase();
      if (/list|container|scroll|wrapper|feed|history|timestamp|time|date|header|footer|avatar/.test(tid)) return true;
      return el.querySelectorAll('[data-message-author-role], [data-role="user"], [data-role="assistant"], [data-testid="message-bubble"], [data-testid="message-text"], article').length > 1;
    };

    const rawItems = [];
    const explicitSel = '[data-message-author-role], [data-role="user"], [data-role="assistant"], [data-testid="message-bubble"], [data-testid="message-text"], [data-testid*="message-item" i], [data-testid*="chat-message" i], [data-testid*="turn" i], article';
    const explicit = Array.from(feedRoot.querySelectorAll(explicitSel))
      .filter((n) => !isExcluded(n) && !isMessageWrapper(n) && isLayoutVisible(n, 16, 12));
    const keptExplicit = explicit.filter((n) => !explicit.some((o) => o !== n && o.contains(n)));
    for (const n of keptExplicit) {
      const r = n.getBoundingClientRect();
      if (r.top >= compTop) continue;
      const txt = extractCleanText(n);
      const imgs = extractImages(n);
      if (!txt && imgs.length === 0) continue;
      rawItems.push({ el: n, probe: n, rect: r, top: r.top, roleHint: detectRoleHint(n, n), content: txt, images: imgs });
    }

    if (rawItems.length < 2) {
      const rowItems = [];
      const rows = Array.from(feedRoot.querySelectorAll('[role="row"], [role="listitem"], [role="gridcell"]'))
        .filter((n) => !isExcluded(n) && isLayoutVisible(n, 24, 16));
      const leafRows = rows.filter((n) => !rows.some((o) => o !== n && n.contains(o)));
      const useRows = leafRows.length > 0 ? leafRows : rows;
      for (const row of useRows) {
        const rr = row.getBoundingClientRect();
        if (rr.top >= compTop) continue;
        let innerBubble = null;
        for (const sub of row.querySelectorAll('div, span, p')) {
          if (!isLayoutVisible(sub, 16, 14)) continue;
          const sr = sub.getBoundingClientRect();
          if (sr.width >= feedRect.width * 0.92) continue;
          try {
            const st = getComputedStyle(sub);
            if (isAccentUserStyle(st) || (hasDistinctBg(st) && maxCornerRadius(st) >= 6)) {
              innerBubble = sub;
              break;
            }
          } catch (_) {}
        }
        if (!innerBubble) innerBubble = row.querySelector('[dir="auto"], [class*="markdown" i], [class*="prose" i]') || row;
        const txt = extractCleanText(row);
        const imgs = extractImages(row);
        if (!txt && imgs.length === 0) continue;
        const pr = innerBubble.getBoundingClientRect();
        rowItems.push({ el: row, probe: innerBubble, rect: pr, top: rr.top, roleHint: detectRoleHint(row, innerBubble), content: txt, images: imgs });
      }
      if (rowItems.length > rawItems.length) {
        rawItems.length = 0;
        rawItems.push(...rowItems);
      }
    }

    if (rawItems.length === 0) {
      const bubbles = [];
      for (const el of feedRoot.querySelectorAll('div, section, span')) {
        if (isExcluded(el) || !isLayoutVisible(el, 20, 18)) continue;
        const r = el.getBoundingClientRect();
        if (r.top >= compTop || r.width > feedRect.width * 0.94) continue;
        try {
          const st = getComputedStyle(el);
          const rad = maxCornerRadius(st);
          if ((isAccentUserStyle(st) && rad >= 4) || (hasDistinctBg(st) && rad >= 6)) {
            const txt = extractCleanText(el);
            const imgs = extractImages(el);
            if (txt || imgs.length > 0) bubbles.push({ el, r, txt, imgs, isAccent: isAccentUserStyle(st) });
          }
        } catch (_) {}
      }
      const keptBubbles = bubbles.filter((b) => !bubbles.some((o) => o.el !== b.el && o.el.contains(b.el)));
      for (const b of keptBubbles) {
        rawItems.push({ el: b.el, probe: b.el, rect: b.r, top: b.r.top, roleHint: b.isAccent ? 'user' : detectRoleHint(b.el, b.el), content: b.txt, images: b.imgs });
      }
      const textBlocks = [];
      for (const el of feedRoot.querySelectorAll('[dir="auto"], [class*="markdown" i], [class*="prose" i]')) {
        if (isExcluded(el) || !isLayoutVisible(el, 16, 14)) continue;
        if (keptBubbles.some((b) => b.el === el || b.el.contains(el) || el.contains(b.el))) continue;
        const r = el.getBoundingClientRect();
        if (r.top >= compTop) continue;
        const txt = extractCleanText(el);
        const imgs = extractImages(el);
        if (!txt && imgs.length === 0) continue;
        textBlocks.push({ el, r, txt, imgs });
      }
      const keptBlocks = textBlocks.filter((b) => !textBlocks.some((o) => o.el !== b.el && o.el.contains(b.el)));
      for (const b of keptBlocks) {
        rawItems.push({ el: b.el, probe: b.el, rect: b.r, top: b.r.top, roleHint: detectRoleHint(b.el, b.el), content: b.txt, images: b.imgs });
      }
    }

    let trackLeft = Infinity, trackRight = -Infinity;
    for (const item of rawItems) {
      if (item.rect && item.rect.width > 12) {
        if (item.rect.left < trackLeft) trackLeft = item.rect.left;
        if (item.rect.right > trackRight) trackRight = item.rect.right;
      }
    }
    if (!Number.isFinite(trackLeft)) { trackLeft = feedRect.left; trackRight = feedRect.right; }
    const refLeft = Math.max(feedRect.left, trackLeft);
    const refRight = Math.min(feedRect.right, Math.max(trackRight, feedRect.left + feedRect.width * 0.72));
    const refWidth = Math.max(180, refRight - refLeft);
    for (const item of rawItems) {
      if (item.roleHint) {
        item.role = item.roleHint;
      } else {
        const r = item.rect;
        if (r && r.width > 0 && r.width < refWidth * 0.80) {
          const leftGap = r.left - refLeft;
          const rightGap = refRight - r.right;
          if (leftGap >= 56 && rightGap <= 42 && leftGap > rightGap + 44) item.role = 'user';
          else item.role = 'assistant';
        } else {
          item.role = 'assistant';
        }
      }
    }

    rawItems.sort((a, b) => {
      if (Math.abs(a.top - b.top) > 6) return a.top - b.top;
      if (a.el && b.el && a.el !== b.el) {
        const pos = a.el.compareDocumentPosition(b.el);
        if (pos & 4) return -1;
        if (pos & 2) return 1;
      }
      return 0;
    });

    const messages = [];
    for (const item of rawItems) {
      const content = (item.content || '').trim();
      const images = Array.isArray(item.images) ? item.images : [];
      if (!content && images.length === 0) continue;
      const prev = messages[messages.length - 1];
      if (prev && prev.role === item.role && prev.content === content && (prev.images || []).join(',') === images.join(',')) continue;
      if (prev && prev.role === item.role && content && prev.content && prev.content.includes(content) && images.length === 0) continue;
      const msg = { role: item.role, content };
      if (images.length > 0) msg.images = images;
      messages.push(msg);
    }

    const bodyLen = ((document.body && document.body.innerText) || '').trim().length;
    return JSON.stringify({
      ok: true,
      title: (document.title || 'Muse').replace(/\s*[-|·]\s*Muse.*$/i, '').trim() || 'Muse',
      url: location.href,
      isGenerating,
      hasPendingApproval,
      hasComposer: Boolean(comp),
      bodyLen,
      messages: messages.slice(-80),
    });
  } catch (err) {
    return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
  }
})();"####;

pub const RELAY_APPROVE_PENDING_JS: &str = r####"(() => {
  try {
    if (typeof window.__museScanAutoApprove === 'function' && window.__museScanAutoApprove(true)) {
      return JSON.stringify({ ok: true, approved: true });
    }
    const denyRe = /(删除|清除|重置|覆盖|强制|格式化|退出|注销|delete|remove|drop|reset|overwrite|format|logout|deny|reject|cancel|拒绝|取消)/i;
    const allowRe = /^(允许|同意|确认|批准|继续|仅本次允许|Allow|Approve|Confirm|Continue|Accept|Allow once)$/i;
    for (const b of document.querySelectorAll('button, [role="button"]')) {
      if (b.disabled || b.getAttribute('aria-disabled') === 'true') continue;
      const r = b.getBoundingClientRect();
      if (r.width < 20 || r.height < 16) continue;
      const txt = (b.innerText || b.getAttribute('aria-label') || '').trim();
      if (!txt || denyRe.test(txt)) continue;
      if (allowRe.test(txt)) {
        b.click();
        return JSON.stringify({ ok: true, approved: true, label: txt });
      }
    }
    return JSON.stringify({ ok: true, approved: false });
  } catch (err) {
    return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
  }
})();"####;

pub const RELAY_OPEN_SIDE_CHATS_JS: &str = r####"(() => {
  try {
    const isVis = (el, minW = 14, minH = 14) => {
      if (!el || !el.isConnected) return false;
      const r = el.getBoundingClientRect();
      if (r.width < minW || r.height < minH) return false;
      try {
        const st = getComputedStyle(el);
        if (st.display === 'none' || st.visibility === 'hidden' || parseFloat(st.opacity) < 0.05) return false;
      } catch (_) {}
      return true;
    };
    const clean = (s) => String(s || '').replace(/\s+/g, ' ').trim();
    const SIDE_BTN_RE = /^(?:旁聊|子对话|侧边对话|全部旁聊|Side\s*chats?|Side\s*threads?|Threads?)$/i;
    const MENU_BTN_RE = /(?:旁聊|side\s*chat|thread|sidebar|drawer|menu|侧边栏|菜单|会话列表)/i;

    const clickables = Array.from(document.querySelectorAll('button, a, [role="button"], [role="tab"], [role="menuitem"], summary, div[tabindex="0"]'))
      .filter((el) => isVis(el, 16, 16));
    const explicitSideBtn = clickables.find((el) => {
      const txt = clean((el.innerText || '').split(/\r?\n/)[0] || '');
      const aria = clean(el.getAttribute('aria-label') || el.getAttribute('title') || '');
      return SIDE_BTN_RE.test(txt) || SIDE_BTN_RE.test(aria);
    });
    if (explicitSideBtn) {
      if (explicitSideBtn.getAttribute('aria-expanded') === 'true') {
        return JSON.stringify({ ok: true, clicked: false, alreadyOpen: true, label: clean(explicitSideBtn.innerText || '旁聊') });
      }
      explicitSideBtn.click();
      return JSON.stringify({ ok: true, clicked: true, kind: 'side_btn', label: clean(explicitSideBtn.innerText || '旁聊') });
    }
    const openDialog = Array.from(document.querySelectorAll('[role="dialog"], [aria-modal="true"]')).find((d) => isVis(d, 160, 160));
    if (openDialog) return JSON.stringify({ ok: true, clicked: false, alreadyOpen: true });
    const topLeftBtns = clickables.filter((b) => {
      const r = b.getBoundingClientRect();
      return r.width >= 20 && r.width <= 120 && r.height >= 20 && r.height <= 64 && r.left < 140 && r.top < 110;
    });
    const menuBtn = topLeftBtns.find((b) => MENU_BTN_RE.test(clean((b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('title') || '') + ' ' + (b.innerText || '')))) || topLeftBtns[0];
    if (menuBtn) {
      menuBtn.click();
      return JSON.stringify({ ok: true, clicked: true, kind: 'menu_btn' });
    }
    return JSON.stringify({ ok: true, clicked: false });
  } catch (err) {
    return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
  }
})();"####;

pub const RELAY_CLOSE_OVERLAY_JS: &str = r####"(() => {
  try {
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', keyCode: 27, bubbles: true }));
    for (const d of document.querySelectorAll('[role="dialog"], [aria-modal="true"]')) {
      const r = d.getBoundingClientRect();
      if (r.width < 100 || r.height < 100) continue;
      const closeBtn = Array.from(d.querySelectorAll('button, [role="button"]')).find((b) => /^(?:关闭|Close|×|✕|返回|Back)$/i.test(((b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('title') || '') + ' ' + (b.innerText || '')).trim()));
      if (closeBtn) closeBtn.click();
    }
    return JSON.stringify({ ok: true });
  } catch (err) {
    return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
  }
})();"####;

pub const RELAY_OPEN_SPACES_JS: &str = r####"(() => {
  try {
    const isVis = (el, minW = 14, minH = 14) => {
      if (!el || !el.isConnected) return false;
      const r = el.getBoundingClientRect();
      if (r.width < minW || r.height < minH) return false;
      try {
        const st = getComputedStyle(el);
        if (st.display === 'none' || st.visibility === 'hidden' || parseFloat(st.opacity) < 0.05) return false;
      } catch (_) {}
      return true;
    };
    const clean = (s) => String(s || '').replace(/\s+/g, ' ').trim();
    const MAIN_OR_FEED_RE = /^(?:主聊|主聊天|主对话|Main\s*chat|动态|Feed|Activity)$/i;
    const SPACE_TAB_RE = /^(?:空间|全部空间|我的空间|Spaces|Workspace|工作空间)$/i;
    const SIDEBAR_BTN_RE = /(?:侧边栏|展开|菜单|sidebar|drawer|menu|navigation|nav)/i;
    const clickables = Array.from(document.querySelectorAll('a, button, [role="button"], [role="tab"], [role="menuitem"], summary, div[tabindex="0"]'))
      .filter((el) => isVis(el, 16, 16));
    const leftRailVisible = clickables.some((el) => {
      const r = el.getBoundingClientRect();
      const txt = clean((el.innerText || '').split(/\r?\n/)[0] || '');
      return r.left < 280 && MAIN_OR_FEED_RE.test(txt);
    });
    if (leftRailVisible) return JSON.stringify({ ok: true, clicked: false, alreadyOpen: true, kind: 'left_rail' });
    const spaceTab = clickables.find((el) => {
      const href = (el.getAttribute('href') || '').toLowerCase();
      const txt = clean((el.innerText || '').split(/\r?\n/)[0] || '');
      const aria = clean(el.getAttribute('aria-label') || el.getAttribute('title') || '');
      return href === '/spaces' || href.endsWith('/spaces') || SPACE_TAB_RE.test(txt) || SPACE_TAB_RE.test(aria);
    });
    if (spaceTab) {
      if (spaceTab.getAttribute('aria-expanded') === 'true') return JSON.stringify({ ok: true, clicked: false, alreadyOpen: true });
      spaceTab.click();
      return JSON.stringify({ ok: true, clicked: true, kind: 'space_tab', label: clean(spaceTab.innerText || spaceTab.getAttribute('aria-label') || '空间') });
    }
    const topLeftBtns = clickables.filter((b) => {
      const r = b.getBoundingClientRect();
      return r.width >= 20 && r.width <= 110 && r.height >= 20 && r.height <= 64 && r.left < 130 && r.top < 110;
    });
    const toggleBtn = topLeftBtns.find((b) => SIDEBAR_BTN_RE.test(clean((b.getAttribute('aria-label') || '') + ' ' + (b.getAttribute('title') || '') + ' ' + (b.innerText || '')))) || topLeftBtns[0];
    if (toggleBtn) {
      toggleBtn.click();
      return JSON.stringify({ ok: true, clicked: true, kind: 'sidebar_toggle' });
    }
    return JSON.stringify({ ok: true, clicked: false });
  } catch (err) {
    return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
  }
})();"####;

pub const RELAY_LIST_THREADS_JS: &str = r####"(() => {
  try {
    const isVis = (el, minW = 12, minH = 12) => {
      if (!el || !el.isConnected) return false;
      const r = el.getBoundingClientRect();
      if (r.width < minW || r.height < minH) return false;
      try {
        const st = getComputedStyle(el);
        if (st.display === 'none' || st.visibility === 'hidden' || parseFloat(st.opacity) < 0.05) return false;
      } catch (_) {}
      return true;
    };
    const cleanLine = (s) => String(s || '').replace(/\s+/g, ' ').trim();
    const NAV_SECTION_RE = /^(?:对话|聊天|主页|首页|消息|Chat|Chats|Home|空间|Spaces|工作台|电脑|Computer|Workspace|邮件|收件箱|Inbox|Mail|媒体|视频|Media|应用|插件|工具|连接|Apps|Tools|Integrations|设置|偏好|偏好设置|Settings|Preferences)$/i;
    const MAIN_CHAT_RE = /^(?:主聊|主聊天|主对话|Main\s*chat|Main)$/i;
    const FEED_RE = /^(?:动态|Activity|Feed|Updates|探索|Discover)$/i;
    const TRIGGER_OR_CHROME_RE = /^(?:旁聊|子对话|侧边对话|Side\s*chats?|Side\s*threads?|Threads?|最近|历史|全部|置顶|Pinned|Recent|History|All|关闭|Close|返回|Back|退出|注销|登录|注册|Log out|Sign out|Upgrade|升级|帮助|Help|隐私|Privacy|条款|Terms|折叠|收起|展开|Collapse|Expand|Search|搜索|更多|更多选项|More|发送|Send|停止|Stop|分享|Share|编辑|Edit|删除|Delete|取消|Cancel|确认|Confirm)$/i;
    const NEW_THREAD_RE = /^(?:新建旁聊|新旁聊|开始旁聊|新建对话|新对话|发起旁聊|New\s*side\s*chat|New\s*thread|New\s*chat|\+\s*(?:旁聊|新建|New))$/i;
    const NEW_SPACE_RE = /^(?:新建空间|新空间|创建空间|New\s*space|Create\s*space|\+\s*空间)$/i;
    const SPACE_HEADING_RE = /(?:空间|Spaces?|工作空间|Workspace|文档|笔记|知识库)/i;
    const SIDE_HEADING_RE = /(?:旁聊|子对话|Side\s*chats?|Side\s*threads?|Threads?)/i;

    const curPath = (location.pathname || '/').replace(/\/+$/, '') || '/';
    const winW = window.innerWidth || 1000;
    const winH = window.innerHeight || 800;

    const composer = Array.from(document.querySelectorAll('textarea, [contenteditable="true"], [role="textbox"]'))
      .filter((el) => isVis(el, 80, 14))
      .sort((a, b) => b.getBoundingClientRect().bottom - a.getBoundingClientRect().bottom)[0] || null;
    let chatMainCol = null;
    if (composer) {
      let cur = composer.parentElement;
      while (cur && cur !== document.body) {
        const r = cur.getBoundingClientRect();
        if (r.height >= winH * 0.45 && r.width >= 260 && r.width <= winW * 0.92) { chatMainCol = cur; break; }
        cur = cur.parentElement;
      }
    }

    const navTabs = [];
    let newSideChatLabel = '';
    let newSpaceLabel = '';
    const seenNavKeys = new Set();

    const parseHref = (el) => {
      const a = el.tagName === 'A' ? el : (el.querySelector ? el.querySelector('a[href]') : null);
      const raw = (a && a.getAttribute('href')) || el.getAttribute('href') || '';
      if (!raw || raw.startsWith('#') || raw.startsWith('javascript:')) return { fullHref: '', pathname: '' };
      try {
        const u = new URL(raw, location.origin);
        if (u.hostname === 'muse.ai' || u.hostname.endsWith('.muse.ai')) {
          return { fullHref: u.href, pathname: (u.pathname || '/').replace(/\/+$/, '') || '/' };
        }
      } catch (_) {}
      return { fullHref: '', pathname: '' };
    };

    const addNavTab = (label, fullHref, pathname, isActive, hasUnread) => {
      const key = (pathname || label).toLowerCase();
      if (!key || seenNavKeys.has(key)) return;
      seenNavKeys.add(key);
      navTabs.push({ label: label || pathname.replace(/^\//, '') || '主聊天', href: fullHref, pathname, active: Boolean(isActive), unread: Boolean(hasUnread) });
    };

    for (const el of document.querySelectorAll('nav a, nav button, aside a, aside button, [role="navigation"] a, [role="navigation"] button, a[href^="/"]')) {
      if (!isVis(el, 18, 18)) continue;
      const r = el.getBoundingClientRect();
      const { fullHref, pathname } = parseHref(el);
      const aria = cleanLine(el.getAttribute('aria-label') || el.getAttribute('title') || '');
      const txt = cleanLine((el.innerText || '').split(/\r?\n/)[0] || '');
      const label = (txt || aria).slice(0, 36);
      const inBottomOrNav = r.top > winH - 110 || Boolean(el.closest('nav, [role="navigation"]')) || r.left < 96;
      const isKnownPath = /^\/(?:spaces|settings|inbox|mail|media|apps|tools|computer|profile|account|explore|files|memory|feed|activity)?$/.test(pathname);
      if ((NAV_SECTION_RE.test(label) || FEED_RE.test(label) || (isKnownPath && pathname)) && inBottomOrNav) {
        const isActive = el.getAttribute('aria-current') === 'page' || el.getAttribute('aria-selected') === 'true' || (pathname && pathname === curPath);
        const hasUnread = Boolean(el.querySelector('[class*="unread" i], [class*="dot" i], [class*="badge" i]') || /未读|unread/i.test(aria));
        const displayLabel = label || (pathname === '/' ? '主聊天' : pathname === '/spaces' ? '空间' : pathname === '/settings' ? '设置' : pathname.replace(/^\//, ''));
        addNavTab(displayLabel, fullHref, pathname, isActive, hasUnread);
      }
    }

    const containerSet = new Set();
    for (const sel of ['[role="dialog"]', '[aria-modal="true"]', '[role="menu"]', '[role="listbox"]', '[role="tree"]', 'aside', 'nav', '[role="navigation"]']) {
      for (const c of document.querySelectorAll(sel)) if (isVis(c, 80, 80)) containerSet.add(c);
    }
    for (const el of document.querySelectorAll('div, section, ul')) {
      if (!isVis(el, 100, 120)) continue;
      if (chatMainCol && (el === chatMainCol || chatMainCol.contains(el))) continue;
      const r = el.getBoundingClientRect();
      if (r.width <= 480 && r.left < winW * 0.55 && r.height >= 140) {
        try {
          const st = getComputedStyle(el);
          if (/(auto|scroll|overlay)/.test(st.overflowY || '') || st.position === 'fixed' || st.position === 'absolute' || (r.left <= 36 && r.width <= 320 && r.height >= winH * 0.45)) containerSet.add(el);
        } catch (_) {}
      }
    }

    const rowCandidates = [];
    const seenEls = new Set();
    const considerEl = (el, inDialogOrDrawer) => {
      if (!el || seenEls.has(el) || !isVis(el, 44, 24)) return;
      if (chatMainCol && chatMainCol.contains(el) && !el.closest('[role="dialog"], [aria-modal="true"], [role="menu"], aside, nav')) return;
      const r = el.getBoundingClientRect();
      if (r.height < 24 || r.height > 136 || r.width > 520) return;
      if (r.top > winH - 76 && !inDialogOrDrawer) return;
      seenEls.add(el);
      rowCandidates.push({ el, r, inDialogOrDrawer });
    };

    for (const container of containerSet) {
      const inDialog = Boolean(container.matches('[role="dialog"], [aria-modal="true"], [role="menu"], [role="listbox"]'));
      for (const el of container.querySelectorAll('a[href], button, [role="button"], [role="listitem"], [role="option"], [role="menuitem"], [role="treeitem"], [tabindex="0"], li')) {
        considerEl(el, inDialog);
      }
      for (const el of container.querySelectorAll('div')) {
        if (seenEls.has(el) || !isVis(el, 84, 28)) continue;
        const r = el.getBoundingClientRect();
        if (r.height < 28 || r.height > 116 || r.width > 460) continue;
        try { if (getComputedStyle(el).cursor === 'pointer') considerEl(el, inDialog); } catch (_) {}
      }
    }
    const leftRailLimit = Math.min(340, winW * 0.42);
    for (const el of document.querySelectorAll('a[href], button, [role="button"], [role="listitem"], [role="menuitem"], [role="treeitem"], [tabindex="0"]')) {
      if (seenEls.has(el) || !isVis(el, 44, 24)) continue;
      const r = el.getBoundingClientRect();
      if (r.left < leftRailLimit && r.right <= leftRailLimit + 100 && r.height >= 24 && r.height <= 96) considerEl(el, false);
    }
    for (const a of document.querySelectorAll('a[href*="/c/"], a[href*="/chat/"], a[href*="/thread"], a[href*="/side"], a[href*="/conversation"], a[href*="/space"], a[href*="/spaces/"]')) {
      considerEl(a, true);
    }

    const leafCandidates = rowCandidates.filter((c) => !rowCandidates.some((o) => o.el !== c.el && c.el.contains(o.el) && o.r.height >= 26));

    const findSectionHint = (el) => {
      let cur = el;
      for (let depth = 0; cur && cur !== document.body && depth < 6; depth++) {
        const meta = [cur.getAttribute('aria-label') || '', cur.getAttribute('data-testid') || '', typeof cur.className === 'string' ? cur.className : ''].join(' ');
        if (/\b(?:spaces?|workspace|canvas|docs?)\b/i.test(meta)) return 'space';
        if (/\b(?:side[-_]?chats?|threads?|conversations?)\b/i.test(meta)) return 'side_chat';
        let sib = cur.previousElementSibling;
        let sibSteps = 0;
        while (sib && sibSteps < 4) {
          const sr = sib.getBoundingClientRect();
          if (sr.height > 0 && sr.height <= 48) {
            const sTxt = cleanLine(sib.innerText || sib.getAttribute('aria-label') || '');
            if (sTxt && sTxt.length <= 24) {
              if (SPACE_HEADING_RE.test(sTxt)) return 'space';
              if (SIDE_HEADING_RE.test(sTxt)) return 'side_chat';
            }
          }
          sib = sib.previousElementSibling;
          sibSteps++;
        }
        cur = cur.parentElement;
      }
      return '';
    };

    const parsedRows = [];
    let mainRailLeft = null;
    for (const { el, r, inDialogOrDrawer } of leafCandidates) {
      const { fullHref, pathname } = parseHref(el);
      const aria = cleanLine(el.getAttribute('aria-label') || el.getAttribute('title') || '');
      const textLines = (el.innerText || '').split(/\r?\n/).map(cleanLine).filter(Boolean);
      const title = (textLines[0] || aria || '').slice(0, 72);
      const preview = textLines.length > 1 ? textLines.slice(1).join(' · ').slice(0, 96) : '';
      if (!title) continue;
      if (NEW_THREAD_RE.test(title) || NEW_THREAD_RE.test(aria)) { if (!newSideChatLabel) newSideChatLabel = title || aria; continue; }
      if (NEW_SPACE_RE.test(title) || NEW_SPACE_RE.test(aria)) { if (!newSpaceLabel) newSpaceLabel = title || aria; continue; }
      if (TRIGGER_OR_CHROME_RE.test(title)) continue;
      if (FEED_RE.test(title) || /^\/(?:feed|activity|updates|discover)$/i.test(pathname)) {
        if (mainRailLeft === null && r.left < 240) mainRailLeft = r.left;
        addNavTab(title, fullHref, pathname, pathname === curPath, false);
        continue;
      }
      if (/^\/(?:settings|inbox|mail|media|apps|tools|computer|profile|account)$/i.test(pathname)) continue;
      if (NAV_SECTION_RE.test(title) && !MAIN_CHAT_RE.test(title)) continue;

      const isActive = el.getAttribute('aria-current') === 'page' || el.getAttribute('aria-selected') === 'true' || el.getAttribute('data-active') === 'true' || el.getAttribute('data-state') === 'active' || (pathname && pathname === curPath && pathname !== '/');
      const hasUnread = Boolean(el.querySelector('[class*="unread" i], [class*="dot" i], [class*="badge" i], [data-unread="true"]') || /未读|unread/i.test(aria + ' ' + preview));

      let kind = '';
      if (MAIN_CHAT_RE.test(title) || pathname === '/') {
        kind = 'main';
        if (r.left < 240) mainRailLeft = r.left;
      } else if (/^\/(?:spaces?|canvas|docs?|notes?|boards?|workspaces?|projects?)(?:\/|$)/i.test(pathname)) kind = 'space';
      else if (/^\/(?:c|chat|chats|side|side-chat|sidechat|thread|threads|conversation|conversations|dm)\//i.test(pathname)) kind = 'side_chat';
      else if (/未读更新|unread/i.test(preview)) kind = 'side_chat';
      else kind = findSectionHint(el);
      if (!kind) {
        if (/空间/.test(title) || /^(?:点子|目标|备忘|待办|日程|Ideas|Goals|Notes|Tasks)$/i.test(title)) kind = 'space';
      }
      parsedRows.push({
        el, r, colBucket: Math.round(r.left / 70), inDialogOrDrawer, kind,
        item: { id: pathname || ('item_' + parsedRows.length), title, preview, href: fullHref, active: Boolean(isActive), unread: Boolean(hasUnread) },
      });
    }

    const colStats = new Map();
    for (const row of parsedRows) {
      if (row.kind !== 'space' && row.kind !== 'side_chat') continue;
      const st = colStats.get(row.colBucket) || { space: 0, side_chat: 0 };
      st[row.kind] += 1;
      colStats.set(row.colBucket, st);
    }
    for (const row of parsedRows) {
      if (row.kind) continue;
      if (row.inDialogOrDrawer) {
        const dlg = row.el.closest('[role="dialog"], [aria-modal="true"], [role="menu"], [role="listbox"]');
        const dlgHead = dlg ? cleanLine((dlg.innerText || '').slice(0, 120)) : '';
        if (SIDE_HEADING_RE.test(dlgHead) && !SPACE_HEADING_RE.test(dlgHead)) row.kind = 'side_chat';
        else row.kind = 'space';
        continue;
      }
      if (mainRailLeft !== null) {
        if (Math.abs(row.r.left - mainRailLeft) <= 48) { row.kind = 'space'; continue; }
        if (row.r.left > mainRailLeft + 60) {
          const st = colStats.get(row.colBucket);
          row.kind = (st && st.side_chat > 0) ? 'side_chat' : 'space';
          continue;
        }
      }
      const st = colStats.get(row.colBucket);
      if (st && st.side_chat > 0 && st.space === 0) row.kind = 'side_chat';
      else row.kind = 'space';
    }
    parsedRows.sort((a, b) => (a.colBucket !== b.colBucket ? a.colBucket - b.colBucket : a.r.top - b.r.top));

    let mainChat = null;
    const sideChats = [];
    const spaces = [];
    const seenSide = new Set();
    const seenSpace = new Set();
    for (const row of parsedRows) {
      const key = (row.item.href || row.item.title).toLowerCase();
      if (row.kind === 'main') {
        if (!mainChat) mainChat = { ...row.item, isSideChat: false, kind: 'main' };
      } else if (row.kind === 'space') {
        if (seenSpace.has(key)) continue;
        seenSpace.add(key);
        spaces.push({ ...row.item, isSideChat: false, kind: 'space' });
      } else {
        if (seenSide.has(key)) continue;
        seenSide.add(key);
        sideChats.push({ ...row.item, isSideChat: true, kind: 'side_chat' });
      }
    }
    const pureSideChats = sideChats.filter((c) => !seenSpace.has((c.href || c.title).toLowerCase()));
    const threads = [];
    if (mainChat) threads.push(mainChat);
    threads.push(...pureSideChats);

    return JSON.stringify({
      ok: true,
      url: location.href,
      title: (document.title || 'Muse').replace(/\s*[-|·]\s*Muse.*$/i, '').trim() || 'Muse',
      mainChat,
      threads: threads.slice(0, 40),
      sideChats: pureSideChats.slice(0, 40),
      spaces: spaces.slice(0, 40),
      navTabs: navTabs.slice(0, 12),
      newSideChatLabel,
      newSpaceLabel,
    });
  } catch (err) {
    return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
  }
})();"####;

pub const RELAY_OPEN_MUSE_SETTINGS_JS: &str = r####"(() => {
  try {
    const isVis = (el, minW = 14, minH = 14) => {
      if (!el || !el.isConnected) return false;
      const r = el.getBoundingClientRect();
      if (r.width < minW || r.height < minH) return false;
      try {
        const st = getComputedStyle(el);
        if (st.display === 'none' || st.visibility === 'hidden' || parseFloat(st.opacity) < 0.05) return false;
      } catch (_) {}
      return true;
    };
    const clean = (s) => String(s || '').replace(/\s+/g, ' ').trim();
    const SET_RE = /^(?:设置|偏好设置|账号设置|账户设置|通用设置|Settings|Preferences|Account\s*settings)$/i;
    const MORE_RE = /^(?:更多|菜单|个人|账号|账户|我的|Menu|More|Profile|Account)$/i;

    if (/\/settings\b/i.test(location.pathname)) return JSON.stringify({ ok: true, alreadyOpen: true, method: 'url' });
    const openDialog = Array.from(document.querySelectorAll('[role="dialog"], [aria-modal="true"]')).find((d) => isVis(d, 200, 180) && /(?:设置|订阅|账号|通用|Settings|Subscription|Account|Preferences)/i.test((d.innerText || '').slice(0, 400)));
    if (openDialog) return JSON.stringify({ ok: true, alreadyOpen: true, method: 'dialog' });

    const els = Array.from(document.querySelectorAll('a, button, [role="button"], [role="menuitem"], [role="tab"]')).filter((el) => isVis(el, 18, 18));
    const directSet = els.find((el) => {
      const href = (el.getAttribute('href') || '').toLowerCase();
      const txt = clean((el.innerText || '').split(/\r?\n/)[0] || '');
      const aria = clean(el.getAttribute('aria-label') || el.getAttribute('title') || '');
      return href.includes('/settings') || SET_RE.test(txt) || SET_RE.test(aria);
    });
    if (directSet) { directSet.click(); return JSON.stringify({ ok: true, clicked: true, method: 'direct_settings' }); }

    const winW = window.innerWidth || 1000;
    const winH = window.innerHeight || 800;
    const moreBtn = els.find((el) => {
      const txt = clean((el.innerText || '').split(/\r?\n/)[0] || '');
      const aria = clean(el.getAttribute('aria-label') || el.getAttribute('title') || '');
      return MORE_RE.test(txt) || MORE_RE.test(aria);
    }) || els.filter((el) => { const r = el.getBoundingClientRect(); return r.top > winH - 96 && r.right > winW - 110 && r.width <= 84 && r.height <= 72; }).sort((a, b) => b.getBoundingClientRect().right - a.getBoundingClientRect().right)[0];
    if (moreBtn) { moreBtn.click(); return JSON.stringify({ ok: true, clicked: true, needsSecondClick: true, method: 'more_menu' }); }

    location.href = 'https://muse.ai/settings';
    return JSON.stringify({ ok: true, navigated: true, method: 'fallback_url' });
  } catch (err) {
    return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
  }
})();"####;

pub fn build_relay_click_item_js(href: Option<&str>, label: Option<&str>) -> String {
  let href_json = serde_json::to_string(href.unwrap_or("")).unwrap_or_else(|_| "\"\"".into());
  let label_json = serde_json::to_string(label.unwrap_or("")).unwrap_or_else(|_| "\"\"".into());
  format!(
    r####"(() => {{
  try {{
    const targetHref = {href_json}.trim();
    const targetLabel = {label_json}.trim().toLowerCase();
    const clean = (s) => String(s || '').replace(/\s+/g, ' ').trim().toLowerCase();
    const isVis = (el) => {{ if (!el || !el.isConnected) return false; const r = el.getBoundingClientRect(); return r.width >= 12 && r.height >= 12; }};
    if (targetHref) {{
      for (const a of document.querySelectorAll('a[href]')) {{
        try {{
          const u = new URL(a.getAttribute('href') || '', location.origin);
          if (u.href === targetHref || u.pathname === new URL(targetHref, location.origin).pathname) {{
            a.click();
            return JSON.stringify({{ ok: true, method: 'click_href', href: u.href }});
          }}
        }} catch (_) {{}}
      }}
      try {{
        const u = new URL(targetHref, location.origin);
        if (u.hostname === 'muse.ai' || u.hostname.endsWith('.muse.ai')) {{
          location.href = u.href;
          return JSON.stringify({{ ok: true, method: 'navigate', href: u.href }});
        }}
      }} catch (_) {{}}
    }}
    if (targetLabel) {{
      const scopes = [...Array.from(document.querySelectorAll('[role="dialog"], [aria-modal="true"], [role="menu"], [role="listbox"]')).filter(isVis), document];
      const sel = 'a, button, [role="button"], [role="menuitem"], [role="option"], [role="tab"], [role="listitem"], [role="treeitem"], [role="switch"], [tabindex="0"], li, div';
      for (const scope of scopes) {{
        const els = Array.from(scope.querySelectorAll(sel)).filter(isVis);
        let hit = null;
        for (const el of els) {{
          if (el.tagName === 'DIV') {{
            const r = el.getBoundingClientRect();
            if (r.height > 140) continue;
            try {{ if (getComputedStyle(el).cursor !== 'pointer' && !el.querySelector('input[type="checkbox"], [role="switch"]')) continue; }} catch (_) {{ continue; }}
          }}
          const firstLine = clean((el.innerText || '').split(/\r?\n/)[0] || '');
          const aria = clean(el.getAttribute('aria-label') || el.getAttribute('title') || '');
          if (firstLine === targetLabel || aria === targetLabel) {{ hit = el; break; }}
        }}
        if (!hit) {{
          for (const el of els) {{
            if (el.tagName === 'DIV') {{
              const r = el.getBoundingClientRect();
              if (r.height > 140) continue;
              try {{ if (getComputedStyle(el).cursor !== 'pointer' && !el.querySelector('input[type="checkbox"], [role="switch"]')) continue; }} catch (_) {{ continue; }}
            }}
            const firstLine = clean((el.innerText || '').split(/\r?\n/)[0] || '');
            const aria = clean(el.getAttribute('aria-label') || el.getAttribute('title') || '');
            if ((firstLine && firstLine.includes(targetLabel)) || (aria && aria.includes(targetLabel))) {{ hit = el; break; }}
          }}
        }}
        if (hit) {{
          const toggle = hit.matches('input[type="checkbox"], [role="switch"]') ? hit : hit.querySelector('input[type="checkbox"], [role="switch"]');
          if (toggle) {{ toggle.click(); return JSON.stringify({{ ok: true, method: 'click_toggle', label: targetLabel }}); }}
          hit.click();
          return JSON.stringify({{ ok: true, method: 'click_label', label: targetLabel }});
        }}
      }}
    }}
    return JSON.stringify({{ ok: false, error: '未找到对应入口' }});
  }} catch (err) {{
    return JSON.stringify({{ ok: false, error: String(err && (err.message || err)) }});
  }}
}})();"####
  )
}

pub const RELAY_READ_SECTION_VIEW_JS: &str = r####"(() => {
  try {
    const isVis = (el, minW = 16, minH = 14) => {
      if (!el || !el.isConnected) return false;
      const r = el.getBoundingClientRect();
      if (r.width < minW || r.height < minH) return false;
      try {
        const st = getComputedStyle(el);
        if (st.display === 'none' || st.visibility === 'hidden' || parseFloat(st.opacity) < 0.05) return false;
      } catch (_) {}
      return true;
    };
    const clean = (s) => String(s || '').replace(/\s+/g, ' ').trim();
    const winH = window.innerHeight || 800;

    const dialogs = Array.from(document.querySelectorAll('[role="dialog"], [aria-modal="true"]'))
      .filter((d) => isVis(d, 220, 160))
      .sort((a, b) => (b.getBoundingClientRect().width * b.getBoundingClientRect().height) - (a.getBoundingClientRect().width * a.getBoundingClientRect().height));
    const activeDialog = dialogs[0] || null;
    const root = activeDialog || document.querySelector('main, [role="main"]') || document.body;

    const tabs = [];
    const seenTabs = new Set();
    for (const t of root.querySelectorAll('[role="tab"], [role="tablist"] button, [role="tablist"] a, nav button, nav a, aside button, aside a')) {
      if (!isVis(t, 28, 22)) continue;
      const r = t.getBoundingClientRect();
      if (r.top > winH - 76 && !activeDialog) continue;
      const label = clean((t.innerText || '').split(/\r?\n/)[0] || t.getAttribute('aria-label') || '').slice(0, 32);
      if (!label || label.length < 2 || /^(?:关闭|Close|×|✕)$/i.test(label)) continue;
      const key = label.toLowerCase();
      if (seenTabs.has(key)) continue;
      seenTabs.add(key);
      let href = '';
      if (t.tagName === 'A' && t.getAttribute('href')) {
        try { const u = new URL(t.getAttribute('href'), location.origin); if (u.hostname === 'muse.ai' || u.hostname.endsWith('.muse.ai')) href = u.href; } catch (_) {}
      }
      const active = t.getAttribute('aria-selected') === 'true' || t.getAttribute('aria-current') === 'page' || t.getAttribute('data-state') === 'active' || t.getAttribute('data-active') === 'true';
      tabs.push({ label, href, active });
      if (tabs.length >= 14) break;
    }

    const items = [];
    const seen = new Set();
    for (const el of root.querySelectorAll('a[href], [role="listitem"], [role="switch"], input[type="checkbox"], [role="button"], article, section > div, li, label')) {
      if (!isVis(el, 48, 24)) continue;
      if (!activeDialog && el.closest('nav, aside, header, footer')) continue;
      if (activeDialog && el.closest('[role="tablist"]')) continue;
      const row = (el.matches('input[type="checkbox"], [role="switch"]') && el.parentElement) ? (el.closest('label, li, [role="listitem"], div') || el.parentElement) : el;
      const r = row.getBoundingClientRect();
      if (r.height < 24 || r.height > 260) continue;
      const lines = (row.innerText || '').split(/\r?\n/).map(clean).filter(Boolean);
      if (lines.length === 0) continue;
      const title = lines[0].slice(0, 80);
      if (title.length < 2 || /^(?:关闭|Close|×|✕)$/i.test(title)) continue;
      if (seenTabs.has(title.toLowerCase()) && !row.querySelector('input[type="checkbox"], [role="switch"]')) continue;
      const subtitle = lines.slice(1, 4).join(' · ').slice(0, 160);
      let href = '';
      const linkEl = row.tagName === 'A' ? row : row.querySelector('a[href]');
      if (linkEl) {
        try { const u = new URL(linkEl.getAttribute('href') || '', location.origin); if (u.hostname === 'muse.ai' || u.hostname.endsWith('.muse.ai')) href = u.href; } catch (_) {}
      }
      const toggle = row.matches('input[type="checkbox"], [role="switch"]') ? row : row.querySelector('input[type="checkbox"], [role="switch"]');
      const isToggle = Boolean(toggle);
      const checked = isToggle ? Boolean(toggle.checked || toggle.getAttribute('aria-checked') === 'true') : false;
      const key = (title + '|' + href).toLowerCase();
      if (seen.has(key)) continue;
      if (row.querySelectorAll('a[href]').length > 2 && !href) continue;
      seen.add(key);
      items.push({ title, subtitle, href, isToggle, checked });
      if (items.length >= 32) break;
    }

    const actions = [];
    const seenAct = new Set();
    for (const btn of root.querySelectorAll('button, [role="button"]')) {
      if (!isVis(btn, 28, 22)) continue;
      if (!activeDialog && btn.closest('nav, aside')) continue;
      if (btn.closest('[role="tablist"]')) continue;
      const label = clean(btn.innerText || btn.getAttribute('aria-label') || '').slice(0, 36);
      if (!label || label.length < 2 || /^(?:关闭|Close|×|✕)$/i.test(label)) continue;
      if (seenAct.has(label.toLowerCase()) || seenTabs.has(label.toLowerCase())) continue;
      seenAct.add(label.toLowerCase());
      actions.push({ label });
      if (actions.length >= 10) break;
    }

    const navTabs = [];
    const seenNav = new Set();
    const NAV_RE = /^(?:对话|主聊|空间|Spaces|工作台|电脑|Computer|邮件|收件箱|Inbox|Mail|媒体|视频|Media|应用|插件|工具|连接|Apps|Tools|设置|Settings)$/i;
    for (const el of document.querySelectorAll('nav a, nav button, aside a, aside button, [role="navigation"] a, [role="navigation"] button, a[href^="/"]')) {
      if (!isVis(el, 18, 18)) continue;
      const hrefRaw = el.getAttribute('href') || '';
      let fullHref = '', pathname = '';
      if (hrefRaw && !hrefRaw.startsWith('#') && !hrefRaw.startsWith('javascript:')) {
        try { const u = new URL(hrefRaw, location.origin); if (u.hostname === 'muse.ai' || u.hostname.endsWith('.muse.ai')) { fullHref = u.href; pathname = (u.pathname || '/').replace(/\/+$/, '') || '/'; } } catch (_) {}
      }
      const label = clean((el.innerText || '').split(/\r?\n/)[0] || el.getAttribute('aria-label') || el.getAttribute('title') || '').slice(0, 28);
      const isKnown = /^\/(?:spaces|settings|inbox|mail|media|apps|tools|computer|files|memory)$/.test(pathname);
      if (!NAV_RE.test(label) && !isKnown) continue;
      if (pathname === '/' || /^(?:对话|主聊)$/i.test(label)) continue;
      const key = (pathname || label).toLowerCase();
      if (seenNav.has(key)) continue;
      seenNav.add(key);
      navTabs.push({ label: label || pathname.replace(/^\//, ''), href: fullHref, pathname, active: pathname && location.pathname.startsWith(pathname) });
      if (navTabs.length >= 10) break;
    }

    const summaryParts = [];
    const mainSummary = (root.innerText || '').split(/\r?\n/).map(clean).filter((l) => l.length >= 2).slice(0, 28).join('\n');
    if (mainSummary) summaryParts.push(mainSummary);

    let hasIframe = false;
    let hasCrossOriginIframe = false;
    let primaryIframeRect = null;
    const winW = window.innerWidth || 1000;
    for (const f of Array.from(document.querySelectorAll('iframe')).filter((el) => isVis(el, 180, 140))) {
      hasIframe = true;
      const fr = f.getBoundingClientRect();
      if (!primaryIframeRect || (fr.width * fr.height > primaryIframeRect.w * primaryIframeRect.h)) {
        primaryIframeRect = {
          x: Math.max(0, Math.round(fr.left)),
          y: Math.max(0, Math.round(fr.top)),
          w: Math.max(100, Math.round(Math.min(winW - Math.max(0, fr.left), fr.width))),
          h: Math.max(100, Math.round(Math.min(winH - Math.max(0, fr.top), fr.height))),
        };
      }
      try {
        const doc = f.contentDocument;
        if (!doc || !doc.body) { hasCrossOriginIframe = true; continue; }
        const iText = (doc.body.innerText || '').split(/\r?\n/).map(clean).filter((l) => l.length >= 2).slice(0, 28).join('\n');
        if (iText) summaryParts.push(iText);
        if (items.length < 24) {
          for (const el of doc.querySelectorAll('a[href], button, [role="button"], [role="listitem"], article, li, h2, h3')) {
            const r = el.getBoundingClientRect();
            if (r.width < 36 || r.height < 20 || r.height > 240) continue;
            const lines = (el.innerText || '').split(/\r?\n/).map(clean).filter(Boolean);
            if (!lines.length) continue;
            const title = lines[0].slice(0, 80);
            if (title.length < 2) continue;
            const subtitle = lines.slice(1, 4).join(' · ').slice(0, 160);
            const key = ('iframe|' + title).toLowerCase();
            if (seen.has(key)) continue;
            seen.add(key);
            items.push({ title, subtitle, href: '', isToggle: false, checked: false });
            if (items.length >= 32) break;
          }
        }
      } catch (_) {
        hasCrossOriginIframe = true;
      }
    }

    let cropRect = { x: 0, y: 0, w: Math.round(winW), h: Math.round(winH) };
    const mainEl = document.querySelector('main, [role="main"]');
    const mr = mainEl && isVis(mainEl, 240, 200) ? mainEl.getBoundingClientRect() : null;
    if (mr && mr.width >= winW * 0.42 && mr.height >= winH * 0.45) {
      cropRect = { x: Math.max(0, Math.round(mr.left)), y: Math.max(0, Math.round(mr.top)), w: Math.max(200, Math.round(Math.min(winW - Math.max(0, mr.left), mr.width))), h: Math.max(200, Math.round(Math.min(winH - Math.max(0, mr.top), mr.height))) };
    } else if (primaryIframeRect && primaryIframeRect.w >= winW * 0.38 && primaryIframeRect.h >= winH * 0.38) {
      cropRect = primaryIframeRect;
    }

    const summaryText = summaryParts.join('\n\n').slice(0, 1800);
    const headingEl = activeDialog ? activeDialog.querySelector('h1, h2, h3') : document.querySelector('main h1, main h2');
    const viewTitle = clean((headingEl && headingEl.innerText) || document.title || 'Muse').replace(/\s*[-|·]\s*Muse.*$/i, '').trim() || 'Muse';

    return JSON.stringify({
      ok: true,
      isDialog: Boolean(activeDialog),
      title: viewTitle,
      url: location.href,
      tabs,
      items,
      actions,
      navTabs,
      summaryText,
      hasIframe,
      hasCrossOriginIframe,
      cropRect,
      viewport: { w: Math.round(winW), h: Math.round(winH) },
    });
  } catch (err) {
    return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
  }
})();"####;

pub fn build_relay_tap_point_js(x: f64, y: f64) -> String {
  format!(
    r####"(() => {{
  try {{
    const vx = {x};
    const vy = {y};
    const hit = document.elementFromPoint(vx, vy);
    if (!hit) return JSON.stringify({{ ok: false, error: '点击位置超出页面范围' }});
    if (hit.tagName === 'IFRAME') {{
      try {{
        const ir = hit.getBoundingClientRect();
        const doc = hit.contentDocument;
        if (doc) {{
          const inner = doc.elementFromPoint(vx - ir.left, vy - ir.top);
          if (inner) {{
            const target = inner.closest('a, button, [role="button"], [role="tab"], input, label, [tabindex]') || inner;
            target.click();
            return JSON.stringify({{ ok: true, method: 'iframe_dom_click' }});
          }}
        }}
      }} catch (_) {{}}
      return JSON.stringify({{ ok: true, hitCrossOriginIframe: true, x: vx, y: vy }});
    }}
    const target = hit.closest('a, button, [role="button"], [role="tab"], [role="menuitem"], [role="switch"], input, textarea, label, [tabindex]') || hit;
    const opts = {{ bubbles: true, cancelable: true, view: window, clientX: vx, clientY: vy }};
    try {{ target.dispatchEvent(new PointerEvent('pointerdown', opts)); }} catch (_) {{}}
    try {{ target.dispatchEvent(new MouseEvent('mousedown', opts)); }} catch (_) {{}}
    try {{ target.dispatchEvent(new PointerEvent('pointerup', opts)); }} catch (_) {{}}
    try {{ target.dispatchEvent(new MouseEvent('mouseup', opts)); }} catch (_) {{}}
    if (typeof target.focus === 'function') {{ try {{ target.focus(); }} catch (_) {{}} }}
    if (typeof target.click === 'function') target.click();
    return JSON.stringify({{ ok: true, method: 'dom_click' }});
  }} catch (err) {{
    return JSON.stringify({{ ok: false, error: String(err && (err.message || err)) }});
  }}
}})();"####
  )
}

pub fn build_relay_scroll_space_js(x: f64, y: f64, delta_y: f64) -> String {
  format!(
    r####"(() => {{
  try {{
    const vx = {x};
    const vy = {y};
    const dy = {delta_y};
    const scrollNearest = (startEl, win) => {{
      let cur = startEl;
      while (cur && cur !== win.document.documentElement) {{
        try {{
          const st = win.getComputedStyle(cur);
          if (/(auto|scroll|overlay)/.test(st.overflowY || '') && cur.scrollHeight > cur.clientHeight + 24) {{
            const before = cur.scrollTop;
            cur.scrollBy({{ top: dy, behavior: 'instant' }});
            if (Math.abs(cur.scrollTop - before) > 2) return true;
          }}
        }} catch (_) {{}}
        cur = cur.parentElement;
      }}
      win.scrollBy(0, dy);
      return true;
    }};
    const hit = document.elementFromPoint(vx, vy);
    if (hit && hit.tagName === 'IFRAME') {{
      try {{
        const ir = hit.getBoundingClientRect();
        const doc = hit.contentDocument;
        const iWin = hit.contentWindow;
        if (doc && iWin) {{
          scrollNearest(doc.elementFromPoint(vx - ir.left, vy - ir.top) || doc.body, iWin);
          return JSON.stringify({{ ok: true, method: 'iframe_scroll' }});
        }}
      }} catch (_) {{}}
      return JSON.stringify({{ ok: true, hitCrossOriginIframe: true }});
    }}
    scrollNearest(hit || document.querySelector('main, [role="main"]') || document.body, window);
    return JSON.stringify({{ ok: true, method: 'dom_scroll' }});
  }} catch (err) {{
    return JSON.stringify({{ ok: false, error: String(err && (err.message || err)) }});
  }}
}})();"####
  )
}

pub const RELAY_CAPTURE_SPACE_HTML_JS: &str = r####"(() => {
  try {
    const winW = window.innerWidth || 1000;
    const winH = window.innerHeight || 800;
    const isVis = (el, minW = 16, minH = 16) => {
      if (!el || !el.isConnected) return false;
      const r = el.getBoundingClientRect();
      if (r.width < minW || r.height < minH) return false;
      try {
        const st = getComputedStyle(el);
        if (st.display === 'none' || st.visibility === 'hidden' || parseFloat(st.opacity) < 0.05) return false;
      } catch (_) {}
      return true;
    };
    const isHiddenNode = (el) => {
      if (!el || el.nodeType !== 1) return false;
      const tag = el.tagName;
      if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'NOSCRIPT' || tag === 'TEMPLATE' || tag === 'LINK' || tag === 'META') return false;
      try {
        const st = getComputedStyle(el);
        if (st.display === 'none' || st.visibility === 'hidden' || parseFloat(st.opacity) < 0.02) return true;
        const r = el.getBoundingClientRect();
        const cls = typeof el.className === 'string' ? el.className : '';
        if (/\bsr-only\b/.test(cls)) return true;
        if (r.width <= 2 && r.height <= 2 && (st.overflow === 'hidden' || st.clip === 'rect(0px, 0px, 0px, 0px)' || (st.clipPath && st.clipPath.includes('50%')))) {
          return true;
        }
      } catch (_) {}
      return false;
    };
    const clean = (s) => String(s || '').replace(/\[\[hatch_widget:[^\]]+\]\]/gi, '').replace(/\s+/g, ' ').trim();

    const findAllIframes = (rootNode) => {
      const found = [];
      const walk = (node) => {
        if (!node || !node.querySelectorAll) return;
        for (const f of node.querySelectorAll('iframe')) found.push(f);
        for (const el of node.querySelectorAll('*')) {
          if (el.shadowRoot) walk(el.shadowRoot);
        }
      };
      walk(rootNode);
      return found;
    };

    let iframeCount = 0;
    let sameOriginIframe = null;
    let srcdocHtml = '';
    for (const f of findAllIframes(document).filter((el) => isVis(el, 160, 120))) {
      iframeCount++;
      const sd = (f.getAttribute('srcdoc') || '').trim();
      if (sd.length >= 120 && !srcdocHtml) srcdocHtml = sd.slice(0, 220000);
      try {
        if (f.contentDocument && f.contentDocument.body && (f.contentDocument.body.innerText || '').trim().length > 10) {
          sameOriginIframe = f;
        }
      } catch (_) {}
    }

    let leftRailRight = 0;
    for (const el of document.querySelectorAll('aside, nav, [role="navigation"], body > div, #__next > div, div')) {
      if (!isVis(el, 36, Math.round(winH * 0.55))) continue;
      const r = el.getBoundingClientRect();
      if (r.left <= 12 && r.right >= 40 && r.right <= Math.min(300, winW * 0.34) && r.height >= winH * 0.58) {
        if (el.querySelectorAll('a, button, [role="button"], svg').length >= 3) {
          leftRailRight = Math.max(leftRailRight, Math.round(r.right));
        }
      }
    }

    const collectLinksFromDoc = (doc, baseHref) => {
      const out = [];
      const seen = new Set();
      for (const lk of doc.querySelectorAll('link[rel~="stylesheet"][href]')) {
        try {
          const u = new URL(lk.getAttribute('href') || '', baseHref);
          if ((u.protocol === 'https:' || u.protocol === 'http:') && !seen.has(u.href)) {
            seen.add(u.href);
            out.push(u.href);
            if (out.length >= 16) break;
          }
        } catch (_) {}
      }
      return out;
    };

    const collectCssFromDoc = (doc) => {
      const chunks = [];
      let total = 0;
      const MAX_CSS = 150000;
      const appendCss = (raw) => {
        if (!raw || total >= MAX_CSS) return;
        const cleaned = raw.replace(/@font-face\s*\{[^}]*data:[^}]*\}/gi, '');
        if (!cleaned) return;
        if (total + cleaned.length > MAX_CSS) { chunks.push(cleaned.slice(0, MAX_CSS - total)); total = MAX_CSS; }
        else { chunks.push(cleaned); total += cleaned.length; }
      };
      for (const st of doc.querySelectorAll('style')) {
        appendCss((st.textContent || '').trim());
        if (total >= MAX_CSS) break;
      }
      if (total < MAX_CSS) {
        try {
          for (const sheet of Array.from(doc.styleSheets || [])) {
            if (sheet.ownerNode && sheet.ownerNode.tagName === 'STYLE') continue;
            try {
              const rules = Array.from(sheet.cssRules || []).map((r) => r.cssText).join('\n');
              appendCss(rules);
              if (total >= MAX_CSS) break;
            } catch (_) {}
          }
        } catch (_) {}
      }
      return chunks.join('\n');
    };

    let sourceDoc = document;
    let sourceBaseUrl = location.href;
    let targetRoot = null;
    let sourceKind = 'main';
    if (sameOriginIframe && sameOriginIframe.contentDocument && sameOriginIframe.contentDocument.body) {
      sourceDoc = sameOriginIframe.contentDocument;
      sourceBaseUrl = sameOriginIframe.src || location.href;
      targetRoot = sourceDoc.body;
      sourceKind = 'same_origin_iframe';
    } else {
      const openSpaceDialog = Array.from(document.querySelectorAll('[role="dialog"], [aria-modal="true"]'))
        .filter((d) => isVis(d, Math.round(winW * 0.42), Math.round(winH * 0.45)))
        .sort((a, b) => (b.getBoundingClientRect().width * b.getBoundingClientRect().height) - (a.getBoundingClientRect().width * a.getBoundingClientRect().height))[0];
      if (openSpaceDialog) {
        targetRoot = openSpaceDialog;
        sourceKind = 'dialog';
      } else {
        const mainEl = document.querySelector('main, [role="main"]');
        if (mainEl && isVis(mainEl, 240, 200) && mainEl.getBoundingClientRect().left >= Math.max(0, leftRailRight - 12)) {
          targetRoot = mainEl;
        } else {
          const cands = Array.from(document.querySelectorAll('main, [role="main"], section, div'))
            .filter((el) => {
              if (!isVis(el, 260, Math.round(winH * 0.45))) return false;
              const r = el.getBoundingClientRect();
              return r.left >= Math.max(36, leftRailRight - 10) && r.width >= winW * 0.42 && r.height >= winH * 0.45;
            })
            .sort((a, b) => (b.getBoundingClientRect().width * b.getBoundingClientRect().height) - (a.getBoundingClientRect().width * a.getBoundingClientRect().height));
          targetRoot = cands[0] || mainEl || document.body;
        }
      }
    }

    let html = '', css = '', links = [], textLen = 0, visibleTextLen = 0, hasVisual = false, summaryText = '', bodyBg = '', bodyColor = '', htmlClass = '', htmlTheme = '', htmlStyle = '';
    if (targetRoot) {
      const hiddenMarked = [];
      const railMarked = [];
      let idx = 0;
      for (const el of targetRoot.querySelectorAll('*')) {
        if (isHiddenNode(el)) {
          el.setAttribute('data-muse-strip-hidden', '1');
          hiddenMarked.push(el);
          continue;
        }
        if (sourceKind === 'main' && leftRailRight > 0) {
          const er = el.getBoundingClientRect();
          if (er.width > 0 && er.right <= leftRailRight + 6) {
            el.setAttribute('data-muse-strip-rail', '1');
            railMarked.push(el);
            continue;
          }
        }
        if (el.matches('a, button, [role="button"], [role="tab"], [role="menuitem"], [role="switch"], input[type="checkbox"], input[type="radio"], summary, [tabindex="0"]')) {
          el.setAttribute('data-muse-act-id', 'mf_' + (idx++));
        }
      }
      const clone = targetRoot.cloneNode(true);
      for (const el of hiddenMarked) el.removeAttribute('data-muse-strip-hidden');
      for (const el of railMarked) el.removeAttribute('data-muse-strip-rail');
      for (const bad of clone.querySelectorAll('[data-muse-strip-hidden="1"], [data-muse-strip-rail="1"], script, noscript, template, iframe, object, embed')) bad.remove();
      if (targetRoot === document.body) {
        for (const nav of clone.querySelectorAll('aside, nav, [role="navigation"]')) nav.remove();
      }
      try {
        const tw = sourceDoc.createTreeWalker(clone, NodeFilter.SHOW_TEXT);
        let tn;
        while ((tn = tw.nextNode())) {
          if (tn.nodeValue && tn.nodeValue.includes('[[hatch_widget:')) {
            tn.nodeValue = tn.nodeValue.replace(/\[\[hatch_widget:[^\]]+\]\]/gi, '').trim();
          }
        }
      } catch (_) {}
      for (const el of clone.querySelectorAll('*')) {
        for (const attr of Array.from(el.attributes || [])) {
          if (/^on/i.test(attr.name) || attr.name === 'data-muse-strip-hidden' || attr.name === 'data-muse-strip-rail') el.removeAttribute(attr.name);
        }
      }
      const visText = (clone.textContent || '').replace(/\s+/g, ' ').trim();
      textLen = visText.length;
      visibleTextLen = visText.length;
      hasVisual = Boolean(clone.querySelector('svg, img, table, article, section, [role="grid"], [role="list"], h1, h2, h3'));
      summaryText = (clone.textContent || '').split(/\r?\n/).map(clean).filter((l) => l.length >= 2).slice(0, 32).join('\n').slice(0, 1800);
      if (clone.innerHTML.length > 180000) {
        while (clone.children.length > 1 && clone.innerHTML.length > 175000) clone.removeChild(clone.lastElementChild);
      }
      html = (clone.innerHTML || '').trim();
      css = collectCssFromDoc(sourceDoc);
      links = collectLinksFromDoc(sourceDoc, sourceBaseUrl);
      const docHtml = sourceDoc.documentElement;
      htmlClass = (docHtml && typeof docHtml.className === 'string') ? docHtml.className : '';
      htmlTheme = (docHtml && (docHtml.getAttribute('data-theme') || docHtml.getAttribute('data-color-scheme'))) || '';
      htmlStyle = (docHtml && docHtml.getAttribute('style')) || '';
      try {
        bodyBg = getComputedStyle(targetRoot).backgroundColor || getComputedStyle(sourceDoc.body).backgroundColor || '';
        bodyColor = getComputedStyle(targetRoot).color || getComputedStyle(sourceDoc.body).color || '';
      } catch (_) {}
    }

    const isChatLike = sourceKind === 'main' && Boolean(
      targetRoot &&
      (
        /^\s*(?:助手消息：|用户消息：)/.test((targetRoot.textContent || '').trim()) ||
        (targetRoot.querySelector('textarea, [contenteditable="true"]') && iframeCount > 0)
      )
    );

    return JSON.stringify({
      ok: true,
      sourceKind: srcdocHtml.length >= 120 ? 'srcdoc_iframe' : sourceKind,
      iframeCount,
      srcdocHtml,
      isChatLike,
      leftRailRight,
      textLen: srcdocHtml.length >= 120 ? srcdocHtml.length : textLen,
      visibleTextLen: srcdocHtml.length >= 120 ? srcdocHtml.length : (isChatLike ? 0 : visibleTextLen),
      hasVisual,
      html: srcdocHtml.length >= 120 ? srcdocHtml : (isChatLike ? '' : html),
      css: srcdocHtml.length >= 120 ? '' : css,
      links: srcdocHtml.length >= 120 ? [] : links,
      isFullDoc: srcdocHtml.length >= 120,
      baseUrl: sourceBaseUrl,
      htmlClass,
      htmlTheme,
      htmlStyle,
      bodyBg,
      bodyColor,
      summaryText,
      url: location.href,
    });
  } catch (err) {
    return JSON.stringify({ ok: false, error: String(err && (err.message || err)) });
  }
})();"####;

pub fn build_relay_click_act_js(act_id: &str, label: &str) -> String {
  let id_json = serde_json::to_string(act_id).unwrap_or_else(|_| "\"\"".into());
  let lbl_json = serde_json::to_string(label).unwrap_or_else(|_| "\"\"".into());
  format!(
    r####"(() => {{
  try {{
    const actId = {id_json}.trim();
    const label = {lbl_json}.trim().toLowerCase();
    const tryDoc = (doc) => {{
      if (!doc) return false;
      let hit = actId ? doc.querySelector('[data-muse-act-id="' + actId.replace(/"/g, '') + '"]') : null;
      if (!hit && label) {{
        const els = Array.from(doc.querySelectorAll('a, button, [role="button"], [role="tab"], [role="switch"], label'));
        hit = els.find((el) => String(el.innerText || el.getAttribute('aria-label') || '').trim().toLowerCase() === label)
          || els.find((el) => String(el.innerText || el.getAttribute('aria-label') || '').trim().toLowerCase().includes(label));
      }}
      if (!hit) return false;
      const toggle = hit.matches('input[type="checkbox"], [role="switch"]') ? hit : hit.querySelector('input[type="checkbox"], [role="switch"]');
      if (toggle) toggle.click();
      else hit.click();
      return true;
    }};
    if (tryDoc(document)) return JSON.stringify({{ ok: true, method: 'main_act' }});
    for (const f of document.querySelectorAll('iframe')) {{
      try {{ if (tryDoc(f.contentDocument)) return JSON.stringify({{ ok: true, method: 'same_origin_iframe_act' }}); }} catch (_) {{}}
    }}
    return JSON.stringify({{ ok: false, error: '未找到对应交互元素' }});
  }} catch (err) {{
    return JSON.stringify({{ ok: false, error: String(err && (err.message || err)) }});
  }}
}})();"####
  )
}

pub const SCAN_SCHEDULED_TASKS_JS: &str = r####"(() => {
  try {
    const clean = (s) => String(s || '').replace(/\s+/g, ' ').trim();
    const tasks = [];
    const seen = new Set();
    const SCHED_RE = /(?:每天|每日|每周|每月|每小时|每隔|定时|预定任务|计划任务|每日同步|心跳|cron|daily|weekly|monthly|hourly|every\s+\d+\s*(?:min|hour|day)|scheduled\s+task|recurring|at\s+\d{1,2}:\d{2}|\d{1,2}:\d{2}\s*(?:AM|PM)?)/i;
    const STATUS_RE = /(?:已启用|运行中|启用|active|enabled|paused|已暂停|暂停|disabled|已完成|completed|待执行|upcoming)/i;
    const pushTask = (title, schedule, status) => {
      const t = clean(title).slice(0, 80);
      if (!t || t.length < 2) return;
      const key = t.toLowerCase();
      if (seen.has(key)) return;
      seen.add(key);
      tasks.push({
        title: t,
        schedule: clean(schedule).slice(0, 60) || '定时执行',
        status: clean(status).slice(0, 24) || '已启用',
      });
    };
    const containers = Array.from(document.querySelectorAll('[data-testid*="schedule" i], [data-testid*="task" i], [class*="schedule" i], [class*="reminder" i], [class*="cron" i], aside, [role="complementary"], [role="dialog"]'));
    for (const box of containers) {
      const rows = Array.from(box.querySelectorAll('li, [role="listitem"], article, button, div'));
      for (const row of rows) {
        const r = row.getBoundingClientRect();
        if (r.width < 100 || r.height < 24 || r.height > 180) continue;
        const lines = (row.innerText || '').split(/\r?\n/).map(clean).filter(Boolean);
        if (lines.length === 0 || lines.length > 6) continue;
        const joined = lines.join(' ');
        if (joined.length > 260 || !SCHED_RE.test(joined)) continue;
        const schedLine = lines.find((l) => SCHED_RE.test(l) && l !== lines[0]) || (joined.match(SCHED_RE)?.[0] || '');
        const statusLine = lines.find((l) => STATUS_RE.test(l)) || '';
        pushTask(lines[0], schedLine, statusLine);
        if (tasks.length >= 20) break;
      }
      if (tasks.length >= 20) break;
    }
    if (tasks.length === 0 && Array.isArray(self.__next_f)) {
      const objRe = /\{[^{}]{10,400}"(?:cron|schedule|recurrence|scheduled_at|next_run_at|frequency)"\s*:\s*"([^"]+)"[^{}]{0,300}\}/g;
      for (let i = 0; i < self.__next_f.length && tasks.length < 20; i++) {
        const entry = self.__next_f[i];
        const s = Array.isArray(entry) && typeof entry[1] === 'string' ? entry[1] : '';
        if (!s || s.length > 200000 || !/(?:schedule|cron|recurrence|scheduled_at)/i.test(s)) continue;
        let m;
        while ((m = objRe.exec(s)) !== null && tasks.length < 20) {
          const raw = m[0];
          const titleM = raw.match(/"(?:title|name|label|prompt|description)"\s*:\s*"([^"]{2,80})"/);
          const stM = raw.match(/"(?:status|state)"\s*:\s*"([^"]{2,24})"/);
          if (titleM) pushTask(titleM[1], m[1], stM ? stM[1] : '已启用');
        }
      }
    }
    return JSON.stringify({ ok: true, tasks });
  } catch (err) {
    return JSON.stringify({ ok: false, tasks: [], error: String(err && (err.message || err)) });
  }
})();"####;

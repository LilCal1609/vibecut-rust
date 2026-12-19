(() => {
  'use strict';

  // --- STATE ---
  const state = {
    project: null,
    projects: [],
    catalog: null,
    drives: [],
    exportsDir: '',
    mode: 'capcut', // 'capcut' | 'alight'
    leftTab: 'media',
    inspTab: 'basic',
    time: 0,
    playing: false,
    pxPerSec: 90,
    snap: true,
    rustExactMode: false,
    autoCamKf: true,
    camStep: 60,
    selected: null, // { track: 'lyrics'|'video'|'audio', id }
    selectedCamKfIdx: -1,
    waveforms: {},
    loadedFonts: new Set(),
    exportCodec: 'h264',
    lastExportedPath: null,
    revision: 0,
    saveTimer: null,
    rafId: 0,
    lastFrameTs: 0,
    currentVideoMediaId: null,
    currentAudioMediaId: null,
  };

  const $ = (id) => document.getElementById(id);
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (m) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[m]));

  // --- API HELPERS ---
  async function api(method, url, body) {
    const opts = { method, headers: {} };
    if (body !== undefined) {
      opts.headers['Content-Type'] = 'application/json';
      opts.body = JSON.stringify(body);
    }
    const res = await fetch(url, opts);
    return res.json();
  }

  let toastTimer = null;
  function showToast(msg) {
    const el = $('toast');
    el.textContent = msg;
    el.classList.remove('hidden');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.add('hidden'), 2600);
  }

  function fmtTime(sec) {
    const s = Math.max(0, sec || 0);
    const m = Math.floor(s / 60);
    const r = s - m * 60;
    return `${String(m).padStart(2, '0')}:${r < 10 ? '0' : ''}${r.toFixed(2)}`;
  }

  function totalDuration() {
    const p = state.project;
    if (!p) return 10;
    let end = 6;
    for (const c of p.videoTrack || []) end = Math.max(end, c.start + c.duration);
    for (const c of p.audioTrack || []) end = Math.max(end, c.start + c.duration);
    for (const c of p.lyricsTrack || []) end = Math.max(end, c.start + c.duration);
    for (const k of p.camera?.keyframes || []) end = Math.max(end, k.time + 1);
    return Math.ceil(end * 10) / 10;
  }

  // --- CUBIC BEZIER & 2.5D CAMERA MATH (100% parity with Rust src/model.rs) ---
  function clamp(v, lo, hi) { return Math.max(lo, Math.min(hi, v)); }

  function evalCubicBezier(x, x1, y1, x2, y2) {
    if (x <= 0) return 0;
    if (x >= 1) return 1;
    const cx1 = clamp(x1, 0, 1), cx2 = clamp(x2, 0, 1);
    const cy1 = clamp(y1, -1, 2), cy2 = clamp(y2, -1, 2);
    if (Math.abs(cx1 - cy1) < 1e-6 && Math.abs(cx2 - cy2) < 1e-6) return x;
    const sx = (u) => { const i = 1 - u; return 3 * i * i * u * cx1 + 3 * i * u * u * cx2 + u * u * u; };
    const dx = (u) => { const i = 1 - u; return 3 * i * i * cx1 + 6 * i * u * (cx2 - cx1) + 3 * u * u * (1 - cx2); };
    const sy = (u) => { const i = 1 - u; return 3 * i * i * u * cy1 + 3 * i * u * u * cy2 + u * u * u; };
    let u = x;
    for (let k = 0; k < 8; k++) {
      const err = sx(u) - x;
      if (Math.abs(err) < 1e-6) return sy(u);
      const d = dx(u);
      if (Math.abs(d) < 1e-6) break;
      u = clamp(u - err / d, 0, 1);
    }
    let lo = 0, hi = 1;
    for (let k = 0; k < 24; k++) {
      const mid = 0.5 * (lo + hi);
      if (sx(mid) < x) lo = mid; else hi = mid;
    }
    return sy(0.5 * (lo + hi));
  }

  function ensureCamera() {
    if (!state.project.camera) {
      state.project.camera = { enabled: false, parallaxDepth: 0.35, motionBlur: 0.45, edgeMirror: true, keyframes: [] };
    }
    if (!Array.isArray(state.project.camera.keyframes)) state.project.camera.keyframes = [];
    return state.project.camera;
  }

  function evalCameraAt(t) {
    const cam = ensureCamera();
    if (!cam.enabled || cam.keyframes.length === 0) {
      return { active: false, x: 0, y: 0, zoom: 1, rotation: 0, parallaxDepth: cam.parallaxDepth ?? 0.35, motionBlur: cam.motionBlur ?? 0.45 };
    }
    const kfs = [...cam.keyframes].sort((a, b) => a.time - b.time);
    let x = 0, y = 0, zoom = 1, rotation = 0;
    if (t <= kfs[0].time) {
      ({ x, y, z: zoom, rotation } = kfs[0]);
    } else if (t >= kfs[kfs.length - 1].time) {
      ({ x, y, z: zoom, rotation } = kfs[kfs.length - 1]);
    } else {
      for (let i = 0; i < kfs.length - 1; i++) {
        const a = kfs[i], b = kfs[i + 1];
        if (t >= a.time && t <= b.time) {
          const frac = (t - a.time) / Math.max(1e-6, b.time - a.time);
          const bz = a.bezier || [0.25, 0.1, 0.25, 1.0];
          const p = evalCubicBezier(frac, bz[0], bz[1], bz[2], bz[3]);
          x = a.x + (b.x - a.x) * p;
          y = a.y + (b.y - a.y) * p;
          zoom = clamp((a.z ?? 1) + ((b.z ?? 1) - (a.z ?? 1)) * p, 0.3, 4.0);
          rotation = (a.rotation || 0) + ((b.rotation || 0) - (a.rotation || 0)) * p;
          break;
        }
      }
    }
    return { active: true, x: x || 0, y: y || 0, zoom: clamp(zoom || 1, 0.3, 4.0), rotation: rotation || 0, parallaxDepth: cam.parallaxDepth ?? 0.35, motionBlur: cam.motionBlur ?? 0.45 };
  }

  function upsertCameraKf(patch, snapshot = true) {
    const cam = ensureCamera();
    cam.enabled = true;
    const t = Math.round(Math.max(0, state.time) * 100) / 100;
    const cur = evalCameraAt(t);
    let idx = cam.keyframes.findIndex((k) => Math.abs(k.time - t) < 0.04);
    if (idx >= 0) {
      const k = cam.keyframes[idx];
      if (patch.x !== undefined) k.x = Math.round(clamp(patch.x, -480, 480) * 10) / 10;
      if (patch.y !== undefined) k.y = Math.round(clamp(patch.y, -480, 480) * 10) / 10;
      if (patch.z !== undefined) k.z = Math.round(clamp(patch.z, 0.35, 3.5) * 100) / 100;
      if (patch.rotation !== undefined) k.rotation = Math.round(clamp(patch.rotation, -180, 180) * 10) / 10;
      if (patch.bezier !== undefined) k.bezier = patch.bezier;
    } else {
      cam.keyframes.push({
        time: t,
        x: Math.round(clamp(patch.x ?? cur.x, -480, 480) * 10) / 10,
        y: Math.round(clamp(patch.y ?? cur.y, -480, 480) * 10) / 10,
        z: Math.round(clamp(patch.z ?? cur.z, 0.35, 3.5) * 100) / 100,
        rotation: Math.round(clamp(patch.rotation ?? cur.rotation, -180, 180) * 10) / 10,
        bezier: patch.bezier || [0.16, 1.0, 0.30, 1.0],
      });
      cam.keyframes.sort((a, b) => a.time - b.time);
      idx = cam.keyframes.findIndex((k) => Math.abs(k.time - t) < 0.04);
    }
    state.selectedCamKfIdx = idx;
    scheduleSave(snapshot);
    renderStageFrame();
    renderTimeline();
    renderInspector();
  }

  function nudgeCamera(dx, dy, dz = 0, drot = 0) {
    const cam = ensureCamera();
    if (!cam.enabled) {
      cam.enabled = true;
      if (cam.keyframes.length === 0) {
        cam.keyframes.push({ time: 0, x: 0, y: 0, z: 1.0, rotation: 0, bezier: [0.16, 1.0, 0.30, 1.0] });
      }
    }
    const cur = evalCameraAt(state.time);
    if (state.autoCamKf || cam.keyframes.length === 0) {
      upsertCameraKf({ x: cur.x + dx, y: cur.y + dy, z: cur.zoom + dz, rotation: cur.rotation + drot }, true);
    } else {
      const idx = clamp(state.selectedCamKfIdx >= 0 ? state.selectedCamKfIdx : 0, 0, cam.keyframes.length - 1);
      const k = cam.keyframes[idx];
      k.x = Math.round(clamp(k.x + dx, -480, 480) * 10) / 10;
      k.y = Math.round(clamp(k.y + dy, -480, 480) * 10) / 10;
      k.z = Math.round(clamp((k.z || 1) + dz, 0.35, 3.5) * 100) / 100;
      k.rotation = Math.round(clamp((k.rotation || 0) + drot, -180, 180) * 10) / 10;
      scheduleSave(true);
      renderStageFrame();
      renderInspector();
    }
  }

  // --- SYNC PROJECT TO RUST ---
  function scheduleSave(snapshot = true) {
    clearTimeout(state.saveTimer);
    state.saveTimer = setTimeout(() => syncProjectNow(snapshot), 160);
  }

  async function syncProjectNow(snapshot = true, skipRustRefresh = false) {
    if (!state.project) return;
    try {
      const res = await api('POST', '/api/project/replace', { project: state.project, snapshot });
      if (res.revision) state.revision = res.revision;
      if (state.rustExactMode && !skipRustRefresh) refreshRustFrame();
    } catch (_) {}
  }

  function slugifyVi(str) {
    return String(str || 'VibeCut_Studio')
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .replace(/đ/g, 'd')
      .replace(/Đ/g, 'D')
      .replace(/[^a-zA-Z0-9]+/g, '_')
      .replace(/^_+|_+$/g, '') || 'VibeCut_Studio';
  }

  // --- DYNAMIC FONT LOADING ---
  function loadFontFace(fontId) {
    if (!fontId || state.loadedFonts.has(fontId)) return;
    state.loadedFonts.add(fontId);
    const family = `vc_${fontId.replace(/[^a-zA-Z0-9_-]/g, '_')}`;
    const url = `/api/font/${encodeURIComponent(fontId)}`;
    const face = new FontFace(family, `url("${url}")`);
    face.load().then((loaded) => {
      document.fonts.add(loaded);
      renderStageFrame();
    }).catch(() => {});
  }

  function cssFont(fontId) {
    if (!fontId) return 'var(--font-ui)';
    loadFontFace(fontId);
    return `"vc_${fontId.replace(/[^a-zA-Z0-9_-]/g, '_')}", var(--font-ui)`;
  }

  // --- MODE SWITCHER (2-CARD CAPCUT PRO vs ALIGHT MOTION) ---
  function setMode(mode, persist = true) {
    if (mode !== 'capcut' && mode !== 'alight') mode = 'capcut';
    state.mode = mode;
    document.body.dataset.mode = mode;
    $('mode-capcut').classList.toggle('active', mode === 'capcut');
    $('mode-capcut').setAttribute('aria-pressed', String(mode === 'capcut'));
    $('mode-alight').classList.toggle('active', mode === 'alight');
    $('mode-alight').setAttribute('aria-pressed', String(mode === 'alight'));

    $('stage-title').textContent = mode === 'alight'
      ? 'Khung Camera 2.5D · Alight Motion'
      : 'Trình phát · CapCut Pro';
    $('btn-add-cam-kf-quick').classList.toggle('hidden', mode !== 'alight');
    $('stage-cam-hud').classList.toggle('hidden', mode !== 'alight');
    $('camera-overlay').classList.toggle('hidden', mode !== 'alight');

    if (mode === 'alight') {
      state.leftTab = 'camera';
      state.inspTab = 'camera';
    } else {
      if (state.leftTab === 'camera' || state.leftTab === 'bezier') state.leftTab = 'media';
      if (state.inspTab === 'camera') state.inspTab = 'basic';
    }

    if (state.project && persist) {
      state.project.editorMode = mode;
      scheduleSave(false);
    }

    renderLeftPanel();
    renderInspector();
    renderTimeline();
    renderStageFrame();
  }

  // --- SVG ICON LIBRARY (Zero Emojis) ---
  const ICONS = {
    media: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><rect x="3" y="4" width="18" height="16" rx="2"/><polygon points="10 9 15 12 10 15 10 9"/></svg>',
    audio: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>',
    text: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><polyline points="4 7 4 4 20 4 20 7"/><line x1="9" y1="20" x2="15" y2="20"/><line x1="12" y1="4" x2="12" y2="20"/></svg>',
    filter: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="9"/><path d="M12 3a9 9 0 0 0 0 18z"/></svg>',
    trans: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><rect x="2" y="5" width="9" height="14" rx="1.5"/><rect x="13" y="5" width="9" height="14" rx="1.5"/></svg>',
    fx: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><polygon points="12 2 15 9 22 9 16.5 14 18.5 21 12 17 5.5 21 7.5 14 2 9 9 9 12 2"/></svg>',
    camera: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M23 7l-7 5 7 5V7z"/><rect x="1" y="5" width="15" height="14" rx="2"/></svg>',
    bezier: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M4 20 C 8 4, 16 4, 20 4"/><circle cx="4" cy="20" r="2"/><circle cx="20" cy="4" r="2"/></svg>',
  };

  // --- LEFT LIBRARY PANEL ---
  const CAMERA_PRESETS = [
    { id: 'beat_zoom_in', name: 'Đập Beat Zoom Vào', desc: 'Phóng cận nhanh 1.38× rồi dịu lại' },
    { id: 'zoom_out_reveal', name: 'Bay Ra (Reveal)', desc: 'Từ cận 1.65× kéo mượt về toàn cảnh' },
    { id: 'pull_far', name: 'Kéo Ra Xa (0.72×)', desc: 'Lùi camera xa tạo chiều sâu' },
    { id: 'pan_left_right', name: 'Lia Trái → Phải', desc: 'Lia ngang mượt kèm xoay nhẹ' },
    { id: 'pan_right_left', name: 'Lia Phải → Trái', desc: 'Lia ngược chiều điện ảnh' },
    { id: 'pan_up_down', name: 'Lia Lên → Xuống', desc: 'Quét dọc khung hình 2.5D' },
    { id: 'dutch_beat', name: 'Nghiêng Nhịp Beat', desc: 'Nghiêng ±9° bật nảy cực cuốn' },
    { id: 'handheld_float', name: 'Cầm Tay Nhẹ', desc: 'Lắc bồng bềnh tự nhiên 2.4s' },
  ];

  const BEZIER_PRESETS = [
    { name: 'Đều', bz: [0.0, 0.0, 1.0, 1.0], desc: 'Tốc độ tuyến tính đều' },
    { name: 'Mượt', bz: [0.42, 0.0, 0.20, 1.0], desc: 'Êm ái điện ảnh' },
    { name: 'Giật AM', bz: [0.16, 1.0, 0.30, 1.0], desc: 'Nhanh đầu, dừng êm chuẩn Alight Motion' },
    { name: 'Hút mạnh', bz: [0.76, 0.0, 0.24, 1.0], desc: 'Lia / zoom siêu nhanh ở giữa' },
    { name: 'Bật nảy', bz: [0.34, 1.45, 0.64, 1.0], desc: 'Vượt nhẹ rồi nảy về chuẩn AM' },
  ];

  function renderLeftPanel() {
    const tabs = state.mode === 'alight'
      ? [
          { id: 'camera', label: 'Camera', icon: ICONS.camera },
          { id: 'bezier', label: 'Đồ thị', icon: ICONS.bezier },
          { id: 'media', label: 'Media', icon: ICONS.media },
          { id: 'text', label: 'Chữ', icon: ICONS.text },
          { id: 'filter', label: 'Bộ lọc', icon: ICONS.filter },
        ]
      : [
          { id: 'media', label: 'Media', icon: ICONS.media },
          { id: 'audio', label: 'Nhạc', icon: ICONS.audio },
          { id: 'text', label: 'Chữ', icon: ICONS.text },
          { id: 'filter', label: 'Bộ lọc', icon: ICONS.filter },
          { id: 'trans', label: 'Chuyển', icon: ICONS.trans },
          { id: 'fx', label: 'FX Chữ', icon: ICONS.fx },
        ];

    if (!tabs.some((t) => t.id === state.leftTab)) state.leftTab = tabs[0].id;
    $('left-ribbon').innerHTML = tabs.map((t) => `
      <button class="ribbon-tab ${state.leftTab === t.id ? 'active' : ''}" data-ltab="${t.id}" role="tab" aria-selected="${state.leftTab === t.id}">
        ${t.icon}<span>${t.label}</span>
      </button>
    `).join('');

    $('left-ribbon').querySelectorAll('[data-ltab]').forEach((btn) => {
      btn.onclick = () => { state.leftTab = btn.dataset.ltab; renderLeftPanel(); };
    });

    const body = $('left-body');
    const p = state.project;
    if (!p) return;

    if (state.leftTab === 'camera') {
      const cam = ensureCamera();
      body.innerHTML = `
        <div class="prop-card">
          <div class="prop-card-head">
            <span>Camera 2.5D Alight Motion</span>
            <button id="btn-cam-toggle-left" class="toggle-btn ${cam.enabled ? 'on' : ''}">${cam.enabled ? 'ĐANG BẬT' : 'ĐANG TẮT'}</button>
          </div>
          <p style="font-size:11.5px;color:var(--text-1)">Chọn mẫu chuyển động Camera bên dưới để đặt tức thì tại đầu phát <strong>${fmtTime(state.time)}</strong>, hoặc dùng bàn phím Camera ở bảng bên phải.</p>
          <button id="btn-auto-beat-cam" class="primary-btn" style="justify-content:center;width:100%">
            Tự tạo Camera 2.5D theo toàn bộ Beat (${(p.markers || []).length} mốc)
          </button>
        </div>
        <div class="section-title"><span>Mẫu chuyển động Camera (1 chạm)</span></div>
        <div class="card-grid-2">
          ${CAMERA_PRESETS.map((pr) => `
            <button class="preset-tile" data-cam-preset="${pr.id}">
              <strong>${pr.name}</strong>
              <small>${pr.desc}</small>
            </button>
          `).join('')}
        </div>
      `;
      $('btn-cam-toggle-left').onclick = () => toggleCameraEnabled();
      $('btn-auto-beat-cam').onclick = () => applyCameraPresetApi('auto_beat_cam');
      body.querySelectorAll('[data-cam-preset]').forEach((b) => {
        b.onclick = () => applyCameraPresetApi(b.dataset.camPreset);
      });
      return;
    }

    if (state.leftTab === 'bezier') {
      body.innerHTML = `
        <div class="section-title"><span>Thư viện đường cong tốc độ Bezier</span></div>
        <p style="font-size:11.5px;color:var(--text-1)">Áp dụng nhanh cho mốc Camera đang chọn (hoặc mốc gần đầu phát nhất):</p>
        <div style="display:flex;flex-direction:column;gap:7px">
          ${BEZIER_PRESETS.map((b, i) => `
            <button class="preset-tile" data-bz-idx="${i}">
              <strong>${b.name}</strong>
              <small>${b.desc} · [${b.bz.map((n) => n.toFixed(2)).join(', ')}]</small>
            </button>
          `).join('')}
        </div>
      `;
      body.querySelectorAll('[data-bz-idx]').forEach((el) => {
        el.onclick = () => applyBezierPreset(BEZIER_PRESETS[Number(el.dataset.bzIdx)].bz);
      });
      return;
    }

    if (state.leftTab === 'media') {
      const vids = (p.media || []).filter((m) => m.kind !== 'audio');
      body.innerHTML = `
        <button id="btn-imp-media" class="primary-btn" style="justify-content:center;width:100%">+ Nhập Video / Nhạc từ máy</button>
        <div class="section-title"><span>Kho Video (${vids.length})</span></div>
        ${vids.length === 0 ? '<p style="color:var(--text-2);font-size:11.5px">Chưa có video. Nhấn nút trên để nhập MP4/MOV.</p>' : ''}
        ${vids.map((m) => `
          <div class="media-item">
            <div class="media-info">
              <span class="media-name" title="${esc(m.name)}">${esc(m.name)}</span>
              <span class="media-meta">${m.width}×${m.height} · ${(m.duration || 0).toFixed(1)}s</span>
            </div>
            <button class="mini-btn" data-add-vid="${esc(m.id)}">+ V1</button>
          </div>
        `).join('')}
      `;
      $('btn-imp-media').onclick = importMediaDialog;
      body.querySelectorAll('[data-add-vid]').forEach((b) => {
        b.onclick = () => addMediaToTimeline(b.dataset.addVid, 'video');
      });
      return;
    }

    if (state.leftTab === 'audio') {
      const auds = (p.media || []);
      body.innerHTML = `
        <button id="btn-imp-aud" class="primary-btn" style="justify-content:center;width:100%">+ Nhập Nhạc / MP3 / WAV</button>
        <div class="section-title"><span>Kho Âm thanh (${auds.length})</span></div>
        ${auds.map((m) => `
          <div class="media-item">
            <div class="media-info">
              <span class="media-name" title="${esc(m.name)}">${esc(m.name)}</span>
              <span class="media-meta">${m.kind.toUpperCase()} · ${(m.duration || 0).toFixed(1)}s</span>
            </div>
            <button class="mini-btn" data-add-aud="${esc(m.id)}">+ A1</button>
          </div>
        `).join('')}
      `;
      $('btn-imp-aud').onclick = importMediaDialog;
      body.querySelectorAll('[data-add-aud]').forEach((b) => {
        b.onclick = () => addMediaToTimeline(b.dataset.addAud, 'audio');
      });
      return;
    }

    if (state.leftTab === 'text') {
      const fonts = state.catalog?.fonts || { vietnamese: [], english: [], builtin: [], svn: [] };
      const allFonts = [...(fonts.vietnamese || []), ...(fonts.english || []), ...(fonts.builtin || []), ...(fonts.svn || [])];
      const selCue = getSelectedItem('lyrics');
      body.innerHTML = `
        <div style="display:flex;gap:6px">
          <button id="btn-add-cue-left" class="primary-btn" style="flex:1;justify-content:center">+ Thêm lời</button>
          <button id="btn-imp-srt-left" class="ghost-btn">Nhập SRT</button>
        </div>
        <input id="inp-font-search" type="search" class="txt-input" placeholder="Tìm font Việt, CapCut, Anh, SVN..." />
        <div id="font-list" style="display:flex;flex-direction:column;gap:5px"></div>
      `;
      $('btn-add-cue-left').onclick = addNewLyricAtPlayhead;
      $('btn-imp-srt-left').onclick = importSrtDialog;
      const drawFonts = (q) => {
        const needle = (q || '').trim().toLowerCase();
        const filtered = allFonts.filter((f) => !needle || f.label.toLowerCase().includes(needle) || f.group.toLowerCase().includes(needle)).slice(0, 60);
        const list = $('font-list');
        list.innerHTML = filtered.map((f) => `
          <button class="font-row ${selCue && selCue.baseFont === f.id ? 'active' : ''}" data-fid="${esc(f.id)}">
            <span>${esc(f.label)}</span>
            <span class="font-badge">${esc(f.group)}</span>
          </button>
        `).join('');
        list.querySelectorAll('[data-fid]').forEach((b) => {
          b.onclick = () => applyFontToSelectedLyric(b.dataset.fid);
        });
      };
      drawFonts('');
      $('inp-font-search').oninput = (e) => drawFonts(e.target.value);
      return;
    }

    if (state.leftTab === 'filter') {
      const filters = state.catalog?.videoFilters || [];
      const curVid = getActiveOrSelectedVideo();
      body.innerHTML = `
        <div class="section-title"><span>16 Bộ lọc màu chuẩn điện ảnh</span></div>
        <div class="card-grid-2">
          ${filters.map((f) => `
            <button class="preset-tile ${curVid && curVid.filter === f.id ? 'active' : ''}" data-flt="${esc(f.id)}">
              <strong>${esc(f.name)}</strong>
              <small>${esc(f.category)}</small>
            </button>
          `).join('')}
        </div>
      `;
      body.querySelectorAll('[data-flt]').forEach((b) => {
        b.onclick = () => {
          const v = getActiveOrSelectedVideo();
          if (!v) return showToast('Chưa có clip video trên timeline');
          v.filter = b.dataset.flt;
          scheduleSave(true);
          renderLeftPanel();
          renderStageFrame();
          renderInspector();
          showToast(`Đã áp bộ lọc: ${b.querySelector('strong').textContent}`);
        };
      });
      return;
    }

    if (state.leftTab === 'trans') {
      const trs = state.catalog?.transitions || [];
      const curVid = getActiveOrSelectedVideo();
      body.innerHTML = `
        <div class="section-title"><span>Chuyển cảnh Video</span></div>
        <div class="card-grid-2">
          ${trs.map((t) => `
            <button class="preset-tile ${curVid && curVid.transitionIn === t.id ? 'active' : ''}" data-tr="${esc(t.id)}">
              <strong>${esc(t.name)}</strong>
              <small>Đầu clip</small>
            </button>
          `).join('')}
        </div>
      `;
      body.querySelectorAll('[data-tr]').forEach((b) => {
        b.onclick = () => {
          const v = getActiveOrSelectedVideo();
          if (!v) return showToast('Chọn hoặc đặt đầu phát vào 1 đoạn video');
          v.transitionIn = b.dataset.tr;
          scheduleSave(true);
          renderLeftPanel();
          showToast(`Chuyển cảnh: ${b.querySelector('strong').textContent}`);
        };
      });
      return;
    }

    if (state.leftTab === 'fx') {
      const fxs = state.catalog?.textEffects || [];
      const cue = getSelectedItem('lyrics');
      const curFx = cue?.tokens?.[0]?.effect || 'none';
      body.innerHTML = `
        <div class="section-title"><span>Hiệu ứng chữ Studio</span></div>
        <div class="card-grid-2">
          ${fxs.map((fx) => `
            <button class="preset-tile ${curFx === fx.id ? 'active' : ''}" data-tfx="${esc(fx.id)}">
              <strong>${esc(fx.name)}</strong>
              <small>${esc(fx.sample)}</small>
            </button>
          `).join('')}
        </div>
      `;
      body.querySelectorAll('[data-tfx]').forEach((b) => {
        b.onclick = () => {
          const c = getSelectedItem('lyrics') || getActiveLyric();
          if (!c) return showToast('Hãy chọn 1 câu lời trên timeline');
          for (const tk of c.tokens || []) tk.effect = b.dataset.tfx;
          scheduleSave(true);
          renderLeftPanel();
          renderStageFrame();
          showToast(`Hiệu ứng chữ: ${b.querySelector('strong').textContent}`);
        };
      });
    }
  }

  // --- RIGHT INSPECTOR PANEL ---
  function renderInspector() {
    const tabs = state.mode === 'alight'
      ? [
          { id: 'camera', label: 'Camera 2.5D & Bezier' },
          { id: 'basic', label: 'Clip đang chọn' },
        ]
      : [
          { id: 'basic', label: 'Thuộc tính' },
          { id: 'anim', label: 'Hoạt ảnh' },
          { id: 'camera', label: 'Camera 2.5D' },
        ];

    if (!tabs.some((t) => t.id === state.inspTab)) state.inspTab = tabs[0].id;
    $('right-tabs').innerHTML = tabs.map((t) => `
      <button class="insp-tab ${state.inspTab === t.id ? 'active' : ''}" data-itab="${t.id}">${t.label}</button>
    `).join('');
    $('right-tabs').querySelectorAll('[data-itab]').forEach((b) => {
      b.onclick = () => { state.inspTab = b.dataset.itab; renderInspector(); };
    });

    const body = $('right-body');
    if (!state.project) return;

    if (state.inspTab === 'camera') {
      renderCameraInspector(body);
      return;
    }

    if (state.inspTab === 'anim') {
      const cue = getSelectedItem('lyrics') || getActiveLyric();
      if (!cue) {
        body.innerHTML = '<div class="prop-card"><p style="color:var(--text-2)">Chọn một câu lời trên timeline để chỉnh Hoạt ảnh Vào / Ra / Lặp.</p></div>';
        return;
      }
      const inOpts = ['none', 'fade', 'pop', 'rise', 'drop', 'slide_left', 'slide_right', 'zoom_in', 'blur_in'];
      const outOpts = ['none', 'fade', 'zoom_out', 'slide_down', 'blur_out'];
      const loopOpts = ['none', 'float', 'pulse', 'shake', 'glow_pulse'];
      body.innerHTML = `
        <div class="prop-card">
          <div class="prop-card-head"><span>Hoạt ảnh: ${esc(cue.label || 'Câu lời')}</span></div>
          <div class="field"><label>Vào (In)</label><div class="chip-row">${inOpts.map((a) => `<button class="chip ${cue.animIn === a ? 'active' : ''}" data-anin="${a}">${a}</button>`).join('')}</div></div>
          <div class="field"><label>Ra (Out)</label><div class="chip-row">${outOpts.map((a) => `<button class="chip ${cue.animOut === a ? 'active' : ''}" data-anout="${a}">${a}</button>`).join('')}</div></div>
          <div class="field"><label>Lặp (Loop)</label><div class="chip-row">${loopOpts.map((a) => `<button class="chip ${cue.animLoop === a ? 'active' : ''}" data-anlp="${a}">${a}</button>`).join('')}</div></div>
        </div>
      `;
      body.querySelectorAll('[data-anin]').forEach((b) => b.onclick = () => { cue.animIn = b.dataset.anin; scheduleSave(true); renderInspector(); });
      body.querySelectorAll('[data-anout]').forEach((b) => b.onclick = () => { cue.animOut = b.dataset.anout; scheduleSave(true); renderInspector(); });
      body.querySelectorAll('[data-anlp]').forEach((b) => b.onclick = () => { cue.animLoop = b.dataset.anlp; scheduleSave(true); renderInspector(); });
      return;
    }

    // BASIC CLIP INSPECTOR
    if (!state.selected) {
      body.innerHTML = `
        <div class="prop-card">
          <div class="prop-card-head"><span>Cài đặt dự án</span></div>
          <div class="field"><label>Tên dự án</label><input id="inp-proj-name" class="txt-input" value="${esc(state.project.name)}" /></div>
          <p style="font-size:11.5px;color:var(--text-2)">Nhấn vào một đoạn Video, Văn bản, Âm thanh hoặc mốc Camera trên timeline để chỉnh sửa chi tiết.</p>
        </div>
      `;
      $('inp-proj-name').onchange = (e) => { state.project.name = e.target.value; scheduleSave(true); };
      return;
    }

    if (state.selected.track === 'lyrics') {
      const cue = getSelectedItem('lyrics');
      if (!cue) return;
      const fullText = (cue.tokens || []).map((t) => t.text).join(' ');
      const col = cue.tokens?.[0]?.color || '#ffffff';
      const glow = cue.tokens?.[0]?.glowRadius ?? 0;
      body.innerHTML = `
        <div class="prop-card">
          <div class="prop-card-head"><span>Văn bản / Lyrics</span><span class="mono" style="color:var(--text-2)">${cue.start.toFixed(2)}s</span></div>
          <div class="field"><label>Nội dung câu lời</label><input id="inp-lyr-text" class="txt-input" value="${esc(fullText)}" /></div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Cỡ chữ</span><span class="val" id="v-lyr-sz">${Math.round(cue.baseSize)} px</span></div>
            <input id="rng-lyr-sz" type="range" min="18" max="110" step="1" value="${cue.baseSize}" />
          </div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Vị trí dọc (Y)</span><span class="val" id="v-lyr-y">${Math.round(cue.yOffset || 0)} px</span></div>
            <input id="rng-lyr-y" type="range" min="-280" max="280" step="2" value="${cue.yOffset || 0}" />
          </div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Phát sáng (Glow)</span><span class="val" id="v-lyr-glow">${Math.round(glow)} px</span></div>
            <input id="rng-lyr-glow" type="range" min="0" max="22" step="1" value="${glow}" />
          </div>
          <div class="field">
            <label>Màu chữ nhanh</label>
            <div class="chip-row">
              ${['#ffffff', '#f5f2eb', '#b8324a', '#e6c57f', '#c87da8', '#00c1cd', '#10b981'].map((hex) => `
                <button class="chip ${col.toLowerCase() === hex ? 'active' : ''}" data-lcol="${hex}" style="padding:3px 10px">
                  <span style="display:inline-block;width:10px;height:10px;border-radius:50%;background:${hex};border:1px solid #555"></span>
                </button>
              `).join('')}
            </div>
          </div>
        </div>
      `;
      $('inp-lyr-text').oninput = (e) => {
        const words = e.target.value.trim().split(/\s+/).filter(Boolean);
        cue.label = e.target.value;
        const first = cue.tokens?.[0] || { color: '#ffffff', glowRadius: 0 };
        cue.tokens = (words.length ? words : ['...']).map((w, i) => ({
          ...first,
          text: w,
          appearOffset: i === 0 ? 0 : Math.round((i * 0.08) * 100) / 100,
        }));
        scheduleSave(true);
        renderStageFrame();
        renderTimeline();
      };
      $('rng-lyr-sz').oninput = (e) => {
        cue.baseSize = Number(e.target.value);
        for (const tk of cue.tokens || []) tk.size = cue.baseSize;
        $('v-lyr-sz').textContent = `${Math.round(cue.baseSize)} px`;
        scheduleSave(false);
        renderStageFrame();
      };
      $('rng-lyr-y').oninput = (e) => {
        cue.yOffset = Number(e.target.value);
        $('v-lyr-y').textContent = `${Math.round(cue.yOffset)} px`;
        scheduleSave(false);
        renderStageFrame();
      };
      $('rng-lyr-glow').oninput = (e) => {
        const g = Number(e.target.value);
        for (const tk of cue.tokens || []) tk.glowRadius = g;
        $('v-lyr-glow').textContent = `${Math.round(g)} px`;
        scheduleSave(false);
        renderStageFrame();
      };
      body.querySelectorAll('[data-lcol]').forEach((b) => {
        b.onclick = () => {
          for (const tk of cue.tokens || []) tk.color = b.dataset.lcol;
          scheduleSave(true);
          renderStageFrame();
          renderInspector();
        };
      });
      return;
    }

    if (state.selected.track === 'video') {
      const v = getSelectedItem('video');
      if (!v) return;
      body.innerHTML = `
        <div class="prop-card">
          <div class="prop-card-head"><span>Video Clip</span><span class="mono" style="color:var(--text-2)">${v.duration.toFixed(1)}s</span></div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Tốc độ</span><span class="val" id="v-spd">${(v.speed || 1).toFixed(2)}×</span></div>
            <input id="rng-spd" type="range" min="0.25" max="3" step="0.05" value="${v.speed || 1}" />
          </div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Độ sáng</span><span class="val" id="v-bri">${(v.brightness || 0).toFixed(2)}</span></div>
            <input id="rng-bri" type="range" min="-0.5" max="0.5" step="0.02" value="${v.brightness || 0}" />
          </div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Tương phản</span><span class="val" id="v-con">${(v.contrast ?? 1).toFixed(2)}</span></div>
            <input id="rng-con" type="range" min="0.5" max="1.8" step="0.02" value="${v.contrast ?? 1}" />
          </div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Bão hòa màu</span><span class="val" id="v-sat">${(v.saturation ?? 1).toFixed(2)}</span></div>
            <input id="rng-sat" type="range" min="0" max="2" step="0.05" value="${v.saturation ?? 1}" />
          </div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Tối góc (Vignette)</span><span class="val" id="v-vig">${(v.vignette || 0).toFixed(2)}</span></div>
            <input id="rng-vig" type="range" min="0" max="1.5" step="0.05" value="${v.vignette || 0}" />
          </div>
          <div class="chip-row">
            <button id="btn-v-fliph" class="chip ${v.flipH ? 'active' : ''}">Lật ngang</button>
            <button id="btn-v-rev" class="chip ${v.reverse ? 'active' : ''}">Tua ngược</button>
            <button id="btn-v-extract" class="chip">Tách âm thanh</button>
          </div>
        </div>
      `;
      $('rng-spd').oninput = (e) => { v.speed = Number(e.target.value); $('v-spd').textContent = `${v.speed.toFixed(2)}×`; scheduleSave(false); };
      $('rng-bri').oninput = (e) => { v.brightness = Number(e.target.value); $('v-bri').textContent = v.brightness.toFixed(2); scheduleSave(false); renderStageFrame(); };
      $('rng-con').oninput = (e) => { v.contrast = Number(e.target.value); $('v-con').textContent = v.contrast.toFixed(2); scheduleSave(false); renderStageFrame(); };
      $('rng-sat').oninput = (e) => { v.saturation = Number(e.target.value); $('v-sat').textContent = v.saturation.toFixed(2); scheduleSave(false); renderStageFrame(); };
      $('rng-vig').oninput = (e) => { v.vignette = Number(e.target.value); $('v-vig').textContent = v.vignette.toFixed(2); scheduleSave(false); renderStageFrame(); };
      $('btn-v-fliph').onclick = () => { v.flipH = !v.flipH; scheduleSave(true); renderInspector(); renderStageFrame(); };
      $('btn-v-rev').onclick = () => { v.reverse = !v.reverse; scheduleSave(true); renderInspector(); };
      $('btn-v-extract').onclick = async () => {
        const res = await api('POST', '/api/audio/extract', { id: v.id });
        if (res.ok && res.project) { state.project = res.project; renderAll(); showToast('Đã tách âm thanh xuống A1'); }
        else showToast(res.error || 'Không tách được âm thanh');
      };
      return;
    }

    if (state.selected.track === 'audio') {
      const a = getSelectedItem('audio');
      if (!a) return;
      const afx = state.catalog?.audioFx || [];
      body.innerHTML = `
        <div class="prop-card">
          <div class="prop-card-head"><span>Âm thanh</span><span class="mono" style="color:var(--text-2)">${a.duration.toFixed(1)}s</span></div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Âm lượng</span><span class="val" id="v-avol">${Math.round((a.volume ?? 1) * 100)}%</span></div>
            <input id="rng-avol" type="range" min="0" max="2" step="0.05" value="${a.volume ?? 1}" />
          </div>
          <div class="field"><label>Hiệu ứng âm thanh</label><div class="chip-row">${afx.map((f) => `<button class="chip ${a.audioFx === f.id ? 'active' : ''}" data-afx="${f.id}">${f.name}</button>`).join('')}</div></div>
        </div>
      `;
      $('rng-avol').oninput = (e) => { a.volume = Number(e.target.value); $('v-avol').textContent = `${Math.round(a.volume * 100)}%`; scheduleSave(false); };
      body.querySelectorAll('[data-afx]').forEach((b) => b.onclick = () => { a.audioFx = b.dataset.afx; scheduleSave(true); renderInspector(); });
    }
  }

  // --- ALIGHT MOTION CAMERA 2.5D + INTERACTIVE BEZIER GRAPH INSPECTOR ---
  function renderCameraInspector(body) {
    const cam = ensureCamera();
    const cur = evalCameraAt(state.time);
    const kfs = [...cam.keyframes].sort((a, b) => a.time - b.time);
    let activeIdx = state.selectedCamKfIdx;
    if (activeIdx < 0 || activeIdx >= kfs.length) {
      activeIdx = kfs.findIndex((k) => Math.abs(k.time - state.time) < 0.06);
      if (activeIdx < 0 && kfs.length > 0) activeIdx = 0;
    }
    const activeKf = activeIdx >= 0 ? kfs[activeIdx] : null;
    const bz = activeKf?.bezier || [0.16, 1.0, 0.30, 1.0];

    body.innerHTML = `
      <div class="prop-card">
        <div class="prop-card-head">
          <span>Camera 2.5D</span>
          <div style="display:flex;gap:5px">
            <button id="btn-cam-enable" class="toggle-btn ${cam.enabled ? 'on' : ''}">${cam.enabled ? 'BẬT' : 'TẮT'}</button>
            <button id="btn-cam-autokf" class="toggle-btn ${state.autoCamKf ? 'on' : ''}" title="Tự ghi mốc Camera mỗi khi di chuyển">Tự ghi mốc</button>
          </div>
        </div>
        <div style="display:flex;gap:6px">
          <button id="btn-cam-add-kf" class="primary-btn" style="flex:1;justify-content:center">+ Đặt mốc tại ${state.time.toFixed(2)}s</button>
          <button id="btn-cam-reset" class="ghost-btn" title="Đặt Camera về 0">Về tâm</button>
        </div>

        <!-- TACTILE 4-WAY CAMERA D-PAD + ZOOM IN/OUT -->
        <div class="dpad-wrap">
          <div class="dpad-grid" role="group" aria-label="Điều hướng Camera 4 chiều">
            <span></span>
            <button class="dpad-btn" id="cam-up" title="Di chuyển Camera Lên (↑)" aria-label="Camera lên">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><polyline points="18 15 12 9 6 15"/></svg>
            </button>
            <span></span>
            <button class="dpad-btn" id="cam-left" title="Di chuyển Camera sang Trái (←)" aria-label="Camera trái">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><polyline points="15 18 9 12 15 6"/></svg>
            </button>
            <button class="dpad-btn dpad-center" id="cam-center" title="Về giữa (X=0, Y=0)" aria-label="Về tâm">0,0</button>
            <button class="dpad-btn" id="cam-right" title="Di chuyển Camera sang Phải (→)" aria-label="Camera phải">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><polyline points="9 18 15 12 9 6"/></svg>
            </button>
            <span></span>
            <button class="dpad-btn" id="cam-down" title="Di chuyển Camera Xuống (↓)" aria-label="Camera xuống">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><polyline points="6 9 12 15 18 9"/></svg>
            </button>
            <span></span>
          </div>
          <div class="dpad-side">
            <div class="zoom-step-row">
              <button class="step-btn" id="cam-z-out" title="Đẩy Camera ra xa">− Ra xa</button>
              <button class="step-btn" id="cam-z-in" title="Đẩy Camera vào gần">+ Vào gần</button>
            </div>
            <div class="zoom-step-row">
              <button class="step-btn" id="cam-rot-l" title="Nghiêng trái 5°">↺ −5°</button>
              <button class="step-btn" id="cam-rot-r" title="Nghiêng phải 5°">↻ +5°</button>
            </div>
            <div class="chip-row" style="justify-content:space-between">
              ${[20, 60, 120].map((s) => `<button class="chip ${state.camStep === s ? 'active' : ''}" data-cstep="${s}">${s}px</button>`).join('')}
            </div>
          </div>
        </div>

        <div class="slider-grid-2">
          <div class="slider-row">
            <div class="slider-row-top"><span>Ngang (X)</span><span class="val" id="v-cam-x">${cur.x.toFixed(0)}px</span></div>
            <input id="rng-cam-x" type="range" min="-360" max="360" step="2" value="${cur.x}" />
          </div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Dọc (Y)</span><span class="val" id="v-cam-y">${cur.y.toFixed(0)}px</span></div>
            <input id="rng-cam-y" type="range" min="-360" max="360" step="2" value="${cur.y}" />
          </div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Ra xa ↔ Gần</span><span class="val" id="v-cam-z">${cur.zoom.toFixed(2)}×</span></div>
            <input id="rng-cam-z" type="range" min="0.4" max="3.2" step="0.02" value="${cur.zoom}" />
          </div>
          <div class="slider-row">
            <div class="slider-row-top"><span>Góc xoay</span><span class="val" id="v-cam-r">${cur.rotation.toFixed(1)}°</span></div>
            <input id="rng-cam-r" type="range" min="-45" max="45" step="0.5" value="${cur.rotation}" />
          </div>
        </div>
      </div>

      <!-- INTERACTIVE ALIGHT MOTION BEZIER VELOCITY GRAPH -->
      <div class="prop-card">
        <div class="prop-card-head">
          <span>Đồ thị tốc độ Bezier (AM)</span>
          <span class="mono" style="font-size:10.5px;color:var(--am-cyan)" id="lbl-bz-vals">${bz.map((n) => n.toFixed(2)).join(', ')}</span>
        </div>
        <div class="bezier-box">
          <svg id="bezier-svg" class="bezier-svg" viewBox="0 0 240 190" aria-label="Đồ thị Bezier"></svg>
          <div class="chip-row">
            ${BEZIER_PRESETS.map((b, i) => `<button class="chip" data-bz-p="${i}">${b.name}</button>`).join('')}
          </div>
        </div>
      </div>

      <!-- 2.5D PARALLAX & MOTION BLUR -->
      <div class="prop-card">
        <div class="prop-card-head"><span>Hiệu ứng ống kính 2.5D</span></div>
        <div class="slider-row">
          <div class="slider-row-top"><span>Chiều sâu Parallax 3D (Chữ nổi trước Video)</span><span class="val" id="v-par">${Math.round((cam.parallaxDepth ?? 0.35) * 100)}%</span></div>
          <input id="rng-par" type="range" min="0" max="1" step="0.05" value="${cam.parallaxDepth ?? 0.35}" />
        </div>
        <div class="slider-row">
          <div class="slider-row-top"><span>Mờ chuyển động (Motion Blur)</span><span class="val" id="v-mblur">${Math.round((cam.motionBlur ?? 0.45) * 100)}%</span></div>
          <input id="rng-mblur" type="range" min="0" max="1" step="0.05" value="${cam.motionBlur ?? 0.45}" />
        </div>
        <label class="check-row"><input id="chk-mirror" type="checkbox" ${cam.edgeMirror !== false ? 'checked' : ''} /> <span>Gương viền tự động (Tiles — không đen góc)</span></label>
      </div>

      <!-- KEYFRAME LIST -->
      <div class="prop-card">
        <div class="prop-card-head"><span>Các mốc Camera (${kfs.length})</span></div>
        <div class="cam-kf-list">
          ${kfs.length === 0 ? '<span style="color:var(--text-2);font-size:11.5px">Chưa có mốc nào. Nhấn "+ Đặt mốc" hoặc bấm phím mũi tên để bắt đầu.</span>' : ''}
          ${kfs.map((k, idx) => `
            <div class="cam-kf-row ${idx === activeIdx ? 'active' : ''}" data-ckf-jump="${idx}">
              <span>${k.time.toFixed(2)}s · (${Math.round(k.x)},${Math.round(k.y)}) · ${(k.z ?? 1).toFixed(2)}×</span>
              <button class="icon-btn sm" data-ckf-del="${idx}" title="Xóa mốc này" aria-label="Xóa mốc">×</button>
            </div>
          `).join('')}
        </div>
      </div>
    `;

    $('btn-cam-enable').onclick = toggleCameraEnabled;
    $('btn-cam-autokf').onclick = () => { state.autoCamKf = !state.autoCamKf; renderInspector(); };
    $('btn-cam-add-kf').onclick = () => {
      const c = evalCameraAt(state.time);
      upsertCameraKf({ x: c.x, y: c.y, z: c.zoom, rotation: c.rotation }, true);
      showToast(`Đã đặt mốc Camera @ ${state.time.toFixed(2)}s`);
    };
    $('btn-cam-reset').onclick = () => upsertCameraKf({ x: 0, y: 0, z: 1.0, rotation: 0 }, true);

    $('cam-up').onclick = () => nudgeCamera(0, -state.camStep);
    $('cam-down').onclick = () => nudgeCamera(0, state.camStep);
    $('cam-left').onclick = () => nudgeCamera(-state.camStep, 0);
    $('cam-right').onclick = () => nudgeCamera(state.camStep, 0);
    $('cam-center').onclick = () => upsertCameraKf({ x: 0, y: 0 }, true);
    $('cam-z-out').onclick = () => nudgeCamera(0, 0, -0.15, 0);
    $('cam-z-in').onclick = () => nudgeCamera(0, 0, 0.18, 0);
    $('cam-rot-l').onclick = () => nudgeCamera(0, 0, 0, -5);
    $('cam-rot-r').onclick = () => nudgeCamera(0, 0, 0, 5);
    body.querySelectorAll('[data-cstep]').forEach((b) => {
      b.onclick = () => { state.camStep = Number(b.dataset.cstep); renderInspector(); };
    });

    $('rng-cam-x').oninput = (e) => { const v = Number(e.target.value); $('v-cam-x').textContent = `${v.toFixed(0)} px`; upsertCameraKf({ x: v }, false); };
    $('rng-cam-y').oninput = (e) => { const v = Number(e.target.value); $('v-cam-y').textContent = `${v.toFixed(0)} px`; upsertCameraKf({ y: v }, false); };
    $('rng-cam-z').oninput = (e) => { const v = Number(e.target.value); $('v-cam-z').textContent = `${v.toFixed(2)}×`; upsertCameraKf({ z: v }, false); };
    $('rng-cam-r').oninput = (e) => { const v = Number(e.target.value); $('v-cam-r').textContent = `${v.toFixed(1)}°`; upsertCameraKf({ rotation: v }, false); };

    $('rng-par').oninput = (e) => { cam.parallaxDepth = Number(e.target.value); $('v-par').textContent = `${Math.round(cam.parallaxDepth * 100)}%`; scheduleSave(false); renderStageFrame(); };
    $('rng-mblur').oninput = (e) => { cam.motionBlur = Number(e.target.value); $('v-mblur').textContent = `${Math.round(cam.motionBlur * 100)}%`; scheduleSave(false); };
    $('chk-mirror').onchange = (e) => { cam.edgeMirror = e.target.checked; scheduleSave(true); };

    body.querySelectorAll('[data-bz-p]').forEach((b) => {
      b.onclick = () => applyBezierPreset(BEZIER_PRESETS[Number(b.dataset.bzP)].bz);
    });

    body.querySelectorAll('[data-ckf-jump]').forEach((row) => {
      row.onclick = (e) => {
        if (e.target.closest('[data-ckf-del]')) return;
        const idx = Number(row.dataset.ckfJump);
        state.selectedCamKfIdx = idx;
        seekTo(kfs[idx].time);
        renderInspector();
      };
    });
    body.querySelectorAll('[data-ckf-del]').forEach((btn) => {
      btn.onclick = (e) => {
        e.stopPropagation();
        const idx = Number(btn.dataset.ckfDel);
        cam.keyframes.sort((a, b) => a.time - b.time);
        cam.keyframes.splice(idx, 1);
        state.selectedCamKfIdx = Math.min(idx, cam.keyframes.length - 1);
        scheduleSave(true);
        renderTimeline();
        renderInspector();
        renderStageFrame();
      };
    });

    drawBezierSvg(bz);
  }

  function applyBezierPreset(bz) {
    const cam = ensureCamera();
    if (cam.keyframes.length === 0) {
      upsertCameraKf({ bezier: [...bz] }, true);
    } else {
      cam.keyframes.sort((a, b) => a.time - b.time);
      const idx = clamp(state.selectedCamKfIdx >= 0 ? state.selectedCamKfIdx : 0, 0, cam.keyframes.length - 1);
      cam.keyframes[idx].bezier = [...bz];
      scheduleSave(true);
      renderInspector();
      renderStageFrame();
    }
    showToast('Đã áp dụng đường cong Bezier');
  }

  function drawBezierSvg(bz) {
    const svg = $('bezier-svg');
    if (!svg) return;
    // Generous headroom above y=1.0 and below y=0.0 so Alight Motion overshoot curves (e.g. y=1.45) never clip
    const padX = 24, padY = 54, W = 192, H = 84;
    const toSvg = (nx, ny) => [padX + nx * W, padY + (1 - ny) * H];
    const [p0x, p0y] = toSvg(0, 0);
    const [p3x, p3y] = toSvg(1, 1);
    const [p1x, p1y] = toSvg(bz[0], bz[1]);
    const [p2x, p2y] = toSvg(bz[2], bz[3]);

    svg.innerHTML = `
      <rect x="${padX}" y="${padY}" width="${W}" height="${H}" fill="#0c1114" stroke="#223038" stroke-width="1"/>
      <text x="${padX - 4}" y="${padY + 3}" fill="#5b6974" font-size="8.5" text-anchor="end" font-family="monospace">1.0</text>
      <text x="${padX - 4}" y="${padY + H + 3}" fill="#5b6974" font-size="8.5" text-anchor="end" font-family="monospace">0.0</text>
      <line x1="${padX}" y1="${padY + H * 0.5}" x2="${padX + W}" y2="${padY + H * 0.5}" stroke="#1b262d" stroke-dasharray="3 3"/>
      <line x1="${padX + W * 0.5}" y1="${padY}" x2="${padX + W * 0.5}" y2="${padY + H}" stroke="#1b262d" stroke-dasharray="3 3"/>
      <line x1="${p0x}" y1="${p0y}" x2="${p3x}" y2="${p3y}" stroke="#26343d" stroke-dasharray="4 4"/>
      <line x1="${p0x}" y1="${p0y}" x2="${p1x}" y2="${p1y}" stroke="#22d3ee" stroke-width="1.4" stroke-opacity="0.75"/>
      <line x1="${p3x}" y1="${p3y}" x2="${p2x}" y2="${p2y}" stroke="#f59e0b" stroke-width="1.4" stroke-opacity="0.75"/>
      <path d="M ${p0x} ${p0y} C ${p1x} ${p1y}, ${p2x} ${p2y}, ${p3x} ${p3y}" fill="none" stroke="#10b981" stroke-width="2.6" stroke-linecap="round"/>
      <circle cx="${p0x}" cy="${p0y}" r="3.5" fill="#9ca3af"/>
      <circle cx="${p3x}" cy="${p3y}" r="3.5" fill="#9ca3af"/>
      <circle class="bezier-handle" data-bh="1" cx="${p1x}" cy="${p1y}" r="6.5" fill="#22d3ee" stroke="#04181c" stroke-width="2"/>
      <circle class="bezier-handle" data-bh="2" cx="${p2x}" cy="${p2y}" r="6.5" fill="#f59e0b" stroke="#1c1104" stroke-width="2"/>
    `;

    svg.querySelectorAll('.bezier-handle').forEach((h) => {
      h.onpointerdown = (ev) => {
        ev.preventDefault();
        const which = h.dataset.bh;
        const rect = svg.getBoundingClientRect();
        const onMove = (mv) => {
          const sx = ((mv.clientX - rect.left) / rect.width) * 240;
          const sy = ((mv.clientY - rect.top) / rect.height) * 190;
          const nx = Math.round(clamp((sx - padX) / W, 0, 1) * 100) / 100;
          const ny = Math.round(clamp(1 - (sy - padY) / H, -0.5, 1.55) * 100) / 100;
          const cam = ensureCamera();
          if (cam.keyframes.length === 0) {
            cam.enabled = true;
            cam.keyframes.push({ time: 0, x: 0, y: 0, z: 1, rotation: 0, bezier: [...bz] });
          }
          cam.keyframes.sort((a, b) => a.time - b.time);
          const idx = clamp(state.selectedCamKfIdx >= 0 ? state.selectedCamKfIdx : 0, 0, cam.keyframes.length - 1);
          const curBz = cam.keyframes[idx].bezier || [0.16, 1.0, 0.30, 1.0];
          if (which === '1') { curBz[0] = nx; curBz[1] = ny; }
          else { curBz[2] = nx; curBz[3] = ny; }
          cam.keyframes[idx].bezier = curBz;
          $('lbl-bz-vals').textContent = curBz.map((n) => n.toFixed(2)).join(', ');
          drawBezierSvg(curBz);
          renderStageFrame();
        };
        const onUp = () => {
          window.removeEventListener('pointermove', onMove);
          window.removeEventListener('pointerup', onUp);
          scheduleSave(true);
        };
        window.addEventListener('pointermove', onMove);
        window.addEventListener('pointerup', onUp);
      };
    });
  }

  function toggleCameraEnabled() {
    const cam = ensureCamera();
    cam.enabled = !cam.enabled;
    if (cam.enabled && cam.keyframes.length === 0) {
      cam.keyframes.push({ time: 0, x: 0, y: 0, z: 1.0, rotation: 0, bezier: [0.16, 1.0, 0.30, 1.0] });
    }
    scheduleSave(true);
    renderLeftPanel();
    renderInspector();
    renderTimeline();
    renderStageFrame();
    showToast(cam.enabled ? 'Đã bật Camera 2.5D' : 'Đã tắt Camera 2.5D');
  }

  async function applyCameraPresetApi(preset) {
    await syncProjectNow(false);
    const res = await api('POST', '/api/camera/preset', { preset, atTime: state.time });
    if (res.ok && res.project) {
      state.project = res.project;
      state.selectedCamKfIdx = Math.max(0, (state.project.camera?.keyframes?.length || 1) - 1);
      renderAll();
      showToast(`Đã áp mẫu Camera (${res.added || 0} mốc)`);
    }
  }

  // --- STAGE RENDERING (60fps HTML5 Video + 2.5D Camera Parallax + Lyrics) ---
  function layoutStageCanvas() {
    const wrap = $('stage-viewport-wrap');
    const canvas = $('stage-canvas');
    if (!wrap || !canvas || !state.project) return;
    const sw = state.project.settings?.width || 960;
    const sh = state.project.settings?.height || 720;
    const availW = Math.max(200, wrap.clientWidth - 24);
    const availH = Math.max(160, wrap.clientHeight - 24);
    const scale = Math.min(availW / sw, availH / sh);
    canvas.style.width = `${Math.round(sw * scale)}px`;
    canvas.style.height = `${Math.round(sh * scale)}px`;
    $('camera-overlay').setAttribute('viewBox', `0 0 ${sw} ${sh}`);
  }

  function videoFilterCss(v) {
    if (!v) return '';
    const parts = [];
    const bri = 1 + (v.brightness || 0);
    const con = v.contrast ?? 1;
    const sat = v.saturation ?? 1;
    if (Math.abs(bri - 1) > 0.01) parts.push(`brightness(${bri.toFixed(2)})`);
    if (Math.abs(con - 1) > 0.01) parts.push(`contrast(${con.toFixed(2)})`);
    if (Math.abs(sat - 1) > 0.01) parts.push(`saturate(${sat.toFixed(2)})`);
    if (v.blur > 0.1) parts.push(`blur(${v.blur.toFixed(1)}px)`);
    const flt = v.filter || 'none';
    if (flt === 'bw_noir') parts.push('grayscale(1) contrast(1.22)');
    else if (flt === 'warm_sunset' || flt === 'golden_hour') parts.push('sepia(0.28) saturate(1.25)');
    else if (flt === 'cool_blue' || flt === 'winter_frost') parts.push('hue-rotate(190deg) saturate(0.85)');
    else if (flt === 'vintage_film' || flt === 'kodak_gold') parts.push('sepia(0.22) contrast(1.08)');
    else if (flt === 'cyber_neon') parts.push('saturate(1.45) contrast(1.15)');
    else if (flt === 'tokyo_night') parts.push('contrast(1.15) hue-rotate(-14deg) saturate(1.2)');
    else if (flt === 'rose_dream' || flt === 'pastel_dream') parts.push('saturate(1.1) brightness(1.06)');
    return parts.join(' ');
  }

  function renderStageFrame() {
    const p = state.project;
    if (!p) return;
    const t = state.time;
    $('lbl-time').textContent = fmtTime(t);
    $('lbl-dur').textContent = fmtTime(totalDuration());

    // Playhead visual
    const ph = $('tl-playhead');
    if (ph) ph.style.left = `${t * state.pxPerSec}px`;

    // Active Video Clip
    const activeVids = (p.videoTrack || []).filter((c) => t >= c.start && t < c.start + c.duration).sort((a, b) => (a.layer || 0) - (b.layer || 0));
    const topV = activeVids[activeVids.length - 1] || null;
    const vidEl = $('preview-video');
    if (topV) {
      if (state.currentVideoMediaId !== topV.mediaId) {
        state.currentVideoMediaId = topV.mediaId;
        vidEl.src = `/api/media/${encodeURIComponent(topV.mediaId)}`;
        vidEl.load();
      }
      vidEl.style.opacity = '1';
      vidEl.style.filter = videoFilterCss(topV);
      const srcT = topV.freeze
        ? (topV.inPoint || 0)
        : topV.reverse
          ? Math.max(0, (topV.inPoint || 0) + (topV.duration - (t - topV.start)) * (topV.speed || 1))
          : Math.max(0, (topV.inPoint || 0) + (t - topV.start) * (topV.speed || 1));
      vidEl.dataset.targetTime = String(srcT);
      if (!state.playing || Math.abs((vidEl.currentTime || 0) - srcT) > 0.22) {
        try {
          if (vidEl.readyState >= 1) vidEl.currentTime = Math.max(0.01, srcT);
        } catch (_) {}
      }
      vidEl.playbackRate = clamp(topV.speed || 1, 0.25, 3);
      if (state.playing && !topV.freeze && !topV.reverse) {
        if (vidEl.paused) vidEl.play().catch(() => {});
      } else if (!vidEl.paused) {
        vidEl.pause();
      }
      const vig = clamp(topV.vignette || 0, 0, 1.5);
      $('video-vignette').style.background = vig > 0.02
        ? `radial-gradient(circle, transparent 42%, rgba(0,0,0,${(vig * 0.55).toFixed(2)}) 100%)`
        : 'none';
    } else {
      vidEl.style.opacity = '0';
      if (!vidEl.paused) vidEl.pause();
      $('video-vignette').style.background = 'none';
    }

    // 2.5D Camera Transform (Video layer vs Lyrics layer Parallax — matches Rust src/media.rs!)
    const cam = evalCameraAt(t);
    const canvasEl = $('stage-canvas');
    const sw = p.settings?.width || 960;
    const sh = p.settings?.height || 720;
    const refH = Math.min(720, sh);
    const cssScale = (canvasEl.clientHeight || 400) / Math.max(1, refH);

    $('cam-status-chip').classList.toggle('hidden', !cam.active);
    if (cam.active) {
      const vDepth = 1.0 - 0.22 * cam.parallaxDepth;
      const tDepth = 1.0 + 0.35 * cam.parallaxDepth;
      const vScale = Math.max(0.25, 1.0 + (cam.zoom - 1.0) * vDepth);
      const tScale = Math.max(0.25, 1.0 + (cam.zoom - 1.0) * tDepth);
      const vRot = -cam.rotation * clamp(vDepth, 0.45, 1.45);
      const tRot = -cam.rotation * clamp(tDepth, 0.45, 1.45);
      const flip = topV?.flipH ? ' scaleX(-1)' : '';
      $('layer-video').style.transform = `scale(${vScale.toFixed(4)}) rotate(${vRot.toFixed(2)}deg) translate(${(-cam.x * vDepth * cssScale).toFixed(1)}px, ${(-cam.y * vDepth * cssScale).toFixed(1)}px)${flip}`;
      $('layer-lyrics').style.transform = `scale(${tScale.toFixed(4)}) rotate(${tRot.toFixed(2)}deg) translate(${(-cam.x * tDepth * cssScale).toFixed(1)}px, ${(-cam.y * tDepth * cssScale).toFixed(1)}px)`;
    } else {
      const flip = topV?.flipH ? 'scaleX(-1)' : 'none';
      $('layer-video').style.transform = flip;
      $('layer-lyrics').style.transform = 'none';
    }

    // Lyrics Overlay Rendering
    const lyrBox = $('layer-lyrics');
    const activeCues = (p.lyricsTrack || []).filter((c) => t >= c.start && t < c.start + c.duration).sort((a, b) => (a.layer || 0) - (b.layer || 0));
    lyrBox.innerHTML = activeCues.map((cue) => {
      const rel = t - cue.start;
      const sel = state.selected?.track === 'lyrics' && state.selected?.id === cue.id;
      const yPx = (cue.yOffset || 0) * cssScale;
      const spacingPx = ((cue.spacing ?? cue.baseSize * 0.32) || 12) * cssScale;
      const visTokens = (cue.tokens || []).filter((tk) => rel >= (tk.appearOffset || 0));
      const htmlToks = visTokens.map((tk) => {
        const fid = tk.font || cue.baseFont || 'sans';
        const fsize = (tk.size || cue.baseSize || 42) * cssScale;
        const col = tk.color || '#ffffff';
        const gr = (tk.glowRadius ?? 0) * cssScale;
        const gcol = tk.glowColor || col;
        const txt = tk.uppercase ? (tk.text || '').toUpperCase() : (tk.text || '');
        const dy = (tk.dy || 0) * cssScale;
        const shadow = gr > 0.5 ? `0 0 ${gr.toFixed(1)}px ${gcol}, 0 2px 6px rgba(0,0,0,0.65)` : '0 2px 5px rgba(0,0,0,0.6)';
        return `<span class="tok" style="font-family:${cssFont(fid)};font-size:${fsize.toFixed(1)}px;color:${col};font-weight:${tk.bold ? 700 : 400};font-style:${tk.italic ? 'italic' : 'normal'};text-shadow:${shadow};transform:translateY(${dy.toFixed(1)}px)">${esc(txt)}</span>`;
      }).join(`<span style="display:inline-block;width:${spacingPx.toFixed(1)}px"></span>`);
      return `<div class="lyric-cue-box ${sel ? 'selected' : ''}" data-stage-cue="${esc(cue.id)}" style="transform:translate(-50%, calc(-50% + ${yPx.toFixed(1)}px))">${htmlToks}</div>`;
    }).join('');

    // Wire direct drag of lyrics in CapCut mode
    lyrBox.querySelectorAll('[data-stage-cue]').forEach((el) => {
      el.onpointerdown = (ev) => {
        if (state.mode === 'alight') return; // In Alight Motion mode, stage drag moves Camera!
        ev.stopPropagation();
        const id = el.dataset.stageCue;
        selectItem('lyrics', id);
        const cue = getSelectedItem('lyrics');
        if (!cue) return;
        const startY = ev.clientY;
        const origY = cue.yOffset || 0;
        const onMove = (mv) => {
          let ny = origY + (mv.clientY - startY) / Math.max(0.2, cssScale);
          if (Math.abs(ny) < 10) { ny = 0; $('guide-h').classList.remove('hidden'); }
          else $('guide-h').classList.add('hidden');
          cue.yOffset = Math.round(ny);
          renderStageFrame();
        };
        const onUp = () => {
          $('guide-h').classList.add('hidden');
          window.removeEventListener('pointermove', onMove);
          window.removeEventListener('pointerup', onUp);
          scheduleSave(true);
          renderInspector();
        };
        window.addEventListener('pointermove', onMove);
        window.addEventListener('pointerup', onUp);
      };
    });

    // Alight Motion Interactive Camera Overlay (Viewfinder + Motion Path)
    if (state.mode === 'alight') {
      $('hud-cam-readout').textContent = `X: ${Math.round(cam.x)} · Y: ${Math.round(cam.y)} · Zoom: ${cam.zoom.toFixed(2)}× · Xoay: ${cam.rotation.toFixed(1)}°`;
      const kfs = [...ensureCamera().keyframes].sort((a, b) => a.time - b.time);
      const cx = sw * 0.5, cy = sh * 0.5;
      let pathHtml = '';
      if (kfs.length >= 2) {
        const pts = [];
        const tMin = kfs[0].time, tMax = kfs[kfs.length - 1].time;
        for (let i = 0; i <= 40; i++) {
          const st = tMin + (tMax - tMin) * (i / 40);
          const sc = evalCameraAt(st);
          pts.push(`${(cx + sc.x).toFixed(1)},${(cy + sc.y).toFixed(1)}`);
        }
        pathHtml += `<polyline points="${pts.join(' ')}" fill="none" stroke="#22d3ee" stroke-width="2.5" stroke-dasharray="6 4" stroke-opacity="0.85"/>`;
      }
      for (const k of kfs) {
        pathHtml += `<circle cx="${(cx + k.x).toFixed(1)}" cy="${(cy + k.y).toFixed(1)}" r="6" fill="#f59e0b" stroke="#081014" stroke-width="2"/>`;
      }
      $('cam-motion-path').innerHTML = pathHtml;
      const vw = sw / Math.max(0.35, cam.zoom);
      const vh = sh / Math.max(0.35, cam.zoom);
      const vx = cx + cam.x - vw * 0.5;
      const vy = cy + cam.y - vh * 0.5;
      $('cam-viewfinder').innerHTML = `
        <g transform="rotate(${cam.rotation.toFixed(2)} ${(cx + cam.x).toFixed(1)} ${(cy + cam.y).toFixed(1)})">
          <rect x="${vx.toFixed(1)}" y="${vy.toFixed(1)}" width="${vw.toFixed(1)}" height="${vh.toFixed(1)}" fill="none" stroke="#10b981" stroke-width="2.5" stroke-dasharray="10 6"/>
          <line x1="${(cx + cam.x - 14).toFixed(1)}" y1="${(cy + cam.y).toFixed(1)}" x2="${(cx + cam.x + 14).toFixed(1)}" y2="${(cy + cam.y).toFixed(1)}" stroke="#10b981" stroke-width="2"/>
          <line x1="${(cx + cam.x).toFixed(1)}" y1="${(cy + cam.y - 14).toFixed(1)}" x2="${(cx + cam.x).toFixed(1)}" y2="${(cy + cam.y + 14).toFixed(1)}" stroke="#10b981" stroke-width="2"/>
        </g>
      `;
    }
  }

  async function refreshRustFrame() {
    if (!state.rustExactMode) return;
    $('layer-video').classList.add('hidden');
    $('layer-lyrics').classList.add('hidden');
    const img = $('rust-exact-img');
    img.src = `/api/frame?t=${state.time.toFixed(3)}&preview=1&rev=${Date.now()}`;
    img.classList.remove('hidden');
  }

  function exitRustExactMode() {
    state.rustExactMode = false;
    $('rust-exact-img').classList.add('hidden');
    $('layer-video').classList.remove('hidden');
    $('layer-lyrics').classList.remove('hidden');
    $('btn-rust-frame').classList.remove('active');
  }

  // --- PLAYBACK & MASTER AUDIO SYNC ---
  function syncAudioPlayback() {
    const p = state.project;
    const audEl = $('preview-audio');
    if (!p || !audEl) return;
    const clip = (p.audioTrack || []).find((a) => state.time >= a.start && state.time < a.start + a.duration);
    if (!clip) {
      if (!audEl.paused) audEl.pause();
      return;
    }
    if (state.currentAudioMediaId !== clip.mediaId) {
      state.currentAudioMediaId = clip.mediaId;
      audEl.src = `/api/media/${encodeURIComponent(clip.mediaId)}`;
    }
    const target = Math.max(0, (clip.inPoint || 0) + (state.time - clip.start));
    audEl.volume = clamp(($('rng-volume')?.value ?? 0.9) * (clip.volume ?? 1), 0, 1);
    if (state.playing) {
      if (Math.abs((audEl.currentTime || 0) - target) > 0.18) {
        try { if (audEl.readyState >= 1) audEl.currentTime = target; } catch (_) {}
      }
      if (audEl.paused) audEl.play().catch(() => {});
    } else if (!audEl.paused) {
      audEl.pause();
    }
  }

  function setPlaying(play) {
    state.playing = play;
    $('icon-play').classList.toggle('hidden', play);
    $('icon-pause').classList.toggle('hidden', !play);
    if (play) {
      if (state.rustExactMode) exitRustExactMode();
      state.lastFrameTs = performance.now();
      syncAudioPlayback();
      const tick = (now) => {
        if (!state.playing) return;
        const dt = Math.min(0.1, (now - state.lastFrameTs) / 1000);
        state.lastFrameTs = now;
        state.time += dt;
        const dur = totalDuration();
        if (state.time >= dur) {
          state.time = 0;
          setPlaying(false);
          renderStageFrame();
          return;
        }
        syncAudioPlayback();
        renderStageFrame();
        state.rafId = requestAnimationFrame(tick);
      };
      state.rafId = requestAnimationFrame(tick);
    } else {
      cancelAnimationFrame(state.rafId);
      syncAudioPlayback();
      renderStageFrame();
    }
  }

  function seekTo(sec) {
    state.time = Math.round(clamp(sec, 0, totalDuration()) * 1000) / 1000;
    syncAudioPlayback();
    renderStageFrame();
    if (state.rustExactMode) refreshRustFrame();
  }

  // --- TIMELINE RENDERING & DRAG INTERACTION ---
  function renderTimeline() {
    const p = state.project;
    if (!p) return;
    const dur = Math.max(totalDuration() + 4, 15);
    const px = state.pxPerSec;
    const totalW = Math.ceil(dur * px);
    $('tl-canvas').style.width = `${totalW}px`;

    // Ruler + Beat Markers
    const step = px >= 120 ? 1 : px >= 65 ? 2 : 5;
    let rHtml = '';
    for (let s = 0; s <= dur; s += step) {
      rHtml += `<div class="tl-tick" style="left:${s * px}px">${fmtTime(s).slice(0, 5)}</div>`;
    }
    for (const m of p.markers || []) {
      rHtml += `<div class="tl-marker" style="left:${m * px}px" title="Beat @ ${m.toFixed(2)}s"></div>`;
    }
    $('tl-ruler').innerHTML = rHtml;

    const cam = ensureCamera();
    const showCamLane = state.mode === 'alight' || cam.enabled || cam.keyframes.length > 0;
    const lyrLayers = Math.max(1, ...(p.lyricsTrack || []).map((c) => (c.layer || 0) + 1));
    const vidLayers = Math.max(1, ...(p.videoTrack || []).map((c) => (c.layer || 0) + 1));

    const hdrs = [];
    const lanes = [];

    if (showCamLane) {
      hdrs.push(`<div class="tl-lane-hdr cam"><span>CAM 2.5D</span><span>${cam.keyframes.length}</span></div>`);
      const kfs = [...cam.keyframes].sort((a, b) => a.time - b.time);
      let bar = '';
      if (kfs.length >= 2) {
        const x0 = kfs[0].time * px;
        const x1 = kfs[kfs.length - 1].time * px;
        bar = `<div class="tl-cam-bar" style="left:${x0}px;width:${Math.max(4, x1 - x0)}px"></div>`;
      }
      const kHtml = kfs.map((k, idx) => `
        <div class="tl-cam-kf ${state.selectedCamKfIdx === idx ? 'selected' : ''}" data-ckf-drag="${idx}" style="left:${k.time * px}px" title="Camera @ ${k.time.toFixed(2)}s · Zoom ${(k.z ?? 1).toFixed(2)}×"></div>
      `).join('');
      lanes.push(`<div class="tl-lane cam" id="tl-lane-cam">${bar}${kHtml}</div>`);
    }

    for (let l = lyrLayers - 1; l >= 0; l--) {
      hdrs.push(`<div class="tl-lane-hdr lyr"><span>Lời T${l + 1}</span></div>`);
      const clips = (p.lyricsTrack || []).filter((c) => (c.layer || 0) === l);
      lanes.push(`<div class="tl-lane" data-track="lyrics" data-layer="${l}">
        ${clips.map((c) => {
          const sel = state.selected?.track === 'lyrics' && state.selected?.id === c.id;
          return `<div class="tl-clip lyr ${sel ? 'selected' : ''}" data-cid="${esc(c.id)}" data-ctrack="lyrics" style="left:${c.start * px}px;width:${Math.max(18, c.duration * px)}px">
            <span class="trim-l" data-trim="l"></span>${esc(c.label || 'Lời')}<span class="trim-r" data-trim="r"></span>
          </div>`;
        }).join('')}
      </div>`);
    }

    for (let l = vidLayers - 1; l >= 0; l--) {
      hdrs.push(`<div class="tl-lane-hdr vid"><span>Video V${l + 1}</span></div>`);
      const clips = (p.videoTrack || []).filter((c) => (c.layer || 0) === l);
      lanes.push(`<div class="tl-lane" data-track="video" data-layer="${l}">
        ${clips.map((c) => {
          const sel = state.selected?.track === 'video' && state.selected?.id === c.id;
          return `<div class="tl-clip vid ${sel ? 'selected' : ''}" data-cid="${esc(c.id)}" data-ctrack="video" style="left:${c.start * px}px;width:${Math.max(18, c.duration * px)}px">
            <span class="trim-l" data-trim="l"></span>${esc(c.label || 'Video')}<span class="trim-r" data-trim="r"></span>
          </div>`;
        }).join('')}
      </div>`);
    }

    hdrs.push(`<div class="tl-lane-hdr aud"><span>Nhạc A1</span></div>`);
    lanes.push(`<div class="tl-lane" data-track="audio" data-layer="0">
      ${(p.audioTrack || []).map((c) => {
        const sel = state.selected?.track === 'audio' && state.selected?.id === c.id;
        const wf = state.waveforms[c.mediaId];
        if (!wf) fetchWaveform(c.mediaId);
        const wHtml = wf ? `<div class="tl-wave">${wf.slice(0, 90).map((v) => `<i style="height:${Math.round(v * 100)}%"></i>`).join('')}</div>` : '';
        return `<div class="tl-clip aud ${sel ? 'selected' : ''}" data-cid="${esc(c.id)}" data-ctrack="audio" style="left:${c.start * px}px;width:${Math.max(18, c.duration * px)}px">
          ${wHtml}<span class="trim-l" data-trim="l"></span><span style="position:relative;z-index:1">${esc(c.label || 'Âm thanh')}</span><span class="trim-r" data-trim="r"></span>
        </div>`;
      }).join('')}
    </div>`);

    $('tl-headers').innerHTML = hdrs.join('');
    $('tl-lanes').innerHTML = lanes.join('');
    $('tl-playhead').style.left = `${state.time * px}px`;

    // Wire clip drag & trim
    $('tl-lanes').querySelectorAll('.tl-clip').forEach((el) => {
      el.onpointerdown = (ev) => {
        ev.stopPropagation();
        const track = el.dataset.ctrack;
        const id = el.dataset.cid;
        selectItem(track, id);
        const item = getSelectedItem(track);
        if (!item) return;
        const trim = ev.target.dataset.trim || null;
        const startX = ev.clientX;
        const origStart = item.start;
        const origDur = item.duration;
        const origIn = item.inPoint || 0;
        const onMove = (mv) => {
          const dt = (mv.clientX - startX) / state.pxPerSec;
          if (trim === 'r') {
            item.duration = Math.max(0.15, Math.round((origDur + dt) * 100) / 100);
          } else if (trim === 'l') {
            const ns = Math.max(0, origStart + dt);
            const delta = ns - origStart;
            if (origDur - delta >= 0.15) {
              item.start = Math.round(ns * 100) / 100;
              item.duration = Math.round((origDur - delta) * 100) / 100;
              if (item.inPoint !== undefined) item.inPoint = Math.max(0, Math.round((origIn + delta) * 100) / 100);
            }
          } else {
            let ns = Math.max(0, origStart + dt);
            if (state.snap) ns = snapTime(ns, id);
            item.start = Math.round(ns * 100) / 100;
          }
          renderTimeline();
          renderStageFrame();
        };
        const onUp = () => {
          window.removeEventListener('pointermove', onMove);
          window.removeEventListener('pointerup', onUp);
          scheduleSave(true);
          renderInspector();
        };
        window.addEventListener('pointermove', onMove);
        window.addEventListener('pointerup', onUp);
      };
    });

    // Wire Camera Keyframe diamond drag on CAM lane!
    $('tl-lanes').querySelectorAll('[data-ckf-drag]').forEach((el) => {
      el.onpointerdown = (ev) => {
        ev.stopPropagation();
        const idx = Number(el.dataset.ckfDrag);
        const camObj = ensureCamera();
        camObj.keyframes.sort((a, b) => a.time - b.time);
        const kf = camObj.keyframes[idx];
        if (!kf) return;
        state.selectedCamKfIdx = idx;
        seekTo(kf.time);
        renderInspector();
        const startX = ev.clientX;
        const origT = kf.time;
        const onMove = (mv) => {
          let nt = Math.max(0, origT + (mv.clientX - startX) / state.pxPerSec);
          if (state.snap) nt = snapTime(nt, '');
          kf.time = Math.round(nt * 100) / 100;
          state.time = kf.time;
          renderTimeline();
          renderStageFrame();
        };
        const onUp = () => {
          camObj.keyframes.sort((a, b) => a.time - b.time);
          window.removeEventListener('pointermove', onMove);
          window.removeEventListener('pointerup', onUp);
          scheduleSave(true);
          renderTimeline();
          renderInspector();
        };
        window.addEventListener('pointermove', onMove);
        window.addEventListener('pointerup', onUp);
      };
    });
  }

  function snapTime(t, skipId) {
    const pts = [0, state.time, ...(state.project?.markers || [])];
    for (const arr of [state.project?.lyricsTrack || [], state.project?.videoTrack || [], state.project?.audioTrack || []]) {
      for (const c of arr) {
        if (c.id === skipId) continue;
        pts.push(c.start, c.start + c.duration);
      }
    }
    const tol = 10 / state.pxPerSec;
    for (const p of pts) {
      if (Math.abs(t - p) <= tol) return p;
    }
    return t;
  }

  async function fetchWaveform(mediaId) {
    if (!mediaId || state.waveforms[mediaId]) return;
    state.waveforms[mediaId] = [];
    try {
      const res = await api('GET', `/api/waveform/${encodeURIComponent(mediaId)}`);
      if (res.ok && Array.isArray(res.peaks)) {
        state.waveforms[mediaId] = res.peaks;
        renderTimeline();
      }
    } catch (_) {}
  }

  // --- SELECTION & EDIT ACTIONS ---
  function selectItem(track, id) {
    state.selected = { track, id };
    if (state.mode === 'capcut' && state.inspTab === 'camera') state.inspTab = 'basic';
    renderTimeline();
    renderInspector();
    renderStageFrame();
  }

  function getSelectedItem(track) {
    const p = state.project;
    if (!p || !state.selected || state.selected.track !== track) return null;
    const arr = track === 'lyrics' ? p.lyricsTrack : track === 'video' ? p.videoTrack : p.audioTrack;
    return (arr || []).find((x) => x.id === state.selected.id) || null;
  }

  function getActiveOrSelectedVideo() {
    const sel = getSelectedItem('video');
    if (sel) return sel;
    return (state.project?.videoTrack || []).find((v) => state.time >= v.start && state.time < v.start + v.duration) || state.project?.videoTrack?.[0] || null;
  }

  function getActiveLyric() {
    return (state.project?.lyricsTrack || []).find((c) => state.time >= c.start && state.time < c.start + c.duration) || state.project?.lyricsTrack?.[0] || null;
  }

  function applyFontToSelectedLyric(fontId) {
    const cue = getSelectedItem('lyrics') || getActiveLyric();
    if (!cue) return showToast('Hãy chọn 1 câu lời trên timeline');
    cue.baseFont = fontId;
    for (const tk of cue.tokens || []) tk.font = fontId;
    loadFontFace(fontId);
    scheduleSave(true);
    renderLeftPanel();
    renderStageFrame();
    showToast('Đã đổi font chữ');
  }

  async function addMediaToTimeline(mediaId, kind) {
    const action = kind === 'audio' ? 'add_audio_clip' : 'add_video_clip';
    const res = await api('POST', '/api/action', { action, payload: { mediaId } });
    if (res.ok) {
      await reloadProject();
      showToast(kind === 'audio' ? 'Đã thêm nhạc vào A1' : 'Đã thêm video vào V1');
    }
  }

  function addNewLyricAtPlayhead() {
    const id = `l_${Date.now().toString(16)}`;
    state.project.lyricsTrack.push({
      id, label: 'Câu lời mới', start: Math.round(state.time * 100) / 100, duration: 2.4,
      mode: 'line', baseFont: 'sans', baseSize: 42, yOffset: 0, blackout: 0,
      animIn: 'fade', animOut: 'fade', animLoop: 'none', animInDur: 0.3, animOutDur: 0.25,
      plateOpacity: 0, plateColor: '#000000', plateRadius: 10, layer: 0, keyframes: [],
      tokens: [{ text: 'Câu lời mới', appearOffset: 0, color: '#ffffff', glowRadius: 0 }],
    });
    selectItem('lyrics', id);
    scheduleSave(true);
    showToast('Đã thêm câu lời mới');
  }

  async function splitSelected() {
    if (!state.selected) return showToast('Hãy chọn đoạn cần tách trên timeline');
    await syncProjectNow(false);
    const res = await api('POST', '/api/action', { action: 'split_item', payload: { id: state.selected.id, atTime: state.time } });
    if (res.ok) { await reloadProject(); showToast(`Đã tách tại ${state.time.toFixed(2)}s`); }
    else showToast(res.error || 'Đầu phát phải nằm bên trong đoạn');
  }

  async function duplicateSelected() {
    if (!state.selected) return showToast('Hãy chọn đoạn cần nhân đôi');
    await syncProjectNow(false);
    const res = await api('POST', '/api/action', { action: 'duplicate_item', payload: { id: state.selected.id } });
    if (res.ok) { await reloadProject(); showToast('Đã nhân đôi đoạn'); }
  }

  async function deleteSelected() {
    if (!state.selected) return showToast('Chưa chọn đoạn nào');
    await syncProjectNow(false);
    const res = await api('POST', '/api/action', { action: 'delete_item', payload: { id: state.selected.id } });
    if (res.ok) { state.selected = null; await reloadProject(); showToast('Đã xóa đoạn'); }
  }

  async function importMediaDialog() {
    const res = await api('POST', '/api/dialog/import-media', {});
    if (res.ok && res.project) { state.project = res.project; renderAll(); showToast(`Đã nhập ${res.added || 1} tệp media`); }
  }

  async function importSrtDialog() {
    const res = await api('POST', '/api/dialog/import-srt', {});
    if (res.ok && res.project) { state.project = res.project; renderAll(); showToast(`Đã nhập ${res.count || 0} dòng phụ đề`); }
  }

  async function exportSrtDialog() {
    await syncProjectNow(false);
    const res = await api('POST', '/api/dialog/export-srt', {});
    if (res.ok) showToast('Đã xuất tệp SRT thành công');
  }

  // --- EXPORT MODAL ---
  let exportPoll = null;
  async function openExportModal() {
    await syncProjectNow(false);
    const drv = await api('GET', '/api/drives');
    if (drv.ok) {
      state.drives = drv.drives || [];
      state.exportsDir = drv.exportsDir || '';
    }
    $('exp-name').value = slugifyVi(state.project?.name || 'VibeCut_Studio');
    $('exp-dir').value = state.exportsDir;
    $('exp-drives').innerHTML = state.drives.map((d) => {
      const target = `${d}VibeCut_Exports`;
      const active = state.exportsDir.toUpperCase().startsWith(d.toUpperCase());
      return `<button class="chip ${active ? 'active' : ''}" data-drv="${esc(target)}">Ổ ${esc(d.slice(0, 2))}</button>`;
    }).join('');
    $('exp-drives').querySelectorAll('[data-drv]').forEach((b) => {
      b.onclick = () => {
        state.exportsDir = b.dataset.drv;
        $('exp-dir').value = state.exportsDir;
        $('exp-drives').querySelectorAll('[data-drv]').forEach((x) => x.classList.toggle('active', x === b));
      };
    });
    $('export-modal').classList.remove('hidden');
  }

  async function startExport() {
    await syncProjectNow(false);
    const payload = {
      outputName: $('exp-name').value || 'VibeCut_Studio',
      outputDir: $('exp-dir').value || undefined,
      resolution: Number($('exp-res').value) || 1080,
      fps: Number($('exp-fps').value) || 60,
      bitrateMbps: Number($('exp-bitrate').value) || 12,
      codec: state.exportCodec,
      smartVbr: $('exp-smart-vbr').checked,
    };
    const res = await api('POST', '/api/export', payload);
    if (!res.ok) return showToast(res.error || 'Không thể bắt đầu xuất');
    $('exp-progress-box').classList.remove('hidden');
    $('exp-done-actions').classList.add('hidden');
    $('btn-start-export').disabled = true;
    clearInterval(exportPoll);
    exportPoll = setInterval(async () => {
      const st = await api('GET', '/api/export/status');
      if (!st.ok) return;
      const es = st.exportState;
      const pct = es.total > 0 ? Math.min(100, Math.round((es.progress / es.total) * 100)) : 0;
      $('exp-status-txt').textContent = es.status || 'Đang xuất...';
      $('exp-pct').textContent = `${pct}%`;
      $('exp-prog-fill').style.width = `${pct}%`;
      if (!es.running) {
        clearInterval(exportPoll);
        $('btn-start-export').disabled = false;
        if (es.lastOutput) {
          state.lastExportedPath = es.lastOutput;
          $('exp-done-actions').classList.remove('hidden');
          showToast(`Xuất xong MP4: ${es.status}`);
        } else if (es.error) {
          showToast(`Lỗi xuất: ${es.error}`);
        }
      }
    }, 350);
  }

  // --- STAGE DIRECT INTERACTION (Alight Motion Camera Drag + Mouse Wheel Zoom) ---
  function bindStageCameraInteraction() {
    const stage = $('stage-canvas');
    stage.onpointerdown = (ev) => {
      if (state.mode !== 'alight') return;
      ev.preventDefault();
      stage.classList.add('dragging');
      const startX = ev.clientX, startY = ev.clientY;
      const orig = evalCameraAt(state.time);
      const scale = (stage.clientWidth || 640) / (state.project?.settings?.width || 960);
      const onMove = (mv) => {
        // Dragging canvas right pulls scene right => camera moves left (-dx)
        const dx = (mv.clientX - startX) / Math.max(0.2, scale);
        const dy = (mv.clientY - startY) / Math.max(0.2, scale);
        upsertCameraKf({ x: orig.x - dx, y: orig.y - dy }, false);
      };
      const onUp = () => {
        stage.classList.remove('dragging');
        window.removeEventListener('pointermove', onMove);
        window.removeEventListener('pointerup', onUp);
        scheduleSave(true);
      };
      window.addEventListener('pointermove', onMove);
      window.addEventListener('pointerup', onUp);
    };

    stage.addEventListener('wheel', (ev) => {
      if (state.mode !== 'alight') return;
      ev.preventDefault();
      const dz = ev.deltaY < 0 ? 0.1 : -0.1;
      nudgeCamera(0, 0, dz, 0);
    }, { passive: false });
  }

  // --- BOOTSTRAP & GLOBAL EVENTS ---
  async function reloadProject() {
    const res = await api('GET', '/api/project');
    if (res.ok && res.project) {
      state.project = res.project;
      if (res.revision) state.revision = res.revision;
      if (res.project.editorMode === 'alight' || res.project.editorMode === 'capcut') {
        state.mode = res.project.editorMode;
      }
      renderAll();
    }
  }

  function renderAll() {
    const p = state.project;
    if (!p) return;
    $('lbl-proj-meta').textContent = `${p.settings.width}×${p.settings.height} · ${p.settings.fps}fps`;
    $('sel-aspect').value = p.settings.aspect || '4:3';
    // Preload fonts used by lyrics
    for (const c of p.lyricsTrack || []) {
      loadFontFace(c.baseFont);
      for (const tk of c.tokens || []) if (tk.font) loadFontFace(tk.font);
    }
    setMode(state.mode, false);
    layoutStageCanvas();
  }

  function bindGlobalEvents() {
    $('mode-capcut').onclick = () => setMode('capcut', true);
    $('mode-alight').onclick = () => setMode('alight', true);
    $('btn-mode-gallery').onclick = () => $('mode-modal').classList.remove('hidden');
    $('btn-open-mode-modal').onclick = () => $('mode-modal').classList.remove('hidden');
    $('btn-close-mode-modal').onclick = () => $('mode-modal').classList.add('hidden');
    document.querySelectorAll('[data-pick-mode]').forEach((b) => {
      b.onclick = () => {
        setMode(b.dataset.pickMode, true);
        $('mode-modal').classList.add('hidden');
        showToast(b.dataset.pickMode === 'alight' ? 'Đã chuyển sang Alight Motion (Camera 2.5D)' : 'Đã chuyển sang CapCut Pro');
      };
    });

    $('btn-play').onclick = () => setPlaying(!state.playing);
    $('btn-to-start').onclick = () => seekTo(0);
    $('btn-prev-frame').onclick = () => seekTo(state.time - 0.1);
    $('btn-next-frame').onclick = () => seekTo(state.time + 0.1);
    $('btn-add-cam-kf-quick').onclick = () => {
      const c = evalCameraAt(state.time);
      upsertCameraKf({ x: c.x, y: c.y, z: c.zoom, rotation: c.rotation }, true);
      showToast(`Đã đặt mốc Camera @ ${state.time.toFixed(2)}s`);
    };

    $('btn-undo').onclick = async () => { const r = await api('POST', '/api/undo', {}); if (r.ok && r.project) { state.project = r.project; renderAll(); showToast('Hoàn tác'); } };
    $('btn-redo').onclick = async () => { const r = await api('POST', '/api/redo', {}); if (r.ok && r.project) { state.project = r.project; renderAll(); showToast('Làm lại'); } };

    $('sel-project').onchange = async (e) => {
      const r = await api('POST', '/api/project/load', { id: e.target.value });
      if (r.ok && r.project) { state.project = r.project; state.time = 0; state.selected = null; renderAll(); showToast(`Đã mở: ${r.project.name}`); }
    };

    $('sel-aspect').onchange = (e) => {
      const map = { '4:3': [960, 720], '16:9': [1280, 720], '9:16': [720, 1280], '1:1': [720, 720] };
      const [w, h] = map[e.target.value] || [960, 720];
      state.project.settings.aspect = e.target.value;
      state.project.settings.width = w;
      state.project.settings.height = h;
      $('lbl-proj-meta').textContent = `${w}×${h} · ${state.project.settings.fps}fps`;
      layoutStageCanvas();
      scheduleSave(true);
      renderStageFrame();
    };

    $('btn-rust-frame').onclick = async () => {
      if (state.rustExactMode) {
        exitRustExactMode();
      } else {
        setPlaying(false);
        state.rustExactMode = true;
        $('btn-rust-frame').classList.add('active');
        await syncProjectNow(false, true);
        refreshRustFrame();
      }
    };

    $('btn-fullscreen').onclick = () => {
      if (!document.fullscreenElement) $('stage-viewport-wrap').requestFullscreen?.().catch(() => {});
      else document.exitFullscreen?.();
    };

    // Ruler scrub
    $('tl-ruler').onpointerdown = (ev) => {
      const rect = $('tl-ruler').getBoundingClientRect();
      const upd = (e) => seekTo((e.clientX - rect.left) / state.pxPerSec);
      upd(ev);
      const onUp = () => { window.removeEventListener('pointermove', upd); window.removeEventListener('pointerup', onUp); };
      window.addEventListener('pointermove', upd);
      window.addEventListener('pointerup', onUp);
    };

    $('btn-tl-split').onclick = splitSelected;
    $('btn-tl-dup').onclick = duplicateSelected;
    $('btn-tl-del').onclick = deleteSelected;
    $('btn-tl-add-text').onclick = addNewLyricAtPlayhead;
    $('btn-tl-marker').onclick = () => {
      state.project.markers = state.project.markers || [];
      state.project.markers.push(Math.round(state.time * 100) / 100);
      state.project.markers.sort((a, b) => a - b);
      scheduleSave(true);
      renderTimeline();
      showToast(`Đã đặt mốc Beat @ ${state.time.toFixed(2)}s`);
    };
    $('btn-tl-beats').onclick = async () => {
      showToast('Đang phân tích nhịp Beat từ âm thanh...');
      const r = await api('POST', '/api/beats/detect', {});
      if (r.ok && r.project) { state.project = r.project; renderTimeline(); renderLeftPanel(); showToast(`Đã bắt được ${r.count} nhịp Beat!`); }
      else showToast(r.error || 'Chưa có nhạc nền để bắt Beat');
    };
    $('btn-tl-snap').onclick = () => { state.snap = !state.snap; $('btn-tl-snap').classList.toggle('active', state.snap); };
    $('rng-tl-zoom').oninput = (e) => { state.pxPerSec = Number(e.target.value); renderTimeline(); };
    $('btn-zoom-out').onclick = () => { state.pxPerSec = clamp(state.pxPerSec - 20, 36, 220); $('rng-tl-zoom').value = state.pxPerSec; renderTimeline(); };
    $('btn-zoom-in').onclick = () => { state.pxPerSec = clamp(state.pxPerSec + 20, 36, 220); $('rng-tl-zoom').value = state.pxPerSec; renderTimeline(); };

    // Export modal controls
    $('btn-open-export').onclick = openExportModal;
    $('btn-close-export').onclick = () => $('export-modal').classList.add('hidden');
    $('btn-cancel-export').onclick = () => $('export-modal').classList.add('hidden');
    $('btn-start-export').onclick = startExport;
    $('btn-pick-dir').onclick = async () => {
      const r = await api('POST', '/api/dialog/pick-export-dir', {});
      if (r.ok && r.exportsDir) { state.exportsDir = r.exportsDir; $('exp-dir').value = r.exportsDir; }
    };
    $('btn-open-exported').onclick = () => api('POST', '/api/open-explorer', { path: state.lastExportedPath });

    $('exp-res').oninput = (e) => {
      const v = Number(e.target.value);
      $('lbl-exp-res').textContent = v >= 2160 ? '4K (2160p)' : v >= 1440 ? '2K (1440p)' : `${v}p`;
    };
    $('exp-fps').oninput = (e) => { $('lbl-exp-fps').textContent = `${e.target.value} fps`; };
    $('exp-bitrate').oninput = (e) => { $('lbl-exp-br').textContent = `${e.target.value} Mbps`; };
    $('res-presets').querySelectorAll('[data-res]').forEach((b) => {
      b.onclick = () => {
        $('exp-res').value = b.dataset.res;
        $('exp-res').dispatchEvent(new Event('input'));
        $('res-presets').querySelectorAll('[data-res]').forEach((x) => x.classList.toggle('active', x === b));
      };
    });
    $('fps-presets').querySelectorAll('[data-fps]').forEach((b) => {
      b.onclick = () => {
        $('exp-fps').value = b.dataset.fps;
        $('exp-fps').dispatchEvent(new Event('input'));
        $('fps-presets').querySelectorAll('[data-fps]').forEach((x) => x.classList.toggle('active', x === b));
      };
    });
    document.querySelectorAll('[data-codec]').forEach((b) => {
      b.onclick = () => {
        state.exportCodec = b.dataset.codec;
        document.querySelectorAll('[data-codec]').forEach((x) => x.classList.toggle('active', x === b));
      };
    });

    // Update button right on top bar + menu
    let updatePoll = null;
    async function triggerSelfUpdate() {
      const btn = $('btn-self-update');
      const lbl = $('lbl-update-btn');
      if (btn) btn.disabled = true;
      if (lbl) lbl.textContent = 'Đang tải...';
      showToast('Đang tải bản VibeCut.exe mới nhất từ GitHub...');
      try {
        const res = await api('POST', '/api/self-update', {});
        if (!res.ok && res.error) showToast(res.error);
      } catch (_) {}
      clearInterval(updatePoll);
      updatePoll = setInterval(async () => {
        try {
          const st = await api('GET', '/api/update/status');
          if (st.status) showToast(st.status);
          if (!st.updating) {
            clearInterval(updatePoll);
            if (btn) btn.disabled = false;
            if (lbl) lbl.textContent = 'Cập nhật';
          }
        } catch (_) {
          // Server exited to replace exe & relaunch — reconnect cleanly after restart
          clearInterval(updatePoll);
          showToast('Đang thay file VibeCut.exe & khởi động lại...');
          setTimeout(() => location.reload(), 3200);
        }
      }, 700);
    }
    $('btn-self-update').onclick = triggerSelfUpdate;

    // Menu popover
    $('btn-menu').onclick = (e) => { e.stopPropagation(); $('menu-popover').classList.toggle('hidden'); };
    window.addEventListener('click', () => $('menu-popover').classList.add('hidden'));
    $('menu-popover').querySelectorAll('[data-menu]').forEach((b) => {
      b.onclick = async () => {
        $('menu-popover').classList.add('hidden');
        const act = b.dataset.menu;
        if (act === 'new') {
          const r = await api('POST', '/api/project/new', { name: 'Dự án mới', aspect: '16:9' });
          if (r.ok) { state.project = r.project; await refreshProjectList(); renderAll(); showToast('Đã tạo dự án mới'); }
        } else if (act === 'import-media') importMediaDialog();
        else if (act === 'import-srt') importSrtDialog();
        else if (act === 'export-srt') exportSrtDialog();
        else if (act === 'mode-modal') $('mode-modal').classList.remove('hidden');
        else if (act === 'self-update') triggerSelfUpdate();
      };
    });

    // Keyboard shortcuts
    window.addEventListener('keydown', (e) => {
      if (['INPUT', 'TEXTAREA', 'SELECT'].includes(document.activeElement?.tagName)) return;
      if (e.code === 'Space') { e.preventDefault(); setPlaying(!state.playing); }
      else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') { e.preventDefault(); $('btn-undo').click(); }
      else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'y') { e.preventDefault(); $('btn-redo').click(); }
      else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'd') { e.preventDefault(); duplicateSelected(); }
      else if (e.key.toLowerCase() === 's' && !e.ctrlKey) { e.preventDefault(); splitSelected(); }
      else if (e.key.toLowerCase() === 'c' && !e.ctrlKey && state.mode === 'alight') { e.preventDefault(); $('btn-add-cam-kf-quick').click(); }
      else if (e.key.toLowerCase() === 'm') { e.preventDefault(); $('btn-tl-marker').click(); }
      else if (e.key === 'Delete') { e.preventDefault(); deleteSelected(); }
      else if (e.key === 'Home') { e.preventDefault(); seekTo(0); }
      else if (e.key === ',') { e.preventDefault(); seekTo(state.time - 0.1); }
      else if (e.key === '.') { e.preventDefault(); seekTo(state.time + 0.1); }
      else if (state.mode === 'alight' && ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'].includes(e.key)) {
        e.preventDefault();
        if (e.key === 'ArrowUp') nudgeCamera(0, -state.camStep);
        if (e.key === 'ArrowDown') nudgeCamera(0, state.camStep);
        if (e.key === 'ArrowLeft') nudgeCamera(-state.camStep, 0);
        if (e.key === 'ArrowRight') nudgeCamera(state.camStep, 0);
      }
    });

    // Force-paint the first video frame immediately once metadata loads (prevents blank frame at t=0!)
    const vidEl = $('preview-video');
    vidEl.addEventListener('loadedmetadata', () => {
      const target = parseFloat(vidEl.dataset.targetTime || '0.01');
      try { vidEl.currentTime = Math.max(0.01, target); } catch (_) {}
    });
    vidEl.addEventListener('loadeddata', () => {
      if (!state.playing) {
        const target = parseFloat(vidEl.dataset.targetTime || '0.01');
        try {
          if (Math.abs((vidEl.currentTime || 0) - target) > 0.08) vidEl.currentTime = Math.max(0.01, target);
        } catch (_) {}
      }
    });

    // Heartbeat & clean window-close lifecycle so VibeCut.exe stays alive while open and exits cleanly when closed!
    const sendPing = () => fetch('/api/ping', { method: 'POST', keepalive: true }).catch(() => {});
    sendPing();
    setInterval(sendPing, 2000);
    window.addEventListener('beforeunload', () => {
      navigator.sendBeacon?.('/api/window-closed', '{}');
    });

    window.addEventListener('resize', layoutStageCanvas);
    bindStageCameraInteraction();
  }

  async function refreshProjectList() {
    const r = await api('GET', '/api/projects');
    if (r.ok) {
      state.projects = r.projects || [];
      $('sel-project').innerHTML = state.projects.map((id) => `<option value="${esc(id)}" ${state.project?.id === id ? 'selected' : ''}>${esc(id)}</option>`).join('');
    }
  }

  async function init() {
    bindGlobalEvents();
    const [cat, proj, list] = await Promise.all([
      api('GET', '/api/catalog'),
      api('GET', '/api/project'),
      api('GET', '/api/projects'),
    ]);
    if (cat.ok) state.catalog = cat;
    if (proj.ok && proj.project) {
      state.project = proj.project;
      state.mode = proj.project.editorMode === 'alight' ? 'alight' : 'capcut';
    }
    if (list.ok) {
      state.projects = list.projects || [];
      $('sel-project').innerHTML = state.projects.map((id) => `<option value="${esc(id)}" ${state.project?.id === id ? 'selected' : ''}>${esc(id)}</option>`).join('');
    }
    renderAll();

    // Poll for MCP live co-edits every 1.2s so Antigravity edits reflect instantaneously!
    setInterval(async () => {
      if (state.playing) return;
      try {
        const st = await api('GET', '/api/export/status');
        if (st.ok && st.revision && st.revision > state.revision && !state.saveTimer) {
          state.revision = st.revision;
          await reloadProject();
        }
      } catch (_) {}
    }, 1200);
  }

  init();
})();

import {
  copyText,
  escapeHtml,
  fileToSrc,
  invoke,
  listen,
  openDialog,
  showImageLightbox,
  toast,
} from '../api.js';
import { Bridge } from '../state.js';
import { openLoraTaggerModal } from './lora_tagger_modal.js';

export function mountTaggerView(root) {
  let settings = null;
  let models = [];
  let queue = []; // { path, name, state, tagCount, rawTags, copyText, rating, ratingScore, elapsedMs, error }
  let activeIdx = -1;
  let running = false;
  let paused = false;
  let outputReqId = 0;
  let previewPath = '';

  function currentFormatKey() {
    const o = readOptions();
    return `${$('#t-model').value || ''}|${o.replaceUnderscore}|${o.trailingComma}|${o.escapeParens}`;
  }

  root.innerHTML = `
    <!-- 顶部工具条：操作按钮 + 模型选择 -->
    <div class="panel-bar">
      <button id="t-add-dir" class="btn">选择目录</button>
      <button id="t-add-files" class="btn">添加图片</button>
      <label class="check-label"><input id="t-rec" type="checkbox" checked />包含子目录</label>
      <button id="t-start" class="btn btn-primary" style="padding: 5px 18px;">开始反推</button>
      <button id="t-start-sel" class="btn">反推选中</button>
      <button id="t-pause" class="btn" disabled>暂停</button>
      <button id="t-stop" class="btn btn-danger" disabled>停止</button>
      <button id="t-lora-mode" class="btn">LoRA 打标</button>
      <span class="grow"></span>
      <select id="t-model" style="width: 225px;"></select>
      <button id="t-refresh-models" class="btn btn-sm">刷新</button>
      <button id="t-import-model" class="btn btn-sm">导入模型</button>
    </div>

    <!-- 主体三栏：队列（285px）| 预览+标签（1fr）| 参数侧栏（275px） -->
    <div style="display:grid; grid-template-columns: 285px minmax(340px, 1fr) 275px; gap: 10px; flex: 1; min-height: 0;">
      <!-- 左栏：队列 -->
      <div class="card">
        <div class="card-head">
          <span class="card-title">队列</span>
          <div class="row">
            <button id="t-remove-item" class="btn btn-sm">删除选中</button>
            <button id="t-clear-q" class="btn btn-sm">清空队列</button>
          </div>
        </div>
        <div style="padding: 6px 10px; border-bottom: 1px solid var(--line-soft);">
          <span id="t-q-stat" class="sub-text">0 张图片（可拖入文件夹或图片）</span>
        </div>
        <div id="t-list" class="card-body" style="padding: 4px;"></div>
      </div>

      <!-- 中栏：大预览 + 标签输出 -->
      <div style="display:grid; grid-template-rows: 1.3fr 1fr; gap: 10px; min-height: 0;">
        <div class="card">
          <div class="card-head">
            <span class="card-title" id="t-sel-name" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">预览</span>
            <span id="t-sel-meta" class="sub-text">点击图片可放大</span>
          </div>
          <div id="t-preview" class="preview-box grow" style="border:none; border-radius: 0 0 10px 10px; padding: 6px;">
            <div class="preview-placeholder">选中队列里的图片即可预览</div>
          </div>
        </div>

        <div class="card">
          <div class="card-head">
            <div class="row">
              <span class="card-title">标签</span>
              <span id="t-rating-badge" class="badge badge-accent" style="display:none;"></span>
            </div>
            <div class="row">
              <button id="t-copy" class="btn btn-sm">复制标签</button>
              <button id="t-send" class="btn btn-sm">发送到</button>
              <button id="t-append" class="btn btn-sm">追加到</button>
            </div>
          </div>
          <div class="card-body col" style="padding: 8px;">
            <textarea id="t-output" class="grow mono" placeholder="反推结果将显示在此处，并自动归档至 data/results.csv"></textarea>
          </div>
        </div>
      </div>

      <!-- 右栏：检测参数 + 复制格式 + 历史数据 -->
      <div class="scroll-stack" style="padding-right: 2px;">
        <div class="card">
          <div class="card-head"><span class="card-title">检测参数</span></div>
          <div class="card-body col" style="padding: 10px 12px; gap: 4px;">
            <div class="slider-row">
              <div class="row">
                <span class="field-label grow">普通标签阈值</span>
                <span id="t-thr-val" style="font-weight: 600; color: var(--accent-deep);">0.35</span>
              </div>
              <input id="t-thr" type="range" min="0.05" max="0.95" step="0.01" value="0.35" />
            </div>

            <div class="slider-row">
              <div class="row">
                <span class="field-label grow">角色标签阈值</span>
                <span id="t-cthr-val" style="font-weight: 600; color: var(--accent-deep);">0.85</span>
              </div>
              <input id="t-cthr" type="range" min="0.05" max="0.99" step="0.01" value="0.85" />
            </div>

            <div class="col" style="gap: 4px; margin: 4px 0 8px 0;">
              <span class="field-label">推理设备</span>
              <select id="t-device" style="width: 100%;">
                <option value="auto">自动（优先 GPU）</option>
                <option value="cuda">NVIDIA CUDA</option>
                <option value="directml">DirectML（Windows GPU）</option>
                <option value="cpu">仅 CPU</option>
              </select>
              <span class="sub-text" style="font-size: 11px;">需对应 GPU 版 onnxruntime.dll，不可用时自动回退 CPU。</span>
            </div>

            <div class="slider-row" style="margin-bottom: 2px;">
              <div class="row">
                <span class="field-label grow">CPU 推理线程</span>
                <span id="t-threads-val" style="font-weight: 600; color: var(--accent-deep);">4</span>
              </div>
              <input id="t-threads" type="range" min="1" max="16" step="1" value="4" />
              <span class="sub-text" style="font-size: 11px;">线程数 4~8 通常最稳。</span>
            </div>
          </div>
        </div>

        <div class="card">
          <div class="card-head"><span class="card-title">复制格式</span></div>
          <div class="card-body col" style="padding: 10px 12px; gap: 6px;">
            <div class="sub-text" style="font-size: 11px;">仅影响「复制标签」与「发送到 / 追加到」，不影响存档结果。</div>
            <label class="check-label"><input id="t-opt-us" type="checkbox" checked />下划线转空格</label>
            <label class="check-label"><input id="t-opt-comma" type="checkbox" />末尾加逗号</label>
            <label class="check-label"><input id="t-opt-esc" type="checkbox" checked />括号转义为 \\( \\)</label>
          </div>
        </div>

        <div class="card">
          <div class="card-head"><span class="card-title">历史数据</span></div>
          <div class="card-body col" style="padding: 10px 12px; gap: 8px;">
            <div class="sub-text" style="font-size: 11px;">结果自动保存在 data/results.csv，可随时载入或清空。</div>
            <div class="row-wrap">
              <button id="t-load-hist" class="btn btn-sm">载入历史记录</button>
              <button id="t-clear-hist" class="btn btn-sm btn-danger">清空历史数据</button>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- 底部状态栏 -->
    <div class="bottom-bar" style="padding: 8px 14px;">
      <span id="t-dot" class="status-dot"></span>
      <span id="t-status" class="sub-text" style="max-width: 420px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">就绪</span>
      <div class="progress-track"><div id="t-prog-bar" class="progress-fill"></div></div>
      <span id="t-prog-text" class="sub-text" style="min-width: 90px; text-align:right;">0 / 0</span>
    </div>
  `;

  const $ = (sel) => root.querySelector(sel);

  function syncSliderLabels() {
    $('#t-thr-val').textContent = Number($('#t-thr').value).toFixed(2);
    $('#t-cthr-val').textContent = Number($('#t-cthr').value).toFixed(2);
    $('#t-threads-val').textContent = `${$('#t-threads').value} 线程`;
  }

  function readOptions() {
    return {
      threshold: parseFloat($('#t-thr').value) || 0.35,
      characterThreshold: parseFloat($('#t-cthr').value) || 0.85,
      replaceUnderscore: $('#t-opt-us').checked,
      trailingComma: $('#t-opt-comma').checked,
      escapeParens: $('#t-opt-esc').checked,
    };
  }

  async function saveSettings() {
    if (!settings) return;
    const opt = readOptions();
    settings = {
      ...settings,
      modelName: $('#t-model').value || null,
      threshold: opt.threshold,
      characterThreshold: opt.characterThreshold,
      replaceUnderscore: opt.replaceUnderscore,
      trailingComma: opt.trailingComma,
      escapeParens: opt.escapeParens,
      device: $('#t-device').value || 'auto',
      threads: Math.max(1, Math.min(16, parseInt($('#t-threads').value || '4', 10) || 4)),
      recursive: $('#t-rec').checked,
    };
    try {
      await invoke('tagger_save_settings', { settings });
    } catch {}
  }

  async function refreshModels() {
    models = await invoke('tagger_scan_models');
    const sel = $('#t-model');
    if (!models.length) {
      sel.innerHTML = `<option value="">（models/ 目录暂无模型）</option>`;
      return;
    }
    sel.innerHTML = models
      .map((m) => `<option value="${escapeHtml(m.name)}">${escapeHtml(m.displayName)}</option>`)
      .join('');
    if (settings?.modelName && models.some((m) => m.name === settings.modelName)) {
      sel.value = settings.modelName;
    }
  }

  function updateQueueStat() {
    const done = queue.filter((x) => x.state === 'done').length;
    $('#t-q-stat').textContent = `共 ${queue.length} 张 · 已完成 ${done} 张`;
  }

  function applyRowState(row, it, idx) {
    const stateColor =
      it.state === 'done'
        ? 'var(--ok)'
        : it.state === 'failed'
        ? 'var(--danger)'
        : it.state === 'running'
        ? 'var(--accent)'
        : 'var(--muted)';
    const stateLabel =
      it.state === 'done'
        ? `${it.tagCount} 词`
        : it.state === 'failed'
        ? '失败'
        : it.state === 'running'
        ? '推理中'
        : '待处理';

    row.classList.toggle('selected', idx === activeIdx);
    const subEl = row.querySelector('[data-role="sub"]');
    if (subEl) subEl.textContent = it.rawTags ? it.rawTags.slice(0, 50) : it.error || '';
    const stEl = row.querySelector('[data-role="state"]');
    if (stEl) {
      stEl.textContent = stateLabel;
      stEl.style.color = stateColor;
    }
    const msEl = row.querySelector('[data-role="ms"]');
    if (msEl) {
      msEl.textContent = it.elapsedMs > 0 ? `${it.elapsedMs}ms` : '';
      msEl.style.display = it.elapsedMs > 0 ? '' : 'none';
    }
  }

  function renderQueue() {
    const host = $('#t-list');
    host.innerHTML = '';
    updateQueueStat();

    if (!queue.length) {
      host.innerHTML = `<div class="preview-placeholder">把图片文件夹拖到这里<br/>或点击上方「选择目录 / 添加图片」</div>`;
      return;
    }

    queue.forEach((it, idx) => {
      const row = document.createElement('div');
      row.className = 'thumb-item';
      row.dataset.idx = String(idx);
      row.innerHTML = `
        <div class="thumb-box sm">
          <img src="${escapeHtml(fileToSrc(it.path))}" loading="lazy" alt="" />
        </div>
        <div class="col grow" style="gap: 2px; min-width: 0;">
          <div style="font-size: 12.5px; font-weight: 600; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">${escapeHtml(it.name)}</div>
          <div data-role="sub" class="sub-text" style="font-size: 11px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;"></div>
        </div>
        <div style="text-align:right; flex-shrink:0;">
          <div data-role="state" style="font-size: 11.5px; font-weight: 600;"></div>
          <div data-role="ms" class="sub-text" style="font-size: 10.5px;"></div>
        </div>
      `;
      applyRowState(row, it, idx);
      row.onclick = () => selectItem(idx);
      host.appendChild(row);
    });
  }

  function updateQueueRow(idx) {
    updateQueueStat();
    const row = $('#t-list').children[idx];
    const it = queue[idx];
    if (row && it && row.dataset.idx === String(idx)) {
      applyRowState(row, it, idx);
    } else {
      renderQueue();
    }
  }

  async function refreshActiveOutput() {
    const reqId = ++outputReqId;
    const it = queue[activeIdx];
    const ratingBadge = $('#t-rating-badge');
    if (!it) {
      previewPath = '';
      $('#t-sel-name').textContent = '预览';
      $('#t-sel-meta').textContent = '点击图片可放大';
      $('#t-preview').innerHTML = `<div class="preview-placeholder">选中队列里的图片即可预览</div>`;
      $('#t-output').value = '';
      ratingBadge.style.display = 'none';
      return;
    }

    $('#t-sel-name').textContent = it.name;
    const meta = [];
    if (it.elapsedMs > 0) meta.push(`${it.elapsedMs}ms`);
    if (it.error) meta.push(`错误: ${it.error}`);
    $('#t-sel-meta').textContent = meta.length ? meta.join(' · ') : '点击图片可放大';

    if (it.rating) {
      ratingBadge.style.display = '';
      ratingBadge.textContent = it.rating;
    } else {
      ratingBadge.style.display = 'none';
    }

    if (previewPath !== it.path) {
      previewPath = it.path;
      const src = fileToSrc(it.path);
      $('#t-preview').innerHTML = `<img src="${escapeHtml(src)}" alt="预览" title="点击放大查看" />`;
      const imgEl = $('#t-preview img');
      if (imgEl) imgEl.onclick = () => showImageLightbox(src, it.name);
    }

    if (it.rawTags) {
      const fmtKey = currentFormatKey();
      if (it.copyText && it.copyTextFormatKey === fmtKey) {
        $('#t-output').value = it.copyText;
        return;
      }
      const formatted = await invoke('tagger_format_stored_tags', {
        storedText: it.rawTags,
        modelName: $('#t-model').value || null,
        options: readOptions(),
      });
      if (reqId !== outputReqId || queue[activeIdx] !== it) return;
      it.copyText = formatted;
      it.copyTextFormatKey = fmtKey;
      $('#t-output').value = formatted;
    } else {
      $('#t-output').value = it.error ? `[失败] ${it.error}` : '';
    }
  }

  function selectItem(idx) {
    const prevIdx = activeIdx;
    activeIdx = idx;
    const host = $('#t-list');
    if (prevIdx >= 0 && host.children[prevIdx]) {
      host.children[prevIdx].classList.remove('selected');
    }
    if (activeIdx >= 0 && host.children[activeIdx]) {
      host.children[activeIdx].classList.add('selected');
    }
    refreshActiveOutput();
  }

  function appendPaths(paths) {
    const existing = new Set(queue.map((x) => x.path.toLowerCase()));
    let added = 0;
    for (const p of paths) {
      if (existing.has(p.toLowerCase())) continue;
      existing.add(p.toLowerCase());
      const name = p.split(/[\\/]/).pop() || p;
      queue.push({
        path: p,
        name,
        state: 'pending',
        tagCount: 0,
        rawTags: '',
        copyText: '',
        rating: '',
        ratingScore: 0,
        elapsedMs: 0,
        error: null,
      });
      added += 1;
    }
    if (added > 0) {
      if (activeIdx < 0) activeIdx = 0;
      renderQueue();
      refreshActiveOutput();
    }
    return added;
  }

  async function handleDroppedOrPicked(paths) {
    let added = 0;
    for (const p of paths) {
      if (/\.(png|jpe?g|webp|bmp|gif|tiff?)$/i.test(p)) {
        added += appendPaths([p]);
      } else {
        const scanned = await invoke('tagger_scan_images', {
          folder: p,
          recursive: $('#t-rec').checked,
        });
        added += appendPaths(scanned);
      }
    }
    if (added > 0) {
      $('#t-status').textContent = `已添加 ${added} 张图片`;
      toast(`已添加 ${added} 张图片到反推队列`, 'ok');
    }
  }

  async function startFiles(filesToRun) {
    if (running) return;
    const modelName = $('#t-model').value;
    if (!modelName) {
      toast('请先在 models/ 目录放入 onnx + 同名 csv 模型', 'error');
      return;
    }
    if (!filesToRun.length) {
      toast('请先添加图片', 'error');
      return;
    }

    await saveSettings();
    running = true;
    paused = false;
    $('#t-dot').classList.add('busy');
    $('#t-start').disabled = true;
    $('#t-start-sel').disabled = true;
    $('#t-pause').disabled = false;
    $('#t-pause').textContent = '暂停';
    $('#t-stop').disabled = false;
    $('#t-prog-bar').style.width = '0%';
    $('#t-status').textContent = '正在加载模型并预热…';

    try {
      const res = await invoke('tagger_start', {
        files: filesToRun,
        modelName,
        threads: Math.max(1, Math.min(16, parseInt($('#t-threads').value || '4', 10) || 4)),
        device: $('#t-device').value || 'auto',
        options: readOptions(),
      });
      const providerTag = res.provider ? ` [${res.provider}]` : '';
      const msg = res.cancelled
        ? `已停止${providerTag}：成功 ${res.ok}，失败 ${res.failed}`
        : `完成${providerTag}：成功 ${res.ok}，失败 ${res.failed}（均耗时 ${res.avgInferMs}ms/张）`;
      $('#t-status').textContent = msg;
      toast(msg, res.failed > 0 ? 'error' : 'ok');
    } catch (err) {
      $('#t-status').textContent = String(err);
      toast(String(err), 'error');
    } finally {
      running = false;
      paused = false;
      $('#t-dot').classList.remove('busy');
      $('#t-start').disabled = false;
      $('#t-start-sel').disabled = false;
      $('#t-pause').disabled = true;
      $('#t-stop').disabled = true;
    }
  }

  async function loadHistory(silent = false) {
    try {
      const records = await invoke('tagger_get_history');
      if (!records.length) {
        if (!silent) toast('data/results.csv 暂无历史记录');
        return;
      }
      const byPath = new Map(queue.map((x) => [x.path.toLowerCase(), x]));
      for (const r of records) {
        const key = r.fullPath.toLowerCase();
        if (byPath.has(key)) {
          const ex = byPath.get(key);
          ex.state = 'done';
          ex.tagCount = r.tagCount;
          ex.rawTags = r.tags;
          ex.rating = r.rating;
        } else {
          const item = {
            path: r.fullPath,
            name: r.fileName,
            state: 'done',
            tagCount: r.tagCount,
            rawTags: r.tags,
            copyText: '',
            rating: r.rating,
            ratingScore: parseFloat(r.ratingScore) || 0,
            elapsedMs: 0,
            error: null,
          };
          queue.push(item);
          byPath.set(key, item);
        }
      }
      if (queue.length && activeIdx < 0) activeIdx = 0;
      renderQueue();
      await refreshActiveOutput();
      if (!silent) {
        toast(`已载入 ${records.length} 条历史记录`, 'ok');
      } else {
        $('#t-status').textContent = `已自动载入 ${records.length} 条历史记录`;
      }
    } catch (err) {
      if (!silent) toast(`载入历史记录失败：${err}`, 'error');
    }
  }

  async function init() {
    settings = await invoke('tagger_get_settings');
    $('#t-thr').value = settings.threshold ?? 0.35;
    $('#t-cthr').value = settings.characterThreshold ?? 0.85;
    $('#t-device').value = settings.device || 'auto';
    $('#t-threads').value = settings.threads ?? 4;
    $('#t-rec').checked = settings.recursive ?? true;
    $('#t-opt-us').checked = settings.replaceUnderscore ?? true;
    $('#t-opt-esc').checked = settings.escapeParens ?? true;
    $('#t-opt-comma').checked = !!settings.trailingComma;
    syncSliderLabels();
    await refreshModels();
    await loadHistory(true);
    if (!queue.length) renderQueue();
  }

  for (const id of ['#t-thr', '#t-cthr', '#t-threads']) {
    $(id).oninput = syncSliderLabels;
    $(id).onchange = saveSettings;
  }

  $('#t-device').onchange = () => saveSettings();
  $('#t-model').onchange = () => {
    saveSettings();
    refreshActiveOutput();
  };
  $('#t-rec').onchange = () => saveSettings();
  $('#t-refresh-models').onclick = refreshModels;
  $('#t-import-model').onclick = async () => {
    const guessed = await invoke('tagger_guess_model_sources');
    const dir = await openDialog({
      directory: true,
      multiple: false,
      defaultPath: guessed[0] || undefined,
      title: '选择包含 WD14 .onnx 与 .csv 的目录',
    });
    if (!dir) return;
    try {
      toast('正在复制模型文件，请稍候…');
      const count = await invoke('tagger_import_models_from', { sourceDir: dir });
      await refreshModels();
      toast(`已复制 ${count} 个模型到 models/ 目录`, 'ok');
    } catch (err) {
      toast(String(err), 'error');
    }
  };

  $('#t-add-files').onclick = async () => {
    const picked = await openDialog({
      multiple: true,
      filters: [{ name: '图片', extensions: ['png', 'jpg', 'jpeg', 'webp', 'bmp', 'gif', 'tif', 'tiff'] }],
    });
    if (!picked) return;
    const list = Array.isArray(picked) ? picked : [picked];
    const n = appendPaths(list);
    toast(`已添加 ${n} 张图片`, 'ok');
  };

  $('#t-add-dir').onclick = async () => {
    const folder = await openDialog({ directory: true, multiple: false });
    if (!folder) return;
    const scanned = await invoke('tagger_scan_images', {
      folder,
      recursive: $('#t-rec').checked,
    });
    const n = appendPaths(scanned);
    $('#t-status').textContent = `扫描到 ${scanned.length} 张，新增 ${n} 张`;
    toast(`扫描到 ${scanned.length} 张，新增 ${n} 张`, 'ok');
  };

  $('#t-load-hist').onclick = () => {
    if (running) return;
    loadHistory(false);
  };

  $('#t-clear-hist').onclick = async () => {
    if (running) return;
    await invoke('tagger_clear_history');
    queue.forEach((it) => {
      it.state = 'pending';
      it.tagCount = 0;
      it.rawTags = '';
      it.copyText = '';
      it.rating = '';
    });
    renderQueue();
    refreshActiveOutput();
    toast('已清空 data/results.csv 历史记录', 'ok');
  };

  $('#t-clear-q').onclick = () => {
    if (running) return;
    queue = [];
    activeIdx = -1;
    renderQueue();
    refreshActiveOutput();
  };

  for (const id of ['#t-opt-us', '#t-opt-esc', '#t-opt-comma']) {
    $(id).onchange = () => {
      saveSettings();
      refreshActiveOutput();
    };
  }

  $('#t-start').onclick = () => {
    const pending = queue.filter((x) => x.state !== 'done').map((x) => x.path);
    startFiles(pending.length ? pending : queue.map((x) => x.path));
  };

  $('#t-start-sel').onclick = () => {
    if (activeIdx < 0 || !queue[activeIdx]) {
      toast('请先在左侧队列选中一张图片', 'error');
      return;
    }
    startFiles([queue[activeIdx].path]);
  };

  $('#t-pause').onclick = async () => {
    if (!running) return;
    if (!paused) {
      await invoke('tagger_pause');
      paused = true;
      $('#t-pause').textContent = '继续';
      $('#t-status').textContent = '已暂停';
    } else {
      await invoke('tagger_resume');
      paused = false;
      $('#t-pause').textContent = '暂停';
    }
  };

  $('#t-stop').onclick = async () => {
    await invoke('tagger_cancel');
    toast('正在停止反推…');
  };

  $('#t-lora-mode').onclick = () => {
    if (running) {
      toast('请等待当前反推任务结束后再打开 LoRA 打标', 'error');
      return;
    }
    openLoraTaggerModal(() => ({
      modelName: $('#t-model').value || '',
      threshold: parseFloat($('#t-thr').value) || 0.35,
      characterThreshold: parseFloat($('#t-cthr').value) || 0.85,
      threads: Math.max(1, Math.min(16, parseInt($('#t-threads').value || '4', 10) || 4)),
      device: $('#t-device').value || 'auto',
    }));
  };

  $('#t-copy').onclick = async () => {
    const t = $('#t-output').value.trim();
    if (!t) return;
    await copyText(t);
    toast('已复制标签', 'ok');
  };
  $('#t-send').onclick = () => Bridge.sendToBatchQueue($('#t-output').value, '反推标签');
  $('#t-append').onclick = () => Bridge.appendToBatchQueue($('#t-output').value, '反推标签');
  $('#t-remove-item').onclick = async () => {
    if (activeIdx < 0 || !queue[activeIdx] || running) return;
    const removed = queue.splice(activeIdx, 1)[0];
    try {
      await invoke('tagger_remove_history', { path: removed.path });
    } catch {}
    activeIdx = Math.min(activeIdx, queue.length - 1);
    renderQueue();
    refreshActiveOutput();
  };

  listen('tagger:item', (e) => {
    const u = e.payload;
    const idx = queue.findIndex((x) => x.path.toLowerCase() === u.path.toLowerCase());
    const item = idx >= 0 ? queue[idx] : null;
    if (item) {
      item.state = u.state;
      if (u.state === 'done') {
        item.tagCount = u.tagCount;
        item.rawTags = u.tags;
        item.copyText = u.copyText;
        item.copyTextFormatKey = currentFormatKey();
        item.rating = u.rating;
        item.ratingScore = u.ratingScore;
        item.elapsedMs = u.elapsedMs;
        item.error = null;
      } else if (u.state === 'failed') {
        item.tagCount = 0;
        item.rawTags = '';
        item.copyText = '';
        item.copyTextFormatKey = '';
        item.rating = '';
        item.ratingScore = 0;
        item.elapsedMs = 0;
        item.error = u.error;
      }
    }
    const pct = u.totalCount > 0 ? (u.doneCount / u.totalCount) * 100 : 0;
    $('#t-prog-bar').style.width = `${pct.toFixed(1)}%`;
    $('#t-prog-text').textContent = `${u.doneCount} / ${u.totalCount}`;
    $('#t-status').textContent = u.state === 'running' ? `正在处理：${item?.name || ''}` : `进度 ${u.doneCount}/${u.totalCount}`;
    if (idx >= 0) updateQueueRow(idx);
    if (idx >= 0 && idx === activeIdx) {
      refreshActiveOutput();
    }
  });

  init();

  return {
    onDeactivated: () => saveSettings(),
    onFilesDropped: (paths) => handleDroppedOrPicked(paths),
  };
}

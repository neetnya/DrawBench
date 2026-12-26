import {
  copyText,
  escapeHtml,
  fileToSrc,
  formatBytes,
  invoke,
  openDialog,
  showImageLightbox,
  showModal,
  toast,
} from '../api.js';
import { Bridge } from '../state.js';

export function mountMetadataView(root) {
  let items = [];
  let activeIdx = -1;

  root.innerHTML = `
    <!-- 顶部文件夹工具条 -->
    <div class="panel-bar">
      <span class="field-label">文件夹</span>
      <input id="m-folder" class="grow" type="text" placeholder="选择文件夹，或直接把图片/文件夹拖进窗口" />
      <button id="m-browse" class="btn">浏览…</button>
      <button id="m-open-file" class="btn">打开图片</button>
      <button id="m-scan" class="btn btn-primary">读取全部</button>
      <button id="m-export-all-txt" class="btn" disabled title="为列表中所有含正向提示词的图片生成同名 .txt（UTF-8，覆盖写入）">批量导出 .txt</button>
      <label class="check-label"><input id="m-rec" type="checkbox" checked />包含子目录</label>
    </div>

    <!-- 主体三栏：图片列表（275px）| 预览+基本信息（340px~1fr）| 参数详情（正向/负向/参数表） -->
    <div style="display:grid; grid-template-columns: 275px minmax(310px, 0.95fr) minmax(360px, 1.15fr); gap: 10px; flex: 1; min-height: 0;">
      <!-- 左栏：图片列表 -->
      <div class="card">
        <div class="card-head">
          <span class="card-title">图片列表</span>
          <button id="m-clear" class="btn btn-sm">清空</button>
        </div>
        <div style="padding: 6px 8px; border-bottom: 1px solid var(--line-soft);">
          <input id="m-filter" type="text" style="width: 100%;" placeholder="搜索文件名 / 提示词 / 模型…" />
        </div>
        <div id="m-list" class="card-body" style="padding: 4px;"></div>
        <div class="row" style="padding: 6px 10px; border-top: 1px solid var(--line-soft);">
          <span id="m-list-info" class="sub-text grow">共 0 张</span>
        </div>
      </div>

      <!-- 中栏：大预览 + 基本信息 -->
      <div class="card">
        <div class="card-head">
          <span class="card-title">预览</span>
          <span class="sub-text">点击图片可放大</span>
        </div>
        <div class="card-body col" style="padding: 10px; gap: 10px;">
          <div id="m-preview" class="preview-box grow" style="padding: 4px;">
            <div class="preview-placeholder">左边点一张图看看<br/>或直接将图片拖到窗口</div>
          </div>
          <div id="m-basic" class="inset-box col" style="gap: 5px; flex-shrink: 0;">
            <div id="m-filename" style="font-weight: 600; word-break: break-all;">未选择图片</div>
            <div id="m-info-kv" class="info-kv"></div>
          </div>
        </div>
      </div>

      <!-- 右栏：正向 / 负向 / 生成参数表（三块各自滚动） -->
      <div style="display:grid; grid-template-rows: 1.15fr 0.78fr 1.4fr; gap: 10px; min-height: 0;">
        <div class="card">
          <div class="card-head">
            <span class="card-title">正向提示词</span>
            <div class="row">
              <button id="m-save-txt" class="btn btn-sm btn-soft" disabled title="将当前图片正向提示词保存为同名 .txt（UTF-8，覆盖写入）">保存 .txt</button>
              <button id="m-copy-pos" class="btn btn-sm">复制</button>
              <button id="m-send-pos" class="btn btn-sm">发送到</button>
              <button id="m-append-pos" class="btn btn-sm">追加到</button>
            </div>
          </div>
          <div class="card-body col" style="padding: 6px;">
            <textarea id="m-pos" class="grow mono" readonly></textarea>
          </div>
        </div>

        <div class="card">
          <div class="card-head">
            <span class="card-title">负向提示词</span>
            <div class="row">
              <button id="m-copy-neg" class="btn btn-sm">复制</button>
              <button id="m-send-neg" class="btn btn-sm">发送到</button>
              <button id="m-append-neg" class="btn btn-sm">追加到</button>
            </div>
          </div>
          <div class="card-body col" style="padding: 6px;">
            <textarea id="m-neg" class="grow mono" readonly></textarea>
          </div>
        </div>

        <div class="card">
          <div class="card-head">
            <span class="card-title">生成参数（双击行复制值）</span>
            <div class="row">
              <button id="m-import-wf" class="btn btn-sm btn-soft" style="display:none">导入工作流</button>
              <button id="m-raw-btn" class="btn btn-sm">原始元数据</button>
            </div>
          </div>
          <div class="card-body" style="padding: 0;">
            <table class="param-table">
              <thead><tr><th>项目</th><th>值</th></tr></thead>
              <tbody id="m-param-rows"></tbody>
            </table>
          </div>
        </div>
      </div>
    </div>

    <!-- 底部状态栏 -->
    <div class="bottom-bar" style="padding: 8px 14px;">
      <span id="m-status" class="sub-text grow">就绪，可选择文件夹或直接拖入图片</span>
    </div>
  `;

  const $ = (sel) => root.querySelector(sel);

  function renderList() {
    const kw = $('#m-filter').value.trim().toLowerCase();
    const host = $('#m-list');
    host.innerHTML = '';
    let shown = 0;

    items.forEach((it, idx) => {
      const p = it.parameters || {};
      const hay = `${it.fileName} ${p.model || ''} ${p.sampler || ''} ${p.positivePrompt || ''}`.toLowerCase();
      if (kw && !hay.includes(kw)) return;
      shown += 1;

      const sub = [p.source, p.model].filter(Boolean).join(' · ');
      const promptPreview = (p.positivePrompt || '').replace(/\s+/g, ' ').slice(0, 60);
      const row = document.createElement('div');
      row.className = `thumb-item ${idx === activeIdx ? 'selected' : ''}`;
      row.dataset.idx = String(idx);
      row.innerHTML = `
        <div class="thumb-box">
          <img src="${escapeHtml(fileToSrc(it.filePath, it._rev))}" loading="lazy" alt="" />
        </div>
        <div class="col grow" style="gap: 2px; min-width: 0;">
          <div style="font-weight: 600; font-size: 12.5px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
            ${escapeHtml(it.fileName)}
          </div>
          <div style="font-size: 11px; color: var(--ink-soft); overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
            ${escapeHtml(sub || '无元数据')}
          </div>
          <div class="sub-text" style="font-size: 11px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
            ${escapeHtml(promptPreview)}
          </div>
        </div>
      `;
      row.onclick = () => selectItem(idx);
      host.appendChild(row);
    });

    $('#m-list-info').textContent = `共 ${shown} / ${items.length} 张`;
    $('#m-export-all-txt').disabled = !items.some((x) => (x.parameters?.positivePrompt || '').trim());
  }

  function selectItem(idx) {
    activeIdx = idx;
    $('#m-list').querySelectorAll('.thumb-item').forEach((row) => {
      row.classList.toggle('selected', Number(row.dataset.idx) === activeIdx);
    });
    const it = items[idx];
    if (!it) {
      $('#m-preview').innerHTML = `<div class="preview-placeholder">左边点一张图看看<br/>或直接将图片拖到窗口</div>`;
      $('#m-filename').textContent = '未选择图片';
      $('#m-info-kv').innerHTML = '';
      $('#m-pos').value = '';
      $('#m-neg').value = '';
      $('#m-param-rows').innerHTML = '';
      $('#m-import-wf').style.display = 'none';
      $('#m-save-txt').disabled = true;
      return;
    }

    const p = it.parameters || {};
    const src = fileToSrc(it.filePath, it._rev);
    $('#m-preview').innerHTML = `<img src="${escapeHtml(src)}" alt="预览" title="点击放大查看" />`;
    const imgEl = $('#m-preview img');
    if (imgEl) imgEl.onclick = () => showImageLightbox(src, it.fileName);

    $('#m-filename').textContent = it.fileName;
    const dim = it.pixelWidth && it.pixelHeight ? `${it.pixelWidth} × ${it.pixelHeight}` : '—';
    $('#m-info-kv').innerHTML = `
      <span class="k">生成工具</span><span class="v" style="color: var(--accent-deep); font-weight: 600;">${escapeHtml(p.source || '未知')}</span>
      <span class="k">模型</span><span class="v">${escapeHtml(p.model || '—')}</span>
      <span class="k">尺寸</span><span class="v">${escapeHtml(dim)}</span>
      <span class="k">大小</span><span class="v">${escapeHtml(formatBytes(it.fileSize))}</span>
    `;

    $('#m-pos').value = p.positivePrompt || '';
    $('#m-neg').value = p.negativePrompt || '';
    $('#m-save-txt').disabled = !(p.positivePrompt || '').trim();
    $('#m-import-wf').style.display = p.promptJson ? '' : 'none';

    const rows = [];
    const add = (k, v) => {
      if (v !== null && v !== undefined && String(v).trim() !== '') rows.push([k, String(v)]);
    };
    add('模型', p.model);
    add('模型 Hash', p.modelHash);
    add('VAE', p.vae);
    add('采样器', p.sampler);
    add('调度器', p.scheduler);
    add('步数 Steps', p.steps);
    add('CFG', p.cfgScale);
    add('Seed', p.seed);
    if (p.width && p.height) add('生成尺寸', `${p.width}×${p.height}`);
    add('Clip Skip', p.clipSkip);
    add('Denoise', p.denoise);
    for (const [ek, ev] of Object.entries(p.extra || {})) add(ek, ev);

    const tbody = $('#m-param-rows');
    tbody.innerHTML = '';
    for (const [k, v] of rows) {
      const tr = document.createElement('tr');
      tr.title = '双击复制该项的值';
      tr.innerHTML = `<td>${escapeHtml(k)}</td><td class="selectable">${escapeHtml(v)}</td>`;
      tr.ondblclick = async () => {
        await copyText(v);
        toast(`已复制「${k}」的值`, 'ok');
      };
      tbody.appendChild(tr);
    }
  }

  async function scanFolder(folder) {
    if (!folder?.trim()) {
      toast('请先选择文件夹', 'error');
      return;
    }
    $('#m-folder').value = folder;
    $('#m-status').textContent = `正在扫描 ${folder}…`;
    try {
      const scanned = await invoke('metadata_scan_folder', {
        folder,
        recursive: $('#m-rec').checked,
      });
      const stamp = Date.now();
      items = scanned.map((x) => ({ ...x, _rev: stamp }));
      activeIdx = items.length ? 0 : -1;
      renderList();
      selectItem(activeIdx);
      $('#m-status').textContent = `扫描完成，共读取 ${items.length} 张图片`;
    } catch (err) {
      $('#m-status').textContent = `扫描失败：${err}`;
      toast(`扫描文件夹失败：${err}`, 'error');
    }
  }

  async function addFiles(paths) {
    const loaded = [];
    const stamp = Date.now();
    for (const path of paths) {
      try {
        const info = await invoke('metadata_inspect_file', { path });
        if (info.isDirectory) {
          const dirItems = await invoke('metadata_scan_folder', {
            folder: path,
            recursive: $('#m-rec').checked,
          });
          loaded.push(...dirItems.map((x) => ({ ...x, _rev: stamp })));
        } else {
          loaded.push({ ...info, _rev: stamp });
        }
      } catch {}
    }
    if (!loaded.length) {
      toast('未找到可读取的图片文件', 'error');
      return;
    }
    const indexByPath = new Map(items.map((x, i) => [x.filePath.toLowerCase(), i]));
    const nextItems = [...items];
    let firstTargetIdx = -1;
    for (const it of loaded) {
      const key = it.filePath.toLowerCase();
      if (indexByPath.has(key)) {
        const idx = indexByPath.get(key);
        nextItems[idx] = it;
        if (firstTargetIdx < 0) firstTargetIdx = idx;
      } else {
        const idx = nextItems.length;
        indexByPath.set(key, idx);
        nextItems.push(it);
        if (firstTargetIdx < 0) firstTargetIdx = idx;
      }
    }
    items = nextItems;
    renderList();
    if (firstTargetIdx >= 0) {
      selectItem(firstTargetIdx);
    }
    $('#m-status').textContent = `已加载 ${items.length} 张图片`;
  }

  $('#m-browse').onclick = async () => {
    const folder = await openDialog({ directory: true, multiple: false });
    if (folder) await scanFolder(folder);
  };
  $('#m-scan').onclick = () => scanFolder($('#m-folder').value.trim());
  $('#m-open-file').onclick = async () => {
    const picked = await openDialog({
      multiple: true,
      filters: [{ name: '图片', extensions: ['png', 'jpg', 'jpeg', 'jfif', 'webp'] }],
    });
    if (!picked) return;
    await addFiles(Array.isArray(picked) ? picked : [picked]);
  };
  $('#m-clear').onclick = () => {
    items = [];
    activeIdx = -1;
    renderList();
    selectItem(-1);
    $('#m-status').textContent = '已清空列表';
  };
  $('#m-filter').oninput = renderList;

  $('#m-save-txt').onclick = async () => {
    const it = items[activeIdx];
    const prompt = ($('#m-pos').value || '').trim();
    if (!it || !prompt) {
      toast('当前图片没有正向提示词', 'error');
      return;
    }
    try {
      const res = await invoke('metadata_export_positive_txts', {
        items: [{ filePath: it.filePath, positivePrompt: prompt }],
        overwrite: true,
      });
      if (res.failed > 0) {
        const errMsg = res.errors?.[0] || '写入失败';
        toast(`保存失败：${errMsg}`, 'error');
        return;
      }
      const txtName = it.fileName.replace(/\.[^.]+$/, '') + '.txt';
      $('#m-status').textContent = `已保存同名文件：${txtName}`;
      toast(`已保存同名文件：${txtName}`, 'ok');
    } catch (err) {
      toast(`保存失败：${err}`, 'error');
    }
  };

  $('#m-export-all-txt').onclick = async () => {
    if (!items.length) return;
    const btn = $('#m-export-all-txt');
    btn.disabled = true;
    try {
      const payload = items.map((it) => ({
        filePath: it.filePath,
        positivePrompt: it.parameters?.positivePrompt || '',
      }));
      const res = await invoke('metadata_export_positive_txts', {
        items: payload,
        overwrite: true,
      });
      const parts = [`已写入 ${res.saved} 个同名 .txt`];
      if (res.skippedEmpty > 0) parts.push(`跳过 ${res.skippedEmpty} 张无正向词`);
      if (res.failed > 0) parts.push(`失败 ${res.failed} 个`);
      const msg = parts.join('，');
      $('#m-status').textContent = msg;
      toast(msg, res.failed > 0 ? 'error' : 'ok');
    } catch (err) {
      toast(`批量导出失败：${err}`, 'error');
    } finally {
      btn.disabled = !items.some((x) => (x.parameters?.positivePrompt || '').trim());
    }
  };

  $('#m-copy-pos').onclick = async () => {
    if ($('#m-pos').value) {
      await copyText($('#m-pos').value);
      toast('已复制正向提示词', 'ok');
    }
  };
  $('#m-send-pos').onclick = () => Bridge.sendToBatchQueue($('#m-pos').value, '参数读取');
  $('#m-append-pos').onclick = () => Bridge.appendToBatchQueue($('#m-pos').value, '参数读取');

  $('#m-copy-neg').onclick = async () => {
    if ($('#m-neg').value) {
      await copyText($('#m-neg').value);
      toast('已复制负向提示词', 'ok');
    }
  };
  $('#m-send-neg').onclick = () => Bridge.sendToBatchNegative($('#m-neg').value, '参数读取');
  $('#m-append-neg').onclick = () => Bridge.appendToBatchNegative($('#m-neg').value, '参数读取');

  $('#m-raw-btn').onclick = () => {
    const it = items[activeIdx];
    if (!it) return;
    const pre = document.createElement('pre');
    pre.className = 'log-box grow scroll-stable';
    pre.style.margin = '0';
    pre.textContent = it.parameters?.rawText || '(无原始元数据块)';
    showModal({
      title: `原始元数据 · ${it.fileName}`,
      bodyEl: pre,
      width: 'min(860px, 94vw)',
      height: 'min(620px, 85vh)',
      flexBody: true,
    });
  };

  $('#m-import-wf').onclick = async () => {
    const it = items[activeIdx];
    const promptJson = it?.parameters?.promptJson;
    if (!promptJson) return;
    try {
      const name = it.fileName.replace(/\.[^.]+$/, '');
      const wf = await invoke('batch_import_workflow_json', { jsonText: promptJson, defaultName: name });
      const batchSettings = await invoke('batch_get_settings');
      const baseEnabled = batchSettings.hasSavedSelection
        ? batchSettings.enabledWorkflows || []
        : (batchSettings.workflows || []).map((w) => w.id);
      batchSettings.workflows.push(wf);
      batchSettings.enabledWorkflows = Array.from(new Set([...baseEnabled, wf.id]));
      batchSettings.hasSavedSelection = true;
      await invoke('batch_save_settings', { settings: batchSettings });
      Bridge.notifyBatchReloadWorkflows();
      toast(`已导入工作流「${wf.name}」到批量提交`, 'ok');
    } catch (err) {
      toast(`导入工作流失败：${err}`, 'error');
    }
  };

  return {
    onFilesDropped: (paths) => addFiles(paths),
  };
}

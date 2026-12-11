import { escapeHtml, invoke, listen, openDialog, toast } from '../api.js';

export function mountCollageView(root) {
  let settings = null;
  let models = []; // { name, selected }
  let selectedIdx = -1;
  let running = false;
  let lastScannedDir = '';

  root.innerHTML = `
    <!-- 顶部目录条 -->
    <div class="panel-bar">
      <select id="c-mode">
        <option value="grouped">按模型文件夹对比</option>
        <option value="flat">平铺目录内所有图片</option>
      </select>
      <span class="field-label">图片目录</span>
      <input id="c-base" class="grow" type="text" placeholder="选择目录，或直接把文件夹拖进窗口" />
      <button id="c-browse" class="btn">浏览…</button>
    </div>

    <!-- 中段两栏：模型列表（0.85fr）| 参数（1.15fr） -->
    <div id="c-main-grid" style="display:grid; grid-template-columns: 0.85fr 1.15fr; gap: 10px; flex: 1; min-height: 0;">
      <div class="card" id="c-model-panel">
        <div class="card-head">
          <span class="card-title">模型（勾选参与对比，顺序即列顺序）</span>
        </div>
        <div id="c-model-list" class="card-body" style="padding: 4px;"></div>
        <div class="col" style="padding: 8px 10px; border-top: 1px solid var(--line-soft); gap: 6px;">
          <span id="c-model-count" class="sub-text">选择目录后自动列出模型。</span>
          <div class="row-wrap" style="gap: 6px;">
            <button id="c-m-all" class="btn btn-sm">全选</button>
            <button id="c-m-none" class="btn btn-sm">全不选</button>
            <button id="c-m-up" class="btn btn-sm">上移</button>
            <button id="c-m-down" class="btn btn-sm">下移</button>
            <button id="c-refresh" class="btn btn-sm">刷新</button>
          </div>
        </div>
      </div>

      <div class="card">
        <div class="card-head">
          <span class="card-title">参数</span>
        </div>
        <div class="card-body col" style="gap: 10px; padding: 12px 14px;">
          <div class="form-grid-4" style="--label-w: 80px;">
            <span class="field-label">单元格边长</span>
            <input id="c-tile" type="number" min="64" max="4096" value="500" />
            <span class="field-label">每张行数</span>
            <input id="c-rows" type="number" min="0" max="500" value="3" title="仅 ≤3 个模型时生效，0 表示全部放一张长图" />

            <span class="field-label">缩放方式</span>
            <select id="c-fit">
              <option value="contain">完整显示（不裁切）</option>
              <option value="cover">填满并居中裁切</option>
            </select>
            <span class="field-label">输出格式</span>
            <select id="c-fmt">
              <option value="png">PNG</option>
              <option value="jpg">JPG</option>
              <option value="webp">WebP</option>
            </select>

            <span class="field-label">文件匹配</span>
            <select id="c-match">
              <option value="full">完整文件名</option>
              <option value="stem">忽略扩展名</option>
            </select>
            <span class="field-label">间距</span>
            <input id="c-gap" type="number" min="0" max="200" value="8" />

            <span class="field-label">画质 (JPG)</span>
            <input id="c-quality" type="number" min="1" max="100" value="92" />
            <span class="field-label">输出目录</span>
            <input id="c-out" type="text" value="_output" />

            <span class="field-label">文件名前缀</span>
            <input id="c-prefix" type="text" value="sheet" />
            <span></span><span></span>
          </div>

          <div class="row-wrap" style="gap: 8px 14px; padding-top: 4px;">
            <label class="check-label"><input id="c-header" type="checkbox" checked />显示模型标题</label>
            <label class="check-label"><input id="c-label" type="checkbox" checked />显示文件名</label>
            <label class="check-label"><input id="c-common" type="checkbox" />只要共有文件</label>
            <label class="check-label"><input id="c-skip-single" type="checkbox" checked />跳过无可对比</label>
            <label class="check-label"><input id="c-clean" type="checkbox" />清理旧图</label>
            <label class="check-label"><input id="c-open-after" type="checkbox" />完成后打开目录</label>
            <label class="check-label"><input id="c-preview-only" type="checkbox" />仅预览</label>
          </div>
        </div>
      </div>
    </div>

    <!-- 固定高度运行日志 -->
    <div class="card" style="height: 155px; flex-shrink: 0;">
      <div class="card-head">
        <span class="card-title">运行日志</span>
        <button id="c-clear-log" class="btn btn-sm">清空</button>
      </div>
      <div id="c-log" class="log-box grow" style="border:none; border-radius: 0 0 10px 10px;"></div>
    </div>

    <!-- 底栏：主操作 + 进度 + 打开输出目录 -->
    <div class="bottom-bar">
      <button id="c-run" class="btn btn-primary" style="min-width: 140px; padding: 7px 22px;">生成对比图</button>
      <div class="progress-track"><div id="c-prog-bar" class="progress-fill"></div></div>
      <span id="c-prog-text" class="sub-text" style="min-width: 72px; text-align:right;">就绪</span>
      <button id="c-stop" class="btn" disabled>取消</button>
      <button id="c-open-out" class="btn">打开输出目录</button>
    </div>
  `;

  const $ = (sel) => root.querySelector(sel);

  function appendLog(line) {
    const box = $('#c-log');
    box.textContent += (box.textContent ? '\n' : '') + line;
    box.scrollTop = box.scrollHeight;
  }

  function syncModeUi() {
    const flat = $('#c-mode').value === 'flat';
    $('#c-model-panel').style.display = flat ? 'none' : '';
    $('#c-main-grid').style.gridTemplateColumns = flat ? '1fr' : '0.85fr 1.15fr';
    for (const id of ['#c-rows', '#c-match', '#c-header', '#c-common', '#c-skip-single']) {
      $(id).disabled = flat;
    }
    $('#c-quality').disabled = $('#c-fmt').value !== 'jpg';
  }

  function renderModels() {
    const host = $('#c-model-list');
    const selectedCount = models.filter((m) => m.selected).length;
    $('#c-model-count').textContent = models.length
      ? `共 ${models.length} 个模型，已选 ${selectedCount} 个`
      : '选择目录后自动列出模型。';

    if (!models.length) {
      host.innerHTML = `<div class="preview-placeholder">请选择包含模型子文件夹的根目录</div>`;
      return;
    }
    host.innerHTML = '';
    models.forEach((m, idx) => {
      const row = document.createElement('div');
      row.className = `list-item ${idx === selectedIdx ? 'selected' : ''}`;
      row.style.padding = '5px 8px';
      row.innerHTML = `
        <input type="checkbox" ${m.selected ? 'checked' : ''} style="accent-color:var(--accent);" />
        <span class="grow" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">${escapeHtml(m.name)}</span>
      `;
      row.querySelector('input').onclick = (e) => e.stopPropagation();
      row.querySelector('input').onchange = (e) => {
        m.selected = e.target.checked;
        renderModels();
      };
      row.onclick = () => {
        selectedIdx = idx;
        renderModels();
      };
      host.appendChild(row);
    });
  }

  async function refreshModels() {
    const dir = $('#c-base').value.trim();
    lastScannedDir = dir;
    if (!dir) {
      models = [];
      selectedIdx = -1;
      renderModels();
      return;
    }
    const found = await invoke('collage_scan_models', { baseDir: dir });
    models = found.map((name) => ({ name, selected: true }));
    selectedIdx = models.length ? 0 : -1;
    renderModels();
    appendLog(`[INFO] 扫描到 ${models.length} 个模型文件夹。`);
  }

  function collectSettings() {
    const fitIdx = $('#c-fit').value === 'cover' ? 1 : 0;
    const fmtIdx = $('#c-fmt').value === 'jpg' ? 1 : $('#c-fmt').value === 'webp' ? 2 : 0;
    const matchIdx = $('#c-match').value === 'stem' ? 1 : 0;
    return {
      flatLayout: $('#c-mode').value === 'flat',
      lastDirectory: $('#c-base').value.trim(),
      tileSize: Math.max(64, Math.min(4096, parseInt($('#c-tile').value || '500', 10) || 500)),
      rows: Math.max(0, Math.min(500, parseInt($('#c-rows').value || '3', 10) || 0)),
      gap: Math.max(0, Math.min(200, parseInt($('#c-gap').value || '8', 10) || 0)),
      quality: Math.max(1, Math.min(100, parseInt($('#c-quality').value || '92', 10) || 92)),
      fitMode: fitIdx,
      format: fmtIdx,
      matchMode: matchIdx,
      outputFolder: $('#c-out').value.trim() || '_output',
      prefix: $('#c-prefix').value.trim() || 'sheet',
      showHeader: $('#c-header').checked,
      showLabels: $('#c-label').checked,
      onlyCommon: $('#c-common').checked,
      skipSingle: $('#c-skip-single').checked,
      clean: $('#c-clean').checked,
      openAfter: $('#c-open-after').checked,
    };
  }

  async function saveSettings() {
    settings = collectSettings();
    try {
      await invoke('collage_save_settings', { settings });
    } catch {}
  }

  async function runCollage() {
    if (running) return;
    const s = collectSettings();
    if (!s.lastDirectory) {
      toast('请先选择图片目录', 'error');
      return;
    }
    if (!s.flatLayout && s.lastDirectory !== lastScannedDir) {
      await refreshModels();
    }
    const dryRun = $('#c-preview-only').checked;
    const selectedModels = models.filter((m) => m.selected).map((m) => m.name);
    if (!s.flatLayout && !selectedModels.length) {
      toast('请至少勾选一个模型文件夹', 'error');
      return;
    }
    await saveSettings();

    running = true;
    $('#c-run').disabled = true;
    $('#c-stop').disabled = false;
    $('#c-prog-bar').style.width = '0%';
    $('#c-prog-text').textContent = dryRun ? '预览中…' : '拼图中…';

    try {
      const summary = await invoke('collage_run', {
        request: {
          baseDir: s.lastDirectory,
          flat: s.flatLayout,
          selectedModels,
          tile: s.tileSize,
          rows: s.rows,
          gap: s.gap,
          fit: $('#c-fit').value,
          format: $('#c-fmt').value,
          quality: s.quality,
          matchMode: $('#c-match').value,
          onlyCommon: s.onlyCommon,
          keepSingle: !s.skipSingle,
          showHeader: s.showHeader,
          showLabels: s.showLabels,
          outDir: s.outputFolder,
          prefix: s.prefix,
          clean: s.clean,
          dryRun,
        },
      });
      const msg = dryRun
        ? `预览完成：预计 ${summary.sheets} 张`
        : `完成：共 ${summary.sheets} 张`;
      $('#c-prog-text').textContent = msg;
      toast(msg, 'ok');
      if (!dryRun && s.openAfter && summary.outputDir) {
        await invoke('open_directory', { path: summary.outputDir });
      }
    } catch (err) {
      appendLog(`[ERROR] ${err}`);
      $('#c-prog-text').textContent = '已中止或失败';
      toast(String(err), 'error');
    } finally {
      running = false;
      $('#c-run').disabled = false;
      $('#c-stop').disabled = true;
    }
  }

  async function init() {
    settings = await invoke('collage_get_settings');
    $('#c-mode').value = settings.flatLayout ? 'flat' : 'grouped';
    $('#c-base').value = settings.lastDirectory || '';
    $('#c-tile').value = settings.tileSize ?? 500;
    $('#c-rows').value = settings.rows ?? 3;
    $('#c-gap').value = settings.gap ?? 8;
    $('#c-quality').value = settings.quality ?? 92;
    $('#c-fit').value = settings.fitMode === 1 ? 'cover' : 'contain';
    $('#c-fmt').value = settings.format === 1 ? 'jpg' : settings.format === 2 ? 'webp' : 'png';
    $('#c-match').value = settings.matchMode === 1 ? 'stem' : 'full';
    $('#c-out').value = settings.outputFolder || '_output';
    $('#c-prefix').value = settings.prefix || 'sheet';
    $('#c-header').checked = settings.showHeader ?? true;
    $('#c-label').checked = settings.showLabels ?? true;
    $('#c-common').checked = !!settings.onlyCommon;
    $('#c-skip-single').checked = settings.skipSingle ?? true;
    $('#c-clean').checked = !!settings.clean;
    $('#c-open-after').checked = !!settings.openAfter;
    syncModeUi();
    appendLog('[INFO] 准备就绪。选择图片根目录或直接拖入文件夹后点击生成。');
    if (settings.lastDirectory) await refreshModels();
  }

  $('#c-mode').onchange = syncModeUi;
  $('#c-fmt').onchange = syncModeUi;
  $('#c-base').onchange = refreshModels;
  $('#c-browse').onclick = async () => {
    const dir = await openDialog({ directory: true, multiple: false });
    if (dir) {
      $('#c-base').value = dir;
      await refreshModels();
    }
  };
  $('#c-refresh').onclick = refreshModels;
  $('#c-m-all').onclick = () => {
    models.forEach((m) => (m.selected = true));
    renderModels();
  };
  $('#c-m-none').onclick = () => {
    models.forEach((m) => (m.selected = false));
    renderModels();
  };
  $('#c-m-up').onclick = () => {
    if (selectedIdx > 0) {
      [models[selectedIdx - 1], models[selectedIdx]] = [models[selectedIdx], models[selectedIdx - 1]];
      selectedIdx -= 1;
      renderModels();
    }
  };
  $('#c-m-down').onclick = () => {
    if (selectedIdx >= 0 && selectedIdx < models.length - 1) {
      [models[selectedIdx + 1], models[selectedIdx]] = [models[selectedIdx], models[selectedIdx + 1]];
      selectedIdx += 1;
      renderModels();
    }
  };
  $('#c-run').onclick = runCollage;
  $('#c-stop').onclick = () => invoke('collage_cancel');
  $('#c-clear-log').onclick = () => ($('#c-log').textContent = '');
  $('#c-open-out').onclick = async () => {
    const base = $('#c-base').value.trim();
    const out = $('#c-out').value.trim() || '_output';
    if (!base) {
      toast('请先选择图片目录', 'error');
      return;
    }
    const target = /^[a-zA-Z]:[\\/]|^\\\\|^\//.test(out) ? out : `${base.replace(/[\\/]$/, '')}\\${out}`;
    try {
      await invoke('open_directory', { path: target });
    } catch (err) {
      toast(String(err), 'error');
    }
  };

  listen('collage:log', (e) => appendLog(e.payload));
  listen('collage:progress', (e) => {
    const { current, total } = e.payload;
    const pct = total > 0 ? (current / total) * 100 : 0;
    $('#c-prog-bar').style.width = `${pct.toFixed(1)}%`;
    $('#c-prog-text').textContent = `${current}/${total}`;
  });

  init();

  return {
    onDeactivated: () => saveSettings(),
    onFilesDropped: (paths) => {
      if (paths.length) {
        $('#c-base').value = paths[0];
        refreshModels();
      }
    },
  };
}

import {
  closeModal,
  escapeHtml,
  invoke,
  listen,
  openDialog,
  showModal,
  toast,
} from '../api.js';
import { Bridge } from '../state.js';
import { openWorkflowConfigModal } from './workflow_modal.js';

function todaySuffix() {
  const d = new Date();
  const yy = String(d.getFullYear()).slice(-2);
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  return `${yy}${mm}${dd}`;
}

export function mountBatchView(root) {
  let settings = null;
  let catalog = null;
  let running = false;
  let imgMode = false;
  let imgQueue = []; // { path, name, summary }
  let selectedImgIdx = -1;
  let queuedLoras = [];
  let loraModalLoading = false;
  let pendingSave = Promise.resolve();

  root.innerHTML = `
    <!-- 主体：左（ComfyUI+工作流+LoRA队列）| 中（文/图生图+正向队列）| 右（负向+选项+日志） -->
    <div style="display:grid; grid-template-columns: minmax(225px, 285px) minmax(260px, 1fr) minmax(245px, 315px); gap: 10px; flex: 1; min-height: 0;">
      <!-- 左栏 -->
      <div class="col">
        <div class="card">
          <div class="card-head">
            <span class="card-title">ComfyUI</span>
            <span id="batch-conn-badge" class="badge">未检测</span>
          </div>
          <div class="card-body col" style="padding: 9px 11px; gap: 6px;">
            <div class="row">
              <input id="batch-url" class="grow" type="text" placeholder="http://127.0.0.1:8188" />
              <button id="batch-probe" class="btn btn-sm">检测</button>
            </div>
          </div>
        </div>

        <div class="card grow">
          <div class="card-head">
            <span class="card-title">工作流列表</span>
            <button id="batch-manage-wf" class="btn btn-sm btn-soft">配置工作流</button>
          </div>
          <div class="row" style="padding: 6px 10px; border-bottom: 1px solid var(--line-soft);">
            <button id="batch-wf-all" class="btn btn-sm">全选</button>
            <button id="batch-wf-none" class="btn btn-sm">全不选</button>
            <span class="grow"></span>
            <button id="batch-manage-lora" class="btn btn-sm">LoRA 库</button>
          </div>
          <div id="batch-wf-list" class="card-body" style="padding: 4px 6px;"></div>
        </div>

        <div class="card">
          <div class="card-head">
            <span class="card-title">LoRA 队列</span>
            <div class="row" style="gap: 6px;">
              <button id="batch-lora-queue-pick" class="btn btn-sm">选择…</button>
              <button id="batch-lora-queue-clear" class="btn btn-sm" disabled>清空</button>
            </div>
          </div>
          <div id="batch-lora-queue-info" class="lora-queue-info sub-text">
            <span class="lora-queue-info-text">未启用（按工作流自身挂载运行）</span>
          </div>
        </div>
      </div>

      <!-- 中栏 -->
      <div class="col">
        <div class="row" style="padding: 2px 2px 0 2px; gap: 14px;">
          <label class="radio-label"><input type="radio" name="batch-mode" value="t2i" checked />文生图</label>
          <label class="radio-label"><input type="radio" name="batch-mode" value="i2i" />图生图</label>
          <span class="grow"></span>
          <span id="batch-plan-text" class="sub-text"></span>
        </div>

        <!-- 图生图原图队列（仅图生图模式显示） -->
        <div id="batch-i2i-panel" class="card" style="display:none;">
          <div class="card-head">
            <span class="card-title">原图队列</span>
            <div class="row">
              <button id="batch-i2i-add" class="btn btn-sm">添加图片</button>
              <button id="batch-i2i-dir" class="btn btn-sm">添加文件夹</button>
              <button id="batch-i2i-rm" class="btn btn-sm">移除选中</button>
            </div>
          </div>
          <div class="card-body col" style="padding: 8px 10px; gap: 6px;">
            <div class="row-wrap">
              <span class="field-label">像素预算</span>
              <input id="batch-i2i-pixels" type="number" step="65536" style="width: 96px;" />
              <span class="field-label">最长边</span>
              <input id="batch-i2i-edge" type="number" step="64" style="width: 72px;" />
              <span class="field-label">重绘强度</span>
              <input id="batch-i2i-denoise" type="number" step="0.05" min="0" max="1" style="width: 66px;" />
            </div>
            <div id="batch-i2i-list" class="list-box" style="min-height: 52px; max-height: 140px;"></div>
          </div>
        </div>

        <!-- 正向提示词队列 -->
        <div class="card grow">
          <div class="card-head">
            <div class="row">
              <span class="card-title">正向提示词队列</span>
              <span id="batch-prompt-count" class="badge badge-accent">0 条</span>
            </div>
            <button id="batch-clear-pos" class="btn btn-sm">清空</button>
          </div>
          <div class="card-body col" style="padding: 8px;">
            <textarea id="batch-pos" class="grow mono" placeholder="每行一组提示词，会依次写入正向提示词模板（支持 Positive Prompt 占位符，并自动拼接已启用的 LoRA 触发词）。"></textarea>
          </div>
        </div>
      </div>

      <!-- 右栏 -->
      <div class="col">
        <div class="card">
          <div class="card-head">
            <span class="card-title">负面提示词</span>
            <button id="batch-clear-neg" class="btn btn-sm">清空</button>
          </div>
          <div class="card-body" style="padding: 8px;">
            <textarea id="batch-neg" class="mono" rows="4" style="resize:none;" placeholder="留空沿用工作流默认负面词；填写后将与模板合并（或替换 Negative Prompt 占位符）"></textarea>
          </div>
        </div>

        <div class="card">
          <div class="card-head">
            <span class="card-title">生成选项</span>
          </div>
          <div class="card-body col" style="padding: 10px 12px; gap: 7px;">
            <div class="form-grid" style="--label-w: 82px;">
              <span class="field-label">每组生成数量</span>
              <input id="batch-count" type="number" min="1" max="500" value="1" />
              <span class="field-label">日期后缀</span>
              <input id="batch-date" type="text" placeholder="yyMMdd" />
              <span class="field-label">种子</span>
              <input id="batch-seed" type="text" value="-1" title="-1 表示随机；填具体整数则全部使用该种子" />
            </div>
            <label class="check-label"><input id="batch-lock-seed" type="checkbox" checked />🔒 锁定 seed（同条提示词跨工作流同种子）</label>
            <label class="check-label"><input id="batch-global-lock" type="checkbox" />🌐 全局锁定 seed（同轮内所有图同种子）</label>
          </div>
        </div>

        <div class="card grow">
          <div class="card-head">
            <span class="card-title">运行日志</span>
            <button id="batch-clear-log" class="btn btn-sm">清空</button>
          </div>
          <div id="batch-log" class="log-box grow" style="border:none; border-radius: 0 0 10px 10px;"></div>
        </div>
      </div>
    </div>

    <!-- 底栏：主操作 + 实时进度 -->
    <div class="bottom-bar">
      <button id="batch-run" class="btn btn-primary" style="min-width: 140px; padding: 7px 22px;">开始批量排队</button>
      <button id="batch-stop" class="btn btn-danger" style="display:none; padding: 7px 16px;">中止</button>
      <div class="col grow" style="gap: 5px; justify-content: center;">
        <span id="batch-status" class="sub-text" style="line-height: 1.25;">就绪</span>
        <div class="progress-track"><div id="batch-prog-bar" class="progress-fill"></div></div>
      </div>
    </div>
  `;

  const $ = (sel) => root.querySelector(sel);
  $('#batch-date').value = todaySuffix();

  function appendLog(line) {
    const box = $('#batch-log');
    box.textContent += (box.textContent ? '\n' : '') + line;
    box.scrollTop = box.scrollHeight;
  }

  function getEnabledWorkflowIds() {
    if (!settings) return [];
    if (!settings.hasSavedSelection) return settings.workflows.map((w) => w.id);
    return settings.enabledWorkflows || [];
  }

  function getSelectedWorkflows() {
    const enabled = new Set(getEnabledWorkflowIds().map((s) => s.toLowerCase()));
    return (settings?.workflows || []).filter((w) => enabled.has(w.id.toLowerCase()));
  }

  function updatePlan() {
    const prompts = ($('#batch-pos').value || '')
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean);
    $('#batch-prompt-count').textContent = `${prompts.length} 条`;

    const wfs = getSelectedWorkflows();
    const count = Math.max(1, parseInt($('#batch-count').value || '1', 10) || 1);
    const loraMult = Math.max(1, queuedLoras.length);
    const imgMult = imgMode ? imgQueue.length : 1;
    const total = wfs.length * prompts.length * count * loraMult * imgMult;
    $('#batch-plan-text').textContent = `预计提交 ${total} 张`;

    const archs = new Set(
      wfs.map((w) => `${w.loaderMode}|${w.loaderMode === 'UnetSplit' ? (w.clipType || '').toLowerCase() : ''}`)
    );
    const canLoraQueue = archs.size === 1;
    if (!canLoraQueue && queuedLoras.length) {
      queuedLoras = [];
    }
    const loraMultFinal = Math.max(1, queuedLoras.length);
    $('#batch-plan-text').textContent = `预计提交 ${wfs.length * prompts.length * count * loraMultFinal * imgMult} 张`;
    $('#batch-lora-queue-pick').disabled = !canLoraQueue || loraModalLoading;
    $('#batch-lora-queue-clear').disabled = !queuedLoras.length;
    if (!loraModalLoading) {
      $('#batch-lora-queue-pick').textContent = '选择…';
    }
    const infoEl = $('#batch-lora-queue-info');
    if (queuedLoras.length) {
      infoEl.innerHTML = `<span class="badge badge-accent">已选 ${queuedLoras.length} 个</span><span class="lora-queue-info-text">将依次单独出图</span>`;
      infoEl.title = queuedLoras.join('\n');
    } else if (canLoraQueue) {
      infoEl.innerHTML = `<span class="lora-queue-info-text">未启用（按工作流自身挂载运行）</span>`;
      infoEl.title = '';
    } else {
      infoEl.innerHTML = `<span class="lora-queue-info-text">仅勾选单一架构工作流时可用</span>`;
      infoEl.title = '';
    }
  }

  function renderWorkflowList() {
    const host = $('#batch-wf-list');
    const wfs = settings?.workflows || [];
    if (!wfs.length) {
      host.innerHTML = `<div class="preview-placeholder">暂无工作流，请点击「配置工作流」新建或导入。</div>`;
      updatePlan();
      return;
    }

    const enabledSet = new Set(getEnabledWorkflowIds().map((s) => s.toLowerCase()));
    host.innerHTML = '';
    for (const wf of wfs) {
      const checked = enabledSet.has(wf.id.toLowerCase());
      const modelLabel =
        wf.loaderMode === 'Checkpoint'
          ? wf.checkpointName || '(未选底模)'
          : wf.unetName || '(未选 UNet)';
      const activeLoras = (wf.loras || []).filter((l) => l.enabled && l.loraName);
      const item = document.createElement('label');
      item.className = 'list-item';
      item.style.padding = '5px 8px';
      item.title = `${modelLabel}\n${wf.width}×${wf.height} · Steps ${wf.steps} · CFG ${wf.cfg} · ${wf.samplerName}/${wf.scheduler}`;
      item.innerHTML = `
        <input type="checkbox" ${checked ? 'checked' : ''} style="accent-color: var(--accent);" />
        <span class="grow" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">${escapeHtml(wf.name)}</span>
        ${activeLoras.length ? `<span class="badge badge-accent">${activeLoras.length}L</span>` : ''}
      `;
      item.querySelector('input').onchange = async (e) => {
        const key = wf.id.toLowerCase();
        const cur = getEnabledWorkflowIds().filter((id) => id.toLowerCase() !== key);
        if (e.target.checked) cur.push(wf.id);
        settings.enabledWorkflows = cur;
        settings.hasSavedSelection = true;
        queuedLoras = [];
        await saveSettings();
        updatePlan();
      };
      host.appendChild(item);
    }
    updatePlan();
  }

  function renderImgQueue() {
    const host = $('#batch-i2i-list');
    if (!imgQueue.length) {
      host.innerHTML = `<div class="sub-text" style="padding: 10px; text-align:center;">可拖入参考图或点击上方按钮添加</div>`;
      updatePlan();
      return;
    }
    host.innerHTML = '';
    imgQueue.forEach((it, idx) => {
      const row = document.createElement('div');
      row.className = `list-item ${idx === selectedImgIdx ? 'selected' : ''}`;
      row.style.padding = '4px 8px';
      row.title = it.path;
      row.textContent = it.summary;
      row.onclick = () => {
        selectedImgIdx = idx;
        renderImgQueue();
      };
      host.appendChild(row);
    });
    updatePlan();
  }

  async function addImgPaths(paths) {
    const existing = new Set(imgQueue.map((x) => x.path.toLowerCase()));
    let added = 0;
    for (const p of paths) {
      let candidates = [p];
      if (!/\.(png|jpe?g|webp|bmp|gif|tiff?)$/i.test(p)) {
        try {
          const scanned = await invoke('tagger_scan_images', { folder: p, recursive: true });
          if (scanned.length) candidates = scanned;
        } catch {}
      }
      for (const filePath of candidates) {
        if (existing.has(filePath.toLowerCase())) continue;
        try {
          const info = await invoke('batch_read_image_info', { path: filePath });
          const name = filePath.split(/[\\/]/).pop() || filePath;
          existing.add(filePath.toLowerCase());
          imgQueue.push({ path: filePath, name, summary: `${name} (${info.width}×${info.height})` });
          added += 1;
        } catch {}
      }
    }
    if (imgQueue.length && selectedImgIdx < 0) selectedImgIdx = 0;
    renderImgQueue();
    if (!added && paths.length) {
      toast('未找到可用的图片文件', 'error');
    }
  }

  async function saveSettings({ throwOnError = false } = {}) {
    if (!settings) return false;
    settings.comfyBaseUrl = $('#batch-url').value.trim() || 'http://127.0.0.1:8188';
    const px = parseInt($('#batch-i2i-pixels').value, 10);
    if (px > 0) settings.img2imgMaxPixels = px;
    const edge = parseInt($('#batch-i2i-edge').value, 10);
    if (edge > 0) settings.img2imgMaxLongEdge = edge;
    const dn = parseFloat($('#batch-i2i-denoise').value);
    if (!Number.isNaN(dn)) settings.img2imgDenoise = Math.min(1, Math.max(0, dn));
    settings.loraTriggerWords = {};
    const snapshot = JSON.parse(JSON.stringify(settings));
    let saveError = null;
    const nextSave = pendingSave.then(async () => {
      try {
        const saved = await invoke('batch_save_settings', { settings: snapshot });
        settings = saved;
      } catch (err) {
        saveError = err;
        toast(`保存批量设置失败：${err}`, 'error');
      }
    });
    pendingSave = nextSave;
    await nextSave;
    if (saveError) {
      if (throwOnError) throw saveError;
      return false;
    }
    return true;
  }

  async function loadSettings() {
    await pendingSave;
    settings = await invoke('batch_get_settings');
    $('#batch-url').value = settings.comfyBaseUrl || 'http://127.0.0.1:8188';
    $('#batch-i2i-pixels').value = settings.img2imgMaxPixels || 2359296;
    $('#batch-i2i-edge').value = settings.img2imgMaxLongEdge || 2048;
    $('#batch-i2i-denoise').value = settings.img2imgDenoise ?? 0.45;
    renderWorkflowList();
  }

  async function probeComfy() {
    const url = $('#batch-url').value.trim() || 'http://127.0.0.1:8188';
    const badge = $('#batch-conn-badge');
    badge.className = 'badge';
    badge.textContent = '检测中…';
    try {
      const q = await invoke('batch_probe_comfy', { baseUrl: url });
      if (q.reachable) {
        badge.className = 'badge badge-ok';
        badge.textContent = '在线';
        badge.title = `运行中 ${q.running} / 排队中 ${q.pending}`;
      } else {
        badge.className = 'badge badge-danger';
        badge.textContent = '离线';
        badge.title = '';
      }
    } catch {
      badge.className = 'badge badge-danger';
      badge.textContent = '离线';
      badge.title = '';
    }
  }

  // ==================== 工作流与全局 LoRA 配置窗口（双页签） ====================
  function openConfigWindow(initialTab = 'workflows') {
    if (!settings) {
      toast('配置正在加载，请稍候…');
      return;
    }
    const baseUrl = $('#batch-url').value.trim() || 'http://127.0.0.1:8188';
    openWorkflowConfigModal({
      settings,
      cachedCatalog: catalog,
      baseUrl,
      initialTab,
      onCatalogUpdated: (nextCat) => {
        catalog = nextCat;
      },
      onSaved: async ({ workflows, loraProfiles, loraCategories }) => {
        const prev = {
          workflows: settings.workflows,
          loraProfiles: settings.loraProfiles,
          loraCategories: settings.loraCategories,
        };
        settings.workflows = workflows;
        settings.loraProfiles = loraProfiles;
        settings.loraCategories = loraCategories;
        settings.loraTriggerWords = {};
        try {
          await saveSettings({ throwOnError: true });
        } catch (err) {
          settings.workflows = prev.workflows;
          settings.loraProfiles = prev.loraProfiles;
          settings.loraCategories = prev.loraCategories;
          throw err;
        }
        queuedLoras = [];
        renderWorkflowList();
        toast('工作流与全局 LoRA 配置已保存', 'ok');
      },
    });
  }

  // ==================== LoRA 队列选择弹窗 ====================
  async function openLoraQueueModal() {
    if (loraModalLoading || !settings) return;
    const wfs = getSelectedWorkflows();
    if (!wfs.length) return;
    const initialIdsKey = wfs.map((w) => w.id.toLowerCase()).sort().join(',');
    loraModalLoading = true;
    const pickBtn = $('#batch-lora-queue-pick');
    pickBtn.disabled = true;
    pickBtn.textContent = '加载中…';
    let serverNames = [];
    let serverOk = false;
    const mode = wfs[0].loaderMode;
    try {
      const baseUrl = $('#batch-url').value.trim() || 'http://127.0.0.1:8188';
      serverNames = await invoke('batch_fetch_loras', { baseUrl, mode });
      serverOk = true;
    } catch {
    } finally {
      loraModalLoading = false;
      updatePlan();
    }
    // 异步返回后校验界面/弹窗/工作流是否已变化，避免覆盖用户已打开的配置弹窗或错配架构
    const modalRoot = document.getElementById('modal-root');
    if (
      !root.classList.contains('active') ||
      (modalRoot && !modalRoot.classList.contains('hidden'))
    ) {
      return;
    }
    const latestWfs = getSelectedWorkflows();
    const latestIdsKey = latestWfs.map((w) => w.id.toLowerCase()).sort().join(',');
    if (!latestWfs.length || latestIdsKey !== initialIdsKey || latestWfs[0].loaderMode !== mode) {
      return;
    }
    const localNames = (settings.loraProfiles || []).map((p) => p.loraName).filter(Boolean);
    const preferred = mode === 'Checkpoint' ? 'illustrious' : 'anima';
    const excluded = mode === 'Checkpoint' ? 'anima' : 'illustrious';
    const seenLower = new Set();
    const merged = [];
    for (const raw of [...localNames, ...serverNames]) {
      const s = (raw || '').trim();
      if (!s) continue;
      const k = s.toLowerCase();
      if (seenLower.has(k)) continue;
      seenLower.add(k);
      merged.push(s);
    }
    const filteredArch = merged.filter((n) => !n.toLowerCase().includes(excluded));
    const prefMatches = filteredArch.filter((n) => n.toLowerCase().includes(preferred));
    const allNames = (prefMatches.length ? prefMatches : filteredArch).sort((a, b) =>
      a.localeCompare(b, undefined, { sensitivity: 'base' })
    );
    const profileMap = new Map(
      (settings.loraProfiles || []).map((p) => [(p.loraName || '').trim().toLowerCase(), p])
    );
    const selected = new Set(queuedLoras);
    let activeCat = Bridge.resolveLoraCategory(settings.loraCategories || []);
    let onlySelected = false;
    let currentFiltered = [];

    const wrap = document.createElement('div');
    wrap.className = 'col grow';
    wrap.style.minHeight = '0';
    wrap.innerHTML = `
      <div class="row" style="gap: 6px;">
        <input id="lq-search" class="grow" type="text" placeholder="搜索 LoRA 名称、别名、分类或触发词（空格分隔）…" />
        <button id="lq-search-clear" class="btn btn-sm" style="display:none;" title="清空搜索">清空</button>
      </div>
      <div class="row-wrap" style="gap: 6px;">
        <button id="lq-sel-all" class="btn btn-sm">全选当前</button>
        <button id="lq-sel-clear" class="btn btn-sm">清空已选</button>
        <button id="lq-only-sel" class="btn btn-sm">仅看已选</button>
        <span class="grow"></span>
        <span id="lq-stat" class="sub-text"></span>
      </div>
      <div id="lq-cats" class="picker-cats"></div>
      <div id="lq-list" class="list-box grow scroll-stable"></div>
    `;
    const listEl = wrap.querySelector('#lq-list');
    const searchEl = wrap.querySelector('#lq-search');
    const searchClearBtn = wrap.querySelector('#lq-search-clear');
    const selAllBtn = wrap.querySelector('#lq-sel-all');
    const selClearBtn = wrap.querySelector('#lq-sel-clear');
    const onlySelBtn = wrap.querySelector('#lq-only-sel');
    const statEl = wrap.querySelector('#lq-stat');
    const catsEl = wrap.querySelector('#lq-cats');

    const foot = document.createElement('div');
    foot.className = 'row grow';
    foot.innerHTML = `
      <span id="lq-foot-summary" class="sub-text grow"></span>
      <button id="lq-ok" class="btn btn-primary" style="padding: 5px 18px;">确定</button>
    `;
    const footSummaryEl = foot.querySelector('#lq-foot-summary');
    const okBtn = foot.querySelector('#lq-ok');

    const updateCounters = () => {
      statEl.textContent = `已选 ${selected.size} / 当前 ${currentFiltered.length} 项`;
      selClearBtn.disabled = selected.size === 0;
      selAllBtn.disabled = currentFiltered.length === 0;
      onlySelBtn.classList.toggle('btn-soft', onlySelected);
      footSummaryEl.textContent = selected.size
        ? `已选 ${selected.size} 个 LoRA · 预计队列倍率 ×${selected.size}`
        : '未选择 LoRA（确定后按工作流自身挂载运行）';
    };

    const renderCats = () => {
      catsEl.innerHTML = '';
      const cats = ['', ...(settings.loraCategories || [])];
      if (cats.length <= 1) {
        catsEl.style.display = 'none';
        return;
      }
      catsEl.style.display = '';
      for (const c of cats) {
        const pill = document.createElement('button');
        pill.type = 'button';
        pill.className = `cat-pill ${activeCat === c ? 'active' : ''}`;
        pill.textContent = c || '全部';
        pill.onclick = () => {
          activeCat = c;
          Bridge.setLoraCategoryFilter(c);
          renderCats();
          render();
        };
        catsEl.appendChild(pill);
      }
    };

    const render = () => {
      const rawQuery = searchEl.value.trim();
      searchClearBtn.style.display = rawQuery ? '' : 'none';
      const tokens = rawQuery.toLowerCase().split(/\s+/).filter(Boolean);
      currentFiltered = [];
      listEl.innerHTML = '';

      for (const name of allNames) {
        const isSel = selected.has(name);
        if (onlySelected && !isSel) continue;
        const prof = profileMap.get(name.toLowerCase());
        const alias = prof?.alias?.trim() || '';
        const cat = prof?.category?.trim() || '';
        const trigger = prof?.triggerWords?.trim() || '';
        if (activeCat && cat.toLowerCase() !== activeCat.toLowerCase()) continue;
        const hay = `${name} ${alias} ${cat} ${trigger}`.toLowerCase();
        if (!tokens.every((t) => hay.includes(t))) continue;
        currentFiltered.push(name);

        const defWeight =
          prof?.defaultStrengthModel ??
          (name.toLowerCase().includes('illustrious') ? 0.8 : 1.0);
        const row = document.createElement('label');
        row.className = `list-item ${isSel ? 'selected' : ''}`;
        row.innerHTML = `
          <input type="checkbox" ${isSel ? 'checked' : ''} style="accent-color:var(--accent);" />
          <div class="col grow" style="gap:1px; min-width:0;">
            <span style="font-weight:${alias ? '600' : '400'}; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">${escapeHtml(alias || name)}</span>
            ${alias ? `<span class="sub-text mono" style="font-size:11px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">${escapeHtml(name)}</span>` : ''}
          </div>
          <span class="badge" title="队列默认模型权重">${escapeHtml(String(defWeight))}</span>
          ${trigger ? `<span class="badge badge-ok" title="触发词：${escapeHtml(trigger)}">触发词</span>` : ''}
          ${cat ? `<span class="badge">${escapeHtml(cat)}</span>` : ''}
        `;
        row.querySelector('input').onchange = (e) => {
          if (e.target.checked) {
            selected.add(name);
            row.classList.add('selected');
          } else {
            selected.delete(name);
            row.classList.remove('selected');
            if (onlySelected) {
              render();
              return;
            }
          }
          updateCounters();
        };
        listEl.appendChild(row);
      }

      if (!currentFiltered.length) {
        const empty = document.createElement('div');
        empty.className = 'preview-placeholder';
        if (!allNames.length) {
          empty.textContent = serverOk
            ? '当前架构下未找到可用的 LoRA'
            : '未连接到 ComfyUI 且本地 LoRA 库为空，请先启动 ComfyUI 或在全局 LoRA 库中添加';
        } else if (onlySelected) {
          empty.textContent = '当前筛选下没有已勾选的 LoRA';
        } else {
          empty.textContent = '没有匹配的 LoRA，试试调整关键词或分类筛选';
        }
        listEl.appendChild(empty);
      }

      updateCounters();
    };

    searchEl.oninput = render;
    searchClearBtn.onclick = () => {
      searchEl.value = '';
      render();
      searchEl.focus();
    };
    selAllBtn.onclick = () => {
      for (const name of currentFiltered) selected.add(name);
      render();
    };
    selClearBtn.onclick = () => {
      selected.clear();
      render();
    };
    onlySelBtn.onclick = () => {
      onlySelected = !onlySelected;
      render();
    };

    okBtn.onclick = () => {
      queuedLoras = Array.from(selected);
      updatePlan();
      closeModal();
    };

    renderCats();
    render();

    showModal({
      title: '选择 LoRA 队列（每个 LoRA 分别出图）',
      bodyEl: wrap,
      footerEl: foot,
      width: '680px',
      height: 'min(580px, 84vh)',
      flexBody: true,
    });
    searchEl.focus();
  }

  // ==================== 事件绑定 ====================
  root.querySelectorAll('input[name="batch-mode"]').forEach((r) => {
    r.onchange = () => {
      imgMode = r.value === 'i2i' && r.checked;
      $('#batch-i2i-panel').style.display = imgMode ? '' : 'none';
      if (imgMode) renderImgQueue();
      updatePlan();
    };
  });

  $('#batch-url').onchange = () => saveSettings();
  $('#batch-i2i-pixels').onchange = () => saveSettings();
  $('#batch-i2i-edge').onchange = () => saveSettings();
  $('#batch-i2i-denoise').onchange = () => saveSettings();
  $('#batch-probe').onclick = probeComfy;
  $('#batch-manage-wf').onclick = () => openConfigWindow('workflows');
  $('#batch-manage-lora').onclick = () => openConfigWindow('loras');
  $('#batch-lora-queue-pick').onclick = openLoraQueueModal;
  $('#batch-lora-queue-clear').onclick = () => {
    queuedLoras = [];
    updatePlan();
  };

  $('#batch-i2i-add').onclick = async () => {
    const picked = await openDialog({
      multiple: true,
      filters: [{ name: '图片', extensions: ['png', 'jpg', 'jpeg', 'webp', 'bmp'] }],
    });
    if (!picked) return;
    await addImgPaths(Array.isArray(picked) ? picked : [picked]);
  };
  $('#batch-i2i-dir').onclick = async () => {
    const dir = await openDialog({ directory: true, multiple: false });
    if (!dir) return;
    const files = await invoke('tagger_scan_images', { folder: dir, recursive: true });
    await addImgPaths(files);
  };
  $('#batch-i2i-rm').onclick = () => {
    if (selectedImgIdx < 0 || !imgQueue[selectedImgIdx]) return;
    imgQueue.splice(selectedImgIdx, 1);
    selectedImgIdx = Math.min(selectedImgIdx, imgQueue.length - 1);
    renderImgQueue();
  };

  $('#batch-wf-all').onclick = async () => {
    if (!settings) return;
    settings.enabledWorkflows = settings.workflows.map((w) => w.id);
    settings.hasSavedSelection = true;
    queuedLoras = [];
    await saveSettings();
    renderWorkflowList();
  };
  $('#batch-wf-none').onclick = async () => {
    if (!settings) return;
    settings.enabledWorkflows = [];
    settings.hasSavedSelection = true;
    queuedLoras = [];
    await saveSettings();
    renderWorkflowList();
  };

  $('#batch-pos').oninput = updatePlan;
  $('#batch-count').oninput = updatePlan;
  $('#batch-clear-pos').onclick = () => {
    $('#batch-pos').value = '';
    updatePlan();
  };
  $('#batch-clear-neg').onclick = () => ($('#batch-neg').value = '');
  $('#batch-clear-log').onclick = () => ($('#batch-log').textContent = '');

  $('#batch-run').onclick = async () => {
    if (running) return;
    if (!settings) {
      toast('配置正在加载，请稍候…');
      return;
    }
    await saveSettings();
    const prompts = ($('#batch-pos').value || '')
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean);
    const wfIds = getSelectedWorkflows().map((w) => w.id);
    const seedStr = $('#batch-seed').value.trim();
    let parsedSeed = null;
    if (seedStr !== '' && seedStr !== '-1') {
      if (!/^\d+$/.test(seedStr) || Number(seedStr) > Number.MAX_SAFE_INTEGER) {
        toast('种子必须是非负整数（或 -1 表示随机）', 'error');
        return;
      }
      parsedSeed = Number(seedStr);
    }
    if (imgMode && !imgQueue.length) {
      toast('图生图模式请先添加原图', 'error');
      return;
    }

    running = true;
    $('#batch-run').disabled = true;
    $('#batch-stop').style.display = '';
    $('#batch-log').textContent = '';
    $('#batch-prog-bar').style.width = '0%';
    $('#batch-status').textContent = '准备提交…';

    try {
      const summary = await invoke('batch_start', {
        request: {
          baseUrl: $('#batch-url').value.trim() || 'http://127.0.0.1:8188',
          workflowIds: wfIds,
          prompts,
          negativePrompt: $('#batch-neg').value || '',
          countPerPrompt: Math.max(1, parseInt($('#batch-count').value || '1', 10) || 1),
          dateSuffix: $('#batch-date').value.trim(),
          fixedSeed: parsedSeed !== null ? Math.trunc(parsedSeed) : null,
          lockSeed: $('#batch-lock-seed').checked,
          globalLockSeed: $('#batch-global-lock').checked,
          img2imgPaths: imgMode ? imgQueue.map((x) => x.path) : [],
          img2imgMaxPixels: settings.img2imgMaxPixels,
          img2imgMaxLongEdge: settings.img2imgMaxLongEdge,
          img2imgDenoise: settings.img2imgDenoise,
          queuedLoras,
        },
      });
      $('#batch-status').textContent = summary.message;
      toast(summary.message, summary.failed > 0 ? 'error' : 'ok');
    } catch (err) {
      appendLog(`[ERROR] ${err}`);
      $('#batch-status').textContent = String(err);
      toast(String(err), 'error');
    } finally {
      running = false;
      $('#batch-run').disabled = false;
      $('#batch-stop').style.display = 'none';
    }
  };

  $('#batch-stop').onclick = async () => {
    await invoke('batch_cancel');
    toast('已发送中止指令…');
  };

  listen('batch:log', (e) => appendLog(e.payload));
  listen('batch:progress', (e) => {
    const s = e.payload;
    $('#batch-prog-bar').style.width = `${(s.overallPercent || 0).toFixed(1)}%`;
    const step = s.maxStep > 0 ? ` · 步数 ${s.currentStep}/${s.maxStep}` : '';
    const wf = s.currentWorkflow ? ` · ${s.currentWorkflow}` : '';
    $('#batch-status').textContent = `已完成 ${s.completed}/${s.total}${wf}${step}`;
  });

  Bridge.registerBatchSink((msg) => {
    if (msg.action === 'reload-workflows') {
      loadSettings();
      return;
    }
    const pos = $('#batch-pos');
    const neg = $('#batch-neg');
    if (msg.action === 'replace') pos.value = msg.text;
    else if (msg.action === 'append') pos.value = pos.value.trim() ? `${pos.value.trimEnd()}\n${msg.text}` : msg.text;
    else if (msg.action === 'negative') neg.value = msg.text;
    else if (msg.action === 'negative-append') neg.value = neg.value.trim() ? `${neg.value.trimEnd()}, ${msg.text}` : msg.text;
    updatePlan();
  });

  return {
    onActivated: () => loadSettings(),
    onDeactivated: () => saveSettings(),
    onFilesDropped: (paths) => {
      if (paths.length) {
        if (!imgMode) {
          root.querySelector('input[name="batch-mode"][value="i2i"]').click();
        }
        addImgPaths(paths);
      }
    },
  };
}

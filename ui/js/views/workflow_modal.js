import { closeModal, escapeHtml, invoke, openDialog, requestCloseModal, showModal, toast } from '../api.js';
import { closeActivePicker, createSearchPicker } from '../picker.js';
import { Bridge } from '../state.js';

const FALLBACK_CATALOG = {
  checkpoints: [],
  unets: [],
  weightDtypes: ['default', 'fp8_e4m3fn', 'fp8_e4m3fn_fast', 'fp8_e5m2'],
  clips: [],
  clipTypes: [
    'stable_diffusion',
    'stable_cascade',
    'sd3',
    'stable_audio',
    'mochi',
    'ltxv',
    'pixart',
    'cosmos',
    'lumina2',
    'wan',
    'hidream',
    'chroma',
    'ace',
    'omnigen2',
    'qwen_image',
    'flux',
  ],
  vaes: [],
  loras: [],
  samplers: [
    'euler',
    'euler_ancestral',
    'heun',
    'dpm_2',
    'dpm_2_ancestral',
    'lms',
    'dpmpp_2s_ancestral',
    'dpmpp_sde',
    'dpmpp_2m',
    'dpmpp_2m_sde',
    'dpmpp_3m_sde',
    'er_sde',
    'uni_pc',
    'res_multistep',
  ],
  schedulers: ['normal', 'karras', 'exponential', 'sgm_uniform', 'simple', 'ddim_uniform', 'beta'],
};

function uniqSorted(arr) {
  const seen = new Set();
  const out = [];
  for (const raw of arr) {
    const s = (raw || '').trim();
    if (!s) continue;
    const key = s.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(s);
  }
  return out.sort((a, b) => a.localeCompare(b, undefined, { sensitivity: 'base' }));
}

function filterLorasByArch(names, mode, enabled) {
  if (!enabled) return names;
  const preferred = mode === 'Checkpoint' ? 'illustrious' : 'anima';
  const excluded = mode === 'Checkpoint' ? 'anima' : 'illustrious';
  const cands = names.filter((n) => !n.toLowerCase().includes(excluded));
  const matches = cands.filter((n) => n.toLowerCase().includes(preferred));
  return matches.length ? matches : cands;
}

export function openWorkflowConfigModal({
  settings,
  cachedCatalog,
  baseUrl,
  initialTab = 'workflows',
  onCatalogUpdated,
  onSaved,
}) {
  let catalog = cachedCatalog || { ...FALLBACK_CATALOG };
  const draftWorkflows = JSON.parse(JSON.stringify(settings.workflows || []));
  const draftProfiles = JSON.parse(JSON.stringify(settings.loraProfiles || []));
  const draftCategories = [...(settings.loraCategories || [])];
  const getSnapshot = () =>
    JSON.stringify({
      workflows: draftWorkflows,
      loraProfiles: draftProfiles,
      loraCategories: draftCategories,
    });
  const initialSnapshot = getSnapshot();
  const isDirty = () => getSnapshot() !== initialSnapshot;

  let activeTab = initialTab; // 'workflows' | 'loras'
  let selectedWfIdx = draftWorkflows.length ? 0 : -1;
  let selectedLoraIdx = draftProfiles.length ? 0 : -1;
  let autoFilterLora = true;
  let modelExpanded = false;
  let promptExpanded = false;
  let samplingExpanded = false;
  let catManagerOpen = false;
  let globalSearch = '';
  let globalCatFilter = Bridge.resolveLoraCategory(draftCategories, { allowNone: true }) || '__all__';
  let pendingCatalogRender = false;
  const renameTargetByProfile = new WeakMap();

  const dirtyBadge = document.createElement('span');
  dirtyBadge.className = 'badge badge-warn';
  dirtyBadge.textContent = '未保存';
  dirtyBadge.style.display = 'none';

  const syncDirtyUi = () => {
    dirtyBadge.style.display = isDirty() ? '' : 'none';
  };

  function findProfile(loraName) {
    const key = (loraName || '').trim().toLowerCase();
    if (!key) return null;
    return draftProfiles.find((p) => (p.loraName || '').trim().toLowerCase() === key) || null;
  }

  function ensureProfile(loraName) {
    const trimmed = (loraName || '').trim();
    if (!trimmed) return null;
    let p = findProfile(trimmed);
    if (!p) {
      const defStr = trimmed.toLowerCase().includes('illustrious') ? 0.8 : 1.0;
      p = {
        loraName: trimmed,
        alias: '',
        category: '',
        triggerWords: '',
        defaultStrengthModel: defStr,
        defaultStrengthClip: defStr,
      };
      draftProfiles.push(p);
    }
    return p;
  }

  function allKnownLoras() {
    return uniqSorted([
      ...(catalog.loras || []),
      ...draftProfiles.map((p) => p.loraName),
      ...draftWorkflows.flatMap((w) => (w.loras || []).map((l) => l.loraName)),
    ]);
  }

  function buildLoraPickerItems(names) {
    return names.map((name) => {
      const p = findProfile(name);
      const alias = p?.alias?.trim() || '';
      const category = p?.category?.trim() || '';
      const trigger = p?.triggerWords?.trim() || '';
      return {
        value: name,
        label: alias || name,
        sub: alias ? name : '',
        category,
        searchText: `${alias} ${name} ${category} ${trigger}`.toLowerCase(),
      };
    });
  }

  function allKnownCheckpoints() {
    return uniqSorted([
      ...(catalog.checkpoints || []),
      ...draftWorkflows.map((w) => w.checkpointName),
    ]);
  }

  function allKnownUnets() {
    return uniqSorted([...(catalog.unets || []), ...draftWorkflows.map((w) => w.unetName)]);
  }

  function allKnownClips() {
    return uniqSorted([...(catalog.clips || []), ...draftWorkflows.map((w) => w.clipName)]);
  }

  function allKnownVaes() {
    return uniqSorted([...(catalog.vaes || []), ...draftWorkflows.map((w) => w.vaeName)]);
  }

  function countWorkflowRefs(loraName) {
    const key = (loraName || '').trim().toLowerCase();
    if (!key) return [];
    return draftWorkflows
      .filter((w) => (w.loras || []).some((l) => (l.loraName || '').trim().toLowerCase() === key))
      .map((w) => w.name);
  }

  const wrap = document.createElement('div');
  wrap.className = 'col grow';
  wrap.style.minHeight = '0';
  wrap.style.gap = '10px';

  wrap.innerHTML = `
    <div class="tabs-card grow" style="min-height: 0;">
      <div class="tab-bar">
        <button class="tab-btn" data-tab="workflows">工作流 API</button>
        <button class="tab-btn" data-tab="loras">全局 LoRA 管理</button>
      </div>

      <!-- 页签 1：工作流 API -->
      <div class="tab-pane" data-pane="workflows" style="padding: 10px;">
        <div style="display:grid; grid-template-columns: 230px minmax(0, 1fr); gap: 12px; flex: 1; min-height: 0;">
          <!-- 左：工作流列表 -->
          <div class="card">
            <div class="card-head" style="padding: 7px 10px;">
              <span class="card-title">工作流列表</span>
            </div>
            <div class="row-wrap" style="padding: 6px 8px; gap: 4px; border-bottom: 1px solid var(--line-soft);">
              <button id="wf-add" class="btn btn-sm btn-primary">+ 新建</button>
              <button id="wf-dup" class="btn btn-sm">复制</button>
              <button id="wf-del" class="btn btn-sm">删除</button>
              <button id="wf-up" class="btn btn-sm" title="上移">↑</button>
              <button id="wf-down" class="btn btn-sm" title="下移">↓</button>
            </div>
            <div id="wf-list" class="card-body scroll-stable" style="padding: 4px;"></div>
            <div style="padding: 7px 8px; border-top: 1px solid var(--line-soft);">
              <button id="wf-import" class="btn btn-sm" style="width: 100%;">从旧版 API .json 导入…</button>
            </div>
          </div>

          <!-- 右：工作流编辑区 -->
          <div id="wf-editor" class="scroll-stack" style="padding-right: 4px;"></div>
        </div>
      </div>

      <!-- 页签 2：全局 LoRA 管理 -->
      <div class="tab-pane" data-pane="loras" style="padding: 10px;">
        <div style="display:grid; grid-template-columns: 295px minmax(0, 1fr); gap: 12px; flex: 1; min-height: 0;">
          <!-- 左：全局 LoRA 列表 -->
          <div class="card">
            <div class="card-head" style="padding: 7px 10px;">
              <div class="row">
                <span class="card-title">全局 LoRA 库</span>
                <span id="gl-count" class="badge badge-accent">0 个</span>
              </div>
            </div>
            <div class="col" style="padding: 7px 8px; gap: 6px; border-bottom: 1px solid var(--line-soft);">
              <div class="row-wrap" style="gap: 5px;">
                <button id="gl-add" class="btn btn-sm btn-primary">+ 添加 LoRA</button>
                <button id="gl-del" class="btn btn-sm">删除</button>
                <button id="gl-cats" class="btn btn-sm">管理分类</button>
              </div>
              <div class="row" style="gap: 6px;">
                <input id="gl-search" class="grow" type="text" placeholder="搜索路径、别名或触发词…" />
                <select id="gl-cat-filter" style="width: 96px;"></select>
              </div>
            </div>
            <div id="gl-cat-panel" class="cat-manager-panel" style="display:none;">
              <div class="row" style="gap: 5px;">
                <input id="gl-cat-input" class="grow" type="text" placeholder="输入新分类，回车添加…" style="height: 26px; font-size: 12px;" />
                <button id="gl-cat-add" class="btn btn-sm btn-primary">添加</button>
                <button id="gl-cat-close" class="btn btn-sm">收起</button>
              </div>
              <div id="gl-cat-chips" class="cat-chip-list"></div>
            </div>
            <div id="gl-list" class="card-body scroll-stable" style="padding: 4px;"></div>
          </div>

          <!-- 右：选中 LoRA 详情编辑 -->
          <div id="gl-editor" class="scroll-stack" style="padding-right: 4px;"></div>
        </div>
      </div>
    </div>
  `;

  const $ = (sel) => wrap.querySelector(sel);

  function switchTab(tab) {
    closeActivePicker();
    activeTab = tab;
    wrap.querySelectorAll('.tab-btn').forEach((b) => b.classList.toggle('active', b.dataset.tab === tab));
    wrap.querySelectorAll('.tab-pane').forEach((p) => p.classList.toggle('active', p.dataset.pane === tab));
    if (tab === 'workflows') {
      renderWfList();
      renderWfEditor();
    } else {
      renderGlCategoryFilter();
      renderGlList();
      renderGlEditor();
    }
  }

  wrap.querySelectorAll('.tab-btn').forEach((b) => {
    b.onclick = () => switchTab(b.dataset.tab);
  });

  // ==================== Tab 1: 工作流 API ====================
  function renderWfList() {
    const list = $('#wf-list');
    list.innerHTML = '';
    draftWorkflows.forEach((w, idx) => {
      const div = document.createElement('div');
      div.className = `list-item ${idx === selectedWfIdx ? 'selected' : ''}`;
      div.style.padding = '6px 8px';
      const activeLoras = (w.loras || []).filter((l) => l.enabled && l.loraName).length;
      div.innerHTML = `
        <span class="grow" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">${escapeHtml(w.name || '(未命名)')}</span>
        ${activeLoras ? `<span class="badge badge-accent">${activeLoras}L</span>` : ''}
      `;
      div.onclick = () => {
        closeActivePicker();
        selectedWfIdx = idx;
        renderWfList();
        renderWfEditor();
      };
      list.appendChild(div);
    });
  }

  function renderWfEditor() {
    closeActivePicker();
    const ed = $('#wf-editor');
    if (selectedWfIdx < 0 || !draftWorkflows[selectedWfIdx]) {
      ed.innerHTML = `<div class="preview-placeholder" style="margin:auto;">点击左侧「+ 新建」创建工作流，或「从旧版 API .json 导入…」</div>`;
      return;
    }

    const w = draftWorkflows[selectedWfIdx];
    const isCkpt = w.loaderMode === 'Checkpoint';
    const isModelMissing = () => (isCkpt ? !(w.checkpointName || '').trim() : !(w.unetName || '').trim());
    const formatModelSummary = () =>
      isCkpt
        ? `Checkpoint · ${w.checkpointName || '(未选)'}`
        : `UNet 分离 · ${w.unetName || '(未选)'}`;
    const formatPromptSummary = () => {
      const pos = (w.positiveTemplate || '').trim();
      return pos || '（未设置默认模板）';
    };
    const formatSamplingSummary = () =>
      `${w.samplerName} / ${w.scheduler} · 去噪 ${w.denoise}`;
    const activeLoraCount = (w.loras || []).filter((l) => l.enabled !== false && l.loraName).length;

    ed.innerHTML = `
      <!-- 1. 常用核心参数：名称 / 前缀 + 宽 / 互换 / 高 / 步数 / CFG -->
      <div class="card">
        <div class="card-body col" style="padding: 10px 12px; gap: 8px;">
          <div class="form-grid-4" style="--label-w: 64px;">
            <span class="field-label">名称</span>
            <input data-k="name" type="text" value="${escapeHtml(w.name)}" />
            <span class="field-label">保存前缀</span>
            <input data-k="filenamePrefix" type="text" value="${escapeHtml(w.filenamePrefix)}" />
          </div>
          <div style="display:grid; grid-template-columns: 64px minmax(0,1fr) auto 38px minmax(0,1fr) 38px minmax(0,1fr) 36px minmax(0,1fr); gap: 8px 8px; align-items: center;">
            <span class="field-label" style="text-align:right;">宽度</span>
            <input data-k="width" type="number" step="64" value="${w.width}" style="width:100%; min-width:0;" />
            <button id="wf-swap-wh" type="button" class="btn btn-icon" title="互换宽高">⇄</button>
            <span class="field-label" style="text-align:right;">高度</span>
            <input data-k="height" type="number" step="64" value="${w.height}" style="width:100%; min-width:0;" />
            <span class="field-label" style="text-align:right;">步数</span>
            <input data-k="steps" type="number" min="1" value="${w.steps}" style="width:100%; min-width:0;" />
            <span class="field-label" style="text-align:right;">CFG</span>
            <input data-k="cfg" type="number" step="0.5" value="${w.cfg}" style="width:100%; min-width:0;" />
          </div>
        </div>
      </div>

      <!-- 2. LoRA 配置（占据主要工作区） -->
      <div class="card" style="flex: 1 0 auto; min-height: 290px;">
        <div class="card-head" style="padding: 8px 12px;">
          <div class="row">
            <span class="card-title">LoRA 配置</span>
            <span id="wf-lora-badge" class="badge badge-accent">${activeLoraCount} 已启用</span>
          </div>
          <div class="row" style="gap: 10px;">
            <label class="check-label" style="font-size: 12px;" title="Checkpoint 模式筛选 illustrious，UNet 模式筛选 anima">
              <input id="wf-auto-filter" type="checkbox" ${autoFilterLora ? 'checked' : ''} />按架构过滤
            </label>
            <button id="wf-add-lora" class="btn btn-sm btn-soft">+ 添加 LoRA</button>
          </div>
        </div>
        <div id="wf-lora-list" class="card-body col" style="padding: 10px 12px; gap: 8px;"></div>
      </div>

      <!-- 3. 底模架构与模型（低频，默认收起） -->
      <details id="wf-model-details" class="collapse-card" ${modelExpanded ? 'open' : ''}>
        <summary>
          <div class="row" style="flex-shrink: 0;">
            <span class="collapse-caret">▶</span>
            <span class="card-title">底模架构与模型</span>
          </div>
          <span id="wf-model-summary" class="sub-text mono ${isModelMissing() ? 'text-warn' : ''}" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap; min-width:0; text-align:right;">${escapeHtml(formatModelSummary())}</span>
        </summary>
        <div class="collapse-body">
          <div class="form-grid-4" style="--label-w: 72px;">
            <span class="field-label">底模架构</span>
            <select class="form-span-all" data-k="loaderMode">
              <option value="Checkpoint" ${isCkpt ? 'selected' : ''}>Checkpoint 整合模型（SDXL / Illustrious）</option>
              <option value="UnetSplit" ${!isCkpt ? 'selected' : ''}>UNet + CLIP + VAE 分离加载（Anima / Flux）</option>
            </select>

            ${
              isCkpt
                ? `<span class="field-label">Checkpoint</span>
                   <div id="slot-ckpt" class="form-span-all"></div>`
                : `<span class="field-label">UNet 模型</span>
                   <div id="slot-unet"></div>
                   <span class="field-label">权重精度</span>
                   <div id="slot-dtype"></div>

                   <span class="field-label">CLIP 模型</span>
                   <div id="slot-clip"></div>
                   <span class="field-label">CLIP 类型</span>
                   <div id="slot-cliptype"></div>

                   <span class="field-label">VAE 模型</span>
                   <div id="slot-vae" class="form-span-all"></div>`
            }
          </div>
        </div>
      </details>

      <!-- 4. 默认提示词模板（低频，默认收起） -->
      <details id="wf-prompt-details" class="collapse-card" ${promptExpanded ? 'open' : ''}>
        <summary>
          <div class="row" style="flex-shrink: 0;">
            <span class="collapse-caret">▶</span>
            <span class="card-title">默认提示词模板</span>
          </div>
          <span id="wf-prompt-summary" class="sub-text mono" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap; min-width:0; text-align:right;">${escapeHtml(formatPromptSummary())}</span>
        </summary>
        <div class="collapse-body col" style="gap: 6px;">
          <span class="sub-text">正向模板（可含 Positive Prompt 占位符，留空则直接用主界面队列词）</span>
          <textarea data-k="positiveTemplate" class="mono" rows="3">${escapeHtml(w.positiveTemplate)}</textarea>
          <span class="sub-text">负面模板（可含 Negative Prompt 占位符；主界面留空时直接使用，填写后会与之合并）</span>
          <textarea data-k="negativeTemplate" class="mono" rows="2">${escapeHtml(w.negativeTemplate)}</textarea>
        </div>
      </details>

      <!-- 5. 采样器与高级选项（低频，默认收起） -->
      <details id="wf-sampling-details" class="collapse-card" ${samplingExpanded ? 'open' : ''}>
        <summary>
          <div class="row" style="flex-shrink: 0;">
            <span class="collapse-caret">▶</span>
            <span class="card-title">采样器与高级选项</span>
          </div>
          <span id="wf-sampling-summary" class="sub-text mono" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap; min-width:0; text-align:right;">${escapeHtml(formatSamplingSummary())}</span>
        </summary>
        <div class="collapse-body">
          <div class="form-grid-4" style="--label-w: 58px;">
            <span class="field-label">采样器</span>
            <div id="slot-sampler"></div>
            <span class="field-label">调度器</span>
            <div id="slot-scheduler"></div>

            <span class="field-label">去噪</span>
            <input data-k="denoise" type="number" step="0.05" min="0" max="1" value="${w.denoise}" />
          </div>
        </div>
      </details>
    `;

    // 记录折叠展开状态，切换工作流时不乱跳
    ed.querySelector('#wf-model-details').ontoggle = (e) => {
      modelExpanded = e.target.open;
    };
    ed.querySelector('#wf-prompt-details').ontoggle = (e) => {
      promptExpanded = e.target.open;
    };
    ed.querySelector('#wf-sampling-details').ontoggle = (e) => {
      samplingExpanded = e.target.open;
    };

    const updateModelSummary = () => {
      const el = ed.querySelector('#wf-model-summary');
      if (el) {
        el.textContent = formatModelSummary();
        el.classList.toggle('text-warn', isModelMissing());
      }
    };
    const updatePromptSummary = () => {
      const el = ed.querySelector('#wf-prompt-summary');
      if (el) el.textContent = formatPromptSummary();
    };
    const updateSamplingSummary = () => {
      const el = ed.querySelector('#wf-sampling-summary');
      if (el) el.textContent = formatSamplingSummary();
    };
    const updateLoraBadge = () => {
      const el = ed.querySelector('#wf-lora-badge');
      if (el) {
        const cnt = (w.loras || []).filter((l) => l.enabled !== false && l.loraName).length;
        el.textContent = `${cnt} 已启用`;
      }
    };

    ed.querySelector('#wf-swap-wh').onclick = () => {
      const tmp = w.width;
      w.width = w.height;
      w.height = tmp;
      const wIn = ed.querySelector('[data-k="width"]');
      const hIn = ed.querySelector('[data-k="height"]');
      if (wIn) wIn.value = w.width;
      if (hIn) hIn.value = w.height;
      syncDirtyUi();
    };

    // 绑定普通输入框
    ed.querySelectorAll('[data-k]').forEach((el) => {
      const key = el.dataset.k;
      const sync = () => {
        if (el.type === 'number') {
          const num = parseFloat(el.value);
          if (!Number.isNaN(num)) {
            w[key] = ['width', 'height', 'steps'].includes(key) ? Math.round(num) : num;
          }
        } else {
          w[key] = el.value;
        }
        if (key === 'name') renderWfList();
        if (key === 'loaderMode') renderWfEditor();
        if (key === 'positiveTemplate') updatePromptSummary();
        if (key === 'denoise') updateSamplingSummary();
        syncDirtyUi();
      };
      if (el.tagName === 'SELECT') {
        el.onchange = sync;
      } else {
        el.oninput = sync;
      }
    });

    // 挂载所有真正的 SearchPicker 下拉框
    if (isCkpt) {
      ed.querySelector('#slot-ckpt').appendChild(
        createSearchPicker({
          value: w.checkpointName,
          items: allKnownCheckpoints(),
          placeholder: '选择 Checkpoint 模型…',
          onChange: (val) => {
            w.checkpointName = val;
            updateModelSummary();
            syncDirtyUi();
          },
        })
      );
    } else {
      ed.querySelector('#slot-unet').appendChild(
        createSearchPicker({
          value: w.unetName,
          items: allKnownUnets(),
          placeholder: '选择 UNet 模型…',
          onChange: (val) => {
            w.unetName = val;
            updateModelSummary();
            syncDirtyUi();
          },
        })
      );
      ed.querySelector('#slot-dtype').appendChild(
        createSearchPicker({
          value: w.weightDtype || 'default',
          items: catalog.weightDtypes || FALLBACK_CATALOG.weightDtypes,
          placeholder: 'default',
          onChange: (val) => {
            w.weightDtype = val;
            syncDirtyUi();
          },
        })
      );
      ed.querySelector('#slot-clip').appendChild(
        createSearchPicker({
          value: w.clipName,
          items: allKnownClips(),
          placeholder: '选择 CLIP 模型…',
          onChange: (val) => {
            w.clipName = val;
            syncDirtyUi();
          },
        })
      );
      ed.querySelector('#slot-cliptype').appendChild(
        createSearchPicker({
          value: w.clipType || 'stable_diffusion',
          items: catalog.clipTypes || FALLBACK_CATALOG.clipTypes,
          placeholder: 'stable_diffusion',
          onChange: (val) => {
            w.clipType = val;
            syncDirtyUi();
          },
        })
      );
      ed.querySelector('#slot-vae').appendChild(
        createSearchPicker({
          value: w.vaeName,
          items: allKnownVaes(),
          placeholder: '选择 VAE 模型…',
          onChange: (val) => {
            w.vaeName = val;
            syncDirtyUi();
          },
        })
      );
    }

    ed.querySelector('#slot-sampler').appendChild(
      createSearchPicker({
        value: w.samplerName,
        items: catalog.samplers || FALLBACK_CATALOG.samplers,
        placeholder: '选择采样器…',
        onChange: (val) => {
          w.samplerName = val;
          updateSamplingSummary();
          syncDirtyUi();
        },
      })
    );
    ed.querySelector('#slot-scheduler').appendChild(
      createSearchPicker({
        value: w.scheduler,
        items: catalog.schedulers || FALLBACK_CATALOG.schedulers,
        placeholder: '选择调度器…',
        onChange: (val) => {
          w.scheduler = val;
          updateSamplingSummary();
          syncDirtyUi();
        },
      })
    );

    // 渲染 LoRA 挂载链
    const loraHost = ed.querySelector('#wf-lora-list');
    const renderLoras = () => {
      w.loras = w.loras || [];
      loraHost.innerHTML = '';
      if (!w.loras.length) {
        loraHost.innerHTML = `<div class="sub-text">未挂载 LoRA，点击右上角「+ 添加 LoRA」挂载。</div>`;
        return;
      }

      const candidates = filterLorasByArch(allKnownLoras(), w.loaderMode, autoFilterLora);
      const pickerItems = buildLoraPickerItems(candidates);

      w.loras.forEach((l, li) => {
        const card = document.createElement('div');
        card.className = 'lora-card';

        const topRow = document.createElement('div');
        topRow.style.display = 'grid';
        topRow.style.gridTemplateColumns = isCkpt
          ? 'auto minmax(0, 1fr) auto 58px auto 58px auto'
          : 'auto minmax(0, 1fr) auto 58px auto';
        topRow.style.gap = '6px';
        topRow.style.alignItems = 'center';

        const chk = document.createElement('input');
        chk.type = 'checkbox';
        chk.checked = l.enabled !== false;
        chk.style.accentColor = 'var(--accent)';
        chk.onchange = () => {
          l.enabled = chk.checked;
          updateLoraBadge();
          renderWfList();
          syncDirtyUi();
        };

        const smLabel = document.createElement('span');
        smLabel.className = 'sub-text';
        smLabel.textContent = '模型';
        const smIn = document.createElement('input');
        smIn.type = 'number';
        smIn.step = '0.05';
        smIn.value = l.strengthModel;
        smIn.oninput = () => {
          l.strengthModel = parseFloat(smIn.value) || 0;
          syncDirtyUi();
        };

        const scLabel = document.createElement('span');
        scLabel.className = 'sub-text';
        scLabel.textContent = 'CLIP';
        const scIn = document.createElement('input');
        scIn.type = 'number';
        scIn.step = '0.05';
        scIn.value = l.strengthClip;
        scIn.oninput = () => {
          l.strengthClip = parseFloat(scIn.value) || 0;
          syncDirtyUi();
        };

        const rmBtn = document.createElement('button');
        rmBtn.className = 'btn btn-sm';
        rmBtn.textContent = '移除';
        rmBtn.title = '仅从当前工作流移除挂载，不会删除全局 LoRA 库里的触发词与别名';
        rmBtn.onclick = () => {
          w.loras.splice(li, 1);
          updateLoraBadge();
          renderWfList();
          renderLoras();
          syncDirtyUi();
        };

        // 触发词行（实时联动全局 LoRA 库）
        const trigRow = document.createElement('div');
        trigRow.className = 'row';
        trigRow.style.paddingLeft = '20px';
        const trigLabel = document.createElement('span');
        trigLabel.className = 'sub-text';
        trigLabel.textContent = '触发词';
        const trigIn = document.createElement('input');
        trigIn.type = 'text';
        trigIn.className = 'grow mono';
        trigIn.placeholder = '全局触发词（所有使用该 LoRA 的工作流共享）';
        const curProfile = findProfile(l.loraName);
        trigIn.value = curProfile?.triggerWords || '';
        trigIn.disabled = !l.loraName?.trim();
        trigIn.oninput = () => {
          const prof = ensureProfile(l.loraName);
          if (prof) prof.triggerWords = trigIn.value;
          syncDirtyUi();
        };
        trigRow.append(trigLabel, trigIn);

        const picker = createSearchPicker({
          value: l.loraName,
          items: pickerItems,
          categories: draftCategories,
          getInitialCategory: () => Bridge.resolveLoraCategory(draftCategories),
          onCategoryChange: (cat) => Bridge.setLoraCategoryFilter(cat),
          placeholder: '点击选择或搜索 LoRA（支持别名/分类）…',
          searchPlaceholder: '输入路径、别名或分类过滤 LoRA…',
          onChange: (val) => {
            l.loraName = val;
            const prof = ensureProfile(val);
            if (prof) {
              l.strengthModel = prof.defaultStrengthModel;
              l.strengthClip = prof.defaultStrengthClip;
              smIn.value = l.strengthModel;
              scIn.value = l.strengthClip;
              trigIn.value = prof.triggerWords || '';
              trigIn.disabled = false;
            }
            updateLoraBadge();
            renderWfList();
            syncDirtyUi();
          },
        });

        if (isCkpt) {
          topRow.append(chk, picker, smLabel, smIn, scLabel, scIn, rmBtn);
        } else {
          topRow.append(chk, picker, smLabel, smIn, rmBtn);
        }
        card.append(topRow, trigRow);
        loraHost.appendChild(card);
      });
    };

    renderLoras();

    ed.querySelector('#wf-auto-filter').onchange = (e) => {
      autoFilterLora = e.target.checked;
      renderLoras();
    };

    ed.querySelector('#wf-add-lora').onclick = () => {
      w.loras = w.loras || [];
      const defStr = isCkpt ? 0.8 : 1.0;
      w.loras.push({ enabled: true, loraName: '', strengthModel: defStr, strengthClip: defStr });
      renderLoras();
      syncDirtyUi();
    };
  }

  $('#wf-add').onclick = () => {
    draftWorkflows.push({
      id: crypto.randomUUID().replace(/-/g, ''),
      name: `工作流 ${draftWorkflows.length + 1}`,
      filenamePrefix: 'output/',
      loaderMode: 'Checkpoint',
      checkpointName: '',
      unetName: '',
      weightDtype: 'default',
      clipName: '',
      clipType: 'stable_diffusion',
      clipDevice: 'default',
      vaeName: '',
      width: 832,
      height: 1216,
      steps: 20,
      cfg: 5.0,
      samplerName: 'euler_ancestral',
      scheduler: 'karras',
      denoise: 1.0,
      positiveTemplate: 'masterpiece, best quality',
      negativeTemplate: 'bad quality, worst quality',
      loras: [],
    });
    selectedWfIdx = draftWorkflows.length - 1;
    renderWfList();
    renderWfEditor();
    syncDirtyUi();
  };

  $('#wf-dup').onclick = () => {
    if (selectedWfIdx < 0 || !draftWorkflows[selectedWfIdx]) return;
    const copy = JSON.parse(JSON.stringify(draftWorkflows[selectedWfIdx]));
    copy.id = crypto.randomUUID().replace(/-/g, '');
    copy.name = `${copy.name} (副本)`;
    draftWorkflows.splice(selectedWfIdx + 1, 0, copy);
    selectedWfIdx += 1;
    renderWfList();
    renderWfEditor();
    syncDirtyUi();
  };

  $('#wf-del').onclick = () => {
    if (selectedWfIdx < 0) return;
    draftWorkflows.splice(selectedWfIdx, 1);
    selectedWfIdx = Math.min(selectedWfIdx, draftWorkflows.length - 1);
    renderWfList();
    renderWfEditor();
    syncDirtyUi();
  };

  $('#wf-up').onclick = () => {
    if (selectedWfIdx > 0) {
      [draftWorkflows[selectedWfIdx - 1], draftWorkflows[selectedWfIdx]] = [
        draftWorkflows[selectedWfIdx],
        draftWorkflows[selectedWfIdx - 1],
      ];
      selectedWfIdx -= 1;
      renderWfList();
      syncDirtyUi();
    }
  };

  $('#wf-down').onclick = () => {
    if (selectedWfIdx >= 0 && selectedWfIdx < draftWorkflows.length - 1) {
      [draftWorkflows[selectedWfIdx + 1], draftWorkflows[selectedWfIdx]] = [
        draftWorkflows[selectedWfIdx],
        draftWorkflows[selectedWfIdx + 1],
      ];
      selectedWfIdx += 1;
      renderWfList();
      syncDirtyUi();
    }
  };

  $('#wf-import').onclick = async () => {
    try {
      const picked = await openDialog({
        multiple: false,
        filters: [{ name: 'ComfyUI API JSON', extensions: ['json'] }],
      });
      if (!picked) return;
      const wf = await invoke('batch_import_workflow_file', { path: picked });
      draftWorkflows.push(wf);
      selectedWfIdx = draftWorkflows.length - 1;
      renderWfList();
      renderWfEditor();
      syncDirtyUi();
      toast(`已导入工作流「${wf.name}」`, 'ok');
    } catch (err) {
      toast(`导入失败：${err}`, 'error');
    }
  };

  // ==================== Tab 2: 全局 LoRA 管理（左列表 + 右详情，告别挤压重叠！） ====================
  function renderGlCategoryFilter() {
    const sel = $('#gl-cat-filter');
    const prev = Bridge.resolveLoraCategory(draftCategories, { allowNone: true }) || '__all__';
    sel.innerHTML =
      `<option value="__all__">全部分类</option><option value="__none__">未分类</option>` +
      draftCategories
        .map((c) => `<option value="${escapeHtml(c)}">${escapeHtml(c)}</option>`)
        .join('');
    sel.value = ['__all__', '__none__', ...draftCategories].includes(prev) ? prev : '__all__';
    globalCatFilter = sel.value;
  }

  function getFilteredProfileIndices() {
    const tokens = globalSearch.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const indices = [];
    draftProfiles.forEach((p, idx) => {
      const cat = (p.category || '').trim();
      if (globalCatFilter === '__none__' && cat) return;
      if (
        globalCatFilter !== '__all__' &&
        globalCatFilter !== '__none__' &&
        cat.toLowerCase() !== globalCatFilter.toLowerCase()
      ) {
        return;
      }
      const hay = `${p.loraName} ${p.alias} ${cat} ${p.triggerWords}`.toLowerCase();
      if (tokens.every((t) => hay.includes(t))) indices.push(idx);
    });
    return indices;
  }

  function renderGlList() {
    const indices = getFilteredProfileIndices();
    $('#gl-count').textContent = `${indices.length} / ${draftProfiles.length} 个`;
    const list = $('#gl-list');
    list.innerHTML = '';

    if (!indices.length) {
      list.innerHTML = `<div class="preview-placeholder">暂无匹配的 LoRA</div>`;
      return;
    }

    for (const idx of indices) {
      const p = draftProfiles[idx];
      const refs = countWorkflowRefs(p.loraName);
      const title = p.alias?.trim() || p.loraName || '(未设置路径)';
      const row = document.createElement('div');
      row.className = `list-item ${idx === selectedLoraIdx ? 'selected' : ''}`;
      row.style.flexDirection = 'column';
      row.style.alignItems = 'stretch';
      row.style.gap = '2px';
      row.style.padding = '7px 9px';
      row.innerHTML = `
        <div class="row" style="gap: 6px;">
          <span class="grow" style="font-weight: 600; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">${escapeHtml(title)}</span>
          ${p.category ? `<span class="badge">${escapeHtml(p.category)}</span>` : ''}
          ${refs.length ? `<span class="badge badge-accent">${refs.length}引用</span>` : ''}
        </div>
        <div class="sub-text mono" style="font-size: 11px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
          ${escapeHtml(p.loraName || '(点击右侧选择文件)')}
        </div>
      `;
      row.onclick = () => {
        closeActivePicker();
        selectedLoraIdx = idx;
        renderGlList();
        renderGlEditor();
      };
      list.appendChild(row);
    }
  }

  function renderGlEditor() {
    closeActivePicker();
    const ed = $('#gl-editor');
    if (selectedLoraIdx < 0 || !draftProfiles[selectedLoraIdx]) {
      ed.innerHTML = `<div class="preview-placeholder" style="margin:auto;">在左侧选择一个 LoRA 进行管理，或点击「+ 添加 LoRA」。</div>`;
      return;
    }

    const p = draftProfiles[selectedLoraIdx];
    const refs = countWorkflowRefs(p.loraName);
    let renameTarget = renameTargetByProfile.has(p) ? renameTargetByProfile.get(p) : p.loraName;

    ed.innerHTML = `
      <div class="card">
        <div class="card-head" style="padding: 8px 12px;">
          <span class="card-title">LoRA 文件路径与改名迁移</span>
        </div>
        <div class="card-body" style="padding: 10px 12px;">
          <div style="display:grid; grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr) auto; gap: 8px; align-items: center;">
            <input class="mono" type="text" readonly value="${escapeHtml(p.loraName)}" title="当前路径（ComfyUI 相对路径）" placeholder="当前路径" style="width:100%; min-width:0; background: var(--card-head);" />
            <span class="sub-text" style="font-weight: 700;">→</span>
            <div id="gl-rename-slot" style="min-width:0;"></div>
            <button id="gl-rename-btn" class="btn btn-sm" style="white-space: nowrap;" title="硬盘上的 LoRA 改名或移动目录后，选择新文件一键同步到全部工作流">改名并同步工作流</button>
          </div>
        </div>
      </div>

      <div class="card">
        <div class="card-head" style="padding: 8px 12px;">
          <span class="card-title">别名、分类、默认权重与全局触发词</span>
        </div>
        <div class="card-body col" style="padding: 10px 12px; gap: 10px;">
          <div class="form-grid-4" style="--label-w: 84px;">
            <span class="field-label">显示别名</span>
            <input id="gl-alias" type="text" value="${escapeHtml(p.alias)}" placeholder="好记的中文/短名" />
            <span class="field-label">分类</span>
            <select id="gl-cat">
              <option value="">（未分类）</option>
              ${draftCategories
                .map(
                  (c) =>
                    `<option value="${escapeHtml(c)}" ${
                      (p.category || '').toLowerCase() === c.toLowerCase() ? 'selected' : ''
                    }>${escapeHtml(c)}</option>`
                )
                .join('')}
            </select>

            <span class="field-label">默认模型权重</span>
            <input id="gl-sm" type="number" step="0.05" value="${p.defaultStrengthModel}" />
            <span class="field-label">默认 CLIP 权重</span>
            <input id="gl-sc" type="number" step="0.05" value="${p.defaultStrengthClip}" />
          </div>

          <div class="col" style="gap: 4px;">
            <span class="sub-text">全局触发词（所有挂载此 LoRA 的工作流提交时自动拼入正向词）</span>
            <textarea id="gl-trigger" class="mono" rows="4">${escapeHtml(p.triggerWords)}</textarea>
          </div>
        </div>
      </div>

      <div class="card">
        <div class="card-head" style="padding: 8px 12px;">
          <span class="card-title">工作流引用情况</span>
        </div>
        <div class="card-body sub-text" style="padding: 10px 12px;">
          ${refs.length ? `正被 ${refs.length} 个工作流引用：${escapeHtml(refs.join('、'))}` : '当前没有任何工作流挂载此 LoRA。'}
        </div>
      </div>
    `;

    ed.querySelector('#gl-rename-slot').appendChild(
      createSearchPicker({
        value: renameTarget,
        items: allKnownLoras(),
        placeholder: '选择或输入新的 LoRA 路径…',
        onChange: (val) => {
          renameTarget = val;
          renameTargetByProfile.set(p, val);
          // 新增空白条目时直接填入路径，避免忘记点「改名并同步工作流」导致保存时丢失
          if (!(p.loraName || '').trim() && (val || '').trim()) {
            const trimmed = val.trim();
            const dup = draftProfiles.some(
              (other, i) => i !== selectedLoraIdx && (other.loraName || '').trim().toLowerCase() === trimmed.toLowerCase()
            );
            if (dup) {
              toast('全局 LoRA 库中已存在相同路径，请直接编辑原有条目', 'error');
              return;
            }
            p.loraName = trimmed;
            renameTargetByProfile.delete(p);
            renderGlList();
            renderGlEditor();
            syncDirtyUi();
          }
        },
      })
    );

    ed.querySelector('#gl-rename-btn').onclick = () => {
      const next = (renameTarget || '').trim();
      if (!next) return;
      const dup = draftProfiles.some(
        (other, i) => i !== selectedLoraIdx && (other.loraName || '').trim().toLowerCase() === next.toLowerCase()
      );
      if (dup) {
        toast('目标路径已存在于全局 LoRA 库中，请先合并或删除重复条目', 'error');
        return;
      }
      const old = (p.loraName || '').trim();
      p.loraName = next;
      renameTargetByProfile.delete(p);
      if (old) {
        for (const wf of draftWorkflows) {
          for (const l of wf.loras || []) {
            if ((l.loraName || '').trim().toLowerCase() === old.toLowerCase()) {
              l.loraName = next;
            }
          }
        }
      }
      renderGlList();
      renderGlEditor();
      syncDirtyUi();
      toast('已更新路径并同步到全部引用工作流', 'ok');
    };

    ed.querySelector('#gl-alias').oninput = (e) => {
      p.alias = e.target.value;
      renderGlList();
      syncDirtyUi();
    };
    ed.querySelector('#gl-cat').onchange = (e) => {
      p.category = e.target.value;
      renderGlList();
      syncDirtyUi();
    };
    ed.querySelector('#gl-sm').oninput = (e) => {
      p.defaultStrengthModel = parseFloat(e.target.value) || 0;
      syncDirtyUi();
    };
    ed.querySelector('#gl-sc').oninput = (e) => {
      p.defaultStrengthClip = parseFloat(e.target.value) || 0;
      syncDirtyUi();
    };
    ed.querySelector('#gl-trigger').oninput = (e) => {
      p.triggerWords = e.target.value;
      syncDirtyUi();
    };
  }

  $('#gl-search').oninput = (e) => {
    globalSearch = e.target.value;
    const vis = getFilteredProfileIndices();
    if (vis.length && !vis.includes(selectedLoraIdx)) {
      selectedLoraIdx = vis[0];
      renderGlEditor();
    }
    renderGlList();
  };
  $('#gl-cat-filter').onchange = (e) => {
    globalCatFilter = e.target.value;
    Bridge.setLoraCategoryFilter(globalCatFilter === '__all__' ? '' : globalCatFilter);
    const vis = getFilteredProfileIndices();
    if (vis.length && !vis.includes(selectedLoraIdx)) {
      selectedLoraIdx = vis[0];
      renderGlEditor();
    }
    renderGlList();
  };

  $('#gl-add').onclick = () => {
    const initialCat =
      globalCatFilter !== '__all__' && globalCatFilter !== '__none__' ? globalCatFilter : '';
    if (globalSearch.trim()) {
      globalSearch = '';
      $('#gl-search').value = '';
    }
    draftProfiles.unshift({
      loraName: '',
      alias: '新 LoRA',
      category: initialCat,
      triggerWords: '',
      defaultStrengthModel: 1.0,
      defaultStrengthClip: 1.0,
    });
    selectedLoraIdx = 0;
    renderGlList();
    renderGlEditor();
    syncDirtyUi();
  };

  $('#gl-del').onclick = () => {
    const vis = getFilteredProfileIndices();
    if (selectedLoraIdx < 0 || !vis.includes(selectedLoraIdx)) {
      toast('请先在当前列表中选中要删除的 LoRA', 'error');
      return;
    }
    const visPos = vis.indexOf(selectedLoraIdx);
    draftProfiles.splice(selectedLoraIdx, 1);
    const nextVis = getFilteredProfileIndices();
    selectedLoraIdx = nextVis.length ? nextVis[Math.min(visPos, nextVis.length - 1)] : -1;
    renderGlList();
    renderGlEditor();
    syncDirtyUi();
  };

  // 内联分类管理面板（替代原生 window.prompt）
  const catPanelEl = $('#gl-cat-panel');
  const catInputEl = $('#gl-cat-input');
  const catChipsEl = $('#gl-cat-chips');

  function renderCatChips() {
    catChipsEl.innerHTML = '';
    if (!draftCategories.length) {
      catChipsEl.innerHTML = `<span class="sub-text" style="font-size:11.5px;">暂无分类，在上方输入名称后按回车添加</span>`;
      return;
    }
    for (const cat of draftCategories) {
      const chip = document.createElement('span');
      chip.className = 'cat-chip';
      chip.innerHTML = `<span>${escapeHtml(cat)}</span><button type="button" class="cat-chip-del" title="删除分类「${escapeHtml(cat)}」">×</button>`;
      chip.querySelector('button').onclick = () => {
        const idx = draftCategories.findIndex((c) => c.toLowerCase() === cat.toLowerCase());
        if (idx >= 0) {
          draftCategories.splice(idx, 1);
          for (const prof of draftProfiles) {
            if ((prof.category || '').trim().toLowerCase() === cat.toLowerCase()) {
              prof.category = '';
            }
          }
          renderCatChips();
          renderGlCategoryFilter();
          renderGlList();
          renderGlEditor();
          syncDirtyUi();
        }
      };
      catChipsEl.appendChild(chip);
    }
  }

  function addCategoriesFromInput() {
    const raw = catInputEl.value.trim();
    if (!raw) return;
    const parts = raw
      .split(/[,，]/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (!parts.length) return;
    const next = uniqSorted([...draftCategories, ...parts]);
    draftCategories.length = 0;
    draftCategories.push(...next);
    catInputEl.value = '';
    renderCatChips();
    renderGlCategoryFilter();
    renderGlList();
    renderGlEditor();
    syncDirtyUi();
    catInputEl.focus();
  }

  function setCatManagerOpen(open) {
    catManagerOpen = open;
    catPanelEl.style.display = open ? '' : 'none';
    $('#gl-cats').classList.toggle('btn-soft', open);
    if (open) {
      renderCatChips();
      catInputEl.focus();
    }
  }

  $('#gl-cats').onclick = () => setCatManagerOpen(!catManagerOpen);
  $('#gl-cat-close').onclick = () => setCatManagerOpen(false);
  $('#gl-cat-add').onclick = addCategoriesFromInput;
  catInputEl.onkeydown = (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      addCategoriesFromInput();
    }
  };

  // ==================== ComfyUI /object_info 同步 ====================
  const headerActions = document.createElement('div');
  headerActions.className = 'row';
  headerActions.style.gap = '6px';

  const syncBadge = document.createElement('span');
  syncBadge.className = 'badge';
  syncBadge.textContent = cachedCatalog ? `已缓存 · ${(cachedCatalog.loras || []).length} LoRA` : '同步中…';

  const syncBtn = document.createElement('button');
  syncBtn.className = 'btn btn-sm';
  syncBtn.textContent = '刷新 ComfyUI 模型列表';
  headerActions.append(syncBadge, syncBtn);

  async function syncCatalog(manual = false) {
    syncBtn.disabled = true;
    syncBtn.textContent = '同步中…';
    syncBadge.className = 'badge';
    syncBadge.textContent = '同步中…';
    try {
      const resp = await invoke('batch_fetch_object_info', { baseUrl });
      if (!wrap.isConnected) return;
      syncBtn.title = resp.message || '';
      if (resp.ok && resp.catalog) {
        catalog = resp.catalog;
        onCatalogUpdated?.(catalog);
        const loraCount = (catalog.loras || []).length;
        syncBadge.className = 'badge badge-ok';
        syncBadge.textContent = `已同步 · ${loraCount} LoRA`;
        syncBadge.title = resp.message || '';
        const ae = document.activeElement;
        const editing =
          !manual &&
          (document.querySelector('.picker-popover') ||
            (ae && wrap.contains(ae) && ['INPUT', 'TEXTAREA', 'SELECT'].includes(ae.tagName)));
        if (!editing) {
          pendingCatalogRender = false;
          if (activeTab === 'workflows') renderWfEditor();
          else renderGlEditor();
        } else {
          pendingCatalogRender = true;
        }
      } else {
        syncBadge.className = 'badge badge-danger';
        syncBadge.textContent = '未连接';
        syncBadge.title = resp.message || 'ComfyUI 未响应';
      }
      if (manual) toast(resp.message || '已刷新 ComfyUI 模型列表', resp.ok ? 'ok' : 'error');
    } catch (err) {
      if (!wrap.isConnected) return;
      syncBtn.title = `未连接 ComfyUI：${err}`;
      syncBadge.className = 'badge badge-danger';
      syncBadge.textContent = '未连接';
      syncBadge.title = String(err);
      if (manual) toast(`未连接 ComfyUI：${err}`, 'error');
    } finally {
      if (wrap.isConnected) {
        syncBtn.disabled = false;
        syncBtn.textContent = '刷新 ComfyUI 模型列表';
      }
    }
  }

  wrap.addEventListener('focusout', () => {
    if (!pendingCatalogRender) return;
    setTimeout(() => {
      if (!pendingCatalogRender || !wrap.isConnected) return;
      const ae = document.activeElement;
      const stillEditing =
        document.querySelector('.picker-popover') ||
        (ae && wrap.contains(ae) && ['INPUT', 'TEXTAREA', 'SELECT'].includes(ae.tagName));
      if (!stillEditing) {
        pendingCatalogRender = false;
        if (activeTab === 'workflows') renderWfEditor();
        else renderGlEditor();
      }
    }, 0);
  });

  syncBtn.onclick = () => syncCatalog(true);

  const foot = document.createElement('div');
  foot.className = 'row grow';
  foot.innerHTML = `
    <div id="wc-foot-normal" class="row grow">
      <span class="sub-text grow">提示：工作流移除 LoRA 仅解除挂载，不会删除全局触发词与别名。</span>
      <button id="wc-cancel" class="btn">取消</button>
      <button id="wc-save" class="btn btn-primary" style="padding: 5px 18px;">保存并关闭</button>
    </div>
    <div id="wc-foot-confirm" class="row grow" style="display:none;">
      <span class="text-warn grow">当前有未保存的修改，确定放弃并关闭吗？</span>
      <button id="wc-keep-edit" class="btn">继续编辑</button>
      <button id="wc-discard" class="btn btn-danger">放弃修改</button>
    </div>
  `;
  const footNormal = foot.querySelector('#wc-foot-normal');
  const footConfirm = foot.querySelector('#wc-foot-confirm');

  const showDiscardConfirm = (show) => {
    footNormal.style.display = show ? 'none' : '';
    footConfirm.style.display = show ? '' : 'none';
  };

  foot.querySelector('#wc-cancel').onclick = () => requestCloseModal('cancel');
  foot.querySelector('#wc-keep-edit').onclick = () => showDiscardConfirm(false);
  foot.querySelector('#wc-discard').onclick = () => closeModal();
  const saveBtn = foot.querySelector('#wc-save');
  saveBtn.onclick = async () => {
    if (saveBtn.disabled) return;
    closeActivePicker();
    saveBtn.disabled = true;
    try {
      await onSaved({
        workflows: draftWorkflows,
        loraProfiles: draftProfiles.filter((p) => (p.loraName || '').trim()),
        loraCategories: draftCategories,
      });
      closeModal();
    } catch {
      if (wrap.isConnected) saveBtn.disabled = false;
    }
  };

  showModal({
    title: '工作流 API 与全局 LoRA 配置',
    titleBadgeEl: dirtyBadge,
    headerActionsEl: headerActions,
    bodyEl: wrap,
    footerEl: foot,
    width: 'min(1020px, 95vw)',
    height: 'min(720px, 90vh)',
    flexBody: true,
    beforeClose: (reason) => {
      if (!isDirty()) return true;
      if (reason === 'backdrop') {
        toast('有未保存的修改，请点击「保存并关闭」或「取消」');
        return false;
      }
      showDiscardConfirm(true);
      return false;
    },
  });

  switchTab(activeTab);
  syncCatalog(false);
}

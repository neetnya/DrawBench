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

function normalizeTagKey(raw) {
  const s = String(raw || '')
    .trim()
    .replace(/\\\(/g, '(')
    .replace(/\\\)/g, ')')
    .toLowerCase();
  if (!s) return '';
  return s.startsWith('score_') ? s : s.replace(/_/g, ' ');
}

function parseTagTokens(rawStr) {
  const seen = new Set();
  const out = [];
  for (const part of String(rawStr || '').split(/[,，\r\n]+/)) {
    const t = part.trim();
    if (!t) continue;
    const key = normalizeTagKey(t);
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push(t);
  }
  return out;
}

function parseTagKeySet(rawStr) {
  const keys = new Set();
  for (const part of String(rawStr || '').split(/[,，\r\n]+/)) {
    const key = normalizeTagKey(part);
    if (key) keys.add(key);
  }
  return keys;
}

function clampThreshold(rawVal, min, max, fallback) {
  const n = parseFloat(rawVal);
  if (Number.isNaN(n)) return fallback;
  return Math.min(max, Math.max(min, n));
}

function buildFinalTags(rawTags, removedSet, prefixTokens) {
  const seen = new Set();
  const out = [];
  for (const p of prefixTokens) {
    const key = normalizeTagKey(p);
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push(p);
  }
  for (const raw of rawTags || []) {
    const t = String(raw || '').trim();
    if (!t) continue;
    const key = normalizeTagKey(t);
    if (!key || removedSet.has(key)) continue;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(t);
  }
  return out;
}

export function mountLoraTaggerView(root) {
  let taggerSettings = null;
  let models = [];
  let folderPath = '';
  let items = []; // { path, fileName, hasTxt, tags, savedTags, origTags, state, elapsedMs, error }
  let activeIdx = -1;
  let previewPath = '';

  let listFilter = 'all'; // 'all' | 'dirty' | 'notxt'
  let listSearch = '';
  let activeTagFilter = ''; // normalized tag key
  let activeTagFilterLabel = '';

  let singleMode = 'chips'; // 'chips' | 'text'
  let globalMode = 'text'; // 'text' | 'chips'
  let globalFilter = 'all'; // 'all' | 'kept' | 'removed'
  let globalSearch = '';
  let removedSet = new Set();
  let running = false;
  let pendingClearRemovedOnStart = false;
  let globalTextPending = false;
  let globalChipsDirty = false;
  let globalRunTimer = null;
  let singleInputTimer = null;
  let singleInputPendingIdx = -1;
  let prefixInputTimer = null;
  let globalTextTimer = null;

  root.innerHTML = `
    <!-- 顶部工具条 -->
    <div class="panel-bar">
      <button id="lt-pick-dir" class="btn">选择文件夹</button>
      <span id="lt-dir-label" class="sub-text grow" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
        选择 LoRA 训练集文件夹，或直接将文件夹拖入窗口（不写入 results.csv）
      </span>
      <select id="lt-model" style="width: 190px;"></select>
      <span class="field-label" title="普通标签置信度阈值">阈值</span>
      <input id="lt-thr" type="number" min="0.05" max="0.95" step="0.05" value="0.35" style="width: 60px;" />
      <span class="field-label" title="角色标签置信度阈值">角色</span>
      <input id="lt-cthr" type="number" min="0.05" max="0.99" step="0.05" value="0.85" style="width: 60px;" />
      <button id="lt-run-all" class="btn btn-primary" disabled>开始反推</button>
      <button id="lt-run-one" class="btn" disabled>反推选中</button>
      <button id="lt-stop" class="btn btn-danger" disabled>停止</button>
    </div>

    <!-- 主体三栏：左（图片队列）| 中（大图预览 + 单图精修）| 右（全局前缀 + 去重清洗） -->
    <div style="display:grid; grid-template-columns: minmax(205px, 245px) minmax(275px, 1.25fr) minmax(250px, 0.95fr); gap: 10px; flex: 1; min-height: 0;">
      <!-- 左栏：图片队列 -->
      <div class="card">
        <div class="card-head">
          <span class="card-title">训练集图片</span>
          <span id="lt-img-stat" class="sub-text">0 张</span>
        </div>
        <div class="col" style="padding: 6px 8px; gap: 6px; border-bottom: 1px solid var(--line-soft);">
          <input id="lt-img-search" type="text" placeholder="搜索文件名…" style="width: 100%;" />
          <div class="row" style="gap: 4px;">
            <button id="lt-lf-all" class="btn btn-sm btn-soft grow">全部</button>
            <button id="lt-lf-dirty" class="btn btn-sm grow">未保存</button>
            <button id="lt-lf-notxt" class="btn btn-sm grow">无txt</button>
          </div>
        </div>
        <div id="lt-tag-filter-bar" class="lt-filter-banner" style="display:none;">
          <span id="lt-tag-filter-text" class="grow" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;"></span>
          <button id="lt-tag-filter-clear" class="btn btn-sm" style="min-height: 20px; padding: 1px 7px;">清除</button>
        </div>
        <div id="lt-img-list" class="card-body scroll-stable" style="padding: 4px;">
          <div class="preview-placeholder">选择文件夹或直接拖入训练集目录</div>
        </div>
      </div>

      <!-- 中栏：大图预览 + 单图标签精修 -->
      <div style="display:grid; grid-template-rows: 1.15fr 1fr; gap: 10px; min-height: 0; min-width: 0;">
        <!-- 大图预览 -->
        <div class="card">
          <div class="card-head">
            <div class="row" style="min-width:0; gap: 6px;">
              <span id="lt-cur-name" class="card-title" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">图片预览</span>
              <span id="lt-cur-dirty" class="badge badge-warn" style="display:none;">未保存</span>
            </div>
            <div class="row" style="gap: 5px; flex-shrink: 0;">
              <span id="lt-cur-pos" class="sub-text"></span>
              <button id="lt-prev-img" class="btn btn-sm" disabled>上一张</button>
              <button id="lt-next-img" class="btn btn-sm" disabled>下一张</button>
            </div>
          </div>
          <div id="lt-preview" class="preview-box grow" style="border:none; border-radius: 0 0 10px 10px; padding: 6px;">
            <div class="preview-placeholder">选中左侧图片可查看原图并精修标签</div>
          </div>
        </div>

        <!-- 单图标签精修 -->
        <div class="card">
          <div class="card-head" style="gap: 6px;">
            <div class="row" style="gap: 6px;">
              <span class="card-title">单图标签</span>
              <span id="lt-single-count" class="badge badge-accent">0 词</span>
            </div>
            <div class="row" style="gap: 4px;">
              <button id="lt-sm-chips" class="btn btn-sm btn-primary">卡片</button>
              <button id="lt-sm-text" class="btn btn-sm">文本</button>
              <button id="lt-single-reset" class="btn btn-sm" disabled title="恢复到上次载入或反推的原始标签">恢复原词</button>
            </div>
          </div>

          <!-- 单图卡片模式 -->
          <div id="lt-single-pane-chips" class="card-body col" style="padding: 8px 10px; gap: 8px; min-height: 0;">
            <div class="row" style="gap: 6px; flex-shrink: 0;">
              <input id="lt-single-add-input" class="grow mono" type="text" placeholder="添加标签到当前图（逗号分隔，回车确认）…" disabled />
              <button id="lt-single-add-btn" class="btn btn-sm" disabled>添加</button>
            </div>
            <div id="lt-single-cloud" class="lt-tag-cloud grow scroll-stable" style="min-height: 0;">
              <div class="preview-placeholder" style="width:100%;">未选择图片</div>
            </div>
          </div>

          <!-- 单图文本模式 -->
          <div id="lt-single-pane-text" class="card-body col" style="display:none; padding: 8px 10px; gap: 6px; min-height: 0;">
            <div id="lt-single-prefix-hint" class="sub-text" style="font-size: 11.5px; display:none;"></div>
            <div id="lt-single-blocked-hint" class="text-warn" style="font-size: 11.5px; display:none;"></div>
            <textarea id="lt-single-textarea" class="grow mono" placeholder="直接编辑当前图片标签（逗号分隔）…" disabled></textarea>
          </div>
        </div>
      </div>

      <!-- 右栏：全局触发词前缀 + 全局去重清洗 -->
      <div class="col" style="min-height: 0; min-width: 0;">
        <div class="card">
          <div class="card-head" style="padding: 7px 12px;">
            <span class="card-title">全局开头触发词前缀</span>
            <span class="sub-text" style="font-size: 11px;">自动置顶并去重</span>
          </div>
          <div class="card-body" style="padding: 8px 10px;">
            <input
              id="lt-prefix"
              type="text"
              class="mono"
              style="width: 100%;"
              placeholder="如：my_char 或 score_7, safe, my_char"
            />
          </div>
        </div>

        <div class="card grow" style="min-height: 0;">
          <div class="card-head" style="gap: 6px;">
            <div class="row" style="gap: 6px; min-width: 0;">
              <span class="card-title">去重汇总标签</span>
              <span id="lt-global-stat" class="sub-text" style="white-space:nowrap;">0 个</span>
            </div>
            <div class="row" style="gap: 4px; flex-shrink: 0;">
              <button id="lt-gm-text" class="btn btn-sm btn-primary">文本</button>
              <button id="lt-gm-chips" class="btn btn-sm">卡片</button>
            </div>
          </div>

          <!-- 全局文本模式 -->
          <div id="lt-global-pane-text" class="card-body col" style="padding: 8px 10px; gap: 7px; min-height: 0;">
            <div class="row-wrap" style="gap: 5px;">
              <button id="lt-copy-all" class="btn btn-sm" disabled>复制去重串</button>
              <button id="lt-apply-text" class="btn btn-sm btn-primary" disabled>应用删词</button>
              <button id="lt-restore-text" class="btn btn-sm" disabled>重置恢复</button>
            </div>
            <span id="lt-text-diff" class="sub-text" style="font-size: 11px;"></span>
            <textarea
              id="lt-global-textarea"
              class="grow mono"
              style="min-height: 120px; line-height: 1.5;"
              placeholder="复制去重串 → 外部删词 → 粘贴回来 → 点「应用删词」（未出现在框内的标签将从全部图片中删除）"
            ></textarea>
            <div class="col" style="gap: 3px; flex-shrink: 0;">
              <span id="lt-removed-label" class="sub-text" style="font-size: 11px;">本次已删标签（0 个）</span>
              <div
                id="lt-removed-preview"
                class="mono sub-text scroll-stable"
                style="max-height: 54px; padding: 5px 7px; border: 1px solid var(--line-soft); border-radius: 6px; font-size: 11px;"
              >（暂无已删标签）</div>
            </div>
          </div>

          <!-- 全局卡片模式（点击标签名筛选图片，点 × 全局删除） -->
          <div id="lt-global-pane-chips" class="col grow" style="display:none; min-height: 0;">
            <div class="col" style="padding: 6px 8px; gap: 6px; border-bottom: 1px solid var(--line-soft);">
              <input id="lt-global-search" type="text" placeholder="筛选全局标签…" style="width: 100%;" />
              <div class="row" style="gap: 4px;">
                <button id="lt-gf-all" class="btn btn-sm btn-primary">全部</button>
                <button id="lt-gf-kept" class="btn btn-sm">保留</button>
                <button id="lt-gf-removed" class="btn btn-sm">已删</button>
                <span class="grow"></span>
                <button id="lt-restore-all" class="btn btn-sm" disabled>全部恢复</button>
              </div>
              <span class="sub-text" style="font-size: 11px;">点击标签名可在左栏筛出对应图片，点 × 为全局删除</span>
            </div>
            <div id="lt-global-cloud" class="card-body lt-tag-cloud scroll-stable" style="padding: 8px;">
              <div class="preview-placeholder" style="width:100%;">暂无标签数据</div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- 底部状态与保存栏 -->
    <div class="bottom-bar" style="padding: 8px 14px;">
      <span id="lt-dot" class="status-dot"></span>
      <span id="lt-status" class="sub-text" style="max-width: 340px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">就绪</span>
      <div class="progress-track"><div id="lt-prog-bar" class="progress-fill"></div></div>
      <span id="lt-prog-text" class="sub-text" style="min-width: 60px; text-align:right;">0 / 0</span>
      <button id="lt-save-one" class="btn" disabled>保存当前 .txt</button>
      <button id="lt-commit-all" class="btn btn-primary" disabled>覆盖写入全部 .txt</button>
    </div>
  `;

  const $ = (sel) => root.querySelector(sel);

  function getPrefixTokens() {
    return parseTagTokens($('#lt-prefix').value);
  }

  function isItemDirty(it) {
    if (!it || it.state !== 'done') return false;
    if (!it.hasTxt) return true;
    const finalStr = buildFinalTags(it.tags, removedSet, getPrefixTokens()).join(', ');
    const savedStr = (it.savedTags || []).join(', ');
    return finalStr !== savedStr;
  }

  function isItemOwnModified(it) {
    if (!it) return false;
    return (it.tags || []).join(', ') !== (it.origTags || []).join(', ');
  }

  function itemHasTagKey(it, tagKey) {
    if (!tagKey) return true;
    return (it.tags || []).some((t) => normalizeTagKey(t) === tagKey);
  }

  function getVisibleIndices() {
    const kw = listSearch.trim().toLowerCase();
    const out = [];
    items.forEach((it, idx) => {
      if (listFilter === 'dirty' && !isItemDirty(it)) return;
      if (listFilter === 'notxt' && it.hasTxt) return;
      if (activeTagFilter && !itemHasTagKey(it, activeTagFilter)) return;
      if (kw && !it.fileName.toLowerCase().includes(kw)) return;
      out.push(idx);
    });
    return out;
  }

  function ensureActiveVisible() {
    const visible = getVisibleIndices();
    if (!visible.length) return false;
    if (!visible.includes(activeIdx)) {
      activeIdx = visible[0];
      return true;
    }
    return false;
  }

  function aggregateTags() {
    const map = new Map();
    for (const it of items) {
      const seenInImg = new Set();
      for (const raw of it.tags) {
        const t = String(raw || '').trim();
        if (!t) continue;
        const key = normalizeTagKey(t);
        if (!key || seenInImg.has(key)) continue;
        seenInImg.add(key);
        const ex = map.get(key);
        if (ex) {
          ex.count += 1;
        } else {
          map.set(key, { key, display: t, count: 1 });
        }
      }
    }
    return Array.from(map.values()).sort(
      (a, b) => b.count - a.count || a.display.localeCompare(b.display)
    );
  }

  function updateControls() {
    const ready = items.filter((it) => it.state === 'done');
    const active = items[activeIdx] || null;
    $('#lt-pick-dir').disabled = running;
    $('#lt-run-all').disabled = running || !items.length;
    $('#lt-run-one').disabled = running || !active;
    $('#lt-stop').disabled = !running;
    $('#lt-save-one').disabled = running || !active || active.state !== 'done';
    $('#lt-commit-all').disabled = running || !ready.length;
    $('#lt-copy-all').disabled = !items.length;
    $('#lt-apply-text').disabled = running || !items.length;
    $('#lt-restore-text').disabled = running || !removedSet.size;
    $('#lt-restore-all').disabled = running || !removedSet.size;

    const visible = getVisibleIndices();
    const pos = visible.indexOf(activeIdx);
    $('#lt-prev-img').disabled = pos <= 0;
    $('#lt-next-img').disabled = pos < 0 || pos >= visible.length - 1;
    $('#lt-cur-pos').textContent = pos >= 0 ? `${pos + 1} / ${visible.length}` : '';
  }

  function applyImageRowState(row, it, idx, prefixTokens) {
    const dirty = isItemDirty(it);
    const finalCount = buildFinalTags(it.tags, removedSet, prefixTokens).length;
    const stateColor =
      it.state === 'failed'
        ? 'var(--danger)'
        : it.state === 'running'
        ? 'var(--accent)'
        : dirty
        ? 'var(--warn)'
        : it.state === 'done'
        ? 'var(--ok)'
        : 'var(--muted)';
    const stateText =
      it.state === 'failed'
        ? '失败'
        : it.state === 'running'
        ? '推理中'
        : dirty
        ? `未保存 · ${finalCount}`
        : it.state === 'done'
        ? `${finalCount} 词`
        : '待反推';

    row.classList.toggle('selected', idx === activeIdx);
    const subEl = row.querySelector('[data-role="sub"]');
    if (subEl) subEl.textContent = it.error || it.tags.slice(0, 5).join(', ');
    const stEl = row.querySelector('[data-role="state"]');
    if (stEl) {
      stEl.textContent = stateText;
      stEl.style.color = stateColor;
    }
  }

  function updateImageStat(visibleCount) {
    const dirtyCount = items.filter(isItemDirty).length;
    $('#lt-img-stat').textContent = dirtyCount
      ? `${visibleCount} / ${items.length} 张 · ${dirtyCount} 未保存`
      : `${visibleCount} / ${items.length} 张`;
  }

  function updateImageListRow(idx) {
    if (listFilter !== 'all' || activeTagFilter) {
      renderImageList();
      return;
    }
    const host = $('#lt-img-list');
    const row = host.querySelector(`.thumb-item[data-idx="${idx}"]`);
    const it = items[idx];
    if (row && it) {
      applyImageRowState(row, it, idx, getPrefixTokens());
      updateImageStat(host.querySelectorAll('.thumb-item').length);
      updateControls();
    } else {
      renderImageList();
    }
  }

  function renderImageList() {
    const host = $('#lt-img-list');
    const visible = getVisibleIndices();
    updateImageStat(visible.length);

    const filterBar = $('#lt-tag-filter-bar');
    if (activeTagFilter) {
      filterBar.style.display = '';
      $('#lt-tag-filter-text').textContent = `含标签：${activeTagFilterLabel || activeTagFilter}（${visible.length} 张）`;
    } else {
      filterBar.style.display = 'none';
    }

    host.innerHTML = '';
    if (!items.length) {
      host.innerHTML = `<div class="preview-placeholder">选择文件夹或直接拖入训练集目录</div>`;
      updateControls();
      return;
    }
    if (!visible.length) {
      host.innerHTML = `<div class="preview-placeholder">当前筛选条件下无匹配图片</div>`;
      updateControls();
      return;
    }

    const prefixTokens = getPrefixTokens();
    const frag = document.createDocumentFragment();
    for (const idx of visible) {
      const it = items[idx];
      const row = document.createElement('div');
      row.className = 'thumb-item';
      row.dataset.idx = String(idx);
      row.innerHTML = `
        <div class="thumb-box sm">
          <img src="${escapeHtml(fileToSrc(it.path))}" loading="lazy" alt="" />
        </div>
        <div class="col grow" style="gap: 2px; min-width: 0;">
          <div style="font-size: 12px; font-weight: 600; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">${escapeHtml(it.fileName)}</div>
          <div data-role="sub" class="sub-text" style="font-size: 11px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;"></div>
        </div>
        <div style="text-align:right; flex-shrink:0;">
          <div data-role="state" style="font-size: 11px; font-weight: 600;"></div>
        </div>
      `;
      applyImageRowState(row, it, idx, prefixTokens);
      row.onclick = () => selectItem(idx);
      frag.appendChild(row);
    }
    host.appendChild(frag);
    updateControls();
  }

  function renderSingleEditor({ syncTextarea = true } = {}) {
    const it = items[activeIdx] || null;
    const prefixTokens = getPrefixTokens();
    const prefixKeys = new Set(prefixTokens.map(normalizeTagKey));

    if (!it) {
      previewPath = '';
      $('#lt-cur-name').textContent = '图片预览';
      $('#lt-cur-dirty').style.display = 'none';
      $('#lt-preview').innerHTML = `<div class="preview-placeholder">选中左侧图片可查看原图并精修标签</div>`;
      $('#lt-single-count').textContent = '0 词';
      $('#lt-single-reset').disabled = true;
      $('#lt-single-add-input').disabled = true;
      $('#lt-single-add-btn').disabled = true;
      $('#lt-single-textarea').disabled = true;
      $('#lt-single-textarea').value = '';
      $('#lt-single-prefix-hint').style.display = 'none';
      $('#lt-single-blocked-hint').style.display = 'none';
      $('#lt-single-cloud').innerHTML = `<div class="preview-placeholder" style="width:100%;">未选择图片</div>`;
      updateControls();
      return;
    }

    $('#lt-cur-name').textContent = it.fileName;
    $('#lt-cur-name').title = it.path;
    $('#lt-cur-dirty').style.display = isItemDirty(it) ? '' : 'none';

    if (previewPath !== it.path) {
      previewPath = it.path;
      const src = fileToSrc(it.path);
      $('#lt-preview').innerHTML = `<img src="${escapeHtml(src)}" alt="预览" title="点击放大查看" />`;
      const imgEl = $('#lt-preview img');
      if (imgEl) imgEl.onclick = () => showImageLightbox(src, it.fileName);
    }

    const finalTags = buildFinalTags(it.tags, removedSet, prefixTokens);
    $('#lt-single-count').textContent = `${finalTags.length} 词`;
    $('#lt-single-reset').disabled = running || !isItemOwnModified(it);
    $('#lt-single-add-input').disabled = running;
    $('#lt-single-add-btn').disabled = running;
    $('#lt-single-textarea').disabled = running;

    // 单图卡片模式
    const cloud = $('#lt-single-cloud');
    cloud.innerHTML = '';
    const frag = document.createDocumentFragment();
    for (const p of prefixTokens) {
      const chip = document.createElement('span');
      chip.className = 'lt-chip prefix';
      chip.title = '全局开头触发词前缀（在右侧顶部修改）';
      chip.innerHTML = `<span class="lt-chip-label">${escapeHtml(p)}</span>`;
      frag.appendChild(chip);
    }

    const ownVisible = [];
    const seen = new Set(prefixKeys);
    for (const raw of it.tags) {
      const t = String(raw || '').trim();
      const key = normalizeTagKey(t);
      if (!key || removedSet.has(key) || seen.has(key)) continue;
      seen.add(key);
      ownVisible.push({ raw: t, key });
    }

    for (const entry of ownVisible) {
      const chip = document.createElement('span');
      chip.className = 'lt-chip';
      chip.innerHTML = `
        <span class="lt-chip-label">${escapeHtml(entry.raw)}</span>
        <button type="button" class="lt-chip-act" title="仅从当前图片删除此标签">×</button>
      `;
      chip.querySelector('button').onclick = () => {
        if (running) return;
        it.tags = it.tags.filter((x) => normalizeTagKey(x) !== entry.key);
        if (it.state !== 'done') it.state = 'done';
        refreshAll({ syncSingleTextarea: true, syncGlobalTextarea: true });
      };
      frag.appendChild(chip);
    }

    if (!prefixTokens.length && !ownVisible.length) {
      cloud.innerHTML = `<div class="preview-placeholder" style="width:100%;">当前图片暂无标签，可上方输入添加或点击「反推选中」</div>`;
    } else {
      cloud.appendChild(frag);
    }

    // 单图文本模式
    const prefixHint = $('#lt-single-prefix-hint');
    if (prefixTokens.length) {
      prefixHint.style.display = '';
      prefixHint.textContent = `保存时自动置顶全局前缀：${prefixTokens.join(', ')}`;
    } else {
      prefixHint.style.display = 'none';
    }
    if (syncTextarea) {
      $('#lt-single-textarea').value = ownVisible.map((x) => x.raw).join(', ');
      $('#lt-single-blocked-hint').style.display = 'none';
    }

    updateControls();
  }

  function updateTextDiffHint(allTags) {
    const diffEl = $('#lt-text-diff');
    if (!allTags.length) {
      diffEl.textContent = '';
      globalTextPending = false;
      return;
    }
    const pastedKeys = parseTagKeySet($('#lt-global-textarea').value);
    let willRemove = 0;
    for (const t of allTags) {
      if (!pastedKeys.has(t.key)) willRemove += 1;
    }
    const isSame = willRemove === removedSet.size && allTags.every((t) => pastedKeys.has(t.key) !== removedSet.has(t.key));
    globalTextPending = !isSame;
    if (isSame) {
      diffEl.textContent = willRemove > 0 ? `已应用删词：${willRemove} 个` : '与原去重表一致';
      diffEl.style.color = '';
    } else {
      diffEl.textContent = `待应用：将删 ${willRemove} 个（点「应用删词」生效）`;
      diffEl.style.color = 'var(--accent-deep)';
    }
  }

  function renderGlobalPanels({ syncTextarea = true, forceTextarea = false } = {}) {
    const allTags = aggregateTags();
    const removedCount = allTags.filter((t) => removedSet.has(t.key)).length;
    $('#lt-global-stat').textContent = removedCount
      ? `${allTags.length} 个 · 已删 ${removedCount}`
      : `${allTags.length} 个`;

    const kept = allTags.filter((t) => !removedSet.has(t.key));
    const removed = allTags.filter((t) => removedSet.has(t.key));
    if (syncTextarea && (forceTextarea || !globalTextPending)) {
      $('#lt-global-textarea').value = kept.map((t) => t.display).join(', ');
      globalTextPending = false;
    }
    $('#lt-removed-label').textContent = `本次已删标签（${removed.length} 个）`;
    $('#lt-removed-preview').textContent = removed.length
      ? removed.map((t) => t.display).join(', ')
      : '（暂无已删标签）';
    updateTextDiffHint(allTags);

    // 全局卡片模式（仅当前处于卡片模式时重建 DOM，否则标记脏待切换时懒渲染）
    if (globalMode !== 'chips') {
      globalChipsDirty = true;
      updateControls();
      return;
    }
    globalChipsDirty = false;
    const host = $('#lt-global-cloud');
    host.innerHTML = '';
    if (!allTags.length) {
      host.innerHTML = `<div class="preview-placeholder" style="width:100%;">暂无标签数据，可先选择文件夹或开始反推</div>`;
      updateControls();
      return;
    }

    const q = globalSearch.trim().toLowerCase();
    const visible = allTags.filter((t) => {
      const isRemoved = removedSet.has(t.key);
      if (globalFilter === 'kept' && isRemoved) return false;
      if (globalFilter === 'removed' && !isRemoved) return false;
      if (q && !t.key.includes(q)) return false;
      return true;
    });

    if (!visible.length) {
      host.innerHTML = `<div class="preview-placeholder" style="width:100%;">当前筛选条件下无匹配标签</div>`;
      updateControls();
      return;
    }

    const frag = document.createDocumentFragment();
    for (const tag of visible) {
      const isRemoved = removedSet.has(tag.key);
      const isFiltering = activeTagFilter === tag.key;
      const chip = document.createElement('span');
      chip.className = `lt-chip ${isRemoved ? 'removed' : ''} ${isFiltering ? 'filtering' : ''}`.trim();
      chip.innerHTML = `
        <button type="button" class="lt-chip-btn" title="${isFiltering ? '点击取消筛选' : '点击在左栏筛出包含此标签的图片'}">
          <span class="lt-chip-label">${escapeHtml(tag.display)}</span>
          <span class="lt-chip-cnt">${tag.count}</span>
        </button>
        <button type="button" class="lt-chip-act" title="${isRemoved ? '恢复此标签' : '从全部图片全局删除此标签'}">${isRemoved ? '↺' : '×'}</button>
      `;
      chip.querySelector('.lt-chip-btn').onclick = () => {
        if (activeTagFilter === tag.key) {
          activeTagFilter = '';
          activeTagFilterLabel = '';
        } else {
          activeTagFilter = tag.key;
          activeTagFilterLabel = tag.display;
          const nextVis = getVisibleIndices();
          if (nextVis.length && !nextVis.includes(activeIdx)) {
            activeIdx = nextVis[0];
          }
        }
        renderImageList();
        renderSingleEditor({ syncTextarea: true });
        renderGlobalPanels({ syncTextarea: false });
      };
      chip.querySelector('.lt-chip-act').onclick = () => {
        if (running) return;
        if (removedSet.has(tag.key)) removedSet.delete(tag.key);
        else removedSet.add(tag.key);
        refreshAll({ syncSingleTextarea: true, syncGlobalTextarea: true, forceGlobalTextarea: true });
      };
      frag.appendChild(chip);
    }
    host.appendChild(frag);
    updateControls();
  }

  function refreshAll({
    syncSingleTextarea = true,
    syncGlobalTextarea = true,
    forceGlobalTextarea = false,
  } = {}) {
    renderImageList();
    renderSingleEditor({ syncTextarea: syncSingleTextarea });
    renderGlobalPanels({ syncTextarea: syncGlobalTextarea, forceTextarea: forceGlobalTextarea });
  }

  function scheduleGlobalPanelsDuringRun() {
    if (globalRunTimer) return;
    globalRunTimer = setTimeout(() => {
      globalRunTimer = null;
      renderGlobalPanels({ syncTextarea: true });
    }, 250);
  }

  function cancelPendingTimers() {
    if (globalRunTimer) {
      clearTimeout(globalRunTimer);
      globalRunTimer = null;
    }
    if (singleInputTimer) {
      clearTimeout(singleInputTimer);
      singleInputTimer = null;
      singleInputPendingIdx = -1;
    }
    if (prefixInputTimer) {
      clearTimeout(prefixInputTimer);
      prefixInputTimer = null;
    }
    if (globalTextTimer) {
      clearTimeout(globalTextTimer);
      globalTextTimer = null;
    }
  }

  function flushPendingTimers() {
    let needGlobalPanels = false;
    let needImageList = false;
    let editedIdx = -1;

    if (globalRunTimer) {
      clearTimeout(globalRunTimer);
      globalRunTimer = null;
      needGlobalPanels = true;
    }
    if (singleInputTimer) {
      clearTimeout(singleInputTimer);
      singleInputTimer = null;
      editedIdx = singleInputPendingIdx;
      singleInputPendingIdx = -1;
      needGlobalPanels = true;
    }
    if (prefixInputTimer) {
      clearTimeout(prefixInputTimer);
      prefixInputTimer = null;
      needImageList = true;
    }
    if (globalTextTimer) {
      clearTimeout(globalTextTimer);
      globalTextTimer = null;
      updateTextDiffHint(aggregateTags());
    }

    if (needImageList) {
      renderImageList();
    } else if (editedIdx >= 0) {
      updateImageListRow(editedIdx);
    }
    if (needGlobalPanels) {
      renderGlobalPanels({ syncTextarea: true });
    }
  }

  function selectItem(idx) {
    flushPendingTimers();
    const prevIdx = activeIdx;
    activeIdx = idx;
    const host = $('#lt-img-list');
    const prevRow = host.querySelector(`.thumb-item[data-idx="${prevIdx}"]`);
    const nextRow = host.querySelector(`.thumb-item[data-idx="${activeIdx}"]`);
    if (prevRow) prevRow.classList.remove('selected');
    if (nextRow) nextRow.classList.add('selected');
    if (!nextRow && items[activeIdx]) {
      renderImageList();
    } else {
      updateControls();
    }
    renderSingleEditor({ syncTextarea: true });
  }

  function stepImage(delta) {
    const visible = getVisibleIndices();
    const pos = visible.indexOf(activeIdx);
    if (pos < 0) return;
    const nextPos = pos + delta;
    if (nextPos >= 0 && nextPos < visible.length) {
      selectItem(visible[nextPos]);
    }
  }

  async function refreshModelsAndSettings() {
    try {
      const [s, scannedModels] = await Promise.all([
        invoke('tagger_get_settings'),
        invoke('tagger_scan_models'),
      ]);
      taggerSettings = s;
      models = scannedModels || [];
      const sel = $('#lt-model');
      const prev = sel.value;
      if (!models.length) {
        sel.innerHTML = `<option value="">（models/ 暂无模型）</option>`;
      } else {
        sel.innerHTML = models
          .map((m) => `<option value="${escapeHtml(m.name)}">${escapeHtml(m.displayName)}</option>`)
          .join('');
        if (prev && models.some((m) => m.name === prev)) {
          sel.value = prev;
        } else if (s?.modelName && models.some((m) => m.name === s.modelName)) {
          sel.value = s.modelName;
        }
      }
      if (!folderPath) {
        $('#lt-thr').value = s?.threshold ?? 0.35;
        $('#lt-cthr').value = s?.characterThreshold ?? 0.85;
      }
    } catch {}
  }

  async function loadFolder(dir) {
    if (!dir) return;
    if (running) {
      toast('反推进行中，请先停止后再切换文件夹', 'error');
      return;
    }
    try {
      const scanned = await invoke('tagger_lora_scan_folder', { folder: dir });
      cancelPendingTimers();
      folderPath = dir;
      removedSet.clear();
      globalTextPending = false;
      activeTagFilter = '';
      activeTagFilterLabel = '';
      let readErrorCount = 0;
      items = scanned.map((r) => {
        const tags = r.tags || [];
        const readErr = r.readError || null;
        if (readErr) readErrorCount += 1;
        return {
          path: r.path,
          fileName: r.fileName,
          hasTxt: r.hasTxt,
          tags: [...tags],
          savedTags: [...tags],
          origTags: [...tags],
          state: readErr ? 'failed' : r.hasTxt ? 'done' : 'pending',
          elapsedMs: 0,
          error: readErr,
        };
      });
      activeIdx = items.length ? 0 : -1;
      previewPath = '';
      const existingTxt = items.filter((x) => x.hasTxt).length;
      $('#lt-dir-label').textContent = `${folderPath}（${items.length} 张图，已有 ${existingTxt} 个 .txt）`;
      $('#lt-dir-label').title = folderPath;
      $('#lt-prog-bar').style.width = '0%';
      $('#lt-prog-text').textContent = `0 / ${items.length}`;
      $('#lt-status').textContent = items.length
        ? readErrorCount > 0
          ? `已载入 ${items.length} 张图（${readErrorCount} 个 .txt 编码/读取异常，已标为失败防覆盖）`
          : `已载入 ${items.length} 张图，可直接精修或点击「开始反推」`
        : '该文件夹下没有支持的图片文件';
      if (readErrorCount > 0) {
        toast(`有 ${readErrorCount} 个已有 .txt 非 UTF-8 或读取失败，已标为失败避免误覆盖`, 'error');
      }
      refreshAll({ syncSingleTextarea: true, syncGlobalTextarea: true, forceGlobalTextarea: true });
    } catch (err) {
      toast(`扫描文件夹失败：${err}`, 'error');
    }
  }

  async function runTagging(targetFiles, { isFullRun = false } = {}) {
    if (running || !targetFiles.length) return;
    const modelName = $('#lt-model').value;
    if (!modelName) {
      toast('请先在 models/ 目录放入 WD14 模型', 'error');
      return;
    }

    const threshold = clampThreshold($('#lt-thr').value, 0.05, 0.95, 0.35);
    const characterThreshold = clampThreshold($('#lt-cthr').value, 0.05, 0.99, 0.85);
    $('#lt-thr').value = threshold;
    $('#lt-cthr').value = characterThreshold;

    running = true;
    pendingClearRemovedOnStart = isFullRun;
    $('#lt-dot').classList.add('busy');
    $('#lt-prog-bar').style.width = '0%';
    $('#lt-prog-text').textContent = `0 / ${targetFiles.length}`;
    $('#lt-status').textContent = '正在加载模型并预热…';
    updateControls();

    try {
      const res = await invoke('tagger_lora_run', {
        files: targetFiles,
        modelName,
        threads: taggerSettings?.threads ?? 4,
        device: taggerSettings?.device || 'auto',
        threshold,
        characterThreshold,
      });
      const providerTag = res.provider ? ` [${res.provider}]` : '';
      const msg = res.cancelled
        ? `已停止${providerTag}：成功 ${res.ok}，失败 ${res.failed}`
        : `反推完成${providerTag}：成功 ${res.ok}，失败 ${res.failed}（均耗时 ${res.avgInferMs}ms/张）`;
      $('#lt-status').textContent = msg;
      toast(msg, res.failed > 0 ? 'error' : 'ok');
    } catch (err) {
      $('#lt-status').textContent = String(err);
      toast(String(err), 'error');
    } finally {
      cancelPendingTimers();
      running = false;
      pendingClearRemovedOnStart = false;
      $('#lt-dot').classList.remove('busy');
      refreshAll({ syncSingleTextarea: true, syncGlobalTextarea: true });
    }
  }

  async function saveSingleActive() {
    flushPendingTimers();
    const it = items[activeIdx];
    if (running || !it || it.state !== 'done') return;
    const prefix = $('#lt-prefix').value || '';
    try {
      $('#lt-save-one').disabled = true;
      const summary = await invoke('tagger_lora_commit', {
        items: [{ path: it.path, tags: it.tags }],
        removedTags: Array.from(removedSet),
        prefix,
      });
      if (summary.failed > 0) {
        toast(`保存失败：${summary.errors?.[0] || it.fileName}`, 'error');
        return;
      }
      const prefixTokens = parseTagTokens(prefix);
      const finalTags = buildFinalTags(it.tags, removedSet, prefixTokens);
      const ownKept = it.tags.filter((t) => !removedSet.has(normalizeTagKey(t)));
      it.tags = [...ownKept];
      it.origTags = [...ownKept];
      it.savedTags = [...finalTags];
      it.hasTxt = true;
      it.state = 'done';
      ensureActiveVisible();
      const txtName = it.fileName.replace(/\.[^.]+$/, '') + '.txt';
      $('#lt-status').textContent = `已保存：${txtName}`;
      toast(`已保存同名文件：${txtName}`, 'ok');
      refreshAll({ syncSingleTextarea: true, syncGlobalTextarea: true });
    } catch (err) {
      toast(`保存失败：${err}`, 'error');
    } finally {
      updateControls();
    }
  }

  async function commitAll() {
    flushPendingTimers();
    const ready = items.filter((it) => it.state === 'done');
    if (running || !ready.length) return;
    const skipped = items.length - ready.length;
    const prefix = $('#lt-prefix').value || '';
    try {
      $('#lt-commit-all').disabled = true;
      const summary = await invoke('tagger_lora_commit', {
        items: ready.map((x) => ({ path: x.path, tags: x.tags })),
        removedTags: Array.from(removedSet),
        prefix,
      });
      const failedSet = new Set((summary.failedPaths || []).map((p) => p.toLowerCase()));
      const prefixTokens = parseTagTokens(prefix);
      const allSucceeded = summary.failed === 0;
      for (const it of ready) {
        if (failedSet.has(it.path.toLowerCase())) continue;
        const finalTags = buildFinalTags(it.tags, removedSet, prefixTokens);
        if (allSucceeded) {
          it.tags = [...finalTags];
          it.origTags = [...finalTags];
        } else {
          const ownKept = it.tags.filter((t) => !removedSet.has(normalizeTagKey(t)));
          it.tags = [...ownKept];
          it.origTags = [...ownKept];
        }
        it.savedTags = [...finalTags];
        it.hasTxt = true;
        it.state = 'done';
      }
      if (allSucceeded) {
        removedSet.clear();
        globalTextPending = false;
        $('#lt-prefix').value = '';
      }
      ensureActiveVisible();
      refreshAll({
        syncSingleTextarea: true,
        syncGlobalTextarea: true,
        forceGlobalTextarea: allSucceeded,
      });
      const skipMsg = skipped > 0 ? `，跳过 ${skipped} 张未打标/失败` : '';
      const msg =
        summary.failed > 0
          ? `已写入 ${summary.saved} 个 .txt，失败 ${summary.failed} 个${skipMsg}`
          : `已覆盖写入 ${summary.saved} 个同名 .txt${skipMsg}（未写入 results.csv）`;
      $('#lt-status').textContent = msg;
      toast(msg, summary.failed > 0 ? 'error' : 'ok');
    } catch (err) {
      toast(`写入失败：${err}`, 'error');
    } finally {
      updateControls();
    }
  }

  // ==================== 事件绑定 ====================
  $('#lt-pick-dir').onclick = async () => {
    if (running) return;
    const dir = await openDialog({
      directory: true,
      multiple: false,
      title: '选择 LoRA 训练集文件夹（平铺目录）',
    });
    if (dir) await loadFolder(dir);
  };

  $('#lt-run-all').onclick = () => runTagging(items.map((x) => x.path), { isFullRun: true });
  $('#lt-run-one').onclick = () => {
    const it = items[activeIdx];
    if (it) runTagging([it.path], { isFullRun: false });
  };
  $('#lt-stop').onclick = async () => {
    await invoke('tagger_cancel');
    toast('正在停止 LoRA 反推…');
  };

  // 左栏筛选
  const applyListFilterChange = () => {
    const changed = ensureActiveVisible();
    renderImageList();
    if (changed) renderSingleEditor({ syncTextarea: true });
  };
  const syncListFilterBtns = () => {
    $('#lt-lf-all').classList.toggle('btn-soft', listFilter === 'all');
    $('#lt-lf-dirty').classList.toggle('btn-soft', listFilter === 'dirty');
    $('#lt-lf-notxt').classList.toggle('btn-soft', listFilter === 'notxt');
  };
  $('#lt-lf-all').onclick = () => {
    listFilter = 'all';
    syncListFilterBtns();
    applyListFilterChange();
  };
  $('#lt-lf-dirty').onclick = () => {
    listFilter = 'dirty';
    syncListFilterBtns();
    applyListFilterChange();
  };
  $('#lt-lf-notxt').onclick = () => {
    listFilter = 'notxt';
    syncListFilterBtns();
    applyListFilterChange();
  };
  $('#lt-img-search').oninput = (e) => {
    listSearch = e.target.value || '';
    applyListFilterChange();
  };
  $('#lt-tag-filter-clear').onclick = () => {
    activeTagFilter = '';
    activeTagFilterLabel = '';
    applyListFilterChange();
    renderGlobalPanels({ syncTextarea: false });
  };

  // 中栏切图 & 单图编辑
  $('#lt-prev-img').onclick = () => stepImage(-1);
  $('#lt-next-img').onclick = () => stepImage(1);

  const syncSingleMode = () => {
    $('#lt-sm-chips').classList.toggle('btn-primary', singleMode === 'chips');
    $('#lt-sm-text').classList.toggle('btn-primary', singleMode === 'text');
    $('#lt-single-pane-chips').style.display = singleMode === 'chips' ? 'flex' : 'none';
    $('#lt-single-pane-text').style.display = singleMode === 'text' ? 'flex' : 'none';
  };
  $('#lt-sm-chips').onclick = () => {
    singleMode = 'chips';
    syncSingleMode();
  };
  $('#lt-sm-text').onclick = () => {
    singleMode = 'text';
    syncSingleMode();
    renderSingleEditor({ syncTextarea: true });
  };

  const addSingleTags = () => {
    const it = items[activeIdx];
    if (running || !it) return;
    const raw = $('#lt-single-add-input').value.trim();
    if (!raw) return;
    const tokens = parseTagTokens(raw);
    if (!tokens.length) return;
    const existingKeys = new Set(it.tags.map(normalizeTagKey));
    let blockedCount = 0;
    let addedCount = 0;
    for (const t of tokens) {
      const key = normalizeTagKey(t);
      if (removedSet.has(key)) {
        blockedCount += 1;
        continue;
      }
      if (!existingKeys.has(key)) {
        existingKeys.add(key);
        it.tags.push(t);
        addedCount += 1;
      }
    }
    $('#lt-single-add-input').value = '';
    if (addedCount > 0) {
      if (it.state !== 'done') it.state = 'done';
      refreshAll({ syncSingleTextarea: true, syncGlobalTextarea: true });
    }
    if (blockedCount > 0) {
      toast('部分标签在右侧全局已删列表中，如需添加请先在右侧恢复', 'error');
    }
  };

  $('#lt-single-add-btn').onclick = addSingleTags;
  $('#lt-single-add-input').onkeydown = (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      addSingleTags();
    }
  };

  $('#lt-single-textarea').oninput = () => {
    const it = items[activeIdx];
    if (running || !it) return;
    const prefixKeys = new Set(getPrefixTokens().map(normalizeTagKey));
    const preservedHidden = [];
    const seen = new Set();
    for (const raw of it.tags) {
      const key = normalizeTagKey(raw);
      if (!key || seen.has(key)) continue;
      if (removedSet.has(key) || prefixKeys.has(key)) {
        seen.add(key);
        preservedHidden.push(raw);
      }
    }
    const typedTokens = parseTagTokens($('#lt-single-textarea').value);
    const nextTags = [...preservedHidden];
    const blocked = [];
    for (const t of typedTokens) {
      const key = normalizeTagKey(t);
      if (!key) continue;
      if (removedSet.has(key)) {
        blocked.push(t);
        continue;
      }
      if (prefixKeys.has(key)) {
        continue;
      }
      if (!seen.has(key)) {
        seen.add(key);
        nextTags.push(t);
      }
    }
    const blockedEl = $('#lt-single-blocked-hint');
    if (blocked.length) {
      blockedEl.style.display = '';
      blockedEl.textContent = `已忽略右侧全局删除列表中的标签：${blocked.join(', ')}（如需保留请先在右侧恢复）`;
    } else {
      blockedEl.style.display = 'none';
    }
    it.tags = nextTags;
    if (it.state !== 'done' && it.tags.length) it.state = 'done';
    renderSingleEditor({ syncTextarea: false });
    if (singleInputTimer) clearTimeout(singleInputTimer);
    const editedIdx = activeIdx;
    singleInputPendingIdx = editedIdx;
    singleInputTimer = setTimeout(() => {
      singleInputTimer = null;
      singleInputPendingIdx = -1;
      updateImageListRow(editedIdx);
      renderGlobalPanels({ syncTextarea: true });
    }, 140);
  };

  $('#lt-single-reset').onclick = () => {
    const it = items[activeIdx];
    if (running || !it) return;
    it.tags = [...(it.origTags || [])];
    refreshAll({ syncSingleTextarea: true, syncGlobalTextarea: true });
    toast('已恢复当前图片原词');
  };

  // 右栏全局操作
  $('#lt-prefix').oninput = () => {
    renderSingleEditor({ syncTextarea: false });
    if (prefixInputTimer) clearTimeout(prefixInputTimer);
    prefixInputTimer = setTimeout(() => {
      prefixInputTimer = null;
      renderImageList();
    }, 140);
  };

  const syncGlobalMode = () => {
    $('#lt-gm-text').classList.toggle('btn-primary', globalMode === 'text');
    $('#lt-gm-chips').classList.toggle('btn-primary', globalMode === 'chips');
    $('#lt-global-pane-text').style.display = globalMode === 'text' ? 'flex' : 'none';
    $('#lt-global-pane-chips').style.display = globalMode === 'chips' ? 'flex' : 'none';
    if (globalMode === 'chips' && globalChipsDirty) {
      renderGlobalPanels({ syncTextarea: false });
    }
  };
  $('#lt-gm-text').onclick = () => {
    globalMode = 'text';
    syncGlobalMode();
  };
  $('#lt-gm-chips').onclick = () => {
    globalMode = 'chips';
    syncGlobalMode();
  };

  $('#lt-copy-all').onclick = async () => {
    const txt = $('#lt-global-textarea').value.trim();
    if (!txt) {
      toast('当前没有可复制的标签', 'error');
      return;
    }
    await copyText(txt);
    toast(`已复制 ${parseTagKeySet(txt).size} 个去重标签`, 'ok');
  };

  $('#lt-apply-text').onclick = () => {
    if (running) return;
    const allTags = aggregateTags();
    if (!allTags.length) {
      toast('当前没有可处理的去重标签', 'error');
      return;
    }
    const keptKeys = parseTagKeySet($('#lt-global-textarea').value);
    removedSet.clear();
    for (const t of allTags) {
      if (!keptKeys.has(t.key)) removedSet.add(t.key);
    }
    globalTextPending = false;
    refreshAll({ syncSingleTextarea: true, syncGlobalTextarea: true, forceGlobalTextarea: true });
    toast(`已标记删除 ${removedSet.size} 个标签（保留 ${allTags.length - removedSet.size} 个）`, 'ok');
  };

  $('#lt-global-textarea').oninput = () => {
    if (globalTextTimer) clearTimeout(globalTextTimer);
    globalTextTimer = setTimeout(() => {
      globalTextTimer = null;
      updateTextDiffHint(aggregateTags());
    }, 140);
  };

  const restoreAllRemoved = () => {
    if (running || !removedSet.size) return;
    removedSet.clear();
    globalTextPending = false;
    refreshAll({ syncSingleTextarea: true, syncGlobalTextarea: true, forceGlobalTextarea: true });
    toast('已恢复全部全局删除标签', 'ok');
  };
  $('#lt-restore-text').onclick = restoreAllRemoved;
  $('#lt-restore-all').onclick = restoreAllRemoved;

  const syncGlobalFilterBtns = () => {
    $('#lt-gf-all').classList.toggle('btn-primary', globalFilter === 'all');
    $('#lt-gf-kept').classList.toggle('btn-primary', globalFilter === 'kept');
    $('#lt-gf-removed').classList.toggle('btn-primary', globalFilter === 'removed');
  };
  $('#lt-gf-all').onclick = () => {
    globalFilter = 'all';
    syncGlobalFilterBtns();
    renderGlobalPanels({ syncTextarea: false });
  };
  $('#lt-gf-kept').onclick = () => {
    globalFilter = 'kept';
    syncGlobalFilterBtns();
    renderGlobalPanels({ syncTextarea: false });
  };
  $('#lt-gf-removed').onclick = () => {
    globalFilter = 'removed';
    syncGlobalFilterBtns();
    renderGlobalPanels({ syncTextarea: false });
  };
  $('#lt-global-search').oninput = (e) => {
    globalSearch = e.target.value || '';
    renderGlobalPanels({ syncTextarea: false });
  };

  $('#lt-save-one').onclick = saveSingleActive;
  $('#lt-commit-all').onclick = commitAll;

  listen('tagger:lora-item', (e) => {
    if (pendingClearRemovedOnStart) {
      pendingClearRemovedOnStart = false;
      removedSet.clear();
      globalTextPending = false;
    }
    const u = e.payload;
    const idx = items.findIndex((x) => x.path.toLowerCase() === u.path.toLowerCase());
    if (idx >= 0) {
      const it = items[idx];
      it.state = u.state;
      if (u.state === 'done') {
        const text = u.copyText || u.tags || '';
        const parsed = text
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean);
        it.tags = [...parsed];
        it.origTags = [...parsed];
        it.elapsedMs = u.elapsedMs || 0;
        it.error = null;
      } else if (u.state === 'failed') {
        it.error = u.error || '推理失败';
      }
    }
    const pct = u.totalCount > 0 ? (u.doneCount / u.totalCount) * 100 : 0;
    $('#lt-prog-bar').style.width = `${pct.toFixed(1)}%`;
    $('#lt-prog-text').textContent = `${u.doneCount} / ${u.totalCount}`;
    $('#lt-status').textContent =
      u.state === 'running'
        ? `正在反推：${idx >= 0 ? items[idx].fileName : ''}`
        : `进度 ${u.doneCount} / ${u.totalCount}`;
    if (u.state === 'done' || u.state === 'failed') {
      if (idx >= 0) updateImageListRow(idx);
      if (idx === activeIdx) renderSingleEditor({ syncTextarea: true });
      scheduleGlobalPanelsDuringRun();
    } else if (idx >= 0) {
      updateImageListRow(idx);
    }
  });

  refreshModelsAndSettings();

  return {
    onActivated: () => refreshModelsAndSettings(),
    onFilesDropped: (paths) => {
      if (paths.length) loadFolder(paths[0]);
    },
  };
}

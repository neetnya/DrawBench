import {
  closeModal,
  copyText,
  escapeHtml,
  fileToSrc,
  invoke,
  listen,
  openDialog,
  registerModalCloseHook,
  showModal,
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

function parsePrefixTokens(prefixStr) {
  const seen = new Set();
  const out = [];
  for (const part of String(prefixStr || '').split(/[,，\r\n]+/)) {
    const t = part.trim();
    if (!t) continue;
    const key = normalizeTagKey(t);
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push(t);
  }
  return out;
}

function parsePastedTagKeys(text) {
  const keys = new Set();
  for (const part of String(text || '').split(/[,，\r\n]+/)) {
    const key = normalizeTagKey(part);
    if (key) keys.add(key);
  }
  return keys;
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

/**
 * 打开 Anima LoRA 训练集打标弹窗（不写入 results.csv，直接覆盖目标文件夹同名 .txt）。
 */
export function openLoraTaggerModal(getContext) {
  let folderPath = '';
  let items = []; // { path, fileName, hasTxt, tags: string[], state, elapsedMs, error }
  let activeIdx = -1;
  let removedSet = new Set(); // normalized lowercase tag keys
  let viewMode = 'text'; // 'text' | 'chips'
  let filterMode = 'all'; // 'all' | 'kept' | 'removed'
  let searchQuery = '';
  let running = false;
  let closed = false;
  let unlistenFn = null;

  const bodyEl = document.createElement('div');
  bodyEl.className = 'col';
  bodyEl.style.gap = '10px';
  bodyEl.style.height = '100%';
  bodyEl.style.minHeight = '0';
  bodyEl.innerHTML = `
    <!-- 顶部：目录选择 + 反推控制 -->
    <div class="row" style="gap: 8px; flex-wrap: wrap;">
      <button id="lt-pick-dir" class="btn">选择文件夹</button>
      <span id="lt-dir-label" class="sub-text grow" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
        未选择文件夹（仅处理所选文件夹平铺图片，不写入 results.csv）
      </span>
      <button id="lt-run" class="btn btn-primary" disabled>开始反推</button>
      <button id="lt-stop" class="btn btn-danger" disabled>停止</button>
    </div>

    <!-- 进度条 -->
    <div class="row" style="gap: 10px;">
      <span id="lt-status" class="sub-text" style="min-width: 180px; max-width: 380px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">
        请选择一个 LoRA 训练集文件夹
      </span>
      <div class="progress-track grow"><div id="lt-prog-bar" class="progress-fill"></div></div>
      <span id="lt-prog-text" class="sub-text" style="min-width: 64px; text-align:right;">0 / 0</span>
    </div>

    <!-- 触发词前缀 -->
    <div class="card" style="flex-shrink: 0;">
      <div class="card-body row" style="padding: 8px 12px; gap: 10px; align-items: center;">
        <span class="field-label" style="white-space: nowrap;">开头触发词前缀</span>
        <input
          id="lt-prefix"
          type="text"
          class="grow mono"
          placeholder="例如：my_char 或 masterpiece, best quality, score_7, safe, my_char（逗号分隔，自动置顶并去重）"
        />
      </div>
    </div>

    <!-- 主工作区：左去重 Tag 批量编辑 | 右图片列表与最终 .txt 预览 -->
    <div style="display:grid; grid-template-columns: 1.15fr 1fr; gap: 10px; flex: 1; min-height: 0;">
      <!-- 左：去重标签管理（文本模式 / 卡片模式） -->
      <div class="card" style="min-height: 0;">
        <div class="card-head" style="gap: 6px; flex-wrap: wrap;">
          <div class="row" style="gap: 8px; align-items: center;">
            <span class="card-title">去重汇总标签</span>
            <span id="lt-tag-stat" class="sub-text">0 个标签</span>
          </div>
          <div class="row" style="gap: 4px;">
            <button id="lt-mode-text" class="btn btn-sm btn-primary">文本模式</button>
            <button id="lt-mode-chips" class="btn btn-sm">卡片模式</button>
          </div>
        </div>

        <!-- 文本模式：复制去重串 -> 外部工具删词 -> 粘贴回来应用 -->
        <div id="lt-pane-text" class="card-body col" style="padding: 8px 10px; gap: 8px; min-height: 0;">
          <div class="row" style="gap: 6px; flex-wrap: wrap; align-items: center;">
            <button id="lt-copy-all" class="btn btn-sm">复制去重串</button>
            <button id="lt-apply-text" class="btn btn-sm btn-primary">应用删词（仅保留框内）</button>
            <button id="lt-restore-text" class="btn btn-sm">重置恢复</button>
            <span id="lt-text-diff" class="sub-text grow" style="text-align: right; font-size: 11px;"></span>
          </div>
          <textarea
            id="lt-tag-textarea"
            class="grow mono"
            style="min-height: 180px; line-height: 1.5;"
            placeholder="选择文件夹或反推后，这里会显示当前文件夹全部去重标签（逗号分隔）。&#10;点「复制去重串」→ 去外部工具删完不需要的词 → 粘贴回这里 → 点「应用删词」，未出现在框内的标签将从全部图片中删除。"
          ></textarea>
          <div class="col" style="gap: 4px; flex-shrink: 0;">
            <div class="row" style="justify-content: space-between;">
              <span id="lt-removed-label" class="sub-text" style="font-size: 11.5px;">本次已删标签（0 个）</span>
              <span class="sub-text" style="font-size: 11px;">兼容括号转义、下划线及中英文逗号</span>
            </div>
            <div
              id="lt-removed-preview"
              class="mono sub-text scroll-stable"
              style="max-height: 58px; padding: 6px 8px; border: 1px solid var(--line-soft); border-radius: 6px; font-size: 11.5px; background: var(--bg-soft, transparent);"
            >（暂无已删标签）</div>
          </div>
        </div>

        <!-- 卡片模式：按频次单点删除/恢复 -->
        <div id="lt-pane-chips" class="col grow" style="display: none; min-height: 0;">
          <div class="row" style="padding: 6px 10px; gap: 6px; border-bottom: 1px solid var(--line-soft);">
            <input id="lt-tag-search" type="text" class="grow" placeholder="筛选标签…" style="padding: 4px 8px; font-size: 12px;" />
            <button id="lt-f-all" class="btn btn-sm btn-primary">全部</button>
            <button id="lt-f-kept" class="btn btn-sm">保留</button>
            <button id="lt-f-removed" class="btn btn-sm">已删</button>
            <button id="lt-restore-all" class="btn btn-sm">全部恢复</button>
          </div>
          <div id="lt-tag-cloud" class="card-body scroll-stable" style="padding: 10px; display:flex; flex-wrap:wrap; align-content:flex-start; gap: 6px;">
            <div class="preview-placeholder" style="width:100%;">选择文件夹后可载入已有 .txt，或点击「开始反推」生成汇总标签表</div>
          </div>
        </div>
      </div>

      <!-- 右：图片列表 + 选中图最终 .txt 预览 -->
      <div style="display:grid; grid-template-rows: 1.2fr 0.9fr; gap: 10px; min-height: 0;">
        <div class="card" style="min-height: 0;">
          <div class="card-head">
            <span class="card-title">当前文件夹图片</span>
            <span id="lt-img-stat" class="sub-text">0 张</span>
          </div>
          <div id="lt-img-list" class="card-body scroll-stable" style="padding: 4px;">
            <div class="preview-placeholder">暂无图片</div>
          </div>
        </div>

        <div class="card" style="min-height: 0;">
          <div class="card-head">
            <span id="lt-preview-title" class="card-title" style="overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">最终 .txt 预览（Anima 格式）</span>
            <span id="lt-preview-count" class="sub-text">0 词</span>
          </div>
          <div class="card-body col" style="padding: 8px;">
            <textarea id="lt-preview-text" class="grow mono" readonly placeholder="点击上方图片查看应用前缀与删词后的最终 .txt 内容"></textarea>
          </div>
        </div>
      </div>
    </div>
  `;

  const footerEl = document.createElement('div');
  footerEl.className = 'row';
  footerEl.style.width = '100%';
  footerEl.style.alignItems = 'center';
  footerEl.style.gap = '8px';
  footerEl.innerHTML = `
    <span id="lt-footer-note" class="sub-text grow">Anima 规范：小写、下划线转空格、逗号+空格分隔、UTF-8 覆盖同名 .txt</span>
    <button id="lt-cancel-btn" class="btn">关闭</button>
    <button id="lt-commit" class="btn btn-primary" disabled>提交并覆盖写入 .txt</button>
  `;

  const $ = (sel) => bodyEl.querySelector(sel) || footerEl.querySelector(sel);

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
      (a, b) => b.count - a.count || a.display.localeCompare(b.display),
    );
  }

  function syncModeTabs() {
    $('#lt-mode-text').classList.toggle('btn-primary', viewMode === 'text');
    $('#lt-mode-chips').classList.toggle('btn-primary', viewMode === 'chips');
    $('#lt-pane-text').style.display = viewMode === 'text' ? 'flex' : 'none';
    $('#lt-pane-chips').style.display = viewMode === 'chips' ? 'flex' : 'none';
  }

  function syncFilterButtons() {
    $('#lt-f-all').classList.toggle('btn-primary', filterMode === 'all');
    $('#lt-f-kept').classList.toggle('btn-primary', filterMode === 'kept');
    $('#lt-f-removed').classList.toggle('btn-primary', filterMode === 'removed');
  }

  function updateTextDiffHint() {
    const allTags = aggregateTags();
    const diffEl = $('#lt-text-diff');
    if (!allTags.length) {
      diffEl.textContent = '';
      return;
    }
    const pastedKeys = parsePastedTagKeys($('#lt-tag-textarea').value);
    let willRemove = 0;
    for (const t of allTags) {
      if (!pastedKeys.has(t.key)) willRemove += 1;
    }
    if (willRemove === removedSet.size) {
      diffEl.textContent = willRemove > 0 ? `已应用删词：${willRemove} 个` : '与原去重表一致';
      diffEl.style.color = '';
    } else {
      diffEl.textContent = `待应用：将删 ${willRemove} 个（点击「应用删词」生效）`;
      diffEl.style.color = 'var(--accent-deep)';
    }
  }

  function renderTextPane(allTags, syncTextarea = true) {
    const kept = allTags.filter((t) => !removedSet.has(t.key));
    const removed = allTags.filter((t) => removedSet.has(t.key));
    if (syncTextarea) {
      $('#lt-tag-textarea').value = kept.map((t) => t.display).join(', ');
    }
    $('#lt-removed-label').textContent = `本次已删标签（${removed.length} 个）`;
    $('#lt-removed-preview').textContent = removed.length
      ? removed.map((t) => t.display).join(', ')
      : '（暂无已删标签）';
    updateTextDiffHint();
  }

  function renderTagPanels(syncTextarea = true) {
    const allTags = aggregateTags();
    const totalUnique = allTags.length;
    const removedCount = allTags.filter((t) => removedSet.has(t.key)).length;
    $('#lt-tag-stat').textContent = `共 ${totalUnique} 个 · 已删 ${removedCount} 个`;

    renderTextPane(allTags, syncTextarea);

    const host = $('#lt-tag-cloud');
    host.innerHTML = '';

    if (!totalUnique) {
      host.innerHTML = `<div class="preview-placeholder" style="width:100%;">暂无标签数据，请点击「开始反推」</div>`;
      updateFooter();
      return;
    }

    const q = searchQuery.trim().toLowerCase();
    const visible = allTags.filter((t) => {
      const isRemoved = removedSet.has(t.key);
      if (filterMode === 'kept' && isRemoved) return false;
      if (filterMode === 'removed' && !isRemoved) return false;
      if (q && !t.key.includes(q)) return false;
      return true;
    });

    if (!visible.length) {
      host.innerHTML = `<div class="preview-placeholder" style="width:100%;">当前筛选条件下无匹配标签</div>`;
      updateFooter();
      return;
    }

    const frag = document.createDocumentFragment();
    for (const tag of visible) {
      const isRemoved = removedSet.has(tag.key);
      const chip = document.createElement('button');
      chip.type = 'button';
      chip.className = 'btn btn-sm';
      chip.style.cssText = isRemoved
        ? 'padding: 3px 8px; font-size: 12px; opacity: 0.55; text-decoration: line-through; border-color: var(--danger); color: var(--danger); background: transparent;'
        : 'padding: 3px 8px; font-size: 12px;';
      chip.title = isRemoved ? '点击恢复此标签' : '点击从全部图片结果中删除此标签';
      chip.innerHTML = `<span>${escapeHtml(tag.display)}</span><span class="sub-text" style="margin-left:5px; font-size:11px;">${tag.count}/${items.length}</span>`;
      chip.onclick = () => {
        if (running) return;
        if (removedSet.has(tag.key)) {
          removedSet.delete(tag.key);
        } else {
          removedSet.add(tag.key);
        }
        renderTagPanels(true);
        renderImageList();
        renderActivePreview();
      };
      frag.appendChild(chip);
    }
    host.appendChild(frag);
    updateFooter();
  }

  function applyTextareaDeletions() {
    if (running) return;
    const allTags = aggregateTags();
    if (!allTags.length) {
      toast('当前没有可处理的去重标签', 'error');
      return;
    }
    const keptKeys = parsePastedTagKeys($('#lt-tag-textarea').value);
    removedSet.clear();
    for (const t of allTags) {
      if (!keptKeys.has(t.key)) {
        removedSet.add(t.key);
      }
    }
    renderTagPanels(true);
    renderImageList();
    renderActivePreview();
    toast(`已标记删除 ${removedSet.size} 个标签（保留 ${allTags.length - removedSet.size} 个）`, 'ok');
  }

  function renderActivePreview() {
    const it = items[activeIdx];
    if (!it) {
      $('#lt-preview-title').textContent = '最终 .txt 预览（Anima 格式）';
      $('#lt-preview-count').textContent = '0 词';
      $('#lt-preview-text').value = '';
      return;
    }
    const prefixTokens = parsePrefixTokens($('#lt-prefix').value);
    const finalTags = buildFinalTags(it.tags, removedSet, prefixTokens);
    const txtName = it.fileName.replace(/\.[^.]+$/, '') + '.txt';
    $('#lt-preview-title').textContent = `预览：${txtName}`;
    $('#lt-preview-count').textContent = `${finalTags.length} 词`;
    $('#lt-preview-text').value = finalTags.join(', ');
  }

  function renderImageList() {
    const host = $('#lt-img-list');
    host.innerHTML = '';
    const taggedCount = items.filter((it) => it.tags.length > 0).length;
    $('#lt-img-stat').textContent = `${items.length} 张 · 有标签 ${taggedCount} 张`;

    if (!items.length) {
      host.innerHTML = `<div class="preview-placeholder">暂无图片</div>`;
      return;
    }

    const prefixTokens = parsePrefixTokens($('#lt-prefix').value);
    const frag = document.createDocumentFragment();
    items.forEach((it, idx) => {
      const row = document.createElement('div');
      row.className = 'thumb-item' + (idx === activeIdx ? ' selected' : '');
      const finalCount = buildFinalTags(it.tags, removedSet, prefixTokens).length;
      const stateColor =
        it.state === 'done'
          ? 'var(--ok)'
          : it.state === 'failed'
          ? 'var(--danger)'
          : it.state === 'running'
          ? 'var(--accent)'
          : it.hasTxt
          ? 'var(--accent-deep)'
          : 'var(--muted)';
      const stateText =
        it.state === 'done'
          ? `${finalCount} 词`
          : it.state === 'failed'
          ? '失败'
          : it.state === 'running'
          ? '推理中'
          : it.hasTxt
          ? `已有txt (${finalCount})`
          : '待反推';

      row.innerHTML = `
        <div class="thumb-box sm">
          <img src="${escapeHtml(fileToSrc(it.path))}" loading="lazy" alt="" />
        </div>
        <div class="col grow" style="gap: 2px; min-width: 0;">
          <div style="font-size: 12px; font-weight: 600; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">${escapeHtml(it.fileName)}</div>
          <div class="sub-text" style="font-size: 11px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;">${escapeHtml(it.error || it.tags.slice(0, 6).join(', '))}</div>
        </div>
        <div style="text-align:right; flex-shrink:0;">
          <div style="font-size: 11px; font-weight: 600; color: ${stateColor};">${stateText}</div>
        </div>
      `;
      row.onclick = () => {
        activeIdx = idx;
        renderImageList();
        renderActivePreview();
      };
      frag.appendChild(row);
    });
    host.appendChild(frag);
  }

  function readyItemsForCommit() {
    return items.filter((it) => it.state === 'done');
  }

  function updateFooter() {
    const ready = readyItemsForCommit();
    const skipped = items.length - ready.length;
    const canCommit = !running && ready.length > 0;
    $('#lt-commit').disabled = !canCommit;
    $('#lt-run').disabled = running || !items.length;
    $('#lt-stop').disabled = !running;
    $('#lt-pick-dir').disabled = running;
    $('#lt-apply-text').disabled = running || !items.length;
    $('#lt-copy-all').disabled = !items.length;
    $('#lt-restore-text').disabled = running || !removedSet.size;
    if (items.length) {
      const skipNote = skipped > 0 ? `（跳过 ${skipped} 张未打标/失败）` : '';
      $('#lt-footer-note').textContent = `将覆盖写入 ${ready.length} 个 .txt${skipNote} · 已删 ${removedSet.size} 个标签`;
    } else {
      $('#lt-footer-note').textContent = 'Anima 规范：小写、下划线转空格、逗号+空格分隔、UTF-8 覆盖同名 .txt';
    }
  }

  async function pickFolder() {
    if (running) return;
    const dir = await openDialog({
      directory: true,
      multiple: false,
      title: '选择 LoRA 训练集文件夹（平铺目录）',
    });
    if (!dir) return;
    try {
      const scanned = await invoke('tagger_lora_scan_folder', { folder: dir });
      folderPath = dir;
      removedSet.clear();
      items = scanned.map((r) => ({
        path: r.path,
        fileName: r.fileName,
        hasTxt: r.hasTxt,
        tags: r.tags || [],
        state: r.hasTxt && r.tags?.length ? 'done' : 'pending',
        elapsedMs: 0,
        error: null,
      }));
      activeIdx = items.length ? 0 : -1;
      const existingTxt = items.filter((x) => x.hasTxt).length;
      $('#lt-dir-label').textContent = `${folderPath}（${items.length} 张图，已有 ${existingTxt} 个 .txt）`;
      $('#lt-dir-label').title = folderPath;
      $('#lt-prog-bar').style.width = '0%';
      $('#lt-prog-text').textContent = `0 / ${items.length}`;
      $('#lt-status').textContent = items.length
        ? `已载入 ${items.length} 张图，可复制去重串处理，或点击「开始反推」`
        : '该文件夹下没有支持的图片文件';
      renderTagPanels(true);
      renderImageList();
      renderActivePreview();
    } catch (err) {
      toast(`扫描文件夹失败：${err}`, 'error');
    }
  }

  async function runTagging() {
    if (running || !items.length) return;
    const ctx = getContext();
    if (!ctx.modelName) {
      toast('请先在主界面选择一个 WD14 模型', 'error');
      return;
    }

    running = true;
    removedSet.clear();
    $('#lt-prog-bar').style.width = '0%';
    $('#lt-prog-text').textContent = `0 / ${items.length}`;
    $('#lt-status').textContent = '正在加载模型并预热…';
    updateFooter();

    try {
      const res = await invoke('tagger_lora_run', {
        files: items.map((x) => x.path),
        modelName: ctx.modelName,
        threads: ctx.threads,
        device: ctx.device,
        threshold: ctx.threshold,
        characterThreshold: ctx.characterThreshold,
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
      running = false;
      renderTagPanels(true);
      renderImageList();
      renderActivePreview();
      updateFooter();
    }
  }

  async function commitCaptions() {
    const ready = readyItemsForCommit();
    if (running || !ready.length) return;
    const skipped = items.length - ready.length;
    const prefix = $('#lt-prefix').value || '';
    try {
      $('#lt-commit').disabled = true;
      const summary = await invoke('tagger_lora_commit', {
        items: ready.map((x) => ({ path: x.path, tags: x.tags })),
        removedTags: Array.from(removedSet),
        prefix,
      });
      const failedSet = new Set((summary.failedPaths || []).map((p) => p.toLowerCase()));
      const prefixTokens = parsePrefixTokens(prefix);
      for (const it of ready) {
        if (failedSet.has(it.path.toLowerCase())) continue;
        it.tags = buildFinalTags(it.tags, removedSet, prefixTokens);
        it.hasTxt = true;
        it.state = 'done';
      }
      if (summary.failed === 0) {
        removedSet.clear();
        $('#lt-prefix').value = '';
      }
      renderTagPanels(true);
      renderImageList();
      renderActivePreview();
      const skipMsg = skipped > 0 ? `，跳过 ${skipped} 张未打标/失败` : '';
      if (summary.failed > 0) {
        const msg = `已写入 ${summary.saved} 个 .txt，失败 ${summary.failed} 个${skipMsg}`;
        $('#lt-status').textContent = msg;
        toast(msg, 'error');
      } else {
        const msg = `已覆盖写入 ${summary.saved} 个同名 .txt${skipMsg}（未写入 results.csv）`;
        $('#lt-status').textContent = msg;
        toast(msg, 'ok');
      }
    } catch (err) {
      toast(`提交失败：${err}`, 'error');
    } finally {
      updateFooter();
    }
  }

  $('#lt-pick-dir').onclick = pickFolder;
  $('#lt-run').onclick = runTagging;
  $('#lt-stop').onclick = async () => {
    await invoke('tagger_cancel');
    toast('正在停止 LoRA 反推…');
  };
  $('#lt-commit').onclick = commitCaptions;
  $('#lt-cancel-btn').onclick = closeModal;

  $('#lt-mode-text').onclick = () => {
    viewMode = 'text';
    syncModeTabs();
  };
  $('#lt-mode-chips').onclick = () => {
    viewMode = 'chips';
    syncModeTabs();
  };

  $('#lt-copy-all').onclick = async () => {
    const txt = $('#lt-tag-textarea').value.trim();
    if (!txt) {
      toast('当前没有可复制的标签', 'error');
      return;
    }
    await copyText(txt);
    const count = parsePastedTagKeys(txt).size;
    toast(`已复制 ${count} 个去重标签`, 'ok');
  };
  $('#lt-apply-text').onclick = applyTextareaDeletions;
  $('#lt-tag-textarea').oninput = updateTextDiffHint;

  const restoreAllRemoved = () => {
    if (running || !removedSet.size) return;
    removedSet.clear();
    renderTagPanels(true);
    renderImageList();
    renderActivePreview();
    toast('已恢复全部标签', 'ok');
  };
  $('#lt-restore-text').onclick = restoreAllRemoved;
  $('#lt-restore-all').onclick = restoreAllRemoved;

  $('#lt-prefix').oninput = () => {
    renderImageList();
    renderActivePreview();
  };
  $('#lt-tag-search').oninput = (e) => {
    searchQuery = e.target.value || '';
    renderTagPanels(false);
  };
  $('#lt-f-all').onclick = () => {
    filterMode = 'all';
    syncFilterButtons();
    renderTagPanels(false);
  };
  $('#lt-f-kept').onclick = () => {
    filterMode = 'kept';
    syncFilterButtons();
    renderTagPanels(false);
  };
  $('#lt-f-removed').onclick = () => {
    filterMode = 'removed';
    syncFilterButtons();
    renderTagPanels(false);
  };

  listen('tagger:lora-item', (e) => {
    if (closed) return;
    const u = e.payload;
    const idx = items.findIndex((x) => x.path.toLowerCase() === u.path.toLowerCase());
    if (idx >= 0) {
      const it = items[idx];
      it.state = u.state;
      if (u.state === 'done') {
        const text = u.copyText || u.tags || '';
        it.tags = text
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean);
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
      renderTagPanels(true);
      renderImageList();
      if (idx === activeIdx) renderActivePreview();
    } else {
      renderImageList();
    }
  }).then((fn) => {
    if (closed) {
      try {
        fn();
      } catch {}
    } else {
      unlistenFn = fn;
    }
  });

  showModal({
    title: 'LoRA 训练集打标（Anima 格式 · 不写入 CSV）',
    bodyEl,
    footerEl,
    width: 'min(980px, 94vw)',
    height: 'min(82vh, 760px)',
    flexBody: true,
  });

  registerModalCloseHook(() => {
    if (closed) return;
    closed = true;
    if (running) {
      invoke('tagger_cancel').catch(() => {});
    }
    if (unlistenFn) {
      try {
        unlistenFn();
      } catch {}
      unlistenFn = null;
    }
  });
}

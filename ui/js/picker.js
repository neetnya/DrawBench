import { escapeHtml, registerModalCloseHook } from './api.js';

let activePopover = null;

export function closeActivePicker() {
  if (!activePopover) return;
  activePopover.cleanup();
  activePopover = null;
}

registerModalCloseHook(closeActivePicker);

/**
 * 通用可搜索下拉框 / LoraPicker 组件（挂载到 document.body 避免被弹窗裁剪）。
 *
 * options:
 *   value: string
 *   items: Array<string | { value, label?, sub?, category?, searchText? }>
 *   categories?: string[]          // 若提供，显示分类胶囊快捷筛选条（LoraPicker 用）
 *   getInitialCategory?: () => string
 *   onCategoryChange?: (cat: string) => void
 *   placeholder?: string
 *   searchPlaceholder?: string
 *   allowCustom?: boolean          // 默认 true：ComfyUI 未启动时也允许手填自定义值
 *   onChange: (newValue: string) => void
 */
export function createSearchPicker(opts) {
  const {
    value = '',
    items = [],
    categories = [],
    getInitialCategory,
    onCategoryChange,
    placeholder = '请选择…',
    searchPlaceholder = '输入关键词筛选（空格分隔）…',
    allowCustom = true,
    onChange,
  } = opts;

  let currentValue = value || '';

  const normalizedItems = items.map((it) => {
    if (typeof it === 'string') {
      return { value: it, label: it, sub: '', category: '', searchText: it.toLowerCase() };
    }
    const label = it.label || it.value;
    const sub = it.sub || '';
    const category = it.category || '';
    const searchText = (it.searchText || `${label} ${it.value} ${sub} ${category}`).toLowerCase();
    return { value: it.value, label, sub, category, searchText };
  });

  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'picker-trigger';

  function updateDisplay() {
    const matched = normalizedItems.find(
      (x) => x.value.toLowerCase() === currentValue.toLowerCase()
    );
    const text = matched
      ? matched.sub
        ? `${matched.label} · ${matched.sub}`
        : matched.label
      : currentValue;
    btn.innerHTML = `
      <span class="picker-text ${text ? '' : 'muted'}">${escapeHtml(text || placeholder)}</span>
      <span class="picker-arrow" aria-hidden="true">▾</span>
    `;
    btn.title = currentValue || placeholder;
  }

  updateDisplay();

  function openPopover() {
    if (activePopover && activePopover.trigger === btn) {
      closeActivePicker();
      return;
    }
    closeActivePicker();

    btn.classList.add('open');
    const rect = btn.getBoundingClientRect();
    const pop = document.createElement('div');
    pop.className = 'picker-popover';

    const width = Math.max(rect.width, categories.length ? 380 : 240);
    const maxW = Math.min(540, window.innerWidth - 20);
    const finalW = Math.min(width, maxW);
    let left = rect.left;
    if (left + finalW > window.innerWidth - 10) {
      left = Math.max(10, window.innerWidth - finalW - 10);
    }

    const margin = 12;
    const gap = 4;
    const viewportH = Math.max(240, window.innerHeight - margin * 2);
    const hasCats = categories.length > 0;
    const popMaxH = Math.min(hasCats ? 460 : 360, viewportH);
    const minComfortH = Math.min(hasCats ? 340 : 260, viewportH);

    const spaceBelow = window.innerHeight - rect.bottom - margin - gap;
    const spaceAbove = rect.top - margin - gap;

    pop.style.width = `${finalW}px`;
    pop.style.left = `${left}px`;
    if (spaceBelow >= minComfortH) {
      pop.style.top = `${rect.bottom + gap}px`;
      pop.style.maxHeight = `${Math.min(popMaxH, spaceBelow)}px`;
    } else if (spaceAbove >= minComfortH) {
      pop.style.bottom = `${window.innerHeight - rect.top + gap}px`;
      pop.style.maxHeight = `${Math.min(popMaxH, spaceAbove)}px`;
    } else {
      // 触发按钮在窗口中部、上下单侧空间都不足时，直接夹紧在视口内以保证充足列表高度
      const idealTop =
        spaceBelow >= spaceAbove ? rect.bottom + gap : rect.top - gap - popMaxH;
      const clampedTop = Math.max(
        margin,
        Math.min(idealTop, window.innerHeight - margin - popMaxH)
      );
      pop.style.top = `${clampedTop}px`;
      pop.style.maxHeight = `${popMaxH}px`;
    }

    let selectedCat = '';
    if (categories.length && typeof getInitialCategory === 'function') {
      const init = (getInitialCategory() || '').trim();
      const matchedCat = categories.find((c) => c.toLowerCase() === init.toLowerCase());
      selectedCat = matchedCat || '';
    }
    pop.innerHTML = `
      <div class="picker-head">
        <input class="picker-search" type="text" placeholder="${escapeHtml(searchPlaceholder)}" />
        ${categories.length ? `<div class="picker-cats"></div>` : ''}
        <div class="picker-count sub-text"></div>
      </div>
      <div class="picker-list scroll-stable"></div>
    `;

    const searchInput = pop.querySelector('.picker-search');
    const catsEl = pop.querySelector('.picker-cats');
    const countEl = pop.querySelector('.picker-count');
    const listEl = pop.querySelector('.picker-list');

    function renderCats() {
      if (!catsEl) return;
      catsEl.innerHTML = '';
      const all = ['', ...categories];
      for (const c of all) {
        const pill = document.createElement('button');
        pill.type = 'button';
        pill.className = `cat-pill ${selectedCat === c ? 'active' : ''}`;
        pill.textContent = c || '全部';
        pill.onclick = (e) => {
          e.stopPropagation();
          selectedCat = c;
          onCategoryChange?.(c);
          renderCats();
          renderList();
        };
        catsEl.appendChild(pill);
      }
    }

    function selectVal(val) {
      currentValue = val;
      updateDisplay();
      closeActivePicker();
      onChange?.(val);
    }

    function renderList() {
      const rawQuery = searchInput.value.trim();
      const tokens = rawQuery.toLowerCase().split(/\s+/).filter(Boolean);
      const filtered = normalizedItems.filter((it) => {
        if (selectedCat && it.category.toLowerCase() !== selectedCat.toLowerCase()) return false;
        return tokens.every((t) => it.searchText.includes(t));
      });

      countEl.textContent = `共 ${filtered.length} / ${normalizedItems.length} 项`;
      listEl.innerHTML = '';

      for (const it of filtered) {
        const opt = document.createElement('div');
        const isSel = it.value.toLowerCase() === currentValue.toLowerCase();
        opt.className = `picker-opt ${isSel ? 'selected' : ''}`;
        opt.title = it.value;
        opt.innerHTML = `
          <div class="picker-opt-main">
            <span class="picker-opt-label">${escapeHtml(it.label)}</span>
            ${it.category ? `<span class="badge">${escapeHtml(it.category)}</span>` : ''}
          </div>
          ${it.sub ? `<div class="picker-opt-sub">${escapeHtml(it.sub)}</div>` : ''}
        `;
        opt.onclick = () => selectVal(it.value);
        listEl.appendChild(opt);
      }

      if (allowCustom && rawQuery && !filtered.some((x) => x.value.toLowerCase() === rawQuery.toLowerCase())) {
        const customBtn = document.createElement('div');
        customBtn.className = 'picker-opt custom';
        customBtn.innerHTML = `<span>使用自定义值：<b>${escapeHtml(rawQuery)}</b></span>`;
        customBtn.onclick = () => selectVal(rawQuery);
        listEl.appendChild(customBtn);
      }

      if (!filtered.length) {
        const empty = document.createElement('div');
        empty.className = 'sub-text';
        empty.style.padding = '12px';
        empty.style.textAlign = 'center';
        empty.textContent = normalizedItems.length
          ? '没有匹配项（回车可直接使用输入内容）'
          : '暂无候选（可同步 ComfyUI 模型列表，或直接输入后回车）';
        listEl.appendChild(empty);
      }
    }

    searchInput.oninput = renderList;
    searchInput.onkeydown = (e) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        closeActivePicker();
      } else if (e.key === 'Enter') {
        e.preventDefault();
        const firstOpt =
          listEl.querySelector('.picker-opt:not(.custom)') || listEl.querySelector('.picker-opt');
        if (firstOpt) firstOpt.click();
        else if (allowCustom && searchInput.value.trim()) selectVal(searchInput.value.trim());
      }
    };

    renderCats();
    renderList();
    document.body.appendChild(pop);
    searchInput.focus();

    const onDocMouseDown = (e) => {
      if (!pop.contains(e.target) && !btn.contains(e.target)) {
        closeActivePicker();
      }
    };
    const onScroll = (e) => {
      if (!pop.contains(e.target)) {
        closeActivePicker();
      }
    };
    const onDocKeyDown = (e) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        closeActivePicker();
      }
    };
    const onResize = () => closeActivePicker();
    document.addEventListener('mousedown', onDocMouseDown, true);
    document.addEventListener('scroll', onScroll, true);
    document.addEventListener('keydown', onDocKeyDown, true);
    window.addEventListener('resize', onResize);

    activePopover = {
      trigger: btn,
      cleanup: () => {
        btn.classList.remove('open');
        pop.remove();
        document.removeEventListener('mousedown', onDocMouseDown, true);
        document.removeEventListener('scroll', onScroll, true);
        document.removeEventListener('keydown', onDocKeyDown, true);
        window.removeEventListener('resize', onResize);
      },
    };
  }

  btn.onclick = (e) => {
    e.stopPropagation();
    openPopover();
  };

  btn.setValue = (val) => {
    currentValue = val || '';
    updateDisplay();
  };

  return btn;
}

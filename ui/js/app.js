import { copyText, listen } from './api.js';
import { Bridge } from './state.js';
import { mountBatchView } from './views/batch.js';
import { mountGachaView } from './views/gacha.js';
import { mountMetadataView } from './views/metadata.js';
import { mountTaggerView } from './views/tagger.js';
import { mountLoraTaggerView } from './views/lora_tagger.js';
import { mountCollageView } from './views/collage.js';
import { mountQuickSearchView } from './views/quicksearch.js';
import { mountSettingsView } from './views/settings.js';

const MODULES = [
  {
    id: 'batch',
    title: '批量提交',
    desc: '按工作流配置批量排队提交到 ComfyUI',
    icon: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><polygon points="6 4 20 12 6 20 6 4"></polygon></svg>`,
    mount: mountBatchView,
  },
  {
    id: 'gacha',
    title: '提示词抽卡',
    desc: '按模块化 Danbooru 词库随机生成提示词',
    icon: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="3"></rect><circle cx="8.5" cy="8.5" r="1.2" fill="currentColor"></circle><circle cx="15.5" cy="15.5" r="1.2" fill="currentColor"></circle><circle cx="15.5" cy="8.5" r="1.2" fill="currentColor"></circle><circle cx="8.5" cy="15.5" r="1.2" fill="currentColor"></circle></svg>`,
    mount: mountGachaView,
  },
  {
    id: 'metadata',
    title: '参数读取',
    desc: '读取 ComfyUI / WebUI / NovelAI 图片内嵌参数',
    icon: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2"></rect><circle cx="8.5" cy="8.5" r="1.5"></circle><polyline points="21 15 16 10 5 21"></polyline></svg>`,
    mount: mountMetadataView,
  },
  {
    id: 'tagger',
    title: '反推标签',
    desc: 'WD14 本地 ONNX 批量反推标签',
    icon: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M20.59 13.41l-7.17 7.17a2 2 0 0 1-2.83 0L2 12V2h10l8.59 8.59a2 2 0 0 1 0 2.82z"></path><line x1="7" y1="7" x2="7.01" y2="7"></line></svg>`,
    mount: mountTaggerView,
  },
  {
    id: 'lora-tagger',
    title: 'LoRA 打标',
    desc: 'Anima 训练集打标、单图精修与全局删词（覆盖写入同名 .txt）',
    icon: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9"></path><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5z"></path></svg>`,
    mount: mountLoraTaggerView,
  },
  {
    id: 'collage',
    title: '对比图',
    desc: '多模型对比拼图生成',
    icon: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="7" height="7"></rect><rect x="14" y="3" width="7" height="7"></rect><rect x="14" y="14" width="7" height="7"></rect><rect x="3" y="14" width="7" height="7"></rect></svg>`,
    mount: mountCollageView,
  },
  {
    id: 'quick-search',
    title: '快捷搜索',
    desc: '按预设网址模板快速打开默认浏览器搜索',
    icon: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"></circle><line x1="21" y1="21" x2="16.65" y2="16.65"></line></svg>`,
    mount: mountQuickSearchView,
  },
];

const mounted = new Map();
let activeId = null;

function ensureMounted(id) {
  if (mounted.has(id)) return mounted.get(id);
  const host = document.getElementById('content-host');
  const page = document.createElement('section');
  page.className = 'module-page';
  page.dataset.module = id;
  host.appendChild(page);

  let controller = {};
  if (id === 'settings') {
    controller = mountSettingsView(page) || {};
  } else {
    const mod = MODULES.find((m) => m.id === id);
    if (mod) controller = mod.mount(page) || {};
  }

  const entry = { page, controller };
  mounted.set(id, entry);
  return entry;
}

function switchModule(id) {
  if (activeId === id) return;
  if (activeId && mounted.has(activeId)) {
    const prev = mounted.get(activeId);
    prev.page.classList.remove('active');
    prev.controller?.onDeactivated?.();
  }

  const next = ensureMounted(id);
  next.page.classList.add('active');
  next.controller?.onActivated?.();
  activeId = id;

  document.querySelectorAll('.nav-btn').forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.module === id);
  });
}

function disableNativeAutocomplete() {
  const apply = (el) => {
    if (!(el instanceof Element)) return;
    if (el.matches('input, textarea, form')) {
      el.setAttribute('autocomplete', 'off');
      el.setAttribute('autocorrect', 'off');
      el.setAttribute('autocapitalize', 'off');
      el.setAttribute('spellcheck', 'false');
    }
    el.querySelectorAll?.('input, textarea, form').forEach((child) => {
      child.setAttribute('autocomplete', 'off');
      child.setAttribute('autocorrect', 'off');
      child.setAttribute('autocapitalize', 'off');
      child.setAttribute('spellcheck', 'false');
    });
  };

  apply(document.body);

  const observer = new MutationObserver((mutations) => {
    for (const m of mutations) {
      for (const node of m.addedNodes) {
        apply(node);
      }
    }
  });
  observer.observe(document.body, { childList: true, subtree: true });

  document.addEventListener(
    'focusin',
    (e) => {
      if (e.target instanceof Element && e.target.matches('input, textarea')) {
        apply(e.target);
      }
    },
    true
  );
}

function initCustomContextMenu() {
  let menuEl = null;

  const closeMenu = () => {
    if (menuEl) {
      menuEl.remove();
      menuEl = null;
    }
  };

  const isTextInput = (el) => {
    if (!(el instanceof HTMLElement)) return false;
    if (el.tagName === 'TEXTAREA') return true;
    if (el.tagName !== 'INPUT') return false;
    const t = (el.type || 'text').toLowerCase();
    return ['text', 'search', 'url', 'email', 'password', 'number', 'tel'].includes(t);
  };

  const insertAtCursor = (el, text) => {
    if (typeof el.selectionStart === 'number' && typeof el.selectionEnd === 'number') {
      const start = el.selectionStart;
      const end = el.selectionEnd;
      el.setRangeText(text, start, end, 'end');
    } else {
      el.value = (el.value || '') + text;
    }
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };

  document.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    closeMenu();

    const target = e.target;
    const items = [];

    if (isTextInput(target)) {
      const editable = !target.readOnly && !target.disabled;
      const isNumber =
        target.tagName === 'INPUT' && (target.type || '').toLowerCase() === 'number';
      const hasSel = isNumber
        ? target.value !== ''
        : typeof target.selectionStart === 'number' &&
          typeof target.selectionEnd === 'number' &&
          target.selectionEnd > target.selectionStart;
      const selectedText = isNumber
        ? target.value
        : hasSel
        ? target.value.slice(target.selectionStart, target.selectionEnd)
        : '';

      if (editable) {
        items.push({
          label: '剪切',
          disabled: !hasSel,
          action: async () => {
            if (!hasSel) return;
            await copyText(selectedText);
            if (isNumber) {
              target.value = '';
              target.dispatchEvent(new Event('input', { bubbles: true }));
              target.dispatchEvent(new Event('change', { bubbles: true }));
            } else {
              insertAtCursor(target, '');
            }
          },
        });
      }
      items.push({
        label: '复制',
        disabled: !hasSel,
        action: async () => {
          if (hasSel) await copyText(selectedText);
        },
      });
      if (editable) {
        items.push({
          label: '粘贴',
          disabled: false,
          action: async () => {
            try {
              const clip = await navigator.clipboard.readText();
              if (!clip) return;
              target.focus();
              if (isNumber) {
                const trimmed = clip.trim();
                if (/^[+-]?(\d+(\.\d*)?|\.\d+)$/.test(trimmed)) {
                  target.value = trimmed;
                  target.dispatchEvent(new Event('input', { bubbles: true }));
                  target.dispatchEvent(new Event('change', { bubbles: true }));
                }
              } else {
                insertAtCursor(target, clip);
              }
            } catch {}
          },
        });
      }
      items.push({
        label: '全选',
        disabled: !target.value,
        action: () => {
          target.focus();
          target.select();
        },
      });
    } else {
      const selText = window.getSelection?.()?.toString() || '';
      if (selText.trim()) {
        items.push({
          label: '复制',
          disabled: false,
          action: () => copyText(selText),
        });
      }
    }

    if (!items.length) return;

    const menu = document.createElement('div');
    menu.className = 'app-ctx-menu';
    for (const it of items) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'app-ctx-item';
      btn.textContent = it.label;
      btn.disabled = !!it.disabled;
      btn.onmousedown = (ev) => ev.preventDefault();
      btn.onclick = async () => {
        closeMenu();
        await it.action();
      };
      menu.appendChild(btn);
    }

    document.body.appendChild(menu);
    const mw = menu.offsetWidth || 120;
    const mh = menu.offsetHeight || 120;
    const left = Math.min(e.clientX, window.innerWidth - mw - 8);
    const top = Math.min(e.clientY, window.innerHeight - mh - 8);
    menu.style.left = `${Math.max(6, left)}px`;
    menu.style.top = `${Math.max(6, top)}px`;
    menuEl = menu;
  });

  document.addEventListener('mousedown', (e) => {
    if (menuEl && !menuEl.contains(e.target)) closeMenu();
  }, true);
  document.addEventListener('scroll', closeMenu, true);
  window.addEventListener('blur', closeMenu);
  window.addEventListener('resize', closeMenu);
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') closeMenu();
  });
}

function initShell() {
  disableNativeAutocomplete();
  initCustomContextMenu();

  const navList = document.getElementById('nav-list');
  for (const mod of MODULES) {
    const btn = document.createElement('button');
    btn.className = 'nav-btn';
    btn.dataset.module = mod.id;
    btn.title = mod.desc;
    btn.innerHTML = `<span class="nav-icon" aria-hidden="true">${mod.icon}</span><span>${mod.title}</span>`;
    btn.onclick = () => switchModule(mod.id);
    navList.appendChild(btn);
  }

  const settingsBtn = document.querySelector('.sidebar-bottom .nav-btn');
  if (settingsBtn) {
    settingsBtn.onclick = () => switchModule('settings');
  }

  Bridge.registerNavigate(switchModule);

  // 预挂载批量提交以便第一时间接收来自抽卡/参数读取/反推的投递
  ensureMounted('batch');
  switchModule('batch');

  // 路由 Tauri 文件拖放到当前激活模块（弹窗打开时忽略）
  listen('tauri://drag-drop', (event) => {
    const modalRoot = document.getElementById('modal-root');
    if (modalRoot && !modalRoot.classList.contains('hidden')) return;
    const paths = event?.payload?.paths || [];
    if (!paths.length || !activeId) return;
    const cur = mounted.get(activeId);
    cur?.controller?.onFilesDropped?.(paths);
  });
}

window.addEventListener('DOMContentLoaded', initShell);

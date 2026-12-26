// Tauri v2 全局 API 封装（启用 withGlobalTauri: true，无需任何 npm 构建步骤）

function getTauri() {
  return window.__TAURI__ || null;
}

export async function invoke(cmd, args = {}) {
  const t = getTauri();
  if (!t?.core?.invoke) {
    throw new Error('未检测到 Tauri 运行环境');
  }
  return t.core.invoke(cmd, args);
}

export async function listen(eventName, handler) {
  const t = getTauri();
  if (!t?.event?.listen) {
    return () => {};
  }
  return t.event.listen(eventName, handler);
}

export function fileToSrc(path, cacheKey = '') {
  if (!path) return '';
  const t = getTauri();
  let url = t?.core?.convertFileSrc
    ? t.core.convertFileSrc(path)
    : `file:///${path.replace(/\\/g, '/')}`;
  if (cacheKey !== '' && cacheKey !== null && cacheKey !== undefined) {
    const sep = url.includes('?') ? '&' : '?';
    url += `${sep}v=${encodeURIComponent(String(cacheKey))}`;
  }
  return url;
}

export async function openDialog(options = {}) {
  const t = getTauri();
  if (!t?.dialog?.open) {
    throw new Error('Tauri dialog 插件未就绪');
  }
  return t.dialog.open(options);
}

export async function copyText(text) {
  if (!text) return false;
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand('copy');
    document.body.removeChild(ta);
    return ok;
  }
}

export function toast(message, type = '') {
  const root = document.getElementById('toast-container');
  if (!root) return;
  const el = document.createElement('div');
  el.className = `toast ${type}`.trim();
  el.textContent = message;
  root.appendChild(el);
  setTimeout(() => {
    el.style.opacity = '0';
    el.style.transition = 'opacity 0.25s';
    setTimeout(() => el.remove(), 260);
  }, 2600);
}

export function escapeHtml(str) {
  return String(str ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

export function formatBytes(bytes) {
  if (!bytes || bytes <= 0) return '0 B';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(2)} MB`;
}

const modalCloseHooks = new Set();
let activeModalBeforeClose = null;

export function registerModalCloseHook(fn) {
  modalCloseHooks.add(fn);
}

function runModalCloseHooks() {
  for (const fn of modalCloseHooks) {
    try {
      fn();
    } catch {}
  }
}

export function requestCloseModal(reason = 'close') {
  if (typeof activeModalBeforeClose === 'function') {
    const allowed = activeModalBeforeClose(reason);
    if (allowed === false) return false;
  }
  closeModal();
  return true;
}

export function showModal({
  title,
  titleBadgeEl,
  headerActionsEl,
  bodyEl,
  footerEl,
  width,
  height,
  flexBody = false,
  dialogClass = '',
  bodyClass = '',
  beforeClose = null,
}) {
  runModalCloseHooks();
  activeModalBeforeClose = typeof beforeClose === 'function' ? beforeClose : null;
  const root = document.getElementById('modal-root');
  root.innerHTML = '';
  const dlg = document.createElement('div');
  dlg.className = `modal-dialog ${dialogClass}`.trim();
  if (width) dlg.style.width = width;
  if (height) dlg.style.height = height;

  const head = document.createElement('div');
  head.className = 'modal-header';
  const headLeft = document.createElement('div');
  headLeft.className = 'row';
  headLeft.style.minWidth = '0';
  headLeft.style.gap = '8px';
  const titleEl = document.createElement('span');
  titleEl.className = 'card-title modal-title';
  titleEl.textContent = title;
  titleEl.title = title || '';
  headLeft.appendChild(titleEl);
  if (titleBadgeEl) headLeft.appendChild(titleBadgeEl);
  head.appendChild(headLeft);

  const headRight = document.createElement('div');
  headRight.className = 'row';
  headRight.style.gap = '8px';
  headRight.style.flexShrink = '0';
  if (headerActionsEl) headRight.appendChild(headerActionsEl);
  const closeBtn = document.createElement('button');
  closeBtn.className = 'btn btn-sm';
  closeBtn.textContent = '关闭';
  closeBtn.onclick = () => requestCloseModal('header');
  headRight.appendChild(closeBtn);
  head.appendChild(headRight);

  const body = document.createElement('div');
  body.className = `${flexBody ? 'modal-body flex-body' : 'modal-body'} ${bodyClass}`.trim();
  if (typeof bodyEl === 'string') body.innerHTML = bodyEl;
  else if (bodyEl) body.appendChild(bodyEl);

  dlg.appendChild(head);
  dlg.appendChild(body);

  if (footerEl) {
    const foot = document.createElement('div');
    foot.className = 'modal-footer';
    foot.appendChild(footerEl);
    dlg.appendChild(foot);
  }

  root.appendChild(dlg);
  root.classList.remove('hidden');
  let downOnBackdrop = false;
  root.onmousedown = (e) => {
    downOnBackdrop = e.target === root;
  };
  root.onclick = (e) => {
    if (downOnBackdrop && e.target === root) requestCloseModal('backdrop');
    downOnBackdrop = false;
  };
}

export function showImageLightbox(src, title = '图片原图预览') {
  if (!src) return;
  const img = document.createElement('img');
  img.className = 'lightbox-img';
  img.src = src;
  img.alt = title;
  img.title = '点击空白处或按 Esc 关闭';
  showModal({
    title,
    bodyEl: img,
    flexBody: true,
    dialogClass: 'lightbox-dialog',
    bodyClass: 'lightbox-body',
  });
}

document.addEventListener('keydown', (e) => {
  if (e.key !== 'Escape') return;
  if (document.querySelector('.picker-popover') || document.querySelector('.app-ctx-menu')) return;
  const root = document.getElementById('modal-root');
  if (root && !root.classList.contains('hidden')) {
    requestCloseModal('escape');
  }
});

export function closeModal() {
  activeModalBeforeClose = null;
  runModalCloseHooks();
  document.querySelectorAll('.picker-popover').forEach((el) => el.remove());
  document.querySelectorAll('.picker-trigger.open').forEach((el) => el.classList.remove('open'));
  const root = document.getElementById('modal-root');
  root.classList.add('hidden');
  root.innerHTML = '';
}

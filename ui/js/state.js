// 模块间通信中枢（等价于原版 SharedContext + AiBridge）

import { toast } from './api.js';

const handlers = {
  navigate: null,
  batchSink: null,
  quickSearchRefresh: null,
};

const LORA_CAT_STORAGE_KEY = 'drawbench.loraCategoryFilter';
let loraCategoryFilter = (() => {
  try {
    return localStorage.getItem(LORA_CAT_STORAGE_KEY) || '';
  } catch {
    return '';
  }
})();

export const Bridge = {
  registerNavigate(fn) {
    handlers.navigate = fn;
  },
  registerBatchSink(fn) {
    handlers.batchSink = fn;
  },
  registerQuickSearchRefresh(fn) {
    handlers.quickSearchRefresh = fn;
  },

  navigate(moduleId) {
    if (handlers.navigate) handlers.navigate(moduleId);
  },

  sendToBatchQueue(text, source) {
    if (!text?.trim()) return;
    handlers.batchSink?.({ action: 'replace', text: text.trim(), source });
    this.navigate('batch');
    toast(`已将「${source}」正向词发送到批量提交`, 'ok');
  },

  appendToBatchQueue(text, source) {
    if (!text?.trim()) return;
    handlers.batchSink?.({ action: 'append', text: text.trim(), source });
    toast(`已将「${source}」正向词追加到批量提交队列`, 'ok');
  },

  sendToBatchNegative(text, source) {
    if (!text?.trim()) return;
    handlers.batchSink?.({ action: 'negative', text: text.trim(), source });
    this.navigate('batch');
    toast(`已将「${source}」负向词发送到批量提交`, 'ok');
  },

  appendToBatchNegative(text, source) {
    if (!text?.trim()) return;
    handlers.batchSink?.({ action: 'negative-append', text: text.trim(), source });
    toast(`已将「${source}」负向词追加到批量提交`, 'ok');
  },

  notifyBatchReloadWorkflows() {
    handlers.batchSink?.({ action: 'reload-workflows' });
  },

  notifyQuickSearchUpdated() {
    handlers.quickSearchRefresh?.();
  },

  getLoraCategoryFilter() {
    return loraCategoryFilter;
  },

  setLoraCategoryFilter(cat) {
    loraCategoryFilter = (cat || '').trim();
    try {
      localStorage.setItem(LORA_CAT_STORAGE_KEY, loraCategoryFilter);
    } catch {}
  },

  resolveLoraCategory(categories = [], { allowNone = false } = {}) {
    const saved = loraCategoryFilter;
    if (!saved) return '';
    if (saved === '__none__') return allowNone ? '__none__' : '';
    const matched = (categories || []).find(
      (c) => (c || '').trim().toLowerCase() === saved.toLowerCase()
    );
    return matched || '';
  },
};

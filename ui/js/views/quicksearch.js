import { escapeHtml, invoke, toast } from '../api.js';
import { Bridge } from '../state.js';

export function mountQuickSearchView(root) {
  let targets = [];
  const queryMap = new Map();

  root.innerHTML = `
    <div class="card grow">
      <div class="card-head">
        <span class="card-title">快捷搜索</span>
        <button id="qs-go-settings" class="btn btn-sm">前往设置管理目标</button>
      </div>
      <div id="qs-body" class="card-body col" style="gap: 10px;"></div>
    </div>
  `;

  const $ = (sel) => root.querySelector(sel);

  async function load() {
    const s = await invoke('quicksearch_get_settings');
    targets = s.targets || [];
    render();
  }

  function render() {
    const host = $('#qs-body');
    if (!targets.length) {
      host.innerHTML = `
        <div class="preview-placeholder">
          还没有配置快捷搜索目标。点击右上角「前往设置管理目标」添加（例如：<code>https://danbooru.donmai.us/posts?tags=搜索词</code>）。
        </div>
      `;
      return;
    }

    host.innerHTML = '';
    for (const t of targets) {
      const key = `${t.name}|${t.template}`;
      const row = document.createElement('div');
      row.className = 'row';
      row.innerHTML = `
        <span class="field-label" style="min-width: 110px; font-weight: 600;">${escapeHtml(t.name)}</span>
        <input class="grow" type="text" placeholder="输入关键词后回车搜索…" value="${escapeHtml(queryMap.get(key) || '')}" />
        <button class="btn btn-primary">搜索</button>
      `;
      const input = row.querySelector('input');
      const run = async () => {
        const q = input.value.trim();
        if (!q) {
          toast(`请在「${t.name}」输入搜索词`, 'error');
          return;
        }
        try {
          await invoke('quicksearch_open', { template: t.template, query: q });
        } catch (err) {
          toast(String(err), 'error');
        }
      };
      input.oninput = () => queryMap.set(key, input.value);
      input.onkeydown = (e) => {
        if (e.key === 'Enter') {
          e.preventDefault();
          run();
        }
      };
      row.querySelector('button').onclick = run;
      host.appendChild(row);
    }
  }

  $('#qs-go-settings').onclick = () => Bridge.navigate('settings');
  Bridge.registerQuickSearchRefresh(() => load());
  load();

  return {
    onActivated: () => load(),
  };
}

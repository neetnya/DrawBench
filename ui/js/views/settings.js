import { escapeHtml, invoke, toast } from '../api.js';
import { Bridge } from '../state.js';

export function mountSettingsView(root) {
  let paths = null;
  let targets = [];

  root.innerHTML = `
    <div class="scroll-stack">
      <!-- 快捷搜索配置 -->
      <div class="card">
        <div class="card-head">
          <span class="card-title">快捷搜索目标</span>
          <div class="row">
            <button id="s-qs-add" class="btn btn-sm">+ 添加一行</button>
            <button id="s-qs-save" class="btn btn-sm btn-primary">保存快捷搜索</button>
          </div>
        </div>
        <div class="card-body col" style="gap: 8px;">
          <div class="sub-text">填写搜索名称与网址模板，在需要替换为查询词的位置填入「<b>搜索词</b>」。</div>
          <div id="s-qs-rows" class="col" style="gap: 8px;"></div>
        </div>
      </div>

      <!-- 便携目录 -->
      <div class="card">
        <div class="card-head">
          <span class="card-title">便携数据目录</span>
        </div>
        <div class="card-body col" style="gap: 10px;">
          <div id="s-paths" style="display:grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 10px;"></div>
          <div class="sub-text">engine / models / data 均在程序目录下，整包拷贝即可迁移；删掉 data 目录即恢复出厂设置。</div>
        </div>
      </div>
    </div>
  `;

  const $ = (sel) => root.querySelector(sel);

  function renderQuickSearch() {
    const host = $('#s-qs-rows');
    if (!targets.length) {
      host.innerHTML = `<div class="sub-text">暂无搜索目标，点击右上角「+ 添加一行」新增。</div>`;
      return;
    }
    host.innerHTML = '';
    targets.forEach((t, idx) => {
      const box = document.createElement('div');
      box.className = 'card';
      box.style.padding = '8px 10px';
      box.innerHTML = `
        <div class="row" style="margin-bottom: 6px;">
          <span class="field-label">名称</span>
          <input data-k="name" class="grow" type="text" value="${escapeHtml(t.name)}" placeholder="如 Danbooru" />
          <button class="btn btn-sm">删除</button>
        </div>
        <div class="row">
          <span class="field-label">地址</span>
          <input data-k="template" class="grow mono" type="text" value="${escapeHtml(t.template)}" placeholder="https://example.com/search?q=搜索词" />
        </div>
      `;
      box.querySelector('[data-k="name"]').oninput = (e) => (t.name = e.target.value);
      box.querySelector('[data-k="template"]').oninput = (e) => (t.template = e.target.value);
      box.querySelector('button').onclick = () => {
        targets.splice(idx, 1);
        renderQuickSearch();
      };
      host.appendChild(box);
    });
  }

  async function init() {
    paths = await invoke('get_app_paths');
    const dirItems = [
      ['程序根目录', paths.appDir],
      ['配置与日志 (data)', paths.dataDir],
      ['反推模型 (models)', paths.modelsDir],
      ['抽卡词库 (engine)', paths.engineDir],
    ];
    const host = $('#s-paths');
    host.innerHTML = '';
    for (const [label, dirPath] of dirItems) {
      const card = document.createElement('div');
      card.className = 'kv-chip row';
      card.style.padding = '10px 12px';
      card.style.gap = '10px';
      card.innerHTML = `
        <div class="col grow" style="gap: 3px; min-width: 0;">
          <div class="kv-k">${escapeHtml(label)}</div>
          <div class="kv-v mono selectable" style="font-size:12px; word-break: normal; overflow-wrap: anywhere;" title="${escapeHtml(dirPath)}">${escapeHtml(dirPath)}</div>
        </div>
        <button class="btn btn-sm" style="flex-shrink: 0;">打开</button>
      `;
      card.querySelector('button').onclick = async () => {
        try {
          await invoke('open_directory', { path: dirPath });
        } catch (err) {
          toast(`打开目录失败：${err}`, 'error');
        }
      };
      host.appendChild(card);
    }

    const qs = await invoke('quicksearch_get_settings');
    targets = qs.targets || [];
    renderQuickSearch();
  }

  $('#s-qs-add').onclick = () => {
    targets.push({ name: '', template: '' });
    renderQuickSearch();
  };

  $('#s-qs-save').onclick = async () => {
    try {
      const saved = await invoke('quicksearch_save_settings', { settings: { targets } });
      targets = saved.targets || [];
      renderQuickSearch();
      Bridge.notifyQuickSearchUpdated();
      toast('快捷搜索已保存', 'ok');
    } catch (err) {
      toast(String(err), 'error');
    }
  };

  init();
  return {};
}

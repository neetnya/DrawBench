import { copyText, escapeHtml, invoke, toast } from '../api.js';
import { Bridge } from '../state.js';

export function mountGachaView(root) {
  let opts = null;
  let combos = null;

  root.innerHTML = `
    <!-- 主体：左 抽卡设置（445px）| 右 Tab（提示词 / 抽取明细） -->
    <div style="display:grid; grid-template-columns: 445px 1fr; gap: 10px; flex: 1; min-height: 0;">
      <!-- 左栏：抽卡设置 -->
      <div class="card">
        <div class="card-head">
          <span class="card-title">抽卡设置</span>
        </div>
        <div class="card-body col" style="gap: 8px; padding: 10px 12px;">
          <!-- 1. 通用控制 -->
          <div class="row-wrap" style="gap: 10px;">
            <span class="field-label">连抽</span>
            <input id="g-repeat" type="number" min="1" max="99" value="1" style="width: 56px;" />
            <label class="check-label"><input id="g-underscore" type="checkbox" />下划线转空格</label>
            <label class="check-label"><input id="g-nsfw" type="checkbox" />启用过激池</label>
            <label class="check-label"><input id="g-multi" type="checkbox" />启用多人</label>
          </div>

          <div class="form-grid" style="--label-w: 36px; gap: 5px 8px;">
            <span class="field-label">前置</span>
            <input id="g-prefix" class="mono" type="text" placeholder="1girl, solo" />
            <span class="field-label">后置</span>
            <input id="g-suffix" class="mono" type="text" placeholder="可选质量词或风格词" />
          </div>

          <!-- 预设栏 -->
          <div class="inset-box col" style="gap: 6px;">
            <div class="row" style="gap: 6px;">
              <span class="field-label" style="width: 30px;">预设</span>
              <select id="g-preset-sel" class="grow"></select>
              <button id="g-preset-new" class="btn btn-sm">新建</button>
              <button id="g-preset-del" class="btn btn-sm">删除</button>
            </div>
            <div class="row" style="gap: 6px;">
              <span class="field-label" style="width: 30px;">名称</span>
              <input id="g-preset-name" class="grow" type="text" placeholder="修改名称后点保存" />
              <button id="g-preset-save" class="btn btn-sm">保存</button>
              <button id="g-clear-sel" class="btn btn-sm">取消全选</button>
            </div>
          </div>

          <!-- 2. 核心 3×2 下拉选择 -->
          <div class="inset-box form-grid-4" style="--label-w: 58px; gap: 7px 8px;">
            <span class="field-label">发长</span>
            <select id="g-hair-len"></select>
            <span class="field-label">胸部尺寸</span>
            <select id="g-breasts"></select>

            <span class="field-label">服装</span>
            <select id="g-attire">
              <option value="">不指定</option>
              <option value="__random__">随机</option>
              <option value="outfits">套装</option>
              <option value="tops_bottoms">上下装</option>
            </select>
            <span class="field-label">动作</span>
            <select id="g-action">
              <option value="">不指定</option>
              <option value="__random__">随机</option>
              <option value="posture">全身姿势</option>
              <option value="gestures">手势</option>
            </select>

            <span class="field-label">场景</span>
            <select id="g-scene">
              <option value="">不指定</option>
              <option value="__random__">随机</option>
              <option value="locations">地点环境</option>
              <option value="backgrounds">简单背景</option>
            </select>
            <span class="field-label">兽耳</span>
            <select id="g-ears">
              <option value="">不指定</option>
              <option value="rare">15% 概率</option>
              <option value="always">100% 必出</option>
            </select>
          </div>

          <!-- 3. 维度勾选 -->
          <div>
            <div class="section-muted">标签词池</div>
            <div class="check-grid-3">
              <label class="check-label"><input id="g-artist" type="checkbox" />画师</label>
              <label class="check-label"><input id="g-character" type="checkbox" />角色</label>
            </div>

            <div class="section-muted">人物外貌</div>
            <div class="check-grid-3">
              <label class="check-label"><input id="g-hair-color" type="checkbox" />发色</label>
              <label class="check-label"><input id="g-hair-styles" type="checkbox" />发型</label>
              <label class="check-label" title="勾选后仅 30% 概率触发"><input id="g-eyes" type="checkbox" />瞳色/眼型(30%)</label>
              <label class="check-label"><input id="g-face" type="checkbox" />表情</label>
              <label class="check-label"><input id="g-body-details" type="checkbox" />细节</label>
            </div>

            <div class="section-muted">穿搭与配饰</div>
            <div class="check-grid-4">
              <label class="check-label"><input id="g-accessories" type="checkbox" />配饰</label>
              <label class="check-label"><input id="g-legwear" type="checkbox" />袜类/腿饰</label>
              <label class="check-label"><input id="g-footwear" type="checkbox" />鞋类</label>
              <label class="check-label"><input id="g-noshoes" type="checkbox" />不穿鞋</label>
            </div>
          </div>
        </div>
      </div>

      <!-- 右栏：提示词 / 抽取明细 Tab -->
      <div class="tabs-card">
        <div class="tab-bar">
          <button class="tab-btn active" data-tab="prompt">提示词</button>
          <button class="tab-btn" data-tab="log">抽取明细</button>
        </div>

        <div class="tab-pane active" data-pane="prompt">
          <div class="row" style="padding: 7px 10px; border-bottom: 1px solid var(--line-soft);">
            <span id="g-meta" class="badge badge-accent" style="display:none;"></span>
            <span class="grow"></span>
            <button id="g-send" class="btn btn-sm">发送到</button>
            <button id="g-append" class="btn btn-sm">追加到</button>
            <button id="g-copy" class="btn btn-sm">复制</button>
          </div>
          <div class="card-body col" style="padding: 8px;">
            <textarea id="g-result" class="grow mono" style="font-size: 14.5px; line-height: 1.65;" readonly placeholder="点击左下角「抽卡」（或按 F5 / Ctrl+Enter）生成提示词…"></textarea>
          </div>
        </div>

        <div class="tab-pane" data-pane="log">
          <div class="card-body col" style="padding: 8px;">
            <div id="g-log" class="log-box grow" style="font-size: 13px;"></div>
          </div>
        </div>
      </div>
    </div>

    <!-- 底栏 -->
    <div class="bottom-bar">
      <button id="g-roll" class="btn btn-primary" style="min-width: 112px; padding: 7px 24px;" title="按当前设置抽取提示词（F5 / Ctrl+Enter）">抽卡</button>
      <button id="g-clear-out" class="btn" style="padding: 7px 16px;">清空结果</button>
      <span id="g-status" class="sub-text grow" style="margin-left: 8px;">就绪</span>
    </div>
  `;

  const $ = (sel) => root.querySelector(sel);

  // Tab 切换
  root.querySelectorAll('.tab-btn').forEach((btn) => {
    btn.onclick = () => {
      const target = btn.dataset.tab;
      root.querySelectorAll('.tab-btn').forEach((b) => b.classList.toggle('active', b === btn));
      root.querySelectorAll('.tab-pane').forEach((p) => p.classList.toggle('active', p.dataset.pane === target));
    };
  });

  function fillSelect(selEl, items) {
    selEl.innerHTML = items
      .map((o) => `<option value="${escapeHtml(o.value)}">${escapeHtml(o.label)}</option>`)
      .join('');
  }

  function syncAppearanceDisabled() {
    const ch = $('#g-character').checked;
    for (const id of ['#g-hair-color', '#g-hair-styles', '#g-eyes', '#g-face', '#g-body-details']) {
      $(id).disabled = ch;
    }
    $('#g-footwear').disabled = $('#g-noshoes').checked;
  }

  function applyCoreToUi(o) {
    $('#g-repeat').value = o.repeat ?? 1;
    $('#g-underscore').checked = !!o.replaceUnderscoreWithSpace;
    $('#g-nsfw').checked = !!o.includeNsfw;
    $('#g-multi').checked = !!o.allowMultiPerson;
    $('#g-prefix').value = o.prefixTags ?? '';
    $('#g-suffix').value = o.suffixTags ?? '';
    $('#g-artist').checked = !!o.artist;
    $('#g-character').checked = !!o.character;
    $('#g-hair-color').checked = !!o.hairColor;
    $('#g-hair-len').value = o.selectedHairLength ?? '';
    $('#g-hair-styles').checked = !!o.hairStyles;
    $('#g-eyes').checked = !!o.eyes;
    $('#g-face').checked = !!o.faceAndExpression;
    $('#g-ears').value = o.earsMode ?? '';
    $('#g-breasts').value = o.selectedBreastsSize ?? '';
    $('#g-body-details').checked = !!o.bodyDetails;
    $('#g-attire').value = o.attireMode ?? '';
    $('#g-legwear').checked = !!o.legwear;
    $('#g-footwear').checked = !!o.footwear;
    $('#g-noshoes').checked = !!o.noShoes;
    $('#g-accessories').checked = !!o.accessories;
    $('#g-action').value = o.actionMode ?? '';
    $('#g-scene').value = o.sceneMode ?? '';
    syncAppearanceDisabled();
  }

  function readCoreFromUi() {
    return {
      repeat: Math.max(1, Math.min(99, parseInt($('#g-repeat').value || '1', 10) || 1)),
      replaceUnderscoreWithSpace: $('#g-underscore').checked,
      includeNsfw: $('#g-nsfw').checked,
      allowMultiPerson: $('#g-multi').checked,
      prefixTags: $('#g-prefix').value || '',
      suffixTags: $('#g-suffix').value || '',
      artist: $('#g-artist').checked,
      character: $('#g-character').checked,
      hairColor: $('#g-hair-color').checked,
      selectedHairLength: $('#g-hair-len').value,
      hairStyles: $('#g-hair-styles').checked,
      eyes: $('#g-eyes').checked,
      faceAndExpression: $('#g-face').checked,
      earsMode: $('#g-ears').value,
      selectedBreastsSize: $('#g-breasts').value,
      bodyDetails: $('#g-body-details').checked,
      attireMode: $('#g-attire').value,
      legwear: $('#g-legwear').checked,
      footwear: $('#g-footwear').checked,
      noShoes: $('#g-noshoes').checked,
      accessories: $('#g-accessories').checked,
      actionMode: $('#g-action').value,
      sceneMode: $('#g-scene').value,
    };
  }

  function renderPresets() {
    const sel = $('#g-preset-sel');
    const presets = opts?.presets || [];
    sel.innerHTML = presets
      .map((p) => `<option value="${escapeHtml(p.id)}">${escapeHtml(p.name)}</option>`)
      .join('');
    if (opts.selectedPresetId && presets.some((p) => p.id === opts.selectedPresetId)) {
      sel.value = opts.selectedPresetId;
    } else if (presets.length) {
      sel.value = presets[0].id;
      opts.selectedPresetId = presets[0].id;
    }
    const cur = presets.find((p) => p.id === sel.value);
    $('#g-preset-name').value = cur?.name || '';
  }

  async function saveSettings() {
    if (!opts) return;
    const core = readCoreFromUi();
    opts = { ...core, presets: opts.presets, selectedPresetId: opts.selectedPresetId };
    try {
      opts = await invoke('gacha_save_settings', { options: opts });
    } catch {}
  }

  async function doRoll() {
    const core = readCoreFromUi();
    await saveSettings();
    const res = await invoke('gacha_roll_prompts', { options: core });
    if (!res.ok) {
      $('#g-status').textContent = res.failure || '抽卡失败';
      toast(res.failure || '抽卡失败', 'error');
      return;
    }
    $('#g-result').value = res.allText;
    $('#g-log').textContent = res.allReport;
    $('#g-meta').style.display = '';
    $('#g-meta').textContent = `共 ${res.items.length} 条`;
    $('#g-status').textContent = `已生成 ${res.items.length} 条提示词`;
  }

  async function init() {
    combos = await invoke('gacha_get_combos');
    fillSelect($('#g-hair-len'), combos.hairLengths);
    fillSelect($('#g-breasts'), combos.breastsSizes);
    opts = await invoke('gacha_get_settings');
    renderPresets();
    applyCoreToUi(opts);
  }

  $('#g-character').onchange = syncAppearanceDisabled;
  $('#g-noshoes').onchange = syncAppearanceDisabled;

  $('#g-preset-sel').onchange = () => {
    const id = $('#g-preset-sel').value;
    opts.selectedPresetId = id;
    const p = (opts.presets || []).find((x) => x.id === id);
    if (p) {
      $('#g-preset-name').value = p.name;
      applyCoreToUi(p.options);
      $('#g-status').textContent = `已应用预设「${p.name}」`;
    }
  };

  $('#g-preset-save').onclick = async () => {
    const id = $('#g-preset-sel').value;
    const p = (opts.presets || []).find((x) => x.id === id);
    if (!p) return;
    const name = $('#g-preset-name').value.trim();
    if (name) p.name = name;
    p.options = readCoreFromUi();
    await saveSettings();
    renderPresets();
    $('#g-status').textContent = `已保存预设「${p.name}」`;
    toast(`已保存预设「${p.name}」`, 'ok');
  };

  $('#g-preset-new').onclick = async () => {
    const name = $('#g-preset-name').value.trim() || `新预设 ${(opts.presets?.length || 0) + 1}`;
    const np = {
      id: crypto.randomUUID().replace(/-/g, ''),
      name,
      options: readCoreFromUi(),
    };
    opts.presets = [...(opts.presets || []), np];
    opts.selectedPresetId = np.id;
    await saveSettings();
    renderPresets();
    toast(`已新建预设「${name}」`, 'ok');
  };

  $('#g-preset-del').onclick = async () => {
    const id = $('#g-preset-sel').value;
    if ((opts.presets?.length || 0) <= 1) {
      toast('至少保留一个预设', 'error');
      return;
    }
    opts.presets = opts.presets.filter((x) => x.id !== id);
    opts.selectedPresetId = opts.presets[0]?.id || null;
    if (opts.presets[0]?.options) {
      applyCoreToUi(opts.presets[0].options);
    }
    await saveSettings();
    renderPresets();
    toast('已删除预设');
  };

  $('#g-clear-sel').onclick = () => {
    const core = readCoreFromUi();
    applyCoreToUi({
      ...core,
      artist: false,
      character: false,
      hairColor: false,
      selectedHairLength: '',
      hairStyles: false,
      eyes: false,
      faceAndExpression: false,
      earsMode: '',
      selectedBreastsSize: '',
      bodyDetails: false,
      attireMode: '',
      legwear: false,
      footwear: false,
      noShoes: false,
      accessories: false,
      actionMode: '',
      sceneMode: '',
    });
  };

  $('#g-roll').onclick = doRoll;
  $('#g-copy').onclick = async () => {
    const t = $('#g-result').value.trim();
    if (!t) return;
    await copyText(t);
    toast('已复制到剪贴板', 'ok');
  };
  $('#g-send').onclick = () => Bridge.sendToBatchQueue($('#g-result').value, '提示词抽卡');
  $('#g-append').onclick = () => Bridge.appendToBatchQueue($('#g-result').value, '提示词抽卡');
  $('#g-clear-out').onclick = () => {
    $('#g-result').value = '';
    $('#g-log').textContent = '';
    $('#g-meta').style.display = 'none';
    $('#g-status').textContent = '已清空';
  };

  // F5 / Ctrl+Enter 快捷抽卡（仅抽卡页激活时响应）
  window.addEventListener('keydown', (e) => {
    if (!root.classList.contains('active')) return;
    if (e.key === 'F5' || (e.ctrlKey && e.key === 'Enter')) {
      e.preventDefault();
      doRoll();
    }
  });

  init();

  return {
    onDeactivated: () => saveSettings(),
  };
}

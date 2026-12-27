use super::compat::RollContext;
use super::models::*;
use parking_lot::Mutex;
use rand::Rng;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

pub const BANK_FILE_NAME: &str = "tagGroup_modular.json";
const DEFAULT_EARS_RARE_PROB: f64 = 0.15;
const REJECTION_ATTEMPTS: usize = 8;

#[derive(Debug, Clone, Deserialize)]
struct RatingPoolRaw {
    #[serde(default)]
    sfw: Option<Vec<String>>,
    #[serde(default)]
    nsfw: Option<Vec<String>>,
    #[serde(default = "default_pick")]
    pick: i32,
    #[serde(default, alias = "pickMin")]
    pick_min: Option<i32>,
    #[serde(default, alias = "pickMax")]
    pick_max: Option<i32>,
    #[serde(default)]
    both: bool,
    #[serde(default, alias = "triggerProbability")]
    trigger_probability: Option<f64>,
    #[serde(default, alias = "rareProbability")]
    rare_probability: Option<f64>,
    #[serde(default)]
    weights: Option<HashMap<String, i32>>,
    #[serde(default, alias = "multiPerson")]
    multi_person: Option<Vec<String>>,
    #[serde(default, alias = "extraDrawOn")]
    extra_draw_on: Option<Vec<String>>,
}

fn default_pick() -> i32 {
    1
}

struct PoolConfig {
    pick: i32,
    pick_min: Option<i32>,
    pick_max: Option<i32>,
    both: bool,
    trigger_probability: Option<f64>,
    rare_probability: Option<f64>,
}

struct CompiledPool {
    config: PoolConfig,
    sfw_all: Vec<String>,
    sfw_single: Option<Vec<String>>,
    nsfw_all: Vec<String>,
    nsfw_single: Option<Vec<String>>,
    merged_all: Vec<String>,
    merged_single: Option<Vec<String>>,
    extra_draw_on: Option<HashSet<String>>,
    weights_ci: Option<HashMap<String, i32>>,
}

impl CompiledPool {
    fn new(raw: RatingPoolRaw, multi_person_ci: &HashSet<String>) -> Self {
        let config = PoolConfig {
            pick: raw.pick,
            pick_min: raw.pick_min,
            pick_max: raw.pick_max,
            both: raw.both,
            trigger_probability: raw.trigger_probability,
            rare_probability: raw.rare_probability,
        };
        let sfw_all = raw.sfw.unwrap_or_default();
        let nsfw_all = raw.nsfw.unwrap_or_default();
        let sfw_single = filter_single_opt(&sfw_all, multi_person_ci);
        let nsfw_single = filter_single_opt(&nsfw_all, multi_person_ci);
        let merged_all = if config.both {
            Vec::new()
        } else {
            merge_both(&sfw_all, &nsfw_all)
        };
        let merged_single = if !config.both && (sfw_single.is_some() || nsfw_single.is_some()) {
            let sfw_ref = sfw_single.as_deref().unwrap_or(&sfw_all);
            let nsfw_ref = nsfw_single.as_deref().unwrap_or(&nsfw_all);
            if sfw_ref.is_empty() || nsfw_ref.is_empty() {
                None
            } else {
                Some(merge_both(sfw_ref, nsfw_ref))
            }
        } else {
            None
        };
        let extra_draw_on = raw.extra_draw_on.filter(|v| !v.is_empty()).map(|v| {
            v.into_iter().map(|s| s.to_ascii_lowercase()).collect()
        });
        let weights_ci = raw.weights.filter(|m| !m.is_empty()).map(|m| {
            m.into_iter().map(|(k, v)| (k.to_ascii_lowercase(), v)).collect()
        });

        Self {
            config,
            sfw_all,
            sfw_single,
            nsfw_all,
            nsfw_single,
            merged_all,
            merged_single,
            extra_draw_on,
            weights_ci,
        }
    }

    fn select_pools(&self, include_nsfw: bool, allow_multi: bool) -> Vec<&[String]> {
        let sfw: &[String] = if allow_multi {
            &self.sfw_all
        } else {
            self.sfw_single.as_deref().unwrap_or(&self.sfw_all)
        };
        let nsfw: &[String] = if include_nsfw {
            if allow_multi {
                &self.nsfw_all
            } else {
                self.nsfw_single.as_deref().unwrap_or(&self.nsfw_all)
            }
        } else {
            &[]
        };

        let has_sfw = !sfw.is_empty();
        let has_nsfw = !nsfw.is_empty();

        if !include_nsfw {
            return if has_sfw { vec![sfw] } else { vec![] };
        }

        if self.config.both && has_sfw && has_nsfw {
            vec![sfw, nsfw]
        } else if has_sfw && has_nsfw {
            vec![if allow_multi {
                &self.merged_all
            } else {
                self.merged_single.as_deref().unwrap_or(&self.merged_all)
            }]
        } else if has_sfw {
            vec![sfw]
        } else if has_nsfw {
            vec![nsfw]
        } else {
            vec![]
        }
    }
}

struct CompiledBank {
    modules: HashMap<String, HashMap<String, CompiledPool>>,
    multi_person_ci: HashSet<String>,
}

impl CompiledBank {
    fn empty() -> Self {
        Self {
            modules: HashMap::new(),
            multi_person_ci: HashSet::new(),
        }
    }

    fn get_pool(&self, module: &str, sub: &str) -> Option<&CompiledPool> {
        self.modules
            .get(&module.to_ascii_lowercase())?
            .get(&sub.to_ascii_lowercase())
    }
}

type BankCacheKey = (SystemTime, u64);
type BankCacheMap = HashMap<PathBuf, (BankCacheKey, Arc<CompiledBank>)>;

fn bank_cache() -> &'static Mutex<BankCacheMap> {
    static CACHE: OnceLock<Mutex<BankCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn load_bank(path: &Path) -> Result<Arc<CompiledBank>, String> {
    if !path.is_file() {
        return Err(format!("找不到词库文件：{}", path.display()));
    }
    let meta = fs::metadata(path).ok();
    let mtime = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let file_len = meta.map(|m| m.len()).unwrap_or(0);
    let stamp: BankCacheKey = (mtime, file_len);

    let cache_key = path.to_path_buf();
    {
        let cache = bank_cache().lock();
        if let Some((cached_stamp, bank)) = cache.get(&cache_key) {
            if *cached_stamp == stamp {
                return Ok(bank.clone());
            }
        }
    }

    let content = fs::read_to_string(path)
        .map_err(|e| format!("读取词库文件失败（{}）：{e}", path.display()))?;
    let content = content.trim_start_matches('\u{feff}');
    let parsed: HashMap<String, HashMap<String, RatingPoolRaw>> = serde_json::from_str(content)
        .map_err(|e| format!("解析词库 JSON 失败（{}）：{e}", path.display()))?;

    let mut bank = CompiledBank::empty();
    for (mod_name, sub_map) in parsed {
        let mut compiled_subs = HashMap::new();
        for (sub_name, raw_pool) in sub_map {
            let mut pool_mp = HashSet::new();
            if let Some(mps) = &raw_pool.multi_person {
                for mp in mps {
                    let lc = mp.to_ascii_lowercase();
                    pool_mp.insert(lc.clone());
                    bank.multi_person_ci.insert(lc);
                }
            }
            compiled_subs.insert(sub_name.to_ascii_lowercase(), CompiledPool::new(raw_pool, &pool_mp));
        }
        bank.modules.insert(mod_name.to_ascii_lowercase(), compiled_subs);
    }

    let arc = Arc::new(bank);
    bank_cache().lock().insert(cache_key, (stamp, arc.clone()));
    Ok(arc)
}

fn load_required_sfw_bank(
    path: &Path,
    module: &str,
    sub: &str,
) -> Result<Arc<CompiledBank>, String> {
    let bank = load_bank(path)?;
    if bank
        .get_pool(module, sub)
        .is_some_and(|pool| !pool.sfw_all.is_empty())
    {
        return Ok(bank);
    }
    Err(format!("词池 {module}.{sub}.sfw 缺失或为空。"))
}

pub fn get_combo_catalog(engine_dir: &Path) -> GachaComboCatalog {
    let fallback_hair = [
        "short_hair",
        "medium_hair",
        "long_hair",
        "very_long_hair",
        "absurdly_long_hair",
    ];
    let fallback_breasts = [
        "small_breasts",
        "breasts",
        "large_breasts",
        "huge_breasts",
        "gigantic_breasts",
    ];

    let bank_path = engine_dir.join(BANK_FILE_NAME);
    let bank = load_bank(&bank_path).ok();

    let hair_lengths = match bank
        .as_ref()
        .and_then(|b| b.get_pool("hair", "hair_length"))
        .filter(|p| !p.sfw_all.is_empty())
    {
        Some(p) => build_combo_list(&p.sfw_all),
        None => build_combo_list(&fallback_hair),
    };

    let breasts_sizes = match bank
        .as_ref()
        .and_then(|b| b.get_pool("body_parts", "breasts_size"))
        .filter(|p| !p.sfw_all.is_empty())
    {
        Some(p) => build_combo_list(&p.sfw_all),
        None => build_combo_list(&fallback_breasts),
    };

    GachaComboCatalog {
        hair_lengths,
        breasts_sizes,
    }
}

fn build_combo_list<S: AsRef<str>>(tags: &[S]) -> Vec<ComboOption> {
    let mut items = vec![
        ComboOption {
            value: NONE_CHOICE.into(),
            label: "不指定".into(),
        },
        ComboOption {
            value: RANDOM_CHOICE.into(),
            label: "随机".into(),
        },
    ];
    for t in tags {
        let raw = t.as_ref();
        let label = match raw.to_ascii_lowercase().as_str() {
            "short_hair" => "短发",
            "medium_hair" => "中长发",
            "long_hair" => "长发",
            "very_long_hair" => "超长发",
            "absurdly_long_hair" => "极长发",
            "small_breasts" => "贫乳",
            "breasts" => "常规",
            "large_breasts" => "巨乳",
            "huge_breasts" => "爆乳",
            "gigantic_breasts" => "超巨乳",
            _ => raw,
        };
        items.push(ComboOption {
            value: raw.to_string(),
            label: label.to_string(),
        });
    }
    items
}

struct SlotSpec {
    module: &'static str,
    sub: &'static str,
    label: &'static str,
    choice: String,
    is_ears: bool,
}

struct ActiveSlot<'a> {
    spec: &'a SlotSpec,
    fixed_tag: Option<&'a str>,
    compiled: Option<&'a CompiledPool>,
    pools: Vec<&'a [String]>,
}

fn bool_choice(enabled: bool) -> String {
    if enabled {
        RANDOM_CHOICE.into()
    } else {
        NONE_CHOICE.into()
    }
}

pub fn roll(options: &GachaOptions, engine_dir: &Path) -> GachaRunOutcome {
    let appearance_slots = vec![
        SlotSpec {
            module: "hair",
            sub: "hair_color",
            label: "发色",
            choice: bool_choice(!options.character && options.hair_color),
            is_ears: false,
        },
        SlotSpec {
            module: "hair",
            sub: "hair_length",
            label: "发长",
            choice: options.selected_hair_length.clone(),
            is_ears: false,
        },
        SlotSpec {
            module: "hair",
            sub: "hair_styles",
            label: "发型",
            choice: bool_choice(!options.character && options.hair_styles),
            is_ears: false,
        },
        SlotSpec {
            module: "face_and_eyes",
            sub: "eyes",
            label: "瞳色/眼型",
            choice: bool_choice(!options.character && options.eyes),
            is_ears: false,
        },
        SlotSpec {
            module: "face_and_eyes",
            sub: "face_and_expression",
            label: "表情",
            choice: bool_choice(!options.character && options.face_and_expression),
            is_ears: false,
        },
        SlotSpec {
            module: "face_and_eyes",
            sub: "ears",
            label: "兽耳",
            choice: if options.ears_mode.is_empty() {
                NONE_CHOICE.into()
            } else {
                RANDOM_CHOICE.into()
            },
            is_ears: true,
        },
        SlotSpec {
            module: "body_parts",
            sub: "breasts_size",
            label: "胸部尺寸",
            choice: options.selected_breasts_size.clone(),
            is_ears: false,
        },
        SlotSpec {
            module: "body_parts",
            sub: "details",
            label: "细节",
            choice: bool_choice(!options.character && options.body_details),
            is_ears: false,
        },
    ];

    let accessory_slots = vec![
        SlotSpec {
            module: "attire_and_accessories",
            sub: "legwear",
            label: "袜类/腿饰",
            choice: bool_choice(options.legwear),
            is_ears: false,
        },
        SlotSpec {
            module: "attire_and_accessories",
            sub: "footwear",
            label: "鞋类",
            choice: if options.no_shoes {
                "no_shoes".into()
            } else {
                bool_choice(options.footwear)
            },
            is_ears: false,
        },
        SlotSpec {
            module: "attire_and_accessories",
            sub: "accessories",
            label: "配饰",
            choice: bool_choice(options.accessories),
            is_ears: false,
        },
    ];

    let needs_modular = appearance_slots.iter().any(|s| !s.choice.is_empty())
        || accessory_slots.iter().any(|s| !s.choice.is_empty())
        || !options.attire_mode.is_empty()
        || !options.action_mode.is_empty()
        || !options.scene_mode.is_empty();

    let bank = if needs_modular {
        match load_bank(&engine_dir.join(BANK_FILE_NAME)) {
            Ok(b) => b,
            Err(err) => return fail_outcome(err),
        }
    } else {
        Arc::new(CompiledBank::empty())
    };

    let artists_bank = if options.artist {
        match load_required_sfw_bank(&engine_dir.join("tagGroup_artists.json"), "artists", "artist")
        {
            Ok(b) => Some(b),
            Err(err) => return fail_outcome(err),
        }
    } else {
        None
    };
    let artists: Option<&[String]> = artists_bank
        .as_deref()
        .and_then(|b| b.get_pool("artists", "artist"))
        .map(|p| p.sfw_all.as_slice());

    let characters_bank = if options.character {
        match load_required_sfw_bank(
            &engine_dir.join("tagGroup_characters.json"),
            "characters",
            "character",
        ) {
            Ok(b) => Some(b),
            Err(err) => return fail_outcome(err),
        }
    } else {
        None
    };
    let characters: Option<&[String]> = characters_bank
        .as_deref()
        .and_then(|b| b.get_pool("characters", "character"))
        .map(|p| p.sfw_all.as_slice());

    fn collect_active<'a>(
        specs: &'a [SlotSpec],
        bank: &'a CompiledBank,
        options: &GachaOptions,
    ) -> Vec<ActiveSlot<'a>> {
        let mut out = Vec::new();
        for slot in specs {
            if slot.choice.is_empty() {
                continue;
            }
            if slot.choice != RANDOM_CHOICE {
                out.push(ActiveSlot {
                    spec: slot,
                    fixed_tag: Some(slot.choice.as_str()),
                    compiled: None,
                    pools: Vec::new(),
                });
                continue;
            }
            if let Some(compiled) = bank.get_pool(slot.module, slot.sub) {
                let pools = compiled.select_pools(options.include_nsfw, options.allow_multi_person);
                if !pools.is_empty() {
                    out.push(ActiveSlot {
                        spec: slot,
                        fixed_tag: None,
                        compiled: Some(compiled),
                        pools,
                    });
                }
            }
        }
        out
    }
    let active_appearance = collect_active(&appearance_slots, &bank, options);
    let active_accessories = collect_active(&accessory_slots, &bank, options);

    let get_opt_pool = |active: bool, module: &str, sub: &str| {
        if !active {
            return (None, Vec::new());
        }
        match bank.get_pool(module, sub) {
            Some(p) => (Some(p), p.select_pools(options.include_nsfw, options.allow_multi_person)),
            None => (None, Vec::new()),
        }
    };

    let (outfits_p, outfits_lists) = get_opt_pool(
        matches!(options.attire_mode.as_str(), RANDOM_CHOICE | OUTFITS_CHOICE),
        "attire_and_accessories",
        "outfits",
    );
    let (tops_p, tops_lists) = get_opt_pool(
        matches!(options.attire_mode.as_str(), RANDOM_CHOICE | TOPS_BOTTOMS_CHOICE),
        "attire_and_accessories",
        "tops",
    );
    let (bottoms_p, bottoms_lists) = get_opt_pool(
        matches!(options.attire_mode.as_str(), RANDOM_CHOICE | TOPS_BOTTOMS_CHOICE),
        "attire_and_accessories",
        "bottoms",
    );

    let (posture_p, posture_lists) = get_opt_pool(
        matches!(options.action_mode.as_str(), RANDOM_CHOICE | POSTURE_CHOICE),
        "pose_and_action",
        "posture",
    );
    let (gestures_p, gestures_lists) = get_opt_pool(
        matches!(options.action_mode.as_str(), RANDOM_CHOICE | GESTURES_CHOICE),
        "pose_and_action",
        "gestures",
    );

    let (locations_p, locations_lists) = get_opt_pool(
        matches!(options.scene_mode.as_str(), RANDOM_CHOICE | LOCATIONS_CHOICE),
        "scene_and_composition",
        "locations",
    );
    let (backgrounds_p, backgrounds_lists) = get_opt_pool(
        matches!(options.scene_mode.as_str(), RANDOM_CHOICE | BACKGROUNDS_CHOICE),
        "scene_and_composition",
        "backgrounds",
    );

    let has_attire = !options.attire_mode.is_empty()
        && (!outfits_lists.is_empty() || !tops_lists.is_empty() || !bottoms_lists.is_empty());
    let has_action =
        !options.action_mode.is_empty() && (!posture_lists.is_empty() || !gestures_lists.is_empty());
    let has_scene =
        !options.scene_mode.is_empty() && (!locations_lists.is_empty() || !backgrounds_lists.is_empty());

    if artists.is_none()
        && characters.is_none()
        && active_appearance.is_empty()
        && active_accessories.is_empty()
        && !has_attire
        && !has_action
        && !has_scene
        && options.prefix_tags.trim().is_empty()
        && options.suffix_tags.trim().is_empty()
    {
        return fail_outcome("请至少勾选或选择一个要抽取的模块，或填写前置/后置提示词。".into());
    }

    let prefix_list = split_fixed_tags(&options.prefix_tags);
    let suffix_list = split_fixed_tags(&options.suffix_tags);
    let repeat = options.repeat.clamp(1, 99) as usize;
    let mut rng = rand::thread_rng();
    let mut items = Vec::with_capacity(repeat);

    struct RollState<'a> {
        bank: &'a CompiledBank,
        replace_underscore: bool,
        used_ci: HashSet<String>,
        log_lines: Vec<String>,
        drawn_tags: Vec<String>,
        has_multi_person_tag: bool,
        ctx: RollContext,
    }

    impl RollState<'_> {
        fn update_ctx(&mut self, module: &str, sub: &str, raw_tag: &str) {
            match (module, sub) {
                ("hair", "hair_length") => self.ctx.hair_length = Some(raw_tag.to_string()),
                ("face_and_eyes", "eyes") => self.ctx.eye_tag = Some(raw_tag.to_string()),
                ("body_parts", "breasts_size") => self.ctx.breasts_size = Some(raw_tag.to_string()),
                ("attire_and_accessories", "outfits") => {
                    self.ctx.outfit_tag = Some(raw_tag.to_string());
                }
                ("attire_and_accessories", "tops") => self.ctx.top_tag = Some(raw_tag.to_string()),
                ("attire_and_accessories", "bottoms") => {
                    self.ctx.bottom_tag = Some(raw_tag.to_string());
                }
                ("attire_and_accessories", "legwear") => {
                    self.ctx.legwear_tag = Some(raw_tag.to_string());
                }
                ("attire_and_accessories", "footwear") => {
                    self.ctx.footwear_tag = Some(raw_tag.to_string());
                    if raw_tag.eq_ignore_ascii_case("no_shoes") {
                        self.ctx.barefoot_effective = true;
                    }
                }
                ("scene_and_composition", "locations" | "backgrounds") => {
                    self.ctx.scene_tag = Some(raw_tag.to_string());
                }
                _ => {}
            }
        }

        fn record(&mut self, module: &str, sub: &str, label: &str, raw_tag: &str) {
            if raw_tag.is_empty() {
                return;
            }
            self.update_ctx(module, sub, raw_tag);
            add_used_tag(&mut self.used_ci, raw_tag);
            if self.bank.multi_person_ci.contains(&raw_tag.to_ascii_lowercase()) {
                self.has_multi_person_tag = true;
            }
            let formatted = format_tag(raw_tag, self.replace_underscore);
            self.log_lines
                .push(format!("[{module}.{sub}] {label}：{formatted}"));
            self.drawn_tags.push(formatted);
        }

        fn run_slots(
            &mut self,
            slots: &[ActiveSlot<'_>],
            options: &GachaOptions,
            rng: &mut impl Rng,
        ) {
            for active in slots {
                let slot = active.spec;
                if let Some(fixed) = active.fixed_tag {
                    let lbl = format!("{}（指定）", slot.label);
                    self.record(slot.module, slot.sub, &lbl, fixed);
                    continue;
                }
                let Some(compiled) = active.compiled else {
                    continue;
                };
                let pools = &active.pools;

                if slot.module == "attire_and_accessories" && slot.sub == "legwear" {
                    self.ctx.legwear_active = true;
                    if let Some(reason) = self.ctx.legwear_skip_reason() {
                        self.log_lines.push(format!(
                            "[{}.{}] {}：已跳过（{reason}）",
                            slot.module, slot.sub, slot.label
                        ));
                        continue;
                    }
                } else if slot.module == "attire_and_accessories" && slot.sub == "footwear" {
                    if let Some(reason) = self.ctx.footwear_skip_reason() {
                        self.ctx.barefoot_effective = true;
                        self.log_lines.push(format!(
                            "[{}.{}] {}：已跳过（{reason}）",
                            slot.module, slot.sub, slot.label
                        ));
                        continue;
                    }
                }

                let trigger_prob = if slot.is_ears {
                    if options.ears_mode == EARS_RARE_CHOICE {
                        compiled.config.rare_probability.unwrap_or(DEFAULT_EARS_RARE_PROB)
                    } else {
                        1.0
                    }
                } else {
                    compiled.config.trigger_probability.unwrap_or(1.0)
                };
                if trigger_prob < 1.0 && rng.gen::<f64>() >= trigger_prob {
                    continue;
                }

                let compat_exclusions = self.ctx.exclusions_for(slot.module, slot.sub);
                let effective_pick = resolve_pick_count(&compiled.config, rng);
                let total_draws = if pools.len() == 1 {
                    effective_pick
                } else {
                    effective_pick.max(pools.len())
                };

                let mut drew_any = false;
                for k in 0..total_draws {
                    let pool = pools[k % pools.len()];
                    let Some(raw_tag) = draw_unique(
                        pool,
                        &self.used_ci,
                        rng,
                        compiled.weights_ci.as_ref(),
                        compat_exclusions.as_ref(),
                        None,
                    ) else {
                        continue;
                    };
                    drew_any = true;
                    self.record(slot.module, slot.sub, slot.label, &raw_tag);

                    if let Some(extra_set) = &compiled.extra_draw_on {
                        if extra_set.contains(&raw_tag.to_ascii_lowercase()) {
                            if let Some(extra) = draw_unique(
                                pool,
                                &self.used_ci,
                                rng,
                                compiled.weights_ci.as_ref(),
                                compat_exclusions.as_ref(),
                                Some(extra_set),
                            ) {
                                let lbl = format!("{}（额外）", slot.label);
                                self.record(slot.module, slot.sub, &lbl, &extra);
                            }
                        }
                    }
                }
                if !drew_any {
                    self.log_lines.push(format!(
                        "[{}.{}] {}：已跳过（无可用兼容词条）",
                        slot.module, slot.sub, slot.label
                    ));
                }
            }
        }
    }

    for _ in 0..repeat {
        let mut tags = Vec::new();
        let mut state = RollState {
            bank: &bank,
            replace_underscore: options.replace_underscore_with_space,
            used_ci: HashSet::new(),
            log_lines: Vec::new(),
            drawn_tags: Vec::new(),
            has_multi_person_tag: false,
            ctx: RollContext::default(),
        };

        for t in &prefix_list {
            add_used_tag(&mut state.used_ci, t);
        }
        for t in &suffix_list {
            add_used_tag(&mut state.used_ci, t);
        }

        if let Some(artist_pool) = artists {
            let picked = &artist_pool[rng.gen_range(0..artist_pool.len())];
            let artist = format!("@{}", escape_parens(picked.trim_start_matches('@')));
            add_used_tag(&mut state.used_ci, &artist);
            state.log_lines.push(format!("[artists.artist] 画师：{artist}"));
            tags.push(artist);
        }

        if let Some(char_pool) = characters {
            if let Some(character) =
                draw_unique(char_pool, &state.used_ci, &mut rng, None, None, None)
            {
                state.record("characters", "character", "角色", &character);
            }
        }

        // 1. 人物外貌（发色/发长/发型/眼部/表情/兽耳/胸围/细节）
        state.run_slots(&active_appearance, options, &mut rng);

        // 2. 主服装（套装 或 上下装）
        if has_attire {
            state.ctx.attire_active = true;
            let has_outfits = !outfits_lists.is_empty();
            let has_tb = !tops_lists.is_empty() || !bottoms_lists.is_empty();
            let mode = if options.attire_mode == RANDOM_CHOICE {
                if has_outfits && has_tb {
                    if rng.gen_bool(0.5) {
                        OUTFITS_CHOICE
                    } else {
                        TOPS_BOTTOMS_CHOICE
                    }
                } else if has_outfits {
                    OUTFITS_CHOICE
                } else {
                    TOPS_BOTTOMS_CHOICE
                }
            } else {
                options.attire_mode.as_str()
            };

            if mode == OUTFITS_CHOICE && !outfits_lists.is_empty() {
                let pool = outfits_lists[rng.gen_range(0..outfits_lists.len())];
                if let Some(tag) = draw_unique(
                    pool,
                    &state.used_ci,
                    &mut rng,
                    outfits_p.and_then(|p| p.weights_ci.as_ref()),
                    None,
                    None,
                ) {
                    state.record("attire_and_accessories", "outfits", "套装", &tag);
                }
            } else if mode == TOPS_BOTTOMS_CHOICE {
                if !tops_lists.is_empty() {
                    let pool = tops_lists[rng.gen_range(0..tops_lists.len())];
                    if let Some(tag) = draw_unique(
                        pool,
                        &state.used_ci,
                        &mut rng,
                        tops_p.and_then(|p| p.weights_ci.as_ref()),
                        None,
                        None,
                    ) {
                        state.record("attire_and_accessories", "tops", "上衣", &tag);
                    }
                }
                if !bottoms_lists.is_empty() {
                    let pool = bottoms_lists[rng.gen_range(0..bottoms_lists.len())];
                    if let Some(tag) = draw_unique(
                        pool,
                        &state.used_ci,
                        &mut rng,
                        bottoms_p.and_then(|p| p.weights_ci.as_ref()),
                        None,
                        None,
                    ) {
                        state.record("attire_and_accessories", "bottoms", "下装", &tag);
                    }
                }
            }
        }

        // 3. 提前决定场景（供鞋类兼容性检查，但最终输出仍放在动作之后）
        let mut pending_scene: Option<(&'static str, &'static str, String)> = None;
        if has_scene {
            let has_loc = !locations_lists.is_empty();
            let has_bg = !backgrounds_lists.is_empty();
            let mode = if options.scene_mode == RANDOM_CHOICE {
                if has_loc && has_bg {
                    if rng.gen_bool(0.5) {
                        LOCATIONS_CHOICE
                    } else {
                        BACKGROUNDS_CHOICE
                    }
                } else if has_loc {
                    LOCATIONS_CHOICE
                } else {
                    BACKGROUNDS_CHOICE
                }
            } else {
                options.scene_mode.as_str()
            };

            if mode == LOCATIONS_CHOICE && !locations_lists.is_empty() {
                let pool = locations_lists[rng.gen_range(0..locations_lists.len())];
                if let Some(tag) = draw_unique(
                    pool,
                    &state.used_ci,
                    &mut rng,
                    locations_p.and_then(|p| p.weights_ci.as_ref()),
                    None,
                    None,
                ) {
                    state.update_ctx("scene_and_composition", "locations", &tag);
                    add_used_tag(&mut state.used_ci, &tag);
                    pending_scene = Some(("locations", "地点环境", tag));
                }
            } else if mode == BACKGROUNDS_CHOICE && !backgrounds_lists.is_empty() {
                let pool = backgrounds_lists[rng.gen_range(0..backgrounds_lists.len())];
                if let Some(tag) = draw_unique(
                    pool,
                    &state.used_ci,
                    &mut rng,
                    backgrounds_p.and_then(|p| p.weights_ci.as_ref()),
                    None,
                    None,
                ) {
                    state.update_ctx("scene_and_composition", "backgrounds", &tag);
                    add_used_tag(&mut state.used_ci, &tag);
                    pending_scene = Some(("backgrounds", "简单背景", tag));
                }
            }
        }

        // 4. 穿搭附件（袜类/鞋类/配饰，感知主服装与场景）
        state.run_slots(&active_accessories, options, &mut rng);

        // 5. 动作（全身姿势 或 手势，感知胸围、主服装、袜类、鞋类）
        if has_action {
            let has_posture = !posture_lists.is_empty();
            let has_gestures = !gestures_lists.is_empty();
            let mode = if options.action_mode == RANDOM_CHOICE {
                if has_posture && has_gestures {
                    if rng.gen_bool(0.5) {
                        POSTURE_CHOICE
                    } else {
                        GESTURES_CHOICE
                    }
                } else if has_posture {
                    POSTURE_CHOICE
                } else {
                    GESTURES_CHOICE
                }
            } else {
                options.action_mode.as_str()
            };

            if mode == POSTURE_CHOICE && !posture_lists.is_empty() {
                let pool = posture_lists[rng.gen_range(0..posture_lists.len())];
                let excl = state.ctx.exclusions_for("pose_and_action", "posture");
                if let Some(tag) = draw_unique(
                    pool,
                    &state.used_ci,
                    &mut rng,
                    posture_p.and_then(|p| p.weights_ci.as_ref()),
                    excl.as_ref(),
                    None,
                ) {
                    state.record("pose_and_action", "posture", "全身姿势", &tag);
                } else {
                    state
                        .log_lines
                        .push("[pose_and_action.posture] 全身姿势：已跳过（无可用兼容词条）".into());
                }
            } else if mode == GESTURES_CHOICE && !gestures_lists.is_empty() {
                let pool = gestures_lists[rng.gen_range(0..gestures_lists.len())];
                let excl = state.ctx.exclusions_for("pose_and_action", "gestures");
                if let Some(tag) = draw_unique(
                    pool,
                    &state.used_ci,
                    &mut rng,
                    gestures_p.and_then(|p| p.weights_ci.as_ref()),
                    excl.as_ref(),
                    None,
                ) {
                    state.record("pose_and_action", "gestures", "手势", &tag);
                } else {
                    state
                        .log_lines
                        .push("[pose_and_action.gestures] 手势：已跳过（无可用兼容词条）".into());
                }
            }
        }

        // 6. 写入场景词与明细（位于动作之后，符合自然 prompt 顺序）
        if let Some((sub, label, raw_tag)) = pending_scene {
            if state
                .bank
                .multi_person_ci
                .contains(&raw_tag.to_ascii_lowercase())
            {
                state.has_multi_person_tag = true;
            }
            let formatted = format_tag(&raw_tag, state.replace_underscore);
            state
                .log_lines
                .push(format!("[scene_and_composition.{sub}] {label}：{formatted}"));
            state.drawn_tags.push(formatted);
        }

        let suppress_one_girl = options.allow_multi_person && state.has_multi_person_tag;
        append_fixed_tags(&prefix_list, &mut tags, suppress_one_girl);
        tags.extend(state.drawn_tags);
        append_fixed_tags(&suffix_list, &mut tags, false);

        let prompt_text = tags.join(", ");
        items.push(GachaDrawItem {
            tags,
            log_lines: state.log_lines,
            prompt_text,
        });
    }

    let all_text = items
        .iter()
        .map(|i| i.prompt_text.as_str())
        .collect::<Vec<_>>()
        .join("\n");

    let mut report_parts = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let mut block = String::new();
        if items.len() > 1 {
            block.push_str(&format!("—— 第 {} 条 ——\n", idx + 1));
        }
        block.push_str(&item.log_lines.join("\n"));
        report_parts.push(block);
    }
    let all_report = report_parts.join("\n\n");

    GachaRunOutcome {
        ok: !items.is_empty(),
        failure: None,
        items,
        all_text,
        all_report,
    }
}

fn fail_outcome(msg: String) -> GachaRunOutcome {
    GachaRunOutcome {
        ok: false,
        failure: Some(msg),
        items: Vec::new(),
        all_text: String::new(),
        all_report: String::new(),
    }
}

fn filter_single_opt(source: &[String], multi_person_ci: &HashSet<String>) -> Option<Vec<String>> {
    if source.is_empty() || multi_person_ci.is_empty() {
        return None;
    }
    if !source
        .iter()
        .any(|t| multi_person_ci.contains(&t.to_ascii_lowercase()))
    {
        return None;
    }
    Some(
        source
            .iter()
            .filter(|t| !multi_person_ci.contains(&t.to_ascii_lowercase()))
            .cloned()
            .collect(),
    )
}

fn merge_both(sfw: &[String], nsfw: &[String]) -> Vec<String> {
    if sfw.is_empty() || nsfw.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(sfw.len() + nsfw.len());
    out.extend_from_slice(sfw);
    out.extend_from_slice(nsfw);
    out
}

fn resolve_pick_count(pool: &PoolConfig, rng: &mut impl Rng) -> usize {
    if let (Some(pmin), Some(pmax)) = (pool.pick_min, pool.pick_max) {
        let min = pmin.clamp(1, 8);
        let max = pmax.clamp(min, 8);
        return if min == max {
            min as usize
        } else {
            rng.gen_range(min..=max) as usize
        };
    }
    pool.pick.clamp(1, 4) as usize
}

fn is_tag_excluded(
    raw: &str,
    exclude_static: Option<&HashSet<&str>>,
    exclude_owned: Option<&HashSet<String>>,
) -> bool {
    if exclude_static.is_none() && exclude_owned.is_none() {
        return false;
    }
    let lc = raw.to_ascii_lowercase();
    let check_part = |part: &str| {
        exclude_static.is_some_and(|s| s.contains(part))
            || exclude_owned.is_some_and(|s| s.contains(part))
    };
    if check_part(&lc) {
        return true;
    }
    if lc.contains(',') {
        for part in lc.split(',') {
            let trimmed = part.trim();
            if !trimmed.is_empty() && check_part(trimmed) {
                return true;
            }
        }
    }
    false
}

fn draw_unique(
    pool: &[String],
    used_ci: &HashSet<String>,
    rng: &mut impl Rng,
    weights_ci: Option<&HashMap<String, i32>>,
    exclude_static: Option<&HashSet<&str>>,
    exclude_owned: Option<&HashSet<String>>,
) -> Option<String> {
    let count = pool.len();
    if count == 0 {
        return None;
    }

    if weights_ci.map(|w| w.is_empty()).unwrap_or(true) {
        let attempts = REJECTION_ATTEMPTS.min(count);
        for _ in 0..attempts {
            let cand = &pool[rng.gen_range(0..count)];
            if is_tag_used(used_ci, cand)
                || is_tag_excluded(cand, exclude_static, exclude_owned)
            {
                continue;
            }
            return Some(cand.clone());
        }

        let mut selected: Option<&String> = None;
        let mut available = 0usize;
        for tag in pool {
            if is_tag_used(used_ci, tag)
                || is_tag_excluded(tag, exclude_static, exclude_owned)
            {
                continue;
            }
            available += 1;
            if rng.gen_range(0..available) == 0 {
                selected = Some(tag);
            }
        }
        return selected.cloned();
    }

    let weights = weights_ci.unwrap();
    let mut candidates: Vec<(&String, i32)> = Vec::with_capacity(count);
    let mut total_weight = 0i32;
    for tag in pool {
        if is_tag_used(used_ci, tag) || is_tag_excluded(tag, exclude_static, exclude_owned) {
            continue;
        }
        let lc = tag.to_ascii_lowercase();
        let w = *weights.get(&lc).unwrap_or(&1);
        if w <= 0 {
            continue;
        }
        candidates.push((tag, w));
        total_weight = total_weight.saturating_add(w);
    }

    if candidates.is_empty() {
        return None;
    }
    if candidates.len() == 1 || total_weight <= 0 {
        return Some(candidates[0].0.clone());
    }

    let mut roll = rng.gen_range(0..total_weight);
    for (tag, w) in &candidates {
        if roll < *w {
            return Some((*tag).clone());
        }
        roll -= *w;
    }
    candidates.last().map(|(tag, _)| (*tag).clone())
}

fn add_used_tag(used: &mut HashSet<String>, raw: &str) {
    if raw.trim().is_empty() {
        return;
    }
    if !raw.contains(',') {
        let t = raw.trim().to_ascii_lowercase();
        used.insert(normalize_key(&t));
        used.insert(t);
        return;
    }
    used.insert(raw.trim().to_ascii_lowercase());
    for part in raw.split(',') {
        let t = part.trim().to_ascii_lowercase();
        if !t.is_empty() {
            used.insert(normalize_key(&t));
            used.insert(t);
        }
    }
}

fn is_tag_used(used: &HashSet<String>, raw: &str) -> bool {
    if used.is_empty() || raw.is_empty() {
        return false;
    }
    let lc = raw.to_ascii_lowercase();
    if used.contains(&lc) {
        return true;
    }
    if !lc.contains(',') {
        return used.contains(&normalize_key(&lc));
    }
    for part in lc.split(',') {
        let t = part.trim();
        if !t.is_empty() && (used.contains(t) || used.contains(&normalize_key(t))) {
            return true;
        }
    }
    false
}

fn normalize_key(tag: &str) -> String {
    if tag.contains(' ') {
        tag.replace(' ', "_")
    } else {
        tag.to_string()
    }
}

fn format_tag(raw: &str, replace_underscore: bool) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let text = if !replace_underscore || is_kaomoji_or_symbol(raw) {
        raw.to_string()
    } else {
        raw.replace('_', " ")
    };
    escape_parens(&text)
}

fn escape_parens(s: &str) -> String {
    if !s.contains('(') && !s.contains(')') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 4);
    let mut prev_backslash = false;
    for c in s.chars() {
        if (c == '(' || c == ')') && !prev_backslash {
            out.push('\\');
        }
        out.push(c);
        prev_backslash = c == '\\' && !prev_backslash;
    }
    out
}

fn is_kaomoji_or_symbol(tag: &str) -> bool {
    if matches!(tag, "3_3" | "0_0" | "o_o" | "x_x" | "t_t") {
        return true;
    }
    tag.chars()
        .any(|c| matches!(c, '^' | '@' | '=' | '+' | '.' | '>' | '<' | ';' | ':' | '\\' | '/'))
}

fn split_fixed_tags(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

fn append_fixed_tags(source: &[String], target: &mut Vec<String>, suppress_one_girl: bool) {
    for part in source {
        if suppress_one_girl
            && (part.eq_ignore_ascii_case("1girl") || part.eq_ignore_ascii_case("solo"))
        {
            continue;
        }
        target.push(part.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_raw(sfw: &[&str], nsfw: &[&str], multi_person: &[&str]) -> RatingPoolRaw {
        RatingPoolRaw {
            sfw: Some(sfw.iter().map(|s| s.to_string()).collect()),
            nsfw: if nsfw.is_empty() {
                None
            } else {
                Some(nsfw.iter().map(|s| s.to_string()).collect())
            },
            pick: 1,
            pick_min: None,
            pick_max: None,
            both: false,
            trigger_probability: None,
            rare_probability: None,
            weights: None,
            multi_person: if multi_person.is_empty() {
                None
            } else {
                Some(multi_person.iter().map(|s| s.to_string()).collect())
            },
            extra_draw_on: None,
        }
    }

    #[test]
    fn compiled_pool_skips_single_clone_without_multi_person() {
        let mp = HashSet::new();
        let pool = CompiledPool::new(make_raw(&["a", "b"], &["c"], &[]), &mp);
        assert!(pool.sfw_single.is_none());
        assert!(pool.nsfw_single.is_none());
        assert!(pool.merged_single.is_none());
        assert_eq!(pool.select_pools(false, false), vec![&pool.sfw_all[..]]);
        assert_eq!(pool.select_pools(true, false), vec![&pool.merged_all[..]]);
    }

    #[test]
    fn compiled_pool_filters_multi_person_when_present() {
        let mp: HashSet<String> = ["hug".into()].into_iter().collect();
        let pool = CompiledPool::new(make_raw(&["solo_pose", "hug"], &["nsfw_pose"], &["hug"]), &mp);
        assert!(pool.sfw_single.is_some());
        assert!(pool.nsfw_single.is_none());
        assert!(pool.merged_single.is_some());

        let single_sfw = pool.select_pools(false, false);
        assert_eq!(single_sfw, vec![&["solo_pose".to_string()][..]]);
        let all_sfw = pool.select_pools(false, true);
        assert_eq!(all_sfw[0].len(), 2);

        let single_merged = pool.select_pools(true, false);
        assert_eq!(
            single_merged,
            vec![&["solo_pose".to_string(), "nsfw_pose".to_string()][..]]
        );
    }

    #[test]
    fn roll_borrows_cached_artist_and_character_banks() {
        let dir = std::env::temp_dir().join(format!(
            "drawbench_gacha_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("tagGroup_artists.json"),
            r#"{"artists":{"artist":{"sfw":["foo_(bar)"]}}}"#,
        )
        .unwrap();
        fs::write(
            dir.join("tagGroup_characters.json"),
            r#"{"characters":{"character":{"sfw":["alice_(wonderland)"]}}}"#,
        )
        .unwrap();

        let opts = GachaOptions {
            artist: true,
            character: true,
            hair_color: false,
            selected_hair_length: NONE_CHOICE.into(),
            hair_styles: false,
            eyes: false,
            face_and_expression: false,
            ears_mode: NONE_CHOICE.into(),
            selected_breasts_size: NONE_CHOICE.into(),
            body_details: false,
            attire_mode: NONE_CHOICE.into(),
            legwear: false,
            footwear: false,
            no_shoes: false,
            accessories: false,
            action_mode: NONE_CHOICE.into(),
            scene_mode: NONE_CHOICE.into(),
            ..GachaOptions::default()
        };

        let out1 = roll(&opts, &dir);
        let out2 = roll(&opts, &dir);
        assert!(out1.ok);
        assert!(out2.ok);
        assert_eq!(
            out1.items[0].prompt_text,
            r"@foo_\(bar\), 1girl, solo, alice \(wonderland\)"
        );
        assert_eq!(out1.items[0].prompt_text, out2.items[0].prompt_text);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compat_rules_filter_hair_breasts_eyes_attire_and_gestures() {
        let dir = std::env::temp_dir().join(format!(
            "drawbench_gacha_compat_{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let bank_json = r#"{
            "hair": {
                "hair_length": { "sfw": ["short_hair", "long_hair"] },
                "hair_styles": { "sfw": ["twintails", "bob_cut"] }
            },
            "face_and_eyes": {
                "eyes": { "sfw": ["closed_eyes"] },
                "face_and_expression": { "sfw": ["glaring", ";)", "smile"] }
            },
            "body_parts": {
                "breasts_size": { "sfw": ["small_breasts"] },
                "details": { "sfw": ["cleavage", "bursting_breasts", "sweat"] }
            },
            "attire_and_accessories": {
                "outfits": { "sfw": ["swimsuit"] },
                "tops": { "sfw": ["t-shirt"] },
                "bottoms": { "sfw": ["jeans"] },
                "legwear": { "sfw": ["black_pantyhose", "socks"] },
                "footwear": { "sfw": ["high_heels"] },
                "accessories": { "sfw": ["hair_ribbon"] }
            },
            "pose_and_action": {
                "posture": { "sfw": ["bouncing_breasts", "sitting"] },
                "gestures": { "sfw": ["kimono_pull", "bikini_pull", "pantyhose_pull", "between_breasts", "waving"] }
            },
            "scene_and_composition": {
                "locations": { "sfw": ["on_bed"] }
            }
        }"#;
        fs::write(dir.join(BANK_FILE_NAME), bank_json).unwrap();

        // Case 1: short_hair + small_breasts + closed_eyes + swimsuit -> skips legwear & footwear, picks valid hair/expr/details/gestures
        let opts1 = GachaOptions {
            repeat: 5,
            prefix_tags: String::new(),
            hair_color: false,
            selected_hair_length: "short_hair".into(),
            hair_styles: true,
            eyes: true,
            face_and_expression: true,
            ears_mode: NONE_CHOICE.into(),
            selected_breasts_size: "small_breasts".into(),
            body_details: true,
            attire_mode: OUTFITS_CHOICE.into(),
            legwear: true,
            footwear: true,
            no_shoes: false,
            accessories: true,
            action_mode: GESTURES_CHOICE.into(),
            scene_mode: LOCATIONS_CHOICE.into(),
            ..GachaOptions::default()
        };
        let res1 = roll(&opts1, &dir);
        assert!(res1.ok);
        for item in &res1.items {
            assert!(item.tags.contains(&"bob cut".to_string()));
            assert!(!item.tags.contains(&"twintails".to_string()));
            assert!(item.tags.contains(&"smile".to_string()));
            assert!(!item.tags.contains(&"glaring".to_string()));
            assert!(item.tags.contains(&"sweat".to_string()));
            assert!(!item.tags.contains(&"cleavage".to_string()));
            assert!(!item.tags.contains(&"black pantyhose".to_string()));
            assert!(!item.tags.contains(&"socks".to_string()));
            assert!(!item.tags.contains(&"high heels".to_string()));
            assert!(item.tags.contains(&"waving".to_string()));
            assert!(!item.tags.contains(&"kimono pull".to_string()));
            assert!(!item.tags.contains(&"pantyhose pull".to_string()));
            assert!(!item.tags.contains(&"between breasts".to_string()));
            // Prompt order: outfit before accessories, action before scene
            let idx_outfit = item.tags.iter().position(|t| t == "swimsuit").unwrap();
            let idx_acc = item.tags.iter().position(|t| t == "hair ribbon").unwrap();
            let idx_act = item.tags.iter().position(|t| t == "waving").unwrap();
            let idx_scene = item.tags.iter().position(|t| t == "on bed").unwrap();
            assert!(idx_outfit < idx_acc && idx_acc < idx_act && idx_act < idx_scene);
            assert!(item.log_lines.iter().any(|l| l.contains("已跳过")));
        }

        // Case 2: long_hair + jeans + t-shirt + on_bed -> long_hair avoids bob_cut, jeans filters out pantyhose leaving socks, on_bed skips footwear
        let opts2 = GachaOptions {
            repeat: 5,
            prefix_tags: String::new(),
            hair_color: false,
            selected_hair_length: "long_hair".into(),
            hair_styles: true,
            eyes: false,
            face_and_expression: false,
            ears_mode: NONE_CHOICE.into(),
            selected_breasts_size: "small_breasts".into(),
            body_details: false,
            attire_mode: TOPS_BOTTOMS_CHOICE.into(),
            legwear: true,
            footwear: true,
            no_shoes: false,
            accessories: false,
            action_mode: POSTURE_CHOICE.into(),
            scene_mode: LOCATIONS_CHOICE.into(),
            ..GachaOptions::default()
        };
        let res2 = roll(&opts2, &dir);
        assert!(res2.ok);
        for item in &res2.items {
            assert!(item.tags.contains(&"twintails".to_string()));
            assert!(!item.tags.contains(&"bob cut".to_string()));
            assert!(item.tags.contains(&"socks".to_string()));
            assert!(!item.tags.contains(&"black pantyhose".to_string()));
            assert!(!item.tags.contains(&"high heels".to_string()));
            assert!(item.tags.contains(&"sitting".to_string()));
            assert!(!item.tags.contains(&"bouncing breasts".to_string()));
        }

        // Case 3: explicit no_shoes is preserved even on swimsuit/on_bed
        let opts3 = GachaOptions {
            no_shoes: true,
            ..opts1
        };
        let res3 = roll(&opts3, &dir);
        assert!(res3.ok);
        assert!(res3.items[0].tags.contains(&"no shoes".to_string()));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn draw_unique_returns_none_when_exhausted_or_zero_weight() {
        let mut rng = rand::thread_rng();
        let pool = vec!["twintails".to_string(), "ponytail".to_string()];
        let used = HashSet::new();
        let excl: HashSet<&str> = ["twintails", "ponytail"].into_iter().collect();
        assert_eq!(draw_unique(&pool, &used, &mut rng, None, Some(&excl), None), None);

        let mut weights = HashMap::new();
        weights.insert("twintails".to_string(), 0);
        weights.insert("ponytail".to_string(), -2);
        assert_eq!(
            draw_unique(&pool, &used, &mut rng, Some(&weights), None, None),
            None
        );

        let composite = vec!["latex_bodysuit, shiny_clothes".to_string()];
        let comp_excl: HashSet<&str> = ["shiny_clothes"].into_iter().collect();
        assert_eq!(
            draw_unique(&composite, &used, &mut rng, None, Some(&comp_excl), None),
            None
        );
    }

    #[test]
    fn compat_atom_matching_avoids_substring_false_positives() {
        // 1. swimsuit must NOT trigger pants / shirt / collar gestures
        let ctx_swim = RollContext {
            attire_active: true,
            outfit_tag: Some("swimsuit".into()),
            ..RollContext::default()
        };
        let g = ctx_swim.exclusions_for("pose_and_action", "gestures").unwrap();
        assert!(g.contains("pants_pull"));
        assert!(g.contains("shirt_lift"));
        assert!(g.contains("collar_tug"));
        assert!(!g.contains("swimsuit_aside"));
        assert!(!g.contains("one-piece_swimsuit_pull"));
        // Even with footwear unchecked, swimsuit implies barefoot -> excludes shoe footjobs
        assert!(g.contains("footjob_with_shoes"));

        // 2. dress_shirt + jeans must NOT trigger dress_lift
        let ctx_shirt = RollContext {
            attire_active: true,
            top_tag: Some("dress_shirt".into()),
            bottom_tag: Some("jeans".into()),
            ..RollContext::default()
        };
        let g = ctx_shirt.exclusions_for("pose_and_action", "gestures").unwrap();
        assert!(g.contains("dress_lift"));
        assert!(!g.contains("shirt_lift"));
        assert!(!g.contains("collar_tug"));
        assert!(!g.contains("pants_pull"));

        // 3. no_shirt + sailor_bikini / hakama_pants must NOT falsely allow shirt/collar/skirt
        let ctx_no_shirt = RollContext {
            attire_active: true,
            top_tag: Some("no_shirt".into()),
            bottom_tag: Some("hakama_pants".into()),
            ..RollContext::default()
        };
        let g = ctx_no_shirt.exclusions_for("pose_and_action", "gestures").unwrap();
        assert!(g.contains("shirt_lift"));
        assert!(g.contains("collar_tug"));
        assert!(g.contains("skirt_lift"));

        let ctx_sailor_bikini = RollContext {
            attire_active: true,
            outfit_tag: Some("sailor_bikini".into()),
            ..RollContext::default()
        };
        let g = ctx_sailor_bikini.exclusions_for("pose_and_action", "gestures").unwrap();
        assert!(g.contains("skirt_lift"));
        assert!(g.contains("one-piece_swimsuit_pull"));
        assert!(!g.contains("bikini_pull"));

        // 4. tankini skips legwear & footwear; cutoff_jeans is shorts (allows thighhighs, allows shorts_pull)
        let ctx_tankini = RollContext {
            attire_active: true,
            outfit_tag: Some("tankini".into()),
            ..RollContext::default()
        };
        assert!(ctx_tankini.legwear_skip_reason().is_some());
        assert!(ctx_tankini.footwear_skip_reason().is_some());

        let ctx_cutoff = RollContext {
            attire_active: true,
            outfit_tag: Some("t-shirt, cutoff_jeans".into()),
            ..RollContext::default()
        };
        assert!(ctx_cutoff.exclusions_for("attire_and_accessories", "legwear").is_none());
        let g = ctx_cutoff.exclusions_for("pose_and_action", "gestures").unwrap();
        assert!(!g.contains("shorts_pull"));
        assert!(g.contains("pants_pull"));

        // 5. nude excludes clothed postures & gestures
        let ctx_nude = RollContext {
            attire_active: true,
            outfit_tag: Some("nude".into()),
            ..RollContext::default()
        };
        let p = ctx_nude.exclusions_for("pose_and_action", "posture").unwrap();
        assert!(p.contains("clothed_sex"));
        assert!(p.contains("pantyshot"));
        let g = ctx_nude.exclusions_for("pose_and_action", "gestures").unwrap();
        assert!(g.contains("hand_in_pocket"));
        assert!(g.contains("paizuri_over_clothes"));
    }

    #[test]
    fn compiled_pool_both_and_filtered_empty_side() {
        let mp: HashSet<String> = ["hug".into()].into_iter().collect();
        let mut raw = make_raw(&["hug"], &["solo_nsfw"], &["hug"]);
        let pool = CompiledPool::new(raw.clone(), &mp);
        assert!(pool.merged_single.is_none());
        assert_eq!(pool.select_pools(true, false), vec![&["solo_nsfw".to_string()][..]]);

        raw.both = true;
        let both_pool = CompiledPool::new(raw, &mp);
        assert!(both_pool.merged_all.is_empty());
        assert!(both_pool.merged_single.is_none());
        assert_eq!(both_pool.select_pools(true, true).len(), 2);
    }

    #[test]
    fn extra_draw_on_respects_compat_and_scene_multi_person_suppresses_solo() {
        let dir = std::env::temp_dir().join(format!(
            "drawbench_gacha_extra_mp_{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let bank_json = r#"{
            "hair": {
                "hair_length": { "sfw": ["short_hair"] },
                "hair_styles": {
                    "sfw": ["ahoge", "twintails"],
                    "extraDrawOn": ["ahoge"]
                }
            },
            "scene_and_composition": {
                "locations": {
                    "sfw": ["crowded_street"],
                    "multiPerson": ["crowded_street"]
                }
            }
        }"#;
        fs::write(dir.join(BANK_FILE_NAME), bank_json).unwrap();

        let opts = GachaOptions {
            repeat: 3,
            allow_multi_person: true,
            prefix_tags: "1girl, solo, masterpiece".into(),
            hair_color: false,
            selected_hair_length: "short_hair".into(),
            hair_styles: true,
            eyes: false,
            face_and_expression: false,
            ears_mode: NONE_CHOICE.into(),
            selected_breasts_size: NONE_CHOICE.into(),
            body_details: false,
            attire_mode: NONE_CHOICE.into(),
            legwear: false,
            footwear: false,
            no_shoes: false,
            accessories: false,
            action_mode: NONE_CHOICE.into(),
            scene_mode: LOCATIONS_CHOICE.into(),
            ..GachaOptions::default()
        };
        let res = roll(&opts, &dir);
        assert!(res.ok);
        for item in &res.items {
            // ahoge triggers extra draw, but twintails is excluded by short_hair -> must NOT appear
            assert!(item.tags.contains(&"ahoge".to_string()));
            assert!(!item.tags.contains(&"twintails".to_string()));
            // scene multiPerson suppresses 1girl & solo while keeping masterpiece
            assert!(!item.tags.contains(&"1girl".to_string()));
            assert!(!item.tags.contains(&"solo".to_string()));
            assert!(item.tags.contains(&"masterpiece".to_string()));
            assert!(item.tags.contains(&"crowded street".to_string()));
        }

        let _ = fs::remove_dir_all(&dir);
    }
}

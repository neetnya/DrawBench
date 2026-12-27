use std::collections::HashSet;

/// 单次抽卡过程中已抽出的关键上下文，用于后续槽位的互斥过滤与跳过判断。
#[derive(Debug, Default)]
pub struct RollContext {
    pub hair_length: Option<String>,
    pub eye_tag: Option<String>,
    pub breasts_size: Option<String>,
    pub outfit_tag: Option<String>,
    pub top_tag: Option<String>,
    pub bottom_tag: Option<String>,
    pub legwear_tag: Option<String>,
    pub footwear_tag: Option<String>,
    pub scene_tag: Option<String>,
    /// 本次抽卡是否实际参与了主服装（套装或上下装）抽取
    pub attire_active: bool,
    /// 本次抽卡是否参与了袜类（启用或因冲突被跳过）
    pub legwear_active: bool,
    /// 本次抽卡是否显式不穿鞋或鞋类因冲突被跳过
    pub barefoot_effective: bool,
}

impl RollContext {
    fn attire_tags(&self) -> impl Iterator<Item = &str> {
        [
            self.outfit_tag.as_deref(),
            self.top_tag.as_deref(),
            self.bottom_tag.as_deref(),
        ]
        .into_iter()
        .flatten()
    }

    fn attire_contains_any(&self, patterns: &[&str]) -> bool {
        self.attire_tags().any(|tag| {
            let lc = tag.to_ascii_lowercase();
            patterns.iter().any(|p| lc.contains(p))
        })
    }

    fn is_nude_or_naked_outfit(&self) -> bool {
        let Some(o) = self.outfit_tag.as_deref() else {
            return false;
        };
        let lc = o.to_ascii_lowercase();
        lc == "nude"
            || lc.starts_with("naked_")
            || lc.starts_with("nearly_naked_")
            || lc.contains("towel")
    }

    fn is_pure_nude(&self) -> bool {
        self.outfit_tag
            .as_deref()
            .is_some_and(|o| o.eq_ignore_ascii_case("nude"))
    }

    fn is_swimwear_outfit(&self) -> bool {
        let Some(o) = self.outfit_tag.as_deref() else {
            return false;
        };
        let lc = o.to_ascii_lowercase();
        if lc == "bikini_armor" {
            return false;
        }
        lc.contains("swimsuit") || lc.contains("bikini")
    }

    fn is_bodystocking_outfit(&self) -> bool {
        self.outfit_tag
            .as_deref()
            .is_some_and(|o| o.to_ascii_lowercase().contains("bodystocking"))
    }

    fn is_sleep_or_lingerie_outfit(&self) -> bool {
        let Some(o) = self.outfit_tag.as_deref() else {
            return false;
        };
        matches!(
            o.to_ascii_lowercase().as_str(),
            "pajamas"
                | "nightgown"
                | "bathrobe"
                | "negligee"
                | "babydoll"
                | "chemise"
                | "lingerie"
                | "underwear_only"
        )
    }

    fn is_bare_or_bottomless(&self) -> bool {
        let Some(b) = self.bottom_tag.as_deref() else {
            return false;
        };
        matches!(
            b.to_ascii_lowercase().as_str(),
            "bare_legs"
                | "bottomless"
                | "maebari"
                | "bikini_bottom_only"
                | "side-tie_bikini_bottom"
        )
    }

    fn is_long_pants(&self) -> bool {
        let bottom_pants = self.bottom_tag.as_deref().is_some_and(|b| {
            matches!(
                b.to_ascii_lowercase().as_str(),
                "pants"
                    | "jeans"
                    | "cutoff_jeans"
                    | "lowleg_pants"
                    | "hakama_pants"
                    | "open_pants"
                    | "backless_pants"
                    | "crotchless_pants"
            )
        });
        let outfit_pants = self.outfit_tag.as_deref().is_some_and(|o| {
            matches!(o.to_ascii_lowercase().as_str(), "pant_suit" | "suit")
        });
        bottom_pants || outfit_pants
    }

    fn is_no_shoes_scene(&self) -> bool {
        let Some(sc) = self.scene_tag.as_deref() else {
            return false;
        };
        matches!(
            sc.to_ascii_lowercase().as_str(),
            "on_bed" | "bathroom" | "onsen"
        )
    }

    /// 若当前服装/下装与随机袜类直接冲突，返回可读跳过原因。
    pub fn legwear_skip_reason(&self) -> Option<&'static str> {
        if self.is_nude_or_naked_outfit() {
            return Some("与全裸/浴巾服装冲突");
        }
        if self.is_swimwear_outfit() {
            return Some("与泳装/比基尼冲突");
        }
        if self.is_bodystocking_outfit() {
            return Some("已穿连体丝袜");
        }
        if self.is_bare_or_bottomless() {
            return Some("与下装冲突");
        }
        None
    }

    /// 若当前服装/场景与随机鞋类直接冲突，返回可读跳过原因。
    /// 注意：用户显式勾选「不穿鞋」时调用方不会调用此跳过。
    pub fn footwear_skip_reason(&self) -> Option<&'static str> {
        if self.is_nude_or_naked_outfit() {
            return Some("与全裸/浴巾服装冲突");
        }
        if self.is_swimwear_outfit() {
            return Some("与泳装/比基尼冲突");
        }
        if self.is_sleep_or_lingerie_outfit() {
            return Some("与睡衣/内衣冲突");
        }
        if self.is_no_shoes_scene() {
            return Some("与床上/浴室/温泉场景冲突");
        }
        None
    }

    /// 针对指定 `(module, sub)` 返回需要排除的小写 tag 集合（为空时返回 `None`）。
    pub fn exclusions_for(&self, module: &str, sub: &str) -> Option<HashSet<String>> {
        let mut out = HashSet::new();
        match (module, sub) {
            ("hair", "hair_styles") => self.exclude_hair_styles(&mut out),
            ("face_and_eyes", "face_and_expression") => self.exclude_expressions(&mut out),
            ("body_parts", "details") => self.exclude_details(&mut out),
            ("attire_and_accessories", "legwear") => self.exclude_legwear(&mut out),
            ("pose_and_action", "posture") => self.exclude_posture(&mut out),
            ("pose_and_action", "gestures") => self.exclude_gestures(&mut out),
            _ => {}
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }

    fn exclude_hair_styles(&self, out: &mut HashSet<String>) {
        let Some(len) = self.hair_length.as_deref() else {
            return;
        };
        match len.to_ascii_lowercase().as_str() {
            "short_hair" => {
                insert_all(
                    out,
                    &[
                        "low-tied_long_hair",
                        "twintails",
                        "low_twintails",
                        "ponytail",
                        "high_ponytail",
                        "low_ponytail",
                        "side_ponytail",
                        "high_side_ponytail",
                        "low_side_ponytail",
                        "braided_ponytail",
                        "folded_ponytail",
                        "split_ponytail",
                        "ponytail_with_braided_base",
                        "side_ponytail_with_braided_base",
                        "single_braid",
                        "twin_braids",
                        "low_twin_braids",
                        "tri_braids",
                        "multiple_braids",
                        "drill_hair",
                        "twin_drills",
                        "single_drill",
                        "hair_over_shoulder",
                        "hair_down",
                        "two_side_up",
                        "half_updo",
                        "half_up_braid",
                        "half_up_half_down_braid",
                    ],
                );
            }
            "long_hair" | "very_long_hair" | "absurdly_long_hair" => {
                insert_all(out, &["bob_cut", "inverted_bob"]);
            }
            _ => {}
        }
    }

    fn exclude_expressions(&self, out: &mut HashSet<String>) {
        if self
            .eye_tag
            .as_deref()
            .is_some_and(|e| e.eq_ignore_ascii_case("closed_eyes"))
        {
            insert_all(out, &["glaring", ";)"]);
        }
    }

    fn exclude_details(&self, out: &mut HashSet<String>) {
        if self
            .breasts_size
            .as_deref()
            .is_some_and(|b| b.eq_ignore_ascii_case("small_breasts"))
        {
            insert_all(
                out,
                &[
                    "bursting_breasts",
                    "cleavage",
                    "sideboob",
                    "underboob",
                    "breasts_apart",
                    "perky_breasts",
                ],
            );
        }
    }

    fn exclude_legwear(&self, out: &mut HashSet<String>) {
        if self.is_long_pants() {
            // 穿长裤/牛仔裤时排除裤袜、过膝袜、腿环、吊袜带等，仅留常规短袜/中筒袜
            insert_all(
                out,
                &[
                    "pantyhose",
                    "black_pantyhose",
                    "fishnet_pantyhose",
                    "torn_pantyhose",
                    "thighband_pantyhose",
                    "crotchless_pantyhose",
                    "thighhighs",
                    "black_thighhighs",
                    "white_thighhighs",
                    "single_thighhigh",
                    "fishnet_thighhighs",
                    "torn_thighhighs",
                    "lace_thighhighs",
                    "lace-trimmed_thighhighs",
                    "ribbed_thighhighs",
                    "over-kneehighs",
                    "hiphighs",
                    "leggings",
                    "torn_leggings",
                    "garter_belt",
                    "garter_straps",
                    "legwear_garter",
                    "ankle_garter",
                    "thigh_strap",
                    "thigh_ribbon",
                    "leg_belt",
                    "leg_ribbon",
                    "knee_strap",
                    "vibrator_in_thigh_strap",
                    "vibrator_in_thighhighs",
                    "stirrup_legwear",
                    "toeless_legwear",
                    "bridal_legwear",
                    "see-through_legwear",
                    "latex_legwear",
                    "back-seamed_legwear",
                    "cross-laced_legwear",
                    "bow_legwear",
                    "animal_ear_legwear",
                    "cat_ear_legwear",
                    "uneven_legwear",
                    "mismatched_legwear",
                    "layered_legwear",
                    "loose_socks",
                    "leg_warmers",
                ],
            );
        }
    }

    fn exclude_posture(&self, out: &mut HashSet<String>) {
        if self
            .breasts_size
            .as_deref()
            .is_some_and(|b| b.eq_ignore_ascii_case("small_breasts"))
        {
            insert_all(
                out,
                &[
                    "bouncing_breasts",
                    "breasts_on_table",
                    "breasts_on_glass",
                    "breast_press",
                    "breast_lift",
                    "breast_suppress",
                    "breast_smother",
                ],
            );
        }
    }

    fn exclude_gestures(&self, out: &mut HashSet<String>) {
        // 1. 贫乳排除大胸专属手势/乳交（保留平胸乳交 naizuri）
        if self
            .breasts_size
            .as_deref()
            .is_some_and(|b| b.eq_ignore_ascii_case("small_breasts"))
        {
            insert_all(
                out,
                &[
                    "between_breasts",
                    "card_between_breasts",
                    "object_on_breast",
                    "bubble_tea_challenge",
                    "breast_rest",
                    "carried_breast_rest",
                    "paizuri",
                    "cooperative_paizuri",
                    "handsfree_paizuri",
                    "paizuri_on_lap",
                    "paizuri_under_clothes",
                    "perpendicular_paizuri",
                    "straddling_paizuri",
                    "simulated_paizuri",
                    "after_paizuri",
                    "reverse_paizuri",
                    "paizuri_over_clothes",
                ],
            );
        }

        // 2. 服装专属手势按当前主服装动态过滤
        if self.attire_active {
            let has_skirt = self.attire_contains_any(&[
                "skirt",
                "serafuku",
                "school_uniform",
                "meiji_schoolgirl_uniform",
                "maid",
                "cheerleader",
                "miko",
                "waitress",
                "sailor",
                "lolita",
                "idol_clothes",
                "magical_girl",
                "witch",
                "tutu",
                "petticoat",
                "hakama",
            ]);
            let has_dress = self.attire_contains_any(&[
                "dress",
                "gown",
                "babydoll",
                "chemise",
                "negligee",
                "nun",
                "robe",
                "witch",
                "maid",
                "lolita",
                "magical_girl",
            ]);
            let has_kimono = self.attire_contains_any(&[
                "kimono", "yukata", "furisode", "haori", "miko", "hakama",
            ]);
            let has_bikini = self.attire_contains_any(&["bikini"]);
            let has_swimsuit = self.attire_contains_any(&["swimsuit", "bikini"]);
            let has_leotard = self.attire_contains_any(&[
                "leotard",
                "bodysuit",
                "playboy_bunny",
                "reverse_bunnysuit",
            ]);
            let has_buruma = self.attire_contains_any(&["buruma", "bloomers", "gym_uniform"]);
            let has_shirt_or_top = self.top_tag.is_some()
                || self.attire_contains_any(&[
                    "shirt",
                    "blouse",
                    "t-shirt",
                    "school_uniform",
                    "serafuku",
                    "suit",
                    "blazer",
                    "cardigan",
                    "hoodie",
                    "sweater",
                    "pajamas",
                    "naked_shirt",
                ]);
            let has_sweater = self.attire_contains_any(&["sweater", "cardigan"]);
            let has_pants = self.attire_contains_any(&["pants", "jeans", "pant_suit", "suit"]);
            let has_shorts = self.attire_contains_any(&["shorts"]);
            let has_pajamas = self.attire_contains_any(&["pajamas"]);
            let has_cape = self.attire_contains_any(&["cape", "cloak", "robe"]);
            let has_collar = self.attire_contains_any(&[
                "collared",
                "shirt",
                "blouse",
                "serafuku",
                "school_uniform",
                "blazer",
                "suit",
                "maid",
            ]);

            if !has_skirt {
                insert_all(out, &["skirt_lift", "skirt_pull", "skirt_tug"]);
            }
            if !has_dress {
                insert_all(
                    out,
                    &["dress_lift", "dress_pull", "dress_tug", "dress_aside"],
                );
            }
            if !has_kimono {
                insert_all(out, &["kimono_lift", "kimono_pull"]);
            }
            if !has_bikini {
                insert_all(out, &["bikini_pull", "bikini_bottom_aside"]);
            }
            if !has_swimsuit {
                insert_all(out, &["swimsuit_aside", "one-piece_swimsuit_pull"]);
            }
            if !has_leotard {
                insert_all(out, &["leotard_pull", "leotard_aside"]);
            }
            if !has_buruma {
                insert_all(out, &["buruma_pull", "buruma_aside"]);
            }
            if !has_shirt_or_top {
                insert_all(
                    out,
                    &["shirt_lift", "shirt_pull", "shirt_tug", "shirt_slip", "top_pull"],
                );
            }
            if !has_sweater {
                insert_all(out, &["sweater_lift"]);
            }
            if !has_pants {
                insert_all(out, &["pants_pull", "pantsing"]);
            }
            if !has_shorts {
                insert_all(out, &["shorts_pull", "shorts_aside"]);
            }
            if !has_pajamas {
                insert_all(out, &["pajamas_pull"]);
            }
            if !has_cape {
                insert_all(out, &["cape_lift"]);
            }
            if !has_collar {
                insert_all(out, &["collar_tug"]);
            }
            if self.is_pure_nude() {
                insert_all(
                    out,
                    &[
                        "undressing",
                        "clothing_aside",
                        "bra_lift",
                        "bra_pull",
                        "panty_lift",
                        "panty_pull",
                        "panties_aside",
                        "strap_lift",
                        "strap_pull",
                        "strap_slip",
                        "unzipping",
                    ],
                );
            }
        }

        // 3. 袜类专属手势按当前袜类动态过滤
        if self.legwear_active
            || self.is_bodystocking_outfit()
            || self.is_nude_or_naked_outfit()
            || self.is_swimwear_outfit()
            || self.is_bare_or_bottomless()
        {
            let leg_lc = self
                .legwear_tag
                .as_deref()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let has_pantyhose =
                leg_lc.contains("pantyhose") || self.is_bodystocking_outfit();
            let has_thighhigh = leg_lc.contains("thighhigh")
                || leg_lc.contains("kneehigh")
                || leg_lc.contains("hiphigh");
            let has_sock = leg_lc.contains("sock");
            let has_any_legwear = self.legwear_tag.is_some() || self.is_bodystocking_outfit();

            if !has_pantyhose {
                insert_all(out, &["pantyhose_pull", "removing_pantyhose"]);
            }
            if !has_thighhigh {
                insert_all(out, &["removing_thighhigh"]);
            }
            if !has_sock {
                insert_all(out, &["sock_pull", "removing_sock", "holding_sock"]);
            }
            if !has_any_legwear {
                insert_all(
                    out,
                    &[
                        "adjusting_legwear",
                        "putting_on_legwear",
                        "footjob_with_legwear",
                    ],
                );
            }
        }

        // 4. 赤脚/跳过鞋类时排除穿鞋足交
        if self.barefoot_effective {
            insert_all(
                out,
                &[
                    "footjob_with_footwear",
                    "footjob_with_shoes",
                    "footjob_with_boots",
                ],
            );
        }
    }
}

fn insert_all(target: &mut HashSet<String>, items: &[&str]) {
    for item in items {
        target.insert((*item).to_string());
    }
}

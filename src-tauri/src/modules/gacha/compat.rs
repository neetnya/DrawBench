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
    /// 将主服装（套装 / 上衣 / 下装）按逗号拆分为小写原子 tag 列表。
    fn attire_atoms(&self) -> Vec<String> {
        let mut atoms = Vec::new();
        for raw in [
            self.outfit_tag.as_deref(),
            self.top_tag.as_deref(),
            self.bottom_tag.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            for part in raw.split(',') {
                let t = part.trim().to_ascii_lowercase();
                if !t.is_empty() {
                    atoms.push(t);
                }
            }
        }
        atoms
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
        lc == "tankini" || lc.contains("swimsuit") || lc.contains("bikini")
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
                | "bikini_briefs"
        )
    }

    fn is_bottomless_or_swim_bottom(&self) -> bool {
        let Some(b) = self.bottom_tag.as_deref() else {
            return false;
        };
        matches!(
            b.to_ascii_lowercase().as_str(),
            "bottomless"
                | "maebari"
                | "bikini_bottom_only"
                | "side-tie_bikini_bottom"
                | "bikini_briefs"
        )
    }

    fn is_long_pants(&self) -> bool {
        let bottom_pants = self.bottom_tag.as_deref().is_some_and(|b| {
            matches!(
                b.to_ascii_lowercase().as_str(),
                "pants"
                    | "jeans"
                    | "lowleg_pants"
                    | "hakama_pants"
                    | "open_pants"
                    | "backless_pants"
                    | "crotchless_pants"
            )
        });
        let outfit_pants = self.outfit_tag.as_deref().is_some_and(|o| {
            matches!(
                o.to_ascii_lowercase().as_str(),
                "pant_suit" | "suit" | "business_suit"
            )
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
        if self.is_bottomless_or_swim_bottom() {
            return Some("与下装/泳裤冲突");
        }
        if self.is_no_shoes_scene() {
            return Some("与床上/浴室/温泉场景冲突");
        }
        None
    }

    /// 针对指定 `(module, sub)` 返回需要排除的小写 tag 集合（为空时返回 `None`）。
    pub fn exclusions_for(&self, module: &str, sub: &str) -> Option<HashSet<&'static str>> {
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

    fn exclude_hair_styles(&self, out: &mut HashSet<&'static str>) {
        let Some(len) = self.hair_length.as_deref() else {
            return;
        };
        match len.to_ascii_lowercase().as_str() {
            "short_hair" => {
                out.extend([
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
                ]);
            }
            "long_hair" | "very_long_hair" | "absurdly_long_hair" => {
                out.extend(["bob_cut", "inverted_bob"]);
            }
            _ => {}
        }
    }

    fn exclude_expressions(&self, out: &mut HashSet<&'static str>) {
        if self
            .eye_tag
            .as_deref()
            .is_some_and(|e| e.eq_ignore_ascii_case("closed_eyes"))
        {
            out.extend(["glaring", ";)"]);
        }
    }

    fn exclude_details(&self, out: &mut HashSet<&'static str>) {
        if self
            .breasts_size
            .as_deref()
            .is_some_and(|b| b.eq_ignore_ascii_case("small_breasts"))
        {
            out.extend([
                "bursting_breasts",
                "cleavage",
                "sideboob",
                "underboob",
                "breasts_apart",
                "perky_breasts",
            ]);
        }
    }

    fn exclude_legwear(&self, out: &mut HashSet<&'static str>) {
        if self.is_long_pants() {
            // 穿长裤/牛仔裤时排除裤袜、过膝袜、腿环、吊袜带等，仅留常规短袜/中筒袜
            out.extend([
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
                "ankle_strap",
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
                "fluffy_legwear",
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
            ]);
        }
    }

    fn exclude_posture(&self, out: &mut HashSet<&'static str>) {
        if self
            .breasts_size
            .as_deref()
            .is_some_and(|b| b.eq_ignore_ascii_case("small_breasts"))
        {
            out.extend([
                "bouncing_breasts",
                "breasts_on_table",
                "breasts_on_glass",
                "breast_press",
                "breast_lift",
                "breast_suppress",
                "breast_smother",
            ]);
        }

        if self.is_pure_nude() {
            out.extend([
                "clothed_sex",
                "clothed_after_sex",
                "clothed_female_nude_male",
                "shibari_over_clothes",
                "shibari_under_clothes",
                "masturbation_through_clothes",
                "masturbation_under_clothes",
                "lactation_through_clothes",
                "cum_in_clothes",
                "cum_on_clothes",
                "pantyshot",
                "dressing",
            ]);
        }
    }

    fn exclude_gestures(&self, out: &mut HashSet<&'static str>) {
        // 1. 贫乳排除大胸专属手势/乳交（保留平胸乳交 naizuri）
        if self
            .breasts_size
            .as_deref()
            .is_some_and(|b| b.eq_ignore_ascii_case("small_breasts"))
        {
            out.extend([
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
            ]);
        }

        // 2. 服装专属手势按当前主服装原子 tag 精确判定
        if self.attire_active {
            let atoms = self.attire_atoms();
            let any = |pred: fn(&str) -> bool| atoms.iter().any(|a| pred(a));

            let has_skirt = any(atom_is_skirt);
            let has_dress = any(atom_is_dress);
            let has_kimono = any(atom_is_kimono);
            let has_bikini = any(atom_is_bikini);
            let has_swimsuit = any(atom_is_swimsuit);
            let has_one_piece_swimsuit = any(atom_is_one_piece_swimsuit);
            let has_leotard = any(atom_is_leotard);
            let has_buruma = any(atom_is_buruma);
            let has_shirt_or_top = any(atom_is_shirt_or_top);
            let has_sweater = any(atom_is_sweater);
            let has_pants = any(atom_is_pants);
            let has_shorts = any(atom_is_shorts);
            let has_pajamas = any(|t| t == "pajamas");
            let has_cape = any(atom_is_cape);
            let has_collar = any(atom_is_collar);

            if !has_skirt {
                out.extend(["skirt_lift", "skirt_pull", "skirt_tug"]);
            }
            if !has_dress {
                out.extend(["dress_lift", "dress_pull", "dress_tug", "dress_aside"]);
            }
            if !has_kimono {
                out.extend(["kimono_lift", "kimono_pull"]);
            }
            if !has_bikini {
                out.extend(["bikini_pull", "bikini_bottom_aside"]);
            }
            if !has_swimsuit {
                out.extend(["swimsuit_aside"]);
            }
            if !has_one_piece_swimsuit {
                out.extend(["one-piece_swimsuit_pull"]);
            }
            if !has_leotard {
                out.extend(["leotard_pull", "leotard_aside"]);
            }
            if !has_buruma {
                out.extend(["buruma_pull", "buruma_aside"]);
            }
            if !has_shirt_or_top {
                out.extend([
                    "shirt_lift",
                    "shirt_pull",
                    "shirt_tug",
                    "shirt_slip",
                    "top_pull",
                ]);
            }
            if !has_sweater {
                out.extend(["sweater_lift"]);
            }
            if !has_pants {
                out.extend(["pants_pull", "pantsing"]);
            }
            if !has_shorts {
                out.extend(["shorts_pull", "shorts_aside"]);
            }
            if !has_pajamas {
                out.extend(["pajamas_pull"]);
            }
            if !has_cape {
                out.extend(["cape_lift"]);
            }
            if !has_collar {
                out.extend(["collar_tug"]);
            }
            if self.is_pure_nude() {
                out.extend([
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
                    "hand_in_pocket",
                    "hands_in_pockets",
                    "paizuri_over_clothes",
                    "paizuri_under_clothes",
                    "fingering_through_clothes",
                    "fingering_through_panties",
                ]);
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
            let has_pantyhose = leg_lc.contains("pantyhose") || self.is_bodystocking_outfit();
            let has_thighhigh = leg_lc.contains("thighhigh")
                || leg_lc.contains("kneehigh")
                || leg_lc.contains("hiphigh");
            let has_sock = leg_lc.contains("sock");
            let has_any_legwear = self.legwear_tag.is_some() || self.is_bodystocking_outfit();

            if !has_pantyhose {
                out.extend(["pantyhose_pull", "removing_pantyhose"]);
            }
            if !has_thighhigh {
                out.extend(["removing_thighhigh"]);
            }
            if !has_sock {
                out.extend(["sock_pull", "removing_sock", "holding_sock"]);
            }
            if !has_any_legwear {
                out.extend([
                    "adjusting_legwear",
                    "putting_on_legwear",
                    "footjob_with_legwear",
                ]);
            }
        }

        // 4. 赤脚/跳过鞋类（含未勾选鞋类但服装或场景本不穿鞋）时排除穿鞋足交
        if self.barefoot_effective
            || (self.footwear_tag.is_none() && self.footwear_skip_reason().is_some())
        {
            out.extend([
                "footjob_with_footwear",
                "footjob_with_shoes",
                "footjob_with_boots",
            ]);
        }
    }
}

fn atom_is_skirt(t: &str) -> bool {
    t == "skirt"
        || t == "miniskirt"
        || t == "microskirt"
        || t == "overskirt"
        || t == "petticoat"
        || t == "tutu"
        || t.ends_with("_skirt")
        || matches!(
            t,
            "serafuku"
                | "school_uniform"
                | "meiji_schoolgirl_uniform"
                | "maid"
                | "jersey_maid"
                | "cheerleader"
                | "miko"
                | "nontraditional_miko"
                | "waitress"
                | "sailor"
                | "sailor_dress"
                | "skirt_suit"
                | "hakama"
                | "lolita_fashion"
                | "classic_lolita"
                | "gothic_lolita"
                | "sweet_lolita"
                | "wa_lolita"
                | "qi_lolita"
                | "hime_lolita"
                | "idol_clothes"
                | "magical_girl"
                | "witch"
        )
}

fn atom_is_dress(t: &str) -> bool {
    t == "dress"
        || t.ends_with("_dress")
        || t == "evening_gown"
        || t == "nightgown"
        || matches!(
            t,
            "babydoll"
                | "chemise"
                | "negligee"
                | "nun"
                | "traditional_nun"
                | "robe"
                | "open_robe"
                | "witch"
                | "maid"
                | "jersey_maid"
                | "lolita_fashion"
                | "classic_lolita"
                | "gothic_lolita"
                | "sweet_lolita"
                | "wa_lolita"
                | "qi_lolita"
                | "hime_lolita"
                | "magical_girl"
        )
}

fn atom_is_kimono(t: &str) -> bool {
    t.contains("kimono")
        || matches!(
            t,
            "yukata"
                | "furisode"
                | "furisode_sleeves"
                | "haori"
                | "miko"
                | "nontraditional_miko"
                | "hakama"
                | "hakama_skirt"
                | "hakama_short_skirt"
                | "hakama_pants"
        )
}

fn atom_is_bikini(t: &str) -> bool {
    t != "bikini_armor" && t.contains("bikini")
}

fn atom_is_swimsuit(t: &str) -> bool {
    t != "bikini_armor" && (t == "tankini" || t.contains("swimsuit") || t.contains("bikini"))
}

fn atom_is_one_piece_swimsuit(t: &str) -> bool {
    t.contains("swimsuit")
}

fn atom_is_leotard(t: &str) -> bool {
    t.contains("leotard")
        || t.contains("bodysuit")
        || matches!(t, "playboy_bunny" | "reverse_bunnysuit")
}

fn atom_is_buruma(t: &str) -> bool {
    matches!(t, "buruma" | "bloomers" | "gym_uniform")
}

fn atom_is_shirt_or_top(t: &str) -> bool {
    if t == "no_shirt" {
        return false;
    }
    t == "shirt"
        || t == "t-shirt"
        || t.ends_with("_shirt")
        || t == "blouse"
        || t == "crop_top"
        || t == "tank_top"
        || t == "camisole"
        || t == "tunic"
        || t.contains("sweater")
        || t.contains("cardigan")
        || t.contains("hoodie")
        || t.contains("jacket")
        || t == "blazer"
        || t == "vest"
        || t.ends_with("_vest")
        || matches!(
            t,
            "school_uniform"
                | "serafuku"
                | "meiji_schoolgirl_uniform"
                | "suit"
                | "business_suit"
                | "pant_suit"
                | "skirt_suit"
                | "pajamas"
                | "gym_uniform"
                | "waitress"
                | "sailor"
                | "maid"
                | "jersey_maid"
        )
}

fn atom_is_sweater(t: &str) -> bool {
    t.contains("sweater") || t.contains("cardigan")
}

fn atom_is_pants(t: &str) -> bool {
    matches!(
        t,
        "pants"
            | "jeans"
            | "lowleg_pants"
            | "hakama_pants"
            | "open_pants"
            | "backless_pants"
            | "crotchless_pants"
            | "pant_suit"
            | "suit"
            | "business_suit"
    )
}

fn atom_is_shorts(t: &str) -> bool {
    t == "shorts" || t.ends_with("_shorts") || t == "cutoff_jeans"
}

fn atom_is_cape(t: &str) -> bool {
    t.contains("cape") || matches!(t, "cloak" | "robe" | "open_robe")
}

fn atom_is_collar(t: &str) -> bool {
    t.contains("collared")
        || matches!(
            t,
            "shirt"
                | "dress_shirt"
                | "sailor_shirt"
                | "white_shirt"
                | "black_shirt"
                | "striped_shirt"
                | "open_shirt"
                | "oversized_shirt"
                | "cropped_shirt"
                | "taut_shirt"
                | "frilled_shirt"
                | "blouse"
                | "serafuku"
                | "school_uniform"
                | "meiji_schoolgirl_uniform"
                | "blazer"
                | "suit"
                | "business_suit"
                | "pant_suit"
                | "skirt_suit"
                | "suit_jacket"
                | "maid"
                | "jersey_maid"
                | "waitress"
                | "sailor"
                | "sailor_dress"
                | "pajamas"
        )
}
